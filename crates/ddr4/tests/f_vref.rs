// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! VrefDQ training (JESD79-4C §4.13): mode entry/exit, range and value, the shadow setting, tVREFDQE/X, Vref_time and
//! its effect on writes.
#![allow(clippy::needless_range_loop)]

mod common;
use common::feat::*;
use common::*;
use ddr4::features::vrefdq::{VREF_TIME_PS, vref_percent_x100};
use ddr4::{Bits, Density, Rule, Width};

pub fn vref_h() -> Harness {
    let mut h = Harness::with_features(Width::X8, Density::Gb8, "DDR4-2400R");
    h.init(&MrSetup::default());
    h
}

fn base(h: &Harness) -> u32 {
    h.dev.mode_registers().op[6] & !0xff
}

/// Clocks covering 150 ns at this clock.
pub fn n150(h: &Harness) -> u64 {
    150_000u64.div_ceil(h.tck)
}

pub fn mr6(h: &mut Harness, op: u32) -> u64 {
    h.tick_ex(Cmd::Mrs { mr: 6, op }, Ex::default())
}

#[test]
fn percent_table() {
    // Table 34: range 1 = 60.00 % + 0.65 % x n, range 2 = 45.00 % + 0.65 % x n; rows 011001 and 110010 as printed.
    assert_eq!(vref_percent_x100(false, 0b011001), 7625);
    assert_eq!(vref_percent_x100(true, 0b011001), 6125);
    assert_eq!(vref_percent_x100(false, 0b110010), 9250);
    assert_eq!(vref_percent_x100(true, 0b110010), 7750);
    assert_eq!(vref_percent_x100(false, 0), 6000);
    assert_eq!(vref_percent_x100(true, 0), 4500);
}

#[test]
fn training_sequence_sets_the_shadow_and_survives_the_exit_mrs() {
    for range2 in [false, true] {
        let mut h = vref_h();
        let b = base(&h);
        let r = (range2 as u32) << 6;
        let n = n150(&h);
        // Entry: A7 = 1, A6 = range, A5:A0 don't care (not captured).
        let c = mr6(&mut h, b | 1 << 7 | r | 0x2a);
        assert!(h.fs().vref.in_training());
        assert_eq!(
            h.fs().vref.effective(),
            None,
            "A5:A0 of the entry MRS are not captured"
        );
        // Value 25.
        h.until_x(c + n);
        let c1 = mr6(&mut h, b | 1 << 7 | r | 25);
        assert_eq!(h.fs().vref.effective(), Some((range2, 25)));
        assert_eq!(
            h.fs().vref.percent_x100(),
            Some(vref_percent_x100(range2, 25))
        );
        // Final value 31 (the last two MRS before the exit carry the final value), then exit with A5:A0 = don't care.
        h.until_x(c1 + n);
        let c2 = mr6(&mut h, b | 1 << 7 | r | 31);
        h.until_x(c2 + n);
        let c3 = mr6(&mut h, b | 0x15);
        assert!(!h.fs().vref.in_training());
        assert_eq!(
            h.fs().vref.effective(),
            Some((range2, 31)),
            "the exit MRS does not write A6:A0"
        );
        h.until_x(c3 + n);
        h.assert_clean();
        // Normal commands after tVREFDQX.
        h.tick_ex(
            Cmd::Act {
                bg: 0,
                ba: 0,
                row: 1,
            },
            Ex::default(),
        );
        h.des_x(5);
        h.assert_clean();
    }
}

#[test]
fn writes_before_vref_settles_are_x() {
    let mut h = vref_h();
    let b = base(&h);
    let n = n150(&h);
    let c = mr6(&mut h, b | 1 << 7);
    h.until_x(c + n);
    h.open(0, 0, 1); // ACT is legal in training mode; the value MRS follows with the row open
    let c1 = mr6(&mut h, b | 1 << 7 | 20);
    // A write whose data is sampled inside Vref_time after the MRS: X.
    let d1 = data8(Width::X8, 1);
    h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        &d1,
        &WriteOpts::default(),
    );
    h.des(20);
    assert_eq!(h.rules(), [Rule::vref_time].into(), "{}", h.fmt_viol());
    h.clear();
    // After Vref_time the write is fine.
    h.until_x(c1 + n + 2);
    let d2 = data8(Width::X8, 2);
    h.write(
        Cmd::Wr {
            bg: 0,
            ba: 0,
            col: 8,
            ap: false,
            bc4: Some(false),
        },
        &d2,
        &WriteOpts::default(),
    );
    h.des(40);
    h.assert_clean();
    h.take_reads();
    for col in [0u32, 8] {
        h.tick(Cmd::Rd {
            bg: 0,
            ba: 0,
            col,
            ap: false,
            bc4: Some(false),
        });
        h.des(40);
    }
    let r = h.take_reads();
    assert!(
        r[..8].iter().all(|x| x.1.unk == 0xff),
        "early write stored X"
    );
    for i in 0..8 {
        assert_eq!(r[8 + i].1, Bits::known(d2[i]));
    }
    h.assert_clean();
    assert_eq!(VREF_TIME_PS, 150_000);
}

#[test]
fn legal_commands_and_sequence_rules() {
    let mut h = vref_h();
    let b = base(&h);
    let n = n150(&h);
    let c = mr6(&mut h, b | 1 << 7);
    h.until_x(c + n);
    // REF is not a legal command in training mode.
    h.tick_ex(Cmd::Ref { bg0: false }, Ex::default());
    h.des_x(5);
    assert_eq!(h.rules(), [Rule::vref_seq].into());
    // Changing the range inside training mode.
    let mut h = vref_h();
    let c = mr6(&mut h, b | 1 << 7);
    h.until_x(c + n);
    mr6(&mut h, b | 1 << 7 | 1 << 6 | 10);
    assert_eq!(h.rules(), [Rule::vref_seq].into());
}

#[test]
fn mpr_page2_reads_the_effective_vref() {
    // MPR page 2 MPR1: [7] range, [6:1] value (the shadow), [0] gear-down.
    let mut h = vref_h();
    let b = base(&h);
    let n = n150(&h);
    let c = mr6(&mut h, b | 1 << 7 | 1 << 6);
    h.until_x(c + n);
    let c1 = mr6(&mut h, b | 1 << 7 | 1 << 6 | 0x2c);
    h.until_x(c1 + n);
    let c2 = mr6(&mut h, b | 0x03);
    h.until_x(c2 + n);
    h.mrs_set(3, |op| set(op, 3, "MPR Page", 2) | 1 << 2);
    h.take_reads();
    let c = h.tick_ex(
        Cmd::Rd {
            bg: 0,
            ba: 1,
            col: 0,
            ap: false,
            bc4: Some(false),
        },
        Ex::default(),
    );
    h.until_x(c + h.dev.latency().rl() as u64 + 12);
    let r = h.take_reads();
    let mut v = 0u32;
    for (ui, x) in r.iter().enumerate() {
        v |= (x.1.val & 1) << (7 - ui);
    }
    assert_eq!(v >> 7, 1, "range 2");
    assert_eq!(
        (v >> 1) & 0x3f,
        0x2c,
        "value from the shadow, not the exit MRS"
    );
}
