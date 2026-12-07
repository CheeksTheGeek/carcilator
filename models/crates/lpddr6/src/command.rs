// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode from the four CA samples of JESD209-6 §7.1 Table 254 (R1, F1, R2, F2). Exhaustively tested against docs/ref/lpddr6/commands.toml.

use crate::pins::Bits;

/// The four samples of a two-cycle command: CS and CA[3:0] at the first rising edge, CA[3:0] at the first falling edge, CS and CA[3:0] at the second rising edge, CA[3:0] at the second falling edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub cs1: Bits,
    pub r1: Bits,
    pub f1: Bits,
    pub cs2: Bits,
    pub r2: Bits,
    pub f2: Bits,
}

/// A decoded command. Bank = BG[1:0] * 4 + BA[1:0].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Pde,
    PdxNt,
    Sre { pd: bool },
    Srx,
    Pre { ab: bool, bank: u8, sc: u8 },
    /// Dual-bank refresh of (bank, other) or all banks; `rfm` = refresh management.
    Ref { ab: bool, rfm: bool, bank: u8, other: u8, sc: u8 },
    /// ACT-1 carries row bits R16..R11.
    Act1 { row_hi: u8, bank: u8, sc: u8 },
    /// ACT-2 carries row bits R10..R0.
    Act2 { row_lo: u16 },
    /// Write (`long` = BL48); `target` is false when CS was low at R2 (non-target NT-ODT indication).
    Wr { long: bool, ws: bool, ap: bool, col: u8, bank: u8, sc: u8, target: bool },
    Rd { long: bool, ws: bool, ap: bool, col: u8, bank: u8, sc: u8 },
    Cas { ws: bool, ws_off: bool },
    Mrr { ws: bool, ma: u8, sc: u8 },
    Mpc { op: u8 },
    Mrw1 { ma: u8, bc: bool },
    Mrw2 { op: u8 },
    Wff { ws: bool, target: bool },
    Rff { ws: bool },
    Rdc { ws: bool },
    Rfu,
}

/// Why a frame could not be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// A defined-level (V) or opcode bit was X/Z.
    Unknown,
}

fn bit(b: &Bits, i: u32) -> Result<bool, DecodeError> {
    b.get(i).ok_or(DecodeError::Unknown)
}

fn nib(b: &Bits) -> Result<u8, DecodeError> {
    if b.is_known(0xf) { Ok((b.val & 0xf) as u8) } else { Err(DecodeError::Unknown) }
}

