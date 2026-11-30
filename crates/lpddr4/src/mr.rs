// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers (JESD209-4E §3.4.1) with the two frequency set points (§4.29, Table 139).

use crate::spec::{LAT_X8, LAT_X16, NWR_X8, NWR_X16};

/// MR bits that exist twice (set point 0 / 1) per register (Tables 16-67 notes "two physical registers", Table 139 (p.207)).
pub fn fsp_mask(mr: usize) -> u8 {
    match mr {
        1 => 0xFF,
        2 => 0x7F, // OP7 (write leveling) is not an FSP register (Table 21 note 2)
        3 => 0xFB, // OP2 (PPR protection) is not
        11 => 0x77,
        12 => 0xFF,
        14 => 0x7F,
        22 => 0xFF,
        _ => 0,
    }
}

/// Is `mr` an assigned register address (Table 13)?
pub fn assigned(mr: usize) -> bool {
    matches!(mr, 0..=20 | 22..=26 | 30..=32 | 36 | 39 | 40)
}

/// Is register `mr` writable (Table 13)? A write to a read-only register has no impact (§4.24); the Tables 14-87 "Write-only" registers
/// are also read back by an MRR (the notes of MR3/MR11/MR12/MR14 describe MRR of them), so the model allows MRR of every assigned register.
pub fn writable(mr: usize) -> bool {
    assigned(mr) && !matches!(mr, 0 | 5..=8 | 18 | 19 | 24 | 25 | 26 | 36)
}

#[derive(Clone, Debug)]
pub struct ModeRegisters {
    /// FSP-dependent bits (`fsp_mask`), per set point.
    pub fsp: [[u8; 64]; 2],
    /// Everything else.
    pub shared: [u8; 64],
}

impl ModeRegisters {
    /// Power-up / RESET_n values (Table 7 (p.39) and the register defaults).
    pub fn reset() -> ModeRegisters {
        let mut m = ModeRegisters { fsp: [[0; 64]; 2], shared: [0; 64] };
        for f in 0..2 {
            m.fsp[f][3] = 0x31; // PU-CAL = VDDQ/3 (default), PDDS = RZQ/6 (default)
            m.fsp[f][12] = 0x4D; // range[1], 001101 = 27.2 %
            m.fsp[f][14] = 0x4D;
        }
        m.shared[4] = 0x03; // 1x refresh
        m.shared[15] = 0x55;
        m.shared[20] = 0x55;
        m.shared[32] = 0x5A;
        m.shared[40] = 0x3C;
        m
    }

    pub fn fsp_wr(&self) -> usize {
        ((self.shared[13] >> 6) & 1) as usize
    }
    pub fn fsp_op(&self) -> usize {
        ((self.shared[13] >> 7) & 1) as usize
    }

    /// Raw read of the stored register as an MRR would see it (set point FSP-WR).
    pub fn read_stored(&self, mr: usize) -> u8 {
        let m = fsp_mask(mr);
        (self.shared[mr] & !m) | (self.fsp[self.fsp_wr()][mr] & m)
    }

    /// Write `op` to register `mr` (set point FSP-WR for FSP registers).
    pub fn write(&mut self, mr: usize, op: u8) {
        let m = fsp_mask(mr);
        let w = self.fsp_wr();
        self.fsp[w][mr] = (self.fsp[w][mr] & !m) | (op & m);
        self.shared[mr] = (self.shared[mr] & m) | (op & !m);
    }

    /// The register value in operation (set point FSP-OP).
    pub fn op(&self, mr: usize) -> u8 {
        let m = fsp_mask(mr);
        (self.shared[mr] & !m) | (self.fsp[self.fsp_op()][mr] & m)
    }

    /// The register value of set point `f`.
    pub fn of(&self, mr: usize, f: usize) -> u8 {
        let m = fsp_mask(mr);
        (self.shared[mr] & !m) | (self.fsp[f][mr] & m)
    }

