// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Initialization, reset, power-down, self refresh, ZQ, mode register and unknown-value rules.

#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
use crate::common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;
use lpddr4::{Bits, Config};

fn g(limit: u64, bad: bool) -> u64 {
    limit - bad as u64
}

/// Clocks from a command stamp to a CKE edge such that the CKE edge (a quarter period before its clock edge) is `lim` ps after the stamp.
fn to_cke(b: &Bench, lim: i64) -> u64 {
    b.nck(lim + b.tck as i64 / 4)
}

fn fresh() -> Bench {
    Bench::new(3200, 8, 1)
}

// ---------------------------------------------------------------- initialization and reset
fn t_init1(bad: bool) -> Vec<Rule> {
    let mut b = fresh();
    let lim = b.dev.config().opts.t_init1_ps;
    b.power_up_with(&InitKnobs { reset_hi_ps: Some(lim - bad as u64), ..InitKnobs::default() });
    b.finish(5)
}

fn t_init2(bad: bool) -> Vec<Rule> {
    let mut b = fresh();
    let rh = b.dev.config().opts.t_init1_ps + 20_000;
    let low = b.lim("tINIT2") as u64 - bad as u64;
    b.power_up_with(&InitKnobs { cke_high_pulse: Some((1_000, rh - low)), ..InitKnobs::default() });
    b.finish(5)
}

fn t_init3(bad: bool) -> Vec<Rule> {
    let mut b = fresh();
    let lim = b.dev.config().opts.t_init3_ps;
    b.power_up_with(&InitKnobs { cke_after_reset_ps: Some(lim - bad as u64), ..InitKnobs::default() });
    b.finish(5)
}

fn t_init4(bad: bool) -> Vec<Rule> {
    let mut b = fresh();
    b.power_up_with(&InitKnobs { clk_cycles: if bad { 5 } else { 6 }, ..InitKnobs::default() });
    b.finish(5)
}

fn t_init5(bad: bool) -> Vec<Rule> {
    let mut b = fresh();
    let n = b.nck(b.lim("tINIT5") - b.tck as i64 / 4) - 4;
    b.power_up_with(&InitKnobs { t5_cycles: Some(g(n, bad)), ..InitKnobs::default() });
    b.mrw_wait(0, 1, 0);
    b.finish(5)
}

fn t_pw_reset(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.idle(5);
    b.set_cke(0, false);
    b.idle(40);
    let now = b.t;
    let low = b.lim("tPW_RESET") as u64 - bad as u64;
    b.put(now, 0, Pin::Reset, Bits::known(0), 0);
    b.put(now + low, 0, Pin::Reset, Bits::known(1), 0);
    b.idle(300);
    b.finish(5)
}

// ---------------------------------------------------------------- power-down
fn after_pre() -> (Bench, u64) {
    let mut b = ready();
    let s = b.cmd(0, &pre(0));
    (b, s)
}

fn t_cmdcke(bad: bool) -> Vec<Rule> {
    let (mut b, s) = after_pre();
    let n = to_cke(&b, b.lim("tCMDCKE"));
    b.idle_to(s + g(n, bad));
    b.pd(0, 20, None, 0);
    b.finish(40)
}

fn t_cke(bad: bool) -> Vec<Rule> {
    let (mut b, _) = after_pre();
    b.idle(10);
    let n = b.lim_ck("tCKE");
    b.pd(0, g(n, bad), None, 0);
    b.finish(40)
}

fn t_ckelck(bad: bool) -> Vec<Rule> {
    let (mut b, _) = after_pre();
    b.idle(10);
    let n = b.nck(b.lim("tCKELCK") - b.tck as i64 / 4) + 1;
    b.pd(0, 40, Some(g(n, bad)), 6);
    b.finish(40)
}

fn t_ckckeh(bad: bool) -> Vec<Rule> {
    let (mut b, _) = after_pre();
    b.idle(10);
    let n = to_cke(&b, b.lim("tCKCKEH"));
    b.pd(0, 40, Some(12), g(n, bad));
    b.finish(40)
}

fn t_ckelcs(bad: bool) -> Vec<Rule> {
    let (mut b, _) = after_pre();
    b.idle(10);
    b.set_cke(0, false);
    let n = b.lim_ck("tCKELCS");
    b.idle(g(n, bad));
    b.cycle([Some((true, 0)), None]);
    b.idle(30);
    b.set_cke(0, true);
    b.finish(40)
}

