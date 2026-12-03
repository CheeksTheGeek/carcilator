// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::int_plus_one, clippy::manual_is_multiple_of, clippy::too_many_arguments, clippy::collapsible_if, clippy::identity_op, clippy::assign_op_pattern, clippy::unnecessary_cast)]
//! CHK-LPDDR5: for every rule of the registry a scenario builder `f(bad)`: with `bad = true` the scenario violates exactly that rule by one step,
//! with `bad = false` it sits exactly at the limit and reports nothing. The gate at the bottom fails when a rule of `Rule::ALL` has no scenario and
//! is not in the explicit gap list. Limits are taken from `Timings::pristine` (the unmutated values), so a mutated checker fails here.

mod chkb;
mod common;
use common::*;
use lpddr5::command::{CasOps, Cmd};
use lpddr5::generated::{MR1_WL, SYNC_WR};
use lpddr5::timing::{bl_n, Options};
use lpddr5::{CheckMode, Config, Kind, Org, Rule, Width};

pub type Scn = fn(bool) -> Vec<Rule>;

fn base() -> Bench {
    Bench::new(Kind::L5, Width::X16, 1250, Org::Bg, 4)
}

fn base_rfm() -> Bench {
    let mut c = Config::new(Kind::L5, Width::X16, 16, 1250, 6400).unwrap();
    c.options = Options { check: CheckMode::Report, init_div: 1000, rfm: Some((8, 0)), ..Options::default() };
    Bench::with_cfg(c, Org::Bg, 4)
}

fn l(b: &Bench, n: &str) -> u64 {
    let v = b.dev.timings().pristine(n);
    assert!(b.dev.timings().has(n), "no timing {n}");
    v
}

/// A minimum limit: the violating variant is one below.
fn lo(limit: u64, bad: bool) -> u64 {
    limit - bad as u64
}

fn done(mut b: Bench) -> Vec<Rule> {
    b.idle(40);
    b.viol_set()
}

fn go(b: &mut Bench) {
    b.idle(20);
    b.clear();
}

// ------------------------------------------------------------------ bank timing
fn s_trcd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    let g = lo(l(&b, "tRCD"), bad);
    b.rd_after(g, 1, 0);
    done(b)
}

fn s_trcd_wr(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    let g = lo(l(&b, "tRCD_WR"), bad);
    b.wr_after(g, 1, 0);
    done(b)
}

fn s_trppb(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRAS"));
    b.pre(Some(1));
    let g = lo(l(&b, "tRPpb"), bad);
    b.act_after(g, 1, 6);
    done(b)
}

fn s_trpab(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRAS"));
    b.pre(None);
    let g = lo(l(&b, "tRPab"), bad);
    b.act_after(g, 1, 6);
    done(b)
}

fn s_tras(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    // ACT-1 is one cycle before the last command
    let g = lo(l(&b, "tRAS"), bad) - 1;
    b.cmd_after(g, Cmd::Pre { bank: Some(1) });
    done(b)
}

fn refab(b: &mut Bench) {
    b.cmd(Cmd::Ref { bank: None });
    b.idle(l(b, "tRFCab") + 2);
}

fn s_tras_max(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    // refresh credit so that the open row (9 tREFI) is the only thing that can fail
    refab(&mut b);
    refab(&mut b);
    b.clear();
    b.act(1, 5);
    let tmax = b.dev.tras_max_pristine();
    let g = tmax + bad as u64 - 1;
    b.cmd_after(g, Cmd::Pre { bank: Some(1) });
    done(b)
}

fn s_trrd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    let a0 = b.gc;
    b.cmd_at(a0, Cmd::Act1 { bank: 1, row_hi: 0 });
    b.cmd(Cmd::Act2 { row_lo: 3 });
    let g = lo(l(&b, "tRRD"), bad);
    b.cmd_at(a0 + g, Cmd::Act1 { bank: 5, row_hi: 0 });
    b.cmd(Cmd::Act2 { row_lo: 3 });
    done(b)
}

