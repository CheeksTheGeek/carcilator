// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! ODT offsets (5.3.1 Tables 96-101, 386): ODTLoff - ODTLon >= BL/2 means the ODTLoff offset may not be below the ODTLon offset.
use super::*;

pub fn cases() -> Cases {
    let mut v: Cases = vec![];
    // MR37 / MR38: on code 110 (+1) with off code 100 (+1) is the limit (equal offsets); off code 101 (0) is one step below it
    case!(v, "MR(ODTL) MR37", [Rule::mr_odtl], |bad| {
        let mut b = ready(x8());
        b.mrw(37, (if bad == 1 { 0b101 } else { 0b100 }) << 3 | 0b110);
        finish(b)
    });
    case!(v, "MR(ODTL) MR38", [Rule::mr_odtl], |bad| {
        let mut b = ready(x8());
        b.mrw(38, (if bad == 1 { 0b101 } else { 0b100 }) << 3 | 0b110);
        finish(b)
    });
    // MR39: on code 110 (+1), off code 100 (+1) at the limit, 101 (0) one below
    case!(v, "MR(ODTL) MR39", [Rule::mr_odtl], |bad| {
        let mut b = ready(x8());
        b.mrw(39, (if bad == 1 { 0b101 } else { 0b100 }) << 3 | 0b110);
        finish(b)
    });
    v
}
