// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Compliance patterns (USB4 8.3.2.2.1 Table 8-66): generators, the pattern checker and rule U4L-K1.
mod common;
use common::Pair;
use usb4_ll::comp::{Pat, PatCheck, PatGen};
use usb4_ll::line::*;
use usb4_ll::t::*;

#[test]
fn prbs7_matches_the_example_of_table_8_66() {
    // "PRBS7 equals 1000 0011 0000 1010 0011 1100 1000 1011 0011 1010 1001 1111 0100 0011 1000 1001 0011 0110 1011 0111 1011 0001 1010 0101 1101 1100 1100 1010 1011 1111 1000 000b"
    let want: String = "1000 0011 0000 1010 0011 1100 1000 1011 0011 1010 1001 1111 0100 0011 1000 1001 0011 0110 1011 0111 1011 0001 1010 0101 1101 1100 1100 1010 1011 1111 1000 000".replace(' ', "");
    let mut g = PatGen::new(Pat::Prbs7, 0);
    let seq: String = (0..127 * 2).map(|_| char::from(b'0' + g.next_bit())).collect();
    assert_eq!(want.len(), 127);
    assert!(seq.contains(&want), "the PRBS7 of x^7 + x^6 + 1 contains the example of Table 8-66");
}

#[test]
fn every_pattern_generator_satisfies_its_checker_and_a_flipped_value_does_not() {
    for code in 0..=12u8 {
        let pat = Pat::from_code(code).unwrap();
        let mut g = PatGen::new(pat, 0);
        let mut c = PatCheck::new(pat);
        for _ in 0..40 {
            if pat.is_gen4() {
                assert!(c.push_set(&g.set4()), "{pat:?}");
            } else {
                assert!(c.push_unit23(g.unit23()), "{pat:?}");
            }
        }
        assert!(c.checked > 100 && c.errors == 0, "{pat:?} checked {} errors {}", c.checked, c.errors);
        // a changed value is caught (a trit changes to another trit; a bit is inverted)
        let mut bad = if pat.is_gen4() {
            let mut s = g.set4();
            s[10] = (s[10] + 1) % 3;
            if pat == Pat::Prbs11 {
                s[10] = 2 - s[10] % 3;
            }
            c.push_set(&s)
        } else {
            c.push_unit23(g.unit23() ^ (1 << 40))
        };
        for _ in 0..4 {
            bad &= if pat.is_gen4() { c.push_set(&g.set4()) } else { c.push_unit23(g.unit23()) };
        }
        assert!(!bad, "{pat:?}: the flipped value goes unnoticed");
    }
}

fn gen3_comp(code: u8) -> Pair {
    let (mut a, b) = Pair::default_cfgs(20);
    a.lanes = 1;
    a.comp = Some(code);
    let mut b = b;
    b.lanes = 1;
    let mut p = Pair::new(a, b);
    p.chk.cfg.comp = Some(code);
    p
}

#[test]
fn port_in_tx_compliance_mode_sends_the_pattern() {
    for code in [0u8, 3, 4, 7] {
        let mut p = gen3_comp(code);
        p.run_until(|_| false, 2 * MS);
        p.chk.finish(p.t);
        let ids = p.chk.rule_ids();
        assert!(!ids.contains("U4L-K1"), "pattern {code}: {ids:?}\n{}", p.violations());
    }
}

#[test]
fn k1_a_flipped_bit_of_the_pattern() {
    let mut p = gen3_comp(0);
    let mut n = 0u32;
    p.obs_tap = Some(Box::new(move |t, d, pins| {
        if d == 0 && t > 1_500_000_000 && pins.lane[0].kind == Kind::Raw {
            n += 1;
            if n == 50 {
                pins.lane[0].d ^= 1 << 17;
            }
        }
    }));
    p.run_until(|_| false, 2 * MS);
    p.chk.finish(p.t);
    assert!(p.chk.rule_ids().contains("U4L-K1"), "{:?}", p.chk.rule_ids());
}

#[test]
fn gen4_pattern_in_tx_compliance_mode() {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    a.comp = Some(9); // PRTS7
    let mut p = Pair::new(a, b);
    p.chk.cfg.comp = Some(9);
    let mut n = 0u32;
    p.obs_tap = Some(Box::new(move |t, d, pins| {
        if d == 0 && t > 1_400_000_000 && pins.lane[0].kind == Kind::Raw {
            n += 1;
            if n == 300 {
                pins.lane[0].d = (pins.lane[0].d & !(0b11 << 20)) | (((((pins.lane[0].d >> 20) & 3) + 1) % 3) << 20);
            }
        }
    }));
    p.run_until(|_| false, 1_800 * US);
    p.chk.finish(p.t);
    assert!(p.chk.rule_ids().contains("U4L-K1"), "{:?}", p.chk.rule_ids());
}
