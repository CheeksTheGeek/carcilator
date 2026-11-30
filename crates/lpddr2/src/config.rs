// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration: kind (S2 / S4 / NVM), width, density, speed bin and the options the specification leaves to the
//! vendor ("defined here", marked as such in `docs/ref/lpddr2/features.md`).

use crate::generated::{BIN_RATES, REFRESH, TCK_AVG_MIN_PS};
use crate::spec::{K_NVM, K_S2, K_S4};
use std::fmt;

/// LPDDR2-S2 (2n prefetch), LPDDR2-S4 (4n prefetch) or LPDDR2-N (non-volatile, "NVM").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    S2,
    S4,
    Nvm,
}

impl Kind {
    pub fn mask(self) -> u8 {
        match self {
            Kind::S2 => K_S2,
            Kind::S4 => K_S4,
            Kind::Nvm => K_NVM,
        }
    }
    pub fn is_sdram(self) -> bool {
        self != Kind::Nvm
    }
    /// MR8.OP1:0.
    pub fn mr8_type(self) -> u8 {
        match self {
            Kind::S4 => 0,
            Kind::S2 => 1,
            Kind::Nvm => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Width {
    X8,
    X16,
    X32,
}

impl Width {
    pub fn bits(self) -> u32 {
        match self {
            Width::X8 => 8,
            Width::X16 => 16,
            Width::X32 => 32,
        }
    }
    pub fn bytes(self) -> u32 {
        self.bits() / 8
    }
    /// Number of byte lanes (DQS / DM pairs).
    pub fn lanes(self) -> usize {
        self.bytes() as usize
    }
    /// MR8.OP7:6.
    pub fn mr8(self) -> u8 {
        match self {
            Width::X32 => 0,
            Width::X16 => 1,
            Width::X8 => 2,
        }
    }
}

/// Densities (Table 3: 64 Mb .. 8 Gb with 6 Gb; NVM adds 16 / 32 Gb).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Density {
    Mb64,
    Mb128,
    Mb256,
    Mb512,
    Gb1,
    Gb2,
    Gb4,
    Gb6,
    Gb8,
    Gb16,
    Gb32,
}

impl Density {
    pub const ALL: [Density; 11] = [
        Density::Mb64,
        Density::Mb128,
        Density::Mb256,
        Density::Mb512,
        Density::Gb1,
        Density::Gb2,
        Density::Gb4,
        Density::Gb6,
        Density::Gb8,
        Density::Gb16,
        Density::Gb32,
    ];
    /// Printed name as in Tables 101/102 ("64Mb" .. "8Gb").
    pub fn label(self) -> &'static str {
        match self {
            Density::Mb64 => "64Mb",
            Density::Mb128 => "128Mb",
            Density::Mb256 => "256Mb",
            Density::Mb512 => "512Mb",
            Density::Gb1 => "1Gb",
            Density::Gb2 => "2Gb",
            Density::Gb4 => "4Gb",
            Density::Gb6 => "6Gb",
            Density::Gb8 => "8Gb",
            Density::Gb16 => "16Gb",
            Density::Gb32 => "32Gb",
        }
    }
    pub fn bits(self) -> u64 {
        match self {
            Density::Mb64 => 64 << 20,
            Density::Mb128 => 128 << 20,
            Density::Mb256 => 256 << 20,
            Density::Mb512 => 512 << 20,
            Density::Gb1 => 1 << 30,
            Density::Gb2 => 2 << 30,
            Density::Gb4 => 4 << 30,
            Density::Gb6 => 6 << 30,
            Density::Gb8 => 8 << 30,
            Density::Gb16 => 16 << 30,
            Density::Gb32 => 32 << 30,
        }
    }
    /// MR8.OP5:2.
    pub fn mr8(self) -> u8 {
        match self {
            Density::Mb64 => 0,
            Density::Mb128 => 1,
            Density::Mb256 => 2,
            Density::Mb512 => 3,
            Density::Gb1 => 4,
            Density::Gb2 => 5,
            Density::Gb4 => 6,
            Density::Gb6 => 14,
            Density::Gb8 => 7,
            Density::Gb16 => 8,
            Density::Gb32 => 9,
        }
    }
}

/// Column "Fast / Typ / Slow" of the tRCD / tRP rows of Table 103 (SDRAM).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SpeedGrade {
    Fast,
    #[default]
    Typ,
    Slow,
}

impl SpeedGrade {
    pub fn label(self) -> &'static str {
        match self {
            SpeedGrade::Fast => "Fast",
            SpeedGrade::Typ => "Typ",
            SpeedGrade::Slow => "Slow",
        }
    }
}

/// How violations are handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum CheckMode {
    /// Record and continue (the offending access's data becomes X where the specification gives no result).
    #[default]
    Report,
    /// The first violation is fatal for the harness (`Device::fatal`).
    Strict,
}

