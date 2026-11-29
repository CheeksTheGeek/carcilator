// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timing resolution: every `timing.toml` row of the configuration's AC column (JESD79-4C §13.4 Tables 169/170)
//! and the speed-bin core timings (§10) in ps and nCK, with the §13.5 rounding rule.
//!
//! Two stages: [`Timings::resolve`] depends on the [`Config`] only; rows whose value needs the mode registers
//! (RL/WL/AL/PL/WR: tDAL, tWRPDEN, tWR_MPR, ...) resolve to [`Value::Formula`] and are evaluated with
//! [`Timings::eval`] against a [`Latency`].

use crate::config::{Config, Grade};
use crate::generated::TIMING_ROWS;
use crate::spec::{Formula, Lim, RfcOption, TimingRow, Unit, Variant};

/// §13.5 integer-math conversion of a time to clocks: `truncate(((ps * 1000) / tck_ps + 974) / 1000)`.
/// Non-positive times give 0.
pub fn nck_13_5(ps: i64, tck_ps: i64) -> i64 {
    if ps <= 0 {
        return 0;
    }
    ((ps * 1000) / tck_ps + 974) / 1000
}

/// Simple round-up `ceil(ps / tck)` (allowed for non-SPD parameters, §13.5; used for nothing by default).
pub fn nck_ceil(ps: i64, tck_ps: i64) -> i64 {
    if ps <= 0 {
        0
    } else {
        (ps + tck_ps - 1) / tck_ps
    }
}

/// A (min, max) pair of a tCK-relative row in millionths of tCK.
pub type Frac = (Option<i64>, Option<i64>);

/// Time-valued cell (min) of a row, zero when the row is absent or not a time in the grade's column.
fn hot_time(p: Option<&Param>) -> Time {
    match p.map(|p| p.min) {
        Some(Value::Time(x)) => x,
        _ => Time::default(),
    }
}

fn hot_frac(p: Option<&Param>) -> Frac {
    match p {
        Some(p) => (p.min.frac_micro(), p.max.frac_micro()),
        None => (None, None),
    }
}

/// tJIT(per)_tot (min, max) in ps.
fn hot_jit(p: Option<&Param>) -> (i64, i64) {
    (
        p.and_then(|p| p.min.time()).map_or(0, |x| x.ps),
        p.and_then(|p| p.max.time()).map_or(0, |x| x.ps),
    )
}

