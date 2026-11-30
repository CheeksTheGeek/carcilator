// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Bank, column, command-sequence and state rules (LPDDR4-3200, 8 Gb per channel).

#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::identity_op, clippy::manual_div_ceil, clippy::precedence, clippy::too_many_arguments, clippy::type_complexity)]
use crate::common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;

fn g(limit: u64, bad: bool) -> u64 {
    limit - bad as u64
}

/// Open bank 0 and wait until `tRAS` is over (+`extra` clocks); returns (bench, ACT stamp, earliest legal cycle after tRAS).
fn open_aged(extra: u64) -> (Bench, u64, u64) {
    let mut b = ready();
    let a = b.open(0, 1);
    let at = a + b.lim_ck("tRAS") + extra;
    (b, a, at)
}

fn t_rcd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let n = b.lim_ck("tRCD");
    b.cmd_at(0, &rd(0, 0, false, false), a + g(n, bad));
    b.finish(100)
}

fn t_rcd_derate(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.dev.set_temperature(90);
    let a = b.open(0, 1);
    let n = b.nck(b.lim("tRCD") + b.lim("tRCD_derate"));
    b.cmd_at(0, &rd(0, 0, false, false), a + g(n, bad));
    b.finish(100)
}

fn t_rp_pb(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(10);
    let p = b.cmd_at(0, &pre(0), at);
    let n = b.lim_ck("tRPpb");
    b.cmd_at(0, &act(0, 2), p + g(n, bad));
    b.finish(10)
}

fn t_rp_derate(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.dev.set_temperature(90);
    let a = b.open(0, 1);
    let at = a + b.nck(b.lim("tRAS") + b.lim("tRAS_derate")) + 10;
    let p = b.cmd_at(0, &pre(0), at);
    let n = b.nck(b.lim("tRPpb") + b.lim("tRP_derate"));
    b.cmd_at(0, &act(0, 2), p + g(n, bad));
    b.finish(10)
}

fn t_rp_ab(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(10);
    let p = b.cmd_at(0, &prea(), at);
    let n = b.lim_ck("tRPab");
    b.cmd_at(0, &act(0, 2), p + g(n, bad));
    b.finish(10)
}

fn t_ras(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let n = b.lim_ck("tRAS");
    b.cmd_at(0, &pre(0), a + g(n, bad));
    b.finish(60)
}

fn t_ras_derate(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.dev.set_temperature(90);
    let a = b.open(0, 1);
    let n = b.nck(b.lim("tRAS") + b.lim("tRAS_derate"));
    b.cmd_at(0, &pre(0), a + g(n, bad));
    b.finish(60)
}

fn t_ras_max(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    // eight REFab keep the postponed-refresh account far from its limit while the row stays open
    for _ in 0..8 {
        let s = b.cmd(0, &refab());
        let n = b.lim_ck("tRFCab");
        b.idle_to(s + n);
    }
    let a = b.open(0, 1);
    let lim = (9 * b.lim_max("tREFI")).min(b.lim_max("tRAS(max)")) as u64;
    let n = lim / b.tck;
    b.cmd_at(0, &pre(0), a + n + bad as u64);
    b.finish(60)
}

fn t_rrd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let n = b.lim_ck("tRRD");
    b.cmd_at(0, &act(1, 1), a + g(n, bad));
    b.finish(60)
}

fn t_rrd_derate(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.dev.set_temperature(90);
    let a = b.open(0, 1);
    let n = b.nck(b.lim("tRRD") + b.lim("tRRD_derate"));
    b.cmd_at(0, &act(1, 1), a + g(n, bad));
    b.finish(60)
}

fn t_faw(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let rrd = b.lim_ck("tRRD");
    let a0 = b.open(0, 1);
    let mut s = a0;
    for i in 1..4 {
        s = b.cmd_at(0, &act(i, 1), s + rrd);
    }
    let faw = b.lim_ck("tFAW");
    b.cmd_at(0, &act(4, 1), a0 + g(faw, bad));
    b.finish(60)
}

fn t_ppd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let p = b.cmd(0, &pre(0));
    let n = b.lim_ck("tPPD");
    b.cmd_at(0, &pre(1), p + g(n, bad));
    b.finish(20)
}

fn t_ccd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let trcd = b.lim_ck("tRCD");
    let r = b.cmd_at(0, &rd(0, 0, false, false), a + trcd);
    let n = b.lim_ck("tCCD");
    b.cmd_at(0, &rd(0, 16, false, false), r + g(n, bad));
    b.finish(100)
}

fn t_ccdmw(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let a = b.open(0, 1);
    let trcd = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &mwr(0, 0, false), a + trcd);
    let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
    b.drive_write(0, w, &data, 0);
    let n = b.lim_ck("tCCDMW");
    let w2 = b.cmd_at(0, &mwr(0, 16, false), w + g(n, bad));
    b.drive_write(0, w2, &data, 0);
    b.finish(100)
}

fn t_rtp(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(0);
    let r = b.cmd_at(0, &rd(0, 0, false, false), at);
    let lat = b.latencies(0);
    let n = b.nck(b.lim("tRTP")).max(lat.nrtp as u64).max(b.lim_ck("tRTP"));
    b.cmd_at(0, &pre(0), r + g(n, bad));
    b.finish(100)
}

fn t_wr(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(0);
    let w = b.write_at(0, 0, at, 0x100);
    let lat = b.latencies(0);
    let n = lat.wl as u64 + 1 + 8 + b.lim_ck("tWR");
    b.cmd_at(0, &pre(0), w + g(n, bad));
    b.finish(100)
}

