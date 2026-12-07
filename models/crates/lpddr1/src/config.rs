// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: organisation (JESD209B §2.2 Table 2), speed grade and bin (Table 14), options (LP5/LP6).

use crate::generated::{BIN_ROWS, BinRow, CL_ROWS, ClRow, GEOMETRY, GRADES};
use std::fmt;

/// Data width: x16 (LDQS/UDQS, LDM/UDM) or x32 (DQS0-3, DM0-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    X16,
    X32,
}

impl Width {
    pub fn dq_bits(self) -> u32 {
        match self {
            Width::X16 => 16,
            Width::X32 => 32,
        }
    }
    /// Byte lanes (one DQS and one DM each).
    pub fn lanes(self) -> usize {
        self.dq_bits() as usize / 8
    }
}

/// Density (JESD209B §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Density {
    Mb64,
    Mb128,
    Mb256,
    Mb512,
    Gb1,
    Gb2,
}

impl Density {
    pub fn mbit(self) -> u32 {
        match self {
            Density::Mb64 => 64,
            Density::Mb128 => 128,
            Density::Mb256 => 256,
            Density::Mb512 => 512,
            Density::Gb1 => 1024,
            Density::Gb2 => 2048,
        }
    }
    pub fn from_mbit(m: u32) -> Option<Density> {
        Some(match m {
            64 => Density::Mb64,
            128 => Density::Mb128,
            256 => Density::Mb256,
            512 => Density::Mb512,
            1024 => Density::Gb1,
            2048 => Density::Gb2,
            _ => return None,
        })
    }
}

/// Speed grade (JESD209B §2.3, Table 14).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Grade {
    Lpddr200,
    Lpddr266,
    Lpddr333,
    Lpddr370,
    Lpddr400,
}

impl Grade {
    pub const ALL: [Grade; 5] = [Grade::Lpddr200, Grade::Lpddr266, Grade::Lpddr333, Grade::Lpddr370, Grade::Lpddr400];
    pub fn name(self) -> &'static str {
        match self {
            Grade::Lpddr200 => "LPDDR200",
            Grade::Lpddr266 => "LPDDR266",
            Grade::Lpddr333 => "LPDDR333",
            Grade::Lpddr370 => "LPDDR370",
            Grade::Lpddr400 => "LPDDR400",
        }
    }
    pub fn by_name(n: &str) -> Option<Grade> {
        Grade::ALL.iter().copied().find(|g| g.name() == n)
    }
    /// The nominal clock period of the grade (the CL = 3 tCK minimum), ps.
    pub fn nominal_tck_ps(self) -> i64 {
        GRADES.iter().find(|g| g.name == self.name()).map(|g| g.nominal_tck_ps).unwrap()
    }
}

/// (CL - tRCD - tRP) speed bin (Table 14 notes 24, 25).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bin {
    /// 3-3-3
    B333,
    /// 3-4-4 (not LPDDR200)
    B344,
}

impl Bin {
    pub fn name(self) -> &'static str {
        match self {
            Bin::B333 => "3-3-3",
            Bin::B344 => "3-4-4",
        }
    }
}

/// How a violation is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Record it (`Device::violations`).
    Report,
    /// Record it and make it available through `Device::fatal` (the foreign module's `+LPDDR1_STRICT`).
    Strict,
    /// Panic at once (Rust tests).
    Panic,
}

/// Value of a cell that was never written or whose content was lost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u32),
}