fn t_cscke(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.idle(10);
    // ACT-1 then an unrelated CS fall: the last CS change is the fall in the second cycle of the half command
    b.cmd(0, &act(0, 1)[..2]);
    let d = b.nck(b.lim("tCSCKE"));
    b.idle(g(d, bad) - 1);
    b.pd(0, 20, None, 0);
    b.finish(40)
}

fn t_csckeh(bad: bool) -> Vec<Rule> {
    let (mut b, _) = after_pre();
    b.idle(10);
    b.set_cke(0, false);
    b.idle(10);
    b.cycle([Some((true, 0)), None]);
    let d = b.nck(b.lim("tCSCKEH"));
    b.idle(g(d, bad));
    b.set_cke(0, true);
    b.finish(40)
}

fn t_ckehcs(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.cmd(0, &sre());
    b.idle(6);
    b.pd(0, 40, None, 0);
    let n = b.lim_ck("tCKEHCS");
    b.idle(g(n, bad));
    b.cmd(0, &srx());
    b.finish(20)
}

fn t_xp(bad: bool) -> Vec<Rule> {
    let (mut b, _) = after_pre();
    b.idle(10);
    b.pd(0, 20, None, 0);
    let m = b.now();
    let n = b.nck(b.lim("tXP") - b.tck as i64 / 4);
    b.cmd_at(0, &pre(1), m + g(n, bad));
    b.finish(20)
}

fn t_mrwckel(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
    let s = b.cmd(0, &mrw(1, band << 4));
    let n = to_cke(&b, b.lim("tMRWCKEL"));
    b.idle_to(s + g(n, bad));
    b.pd(0, 20, None, 0);
    b.finish(40)
}

fn t_zqcke(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mpc(MPC_ZQ_START));
    let n = to_cke(&b, b.lim("tZQCKE"));
    b.idle_to(s + g(n, bad));
    b.pd(0, 20, None, 0);
    b.finish(40)
}

fn pd_osc(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.cmd(0, &mpc(MPC_DQS_START));
    b.idle(30);
    if !bad {
        b.cmd(0, &mpc(MPC_DQS_STOP));
        b.idle(30);
    }
    b.pd(0, 20, None, 0);
    b.finish(60)
}

fn pd_vrcg(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mrw(13, 0x08));
    let n = if bad { 100 } else { b.nck(b.lim_max("tVRCG_ENABLE")) + 2 };
    b.idle_to(s + n);
    b.pd(0, 20, None, 0);
    b.finish(60)
}

fn pd_exit_then(f: fn(&mut Bench, u64), n: impl Fn(&Bench) -> u64, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.idle(10);
    b.pd(0, 20, None, 0);
    let m = b.now();
    let n = n(&b);
    let at = m + g(n, bad);
    f(&mut b, at);
    b.finish(200)
}

fn t_mrri(bad: bool) -> Vec<Rule> {
    pd_exit_then(
        |b, at| {
            b.cmd_at(0, &mrr(0), at);
        },
        |b| b.nck(b.lim("tXP") + b.lim("tRCD") + b.dev.timings().min_ps("tMRRI_add", b.tck as i64) - b.tck as i64 / 4),
        bad,
    )
}

fn t_mrri_mpc(bad: bool) -> Vec<Rule> {
    pd_exit_then(
        |b, at| {
            b.cmd_at(0, &mpc(MPC_RD_CAL), at);
        },
        |b| b.nck(b.lim("tXP") + b.lim("tRCD") + b.dev.timings().min_ps("tMRRI_add", b.tck as i64) - b.tck as i64 / 4),
        bad,
    )
}

fn t_mpcwr(bad: bool) -> Vec<Rule> {
    pd_exit_then(
        |b, at| {
            let w = b.cmd_at(0, &mpc(MPC_WR_FIFO), at);
            let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
            b.drive_write(0, w, &data, 0);
        },
        |b| b.nck(b.lim("tXP") + b.lim("tRCD") + b.dev.timings().min_ps("tMPCWR_add", b.tck as i64) - b.tck as i64 / 4),
        bad,
    )
}

fn pd_exit_cmd(bad: bool) -> Vec<Rule> {
    // see t_xp: used by tXP with the shadowing tCKEHCS
    t_xp(bad)
}

// ---------------------------------------------------------------- self refresh
fn sr_manual(esc: u64, low: u64, exit: u64) -> (Bench, u64, u64) {
    let mut b = ready();
    let s = b.cmd(0, &sre());
    b.idle_to(s + esc);
    b.pd(0, low, None, 0);
    b.idle(exit);
    let x = b.cmd(0, &srx());
    (b, s, x)
}

