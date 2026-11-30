// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0-MR19 (JESD330-4 §5.1 Tables 9-30, p.23-35): storage, typed accessors and the validity rules of an MRS write.

use crate::mutation;
use crate::rules::Rule;
use crate::timing::{Limits, Options};

pub const NUM_MR: usize = 20;

/// The mode registers of one HBM channel (common to both pseudo channels).
#[derive(Clone, Debug)]
pub struct ModeRegs {
    pub r: [u8; NUM_MR],
    /// Bit n set once MRn was written since reset.
    pub written: u32,
}

impl Default for ModeRegs {
    fn default() -> Self {
        let mut r = [0u8; NUM_MR];
        r[0] = 0b0000_0100; // TCSR enabled (Table 10)
        r[6] = (2 << 3) | 2; // 16.7 ohm pull-up and pull-down (Table 16)
        for i in [13usize, 14, 18] {
            r[i] = 32 << 1; // VREF 0.50 x VDDQ/2 (Tables 24, 25, 29)
        }
        ModeRegs { r, written: 0 }
    }
}

impl ModeRegs {
    pub fn pl(&self) -> u32 {
        (self.r[1] >> 5) as u32
    }
    pub fn wl(&self) -> u32 {
        (self.r[1] & 0x1F) as u32
    }
    pub fn rl(&self) -> u32 {
        self.r[2] as u32
    }
    pub fn wr(&self) -> u32 {
        self.r[3] as u32
    }
    pub fn ras(&self) -> u32 {
        self.r[4] as u32
    }
    pub fn rtp(&self) -> u32 {
        (self.r[5] & 0xF) as u32
    }
    pub fn drfm(&self) -> bool {
        self.r[0] & 8 != 0
    }
    pub fn tcsr(&self) -> bool {
        self.r[0] & 4 != 0
    }
    pub fn cattrip_force(&self) -> bool {
        self.r[7] & 0x80 != 0
    }
    pub fn brc(&self) -> u32 {
        2 + (self.r[8] >> 6) as u32
    }
    pub fn rfml(&self) -> u8 {
        (self.r[8] >> 4) & 3
    }
    pub fn ecslog(&self) -> bool {
        self.r[8] & 4 != 0
    }
    pub fn da_lock(&self) -> bool {
        self.r[8] & 1 != 0
    }
    pub fn md(&self) -> bool {
        self.r[9] & 1 != 0
    }
    pub fn sevr(&self) -> bool {
        self.r[9] & 2 != 0
    }
    pub fn ecctm(&self) -> bool {
        self.r[9] & 4 != 0
    }
    pub fn eccvec_cw1(&self) -> bool {
        self.r[9] & 8 != 0
    }
    pub fn ecsref(&self) -> bool {
        self.r[9] & 0x10 != 0
    }
    pub fn ecssrf(&self) -> bool {
        self.r[9] & 0x20 != 0
    }
    pub fn ecscem(&self) -> bool {
        self.r[9] & 0x40 != 0
    }
    /// All of MR1..MR5 (latencies and recovery) written since reset.
    pub fn latencies_programmed(&self) -> bool {
        self.written & 0b11_1110 == 0b11_1110
    }
}

