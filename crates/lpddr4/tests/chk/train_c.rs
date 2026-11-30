// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training and calibration rules: command bus training, write leveling, DQS oscillator, MPC read/write training commands.

#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
use crate::common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;
use lpddr4::Bits;

fn g(limit: u64, bad: bool) -> u64 {
    limit - bad as u64
}

fn band(b: &Bench) -> u32 {
    lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32
}

/// Drive DQS_t[0] low / DQS_c[0] high from `at` on.
fn dqs_static(b: &mut Bench, at: u64) {
    b.put(at, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(at, 0, Pin::DqsC, Bits::known(1), 1);
}

/// MRW MR13 OP0, DQS static `lead` ps before CKE low, CKE low. Returns the time CKE goes low.
fn cbt_enter(b: &mut Bench, lead: u64) -> u64 {
    let s = b.cmd(0, &mrw(13, 0x01));
    b.idle_to(s + 40);
    let t_cke = b.t - b.tck / 4;
    dqs_static(b, t_cke - lead);
    b.set_cke(0, false);
    b.idle(1);
    t_cke
}

/// DQ[6:0] = `code` from `setup` ps before the DQS_t rising edge at `t`; released `hold` ps after it.
fn vref_pulse(b: &mut Bench, t: u64, code: u32, setup: u64, hold: u64) {
    b.put(t - setup, 0, Pin::Dq, Bits::known(code), 0x7F);
    b.put(t, 0, Pin::DqsT, Bits::known(1), 1);
    b.put(t + 300, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(t + hold, 0, Pin::Dq, Bits::x(16), 0);
}

fn cs_pulse(b: &mut Bench) -> u64 {
    let p = b.cyc;
    b.cycle([Some((true, 0b101010)), None]);
    p
}

fn t_caent(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let tc = cbt_enter(&mut b, 20_000);
    let t = tc + b.lim("tCAENT") as u64 - bad as u64;
    vref_pulse(&mut b, t, 0x4E, 5000, 6000);
    b.idle_until_ps(t + 10_000);
    b.finish(2)
}

fn dtrain(setup: bool, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let tc = cbt_enter(&mut b, 20_000);
    let t = tc + 300_000;
    let lim = b.lim("tDStrain") as u64;
    if setup {
        vref_pulse(&mut b, t, 0x4E, lim - bad as u64, 6000);
    } else {
        let h = b.lim("tDHtrain") as u64;
        vref_pulse(&mut b, t, 0x4E, 5000, h - bad as u64);
    }
    b.idle_until_ps(t + 10_000);
    b.finish(2)
}

fn t_dstrain(bad: bool) -> Vec<Rule> {
    dtrain(true, bad)
}
fn t_dhtrain(bad: bool) -> Vec<Rule> {
    dtrain(false, bad)
}

fn t_dqscke(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let lead = b.lim("tDQSCKE") as u64 - bad as u64;
    cbt_enter(&mut b, lead);
    b.finish(10)
}

/// VREF(CA) update, then CS high at the first clock edge `wait` ps after the DQS edge or the one before it.
fn settle(code: u32, wait_name: &str, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let tc = cbt_enter(&mut b, 20_000);
    let t = tc + 300_000;
    vref_pulse(&mut b, t, code, 5000, 6000);
    let w = b.lim_max(wait_name) as u64;
    let c = b.cycle_at_or_after(t + w) - bad as u64;
    b.idle_to(c);
    cs_pulse(&mut b);
    b.finish(10)
}

fn t_vref_short(bad: bool) -> Vec<Rule> {
    settle(0x4E, "tVREFCA_SHORT", bad)
}
fn t_vref_long(bad: bool) -> Vec<Rule> {
    settle(0x50, "tVREFCA_LONG", bad)
}

fn cbt_exit_mrw(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    cbt_enter(&mut b, 20_000);
    b.idle(450);
    b.set_cke(0, true);
    let m = b.now();
    let n = b.nck(b.lim_max("tVREFCA_LONG") - b.tck as i64 / 4);
    b.idle_to(m + g(n, bad) - 3);
    b.cmd(0, &mrw(13, 0x00));
    b.finish(10)
}

fn t_cs_vref(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let tc = cbt_enter(&mut b, 20_000);
    b.idle_until_ps(tc + 300_000);
    b.put(b.t - 8_000, 0, Pin::Dq, Bits::known(0x4E), 0x7F);
    let p = cs_pulse(&mut b);
    let t = b.edge(p) + b.lim("tCS_VREF") as u64 - bad as u64;
    b.put(t, 0, Pin::DqsT, Bits::known(1), 1);
    b.put(t + 300, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(t + 6000, 0, Pin::Dq, Bits::x(16), 0);
    b.idle(20);
    b.finish(2)
}

fn t_ckprecs(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    cbt_enter(&mut b, 20_000);
    b.idle(12);
    b.clk_run = false;
    b.idle(450);
    b.clk_run = true;
    let lim = b.lim("tCKPRECS_add") + b.lim("tXP");
    let n = b.nck(lim);
    b.idle(g(n, bad));
    cs_pulse(&mut b);
    b.finish(10)
}

fn t_ckpstcs(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    cbt_enter(&mut b, 20_000);
    b.idle(450);
    let p = cs_pulse(&mut b);
    let n = to_cke_ck(&b, b.lim("tCKPSTCS"));
    b.idle_to(p + g(n, bad));
    b.set_cke(0, true);
    b.finish(10)
}

fn to_cke_ck(b: &Bench, lim: i64) -> u64 {
    b.nck(lim + b.tck as i64 / 4)
}

fn xcbt(name: &str, vref1: u32, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 12, vref1);
    b.mrw_wait(0, 13, 0x00);
    cbt_enter(&mut b, 20_000);
    b.idle(450);
    b.set_cke(0, true);
    let m = b.now();
    let n = b.nck(b.lim_max("tVREFCA_LONG") - b.tck as i64 / 4);
    b.idle_to(m + n - 3);
    let s = b.cmd(0, &mrw(13, 0x00));
    let x = b.lim_ck(name);
    b.cmd_at(0, &act(0, 1), s + g(x, bad));
    b.finish(400)
}

fn t_xcbt_short(bad: bool) -> Vec<Rule> {
    xcbt("tXCBT_Short", 0x4D, bad)
}
fn t_xcbt_middle(bad: bool) -> Vec<Rule> {
    xcbt("tXCBT_Middle", 0x4F, bad)
}
fn t_xcbt_long(bad: bool) -> Vec<Rule> {
    xcbt("tXCBT_Long", 0x0D, bad)
}

// ---------------------------------------------------------------- write leveling
fn wl_enter(b: &mut Bench) -> u64 {
    let s = b.cmd(0, &mrw(2, 0x80 | (band(b) << 3) | band(b)));
    let t = b.edge(s) + 2000;
    b.put(t, 0, Pin::DqsT, Bits::known(0), 3);
    b.put(t, 0, Pin::DqsC, Bits::known(3), 3);
    s
}

fn wl_pulse(b: &mut Bench, t: u64) {
    b.put(t, 0, Pin::DqsT, Bits::known(3), 3);
    b.put(t, 0, Pin::DqsC, Bits::known(0), 3);
    b.put(t + 200, 0, Pin::DqsT, Bits::known(0), 3);
    b.put(t + 200, 0, Pin::DqsC, Bits::known(3), 3);
}

fn wl_first(name: &str, extra_clocks: u64, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = wl_enter(&mut b);
    let lim = b.lim(name) as u64;
    let _ = extra_clocks;
    let half = b.tck / 2;
    // a mid-cycle edge `lim` (good) or one clock less (bad) after the MRW
    let n = lim.div_ceil(b.tck);
    let t = b.edge(s) + g(n, bad) * b.tck + half;
    wl_pulse(&mut b, t);
    b.idle_until_ps(t + 4000);
    b.finish(2)
}

fn t_wldqsen(bad: bool) -> Vec<Rule> {
    wl_first("tWLDQSEN", 0, bad)
}
fn t_wlmrd(bad: bool) -> Vec<Rule> {
    wl_first("tWLMRD", 0, bad)
}

fn wl_window(hold: bool, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = wl_enter(&mut b);
    let k = b.cycle_at_or_after(b.edge(s) + 60 * b.tck) + 3;
    b.idle_to(k - 1);
    let e = b.t; // edge of cycle k-1... the next rising edge
    let (hold_lim, setup_lim) = (b.lim("tWLH") as u64, b.lim("tWLS") as u64);
    let t = if hold { e + hold_lim - bad as u64 } else { e - setup_lim + bad as u64 };
    wl_pulse(&mut b, t);
    b.idle_until_ps(e + 3 * b.tck);
    b.finish(2)
}

fn t_wlh(bad: bool) -> Vec<Rule> {
    wl_window(true, bad)
}
fn t_wls(bad: bool) -> Vec<Rule> {
    wl_window(false, bad)
}

fn f_wl_mode(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        wl_enter(&mut b);
        b.idle(200);
    }
    b.cmd(0, &act(0, 1));
    b.finish(10)
}

fn f_rpt_mode(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        b.mrw_wait(0, 13, 0x02);
    }
    b.cmd(0, &act(0, 1));
    b.finish(10)
}