/// Value of never-written cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Uninit {
    #[default]
    X,
    Zero,
    /// A repeated byte pattern.
    Pattern(u8),
}

/// How the ZQ ball is connected (MR0.RZQI, 5.13.4: "if ZQ is connected to VDDCA the device ignores calibration commands").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ZqConn {
    #[default]
    Resistor,
    Vddca,
    Gnd,
}

/// NVM vendor-specific values ("defined here": JESD209-2F leaves them to the vendor datasheet).
#[derive(Clone, Debug)]
pub struct NvmOptions {
    /// Row Data Buffer size in bytes: 32 .. 4096 (MR20.OP2:0).
    pub rdb_bytes: u32,
    /// Eight row buffers (MR20.OP3) instead of four.
    pub rb8: bool,
    /// Value of tRCD in ps, 15 000 .. 255 000 (tRCDMIN, MR21).
    pub trcd_ps: u32,
    /// MR20.OP5:4 tNVMDERATING: 0 / 1 875 / 3 750 / 7 500 ps.
    pub derating: u8,
    /// MR29 tDNV in us.
    pub tdnv_us: u32,
    /// Overlay window revision / size / program buffer offset and size / manufacturer and device id.
    pub ow_revision: u16,
    pub ow_size: u16,
    pub pbuf_offset: u16,
    pub pbuf_size: u16,
    pub mfr_id: u16,
    pub dev_id: u16,
    /// Erase block size in bytes.
    pub block_bytes: u32,
    /// Embedded operation durations.
    pub t_prog_word_ps: u64,
    pub t_prog_buf_ps: u64,
    pub t_erase_ps: u64,
    pub t_lock_ps: u64,
    /// Suspend / abort supported (4.1.1.6 / 4.1.1.7: optional).
    pub suspend: bool,
    pub abort: bool,
    /// The device implements Data Not Valid (MR0.DNVI).
    pub dnv: bool,
    /// Content of never-written array cells.
    pub virgin: Uninit,
}

impl Default for NvmOptions {
    fn default() -> Self {
        NvmOptions {
            rdb_bytes: 32,
            rb8: false,
            trcd_ps: 15_000,
            derating: 0,
            tdnv_us: 0,
            ow_revision: 1,
            ow_size: 0x100,
            pbuf_offset: 0x100,
            pbuf_size: 64,
            mfr_id: 0x00FF,
            dev_id: 0x0002,
            block_bytes: 128 * 1024,
            t_prog_word_ps: 2_000_000,
            t_prog_buf_ps: 4_000_000,
            t_erase_ps: 20_000_000,
            t_lock_ps: 1_000_000,
            suspend: true,
            abort: true,
            dnv: false,
            virgin: Uninit::X,
        }
    }
}

