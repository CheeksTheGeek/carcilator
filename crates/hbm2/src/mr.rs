// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0-MR8, MR15 (JESD235D §5 Tables 8-26; JESD235 Tables 6-24 for HBM1): decode of every field and the validity checks of an MRS.

use crate::config::{Config, Mode, Variant};
use crate::rules::Rule;
use crate::timing::Timings;

/// The 16 mode registers of a channel (shared by both pseudo channels).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModeRegisters {
    pub v: [u8; 16],
    /// Bit i set once MRi has been written since reset.
    pub written: u16,
}

/// Values after RESET_n for the fields whose table prints a default (§5: no other defaults are defined; the model uses 0).
pub const MR_RESET: [u8; 16] = [
    0b0000_0111, // MR0: TCSR (OP2), Write DBIac (OP1), Read DBIac (OP0) default enabled (Table 9)
    0,
    0,
    0b0100_0000, // MR3: Bank Group enabled by default (Table 12)
    0,
    0,
    0,
    0b0000_0010, // MR7: Read Mux Control 01 = MISR registers by default (Table 18)
    0,
    0,
    0,
    0,
    0,
    0,
    0,
    0,
];

impl Default for ModeRegisters {
    fn default() -> Self {
        ModeRegisters { v: MR_RESET, written: 0 }
    }
}

impl ModeRegisters {
    pub fn op(&self, mr: usize) -> u8 {
        self.v[mr & 15]
    }
    pub fn test_mode(&self) -> bool {
        self.v[0] >> 7 & 1 == 1
    }
    /// Command/address bus parity enable (MR0 OP6).
    pub fn ca_parity(&self) -> bool {
        self.v[0] >> 6 & 1 == 1
    }
    pub fn dq_parity_write(&self) -> bool {
        self.v[0] >> 5 & 1 == 1
    }
    pub fn dq_parity_read(&self) -> bool {
        self.v[0] >> 4 & 1 == 1
    }
    pub fn tcsr(&self) -> bool {
        self.v[0] >> 2 & 1 == 1
    }
    pub fn dbi_write(&self) -> bool {
        self.v[0] >> 1 & 1 == 1
    }
    pub fn dbi_read(&self) -> bool {
        self.v[0] & 1 == 1
    }
    pub fn driver_strength(&self) -> u8 {
        self.v[1] >> 5
    }
    /// Write recovery in nCK (MR1 OP[4:0]); None for the reserved codes 0-2.
    pub fn wr(&self) -> Option<u32> {
        let c = (self.v[1] & 31) as u32;
        (c >= 3).then_some(c)
    }
    pub fn erl(&self, var: Variant) -> bool {
        var == Variant::Hbm2 && self.v[4] >> 5 & 1 == 1
    }
    pub fn ewl(&self, var: Variant) -> bool {
        var == Variant::Hbm2 && self.v[4] >> 4 & 1 == 1
    }
    /// Read latency in nCK (Table 11; HBM1 Table 9); None for a reserved code.
    pub fn rl(&self, var: Variant) -> Option<u32> {
        let c = (self.v[2] >> 3) as u32;
        match var {
            Variant::Hbm1 => Some(c + 2),
            Variant::Hbm2 => {
                if self.erl(var) {
                    (c <= 14).then_some(34 + c)
                } else {
                    (c >= 1).then_some(c + 2)
                }
            }
        }
    }
    /// Write latency in nCK (Table 11).
    pub fn wl(&self, var: Variant) -> u32 {
        (self.v[2] & 7) as u32 + 1 + if self.ewl(var) { 8 } else { 0 }
    }
    /// Burst length (MR3 OP7): 2 or 4.
    pub fn bl(&self) -> u32 {
        if self.v[3] >> 7 & 1 == 1 { 4 } else { 2 }
    }
    pub fn bank_groups(&self) -> bool {
        self.v[3] >> 6 & 1 == 1
    }
    /// Activate to precharge RAS in nCK (MR3 OP[5:0]); None for the reserved codes 0-2.
    pub fn ras(&self) -> Option<u32> {
        let c = (self.v[3] & 63) as u32;
        (c >= 3).then_some(c)
    }
    pub fn pl(&self) -> u32 {
        (self.v[4] >> 2 & 3) as u32
    }
    /// MR4 OP[1:0]: 00 DM on / ECC off, 10 both off, 11 ECC on.
    pub fn dm_ecc(&self) -> u8 {
        self.v[4] & 3
    }
    pub fn dm_enabled(&self) -> bool {
        self.dm_ecc() == 0b00
    }
    pub fn ecc_enabled(&self) -> bool {
        self.dm_ecc() == 0b11
    }
    pub fn trr_enabled(&self) -> bool {
        self.v[5] >> 7 & 1 == 1
    }
    pub fn trr_pc(&self) -> usize {
        (self.v[5] >> 6 & 1) as usize
    }
    pub fn trr_bank(&self) -> u32 {
        (self.v[5] & 15) as u32
    }
    /// imPRE tRP in nCK (MR6 OP[7:3] + 2; PC mode).
    pub fn impre_trp(&self) -> u32 {
        (self.v[6] >> 3) as u32 + 2
    }
    pub fn cattrip_force(&self, var: Variant) -> bool {
        var == Variant::Hbm2 && self.v[7] >> 7 & 1 == 1
    }
    pub fn loopback(&self) -> bool {
        self.v[7] & 1 == 1
    }
    /// MISR control: HBM2 OP[5:3] (0 preset, 1 LFSR, 2 register, 3 MISR, 4 LFSR compare); HBM1 OP[4:3] (0 clear, 1 LFSR, 2 register, 3 MISR).
    pub fn misr_ctl(&self, var: Variant) -> u8 {
        match var {
            Variant::Hbm2 => self.v[7] >> 3 & 7,
            Variant::Hbm1 => self.v[7] >> 3 & 3,
        }
    }
    /// Read mux control: 1 MISR registers, 2 Rx sampler, 3 LFSR_COMPARE_STICKY.
    pub fn read_mux(&self) -> u8 {
        self.v[7] >> 1 & 3
    }
    pub fn da28_lockout(&self) -> bool {
        self.v[8] & 1 == 1
    }
}

