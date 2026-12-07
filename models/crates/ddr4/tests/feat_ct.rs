// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Connectivity test mode (§4.30): the min-term equations on every width, TEN / CS_n gating, tCT_Enable,
//! the reset requirement after the mode and the CHK cases of its rules.

#![allow(clippy::field_reassign_with_default, clippy::assertions_on_constants)]

mod common;
mod featutil;
use common::*;
use ddr4::features::connectivity_test::{T_CT_ENABLE_PS, T_CT_IS_PS, T_CT_VALID_PS, outputs};
use ddr4::{Bits, Config, Density, Options, PinsIn, Rule, Width};
use featutil::*;

fn ct_device(width: Width, density: Density) -> Harness {
    let opts = Options::fast_init(20_000, 20_000);
    let bin = "DDR4-2400R";
    let mut h = Harness::new(Config::with_options(width, density, bin, 833, opts).unwrap());
    ddr4::features::install(&mut h.dev);
    h
}

/// Power up with RESET_n released (stable, no clock): returns the time after the release.
fn powered(h: &mut Harness) -> u64 {
    h.at(0, |_| {});
    let t = 300_000_000; // 300 us of reset, CKE low throughout
    h.at(t, |p| p.reset_n = Bits::known(1));
    t
}

/// TEN high at `t`, CS_n low at `t + tCT_Enable`; returns the time CS_n fell.
fn enter_ct(h: &mut Harness, t: u64) -> u64 {
    h.at(t, |p| p.ten = Bits::known(1));
    let cs = t + T_CT_ENABLE_PS;
    h.at(cs, |p| p.cs_n = Bits::known(0));
    cs
}

/// The pin that an equation name denotes, read independently of the model (names as printed in §4.30.3).
fn pin(p: &PinsIn, name: &str) -> Option<bool> {
    let a = |n: u32| p.a.get(n);
    match name {
        "PAR" => p.par.level(),
        "ALERT_n" => p.alert_n.level(),
        "ODT" => p.odt.level(),
        "CKE" => p.cke.level(),
        "CK_t" => p.ck_t.level(),
        "CK_c" => p.ck_c.level(),
        "ACT_n" => p.act_n.level(),
        "BA0" => p.ba.get(0),
        "BA1" => p.ba.get(1),
        "BG0" => p.bg.get(0),
        "BG1" => p.bg.get(1),
        "DML_n" => p.dm_n.get(0),
        "DMU_n" => p.dm_n.get(1),
        "WE_n/A14" => a(14),
        "CAS_n/A15" => a(15),
        "RAS_n/A16" => a(16),
        "A10/AP" => a(10),
        "A12/BC_n" => a(12),
        n if n.starts_with('A') => a(n[1..].parse().unwrap()),
        _ => panic!("pin {name}"),
    }
}

fn xor(v: &[Option<bool>]) -> Option<bool> {
    v.iter().try_fold(false, |a, b| b.map(|b| a ^ b))
}

/// The equations of §4.30.3, transcribed as pin-name lists.
fn mt(p: &PinsIn, width: Width, density: Density) -> Vec<Option<bool>> {
    let mt = |names: &[&str]| xor(&names.iter().map(|n| pin(p, n)).collect::<Vec<_>>());
    let mut mt2 = vec!["A2", "A5", "A13"];
    if width == Width::X4 && density == Density::Gb16 {
        mt2.push("A17");
    }
    let mut mt7 = vec![if width == Width::X16 { "DMU_n" } else { "BG1" }];
    if width != Width::X4 {
        mt7.push("DML_n");
    }
    mt7.push("CK_t");
    let reset_and_ten = Some(p.reset_n.level() == Some(true) && p.ten.level() == Some(true));
    vec![
        mt(&["A1", "A6", "PAR"]),
        mt(&["A8", "ALERT_n", "A9"]),
        mt(&mt2),
        mt(&["A0", "A7", "A11"]),
        mt(&["CK_c", "ODT", "CAS_n/A15"]),
        mt(&["CKE", "RAS_n/A16", "A10/AP"]),
        mt(&["ACT_n", "A4", "BA1"]),
        mt(&mt7),
        mt(&["WE_n/A14", "A12/BC_n", "BA0"]),
        xor(&[pin(p, "BG0"), pin(p, "A3"), reset_and_ten]),
    ]
}

