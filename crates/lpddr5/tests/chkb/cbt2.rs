// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CHK-LPDDR5 part D: command bus training mode 2 (MR13 OP[6] = 1, JESD209-5C §4.2.2.4, Table 31): the DMI[0] strobe that latches DQ[6:0] into VREF(CA)
//! (tDQ72DQ, tDStrain, tDHtrain, tCBTRTW), the settling before the CA information is latched (tVREFCA) and the DQ[6:0] output window (tCA2DMIL). Every pin
//! event is placed to the picosecond (`sched`: the pins change at exactly that time, between two UI slots); the limits are the printed ones: 250 ns /
//! max(5 ns, 12 nWCK) = 5 ns / 30 ns / max(20 ns, 12 nWCK) = 20 ns / 250 ns + 0.5 tCK (two or more VREF steps) or 200 ns + 0.5 tCK (one step) at tCK = 1250 ps,
//! WCK:CK = 4:1. The clock runs the whole time (a CA command lands on a clock edge, the pin events do not).

use super::*;

const Q: u64 = 1250;
const SETUP: u64 = 5_000;
const HOLD: u64 = 5_000;
const LONG: u64 = 250_000 + Q / 2;
const SHORT: u64 = 200_000 + Q / 2;

fn cbt2_bench() -> Bench {
    let mut b = cbt_bench();
    b.mrw(13, 0x40);
    b.mrw(16, 0x10);
    b.dmi_extra = Some(0);
    b
}

/// DQ7 high from the start of the next tick; returns that time (the reference of tDQ72DQ) and runs the tick.
fn dq7_high(b: &mut Bench) -> u64 {
    b.dq_extra = Some(0x80);
    let t = b.t0;
    b.tick(false, 0, 0);
    t
}

/// DQ[6:0] = `dq` (DQ7 stays high) and DMI[0] = `dmi` from exactly `t` on.
fn sched(b: &mut Bench, t: u64, dq: u8, dmi: u32) {
    b.events.insert(t, (0x80 | dq as u32, dmi));
}

/// Clock ticks up to the tick that starts at `t` (which must be on the clock grid).
fn run_to(b: &mut Bench, t: u64) {
    assert!(t >= b.t0 && (t - b.t0) % Q == 0, "{t} is not on the clock grid (now {})", b.t0);
    while b.t0 < t {
        b.tick(false, 0, 0);
    }
}

/// A CA training command (CS high with the pattern) whose R1 edge is exactly at `t`.
fn ca_at(b: &mut Bench, t: u64) {
    run_to(b, t);
    b.tick(true, 0x2a, 0x15);
}

fn finish(mut b: Bench) -> Vec<Rule> {
    while !b.events.is_empty() {
        b.tick(false, 0, 0);
    }
    done(b)
}

pub fn s_tdq72dq(bad: bool) -> Vec<Rule> {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    sched(&mut b, t7 + 100_000, 0x2a, 0);
    let hi = t7 + 250_000 - bad as u64;
    sched(&mut b, hi, 0x2a, 1);
    sched(&mut b, hi + HOLD, 0x2a, 0);
    finish(b)
}

pub fn s_tdstrain(bad: bool) -> Vec<Rule> {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    let s = t7 + 300_000;
    sched(&mut b, s, 0x2a, 0);
    let hi = s + SETUP - bad as u64;
    sched(&mut b, hi, 0x2a, 1);
    sched(&mut b, hi + HOLD, 0x2a, 0);
    finish(b)
}

/// DQ[6:0] changes tDHtrain after the strobe (the bad variant 1 ps earlier).
pub fn s_tdhtrain_dq(bad: bool) -> Vec<Rule> {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    let s = t7 + 300_000;
    sched(&mut b, s, 0x2a, 0);
    let hi = s + SETUP;
    sched(&mut b, hi, 0x2a, 1);
    sched(&mut b, hi + HOLD - bad as u64, 0x15, 1);
    sched(&mut b, hi + 20_000, 0x15, 0);
    finish(b)
}

/// DMI[0] stays high for tDHtrain after the strobe (the bad variant 1 ps less).
pub fn s_tdhtrain_dmi(bad: bool) -> Vec<Rule> {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    let s = t7 + 300_000;
    sched(&mut b, s, 0x2a, 0);
    let hi = s + SETUP;
    sched(&mut b, hi, 0x2a, 1);
    sched(&mut b, hi + HOLD - bad as u64, 0x2a, 0);
    finish(b)
}

/// The second strobe tCBTRTW after DMI[0] went low (1 ps earlier for the bad variant).
pub fn s_tcbtrtw(bad: bool) -> Vec<Rule> {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    let s = t7 + 300_000;
    sched(&mut b, s, 0x2a, 0);
    let hi = s + SETUP;
    sched(&mut b, hi, 0x2a, 1);
    let lo = hi + 6_000;
    sched(&mut b, lo, 0x2a, 0);
    sched(&mut b, lo + 1_000, 0x55, 0);
    let hi2 = lo + 20_000 - bad as u64;
    sched(&mut b, hi2, 0x55, 1);
    sched(&mut b, hi2 + HOLD, 0x55, 0);
    finish(b)
}

/// VREF(CA) update, DMI[0] kept high, a CA command exactly `settle` after the strobe and DMI[0] low `dmi_lo` after the command.
fn update_then_ca(settle: u64, dmi_lo: u64) -> Bench {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    let tc = t7 + 480 * Q;
    let hi = tc - settle;
    sched(&mut b, hi - SETUP, 0x2a, 0);
    sched(&mut b, hi, 0x2a, 1);
    sched(&mut b, tc + dmi_lo, 0x2a, 0);
    ca_at(&mut b, tc);
    b
}

pub fn s_tvrefca(bad: bool) -> Vec<Rule> {
    finish(update_then_ca(LONG - bad as u64, 40_000))
}

pub fn s_tca2dmil(bad: bool) -> Vec<Rule> {
    finish(update_then_ca(LONG, 30_000 - bad as u64))
}

/// A one step update (0x20 -> 0x21) settles for tVREFCA_short.
pub fn s_tvrefca_short(bad: bool) -> Vec<Rule> {
    let mut b = cbt2_bench();
    let t7 = dq7_high(&mut b);
    let tc = t7 + 480 * Q;
    let hi = tc - LONG;
    sched(&mut b, hi - SETUP, 0x20, 0);
    sched(&mut b, hi, 0x20, 1);
    let lo = tc + 40_000;
    sched(&mut b, lo, 0x20, 0);
    sched(&mut b, lo + 30_000, 0x21, 0);
    // the second CA command on the clock grid; the strobe is placed back from it
    let tc2 = tc + 400 * Q;
    let hi2 = tc2 - SHORT + bad as u64;
    sched(&mut b, hi2, 0x21, 1);
    sched(&mut b, tc2 + 40_000, 0x21, 0);
    ca_at(&mut b, tc);
    ca_at(&mut b, tc2);
    finish(b)
}

/// CA training before any VREF(CA) setting (bad); the good variant updates it first.
pub fn s_cbt2_vref_first(bad: bool) -> Vec<Rule> {
    if bad {
        let mut b = cbt2_bench();
        let t7 = dq7_high(&mut b);
        run_to(&mut b, t7 + 320 * Q);
        b.tick(true, 0x2a, 0x15);
        finish(b)
    } else {
        finish(update_then_ca(LONG, 40_000))
    }
}
