// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Device configuration (HD9): stack height / density, data rate, clock, variant and options.

use crate::generated as g;
use std::collections::BTreeMap;
use std::fmt;

/// Die density x stack height; the channel density follows (JESD270-4A §3.2 Table 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stack {
    G24H4,
    G24H8,
    G24H12,
    G24H16,
    G32H4,
    G32H8,
    G32H12,
    G32H16,
}

impl Stack {
    pub const ALL: [Stack; 8] =
        [Stack::G24H4, Stack::G24H8, Stack::G24H12, Stack::G24H16, Stack::G32H4, Stack::G32H8, Stack::G32H12, Stack::G32H16];
    pub fn height(self) -> u32 {
        4 * (1 + (self as u32 % 4))
    }
    pub fn die_gb(self) -> u32 {
        if (self as u32) < 4 { 24 } else { 32 }
    }
    /// Density per channel in Gb (3/6/9/12 or 4/8/12/16).
    pub fn channel_gb(self) -> u32 {
        self.die_gb() * self.height() / 32
    }
    /// Banks per pseudo channel: 16 / 32 / 48 / 64 by height (Table 4: SID[1:0] x BA[3:0]).
    pub fn banks(self) -> u32 {
        4 * self.height()
    }
    /// SID bits that act as bank address bits.
    pub fn sid_bits(self) -> u32 {
        match self.height() {
            4 => 0,
            8 => 1,
            _ => 2,
        }
    }
    pub fn bank_groups(self) -> u32 {
        self.banks() / 8
    }
    /// DEVICE_ID density code [43:40] (Table 132).
    pub fn density_code(self) -> u32 {
        (if self.die_gb() == 32 { 1 } else { 0 }) + 2 * (self.height() / 4 - 1)
    }
    pub fn name(self) -> String {
        format!("{}Gb-{}H", self.die_gb(), self.height())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Hbm4,
    /// The internal HBM4 channel of an SPHBM4 quad channel (JESD330-4): no DBIac, no DPAR, internal clock range of Table 89.
    Sphbm4Hbi,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Violations are reported and the access's data become X (default).
    Report,
    /// The first violation is fatal for the caller (`Device::fatal`).
    Strict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u16),
}

/// Values for the parameters the standard leaves to the vendor (Table 108 "-", HD5). Defaults: profile `ref` (generated.rs PROFILE_REF).
#[derive(Clone, Debug)]
pub struct Vendor {
    pub v: BTreeMap<String, f64>,
}

impl Default for Vendor {
    fn default() -> Self {
        Vendor { v: g::PROFILE_REF.iter().map(|(n, v, _)| (n.to_string(), *v)).collect() }
    }
}

impl Vendor {
    pub fn get(&self, n: &str) -> f64 {
        *self.v.get(n).unwrap_or_else(|| panic!("hbm4: no vendor value `{n}`"))
    }
    pub fn set(&mut self, n: &str, x: f64) {
        assert!(self.v.contains_key(n), "hbm4: `{n}` is not a vendor parameter");
        self.v.insert(n.to_string(), x);
    }
}

/// The DEVICE_ID fields the model needs (Table 132); backdoor "IEEE1500" configuration (HD6).
#[derive(Clone, Copy, Debug)]
pub struct DeviceId {
    /// RFM bit [128]: refresh management required.
    pub rfm: bool,
    /// ARFM bit [129].
    pub arfm: bool,
    /// RAAIMT code [134:132] (000 = 32 .. 110 = 80); levels A..C codes.
    pub raaimt: u8,
    /// RAAMMT code [136:135] (00..11 = 3..6 x RAAIMT).
    pub raammt: u8,
    /// RAADEC [137]: 0 = 1.0 x RAAIMT, 1 = 0.5 x RAAIMT.
    pub raadec: u8,
    pub level: [(u8, u8, u8); 3],
    /// DRFM_BRC [131:130]: 0 = BRC2, 1 = BRC2/3, 2 = BRC2/3/4.
    pub drfm_brc: u8,
    pub sre_ecs_flag: bool,
    pub prog_rdqs_pst: bool,
    pub rxoffc: bool,
    pub read_dca: bool,
    pub per_pc_vrefd: bool,
    pub extended_mr: bool,
    /// LOW_TEMP [176]: the low temperature code is supported.
    pub low_temp: bool,
    /// OPT_FEATURES[2:0] [175:173] (reserved: 000 default).
    pub opt_features: u8,
    /// SHARED_REP_RES [171]: self repair resources shared with the hard / soft resources.
    pub shared_rep_res: bool,
    /// PPR_RSVD [170] and PPR_RA[13:0] [169:156]: a set bit means the row address bit is ignored (0 = every bit is evaluated: a repair covers one row).
    pub ppr_rsvd: bool,
    pub ppr_ra: u16,
    /// MANUFACTURING_YEAR [127:120] (2020 = 0), MANUFACTURING_WEEK [119:112], SERIAL_NO [111:48], MANUFACTURER_ID [47:44] (0001 Samsung, 0110 SK Hynix, 1100 CXMT,
    /// 1111 Micron, others reserved), MODEL_PART_NUMBER [7:0]: production data, all **defined here**.
    pub year: u8,
    pub week: u8,
    pub serial: u64,
    pub manufacturer: u8,
    pub part: u8,
    /// CHANNEL_AVAILABLE[31:0] [39:8]: bit per channel 0 .. 31.
    pub channels: u32,
}