/// Decode a frame. `parity` = CA parity mode is on: the CA3 sample at R1 is then the parity bit, not WS (WCK always on is mandatory in that mode, 7.8.26.1).
/// PDX-NT has no pin pattern of its own (CS high at R1 with CA0 any level): it is recognised by the device state, never returned here.
pub fn decode(f: &Frame, parity: bool) -> Result<Cmd, DecodeError> {
    if !bit(&f.cs1, 0)? {
        return Ok(Cmd::Des);
    }
    let (a0, a1, a2) = (bit(&f.r1, 0)?, bit(&f.r1, 1)?, bit(&f.r1, 2)?);
    let ws_r1 = if parity { false } else { bit(&f.r1, 3)? };
    let f1 = nib(&f.f1)?;
    let (c0, c1, c2) = (f1 & 1 != 0, f1 & 2 != 0, f1 & 4 != 0);
    let c3 = f1 & 8 != 0;
    let r2 = nib(&f.r2)?;
    let f2 = nib(&f.f2)?;
    let bank = f2;
    let target = f.cs2.level() == Some(true);
    let ma_op = (r2 << 4) | f2;
    match (a0, a1, a2) {
        (false, false, false) => match (c0, c1, c2) {
            (false, false, false) => Ok(Cmd::Nop),
            (false, true, false) => Ok(Cmd::Pde),
            (false, false, true) => Ok(Cmd::Sre { pd: c3 }),
            (false, true, true) => Ok(Cmd::Srx),
            (true, true, _) => Ok(Cmd::Pre { ab: r2 & 8 != 0, bank, sc: c3 as u8 }),
            (true, false, rfm) => {
                let dbg = (r2 & 1) | ((r2 >> 1) & 1) << 1;
                Ok(Cmd::Ref { ab: r2 & 8 != 0, rfm, bank, other: dbg << 2 | (bank & 3), sc: c3 as u8 })
            }
        },
        (true, true, true) => {
            if c0 {
                // ACT-1: F1 CA1 = R15, CA2 = R16, R2 = R11..R14
                let hi = (r2 & 0xf) | ((f1 >> 1) & 1) << 4 | ((f1 >> 2) & 1) << 5;
                Ok(Cmd::Act1 { row_hi: hi, bank, sc: c3 as u8 })
            } else {
                // ACT-2: F1 CA1..CA3 = R8..R10, R2 = R4..R7, F2 = R0..R3
                Ok(Cmd::Act2 { row_lo: (f2 as u16) | (r2 as u16) << 4 | (((f1 >> 1) & 7) as u16) << 8 })
            }
        }
        // WR-S (H L H), WR-L (L L H): a2 high; RD-S (H H L), RD-L (L H L): a1 high, a2 low
        (a0, false, true) | (a0, true, false) => {
            let long = !a0;
            let col = (if long { 0 } else { c0 as u8 }) | (c1 as u8) << 1 | r2 << 2;
            if a2 {
                Ok(Cmd::Wr { long, ws: ws_r1, ap: c2, col, bank, sc: c3 as u8, target })
            } else {
                Ok(Cmd::Rd { long, ws: ws_r1, ap: c2, col, bank, sc: c3 as u8 })
            }
        }
        (true, false, false) => match (c0, c1, c2) {
            (true, true, true) => Ok(Cmd::Cas { ws: bit(&f.r1, 3)?, ws_off: c3 }),
            (false, true, true) => Ok(Cmd::Mrr { ws: ws_r1, ma: ma_op, sc: c3 as u8 }),
            (true, false, true) => Ok(Cmd::Mpc { op: ma_op }),
            (false, false, true) => Ok(Cmd::Mrw1 { ma: ma_op, bc: c3 }),
            (true, true, false) => Ok(Cmd::Mrw2 { op: ma_op }),
            (false, true, false) => Ok(Cmd::Wff { ws: ws_r1, target }),
            (true, false, false) => Ok(Cmd::Rff { ws: ws_r1 }),
            (false, false, false) => Ok(Cmd::Rdc { ws: ws_r1 }),
        },
        (false, true, true) => Ok(Cmd::Rfu),
    }
}

/// Even parity bit of the CA bits of a frame, excluding the parity position (CA3 at R1, or CA3 at R2 for CAS): 7.8.26.1.
pub fn parity_bit(f: &Frame, is_cas: bool) -> Option<bool> {
    let mut ones = 0u32;
    for (b, skip) in [(&f.r1, !is_cas), (&f.f1, false), (&f.r2, is_cas), (&f.f2, false)] {
        if !b.is_known(0xf) {
            return None;
        }
        let v = if skip { b.val & 7 } else { b.val & 0xf };
        ones += v.count_ones();
    }
    Some(ones & 1 == 1)
}

