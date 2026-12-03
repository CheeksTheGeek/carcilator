// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every `timing.toml` row of the configuration's grade (JESD79-2F §6 Tables 40, 42, 43) and the speed-bin core timings
//! (Table 41) in ps and nCK. The round-up is `tnPARAM = RU{tPARAM / tCK}` (Table 43 note 33 / Figure 15 note 2), exact integer arithmetic on the
//! tCK in ps supplied by the user.
//!
//! Rows whose value needs the mode registers (WR, AL: tDAL, tXARDS) stay [`Lim::Formula`] and are evaluated with [`Timings::eval`] against a
//! [`Latency`].

use crate::config::{Config, Width};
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

/// The mode-register terms of the latency formulas (RL = CL + AL, WL = RL - 1, §3.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    pub cl: i64,
    pub al: i64,
    pub wr: i64,
    pub bl: i64,
}

impl Default for Latency {
    fn default() -> Self {
        Latency { cl: 3, al: 0, wr: 3, bl: 4 }
    }
}

impl Latency {
    pub fn rl(&self) -> i64 {
        self.cl + self.al
    }
    /// Write latency WL = RL - 1 (Table 42 / 43 "WL").
    pub fn wl(&self) -> i64 {
        self.rl() - 1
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
    /// Speed-bin core rows in ps.
    pub trcd_ps: i64,
    pub trp_ps: i64,
    pub trc_ps: i64,
    pub tras_ps: i64,
    pub tras_max_ps: i64,
    banks: u32,
    pub trfc_ps: i64,
    pub trefi_ps: i64,
    /// Allowed period excursion around tCK (tJIT(per) for DDR2-667/800, 0 .. (8000 - tCK) for DDR2-400/533), ps.
    pub jit: (i64, i64),
    /// The active `DDR2_MUTATE` offset of the checker's copy (the pristine copy has none).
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

/// tCK is an operating point of the bin: between the bin's smallest specified tCK and the 8000 ps maximum (any slower clock is functional,
/// the bin's AC column stays; Table 41 note 4).
pub fn clock_in_bin(cfg: &Config) -> bool {
    bin_min_tck(cfg.bin).is_some_and(|m| (cfg.tck_ps as i64) >= m && cfg.tck_ps <= 8000)
}

/// CL is legal for the bin at this tCK: its Table 41 cell lists a tCK minimum at or below tCK, an Optional cell at or above the bin's smallest
/// specified tCK (defined here), and CL 2..=6 only.
pub fn cl_legal(bin: &str, cl: u32, tck_ps: i64) -> bool {
    let Some(c) = CL_CELLS.iter().find(|c| c.bin == bin && c.cl == cl) else { return false };
    let lo = if c.optional { bin_min_tck(bin).unwrap_or(0) } else { c.tck_min_ps };
    tck_ps >= lo && tck_ps <= 8000
}

impl Timings {
    /// The pristine timings of a configuration.
    pub fn resolve(cfg: &Config) -> Timings {
        Timings::build(cfg, false)
    }

    /// The timings the checker uses: like [`Timings::resolve`] plus the active `DDR2_MUTATE` offset (crate::mutation).
    pub fn resolve_checker(cfg: &Config) -> Timings {
        Timings::build(cfg, true)
    }

    fn build(cfg: &Config, mutate: bool) -> Timings {
        let tck = cfg.tck_ps as i64;
        let geo = cfg.geometry();
        let bin = find_bin(cfg.bin).expect("config holds a known bin");
        let mut params: HashMap<&'static str, Param> = HashMap::new();
        let mut trfc_ps = 0;
        let mut trefi_ps = 0;
        for r in TIMING_ROWS.iter().filter(|r| r.grade == cfg.grade) {
            match r.variant {
                Variant::Page(kb) if kb != geo.page_kb => continue,
                Variant::Density(mb) if mb != cfg.density.mb() => continue,
                Variant::Temp { hot } if hot != cfg.options.hot => continue,
                _ => {}
            }
            params.insert(r.name, Param { unit: r.unit, min: r.min, max: r.max });
            if r.name == "tRFC(min)" {
                trfc_ps = lim_ps(r.min, r.unit);
            }
            if r.name == "tREFI" {
                trefi_ps = lim_ps(r.max, r.unit);
            }
        }
        let jit = if cfg.grade >= 2 {
            let p = params["tJIT(per)"];
            (lim_ps(p.min, p.unit), lim_ps(p.max, p.unit))
        } else {
            let p = params["tCK"];
            (lim_ps(p.min, p.unit) - tck, lim_ps(p.max, p.unit) - tck)
        };
        let mut t = Timings {
            tck,
            grade: cfg.grade,
            params,
            trcd_ps: bin.trcd_ps,
            trp_ps: bin.trp_ps,
            trc_ps: bin.trc_ps,
            tras_ps: bin.tras_ps,
            tras_max_ps: lim_ps(
                TIMING_ROWS.iter().find(|r| r.name == "tRAS(max)" && r.grade == cfg.grade).unwrap().max,
                Unit::Ns,
            ),
            banks: geo.banks,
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
        let (nck, ps, micro) = if s.kind == "paramk" {
            (s.delta, s.delta * tck, s.delta * 1_000_000)
        } else {
            (s.delta.signum(), s.delta, s.delta.signum() * ((s.delta.abs() * 1_000_000 + tck - 1) / tck))
        };
        match s.name.as_str() {
            "tRCD" => self.trcd_ps += nck * tck,
            "tRP" => self.trp_ps += nck * tck,
            "tRC" => self.trc_ps += nck * tck,
            "tRAS" => self.tras_ps += nck * tck,
            "tRAS(max)" => self.tras_max_ps += nck * tck,
            "tRFC(min)" => self.trfc_ps += nck * tck,
            "tJIT(per)" => {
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
        self.try_t(name).unwrap_or_else(|| panic!("ddr2: no resolved min for {name}"))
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
            "tRCD" => Some(ps(self.trcd_ps)),
            "tRP" => Some(ps(self.trp_ps)),
            "tRC" => Some(ps(self.trc_ps)),
            "tRAS" => Some(ps(self.tras_ps)),
            "tRAS(max)" => Some((Lim::Absent, Unit::Ps, Lim::Value(self.tras_max_ps * 1000))),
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
            Lim::Formula(f) => self.formula_time(f, &Latency::default()),
        }
    }

    /// A tCK-relative row in millionths of tCK (min, max).
    pub fn frac(&self, name: &str) -> (Option<i64>, Option<i64>) {
        let p = self.params.get(name).unwrap_or_else(|| panic!("ddr2: no row {name}"));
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

    /// A row printed in nCK with a half clock (tAOFD = 2.5 nCK) in half cycles.
    pub fn half_cycles(&self, name: &str) -> i64 {
        match self.params.get(name).map(|p| p.min) {
            Some(Lim::Value(v)) => {
                let mut h = v * 2 / 1000;
                if let Some(m) = &self.tmut
                    && m.name == name
                    && !m.max
                {
                    h += 2 * m.nck;
                    crate::mutation::hit();
                }
                h
            }
            _ => panic!("ddr2: no nCK row {name}"),
        }
    }

    /// The base value of a ps row (tIS, tIH, tDS, tDH ...).
    pub fn ps(&self, name: &str) -> i64 {
        self.t(name).ps
    }

    fn tac(&self) -> (i64, i64) {
        let p = &self.params["tAC"];
        (lim_ps(p.min, p.unit), lim_ps(p.max, p.unit))
    }

    fn formula_time(&self, f: Formula, lat: &Latency) -> Option<Time> {
        let tck = self.tck;
        let (amin, amax) = self.tac();
        Some(match f {
            Formula::Tdal => Time::from_nck(lat.wr + nck_ceil(self.trp_ps, tck), tck),
            Formula::TrfcPlus10ns => Time::from_ps(self.trfc_ps + 10_000, tck),
            Formula::NMinusAl(n) => Time::from_nck((n as i64 - lat.al).max(0), tck),
            Formula::TDelay => Time::from_ps(self.ps("tIS(base)") + tck + self.ps("tIH(base)"), tck),
            Formula::TacMin => Time { nck: 0, ps: amin },
            Formula::TacMax => Time { nck: 0, ps: amax },
            Formula::TacMaxPlus(x) => Time { nck: 0, ps: amax + x },
            Formula::TacMinPlus(x) => Time { nck: 0, ps: amin + x },
            Formula::TwoTacMin => Time { nck: 0, ps: 2 * amin },
            Formula::TckMulTacMaxPlus { tck_x2, plus } => Time { nck: 0, ps: tck_x2 * tck / 2 + amax + plus },
        })
    }

    /// Evaluate a formula row's minimum against the mode registers (tDAL, tXARDS).
    pub fn eval(&self, name: &str, lat: &Latency) -> Time {
        let p = self.params.get(name).unwrap_or_else(|| panic!("ddr2: no row {name}"));
        match p.min {
            Lim::Formula(f) => self.formula_time(f, lat).unwrap(),
            Lim::Value(_) => self.t(name),
            Lim::Absent => panic!("ddr2: {name} has no min"),
        }
    }

    /// tRP of a PRECHARGE ALL: tRP + 1 tCK for an 8-bank device (Table 41 note 1), tRP for a 4-bank device.
    pub fn trpa_ps(&self) -> i64 {
        self.trp_ps + if self.banks == 8 { self.tck } else { 0 }
    }
    pub fn nrpa(&self) -> i64 {
        nck_ceil(self.trpa_ps(), self.tck)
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

/// Is the (width) x16 lane layout needed: helper used by the data path.
pub fn lanes(w: Width) -> usize {
    w.lanes()
}