fn expected(
    p: &PinsIn,
    width: Width,
    density: Density,
) -> (Vec<Option<bool>>, Option<bool>, Option<bool>) {
    let m = mt(p, width, density);
    let dq: Vec<Option<bool>> = match width {
        Width::X4 => vec![
            xor(&[m[0], m[1]]),
            xor(&[m[2], m[3]]),
            xor(&[m[4], m[5]]),
            xor(&[m[6], m[7]]),
        ],
        Width::X8 => m[0..8].to_vec(),
        Width::X16 => {
            let mut v = m[0..8].to_vec();
            v.extend(m[0..8].iter().map(|b| b.map(|x| !x)));
            v
        }
    };
    (dq, m[8], m[9])
}

/// xorshift for the random vectors.
fn rng(s: &mut u64) -> u64 {
    *s ^= *s << 13;
    *s ^= *s >> 7;
    *s ^= *s << 17;
    *s
}

#[test]
fn ct_equations_match_the_specification_for_every_width() {
    for (width, density) in [
        (Width::X4, Density::Gb8),
        (Width::X4, Density::Gb16),
        (Width::X8, Density::Gb8),
        (Width::X16, Density::Gb8),
    ] {
        let mut s = 0x1234_5678_9abc_def0u64 ^ width.dq_bits() as u64;
        for _ in 0..500 {
            let mut p = PinsIn::default();
            p.ten = Bits::known(1);
            p.reset_n = Bits::known(1);
            p.a = Bits::known(rng(&mut s) as u32 & 0x3ffff);
            p.bg = Bits::known(rng(&mut s) as u32 & 3);
            p.ba = Bits::known(rng(&mut s) as u32 & 3);
            p.par = Bits::known(rng(&mut s) as u32 & 1);
            p.cke = Bits::known(rng(&mut s) as u32 & 1);
            p.odt = Bits::known(rng(&mut s) as u32 & 1);
            p.act_n = Bits::known(rng(&mut s) as u32 & 1);
            p.ck_t = Bits::known(rng(&mut s) as u32 & 1);
            p.ck_c = Bits::known(rng(&mut s) as u32 & 1);
            p.alert_n = Bits::known(rng(&mut s) as u32 & 1);
            p.dm_n = Bits::known(rng(&mut s) as u32 & 3);
            let o = outputs(width, density, &p);
            let (dq, t, c) = expected(&p, width, density);
            for (i, e) in dq.iter().enumerate() {
                assert_eq!(o.dq.get(i as u32), *e, "{width:?} DQ{i}");
            }
            assert_eq!(o.dqs_t.get(0), t);
            assert_eq!(o.dqs_c.get(0), c);
            if width == Width::X16 {
                assert_eq!(o.dqs_t.get(1), t.map(|x| !x));
                assert_eq!(o.dqs_c.get(1), c.map(|x| !x));
            }
        }
    }
}