fn s_tfaw(bad: bool) -> Vec<Rule> {
    // four activates, the fifth event is a per-bank refresh (it counts in the window, §7.3.1.1)
    let mut b = base();
    go(&mut b);
    let a0 = b.gc;
    let rrd = l(&b, "tRRD");
    for i in 0..4u64 {
        b.cmd_at(a0 + i * rrd, Cmd::Act1 { bank: i as u8, row_hi: 0 });
        b.cmd(Cmd::Act2 { row_lo: 3 });
    }
    let g = lo(l(&b, "tFAW"), bad);
    assert!(g >= 3 * rrd + rrd - 1);
    b.cmd_at(a0 + g, Cmd::Ref { bank: Some(7) });
    done(b)
}

fn open2(b: &mut Bench, b1: u8, b2: u8) {
    b.act(b1, 5);
    b.idle(20);
    b.act(b2, 6);
    b.idle(l(b, "tRCD") + 4);
    b.clear();
}

fn s_twr(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRAS") + 2);
    b.clear();
    b.wr_after(2, 1, 0);
    let wr = b.last_cmd_gc;
    let (_, nmin, _) = bl_n(Org::Bg, 4, false, true);
    let need = b.wl + nmin + 1 + l(&b, "tWR");
    b.cmd_at(wr + lo(need, bad), Cmd::Pre { bank: Some(1) });
    done(b)
}

fn s_trbtp(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRAS") + 2);
    b.clear();
    b.rd_after(2, 1, 0);
    let rd = b.last_cmd_gc;
    let (_, nmin, _) = bl_n(Org::Bg, 4, false, true);
    let need = nmin + l(&b, "tRBTP");
    b.cmd_at(rd + lo(need, bad), Cmd::Pre { bank: Some(1) });
    done(b)
}

fn wtr(b2: u8, name: &str, bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    open2(&mut b, 1, b2);
    b.wr_after(2, 1, 0);
    let wr = b.last_cmd_gc;
    let same = b2 >> 2 == 0;
    let (_, nmin, nmax) = bl_n(Org::Bg, 4, false, same);
    let bl = if same { nmax } else { nmin };
    let need = b.wl + bl + l(&b, name);
    // CAS(WS_RD) + RD: the RD lands at wr + need (-1)
    b.rd_after(lo(need, bad) + wr - b.last_cmd_gc, b2, 0);
    done(b)
}

fn s_twtr_l(bad: bool) -> Vec<Rule> {
    wtr(2, "tWTR_L", bad)
}

fn s_twtr_s(bad: bool) -> Vec<Rule> {
    wtr(5, "tWTR_S", bad)
}

fn s_twtr(bad: bool) -> Vec<Rule> {
    let mut b = Bench::new(Kind::L5, Width::X16, 2500, Org::B16, 4);
    go(&mut b);
    open2(&mut b, 1, 2);
    b.wr_after(2, 1, 0);
    let wr = b.last_cmd_gc;
    let (n, _, _) = bl_n(Org::B16, 4, false, false);
    let need = b.wl + n + l(&b, "tWTR");
    b.rd_after(lo(need, bad) + wr - b.last_cmd_gc, 2, 0);
    done(b)
}

fn s_tppd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.pre(Some(1));
    b.cmd_after(lo(l(&b, "tPPD"), bad), Cmd::Pre { bank: Some(2) });
    done(b)
}

fn s_tccd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    open2(&mut b, 1, 5);
    b.rd_after(2, 1, 0);
    let (n, _, _) = bl_n(Org::Bg, 4, false, false);
    b.rd_nocas_after(lo(n, bad), 5, 1);
    done(b)
}

fn s_tccdmw(bad: bool) -> Vec<Rule> {
    // WR followed by MWR to a bank of another bank group: BL/n (the sync of the WR is still valid, no CAS)
    let mut b = base();
    go(&mut b);
    open2(&mut b, 1, 5);
    b.wr_after(2, 1, 0);
    let (n, _, _) = bl_n(Org::Bg, 4, false, false);
    b.mwr_nocas_after(lo(n, bad), 5, 1);
    done(b)
}

fn s_trtw(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    open2(&mut b, 1, 5);
    b.rd_after(2, 1, 0);
    let rd = b.last_cmd_gc;
    let (_, nmin, _) = bl_n(Org::Bg, 4, false, false);
    let need = b.rl + nmin + l(&b, "tWCK2DQO_LF") - b.wl;
    b.wr_nocas_after(lo(need, bad) + rd - b.last_cmd_gc, 5, 1);
    done(b)
}

