// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: density, speed grade (defined here, docs/ref/gddr6/README.md Resolved 1) and the model's options.

use crate::gen_timing::GRADES;
use std::fmt;

/// Device density (JESD250D §4.1 Table 19, p.18).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Gb8,
    Gb12,
    Gb16,
    Gb24,
    Gb32,
}

impl Density {
    pub fn name(self) -> &'static str {
        match self {
            Density::Gb8 => "8Gb",
            Density::Gb12 => "12Gb",
            Density::Gb16 => "16Gb",
            Density::Gb24 => "24Gb",
            Density::Gb32 => "32Gb",
        }
    }
    /// Row address bits per channel, x16 mode (Table 19: R[13:0] 8 Gb, 12 Gb and 16 Gb use R[13:0] = 16384 rows, 12 Gb has 12288 rows; 24/32 Gb R[14:0]/R[14:0]).
    pub fn rows_x16(self) -> u32 {
        match self {
            Density::Gb8 => 16384,
            Density::Gb12 => 12288,
            Density::Gb16 => 16384,
            Density::Gb24 => 24576,
            Density::Gb32 => 32768,
        }
    }
    /// Column address bits C[n:0] (without the lower four burst bits): 6 for 8 Gb x16, 7 otherwise (Table 19).
    pub fn col_bits_x16(self) -> u32 {
        if self == Density::Gb8 { 6 } else { 7 }
    }
    /// CA10 is only present in the 24 Gb and 32 Gb densities (Table 19 / Table 30 note 11).
    pub fn has_ca10(self) -> bool {
        matches!(self, Density::Gb24 | Density::Gb32)
    }
}

/// What a violation does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Record and continue (the default).
    Report,
    /// Record; `Device::fatal()` returns the first one (the shell's `+GDDR6_STRICT`).
    Strict,
    /// Panic at once (Rust tests).
    Panic,
}

/// Value of never-written array cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u16),
}

/// Model options (all DEFINED HERE unless the doc says otherwise).
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// tINIT1 / tRES waits (ps); the spec values are 200 us / 100 ns (Table 2). `fast_init` shortens tINIT1 and tINIT2 and tVALTEMP for simulation.
    pub init1_ps: u64,
    pub init2_ps: u64,
    pub valtemp_ps: u64,
    /// The device's own WCK-to-CK offset at the phase detector (ps): ideal alignment is `divided WCK edge = CK edge + wck2ckpin_ps` (Table 73 note 18).
    pub wck2ckpin_ps: i32,
    /// WCK crossing to the DQ/DBI_n sample point of write data (tWCK2DQI, ps).
    pub wck2dqi_ps: i32,
    /// Initial phase of the WCK divider: the divided clock edge is every `ratio`-th WCK rising crossing counted from this value (before a WCK-stop reset).
    pub wck_div_init: u32,
    /// DQ input eye check (tDIVW) enabled.
    pub eye: bool,
    /// Case temperature (degrees C) readout (MR3 OP[7:6] = 10), a constant.
    pub temp_c: i32,
    /// 4-state: treat the unknown level of a command/address pin as a violation (`X(command)`).
    pub strict_x: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            init1_ps: 200_000_000,
            init2_ps: 1_000_000_000,
            valtemp_ps: 1_500_000_000,
            wck2ckpin_ps: 0,
            wck2dqi_ps: 0,
            wck_div_init: 0,
            eye: true,
            temp_c: 45,
            strict_x: true,
        }
    }
}

impl Options {
    /// Shortened power-up waits (simulation): tINIT1 / tINIT2 / tVALTEMP replaced; the checks then use these.
    pub fn fast_init(mut self, init1_ps: u64, init2_ps: u64) -> Options {
        self.init1_ps = init1_ps;
        self.init2_ps = init2_ps;
        self.valtemp_ps = init2_ps;
        self
    }
}

/// Configuration error.
#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownGrade(String),
    ClockTooFast { tck_ps: u32, min_ps: u32 },
    ClockNotMultipleOf8(u32),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownGrade(g) => write!(f, "unknown GDDR6 grade `{g}` (defined here: G12 G14 G16 G18 G20)"),
            ConfigError::ClockTooFast { tck_ps, min_ps } => write!(f, "tCK {tck_ps} ps is faster than the grade's {min_ps} ps"),
            ConfigError::ClockNotMultipleOf8(t) => write!(f, "tCK {t} ps is not a multiple of 8 ps (UI = tCK/8 and the WCK quarter phase must be integer ps)"),
        }
    }
}

/// A device configuration.
#[derive(Clone, Debug)]
pub struct Config {
    pub density: Density,
    pub grade: String,
    pub tck_ps: u32,
    pub options: Options,
}

impl Config {
    /// `grade` is one of the defined-here grades (G12..G20); `tck_ps` = None uses the grade's tCK.
    pub fn new(density: Density, grade: &str, tck_ps: Option<u32>) -> Result<Config, ConfigError> {
        Config::with_options(density, grade, tck_ps, Options::default())
    }

    pub fn with_options(density: Density, grade: &str, tck_ps: Option<u32>, options: Options) -> Result<Config, ConfigError> {
        let min = grade_tck(grade).ok_or_else(|| ConfigError::UnknownGrade(grade.to_string()))?;
        let tck = tck_ps.unwrap_or(min);
        if tck < min {
            return Err(ConfigError::ClockTooFast { tck_ps: tck, min_ps: min });
        }
        if !tck.is_multiple_of(8) {
            return Err(ConfigError::ClockNotMultipleOf8(tck));
        }
        Ok(Config { density, grade: grade.to_string(), tck_ps: tck, options })
    }

    /// Unit interval of one data bit: tCK / 8 (data rate = 8 x CK, JESD250D Figure 1).
    pub fn ui_ps(&self) -> u64 {
        self.tck_ps as u64 / 8
    }
}

/// tCK(avg) of a grade in ps.
pub fn grade_tck(grade: &str) -> Option<u32> {
    GRADES.iter().find(|(g, _)| *g == grade).map(|(_, t)| *t)
}
