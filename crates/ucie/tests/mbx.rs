// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Sideband Mailbox (UCIe 4.0 9.5.1.11 .. 9.5.1.16), the Register Locators (9.5.1.9 / 9.5.1.10) and the Test/Compliance Register Block (9.5.4, locator 1).

mod common;
use common::*;
use ucie::d2d::{Adapter, MbxFlt, RegOp};
use ucie::link::Link;
use ucie::pins::Geometry;

fn link(script: bool, flt: Option<MbxFlt>) -> (Link, Run) {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let a = Adapter::new(60);
    l.ada = Some(if script { a.with_mbx_script() } else { a });
    let mut b = Adapter::new(60);
    b.flt_mbx = flt;
    l.adb = Some(b);
    let r = run_checked_ad(&mut l, 6_000_000, 60);
    (l, r)
}

#[test]
fn the_mailbox_reaches_the_partners_registers_over_the_sideband() {
    let (l, r) = link(true, None);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    let a = l.ada.as_ref().unwrap();
    assert_eq!((a.mbx_ok, a.mbx_bad), (5, 0));
}

#[test]
fn a_mailbox_access_with_another_address_is_caught_by_the_mailbox_rule() {
    let (_, r) = link(true, Some(MbxFlt::WrongAddr));
    assert!(r.ids.contains(&"UC-MX1"), "{:?}", r.ids);
}

#[test]
fn a_trigger_that_never_clears_is_a_register_read_error() {
    let (_, r) = link(true, Some(MbxFlt::NeverClears));
    assert!(r.ids.contains(&"UC-RG1"), "{:?}", r.ids);
}

#[test]
fn locators_and_the_compliance_block_header_read_back() {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    let mut a = Adapter::new(60);
    let rd = |cfg: bool, addr: u32| RegOp { write: false, cfg, addr, data: 0 };
    for off in [0x1c, 0x20, 0x24, 0x28, 0x40, 0x50, 0x54] {
        a.reg_access(rd(true, off));
    }
    for addr in [0x10_0000u32, 0x10_0010, 0x10_0014, 0x10_1000, 0x10_0020, 0x10_0028, 0x10_0040] {
        a.reg_access(rd(false, addr));
    }
    // a write to the Adapter Compliance Control (RW bits) and a read back
    a.reg_access(RegOp { write: true, cfg: false, addr: 0x10_0020, data: 0x3 });
    a.reg_access(rd(false, 0x10_0020));
    // locator 2 is not present: Unsupported Request
    a.reg_access(rd(false, 0x20_0000));
    l.ada = Some(a);
    l.adb = Some(Adapter::new(60));
    let r = run_checked_ad(&mut l, 6_000_000, 60);
    assert!(r.reached && r.ids.is_empty(), "{:?}\n{}", r.ids, r.text);
    l.run_until(400_000, |l| l.ada.as_ref().unwrap().reg_done());
    let res = &l.ada.as_ref().unwrap().reg_results;
    assert_eq!(res.len(), 7 + 7 + 2 + 1);
    // Register Locator 1 Low: Register Block ID 1, offset 2 (4 KB units)
    assert_eq!(res[2].2, Some(2 << 12 | 1 << 3));
    // the Test/Compliance Register Block header: Vendor ID D2DEh, Vendor-defined ID 1
    assert_eq!(res[7].2, Some(0x1_d2de));
    assert_eq!(res[16].1, ucie::sb::ST_UR);
}
