// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Channel configuration: revision (HBM2 = JESD235D, HBM1 = JESD235), mode, organisation (JESD235D §3.2 Table 4), speed bin (§10 Table 67),
//! application clock, run-time options.

use crate::generated::BINS;
use crate::spec::BinRow;
use std::fmt;

/// Specification revision the channel follows (H5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Variant {
    /// JESD235D (HBM2, and the HBM2E speed bins above 2.4 Gbps/pin).
    Hbm2,
    /// JESD235 (HBM1): legacy mode only.
    Hbm1,
}

/// Channel mode (§3.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// 128-bit channel, BL2 / BL4 (two BL2).
    Legacy,
    /// Two 64-bit pseudo channels, BL4.
    PseudoChannel,
}

/// One row of Table 4: density per channel and stack configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Org {
    pub name: &'static str,
    /// Density per channel in Gb.
    pub ch_gb: u32,
    /// Die density in Gb (selects tRFCSB, Table 68 note 34).
    pub die_gb: u32,
    pub row_bits: u32,
    /// Stack id bits acting as bank address bits (SID / SID[1:0]).
    pub sid_bits: u32,
    /// BA[2:0] (3) or BA[3:0] (4).
    pub ba_bits: u32,
    /// DEVICE_ID density code (Table 99 bits [79:76]).
    pub code: u8,
    pub legacy: bool,
    pub pc: bool,
    /// 8-high or 12-high stacks: tCCDR applies, HBM stack height bit.
    pub stack_height: u32,
}

impl Org {
    /// Banks per pseudo channel (per channel in legacy mode).
    pub fn banks(&self) -> u32 {
        match (self.sid_bits, self.ba_bits) {
            (0, 3) => 8,
            (0, _) => 16,
            (1, _) => 32,
            _ => 48,
        }
    }
    /// Bank groups: four for 8 and 16 banks, eight for 32, twelve for 48 (Table 5).
    pub fn bank_groups(&self) -> u32 {
        match self.banks() {
            8 | 16 => 4,
            32 => 8,
            _ => 12,
        }
    }
    /// Banks per bank group.
    pub fn banks_per_group(&self) -> u32 {
        self.banks() / self.bank_groups()
    }
    /// R6 / C8 exist (RA14 or SID1 in the addressing, Table 30 note 11).
    pub fn has_r6(&self) -> bool {
        self.row_bits > 14 || self.sid_bits > 1
    }
}

macro_rules! org {
    ($name:expr, $ch_gb:expr, $die_gb:expr, $row_bits:expr, $sid_bits:expr, $ba_bits:expr, $code:expr, $legacy:expr, $pc:expr, $stack_height:expr) => {
        Org {
            name: $name,
            ch_gb: $ch_gb,
            die_gb: $die_gb,
            row_bits: $row_bits,
            sid_bits: $sid_bits,
            ba_bits: $ba_bits,
            code: $code,
            legacy: $legacy,
            pc: $pc,
            stack_height: $stack_height,
        }
    };
}

/// JESD235D Table 4 (legacy and pseudo channel parts) and the stacked configurations.
pub static ORGS: &[Org] = &[
    org!("1Gb", 1, 1, 13, 0, 3, 0b0001, true, false, 4),
    org!("2Gb", 2, 2, 14, 0, 3, 0b0010, true, true, 4),
    org!("4Gb", 4, 4, 14, 0, 4, 0b0011, true, true, 4),
    org!("6Gb", 6, 6, 15, 0, 4, 0b0101, false, true, 4),
    org!("8Gb", 8, 8, 15, 0, 4, 0b0110, false, true, 4),
    org!("8H-8Gb", 8, 8, 14, 1, 4, 0b0100, false, true, 8),
    org!("12H-8Gb", 12, 8, 14, 2, 4, 0b1001, false, true, 12),
    org!("8H-12Gb", 12, 12, 15, 1, 4, 0b1000, false, true, 8),
    org!("12H-12Gb", 18, 12, 15, 2, 4, 0b1011, false, true, 12),
    org!("8H-16Gb", 16, 16, 15, 1, 4, 0b1010, false, true, 8),
    org!("12H-16Gb", 24, 16, 15, 2, 4, 0b1100, false, true, 12),
];

/// Checking behaviour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Report every violation (default).
    Report,
    /// The first violation is fatal (`Channel::fatal`).
    Strict,
}

/// Value of never-written cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u8),
}

