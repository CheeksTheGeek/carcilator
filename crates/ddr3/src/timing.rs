// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every `timing.toml` row of the configuration's AC column (JESD79-3F §13 Tables 68/69) and the speed-bin core
//! timings (§12.3) in ps and nCK. The round-up rule is Specific Note e (§13.3 p.179): `tnPARAM = RU{tPARAM / tCK(avg)}`, exact integer arithmetic.
//!
//! Two stages: [`Timings::resolve`] depends on the [`Config`] only; rows whose value needs the mode registers (RL/WL/AL/WR: tDAL, tWRPDEN, ...)
//! stay [`Value::Expr`] and are evaluated with [`Timings::eval`] against a [`Latency`].

use crate::config::Config;
use crate::generated::TIMING_ROWS;
use crate::spec::{Formula, Level, Lim, Unit, Variant};
use std::collections::HashMap;

/// Round-up of a time to clocks (Specific Note e). Non-positive times give 0.
pub fn nck_ceil(ps: i64, tck_ps: i64) -> i64 {
    if ps <= 0 {
        0
    } else {
        (ps + tck_ps - 1) / tck_ps
    }
}

/// A (min, max) pair of a tCK-relative row in millionths of tCK.
pub type Frac = (Option<i64>, Option<i64>);

/// A resolved time limit: clocks (for command spacing) and the exact time in ps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Time {
    pub nck: i64,
    pub ps: i64,
}

impl Time {
    pub fn from_ps(ps: i64, tck: i64) -> Time {
        Time {
            nck: nck_ceil(ps, tck),
            ps,
        }
    }
    pub fn from_nck(nck: i64, tck: i64) -> Time {
        Time { nck, ps: nck * tck }
    }
    /// max(nck nCK, ps): the printed "max(n nCK, x ns)" form.
    pub fn max_of(nck: i64, ps: i64, tck: i64) -> Time {
        let a = Time::from_nck(nck, tck);
        let b = Time::from_ps(ps, tck);
        Time {
            nck: a.nck.max(b.nck),
            ps: a.ps.max(b.ps),
        }
    }
    pub fn plus_nck(self, n: i64, tck: i64) -> Time {
        Time {
            nck: self.nck + n,
            ps: self.ps + n * tck,
        }
    }
}

/// A resolved cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    /// Dash: no limit.
    None,
    Time(Time),
    /// A fraction of tCK(avg), in millionths (exclusive bounds are not used by the AC table).
    Frac(i64),
    /// Needs the mode registers: evaluate with [`Timings::eval`].
    Expr(Formula),
    /// tCK(avg): see the speed-bin cells.
    SpeedBin,
    SeeNote(u16),
}

impl Value {
    pub fn time(&self) -> Option<Time> {
        match self {
            Value::Time(t) => Some(*t),
            _ => None,
        }
    }
    pub fn frac_micro(&self) -> Option<i64> {
        match self {
            Value::Frac(f) => Some(*f),
            _ => None,
        }
    }
}

/// One resolved row.
#[derive(Clone, Debug)]
pub struct Param {
    pub name: &'static str,
    pub min: Value,
    pub max: Value,
    pub unit: Unit,
    pub src: &'static str,
}

/// RL / WL and the terms that enter them (§3.4): no PL and no read-DBI term exist in DDR3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Latency {
    pub cl: i64,
    pub cwl: i64,
    pub al: i64,
    /// Programmed WR (MR0).
    pub wr: i64,
    /// DLL off: RL = AL + CL - 1 (§4.5 Figure 13).
    pub dll_off: bool,
}

impl Latency {
    pub fn rl(&self) -> i64 {
        self.al + self.cl - if self.dll_off { 1 } else { 0 }
    }
    pub fn wl(&self) -> i64 {
        self.al + self.cwl
    }
}

/// The resolved table of one configuration.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck: i64,
    pub params: Vec<Param>,
    index: HashMap<&'static str, usize>,
    /// tJIT(per) (min, max) in ps.
    pub jit: (i64, i64),
    pub trfc: Time,
    pub trefi: Time,
}

