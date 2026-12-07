// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers (JESD209-5C §6): MR0..MR127 with the three FSP copies of the replicated registers (Table 254), field accessors and the latency
//! decoders (Tables 63, 65, 66).

use crate::generated::{COMBO, MR1_WL, MR2_RL, NWR};
use crate::timing::{Config, Kind, Mode, Org, Width};

/// Registers with three physical copies (one per frequency set point), Table 58 / 254.
pub const REPLICATED: &[usize] = &[1, 2, 3, 10, 11, 12, 14, 15, 17, 18, 19, 20, 22, 24, 30];
/// Read-only registers (writes are ignored, Table 58 note 4).
pub const READ_ONLY: &[usize] = &[0, 4, 5, 6, 7, 8, 27, 29, 35, 36, 38, 39, 43, 44, 45, 47, 48, 49, 50, 51, 52, 53, 54];
/// Registers MRR can return (R or R/W in Table 58; write-only registers return undefined data).
pub const READABLE: &[usize] = &[0, 1, 3, 4, 5, 6, 7, 8, 11, 12, 14, 15, 16, 17, 19, 21, 24, 26, 27, 29, 35, 36, 37, 38, 39, 40, 41, 43, 44, 45, 47, 48, 49, 50, 51, 52, 53, 54, 57];

/// RFU bit mask of a register (bits that must be written 0, Table 58 note 1) for the device kind.
pub fn rfu_mask(ma: usize, kind: Kind) -> u8 {
    match ma {
        1 => 0b0000_0111,
        13 => 0b0000_1000,
        15 if kind == Kind::L5 => 0b1000_0000,
        18 => 0b0010_0000,
        19 => (if kind == Kind::L5 { 0b1100_0000 } else { 0 }) | 0b0010_0000,
        22 => 0b0000_1111,
        28 => 0b1101_0000,
        46 => 0b1111_1000,
        _ => 0,
    }
}

#[derive(Clone, Debug)]
pub struct ModeRegisters {
    common: [u8; 128],
    fsp: [[u8; 128]; 3],
    /// CBT mode 1 / 2 active: the FSP in use during training (MR16 OP[5:4]).
    pub cbt_fsp: Option<usize>,
}

impl ModeRegisters {
    /// Power-up defaults (Table 18); other registers reset to 0 (defined here).
    pub fn new(cfg: &Config) -> ModeRegisters {
        let mut m = ModeRegisters { common: [0; 128], fsp: [[0; 128]; 3], cbt_fsp: None };
        for f in 0..3 {
            m.fsp[f][3] = 0b0001_0110; // BK/BG ORG 16B, PDDS RZQ/6
            m.fsp[f][12] = 0x50;
            m.fsp[f][14] = 0x50;
            m.fsp[f][15] = 0x50;
            m.fsp[f][18] = 0x80; // CKR = 2:1
        }
        m.common[4] = 0x89; // TUF set, refresh multiplier 1x
        m.common[28] = 0b0000_0100; // ZQ interval 64 ms
        m.common[21] = cfg.options.optional_functions & 0x8f;
        m.common[31] = 0x55;
        m.common[32] = 0x55;
        let dens = match cfg.density_gb {
            2 => 0, 3 => 1, 4 => 2, 6 => 3, 8 => 4, 12 => 5, 16 => 6, 24 => 7, _ => 8,
        };
        m.common[8] = ((cfg.width == Width::X8) as u8) << 6 | dens << 2 | (cfg.kind == Kind::L5X) as u8;
        m.common[0] = ((cfg.width == Width::X8) as u8) << 1 | (cfg.options.wck_always_on_support as u8) << 2;
        if let Some((imt, mult)) = cfg.options.rfm {
            m.common[27] = (mult as u8) << 6 | ((imt / 8) as u8) << 1 | 1;
        }
        m
    }

    pub fn fsp_wr(&self) -> usize {
        ((self.common[16] & 3) as usize).min(2)
    }
    pub fn fsp_op_reg(&self) -> usize {
        (((self.common[16] >> 2) & 3) as usize).min(2)
    }
    /// The FSP whose registers are in use (FSP-OP, or the training FSP during command bus training).
    pub fn fsp_op(&self) -> usize {
        self.cbt_fsp.unwrap_or(self.fsp_op_reg())
    }
    pub fn get(&self, ma: usize) -> u8 {
        if REPLICATED.contains(&ma) { self.fsp[self.fsp_op()][ma] } else { self.common[ma] }
    }
    /// The copy a write with the current FSP-WR would hit.
    pub fn get_wr(&self, ma: usize) -> u8 {
        if REPLICATED.contains(&ma) { self.fsp[self.fsp_wr()][ma] } else { self.common[ma] }
    }
    pub fn get_fsp(&self, ma: usize, fsp: usize) -> u8 {
        if REPLICATED.contains(&ma) { self.fsp[fsp][ma] } else { self.common[ma] }
    }
    /// Write `op` to register `ma` (replicated registers go to the FSP-WR copy). Read-only registers are ignored.
    pub fn set(&mut self, ma: usize, op: u8) {
        if ma >= 128 || READ_ONLY.contains(&ma) {
            return;
        }
        if REPLICATED.contains(&ma) {
            let f = self.fsp_wr();
            self.fsp[f][ma] = op;
        } else {
            self.common[ma] = op;
        }
    }
    /// Backdoor write of a read-only status register (tests, the TUF / refresh multiplier of MR4).
    pub fn force(&mut self, ma: usize, op: u8) {
        self.common[ma] = op;
    }

