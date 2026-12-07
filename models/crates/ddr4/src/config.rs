// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: organisation (JESD79-4C §2.8 Tables 4-7), speed bin (§10), application clock, run-time options.

use crate::generated::{SPEED_BINS, TIMING_ROWS};
use crate::spec::{Lim, PageSize, RfcOption, SpeedBinRow};
use std::fmt;

/// Data width of the component.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    X4,
    X8,
    X16,
}

impl Width {
    pub const ALL: [Width; 3] = [Width::X4, Width::X8, Width::X16];
    /// Number of DQ pins.
    pub fn dq_bits(self) -> u32 {
        match self {
            Width::X4 => 4,
            Width::X8 => 8,
            Width::X16 => 16,
        }
    }
    /// Number of byte lanes carrying DM_n/DBI_n (x4 has none, §4.11).
    pub fn dm_bits(self) -> u32 {
        match self {
            Width::X4 => 0,
            Width::X8 => 1,
            Width::X16 => 2,
        }
    }
    /// Number of DQS pairs (x16: DQSL and DQSU).
    pub fn dqs_pairs(self) -> u32 {
        if self == Width::X16 { 2 } else { 1 }
    }
    /// Bank groups (§3.2: x4/x8 4 groups, x16 2 groups), each with 4 banks.
    pub fn bank_groups(self) -> u32 {
        if self == Width::X16 { 2 } else { 4 }
    }
    /// Page size (§2.8 Tables 4-7): selects the tRRD/tFAW variant.
    pub fn page_size(self) -> PageSize {
        match self {
            Width::X4 => PageSize::Half,
            Width::X8 => PageSize::K1,
            Width::X16 => PageSize::K2,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Width::X4 => "x4",
            Width::X8 => "x8",
            Width::X16 => "x16",
        }
    }
}

/// Component density.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Gb2,
    Gb4,
    Gb8,
    Gb16,
}

impl Density {
    pub const ALL: [Density; 4] = [Density::Gb2, Density::Gb4, Density::Gb8, Density::Gb16];
    pub fn gb(self) -> u32 {
        match self {
            Density::Gb2 => 2,
            Density::Gb4 => 4,
            Density::Gb8 => 8,
            Density::Gb16 => 16,
        }
    }
    /// Row address bits (§2.8 Tables 4-7).
    pub fn row_bits(self, w: Width) -> u32 {
        let base = match self {
            Density::Gb2 => 14,
            Density::Gb4 => 15,
            Density::Gb8 => 16,
            Density::Gb16 => 17,
        };
        if w == Width::X4 { base + 1 } else { base }
    }
}

/// A DDR4 speed grade = one AC-timing column of §13.4 Tables 169/170.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Grade {
    G1600,
    G1866,
    G2133,
    G2400,
    G2666,
    G2933,
    G3200,
}

impl Grade {
    pub const ALL: [Grade; 7] = [
        Grade::G1600,
        Grade::G1866,
        Grade::G2133,
        Grade::G2400,
        Grade::G2666,
        Grade::G2933,
        Grade::G3200,
    ];
    pub fn index(self) -> usize {
        self as usize
    }
    pub fn rate(self) -> u32 {
        [1600, 1866, 2133, 2400, 2666, 2933, 3200][self as usize]
    }
    pub fn name(self) -> &'static str {
        [
            "DDR4-1600",
            "DDR4-1866",
            "DDR4-2133",
            "DDR4-2400",
            "DDR4-2666",
            "DDR4-2933",
            "DDR4-3200",
        ][self as usize]
    }
    pub fn from_rate(rate: u32) -> Option<Grade> {
        Grade::ALL.into_iter().find(|g| g.rate() == rate)
    }
    /// The tCK(avg) range [min, max) of this column in ps (Table 169/170 row tCK(avg)).
    pub fn tck_range_ps(self) -> (i64, i64) {
        let row = TIMING_ROWS
            .iter()
            .find(|r| r.name == "tCK(avg)" && r.grade == Some(self.index()))
            .expect("tCK(avg) row per grade");
        let v = |l: Lim| match l {
            Lim::Value { milli, .. } => milli,
            _ => unreachable!("tCK(avg) is numeric"),
        };
        (v(row.min), v(row.max))
    }
    /// The AC-timing column that applies at application clock `tck_ps`: the grade whose tCK(avg) range contains it
    /// (Table 169/170 note 34); below 1600 MT/s the DDR4-1600 column applies (note 36). `None` = faster than 3200.
    pub fn ac_column(tck_ps: i64) -> Option<Grade> {
        if tck_ps >= Grade::G1600.tck_range_ps().0 {
            return Some(Grade::G1600);
        }
        Grade::ALL.into_iter().find(|g| {
            let (lo, hi) = g.tck_range_ps();
            tck_ps >= lo && tck_ps < hi
        })
    }
}

