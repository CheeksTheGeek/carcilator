// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Force Link Reset (UCIe 4.0 9.5.4.4.1, bit 2 of the Adapter Compliance Control): the Compliance Mode field decides what the Link Reset resets: "Any RDI transition to LINKERROR when
//! this field is either 01b or 10b does not reset any registers", and with the field 00b the DUT "reinitializes to normal mode at the end of link reset". Rule UC-CP6.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{CI_ACM, CI_TEST_STATUS};
use ucie::link::Link;
use ucie::phy::RDI_ACTIVE;
use ucie::pins::{Dir, Geometry};
use ucie::seq_table::{S_ACTIVE, S_RESET, S_TRAINERROR};

fn status(l: &Link, i: usize) -> u32 {
    let a = if i == 0 { l.ada.as_ref() } else { l.adb.as_ref() }.unwrap();
    a.regs.read(2, CI_TEST_STATUS)
}

fn link_up(l: &Link) -> bool {
    l.a.rdi_sts == RDI_ACTIVE && l.b.rdi_sts == RDI_ACTIVE && l.a.st == S_ACTIVE && l.b.st == S_ACTIVE
}

/// The traffic of both Adapters is through and the Link has been quiet for 3000 ticks (a Link Reset in the middle of a flit stream loses flits and leaves Acks of the partner in flight).
fn quiet(l: &mut Link, chk: &mut Checker) {
    for _ in 0..3_000_000u64 {
        comp_steps(l, chk, 1);
        if l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done() {
            break;
        }
    }
    comp_steps(l, chk, 3_000);
}

/// Steps until the Link has gone through TRAINERROR and is Active again, then 40000 ticks more; whether it did within the budget.
fn through_trainerror(l: &mut Link, chk: &mut Checker) -> bool {
    let n0 = chk.trainerrors;
    for _ in 0..3_000_000u64 {
        comp_steps(l, chk, 1);
        if chk.trainerrors > n0 && link_up(l) {
            comp_steps(l, chk, 40_000);
            return true;
        }
    }
    false
}

#[test]
fn force_link_reset_with_the_mode_field_00b_reinitializes_to_normal_mode() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    comp_enter(&mut l, &mut chk, 2, 2);
    quiet(&mut l, &mut chk);
    assert_eq!((l.ada.as_ref().unwrap().acm, l.adb.as_ref().unwrap().acm), (2, 2));
    // software writes the mode field 00b on both dies and the Force Link Reset bit on die A: "reinitializes to normal mode at the end of link reset"
    creg(&mut l, &mut chk, 1, CI_ACM, 0);
    creg(&mut l, &mut chk, 0, CI_ACM, 4);
    assert!(through_trainerror(&mut l, &mut chk), "the Link came back");
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!((a.acm, b.acm), (0, 0), "normal mode");
    assert_eq!((a.regs.read(2, CI_ACM), b.regs.read(2, CI_ACM)), (0, 0), "the registers are at their reset values (Force Link Reset reads 0)");
    assert!(a.is_active() && b.is_active(), "the parameter exchange and the FDI bring-up ran again");
    assert_eq!(status(&l, 0) & 1, 0, "Compliance Status cleared");
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn force_link_reset_with_the_mode_field_10b_keeps_the_registers_the_mode_and_the_format() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    comp_enter(&mut l, &mut chk, 2, 2);
    quiet(&mut l, &mut chk);
    creg(&mut l, &mut chk, 0, CI_ACM, 2 | 4);
    assert!(through_trainerror(&mut l, &mut chk));
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!((a.acm, b.acm), (2, 2));
    assert_eq!((a.regs.read(2, CI_ACM), b.regs.read(2, CI_ACM)), (2 | 4, 2), "no register is reset");
    assert_eq!(status(&l, 0) & 1, 1);
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn a_mode_written_but_not_yet_latched_keeps_the_registers_but_the_adapter_still_exchanges_parameters() {
    // the field says 10b ("does not reset any registers") but no Retrain entry has made it the Adapter's mode: the Adapter runs a normal bring-up and the mode stays 0
    let (mut l, mut chk) = comp_start(300, 1_000);
    quiet(&mut l, &mut chk);
    creg(&mut l, &mut chk, 0, CI_ACM, 2 | 4);
    creg(&mut l, &mut chk, 1, CI_ACM, 2);
    assert!(through_trainerror(&mut l, &mut chk));
    let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
    assert_eq!((a.acm, b.acm), (0, 0));
    assert_eq!((a.regs.read(2, CI_ACM), b.regs.read(2, CI_ACM)), (2 | 4, 2));
    assert!(a.is_active() && b.is_active());
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn a_link_reset_in_normal_mode_resets_the_registers_and_the_checker_follows() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    quiet(&mut l, &mut chk);
    creg(&mut l, &mut chk, 0, CI_ACM, 4);
    assert!(through_trainerror(&mut l, &mut chk));
    assert_eq!(l.ada.as_ref().unwrap().regs.read(2, CI_ACM), 0);
    assert!(chk.rule_ids().is_empty(), "{:?} {:?}", chk.rule_ids(), chk.v);
}

