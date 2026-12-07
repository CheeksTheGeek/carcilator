// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: speed bin, operating tCK, density/stack, the vendor profile (JESD238B.01 Table 93 blank cells: DEFINED HERE),
//! and model options.

use crate::generated::{RATES, RateRow, TRFCAB, TRFCPB};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Report violations (default).
    Report,
    /// The first violation is fatal (`Channel::fatal`).
    Strict,
}

/// Value of never-written cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u64),
}

/// The values JESD238B.01 Table 93 leaves to the vendor datasheet (blank cells). The defaults are DEFINED HERE
/// (docs/ref/hbm3/vendor_profile.toml): round numbers legal against every relation the standard prints. Override for a real part.
#[derive(Clone, Debug, PartialEq)]
pub struct Vendor {
    pub tras_ps: u64,
    pub trp_ps: u64,
    pub trc_ps: u64,
    pub trcdrd_ps: u64,
    pub trcdwr_ps: u64,
    pub trrdl_ps: u64,
    pub trrds_ps: u64,
    pub tfaw_ps: u64,
    pub trtp_nck: u64,
    pub twr_ps: u64,
    pub tccdr_nck: u64,
    pub twtrl_nck: u64,
    pub twtrs_nck: u64,
    pub tmod_nck: u64,
    pub tmrd_nck: u64,
    pub tparac_ps: u64,
    pub tpardq_ps: u64,
    pub txsmrsf_ps: u64,
    pub traasrf_ps: u64,
    pub twdqs2pd_ps: u64,
    /// Used where the printed tRFCab / tRFCpb of the configured density is TBD.
    pub trfcab_tbd_ps: u64,
    pub trfcpb_tbd_ps: u64,
}

impl Default for Vendor {
    fn default() -> Self {
        Vendor {
            tras_ps: 30_000,
            trp_ps: 14_000,
            trc_ps: 48_000,
            trcdrd_ps: 14_000,
            trcdwr_ps: 10_000,
            trrdl_ps: 4_000,
            trrds_ps: 2_000,
            tfaw_ps: 16_000,
            trtp_nck: 4,
            twr_ps: 14_000,
            tccdr_nck: 3,
            twtrl_nck: 8,
            twtrs_nck: 3,
            tmod_nck: 24,
            tmrd_nck: 8,
            tparac_ps: 2_000,
            tpardq_ps: 2_000,
            txsmrsf_ps: 1_000_000,
            traasrf_ps: 1_000_000,
            twdqs2pd_ps: 5_000,
            trfcab_tbd_ps: 350_000,
            trfcpb_tbd_ps: 200_000,
        }
    }
}

/// RFM thresholds of one level (DEVICE_ID Table 120 encodings resolved: RAAIMT code 000 = 32 ... 110 = 80).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RfmLevel {
    pub raaimt: u32,
    pub raammt: u32,
    /// RAADEC: false = 1.0 x RAAIMT per REF, true = 0.5 x RAAIMT.
    pub raadec_half: bool,
}

impl RfmLevel {
    pub const DEFAULT: RfmLevel = RfmLevel { raaimt: 32, raammt: 96, raadec_half: false };
    /// Decode the DEVICE_ID fields (Table 120: RAAIMT[2:0], RAAMMT[1:0], RAADEC).
    pub fn from_codes(imt: u32, mmt: u32, dec: u32) -> RfmLevel {
        let raaimt = 32 + 8 * imt.min(6);
        RfmLevel { raaimt, raammt: raaimt * (3 + (mmt & 3)), raadec_half: dec & 1 == 1 }
    }
    pub fn decrement_per_ref(&self) -> u32 {
        if self.raadec_half { self.raaimt / 2 } else { self.raaimt }
    }
}