fn s_act_seq(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Act1 { bank: 1, row_hi: 0 });
    b.cmd_after(8 + bad as u64, Cmd::Act2 { row_lo: 3 });
    done(b)
}

// ------------------------------------------------------------------ refresh
fn s_trfcab(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Ref { bank: None });
    let g = lo(l(&b, "tRFCab"), bad);
    b.act_after(g, 1, 5);
    done(b)
}

fn s_trfcpb(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Ref { bank: Some(3) });
    let g = lo(l(&b, "tRFCpb"), bad);
    b.act_after(g, 3, 5);
    done(b)
}

fn s_tpbr2pbr(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Ref { bank: Some(3) });
    b.cmd_after(lo(l(&b, "tpbR2pbR"), bad), Cmd::Ref { bank: Some(4) });
    done(b)
}

fn s_tpbr2act(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Ref { bank: Some(7) });
    let g = lo(l(&b, "tpbR2act"), bad);
    b.act_after(g, 0, 5);
    done(b)
}

fn s_trfmab(bad: bool) -> Vec<Rule> {
    let mut b = base_rfm();
    go(&mut b);
    b.cmd(Cmd::Rfm { bank: None, sb0: false });
    let g = lo(l(&b, "tRFMab"), bad);
    b.act_after(g, 1, 5);
    done(b)
}

fn s_trfmpb(bad: bool) -> Vec<Rule> {
    let mut b = base_rfm();
    go(&mut b);
    b.cmd(Cmd::Rfm { bank: Some(3), sb0: false });
    let g = lo(l(&b, "tRFMpb"), bad);
    b.act_after(g, 3, 5);
    done(b)
}

fn s_ref_state(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    if bad {
        b.act(1, 5);
        b.idle(2);
        b.cmd(Cmd::Ref { bank: None });
    } else {
        b.cmd(Cmd::Ref { bank: None });
    }
    done(b)
}

fn s_raammt(bad: bool) -> Vec<Rule> {
    let mut b = base_rfm();
    go(&mut b);
    let n = if bad { 17 } else { 16 };
    for _ in 0..n {
        b.act(1, 5);
        b.idle(l(&b, "tRAS") + 1);
        b.pre(Some(1));
        b.idle(l(&b, "tRPpb") + 1);
    }
    done(b)
}

fn s_ref_postpone(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    // 8 postponed + the one due: the first violation is the rising edge at ref_start + 73 x tREFI / 8; tick right up to it
    let unit_ps = 3_906_000u64 / 8;
    let boundary = b.dev.ref_start_ps() + 73 * unit_ps;
    while b.t0 < boundary {
        b.idle(1);
    }
    if bad {
        b.idle(1);
    }
    b.viol_set()
}

fn s_state(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    if !bad {
        b.act(1, 5);
        b.idle(l(&b, "tRCD") + 2);
    }
    b.rd_after(2, 1, 0);
    done(b)
}

// ------------------------------------------------------------------ command legality
fn s_cmd_illegal(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    if bad {
        b.tick(true, 0x10, 0);
    } else {
        b.tick(true, 0x00, 0);
    }
    done(b)
}

fn s_cmd_rfu(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    // CAS(WS_WR | WS_RD) is not a Table 202 combination; CAS(WS_FS) is
    b.cmd(Cmd::Cas(CasOps { ws_wr: bad, ws_rd: bad, ws_fs: !bad, dc: 0, wrx: false, wxsa: false, wxsb_b3: false }));
    if bad {
        // the decoder rejects it before it reaches the device state
    }
    done(b)
}

fn s_x_cmd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    if bad {
        b.ca_unk = 0b100;
    }
    b.cmd(Cmd::Pre { bank: Some(1) });
    done(b)
}

