// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: data-rate grade, clock, read protocol, density, MSV values and the SPI-side manufacturer choices
//! (docs/design/lpddr4x-nvm.md LD5, LD6, LD10).

use crate::generated::GRADES;
use crate::spec::Proto;
use std::fmt;

/// The read transaction a part supports (READ-ID byte 7 [7:5], Table 135).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReadProto {
    Legacy,
    Modified,
    ModifiedPre,
    Nvr,
}

impl ReadProto {
    pub fn name(self) -> &'static str {
        match self {
            ReadProto::Legacy => "legacy",
            ReadProto::Modified => "modified",
            ReadProto::ModifiedPre => "modified_pre",
            ReadProto::Nvr => "nvr",
        }
    }
    pub fn by_name(s: &str) -> Option<ReadProto> {
        [ReadProto::Legacy, ReadProto::Modified, ReadProto::ModifiedPre, ReadProto::Nvr].into_iter().find(|p| p.name() == s)
    }
    /// READ-ID byte 7 [7:5].
    pub fn readid_code(self) -> u8 {
        match self {
            ReadProto::Legacy => 0,
            ReadProto::Modified => 1,
            ReadProto::ModifiedPre => 2,
            ReadProto::Nvr => 3,
        }
    }
    /// The truth-table row set that decodes this protocol at burst length `bl` (16 or 32).
    pub fn cmd_set(self, bl: u32) -> Proto {
        match self {
            ReadProto::Legacy => {
                if bl == 32 {
                    Proto::Legacy32
                } else {
                    Proto::Legacy16
                }
            }
            ReadProto::Modified => Proto::Modified,
            ReadProto::ModifiedPre => Proto::ModifiedPre,
            ReadProto::Nvr => Proto::Nvr,
        }
    }
}

/// Burst lengths a part supports (READ-ID byte 7 [1:0]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlSupport {
    Bl16,
    Bl32,
    Both,
}

/// The manufacturer specific values of READ-ID (Table 135 bytes 8, 10, 11), LD6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsvCfg {
    /// tRCD (Modified protocols), ns (byte 8, 0..255).
    pub trcd_ns: u32,
    /// tRC and tRCN, ns (byte 10, 0..255).
    pub trc_ns: u32,
    /// tSPR, us (byte 11).
    pub tspr_us: u32,
}

impl Default for MsvCfg {
    /// Defaults defined here (the standard leaves them to the manufacturer).
    fn default() -> Self {
        MsvCfg { trcd_ns: 30, trc_ns: 40, tspr_us: 100 }
    }
}

/// SPI-side manufacturer choices (LD10): program buffer / page, erase sector, embedded operation times.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NvmCfg {
    pub page_bytes: u32,
    pub sector_bytes: u32,
    /// Program time of one buffer, ns (defined here).
    pub t_prog_ns: u64,
    /// Erase time of one sector, ns (defined here).
    pub t_erase_ns: u64,
    /// Temperature sensing time, ns (tTEMP, §4.19: up to 100 us).
    pub t_temp_ns: u64,
    /// Delay from an interrupt event to INT_n low, ps (max printed 100 ns, Table 144).
    pub t_iot_ps: u64,
    /// Latency clocks of Read Fast (6Ch) at 100 MHz (READ-ID byte 9).
    pub fast_read_latency: u8,
    /// Manufacturer ID (JEP166), MR5 and READ-ID byte 0, and device ID / version bytes.
    pub manufacturer_id: u8,
    pub device_id: u8,
    pub version: [u8; 2],
}

impl Default for NvmCfg {
    fn default() -> Self {
        NvmCfg {
            page_bytes: 256,
            sector_bytes: 4096,
            t_prog_ns: 20_000,
            t_erase_ns: 200_000,
            t_temp_ns: 100_000,
            t_iot_ps: 50_000,
            fast_read_latency: 8,
            manufacturer_id: 0xA5,
            device_id: 0x4E,
            version: [0x01, 0x02],
        }
    }
}

/// What the checker does with a violation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Record it (`Device::take_violations`) and carry on.
    Report,
    /// Record it and make it available as `Device::fatal()` (the foreign module stops the simulation).
    Strict,
}