// ---------------------------------------------------------------- DQS oscillator
fn f_dqsosc_usage(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if !bad {
        b.cmd(0, &mpc(MPC_DQS_START));
        b.idle(40);
    }
    b.cmd(0, &mpc(MPC_DQS_STOP));
    b.finish(60)
}

fn t_osco(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.cmd(0, &mpc(MPC_DQS_START));
    b.idle(40);
    let s = b.cmd(0, &mpc(MPC_DQS_STOP));
    let n = b.lim_ck("tOSCO");
    b.cmd_at(0, &mrr(18), s + g(n, bad));
    b.finish(100)
}

// ---------------------------------------------------------------- MPC training commands
fn rtrrd(first_is_mpc: bool, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let lat = b.latencies(0);
    let dq = b.nck(b.lim_max("tDQSCK"));
    let lim = (lat.rl as u64 + dq + 8) * b.tck + b.lim("tRTRRD_add").max(8 * b.tck as i64) as u64;
    let n = lim.div_ceil(b.tck);
    if first_is_mpc {
        let s = b.cmd_at(0, &mpc(MPC_RD_CAL), a + t);
        b.cmd_at(0, &rd(0, 0, false, false), s + g(n, bad));
    } else {
        let s = b.cmd_at(0, &rd(0, 0, false, false), a + t);
        b.cmd_at(0, &mpc(MPC_RD_CAL), s + g(n, bad));
    }
    b.finish(200)
}

