// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CBT mode 2 of a byte mode die (JESD209-4E §4.28.2.2, Table 138) and the termination timing of the DQ / DQS pins (§4.41.2 Table 168, Figure 147,
//! Table 138): the picosecond-exact boundaries of the device outputs (the read window of a CA sample, DQ7, the ODT states), the VREF(CA) settling
//! boundaries to the picosecond, the pulse counting of a VREF(CA) update and the byte mode mode 1 behavior.

mod common;
use common::*;
use lpddr4::Rule;
use lpddr4::Rule::*;
use lpddr4::{Bits, OdtState};

#[path = "chk/cbt2_c.rs"]
mod cbt2_c;
use cbt2_c::*;

/// Byte die with MR12 OP7 = 1 and the DQ ODT code `odt` in the training set point, in training; returns the CKE low time.
fn enter_odt(b: &mut Bench, odt: u32) -> u64 {
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 12, 0x80 | V0);
    b.mrw_wait(0, 11, odt);
    b.mrw_wait(0, 13, 0x00);
    let s = b.cmd(0, &mrw(13, 0x01));
    b.idle_to(s + 40);
    let t_cke = b.t - b.tck / 4;
    b.put(t_cke - 20_000, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(t_cke - 20_000, 0, Pin::DqsC, Bits::known(1), 1);
    b.set_cke(0, false);
    b.idle(1);
    t_cke
}

/// VREF(CA) training: CS high at the clock edge `edge`, the last DQS_t pulse exactly `w` ps before it (bad: 1 ps later).
fn settle_exact(code: u32, name: &str, bad: bool) -> Vec<Rule> {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let w = b.lim_max(name) as u64;
    let k = (tc + 300_000 + w + 6000).saturating_sub(b.t).div_ceil(b.tck);
    let edge = b.t + k * b.tck;
    let last = edge - w + bad as u64;
    pulses(&mut b, last - 6000, 2, 6000, code, 5000, 6000);
    b.idle_to(b.cyc + k);
    cs_pulse(&mut b);
    b.finish(10)
}

#[test]
fn settling_boundaries_to_the_picosecond() {
    for (code, name) in [(0x4E, "tVREFCA2_SHORT"), (0x50, "tVREFCA2_MIDDLE"), (0x0D, "tVREFCA2_LONG")] {
        assert_eq!(settle_exact(code, name, false), vec![], "{name}: CS exactly at the limit");
        assert_eq!(settle_exact(code, name, true), vec![cbt_mode], "{name}: CS 1 ps early");
    }
}

#[test]
fn settling_restarts_from_the_last_pulse_and_never_shrinks() {
    // a range change (Long) followed one pulse later by the same code (Short, zero steps): the level is still settling from the first update
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let t = tc + 300_000;
    let last = pulses(&mut b, t, 3, 6000, 0x0D, 5000, 6000);
    // 100 ns after the last pulse is enough for Short, but the Long deadline of the second pulse (t + 6 us + 250 ns) is later
    let c = b.cycle_at_or_after(last + b.lim_max("tVREFCA2_SHORT") as u64);
    b.idle_to(c);
    cs_pulse(&mut b);
    assert_eq!(b.finish(10), vec![cbt_mode]);
}

#[test]
fn a_single_pulse_is_not_an_update() {
    let reserved = 0x3F; // above 110010: reserved, reported only when a code is captured
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let last = pulses(&mut b, tc + 300_000, 1, 0, reserved, 5000, 6000);
    b.idle_until_ps(last + 120_000);
    assert_eq!(b.finish(2), vec![tDQSICYC], "one pulse: not captured, reported as a lone pulse");
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let last = pulses(&mut b, tc + 300_000, 2, 6000, reserved, 5000, 6000);
    b.idle_until_ps(last + 120_000);
    assert_eq!(b.finish(2), vec![mr_reserved], "two pulses: the second one captures the reserved code");
}

#[test]
fn three_pulses_at_the_minimum_period_are_one_update() {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    let gap = b.lim("tDQSICYC_min") as u64;
    let last = pulses(&mut b, tc + 300_000, 3, gap, 0x4E, 5000, 6000);
    b.idle_until_ps(last + 120_000);
    assert_eq!(b.finish(2), vec![]);
}

