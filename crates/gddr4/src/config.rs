// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration (3.11.5.8 s5.1 Table 4) and model options.

use crate::spec::{BinRow, bin};
use std::fmt;

/// Device density (all x32).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Mb256,
    Mb512,
    Gb1,
}

/// Page size option of the 512 Mb and 1 Gb devices (Table 4); the 256 Mb device has one addressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Kb2,
    Kb4,
}

/// Rows, columns, banks and refresh of a configuration (Table 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub banks: u32,
    pub row_bits: u32,
    /// Column address bits A0-A7, A9 (, A10); A2:A0 are always 0.
    pub col_bits: u32,
    pub refresh_rows: u32,
    pub trefi_ps: u64,
}

impl Geometry {
    pub fn of(d: Density, p: Page) -> Geometry {
        match (d, p) {
            (Density::Mb256, _) => Geometry {
                banks: 4,
                row_bits: 12,
                col_bits: 9,
                refresh_rows: 4096,
                trefi_ps: 7_800_000,
            },
            (Density::Mb512, Page::Kb4) => Geometry {
                banks: 8,
                row_bits: 11,
                col_bits: 10,
                refresh_rows: 4096,
                trefi_ps: 7_800_000,
            },
            (Density::Mb512, Page::Kb2) => Geometry {
                banks: 8,
                row_bits: 12,
                col_bits: 9,
                refresh_rows: 8192,
                trefi_ps: 3_900_000,
            },
            (Density::Gb1, Page::Kb4) => Geometry {
                banks: 8,
                row_bits: 12,
                col_bits: 10,
                refresh_rows: 8192,
                trefi_ps: 3_900_000,
            },
            (Density::Gb1, Page::Kb2) => Geometry {
                banks: 8,
                row_bits: 13,
                col_bits: 9,
                refresh_rows: 16384,
                trefi_ps: 1_950_000,
            },
        }
    }
    /// Device size in bits (a check of Table 4: 2^28, 2^29, 2^30).
    pub fn bits(&self) -> u64 {
        (self.banks as u64) << (self.row_bits + self.col_bits + 5)
    }
}

/// What a violation does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Record and continue.
    Report,
    /// Record; `Device::fatal` returns the first one (the foreign module stops the simulation).
    Strict,
}

/// Value of cells never written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u32),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Vendor ID code (Table 28) and revision, driven on DQ[3:0] / DQ[7:4] by the vendor ID function.
    pub vendor_id: u8,
    pub revision: u8,
    /// RESET low at power-up (3 step 6) and the wait after RESET high from the start of tATS (step 9), ps; 200 us each in the standard.
    pub reset_low_ps: u64,
    pub cke_wait_ps: u64,
    /// RQ of the ZQ pin, ohms (s8.1): DQ terminations are RQ/4 and RQ/2; command/address terminations come from Table 1.
    pub rq_ohm: u16,
    /// Power-up value of EMR[A3:A2] (s4.2.2: 01, 10 or 11).
    pub power_up_dqterm: u8,
    /// tAC (DLL off), ps (defined here, timing.toml).
    pub tac_off_ps: u64,
    /// Whether the tFAW rule applies (eight-bank devices only; s6.6 "it is also acceptable ... to have no restrictions").
    pub tfaw: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            vendor_id: 15,
            revision: 1,
            reset_low_ps: 200_000_000,
            cke_wait_ps: 200_000_000,
            rq_ohm: 240,
            power_up_dqterm: 1,
            tac_off_ps: 5000,
            tfaw: true,
        }
    }
}

impl Options {
    /// Shortened power-up waits for simulation (the standard's 200 us each).
    pub fn fast_init(reset_ps: u64, cke_ps: u64) -> Options {
        Options {
            reset_low_ps: reset_ps,
            cke_wait_ps: cke_ps,
            ..Options::default()
        }
    }
}

#[derive(Clone, Debug)]
pub enum ConfigError {
    UnknownBin(String),
    /// tCK outside both the DLL-on and the DLL-off range of the bin.
    Tck(u32),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownBin(b) => write!(
                f,
                "unknown GDDR4 speed bin `{b}` (GDDR4-2000, -2400, -2800, -3200)"
            ),
            ConfigError::Tck(t) => write!(
                f,
                "tCK {t} ps is outside the bin's DLL-on range and the DLL-off range 6000-20000 ps"
            ),
        }
    }
}

impl std::error::Error for ConfigError {}

/// A device configuration: size, speed bin, the operating clock period and options.
#[derive(Clone, Debug)]
pub struct Config {
    pub density: Density,
    pub page: Page,
    pub bin: &'static BinRow,
    pub tck_ps: u32,
    pub opt: Options,
}

impl Config {
    pub fn new(
        density: Density,
        page: Page,
        bin_name: &str,
        tck_ps: u32,
    ) -> Result<Config, ConfigError> {
        Config::with_options(density, page, bin_name, tck_ps, Options::default())
    }

    pub fn with_options(
        density: Density,
        page: Page,
        bin_name: &str,
        tck_ps: u32,
        opt: Options,
    ) -> Result<Config, ConfigError> {
        let b = bin(bin_name).ok_or_else(|| ConfigError::UnknownBin(bin_name.to_string()))?;
        let jit = 90;
        let on = tck_ps + jit >= b.tck_min_ps && tck_ps <= b.tck_max_dll_on_ps + jit;
        let off = tck_ps + jit >= 6000 && tck_ps <= 20000 + jit;
        if !on && !off {
            return Err(ConfigError::Tck(tck_ps));
        }
        Ok(Config {
            density,
            page,
            bin: b,
            tck_ps,
            opt,
        })
    }

    pub fn geometry(&self) -> Geometry {
        Geometry::of(self.density, self.page)
    }
}