    // ---- typed fields (current FSP-OP)
    pub fn org(&self) -> Option<Org> {
        match (self.get(3) >> 3) & 3 {
            0 => Some(Org::Bg),
            1 => Some(Org::B8),
            2 => Some(Org::B16),
            _ => None,
        }
    }
    /// 2 or 4.
    pub fn ckr(&self) -> u8 {
        if self.get(18) & 0x80 != 0 { 2 } else { 4 }
    }
    pub fn dvfsc(&self) -> u8 {
        self.get(19) & 3
    }
    pub fn wecc(&self) -> bool {
        (self.get(22) >> 4) & 3 == 1
    }
    pub fn recc(&self) -> bool {
        (self.get(22) >> 6) & 3 == 1
    }
    pub fn dbi_wr(&self) -> bool {
        self.get(3) & 0x80 != 0
    }
    pub fn dbi_rd(&self) -> bool {
        self.get(3) & 0x40 != 0
    }
    pub fn wls_b(&self) -> bool {
        self.get(3) & 0x20 != 0
    }
    pub fn dm_disable(&self) -> bool {
        self.common[13] & 0x20 != 0
    }
    pub fn rdqs_mode(&self) -> u8 {
        self.get(20) & 3
    }
    pub fn wck_fm_hf(&self) -> bool {
        self.get(18) & 0x08 != 0
    }
    pub fn wck_always_on(&self) -> bool {
        self.get(18) & 0x10 != 0
    }
    pub fn leveling(&self) -> bool {
        self.get(18) & 0x40 != 0
    }
    pub fn cbt_sel(&self) -> u8 {
        (self.common[16] >> 4) & 3
    }
    pub fn cbt_mode2(&self) -> bool {
        self.common[13] & 0x40 != 0
    }
    pub fn cbt_phase_fall(&self) -> bool {
        self.common[16] & 0x80 != 0
    }
    pub fn zq_cmd_mode(&self) -> bool {
        self.common[28] & 0x20 != 0
    }
    /// WCK post-amble length in tWCK (MR10 OP[3:2]): 2.5 / 4.5 / 6.5, as twice the value to stay integral.
    pub fn wck_pst_x2(&self) -> u32 {
        match (self.get(10) >> 2) & 3 {
            0 => 5,
            1 => 9,
            _ => 13,
        }
    }
    /// Read data copy (MR21 OP[5] enable, effective only when OP[1] says it is supported: "don't care" otherwise, Table 107 note 2).
    pub fn rd_dc_enable(&self) -> bool {
        self.common[21] & 0x22 == 0x22
    }
    /// Write data copy (MR21 OP[4] enable with OP[0] support, Table 107 note 1).
    pub fn wr_dc_enable(&self) -> bool {
        self.common[21] & 0x11 == 0x11
    }
    /// Write X (MR21 OP[6] enable with OP[2] support, Table 107 note 3).
    pub fn wx_enable(&self) -> bool {
        self.common[21] & 0x44 == 0x44
    }
    /// Write X may write ones and select the byte (MR21 OP[7] = 1B); 0B = "data to be written is 0 only".
    pub fn wx_ones(&self) -> bool {
        self.common[21] & 0x80 != 0
    }
    pub fn vref_ca(&self) -> u8 {
        self.get(12) & 0x7f
    }

    pub fn mode(&self) -> Option<Mode> {
        Some(Mode { org: self.org()?, ckr: self.ckr(), dvfsc: self.dvfsc().min(2), wecc: self.wecc(), recc: self.recc() })
    }
}

/// Latencies decoded from the mode registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    pub wl: u32,
    pub rl: u32,
    pub nrbtp: u32,
    pub nwr: u32,
}

