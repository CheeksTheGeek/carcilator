// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers MR0..MR19 (JESD270-4A §5 Tables 9-30): storage, field decode and the write-time legality checks.

use crate::config::{Config, DeviceId, Variant};
use crate::rules::Rule;
use crate::timing::{ru, Timings};

#[derive(Clone, Debug)]
pub struct ModeRegisters {
    pub raw: [u8; 20],
    /// Which registers were ever written since reset (no defaults are defined, §5).
    pub written: [bool; 20],
}

impl Default for ModeRegisters {
    fn default() -> Self {
        let mut raw = [0u8; 20];
        // Defaults stated in the tables: TCSR = 1 (MR0 OP2), driver strengths 010 (MR6), VREF 100000 (MR13/14/18).
        raw[0] = 0x04;
        raw[6] = 0b0001_0010;
        raw[13] = 0b0100_0000;
        raw[14] = 0b0100_0000;
        raw[18] = 0b0100_0000;
        ModeRegisters { raw, written: [false; 20] }
    }
}

macro_rules! bit {
    ($name:ident, $mr:expr, $b:expr) => {
        pub fn $name(&self) -> bool {
            (self.raw[$mr] >> $b) & 1 == 1
        }
    };
}

impl ModeRegisters {
    bit!(capar, 0, 6);
    bit!(wpar, 0, 5);
    bit!(rpar, 0, 4);
    bit!(drfm, 0, 3);
    bit!(tcsr, 0, 2);
    bit!(wdbi, 0, 1);
    bit!(rdbi, 0, 0);
    bit!(dcm_flip, 6, 7);
    bit!(dcm, 6, 6);
    bit!(cattrip, 7, 7);
    bit!(rpst4, 7, 6);
    bit!(loopback, 7, 0);
    bit!(wdqs2ck, 8, 3);
    bit!(ecslog, 8, 2);
    bit!(rxoffc, 8, 1);
    bit!(ecsres, 9, 7);
    bit!(ecscem, 9, 6);
    bit!(ecssrf, 9, 5);
    bit!(ecsref, 9, 4);
    bit!(eccvec_cw1, 9, 3);
    bit!(ecctm, 9, 2);
    bit!(sevr, 9, 1);
    bit!(md, 9, 0);
    pub fn pl(&self) -> u32 {
        (self.raw[1] >> 5) as u32
    }
    pub fn wl(&self) -> u32 {
        (self.raw[1] & 0x1f) as u32
    }
    pub fn rl(&self) -> u32 {
        self.raw[2] as u32
    }
    pub fn wr(&self) -> u32 {
        self.raw[3] as u32
    }
    pub fn ras(&self) -> u32 {
        self.raw[4] as u32
    }
    pub fn rtp(&self) -> u32 {
        (self.raw[5] & 0xf) as u32
    }
    /// BRC rows: 2, 3 or 4 (MR8 OP[7:6] = 00, 01, 10).
    pub fn brc(&self) -> u32 {
        2 + (self.raw[8] >> 6) as u32
    }
    /// ARFM level 0 (default) .. 3 (C).
    pub fn rfml(&self) -> u8 {
        (self.raw[8] >> 4) & 3
    }
    pub fn rpst_pulses(&self) -> u32 {
        if self.rpst4() { 4 } else { 2 }
    }
    pub fn dca_wdqs(&self, pc: usize) -> u8 {
        (self.raw[11] >> (4 * pc)) & 0xf
    }
    pub fn dca_rdqs(&self, pc: usize) -> u8 {
        (self.raw[10] >> (4 * pc)) & 0xf
    }
}

/// Is `a` a legal MR0..19 write for this device? Returns the violated rule and why (the first problem found). `old` is the register file before.
/// fCKDCA = 1200 MHz: the largest tCK (fs, rounded down from 833.33 ps) at which a DCA code or the DCM may be used.
pub const FCKDCA_TCK_MAX_FS: u64 = 833_333;

