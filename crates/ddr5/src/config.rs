// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: width, density, speed grade and bin (JESD79-5 2020 Jul 2.x Tables 4-8, 10 Tables 467-475).

use crate::generated::{GRADES, SPEED_BINS, TCK_MAX_PS, TCK_MIN_PS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    X4,
    X8,
    X16,
}

impl Width {
    pub fn bits(self) -> u32 {
        match self {
            Width::X4 => 4,
            Width::X8 => 8,
            Width::X16 => 16,
        }
    }
}

/// Report violations (default) or abort with a panic (`+DDR5_STRICT`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    Report,
    Fatal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub bank_groups: u32,
    pub banks_per_group: u32,
    pub row_bits: u32,
    /// Number of column beats addressable per row (C0..C10 on x4 = 2048, C0..C9 on x8/x16 = 1024).
    pub cols: u32,
    /// Page size in KB: 1 (x4/x8) or 2 (x16).
    pub page_kb: u32,
}

impl Geometry {
    pub fn banks(&self) -> u32 {
        self.bank_groups * self.banks_per_group
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// Grade not in DDR5-3200..6400 (6800..8400 are placeholders in the 2020 text).
    Grade(u32),
    Bin(char),
    Density(u32),
    /// tCK outside [tCK(avg)min, tCK(avg)max) of the grade.
    Tck(i64),
}

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub width: Width,
    /// Component density in Gb (8, 16, 24, 32, 64).
    pub density_gb: u32,
    /// Data rate in MT/s (3200..6400).
    pub grade: u32,
    /// Speed bin letter 'A', 'B' or 'C' (Tables 467-475).
    pub bin: char,
    /// Application clock period in ps (rounded down to 1 ps, 13.2). Default: the grade's tCK(avg)min.
    pub tck_ps: i64,
    pub check: CheckMode,
}

impl Config {
    pub fn new(width: Width, density_gb: u32, grade: u32, bin: char) -> Result<Config, ConfigError> {
        let gi = GRADES.iter().position(|&g| g == grade).filter(|&i| i < 9).ok_or(ConfigError::Grade(grade))?;
        if !matches!(bin, 'A' | 'B' | 'C') {
            return Err(ConfigError::Bin(bin));
        }
        if !matches!(density_gb, 8 | 16 | 24 | 32 | 64) {
            return Err(ConfigError::Density(density_gb));
        }
        Ok(Config { width, density_gb, grade, bin, tck_ps: TCK_MIN_PS[gi], check: CheckMode::Report })
    }

    pub fn with_tck(mut self, tck_ps: i64) -> Result<Config, ConfigError> {
        let gi = GRADES.iter().position(|&g| g == self.grade).unwrap();
        if tck_ps < TCK_MIN_PS[gi] || tck_ps >= TCK_MAX_PS[gi] {
            return Err(ConfigError::Tck(tck_ps));
        }
        self.tck_ps = tck_ps;
        Ok(self)
    }

    pub fn geometry(&self) -> Geometry {
        let x16 = self.width == Width::X16;
        let (bpg, rows) = match self.density_gb {
            8 => (2, 16),
            16 => (4, 16),
            24 | 32 => (4, 17),
            _ => (4, 18),
        };
        Geometry {
            bank_groups: if x16 { 4 } else { 8 },
            banks_per_group: bpg,
            row_bits: rows,
            cols: if self.width == Width::X4 { 2048 } else { 1024 },
            page_kb: if x16 { 2 } else { 1 },
        }
    }

    /// CL of the configured bin (Tables 467-475).
    pub fn bin_cl(&self) -> u32 {
        SPEED_BINS.iter().find(|b| b.0 == self.grade && b.1 == self.bin).unwrap().2
    }

    /// Density class of the refresh rows: 8 or 16 (24/32/64 Gb are TBD in the 2020 text and use the 16 Gb row, "defined here").
    pub fn rfc_density(&self) -> u32 {
        if self.density_gb == 8 { 8 } else { 16 }
    }

    pub fn grade_index(&self) -> usize {
        GRADES.iter().position(|&g| g == self.grade).unwrap()
    }
}
