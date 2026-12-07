// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Vertical slice: 1S Read SFDP and zero-latency read, switch to 8D-8D-8D, Profile 1.0 SFDP / Read Fast / program / erase.

use xspi::bench::Rig;
use xspi::controller::{Phase, Xfer};
use xspi::device::DeviceCfg;
use xspi::proto::*;
use xspi::sfdp::Sfdp;

fn cfg(m: Mode) -> ProtoCfg {
    ProtoCfg::new(m)
}

#[test]
fn read_sfdp_1s() {
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let b = r.run(&Xfer::op(&cfg(Mode::S1), Op::ReadSfdp, 0, &[], 16));
    assert_eq!(&b[..4], b"SFDP", "{b:02x?}");
    assert_eq!(r.violations(), Vec::<String>::new());
}

#[test]
fn switch_to_8d_and_read() {
    let mut r = Rig::new(DeviceCfg::new(Profile::P1));
    let s1 = cfg(Mode::S1);
    r.run(&Xfer::op(&s1, Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&s1, Op::WriteCfg2, 0, &[2], 0));
    assert_eq!(r.dev.mode(), Mode::D8);
    let d8 = cfg(Mode::D8);
    let b = r.run(&Xfer::op(&d8, Op::ReadSfdp, 0, &[], 16));
    assert_eq!(&b[..4], b"SFDP", "{b:02x?}");
    // program and read back
    r.run(&Xfer::op(&d8, Op::Wren, 0, &[], 0));
    r.run(&Xfer::op(&d8, Op::Program, 0x100, &[0x12, 0x34, 0x56, 0x78], 0));
    r.wait_idle(&d8);
    let b = r.run(&Xfer::op(&d8, Op::ReadFast, 0x100, &[], 4));
    assert_eq!(b, vec![0x12, 0x34, 0x56, 0x78]);
    assert_eq!(r.violations(), Vec::<String>::new());
    let _ = Phase::Dummy(0);
    let _ = Sfdp::new(vec![]);
}
