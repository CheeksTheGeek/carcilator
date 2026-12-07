// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode registers of one sub-channel (JESD209-6 §6, Tables 43-253): 128 registers, the FSP-banked ones with three physical copies.

/// MR numbers that have three physical registers (set points 0, 1, 2) per Table 43.
pub const FSP_BANKED: [u8; 12] = [1, 3, 10, 11, 12, 14, 15, 17, 18, 19, 20, 22];

pub fn is_fsp_banked(mr: u8) -> bool {
    FSP_BANKED.contains(&mr)
}

/// Access type per Table 43 (R, W, R/W; N/A = no register / do-not-use).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    R,
    W,
    RW,
    Na,
}

pub fn access(mr: u8) -> Access {
    use Access::*;
    match mr {
        0 | 2 | 4..=8 | 21 | 35 | 36 | 38 | 39 | 43 | 44 | 47..=54 | 87..=89 => R,
        1 | 3 | 12..=15 | 17..=20 | 37 | 40 | 41 | 85 | 86 => RW,
        97 => R,
        9..=11 | 16 | 22..=28 | 30..=34 | 42 | 45 | 46 | 56 | 60 | 69..=75 | 78..=84 | 92..=95 | 99 | 125 | 126 => W,
        _ => Na,
    }
}

/// Registers that may be written (everything but read-only and N/A).
pub fn writable(mr: u8) -> bool {
    matches!(access(mr), Access::W | Access::RW)
}

/// Registers that may be read by MRR.
pub fn readable(mr: u8) -> bool {
    matches!(access(mr), Access::R | Access::RW)
}

#[derive(Clone, Debug)]
pub struct ModeRegisters {
    /// `v[mr][set point]`; non-banked registers use set point 0.
    v: [[u8; 3]; 128],
}

impl ModeRegisters {
    /// Power-up / reset values: the '(default)' entries of the MR definition tables (Table 16 is TBD, see docs/ref/lpddr6/README.md).
    pub fn reset(density_gb: u16, static_eff: bool, sub_ch: u8) -> ModeRegisters {
        let mut v = [[0u8; 3]; 128];
        let dens = match density_gb {
            4 => 0,
            6 => 1,
            8 => 2,
            12 => 3,
            16 => 4,
            24 => 5,
            32 => 6,
            48 => 7,
            _ => 8,
        };
        v[0][0] = (dens << 4) | (sub_ch & 1) << 3 | (static_eff as u8) << 2;
        // MR2: bit0 CA parity support (0 = supported), bit1 system meta support (1 = supported), bit2 sPPR support (0 = supported)
        v[2][0] = 0b010;
        for s in 0..3 {
            v[3][s] = 0b110 << 5; // PDDS RZQ/6
            for m in [12, 14, 15] {
                v[m][s] = 0b101_0000; // VREF 50 % of VDDQ
            }
        }
        v[94][0] = 0xFF;
        v[85][0] = 0b0100_0000; // alert verification supported (OP[6])
        v[86][0] = 0b0001_0000; // PRAC testing supported (OP[4])
        v[4][0] = 0b1000_1001; // TUF, 1x refresh
        ModeRegisters { v }
    }
    /// Raw value of set point `sp` of `mr`.
    pub fn raw(&self, mr: u8, sp: usize) -> u8 {
        self.v[mr as usize & 127][if is_fsp_banked(mr) { sp.min(2) } else { 0 }]
    }
    pub fn set_raw(&mut self, mr: u8, sp: usize, val: u8) {
        self.v[mr as usize & 127][if is_fsp_banked(mr) { sp.min(2) } else { 0 }] = val;
    }
    pub fn fsp_op(&self) -> usize {
        ((self.v[13][0] >> 6) & 3) as usize
    }
    pub fn fsp_wr(&self) -> usize {
        ((self.v[13][0] >> 4) & 3) as usize
    }
    /// Value in the operating (FSP-OP) set point.
    pub fn op(&self, mr: u8) -> u8 {
        self.raw(mr, self.fsp_op())
    }
    pub fn mr1_band(&self) -> usize {
        (self.op(1) & 0x1f) as usize
    }
    pub fn wls_b(&self) -> bool {
        self.op(1) & 0x20 != 0
    }
    pub fn eff_dynamic(&self) -> bool {
        self.op(1) & 0x40 != 0
    }
    pub fn read_dbi(&self) -> bool {
        self.op(3) & 1 != 0
    }
    pub fn write_dbi(&self) -> bool {
        self.op(3) & 2 != 0
    }
    pub fn dvfsl(&self) -> bool {
        self.op(11) & 0x10 != 0
    }
    pub fn wck_hf(&self) -> bool {
        self.op(11) & 0x40 != 0
    }
    pub fn vrcg(&self) -> bool {
        self.v[13][0] & 8 != 0
    }
    pub fn dq_odt(&self) -> u8 {
        self.op(19) & 7
    }
    pub fn rdqs_mode(&self) -> u8 {
        self.op(22) & 3
    }
    pub fn wck_always_on(&self) -> bool {
        self.op(22) & 0x20 != 0
    }
    /// tWCKPST in half WCK periods x 1 (2.5, 4.5, 6.5 tWCK): returns the value x 2.
    pub fn wckpst_x2(&self) -> u32 {
        match (self.op(22) >> 6) & 3 {
            0 => 5,
            1 => 9,
            _ => 13,
        }
    }
    pub fn write_link_ecc(&self) -> bool {
        self.v[23][0] & 1 != 0
    }
    pub fn write_link_edc(&self) -> bool {
        self.v[23][0] & 2 != 0
    }
    pub fn read_link(&self) -> bool {
        self.v[23][0] & 4 != 0
    }
    pub fn ca_parity_on(&self) -> bool {
        self.v[26][0] & 4 != 0
    }
    pub fn system_meta(&self) -> bool {
        self.v[92][0] & 0x80 != 0
    }
    pub fn rdqs_pre_static_wck(&self) -> u32 {
        // MR10 OP[4:2] with RDQS RT = 0: 000: 4 static, 001: 2, 010: 4, 011: 2 (all in tWCK)
        match (self.op(10) >> 2) & 7 {
            0 | 2 => 4,
            _ => 2,
        }
    }
}
