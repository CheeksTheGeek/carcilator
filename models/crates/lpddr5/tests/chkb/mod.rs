// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! CHK-LPDDR5 part B: initialization, clock, WCK2CK sync, power states, ZQ / FSP, training. Same contract as `chk.rs`: `f(true)` violates the rule by
//! one step, `f(false)` sits exactly at the limit and reports nothing.

use super::*;
use lpddr5::generated::SYNC_FS;
use lpddr5::timing::rate_mbps;
use lpddr5::Bits;

mod cbt2;
mod clockstop;
mod copy;
mod wcksus;
pub use copy::{s_dc_seq, s_wdc_mode, s_wrx_mode, s_wrx_steer};
pub use wcksus::{s_twcksus, s_twcksus_cas, s_wcksus_mode, s_wcksus_seq, s_wcksus_sync_data, s_wcksus_sync_fs};
pub use cbt2::{s_cbt2_vref_first, s_tca2dmil, s_tcbtrtw, s_tdhtrain_dmi, s_tdhtrain_dq, s_tdq72dq, s_tdstrain, s_tvrefca, s_tvrefca_short};
pub use clockstop::{s_tcslck, s_tckcsh, s_tckcsh_stopped, s_tckssr, s_tsreck};

fn cfg() -> Config {
    cfg_for(Kind::L5, Width::X16, 1250)
}


// ------------------------------------------------------------------ initialization
struct Init {
    low: u64,
    quiet: u64,
    pre: u64,
    m: u64,
    bad_cmd: bool,
    cs_pulse_at: Option<u64>,
    /// the first CS-high edge at this many ps after RESET_n rose (overrides the tick grid)
    cs_at: Option<u64>,
    /// the first MRW at this many ps after the first CS-high edge
    mrw_after: Option<u64>,
}

fn init_run(i: Init) -> Vec<Rule> {
    let mut b = Bench::raw(cfg(), 4);
    b.pins.reset_n = Bits::known(0);
    b.pins.cs = Bits::known(0);
    b.poke(0);
    if let Some(t) = i.cs_pulse_at {
        b.pins.cs = Bits::known(1);
        b.poke(t);
        b.pins.cs = Bits::known(0);
        b.poke(t + 1);
    }
    b.pins.reset_n = Bits::known(1);
    b.poke(i.low);
    b.t0 = i.low + i.quiet;
    for _ in 0..i.pre {
        b.tick(false, 0, 0);
    }
    if let Some(x) = i.cs_at {
        b.t0 = i.low + x;
    }
    let t_cs = b.t0;
    b.tick(true, 0, 0);
    if let Some(x) = i.mrw_after {
        b.t0 = t_cs + x;
    } else {
        b.idle(i.m - 1);
    }
    if i.bad_cmd {
        b.cmd(Cmd::Pre { bank: Some(1) });
    } else {
        b.cmd(Cmd::Mrw1(12));
        b.cmd(Cmd::Mrw2(0x50));
    }
    b.idle(10);
    b.viol_set()
}

fn init_ok() -> Init {
    Init { low: 300_000, quiet: 2_100_000, pre: 8, m: 2, bad_cmd: false, cs_pulse_at: None, cs_at: None, mrw_after: None }
}

pub fn s_tinit1(bad: bool) -> Vec<Rule> {
    init_run(Init { low: 200_000 - bad as u64, ..init_ok() })
}

pub fn s_tinit2(bad: bool) -> Vec<Rule> {
    init_run(Init { cs_pulse_at: Some(300_000 - 10_000 + bad as u64), ..init_ok() })
}

pub fn s_tinit3(bad: bool) -> Vec<Rule> {
    // the first CS-high edge exactly tINIT3 (2 ms / 1000) after RESET_n rose, to the picosecond
    init_run(Init { quiet: 1_000_000, pre: 8, cs_at: Some(2_000_000 - bad as u64), ..init_ok() })
}

pub fn s_tinit4(bad: bool) -> Vec<Rule> {
    init_run(Init { quiet: 2_100_000, pre: 5 - bad as u64, ..init_ok() })
}

