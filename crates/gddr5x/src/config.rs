// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: width / mirror strap, density, speed bin and the model options.

use crate::generated::{DENSITIES, GRADES};

/// I/O width (clause 9.5): x32, or x16 (clamshell, two of the four bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    X32,
    X16,
}

/// Density (clause 2, Table 3): 4, 6, 8, 12 and 16 Gb, 16 banks each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Gb4,
    Gb6,
    Gb8,
    Gb12,
    Gb16,
}

impl Density {
    pub const ALL: [Density; 5] = [Density::Gb4, Density::Gb6, Density::Gb8, Density::Gb12, Density::Gb16];
    pub fn idx(self) -> usize {
        self as usize
    }
    pub fn name(self) -> &'static str {
        DENSITIES[self.idx()]
    }
    pub fn banks(self) -> usize {
        16
    }
    /// Row address bits (Table 3): x32 / x16.
    pub fn row_bits(self, w: Width) -> u32 {
        let x32 = match self {
            Density::Gb4 => 13,
            Density::Gb6 | Density::Gb8 => 14,
            Density::Gb12 | Density::Gb16 => 15,
        };
        if w == Width::X32 { x32 } else { x32 + 1 }
    }
    /// The densities whose row range is three quarters of the address space (Table 3 note 2): the top two row bits = 11 do not exist.
    pub fn has_hole(self) -> bool {
        matches!(self, Density::Gb6 | Density::Gb12)
    }
    /// Column address bits of CAL and CAU together (Table 3): CAL A0..A6, CAU A7, A9, A12..A15.
    pub fn col_bits(self, _w: Width) -> u32 {
        13
    }
}

/// What the model does when it detects a violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Collect the violation (the default).
    Report,
    /// Panic at the first violation.
    Strict,
}

/// The content of never-written cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u8),
}

/// Model options (everything the standard leaves to the vendor).
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Shorten the power-up waits (tINIT1 / tINIT2) to this many ps (simulation speed); None = the standard's 200 us.
    pub fast_init_ps: Option<u64>,
    /// Manufacturer code (Table 2) and revision reported by the Vendor ID. DEFINED HERE: 0xA (a reserved code), revision 1.
    pub vendor_code: u8,
    pub revision: u8,
    /// READ FIFO depth 4, 5 or 6 (clause 3.3 Table 4). DEFINED HERE: 5.
    pub fifo_depth: u8,
    /// Junction temperature in C reported by the temperature sensor (clause 7.24 Table 38).
    pub temp_c: i32,
    /// Replicate the Vendor ID on the two other bytes in x32 mode (clause 3.3 allows it).
    pub vendor_replicate: bool,
    /// Report READ / WRITE commands issued before WCK2CK training as `wck2ck_untrained`.
    pub require_training: bool,
    /// Write latency / CAS latency range supported (clause 6.1: vendor defined, contiguous). DEFINED HERE: WL 1..=7, CL 5..=36.
    pub wl_range: (u32, u32),
    pub cl_range: (u32, u32),
    /// CRC read latency of MR4 A8:A7 = 00 (clause 6.5: 0 or 4 tCK, vendor specific). DEFINED HERE: 0.
    pub crcrl_00: u32,
    /// Initial phase of the WCK divide-by-2 circuits at the first WCK_t rising edge (DEFINED HERE, clause 5.3 leaves it random):
    /// bit 0 = WCK01, bit 1 = WCK23.
    pub div_init: u8,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            fast_init_ps: None,
            vendor_code: 0xA,
            revision: 1,
            fifo_depth: 6,
            temp_c: 45,
            vendor_replicate: true,
            require_training: true,
            wl_range: (1, 7),
            cl_range: (5, 36),
            crcrl_00: 0,
            div_init: 0,
        }
    }
}

/// A complete device configuration.
#[derive(Clone, Debug)]
pub struct Config {
    pub width: Width,
    /// The MF strap value the device is built with (clause 9.5): it selects the active bytes of x16 mode.
    pub mf: bool,
    pub density: Density,
    /// Index into [`GRADES`].
    pub grade: usize,
    pub tck_ps: i64,
    pub opts: Options,
}

impl Config {
    pub fn new(width: Width, mf: bool, density: Density, grade: usize) -> Config {
        Config { width, mf, density, grade, tck_ps: GRADES[grade].1, opts: Options::default() }
    }
    pub fn grade_name(&self) -> &'static str {
        GRADES[self.grade].0
    }
    /// Bytes (0..3) that are active: all in x32, 0 and 2 (MF = 0) or 1 and 3 (MF = 1) in x16 (clause 5.2 Table 11 text).
    pub fn byte_mask(&self) -> u8 {
        match (self.width, self.mf) {
            (Width::X32, _) => 0xF,
            (Width::X16, false) => 0b0101,
            (Width::X16, true) => 0b1010,
        }
    }
    /// Unit interval of the EDC pin and of the DQ / DBI_n pins in DDR mode in ps (4 / tCK, clause 3.3); the QDR unit interval of DQ / DBI_n is
    /// [`Config::ui_q_ps`].
    pub fn ui_ps(&self) -> i64 {
        self.tck_ps / 4
    }
    /// Unit interval of DQ / DBI_n in QDR mode: tCK / 8 (clause 3.3 Table 1: four data words per WCK cycle, WCK = 2 x CK).
    pub fn ui_q_ps(&self) -> i64 {
        self.tck_ps / 8
    }
}
