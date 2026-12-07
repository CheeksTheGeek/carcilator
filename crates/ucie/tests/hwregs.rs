// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The hardware-driven register bits (UCIe 4.0 9.5.1.5, 9.5.1.6, 9.5.3.2, 9.5.3.5, 9.5.3.8): Link Status, Header Log 2, the Internal Error and the other event bits of the error status
//! registers, and the UCIe Link Control enables of the flit formats that gate {AdvCap.Adapter}. Rules UC-RG5 and UC-RG6.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::{Adapter, RegOp};
use ucie::link::Link;
use ucie::phy::RDI_ACTIVE;
use ucie::pins::Geometry;

fn link(mut a: Adapter, mut b: Adapter) -> Link {
    // the register accesses the end-to-end runs make against the partner (`reg_test_ops`)
    for op in ucie::d2d::reg_test_ops() {
        a.reg_access(op);
        b.reg_access(op);
    }
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    l.ada = Some(a);
    l.adb = Some(b);
    l.a.rdi_req = RDI_ACTIVE;
    l.b.rdi_req = RDI_ACTIVE;
    l
}

fn run(l: &mut Link, chk: &mut Checker, max: u64, mut each: impl FnMut(&mut Link, &mut Checker)) {
    run_until(l, chk, max, &mut each, |_| true)
}

fn run_until(l: &mut Link, chk: &mut Checker, max: u64, each: &mut dyn FnMut(&mut Link, &mut Checker), stop: impl Fn(&Link) -> bool) {
    for _ in 0..max {
        l.step();
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        each(l, chk);
        if stop(l) && l.ada.as_ref().is_some_and(|a| a.done() && a.reg_done()) && l.adb.as_ref().is_some_and(|a| a.done() && a.reg_done()) {
            break;
        }
    }
}

