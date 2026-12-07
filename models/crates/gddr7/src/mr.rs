// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers (JESD239F §4, Tables 20-55): storage, field accessors, the MRS legality checks.

use crate::rules::Rule;

/// The 64 mode registers (12 bits each) and which have been written since reset (latency registers have no defined default).
#[derive(Clone, Debug)]
pub struct ModeRegs {
    pub r: [u16; 64],
    pub written: u64,
}

impl Default for ModeRegs {
    fn default() -> Self {
        ModeRegs::reset()
    }
}

fn mask(hi: u32, lo: u32) -> u16 {
    (((1u32 << (hi - lo + 1)) - 1) << lo) as u16
}

/// Writable-in-bank-active registers (§4 p.40): MR5-MR7, MR16-MR21, MR23-MR26.
pub fn writable_when_active(mr: u8) -> bool {
    matches!(mr, 5..=7 | 16..=21 | 23..=26)
}

/// Frequency dependent registers MR10-MR15.
pub fn is_fdmr(mr: u8) -> bool {
    (10..=15).contains(&mr)
}

impl ModeRegs {
    /// Power-up / reset state: Table 55 defaults (all zero except VREFCA = 0101111B); the latency registers are not defined.
    pub fn reset() -> ModeRegs {
        let mut r = [0u16; 64];
        r[14] = 0b010_1111;
        ModeRegs { r, written: 0 }
    }

    pub fn field(&self, mr: u8, hi: u32, lo: u32) -> u16 {
        (self.r[mr as usize] & mask(hi, lo)) >> lo
    }

    pub fn set(&mut self, mr: u8, op: u16) {
        self.r[mr as usize] = op & 0xfff;
        self.written |= 1 << mr;
    }

    pub fn is_written(&self, mr: u8) -> bool {
        self.written >> mr & 1 != 0
    }