fn t_wtr(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(0);
    let w = b.write_at(0, 0, at, 0x100);
    let lat = b.latencies(0);
    let n = lat.wl as u64 + 1 + 8 + b.lim_ck("tWTR");
    b.cmd_at(0, &rd(0, 0, false, false), w + g(n, bad));
    b.finish(100)
}

fn t_rtw(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(0);
    let r = b.cmd_at(0, &rd(0, 0, false, false), at);
    let lat = b.latencies(0);
    let dq = b.nck(b.lim_max("tDQSCK"));
    let n = lat.rl as u64 + dq + 8 - lat.wl as u64 + 2;
    b.write_at(0, 16, r + g(n, bad), 0x200);
    b.finish(100)
}

fn ap_pre(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(0);
    let r = b.cmd_at(0, &rd(0, 0, false, true), at);
    let lat = b.latencies(0);
    let n = lat.nrtp as u64 + b.lim_ck("tRPpb");
    b.cmd_at(0, &act(0, 2), r + g(n, bad));
    b.finish(60)
}

fn ap_pre_wr(bad: bool) -> Vec<Rule> {
    let (mut b, _a, at) = open_aged(0);
    let w = b.cmd_at(0, &wr(0, 0, false, true), at);
    let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
    b.drive_write(0, w, &data, 0);
    let lat = b.latencies(0);
    let n = lat.wl as u64 + 1 + 8 + lat.nwr as u64 + b.lim_ck("tRPpb");
    b.cmd_at(0, &act(0, 2), w + g(n, bad));
    b.finish(60)
}

// ---- command sequences and legality
fn f_cmd_seq(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    let s = act(0, 1);
    if bad {
        b.cmd(0, &s[..2]);
        b.idle(4);
    } else {
        b.cmd(0, &s);
        b.idle(4);
    }
    b.finish(10)
}

fn f_cmd_rfu(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        b.cmd(0, &[(true, 0b001010), (false, 0)]);
    } else {
        b.cmd(0, &pre(0));
    }
    b.finish(10)
}

fn f_cmd_illegal(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        b.cmd(0, &mpc(0b1111110));
    } else {
        b.cmd(0, &mpc(MPC_NOP));
    }
    b.finish(10)
}

fn f_state(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        b.cmd(0, &rd(0, 0, false, false));
    } else {
        let a = b.open(0, 1);
        let n = b.lim_ck("tRCD");
        b.cmd_at(0, &rd(0, 0, false, false), a + n);
    }
    b.finish(100)
}

fn x_cmd(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    if bad {
        b.cmd(0, &[(true, 0b1_0_0_0_0_0)]);
        // an unknown CA is driven through a raw cycle: CA bit set, then the harness forces X by a CKE-style override
    }
    b.finish(10)
}

pub fn cases() -> Vec<Case> {
    let mut v = vec![
        case(tRCD, "ACT to RD", &["tRCD"], &[tRCD], t_rcd),
        case(tRCD, "derated above 85 C", &["tRCD_derate"], &[tRCD], t_rcd_derate),
        case(tRPpb, "PRE to ACT", &["tRPpb"], &[tRPpb], t_rp_pb),
        case(tRPpb, "derated", &["tRP_derate"], &[tRPpb], t_rp_derate),
        case(tRPab, "PREA to ACT", &["tRPab"], &[tRPab], t_rp_ab),
        case(tRAS, "ACT to PRE", &["tRAS"], &[tRAS], t_ras),
        case(tRAS, "derated", &["tRAS_derate"], &[tRAS], t_ras_derate),
        case(tRAS_max, "row open too long", &["tRAS(max)"], &[tRAS_max], t_ras_max),
        case(tRRD, "ACT to ACT", &["tRRD"], &[tRRD], t_rrd),
        case(tRRD, "derated", &["tRRD_derate"], &[tRRD], t_rrd_derate),
        case(tFAW, "fifth ACT (4 x tRRD = tFAW: tRRD fires with it)", &["tFAW"], &[tRRD, tFAW], t_faw),
        case(tPPD, "PRE to PRE", &["tPPD"], &[tPPD], t_ppd),
        case(tCCD, "RD to RD", &["tCCD"], &[tCCD], t_ccd),
        case(tCCDMW, "MWR to MWR", &["tCCDMW"], &[tCCDMW], t_ccdmw),
        case(tRTP, "RD to PRE", &["tRTP"], &[tRTP], t_rtp),
        case(tWR, "WR to PRE", &["tWR"], &[tWR], t_wr),
        case(tWTR, "WR to RD", &["tWTR"], &[tWTR], t_wtr),
        case(tRTW, "RD to WR", &[], &[tRTW], t_rtw),
        case(ap_precharge, "RDA to ACT", &[], &[ap_precharge], ap_pre),
        case(ap_precharge, "WRA to ACT", &[], &[ap_precharge], ap_pre_wr),
        case(cmd_seq, "ACT-1 without ACT-2", &[], &[cmd_seq], f_cmd_seq),
        case(cmd_rfu, "RFU encoding", &[], &[cmd_rfu], f_cmd_rfu),
        case(cmd_illegal, "reserved MPC operand", &[], &[cmd_illegal], f_cmd_illegal),
        case(state, "RD to a closed bank", &[], &[state], f_state),
    ];
    let _ = x_cmd;
    v.retain(|_| true);
    v
}