impl Default for DeviceId {
    fn default() -> Self {
        DeviceId {
            rfm: true,
            arfm: true,
            raaimt: 4,
            raammt: 0,
            raadec: 0,
            level: [(2, 0, 0), (1, 0, 0), (0, 0, 0)],
            drfm_brc: 2,
            sre_ecs_flag: true,
            prog_rdqs_pst: true,
            rxoffc: true,
            read_dca: true,
            per_pc_vrefd: true,
            extended_mr: false,
            low_temp: false,
            opt_features: 0,
            shared_rep_res: false,
            ppr_rsvd: false,
            ppr_ra: 0,
            year: 4,
            week: 1,
            serial: 0x5eed_0000_c0de_0004,
            manufacturer: 0,
            part: 0,
            channels: u32::MAX,
        }
    }
}

impl DeviceId {
    pub fn raaimt_value(code: u8) -> u32 {
        32 + 8 * code as u32
    }
    /// (RAAIMT, RAAMMT, RAADEC) in ACT counts for MR8 OP[5:4] = `lvl`.
    pub fn raa(&self, lvl: u8) -> (u32, u32, u32) {
        let (it, mt, dec) = if lvl == 0 { (self.raaimt, self.raammt, self.raadec) } else { self.level[lvl as usize - 1] };
        let imt = Self::raaimt_value(it);
        (imt, imt * (3 + mt as u32), if dec == 0 { imt } else { imt / 2 })
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub vendor: Vendor,
    pub dev_id: DeviceId,
    /// Internal sampling delay tWDQS2DQ_I of the unmatched write path (HD5, README UNRESOLVED 8): 100..650 ps.
    pub wdqs2dq_i_ps: u32,
    pub uninit: Uninit,
    /// Shortened power-up waits for simulation: (tINIT1 fs, tINIT3 fs); None = the standard's 200 us / 4 ms.
    pub fast_init: Option<(u64, u64)>,
    /// ERRTH of §6.9.4 (CEs shown on SEV only above it).
    pub errth: u32,
    /// Codewords one ECS operation scrubs (HD7).
    pub ecs_words_per_op: usize,
    /// First-read-after-reset RDQS pulses etc. need no options. DQ drive delay of the read data (fs) is the shell's concern.
    pub channel: u32,
    /// Check that every bank is refreshed within 9 x tREFI (rule `tREFI(postpone)`); a test may switch it off to isolate other long-time rules.
    pub refresh_gap_check: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            vendor: Vendor::default(),
            dev_id: DeviceId::default(),
            wdqs2dq_i_ps: 375,
            uninit: Uninit::X,
            fast_init: None,
            errth: 0,
            ecs_words_per_op: 4096,
            channel: 0,
            refresh_gap_check: true,
        }
    }
}

impl Options {
    /// Power-up waits of `reset_fs` / `init3_fs` instead of 200 us / 4 ms.
    pub fn fast(reset_fs: u64, init3_fs: u64) -> Options {
        Options { fast_init: Some((reset_fs, init3_fs)), ..Options::default() }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    Rate(u32),
    Tck(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Rate(r) => write!(f, "hbm4: data rate {r} Mbps is not a bin of JESD270-4A Table 107 (4800..8000 step 400)"),
            ConfigError::Tck(s) => write!(f, "hbm4: {s}"),
        }
    }
}

impl std::error::Error for ConfigError {}

#[derive(Clone, Debug)]
pub struct Config {
    pub stack: Stack,
    pub rate_mbps: u32,
    /// Clock period in fs; a multiple of 4 (UI = tCK / 4).
    pub tck_fs: u64,
    pub variant: Variant,
    pub options: Options,
}

impl Config {
    pub fn new(stack: Stack, rate_mbps: u32, tck_fs: u64) -> Result<Config, ConfigError> {
        Config::with_options(stack, rate_mbps, tck_fs, Variant::Hbm4, Options::default())
    }
    pub fn with_options(stack: Stack, rate_mbps: u32, tck_fs: u64, variant: Variant, options: Options) -> Result<Config, ConfigError> {
        let c = Config { stack, rate_mbps, tck_fs, variant, options };
        c.bin().ok_or(ConfigError::Rate(rate_mbps))?;
        if !tck_fs.is_multiple_of(4) {
            return Err(ConfigError::Tck(format!("tCK {tck_fs} fs is not a multiple of 4 fs (UI = tCK/4)")));
        }
        Ok(c)
    }
    /// Index of the data-rate bin.
    pub fn bin(&self) -> Option<usize> {
        g::RATES_MBPS.iter().position(|r| *r == self.rate_mbps)
    }
    /// Nominal tCK for `rate` in fs: 4 UI, rounded down to a multiple of 4 fs.
    pub fn tck_of_rate(rate_mbps: u32) -> u64 {
        let nominal = (4_000_000_000u64 / rate_mbps as u64) / 4 * 4;
        // the printed tCK(min) of Table 107 is rounded to whole picoseconds; the nominal clock never goes below it
        match g::RATES_MBPS.iter().position(|r| *r == rate_mbps) {
            Some(i) => nominal.max(g::TCK_MIN_PS[i] as u64 * 1000),
            None => nominal,
        }
    }
    pub fn ui_fs(&self) -> u64 {
        self.tck_fs / 4
    }
}