/// The DEVICE_ID fields (Table 120) that identify the part and are not derived from the configuration: all **defined here** (vendor / production values).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdOpts {
    /// MANUFACTURING_YEAR: binary encoded, 2020 = 0 (default 2024 = 4).
    pub year: u8,
    /// MANUFACTURING_WEEK (default WW01).
    pub week: u8,
    /// SERIAL_NO[63:0].
    pub serial: u64,
    /// MANUFACTURER_ID[3:0]: 0001 Samsung, 0110 SK Hynix, 1100 CXMT, 1111 Micron, all others reserved (default 0000: no vendor).
    pub manufacturer: u8,
    /// MODEL_PART_NUMBER[7:0]: vendor reserved.
    pub part: u8,
    /// CHANNEL_AVAILABLE[15:0]: bit per channel a..p (default all present).
    pub channels: u16,
    /// SHARED_REP_RES: self repair resources shared with the hard / soft repair resources.
    pub shared_rep: bool,
}

impl Default for IdOpts {
    fn default() -> Self {
        IdOpts { year: 4, week: 1, serial: 0x5eed_0000_c0de_0001, manufacturer: 0, part: 0, channels: 0xffff, shared_rep: false }
    }
}

/// Model options.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Shortened power-up waits for simulation (DEFINED HERE): (tINIT1 / tPW_RESET ps, tINIT3 ps). `None` = the Table 7 values.
    pub fast_init: Option<(u64, u64)>,
    /// DEVICE_ID RFM bit: refresh management required (RFMab/RFMpb are executed; otherwise RNOP).
    pub rfm_required: bool,
    /// DEVICE_ID ARFM bit: adaptive RFM levels A-C selectable in MR8 OP[5:4].
    pub arfm: bool,
    /// Thresholds of the default level and of levels A, B, C.
    pub rfm_levels: [RfmLevel; 4],
    /// ERRTH of the on-die ECC transparency (§6.9.4): CEs reported on SEV only when ERRCNT > ERRTH (vendor specific: defined here).
    pub err_th: u32,
    /// Number of stored codewords one auto-ECS step scrubs per REFab / self refresh period (defined here).
    pub ecs_per_ref: u32,
    /// Temperature trip points (degC) for TEMP[1:0] 01 and 11 and the CATTRIP point (vendor specific: defined here).
    pub trip_c: [i32; 3],
    /// Channel index 0 = a ... 15 = p (MR8 OP0 DA lockout exists on a and e only).
    pub channel: u8,
    /// Case temperature at power-up.
    pub temp_c: i32,
    /// The identification fields of DEVICE_ID.
    pub id: IdOpts,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            fast_init: None,
            rfm_required: false,
            arfm: false,
            rfm_levels: [RfmLevel::DEFAULT; 4],
            err_th: 0,
            ecs_per_ref: 8,
            trip_c: [85, 95, 120],
            channel: 0,
            temp_c: 25,
            id: IdOpts::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownRate(u32),
    TckBelowMin { tck_ps: u32, min_ps: u32 },
    TckNotMultipleOf4(u32),
    TckAbove20ns(u32),
    BadStack(u32),
    BadDie(u32),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownRate(r) => write!(f, "no speed bin of {} Gb/s in JESD238B.01 Table 92", *r as f32 / 10.0),
            ConfigError::TckBelowMin { tck_ps, min_ps } => write!(f, "tCK {tck_ps} ps is below the bin's tCK(min) {min_ps} ps"),
            ConfigError::TckNotMultipleOf4(t) => write!(f, "tCK {t} ps must be a multiple of 4 ps (UI = tCK/4 integral in 1 ps units; defined here)"),
            ConfigError::TckAbove20ns(t) => write!(f, "tCK {t} ps above 20 ns"),
            ConfigError::BadStack(s) => write!(f, "stack height {s}: 4, 8, 12 or 16"),
            ConfigError::BadDie(d) => write!(f, "die density {d} Gb: 8, 16, 24 or 32"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Complete configuration of one channel.
#[derive(Clone, Debug)]
pub struct Config {
    pub rate: RateRow,
    /// Operating tCK in ps: any value >= the bin's tCK(min) (multiple of 4 ps).
    pub tck_ps: u32,
    pub die_gb: u32,
    pub stack_high: u32,
    pub vendor: Vendor,
    pub opts: Options,
}

impl Config {
    pub fn new(gbps_x10: u32, tck_ps: u32, die_gb: u32, stack_high: u32) -> Result<Config, ConfigError> {
        Config::with_options(gbps_x10, tck_ps, die_gb, stack_high, Options::default())
    }

    pub fn with_options(gbps_x10: u32, tck_ps: u32, die_gb: u32, stack_high: u32, opts: Options) -> Result<Config, ConfigError> {
        let rate = *RATES.iter().find(|r| r.gbps_x10 == gbps_x10).ok_or(ConfigError::UnknownRate(gbps_x10))?;
        if tck_ps < rate.tck_min_ps {
            return Err(ConfigError::TckBelowMin { tck_ps, min_ps: rate.tck_min_ps });
        }
        if !tck_ps.is_multiple_of(4) {
            return Err(ConfigError::TckNotMultipleOf4(tck_ps));
        }
        if tck_ps > 20_000 {
            return Err(ConfigError::TckAbove20ns(tck_ps));
        }
        if ![4, 8, 12, 16].contains(&stack_high) {
            return Err(ConfigError::BadStack(stack_high));
        }
        if ![8, 16, 24, 32].contains(&die_gb) {
            return Err(ConfigError::BadDie(die_gb));
        }
        Ok(Config { rate, tck_ps, die_gb, stack_high, vendor: Vendor::default(), opts })
    }

    /// The default test configuration: 6.4 Gb/s, tCK 628 ps (the nearest multiple of 4 at or above the bin's 625 ps), 16 Gb die, 8-high.
    pub fn default_6400() -> Config {
        Config::new(64, 628, 16, 8).expect("default config")
    }

    pub fn ui_ps(&self) -> u64 {
        self.tck_ps as u64 / 4
    }
    /// Stack IDs (one per 4 stack levels).
    pub fn n_sid(&self) -> u32 {
        self.stack_high / 4
    }
    pub fn banks_per_pc(&self) -> u32 {
        16 * self.n_sid()
    }
    pub fn groups(&self) -> u32 {
        self.banks_per_pc() / 4
    }
    /// Density per channel in Gb (Table 4: die Gb x stack height / 16 channels).
    pub fn ch_gb(&self) -> u32 {
        self.die_gb * self.stack_high / 16
    }
    /// Rows per bank per pseudo channel (1 KB page = 8192 bits per row; density per PC = half the channel).
    pub fn rows(&self) -> u32 {
        let bits_pc = self.ch_gb() as u64 * (1 << 30) / 2;
        (bits_pc / (self.banks_per_pc() as u64 * 8192)) as u32
    }
    /// tRFCab (ps) of the configured density (Table 93; TBD cells from the vendor profile).
    pub fn trfcab_ps(&self) -> u64 {
        TRFCAB
            .iter()
            .find(|(d, h, _, _)| *d == self.die_gb && *h == self.stack_high)
            .and_then(|e| e.3)
            .map_or(self.vendor.trfcab_tbd_ps, |ns| ns as u64 * 1000)
    }
    pub fn trfcpb_ps(&self) -> u64 {
        TRFCPB.iter().find(|(d, _)| *d == self.die_gb).and_then(|e| e.1).map_or(self.vendor.trfcpb_tbd_ps, |ns| ns as u64 * 1000)
    }
    /// tREFI = 3.9 us.
    pub fn trefi_ps(&self) -> u64 {
        3_900_000
    }
    /// DEVICE_ID density code (Table 120).
    pub fn density_code(&self) -> u32 {
        match (self.die_gb, self.stack_high) {
            (8, 4) => 0,
            (8, 8) => 1,
            (8, 12) => 2,
            (8, 16) => 3,
            (16, 4) => 4,
            (16, 8) => 5,
            (16, 12) => 6,
            (16, 16) => 7,
            (24, 4) => 8,
            (24, 8) => 9,
            (24, 12) => 10,
            (24, 16) => 11,
            (32, 4) => 12,
            (32, 8) => 13,
            (32, 12) => 14,
            _ => 15,
        }
    }
}