pub fn check_write(cfg: &Config, id: &DeviceId, t: &Timings, old: &ModeRegisters, ma: u8, op: u8) -> Option<(Rule, String)> {
    let r = |m: String| Some((Rule::mr_reserved, m));
    if ma > 19 {
        return r(format!("MA {ma} is not a mode register"));
    }
    if ma >= 16 && !id.extended_mr {
        return r(format!("MR{ma} needs EXTENDED_MR (DEVICE_ID[179])"));
    }
    match ma {
        0 => {
            if op & 0x80 != 0 {
                return r("MR0 OP7 (test mode) is vendor only".into());
            }
            if cfg.variant == Variant::Sphbm4Hbi && op & 0b0011_0011 != 0 {
                return Some((Rule::sphbm4_pins, format!("MR0 = {op:#04x} enables DBIac or data parity (JESD330-4 §2)")));
            }
        }
        1 => {
            let (pl, wl) = (op >> 5, op & 0x1f);
            if pl > 4 {
                return Some((Rule::mr_latency, format!("PL code {pl} reserved")));
            }
            if !(4..=19).contains(&wl) {
                return Some((Rule::mr_latency, format!("WL code {wl} outside 4..19")));
            }
        }
        2 => {
            if !(17..=90).contains(&op) {
                return Some((Rule::mr_latency, format!("RL code {op} outside 17..90")));
            }
        }
        3 => {
            if !(4..=63).contains(&op) {
                return r(format!("WR code {op} outside 4..63"));
            }
            let need = ru(t.twr_fs, t.tck_fs);
            if (op as u64) < need {
                return Some((Rule::mr_wr, format!("WR = {op} nCK < RU(tWR/tCK) = {need}")));
            }
        }
        4 => {
            if !(4..=63).contains(&op) {
                return r(format!("RAS code {op} outside 4..63"));
            }
            let need = ru(t.tras_fs, t.tck_fs);
            if (op as u64) < need {
                return Some((Rule::mr_ras, format!("RAS = {op} nCK < RU(tRAS/tCK) = {need}")));
            }
        }
        5 => {
            if op & 0xf0 != 0 {
                return r("MR5 OP[7:4] are RFU".into());
            }
            if !(2..=15).contains(&(op & 0xf)) {
                return r(format!("RTP code {} outside 2..15", op & 0xf));
            }
            let need = ru(t.trtp_fs, t.tck_fs);
            if ((op & 0xf) as u64) < need {
                return Some((Rule::mr_rtp, format!("RTP = {} nCK < RU(tRTP/tCK) = {need}", op & 0xf)));
            }
        }
        6 => {
            if (op >> 3) & 7 > 3 || op & 7 > 3 {
                return r("MR6 driver strength code reserved".into());
            }
            if op & 0x40 != 0 && t.tck_fs > FCKDCA_TCK_MAX_FS {
                return Some((Rule::fCKDCA, "DCM needs fCK >= fCKDCA (1200 MHz)".into()));
            }
        }
        7 => {
            if op & 0x04 != 0 {
                return r("MR7 OP2 is RFU".into());
            }
            if op & 0x40 != 0 && !id.prog_rdqs_pst {
                return r("programmable tRPST not supported (PROG_RDQS_PST = 0)".into());
            }
            let m = (op >> 3) & 7;
            if m > 4 {
                return r(format!("DWORD MISR control {m} reserved"));
            }
        }
        8 => {
            if op >> 6 == 3 {
                return r("BRC 11 is RFU".into());
            }
            if (op >> 6) > id.drfm_brc {
                return r(format!("BRC {} not supported (DRFM_BRC = {})", op >> 6, id.drfm_brc));
            }
            if (op >> 4) & 3 != 0 && !id.arfm {
                return Some((Rule::rfm_level, "RFM level A..C selected on a device without ARFM (Table 40 note 1)".into()));
            }
            if op & 2 != 0 && !id.rxoffc {
                return r("Rx offset calibration not supported (RXoffC = 0)".into());
            }
            if (op >> 4) & 3 != old.rfml() && old.written[8] {
                // the RAA counts must be 0 first: checked by the device, which knows them
            }
        }
        9 => {
            if op & 0x04 != 0 && op & 0x02 == 0 {
                return Some((Rule::mr_combination, "ECC engine test mode needs severity reporting (SEVR = 1)".into()));
            }
        }
        10 => {
            if !id.read_dca && op != 0 {
                return r("RDQS DCA not supported (READ_DCA = 0)".into());
            }
            if op & 0xf == 8 || op >> 4 == 8 {
                return r("DCA code 1000 reserved".into());
            }
            // a DCA code other than 0000 needs fCK >= fCKDCA (Table 108 note 36)
            if op != old.raw[ma as usize] && op != 0 && t.tck_fs > FCKDCA_TCK_MAX_FS {
                return Some((Rule::fCKDCA, format!("MR{ma} DCA code {op:#04x} needs fCK >= fCKDCA (1200 MHz)")));
            }
        }
        11 => {
            if op & 0xf == 8 || op >> 4 == 8 {
                return r("DCA code 1000 reserved".into());
            }
            // a DCA code other than 0000 needs fCK >= fCKDCA (Table 108 note 36)
            if op != old.raw[ma as usize] && op != 0 && t.tck_fs > FCKDCA_TCK_MAX_FS {
                return Some((Rule::fCKDCA, format!("MR{ma} DCA code {op:#04x} needs fCK >= fCKDCA (1200 MHz)")));
            }
        }
        13 | 14 | 18 => {
            if op & 0x81 != 0 {
                return r(format!("MR{ma} OP7 / OP0 are RFU"));
            }
            if ma == 18 && !id.per_pc_vrefd {
                return r("per-PC VREFD not supported (PER_PC_VREFD = 0)".into());
            }
        }
        15 => {
            if op & 0xf0 != 0 {
                return r("MR15 OP[7:4] are RFU".into());
            }
        }
        19
            if op != 0 => {
                return r("MR19 is RFU".into());
            }
        _ => {}
    }
    None
}