/// Declares [`Hot`]: the struct of resolved rows (`pub` fields = the pristine values) and one accessor per field, named like
/// the field, that the device core calls. Without the `mutation` feature an accessor is an inlined field read. With it the
/// accessor is `#[track_caller]` and returns the mutated row (`DDR4_MUTATE=param:<row>...`, `@device.rs:<line>` per-site
/// filter) exactly as the `Timings::t` / `frac` lookups it replaced did, so the hot cache cannot hide a limit from the
/// mutation run. `tools/ddr4/gen_mutation_targets.py` reads this table to map an accessor to its row.
macro_rules! hot_rows {
    (time: [$($tf:ident => $tn:literal),* $(,)?], frac: [$($ff:ident => $fnm:literal),* $(,)?]) => {
        /// The timing rows the device core reads per clock edge / command / pin change, resolved once by
        /// [`Timings::resolve`] (a name lookup costs a hash probe each). A row that is absent or not a time in the
        /// grade's column resolves to zero / `None` (the checks that use it then never fire).
        #[derive(Clone, Debug, Default)]
        pub struct Hot {
            $(pub $tf: Time,)*
            /// tJIT(per)_tot (min, max) in ps.
            pub jit: (i64, i64),
            $(pub $ff: Frac,)*
            /// Mutation hook: the mutated copy of one row (see `crate::mutation`).
            #[cfg(feature = "mutation")]
            mutated: Option<Param>,
        }

        impl Hot {
            fn resolve(t: &Timings) -> Hot {
                Hot {
                    $($tf: hot_time(t.param_raw($tn)),)*
                    jit: hot_jit(t.param_raw("tJIT(per)_tot")),
                    $($ff: hot_frac(t.param_raw($fnm)),)*
                    #[cfg(feature = "mutation")]
                    mutated: None,
                }
            }

            /// The mutated row when it is `name` and the caller location passes the per-site filter.
            #[cfg(feature = "mutation")]
            fn mutated_for(&self, name: &str, loc: &std::panic::Location<'_>) -> Option<&Param> {
                self.mutated
                    .as_ref()
                    .filter(|m| m.name == name && crate::mutation::spec().is_some_and(|s| s.caller_ok(loc)))
            }

            $(
                #[cfg_attr(feature = "mutation", track_caller)]
                #[inline(always)]
                pub fn $tf(&self) -> Time {
                    #[cfg(feature = "mutation")]
                    if let Some(m) = self.mutated_for($tn, std::panic::Location::caller()) {
                        return hot_time(Some(m));
                    }
                    self.$tf
                }
            )*

            #[cfg_attr(feature = "mutation", track_caller)]
            #[inline(always)]
            pub fn jit(&self) -> (i64, i64) {
                #[cfg(feature = "mutation")]
                if let Some(m) = self.mutated_for("tJIT(per)_tot", std::panic::Location::caller()) {
                    return hot_jit(Some(m));
                }
                self.jit
            }

            $(
                #[cfg_attr(feature = "mutation", track_caller)]
                #[inline(always)]
                pub fn $ff(&self) -> Frac {
                    #[cfg(feature = "mutation")]
                    if let Some(m) = self.mutated_for($fnm, std::panic::Location::caller()) {
                        return hot_frac(Some(m));
                    }
                    self.$ff
                }
            )*
        }
    };
}

hot_rows! {
    time: [
        trefi1 => "tREFI1", tzqinit => "tZQinit", tcpded => "tCPDED", tcksre => "tCKSRE", tckesr => "tCKESR",
        tcksrx => "tCKSRX", tcke => "tCKE", tpd => "tPD", txpr => "tXPR", tmod => "tMOD", tmrd => "tMRD", txs => "tXS",
        txsdll => "tXSDLL", txs_fast => "tXS_FAST(min)", txs_abort => "tXS_ABORT(min)", txp => "tXP",
        trrd_s => "tRRD_S", trrd_l => "tRRD_L", tfaw => "tFAW", tccd_s => "tCCD_S", tccd_l => "tCCD_L",
        twtr_s => "tWTR_S", twtr_l => "tWTR_L", trtp => "tRTP", twr => "tWR", tdllk => "tDLLK", tis => "tIS(Vref)",
        tih => "tIH(Vref)", tipw => "tIPW",
    ],
    frac: [
        f_tcl_abs => "tCL(abs)", f_tch_abs => "tCH(abs)", f_twpst => "tWPST", f_twpre => "tWPRE", f_twpre2 => "tWPRE2",
        f_tdqss => "tDQSS", f_tdqss2 => "tDQSS2", f_tdss => "tDSS", f_tdsh => "tDSH", f_tdqsh => "tDQSH",
        f_tdqsl => "tDQSL", f_tdivw => "TdIVW", f_tdipw => "TdIPW",
    ]
}

/// A resolved time limit: clocks (for command spacing, §13.5 rounding) and the exact time in ps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Time {
    pub nck: i64,
    pub ps: i64,
}

