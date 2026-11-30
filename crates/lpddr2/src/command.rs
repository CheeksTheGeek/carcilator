// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 10-bit double data rate CA bus: command truth table (JESD209-2F 5.18.1 Table 60). A command is CS_n low at a CK rising
//! edge; CA0..CA9 are sampled at that rising edge (`rise`) and at the following falling edge (`fall`); bit i of each word is CAi.

use crate::config::Kind;

/// A decoded command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    Nop,
    Mrw { ma: u8, op: u8 },
    Mrr { ma: u8 },
    RefPb,
    RefAb,
    /// SDRAM: bank, row R0..R14. NVM: row buffer, lower row address a5..a19 (bit 0 = a5).
    Act { ba: u8, row: u32 },
    Wr { ba: u8, col: u32, ap: bool },
    Rd { ba: u8, col: u32, ap: bool },
    /// SDRAM precharge: AB (all banks) or bank.
    Pre { ba: u8, all: bool },
    /// NVM Preactive: row buffer, upper row address a20..a32 (13 bits, bit 0 = a20).
    Preact { ba: u8, upper: u32 },
    Bst,
    /// Self refresh entry (CA0..CA2 = L L H with CKE falling).
    Sre,
    /// Deep power-down entry (CA0..CA2 = H H L with CKE falling).
    Dpd,
}

impl Cmd {
    /// Encode to the (rising, falling) CA words. `kind` selects the SDRAM / NVM reading of ACT and PRE.
    pub fn encode(self, kind: Kind) -> (u16, u16) {
        let nvm = kind == Kind::Nvm;
        match self {
            Cmd::Nop => (0b0111, 0),
            Cmd::Mrw { ma, op } => (((ma as u16) & 0x3F) << 4, ((ma as u16 >> 6) & 3) | ((op as u16) << 2)),
            Cmd::Mrr { ma } => (0b1000 | (((ma as u16) & 0x3F) << 4), (ma as u16 >> 6) & 3),
            Cmd::RefPb => (0b0100, 0),
            Cmd::RefAb => (0b1100, 0),
            Cmd::Sre => (0b0100, 0),
            Cmd::Dpd => (0b0011, 0),
            Cmd::Act { ba, row } => {
                let (hi, lo) = if nvm {
                    (((row >> 10) & 0x1F) as u16, (row & 0xFF) as u16 | (((row >> 8) & 3) as u16) << 8)
                } else {
                    (((row >> 8) & 0x1F) as u16, (row & 0xFF) as u16 | (((row >> 13) & 3) as u16) << 8)
                };
                (0b0010 | (hi << 2) | ((ba as u16 & 7) << 7), lo)
            }
            Cmd::Wr { ba, col, ap } => (0b0001 | ((((col >> 1) & 3) as u16) << 5) | ((ba as u16 & 7) << 7), ap as u16 | ((((col >> 3) & 0x1FF) as u16) << 1)),
            Cmd::Rd { ba, col, ap } => (0b0101 | ((((col >> 1) & 3) as u16) << 5) | ((ba as u16 & 7) << 7), ap as u16 | ((((col >> 3) & 0x1FF) as u16) << 1)),
            Cmd::Pre { ba, all } => (0b1011 | ((all as u16) << 4) | ((ba as u16 & 7) << 7), 0),
            Cmd::Preact { ba, upper } => (0b1011 | ((((upper >> 10) & 7) as u16) << 4) | ((ba as u16 & 7) << 7), (upper & 0x3FF) as u16),
            Cmd::Bst => (0b0011, 0),
        }
    }

    /// Decode the rising / falling words of a command with CS_n low (the caller has checked the bits for X). `None` = a
    /// combination Table 60 does not define.
    pub fn decode(kind: Kind, rise: u16, fall: u16) -> Option<Cmd> {
        let bit = |v: u16, i: u32| (v >> i) & 1;
        let (c0, c1, c2, c3) = (bit(rise, 0), bit(rise, 1), bit(rise, 2), bit(rise, 3));
        let ba = ((rise >> 7) & 7) as u8;
        let ma = (((rise >> 4) & 0x3F) | ((fall & 3) << 6)) as u8;
        Some(match (c0, c1, c2) {
            (0, 0, 0) => {
                if c3 == 0 {
                    Cmd::Mrw { ma, op: ((fall >> 2) & 0xFF) as u8 }
                } else {
                    Cmd::Mrr { ma }
                }
            }
            (0, 0, 1) => {
                if c3 == 0 {
                    Cmd::RefPb
                } else {
                    Cmd::RefAb
                }
            }
            (0, 1, _) => {
                let hi = ((rise >> 2) & 0x1F) as u32;
                let f = (fall & 0x3FF) as u32;
                let row = if kind == Kind::Nvm { (f & 0xFF) | (((f >> 8) & 3) << 8) | (hi << 10) } else { (f & 0xFF) | (hi << 8) | (((f >> 8) & 3) << 13) };
                Cmd::Act { ba, row }
            }
            (1, 0, _) => {
                let col = ((((rise >> 5) & 3) as u32) << 1) | ((((fall >> 1) & 0x1FF) as u32) << 3);
                let ap = fall & 1 != 0;
                if c2 == 0 { Cmd::Wr { ba, col, ap } } else { Cmd::Rd { ba, col, ap } }
            }
            (1, 1, 0) => {
                if c3 == 0 {
                    Cmd::Bst
                } else if kind == Kind::Nvm {
                    Cmd::Preact { ba, upper: (fall & 0x3FF) as u32 | ((((rise >> 4) & 7) as u32) << 10) }
                } else {
                    Cmd::Pre { ba, all: bit(rise, 4) == 1 }
                }
            }
            (1, 1, 1) => Cmd::Nop,
            _ => return None,
        })
    }
}