/// Check an MRS write `MRma = op` against the register definitions (Tables 10-30). Returns the violated rules with a detail text
/// (the write is applied regardless: the standard gives no defined result for a reserved setting, the model records it and stores the opcode).
pub fn validate(ma: u8, op: u8, lim: &Limits, opts: &Options) -> Vec<(Rule, String)> {
    let mut v = Vec::new();
    let res = |s: String| (Rule::mr_reserved, s);
    if ma as usize >= NUM_MR {
        v.push(res(format!("MRS to MA {ma:#x}: no such mode register (MR0..MR19)")));
        return v;
    }
    if ma >= 16 && !opts.extended_mr {
        v.push(res(format!("MR{ma} is not supported (DEVICE_ID EXTENDED_MR = 0)")));
        return v;
    }
    match ma {
        0 => {
            if op & 0x70 != 0 {
                v.push(res(format!("MR0 OP[6:4] = {:#x}: CA/write/read parity are not supported in SPHBM4 (§6.4, erratum E1)", (op >> 4) & 7)));
            }
            if op & 0x03 != 0 {
                v.push(res(format!("MR0 OP[1:0] = {:#x}: DBI is not supported in SPHBM4 (§2, §6.2)", op & 3)));
            }
        }
        1 => {
            let pl = op >> 5;
            let wl = (op & 0x1F) as u32;
            if pl > 4 {
                v.push(res(format!("MR1 PL = {pl} (0..4)")));
            }
            if (wl as i64) < mutation::adjust(Rule::mr_wl, 4) || (wl as i64) > mutation::adjust_hi(Rule::mr_wl, 19) {
                v.push((Rule::mr_wl, format!("MR1 WL = {wl} (4..19 nCK)")));
            }
        }
        2 => {
            if (op as i64) < mutation::adjust(Rule::mr_rl, 17) || (op as i64) > mutation::adjust_hi(Rule::mr_rl, 90) {
                v.push((Rule::mr_rl, format!("MR2 RL = {op} (17..90 nCK)")));
            }
        }
        3 => {
            if !(4..=63).contains(&op) {
                v.push(res(format!("MR3 WR = {op} (4..63 nCK)")));
            } else if (op as i64) < mutation::adjust(Rule::mr_wr, lim.twr_ck as i64) {
                v.push((Rule::mr_wr, format!("MR3 WR = {op} < RU(tWR/tCK) = {}", lim.twr_ck)));
            }
        }
        4 => {
            if !(4..=63).contains(&op) {
                v.push(res(format!("MR4 RAS = {op} (4..63 nCK)")));
            } else if (op as i64) < mutation::adjust(Rule::mr_ras, lim.tras_ck.min(63) as i64) {
                v.push((Rule::mr_ras, format!("MR4 RAS = {op} < RU(tRAS/tCK) = {}", lim.tras_ck)));
            }
        }
        5 => {
            if op >> 4 != 0 {
                v.push(res(format!("MR5 OP[7:4] = {:#x} (RFU, must be 0)", op >> 4)));
            }
            let rtp = (op & 0xF) as u32;
            if rtp < 2 {
                v.push(res(format!("MR5 RTP = {rtp} (2..15 nCK)")));
            } else if (rtp as i64) < mutation::adjust(Rule::mr_rtp, lim.trtp_ck as i64) {
                v.push((Rule::mr_rtp, format!("MR5 RTP = {rtp} < RU(tRTP/tCK) = {}", lim.trtp_ck)));
            }
        }
        6 => {
            if (op >> 3) & 7 > 3 || op & 7 > 3 {
                v.push(res(format!("MR6 driver strength code reserved ({op:#04x})")));
            }
        }
        7 => {
            if (op >> 3) & 7 > 4 {
                v.push(res(format!("MR7 OP[5:3] = {} reserved", (op >> 3) & 7)));
            }
            if op & 4 != 0 {
                v.push(res("MR7 OP2 (RFU) must be 0".into()));
            }
        }
        8 => {
            let brc = op >> 6;
            if brc == 3 || brc as u32 + 2 > opts.brc_max as u32 {
                v.push(res(format!("MR8 BRC = {brc:#04b}: not supported (DEVICE_ID DRFM_BRC)")));
            }
            if (op >> 4) & 3 != 0 && !opts.arfm {
                v.push(res("MR8 RFM level != 00 but ARFM is not supported (DEVICE_ID ARFM = 0)".into()));
            }
            if op & 8 != 0 {
                v.push(res("MR8 OP3 WDQS-to-CK training is not supported in SPHBM4 (§6.1.7, erratum E2)".into()));
            }
        }
        10 | 11 => {
            if (op & 0xF) == 8 || (op >> 4) == 8 {
                v.push(res(format!("MR{ma} DCA code 1000 is reserved")));
            }
        }
        13 | 14 => {
            if op & 0x81 != 0 {
                v.push(res(format!("MR{ma} OP[7] and OP[0] are RFU (must be 0)")));
            }
        }
        15 => {
            if op >> 4 != 0 {
                v.push(res("MR15 OP[7:4] RFU must be 0".into()));
            }
        }
        18 => {
            if !opts.per_pc_vrefd {
                v.push(res("MR18 is not supported (DEVICE_ID PER_PC_VREFD = 0)".into()));
            } else if op & 0x81 != 0 {
                v.push(res("MR18 OP[7] and OP[0] are RFU".into()));
            }
        }
        19
            if op != 0 => {
                v.push(res("MR19 is RFU (00000000)".into()));
            }
        _ => {}
    }
    v
}
