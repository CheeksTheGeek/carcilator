// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Maximum power saving mode (4.12): tMPSMX (Table 277) after the exit MRW, for a command and for an MRW.
use super::*;

/// MR2 = 0x10 (single-cycle CS_n, ready()'s setting) | 0x08 (MPSM enable, OP[3]).
pub const MR2_MPSM: u8 = 0x1c;
pub const MR2_NORMAL: u8 = 0x14;

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tMPSMX (ACT after the exit MRW)", [Rule::tMPSMX], |bad| {
        let mut b = ready(x8());
        b.mrw(2, MR2_MPSM);
        b.idle(80);
        let c0 = b.cyc;
        b.mrw(2, MR2_NORMAL);
        let k = n(&b, "tMRD");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    case!(v, "tMPSMX (MRW after the exit MRW)", [Rule::tMPSMX], |bad| {
        let mut b = ready(x8());
        b.mrw(2, MR2_MPSM);
        b.idle(80);
        let c0 = b.cyc;
        b.mrw(2, MR2_NORMAL);
        let k = n(&b, "tMRD");
        gap(&mut b, c0, k - bad);
        b.mrw(10, 0x30);
        finish(b)
    });
    // Device 15 MPSM enable (MR2 OP[5]) acts on the device whose PDA Enumerate ID is 1111 (Table 276)
    case!(v, "tMPSMX (exit by the device 15 bit)", [Rule::tMPSMX], |bad| {
        let mut b = ready(x8());
        b.mrw(2, MR2_NORMAL | 0x20);
        b.idle(80);
        let c0 = b.cyc;
        b.mrw(2, MR2_NORMAL);
        let k = n(&b, "tMRD");
        gap(&mut b, c0, k - bad);
        b.act(bank(0, 0), 5);
        finish(b)
    });
    v
}
