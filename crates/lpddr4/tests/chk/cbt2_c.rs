// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Command bus training mode 2 of a byte mode (x8) die (JESD209-4E §4.28.2.2, Table 138): CA training command spacing, the DQS_t pulse period
//! and pulse count of a VREF(CA) update, the Hi-Z to VREF(CA) data turnaround, the CKE hold until the read data of the last sample is over, the
//! VREF(CA) settling classes, and MR12 OP7 on a die that has no byte mode.

use crate::common::*;
use lpddr4::Bits;
use lpddr4::Rule;
use lpddr4::Rule::*;

/// MR12 of the training set point before the update: range 1, code 13 (the reset value).
pub const V0: u32 = 0x4D;

/// MR12 OP7 = 1 in the alternate set point (FSP-WR = 1), MRW MR13 OP0, DQS static `lead` ps before CKE low, CKE low. Returns the time CKE goes low.
pub fn cbt2_enter(b: &mut Bench, lead: u64) -> u64 {
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 12, 0x80 | V0);
    b.mrw_wait(0, 13, 0x00);
    let s = b.cmd(0, &mrw(13, 0x01));
    b.idle_to(s + 40);
    let t_cke = b.t - b.tck / 4;
    b.put(t_cke - lead, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(t_cke - lead, 0, Pin::DqsC, Bits::known(1), 1);
    b.set_cke(0, false);
    b.idle(1);
    t_cke
}

/// `n` DQS_t pulses `gap` ps apart, the first rising at `t`, DQ[6:0] = `code` from `setup` ps before the first and until `hold` ps after the last.
/// Returns the time of the last rising edge.
pub fn pulses(b: &mut Bench, t: u64, n: u64, gap: u64, code: u32, setup: u64, hold: u64) -> u64 {
    b.put(t - setup, 0, Pin::Dq, Bits::known(code), 0x7F);
    for i in 0..n {
        let e = t + i * gap;
        b.put(e, 0, Pin::DqsT, Bits::known(1), 1);
        b.put(e + 300, 0, Pin::DqsT, Bits::known(0), 1);
    }
    let last = t + (n - 1) * gap;
    b.put(last + hold, 0, Pin::Dq, Bits::x(16), 0);
    last
}

pub fn cs_pulse(b: &mut Bench) -> u64 {
    let p = b.cyc;
    b.cycle([Some((true, 0b101010)), None]);
    p
}

/// The time from the CS sample to the end of the asynchronous read data: tADR(max) + tAD2DQ7(min) + tADSPW(min) + tDQ7SH(min) (defined here).
pub fn window(b: &Bench) -> i64 {
    b.lim_max("tADR") + b.lim("tAD2DQ7") + b.lim("tADSPW") + b.lim("tDQ7SH")
}

fn t_cacd(bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    b.idle_until_ps(tc + 300_000);
    let p = cs_pulse(&mut b);
    let n = b.lim_ck("tCACD_m2");
    b.idle_to(p + g(n, bad));
    cs_pulse(&mut b);
    b.finish(10)
}

fn dqsicyc_min(bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let t = tc + 300_000;
    let gap = b.lim("tDQSICYC_min") as u64 - bad as u64;
    pulses(&mut b, t, 2, gap, 0x4E, 5000, 6000);
    b.idle_until_ps(t + 20_000);
    b.finish(2)
}

fn dqsicyc_max(bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let t = tc + 300_000;
    let gap = b.lim_max("tDQSICYC_max") as u64 + bad as u64;
    let last = pulses(&mut b, t, 2, gap, 0x4E, 5000, 6000);
    b.idle_until_ps(last + 110_000);
    b.finish(2)
}

fn t_hz2vref(bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    b.idle_until_ps(tc + 300_000);
    let p = cs_pulse(&mut b);
    let t = b.edge(p) + (window(&b) + b.lim("tHZ2VREF")) as u64 - bad as u64;
    pulses(&mut b, t, 2, 6000, 0x4E, 5000, 6000);
    b.idle_until_ps(t + 20_000);
    b.finish(2)
}

fn t_cbtrtw(bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    b.idle_until_ps(tc + 300_000);
    let p = cs_pulse(&mut b);
    let lim = window(&b) + b.lim("tCBTRTW");
    let n = b.nck(lim + b.tck as i64 / 4);
    b.idle_to(p + gk(n, true, bad));
    b.set_cke(0, true);
    b.finish(10)
}

/// VREF(CA) update with two pulses, then CS high at the first clock edge `wait` after the last pulse, or the one before it.
fn settle(code: u32, wait_name: &str, bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let t = tc + 300_000;
    let last = pulses(&mut b, t, 2, 6000, code, 5000, 6000);
    let w = b.lim_max(wait_name) as u64;
    let c = b.cycle_at_or_after(last + w) - bad as u64;
    b.idle_to(c);
    cs_pulse(&mut b);
    b.finish(10)
}

fn t_short(bad: bool) -> Vec<Rule> {
    settle(0x4E, "tVREFCA2_SHORT", bad)
}
fn t_middle(bad: bool) -> Vec<Rule> {
    settle(0x50, "tVREFCA2_MIDDLE", bad)
}
fn t_long(bad: bool) -> Vec<Rule> {
    settle(0x0D, "tVREFCA2_LONG", bad)
}

fn t_caent(bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let t = tc + b.lim("tCAENT") as u64 - bad as u64;
    pulses(&mut b, t, 2, 6000, 0x4E, 5000, 6000);
    b.idle_until_ps(t + 20_000);
    b.finish(2)
}

fn f_mr12_op7(bad: bool) -> Vec<Rule> {
    let mut b = ready();
    b.mrw_wait(0, 12, if bad { 0x80 | V0 } else { V0 });
    b.finish(10)
}

pub fn cases() -> Vec<Case> {
    vec![
        case(tCACD, "CA training command to CA training command (mode 2)", &["tCACD_m2"], &[tCACD], t_cacd),
        case(tDQSICYC, "DQS_t pulse period, minimum", &["tDQSICYC_min"], &[tDQSICYC], dqsicyc_min),
        case(tDQSICYC, "DQS_t pulse period, maximum (a lone pulse)", &["tDQSICYC_max"], &[tDQSICYC], dqsicyc_max),
        case(tHZ2VREF, "VREF(CA) pulse after the read data of a CA sample", &["tHZ2VREF"], &[tHZ2VREF], t_hz2vref),
        case(tCBTRTW, "CKE high after the read data of a CA sample", &["tCBTRTW"], &[tCBTRTW], t_cbtrtw),
        case(cbt_mode, "CS high after a one step VREF(CA) update (mode 2)", &["tVREFCA2_SHORT"], &[cbt_mode], t_short),
        case(cbt_mode, "CS high after a two step VREF(CA) update (mode 2)", &["tVREFCA2_MIDDLE"], &[cbt_mode], t_middle),
        case(cbt_mode, "CS high after a VREF(CA) range change (mode 2)", &["tVREFCA2_LONG"], &[cbt_mode], t_long),
        case(tCAENT, "VREF(CA) update after CKE low (mode 2)", &[], &[tCAENT], t_caent),
        case(mr_reserved, "MR12 OP7 = 1 on a die without byte mode", &[], &[mr_reserved], f_mr12_op7),
    ]
}