fn text(c: &Checker) -> String {
    c.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

#[test]
fn link_status_and_header_log_2_follow_the_link() {
    let mut l = link(Adapter::new(40), Adapter::new(40));
    let mut chk = Checker::new(l.g, MS);
    run(&mut l, &mut chk, 3_000_000, |_, _| {});
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    for (me, ad) in [("A", l.ada.as_ref().unwrap()), ("B", l.adb.as_ref().unwrap())] {
        let n = ad.reg_results.len();
        let (ls, hl2) = (ad.reg_results[n - 2].2.expect("Link Status"), ad.reg_results[n - 1].2.expect("Header Log 2"));
        // Raw Format Enabled 0, Link Width x16 (2h) at 10:7, Link Speed 8 GT/s (1h) at 14:11, Link up, not training, Flit Format 3 at 25:22
        assert_eq!(ls & 1, 0, "{me}: {ls:08x}");
        assert_eq!(ls >> 7 & 0xf, 2, "{me}: {ls:08x}");
        assert_eq!(ls >> 11 & 0xf, 1, "{me}: {ls:08x}");
        assert_eq!((ls >> 15 & 1, ls >> 16 & 1), (1, 0), "{me}: {ls:08x}");
        assert_eq!(ls >> 22 & 0xf, 3, "{me}: {ls:08x}");
        assert_eq!((hl2 >> 13 & 1, hl2 >> 14 & 0xf), (1, 3), "{me}: Header Log 2 {hl2:08x}");
    }
}

#[test]
fn a_link_that_does_not_report_itself_is_rg5_alone() {
    let mut b = Adapter::new(40);
    b.flt_hw_regs = true;
    let mut l = link(Adapter::new(40), b);
    let mut chk = Checker::new(l.g, MS);
    run(&mut l, &mut chk, 3_000_000, |_, _| {});
    assert_eq!(chk.rule_ids(), vec!["UC-RG5"], "{}", text(&chk));
}

#[test]
fn a_linkerror_sets_internal_error_and_the_bit_survives_the_link_going_down() {
    // module A's packet arrives with a wrong Control Parity at B (a line error): B takes the Link to TRAINERROR, its RDI goes to LinkError, A follows
    let mut l = link(Adapter::new(40), Adapter::new(40));
    let mut chk = Checker::new(l.g, MS);
    let (mut sent, mut at, mut asked) = (false, 0, false);
    let flags = std::cell::Cell::new((false, false));
    run_until(&mut l, &mut chk, 6_000_000, &mut |l, chk| {
        let up = l.a.st == ucie::seq_table::S_ACTIVE && l.b.st == ucie::seq_table::S_ACTIVE && l.ada.as_ref().unwrap().done() && l.adb.as_ref().unwrap().done() && l.ada.as_ref().unwrap().reg_done();
        if !sent && up {
            let h = ucie::sb::reg_req_hdr(ucie::sb::OP_CFG_WR32, ucie::sb::SRC_ADAPTER, 30, 0xf, 0, Some(0x1234));
            l.a.push_sideband(h ^ (1 << 62), Some(0x1234));
            chk.declare_line_error(0);
            sent = true;
            at = l.t;
            flags.set((true, flags.get().1));
        }
        // the Link has come back (a second parameter exchange, FDI Active again): read the Uncorrectable Error Status of B
        if sent && !asked && l.t > at + 400_000 && l.a.st == ucie::seq_table::S_ACTIVE && l.b.st == ucie::seq_table::S_ACTIVE && l.ada.as_ref().unwrap().is_active() && l.ada.as_ref().unwrap().reg_done() {
            l.ada.as_mut().unwrap().reg_access(RegOp { write: false, cfg: false, addr: 0x10, data: 0 });
            asked = true;
            flags.set((flags.get().0, true));
        }
    }, |_| flags.get() == (true, true));
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    assert!(sent && l.b.stats.sb_uie == 1);
    let a = l.ada.as_ref().unwrap();
    let last = a.reg_results.last().unwrap();
    assert_eq!(last.2.map(|v| v & 4), Some(4), "B's Internal Error bit after the Link came back: {last:?}");
    assert_eq!(l.adb.as_ref().unwrap().regs.read(1, 0x10) & 4, 4);
    assert_eq!(a.regs.read(1, 0x10) & 4, 4, "A saw the LinkError too");
}

#[test]
fn the_link_control_enables_gate_the_advertised_flit_formats() {
    // both advertise all five formats; A's Link Control enables bits 14 / 15 (Standard End / Start Header), B's bits 13 / 15 (68B, Standard Start Header): the common format is Start Header
    let all = ucie::d2d::ADV_RETRY | ucie::d2d::ADV_STACK0 | ucie::d2d::ADV_STREAM | 0x1f << 23;
    let (mut a, mut b) = (Adapter::new(40), Adapter::new(40));
    a.adv = all;
    b.adv = all;
    let (a, b) = (a.with_link_control(0xc000), b.with_link_control(0xa000));
    let mut l = link(a, b);
    let mut chk = Checker::new(l.g, MS);
    chk.set_link_control(0, 0xc000);
    chk.set_link_control(1, 0xa000);
    run(&mut l, &mut chk, 3_000_000, |_, _| {});
    assert!(chk.rule_ids().is_empty(), "{:?}\n{}", chk.rule_ids(), text(&chk));
    assert_eq!((l.ada.as_ref().unwrap().fmt, l.adb.as_ref().unwrap().fmt), (4, 4), "Format 4: Standard 256B Start Header");
}

#[test]
fn a_format_without_its_enable_is_rg6_at_the_bit() {
    for bit in 13..=17u32 {
        let mut c = Checker::new(Geometry::STD16, MS);
        c.set_link_control(0, 0x3_e000 & !(1 << bit));
        c.inject(0, "AdvCap.Adapter", 0, 0xb0 | 1 << (bit + 10));
        assert_eq!(c.rule_ids(), vec!["UC-RG6"], "bit {bit}");
        let mut c = Checker::new(Geometry::STD16, MS);
        c.set_link_control(0, 0x3_e000 & !(1 << bit));
        c.inject(0, "AdvCap.Adapter", 0, 0xb0 | 0x1f << 23 & !(1 << (bit + 10)));
        assert!(!c.rule_ids().contains(&"UC-RG6"), "bit {bit}: a format that is enabled is not reported");
    }
}