/// Model options. The `opt_*` flags say which OPTIONAL features of the standard the configured part implements; using one that is
/// off is the violation `OPT(feature)`.
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    pub bin: Bin,
    /// 1 Gb x32 only: organisation 'b' (rows A0-A13, columns A0-A8) instead of 'a' (rows A0-A12, columns A0-A9).
    pub org_b: bool,
    /// Use the slow-slew column of tIS/tIH/tDS/tDH (slew is not simulated; defined here).
    pub slow_slew: bool,
    /// 1.2 V I/O (JESD209A-1): drive-strength codes of the addendum.
    pub io_1v2: bool,
    /// The 200 us of valid clocks before the first command (§3.1 step 3, §5.13); `fast_init` shortens it for simulation.
    pub init_wait_ps: u64,
    pub opt_cl2: bool,
    pub opt_cl4: bool,
    pub opt_bl16: bool,
    /// PASR half/quarter array.
    pub opt_pasr: bool,
    /// PASR 1/8 and 1/16 array.
    pub opt_pasr_fine: bool,
    pub opt_tcsr: bool,
    /// Devices with internal TCSR ignore A4:A3 (§3.2.2.2).
    pub internal_tcsr: bool,
    pub opt_srr: bool,
    pub opt_tq: bool,
    /// Optional quarter and octant drive strength.
    pub opt_ds_small: bool,
    /// Three-quarters drive strength (optional for LPDDR333 and below).
    pub opt_ds_34: bool,
    /// Table 9 note 5 literally: during the access period of a READ/WRITE with auto precharge only ACTIVE and PRECHARGE go to other banks.
    pub ap_access_check: bool,
    /// SRR register fields (§3.2.3): manufacturer code and revision.
    pub srr_manufacturer: u8,
    pub srr_revision: u8,
    /// Initial case temperature, degC.
    pub temperature_c: i32,
    /// How much later the surrounding netlist shows the device's own read outputs on the DQ/DQS nets (the SV shell's `tDQSCK_PS`): the device
    /// ignores its own delayed reflection for that long after it releases the pins.
    pub out_delay_ps: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            bin: Bin::B333,
            org_b: false,
            slow_slew: false,
            io_1v2: false,
            init_wait_ps: 200_000_000,
            opt_cl2: true,
            opt_cl4: true,
            opt_bl16: true,
            opt_pasr: true,
            opt_pasr_fine: true,
            opt_tcsr: true,
            internal_tcsr: false,
            opt_srr: true,
            opt_tq: true,
            opt_ds_small: true,
            opt_ds_34: true,
            ap_access_check: true,
            srr_manufacturer: 0,
            srr_revision: 0,
            temperature_c: 25,
            out_delay_ps: 0,
        }
    }
}

