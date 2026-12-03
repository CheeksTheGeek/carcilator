// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every `timing.toml` row of the configuration's grade (JESD79F Tables 11 / 12) and the speed-bin fields (tRCD, tRP, tRC, tRAS,
//! tRAS max, tRRD, tWR, the tCK matrix per CL) in ps and nCK. The round-up is `tnPARAM = RU{tPARAM / tCK}`, exact integer arithmetic on the tCK in ps
//! supplied by the user. Formula rows (tDAL) are evaluated with [`Timings::eval`].

use crate::config::Config;
use crate::generated::{CL_CELLS, SPEED_BINS, TIMING_ROWS};
use crate::spec::{Formula, Lim, SpeedBin, Unit, Variant};
use std::collections::HashMap;

/// Round-up of a time to clocks. Non-positive times give 0.
pub fn nck_ceil(ps: i64, tck_ps: i64) -> i64 {
    if ps <= 0 { 0 } else { (ps + tck_ps - 1) / tck_ps }
}

/// A resolved time limit: clocks (for command spacing) and the exact time in ps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Time {
    pub nck: i64,
    pub ps: i64,
}

impl Time {
    pub fn from_ps(ps: i64, tck: i64) -> Time {
        Time { nck: nck_ceil(ps, tck), ps }
    }
    pub fn from_nck(nck: i64, tck: i64) -> Time {
        Time { nck, ps: nck * tck }
    }
}

/// The mode-register terms of the latencies: CL in half clocks (4 = 2, 5 = 2.5, 6 = 3) and the burst length. WL is one clock (Table 11 tDQSS).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    pub cl_x2: i64,
    pub bl: i64,
}

impl Default for Latency {
    fn default() -> Self {
        Latency { cl_x2: 5, bl: 4 }
    }
}

impl Latency {
    /// Read latency in half clocks.
    pub fn rl_x2(&self) -> i64 {
        self.cl_x2
    }
    /// Read latency in whole clocks (rounded up).
    pub fn rl(&self) -> i64 {
        (self.cl_x2 + 1) / 2
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub unit: Unit,
    pub min: Lim,
    pub max: Lim,
}

/// The resolved timings of one configuration.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck: i64,
    grade: usize,
    params: HashMap<&'static str, Param>,
    /// Speed-bin fields in ps.
    pub trcd_ps: i64,
    pub trp_ps: i64,
    pub trc_ps: i64,
    pub tras_ps: i64,
    pub tras_max_ps: i64,
    pub trrd_ps: i64,
    pub twr_ps: i64,
    pub trfc_ps: i64,
    pub trefi_ps: i64,
    /// Allowed period excursion around tCK, ps: [bin minimum tCK, 12000 ps] (defined here; the per-CL band is checked at the MRS).
    pub jit: (i64, i64),
    /// The active `DDR1_MUTATE` offset of the checker's copy (the pristine copy has none).
    tmut: Option<TMut>,
}

#[derive(Clone, Debug)]
struct TMut {
    name: String,
    max: bool,
    nck: i64,
    ps: i64,
    micro: i64,
}

pub fn find_bin(name: &str) -> Option<&'static SpeedBin> {
    SPEED_BINS.iter().find(|b| b.name == name)
}

/// The smallest tCK a bin specifies (its nominal data rate), ps.
pub fn bin_min_tck(bin: &str) -> Option<i64> {
    CL_CELLS.iter().filter(|c| c.bin == bin && !c.optional).map(|c| c.tck_min_ps).min()
}

/// The largest tCK any non-optional cell of the bin allows, ps.
pub fn bin_max_tck(bin: &str) -> Option<i64> {
    CL_CELLS.iter().filter(|c| c.bin == bin && !c.optional).map(|c| c.tck_max_ps).max()
}

/// tCK is an operating point of the bin: between the bin's smallest specified tCK and its largest maximum (a slower clock is a lower functional
/// frequency; the bin's AC column stays).
pub fn clock_in_bin(cfg: &Config) -> bool {
    match (bin_min_tck(cfg.bin), bin_max_tck(cfg.bin)) {
        (Some(lo), Some(hi)) => (cfg.tck_ps as i64) >= lo && (cfg.tck_ps as i64) <= hi,
        _ => false,
    }
}

