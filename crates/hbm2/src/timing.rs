// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution (H6): every parameter of `generated::TIMING_ROWS` for the configuration's speed bin, the application clock and the
//! organisation, with plain round-up (JESD235D §6.3.2.2.1, Table 33 "RU"), plus the user overrides of the defined-here values.

use crate::config::{Config, Variant};
use crate::generated::TIMING_ROWS;
use crate::spec::{L, TimingRow, V};

/// `ceil(ps / tck)` for a non-negative time (0 for non-positive).
pub fn nck_ru(ps: i64, tck: i64) -> i64 {
    if ps <= 0 { 0 } else { (ps + tck - 1) / tck }
}

/// Minimum limit of a fraction of tCK in whole ps: rounds up (a positive test at exactly the limit passes).
pub fn frac_min(ppm: i64, tck: i64) -> i64 {
    -(-ppm * tck).div_euclid(1_000_000)
}

/// Maximum limit of a fraction of tCK in whole ps: rounds down.
pub fn frac_max(ppm: i64, tck: i64) -> i64 {
    (ppm * tck).div_euclid(1_000_000)
}

/// A resolved limit: picoseconds and the clock count at the application clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Val {
    pub ps: i64,
    pub nck: i64,
}

/// The resolved timing table of one configuration.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck: i64,
    pub variant_hbm1: bool,
    rows: Vec<&'static TimingRow>,
    overrides: Vec<(String, i64)>,
    /// density key of the per-density rows (`4Gb`) and the die key (`8Gb-die`).
    ch_key: String,
    die_key: String,
}

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let hbm1 = cfg.variant == Variant::Hbm1;
        let rows: Vec<&TimingRow> = TIMING_ROWS
            .iter()
            .filter(|r| r.bin == cfg.bin && matches!((r.var, hbm1), (V::Both, _) | (V::Hbm1, true) | (V::Hbm2, false)))
            .collect();
        Timings {
            tck: cfg.tck_ps,
            variant_hbm1: hbm1,
            rows,
            overrides: cfg.opts.overrides.clone(),
            ch_key: format!("{}Gb", cfg.org.ch_gb),
            die_key: format!("{}Gb-die", match cfg.org.die_gb { 6 => 8, d => d }),
        }
    }

    fn row(&self, name: &str) -> Option<&'static TimingRow> {
        let key = if name == "tRFC" {
            self.ch_key.as_str()
        } else if name == "tRFCSB" {
            self.die_key.as_str()
        } else {
            ""
        };
        self.rows.iter().copied().find(|r| r.name == name && r.key == key)
    }

    fn lim_val(&self, l: L, is_min: bool) -> Option<Val> {
        let t = self.tck;
        Some(match l {
            L::None | L::Sym(_) => return None,
            L::Ps(p) => Val { ps: p, nck: nck_ru(p, t) },
            L::Nck(n) => Val { ps: n * t, nck: n },
            L::Tck(ppm) => {
                let p = if is_min { frac_min(ppm, t) } else { frac_max(ppm, t) };
                Val { ps: p, nck: nck_ru(p, t) }
            }
            L::MaxNckPs(n, p) => {
                let c = nck_ru(p, t);
                let nck = n.max(c);
                Val { ps: (n * t).max(p), nck }
            }
        })
    }

    fn overridden(&self, name: &str, orig: Option<Val>, was_nck: bool) -> Option<Val> {
        if let Some((_, v)) = self.overrides.iter().find(|(n, _)| n == name) {
            return Some(if was_nck { Val { ps: v * self.tck, nck: *v } } else { Val { ps: *v, nck: nck_ru(*v, self.tck) } });
        }
        orig
    }

    /// The MIN limit of `name` (per-density rows resolved for the organisation); None when the row has no numeric MIN.
    pub fn min(&self, name: &str) -> Option<Val> {
        let r = self.row(name)?;
        self.overridden(name, self.lim_val(r.min, true), matches!(r.min, L::Nck(_)))
    }

    /// The MAX limit of `name`.
    pub fn max(&self, name: &str) -> Option<Val> {
        let r = self.row(name)?;
        self.lim_val(r.max, false)
    }

    /// MIN in clocks; panics when the row is missing (a table/registry bug caught by the catalogue test).
    pub fn ck(&self, name: &str) -> i64 {
        self.min(name).unwrap_or_else(|| panic!("hbm2: timing row `{name}` has no MIN")).nck
    }

    /// MIN in ps.
    pub fn ps(&self, name: &str) -> i64 {
        self.min(name).unwrap_or_else(|| panic!("hbm2: timing row `{name}` has no MIN")).ps
    }

    /// MAX in ps.
    pub fn max_ps(&self, name: &str) -> i64 {
        self.max(name).unwrap_or_else(|| panic!("hbm2: timing row `{name}` has no MAX")).ps
    }

    /// Is the row's value fixed by this model rather than printed in JESD235D?
    pub fn defined_here(&self, name: &str) -> Option<bool> {
        self.row(name).map(|r| r.defined_here)
    }

    /// Every row of this configuration (for the catalogue gate).
    pub fn rows(&self) -> &[&'static TimingRow] {
        &self.rows
    }
}

/// The tREFI scaling of the TEMP[2:0] code (Table 38): refresh interval factor x100 (400 = 4x tREFI ... 25 = 0.25x). Vendor-specific codes: 25.
pub fn temp_factor_x100(code: u8) -> i64 {
    match code & 7 {
        0b000 => 400,
        0b001 => 200,
        0b011 => 100,
        0b010 => 50,
        _ => 25,
    }
}

/// TEMP[2:0] for a temperature in C (trip points defined here, docs/ref/hbm2/features.md).
pub fn temp_code(c: i32) -> u8 {
    match c {
        i32::MIN..=35 => 0b000,
        36..=55 => 0b001,
        56..=85 => 0b011,
        86..=95 => 0b010,
        96..=105 => 0b110,
        _ => 0b111,
    }
}
