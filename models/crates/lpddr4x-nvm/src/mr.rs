// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers (JESD326-4A §3.4.1 Tables 11-52) with the two physical registers of the Frequency Set Point fields (§4.15 Table 73).

use crate::config::Config;
use crate::generated::{IGNORED_MRS, MR_ROWS, VREFCA_TENTHS};
use crate::spec::{Access, MrRow};

pub const MR0: usize = 0;
pub const MR1: usize = 1;
pub const MR2: usize = 2;
pub const MR3: usize = 3;
pub const MR4: usize = 4;
pub const MR10: usize = 10;
pub const MR11: usize = 11;
pub const MR12: usize = 12;
pub const MR13: usize = 13;
pub const MR15: usize = 15;
pub const MR20: usize = 20;
pub const MR22: usize = 22;
pub const MR32: usize = 32;
pub const MR40: usize = 40;

/// The row of `index` in mode_registers.toml.
pub fn row(index: usize) -> Option<&'static MrRow> {
    MR_ROWS.iter().find(|r| r.index as usize == index)
}

/// Read latency codes of MR2 OP[2:0] (Table 19).
pub const RL_BY_CODE: [u8; 8] = [6, 12, 16, 22, 28, 32, 36, 40];

/// Why a write was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WriteIssue {
    /// Address not a register of the standard (and not one of the ignored test registers).
    ReservedRegister,
    /// Nonzero RFU bits.
    RfuBits,
    /// A reserved code of a field.
    ReservedCode,
    /// BL16 / BL32 not supported by this part.
    BlUnsupported,
}

/// All mode registers, both frequency set points.
#[derive(Clone, Debug)]
pub struct ModeRegisters {
    r: [[u8; 64]; 2],
    cfg_mr8: u8,
    mfr: u8,
    rev: [u8; 2],
    /// MR0 RZQI result after a ZQCal Latch (defined here).
    pub rzqi_done: bool,
    /// MR4 value (Table 84 code) set by the temperature sensing operation.
    pub temp_code: u8,
    /// Command bus training with CKE low switches to the alternate FSP-OP register set.
    pub cbt_swap: bool,
}

impl ModeRegisters {
    pub fn new(cfg: &Config) -> ModeRegisters {
        let mut m = ModeRegisters { r: [[0; 64]; 2], cfg_mr8: cfg.mr8(), mfr: cfg.nvm.manufacturer_id, rev: cfg.nvm.version, rzqi_done: false, temp_code: 0, cbt_swap: false };
        m.reset_all();
        m
    }

    /// Power-up / DEVRST_n: every register to its default.
    pub fn reset_all(&mut self) {
        for fsp in 0..2 {
            for row in MR_ROWS {
                self.r[fsp][row.index as usize] = row.default;
            }
        }
        self.rzqi_done = false;
        self.temp_code = 0;
    }

    /// LP4RST_n: exactly the registers of Table 7 (MR1, 2, 3, 11, 12, 13, 22), both set points.
    pub fn reset_lp4rst(&mut self) {
        for fsp in 0..2 {
            for i in [1usize, 2, 3, 11, 12, 13, 22] {
                self.r[fsp][i] = row(i).expect("table 7 register").default;
            }
        }
    }

    pub fn fsp_wr(&self) -> usize {
        ((self.r[0][MR13] >> 6) & 1) as usize
    }
    /// The operating set point: MR13 OP7, inverted while command bus training holds the alternate set (§4.14).
    pub fn fsp_op(&self) -> usize {
        (((self.r[0][MR13] >> 7) & 1) as usize) ^ (self.cbt_swap as usize)
    }

    /// Raw physical register (set point `fsp` for pairs; set 0 for the others).
    pub fn raw(&self, idx: usize, fsp: usize) -> u8 {
        let pair = row(idx).is_some_and(|r| r.fsp);
        self.r[if pair { fsp } else { 0 }][idx]
    }

    /// The value of `idx` the device operates with (FSP-OP for pairs).
    pub fn op(&self, idx: usize) -> u8 {
        self.raw(idx, self.fsp_op())
    }

    /// The value an MRR / MRW of `idx` addresses (FSP-WR for pairs).
    pub fn wr(&self, idx: usize) -> u8 {
        self.raw(idx, self.fsp_wr())
    }

    pub fn set_raw(&mut self, idx: usize, fsp: usize, v: u8) {
        let pair = row(idx).is_some_and(|r| r.fsp);
        self.r[if pair { fsp } else { 0 }][idx] = v;
    }

    /// What an MRR returns for register `ma` (reads the FSP-WR set point; computed registers: MR4, MR5-MR8).
    pub fn read(&self, ma: usize) -> u8 {
        match ma {
            MR4 => self.temp_code,
            5 => self.mfr,
            6 => self.rev[0],
            7 => self.rev[1],
            8 => self.cfg_mr8,
            0 => {
                if self.rzqi_done {
                    0b0001_1000
                } else {
                    0
                }
            }
            _ => self.wr(ma),
        }
    }