pub fn s_tinit5(bad: bool) -> Vec<Rule> {
    init_run(Init { mrw_after: Some(2_000 - bad as u64), ..init_ok() })
}

pub fn s_init_cmd(bad: bool) -> Vec<Rule> {
    init_run(Init { bad_cmd: bad, ..init_ok() })
}

pub fn s_tpw_reset(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let t = b.t0;
    b.pins.reset_n = Bits::known(0);
    b.poke(t);
    b.pins.reset_n = Bits::known(1);
    b.poke(t + 100_000 - bad as u64);
    b.t0 = t + 100_001;
    done(b)
}

// ------------------------------------------------------------------ clock
pub fn s_tck_avg(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.tck = 1248 - bad as u64;
    b.idle(6);
    done(b)
}

pub fn s_tch(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.skew_fall = -(89 + bad as i64);
    b.idle(6);
    b.skew_fall = 0;
    done(b)
}

pub fn s_tcl(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.skew_fall = 89 + bad as i64;
    b.idle(6);
    b.skew_fall = 0;
    done(b)
}

// ------------------------------------------------------------------ WCK2CK sync
pub fn s_ws_next(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    b.cas(true, false, false);
    if bad {
        b.idle(1);
    }
    let gc = b.gc;
    b.cmd(Cmd::Wr { bank: 1, c: 0, ap: false, bl32: false });
    b.sched_write(gc, &pattern(1));
    done(b)
}

pub fn s_ws_state(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    if bad {
        let gc = b.gc;
        b.cmd(Cmd::Wr { bank: 1, c: 0, ap: false, bl32: false });
        b.sched_write(gc, &pattern(1));
    } else {
        b.wr_after(2, 1, 0);
    }
    done(b)
}

pub fn s_ws_dup(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cas(false, false, true);
    if bad {
        b.idle(2);
        b.cas(false, false, true);
    }
    done(b)
}

pub fn s_wck_toggle(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    b.cas(true, false, false);
    let gc = b.gc;
    b.cmd(Cmd::Wr { bank: 1, c: 0, ap: false, bl32: false });
    b.sched_write(gc, &pattern(2));
    if bad {
        // WCK stops for three UIs inside the burst
        let n = 2 * b.ckr as u64;
        let start = (gc + b.wl) * n;
        b.wck_on = false;
        b.wck_lvl = b.pins.wck_t.val & 1 == 1;
        let from = b.gc * n;
        // toggling resumes through an explicit plan around a hole of three UIs
        b.wck_plan = vec![(from, start + 5 - from), (start + 8, 10_000)];
    }
    done(b)
}

pub fn s_twckstop(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cas(false, false, true);
    let rate = rate_mbps(1250, 4);
    let rlc = b.dev.mode_registers().get(2) & 0xf;
    let fs = SYNC_FS.iter().find(|r| r.0 == 4 && rate >= r.1 && rate <= r.2 && r.3 == rlc).map(|r| (r.4 + r.5) as u64).unwrap_or(6);
    let need = 6u64.max(fs);
    b.cmd_after(lo(need, bad), Cmd::Cas(CasOps { ws_wr: true, ws_rd: true, ws_fs: true, dc: 0, wrx: false, wxsa: false, wxsb_b3: false }));
    done(b)
}

// ------------------------------------------------------------------ power states
fn pulse(b: &mut Bench, t_h: u64, w: u64) {
    b.pins.cs = Bits::known(1);
    b.poke(t_h);
    b.pins.cs = Bits::known(0);
    b.poke(t_h + w);
    b.t0 = b.t0.max(t_h + w + 1);
}

fn pde_at(b: &mut Bench) -> u64 {
    let t = b.t0;
    b.pde();
    t
}

pub fn s_cmdpd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.pre(Some(1));
    let g = lo(l(&b, "tCMDPD"), bad);
    b.cmd_after(g, Cmd::Pde);
    b.tick(false, 0, 0);
    done(b)
}

