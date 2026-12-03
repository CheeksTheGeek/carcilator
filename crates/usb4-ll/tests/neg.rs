// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Negative tests of the link checker: every rule of the catalogue is broken on purpose and must be reported under its own ID.
//! Two kinds of defect: a fault in a reference Port (`Cfg::fault`, `usb4_ll::port::fault`) and a mutation of what the checker sees (`Pair::obs_tap`),
//! which leaves the Ports undisturbed so that exactly the one defect is observed.
mod common;
use common::Pair;
use std::collections::BTreeSet;
use usb4_ll::checker::Checker;
use usb4_ll::enc23::{self, Os};
use usb4_ll::line::*;
use usb4_ll::port::{fault, Cfg};
use usb4_ll::scr23;
use usb4_ll::t::*;

pub fn ids(c: &Checker) -> BTreeSet<&'static str> {
    c.rule_ids()
}

fn g3(fec: bool, lanes: usize) -> (Cfg, Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.rsfec3 = fec;
        c.lanes = lanes;
    }
    a.ll.lane_bonding = lanes == 2;
    (a, b)
}

fn g4() -> (Cfg, Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    (a, b)
}

/// Run `max` ps of a link and return the rule IDs reported.
fn run(a: Cfg, b: Cfg, max: u64, obs: Option<Box<dyn FnMut(u64, usize, &mut Pins)>>) -> BTreeSet<&'static str> {
    let mut p = Pair::new(a, b);
    p.obs_tap = obs;
    p.run_until(|_| false, max);
    p.chk.finish(p.t);
    ids(&p.chk)
}

fn has(set: &BTreeSet<&'static str>, id: &str) {
    if !set.contains(id) {
        MISSES.with(|m| m.borrow_mut().push(format!("expected {id}, got {set:?}")));
    }
}

thread_local! {
    static MISSES: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Report every miss of a test at its end (one defect missed does not hide the others).
fn finish_checks() {
    let v = MISSES.with(|m| std::mem::take(&mut *m.borrow_mut()));
    assert!(v.is_empty(), "{}", v.join("\n"));
}

// ---- faults in a reference Port ---------------------------------------------------------------------------------------------------------------

#[test]
fn port_fault_rules_gen3() {
    let cases: [(&str, u32, bool, bool); 11] = [
        ("U4L-C3", fault::TS1_WRONG_LANE, false, true),
        ("U4L-C11", fault::BAD_START_DATA, false, true),
        ("U4L-T5", fault::TS2_FIRST, false, true),
        ("U4L-T3", fault::FEW_TS1, false, true),
        ("U4L-T4", fault::FEW_TS2, false, true),
        ("U4L-I6", fault::NO_LT_RESUME, false, true),
        ("U4L-I5", fault::WRONG_GEN_BCAST, false, true),
        ("U4L-C9", fault::SKIP_IN_LOCK, false, true),
        ("U4L-C7", fault::NO_FEC_START, true, true),
        ("U4L-T1", fault::LOCK_FAST, false, false),
        ("U4L-T2", fault::LOCK2_FAST, false, false),
    ];
    for (rule, f, fec, on_a) in cases {
        let (mut a, mut b) = g3(fec, 1);
        if on_a { a.fault = f } else { b.fault = f }
        let s = run(a, b, 6 * MS, None);
        has(&s, rule);
    }
    finish_checks();
}

#[test]
fn port_fault_rules_init() {
    let cases: [(&str, u32, bool); 4] = [("U4L-I1", fault::UFP_EARLY_HIGH, false), ("U4L-I2", fault::SKIP_READ12, true), ("U4L-I3", fault::FAST_BCAST, true), ("U4L-I4", fault::EARLY_START, true)];
    for (rule, f, on_a) in cases {
        let (mut a, mut b) = g3(false, 1);
        if on_a { a.fault = f } else { b.fault = f }
        let s = run(a, b, 6 * MS, None);
        has(&s, rule);
    }
    finish_checks();
}

#[test]
fn port_fault_c10_no_deskew() {
    let (mut a, b) = g3(false, 2);
    a.fault = fault::NO_DESKEW;
    let s = run(a, b, 6 * MS, None);
    has(&s, "U4L-C10");
    finish_checks();
}

macro_rules! g4_fault_test {
    ($name:ident, $rule:expr, $fault:expr) => {
        #[test]
        fn $name() {
            let (mut a, b) = g4();
            a.fault = $fault;
            let s = run(a, b, 5 * MS, None);
            has(&s, $rule);
            finish_checks();
        }
    };
}

g4_fault_test!(gen4_i7_short_lfps, "U4L-I7", fault::G4_SHORT_LFPS);
g4_fault_test!(gen4_i8_pre_data, "U4L-I8", fault::G4_PREDATA);
g4_fault_test!(gen4_i9_lfps_duty, "U4L-I9", fault::G4_LFPS_DUTY);
g4_fault_test!(gen4_g7_few_ts1, "U4L-G7", fault::G4_FEW_TS1);
g4_fault_test!(gen4_g8_ts4_skip, "U4L-G8", fault::G4_TS4_SKIP);
g4_fault_test!(gen4_g9_ssc_early, "U4L-G9", fault::G4_SSC_EARLY);
g4_fault_test!(gen4_g13_no_scramble, "U4L-G13", fault::G4_NO_SCRAMBLE);
g4_fault_test!(gen4_g10_no_deskew, "U4L-G10", fault::G4_NO_DESKEW);
g4_fault_test!(gen4_g12_bad_control_symbol, "U4L-G12", fault::G4_BAD_CTRL);

#[test]
fn gen4_e3_g11_observation_faults() {
    // E3: a Set with the trit encoding 11b
    let (a, b) = g4();
    let s = run(a, b, 2 * MS, once(0, 1_400_000_000, |p| if p.lane[0].kind == Kind::Set { p.lane[0].d |= 0b11; true } else { false }));
    has(&s, "U4L-E3");
    // G11: a trit of a scrambled Set in CL0 changed: the RS decoder corrects it, a transmitter must not send it
    let (a, b) = g4();
    let mut last_first = 0u64;
    let mut k = 0u32;
    let s = run(a, b, 5 * MS, Some(Box::new(move |t, d, p| {
        if d == 0 && p.lane[0].kind == Kind::Set {
            if p.lane[0].first {
                if t > 1_400_000_000 && t - last_first > 50 * 1094 && t - last_first < 80 * 1094 {
                    k += 1;
                }
                last_first = t;
            } else if k == 3 {
                p.lane[0].d ^= 0b01 << 10;
                k += 1;
            }
        }
    })));
    has(&s, "U4L-G11");
    finish_checks();
}

// ---- mutation of what the checker sees --------------------------------------------------------------------------------------------------------

fn once<F: FnMut(&mut Pins) -> bool + 'static>(dir: usize, from: u64, mut f: F) -> Option<Box<dyn FnMut(u64, usize, &mut Pins)>> {
    let mut done = false;
    Some(Box::new(move |t, d, p| {
        if !done && d == dir && t >= from && f(p) {
            done = true;
        }
    }))
}

