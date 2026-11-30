// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command encodings of the internal HBM4 channel interface: row R[9:0] and column C[7:0] (JESD330-4 §6.3.1 Tables 37-39, p.58-60),
//! decode and encode (the encoders are used by the pin-level host driver and the tests). Bit i of a value is pin R_i / C_i.

/// A decoded row command (one CK edge slot).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowCmd {
    Rnop,
    /// First slot of ACT (rising edge): PC, SID, BA.
    ActP1 { pc: u8, sid: u8, ba: u8 },
    Prepb { pc: u8, sid: u8, ba: u8 },
    Preab { pc: u8 },
    Refpb { pc: u8, sid: u8, ba: u8 },
    /// REFab; `ecs_low` = R4 low (ECS operations requested, Table 57).
    Refab { pc: u8, ecs_low: bool },
    Rfmpb { pc: u8, sid: u8, ba: u8 },
    Rfmab { pc: u8 },
    Pde,
    Sre { ecs_low: bool },
    /// Reserved encoding.
    Rfu,
}

/// A decoded column command (both edge slots).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColCmd {
    Cnop,
    Rd { pc: u8, sid: u8, ba: u8, col: u8, ap: bool },
    Wr { pc: u8, sid: u8, ba: u8, col: u8, ap: bool },
    Mrs { ma: u8, op: u8 },
    Rfu,
}

fn b(v: u32, i: u32) -> u8 {
    ((v >> i) & 1) as u8
}

pub fn decode_row(r: u16) -> RowCmd {
    let r = r as u32;
    let (r0, r1, r2, r3) = (b(r, 0), b(r, 1), b(r, 2), b(r, 3));
    let sid = b(r, 4) | (b(r, 5) << 1);
    let ba = b(r, 6) | (b(r, 7) << 1) | (b(r, 8) << 2) | (b(r, 9) << 3);
    match (r0, r1, r2) {
        (1, 1, 1) => {
            if r3 == 1 {
                RowCmd::Rnop
            } else {
                RowCmd::Rfu
            }
        }
        (1, 1, 0) => {
            if b(r, 8) == 0 {
                RowCmd::Refab { pc: r3, ecs_low: b(r, 4) == 0 }
            } else {
                RowCmd::Rfmab { pc: r3 }
            }
        }
        (1, 0, 0) => RowCmd::Prepb { pc: r3, sid, ba },
        (1, 0, 1) => RowCmd::Preab { pc: r3 },
        (0, 0, 0) => RowCmd::Refpb { pc: r3, sid, ba },
        (0, 0, 1) => RowCmd::Rfmpb { pc: r3, sid, ba },
        (0, 1, 0) => {
            if r3 == 1 {
                RowCmd::Pde
            } else {
                RowCmd::Sre { ecs_low: b(r, 4) == 0 }
            }
        }
        _ => RowCmd::ActP1 { pc: r3, sid, ba },
    }
}

fn pack_bank(sid: u8, ba: u8) -> u16 {
    ((sid & 1) as u16) << 4 | (((sid >> 1) & 1) as u16) << 5 | ((ba & 1) as u16) << 6 | (((ba >> 1) & 1) as u16) << 7 | (((ba >> 2) & 1) as u16) << 8 | (((ba >> 3) & 1) as u16) << 9
}

pub const R_RNOP: u16 = 0b00_0000_1111;
pub fn encode_row(c: RowCmd) -> u16 {
    let pc = |p: u8| (p as u16 & 1) << 3;
    match c {
        RowCmd::Rnop => R_RNOP,
        RowCmd::ActP1 { pc: p, sid, ba } => 0b110 | pc(p) | pack_bank(sid, ba), // R0=L R1=H R2=H
        RowCmd::Prepb { pc: p, sid, ba } => 0b001 | pc(p) | pack_bank(sid, ba), // H L L
        RowCmd::Preab { pc: p } => 0b101 | pc(p),                                // H L H
        RowCmd::Refpb { pc: p, sid, ba } => pc(p) | pack_bank(sid, ba),          // L L L
        RowCmd::Refab { pc: p, ecs_low } => 0b011 | pc(p) | if ecs_low { 0 } else { 1 << 4 }, // H H L, R8 = L
        RowCmd::Rfmpb { pc: p, sid, ba } => 0b100 | pc(p) | pack_bank(sid, ba), // L L H
        RowCmd::Rfmab { pc: p } => 0b011 | pc(p) | (1 << 8),                     // H H L, R8 = H
        RowCmd::Pde => 0b010 | (1 << 3),                                         // L H L H
        RowCmd::Sre { ecs_low } => 0b010 | if ecs_low { 0 } else { 1 << 4 },     // L H L L
        RowCmd::Rfu => 0b0111,                                                    // H H H L
    }
}