fn s_x_data(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    b.cas(true, false, false);
    let gc = b.gc;
    b.cmd(Cmd::Wr { bank: 1, c: 0, ap: false, bl32: false });
    let d = pattern(3);
    if bad {
        // one UI with an undriven bit: schedule X by driving nothing at UI 5 (the bench's idle drive is X)
        b.sched_write(gc, &d);
        let n = 2 * b.ckr as u64;
        b.wdata.remove(&((gc + b.wl) * n + 5));
    } else {
        b.sched_write(gc, &d);
    }
    done(b)
}

fn s_mrw_seq(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mrw1(12));
    if bad {
        b.idle(1);
    }
    b.cmd(Cmd::Mrw2(0x50));
    done(b)
}

fn s_mr_reserved(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    // MR1 OP[2:0] are RFU; WL code is kept
    let wlcode = b.dev.mode_registers().get(1);
    b.mrw(1, wlcode | bad as u8);
    done(b)
}

fn s_mr_latency(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    if bad {
        // a legal code of Table 63 that is not the write latency of the band at this rate
        let rate = lpddr5::timing::rate_mbps(1250, 4);
        let wl = SYNC_WR.iter().find(|r| r.0 == 4 && rate >= r.1 && rate <= r.2).map(|r| r.3).unwrap();
        let other = MR1_WL.iter().find(|r| r.0 == 4 && r.2 != wl && r.3 != wl).map(|r| r.1).unwrap();
        b.mrw(1, other << 4);
    }
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    // any read triggers the band check once per mode
    b.rd_after(2, 1, 0);
    b.viol_set()
}

fn s_mr_combination(bad: bool) -> Vec<Rule> {
    // 16B mode is limited to 3200 Mbps; at 6400 Mbps it does not exist (Tables 12 / 13). BG mode does.
    let mut b = Bench::new(Kind::L5, Width::X16, 1250, if bad { Org::B16 } else { Org::Bg }, 4);
    b.clear();
    b.act(1, 5);
    b.idle(l(&b, "tRCD") + 2);
    b.clear();
    b.rd_after(2, 1, 0);
    done(b)
}

fn s_tmrw(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mrw1(12));
    b.cmd(Cmd::Mrw2(0x50));
    b.act_after(lo(l(&b, "tMRW"), bad), 1, 5);
    done(b)
}

fn s_tmrd(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cmd(Cmd::Mrw1(12));
    b.cmd(Cmd::Mrw2(0x50));
    let last = b.last_cmd_gc;
    b.cmd_at(last + lo(l(&b, "tMRD"), bad), Cmd::Mrw1(12));
    b.cmd(Cmd::Mrw2(0x50));
    done(b)
}

fn s_tmrr(bad: bool) -> Vec<Rule> {
    let mut b = base();
    go(&mut b);
    b.cas(false, true, false);
    b.cmd(Cmd::Mrr(8));
    b.act_after(lo(l(&b, "tMRR"), bad), 1, 5);
    done(b)
}

pub type Entry = (Rule, Scn, &'static [Rule], &'static [Rule]);

