// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: width, density, speed bin and the clock period (JESD79F address assignment table 1b, Tables 11 and 12 speed grades).

use crate::spec::GRADES;
use std::fmt;

/// Component width.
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
    /// Strobe lanes (x16: LDQS / UDQS).
    pub fn lanes(self) -> usize {
        if self == Width::X16 { 2 } else { 1 }
    }
}

/// Device density (JESD79F Table 1b).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Mb128,
    Mb256,
    Mb512,
    Gb1,
}

impl Density {
    pub fn mb(self) -> u32 {
        match self {
            Density::Mb128 => 128,
            Density::Mb256 => 256,
            Density::Mb512 => 512,
            Density::Gb1 => 1024,
        }
    }
    pub fn from_mb(mb: u32) -> Option<Density> {
        [Density::Mb128, Density::Mb256, Density::Mb512, Density::Gb1].into_iter().find(|d| d.mb() == mb)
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
    /// Stable power and clock before the NOP and CKE high (Functional Description, Initialization: 200 us); shortened by simulations.
    pub init_clock_ps: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options { check: CheckMode::Report, uninit: Uninit::X, init_clock_ps: 200_000_000 }
    }
}

/// Address geometry (JESD79F Table 1b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub banks: u32,
    pub row_bits: u32,
    /// Column address bits (A0-A9 plus A11 / A12 where listed).
    pub col_bits: u32,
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
            ConfigError::UnknownBin(b) => write!(f, "unknown speed bin {b} (JESD79F Tables 11, 12)"),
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
    /// Speed bin as printed, e.g. "DDR400B".
    pub bin: &'static str,
    /// Grade index into [`GRADES`].
    pub grade: usize,
    /// tCK in ps.
    pub tck_ps: u32,
    pub options: Options,
}

impl Config {
    /// `bin` as in Tables 11 / 12 ("DDR400B"), `tck_ps` = the clock period in ps.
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

    /// The grade name ("DDR400").
    pub fn grade_name(&self) -> &'static str {
        GRADES[self.grade]
    }

    pub fn geometry(&self) -> Geometry {
        let (r, c) = match (self.density, self.width) {
            (Density::Mb128, Width::X4) => (12, 11),
            (Density::Mb128, Width::X8) => (12, 10),
            (Density::Mb128, Width::X16) => (12, 9),
            (Density::Mb256, Width::X4) => (13, 11),
            (Density::Mb256, Width::X8) => (13, 10),
            (Density::Mb256, Width::X16) => (13, 9),
            (Density::Mb512, Width::X4) => (13, 12),
            (Density::Mb512, Width::X8) => (13, 11),
            (Density::Mb512, Width::X16) => (13, 10),
            (Density::Gb1, Width::X4) => (14, 12),
            (Density::Gb1, Width::X8) => (14, 11),
            (Density::Gb1, Width::X16) => (14, 10),
        };
        Geometry { banks: 4, row_bits: r, col_bits: c }
    }
}