pub fn s_cspd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = pde_at(&mut b);
    let need = l(&b, "tCSPD") * 1250;
    pulse(&mut b, r1 + need - bad as u64, 3000);
    done(b)
}

pub fn s_csh(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = pde_at(&mut b);
    let need = l(&b, "tCSPD") * 1250;
    pulse(&mut b, r1 + need, 3000 - bad as u64);
    done(b)
}

pub fn s_csl(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = pde_at(&mut b);
    let need = l(&b, "tCSPD") * 1250;
    let t_h = r1 + need;
    pulse(&mut b, t_h, 3000);
    let xt = t_h + 3000;
    pulse(&mut b, xt + 4000 - bad as u64, 100);
    done(b)
}

pub fn s_txp(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = pde_at(&mut b);
    let need = l(&b, "tCSPD") * 1250;
    let t_h = r1 + need;
    pulse(&mut b, t_h, 3000);
    let xt = t_h + 3000;
    b.t0 = xt + l(&b, "tXP") * 1250 - bad as u64;
    b.pre(Some(1));
    done(b)
}

pub fn s_pm_state(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    pde_at(&mut b);
    b.idle(l(&b, "tCSPD") + 2);
    b.hold_cs = true;
    if bad {
        b.cmd(Cmd::Pre { bank: Some(1) });
    } else {
        b.tick(true, 0, 0);
    }
    b.tick(true, 0, 0);
    b.tick(true, 0, 0);
    b.hold_cs = false;
    b.tick(false, 0, 0);
    done(b)
}

pub fn s_tmrwpd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mrw1(12));
    b.cmd(Cmd::Mrw2(0x50));
    let g = lo(l(&b, "tMRWPD"), bad);
    b.cmd_after(g, Cmd::Pde);
    b.tick(false, 0, 0);
    done(b)
}

fn zq_mode(b: &mut Bench) {
    b.mrw(28, 0b0010_0100);
    b.clear();
}

pub fn s_tzqpd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    zq_mode(&mut b);
    b.cmd(Cmd::Mpc(0x85));
    let g = lo(l(&b, "tZQPD"), bad);
    b.cmd_after(g, Cmd::Pde);
    b.tick(false, 0, 0);
    done(b)
}

pub fn s_toscpd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mpc(0x81));
    let g = lo(l(&b, "tOSCPD"), bad);
    b.cmd_after(g, Cmd::Pde);
    b.tick(false, 0, 0);
    done(b)
}

pub fn s_tespd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Sre { pd: false, dsm: false });
    let g = lo(l(&b, "tESPD"), bad);
    b.cmd_after(g, Cmd::Pde);
    b.tick(false, 0, 0);
    done(b)
}

pub fn s_tsr(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Sre { pd: false, dsm: false });
    let g = lo(l(&b, "tSR"), bad);
    b.cmd_after(g, Cmd::Srx);
    done(b)
}

pub fn s_txsr(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Sre { pd: false, dsm: false });
    b.cmd_after(l(&b, "tSR"), Cmd::Srx);
    let g = lo(l(&b, "tXSR"), bad);
    b.act_after(g, 1, 5);
    done(b)
}

pub fn s_srx_ref(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Sre { pd: false, dsm: false });
    b.cmd_after(l(&b, "tSR"), Cmd::Srx);
    b.idle(l(&b, "tXSR") + 1);
    if !bad {
        b.cmd(Cmd::Ref { bank: None });
        b.idle(l(&b, "tRFCab") + 2);
    }
    b.cmd(Cmd::Sre { pd: false, dsm: false });
    done(b)
}

fn dsm_enter(b: &mut Bench) -> u64 {
    let t = b.t0;
    b.cmd(Cmd::Sre { pd: false, dsm: true });
    b.tick(false, 0, 0);
    t
}

pub fn s_tpdn(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = dsm_enter(&mut b);
    let need = l(&b, "tPDN") * 1250;
    pulse(&mut b, r1 + need - bad as u64, 3000);
    done(b)
}