fn t_escke(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &sre());
    let n = to_cke(&b, b.lim("tESCKE"));
    b.idle_to(s + g(n, bad));
    b.pd(0, 40, None, 0);
    b.idle(12);
    b.cmd(0, &srx());
    b.finish(500)
}

fn t_sr(bad: bool) -> Vec<Rule> {
    // tSR is shadowed by tESCKE + tCKE + tCKEHCS (>= 16.75 ns > 15 ns): the negative variant violates those as well
    let (low, exit) = if bad { (8, 10) } else { (12, 12) };
    let (mut b, _, _) = sr_manual(4, low, exit);
    b.finish(500)
}

fn xsr_case(abort: bool, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if abort {
        b.mrw_wait(0, 4, 0x08);
    }
    let (_, x) = {
        let s = b.cmd(0, &sre());
        b.idle_to(s + 6);
        b.pd(0, 40, None, 0);
        b.idle(12);
        (s, b.cmd(0, &srx()))
    };
    let lim = if abort { b.lim("tRFCpb") + b.lim("tXSR_abort_add") } else { b.lim("tRFCab") + b.lim("tXSR_base") };
    let n = b.nck(lim);
    b.cmd_at(0, &act(0, 1), x + g(n, bad));
    b.finish(40)
}

fn t_xsr(bad: bool) -> Vec<Rule> {
    xsr_case(false, bad)
}

fn t_xsr_abort(bad: bool) -> Vec<Rule> {
    xsr_case(true, bad)
}

// ---------------------------------------------------------------- ZQ
fn t_zqcal(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mpc(MPC_ZQ_START));
    let n = b.lim_ck("tZQCAL");
    b.cmd_at(0, &mpc(MPC_ZQ_LATCH), s + g(n, bad));
    b.finish(100)
}

fn t_zqlat(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mpc(MPC_ZQ_START));
    let n = b.lim_ck("tZQCAL");
    let l = b.cmd_at(0, &mpc(MPC_ZQ_LATCH), s + n);
    let z = b.lim_ck("tZQLAT");
    b.cmd_at(0, &act(0, 1), l + g(z, bad));
    b.finish(100)
}

fn t_zqreset(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mrw(10, 1));
    let n = b.lim_ck("tZQRESET");
    b.cmd_at(0, &act(0, 1), s + g(n, bad));
    b.finish(100)
}

fn f_zq_pucal(bad: bool) -> Vec<Rule> {
    let mut b = ready2();
    if bad {
        // PU-CAL (MR3 OP0) differs between the channels
        b.mrw_wait(1, 3, 0x31 ^ 1);
    }
    b.cmd(0, &mpc(MPC_ZQ_START));
    b.finish(100)
}

/// §4.38.2 notes 1, 6, 8: a ZQCal Start to one channel is latched by a Latch on the other channel (bad: no Start on either channel).
fn f_zq_latch_other_channel(bad: bool) -> Vec<Rule> {
    let mut b = ready2();
    let s = if bad { b.now() } else { b.cmd(0, &mpc(MPC_ZQ_START)) };
    let n = b.lim_ck("tZQCAL");
    b.cmd_at(1, &mpc(MPC_ZQ_LATCH), s + n);
    b.finish(100)
}

// ---------------------------------------------------------------- mode registers
fn t_mrd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
    let s = b.cmd(0, &mrw(1, band << 4));
    let n = b.lim_ck("tMRD");
    b.cmd_at(0, &act(0, 1), s + g(n, bad));
    b.finish(100)
}

fn t_mrw(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
    let s = b.cmd(0, &mrw(1, band << 4));
    let n = b.lim_ck("tMRW");
    b.cmd_at(0, &mrw(1, band << 4), s + g(n, bad));
    b.finish(100)
}

fn t_mrr(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mrr(8));
    let n = b.lim_ck("tMRR");
    b.cmd_at(0, &mrr(8), s + g(n, bad));
    b.finish(100)
}

fn f_mr_reserved(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
    b.mrw_wait(0, 1, (band << 4) | if bad { 3 } else { 0 });
    b.finish(10)
}

fn f_mr_freq(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
    let rl = if bad { band - 1 } else { band };
    b.mrw_wait(0, 2, (rl << 3) | rl);
    let a = b.open(0, 1);
    let n = b.lim_ck("tRCD");
    b.cmd_at(0, &rd(0, 0, false, false), a + n);
    b.finish(100)
}

fn f_mr_dm(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.mrw_wait(0, 13, if bad { 0x20 } else { 0 });
    let a = b.open(0, 1);
    let n = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &mwr(0, 0, false), a + n);
    let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
    b.drive_write(0, w, &data, 0);
    b.finish(100)
}