#[test]
fn byte_mode_cbt_mode_1_returns_ca_on_dq5_0_and_has_no_vref_input() {
    let mut b = ready_byte();
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 12, V0); // OP7 = 0: mode 1
    b.mrw_wait(0, 13, 0x00);
    let s = b.cmd(0, &mrw(13, 0x01));
    b.idle_to(s + 40);
    let tc = b.t - b.tck / 4;
    b.put(tc - 20_000, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(tc - 20_000, 0, Pin::DqsC, Bits::known(1), 1);
    b.set_cke(0, false);
    b.idle(1);
    b.idle_until_ps(tc + 300_000);
    // a DQS pulse with a reserved code is no VREF(CA) update in mode 1 of a byte die
    pulses(&mut b, tc + 300_000, 2, 6000, 0x3F, 5000, 6000);
    b.idle_until_ps(tc + 330_000);
    cs_pulse(&mut b);
    b.idle(2);
    let o = b.out(0);
    assert_eq!((o.dq_oe, o.dq.val & 0x3F, o.dq.unk), (0x3F, 0b101010, 0), "CA[5:0] on DQ[5:0] at once");
    assert_eq!(b.finish(2), vec![]);
}

#[test]
fn read_window_of_a_ca_sample_to_the_picosecond() {
    let mut b = ready_byte();
    let tc = cbt2_enter(&mut b, 20_000);
    b.idle_until_ps(tc + 300_000);
    let p = cs_pulse(&mut b);
    let e = b.edge(p);
    // device defined here: data valid tADR(max) after the sample, DQ7 high tAD2DQ7(min) later for tADSPW(min), data held tDQ7SH(min) after it
    let (a, r, f, z) = (e + 20_000, e + 23_000, e + 26_000, e + 36_000);
    assert_eq!(window(&b), 36_000);
    let times = [a - 1, a, r - 1, r, f - 1, f, z - 1, z];
    for t in times {
        b.probe(t);
    }
    b.idle_until_ps(z + 2000);
    let seen = |t: u64| {
        let o = b.probed(t, 0);
        (o.dq_oe, o.dq.val & 0x3F, o.dq.val >> 7 & 1, o.dq.unk)
    };
    assert_eq!(seen(a - 1).0, 0, "Hi-Z before data valid");
    assert_eq!(seen(a), (0xFF, 0b101010, 0, 0x40), "data valid, DQ7 low, DQ6 meaningless (unknown)");
    assert_eq!(seen(r - 1), (0xFF, 0b101010, 0, 0x40));
    assert_eq!(seen(r), (0xFF, 0b101010, 1, 0x40), "DQ7 high");
    assert_eq!(seen(f - 1), (0xFF, 0b101010, 1, 0x40));
    assert_eq!(seen(f), (0xFF, 0b101010, 0, 0x40), "DQ7 low again, data held");
    assert_eq!(seen(z - 1), (0xFF, 0b101010, 0, 0x40));
    assert_eq!(seen(z).0, 0, "Hi-Z after tDQ7SH");
    assert_eq!(b.finish(0), vec![]);
}

// ------------------------------------------------------------------ termination
fn write_odt(bl32: bool, odt: u32) -> (Bench, u64) {
    let mut b = ready();
    b.mrw_wait(0, 11, odt);
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let w = b.cmd_at(0, &wr(0, 0, bl32, false), a + t);
    let n = if bl32 { 32 } else { 16 };
    let data: Vec<(u16, u8)> = (0..n).map(|i| (i, 0)).collect();
    b.drive_write(0, w, &data, 0);
    let e = b.edge(w);
    (b, e)
}

fn pair(b: &Bench, q: u64) -> (OdtState, OdtState) {
    (b.probed(q, 0).odt_dq, b.probed(q, 0).odt_dqs)
}

fn odt_dq(b: &Bench, t: u64) -> (OdtState, [u16; 2]) {
    let o = b.probed(t, 0);
    (o.odt_dq, o.rtt_dq)
}