/// The two later slots of ACT: (falling edge, rising edge) given the row address and DRFM flag.
pub fn encode_act_tail(row: u32, drfm: bool) -> (u16, u16) {
    let ra8_14 = ((row >> 8) & 0x7F) as u16;
    let part2 = 0b11 | (ra8_14 << 2) | ((drfm as u16) << 9);
    let part3 = 0b11 | (((row & 0xFF) as u16) << 2);
    (part2, part3)
}

/// ACT slots 2 and 3: `None` when R0/R1 are not both HIGH. Returns (RA8..RA14, DRFM) from the falling slot, RA0..RA7 from the rising slot.
pub fn decode_act_part2(r: u16) -> Option<(u32, bool)> {
    if r & 3 != 3 {
        return None;
    }
    Some((((r >> 2) & 0x7F) as u32, (r >> 9) & 1 == 1))
}
pub fn decode_act_part3(r: u16) -> Option<u32> {
    if r & 3 != 3 {
        return None;
    }
    Some(((r >> 2) & 0xFF) as u32)
}

/// Column command: the two edge slots (rising, falling), bit i = C_i.
pub fn decode_col(e0: u8, e1: u8) -> ColCmd {
    let (c0, c1, c2, c3) = (b(e0 as u32, 0), b(e0 as u32, 1), b(e0 as u32, 2), b(e0 as u32, 3));
    let pc = b(e0 as u32, 4);
    let sid = b(e0 as u32, 5) | (b(e0 as u32, 6) << 1);
    let ba = b(e0 as u32, 7) | (b(e1 as u32, 0) << 1) | (b(e1 as u32, 1) << 2) | (b(e1 as u32, 2) << 3);
    let col = e1 >> 3;
    match (c0, c1, c2) {
        (1, 1, 1) => ColCmd::Cnop,
        (1, 0, 1) => {
            if c3 == 0 {
                ColCmd::Rd { pc, sid, ba, col, ap: false }
            } else {
                ColCmd::Rd { pc, sid, ba, col, ap: true }
            }
        }
        (1, 0, 0) => ColCmd::Wr { pc, sid, ba, col, ap: c3 == 1 },
        (0, 0, 0) => {
            let ma = b(e0 as u32, 7) | (b(e1 as u32, 0) << 1) | (b(e1 as u32, 1) << 2) | (b(e1 as u32, 2) << 3) | (b(e0 as u32, 3) << 4);
            let op = (e1 >> 3) | (b(e0 as u32, 4) << 5) | (b(e0 as u32, 5) << 6) | (b(e0 as u32, 6) << 7);
            ColCmd::Mrs { ma, op }
        }
        _ => ColCmd::Rfu,
    }
}

/// Encode a column command into (rising slot, falling slot).
pub fn encode_col(c: ColCmd) -> (u8, u8) {
    let bank = |sid: u8, ba: u8, pc: u8| -> (u8, u8) {
        let e0 = ((pc & 1) << 4) | ((sid & 1) << 5) | (((sid >> 1) & 1) << 6) | ((ba & 1) << 7);
        let e1 = ((ba >> 1) & 1) | (((ba >> 2) & 1) << 1) | (((ba >> 3) & 1) << 2);
        (e0, e1)
    };
    match c {
        ColCmd::Cnop => (0b111, 0),
        ColCmd::Rd { pc, sid, ba, col, ap } => {
            let (e0, e1) = bank(sid, ba, pc);
            (e0 | 0b101 | if ap { 1 << 3 } else { 0 }, e1 | (col << 3))
        }
        ColCmd::Wr { pc, sid, ba, col, ap } => {
            let (e0, e1) = bank(sid, ba, pc);
            (e0 | 0b001 | if ap { 1 << 3 } else { 0 }, e1 | (col << 3))
        }
        ColCmd::Mrs { ma, op } => {
            // C0..C2 = L L L; MA4 = C3, OP5 = C4, OP6 = C5, OP7 = C6, MA0 = C7; second: MA1 MA2 MA3 OP0..OP4
            let e0 = (((ma >> 4) & 1) << 3) | (((op >> 5) & 1) << 4) | (((op >> 6) & 1) << 5) | (((op >> 7) & 1) << 6) | ((ma & 1) << 7);
            let e1 = (((ma >> 1) & 1) as u8) | (((ma >> 2) & 1) << 1) | (((ma >> 3) & 1) << 2) | ((op & 0x1F) << 3);
            (e0, e1)
        }
        ColCmd::Rfu => (0b011, 0),
    }
}