/// Rows that exist once per setup/hold reference level: the chosen level's row is stored under the short name.
const LEVEL_PREF: [(&str, &str, &[Level]); 4] = [
    (
        "tIS(base)",
        "tIS",
        &[Level::AC175, Level::AC135, Level::AC150, Level::AC125],
    ),
    ("tIH(base)", "tIH", &[Level::DC100]),
    (
        "tDS(base)",
        "tDS",
        &[Level::AC175, Level::AC150, Level::AC135],
    ),
    ("tDH(base)", "tDH", &[Level::DC100]),
];

impl Timings {
    pub fn resolve(cfg: &Config) -> Timings {
        let mut t = Self::resolve_inner(cfg, None);
        t.apply_standard(cfg);
        t
    }

    /// The setup / hold base values of an addendum (DDR3L, DDR3U) replace those of JESD79-3F; the base specification is left untouched.
    fn apply_standard(&mut self, cfg: &Config) {
        let std = cfg.options.standard;
        if std == crate::addenda::Standard::Jesd79_3F {
            return;
        }
        for (long, short) in [("tIS(base)", "tIS"), ("tIH(base)", "tIH"), ("tDS(base)", "tDS"), ("tDH(base)", "tDH")] {
            if let Some((ps, row)) = crate::addenda::base_value_ps(std, long, cfg.grade)
                && let Some(&i) = self.index.get(short)
            {
                let p = &mut self.params[i];
                p.min = Value::Time(Time::from_ps(ps, self.tck));
                p.src = row.src;
            }
        }
    }

    /// The timings the device checks with (identical to [`Timings::resolve`] except for the one mutated limit, `mutation` feature).
    pub fn resolve_checker(cfg: &Config) -> Timings {
        #[cfg(feature = "mutation")]
        let mut t = Self::resolve_inner(cfg, crate::mutation::spec());
        #[cfg(not(feature = "mutation"))]
        let mut t = Self::resolve_inner(cfg, None);
        t.apply_standard(cfg);
        t
    }