impl Options {
    /// Shortened power-up wait for simulation (the checks then use the shortened value).
    pub fn fast_init(init_wait_ps: u64) -> Options {
        Options { init_wait_ps, ..Options::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownGrade(String),
    /// The bin does not exist for the grade (3-4-4 for LPDDR200).
    NoSuchBin(Grade, Bin),
    /// tCK below the CL = 3 minimum of the grade.
    ClockTooFast { grade: Grade, tck_ps: u32, min_ps: i64 },
    ClockTooSlow { tck_ps: u32 },
    /// Organisation 'b' exists for 1 Gb x32 only.
    NoSuchOrganisation,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownGrade(g) => write!(f, "unknown speed grade `{g}` (LPDDR200, LPDDR266, LPDDR333, LPDDR370, LPDDR400)"),
            ConfigError::NoSuchBin(g, b) => write!(f, "{} has no {} speed bin (JESD209B Table 14 note 25)", g.name(), b.name()),
            ConfigError::ClockTooFast { grade, tck_ps, min_ps } => {
                write!(f, "tCK {tck_ps} ps is below the {} minimum {min_ps} ps (JESD209B Table 14)", grade.name())
            }
            ConfigError::ClockTooSlow { tck_ps } => write!(f, "tCK {tck_ps} ps is above tCK(max) 100 ns (defined here, see docs/ref/lpddr1/timing.toml)"),
            ConfigError::NoSuchOrganisation => write!(f, "organisation 'b' exists for 1 Gb x32 only (JESD209B Table 2)"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Addressing of one organisation (JESD209B §2.2 Table 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub row_bits: u32,
    /// Column address bits in total (including A11 when `col_a11`).
    pub col_bits: u32,
    /// A11 is the most significant column bit (2 Gb x16).
    pub col_a11: bool,
    pub trefi_ps: i64,
}

impl Geometry {
    pub fn rows(&self) -> u32 {
        1 << self.row_bits
    }
    pub fn cols(&self) -> u32 {
        1 << self.col_bits
    }
    /// The column index of a command's address pins A13..A0 (A10 skipped, A11 on top when `col_a11`).
    pub fn col_of(&self, a: u32) -> u32 {
        let low = a & 0x3ff & ((1u32 << (self.col_bits - self.col_a11 as u32)) - 1);
        if self.col_a11 { low | ((a >> 11) & 1) << (self.col_bits - 1) } else { low }
    }
}

/// One configured component.
#[derive(Clone, Debug)]
pub struct Config {
    pub width: Width,
    pub density: Density,
    pub grade: Grade,
    /// The clock period the controller runs at (ps), at least the grade's CL = 3 minimum.
    pub tck_ps: u32,
    pub options: Options,
}

impl Config {
    /// `grade` as printed ("LPDDR400"); `tck_ps` the operating clock period.
    pub fn new(width: Width, density: Density, grade: &str, tck_ps: u32) -> Result<Config, ConfigError> {
        Config::with_options(width, density, grade, tck_ps, Options::default())
    }

    pub fn with_options(width: Width, density: Density, grade: &str, tck_ps: u32, options: Options) -> Result<Config, ConfigError> {
        let g = Grade::by_name(grade).ok_or_else(|| ConfigError::UnknownGrade(grade.to_string()))?;
        let c = Config { width, density, grade: g, tck_ps, options };
        c.validate()?;
        Ok(c)
    }

    fn validate(&self) -> Result<(), ConfigError> {
        if self.options.bin == Bin::B344 && self.bin_row().is_none() {
            return Err(ConfigError::NoSuchBin(self.grade, Bin::B344));
        }
        if self.options.org_b && !(self.width == Width::X32 && self.density == Density::Gb1) {
            return Err(ConfigError::NoSuchOrganisation);
        }
        let min = self.cl_row(3).map(|r| r.tck_min_ps).unwrap_or(0);
        if (self.tck_ps as i64) < min {
            return Err(ConfigError::ClockTooFast { grade: self.grade, tck_ps: self.tck_ps, min_ps: min });
        }
        if self.tck_ps as i64 > 100_000 {
            return Err(ConfigError::ClockTooSlow { tck_ps: self.tck_ps });
        }
        Ok(())
    }

    pub fn bin(&self) -> Bin {
        self.options.bin
    }

    /// The (tRCD, tRP) row of the configured bin.
    pub fn bin_row(&self) -> Option<&'static BinRow> {
        BIN_ROWS.iter().find(|b| b.grade == self.grade.name() && b.name == self.options.bin.name())
    }

    /// The clock row of CAS latency `cl` for the grade (`None`: the grade has no clock window for it).
    pub fn cl_row(&self, cl: u32) -> Option<&'static ClRow> {
        CL_ROWS.iter().find(|c| c.grade == self.grade.name() && c.cl == cl)
    }

    /// Is `cl` implemented by the configured part (CL 3 always; CL 2 / CL 4 optional, CL 4 needs a clock window in Table 14)?
    pub fn cl_legal(&self, cl: u32) -> bool {
        match cl {
            3 => true,
            2 => self.options.opt_cl2 && self.cl_row(2).is_some(),
            4 => self.options.opt_cl4 && self.cl_row(4).is_some(),
            _ => false,
        }
    }

    /// Addressing (Table 2).
    pub fn geometry(&self) -> Geometry {
        let var = if self.options.org_b { "b" } else { "a" };
        let g = GEOMETRY
            .iter()
            .find(|g| g.density_mbit == self.density.mbit() && g.width == self.width.dq_bits() && g.variant == var)
            .expect("geometry row");
        Geometry { row_bits: g.row_bits, col_bits: g.col_bits + g.col_a11 as u32, col_a11: g.col_a11, trefi_ps: g.trefi_ps }
    }
}