impl Time {
    pub fn from_ps(ps: i64, tck: i64) -> Time {
        Time {
            nck: nck_13_5(ps, tck),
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
    pub fn plus(self, o: Time) -> Time {
        Time {
            nck: self.nck + o.nck,
            ps: self.ps + o.ps,
        }
    }
    pub fn plus_nck(self, n: i64, tck: i64) -> Time {
        Time {
            nck: self.nck + n,
            ps: self.ps + n * tck,
        }
    }
}

/// Why a cell has no usable value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// Dash or absent: no limit.
    NoLimit,
    Na,
    Blank,
    SeeNote(u16),
}

/// A resolved cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Value {
    Time(Time),
    /// A fraction of tCK(avg) in millionths (tCK, tCK(avg)/2 and UI units). May be negative (tDQSS min).
    Frac {
        micro: i64,
    },
    /// Needs mode-register state: evaluate with [`Timings::eval`].
    Formula(Formula),
    /// tCK(avg) max printed "<x": exclusive bound in ps.
    Exclusive(i64),
    Missing(Missing),
}

impl Value {
    pub fn time(&self) -> Option<Time> {
        if let Value::Time(t) = self {
            Some(*t)
        } else {
            None
        }
    }
    pub fn frac_micro(&self) -> Option<i64> {
        if let Value::Frac { micro } = self {
            Some(*micro)
        } else {
            None
        }
    }
}

/// One resolved row.
#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub name: &'static str,
    pub min: Value,
    pub max: Value,
    pub row: &'static TimingRow,
}

/// Mode-register-derived latencies (JESD79-4C §4.24/§4.25: RL = AL + CL + PL, WL = AL + CWL + PL).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Latency {
    pub cl: i64,
    pub cwl: i64,
    pub al: i64,
    pub pl: i64,
    /// Read-DBI adder tDBI (speed-bin cl_dbi - cl at this clock), 0 when read DBI is off.
    pub tdbi: i64,
    /// Programmed WR and RTP (MR0).
    pub wr: i64,
    pub rtp: i64,
    /// Read / write preamble in nCK (MR4 A11 / A12).
    pub rpre: i64,
    pub wpre: i64,
}

impl Latency {
    /// RL = AL + CL + PL (+ tDBI with read DBI, Fig 117).
    pub fn rl(&self) -> i64 {
        self.al + self.cl + self.pl + self.tdbi
    }
    /// RL without the DBI adder (the command-spacing RL of tRDPDEN).
    pub fn rl_base(&self) -> i64 {
        self.al + self.cl + self.pl
    }
    /// WL = AL + CWL + PL.
    pub fn wl(&self) -> i64 {
        self.al + self.cwl + self.pl
    }
}

/// Speed-bin core timings (§10 Tables 144-150) at the application clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Core {
    pub taa: Time,
    pub taa_max: Time,
    pub trcd: Time,
    pub trp: Time,
    pub tras: Time,
    /// tRAS max = 9 x tREFI.
    pub tras_max: Time,
    pub trc: Time,
}

/// All resolved timings of a configuration.
#[derive(Clone, Debug)]
pub struct Timings {
    pub tck_ps: i64,
    pub column: Grade,
    pub core: Core,
    /// The rows the device core reads on every clock edge, command or pin change, resolved once (no name lookup on the hot path).
    pub hot: Hot,
    /// One entry per parameter name present in the column (variant-selected: page size, density, tRFC option,
    /// temperature).
    pub params: Vec<Param>,
    /// Mutation hook (feature `mutation`): the mutated copy of one row, as the device's checker sees it.
    #[cfg(feature = "mutation")]
    mutated: Option<(Param, bool, i64, i64)>,
    /// Name -> index into `params` (first match), so `param(name)` is a hash lookup instead of a scan of the ~1100 rows.
    index: std::collections::HashMap<&'static str, usize>,
}

fn variant_ok(v: Variant, cfg: &Config) -> bool {
    match v {
        Variant::None => true,
        Variant::Page(p) => p == cfg.width.page_size(),
        Variant::Density { gb, option } => {
            gb == cfg.density.gb()
                && option
                    == if cfg.density.gb() == 16 {
                        cfg.options.trfc_option
                    } else {
                        RfcOption::Default
                    }
        }
        Variant::Refresh { hot, .. } => hot == cfg.options.hot,
    }
}