/// Everything configurable that is not part of the speed bin.
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// The device starts at a case temperature above 85 C (MR4 and the refresh window follow `set_temperature_c`).
    pub temp_c: i32,
    /// Duration of Device Auto-Initialization after the Reset (defined here: S <= tINIT5 = 10 us, NVM vendor).
    pub dai_ps: Option<u64>,
    pub zq: ZqConn,
    /// MR5 manufacturer id, MR6 / MR7 revision ids (vendor specific).
    pub mr5: u8,
    pub mr6: u8,
    pub mr7: u8,
    pub nvm: NvmOptions,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            temp_c: 25,
            dai_ps: None,
            zq: ZqConn::Resistor,
            mr5: 0xFF,
            mr6: 0,
            mr7: 0,
            nvm: NvmOptions::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownBin(u32),
    NotForKind(u32, Kind),
    TckTooSmall { tck_ps: u32, min_ps: u32 },
    TckTooLarge(u32),
    Density(Kind, Density),
    Width(Kind, Width),
    Nvm(&'static str),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownBin(r) => write!(f, "LPDDR2-{r} is not a speed bin of JESD209-2F Table 103"),
            ConfigError::NotForKind(r, k) => write!(f, "LPDDR2-{r} is NVM only (Table 103 note 5), not valid for {k:?}"),
            ConfigError::TckTooSmall { tck_ps, min_ps } => write!(f, "tCK {tck_ps} ps is below tCK(avg)min {min_ps} ps of the bin"),
            ConfigError::TckTooLarge(t) => write!(f, "tCK {t} ps exceeds tCK(avg)max 100000 ps"),
            ConfigError::Density(k, d) => write!(f, "{} is not a {k:?} density", d.label()),
            ConfigError::Width(k, w) => write!(f, "x{} is not a {k:?} width", w.bits()),
            ConfigError::Nvm(m) => write!(f, "NVM option: {m}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Banks / row buffers and address geometry (Table 3 for SDRAM, Tables 4-14 for NVM).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub banks: u32,
    /// Row address bits (R0..) of an SDRAM; for NVM the lower row address bits a5..a19 (15).
    pub row_bits: u32,
    /// Column address bits C0.. (C0 is implied 0), in bus words.
    pub col_bits: u32,
    /// 6 Gb devices have no memory at R13 = R14 = 1 (Table 3 note 4).
    pub partial_rows: bool,
}

impl Geometry {
    /// Table 3: (banks, row bits, column bits for x8, x16, x32) per kind and density.
    pub fn sdram(kind: Kind, d: Density, w: Width) -> Option<Geometry> {
        use Density::*;
        let s4 = kind == Kind::S4;
        // banks, row bits, column bits x8
        let (banks, rows, cx8) = match d {
            Mb64 => (4, 12, 9),
            Mb128 => (4, 12, 10),
            Mb256 => (4, 13, 10),
            Mb512 => (4, 13, 11),
            Gb1 => (if s4 { 8 } else { 4 }, if s4 { 13 } else { 14 }, 11),
            Gb2 => (if s4 { 8 } else { 4 }, if s4 { 14 } else { 15 }, 11),
            Gb4 => (8, 14, 12),
            Gb6 => (8, 15, 12),
            Gb8 => (8, 15, 12),
            _ => return None,
        };
        let col_bits = match w {
            Width::X8 => cx8,
            Width::X16 => cx8 - 1,
            Width::X32 => cx8 - 2,
        };
        Some(Geometry { banks, row_bits: rows, col_bits, partial_rows: d == Gb6 })
    }
}

/// The complete configuration of one component.
#[derive(Clone, Debug)]
pub struct Config {
    pub kind: Kind,
    pub width: Width,
    pub density: Density,
    /// Index into the ten speed bins of Table 103 (0 = LPDDR2-1066 .. 9 = LPDDR2-200).
    pub bin: usize,
    pub grade: SpeedGrade,
    /// The operating tCK(avg) in ps.
    pub tck_ps: u32,
    pub opt: Options,
    pub geo: Geometry,
}

impl Config {
    /// `rate` is the printed bin (1066, 933, ... 200), `tck_ps` the clock period in use (>= tCK(avg)min of the bin).
    pub fn new(kind: Kind, width: Width, density: Density, rate: u32, tck_ps: u32) -> Result<Config, ConfigError> {
        Config::with_options(kind, width, density, rate, tck_ps, SpeedGrade::Typ, Options::default())
    }

    pub fn with_options(
        kind: Kind,
        width: Width,
        density: Density,
        rate: u32,
        tck_ps: u32,
        grade: SpeedGrade,
        opt: Options,
    ) -> Result<Config, ConfigError> {
        let bin = BIN_RATES.iter().position(|&r| r == rate).ok_or(ConfigError::UnknownBin(rate))?;
        if kind.is_sdram() && matches!(rate, 466 | 266 | 200) {
            return Err(ConfigError::NotForKind(rate, kind));
        }
        if tck_ps < TCK_AVG_MIN_PS[bin] {
            return Err(ConfigError::TckTooSmall { tck_ps, min_ps: TCK_AVG_MIN_PS[bin] });
        }
        if tck_ps > 100_000 {
            return Err(ConfigError::TckTooLarge(tck_ps));
        }
        let geo = if kind.is_sdram() {
            Geometry::sdram(kind, density, width).ok_or(ConfigError::Density(kind, density))?
        } else {
            if density < Density::Mb64 {
                return Err(ConfigError::Density(kind, density));
            }
            let n = &opt.nvm;
            if !n.rdb_bytes.is_power_of_two() || !(32..=4096).contains(&n.rdb_bytes) {
                return Err(ConfigError::Nvm("rdb_bytes must be a power of two in 32..=4096"));
            }
            if !(15_000..=255_000).contains(&n.trcd_ps) {
                return Err(ConfigError::Nvm("trcd_ps outside tRCDMIN range 15..255 ns"));
            }
            if n.block_bytes == 0 || !n.block_bytes.is_power_of_two() {
                return Err(ConfigError::Nvm("block_bytes must be a power of two"));
            }
            Geometry { banks: if n.rb8 { 8 } else { 4 }, row_bits: 15, col_bits: 0, partial_rows: false }
        };
        Ok(Config { kind, width, density, bin, grade, tck_ps, opt, geo })
    }

    pub fn rate(&self) -> u32 {
        BIN_RATES[self.bin]
    }

    /// The Table 101/102 refresh row of an SDRAM configuration.
    pub fn refresh(&self) -> Option<&'static crate::spec::Refresh> {
        let k = match self.kind {
            Kind::S2 => "S2",
            Kind::S4 => "S4",
            Kind::Nvm => return None,
        };
        REFRESH.iter().find(|r| r.kind == k && r.density == self.density.label())
    }

    /// Bytes of the whole array.
    pub fn bytes(&self) -> u64 {
        self.density.bits() / 8
    }
}