fn t_rtrrd_a(bad: bool) -> Vec<Rule> {
    rtrrd(true, bad)
}
fn t_rtrrd_b(bad: bool) -> Vec<Rule> {
    rtrrd(false, bad)
}

fn wrwtr(op: u32, bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let w = b.write_at(0, 0, a + t, 0x100);
    let lat = b.latencies(0);
    let n = if op == MPC_WR_FIFO {
        let td = b.nck(b.lim_max("tDQSS"));
        ((lat.wl as u64 + 8 + td) * b.tck + b.lim("tWRWTR_add").max(8 * b.tck as i64) as u64).div_ceil(b.tck)
    } else {
        lat.wl as u64 + 1 + 8 + b.lim_ck("tWTR")
    };
    let m = b.cmd_at(0, &mpc(op), w + g(n, bad));
    if op == MPC_WR_FIFO {
        let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
        b.drive_write(0, m, &data, 0);
    }
    b.finish(200)
}

fn t_wrwtr_fifo(bad: bool) -> Vec<Rule> {
    wrwtr(MPC_WR_FIFO, bad)
}
fn t_wrwtr_cal(bad: bool) -> Vec<Rule> {
    wrwtr(MPC_RD_CAL, bad)
}

fn f_fifo_usage(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let w = b.cmd(0, &mpc(MPC_WR_FIFO));
    let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
    b.drive_write(0, w, &data, 0);
    let lat = b.latencies(0);
    let td = b.nck(b.lim_max("tDQSS"));
    let n = lat.wl as u64 + td + 8 + b.lim_ck("tWTR") + 2;
    if bad {
        b.cmd_at(0, &mrr(8), w + n);
        b.cmd_at(0, &mpc(MPC_RD_FIFO), w + n + 60);
    } else {
        b.cmd_at(0, &mpc(MPC_RD_FIFO), w + n + 60);
    }
    b.finish(200)
}

