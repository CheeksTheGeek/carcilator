// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! TLP header field helpers. Headers are `[u32]` DWs, DW0 first, each DW the big-endian value of its four wire bytes:
//! DW0 = Fmt[31:29] Type[28:24] TC[22:20] Attr2[18] TH[16] TD[15] EP[14] Attr[13:12] AT[11:10] Length[9:0].

pub fn fmt(h0: u32) -> u8 {
    ((h0 >> 29) & 7) as u8
}
pub fn typ(h0: u32) -> u8 {
    ((h0 >> 24) & 0x1f) as u8
}
pub fn tc(h0: u32) -> u8 {
    ((h0 >> 20) & 7) as u8
}
/// {ID-based ordering, relaxed ordering, no snoop} = {Attr[2], Attr[1], Attr[0]}: the descriptor attribute bit order.
pub fn attr3(h0: u32) -> u8 {
    ((((h0 >> 18) & 1) << 2) | ((h0 >> 12) & 3)) as u8
}
pub fn at(h0: u32) -> u8 {
    ((h0 >> 10) & 3) as u8
}
pub fn ep(h0: u32) -> bool {
    h0 >> 14 & 1 != 0
}
pub fn td(h0: u32) -> bool {
    h0 >> 15 & 1 != 0
}
/// Length in DWs, 1..=1024 (field value 0 means 1024).
pub fn length_dw(h0: u32) -> u16 {
    match (h0 & 0x3ff) as u16 {
        0 => 1024,
        n => n,
    }
}
/// Length field value for a DW count (1024 -> 0).
pub fn length_field(n: u16) -> u32 {
    u32::from(n) & 0x3ff
}
/// Header size in DWs implied by Fmt.
pub fn hdr_dws(fmt: u8) -> usize {
    3 + usize::from(fmt & 1)
}

#[allow(clippy::too_many_arguments)]
pub fn make_dw0(fmt: u8, typ: u8, tc: u8, attr3: u8, at: u8, td: bool, ep: bool, length_field: u32) -> u32 {
    u32::from(fmt) << 29
        | u32::from(typ & 0x1f) << 24
        | u32::from(tc & 7) << 20
        | u32::from((attr3 >> 2) & 1) << 18
        | u32::from(td) << 15
        | u32::from(ep) << 14
        | u32::from(attr3 & 3) << 12
        | u32::from(at & 3) << 10
        | (length_field & 0x3ff)
}