impl Timings {
    /// Resolve every row of the configuration's AC column.
    pub fn resolve(cfg: &Config) -> Timings {
        let tck = cfg.tck_ps as i64;
        let column = cfg.ac_column();
        let rows: Vec<&'static TimingRow> = TIMING_ROWS
            .iter()
            .filter(|r| r.grade.is_none_or(|g| g == column.index()) && variant_ok(r.variant, cfg))
            .collect();
        // tREFI(base) row carries hot=false; when hot the base is still the base.
        let rows: Vec<&'static TimingRow> = if cfg.options.hot {
            let mut v = rows;
            if !v.iter().any(|r| r.name == "tREFI(base)") {
                v.extend(TIMING_ROWS.iter().filter(|r| r.name == "tREFI(base)"));
            }
            v
        } else {
            rows
        };
        let mut t = Timings {
            tck_ps: tck,
            column,
            core: Core::default(),
            hot: Hot::default(),
            params: Vec::new(),
            #[cfg(feature = "mutation")]
            mutated: None,
            index: std::collections::HashMap::new(),
        };
        for r in &rows {
            t.params.push(Param {
                name: r.name,
                min: Value::Missing(Missing::NoLimit),
                max: Value::Missing(Missing::NoLimit),
                row: r,
            });
        }
        for (i, p) in t.params.iter().enumerate() {
            t.index.entry(p.name).or_insert(i);
        }
        // Two passes: plain values first, then formulas that reference other rows.
        for pass in 0..3 {
            for i in 0..t.params.len() {
                let r = t.params[i].row;
                let min = t.resolve_lim(r.min, r.unit, pass);
                let max = t.resolve_lim(r.max, r.unit, pass);
                t.params[i].min = min;
                t.params[i].max = max;
            }
        }
        // Speed-bin core values.
        let b = cfg.bin;
        let opt = cfg.options.optional_bin_values;
        let pick = |p: i64, o: Option<i64>| if opt { o.unwrap_or(p) } else { p };
        let trefi = t.t("tREFI1");
        t.core = Core {
            taa: Time::from_ps(pick(b.taa_min_ps, b.taa_opt_ps), tck),
            taa_max: Time::from_ps(b.taa_max_ps, tck),
            trcd: Time::from_ps(pick(b.trcd_ps, b.trcd_opt_ps), tck),
            trp: Time::from_ps(pick(b.trp_ps, b.trp_opt_ps), tck),
            tras: Time::from_ps(b.tras_min_ps, tck),
            tras_max: Time {
                nck: 9 * trefi.ps / tck,
                ps: 9 * trefi.ps,
            },
            trc: Time::from_ps(pick(b.trc_ps, b.trc_opt_ps), tck),
        };
        t.hot = Hot::resolve(&t);
        t
    }

    fn lookup_min(&self, name: &str) -> Option<Value> {
        self.params.iter().find(|p| p.name == name).map(|p| p.min)
    }

    fn need_time(&self, name: &str) -> Option<Time> {
        self.lookup_min(name).and_then(|v| v.time())
    }

    fn static_formula(&self, f: Formula) -> Option<Value> {
        let tck = self.tck_ps;
        let tm = |n: &str| self.need_time(n);
        let v = match f {
            Formula::Tmod => tm("tMOD")?,
            Formula::TmodPlusTcpded => tm("tMOD")?.plus(tm("tCPDED")?),
            Formula::TmodPlusTcal => tm("tMOD")?.plus(tm("tCAL")?),
            Formula::TmodPlus4 => tm("tMOD")?.plus_nck(4, tck),
            Formula::Txs => tm("tXS")?,
            Formula::Txpr => tm("tXPR")?,
            Formula::TxmpPlusTxsdll => tm("tXMP")?.plus(tm("tXSDLL")?),
            Formula::TisPlusTih => {
                let ps = tm("tIS(base)")?.ps + tm("tIH(base)")?.ps;
                Time::from_ps(ps, tck)
            }
            Formula::Tdllk => tm("tDLLK")?,
            Formula::Tcksrx => tm("tCKSRX")?,
            Formula::Tcke => tm("tCKE")?,
            Formula::TckePlus1 => tm("tCKE")?.plus_nck(1, tck),
            Formula::TckAvgMinPlusJitMin => {
                let tmin = match self.lookup_min("tCK(avg)")? {
                    Value::Time(x) => x.ps,
                    _ => return None,
                };
                let jit = tm("tJIT(per)_tot")?.ps;
                Time {
                    nck: 1,
                    ps: tmin + jit,
                }
            }
            Formula::TckAvgMaxPlusJitMax => {
                let p = self.params.iter().find(|p| p.name == "tCK(avg)")?;
                let tmax = match p.max {
                    Value::Exclusive(x) => x,
                    _ => return None,
                };
                let jmax = match self.params.iter().find(|p| p.name == "tJIT(per)_tot")?.max {
                    Value::Time(x) => x.ps,
                    _ => return None,
                };
                Time {
                    nck: 1,
                    ps: tmax + jmax,
                }
            }
            Formula::NineTrefi => {
                let r = tm("tREFI1")?;
                Time {
                    nck: 9 * r.ps / tck,
                    ps: 9 * r.ps,
                }
            }
            Formula::TrfcPlus10ns => Time::from_ps(tm("tRFC1(min)")?.ps + 10_000, tck),
            Formula::Trfc4Plus10ns => Time::from_ps(tm("tRFC4(min)")?.ps + 10_000, tck),
            Formula::TrefiBase => tm("tREFI(base)")?,
            Formula::TrefiBaseDiv(n) => Time::from_ps(tm("tREFI(base)")?.ps / n as i64, tck),
            // Mode-register or n dependent.
            Formula::WlPlusBurstPlusWrPlus1 { .. }
            | Formula::WlPlusBurstPlusTwr { .. }
            | Formula::TmodPlusAlPlusPl
            | Formula::TckePlus1PlusPl
            | Formula::RlPlus4Plus1
            | Formula::ProgrammedWrPlusNrp
            | Formula::TerrNper { .. }
            | Formula::Pl
            | Formula::PlPlusNs { .. }
            | Formula::MaxNckNsPlusPl { .. } => return Some(Value::Formula(f)),
        };
        Some(Value::Time(v))
    }

    fn resolve_lim(&self, l: Lim, unit: Unit, pass: u32) -> Value {
        let tck = self.tck_ps;
        match l {
            Lim::Absent => Value::Missing(Missing::NoLimit),
            Lim::Na => Value::Missing(Missing::Na),
            Lim::Blank => Value::Missing(Missing::Blank),
            Lim::SeeNote(n) => Value::Missing(Missing::SeeNote(n)),
            Lim::Value { milli, exclusive } => {
                let ps = match unit {
                    Unit::Ns => Some(milli),
                    Unit::Ps => Some(milli / 1000),
                    Unit::Us => Some(milli * 1000),
                    Unit::Nck => return Value::Time(Time::from_nck(milli / 1000, tck)),
                    Unit::Tck => {
                        return Value::Frac {
                            micro: milli * 1000,
                        };
                    }
                    Unit::HalfTck | Unit::Ui => return Value::Frac { micro: milli * 500 },
                    Unit::Blank => None,
                };
                let ps = ps.expect("generator rejects plain values with a blank unit");
                if exclusive {
                    Value::Exclusive(ps)
                } else {
                    Value::Time(Time::from_ps(ps, tck))
                }
            }
            Lim::MaxNckNs { nck, ns_milli } => Value::Time(Time::max_of(nck as i64, ns_milli, tck)),
            Lim::MaxNckFormula { nck, formula } => match (pass, self.static_formula(formula)) {
                (_, Some(Value::Time(f))) => {
                    let a = Time::from_nck(nck as i64, tck);
                    Value::Time(Time {
                        nck: a.nck.max(f.nck),
                        ps: a.ps.max(f.ps),
                    })
                }
                (_, Some(v)) => v,
                (_, None) => Value::Missing(Missing::NoLimit),
            },
            Lim::Formula(f) => self
                .static_formula(f)
                .unwrap_or(Value::Missing(Missing::NoLimit)),
            Lim::BasePlus {
                base,
                nck,
                ns_milli,
            } => match self.need_time(base) {
                Some(b) => Value::Time(b.plus(Time::max_of(nck as i64, ns_milli, tck))),
                None => Value::Missing(Missing::NoLimit),
            },
        }
    }

    /// [`Timings::resolve`] for the device's own checks: identical, except that with the `mutation` feature and a
    /// `DDR4_MUTATE` environment variable one limit is offset (see `crate::mutation`).
    pub fn resolve_checker(cfg: &Config) -> Timings {
        #[allow(unused_mut)]
        let mut t = Timings::resolve(cfg);
        #[cfg(feature = "mutation")]
        t.apply_mutation();
        t
    }

    #[cfg(feature = "mutation")]
    fn apply_mutation(&mut self) {
        let Some(s) = crate::mutation::spec() else {
            return;
        };
        let tck = self.tck_ps;
        let d = s.delta;
        match s.kind.as_str() {
            "core" => {
                let c = &mut self.core;
                let f = match s.name.as_str() {
                    "taa" => &mut c.taa,
                    "trcd" => &mut c.trcd,
                    "trp" => &mut c.trp,
                    "tras" => &mut c.tras,
                    "tras_max" => &mut c.tras_max,
                    "trc" => &mut c.trc,
                    n => panic!("unknown core timing {n}"),
                };
                f.nck += d;
                f.ps += d;
                crate::mutation::hit();
            }
            "param" | "paramk" => {
                // `param`: 1 ps / 1 nCK; `paramk`: whole clocks.
                let k = s.kind == "paramk";
                let (dn, dps, dmicro) = if k {
                    (d, d * tck, d * 1_000_000)
                } else {
                    (d, d, d * ((1_000_000 + tck - 1) / tck))
                };
                let Some(p) = self.params.iter().find(|p| p.name == s.name).copied() else {
                    return;
                };
                let cur = if s.max { p.max } else { p.min };
                if matches!(cur, Value::Missing(_)) {
                    return;
                }
                crate::mutation::hit();
                let bump = |v: Value| match v {
                    Value::Time(t) => Value::Time(Time {
                        nck: t.nck + dn,
                        ps: t.ps + dps,
                    }),
                    Value::Frac { micro: x } => Value::Frac { micro: x + dmicro },
                    Value::Exclusive(x) => Value::Exclusive(x + dps),
                    other => other,
                };
                let mut m = p;
                if s.max {
                    m.max = bump(p.max);
                } else {
                    m.min = bump(p.min);
                }
                let (fn_, fp) = if matches!(cur, Value::Formula(_)) {
                    (dn, dps)
                } else {
                    (0, 0)
                };
                self.hot.mutated = Some(m);
                self.mutated = Some((m, s.max, fn_, fp));
            }
            _ => {}
        }
    }

    /// The parameter named `name` (as printed, e.g. "tRRD_S", "tRFC1(min)").
    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn param(&self, name: &str) -> Option<&Param> {
        #[cfg(feature = "mutation")]
        {
            let loc = std::panic::Location::caller();
            if let Some((m, _, _, _)) = &self.mutated
                && m.name == name
                && crate::mutation::spec().is_some_and(|s| s.caller_ok(loc))
            {
                return Some(m);
            }
        }
        self.param_raw(name)
    }

    fn param_raw(&self, name: &str) -> Option<&Param> {
        self.index.get(name).map(|&i| &self.params[i])
    }

    /// Un-mutated `t` (formulas inside `eval` must not see a mutated leaf).
    fn t_raw(&self, name: &str) -> Time {
        match self.param_raw(name).map(|p| p.min) {
            Some(Value::Time(t)) => t,
            other => panic!("timing {name} is not a resolved time: {other:?}"),
        }
    }

    /// The minimum of a time parameter; panics when the row is absent or not a time (a table bug caught by the KATs).
    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn t(&self, name: &str) -> Time {
        match self.param(name).map(|p| p.min) {
            Some(Value::Time(t)) => t,
            other => panic!(
                "timing {name} is not a resolved time at {}: {other:?}",
                self.column.name()
            ),
        }
    }

    /// Fractional (tCK-relative) min and max of a parameter in millionths of tCK.
    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn frac(&self, name: &str) -> (Option<i64>, Option<i64>) {
        match self.param(name) {
            Some(p) => (p.min.frac_micro(), p.max.frac_micro()),
            None => (None, None),
        }
    }

    /// Evaluate a mode-register-dependent formula.
    pub fn eval(&self, f: Formula, lat: &Latency) -> Option<Time> {
        let tck = self.tck_ps;
        let n = |x: i64| Time::from_nck(x, tck);
        Some(match f {
            Formula::WlPlusBurstPlusWrPlus1 { burst } => n(lat.wl() + burst as i64 + lat.wr + 1),
            Formula::WlPlusBurstPlusTwr { burst } => {
                n(lat.wl() + burst as i64 + self.t_raw("tWR").nck)
            }
            Formula::TmodPlusAlPlusPl => self.t_raw("tMOD").plus_nck(lat.al + lat.pl, tck),
            Formula::TckePlus1PlusPl => self.t_raw("tCKE").plus_nck(1 + lat.pl, tck),
            Formula::RlPlus4Plus1 => n(lat.rl() + 4 + 1),
            Formula::ProgrammedWrPlusNrp => n(lat.wr + self.core.trp.nck),
            Formula::Pl => n(lat.pl),
            Formula::PlPlusNs { ns_milli } => Time {
                nck: lat.pl + nck_13_5(ns_milli, tck),
                ps: lat.pl * tck + ns_milli,
            },
            Formula::MaxNckNsPlusPl { nck, ns_milli } => {
                Time::max_of(nck as i64, ns_milli, tck).plus_nck(lat.pl, tck)
            }
            Formula::TerrNper { .. } => return None,
            other => return self.static_formula(other).and_then(|v| v.time()),
        })
    }

    /// Minimum of `name`, evaluating a formula against `lat` when needed.
    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn t_lat(&self, name: &str, lat: &Latency) -> Time {
        #[cfg(feature = "mutation")]
        let loc = std::panic::Location::caller();
        match self.param(name).map(|p| p.min) {
            Some(Value::Time(t)) => t,
            Some(Value::Formula(f)) => {
                #[allow(unused_mut)]
                let mut v = self
                    .eval(f, lat)
                    .unwrap_or_else(|| panic!("{name}: formula not evaluable"));
                #[cfg(feature = "mutation")]
                if let Some((m, false, dn, dp)) = &self.mutated
                    && m.name == name
                    && crate::mutation::spec().is_some_and(|s| s.caller_ok(loc))
                {
                    v.nck += dn;
                    v.ps += dp;
                }
                v
            }
            other => panic!("timing {name} unresolved: {other:?}"),
        }
    }

    /// tRFC for a refresh of fine-granularity mode 1, 2 or 4.
    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn trfc(&self, mode: u32) -> Time {
        self.t(match mode {
            2 => "tRFC2(min)",
            4 => "tRFC4(min)",
            _ => "tRFC1(min)",
        })
    }

    /// tREFI for fine-granularity mode 1, 2 or 4 at the configured temperature.
    #[cfg_attr(feature = "mutation", track_caller)]
    pub fn trefi(&self, mode: u32) -> Time {
        self.t(match mode {
            2 => "tREFI2",
            4 => "tREFI4",
            _ => "tREFI1",
        })
    }
}