/// Value read from a never-written (or reset) cell (DD7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Uninit {
    /// X (default, DD4: nothing is silently 0).
    #[default]
    X,
    Zero,
    /// Every DQ word reads this pattern.
    Pattern(u16),
}

/// How MR0 CL relates to read latency with read DBI (MR5 A12) — JESD79-4C is ambiguous (see README).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ReadDbiCl {
    /// MR0 holds the "CL with read DBI" setting of the speed-bin tables (§10 Tables 144-150 "Supported CL Settings
    /// with read DBI", tAA_DBI = tAA + tDBI): RL = AL + CL + PL, legality against the cl_dbi column. Default.
    #[default]
    ProgrammedDbiCl,
    /// MR0 holds the normal CL and the device adds tDBI = cl_dbi - cl (Fig 117: "CL = 11", data at RL + tDBI).
    DeviceAddsTdbi,
}

/// How the CWL of a 2 tCK write preamble (MR4 A12) relates to the 1 tCK CWL (§4.20.1) - JESD79-4C is inconsistent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wpre2Cwl {
    /// MR2 Table 21 and the §4.20.1 prose: the legal CWLs are the table's "2tCK" entries for the band's data rate
    /// (1st set + 2 nCK, 2nd set unchanged). Default.
    #[default]
    Table21,
    /// The figures (Figs 99, 101, 103, 109, 111, 131, 133, 135, 155): "CWL must be at least 1 clock greater than
    /// the lowest CWL setting supported in the applicable tCK range; CWL = 9 is not allowed": every encodable CWL
    /// from the band's lowest 1 tCK CWL + 1 up to its highest + 1.
    OnePlus,
}

/// What happens on a violation (DD5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckMode {
    /// Record and continue (default).
    #[default]
    Report,
    /// Record; [`crate::Device::fatal`] returns the first violation so the shell can `$fatal` (`+DDR4_STRICT`).
    Strict,
    /// Panic on the first violation (Rust tests).
    Panic,
}

/// Run-time options. Defaults are the JESD79-4C values; the waits may be shortened for fast simulation (the checks
/// then use the shortened value, and the change is visible in the configuration).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// 16 Gb tRFC setting (note 51).
    pub trfc_option: RfcOption,
    /// 85 C < Tcase <= 95 C: tREFI halved (Table 168, note 6).
    pub hot: bool,
    /// Use the optional (parenthesised) tAA/tRCD/tRP/tRC values of the bin and allow its optional CLs (§10.1 notes 5,13).
    pub optional_bin_values: bool,
    /// Read-DBI latency interpretation.
    pub read_dbi_cl: ReadDbiCl,
    /// 2 tCK write-preamble CWL reading (README "Resolved ambiguities" 3).
    pub wpre2_cwl: Wpre2Cwl,
    /// RESET_n low time at power-up (§3.3.1 step 1: 200 us).
    pub reset_power_up_ps: u64,
    /// RESET_n pulse width with stable power (§8.6.1 Table 127 tPW_RESET: 1.0 us).
    pub reset_pulse_ps: u64,
    /// RESET_n high to CKE high (§3.3.1 step 2: 500 us).
    pub reset_to_cke_ps: u64,
    /// CKE low before RESET_n de-assertion (§3.3.1 step 1: 10 ns).
    pub cke_low_before_reset_ps: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            trfc_option: RfcOption::Default,
            hot: false,
            optional_bin_values: false,
            read_dbi_cl: ReadDbiCl::ProgrammedDbiCl,
            wpre2_cwl: Wpre2Cwl::Table21,
            reset_power_up_ps: 200_000_000,
            reset_pulse_ps: 1_000_000,
            reset_to_cke_ps: 500_000_000,
            cke_low_before_reset_ps: 10_000,
        }
    }
}