/// Value of never-programmed array cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Ones,
    Pattern(u8),
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Print / record the decoded commands (`Device::take_trace`).
    pub trace: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { check: CheckMode::Report, uninit: Uninit::X, trace: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownRate(u32),
    TckBelowMinimum { tck_ps: u32, min_ps: u32 },
    Density(String),
    Protocol(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownRate(r) => write!(f, "unknown data rate {r} (want 533 1066 1600 2133 2667 3200 3733 4266)"),
            ConfigError::TckBelowMinimum { tck_ps, min_ps } => write!(f, "tCK {tck_ps} ps is below the grade's tCK(avg)min {min_ps} ps"),
            ConfigError::Density(s) | ConfigError::Protocol(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Full configuration of one device.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Data-rate column of the speed grade (Mbps): 533 1066 1600 2133 2667 3200 3733 4266.
    pub rate: u32,
    /// Clock period of the system, ps (>= the grade's tCK(avg)min; a slower clock is legal).
    pub tck_ps: u32,
    pub proto: ReadProto,
    pub bl: BlSupport,
    /// Density in Mbit (128 .. 32768).
    pub density_mbit: u64,
    /// Row size, bytes (MR8 Type: 32 or 64). Legacy and NVR parts use the burst size as the row size.
    pub row_bytes: u32,
    pub msv: MsvCfg,
    pub nvm: NvmCfg,
    pub opt: Options,
}

impl Config {
    /// A part of `density_mbit` supporting `bl`, at grade `rate` and clock `tck_ps`.
    pub fn new(proto: ReadProto, bl: BlSupport, density_mbit: u64, rate: u32, tck_ps: u32) -> Result<Config, ConfigError> {
        let g = GRADES.iter().find(|g| g.rate == rate).ok_or(ConfigError::UnknownRate(rate))?;
        if tck_ps < g.tck_min_ps {
            return Err(ConfigError::TckBelowMinimum { tck_ps, min_ps: g.tck_min_ps });
        }
        if !density_mbit.is_power_of_two() || !(128..=32768).contains(&density_mbit) {
            return Err(ConfigError::Density(format!("density {density_mbit} Mb is not a power of two between 128 Mb and 32 Gb")));
        }
        let row_bytes = if bl == BlSupport::Bl16 { 32 } else { 64 };
        // Table 2: maximum density per protocol and burst length
        let gb = |x: u64| x * 1024;
        let (max16, max32) = match proto {
            ReadProto::Legacy | ReadProto::ModifiedPre => (gb(32), gb(32)),
            ReadProto::Modified => (gb(1), gb(2)),
            ReadProto::Nvr => (gb(2), gb(4)),
        };
        let limit = match bl {
            BlSupport::Bl16 => max16,
            BlSupport::Bl32 => max32,
            BlSupport::Both => max16.min(max32),
        };
        if density_mbit > limit {
            return Err(ConfigError::Density(format!("{density_mbit} Mb exceeds the Table 2 limit {limit} Mb of the {} protocol", proto.name())));
        }
        Ok(Config { rate, tck_ps, proto, bl, density_mbit, row_bytes, msv: MsvCfg::default(), nvm: NvmCfg::default(), opt: Options::default() })
    }

    pub fn grade(&self) -> crate::spec::GradeRow {
        *GRADES.iter().find(|g| g.rate == self.rate).expect("validated in Config::new")
    }

    /// log2 of the capacity in bytes.
    pub fn addr_bits(&self) -> u32 {
        (self.density_mbit * 1024 * 1024 / 8).trailing_zeros()
    }

    pub fn bytes(&self) -> u64 {
        self.density_mbit * 1024 * 1024 / 8
    }

    pub fn supports_bl(&self, bl: u32) -> bool {
        matches!((self.bl, bl), (BlSupport::Both, 16 | 32) | (BlSupport::Bl16, 16) | (BlSupport::Bl32, 32))
    }

    /// MR8 value: IO width x16 = 00, density 1 Mb x 2^n, type 00 = 32 B rows, 01 = 64 B rows.
    pub fn mr8(&self) -> u8 {
        let n = (self.density_mbit.trailing_zeros()) as u8;
        (n << 2) | if self.row_bytes == 64 { 1 } else { 0 }
    }
}
