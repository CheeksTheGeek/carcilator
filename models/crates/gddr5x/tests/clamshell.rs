// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Clamshell (two x16 devices, MF = 0 and MF = 1, sharing the command and address pins; JESD232A.01 clause 9.5, 6.11): the MR15 mode register
//! enable bits steer MODE REGISTER SET to one of the two devices, and the x16 byte map follows MF.

mod common;
use common::*;
use gddr5x::{Density, Width};

fn up(mf: bool) -> Ctl {
    let mut cf = cfg(Width::X16, Density::Gb4, 1);
    cf.mf = mf;
    let mut c = Ctl::new(cf);
    c.bring_up();
    c
}

#[test]
fn mr15_steers_mode_register_writes_to_one_device() {
    for mf in [false, true] {
        let mut c = up(mf);
        // MR15 A8 = 1 disables MRS of the MF = 0 device, A9 = 1 that of the MF = 1 device
        let (mine, other) = if mf { (0x200, 0x100) } else { (0x100, 0x200) };
        let before = c.dev.mode_registers().reg[5];
        c.mrs(15, mine);
        c.mrs(5, 0x2A5);
        assert_eq!(c.dev.mode_registers().reg[5], before, "MF={mf}: MRS must be ignored while disabled by MR15");
        c.mrs(15, other);
        c.mrs(5, 0x2A5);
        assert_eq!(c.dev.mode_registers().reg[5], 0x2A5, "MF={mf}: MRS must be accepted when MR15 disables the other device");
        c.mrs(15, 0);
        assert!(c.violations().is_empty(), "{:?}", c.violations());
    }
}

#[test]
fn x16_byte_map_follows_mf() {
    for (mf, mask) in [(false, 0b0101u8), (true, 0b1010u8)] {
        let c = up(mf);
        assert_eq!(c.cfg.byte_mask(), mask);
        assert!(c.dev.is_x16());
    }
}