    // ---- MR0
    pub fn cabi_en(&self) -> bool {
        self.field(0, 0, 0) == 0
    }
    pub fn rdcrc(&self) -> bool {
        self.field(0, 3, 3) != 0
    }
    pub fn wrcrc(&self) -> bool {
        self.field(0, 4, 4) != 0
    }
    pub fn slx2cat(&self) -> bool {
        self.field(0, 5, 5) == 0
    }
    pub fn srslx2cat(&self) -> bool {
        self.field(0, 6, 6) == 0
    }
    pub fn pam3(&self) -> bool {
        self.field(0, 8, 8) != 0
    }
    pub fn severity(&self) -> bool {
        self.field(0, 9, 9) != 0
    }
    pub fn poison(&self) -> bool {
        self.field(0, 10, 10) != 0
    }
    pub fn fd_flag(&self) -> bool {
        self.field(0, 11, 11) != 0
    }
    // ---- latencies
    pub fn rl(&self) -> u32 {
        self.field(1, 5, 0) as u32
    }
    pub fn dqerl(&self) -> u32 {
        self.field(1, 11, 8) as u32
    }
    pub fn wl(&self) -> u32 {
        self.field(2, 4, 0) as u32
    }
    /// WRCRC2ERR, normal range (OP[11:7], OP6 = 0) or extended (OP[11:6]).
    pub fn wrcrc2err(&self, extended: bool) -> u32 {
        if extended { self.field(2, 11, 6) as u32 } else { self.field(2, 11, 7) as u32 }
    }
    pub fn ras(&self) -> u32 {
        self.field(3, 6, 0) as u32
    }
    pub fn wr(&self) -> u32 {
        self.field(4, 6, 0) as u32
    }
    pub fn rtpsb(&self, extended: bool) -> u32 {
        if extended { self.field(4, 11, 7) as u32 } else { self.field(4, 11, 8) as u32 }
    }
    // ---- MR5
    pub fn sev2err(&self) -> bool {
        self.field(5, 9, 9) != 0
    }
    pub fn dqe_hz(&self) -> bool {
        self.field(5, 10, 10) != 0
    }
    pub fn cal_upd_all(&self) -> bool {
        self.field(5, 8, 7) == 0
    }
    // ---- MR8
    /// MR8 OP[1:0]: the ARFM level (0 = default, 1 - 3 = A - C).
    pub fn arfm_level(&self) -> u8 {
        self.field(8, 1, 0) as u8
    }
    /// MR8 OP8: data path protection (§7.8).
    pub fn dpp(&self) -> bool {
        self.field(8, 8, 8) != 0
    }
    /// MR5 OP11: DPP test mode (§7.8.3): a read returns the DPP parity bit inverted.
    pub fn dpp_tm(&self) -> bool {
        self.field(5, 11, 11) != 0
    }
    pub fn drfm(&self) -> bool {
        self.field(8, 2, 2) != 0
    }
    pub fn brc(&self) -> u32 {
        self.field(8, 4, 3) as u32 + 2
    }
    pub fn hibernate(&self) -> bool {
        self.field(8, 11, 11) != 0
    }
    // ---- MR9 / MR12 (RCK)
    pub fn rckmode(&self) -> u8 {
        self.field(9, 1, 0) as u8
    }
    pub fn rck_ls(&self) -> u32 {
        if self.field(9, 2, 2) != 0 { 2 } else { 0 }
    }
    pub fn rcken(&self) -> u32 {
        self.field(9, 7, 3) as u32 + 6
    }
    pub fn rckstop_lat(&self) -> u32 {
        10 + 2 * self.field(9, 11, 9) as u32
    }
    pub fn wck_freq_code(&self) -> u8 {
        self.field(12, 8, 4) as u8
    }
    pub fn rcktype_diff(&self) -> bool {
        self.field(12, 10, 10) != 0
    }
    pub fn rcklevel(&self) -> bool {
        self.field(12, 11, 11) != 0
    }
    // ---- MR15
    pub fn capar(&self) -> bool {
        self.field(15, 0, 0) != 0
    }
    pub fn caparblk(&self) -> bool {
        self.field(15, 1, 1) != 0
    }
    pub fn csp_fb(&self) -> bool {
        self.field(15, 2, 2) != 0
    }
    pub fn caparblk_lat(&self) -> u32 {
        self.field(15, 5, 3) as u32
    }
    pub fn caparblk_explicit(&self) -> bool {
        self.field(15, 6, 6) != 0
    }
    pub fn capar2err(&self) -> u32 {
        self.field(15, 11, 8) as u32
    }
    // ---- MR20
    pub fn scramble_code32(&self, bytes: [u8; 4]) -> u32 {
        u32::from_le_bytes(bytes)
    }
    // ---- MR22/23/29/30
    pub fn ecs_on(&self) -> bool {
        self.field(22, 11, 11) != 0
    }
    /// MR30 OP0: ECC engine test mode; OP1: error vector pattern (0 = CW0, 1 = CW1); OP[7:2]: ECC parity bit error injection (§7.3 Table 114).
    pub fn ecc_tm(&self) -> bool {
        self.field(30, 0, 0) != 0
    }
    pub fn ecc_cw1(&self) -> bool {
        self.field(30, 1, 1) != 0
    }
    pub fn ecc_par_sel(&self) -> u8 {
        self.field(30, 7, 2) as u8
    }
    pub fn dt_lfsr(&self) -> bool {
        self.field(23, 0, 0) != 0
    }
    /// MR23 OP6: start (1B) / stop (0B) the CA interval oscillator (§5.5.2 Table 69).
    pub fn caosc(&self) -> bool {
        self.field(23, 6, 6) != 0
    }
    pub fn lfsr_prbs11(&self) -> bool {
        self.field(23, 1, 1) != 0
    }
    pub fn lfsr_cnt_reset(&self) -> bool {
        self.field(23, 2, 2) != 0
    }
    /// LFSR_RST_MODE = 1: the burst error counters are reset only by LFSR_CNT_RESET.
    pub fn lfsr_manual_reset(&self) -> bool {
        self.field(23, 3, 3) != 0
    }
    pub fn dt_eye_mask(&self) -> u8 {
        self.field(23, 5, 4) as u8
    }
    /// LFSR_CNT_MODE = 1: two 6-bit counters per lane (upper / lower eye).
    pub fn lfsr_dual(&self) -> bool {
        self.field(23, 7, 7) != 0
    }
    pub fn dq_map(&self) -> u8 {
        self.field(29, 4, 0) as u8
    }
}

/// RFU bits of each register that must be programmed 0 (Tables 21-54): (mr, hi, lo).
pub const RFU_FIELDS: &[(u8, u32, u32)] = &[
    (0, 2, 1),
    (1, 7, 6),
    (2, 5, 5),
    (3, 11, 7),
    (5, 4, 4),
    (5, 6, 6),
    (6, 11, 8),
    (9, 8, 8),
    (10, 11, 0),
    (11, 11, 0),
    (12, 9, 9),
    (15, 7, 7),
    (16, 7, 7),
    (17, 7, 7),
    (18, 5, 4),
    (19, 5, 4),
    (20, 8, 8),
    (21, 7, 4),
    (22, 7, 0),
    (25, 9, 5),
    (26, 7, 4),
    (27, 11, 8),
    (28, 11, 0),
    (29, 11, 6),
    (30, 11, 9),
    (31, 10, 8),
];

