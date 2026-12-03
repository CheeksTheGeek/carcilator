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

fn pm_roundtrip(kind: u8) {
    use ucie::seq_table::{S_ACTIVE, S_L1, S_L2};
    let (a, b) = cfgs(Geometry::STD16);
    let mut l = ucie::link::Link::new(a, b, false);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    let mut chk = ucie::chk::Checker::new(l.g, l.a.cfg.ms);
    let pm = if kind == RDI_L1 { S_L1 } else { S_L2 };
    let mut phase = 0;
    let mut hold = 0u64;
    for _ in 0..30_000_000u64 {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        match phase {
            0 if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE => {
                l.a.rdi_req = kind;
                l.b.rdi_req = kind;
                phase = 1;
            }
            1 if l.a.st == pm && l.b.st == pm && l.a.rdi_sts == kind && l.b.rdi_sts == kind => phase = 2,
            2 => {
                hold += 1;
                if hold > 20_000 {
                    l.a.rdi_req = RDI_ACTIVE;
                    l.b.rdi_req = RDI_ACTIVE;
                    phase = 3;
                }
            }
            3 if l.a.st == S_ACTIVE && l.b.st == S_ACTIVE && l.a.rdi_sts == RDI_ACTIVE && l.b.rdi_sts == RDI_ACTIVE => {
                phase = 4;
                break;
            }
            _ => {}
        }
    }
    let text = chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n");
    assert_eq!(phase, 4, "stuck in phase {phase}: a {} b {} sts {} {}\n{text}", l.a.st, l.b.st, l.a.rdi_sts, l.b.rdi_sts);
    assert!(chk.rule_ids().is_empty(), "{text}");
}

#[test]
fn l1_entry_and_exit_are_clean() {
    pm_roundtrip(RDI_L1);
}

#[test]
fn l2_entry_and_exit_are_clean() {
    pm_roundtrip(RDI_L2);
}
