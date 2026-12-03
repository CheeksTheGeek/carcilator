// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! RCD control words (JESD82-511 chapter 8): addressing, classes, read-only / global / reserved-bit tables and the encoders of the DCA
//! frames that write them (an MRW with CW = 1, Table 88 / 91).

use ddr5::command::enc_mrw;

pub const RW00: u8 = 0x00;
pub const RW01: u8 = 0x01;
pub const RW02: u8 = 0x02;
pub const RW03: u8 = 0x03;
pub const RW04: u8 = 0x04;
pub const RW05: u8 = 0x05;
pub const RW06: u8 = 0x06;
pub const RW11: u8 = 0x11;
pub const RW20: u8 = 0x20;
pub const RW24: u8 = 0x24;
pub const RW28: u8 = 0x28;
pub const RW29: u8 = 0x29;
pub const RW5E: u8 = 0x5E;
pub const RW5F: u8 = 0x5F;

/// RW04 command numbers (Table 103).
pub mod cmd {
    pub const NOP: u8 = 0;
    pub const A_DB_RESET: u8 = 1;
    pub const A_DB_RESET_CLR: u8 = 2;
    pub const B_DB_RESET: u8 = 3;
    pub const B_DB_RESET_CLR: u8 = 4;
    pub const A_DRAM_RESET: u8 = 5;
    pub const A_DRAM_RESET_CLR: u8 = 6;
    pub const B_DRAM_RESET: u8 = 7;
    pub const B_DRAM_RESET_CLR: u8 = 8;
    pub const A_CLR_PARITY: u8 = 9;
    pub const B_CLR_PARITY: u8 = 10;
    pub const A_DFE_RESET: u8 = 11;
    pub const B_DFE_RESET: u8 = 12;
    pub const ALERT_TOGGLE: u8 = 13;
    pub const A_QCS_HIGH: u8 = 14;
    pub const B_QCS_HIGH: u8 = 15;
}

/// Global control words need channel A access (Table 92 "Global Only"): RW00..RW07, RW10, RW25..RW2A, RW30.
pub fn is_global(rw: u8) -> bool {
    matches!(rw, 0x00..=0x07 | 0x10 | 0x25..=0x2A | 0x30)
}

/// Read-only registers among the implemented ones (Tables 128, 133): the error log RW20..RW24 and the error status RW28.
pub fn is_read_only(rw: u8) -> bool {
    matches!(rw, 0x20..=0x24 | 0x28)
}

/// Bits that must be written 0 (Tables 98, 99, 101, 102, 104, 108, 115, 134 "Reserved"): `(rw, mask)` for the implemented words.
pub fn reserved_mask(rw: u8) -> u8 {
    match rw {
        0x01 => 0x04 | 0x10,       // Table 99: OP[2], OP[4]
        0x02 => 0x80,              // Table 101: OP[7]
        0x05 => 0x10 | 0x20,       // Table 104: OP[4] reserved, OP[5] = 1 reserved for lower voltage
        0x09 => 0x80,              // Table 108: OP[7]
        0x11 => 0xF0,              // Table 115: only OP[3:0] defined
        0x29 => 0xFC,              // Table 134: OP[7:2]
        _ => 0,
    }
}

/// spacing class of a CW write: which of tMRD, tMRD_L, tMRD_L2, tMRC applies AFTER it (Table 190 and its notes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Mrd,
    MrdL,
    MrdL2,
    Mrc,
}

/// Class of a write of `data` to `rw` (page register window `page`; `old` is the previous value for the partially listed words RW11,
/// RW31 and RW32).
pub fn class(rw: u8, data: u8, old: u8) -> Class {
    match rw {
        0x04 => Class::Mrc,
        0x00 | 0x01 | 0x02 | 0x03 | 0x05 | 0x06 | 0x07 | 0x09 | 0x0E | 0x0F => Class::MrdL2,
        0x11 if (data ^ old) & 0x07 != 0 => Class::MrdL2,
        0x32 if (data ^ old) & 0xC6 != 0 => Class::MrdL2,
        0x0A | 0x0B | 0x0C | 0x0D | 0x10 | 0x25 | 0x26 | 0x27 | 0x40..=0x4B | 0x5E | 0x5F | 0x61..=0x7C => Class::MrdL,
        0x31 if (data ^ old) & 0xFC != 0 => Class::MrdL,
        _ => Class::Mrd,
    }
}

/// The two DRAM-bus frames (14 CA bits each) of a write of `op` to RCD control word `rw`, or to the data-buffer space when `db`.
pub fn write_frames(rw: u8, op: u8, db: bool) -> (u16, u16) {
    enc_mrw((rw & 0x7F) | if db { 0x80 } else { 0 }, op, true)
}

/// The frames of an MRW to DRAM mode register `ma` (CW = 0).
pub fn dram_mrw_frames(ma: u8, op: u8) -> (u16, u16) {
    enc_mrw(ma, op, false)
}