/// The static legality of an MRS opcode independent of the device state: reserved codes and RFU bits.
/// Returns a description when the write is illegal (rule `MR(reserved)`).
pub fn check_reserved(mr: u8, op: u16) -> Option<String> {
    if mr >= 32 && mr < 48 {
        return Some(format!("MR{mr} is RFU"));
    }
    if mr >= 48 {
        return None; // vendor specific
    }
    let m = ModeRegs { r: {
        let mut r = [0u16; 64];
        r[mr as usize] = op;
        r
    }, written: 0 };
    for &(n, hi, lo) in RFU_FIELDS {
        if n == mr && m.field(mr, hi, lo) != 0 {
            return Some(format!("MR{mr} OP[{hi}:{lo}] is RFU and must be 0 (got {:#x})", m.field(mr, hi, lo)));
        }
    }
    match mr {
        30 if m.ecc_par_sel() >> 4 == 0b10 => {
            return Some(format!("MR30 OP[7:2] = {:#04x}: ECC_PAR_SEL 10 XXXXB is RFU (Table 114)", m.ecc_par_sel()));
        }
        1 => {
            let rl = m.rl();
            if !(10..=47).contains(&rl) {
                return Some(format!("MR1 RL code {rl} is reserved (legal 10..=47)"));
            }
            if m.dqerl() > 12 {
                return Some(format!("MR1 DQERL {} is reserved (legal 0..=12)", m.dqerl()));
            }
        }
        2 => {
            let wl = m.wl();
            if !(6..=31).contains(&wl) {
                return Some(format!("MR2 WL code {wl} is reserved (legal 6..=31)"));
            }
            let w = m.wrcrc2err(false);
            // OP6 = 1 selects the extended coding; the normal range is OP[11:7] = 10..=31 with OP6 = 0
            if m.field(2, 6, 6) == 0 && !(10..=31).contains(&w) && w != 0 {
                return Some(format!("MR2 WRCRC2ERR {w} is reserved (normal range 10..=31)"));
            }
        }
        3 => {
            let v = m.ras();
            if !(4..=80).contains(&v) {
                return Some(format!("MR3 RAS {v} is reserved (legal 4..=80)"));
            }
        }
        4 => {
            let v = m.wr();
            if !(4..=80).contains(&v) {
                return Some(format!("MR4 WR {v} is reserved (legal 4..=80)"));
            }
            let t = m.rtpsb(false);
            if !(4..=15).contains(&t) {
                return Some(format!("MR4 RTPSB {t} is reserved (normal range 4..=15)"));
            }
        }
        9 => {
            // RCKEN 00000B..11111B all legal; RCKSTOP_LAT all legal
        }
        12 => {
            if m.wck_freq_code() > 24 {
                return Some(format!("MR12 WCK frequency code {} is reserved (legal 0..=24)", m.wck_freq_code()));
            }
        }
        15 => {
            if m.field(15, 1, 1) != 0 && m.field(15, 0, 0) == 0 {
                return Some("MR15 CAPARBLK requires CAPAR (OP1 must be 0 when OP0 is 0)".into());
            }
        }
        20 => {
            let b = m.field(20, 11, 9);
            if !matches!(b, 0..=3 | 7) {
                return Some(format!("MR20 byte address {b:03b} is reserved"));
            }
        }
        23 => {
            if m.field(23, 5, 4) == 3 {
                return Some("MR23 DT_EYE_MASK 11B is reserved".into());
            }
            if m.field(23, 11, 9) == 7 {
                return Some("MR23 DT_ERR_PATTERN 111B is reserved".into());
            }
        }
        26 => {
            if m.field(26, 11, 8) > 10 {
                return Some(format!("MR26 I/O sub-address {:04b} is reserved", m.field(26, 11, 8)));
            }
        }
        24 | 25 => {
            if m.field(mr, 11, 10) == 3 {
                return Some(format!("MR{mr} LFSR sub-address 11B is reserved"));
            }
        }
        29 => {
            let v = m.field(29, 4, 0);
            if !matches!(v, 0 | 0b10000..=0b10111 | 0b11000 | 0b11001) {
                return Some(format!("MR29 DQ map code {v:05b} is reserved"));
            }
        }
        30 => {
            // ECC_PAR_SEL 1XXXXXB is reserved (MR30 OP7 is covered by the RFU table above only for MR30 OP[11:9])
            // (an OP7 = 1 write is reserved per Table 53)
            return (m.field(30, 7, 7) != 0).then(|| "MR30 ECC_PAR_SEL 1XXXXXB is reserved".to_string());
        }
        _ => {}
    }
    None
}

pub const RULE_RESERVED: Rule = Rule::mr_reserved;