/// Hand-computed vectors: all test inputs low except RESET_n and TEN gives MT9 = 1 only.
#[test]
fn ct_known_vectors() {
    let mut p = PinsIn {
        a: Bits::known(0),
        bg: Bits::known(0),
        ba: Bits::known(0),
        par: Bits::known(0),
        cke: Bits::known(0),
        odt: Bits::known(0),
        act_n: Bits::known(0),
        ck_t: Bits::known(0),
        ck_c: Bits::known(0),
        alert_n: Bits::known(0),
        dm_n: Bits::known(0),
        ten: Bits::known(1),
        reset_n: Bits::known(1),
        ..PinsIn::default()
    };
    let o = outputs(Width::X8, Density::Gb8, &p);
    assert_eq!((o.dq.val, o.dq.unk), (0x00, 0));
    assert_eq!((o.dqs_t.val & 1, o.dqs_c.val & 1), (0, 1));
    // A1 -> MT0 -> DQ0; A0 -> MT3 -> DQ3; CK_t -> MT7 -> DQ7; BA0 -> MT8 -> DQS_t; A3 -> MT9 (1^1 = 0) -> DQS_c
    p.a = Bits::known(1 << 1 | 1 << 0 | 1 << 3);
    p.ck_t = Bits::known(1);
    p.ba = Bits::known(1);
    let o = outputs(Width::X8, Density::Gb8, &p);
    assert_eq!(o.dq.val, 1 << 0 | 1 << 3 | 1 << 7);
    assert_eq!((o.dqs_t.val & 1, o.dqs_c.val & 1), (1, 0));
    // x16 complements the upper byte and the upper strobe pair
    let o = outputs(Width::X16, Density::Gb8, &p);
    assert_eq!(o.dq.val, 0x89 | (!0x89u32 & 0xff) << 8 & 0xff00);
    assert_eq!((o.dqs_t.val, o.dqs_c.val), (0b01, 0b10));
    // x4: DQ0 = MT0 ^ MT1 = 1; DQ1 = MT2 ^ MT3 = 1; DQ2 = 0; DQ3 = MT6 ^ MT7 = 0 ^ 1 = 1 (BG1 = 0, CK_t = 1)
    let o = outputs(Width::X4, Density::Gb8, &p);
    assert_eq!(o.dq.val, 0b1011);
    // an X input makes the outputs it feeds X
    p.a = Bits::new(0, 1 << 1);
    let o = outputs(Width::X8, Density::Gb8, &p);
    assert_eq!(o.dq.unk, 1);
}

#[test]
fn ct_mode_drives_the_outputs_combinationally_and_tristates_with_cs_n_high() {
    let mut h = ct_device(Width::X8, Density::Gb8);
    let t = powered(&mut h);
    let cs = enter_ct(&mut h, t + 1_000_000);
    // inputs changing while CS_n is low: the outputs follow in the same evaluation (<= tCT_Valid)
    let mut s = 99u64;
    let mut now = cs + 10_000;
    for _ in 0..50 {
        let (a, bg, ba) = (
            rng(&mut s) as u32 & 0x3ffff,
            rng(&mut s) as u32 & 3,
            rng(&mut s) as u32 & 3,
        );
        h.at(now, move |p| {
            p.a = Bits::known(a);
            p.bg = Bits::known(bg);
            p.ba = Bits::known(ba);
            p.act_n = Bits::known(1);
            p.par = Bits::known(0);
            p.dm_n = Bits::known(1);
        });
        let pins = h.pins;
        let (dq, tt, cc) = expected(&pins, Width::X8, Density::Gb8);
        let o = h.dev.outputs();
        assert_eq!(o.dq_oe, 0xff);
        for (i, e) in dq.iter().enumerate() {
            assert_eq!(o.dq.get(i as u32), *e);
        }
        assert_eq!(o.dqs_t.get(0), tt);
        assert_eq!(o.dqs_c.get(0), cc);
        now += 10_000;
    }
    assert!(T_CT_VALID_PS >= 200_000 && T_CT_IS_PS == 0);
    // CS_n high tri-states the test outputs
    h.at(now, |p| p.cs_n = Bits::known(1));
    let o = h.dev.outputs();
    assert_eq!((o.dq_oe, o.dqs_oe), (0, 0));
    // and TEN low ends the mode
    h.at(now + 10_000, |p| p.cs_n = Bits::known(0));
    assert_ne!(h.dev.outputs().dq_oe, 0);
    h.at(now + 20_000, |p| p.ten = Bits::known(0));
    assert_eq!(h.dev.outputs().dq_oe, 0);
    h.assert_clean();
}