/// Abbreviations used in violation reports.
pub fn row_name(c: &RowCmd) -> &'static str {
    match c {
        RowCmd::Rnop => "RNOP",
        RowCmd::ActP1 { .. } => "ACT",
        RowCmd::Prepb { .. } => "PREpb",
        RowCmd::Preab { .. } => "PREab",
        RowCmd::Refpb { .. } => "REFpb",
        RowCmd::Refab { .. } => "REFab",
        RowCmd::Rfmpb { .. } => "RFMpb",
        RowCmd::Rfmab { .. } => "RFMab",
        RowCmd::Pde => "PDE",
        RowCmd::Sre { .. } => "SRE",
        RowCmd::Rfu => "RFU",
    }
}
pub fn col_name(c: &ColCmd) -> &'static str {
    match c {
        ColCmd::Cnop => "CNOP",
        ColCmd::Rd { ap: false, .. } => "RD",
        ColCmd::Rd { ap: true, .. } => "RDA",
        ColCmd::Wr { ap: false, .. } => "WR",
        ColCmd::Wr { ap: true, .. } => "WRA",
        ColCmd::Mrs { .. } => "MRS",
        ColCmd::Rfu => "RFU",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_roundtrip() {
        for pc in 0..2u8 {
            for sid in 0..4u8 {
                for ba in 0..16u8 {
                    for c in [
                        RowCmd::ActP1 { pc, sid, ba },
                        RowCmd::Prepb { pc, sid, ba },
                        RowCmd::Refpb { pc, sid, ba },
                        RowCmd::Rfmpb { pc, sid, ba },
                    ] {
                        assert_eq!(decode_row(encode_row(c)), c);
                    }
                }
            }
            for c in [RowCmd::Preab { pc }, RowCmd::Refab { pc, ecs_low: true }, RowCmd::Refab { pc, ecs_low: false }, RowCmd::Rfmab { pc }] {
                assert_eq!(decode_row(encode_row(c)), c);
            }
        }
        for c in [RowCmd::Rnop, RowCmd::Pde, RowCmd::Sre { ecs_low: true }, RowCmd::Sre { ecs_low: false }, RowCmd::Rfu] {
            assert_eq!(decode_row(encode_row(c)), c);
        }
    }

    #[test]
    fn col_roundtrip() {
        for pc in 0..2u8 {
            for sid in 0..4u8 {
                for ba in 0..16u8 {
                    for col in [0u8, 1, 17, 31] {
                        for ap in [false, true] {
                            for c in [ColCmd::Rd { pc, sid, ba, col, ap }, ColCmd::Wr { pc, sid, ba, col, ap }] {
                                let (e0, e1) = encode_col(c);
                                assert_eq!(decode_col(e0, e1), c);
                            }
                        }
                    }
                }
            }
        }
        for ma in 0..32u8 {
            for op in [0u8, 0xFF, 0x5A, 0xA5, 0x80, 0x01] {
                let (e0, e1) = encode_col(ColCmd::Mrs { ma, op });
                assert_eq!(decode_col(e0, e1), ColCmd::Mrs { ma, op });
            }
        }
    }

    #[test]
    fn act_tail_roundtrip() {
        for row in [0u32, 1, 0xFF, 0x100, 0x3FFF, 0x2AAA] {
            let (p2, p3) = encode_act_tail(row, row & 1 == 1);
            let (hi, d) = decode_act_part2(p2).unwrap();
            let lo = decode_act_part3(p3).unwrap();
            assert_eq!(hi << 8 | lo, row);
            assert_eq!(d, row & 1 == 1);
        }
    }
}
