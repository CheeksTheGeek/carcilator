// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every numeric row of the configuration's grade (generated.rs) in ps and nCK with the 13.2 rounding.

use crate::config::Config;
use crate::generated::ROWS;
use crate::spec::{Lim, Row};
use std::collections::HashMap;

/// 13.2 integer form: `trunc((ps * 1000 / tck_ps + 990) / 1000)` (correction 0.01). Non-positive times give 0.
///
/// `tck_x1000` is the clock period in thousandths of a ps. 13.2 says the application tCK is rounded down to 1 ps, but that
/// rounding contradicts the programmable codes of MR13 Table 53 and MR6 Table 38 (e.g. tCCD_L = 5 ns at DDR5-6400 gives 17 nCK
/// with tCK = 312 ps but Table 53 prescribes 16 = 5 ns / 312.5 ps). The model therefore converts with the exact nominal clock
/// 2e9 / rate (defined here) whenever the configured tCK is the grade's tCK(avg)min, and with the configured tCK otherwise.
pub fn nck_13_2(ps: i64, tck_x1000: i64) -> i64 {
    if ps <= 0 {
        return 0;
    }
    ((ps * 1_000_000) / tck_x1000 + 990) / 1000
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Time {
    pub ps: i64,
    pub nck: i64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Pair {
    pub min: Option<Time>,
    pub max: Option<Time>,
    /// min/max printed as a symbolic expression (resolved by the device) or TBD.
    pub min_sym: bool,
    pub max_sym: bool,
    pub excl_max: bool,
}

fn resolve(l: Lim, tck: i64, tckx: i64) -> (Option<Time>, bool) {
    match l {
        Lim::None => (None, false),
        Lim::Nck(n) => (Some(Time { ps: n * tck, nck: n }), false),
        Lim::Ps(p) | Lim::PsExcl(p) => {
            let n = nck_13_2(p, tckx);
            (Some(Time { ps: p, nck: n }), false)
        }
        Lim::Max(n, p) => {
            let k = n.max(nck_13_2(p, tckx));
            (Some(Time { ps: k * tck, nck: k }), false)
        }
        Lim::TckMilli(m) => (Some(Time { ps: m * tck / 1000, nck: (m + 999) / 1000 }), false),
        Lim::Expr(_) | Lim::Tbd => (None, true),
    }
}

#[derive(Clone, Debug)]
pub struct Timings {
    pub tck_ps: i64,
    pub grade: u32,
    map: HashMap<&'static str, Pair>,
    /// tREFI rows (name -> (<=85C, 85-95C)) in ps.
    refi: HashMap<(&'static str, &'static str), (i64, i64)>,
    pub tras_max_refi: i64,
}

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let tck = cfg.tck_ps;
        let rd = crate::generated::TCK_MIN_PS[cfg.grade_index()];
        let tckx = if tck == rd { 2_000_000_000 / cfg.grade as i64 } else { tck * 1000 };
        let mut map: HashMap<&'static str, Pair> = HashMap::new();
        let mut refi: HashMap<(&'static str, &'static str), (i64, i64)> = HashMap::new();
        let dens = cfg.rfc_density();
        for r in ROWS.iter().filter(|r: &&Row| r.grade == cfg.grade) {
            if r.bin != '-' && r.bin != cfg.bin {
                continue;
            }
            if r.density != 0 && r.density != dens {
                continue;
            }
            if r.name == "tREFI1" || r.name == "tREFI2" {
                if let Lim::Ps(p) = r.max {
                    let e = refi.entry((r.name, r.mode)).or_insert((0, 0));
                    if e.0 == 0 { e.0 = p } else { e.1 = p }
                }
                continue;
            }
            let (min, ms) = resolve(r.min, tck, tckx);
            let (max, xs) = resolve(r.max, tck, tckx);
            map.insert(
                r.name,
                Pair { min, max, min_sym: ms, max_sym: xs, excl_max: matches!(r.max, Lim::PsExcl(_)) },
            );
        }
        // Rows printed as an equality to another row (Tables 11, 20, 270, 272, 277, 293, 331, 333, 520).
        for (alias, of) in [
            ("tXS", "tRFC1"),
            ("tXPR", "tXS"),
            ("tXS_DLL", "tDLLK"),
            ("tMPC_Delay", "tMRD"),
            ("tVrefCA_Delay", "tMRD"),
            ("tVrefCS_Delay", "tMRD"),
            ("tMPSMX", "tMRD"),
            ("tMRWPDEN", "tMRD"),
            ("tMPCPDEN", "tMRD"),
            ("tPGM_Exit", "tRP"),
            ("tPGMPST_sPPR", "tMRD"),
        ] {
            if let Some(p) = map.get(of).copied() {
                map.insert(alias, Pair { min: p.min, max: None, min_sym: false, max_sym: false, excl_max: false });
            }
        }
        if let (Some(w), Some(r)) = (map.get("tWR").and_then(|p| p.min), map.get("tRTP").and_then(|p| p.min)) {
            let n = w.nck - r.nck;
            map.insert("tWTRA", Pair { min: Some(Time { ps: n * tck, nck: n }), max: None, min_sym: false, max_sym: false, excl_max: false });
        }
        Timings { tck_ps: tck, grade: cfg.grade, map, refi, tras_max_refi: 5 }
    }

    pub fn pair(&self, name: &str) -> Option<&Pair> {
        self.map.get(name)
    }

    /// Resolved min of a row. Panics for a name that has no numeric min in the grade (a programming error caught by the KATs).
    pub fn min(&self, name: &str) -> Time {
        self.map.get(name).and_then(|p| p.min).unwrap_or_else(|| panic!("no numeric min for {name}"))
    }

    pub fn max(&self, name: &str) -> Time {
        self.map.get(name).and_then(|p| p.max).unwrap_or_else(|| panic!("no numeric max for {name}"))
    }

    pub fn has_min(&self, name: &str) -> bool {
        self.map.get(name).is_some_and(|p| p.min.is_some())
    }

    pub fn names(&self) -> impl Iterator<Item = &&'static str> {
        self.map.keys()
    }

    /// tREFI in ps: `mode` "normal" (tREFI1) or "fgr" (tREFI2); `hot` for the 85C..95C row.
    pub fn trefi_ps(&self, fgr: bool, hot: bool) -> i64 {
        let k = if fgr { ("tREFI2", "fgr") } else { ("tREFI1", "normal") };
        let e = self.refi[&k];
        if hot { e.1 } else { e.0 }
    }
}
