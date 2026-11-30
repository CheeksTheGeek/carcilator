// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: die structure, speed class, density, and the model options.

use crate::spec::{Timings, geometry};

/// LPDDR4 or LPDDR4X (JESD209-4E has no digital difference between them, see docs/ref/lpddr4/features.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Lpddr4,
    Lpddr4x,
}

/// Violation handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Collect every violation ([`crate::Device::take_violations`]).
    Report,
    /// The first violation is fatal for the wrapper (`Device::fatal`), violations are still collected.
    Strict,
}

/// What a never-written cell reads as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u16),
}

#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// RESET_n low time at power-up (tINIT1, ps). The specification value is 200 us; shortened for simulation (defined here, a value
    /// below the specification is the integrator's choice and is reported by `Device::config`).
    pub t_init1_ps: u64,
    /// CKE low time after RESET_n rises (tINIT3, ps; specification 2 ms).
    pub t_init3_ps: u64,
    /// A write DQ bit is sampled this long after its DQS edge (ps). Default 0 (defined here): DQ is centre aligned on the DQS edge at
    /// the pins, so the sampling point is the edge itself (JESD209-4E §4.10, §10.6 Table 222: tDQS2DQ is an internal delay).
    pub tdqs2dq_ps: i64,
    /// Period of the DQS interval oscillator (ps; defined here: the specification gives no value, only the count, §4.33).
    pub dqsosc_ps: u64,
    /// Report refresh command accounting for the modified refresh mode only (MR0 OP0 = 1, Table 117) instead of the legacy mode (Table 116).
    pub modified_refresh_only: bool,
    /// RFM (§4.47): Some((RAAIMT, RAAMMT multiplier code 0..3, RAADEC code 0..2)) = the device requires RFM.
    pub rfm: Option<(u32, u8, u8)>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            t_init1_ps: 200_000_000,
            t_init3_ps: 2_000_000_000,
            tdqs2dq_ps: 0,
            dqsosc_ps: 1000,
            modified_refresh_only: false,
            rfm: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub variant: Variant,
    /// Data rate class (MT/s) of the speed bin: 533, 1066, 1600, 2133, 2667, 3200, 3733 or 4267.
    pub rate: u32,
    /// Density per channel in Gb (1, 2, 3, 4, 6, 8, 12, 16).
    pub density_gb: u32,
    /// 1 (single channel die) or 2 (dual channel die).
    pub channels: usize,
    /// Byte mode (x8 per channel).
    pub byte_mode: bool,
    /// The clock period the die boots with and the model assumes before the first two CK edges (ps).
    pub tck_ps: i64,
    pub opts: Options,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    Rate(u32),
    Density(u32),
    Channels(usize),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Rate(r) => write!(f, "LPDDR4-{r}: not a JESD209-4E speed class"),
            ConfigError::Density(d) => write!(f, "{d} Gb per channel: not a JESD209-4E density"),
            ConfigError::Channels(c) => write!(f, "{c} channels: a die has 1 or 2"),
        }
    }
}

impl Config {
    pub fn new(rate: u32, density_gb: u32, channels: usize, tck_ps: i64) -> Result<Config, ConfigError> {
        if !crate::spec::RATES.contains(&rate) {
            return Err(ConfigError::Rate(rate));
        }
        if geometry(density_gb).is_none() {
            return Err(ConfigError::Density(density_gb));
        }
        if !(1..=2).contains(&channels) {
            return Err(ConfigError::Channels(channels));
        }
        Ok(Config { variant: Variant::Lpddr4, rate, density_gb, channels, byte_mode: false, tck_ps, opts: Options::default() })
    }

    pub fn timings(&self) -> Timings {
        Timings::new(self.rate, if self.byte_mode { 8 } else { 16 }, self.density_gb)
    }
}