pub fn s_tpdn_dsm(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = dsm_enter(&mut b);
    let fall = r1 + 4_000_000 - bad as u64;
    pulse(&mut b, fall - 3000, 3000);
    done(b)
}

fn dsm_exit_first(b: &mut Bench) -> u64 {
    let r1 = dsm_enter(b);
    let fall1 = r1 + 4_000_000;
    pulse(b, fall1 - 3000, 3000);
    fall1
}

pub fn s_txdsm_xp(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let fall1 = dsm_exit_first(&mut b);
    let fall2 = fall1 + 190_000 - bad as u64;
    pulse(&mut b, fall2 - 3000, 3000);
    done(b)
}

pub fn s_txsr_dsm(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let fall1 = dsm_exit_first(&mut b);
    pulse(&mut b, fall1 + 190_000 - 3000, 3000);
    b.t0 = fall1 + 200_000 - bad as u64;
    b.cmd(Cmd::Srx);
    done(b)
}

pub fn s_tmrri(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let r1 = pde_at(&mut b);
    let t_h = r1 + l(&b, "tCSPD") * 1250;
    pulse(&mut b, t_h, 3000);
    let xt = t_h + 3000;
    let at = xt + l(&b, "tXP") * 1250 + l(&b, "tMRRI") * 1250 - bad as u64;
    b.t0 = at - 1250;
    b.cas(false, true, false);
    b.cmd(Cmd::Mrr(8));
    done(b)
}

// ------------------------------------------------------------------ ZQ / FSP
pub fn s_tzqcal(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    zq_mode(&mut b);
    b.cmd(Cmd::Mpc(0x85));
    let need = ((1_500_000u64).div_ceil(1250)).max(1);
    b.cmd_after(lo(need, bad), Cmd::Mpc(0x86));
    done(b)
}

pub fn s_tzqlat(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    zq_mode(&mut b);
    b.cmd(Cmd::Mpc(0x85));
    b.cmd_after(1_200, Cmd::Mpc(0x86));
    b.clear();
    b.act_after(lo(l(&b, "tZQLAT"), bad), 1, 5);
    done(b)
}

pub fn s_tzqreset(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mrw1(28));
    b.cmd(Cmd::Mrw2(0x01));
    b.act_after(lo(l(&b, "tZQRESET"), bad), 1, 5);
    done(b)
}

pub fn s_zq_seq(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    zq_mode(&mut b);
    if bad {
        b.cmd(Cmd::Mpc(0x86));
    } else {
        b.cmd(Cmd::Mpc(0x85));
        b.cmd_after(1_200, Cmd::Mpc(0x86));
    }
    done(b)
}

/// JESD209-5C §4.2.1.1.2: in background calibration mode (MR28 OP[5] = 0, the default) a ZQCal Latch may be issued anytime outside power-down with no DQ operation pending:
/// no ZQ CAL Start precedes it. (LiteDRAM's LPDDR5 initialisation ends with exactly this; the check fired `ZQ_seq` for it until docs/ref/oss-ld-lpddr5.md.)
pub fn s_zq_background_latch() -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mpc(0x86));
    done(b)
}

pub fn s_tfc(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mrw1(16));
    b.cmd(Cmd::Mrw2(0b0000_0100));
    let need = l(&b, "tFC_Short");
    b.act_after(lo(need, bad), 1, 5);
    done(b)
}

// ------------------------------------------------------------------ training
fn cbt_bench() -> Bench {
    let mut b = base();
    go(&mut b);
    b.wck_on = false;
    b.wck_lvl = false;
    b.pins.wck_t = Bits::known(0);
    b.pins.wck_c = Bits::known(3);
    b.poke(b.t0);
    b
}

pub fn s_cbt_mode(bad: bool) -> Vec<Rule> {
    let mut b = cbt_bench();
    b.mrw(16, 0x10);
    b.clear();
    if bad {
        b.mrw(12, 0x50);
    } else {
        b.mrw(16, 0x00);
    }
    done(b)
}

