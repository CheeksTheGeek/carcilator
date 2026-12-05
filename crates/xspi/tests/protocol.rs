// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Protocol rules XSPI-P1..P8: each has a legal transaction at the limit (no violation), a faulty one reporting exactly the rule
//! (negative), run on the rig (controller + device + checker). The numbers in the table below are bit-exact limits (a one-bit change).

use xspi::bench::Rig;
use xspi::controller::{Phase, Xfer};
use xspi::device::DeviceCfg;
use xspi::proto::*;
use xspi::rules::Rule;

/// Rules covered by this file (checked against the catalogue by tests/catalogue.rs).
pub const COVERED: &[&str] = &["ExtMismatch", "NoData", "AddrLsb", "NoWren", "P2ExtBits", "P2Reserved", "SfdpAlign", "TruncCmd"];

fn rig_d8(profile: Profile) -> Rig {
    let mut r = Rig::new(DeviceCfg::new(profile));
    let s1 = ProtoCfg::new(Mode::S1);
    r.run(&Xfer::op(&s1, Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&s1, Op::WriteCfg2, 0, &[2], 0));
    assert_eq!(r.dev.mode(), Mode::D8);
    assert!(r.chk.violations().is_empty());
    r
}

fn rules(r: &Rig) -> Vec<Rule> {
    let mut v: Vec<Rule> = r.chk.violations().iter().map(|v| v.rule).collect();
    v.dedup();
    v
}

fn d8() -> ProtoCfg {
    ProtoCfg::new(Mode::D8)
}

#[test]
fn p1_extension_must_be_the_inverse() {
    let mut r = rig_d8(Profile::P1);
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    assert!(rules(&r).is_empty(), "at the limit (the inverse)");
    let mut x = Xfer::op(&d8(), Op::Wren, 0, &[], 0);
    x.phases[1] = Phase::Ext(!0x06 ^ 0x01);
    r.run(&x);
    assert_eq!(rules(&r), vec![Rule::ExtMismatch]);
    // the repeated command is not the inverse either (policy Inverse)
    let mut r2 = rig_d8(Profile::P1);
    let mut x = Xfer::op(&d8(), Op::Wren, 0, &[], 0);
    x.phases[1] = Phase::Ext(0x06);
    r2.run(&x);
    assert_eq!(rules(&r2), vec![Rule::ExtMismatch]);
    // the device ignored the command: no write enable
    assert_eq!(r2.dev.status() & 2, 0);
}

#[test]
fn p2_data_units_are_required() {
    for (mode, n, ok) in [(Mode::S1, 1usize, true), (Mode::S1, 0, false), (Mode::D8, 2, true), (Mode::D8, 0, false)] {
        let mut r = if mode == Mode::D8 { rig_d8(Profile::P1) } else { Rig::new(DeviceCfg::new(Profile::P1)) };
        let c = ProtoCfg::new(mode);
        r.run(&Xfer::op(&c, Op::Wren, 0, &[], 0));
        let data = vec![0x55u8; n];
        r.run(&Xfer::op(&c, Op::Program, 0x40, &data, 0));
        let v = rules(&r);
        if ok {
            assert!(v.is_empty(), "{mode:?} {n} bytes: {v:?}");
        } else {
            assert_eq!(v, vec![Rule::NoData], "{mode:?}");
        }
    }
}

#[test]
fn p3_address_bit0_is_zero_in_ddr_modes() {
    let mut r = rig_d8(Profile::P1);
    r.run(&Xfer::op(&d8(), Op::ReadFast, 0x100, &[], 4));
    assert!(rules(&r).is_empty());
    r.run(&Xfer::op(&d8(), Op::ReadFast, 0x101, &[], 4));
    assert_eq!(rules(&r), vec![Rule::AddrLsb]);
}

#[test]
fn p4_category_2_commands_need_a_write_enable() {
    let mut r = rig_d8(Profile::P1);
    r.run(&Xfer::op(&d8(), Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8(), Op::Program, 0x40, &[1, 2], 0));
    assert!(rules(&r).is_empty());
    r.wait_idle(&d8());
    r.run(&Xfer::op(&d8(), Op::Program, 0x40, &[1, 2], 0));
    assert_eq!(rules(&r), vec![Rule::NoWren]);
    // 1S as well
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    r.run(&Xfer::op(&ProtoCfg::new(Mode::S1), Op::Erase4, 0, &[], 0));
    assert_eq!(rules(&r), vec![Rule::NoWren]);
}

#[test]
fn p5_p2_command_extension_bits() {
    let mut r = rig_d8(Profile::P2);
    r.run(&Xfer::p2(0x3F, 0x555, 0, &[0x00, 0x70], 0));
    assert!(rules(&r).is_empty());
    r.run(&Xfer::p2(0x3E, 0x555, 0, &[0x00, 0x70], 0));
    assert_eq!(rules(&r), vec![Rule::P2ExtBits]);
}

#[test]
fn p6_p2_reserved_column_bits() {
    let mut r = rig_d8(Profile::P2);
    let mut x = Xfer::p2(0x3F, 0x555, 0, &[0x00, 0x70], 0);
    r.run(&x);
    assert!(rules(&r).is_empty());
    // bit 3 of the modifier is the first reserved column bit
    x.phases[1] = Phase::Out(vec![0x00, 0x00, 0xAA, 0x01, 0x05]);
    r.run(&x);
    assert_eq!(rules(&r), vec![Rule::P2Reserved]);
}

#[test]
fn p7_sfdp_reads_are_4_byte_aligned() {
    let mut r = rig_d8(Profile::P1);
    r.run(&Xfer::op(&d8(), Op::ReadSfdp, 4, &[], 8));
    assert!(rules(&r).is_empty());
    r.run(&Xfer::op(&d8(), Op::ReadSfdp, 2, &[], 8));
    assert_eq!(rules(&r), vec![Rule::SfdpAlign]);
}

#[test]
fn p8_the_modifier_phase_is_complete() {
    let mut r = rig_d8(Profile::P1);
    r.run(&Xfer::op(&d8(), Op::Rdsr, 0, &[], 2));
    assert!(rules(&r).is_empty());
    let mut x = Xfer::op(&d8(), Op::Rdsr, 0, &[], 2);
    x.phases = vec![x.phases[0].clone(), x.phases[1].clone(), Phase::Out(vec![0, 0])];
    r.run(&x);
    assert_eq!(rules(&r), vec![Rule::TruncCmd]);
    // 1S: command byte only for an address-carrying command
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let s1 = ProtoCfg::new(Mode::S1);
    let mut x = Xfer::op(&s1, Op::ReadSfdp, 0, &[], 4);
    x.phases = vec![x.phases[0].clone(), Phase::Out(vec![0, 0])];
    r.run(&x);
    assert_eq!(rules(&r), vec![Rule::TruncCmd]);
}
