// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution (docs/design/gddr6.md G5): every `timing.toml` row for the configured grade and density, converted to ps and to whole clocks
//! (JESD250D §7.23 Table 53 note 6: RU = round up).

use crate::config::Config;
use crate::gen_timing::PARAMS;
use crate::spec::{Param, Unit};
use std::collections::HashMap;

/// A resolved limit: whole clocks (rounded up) and ps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Time {
    pub nck: u32,
    pub ps: u64,
}

/// A resolved row.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub min: Option<Time>,
    pub max: Option<Time>,
    /// MHz rows only: the raw values.
    pub min_mhz: Option<f64>,
    pub max_mhz: Option<f64>,
    pub param: Param,
}

/// All resolved parameters.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck_ps: u32,
    rows: HashMap<&'static str, Row>,
}

fn rank(p: &Param, grade: &str, dens: &str) -> Option<u32> {
    let g = if p.grade == grade { 2 } else if p.grade == "*" { 0 } else { return None };
    let d = if p.density == dens { 1 } else if p.density == "*" { 0 } else { return None };
    Some(g * 2 + d)
}

fn to_ps(v: f64, unit: Unit, tck: f64) -> f64 {
    match unit {
        Unit::Ps => v,
        Unit::Ns => v * 1e3,
        Unit::Us => v * 1e6,
        Unit::Ms => v * 1e9,
        Unit::Tck => v * tck,
        Unit::Ui => v * tck / 8.0,
        Unit::Twck => v * tck / 4.0,
        Unit::Mhz => 1e6 / v,
    }
}

fn mk(ps: f64, tck: u32) -> Time {
    let neg = ps < 0.0;
    let p = ps.abs().round() as u64;
    let n = p.div_ceil(tck as u64) as u32;
    Time { nck: if neg { 0 } else { n }, ps: if neg { 0 } else { p } }
}

impl Timings {
    /// Resolve every row for the configured grade and density.
    pub fn resolve(cfg: &Config) -> Timings {
        Timings::build(cfg, false)
    }

    /// The device checker's view: identical to [`Timings::resolve`] except for the one limit named by `GDDR6_MUTATE` (feature `mutation`).
    pub fn resolve_checker(cfg: &Config) -> Timings {
        Timings::build(cfg, true)
    }

    #[cfg_attr(not(feature = "mutation"), allow(unused_variables))] // `mutate` only selects the mutation hook
    fn build(cfg: &Config, mutate: bool) -> Timings {
        let tck = cfg.tck_ps as f64;
        let mut best: HashMap<&'static str, (u32, &'static Param)> = HashMap::new();
        for p in PARAMS {
            if let Some(r) = rank(p, &cfg.grade, cfg.density.name()) {
                let e = best.entry(p.name).or_insert((r, p));
                if r > e.0 {
                    *e = (r, p);
                }
            }
        }
        let mut rows = HashMap::new();
        for (name, (_, p)) in best {
            let conv = |v: Option<f64>, is_max: bool| {
                v.map(|v| {
                    let ps = to_ps(v, p.unit, tck);
                    #[cfg(feature = "mutation")]
                    let ps = match crate::mutation::spec() {
                        Some(s) if mutate && s.kind == "param" && s.name == name && s.max == is_max => {
                            crate::mutation::hit();
                            ps + s.delta as f64 * tck
                        }
                        _ => ps,
                    };
                    #[cfg(not(feature = "mutation"))]
                    let _ = is_max;
                    mk(ps, cfg.tck_ps)
                })
            };
            let (mut min, mut max) = (conv(p.min, false), conv(p.max, true));
            let (mut min_mhz, mut max_mhz) = (None, None);
            if p.unit == Unit::Mhz {
                min_mhz = p.min;
                max_mhz = p.max;
                min = None;
                max = None;
            }
            rows.insert(name, Row { min, max, min_mhz, max_mhz, param: *p });
        }
        Timings { tck_ps: cfg.tck_ps, rows }
    }

    pub fn row(&self, name: &str) -> Option<&Row> {
        self.rows.get(name)
    }

    /// The minimum of `name` (panics when the row has none: a programming error).
    pub fn t(&self, name: &str) -> Time {
        self.rows.get(name).and_then(|r| r.min).unwrap_or_else(|| panic!("gddr6: no minimum for timing row `{name}`"))
    }

    pub fn max(&self, name: &str) -> Time {
        self.rows.get(name).and_then(|r| r.max).unwrap_or_else(|| panic!("gddr6: no maximum for timing row `{name}`"))
    }

    pub fn nck(&self, name: &str) -> u32 {
        self.t(name).nck
    }

    pub fn ps(&self, name: &str) -> u64 {
        self.t(name).ps
    }

    /// A frequency row's maximum in MHz (fCKBG, fCKPIN, ...).
    pub fn fmax_mhz(&self, name: &str) -> f64 {
        self.rows.get(name).and_then(|r| r.max_mhz).unwrap_or_else(|| panic!("gddr6: no frequency maximum for `{name}`"))
    }

    pub fn names(&self) -> impl Iterator<Item = &&'static str> {
        self.rows.keys()
    }

    /// RU(ps / tCK) for an arbitrary duration.
    pub fn ru(&self, ps: u64) -> u32 {
        ps.div_ceil(self.tck_ps as u64) as u32
    }
}
