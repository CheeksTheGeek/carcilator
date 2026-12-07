// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0..MR63 (JESD209-2F 3.5): reset values, field decode, MRW validity and the MRR value.

use crate::config::{Config, Kind};

/// RL and WL for the MR2 codes 0001..0110 (3.5.1 MR2).
pub const RL_WL: [(u32, u32); 6] = [(3, 1), (4, 2), (5, 2), (6, 3), (7, 4), (8, 4)];

/// The writable registers and the read-only status the device keeps.
#[derive(Clone, Debug)]
pub struct ModeRegisters {
    pub mr1: u8,
    pub mr2: u8,
    pub mr3: u8,
    /// MR4.OP2:0 (the temperature code) and the update flag OP7.
    pub mr4_code: u8,
    pub mr4_tuf: bool,
    pub mr9: u8,
    pub mr10: u8,
    pub mr16: u8,
    pub mr17: u8,
    /// MR0.OP4:3 RZQI.
    pub rzqi: u8,
    /// MR24.OP0 (overlay window enabled) and MR25..27 (OWBA).
    pub owe: bool,
    pub mr25: u8,
    pub mr26: u8,
    pub mr27: u8,
}

impl ModeRegisters {
    /// Values after the MRW Reset / Device Auto-Initialization (3.5.1: BL4, sequential, wrap, nWR 3, RL 3 / WL 1, 40 ohm).
    pub fn reset(code4: u8) -> ModeRegisters {
        ModeRegisters {
            mr1: 0x22,
            mr2: 0x01,
            mr3: 0x02,
            mr4_code: code4,
            mr4_tuf: false,
            mr9: 0,
            mr10: 0,
            mr16: 0,
            mr17: 0,
            rzqi: 0,
            owe: false,
            mr25: 0,
            mr26: 0,
            mr27: 0,
        }
    }
    /// Burst length from MR1.OP2:0 (reserved codes decode to None).
    pub fn bl(&self) -> Option<u32> {
        match self.mr1 & 7 {
            2 => Some(4),
            3 => Some(8),
            4 => Some(16),
            _ => None,
        }
    }
    pub fn interleaved(&self) -> bool {
        self.mr1 & 8 != 0
    }
    pub fn nowrap(&self) -> bool {
        self.mr1 & 0x10 != 0
    }
    /// nWR from MR1.OP7:5 (1 -> 3 .. 6 -> 8).
    pub fn nwr(&self) -> Option<u32> {
        match self.mr1 >> 5 {
            c @ 1..=6 => Some(c as u32 + 2),
            _ => None,
        }
    }
    /// (RL, WL) from MR2.
    pub fn rl_wl(&self) -> Option<(u32, u32)> {
        match self.mr2 & 0xF {
            c @ 1..=6 => Some(RL_WL[c as usize - 1]),
            _ => None,
        }
    }
    /// Drive strength code (MR3.OP3:0).
    pub fn ds(&self) -> u8 {
        self.mr3 & 0xF
    }
    /// The 32-bit OWBA assembled from MR25..MR27 (4.7).
    pub fn owba(&self) -> u32 {
        ((self.mr27 as u32 & 0xF) << 28) | ((self.mr26 as u32) << 20) | ((self.mr25 as u32 & 0xFE) << 12)
    }
}

/// The result of validating an MRW.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MrCheck {
    Ok,
    /// Write to a read-only, reserved or do-not-use register: no effect (3.5.1 note 6) - reserved / RFU are also a violation.
    Ignored,
    /// A reserved value or RFU bit was written.
    Bad(String),
}

/// Is `ma` a defined register of `cfg.kind`? (R, W or R/W; RFU / do-not-use / vendor are not).
pub fn defined(kind: Kind, ma: u8) -> bool {
    match ma {
        0..=10 => true,
        16 => kind.is_sdram(),
        17 => kind == Kind::S4,
        20 | 21 | 24..=27 | 29 => kind == Kind::Nvm,
        32 | 40 | 63 => true,
        _ => false,
    }
}