/// Encode a command into a frame (the controller side; used by tests, the KAT of commands.toml and by tools).
pub fn encode(c: &Cmd) -> Frame {
    let k = Bits::known;
    let mut cs1 = 1u32;
    let (mut r1, mut f1, mut r2, mut f2) = (0u32, 0u32, 0u32, 0u32);
    let mut cs2 = 1u32;
    let bank_f2 = |b: u8| -> u32 {
        let (ba, bg) = (b & 3, (b >> 2) & 3);
        (ba & 1) as u32 | ((ba >> 1) as u32) << 1 | ((bg & 1) as u32) << 2 | ((bg >> 1) as u32) << 3
    };
    // R1 CA[2:0] patterns as (CA0 | CA1 << 1 | CA2 << 2)
    match *c {
        Cmd::Des => cs1 = 0,
        Cmd::Nop => {}
        Cmd::Pde => f1 = 0b0010,
        Cmd::PdxNt => {
            r1 = 1;
            f1 = 0;
        }
        Cmd::Sre { pd } => f1 = 0b0100 | (pd as u32) << 3,
        Cmd::Srx => f1 = 0b0110,
        Cmd::Pre { ab, bank, sc } => {
            f1 = 0b0011 | (sc as u32) << 3;
            r2 = (ab as u32) << 3;
            f2 = bank_f2(bank);
        }
        Cmd::Ref { ab, rfm, bank, other, sc } => {
            f1 = 0b0001 | (rfm as u32) << 2 | (sc as u32) << 3;
            r2 = ((other >> 2) as u32 & 3) | (ab as u32) << 3;
            f2 = bank_f2(bank);
        }
        Cmd::Act1 { row_hi, bank, sc } => {
            r1 = 0b0111;
            f1 = 1 | ((row_hi as u32 >> 4) & 1) << 1 | ((row_hi as u32 >> 5) & 1) << 2 | (sc as u32) << 3;
            r2 = row_hi as u32 & 0xf;
            f2 = bank_f2(bank);
        }
        Cmd::Act2 { row_lo } => {
            r1 = 0b0111;
            f1 = ((row_lo as u32 >> 8) & 7) << 1;
            r2 = (row_lo as u32 >> 4) & 0xf;
            f2 = row_lo as u32 & 0xf;
        }
        Cmd::Wr { long, ws, ap, col, bank, sc, target } => {
            r1 = if long { 0b0100 } else { 0b0101 } | (ws as u32) << 3;
            f1 = (if long { 0 } else { col as u32 & 1 }) | (((col as u32) >> 1) & 1) << 1 | (ap as u32) << 2 | (sc as u32) << 3;
            r2 = (col as u32 >> 2) & 0xf;
            f2 = bank_f2(bank);
            cs2 = target as u32;
        }
        Cmd::Rd { long, ws, ap, col, bank, sc } => {
            r1 = if long { 0b0010 } else { 0b0011 } | (ws as u32) << 3;
            f1 = (if long { 0 } else { col as u32 & 1 }) | (((col as u32) >> 1) & 1) << 1 | (ap as u32) << 2 | (sc as u32) << 3;
            r2 = (col as u32 >> 2) & 0xf;
            f2 = bank_f2(bank);
        }
        Cmd::Cas { ws, ws_off } => {
            r1 = 0b0001 | (ws as u32) << 3;
            f1 = 0b0111 | (ws_off as u32) << 3;
        }
        Cmd::Mrr { ws, ma, sc } => {
            r1 = 0b0001 | (ws as u32) << 3;
            f1 = 0b0110 | (sc as u32) << 3;
            r2 = (ma as u32 >> 4) & 0xf;
            f2 = ma as u32 & 0xf;
        }
        Cmd::Mpc { op } => {
            r1 = 0b0001;
            f1 = 0b0101;
            r2 = (op as u32 >> 4) & 0xf;
            f2 = op as u32 & 0xf;
        }
        Cmd::Mrw1 { ma, bc } => {
            r1 = 0b0001;
            f1 = 0b0100 | (bc as u32) << 3;
            r2 = (ma as u32 >> 4) & 0xf;
            f2 = ma as u32 & 0xf;
        }
        Cmd::Mrw2 { op } => {
            r1 = 0b0001;
            f1 = 0b0011;
            r2 = (op as u32 >> 4) & 0xf;
            f2 = op as u32 & 0xf;
        }
        Cmd::Wff { ws, target } => {
            r1 = 0b0001 | (ws as u32) << 3;
            f1 = 0b0010;
            cs2 = target as u32;
        }
        Cmd::Rff { ws } => {
            r1 = 0b0001 | (ws as u32) << 3;
            f1 = 0b0001;
        }
        Cmd::Rdc { ws } => {
            r1 = 0b0001 | (ws as u32) << 3;
            f1 = 0;
        }
        Cmd::Rfu => r1 = 0b0110,
    }
    Frame { cs1: k(cs1), r1: k(r1), f1: k(f1), cs2: k(cs2), r2: k(r2), f2: k(f2) }
}