pub fn s_tcbtwckpre(bad: bool) -> Vec<Rule> {
    let mut b = cbt_bench();
    b.cmd(Cmd::Mrw1(16));
    b.cmd(Cmd::Mrw2(0x10));
    let c = b.last_cmd_gc;
    b.wait_until(c + 16);
    let n = 2 * b.ckr as u64;
    // the first WCK edge exactly 20 ns (tCBTWCKPRE_static) after the entry MRW-2 R1 edge, or 1 ps earlier
    b.wck_shift = -(bad as i64);
    b.wck_plan = vec![(b.gc * n, 4)];
    b.idle(4);
    b.dq_extra = None;
    done(b)
}

pub fn s_tcaent(bad: bool) -> Vec<Rule> {
    let mut b = cbt_bench();
    b.mrw(16, 0x10);
    b.dq_extra = Some(0x80);
    let t_dq7 = b.t0;
    b.tick(false, 0, 0);
    // DQ7 is first seen at the first slot of that tick; the first CA pattern lands exactly tCAENT (250 ns) later, or 1 ps earlier
    b.t0 = t_dq7 + 250_000 - bad as u64;
    b.tick(true, 0x2a, 0x15);
    b.tick(false, 0, 0);
    done(b)
}

pub fn s_tcacd(bad: bool) -> Vec<Rule> {
    let mut b = cbt_bench();
    b.mrw(16, 0x10);
    b.dq_extra = Some(0x80);
    b.idle(201);
    b.cmd(Cmd::Nop);
    b.last_cmd_gc = b.gc - 1;
    let need = l(&b, "tCACD");
    b.cmd_at(b.last_cmd_gc + lo(need, bad), Cmd::Nop);
    b.tick(false, 0, 0);
    done(b)
}

fn cbt_exit(b: &mut Bench, wait_after_exit_ps: u64) {
    b.dq_extra = None;
    b.pins.dq = Bits::new(0, 0x7f);
    b.t0 += wait_after_exit_ps;
}

pub fn s_tdq7lwck(bad: bool) -> Vec<Rule> {
    let mut b = cbt_bench();
    b.mrw(16, 0x10);
    b.dq_extra = Some(0x80);
    b.idle(210);
    b.dq_extra = Some(0x00);
    let t_low = b.t0;
    b.tick(false, 0, 0);
    // DQ7 low is seen at the first slot of that tick; the MRW-2 R1 edge lands tDQ7LWCK later (max(5 ns, 12 nWCK) = 5 ns at 4:1)
    b.t0 = t_low + 5000 - bad as u64 - 1250;
    b.cmd(Cmd::Mrw1(16));
    b.cmd(Cmd::Mrw2(0x00));
    cbt_exit(&mut b, 0);
    done(b)
}

pub fn s_txcbt(bad: bool) -> Vec<Rule> {
    let mut b = cbt_bench();
    b.mrw(16, 0x10);
    b.dq_extra = Some(0x80);
    b.idle(210);
    b.dq_extra = Some(0x00);
    b.idle(8);
    b.cmd(Cmd::Mrw1(16));
    b.cmd(Cmd::Mrw2(0x00));
    let need = l(&b, "tXCBT");
    b.act_after(lo(need, bad), 1, 5);
    done(b)
}

pub fn s_wl_mode(bad: bool) -> Vec<Rule> {
    if bad {
        let mut b = base();
        go(&mut b);
        b.wck_on = false;
        b.poke(b.t0);
        b.mrw(18, 0x40);
        done(b)
    } else {
        let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::B16, 2);
        go(&mut b);
        b.wck_on = false;
        b.poke(b.t0);
        b.mrw(18, 0xc0);
        done(b)
    }
}

fn lvl_bench() -> Bench {
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, Org::B16, 2);
    go(&mut b);
    b.wck_on = false;
    b.pins.wck_t = Bits::known(0);
    b.pins.wck_c = Bits::known(3);
    b.poke(b.t0);
    b
}

