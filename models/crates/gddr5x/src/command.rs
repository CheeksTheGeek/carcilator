// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD232A.01 7.1 Table 22; docs/ref/gddr5x/commands.toml) and the address pairing of Table 2.

/// Pin names of the ten multiplexed address pins at the CK_t rising edge (first half), pin 0..9 (Table 2).
pub const FIRST: [&str; 10] = ["A10", "A9", "BA0", "BA3", "BA2", "BA1", "A11", "A12", "A14", "A8"];
/// ... and at the CK_c rising edge (second half).
pub const SECOND: [&str; 10] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6", "A13", "A15", "A7"];

/// Pin index of each address signal in the first half.
pub const P_A10: u32 = 0;
pub const P_A9: u32 = 1;
pub const P_BA0: u32 = 2;
pub const P_BA3: u32 = 3;
pub const P_BA2: u32 = 4;
pub const P_BA1: u32 = 5;
pub const P_A11: u32 = 6;
pub const P_A12: u32 = 7;
pub const P_A14: u32 = 8;
pub const P_A8: u32 = 9;
/// Pin index of the second-half signals that are not A0..A6.
pub const P_A13: u32 = 7;
pub const P_A15: u32 = 8;
pub const P_A7: u32 = 9;

/// A decoded half (after address bus inversion): value of each of the ten pins.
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

/// Which bytes a WRITE touches (WOML: bytes 0 / 1, WOMU: bytes 2 / 3, otherwise all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WHalf {
    Both,
    Lower,
    Upper,
}

/// A decoded command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Des,
    Nop,
    Mrs { mr: usize, op: u16 },
    Act { bank: usize, row: u32 },
    Rd { bank: usize, col: u32, ap: bool },
    /// WRITE: `col` = CAL | CAU << 7 (see `cal` / `cau`); `half` = which byte pairs are written.
    Wr { bank: usize, col: u32, ap: bool, mask: Mask, half: WHalf },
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

/// Decode a command from the command pins of the CK_t edge and the two (ABI-corrected) halves (Table 22: no CS_n, NOP = H H H).
/// `pins`: (internal) ignore flag, RAS_n, CAS_n, WE_n; the ignore flag is set for the data mask cycles of a masked WRITE (they carry no command).
/// `adt`: address training mode (only the SDR command pins decide READ).
pub fn decode(pins: [bool; 4], f: Half, s: Half, adt: bool) -> Cmd {
    let [ignore, ras_n, cas_n, we_n] = pins;
    if ignore {
        return Cmd::Des;
    }
    let a8 = f.pin(P_A8);
    let a10 = f.pin(P_A10);
    let a11 = f.pin(P_A11);
    let bank = f.bank();
    if adt {
        // Address training: READ = RAS_n H, CAS_n L, WE_n H from the SDR command pins; the addresses are not interpreted.
        return match (ras_n, cas_n, we_n) {
            (true, false, true) => Cmd::Rd { bank: 0, col: 0, ap: false },
            (true, true, true) => Cmd::Nop,
            (false, false, false) => Cmd::Mrs { mr: bank, op: mrs_opcode(f, s) },
            _ => Cmd::Reserved,
        };
    }
    let col = column(f, s);
    match (ras_n, cas_n, we_n) {
        (true, true, true) => Cmd::Nop,
        (false, true, true) => Cmd::Act { bank, row: row(f, s) },
        (true, false, true) => match (a11, a10, a8) {
            (false, false, ap) => Cmd::Rd { bank, col, ap },
            (true, false, false) => Cmd::Ldff {
                pos: (bank & 7) as u8 | (f.pin(P_A12) as u8) << 3,
                dq: dq_byte(s),
                dbi: f.pin(P_A9),
                edc: f.pin(P_BA3),
            },
            (true, true, false) => Cmd::Rdtr,
            _ => Cmd::Reserved,
        },
        (true, false, false) => match (a11, a10, a8) {
            (false, false, ap) => Cmd::Wr { bank, col, ap, mask: Mask::None, half: WHalf::Both },
            (false, true, ap) => Cmd::Wr { bank, col, ap, mask: Mask::Single, half: WHalf::Both },
            (true, false, ap) => Cmd::Wr { bank, col, ap, mask: Mask::Double, half: WHalf::Both },
            (true, true, false) => Cmd::Wrtr,
            _ => Cmd::Reserved,
        },
        (true, true, false) => match (a11, a10) {
            (false, false) => Cmd::Wr { bank, col, ap: a8, mask: Mask::None, half: WHalf::Lower },
            (false, true) => Cmd::Wr { bank, col, ap: a8, mask: Mask::None, half: WHalf::Upper },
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
            if a8 {
                Cmd::Ref
            } else {
                Cmd::RefPb { bank }
            }
        }
        (false, false, false) => Cmd::Mrs { mr: bank, op: mrs_opcode(f, s) },
    }
}

/// A0..A7 of the second half (A7 is the pin 9 of the ten address pins).
pub fn dq_byte(s: Half) -> u8 {
    ((s.0 & 0x7F) | (s.pin(P_A7) as u16) << 7) as u8
}

/// The row address of an ACTIVATE (A0..A15: A0..A7, A13, A15 from the second half, A8..A12, A14 from the first).
pub fn row(f: Half, s: Half) -> u32 {
    (dq_byte(s) as u32)
        | (f.pin(P_A8) as u32) << 8
        | (f.pin(P_A9) as u32) << 9
        | (f.pin(P_A10) as u32) << 10
        | (f.pin(P_A11) as u32) << 11
        | (f.pin(P_A12) as u32) << 12
        | (s.pin(P_A13) as u32) << 13
        | (f.pin(P_A14) as u32) << 14
        | (s.pin(P_A15) as u32) << 15
}

/// The two column addresses of a READ / WRITE (Table 3 note 3): `CAL` = A0..A6 in bits 6:0 (QDR: A0..A5, A6 = 0; DDR: A6 selects the half of the 16 UI granule),
/// `CAU` = {A15, A14, A13, A12, A9, A7} in bits 12:7 (DDR: A6 is shared with CAL).
pub fn column(f: Half, s: Half) -> u32 {
    let cal = (s.0 & 0x7F) as u32;
    let cau = (s.pin(P_A7) as u32)
        | (f.pin(P_A9) as u32) << 1
        | (f.pin(P_A12) as u32) << 2
        | (s.pin(P_A13) as u32) << 3
        | (f.pin(P_A14) as u32) << 4
        | (s.pin(P_A15) as u32) << 5;
    cal | cau << 7
}

/// Op-code A0..A11 of an MRS: A8..A11 from the first half, A0..A7 from the second (MR15 is SDR: only the first half counts, the
/// caller masks it).
pub fn mrs_opcode(f: Half, s: Half) -> u16 {
    dq_byte(s) as u16 | (f.pin(P_A8) as u16) << 8 | (f.pin(P_A9) as u16) << 9 | (f.pin(P_A10) as u16) << 10 | (f.pin(P_A11) as u16) << 11
}

/// Apply address bus inversion to a half: the ten pins are inverted when ABI is on and ABI_n was sampled low.
pub fn abi(pins: u16, abi_on: bool, abi_n_low: bool) -> Half {
    if abi_on && abi_n_low { Half(!pins & 0x3FF) } else { Half(pins & 0x3FF) }
}