/// Validate an MRW of `op` to register `ma` (writes to read-only registers have no effect, reserved values are errors).
pub fn check_write(cfg: &Config, ma: u8, op: u8) -> MrCheck {
    let sdram = cfg.kind.is_sdram();
    match ma {
        1 => {
            let bl = op & 7;
            if !(2..=4).contains(&bl) {
                return MrCheck::Bad(format!("MR1 BL code {bl:03b} is reserved"));
            }
            if op & 8 != 0 && (!sdram || bl == 4) {
                return MrCheck::Bad("MR1 BT = interleaved is allowed for SDRAM BL4 / BL8 only (BL16 interleaved is not an official combination)".into());
            }
            if op & 0x10 != 0 && (!sdram || bl != 2) {
                return MrCheck::Bad("MR1 WC = no wrap is allowed for SDRAM BL4 only".into());
            }
            if sdram {
                let c = op >> 5;
                if !(1..=6).contains(&c) {
                    return MrCheck::Bad(format!("MR1 nWR code {c:03b} is reserved"));
                }
            } else if op >> 5 != 0 {
                return MrCheck::Bad("MR1 OP7:5 are reserved for LPDDR2-NVM".into());
            }
            if !sdram && bl == 4 && cfg.opt.nvm.rdb_bytes == 32 && cfg.width.bits() == 32 {
                return MrCheck::Bad("BL16 is not supported by LPDDR2-NVM with a 32 byte RDB and a 32 bit bus (MR1 note 3)".into());
            }
            MrCheck::Ok
        }
        2 => {
            if op & 0xF0 != 0 || !(1..=6).contains(&(op & 0xF)) {
                MrCheck::Bad(format!("MR2 value {op:#04x} is reserved"))
            } else {
                MrCheck::Ok
            }
        }
        3 => {
            if op & 0xF0 != 0 || !matches!(op & 0xF, 1 | 2 | 3 | 4 | 6 | 7) {
                MrCheck::Bad(format!("MR3 value {op:#04x} is reserved"))
            } else {
                MrCheck::Ok
            }
        }
        9 => MrCheck::Ok, // vendor test mode
        10 => MrCheck::Ok, // reserved codes are ignored by the device (MR10 note 2) but must not be written (note 1)
        16 => {
            if sdram {
                if cfg.kind == Kind::S2 && op & 0xFC != 0 {
                    MrCheck::Bad("MR16 OP7:2 are RFU for S2".into())
                } else if cfg.kind == Kind::S4 && cfg.geo.banks == 4 && op & 0xF0 != 0 {
                    MrCheck::Bad("MR16 OP7:4 are unused for 4-bank S4 devices".into())
                } else {
                    MrCheck::Ok
                }
            } else {
                MrCheck::Ignored
            }
        }
        17 => {
            if cfg.kind == Kind::S4 { MrCheck::Ok } else { MrCheck::Ignored }
        }
        24 => {
            if cfg.kind != Kind::Nvm {
                return MrCheck::Ignored;
            }
            if op & 0xFC != 0 || op == 3 {
                MrCheck::Bad("MR24: only one of OWE / OWD may be set in a single MRW and the RFU bits are 0".into())
            } else {
                MrCheck::Ok
            }
        }
        25..=27 => {
            if cfg.kind != Kind::Nvm {
                return MrCheck::Ignored;
            }
            let bad = match ma {
                25 => op & 1 != 0,
                27 => op & 0xF0 != 0,
                _ => false,
            };
            if bad { MrCheck::Bad("MR25..27: RFU / OP0 bits are written 0".into()) } else { MrCheck::Ok }
        }
        63 => MrCheck::Ok,
        _ if defined(cfg.kind, ma) => MrCheck::Ignored, // read-only registers: no effect
        _ => MrCheck::Bad(format!("MR{ma} is reserved / do-not-use and must not be written")),
    }
}