pub fn registry() -> Vec<Entry> {
    use chkb::*;
    let n: &'static [Rule] = &[];
    vec![
        (Rule::tRCD, s_trcd, n, n),
        (Rule::tRCD_WR, s_trcd_wr, n, n),
        (Rule::tRPpb, s_trppb, n, n),
        (Rule::tRPab, s_trpab, n, n),
        (Rule::tRAS, s_tras, n, n),
        (Rule::tRAS_max, s_tras_max, n, n),
        (Rule::tRRD, s_trrd, n, n),
        (Rule::tFAW, s_tfaw, n, n),
        (Rule::tWR, s_twr, n, n),
        (Rule::tRBTP, s_trbtp, n, n),
        (Rule::tWTR_L, s_twtr_l, n, n),
        (Rule::tWTR_S, s_twtr_s, n, n),
        (Rule::tWTR, s_twtr, n, n),
        (Rule::tPPD, s_tppd, n, n),
        (Rule::tCCD, s_tccd, n, n),
        (Rule::tCCDMW, s_tccdmw, n, n),
        (Rule::tRTW, s_trtw, n, n),
        (Rule::ACT_seq, s_act_seq, n, n),
        (Rule::tRFCab, s_trfcab, n, n),
        (Rule::tRFCpb, s_trfcpb, n, n),
        (Rule::tpbR2pbR, s_tpbr2pbr, n, n),
        (Rule::tpbR2act, s_tpbr2act, n, n),
        (Rule::tRFMab, s_trfmab, n, n),
        (Rule::tRFMpb, s_trfmpb, n, n),
        (Rule::REF_state, s_ref_state, n, n),
        (Rule::RFM_RAAMMT, s_raammt, n, n),
        (Rule::tREFI_postpone, s_ref_postpone, n, n),
        (Rule::STATE, s_state, n, n),
        (Rule::CMD_illegal, s_cmd_illegal, n, n),
        (Rule::CMD_RFU, s_cmd_rfu, n, n),
        (Rule::X_cmd, s_x_cmd, n, n),
        (Rule::X_data, s_x_data, n, n),
        (Rule::MRW_seq, s_mrw_seq, n, n),
        (Rule::MR_reserved, s_mr_reserved, n, n),
        (Rule::MR_latency, s_mr_latency, n, n),
        (Rule::MR_combination, s_mr_combination, n, n),
        (Rule::tMRW, s_tmrw, n, n),
        (Rule::tMRD, s_tmrd, n, n),
        (Rule::tMRR, s_tmrr, n, n),
        (Rule::tINIT1, s_tinit1, n, n),
        (Rule::tINIT2, s_tinit2, n, n),
        (Rule::tINIT3, s_tinit3, n, n),
        (Rule::tINIT4, s_tinit4, n, n),
        (Rule::tINIT5, s_tinit5, n, n),
        (Rule::INIT_cmd, s_init_cmd, n, n),
        (Rule::tPW_RESET, s_tpw_reset, n, n),
        (Rule::tCK_avg, s_tck_avg, n, n),
        (Rule::tCH_abs, s_tch, n, n),
        (Rule::tCL_abs, s_tcl, n, n),
        (Rule::WS_next, s_ws_next, n, n),
        (Rule::WS_state, s_ws_state, n, n),
        (Rule::WS_dup, s_ws_dup, n, n),
        (Rule::WCK_toggle, s_wck_toggle, n, n),
        (Rule::tWCKSTOP, s_twckstop, n, n),
        (Rule::tFC, s_tfc_long, n, n),
        (Rule::tRTW, s_trtw_hf, n, n),
        (Rule::WS_state, s_ws_state_edge, n, n),
        (Rule::WS_dup, s_ws_dup_edge, n, n),
        (Rule::tCMDPD, s_cmdpd, n, n),
        (Rule::tCSPD, s_cspd, n, n),
        (Rule::tCSH, s_csh, n, n),
        (Rule::tCSL, s_csl, n, n),
        (Rule::tXP, s_txp, n, n),
        (Rule::PM_state, s_pm_state, n, n),
        (Rule::tMRWPD, s_tmrwpd, n, n),
        (Rule::tZQPD, s_tzqpd, &[Rule::tCMDPD], n),
        (Rule::tOSCPD, s_toscpd, n, n),
        (Rule::tESPD, s_tespd, n, n),
        (Rule::tSRECK, s_tsreck, n, n),
        (Rule::tCKSSR, s_tckssr, n, n),
        (Rule::tCSLCK, s_tcslck, n, n),
        (Rule::tCKCSH, s_tckcsh, n, n),
        (Rule::tCKCSH, s_tckcsh_stopped, n, n),
        (Rule::tSR, s_tsr, n, n),
        (Rule::tXSR, s_txsr, n, n),
        (Rule::SRX_ref, s_srx_ref, n, n),
        (Rule::tPDN, s_tpdn, &[Rule::tPDN_DSM], &[Rule::tPDN_DSM]),
        (Rule::tPDN_DSM, s_tpdn_dsm, n, n),
        (Rule::tXDSM_XP, s_txdsm_xp, n, n),
        (Rule::tXSR_DSM, s_txsr_dsm, n, n),
        (Rule::tMRRI, s_tmrri, n, n),
        (Rule::tZQCAL, s_tzqcal, n, n),
        (Rule::tZQLAT, s_tzqlat, n, n),
        (Rule::tZQRESET, s_tzqreset, n, n),
        (Rule::ZQ_seq, s_zq_seq, n, n),
        (Rule::tFC, s_tfc, n, n),
        (Rule::CBT_mode, s_cbt_mode, n, n),
        (Rule::tCBTWCKPRE_static, s_tcbtwckpre, n, n),
        (Rule::tCAENT, s_tcaent, n, n),
        (Rule::tCACD, s_tcacd, n, n),
        (Rule::WCKSUS_mode, s_wcksus_mode, n, n),
        (Rule::WCKSUS_sync, s_wcksus_sync_data, n, n),
        (Rule::WCKSUS_sync, s_wcksus_sync_fs, n, n),
        (Rule::tWCKSUS, s_twcksus, n, n),
        (Rule::tWCKSUS, s_twcksus_cas, n, n),
        (Rule::WCKSUS_seq, s_wcksus_seq, n, n),
        (Rule::WDC_mode, s_wdc_mode, n, n),
        (Rule::WRX_mode, s_wrx_mode, n, n),
        (Rule::WRX_mode, s_wrx_steer, n, n),
        (Rule::DC_seq, s_dc_seq, n, n),
        (Rule::tDQ72DQ, s_tdq72dq, n, n),
        (Rule::tDStrain, s_tdstrain, n, n),
        (Rule::tDHtrain, s_tdhtrain_dq, n, n),
        (Rule::tDHtrain, s_tdhtrain_dmi, n, n),
        (Rule::tCBTRTW, s_tcbtrtw, n, n),
        (Rule::tVREFCA, s_tvrefca, n, n),
        (Rule::tVREFCA, s_tvrefca_short, n, n),
        (Rule::tCA2DMIL, s_tca2dmil, n, n),
        (Rule::CBT_mode, s_cbt2_vref_first, n, n),
        (Rule::tDQ7LWCK, s_tdq7lwck, n, n),
        (Rule::tXCBT, s_txcbt, n, n),
        (Rule::WL_mode, s_wl_mode, n, n),
        (Rule::tWLMRD, s_twlmrd, n, n),
        (Rule::tWCKTGGL, s_twcktggl, n, n),
        (Rule::tWCK_INT, s_twck_int, n, n),
        (Rule::FIFO_seq, s_fifo_seq, n, n),
    ]
}

