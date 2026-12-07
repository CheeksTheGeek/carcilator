// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: width, density, speed bin and the clock period (JESD79-3F §2.11 addressing, §12.3 speed bins).

use crate::spec::{GRADES, Level, PageSize};
use std::fmt;

/// Component width (JESD79-3F §2.1-§2.3).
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
    /// Strobe pairs (x16: DQSL/DQSU).
    pub fn lanes(self) -> usize {
        if self == Width::X16 { 2 } else { 1 }
    }
    /// DM pins (x4 and x8: one, x16: DML and DMU).
    pub fn dm_bits(self) -> u32 {
        if self == Width::X16 { 2 } else { 1 }
    }
}

/// Device density (JESD79-3F §2.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Mb512,
    Gb1,
    Gb2,
    Gb4,
    Gb8,
}

impl Density {
    pub fn mb(self) -> u32 {
        match self {
            Density::Mb512 => 512,
            Density::Gb1 => 1024,
            Density::Gb2 => 2048,
            Density::Gb4 => 4096,
            Density::Gb8 => 8192,
        }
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
    /// 85 C < TCASE <= 95 C: tREFI = 3.9 us (Table 61).
    pub hot: bool,
    /// Accept the cells printed "(Optional)" in the speed-bin tables and the lower parenthesised tAA/tRCD/tRP/tRC (notes 5, 11, 14).
    pub optional_bin_values: bool,
    /// Reference level of the setup base value of tIS / tDS (None = the primary level of the grade, `defined here`).
    pub is_level: Option<Level>,
    pub ds_level: Option<Level>,
    /// The specification version (JESD79-3F by default; JESD79-3-1A.01 DDR3L and JESD79-3-2 DDR3U select their setup / hold base values, `crate::addenda`).
    pub standard: crate::addenda::Standard,
    /// RESET# low at power-up (§3.3.1 step 1: 200 us), at a reset with stable power (§3.3.2: 100 ns), RESET# high to CKE high (500 us),
    /// CKE low before RESET# high (10 ns).
    pub reset_power_up_ps: u64,
    pub reset_pulse_ps: u64,
    pub reset_to_cke_ps: u64,
    pub cke_low_before_reset_ps: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            hot: false,
            optional_bin_values: false,
            is_level: None,
            ds_level: None,
            standard: crate::addenda::Standard::Jesd79_3F,
            reset_power_up_ps: 200_000_000,
            reset_pulse_ps: 100_000,
            reset_to_cke_ps: 500_000_000,
            cke_low_before_reset_ps: 10_000,
        }
    }
}

/// Address geometry (JESD79-3F §2.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub banks: u32,
    pub row_bits: u32,
    /// Column address bits (A0-A9 plus A11 / A13 where listed).
    pub col_bits: u32,
    pub page_bytes: u32,
    pub page: PageSize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownBin(String),
    /// tCK is not inside any non-reserved tCK(avg) band of the bin.
    ClockOutsideBin {
        bin: String,
        tck_ps: u32,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownBin(b) => {
                write!(f, "unknown speed bin {b} (JESD79-3F Tables 62-67)")
            }
            ConfigError::ClockOutsideBin { bin, tck_ps } => {
                write!(f, "tCK(avg) {tck_ps} ps is not an operating point of {bin}")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// One configured component.
#[derive(Clone, Debug)]
pub struct Config {
    pub width: Width,
    pub density: Density,
    /// Speed bin as printed, e.g. "DDR3-1600K".
    pub bin: &'static str,
    /// Grade index into [`GRADES`].
    pub grade: usize,
    /// tCK(avg) in ps.
    pub tck_ps: u32,
    pub options: Options,
}

impl Config {
    /// `bin` as printed in §12.3 ("DDR3-1600K"), `tck_ps` = tCK(avg) in ps.
    pub fn new(
        width: Width,
        density: Density,
        bin: &str,
        tck_ps: u32,
    ) -> Result<Config, ConfigError> {
        let b =
            crate::speedbin::find_bin(bin).ok_or_else(|| ConfigError::UnknownBin(bin.into()))?;
        let cfg = Config {
            width,
            density,
            bin: b.name,
            grade: b.grade,
            tck_ps,
            options: Options::default(),
        };
        if !crate::speedbin::clock_in_bin(&cfg) {
            return Err(ConfigError::ClockOutsideBin {
                bin: bin.into(),
                tck_ps,
            });
        }
        Ok(cfg)
    }

    /// A component run in DLL-off mode (§4.5): the clock is only bounded below by tCK(DLL_OFF) (checked at the MRS), not by the bin's tCK bands.
    pub fn new_dll_off(
        width: Width,
        density: Density,
        bin: &str,
        tck_ps: u32,
    ) -> Result<Config, ConfigError> {
        let b =
            crate::speedbin::find_bin(bin).ok_or_else(|| ConfigError::UnknownBin(bin.into()))?;
        Ok(Config {
            width,
            density,
            bin: b.name,
            grade: b.grade,
            tck_ps,
            options: Options::default(),
        })
    }

    pub fn with_options(mut self, o: Options) -> Config {
        self.options = o;
        self
    }

    /// The grade name ("DDR3-1600").
    pub fn grade_name(&self) -> &'static str {
        GRADES[self.grade]
    }

    /// The smallest tCK(avg) of the bin (its nominal data rate), in ps.
    pub fn bin_tck_ps(bin: &str) -> Option<u32> {
        crate::speedbin::bin_min_tck(bin).map(|x| x as u32)
    }

    pub fn geometry(&self) -> Geometry {
        let (r, c) = match (self.density, self.width) {
            (Density::Mb512, Width::X16) => (12, 10),
            (Density::Mb512, _) => (13, if self.width == Width::X4 { 11 } else { 10 }),
            (Density::Gb1, Width::X16) => (13, 10),
            (Density::Gb1, _) => (14, if self.width == Width::X4 { 11 } else { 10 }),
            (Density::Gb2, Width::X16) => (14, 10),
            (Density::Gb2, _) => (15, if self.width == Width::X4 { 11 } else { 10 }),
            (Density::Gb4, Width::X16) => (15, 10),
            (Density::Gb4, _) => (16, if self.width == Width::X4 { 11 } else { 10 }),
            (Density::Gb8, Width::X16) => (16, 10),
            (Density::Gb8, Width::X8) => (16, 11),
            (Density::Gb8, Width::X4) => (16, 12),
        };
        let page_bytes = (1u32 << c) * self.width.dq_bits() / 8;
        Geometry {
            banks: 8,
            row_bits: r,
            col_bits: c,
            page_bytes,
            page: if page_bytes >= 2048 {
                PageSize::K2
            } else {
                PageSize::K1
            },
        }
    }
}