/// Run-time options.
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Shortened power-up waits for simulation: (RESET_n low time, CKE low time after RESET_n high) in ps replacing tINIT1 / tPW_RESET and
    /// tINIT3 (0 = the JESD235D values of Table 7).
    pub fast_init: (u64, u64),
    /// Channel index 0..7 = a..h (WIR[11:8] decode, CHANNEL_AVAILABLE).
    pub channel: u8,
    /// CHANNEL_AVAILABLE bits of DEVICE_ID (Table 99).
    pub channels_available: u8,
    /// The device implements ECC cells (DEVICE_ID bit 80).
    pub ecc_supported: bool,
    /// Overrides of the defined-here timing values: (parameter name, key, value). The value is in ps for rows printed in time and in nCK for
    /// rows printed in clocks; see `Timings::resolve`.
    pub overrides: Vec<(String, i64)>,
    /// Initial temperature in degrees C (TEMP pins, TEMPERATURE instruction).
    pub temp_c: i32,
    /// DEVICE_ID fields: manufacturer code, serial.
    pub manufacturer: u8,
    pub serial: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            fast_init: (0, 0),
            channel: 0,
            channels_available: 0xff,
            ecc_supported: true,
            overrides: Vec::new(),
            temp_c: 25,
            manufacturer: 0b1111,
            serial: 0x1234_5678,
        }
    }
}

impl Options {
    /// Shortened power-up waits (ps).
    pub fn fast_init(reset_ps: u64, cke_ps: u64) -> Options {
        Options { fast_init: (reset_ps, cke_ps), ..Options::default() }
    }
}

/// A configuration error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

/// A channel configuration.
#[derive(Clone, Debug)]
pub struct Config {
    pub variant: Variant,
    pub mode: Mode,
    pub org: Org,
    /// Index into [`BINS`].
    pub bin: usize,
    /// Application clock period in ps (>= the bin's tCK(min), <= 20 ns).
    pub tck_ps: i64,
    pub opts: Options,
}

impl Config {
    /// `grade`: `1.0G` .. `3.6G`; `org`: a name of [`ORGS`]; `tck_ps` 0 = the bin's tCK(min).
    pub fn new(variant: Variant, mode: Mode, org: &str, grade: &str, tck_ps: i64, opts: Options) -> Result<Config, ConfigError> {
        let bin = BINS.iter().position(|b| b.id == grade).ok_or_else(|| ConfigError(format!("unknown speed bin `{grade}` (want 1.0G .. 3.6G)")))?;
        let o = *ORGS.iter().find(|o| o.name == org).ok_or_else(|| ConfigError(format!("unknown organisation `{org}`")))?;
        match (variant, mode) {
            (Variant::Hbm1, Mode::PseudoChannel) => return Err(ConfigError("HBM1 (JESD235) has legacy mode only".into())),
            (_, Mode::Legacy) if !o.legacy => return Err(ConfigError(format!("organisation {org} is pseudo channel mode only (Table 4)"))),
            (_, Mode::PseudoChannel) if !o.pc => return Err(ConfigError(format!("organisation {org} is legacy mode only (Table 4)"))),
            _ => {}
        }
        if variant == Variant::Hbm1 && (o.ch_gb > 4 || o.sid_bits > 0) {
            return Err(ConfigError("HBM1 (JESD235) organisations: 1, 2, 4 Gb per channel".into()));
        }
        let b = &BINS[bin];
        if variant == Variant::Hbm1 && b.gbps_x10 > 20 {
            return Err(ConfigError("HBM1 speed bins are limited to 2.0 Gbps/pin (defined here: JESD235 prints no speed bin table)".into()));
        }
        let tck = if tck_ps == 0 { b.tck_min_ps } else { tck_ps };
        if tck < b.tck_min_ps || tck > b.tck_max_ps {
            return Err(ConfigError(format!("tCK {tck} ps outside [{}, {}] of bin {grade}", b.tck_min_ps, b.tck_max_ps)));
        }
        if opts.channel > 7 {
            return Err(ConfigError("channel index 0..7".into()));
        }
        Ok(Config { variant, mode, org: o, bin, tck_ps: tck, opts })
    }

    pub fn bin_row(&self) -> &'static BinRow {
        &BINS[self.bin]
    }

    /// Pseudo channels (2 in PC mode, else 1).
    pub fn pcs(&self) -> usize {
        if self.mode == Mode::PseudoChannel { 2 } else { 1 }
    }

    /// The bin's tCK(min) in ps.
    pub fn tck_min_ps(&self) -> i64 {
        BINS[self.bin].tck_min_ps
    }

    /// `fCK` above which bank groups must be enabled (Table 67 note 4): 500 MHz.
    pub fn fckbg_max_tck_ps() -> i64 {
        2000
    }

    /// DWORDs of a pseudo channel (legacy: all four).
    pub fn dwords_of(&self, pc: usize) -> std::ops::Range<usize> {
        match self.mode {
            Mode::Legacy => 0..4,
            Mode::PseudoChannel => 2 * pc..2 * pc + 2,
        }
    }

    /// Column address bits (legacy CA[5:0], PC CA[5:1]).
    pub fn col_bits(&self) -> u32 {
        if self.mode == Mode::Legacy { 6 } else { 5 }
    }
}