/// CL (in half clocks) is legal for the bin at this tCK: its Table 11 / 12 cell lists tCK min / max around tCK. An optional cell is accepted in the
/// band of the bin's own cells (defined here).
pub fn cl_legal(bin: &str, cl_x2: u32, tck_ps: i64) -> bool {
    CL_CELLS.iter().any(|c| c.bin == bin && c.cl_x2 == cl_x2 && tck_ps >= c.tck_min_ps && tck_ps <= c.tck_max_ps)
}

impl Timings {
    /// The pristine timings of a configuration.
    pub fn resolve(cfg: &Config) -> Timings {
        Timings::build(cfg, false)
    }

    /// The timings the checker uses: like [`Timings::resolve`] plus the active `DDR1_MUTATE` offset (crate::mutation).
    pub fn resolve_checker(cfg: &Config) -> Timings {
        Timings::build(cfg, true)
    }

    fn build(cfg: &Config, mutate: bool) -> Timings {
        let tck = cfg.tck_ps as i64;
        let bin = find_bin(cfg.bin).expect("config holds a known bin");
        let mut params: HashMap<&'static str, Param> = HashMap::new();
        let mut trfc_ps = 0;
        let mut trefi_ps = 0;
        for r in TIMING_ROWS.iter().filter(|r| r.grade == cfg.grade) {
            if let Variant::Density(mb) = r.variant
                && mb != cfg.density.mb()
            {
                continue;
            }
            params.insert(r.name, Param { unit: r.unit, min: r.min, max: r.max });
            if r.name == "tRFC(min)" {
                trfc_ps = lim_ps(r.min, r.unit);
            }
            if r.name == "tREFI" {
                trefi_ps = lim_ps(r.max, r.unit);
            }
        }
        let jit = (bin_min_tck(cfg.bin).unwrap() - tck, bin_max_tck(cfg.bin).unwrap() - tck);
        let mut t = Timings {
            tck,
            grade: cfg.grade,
            params,
            trcd_ps: bin.trcd_ps,
            trp_ps: bin.trp_ps,
            trc_ps: bin.trc_ps,
            tras_ps: bin.tras_ps,
            tras_max_ps: bin.tras_max_ps,
            trrd_ps: bin.trrd_ps,
            twr_ps: bin.twr_ps,
            trfc_ps,
            trefi_ps,
            jit,
            tmut: None,
        };
        if mutate {
            t.apply_mutation();
        }
        t
    }

    fn apply_mutation(&mut self) {
        let Some(s) = crate::mutation::spec() else { return };
        if s.kind != "param" && s.kind != "paramk" {
            return;
        }
        let tck = self.tck;
        let (nck, ps, micro) = if s.kind == "paramk" { (s.delta, s.delta * tck, s.delta * 1_000_000) } else { (s.delta.signum(), s.delta, s.delta.signum() * ((s.delta.abs() * 1_000_000 + tck - 1) / tck)) };
        match s.name.as_str() {
            "tRCD" => self.trcd_ps += nck * tck,
            "tRP" => self.trp_ps += nck * tck,
            "tRC" => self.trc_ps += nck * tck,
            "tRAS" => self.tras_ps += nck * tck,
            "tRAS(max)" => self.tras_max_ps += nck * tck,
            "tRRD" => self.trrd_ps += nck * tck,
            "tWR" => self.twr_ps += nck * tck,
            "tRFC(min)" => self.trfc_ps += nck * tck,
            "tCK(abs)" => {
                if s.max {
                    self.jit.1 += ps
                } else {
                    self.jit.0 += ps
                }
            }
            n => {
                self.tmut = Some(TMut { name: n.to_string(), max: s.max, nck, ps, micro });
                return;
            }
        }
        crate::mutation::hit();
    }

    fn mutate_time(&self, name: &str, max: bool, t: &mut Time) {
        if let Some(m) = &self.tmut
            && m.name == name
            && m.max == max
        {
            t.nck += m.nck;
            t.ps += m.ps;
            crate::mutation::hit();
        }
    }

    pub fn grade(&self) -> usize {
        self.grade
    }
    pub fn param(&self, name: &str) -> Option<&Param> {
        self.params.get(name)
    }