#[test]
fn obs_unknown_kind_sync_and_content_gen3() {
    let from = 1_700_000_000;
    // E1: an x bit on an active lane
    let (a, b) = g3(false, 1);
    has(&run(a, b, 2 * MS, once(0, from, |p| if p.lane[0].kind == Kind::Blk { p.lane[0].unk = true; true } else { false })), "U4L-E1");
    // E2: a Gen 4 Set unit at Gen 3
    let (a, b) = g3(false, 1);
    has(&run(a, b, 2 * MS, once(0, from, |p| if p.lane[0].kind == Kind::Blk { p.lane[0].kind = Kind::Set; true } else { false })), "U4L-E2");
    // C1: sync bits 11b
    let (a, b) = g3(false, 1);
    has(&run(a, b, 2 * MS, once(0, from, |p| if p.lane[0].kind == Kind::Blk { p.lane[0].s = 0b1111; true } else { false })), "U4L-C1");
    // C4: an undefined unscrambled Ordered Set
    let (a, b) = g3(false, 1);
    let junk = ((0x2AAA_AAAA_AAAAu64 << 10) | scr23::SCR_PLAIN).swap_bytes() as u128;
    has(&run(a, b, 2 * MS, once(0, from, move |p| if p.lane[0].kind == Kind::Blk { p.lane[0].s = 0b1010; p.lane[0].d = junk; true } else { false })), "U4L-C4");
    // C2: a SLOS Symbol out of order (the right Symbol of the table, the wrong place)
    let (a, b) = g3(false, 1);
    let slos = scr23::slos_symbols128(false);
    let mut k = 0u32;
    has(
        &run(a, b, 2 * MS, Some(Box::new(move |t, d, p| {
            if d == 0 && t > 1_200_000_000 && p.lane[0].kind == Kind::Blk && p.lane[0].s == 0b1010 && slos.contains(&p.lane[0].d) {
                k += 1;
                if k == 5 {
                    p.lane[0].d = slos[9];
                }
            }
        }))),
        "U4L-C2",
    );
    finish_checks();
}