pub fn cases() -> Vec<Case> {
    vec![
        case(tCAENT, "VREF(CA) update after CKE low", &["tCAENT"], &[tCAENT], t_caent),
        case(tDTRAIN, "DQ setup before DQS_t", &["tDStrain"], &[tDTRAIN], t_dstrain),
        case(tDTRAIN, "DQ hold after DQS_t", &["tDHtrain"], &[tDTRAIN], t_dhtrain),
        case(tDQSCKE, "DQS static before CKE low", &["tDQSCKE"], &[tDQSCKE], t_dqscke),
        case(cbt_mode, "CS high after a one step VREF(CA) update", &["tVREFCA_SHORT"], &[cbt_mode], t_vref_short),
        case(cbt_mode, "CS high after a multi step VREF(CA) update", &["tVREFCA_LONG"], &[cbt_mode], t_vref_long),
        case(cbt_mode, "MRW leaving training before tVREFCA_LONG after CKE high", &[], &[cbt_mode], cbt_exit_mrw),
        case(tCS_VREF, "CS high to DQS toggle", &["tCS_VREF"], &[tCS_VREF], t_cs_vref),
        case(tCKPRECS, "clock valid before CS high", &["tCKPRECS_add"], &[tCKPRECS], t_ckprecs),
        case(tCKPSTCS, "clock valid after CS high", &["tCKPSTCS"], &[tCKPSTCS], t_ckpstcs),
        case(tXCBT, "leave training, same VREF(CA)", &["tXCBT_Short"], &[tXCBT], t_xcbt_short),
        case(tXCBT, "leave training, two VREF(CA) steps", &["tXCBT_Middle"], &[tXCBT], t_xcbt_middle),
        case(tXCBT, "leave training, VREF(CA) range change", &["tXCBT_Long"], &[tXCBT], t_xcbt_long),
        case_b(tWLDQSEN, "first DQS edge in write leveling (tWLMRD is longer)", &["tWLDQSEN"], &[tWLMRD], &[tWLMRD, tWLDQSEN], t_wldqsen),
        case(tWLMRD, "first DQS edge in write leveling", &["tWLMRD"], &[tWLMRD], t_wlmrd),
        case(tWLH, "DQS_t edge after CK_t", &["tWLH"], &[tWLH], t_wlh),
        case(tWLS, "DQS_t edge before CK_t", &["tWLS"], &[tWLS], t_wls),
        case(wl_mode, "ACT in write leveling mode", &[], &[wl_mode], f_wl_mode),
        case(rpt_mode, "ACT in read preamble training", &[], &[rpt_mode], f_rpt_mode),
        case(dqsosc_usage, "Stop DQS Osc without Start", &[], &[dqsosc_usage], f_dqsosc_usage),
        case(tOSCO, "MRR of MR18 after Stop DQS Osc", &["tOSCO"], &[tOSCO], t_osco),
        case(tRTRRD, "RD DQ calibration to READ", &["tRTRRD_add"], &[tRTRRD], t_rtrrd_a),
        case(tRTRRD, "READ to RD DQ calibration", &[], &[tRTRRD], t_rtrrd_b),
        case(tWRWTR, "WRITE to MPC WR FIFO", &["tWRWTR_add"], &[tWRWTR], t_wrwtr_fifo),
        case(tWRWTR, "WRITE to RD DQ calibration", &[], &[tWRWTR], t_wrwtr_cal),
        case(fifo_usage, "MRR between WR FIFO and RD FIFO", &[], &[fifo_usage], f_fifo_usage),
    ]
}