#[test]
fn ct_x16_outputs_both_byte_lanes_and_strobe_pairs() {
    let mut h = ct_device(Width::X16, Density::Gb8);
    let t = powered(&mut h);
    let cs = enter_ct(&mut h, t + 1_000_000);
    h.at(cs + 5_000, |p| {
        p.a = Bits::known(1 << 1 | 1 << 12);
        p.bg = Bits::known(0);
        p.ba = Bits::known(0);
        p.act_n = Bits::known(1);
        p.dm_n = Bits::known(0);
    });
    let o = h.dev.outputs();
    assert_eq!(o.dq_oe, 0xffff);
    assert_eq!(o.dqs_oe, 0b11);
    let (dq, tt, cc) = expected(&h.pins, Width::X16, Density::Gb8);
    for (i, e) in dq.iter().enumerate() {
        assert_eq!(o.dq.get(i as u32), *e);
    }
    assert_eq!(o.dqs_t.get(1), tt.map(|x| !x));
    assert_eq!(o.dqs_c.get(1), cc.map(|x| !x));
}

/// After CT mode the device state is unknown: a reset initialization sequence is required (§4.30.4).
#[test]
fn ct_exit_needs_a_reset() {
    let mut h = ct_device(Width::X8, Density::Gb8);
    let t = powered(&mut h);
    let cs = enter_ct(&mut h, t + 1_000_000);
    h.at(cs + 10_000, |p| p.cs_n = Bits::known(1));
    h.at(cs + 20_000, |p| p.ten = Bits::known(0));
    h.assert_clean();
    // with the clock running again, a command without a reset is reported and swallowed
    h.next_rise = cs + 100_000;
    h.des(16);
    h.cke = true;
    h.tick(Cmd::Des);
    h.tick(act0());
    h.des(2);
    assert_eq!(
        h.rules(),
        [Rule::ct_mode].into_iter().collect(),
        "{}",
        h.fmt_viol()
    );
    assert_eq!(h.dev.bank_state(0, 0), ddr4::BankState::Idle);
}

#[test]
fn ct_after_initialization_is_reported() {
    let mut h = featured(Width::X8, Density::Gb8, "DDR4-2400R", 833);
    h.init(&MrSetup::default());
    h.assert_clean();
    let t = h.t + 1_000_000;
    h.at(t, |p| p.ten = Bits::known(1));
    assert_eq!(h.rules(), [Rule::ct_mode].into_iter().collect());
}

fn ct_cases() -> Vec<Case> {
    let mut v: Vec<Case> = Vec::new();
    macro_rules! case {
        ($rule:expr, $shadow:expr, $f:expr) => {
            v.push(($rule, $shadow, Box::new($f)));
        };
    }
    // CT mode is entered tCT_Enable (200 ns) after TEN rises: CS_n low earlier is too early.
    case!(Rule::tCT_Enable, &[], |bad| {
        let mut h = ct_device(Width::X8, Density::Gb8);
        let t = powered(&mut h) + 1_000_000;
        h.at(t, |p| p.ten = Bits::known(1));
        h.at(t + T_CT_ENABLE_PS - bad as u64, |p| p.cs_n = Bits::known(0));
        h
    });
    // TEN with RESET_n high (the reset must be released before the mode is entered).
    case!(Rule::ct_mode, &[], |bad| {
        let mut h = ct_device(Width::X8, Density::Gb8);
        h.at(0, |_| {});
        let t = 300_000_000;
        if bad {
            // RESET_n still low at TEN
            h.at(t, |p| p.ten = Bits::known(1));
        } else {
            h.at(t, |p| p.reset_n = Bits::known(1));
            h.at(t + 1_000_000, |p| p.ten = Bits::known(1));
        }
        h
    });
    v
}

#[test]
fn chk_ct_rules() {
    run_cases_both(ct_cases);
}

#[test]
fn chk_ct_rules_are_covered() {
    // tCT_IS (min 0 ns) and tCT_Valid (a device output, zero delay here) have nothing to violate: see the module
    // docs of `connectivity_test`; the three checkable rules are covered.
    assert_covers(&ct_cases(), &[Rule::tCT_Enable, Rule::ct_mode]);
    let _ = Rule::tCT_IS;
    let _ = Rule::tCT_Valid;
}