#[test]
fn write_odt_follows_odtlon_odtloff_to_the_picosecond() {
    for bl32 in [false, true] {
        let mut b = ready();
        b.mrw_wait(0, 11, 0x03);
        // on-the-fly burst length (MR1 OP[1:0] = 2) for the BL32 write
        let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
        b.mrw_wait(0, 1, (band << 4) | 2);
        let a = b.open(0, 1);
        let t = b.lim_ck("tRCD");
        let w = b.cmd_at(0, &wr(0, 0, bl32, false), a + t);
        let n = if bl32 { 32 } else { 16 };
        let data: Vec<(u16, u8)> = (0..n).map(|i| (i, 0)).collect();
        b.drive_write(0, w, &data, 0);
        let e = b.edge(w);
        // LPDDR4-3200: ODTLon 6, ODTLoff 24 (+ 8 for BL32), Table 167 (WL set A, 1333 < f <= 1600 MHz); tODTon / tODToff 1.5 - 3.5 ns (Table 168)
        let (on, off) = (e + 6 * 625, e + (24 + 8 * bl32 as u64) * 625);
        let pts = [on + 1499, on + 1500, on + 3499, on + 3500, off + 1499, off + 1500, off + 3499, off + 3500];
        for p in pts {
            b.probe(p);
        }
        b.idle_until_ps(off + 6000);
        use OdtState::*;
        let want = [(HiZ, 0), (TurningOn, 80), (TurningOn, 80), (On, 80), (On, 80), (TurningOff, 80), (TurningOff, 80), (HiZ, 0)];
        for (p, (st, ohm)) in pts.iter().zip(want) {
            assert_eq!(odt_dq(&b, *p), (st, [ohm; 2]), "bl32 = {bl32}: {} ps after ODTLon", *p as i64 - on as i64);
            assert_eq!(b.probed(*p, 0).odt_dqs, st);
        }
        b.idle(40);
        assert_eq!(b.rules(), vec![], "bl32 = {bl32}");
    }
}

#[test]
fn termination_stays_hi_z_without_odt_mode() {
    let (mut b, e) = write_odt(false, 0);
    let pts: Vec<u64> = (0..30).map(|i| e + i * 1000).collect();
    for p in &pts {
        b.probe(*p);
    }
    b.idle_until_ps(e + 31_000);
    for p in pts {
        assert_eq!(odt_dq(&b, p), (OdtState::HiZ, [0, 0]));
    }
}

#[test]
fn back_to_back_writes_keep_the_termination_on() {
    let mut b = ready();
    b.mrw_wait(0, 11, 0x03);
    let a = b.open(0, 1);
    let t = b.lim_ck("tRCD");
    let w1 = b.cmd_at(0, &wr(0, 0, false, false), a + t);
    let data: Vec<(u16, u8)> = (0..16).map(|i| (i, 0)).collect();
    b.drive_write(0, w1, &data, 0);
    let w2 = b.cmd_at(0, &wr(0, 16, false, false), w1 + 8);
    b.drive_write(0, w2, &data, 0);
    let (e1, e2) = (b.edge(w1), b.edge(w2));
    let (off1, on2) = (e1 + 24 * 625, e2 + 6 * 625);
    assert!(on2 + 3500 < off1 + 1500);
    let pts = [off1 + 1500, off1 + 3499, off1 + 3500];
    for p in pts {
        b.probe(p);
    }
    b.idle_until_ps(e2 + 24 * 625 + 6000);
    for p in pts {
        assert_eq!(odt_dq(&b, p).0, OdtState::On, "the second write's ODT covers the first one's turn-off at {p}");
    }
}

#[test]
fn termination_in_write_leveling_is_on_the_strobes_only() {
    let mut b = ready();
    b.mrw_wait(0, 11, 0x03);
    let band = lpddr4::spec::band_of_tck(b.tck as i64).unwrap() as u32;
    b.mrw_wait(0, 2, 0x80 | (band << 3) | band);
    b.idle(4);
    b.probe(b.t + 100);
    let p = b.t + 100;
    b.idle(2);
    let o = b.probed(p, 0);
    assert_eq!((o.odt_dq, o.odt_dqs, o.rtt_dq[0]), (OdtState::HiZ, OdtState::On, 0), "Table 169");
}