/// Decode WL / RL / nRBTP / nWR for the current registers; `Err(reason)` for a reserved code.
pub fn latency(mr: &ModeRegisters, cfg: &Config, mode: &Mode) -> Result<Latency, String> {
    let ckr = mode.ckr;
    let wl_code = mr.get(1) >> 4;
    let wl = MR1_WL
        .iter()
        .find(|r| r.0 == ckr && r.1 == wl_code)
        .map(|r| if mr.wls_b() { r.3 } else { r.2 })
        .ok_or_else(|| format!("MR1 OP[7:4]={wl_code:04b} is reserved at WCK:CK {ckr}:1"))? as u32;
    let variant = match (mode.recc, mode.dvfsc) {
        (_, 1) => 1,
        (_, 2) => 2,
        (true, _) => 3,
        _ => 0,
    };
    let rl_code = mr.get(2) & 0xf;
    let row = MR2_RL
        .iter()
        .find(|r| r.0 == variant && r.1 == ckr && r.2 == rl_code)
        .ok_or_else(|| format!("MR2 OP[3:0]={rl_code:04b} is reserved at WCK:CK {ckr}:1 (variant {variant})"))?;
    // RL set: byte mode and read DBI / read data copy each count as one feature (Table 65 note 4), link ECC variant: set 1 for byte mode (note 5)
    let feat = (cfg.width == Width::X8) as usize + (mr.dbi_rd() || (mr.rd_dc_enable())) as usize;
    let rl = match (variant, feat) {
        (3, 0) => row.3,
        (3, _) => row.4,
        (_, 0) => row.3,
        (_, 1) => row.4,
        _ => if row.5 >= 0 { row.5 } else { row.4 },
    };
    let wr_code = mr.get(2) >> 4;
    let col = match (mode.dvfsc, mode.wecc, cfg.width) {
        (1, _, Width::X16) => 4,
        (1, _, Width::X8) => 5,
        (2, _, Width::X16) => 6,
        (2, _, Width::X8) => 7,
        (_, true, Width::X16) => 2,
        (_, true, Width::X8) => 3,
        (_, false, Width::X16) => 0,
        (_, false, Width::X8) => 1,
    };
    let nwr = NWR
        .iter()
        .find(|r| r.0 == ckr && r.1 == wr_code)
        .map(|r| r.4[col])
        .filter(|v| *v >= 0)
        .ok_or_else(|| format!("MR2 OP[7:4]={wr_code:04b} (nWR) is reserved / not available in this mode at WCK:CK {ckr}:1"))?;
    Ok(Latency { wl, rl: rl as u32, nrbtp: row.6 as u32, nwr: nwr as u32 })
}

/// Does the (kind, DVFSC mode, CKR, organization, data rate) combination exist (Tables 12/13)? `Err(reason)` otherwise.
pub fn combination_ok(cfg: &Config, mode: &Mode, rate: u32) -> Result<(), String> {
    let dv = match mode.dvfsc {
        0 => "off",
        1 => "on",
        _ => "edvfsc",
    };
    let org = match mode.org {
        Org::Bg => "BG",
        Org::B8 => "B8",
        Org::B16 => "B16",
    };
    if cfg.kind == Kind::L5X && mode.org == Org::B8 {
        return Err("8B mode does not apply to LPDDR5X (MR8 OP[1:0] = 01B)".into());
    }
    let prefix = if cfg.kind == Kind::L5 { "L5-" } else { "L5X-" };
    let grade = format!("{prefix}{}", cfg.grade_mbps);
    let c = COMBO.iter().find(|c| c.0 == grade && c.1 == dv && c.2 == mode.ckr && c.3 == org);
    match c {
        None => Err(format!("{org} mode with WCK:CK {}:1 and DVFSC {dv} is not supported (Tables 12/13)", mode.ckr)),
        Some(c) if rate as u64 * 1000 > c.4 as u64 * 1001 => Err(format!("data rate {rate} Mbps exceeds {} Mbps for {org} / {}:1 / DVFSC {dv} (Tables 12/13)", c.4, mode.ckr)),
        Some(_) => Ok(()),
    }
}

/// The MR1 OP[7:4] (write latency set A), MR2 OP[3:0] (read latency, no DBI / byte mode feature) and MR2 OP[7:4] (nWR) codes that are legal at `rate`
/// Mbps for the WCK:CK ratio `ckr` (Tables 63, 65, 66, 204, 205): what a controller programs. `None` when no band matches.
pub fn codes_for_rate(cfg: &Config, ckr: u8, rate: u32) -> Option<(u8, u8, u8)> {
    use crate::generated::{SYNC_RD, SYNC_WR};
    let wl = SYNC_WR.iter().find(|r| r.0 == ckr && rate >= r.1 && rate <= r.2)?.3;
    let wlc = MR1_WL.iter().find(|r| r.0 == ckr && r.2 == wl)?.1;
    let rl = SYNC_RD.iter().find(|r| r.0 == 0 && r.1 == ckr && rate >= r.2 && rate <= r.3)?.4;
    let rlc = MR2_RL.iter().find(|r| r.0 == 0 && r.1 == ckr && r.3 == rl)?.2;
    let col = if cfg.width == Width::X16 { 0 } else { 1 };
    let nwr = NWR.iter().find(|r| r.0 == ckr && rate >= r.2 && rate <= r.3 && r.4[col] >= 0)?.1;
    Some((wlc, rlc, nwr))
}
