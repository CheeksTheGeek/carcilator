// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DFE mode registers (3.5.74-3.5.79): tDFE (Table 20 note 2, 80 ns) between an MRW to a DFE register and the first RD / WR.
use super::*;

/// MRW to DFE tap-1 of DQL0 (MA 0x81), ACT, then a read / write exactly tDFE (the 13.2 rounding of 80 ns) after the MRW, or one clock earlier.
fn scenario(bad: i64, read: bool, ma: u8, op: u8) -> Vec<ddr5::Violation> {
    let mut b = ready(x8());
    let c0 = b.cyc;
    b.mrw(ma, op);
    b.idle(n(&b, "tMRD") + 1);
    b.act(bank(0, 0), 5);
    let k = n(&b, "tDFE");
    gap(&mut b, c0, k - bad);
    if read {
        b.rd(bank(0, 0), 0, false, false);
    } else {
        b.wr(bank(0, 0), 0, false, false, false, &d16(), None);
    }
    finish(b)
}

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    case!(v, "tDFE (RD after MRW to a DFE tap)", [Rule::tDFE], |bad| { scenario(bad, true, 0x81, 0x85) });
    case!(v, "tDFE (WR after MRW to a DFE tap)", [Rule::tDFE], |bad| { scenario(bad, false, 0x81, 0x85) });
    case!(v, "tDFE (RD after MRW to the DFE global settings MR111)", [Rule::tDFE], |bad| { scenario(bad, true, 111, 0x02) });
    v
}