/// Check an MRS of register `mr` with opcode `op` against the reserved registers / encodings / bits and the cross-register rules of the
/// configuration; `after` are the registers with the new value applied. Returns (rule, detail) for each problem.
pub fn check_mrs(cfg: &Config, t: &Timings, mr: usize, op: u8, after: &ModeRegisters) -> Vec<(Rule, String)> {
    let mut out = Vec::new();
    let var = cfg.variant;
    let hbm1 = var == Variant::Hbm1;
    macro_rules! res {
        ($cond:expr, $what:expr) => {
            if $cond {
                out.push((Rule::mrs_reserved, format!("MR{mr} = {op:#04x}: {}", $what)));
            }
        };
    }
    match mr {
        0 => res!(op >> 3 & 1 != 0, "OP3 is reserved (must be 0)"),
        1 => {
            res!(op >> 5 > 4, "driver strength code is reserved");
            res!(op & 31 < 3, "write recovery codes 0-2 are reserved");
        }
        2 => {
            if hbm1 {
                // HBM1: no ERL/EWL, every RL code valid
            } else {
                res!(after.rl(var).is_none(), "read latency code is reserved with the current ERL");
            }
        }
        3 => res!(op & 63 < 3, "RAS codes 0-2 are reserved"),
        4 => {
            res!(if hbm1 { op >> 4 != 0 } else { op >> 6 != 0 }, "reserved bits must be 0");
            if op & 3 == 0b01 {
                out.push((Rule::dm_ecc_combo, format!("MR4 = {op:#04x}: DM and ECC cannot be enabled together (OP[1:0] = 01)")));
            }
            res!(!hbm1 && after.rl(var).is_none(), "read latency code is reserved with the new ERL");
        }
        5 => res!(if hbm1 { op != 0 } else { op >> 4 & 3 != 0 }, "reserved bits must be 0"),
        6 => res!(if hbm1 { op != 0 } else { op & 7 != 0 }, "reserved bits must be 0"),
        7 => res!(if hbm1 { op >> 5 != 0 } else { op >> 6 & 1 != 0 }, "reserved bits must be 0"),
        8 => res!(if hbm1 { op != 0 } else { op >> 1 != 0 }, "reserved bits must be 0"),
        15 => res!(op >> 3 != 0, "OP[7:3] are reserved"),
        _ => res!(true, "mode register is reserved (MR9-MR14)"),
    }
    if mr == 3 {
        if cfg.mode == Mode::PseudoChannel && after.bl() != 4 {
            out.push((Rule::pc_bl4, "pseudo channel mode requires BL4 (MR3 OP7 = 1)".into()));
        }
        if cfg.mode == Mode::Legacy && after.bank_groups() && after.bl() == 4 {
            out.push((Rule::bg_bl2_legacy, "legacy mode with bank groups enabled requires BL2".into()));
        }
        if !after.bank_groups() && t.tck < crate::config::Config::fckbg_max_tck_ps() {
            out.push((Rule::fckbg, format!("bank groups disabled at tCK {} ps (fCK above 500 MHz)", t.tck)));
        }
    }
    out
}
