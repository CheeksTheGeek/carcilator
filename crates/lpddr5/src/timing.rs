// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Configuration, operating mode and timing resolution: every `timing.toml` limit for the current (kind, bank architecture, width, mode) in nCK of the
//! configured clock. `RU(x)` is round up (the specification prints RU() without a tolerance: exact ceil in integer ps, defined here).

use crate::generated::{self, Lim};
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// MR8 OP[1:0] = 00B LPDDR5.
    L5,
    /// MR8 OP[1:0] = 01B LPDDR5X.
    L5X,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    X16,
    /// Byte mode.
    X8,
}

/// Bank architecture, MR3 OP[4:3].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Org {
    Bg,
    B8,
    B16,
}

impl Org {
    pub fn banks(self) -> usize {
        match self {
            Org::Bg | Org::B16 => 16,
            Org::B8 => 8,
        }
    }
    fn key(self) -> &'static str {
        match self {
            Org::Bg => "BG",
            Org::B8 => "B8",
            Org::B16 => "B16",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckMode {
    /// Record every violation.
    Report,
    /// Record the first violation in `Device::fatal()`.
    Strict,
    /// Panic at the first violation (Rust tests).
    Panic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Uninit {
    X,
    Zero,
    Pattern(u16),
}

/// Model options.
#[derive(Clone, Debug)]
pub struct Options {
    pub check: CheckMode,
    pub uninit: Uninit,
    /// Divides the long initialization waits tINIT1 / tINIT3 / tINIT5 (1 = the specification values); the checks use the divided values.
    pub init_div: u64,
    /// MR27: RFM required with RAAIMT (a multiple of 8, 8..248) and RAAMULT code (0..3 = 2x/4x/6x/8x). `None` = RFM not required.
    pub rfm: Option<(u32, u32)>,
    /// MR4 refresh multiplier code the device reports (01001B = 1x).
    pub refresh_code: u8,
    /// Clock stop windows (JESD209-5C §7.5.4.3, §7.5.7.1, Tables 242 / 245): every gap of more than four clock periods between two CK_t rising edges
    /// after initialization is a clock stop, and the stop and the restart are checked against tSRECK, tCSLCK, tCKCSH and tCKSSR. Off by default (defined
    /// here): a bench that moves time without clocking (the CS pulses of the power-down tests) would otherwise be reported as stopping the clock.
    pub clock_stop: bool,
    /// The optional functions this die supports (MR21 OP[3:0], read-only, Table 107 note 4: "refer to vendor's data sheet", so a choice defined here):
    /// bit 0 write data copy, bit 1 read data copy, bit 2 write X, bit 3 ODTD-CS. 0 = none (default).
    pub optional_functions: u8,
    /// MR0 OP[2] (enhanced WCK always on supported, Table 59 / §7.2.1.8): the die accepts CAS(WCKSUS) and the always-on WCK modes (defined here, off by default).
    pub wck_always_on_support: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            check: CheckMode::Report,
            uninit: Uninit::X,
            init_div: 1,
            rfm: None,
            refresh_code: 0b01001,
            clock_stop: false,
            optional_functions: 0,
            wck_always_on_support: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    pub kind: Kind,
    pub width: Width,
    pub density_gb: u32,
    /// Clock period in ps (any integer; the device times WCK from the edges it observes, not from a derived period).
    pub tck_ps: u64,
    /// Speed grade: the highest data rate the device is allowed to run at (Tables 12/13): 5500/6400 (LPDDR5), 7500/8533 (LPDDR5X).
    pub grade_mbps: u32,
    pub options: Options,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConfigError {
    Density(u32),
    Tck(u64),
    Grade(u32),
}

impl Config {
    pub fn new(kind: Kind, width: Width, density_gb: u32, tck_ps: u64, grade_mbps: u32) -> Result<Config, ConfigError> {
        if ![2, 3, 4, 6, 8, 12, 16, 24, 32].contains(&density_gb) {
            return Err(ConfigError::Density(density_gb));
        }
        if !(900..=200_000).contains(&tck_ps) {
            return Err(ConfigError::Tck(tck_ps));
        }
        let ok = match kind {
            Kind::L5 => [5500, 6400].contains(&grade_mbps),
            Kind::L5X => [7500, 8533].contains(&grade_mbps),
        };
        if !ok {
            return Err(ConfigError::Grade(grade_mbps));
        }
        Ok(Config { kind, width, density_gb, tck_ps, grade_mbps, options: Options::default() })
    }
    pub fn with_options(mut self, o: Options) -> Config {
        self.options = o;
        self
    }
}

/// The operating mode that selects timing rows (decoded from the active FSP's mode registers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pub org: Org,
    /// 2 (2:1) or 4 (4:1).
    pub ckr: u8,
    /// MR19 OP[1:0]: 0 off, 1 DVFSC, 2 enhanced DVFSC.
    pub dvfsc: u8,
    pub wecc: bool,
    pub recc: bool,
}

impl Mode {
    pub fn cfg_key(&self, kind: Kind, width: Width) -> String {
        let k = if kind == Kind::L5 { "L5" } else { "L5X" };
        let w = if width == Width::X16 { "x16" } else { "x8" };
        let m = match (self.dvfsc, self.wecc) {
            (1, _) => "dvfsc",
            (2, _) => "edvfsc",
            (_, true) => "wecc",
            _ => "base",
        };
        format!("{k}.{}.{w}.{m}", self.org.key())
    }
}

/// Data rate in Mbps for a clock period and CKR (2 x WCK frequency).
pub fn rate_mbps(tck_ps: u64, ckr: u8) -> u32 {
    (2 * ckr as u64 * 1_000_000 / tck_ps) as u32
}

/// `RU(ps / tck)`.
pub fn ru(ps: i64, tck: u64) -> u64 {
    if ps <= 0 { 0 } else { (ps as u64).div_ceil(tck) }
}

fn lim_nck(l: &Lim, tck: u64) -> u64 {
    match l.kind {
        0 => ru(l.ps, tck).max(l.nck as u64),
        1 => ru(l.ps, tck),
        _ => l.nck as u64,
    }
}

/// Resolved limits in nCK, keyed by the `timing.toml` parameter name.
#[derive(Clone, Debug, Default)]
pub struct Timings {
    pub tck_ps: u64,
    map: HashMap<&'static str, u64>,
    /// Max limits (nCK).
    maxmap: HashMap<&'static str, u64>,
    pub cfg_key: String,
}

impl Timings {
    /// Resolve all limits for `cfg` in `mode`. `Err` when the combination has no printed table (reported as MR_combination).
    pub fn resolve(cfg: &Config, mode: &Mode) -> Result<Timings, String> {
        let tck = cfg.tck_ps;
        let key = mode.cfg_key(cfg.kind, cfg.width);
        let row = generated::CORE.iter().find(|(c, _)| *c == key).ok_or_else(|| format!("no core timing table for {key}"))?;
        let mut t = Timings { tck_ps: tck, cfg_key: key, ..Default::default() };
        for (n, l) in row.1 {
            t.map.insert(n, lim_nck(l, tck));
        }
        // refresh (per density; enhanced DVFSC rows when MR19 OP[1:0] = 10B)
        let edv = mode.dvfsc == 2;
        for pass_edv in [false, true] {
            if pass_edv && !edv {
                break;
            }
            for (g, n, ps) in generated::REFRESH {
                if *g != cfg.density_gb || n.ends_with("(edvfsc)") != pass_edv {
                    continue;
                }
                let name: &'static str = match n.trim_end_matches("(edvfsc)") {
                    "tRFCab" => "tRFCab",
                    "tRFCpb" => "tRFCpb",
                    "tpbR2pbR" => "tpbR2pbR",
                    "tRFMab" => "tRFMab",
                    "tRFMpb" => "tRFMpb",
                    _ => continue,
                };
                t.map.insert(name, ru(*ps, tck));
            }
        }
        t.map.insert("tpbR2act", ru(if mode.org == Org::B8 { 10_000 } else { 7_500 }, tck));
        for (n, l) in generated::MISC {
            t.map.insert(n, lim_nck(l, tck));
        }
        for (n, l) in generated::MISC_MAX {
            t.maxmap.insert(n, lim_nck(l, tck));
        }
        // expressions
        let rfcab = t.map.get("tRFCab").copied().unwrap_or(0);
        let txp = t.map["tXP"];
        t.map.insert("tXSR", rfcab + ru(7_500, tck).max(2));
        t.map.insert("tCKSSR", 2 + txp);
        t.map.insert("tCSPD", ru(10_000 + tck as i64, tck));
        t.map.insert("tPDN", ru(10_000 + tck as i64, tck));
        t.map.insert("tMRRI", t.map.get("tRCD").copied().unwrap_or(0) + 2);
        t.map.insert("tMRR", if mode.ckr == 4 { 4 } else { 8 });
        t.map.insert("tESPD", 2.max(ru(1_750, tck)));
        t.map.insert("tFC_Short", ru(200_000 + tck as i64 / 2, tck));
        t.map.insert("tFC_Long", ru(250_000 + tck as i64 / 2, tck));
        t.map.insert("tMRW_L", ru(250_000 + tck as i64 / 2, tck));
        t.map.insert("tCACD", ru(20_000, tck));
        // tRBTP: Table 381 / 396 (7.5 ns), Tables 391 / 402 / 404 (8.5 ns with DVFSC / enhanced DVFSC)
        let ns = if mode.dvfsc != 0 { 8_500 } else { 7_500 };
        let n = mode.ckr as u64;
        t.map.insert("tRBTP", ru(ns, tck).max(n) - n);
        // tWCK2DQO(max): Table 462 (LF 1900 ps up to 3200 Mbps, HF 1600 ps)
        t.map.insert("tWCK2DQO_LF", ru(1_900, tck));
        t.map.insert("tWCK2DQO_HF", ru(1_600, tck));
        Ok(t)
    }

    /// The resolved min limit in nCK (0 when the row does not apply to this configuration). Applies the mutation hook.
    pub fn nck(&self, name: &str) -> u64 {
        let v = self.map.get(name).copied().unwrap_or(0) as i64 + param_delta(name);
        v.max(0) as u64
    }
    /// The pristine value (the test oracle).
    pub fn pristine(&self, name: &str) -> u64 {
        self.map.get(name).copied().unwrap_or(0)
    }
    pub fn has(&self, name: &str) -> bool {
        self.map.contains_key(name)
    }
    pub fn max_nck(&self, name: &str) -> u64 {
        self.maxmap.get(name).copied().unwrap_or(0)
    }
    pub fn names(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.map.keys().copied().collect();
        v.sort_unstable();
        v
    }
}

/// Effective burst length figures (nCK) of Table 339: (BL/n, BL/n_min, BL/n_max).
pub fn bl_n(org: Org, ckr: u8, bl32: bool, same_bg: bool) -> (u64, u64, u64) {
    match (org, ckr) {
        (Org::B16, 2) => if bl32 { (8, 8, 8) } else { (4, 4, 4) },
        (Org::B16, _) => if bl32 { (4, 4, 4) } else { (2, 2, 2) },
        (Org::B8, 2) => (8, 8, 8),
        (Org::B8, _) => (4, 4, 4),
        (Org::Bg, _) => match (bl32, same_bg) {
            (false, true) => (4, 2, 4),
            (false, false) => (2, 2, 4),
            (true, true) => (8, 6, 8),
            (true, false) => (2, 6, 8),
        },
    }
}

#[cfg(feature = "mutation")]
fn param_delta(name: &str) -> i64 {
    crate::mutation::param_delta(name)
}
#[cfg(not(feature = "mutation"))]
#[inline(always)]
fn param_delta(_name: &str) -> i64 {
    0
}