/// FSP switch: set 1 VREF(CA) differs from set 0 by `step` (0 = same, 2 = two steps, 0x40 = range change).
fn fsp(name: &'static str, vref1: u32, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 12, vref1);
    let s = b.cmd(0, &mrw(13, 0xC0));
    let n = b.lim_ck(name);
    b.cmd_at(0, &act(0, 1), s + g(n, bad));
    b.finish(400)
}

fn t_fc_short(bad: bool) -> Vec<Rule> {
    fsp("tFC_Short", 0x4D, bad)
}
fn t_fc_middle(bad: bool) -> Vec<Rule> {
    fsp("tFC_Middle", 0x4F, bad)
}
fn t_fc_long(bad: bool) -> Vec<Rule> {
    fsp("tFC_Long", 0x0D, bad)
}

fn t_ckfspe(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mrw(13, 0x80));
    let n = b.lim_ck("tCKFSPE");
    b.idle_to(s + g(n, bad) - 1);
    b.set_tck(938);
    b.idle(400);
    b.finish(10)
}

fn t_ckfspx(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.idle(10);
    b.set_tck(938);
    b.idle(1);
    let t_chg = b.t;
    let n = b.nck(b.dev.timings().min_ps("tCKFSPX", 938));
    // the command's last edge is `n` periods after the first edge of the new period
    let _ = t_chg;
    let at = b.now() + g(n, bad);
    b.cmd_at(0, &pre(0), at);
    b.finish(10)
}

fn t_vrcg_en(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mrw(13, 0x08));
    let n = b.nck(b.lim_max("tVRCG_ENABLE"));
    b.cmd_at(0, &act(0, 1), s + g(n, bad));
    b.finish(100)
}

fn t_vrcg_dis(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = b.cmd(0, &mrw(13, 0x08));
    b.idle_to(s + b.nck(b.lim_max("tVRCG_ENABLE")) + 2);
    let s = b.cmd(0, &mrw(13, 0x00));
    let n = b.nck(b.lim_max("tVRCG_DISABLE"));
    b.cmd_at(0, &act(0, 1), s + g(n, bad));
    b.finish(100)
}

// ---------------------------------------------------------------- unknown values
fn f_x_cmd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        b.cycle_pins(0, Bits::known(1), Bits::new(0, 0b11));
    } else {
        b.cycle_pins(0, Bits::known(0), Bits::new(0, 0b11));
    }
    b.finish(10)
}

fn f_x_clock(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.idle(4);
    if bad {
        let t = b.t - b.tck / 2 + 50;
        b.put(t, 0, Pin::Ck, Bits::x(1), 0);
        b.put(t + 100, 0, Pin::Ck, Bits::known(0), 0);
    }
    b.idle(4);
    b.finish(10)
}

fn f_x_data(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let n = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &wr(0, 0, false, false), a + n);
    let lat = b.latencies(0);
    let first = (b.edge(w) + (lat.wl as u64 + 1) * b.tck) as i64;
    let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
    b.drive_write_x(0, first, &data, if bad { Some(5) } else { None });
    b.finish(100)
}

