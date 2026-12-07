// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every `timing.toml` row of the configuration's data-rate column (JESD326-4A Tables 5-8, 53, 58-95, 133, 144) as a
//! [`Limit`]: a time in ps and a count of clock edges, BOTH of which must elapse (docs/design/lpddr4x-nvm.md LD4; Table 95 note 1:
//! "Delay time has to satisfy both analog time(ns) and clock count(nCK)"). There is no rounding algorithm in this standard; `RU(.)`
//! is a ceiling.

use crate::config::{Config, ReadProto};
use crate::generated::TIMING_ROWS;
use crate::spec::{Formula, Lim, Msv, TimingRow, Unit, Variant};
use std::collections::HashMap;

/// A resolved limit: `ps` picoseconds AND `nck` clock edges must both have elapsed (0 = that arm is absent).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limit {
    pub ps: i64,
    pub nck: i64,
}

impl Limit {
    pub const fn new(ps: i64, nck: i64) -> Limit {
        Limit { ps, nck }
    }
    /// Both arms satisfied.
    pub fn met(&self, elapsed_ps: i64, elapsed_nck: i64) -> bool {
        elapsed_ps >= self.ps && elapsed_nck >= self.nck
    }
    pub fn plus(self, o: Limit) -> Limit {
        Limit { ps: self.ps + o.ps, nck: self.nck + o.nck }
    }
}

/// A parameter after resolution.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub variant: Variant,
    pub min: Option<Resolved>,
    pub max: Option<Resolved>,
    pub unit: Unit,
    pub src: &'static str,
}

/// One cell: a limit, a fraction of tCK / of the SPI clock (thousandths), or a symbolic formula evaluated with [`Ctx`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resolved {
    Limit(Limit),
    /// Thousandths of tCK (UI rows: of tCK/2; PctTck rows: thousandths of a percent of tCK).
    Frac(i64),
    Expr(Formula),
}

impl Resolved {
    pub fn limit(&self) -> Option<Limit> {
        match self {
            Resolved::Limit(l) => Some(*l),
            _ => None,
        }
    }
}

/// Run-time values a formula needs.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub rl: i64,
    pub bl: i64,
    pub tck_ps: i64,
    /// Read postamble is 1.5 tCK (MR1 OP7).
    pub rpst15: bool,
}

/// `tDQSCK(max)` of Table 59, ps.
pub const TDQSCK_MAX_PS: i64 = 3500;
/// `tDQSCK(min)` of Table 59, ps.
pub const TDQSCK_MIN_PS: i64 = 1500;

fn ru(num: i64, den: i64) -> i64 {
    if num <= 0 { 0 } else { (num + den - 1) / den }
}

fn time_ps(milli: i64, unit: Unit) -> i64 {
    match unit {
        Unit::Ns => milli,
        Unit::Us => milli * 1_000,
        Unit::Ms => milli * 1_000_000,
        Unit::S => milli * 1_000_000_000,
        Unit::Ps => milli / 1000,
        _ => 0,
    }
}