#[test]
fn cbt_mode_2_termination_timing_to_the_picosecond() {
    use OdtState::*;
    let mut b = ready_byte();
    let tc = enter_odt(&mut b, 0x03);
    // CKE low at tc: both terminations turn on within tCKELODTon (20 ns); DQ[6:0] ODT follows MR11 of the training set point
    let on_lat = 20_000u64;
    b.idle_until_ps(tc + 300_000);
    let p = cs_pulse(&mut b);
    let e = b.edge(p);
    let z = e + 36_000;
    // CS high: the DQ termination turns off within tODToffCBT (20 ns), the DQS termination stays on (always enabled in mode 2)
    // after the read data: DQ turns on again within tODTonCBT = max(10 ns, 5 nCK)
    let pts = [tc - 1, tc, tc + on_lat - 1, tc + on_lat, e - 1, e, e + 19_999, e + 20_000, z - 1, z, z + 9_999, z + 10_000];
    for q in pts {
        b.probe(q);
    }
    b.idle_until_ps(z + 12_000);
    assert_eq!(pair(&b, tc - 1), (HiZ, HiZ));
    assert_eq!(pair(&b, tc), (TurningOn, TurningOn));
    assert_eq!(pair(&b, tc + on_lat - 1), (TurningOn, TurningOn));
    assert_eq!(pair(&b, tc + on_lat), (On, On));
    assert_eq!(pair(&b, e - 1), (On, On));
    assert_eq!(pair(&b, e), (TurningOff, On));
    assert_eq!(pair(&b, e + 19_999), (TurningOff, On));
    assert_eq!(pair(&b, e + 20_000), (HiZ, On));
    assert_eq!(pair(&b, z - 1), (HiZ, On));
    assert_eq!(pair(&b, z), (TurningOn, On));
    assert_eq!(pair(&b, z + 9_999), (TurningOn, On));
    assert_eq!(pair(&b, z + 10_000), (On, On));
    assert_eq!(b.probed(z + 10_000, 0).rtt_dq, [80, 80]);
    // exit: CKE high tCBTRTW after the read data; both terminations turn off within tCKEHODToff (20 ns)
    let x = b.t - b.tck / 4;
    b.set_cke(0, true);
    b.idle(1);
    let q = [x - 1, x, x + 19_999, x + 20_000];
    for t in q {
        b.probe(t);
    }
    b.idle_until_ps(x + 22_000);
    assert_eq!(pair(&b, x - 1), (On, On));
    assert_eq!(pair(&b, x), (TurningOff, TurningOff));
    assert_eq!(pair(&b, x + 19_999), (TurningOff, TurningOff));
    assert_eq!(pair(&b, x + 20_000), (HiZ, HiZ));
    assert_eq!(b.rules(), vec![]);
}

#[test]
fn mr12_op7_selects_mode_2_only_on_a_byte_die_and_only_of_the_training_set_point() {
    // OP7 in the set point that is NOT used in training (FSP-WR = 0 while training uses set point 1): mode 1
    let mut b = ready_byte();
    b.mrw_wait(0, 12, 0x80 | V0);
    b.mrw_wait(0, 13, 0x40);
    b.mrw_wait(0, 12, V0);
    b.mrw_wait(0, 13, 0x00);
    let s = b.cmd(0, &mrw(13, 0x01));
    b.idle_to(s + 40);
    let tc = b.t - b.tck / 4;
    b.put(tc - 20_000, 0, Pin::DqsT, Bits::known(0), 1);
    b.put(tc - 20_000, 0, Pin::DqsC, Bits::known(1), 1);
    b.set_cke(0, false);
    b.idle(1);
    b.idle_until_ps(tc + 300_000);
    cs_pulse(&mut b);
    b.idle(2);
    assert_eq!(b.out(0).dq_oe, 0x3F, "mode 1: the CA is returned at once on DQ[5:0], no DQ7 strobe");
}