pub fn cases() -> Vec<Case> {
    let _ = (pd_exit_cmd as fn(bool) -> Vec<Rule>, Config::new as fn(u32, u32, usize, i64) -> _);
    vec![
        case(tINIT1, "RESET_n low time", &["tINIT1"], &[tINIT1], t_init1),
        case(tINIT2, "CKE low before RESET_n rises", &["tINIT2"], &[tINIT2], t_init2),
        case(tINIT3, "CKE low after RESET_n rises", &["tINIT3"], &[tINIT3], t_init3),
        case(tINIT4, "clock before CKE high", &["tINIT4"], &[tINIT4], t_init4),
        case(tINIT5, "CKE high to first MRW", &["tINIT5"], &[tINIT5], t_init5),
        case(tPW_RESET, "reset pulse", &["tPW_RESET"], &[tPW_RESET], t_pw_reset),
        case(tCMDCKE, "command to CKE low", &["tCMDCKE"], &[tCMDCKE], t_cmdcke),
        case(tCKE, "CKE low pulse", &["tCKE"], &[tCKE], t_cke),
        case(tCKELCK, "clock stops after CKE low", &["tCKELCK"], &[tCKELCK], t_ckelck),
        case(tCKCKEH, "clock restarts before CKE high", &["tCKCKEH"], &[tCKCKEH], t_ckckeh),
        case(tCKELCS, "CS changes after CKE low", &["tCKELCS"], &[tCKELCS], t_ckelcs),
        case_b(tCSCKE, "CS fall before CKE low (only reachable inside a command: cmd_seq fires with it)", &["tCSCKE"], &[cmd_seq], &[cmd_seq, tCSCKE], t_cscke),
        case(tCSCKEH, "CS changes before CKE high", &["tCSCKEH"], &[tCSCKEH], t_csckeh),
        case(tCKEHCS, "CS changes after CKE high (self refresh exit)", &["tCKEHCS"], &[tCKEHCS], t_ckehcs),
        case_b(tXP, "first command after power-down exit (tCKEHCS shadows the first command's CS)", &["tXP"], &[tCKEHCS], &[tCKEHCS, tXP], t_xp),
        case(tMRWCKEL, "MRW to CKE low", &["tMRWCKEL"], &[tMRWCKEL], t_mrwckel),
        case(tZQCKE, "ZQCal Start to CKE low", &["tZQCKE"], &[tCMDCKE, tZQCKE], t_zqcke),
        case(pd_illegal, "CKE low while the DQS oscillator runs", &[], &[pd_illegal], pd_osc),
        case(pd_illegal, "CKE low during VRCG", &[], &[pd_illegal], pd_vrcg),
        case(tMRRI, "MRR after power-down exit", &["tMRRI_add"], &[tMRRI], t_mrri),
        case(tMRRI, "MPC RD DQ calibration after power-down exit", &[], &[tMRRI], t_mrri_mpc),
        case(tMPCWR, "MPC WR FIFO after power-down exit", &["tMPCWR_add"], &[tMPCWR], t_mpcwr),
        case(tESCKE, "SRE to CKE low (tCMDCKE has the same limit)", &["tESCKE"], &[tCMDCKE, tESCKE], t_escke),
        case_b(tSR, "self refresh duration (shadowed by tESCKE, tCKE and tCKEHCS)", &["tSR"], &[], &[tSR, tCKE, tCKEHCS], t_sr),
        case(tXSR, "SRX to ACT", &["tXSR_base"], &[tXSR], t_xsr),
        case(tXSR_abort, "SRX to ACT after self refresh abort", &["tXSR_abort_add"], &[tXSR_abort], t_xsr_abort),
        case(tZQCAL, "ZQCal Start to Latch", &["tZQCAL"], &[tZQCAL], t_zqcal),
        case(tZQLAT, "ZQCal Latch to command", &["tZQLAT"], &[tZQLAT], t_zqlat),
        case(tZQRESET, "ZQ reset to command", &["tZQRESET"], &[tZQRESET], t_zqreset),
        case(zq_pucal, "different PU-CAL on the two channels", &[], &[zq_pucal], f_zq_pucal),
        case(state, "ZQCal Latch on the channel that issued no Start", &[], &[state], f_zq_latch_other_channel),
        case(tMRD, "MRW to command", &["tMRD"], &[tMRD], t_mrd),
        case(tMRW, "MRW to MRW", &["tMRW"], &[tMRW], t_mrw),
        case(tMRR, "MRR to MRR", &["tMRR"], &[tMRR], t_mrr),
        case(mr_reserved, "MR1 OP[1:0] = 11", &[], &[mr_reserved], f_mr_reserved),
        case(mr_freq, "RL code of another clock band", &[], &[mr_freq], f_mr_freq),
        case(mr_dm, "MWR with the data mask disabled", &[], &[mr_dm], f_mr_dm),
        case(tFC, "FSP switch, same VREF(CA)", &["tFC_Short"], &[tFC], t_fc_short),
        case(tFC, "FSP switch, two VREF(CA) steps", &["tFC_Middle"], &[tFC], t_fc_middle),
        case(tFC, "FSP switch, VREF(CA) range change", &["tFC_Long"], &[tFC], t_fc_long),
        case(tCKFSPE, "clock change after the FSP switch", &["tCKFSPE"], &[tCKFSPE], t_ckfspe),
        case(tCKFSPX, "command after a clock change", &["tCKFSPX"], &[tCKFSPX], t_ckfspx),
        case(tVRCG, "VRCG enable", &["tVRCG_ENABLE"], &[tVRCG], t_vrcg_en),
        case(tVRCG, "VRCG disable", &["tVRCG_DISABLE"], &[tVRCG], t_vrcg_dis),
        case(x_cmd, "unknown CA with CS high", &[], &[x_cmd], f_x_cmd),
        case(x_clock, "unknown CK_t", &[], &[x_clock], f_x_clock),
        case(x_data, "unknown write DQ", &[], &[x_data], f_x_data),
    ]
}

