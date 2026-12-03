// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A legal link trains with no violation of any rule, in every configuration the models support.

mod common;
use common::*;
use ucie::phy::*;
use ucie::pins::{Geometry, Level};

fn clean(name: &str, g: Geometry, rev: bool, cont: bool, stuck: Option<(usize, Level)>) {
    let (mut a, mut b) = cfgs(g);
    a.cont = cont;
    b.cont = cont;
    let mut l = ucie::link::Link::new(a, b, rev);
    if let Some(s) = stuck {
        l.a_to_b.stuck.push(s);
    }
    let r = run_checked(&mut l, 4_000_000, 20_000);
    assert!(r.reached, "{name}: did not reach ACTIVE (a={:02x} b={:02x})", l.a.st, l.b.st);
    assert!(r.ids.is_empty(), "{name}: violations {:?}\n{}", r.ids, r.text);
    assert!(r.msgs > 100 && r.frames > 100 && r.id_windows >= 2 && r.lfsr_windows >= 4, "{name}: checker saw too little: {} msgs {} frames {} id {} lfsr", r.msgs, r.frames, r.id_windows, r.lfsr_windows);
}

#[test]
fn std16_strobe() {
    clean("std16", Geometry::STD16, false, false, None);
}

#[test]
fn std16_continuous_clock() {
    clean("std16 cont", Geometry::STD16, false, true, None);
}

#[test]
fn std16_reversed() {
    clean("std16 reversed", Geometry::STD16, true, false, None);
}

#[test]
fn std16_degrade() {
    clean("std16 degrade", Geometry::STD16, false, false, Some((3, Level::Lo)));
}

#[test]
fn adv64_clean() {
    clean("adv64", Geometry::ADV64, false, false, None);
}

#[test]
fn adv64_repair_with_reversal() {
    clean("adv64 repair", Geometry::ADV64, true, false, Some((7, Level::Hi)));
}

#[test]
fn std8_and_adv32() {
    clean("std8", Geometry::STD8, false, false, None);
    clean("adv32", Geometry::ADV32, false, true, None);
}

#[test]
fn flits_with_retry_are_clean() {
    for (g, rev, cont) in [(Geometry::STD16, false, false), (Geometry::STD16, true, true), (Geometry::STD8, false, false)] {
        let (mut a, mut b) = cfgs(g);
        a.cont = cont;
        b.cont = cont;
        let mut l = ucie::link::Link::new(a, b, rev);
        let r = run_checked_ad(&mut l, 4_000_000, 300);
        assert!(r.reached, "{g:?}: not done: {:?} {:?}", l.ada.as_ref().map(|a| a.cnt.clone()), l.adb.as_ref().map(|a| a.cnt.clone()));
        assert!(r.ids.is_empty(), "{g:?}: violations {:?}\n{}", r.ids, r.text);
    }
}

#[test]
fn rdi_active_is_reached() {
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = ucie::link::Link::new(a, b, false);
    let r = run_checked(&mut l, 4_000_000, 1000);
    assert!(r.reached && l.a.rdi_sts == RDI_ACTIVE);
}