#[test]
fn obs_rsfec_block() {
    // C6: one bit flipped in an RS-FEC chunk is corrected by the decoder, but a transmitter must not need it
    let (a, b) = g3(true, 1);
    let mut n = 0u32;
    let s = run(a, b, 2 * MS, Some(Box::new(move |t, d, p| {
        if d == 0 && t > 1_700_000_000 && p.lane[0].kind == Kind::Fec {
            n += 1;
            if n == 30 {
                p.lane[0].d ^= 1 << 7;
            }
        }
    })));
    has(&s, "U4L-C6");
    // three byte errors: uncorrectable
    let (a, b) = g3(true, 1);
    let mut n = 0u32;
    let s = run(a, b, 2 * MS, Some(Box::new(move |t, d, p| {
        if d == 0 && t > 1_700_000_000 && p.lane[0].kind == Kind::Fec {
            n += 1;
            if (30..=31).contains(&n) {
                p.lane[0].d ^= 0x00FF_00FF_00FF_00FF;
            }
        }
    })));
    has(&s, "U4L-C6");
    let _ = (enc23::FEC_SYMS, Os::Skip);
    finish_checks();
}

#[test]
fn obs_gen4_headers_and_body() {
    // a TS header trit / body trit altered (Training Sequences are not scrambled)
    let mut cases: Vec<(&str, Box<dyn Fn(&mut Pins) -> bool>)> = Vec::new();
    // trit 27 of the first Set of a TS (the Cursor starts with 0t,2t,..): change the Cursor
    cases.push(("U4L-G1", Box::new(|p: &mut Pins| if p.lane[0].first && p.lane[0].kind == Kind::Set { p.lane[0].d ^= 0b10 << 52; true } else { false })));
    // a 1t in the header (PAM2 only)
    cases.push(("U4L-G4", Box::new(|p: &mut Pins| if p.lane[0].first && p.lane[0].kind == Kind::Set { p.lane[0].d = (p.lane[0].d & !(0b11 << 54)) | (0b01 << 54); true } else { false })));
    // the Indication complement broken: flip the first trit of the complement field (header bits 431:428 = trits 7..4 of the second 14-trit half)
    cases.push(("U4L-G2", Box::new(|p: &mut Pins| if p.lane[0].first && p.lane[0].kind == Kind::Set { p.lane[0].d ^= 0b10 << 26; true } else { false })));
    // the Counter field (the last 8 header trits)
    cases.push(("U4L-G3", Box::new(|p: &mut Pins| if p.lane[0].first && p.lane[0].kind == Kind::Set { p.lane[0].d ^= 0b10 << 2; true } else { false })));
    for (rule, f) in cases {
        let (a, b) = g4();
        let mut count = 0;
        let s = run(a, b, 2_600 * US, Some(Box::new(move |t, d, p| {
            if d == 0 && t > 1_400_000_000 && p.lane[0].kind == Kind::Set && p.lane[0].first {
                count += 1;
                if count == 5 {
                    f(p);
                }
            }
        })));
        has(&s, rule);
    }
    // G6: a TS3 header in the middle of the TS1 sequence
    let (a, b) = g4();
    let mut count = 0;
    let hdr = usb4_ll::gen4::pack_set(&usb4_ll::gen4::ts_header(usb4_ll::gen4::TsKind::Ts3, 5)) as u128;
    let s = run(a, b, 2_600 * US, Some(Box::new(move |t, d, p| {
        if d == 0 && t > 1_400_000_000 && p.lane[0].kind == Kind::Set && p.lane[0].first {
            count += 1;
            if count == 5 {
                p.lane[0].d = hdr;
            }
        }
    })));
    has(&s, "U4L-G6");
    // body trit of the second Set of a TS
    let (a, b) = g4();
    let mut seen_first = false;
    let mut done = false;
    let mut count = 0;
    let s = run(a, b, 2_600 * US, Some(Box::new(move |t, d, p| {
        if d == 0 && t > 1_400_000_000 && p.lane[0].kind == Kind::Set {
            if p.lane[0].first {
                count += 1;
                seen_first = count == 6;
            } else if seen_first && !done {
                p.lane[0].d ^= 0b10 << 20;
                done = true;
            }
        }
    })));
    has(&s, "U4L-G5");
    finish_checks();
}