impl Options {
    /// Options with the 200 us / 1 us / 500 us initialization waits scaled down to `reset_ps`/`cke_ps` (for fast tests).
    pub fn fast_init(reset_ps: u64, cke_ps: u64) -> Options {
        Options {
            reset_power_up_ps: reset_ps,
            reset_pulse_ps: reset_ps.min(1_000_000),
            reset_to_cke_ps: cke_ps,
            ..Options::default()
        }
    }
}

/// Configuration error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownBin(String),
    ClockTooFast {
        tck_ps: u32,
    },
    /// No speed-bin CL row of the bin covers this tCK (§10.1 note 1).
    ClockNotInBin {
        tck_ps: u32,
        bin: &'static str,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownBin(b) => {
                write!(f, "unknown speed bin {b} (expected e.g. DDR4-2400R)")
            }
            ConfigError::ClockTooFast { tck_ps } => {
                write!(f, "tCK {tck_ps} ps is faster than DDR4-3200")
            }
            ConfigError::ClockNotInBin { tck_ps, bin } => {
                write!(f, "tCK {tck_ps} ps is not an operating point of {bin}")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

/// A device configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub width: Width,
    pub density: Density,
    /// The speed bin (e.g. DDR4-2400R), JESD79-4C §10.
    pub bin: &'static SpeedBinRow,
    /// Application clock period tCK(avg) in ps.
    pub tck_ps: u32,
    pub options: Options,
}

impl PartialEq for SpeedBinRow {
    fn eq(&self, o: &Self) -> bool {
        self.name == o.name
    }
}
impl Eq for SpeedBinRow {}

impl Config {
    /// `bin` is a speed-bin name as printed in §10 ("DDR4-2400R", "DDR4-3200AA", ...). `tck_ps` must lie in a CL row of
    /// that bin (the bin's own rate or a lower supported one).
    pub fn new(
        width: Width,
        density: Density,
        bin: &str,
        tck_ps: u32,
    ) -> Result<Config, ConfigError> {
        Config::with_options(width, density, bin, tck_ps, Options::default())
    }

    pub fn with_options(
        width: Width,
        density: Density,
        bin: &str,
        tck_ps: u32,
        options: Options,
    ) -> Result<Config, ConfigError> {
        let row = SPEED_BINS
            .iter()
            .find(|b| b.name == bin)
            .ok_or_else(|| ConfigError::UnknownBin(bin.to_string()))?;
        let t = tck_ps as i64;
        if Grade::ac_column(t).is_none() {
            return Err(ConfigError::ClockTooFast { tck_ps });
        }
        let covered = row.cl_rows.iter().any(|r| {
            !r.reserved && crate::speedbin::in_band(t, r.tck_min_ps, r.tck_max_ps, r.max_incl)
        });
        if !covered {
            return Err(ConfigError::ClockNotInBin {
                tck_ps,
                bin: row.name,
            });
        }
        Ok(Config {
            width,
            density,
            bin: row,
            tck_ps,
            options,
        })
    }

    /// The fastest standard clock of a bin (its own tCK(avg)min, e.g. 833 ps for DDR4-2400).
    pub fn bin_tck_ps(bin: &str) -> Option<u32> {
        let row = SPEED_BINS.iter().find(|b| b.name == bin)?;
        Grade::from_rate(row.rate).map(|g| g.tck_range_ps().0 as u32)
    }

    /// The speed grade (family) of the bin.
    pub fn bin_grade(&self) -> Grade {
        Grade::from_rate(self.bin.rate).expect("bin rate is a grade")
    }

    /// The AC-timing column used at this clock.
    pub fn ac_column(&self) -> Grade {
        Grade::ac_column(self.tck_ps as i64).expect("checked in new")
    }

    pub fn geometry(&self) -> Geometry {
        Geometry {
            bank_groups: self.width.bank_groups(),
            banks_per_group: 4,
            row_bits: self.density.row_bits(self.width),
            col_bits: 10,
            dq_bits: self.width.dq_bits(),
        }
    }
}

/// Address geometry (§2.8 Tables 4-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub bank_groups: u32,
    pub banks_per_group: u32,
    pub row_bits: u32,
    pub col_bits: u32,
    pub dq_bits: u32,
}

impl Geometry {
    pub fn banks(&self) -> u32 {
        self.bank_groups * self.banks_per_group
    }
    pub fn rows(&self) -> u32 {
        1 << self.row_bits
    }
    pub fn cols(&self) -> u32 {
        1 << self.col_bits
    }
}