    /// The minimum of a row as a time (a Ps / Ns / Us row: ps and RU nCK; an nCK row: whole clocks; a tCK row: the fraction of tCK rounded up).
    /// Formula rows need [`Timings::eval`].
    pub fn t(&self, name: &str) -> Time {
        self.try_t(name).unwrap_or_else(|| panic!("ddr1: no resolved min for {name}"))
    }
    pub fn try_t(&self, name: &str) -> Option<Time> {
        let p = self.param_or_core(name)?;
        let mut t = self.lim_time(p.0, p.1)?;
        self.mutate_time(name, false, &mut t);
        Some(t)
    }
    pub fn tmax(&self, name: &str) -> Option<Time> {
        let p = self.param_or_core(name)?;
        let mut t = self.lim_time(p.2, p.1)?;
        self.mutate_time(name, true, &mut t);
        Some(t)
    }

    fn param_or_core(&self, name: &str) -> Option<(Lim, Unit, Lim)> {
        let ps = |v: i64| (Lim::Value(v * 1000), Unit::Ps, Lim::Absent);
        match name {
            "tRCD" | "tRAP" => Some(ps(self.trcd_ps)),
            "tRP" => Some(ps(self.trp_ps)),
            "tRC" => Some(ps(self.trc_ps)),
            "tRAS" => Some(ps(self.tras_ps)),
            "tRAS(max)" => Some((Lim::Absent, Unit::Ps, Lim::Value(self.tras_max_ps * 1000))),
            "tRRD" => Some(ps(self.trrd_ps)),
            "tWR" => Some(ps(self.twr_ps)),
            "tRFC" => Some(ps(self.trfc_ps)),
            _ => self.params.get(name).map(|p| (p.min, p.unit, p.max)),
        }
    }

    fn lim_time(&self, l: Lim, unit: Unit) -> Option<Time> {
        match l {
            Lim::Absent => None,
            Lim::Value(v) => Some(match unit {
                Unit::Nck => Time::from_nck(v / 1000, self.tck),
                Unit::Ps => Time::from_ps(v / 1000, self.tck),
                Unit::Ns => Time::from_ps(v, self.tck),
                Unit::Us => Time::from_ps(v * 1000, self.tck),
                // tCK-relative: ps = round up of v/1000 x tCK
                Unit::Tck => Time::from_ps((v * self.tck + 999) / 1000, self.tck),
            }),
            Lim::Formula(f) => Some(self.formula_time(f)),
        }
    }

    /// A tCK-relative row in millionths of tCK (min, max).
    pub fn frac(&self, name: &str) -> (Option<i64>, Option<i64>) {
        let p = self.params.get(name).unwrap_or_else(|| panic!("ddr1: no row {name}"));
        let f = |l: Lim| match l {
            Lim::Value(v) => Some(v * 1000),
            _ => None,
        };
        let (mut lo, mut hi) = (f(p.min), f(p.max));
        if let Some(m) = &self.tmut
            && m.name == name
        {
            if m.max && hi.is_some() {
                hi = hi.map(|x| x + m.micro);
                crate::mutation::hit();
            } else if !m.max && lo.is_some() {
                lo = lo.map(|x| x + m.micro);
                crate::mutation::hit();
            }
        }
        (lo, hi)
    }

    /// The base value of a ps row (tIS, tIH, tDS, tDH ...).
    pub fn ps(&self, name: &str) -> i64 {
        self.t(name).ps
    }

    fn formula_time(&self, f: Formula) -> Time {
        let tck = self.tck;
        match f {
            // tDAL = (tWR / tCK) + (tRP / tCK), each rounded up (note 27)
            Formula::Tdal => Time::from_nck(nck_ceil(self.twr_ps, tck) + nck_ceil(self.trp_ps, tck), tck),
        }
    }

    /// Evaluate a formula row's minimum (tDAL).
    pub fn eval(&self, name: &str) -> Time {
        let p = self.params.get(name).unwrap_or_else(|| panic!("ddr1: no row {name}"));
        match p.min {
            Lim::Formula(f) => self.formula_time(f),
            Lim::Value(_) => self.t(name),
            Lim::Absent => panic!("ddr1: {name} has no min"),
        }
    }
}

/// A row value in ps (ps, ns, us rows).
pub fn lim_ps(l: Lim, unit: Unit) -> i64 {
    match (l, unit) {
        (Lim::Value(v), Unit::Ps) => v / 1000,
        (Lim::Value(v), Unit::Ns) => v,
        (Lim::Value(v), Unit::Us) => v * 1000,
        _ => 0,
    }
}