#[test]
fn every_registered_rule_negative_and_at_limit() {
    let mut fails = vec![];
    let mut n = 0;
    for (rule, f, also, also_ok) in registry() {
        let bad = f(true);
        let ok = f(false);
        n += 1;
        let mut want = vec![rule];
        want.extend_from_slice(also);
        want.sort();
        if bad != want {
            fails.push(format!("{}: violating variant reported {:?}", rule.name(), bad.iter().map(|r| r.name()).collect::<Vec<_>>()));
        }
        let mut want_ok = also_ok.to_vec();
        want_ok.sort();
        if ok != want_ok {
            fails.push(format!("{}: at-limit variant reported {:?}", rule.name(), ok.iter().map(|r| r.name()).collect::<Vec<_>>()));
        }
    }
    println!("chk: {n} rules, negative + at-limit each");
    assert!(fails.is_empty(), "{:#?}", fails);
}

/// Rules whose negative / at-limit scenario is not written (each with the reason). The gate fails when a rule is in neither list.
const GAPS: &[(Rule, &str)] = &[];

#[test]
fn every_rule_has_a_scenario_or_a_documented_gap() {
    let reg: Vec<Rule> = registry().iter().map(|e| e.0).collect();
    let mut missing = vec![];
    for r in Rule::ALL {
        let gap = GAPS.iter().any(|g| g.0 == *r);
        if !reg.contains(r) && !gap {
            missing.push(r.name());
        }
        assert!(!(reg.contains(r) && gap), "{} is both covered and a gap", r.name());
    }
    println!("chk gate: {} rules, {} covered, {} documented gaps", Rule::ALL.len(), reg.len(), GAPS.len());
    assert!(missing.is_empty(), "rules without a scenario: {missing:?}");
}

#[test]
fn zq_latch_in_background_mode_needs_no_start() {
    let v = chkb::s_zq_background_latch();
    assert!(v.is_empty(), "violations: {v:?}");
}
