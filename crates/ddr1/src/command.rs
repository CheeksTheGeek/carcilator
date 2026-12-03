// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode (JESD79F Table 1, Table 2).

use crate::pins::Bits;

/// A decoded command. `a` fields are the raw address pins A15..A0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Des,
    Nop,
    Act { ba: u32, row: u32 },
    Rd { ba: u32, col: u32, ap: bool },
    Wr { ba: u32, col: u32, ap: bool },
    Pre { ba: u32 },
    PreAll,
    Ref,
    /// BURST TERMINATE (RAS# H, CAS# H, WE# L): truncates the most recent read burst.
    Bst,
    /// MRS / EMRS: `sel` = BA1:BA0, `ba2`, `op` = A15..A0.
    Mrs { sel: u32, ba2: bool, op: u32 },
    /// Encoding that is not in Table 13 (X on a pin that must be defined is reported separately).
    Illegal,
}

impl Command {
    /// Table 13 abbreviation (used in violation texts).
    pub fn abbr(&self) -> &'static str {
        match self {
            Command::Des => "DES",
            Command::Nop => "NOP",
            Command::Act { .. } => "ACT",
            Command::Rd { ap: false, .. } => "RD",
            Command::Rd { ap: true, .. } => "RDA",
            Command::Wr { ap: false, .. } => "WR",
            Command::Wr { ap: true, .. } => "WRA",
            Command::Pre { .. } => "PRE",
            Command::PreAll => "PREA",
            Command::Ref => "REF",
            Command::Bst => "BST",
            Command::Mrs { .. } => "MRS",
            Command::Illegal => "ILLEGAL",
        }
    }
}

/// Result of a decode: the command and the pins that were X while the command needs them defined.
pub struct Decoded {
    pub cmd: Command,
    /// Unknown bits among CS#, RAS#, CAS#, WE# (command pins).
    pub x_ctl: bool,
    /// Unknown bits among BA / A that this command uses.
    pub x_addr: bool,
}

/// Decode the command pins registered at a CK rising edge (Table 13: CS#, RAS#, CAS#, WE# as printed).
pub fn decode(cs: Bits, ras: Bits, cas: Bits, we: Bits, ba: Bits, a: Bits) -> Decoded {
    if cs.unk != 0 || (cs.level() != Some(true) && (ras.unk != 0 || cas.unk != 0 || we.unk != 0)) {
        return Decoded { cmd: Command::Illegal, x_ctl: true, x_addr: false };
    }
    if cs.level() == Some(true) {
        return Decoded { cmd: Command::Des, x_ctl: false, x_addr: false };
    }
    let (r, c, w) = (ras.level().unwrap(), cas.level().unwrap(), we.level().unwrap());
    let bav = ba.val & 7;
    let ap = (a.val >> 10) & 1 == 1;
    let ba_x = ba.unk & 7 != 0;
    let col_x = a.unk & 0xbff != 0 || (a.unk >> 10) & 1 == 1;
    let (cmd, x_addr) = match (r, c, w) {
        (true, true, true) => (Command::Nop, false),
        (false, true, true) => (Command::Act { ba: bav, row: a.val & 0xffff }, ba_x || a.unk & 0xffff != 0),
        (true, false, true) => (Command::Rd { ba: bav, col: col_of(a.val), ap }, ba_x || col_x),
        (true, false, false) => (Command::Wr { ba: bav, col: col_of(a.val), ap }, ba_x || col_x),
        (false, true, false) => {
            if (a.unk >> 10) & 1 == 1 {
                (Command::PreAll, true)
            } else if ap {
                (Command::PreAll, false)
            } else {
                (Command::Pre { ba: bav }, ba_x)
            }
        }
        (false, false, true) => (Command::Ref, false),
        (false, false, false) => (Command::Mrs { sel: ba.val & 3, ba2: (ba.val >> 2) & 1 == 1, op: a.val & 0xffff }, ba.unk & 7 != 0 || a.unk & 0xffff != 0),
        (true, true, false) => (Command::Bst, false),
    };
    Decoded { cmd, x_ctl: false, x_addr }
}

/// Column address A9..A0 plus A11 (x4: A11 is the 11th column bit); A10 is the AP flag and not part of the column.
pub fn col_of(a: u32) -> u32 {
    (a & 0x3ff) | (((a >> 11) & 1) << 10)
}