/// All resolved parameters of a configuration.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck_ps: i64,
    pub rate: u32,
    proto: ReadProto,
    by_name: HashMap<&'static str, Vec<Param>>,
}

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let mut by_name: HashMap<&'static str, Vec<Param>> = HashMap::new();
        for r in TIMING_ROWS.iter().filter(|r| r.rate == cfg.rate) {
            by_name.entry(r.name).or_default().push(Param {
                name: r.name,
                variant: r.variant,
                min: resolve_cell(r, r.min, cfg),
                max: resolve_cell(r, r.max, cfg),
                unit: r.unit,
                src: r.src,
            });
        }
        Timings { tck_ps: cfg.tck_ps as i64, rate: cfg.rate, proto: cfg.proto, by_name }
    }

    fn proto_variant(&self) -> Variant {
        match self.proto {
            ReadProto::Legacy => Variant::Legacy,
            ReadProto::Modified => Variant::Modified,
            ReadProto::ModifiedPre => Variant::ModifiedPre,
            ReadProto::Nvr => Variant::Nvr,
        }
    }

    /// The row `name` of the configured protocol (or its only row); `variant` selects Post05 / Post15 rows explicitly.
    pub fn param_v(&self, name: &str, variant: Option<Variant>) -> Option<&Param> {
        let rows = self.by_name.get(name)?;
        match variant {
            Some(v) => rows.iter().find(|p| p.variant == v),
            None => rows.iter().find(|p| p.variant == self.proto_variant()).or_else(|| rows.iter().find(|p| p.variant == Variant::None)),
        }
    }

    pub fn param(&self, name: &str) -> Option<&Param> {
        self.param_v(name, None)
    }

    pub fn names(&self) -> impl Iterator<Item = &&'static str> {
        self.by_name.keys()
    }

    pub fn rows(&self, name: &str) -> &[Param] {
        self.by_name.get(name).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// The minimum limit of `name` (panics when the row has none: a table bug caught by the KAT).
    pub fn min(&self, name: &str) -> Limit {
        self.try_min(name).unwrap_or_else(|| panic!("timing row {name} has no resolved minimum"))
    }

    pub fn try_min(&self, name: &str) -> Option<Limit> {
        self.param(name)?.min?.limit()
    }

    pub fn max(&self, name: &str) -> Limit {
        self.param(name).and_then(|p| p.max).and_then(|m| m.limit()).unwrap_or_else(|| panic!("timing row {name} has no resolved maximum"))
    }

    /// Evaluate a formula cell (`min` side of the row `name`) with the run-time values.
    pub fn eval(&self, f: Formula, c: &Ctx) -> Limit {
        let txp = self.min("tXP");
        let tck = c.tck_ps;
        match f {
            Formula::BlHalf => Limit::new(0, c.bl / 2),
            Formula::TrcdPlus3 => {
                let r = self.tmrri_base();
                Limit::new(r.ps, r.nck + 3)
            }
            Formula::RuTadrOverTck => Limit::new(0, ru(20_000, tck)),
            Formula::MrrToMrw => Limit::new(0, c.rl + ru(TDQSCK_MAX_PS, tck) + 16 / 2 + 3),
            Formula::Trtrrd => {
                let rd_rpst = if c.rpst15 { 1 } else { 0 };
                Limit::new(0, c.rl + ru(TDQSCK_MAX_PS, tck) + c.bl / 2 + rd_rpst + ru(7_500, tck).max(8))
            }
            Formula::TxpPlusTmrri => {
                let m = self.tmrri_base();
                txp.plus(Limit::new(m.ps, m.nck + 3))
            }
            Formula::RuTodtup => Limit::new(0, ru(20_000, tck)),
            Formula::TwoTckPlusTxp => Limit::new(txp.ps + 2 * tck, txp.nck + 2),
            Formula::RdToCkel1 => Limit::new(c.rl * tck + TDQSCK_MAX_PS + c.bl / 2 * tck + tck, 0),
            Formula::RdToCkel2 => Limit::new(c.rl * tck + TDQSCK_MAX_PS + c.bl / 2 * tck + 2 * tck, 0),
            Formula::DeviceOutput => Limit::default(),
        }
    }

    /// tRCD of the configured protocol as a limit; NVR parts use the 4 nCK of RD-1 -> CAS-2 (Table 53, §4.1.2: "identical timings") for tMRRI (defined here).
    fn tmrri_base(&self) -> Limit {
        match self.param("tRCD").and_then(|p| p.min).and_then(|m| m.limit()) {
            Some(l) => l,
            None => Limit::new(0, 4),
        }
    }
}

fn resolve_cell(r: &TimingRow, l: Lim, cfg: &Config) -> Option<Resolved> {
    Some(match l {
        Lim::Absent => return None,
        Lim::Value(m) => match r.unit {
            Unit::Nck => Resolved::Limit(Limit::new(0, m / 1000)),
            // a whole number of tCK is a count of clock edges (tRCD = 4, tRRD = 6, tINIT4 = 5); fractions (1.8 tCK, 0.43 tCK) stay fractions
            Unit::Tck if m % 1000 == 0 => Resolved::Limit(Limit::new(0, m / 1000)),
            Unit::Tck | Unit::Ui | Unit::PctTck => Resolved::Frac(m),
            Unit::Other => Resolved::Frac(m),
            u => Resolved::Limit(Limit::new(time_ps(m, u), 0)),
        },
        Lim::MaxNckNs { nck, ns_milli } => Resolved::Limit(Limit::new(ns_milli, nck as i64)),
        Lim::MaxNckMsv { nck, msv } => {
            let ps = match msv {
                Msv::Trcd => cfg.msv.trcd_ns as i64 * 1000,
                Msv::Trc => cfg.msv.trc_ns as i64 * 1000,
                Msv::Tspr => cfg.msv.tspr_us as i64 * 1_000_000,
            };
            Resolved::Limit(Limit::new(ps, nck as i64))
        }
        Lim::Pct(m) => Resolved::Frac(m),
        Lim::Expr(f) => Resolved::Expr(f),
    })
}
