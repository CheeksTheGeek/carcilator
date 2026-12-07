// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD212C.01 7.1 Table 17; docs/ref/gddr5/commands.toml) and the address pairing of Table 6.

/// Pin names of the nine muxed address pins at the CK_t rising edge (first half), pin 0..8 (Table 6, ball names of 9.1).
pub const FIRST: [&str; 9] = ["A10", "A9", "BA0", "BA3", "BA2", "BA1", "A11", "A8", "A12"];
/// ... and at the CK_c rising edge (second half).
pub const SECOND: [&str; 9] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6", "A7", "A13"];

/// Pin index of each address signal in the first half.
pub const P_A10: u32 = 0;
pub const P_A9: u32 = 1;
pub const P_BA0: u32 = 2;
pub const P_BA3: u32 = 3;
pub const P_BA2: u32 = 4;
pub const P_BA1: u32 = 5;
pub const P_A11: u32 = 6;
pub const P_A8: u32 = 7;
pub const P_A12: u32 = 8;

/// A decoded half (after address bus inversion): value of each of the nine pins.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Half(pub u16);

impl Half {
    pub fn pin(&self, i: u32) -> bool {
        (self.0 >> i) & 1 == 1
    }
    /// Bank address BA3..BA0 (first half).
    pub fn bank(&self) -> usize {
        (self.pin(P_BA0) as usize) | (self.pin(P_BA1) as usize) << 1 | (self.pin(P_BA2) as usize) << 2 | (self.pin(P_BA3) as usize) << 3
    }
}

/// The write-mask flavour of a WRITE command (7.7 / 7.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mask {
    None,
    /// Single-byte mask: three cycles (command + two mask cycles).
    Single,
    /// Double-byte mask: two cycles.
    Double,
}

/// A decoded command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Mrs { mr: usize, op: u16 },
    Act { bank: usize, row: u32 },
    Rd { bank: usize, col: u32, ap: bool },
    Wr { bank: usize, col: u32, ap: bool, mask: Mask },
    /// LDFF: burst position BA0-BA2, data on A0-A7 (DQ0-7), A9 (DBI), BA3 (EDC).
    Ldff { pos: u8, dq: u8, dbi: bool, edc: bool },
    Rdtr,
    Wrtr,
    Pre { bank: usize },
    PreAll,
    Ref,
    RefPb { bank: usize },
    /// Combination of command pins that Table 17 does not define.
    Reserved,
}

/// Decode a command from the command pins of the CK_t edge and the two (ABI-corrected) halves.
/// `pins`: CS_n, RAS_n, CAS_n, WE_n. `refpb`: MR8 A3 (PER-BANK REFRESH enabled). `adt`: address training mode (only the SDR command pins decide READ).
pub fn decode(pins: [bool; 4], f: Half, s: Half, refpb: bool, adt: bool) -> Cmd {
    let [cs_n, ras_n, cas_n, we_n] = pins;
    if cs_n {
        return Cmd::Des;
    }
    let a8 = f.pin(P_A8);
    let a10 = f.pin(P_A10);
    let a11 = f.pin(P_A11);
    let bank = f.bank();
    // Second half: A0..A5 (A6, A7) column, A0..A7 + A13 row / opcode.
    let col = s.0 as u32 & 0xFF;
    let row_lo = s.0 as u32 & 0xFF;
    if adt {
        // Address training: READ = RAS_n H, CAS_n L, WE_n H from the SDR command pins; the addresses are not interpreted.
        return match (ras_n, cas_n, we_n) {
            (true, false, true) => Cmd::Rd { bank: 0, col: 0, ap: false },
            (true, true, true) => Cmd::Nop,
            (false, false, false) => Cmd::Mrs { mr: bank, op: mrs_opcode(f, s) },
            _ => Cmd::Reserved,
        };
    }
    match (ras_n, cas_n, we_n) {
        (true, true, true) => Cmd::Nop,
        (false, true, true) => {
            let row = row_lo | (f.pin(P_A8) as u32) << 8 | (f.pin(P_A9) as u32) << 9 | (f.pin(P_A10) as u32) << 10 | (f.pin(P_A11) as u32) << 11
                | (f.pin(P_A12) as u32) << 12 | (s.pin(8) as u32) << 13;
            Cmd::Act { bank, row }
        }
        (true, false, true) => match (a11, a10, a8) {
            (false, false, ap) => Cmd::Rd { bank, col, ap },
            (true, false, false) => Cmd::Ldff {
                pos: (bank & 7) as u8,
                dq: (s.0 & 0xFF) as u8,
                dbi: f.pin(P_A9),
                edc: f.pin(P_BA3),
            },
            (true, true, false) => Cmd::Rdtr,
            _ => Cmd::Reserved,
        },
        (true, false, false) => match (a11, a10, a8) {
            (false, false, ap) => Cmd::Wr { bank, col, ap, mask: Mask::None },
            (false, true, ap) => Cmd::Wr { bank, col, ap, mask: Mask::Single },
            (true, false, ap) => Cmd::Wr { bank, col, ap, mask: Mask::Double },
            (true, true, false) => Cmd::Wrtr,
            _ => Cmd::Reserved,
        },
        (false, true, false) => {
            if a8 {
                Cmd::PreAll
            } else {
                Cmd::Pre { bank }
            }
        }
        (false, false, true) => {
            if refpb && !a8 {
                Cmd::RefPb { bank }
            } else {
                Cmd::Ref
            }
        }
        (false, false, false) => Cmd::Mrs { mr: bank, op: mrs_opcode(f, s) },
        (true, true, false) => Cmd::Reserved,
    }
}

/// Op-code A0..A11 of an MRS: A8..A11 from the first half, A0..A7 from the second (MR15 is SDR: only the first half counts, the
/// caller masks it).
pub fn mrs_opcode(f: Half, s: Half) -> u16 {
    (s.0 & 0xFF) | (f.pin(P_A8) as u16) << 8 | (f.pin(P_A9) as u16) << 9 | (f.pin(P_A10) as u16) << 10 | (f.pin(P_A11) as u16) << 11
}

/// Apply address bus inversion to a half: the nine pins are inverted when ABI is on and ABI_n was sampled low.
pub fn abi(pins: u16, abi_on: bool, abi_n_low: bool) -> Half {
    if abi_on && abi_n_low { Half(!pins & 0x1FF) } else { Half(pins & 0x1FF) }
}

/// The column address of a READ / WRITE: A0..A5 always, A6 / A7 for the wider densities (Table 7).
pub fn column(s: Half, col_bits: u32) -> u32 {
    (s.0 as u32) & ((1u32 << col_bits) - 1)
}