pub fn s_twlmrd(bad: bool) -> Vec<Rule> {
    let mut b = lvl_bench();
    b.cmd(Cmd::Mrw1(18));
    b.cmd(Cmd::Mrw2(0xc0));
    let c = b.last_cmd_gc;
    b.wait_until(c + 12 - bad as u64);
    let n = 2 * b.ckr as u64;
    b.wck_plan = vec![(b.gc * n, 15)];
    done(b)
}

pub fn s_twcktggl(bad: bool) -> Vec<Rule> {
    let mut b = lvl_bench();
    b.mrw(18, 0xc0);
    let n = 2 * b.ckr as u64;
    b.wck_plan = vec![(b.gc * n, 15 + bad as u64)];
    done(b)
}

pub fn s_twck_int(bad: bool) -> Vec<Rule> {
    let mut b = lvl_bench();
    b.mrw(18, 0xc0);
    let n = 2 * b.ckr as u64;
    let s = b.gc * n;
    // 15 transitions, then the second burst 25 ns (tWCK_INT) after the last edge; one UI slot is tck / 4 = 625 ps
    let gap_slots = (l(&b, "tWCK_INT") * 1250 * n).div_ceil(1250);
    let second = s + 14 + gap_slots - bad as u64;
    b.wck_plan = vec![(s, 15), (second, 15)];
    done(b)
}

pub fn s_fifo_seq(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let n = if bad { 9 } else { 8 };
    for i in 0..n {
        b.cas(true, false, false);
        let gc = b.gc;
        b.cmd(Cmd::Wff);
        b.sched_write(gc, &pattern(i));
        b.idle(b.wl + 12);
    }
    done(b)
}

/// WS_state at the sync-off boundary of §7.2.2: a second write exactly at the end of the sync window, or one cycle later.
pub fn s_ws_state_edge(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    open2(&mut b, 1, 5);
    b.wr_after(2, 1, 0);
    let wr = b.last_cmd_gc;
    let (_, _, nmax) = bl_n(Org::Bg, 4, false, true);
    let end = wr + b.wl + nmax + 1; // + RD(tWCKPST / tCK) = 1 at 4:1
    b.wr_nocas_after(end + bad as u64 - b.last_cmd_gc, 5, 1);
    done(b)
}

/// WS_dup at the same boundary: a duplicated CAS(WS_WR) while the window is open, or one cycle after it closed.
pub fn s_ws_dup_edge(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    open2(&mut b, 1, 5);
    b.wr_after(2, 1, 0);
    let wr = b.last_cmd_gc;
    let (_, _, nmax) = bl_n(Org::Bg, 4, false, true);
    let end = wr + b.wl + nmax + 1;
    // CAS at `end` (alive) or `end + 1`, then the write one cycle later
    b.wait_until(end + (!bad) as u64);
    b.cas(true, false, false);
    let gc = b.gc;
    b.cmd(Cmd::Wr { bank: 5, c: 1, ap: false, bl32: false });
    b.sched_write(gc, &pattern(4));
    done(b)
}

/// tFC_Long: an FSP switch that changes MR19 (DVFSQ) takes the long switching time.
pub fn s_tfc_long(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.mrw(16, 0x01);
    b.mrw(19, 0x04);
    b.cmd(Cmd::Mrw1(16));
    b.cmd(Cmd::Mrw2(0b0000_0101));
    let need = l(&b, "tFC_Long");
    b.act_after(lo(need, bad), 1, 5);
    done(b)
}

/// tRTW in the WCK high frequency mode (MR18 OP[3]): the tWCK2DQO(max) term is the HF one.
pub fn s_trtw_hf(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.mrw(18, 0x08);
    open2(&mut b, 1, 5);
    b.rd_after(2, 1, 0);
    let rd = b.last_cmd_gc;
    let (_, nmin, _) = bl_n(Org::Bg, 4, false, false);
    let need = b.rl + nmin + l(&b, "tWCK2DQO_HF") - b.wl;
    b.wr_nocas_after(lo(need, bad) + rd - b.last_cmd_gc, 5, 1);
    done(b)
}
