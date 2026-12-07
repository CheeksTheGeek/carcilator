// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Mode register and extended mode register (JESD209B §3.2, Figures 6-7; JESD209A-1 Figure 1) and the status register 0 (Figure 8).

use crate::config::{Config, Density, Width};

/// Status of a code of a register field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Required,
    /// An optional feature of the standard (see `Options::opt_*`).
    Optional,
    Reserved,
}

/// Burst length code A2:A0 (Figure 6): `Some((length, status))` for a defined code.
pub fn bl_code(code: u32) -> (Option<u32>, Status) {
    match code & 7 {
        1 => (Some(2), Status::Required),
        2 => (Some(4), Status::Required),
        3 => (Some(8), Status::Required),
        4 => (Some(16), Status::Optional),
        _ => (None, Status::Reserved),
    }
}

/// CAS latency code A6:A4 (Figure 6).
pub fn cl_code(code: u32) -> (Option<u32>, Status) {
    match code & 7 {
        2 => (Some(2), Status::Optional),
        3 => (Some(3), Status::Required),
        4 => (Some(4), Status::Optional),
        _ => (None, Status::Reserved),
    }
}

/// PASR code A2:A0 (Figure 7): the array fraction as (numerator, denominator) of the retained part.
pub fn pasr_code(code: u32) -> (Option<(u32, u32)>, Status) {
    match code & 7 {
        0 => (Some((1, 1)), Status::Required),
        1 => (Some((1, 2)), Status::Optional),
        2 => (Some((1, 4)), Status::Optional),
        5 => (Some((1, 8)), Status::Optional),
        6 => (Some((1, 16)), Status::Optional),
        _ => (None, Status::Reserved),
    }
}

/// TCSR code A4:A3 (Figure 7): the maximum case temperature, degC (see docs/ref/lpddr1/mode_registers.toml unresolved: 10 = 15 degC).
pub fn tcsr_code(code: u32) -> (i32, Status) {
    (
        match code & 3 {
            0 => 70,
            1 => 45,
            2 => 15,
            _ => 85,
        },
        Status::Optional,
    )
}

/// Drive strength code A7:A5 (Figure 7 / JESD209A-1 Figure 1) as the name of the driver.
pub fn ds_code(code: u32, io_1v2: bool) -> (Option<&'static str>, Status) {
    if io_1v2 {
        return match code & 7 {
            1 => (Some("half"), Status::Optional),
            4 => (Some("three-quarters"), Status::Required),
            _ => (None, Status::Reserved),
        };
    }
    match code & 7 {
        0 => (Some("full"), Status::Required),
        1 => (Some("half"), Status::Required),
        2 => (Some("quarter"), Status::Optional),
        3 => (Some("octant"), Status::Optional),
        4 => (Some("three-quarters"), Status::Optional),
        _ => (None, Status::Reserved),
    }
}

/// The two registers. `None` = never programmed (no defaults, §3.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeRegisters {
    pub mr: Option<u32>,
    pub emr: Option<u32>,
}

impl ModeRegisters {
    pub fn bl(&self) -> Option<u32> {
        self.mr.and_then(|m| bl_code(m).0)
    }
    pub fn interleave(&self) -> bool {
        self.mr.is_some_and(|m| m >> 3 & 1 == 1)
    }
    pub fn cl(&self) -> Option<u32> {
        self.mr.and_then(|m| cl_code(m >> 4).0)
    }
    pub fn pasr(&self) -> u32 {
        self.emr.map_or(0, |e| e & 7)
    }
    pub fn tcsr(&self) -> u32 {
        self.emr.map_or(0, |e| e >> 3 & 3)
    }
    pub fn ds(&self) -> u32 {
        self.emr.map_or(0, |e| e >> 5 & 7)
    }
}

/// Mask of the address bits that are RFU in the mode register: A7 and everything above it up to the density MSB (Figure 6 notes 1-2).
pub fn mr_rfu_mask(cfg: &Config) -> u32 {
    msb_mask(cfg) & !0x7f
}

/// Mask of the RFU bits of the extended mode register: A8 and above (Figure 7 notes 1-2).
pub fn emr_rfu_mask(cfg: &Config) -> u32 {
    msb_mask(cfg) & !0xff
}

fn msb_mask(cfg: &Config) -> u32 {
    let g = cfg.geometry();
    let top = g.row_bits.max(g.col_bits + if g.col_a11 { 1 } else { 0 }).max(11);
    (1u32 << top.min(14)) - 1
}

/// SRR register 0 (Figure 8) as a (value, unknown mask) pair on DQ15..DQ0 (the rising-edge beat). Bits and beats the standard does not define are unknown.
pub fn srr_word(cfg: &Config, rate_code: u32) -> (u32, u32) {
    let density = match cfg.density {
        Density::Mb64 => 7,
        Density::Mb128 => 0,
        Density::Mb256 => 1,
        Density::Mb512 => 2,
        Density::Gb1 => 3,
        Density::Gb2 => 4,
    };
    let dw = (cfg.width == Width::X32) as u32;
    let v = (cfg.options.srr_manufacturer as u32 & 0xf)
        | (cfg.options.srr_revision as u32 & 0xf) << 4
        | (rate_code & 7) << 8
        | dw << 11
        | /* device type LPDDR = 0 */ density << 13;
    (v, 0)
}

/// The SRR refresh-rate code for a case temperature (defined here: the bands of the TCSR table, docs/ref/lpddr1/mode_registers.toml).
pub fn srr_rate_code(temp_c: i32) -> u32 {
    if temp_c > 85 {
        0b110
    } else if temp_c > 70 {
        0b100
    } else if temp_c > 45 {
        0b011
    } else if temp_c > 15 {
        0b010
    } else {
        0b000
    }
}

/// The refresh interval multiplier x100 of an SRR rate code (Figure 8).
pub fn srr_multiplier_x100(code: u32) -> u32 {
    match code & 7 {
        7 | 6 => 25,
        5 => 50,
        4 => 100,
        3 => 200,
        _ => 400,
    }
}