    /// Validate a write of `val` to register `ma`. `Ok(true)` = it changes the register, `Ok(false)` = ignored without a report
    /// (read-only register, test register), `Err` = a reported violation (the register is left unchanged: defined here).
    pub fn check_write(&self, ma: usize, val: u8, cfg: &Config) -> Result<bool, WriteIssue> {
        if ma >= 64 {
            return Err(WriteIssue::ReservedRegister);
        }
        if IGNORED_MRS.contains(&(ma as u8)) {
            return Ok(false);
        }
        let Some(r) = row(ma) else { return Err(WriteIssue::ReservedRegister) };
        if r.access == Access::Read {
            // "Mode register Writes to read-only registers have no impact on the functionality of the device" (§4.11)
            return Ok(false);
        }
        if val & r.rfu_mask != 0 {
            return Err(WriteIssue::RfuBits);
        }
        match ma {
            MR1 => match val & 3 {
                0 if !cfg.supports_bl(16) => return Err(WriteIssue::BlUnsupported),
                1 if !cfg.supports_bl(32) => return Err(WriteIssue::BlUnsupported),
                2 | 3 => return Err(WriteIssue::ReservedCode),
                _ => {}
            },
            MR3 => {
                let pdds = (val >> 3) & 7;
                if pdds == 0 || pdds == 7 {
                    return Err(WriteIssue::ReservedCode);
                }
            }
            MR11 if (val >> 4) & 7 == 7 => return Err(WriteIssue::ReservedCode),
            MR12 if val & 0x3F > 50 => return Err(WriteIssue::ReservedCode),
            MR22 if val & 7 == 7 => return Err(WriteIssue::ReservedCode),
            _ => {}
        }
        Ok(true)
    }

    // ---- decoded fields of the operating set point
    pub fn rl_code(&self) -> usize {
        (self.op(MR2) & 7) as usize
    }
    pub fn rl(&self) -> u32 {
        RL_BY_CODE[self.rl_code()] as u32
    }
    pub fn bl(&self) -> u32 {
        if self.op(MR1) & 3 == 1 { 32 } else { 16 }
    }
    pub fn rd_pre_toggle(&self) -> bool {
        self.op(MR1) & 8 != 0
    }
    pub fn rpst15(&self) -> bool {
        self.op(MR1) & 0x80 != 0
    }
    pub fn ecco_rd(&self) -> bool {
        self.op(MR3) & 0x40 != 0
    }
    pub fn pu_cal_half(&self) -> bool {
        self.op(MR3) & 1 != 0
    }
    pub fn ca_odt(&self) -> u8 {
        (self.op(MR11) >> 4) & 7
    }
    pub fn vref(&self, fsp: usize) -> (u8, u8) {
        let v = self.raw(MR12, fsp);
        ((v >> 6) & 1, v & 0x3F)
    }
    pub fn cbt(&self) -> bool {
        self.r[0][MR13] & 1 != 0
    }
    pub fn rpt(&self) -> bool {
        self.r[0][MR13] & 2 != 0
    }
    pub fn vrcg(&self) -> bool {
        self.r[0][MR13] & 8 != 0
    }
    pub fn pattern_a(&self) -> u8 {
        self.r[0][MR32]
    }
    pub fn pattern_b(&self) -> u8 {
        self.r[0][MR40]
    }
    pub fn invert_lo(&self) -> u8 {
        self.r[0][MR15]
    }
    pub fn invert_hi(&self) -> u8 {
        self.r[0][MR20]
    }
}

/// VREFCA in tenths of a percent of VDDQ (Table 38); `None` above code 110010B.
pub fn vref_tenths(range: u8, code: u8) -> Option<u16> {
    VREFCA_TENTHS.get(range as usize & 1)?.get(code as usize).copied()
}

/// Temperature sensor code (Table 84) of a temperature in degrees C: 0 below the minimum (-40 C), `T + 41` in range, 0xFF above +150 C.
pub fn temp_code(c: i32) -> u8 {
    if c < -40 {
        0
    } else if c > 150 {
        0xFF
    } else {
        (c + 41) as u8
    }
}

/// The step class of a VREFCA change (Table 76): `Short` one step, `Middle` two or more within the range, `Long` a range change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VrefClass {
    #[default]
    None,
    Short,
    Middle,
    Long,
}

pub fn vref_class(old: (u8, u8), new: (u8, u8)) -> VrefClass {
    if old.0 != new.0 {
        VrefClass::Long
    } else {
        match (old.1 as i32 - new.1 as i32).abs() {
            0 => VrefClass::None,
            1 => VrefClass::Short,
            _ => VrefClass::Middle,
        }
    }
}
