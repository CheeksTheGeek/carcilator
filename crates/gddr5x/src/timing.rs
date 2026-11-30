// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every row of `timing.toml` (JESD232A.01 Table 54 and the initialization / training tables) for the
//! configuration's speed bin and density, in ps. Rows printed in ns are rounded UP to whole clocks except the ones in
//! [`EXACT`] (pin setup / hold, initialization waits, ...), which stay exact picoseconds (clause 7.5: "divide by tCK and
//! round up to the next integer"; Table 54 note 40).

use crate::config::Config;
use crate::generated::PARAMS;
use crate::spec::{Entry, Param};
use std::collections::HashMap;

/// A (min, max) pair in ps; `None` = unbounded / not given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Lim {
    pub min: Option<i64>,
    pub max: Option<i64>,
}

/// Parameters kept in exact picoseconds (never rounded to clocks).
pub const EXACT: &[&str] = &[
    "tCK", "tCMDS", "tCMDH", "tAS", "tAH", "tINIT1", "tINIT2", "tATS", "tATH", "tRES", "tABREF", "tREFI", "tWRIDON",
    "tWRIDOFF", "tDIVW", "tWCKQ", "tWCK2CKSYNC", "tWCK2CK", "tWCK2CKPIN", "tWCK2DQI", "tWCK2DQO", "tADR", "tADZ", "tTSEN", "tREF",
];

/// Resolved timing table of one device.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck_ps: i64,
    pub grade: usize,
    pub dens: usize,
    map: HashMap<&'static str, Lim>,
}

fn pick(p: &Param, grade: usize, dens: usize) -> Option<&Entry> {
    let mut best: Option<(&Entry, i32)> = None;
    for e in p.entries {
        let gm = e.grade < 0 || e.grade as usize == grade;
        let dm = e.dens < 0 || e.dens as usize == dens;
        if gm && dm {
            let score = (e.grade >= 0) as i32 + (e.dens >= 0) as i32;
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((e, score));
            }
        }
    }
    best.map(|(e, _)| e)
}

fn round_up(ps: i64, tck: i64) -> i64 {
    if ps <= 0 { 0 } else { (ps + tck - 1) / tck * tck }
}

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let tck = cfg.tck_ps;
        let mut map: HashMap<&'static str, Lim> = HashMap::new();
        for p in PARAMS {
            let Some(e) = pick(p, cfg.grade, cfg.density.idx()) else { continue };
            let conv = |v: Option<i64>| -> Option<i64> {
                v.map(|v| match p.unit {
                    "tCK" => {
                        // millionths of a clock
                        (v * tck + 999_999) / 1_000_000
                    }
                    "ns" | "us" | "ms" => {
                        if EXACT.contains(&p.name) { v } else { round_up(v, tck) }
                    }
                    _ => v,
                })
            };
            let lim = Lim { min: conv(e.min), max: conv(e.max) };
            map.insert(p.name, lim);
        }
        let mut t = Timings { tck_ps: tck, grade: cfg.grade, dens: cfg.density.idx(), map };
        // Parameters given as expressions.
        let refi = t.get("tREFI").max.expect("tREFI");
        for p in PARAMS {
            if let Some(e) = pick(p, cfg.grade, cfg.density.idx())
                && let Some(ex) = e.max_expr
            {
                let m = match ex {
                    "9*tREFI" => 9 * refi,
                    _ => panic!("unknown expression {ex}"),
                };
                t.map.get_mut(p.name).expect("row").max = Some(m);
            }
        }
        // Derived rows (docs/ref/gddr5x/timing.toml, `formula` / `defined` rows without a table value).
        let tref = t.get("tRFC").min.expect("tRFC");
        t.map.insert("tXS", Lim { min: Some(round_up(tref + 10_000, tck)), max: None });
        let dal = t.get("tWR").min.expect("tWR") + t.get("tRP").min.expect("tRP");
        t.map.insert("tDAL", Lim { min: Some(dal), max: None });
        t.map.insert("tREFIPB", Lim { min: None, max: Some(refi / 16) });
        t
    }

    pub fn get(&self, name: &str) -> Lim {
        *self.map.get(name).unwrap_or_else(|| panic!("gddr5x: unknown timing parameter {name}"))
    }
    pub fn min_ps(&self, name: &str) -> i64 {
        self.get(name).min.unwrap_or_else(|| panic!("gddr5x: {name} has no minimum"))
    }
    pub fn max_ps(&self, name: &str) -> i64 {
        self.get(name).max.unwrap_or_else(|| panic!("gddr5x: {name} has no maximum"))
    }
    /// The minimum in whole clocks (rounded up).
    pub fn min_nck(&self, name: &str) -> i64 {
        (self.min_ps(name) + self.tck_ps - 1) / self.tck_ps
    }
    pub fn names(&self) -> impl Iterator<Item = &&'static str> {
        self.map.keys()
    }
}