    // ---- decoded fields of the set point in operation
    pub fn bl_mode(&self) -> u8 {
        self.op(1) & 3
    }
    pub fn rd_pre_toggle(&self) -> bool {
        self.op(1) & 8 != 0
    }
    pub fn rpst_ext(&self) -> bool {
        self.op(1) & 0x80 != 0
    }
    pub fn wr_pst_ext(&self) -> bool {
        self.op(3) & 2 != 0
    }
    pub fn dbi_rd(&self) -> bool {
        self.op(3) & 0x40 != 0
    }
    pub fn dbi_wr(&self) -> bool {
        self.op(3) & 0x80 != 0
    }
    pub fn dm_disabled(&self) -> bool {
        self.shared[13] & 0x20 != 0
    }
    pub fn wl_set_b(&self) -> bool {
        self.op(2) & 0x40 != 0
    }
    pub fn wl_code(&self) -> usize {
        ((self.op(2) >> 3) & 7) as usize
    }
    pub fn rl_code(&self) -> usize {
        (self.op(2) & 7) as usize
    }
    pub fn nwr_code(&self) -> usize {
        ((self.op(1) >> 4) & 7) as usize
    }
    pub fn scl(&self) -> usize {
        (self.shared[26] & 3).min(1) as usize
    }
    pub fn write_leveling(&self) -> bool {
        self.shared[2] & 0x80 != 0
    }
    pub fn cbt(&self) -> bool {
        self.shared[13] & 1 != 0
    }
    pub fn rpt(&self) -> bool {
        self.shared[13] & 2 != 0
    }
    pub fn vrcg(&self) -> bool {
        self.shared[13] & 8 != 0
    }
    pub fn dq_odt(&self) -> u8 {
        self.op(11) & 7
    }
    pub fn ca_odt(&self) -> u8 {
        (self.op(11) >> 4) & 7
    }
}

/// RL / nRTP / WL / nWR resolved for a latency band index and the MR settings (Tables 100/101, 17, 21).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latencies {
    pub rl: u32,
    pub wl: u32,
    pub nwr: u32,
    pub nrtp: u32,
    /// Is the programmed code the one of the band of the running clock? (`MR(frequency)`)
    pub in_band: bool,
}

/// Latencies of the set point in operation at the latency band `band` of the running clock (None: below 10 MHz or above 2133 MHz).
pub fn latencies(m: &ModeRegisters, byte_mode: bool, band: Option<usize>) -> Latencies {
    let tab = if byte_mode { &LAT_X8 } else { &LAT_X16 };
    let nwr_tab = if byte_mode { &NWR_X8 } else { &NWR_X16 };
    let rc = m.rl_code();
    let wc = m.wl_code();
    let b = &tab[rc];
    let rl = if m.dbi_rd() { b.rl_dbi } else { b.rl };
    let wb = &tab[wc];
    let wl = if m.wl_set_b() { wb.wl_b } else { wb.wl_a };
    let nc = m.nwr_code();
    Latencies {
        rl,
        wl,
        nwr: nwr_tab[m.scl()][nc],
        nrtp: b.nrtp,
        in_band: band == Some(rc) && band == Some(wc) && band == Some(nc),
    }
}

/// VREF setting of MR12/MR14 `op` (6-bit code + range bit 6) in percent x10 (Table 41/46): range[0] 10.0 + 0.4 n, range[1] 22.0 + 0.4 n. None: reserved.
pub fn vref_permille(op: u8) -> Option<u32> {
    let code = (op & 0x3F) as u32;
    if code > 0b110010 {
        return None;
    }
    let base = if op & 0x40 != 0 { 220 } else { 100 };
    Some(base + 4 * code)
}

/// MR4 refresh-rate code for a temperature in degrees C (defined here: the vendor reporting is not specified, Table 25 notes 1, 3).
pub fn rate_code_for_temp(c: i32) -> u8 {
    match c {
        i32::MIN..=-26 => 0b000,
        -25..=-1 => 0b001,
        0..=44 => 0b010,
        45..=85 => 0b011,
        86..=95 => 0b100,
        96..=105 => 0b110,
        _ => 0b111,
    }
}

/// Refresh interval multiplier x4 (so 0.25x = 1): code -> 16 / 8 / 4 / 2 / 1 for 4x, 2x, 1x, 0.5x, 0.25x (None: N/A).
pub fn rate_mult_x4(code: u8) -> Option<u32> {
    match code {
        0b001 => Some(16),
        0b010 => Some(8),
        0b011 => Some(4),
        0b100 => Some(2),
        0b101 | 0b110 => Some(1),
        _ => None,
    }
}