#[test]
fn a_force_link_reset_that_leaves_the_link_in_active_is_reported_by_uc_cp6_alone() {
    let (mut l, mut chk) = comp_start(300, 1_000);
    l.ada.as_mut().unwrap().flt_comp = Some(ucie::d2d::CompFlt::IgnoreFlr);
    creg(&mut l, &mut chk, 0, CI_ACM, 4);
    comp_steps(&mut l, &mut chk, 8 * MS + 100);
    assert_eq!(chk.rule_ids(), vec!["UC-CP6"]);
}

/// The checker of module 0 only: the write of Force Link Reset at tick 0, `wait` idle ticks, then (optionally) module 0 in TRAINERROR.
fn flr_bare(wait: u64, then_trainerror: bool) -> Checker {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.local_write(0, CI_ACM, 4);
    let idle = Dir::reset(g);
    for _ in 0..wait {
        c.tick(&idle, &idle, S_ACTIVE, S_RESET);
    }
    if then_trainerror {
        c.tick(&idle, &idle, S_TRAINERROR, S_RESET);
    }
    c
}

/// UC-CP6 at its limit: the Link is in TRAINERROR 8 ms (`flr_ms`, "defined here") after the write; one tick later is too late and the report carries the time of that tick.
#[test]
fn the_link_must_be_in_trainerror_within_8_ms_of_a_force_link_reset() {
    let c = flr_bare(8 * MS - 1, true);
    assert!(!c.rule_ids().contains(&"UC-CP6"), "in time: {:?}", c.v);
    let c = flr_bare(8 * MS, false);
    assert!(!c.rule_ids().contains(&"UC-CP6"), "exactly at the limit: {:?}", c.v);
    let c = flr_bare(8 * MS + 1, false);
    let v: Vec<_> = c.v.iter().filter(|v| v.rule.id() == "UC-CP6").collect();
    assert_eq!(v.len(), 1, "{:?}", c.v);
    // the write was at checker tick 0 (the first `tick` call makes it tick 1): the report is at tick 8 ms + 1, in picoseconds
    assert_eq!(v[0].t, (8 * MS + 1) * ucie::pins::TICK_PS, "{:?}", v[0]);
}

#[test]
fn a_write_of_1_to_a_bit_that_is_already_1_is_no_new_force_link_reset() {
    let g = Geometry::STD16;
    let mut c = Checker::new(g, MS);
    c.assume_state(0, S_ACTIVE);
    c.local_write(0, CI_ACM, 4);
    let idle = Dir::reset(g);
    for _ in 0..10 {
        c.tick(&idle, &idle, S_TRAINERROR, S_RESET);
    }
    // the Link is in TRAINERROR (answered); the bit stays 1 and is written 1 again: no edge, nothing is due
    c.local_write(0, CI_ACM, 4);
    for _ in 0..(9 * MS) {
        c.tick(&idle, &idle, S_ACTIVE, S_RESET);
    }
    assert!(!c.rule_ids().contains(&"UC-CP6"), "{:?}", c.v);
}

/// The interfaces of both dies go Active -> LinkError -> Reset -> Active on a Force Link Reset (10.3.3.7, Figure 10-6: UC-RD1 / UC-FD1 see no other arc); a model that went from
/// Active straight to Reset (the TRAINERROR of the PHY used to do that) is reported by those rules.
#[test]
fn the_interfaces_go_through_linkerror_on_a_force_link_reset() {
    use ucie::ifc::{IfcChecker, Kind};
    let (mut l, mut chk) = comp_start(300, 1_000);
    quiet(&mut l, &mut chk);
    let mut cs = [IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi), IfcChecker::new(Kind::Rdi), IfcChecker::new(Kind::Fdi)];
    creg(&mut l, &mut chk, 0, CI_ACM, 4);
    let n0 = chk.trainerrors;
    let mut seen_le = [false; 2];
    for _ in 0..3_000_000u64 {
        comp_steps(&mut l, &mut chk, 1);
        let (a, b) = (l.ada.as_ref().unwrap(), l.adb.as_ref().unwrap());
        cs[0].sample(a.rdi_sample(&l.a));
        cs[1].sample(a.fdi_sample());
        cs[2].sample(b.rdi_sample(&l.b));
        cs[3].sample(b.fdi_sample());
        seen_le[0] |= l.a.rdi_sts == ucie::phy::RDI_LINKERROR;
        seen_le[1] |= l.b.rdi_sts == ucie::phy::RDI_LINKERROR;
        if chk.trainerrors > n0 && link_up(&l) && a.is_active() && b.is_active() {
            break;
        }
    }
    assert_eq!(seen_le, [true, true], "both RDIs passed LinkError");
    for (k, c) in cs.iter().enumerate() {
        // (the checkers join a Link that is already up, so the entry rules UC-RD2 / UC-FD2 / UC-FD3 have nothing to judge: only the state arcs are asserted)
        assert!(!c.rule_ids().contains(&"UC-RD1") && !c.rule_ids().contains(&"UC-FD1"), "interface {k}: {:?}", c.rule_ids());
    }
}
