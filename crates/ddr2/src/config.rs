// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: width, density, speed bin and the clock period (JESD79-2F §2.4 addressing, §6 Table 41 speed bins).

use crate::spec::GRADES;
use std::fmt;

/// Component width (JESD79-2F §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    X4,
    X8,
    X16,
}

impl Width {
    pub fn dq_bits(self) -> u32 {
        match self {
            Width::X4 => 4,
            Width::X8 => 8,
            Width::X16 => 16,
        }
    }
    /// Strobe pairs (x16: LDQS / UDQS).
    pub fn lanes(self) -> usize {
        if self == Width::X16 { 2 } else { 1 }
    }
}

/// Device density (JESD79-2F §2.4 Tables 3-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Mb256,
    Mb512,
    Gb1,
    Gb2,
    Gb4,
}

impl Density {
    pub fn mb(self) -> u32 {
        match self {
            Density::Mb256 => 256,
            Density::Mb512 => 512,
            Density::Gb1 => 1024,
            Density::Gb2 => 2048,
            Density::Gb4 => 4096,
        }
    }
    pub fn from_mb(mb: u32) -> Option<Density> {
        [Density::Mb256, Density::Mb512, Density::Gb1, Density::Gb2, Density::Gb4].into_iter().find(|d| d.mb() == mb)
    }
}

/// How violations are reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckMode {
    /// Record in `Device::violations`.
    #[default]
    Report,
    /// Also keep the first one in `Device::fatal` (the shell stops on it).
    Strict,
    /// Panic at the first violation (Rust tests).
    Panic,
}

/// Value of a never-written cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Uninit {
    #[default]
    X,
    Zero,
    Pattern(u16),
}

/// Model options.
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// 85 C < TCASE <= 95 C: tREFI = 3.9 us (Table 40).
    pub hot: bool,
    /// Stable power and clock before CKE high (§3.3.1 step c: 200 us); shortened by simulations.
    pub init_clock_ps: u64,
    /// NOP / deselect after CKE high before the first PRECHARGE ALL (§3.3.1 step d: 400 ns).
    pub init_pall_ps: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options { check: CheckMode::Report, uninit: Uninit::X, hot: false, init_clock_ps: 200_000_000, init_pall_ps: 400_000 }
    }
}

/// Address geometry (JESD79-2F §2.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub banks: u32,
    pub row_bits: u32,
    /// Column address bits (A0-A9 plus A11 for the x4 parts).
    pub col_bits: u32,
    /// 1 or 2 (KB).
    pub page_kb: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownBin(String),
    /// tCK is not inside the operating band of the bin.
    ClockOutsideBin { bin: String, tck_ps: u32 },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownBin(b) => write!(f, "unknown speed bin {b} (JESD79-2F Table 41)"),
            ConfigError::ClockOutsideBin { bin, tck_ps } => write!(f, "tCK {tck_ps} ps is not an operating point of {bin}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// One configured component.
#[derive(Clone, Debug)]
pub struct Config {
    pub width: Width,
    pub density: Density,
    /// Speed bin as printed, e.g. "DDR2-800E".
    pub bin: &'static str,
    /// Grade index into [`GRADES`].
    pub grade: usize,
    /// tCK (tCK(avg) for DDR2-667/800) in ps.
    pub tck_ps: u32,
    pub options: Options,
}

impl Config {
    /// `bin` as printed in Table 41 ("DDR2-800E"), `tck_ps` = the clock period in ps.
    pub fn new(width: Width, density: Density, bin: &str, tck_ps: u32) -> Result<Config, ConfigError> {
        let b = crate::timing::find_bin(bin).ok_or_else(|| ConfigError::UnknownBin(bin.into()))?;
        let cfg = Config { width, density, bin: b.name, grade: b.grade, tck_ps, options: Options::default() };
        if !crate::timing::clock_in_bin(&cfg) {
            return Err(ConfigError::ClockOutsideBin { bin: bin.into(), tck_ps });
        }
        Ok(cfg)
    }

    pub fn with_options(mut self, o: Options) -> Config {
        self.options = o;
        self
    }

    /// The grade name ("DDR2-800").
    pub fn grade_name(&self) -> &'static str {
        GRADES[self.grade]
    }

    pub fn geometry(&self) -> Geometry {
        let x4 = self.width == Width::X4;
        let x16 = self.width == Width::X16;
        let (banks, r, c) = match self.density {
            Density::Mb256 => (4, 13, if x4 { 11 } else if x16 { 9 } else { 10 }),
            Density::Mb512 => (4, if x16 { 13 } else { 14 }, if x4 { 11 } else { 10 }),
            Density::Gb1 => (8, if x16 { 13 } else { 14 }, if x4 { 11 } else { 10 }),
            Density::Gb2 => (8, if x16 { 14 } else { 15 }, if x4 { 11 } else { 10 }),
            Density::Gb4 => (8, if x16 { 15 } else { 16 }, if x4 { 11 } else { 10 }),
        };
        let page_kb = if x16 && self.density != Density::Mb256 { 2 } else { 1 };
        Geometry { banks, row_bits: r, col_bits: c, page_kb }
    }
}