    #[allow(unused_variables)]
    fn resolve_inner(cfg: &Config, mutation: Option<&crate::mutation::Spec>) -> Timings {
        let tck = cfg.tck_ps as i64;
        let geo = cfg.geometry();
        let mut chosen: Vec<&crate::spec::TimingRow> = Vec::new();
        for r in TIMING_ROWS.iter().filter(|r| r.grade == cfg.grade) {
            let keep = match r.variant {
                Variant::None | Variant::Burst(_) => true,
                Variant::Page(p) => p == geo.page,
                Variant::Density(mb) => mb == cfg.density.mb(),
                Variant::Temp { hot } => hot == cfg.options.hot,
                Variant::Level(_) => false,
            };
            if keep {
                chosen.push(r);
            }
        }
        // Setup / hold base values: the selected level.
        let mut level_rows: Vec<(&'static str, &crate::spec::TimingRow)> = Vec::new();
        for (long, short, pref) in LEVEL_PREF {
            let want = match short {
                "tIS" => cfg.options.is_level,
                "tDS" => cfg.options.ds_level,
                _ => None,
            };
            let mut order: Vec<Level> = Vec::new();
            if let Some(l) = want {
                order.push(l);
            }
            order.extend_from_slice(pref);
            for lv in order {
                if let Some(r) = TIMING_ROWS.iter().find(|r| {
                    r.grade == cfg.grade && r.name == long && r.variant == Variant::Level(lv)
                }) {
                    level_rows.push((short, r));
                    break;
                }
            }
        }
        let trfc_ps = chosen
            .iter()
            .find(|r| r.name == "tRFC(min)")
            .and_then(|r| match r.min {
                Lim::Value { milli, .. } => Some(milli),
                _ => None,
            })
            .expect("tRFC(min) row of the density");
        let trefi_ps = chosen
            .iter()
            .find(|r| r.name == "tREFI")
            .and_then(|r| match r.min {
                Lim::Value { milli, .. } => Some(milli * 1000),
                _ => None,
            })
            .expect("tREFI row");
        let find_time = |n: &str| -> i64 {
            chosen
                .iter()
                .find(|r| r.name == n)
                .and_then(|r| match r.min {
                    Lim::Value { milli, .. } => Some(match r.unit {
                        Unit::Nck => milli / 1000 * tck,
                        Unit::Ns => milli,
                        Unit::Ps => milli / 1000,
                        _ => milli,
                    }),
                    Lim::MaxNckNs { nck, ns_milli } => Some((nck as i64 * tck).max(ns_milli)),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("row {n}"))
        };
        let jit_max = chosen
            .iter()
            .find(|r| r.name == "tJIT(per)")
            .map(|r| match r.max {
                Lim::Value { milli, .. } => milli / 1000,
                _ => 0,
            });
        let jit_min = chosen
            .iter()
            .find(|r| r.name == "tJIT(per)")
            .map(|r| match r.min {
                Lim::Value { milli, .. } => milli / 1000,
                _ => 0,
            });
        let jit = (jit_min.unwrap_or(0), jit_max.unwrap_or(0));
        let tcke_nck = nck_ceil(find_time("tCKE"), tck).max(
            match chosen.iter().find(|r| r.name == "tCKE").map(|r| r.min) {
                Some(Lim::MaxNckNs { nck, .. }) => nck as i64,
                _ => 0,
            },
        );
        let tcke = Time {
            nck: tcke_nck,
            ps: find_time("tCKE").max(tcke_nck * tck),
        };
        let tmod = Time::max_of(12, 15_000, tck);
        let tdllk = Time::from_nck(512, tck);
        let resolve_cell = |l: Lim, unit: Unit| -> Value {
            match l {
                Lim::Absent => Value::None,
                Lim::Value { milli, .. } => match unit {
                    Unit::Nck => Value::Time(Time::from_nck(milli / 1000, tck)),
                    Unit::Ps => Value::Time(Time::from_ps(milli / 1000, tck)),
                    Unit::Ns => Value::Time(Time::from_ps(milli, tck)),
                    Unit::Us => Value::Time(Time::from_ps(milli * 1000, tck)),
                    Unit::Tck => Value::Frac(milli * 1000),
                    Unit::Blank => Value::Time(Time::from_ps(milli, tck)),
                },
                Lim::MaxNckNs { nck, ns_milli } => {
                    Value::Time(Time::max_of(nck as i64, ns_milli, tck))
                }
                Lim::MaxNckFormula { nck, formula } => match formula {
                    Formula::TrfcPlus10ns => {
                        Value::Time(Time::max_of(nck as i64, trfc_ps + 10_000, tck))
                    }
                    _ => panic!("unsupported max formula"),
                },
                Lim::Formula(f) => match f {
                    Formula::Tdllk => Value::Time(tdllk),
                    Formula::TckePlus1 => Value::Time(tcke.plus_nck(1, tck)),
                    Formula::Tcke => Value::Time(tcke),
                    Formula::Tmod => Value::Time(tmod),
                    Formula::NineTrefi => Value::Time(Time::from_ps(9 * trefi_ps, tck)),
                    Formula::TckAbsMin => Value::Time(Time {
                        nck: 0,
                        ps: tck + jit.0,
                    }),
                    Formula::TckAbsMax => Value::Time(Time {
                        nck: 0,
                        ps: tck + jit.1,
                    }),
                    other => Value::Expr(other),
                },
                Lim::SpeedBin => Value::SpeedBin,
                Lim::SeeNote(n) => Value::SeeNote(n),
            }
        };
        let mut params: Vec<Param> = Vec::new();
        for r in &chosen {
            params.push(Param {
                name: r.name,
                min: resolve_cell(r.min, r.unit),
                max: resolve_cell(r.max, r.unit),
                unit: r.unit,
                src: r.src,
            });
        }
        for (short, r) in level_rows {
            params.push(Param {
                name: short,
                min: resolve_cell(r.min, r.unit),
                max: resolve_cell(r.max, r.unit),
                unit: r.unit,
                src: r.src,
            });
        }
        // Speed-bin core timings (§12.3 Tables 62-67).
        let b = crate::speedbin::bin_of(cfg);
        let taa = crate::speedbin::taa_ps(cfg);
        let tsrc = b.src;
        let core = |name: &'static str, ps: i64| Param {
            name,
            min: Value::Time(Time::from_ps(ps, tck)),
            max: Value::None,
            unit: Unit::Ns,
            src: tsrc,
        };
        params.push(core("tRCD", taa));
        params.push(core("tRP", taa));
        params.push(core("tAA", taa));
        params.push(core("tRC", crate::speedbin::trc_ps(cfg)));
        params.push(core("tRAS", b.tras_ps));
        params.push(Param {
            name: "tRAS(max)",
            min: Value::None,
            max: Value::Time(Time::from_ps(9 * trefi_ps, tck)),
            unit: Unit::Ns,
            src: tsrc,
        });
        #[cfg(feature = "mutation")]
        if let Some(m) = mutation
            && (m.kind == "param" || m.kind == "paramk")
        {
            {
                for p in params.iter_mut().filter(|p| p.name == m.name) {
                    let cell = if m.max { &mut p.max } else { &mut p.min };
                    let (dn, dp) = if m.kind == "paramk" {
                        (m.delta, m.delta * tck)
                    } else {
                        (m.delta, m.delta)
                    };
                    match cell {
                        Value::Time(t) => {
                            t.nck += dn;
                            t.ps += dp;
                            crate::mutation::hit();
                        }
                        Value::Frac(f) => {
                            *f += m.delta * 1_000_000 / tck;
                            crate::mutation::hit();
                        }
                        _ => {}
                    }
                }
            }
        }
        let mut index = HashMap::new();
        for (i, p) in params.iter().enumerate() {
            index.insert(p.name, i);
        }
        let trfc = Time::from_ps(trfc_ps, tck);
        let mut t = Timings {
            tck,
            params,
            index,
            jit,
            trfc,
            trefi: Time::from_ps(trefi_ps, tck),
        };
        // Derived copies are re-read from the (possibly mutated) rows.
        if let Some(p) = t.param("tJIT(per)")
            && let (Value::Time(lo), Value::Time(hi)) = (p.min, p.max)
        {
            t.jit = (lo.ps, hi.ps);
        }
        if let Some(x) = t.try_t("tREFI") {
            t.trefi = x;
        }
        t.trfc = t.t("tRFC(min)");
        t
    }

    pub fn param(&self, name: &str) -> Option<&Param> {
        self.index.get(name).map(|&i| &self.params[i])
    }

    /// Minimum of a time-valued row (panics when the row is not a resolved time: a bug in the caller).
    pub fn t(&self, name: &str) -> Time {
        self.try_t(name)
            .unwrap_or_else(|| panic!("timing row {name} has no resolved min time"))
    }

    pub fn try_t(&self, name: &str) -> Option<Time> {
        self.param(name).and_then(|p| p.min.time())
    }

    /// Maximum of a time-valued row.
    pub fn tmax(&self, name: &str) -> Option<Time> {
        self.param(name).and_then(|p| p.max.time())
    }

    /// (min, max) of a tCK-relative row in millionths of tCK.
    pub fn frac(&self, name: &str) -> Frac {
        match self.param(name) {
            Some(p) => (p.min.frac_micro(), p.max.frac_micro()),
            None => (None, None),
        }
    }

    /// Evaluate a mode-register dependent formula (tDAL, tRDPDEN, tWRPDEN, ...).
    pub fn eval(&self, f: Formula, lat: &Latency) -> Time {
        let tck = self.tck;
        let twr = self.t("tWR");
        let trp = self.t("tRP");
        match f {
            Formula::Tdal => Time::from_nck(lat.wr + trp.nck, tck),
            Formula::RlPlus4Plus1 => Time::from_nck(lat.rl() + 5, tck),
            Formula::WlPlusBurstPlusTwr { burst } => {
                Time::from_nck(lat.wl() + burst as i64 + twr.nck, tck)
            }
            Formula::WlPlusBurstPlusWrPlus1 { burst } => {
                Time::from_nck(lat.wl() + burst as i64 + lat.wr + 1, tck)
            }
            Formula::WlMinus2 => Time::from_nck(lat.wl() - 2, tck),
            Formula::WlMinus1 => Time::from_nck(lat.wl() - 1, tck),
            other => panic!("formula {other:?} is resolved at Timings::resolve"),
        }
    }
}
