// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault isolation (every fault is caught by exactly its rule, none without a fault) and the boundaries of the PG353 ECC register file.
use versal_ddr4_ecc::{conformance, set_fault, Cfg, EccRegs, ErrEvent, Fault, Rule, DEAD};

fn ev(a: u64, m: u8, d: u32) -> ErrEvent {
    ErrEvent { addr: a, burst_mask: m, data: [d, d + 1, d + 2, d + 3], ecc: 0xa5 }
}

const C72: Cfg = Cfg { dq_width: 72, onoff_reset: true, ecc_test: true };

#[test]
fn every_fault_is_caught_by_exactly_its_rule() {
    set_fault(Fault::None);
    assert_eq!(conformance(), []);
    let mut bad = Vec::new();
    for &f in Fault::ALL {
        set_fault(f);
        let got = conformance();
        set_fault(Fault::None);
        if got != [f.rule().unwrap()] {
            bad.push(format!("{f:?}: want only {:?}, got {got:?}", f.rule().unwrap()));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // every rule has a fault
    for r in Rule::ALL {
        assert!(Fault::ALL.iter().any(|f| f.rule() == Some(*r)), "{r:?} has no fault");
    }
}

#[test]
fn ce_cnt_boundaries() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(C72);
    for k in 0..254 {
        r.correctable(ev(k, 1, 0));
    }
    assert_eq!(r.read(0x0c), 254);
    r.correctable(ev(0, 1, 0));
    assert_eq!(r.read(0x0c), 255);
    r.correctable(ev(0, 1, 0));
    assert_eq!(r.read(0x0c), 255, "stops at the maximum");
    r.write(0x0c, 0xfe);
    r.correctable(ev(0, 1, 0));
    assert_eq!(r.read(0x0c), 255);
}

#[test]
fn address_field_split_at_bit_55() {
    set_fault(Fault::None);
    let mut r = EccRegs::new(C72);
    r.correctable(ev(0x00ff_ffff_ffff_ffff, 0xff, 0));
    assert_eq!(r.read(0x1c0), 0xffff_ffff);
    assert_eq!(r.read(0x1c4), 0xffff_ffff);
    let mut r = EccRegs::new(C72);
    r.correctable(ev(0x0100_0000_0000_0000, 0x00, 0));
    assert_eq!(r.read(0x1c4), 0, "bit 56 of the address is not stored");
}

#[test]
fn reserved_gaps_and_neighbours() {
    set_fault(Fault::None);
    let r = EccRegs::new(C72);
    for o in [0x10, 0x9c, 0x110, 0x17c, 0x184, 0x1bc, 0x1c8, 0x1fc, 0x210, 0x27c, 0x284, 0x2bc, 0x2c8, 0x2fc, 0x300, 0x30c, 0x310, 0x340, 0x37c, 0x380, 0x384, 0x1000] {
        assert_eq!(r.read(o), DEAD, "offset {o:#x}");
    }
    for o in [0x00, 0x04, 0x08, 0x0c, 0x100, 0x104, 0x180, 0x1c0, 0x1c4, 0x200, 0x204, 0x280, 0x2c0, 0x2c4] {
        assert_ne!(r.read(o), DEAD, "offset {o:#x}");
    }
}

#[test]
fn ecc_width_and_fault_inject_boundaries() {
    set_fault(Fault::None);
    let wide = Cfg { dq_width: 144, ..C72 };
    let mut r = EccRegs::new(wide);
    r.correctable(ErrEvent { ecc: 0xffff, ..ev(0, 0, 0) });
    assert_eq!(r.read(0x180), 0xffff);
    let mut r = EccRegs::new(C72);
    r.correctable(ErrEvent { ecc: 0xffff, ..ev(0, 0, 0) });
    assert_eq!(r.read(0x180), 0xff);
    let mut r = EccRegs::new(wide);
    for (o, k) in [(0x300, 0usize), (0x304, 1), (0x308, 2), (0x30c, 3)] {
        r.write(o, 0x1000 + k as u32);
    }
    assert_eq!(r.fi_d, [0x1000, 0x1001, 0x1002, 0x1003]);
}
