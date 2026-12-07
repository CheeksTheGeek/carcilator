// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Interface configuration and the per-cycle signal bundles (`docs/ref/wishbone/signals.md`).

/// CTI encodings (B4 Table 4-2).
pub const CTI_CLASSIC: u8 = 0;
pub const CTI_CONST: u8 = 1;
pub const CTI_INC: u8 = 2;
pub const CTI_EOB: u8 = 7;

/// Interface configuration.
#[derive(Clone, Debug)]
pub struct WbCfg {
    /// Data bus width in bytes: 1, 2, 4 or 8.
    pub data_bytes: usize,
    /// Width of `ADR` (word address bits).
    pub adr_bits: u32,
    /// Pipelined mode (`STALL`), else standard mode.
    pub pipelined: bool,
    /// `ERR` present.
    pub err: bool,
    /// `RTY` present.
    pub rty: bool,
    /// `CTI` / `BTE` present (registered feedback).
    pub cti: bool,
    pub tga_bits: u32,
    pub tgd_bits: u32,
    pub tgc_bits: u32,
    /// Watchdog in cycles (0 = off), rule SYS-1.
    pub timeout: u32,
}

impl WbCfg {
    pub fn new(data_bytes: usize) -> Self {
        WbCfg { data_bytes, adr_bits: 16, pipelined: false, err: true, rty: true, cti: true, tga_bits: 0, tgd_bits: 0, tgc_bits: 0, timeout: 0 }
    }
    pub fn sel_mask(&self) -> u8 {
        ((1u16 << self.data_bytes) - 1) as u8
    }
    pub fn data_mask(&self) -> u64 {
        if self.data_bytes >= 8 { u64::MAX } else { (1u64 << (8 * self.data_bytes)) - 1 }
    }
    pub fn adr_mask(&self) -> u64 {
        if self.adr_bits >= 64 { u64::MAX } else { (1u64 << self.adr_bits) - 1 }
    }
}

/// The signals the Master drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WbM {
    pub cyc: bool,
    pub stb: bool,
    pub we: bool,
    pub adr: u64,
    pub sel: u8,
    pub dat: u64,
    pub cti: u8,
    pub bte: u8,
    pub tga: u64,
    pub tgd: u64,
    pub tgc: u64,
    /// `LOCK_O`: the bus cycle is uninterruptible (B4 2.2)
    pub lock: bool,
}

/// The signals the Slave drives.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WbS {
    pub ack: bool,
    pub err: bool,
    pub rty: bool,
    pub stall: bool,
    pub dat: u64,
    pub tgd: u64,
}

impl WbS {
    pub fn term(&self) -> bool {
        self.ack || self.err || self.rty
    }
}

/// X/Z flags of the signals (four-state simulators).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WbXf {
    pub cyc: bool,
    pub stb: bool,
    /// ADR, WE, SEL, CTI, BTE, tags
    pub ctl: bool,
    /// `DAT_O` of the Master
    pub wdat: bool,
    pub term: bool,
    pub stall: bool,
    /// `DAT_I` of the Master
    pub rdat: bool,
}

/// Next address of a burst beat (B4 Table 4-3): `bte` 0 linear, 1/2/3 wrap at 4/8/16 words.
pub fn next_adr(adr: u64, bte: u8) -> u64 {
    match bte & 3 {
        0 => adr.wrapping_add(1),
        b => {
            let w = 2u64 << b; // 4, 8, 16
            (adr & !(w - 1)) | (adr.wrapping_add(1) & (w - 1))
        }
    }
}
