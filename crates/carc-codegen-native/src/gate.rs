// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Design-level wire substitution before the static plan (lane v8-gate).
//!
//! `carc_opt::gate` does the rewriting; this module decides what it may touch from the real
//! analysis and schedule of the design: only statically scheduled, acyclic, stateless
//! combinational drivers are removed, and only statically scheduled stateless combinational or
//! clocked units receive their expressions. It runs on a single-instance design (a plain top
//! module or a flattened hierarchy) just before `stat::plan`, so the plan sees fewer units.
//!
//! Why here and not in `carc-opt::optimize`: that pipeline runs per Definition before the
//! hierarchy is flattened and has no schedule; whether a reader is event-driven (which decides
//! whether a wire may disappear) is only known from `carc-schedule`. `CARC_NO_GATE=1` switches
//! the pass off (same-binary A/B), `CARC_GATE_CENSUS=1` prints the census of the design.

use crate::design::Layout;
use carc_analyze::{UnitClass, UnitId};
use carc_ir::*;
use carc_schedule::{CombStep, Placement};
use std::collections::HashSet;

/// A gated design and where its processes came from.
pub(crate) struct Gated {
    pub design: Design,
    /// New process index to the index in the design given to [`apply`].
    pub proc_map: Vec<usize>,
}

thread_local! {
    /// Processes of the top Definition the last plan left event-driven (schedule or emission).
    static PLAN_DYN: std::cell::RefCell<Vec<usize>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Called by the planner after scheduling: the dynamic units of the plan being made.
pub(crate) fn note_dynamic(sch: &carc_schedule::Schedule, failed: &HashSet<(usize, usize)>) {
    let mut v: Vec<usize> = sch.dynamic.iter().map(|d| d.unit.index()).collect();
    v.extend(failed.iter().filter(|(d, _)| *d == 0).map(|(_, u)| *u));
    PLAN_DYN.with(|c| *c.borrow_mut() = v);
}

/// Processes of the last plan that are event-driven.
pub(crate) fn last_dynamic() -> Vec<usize> {
    PLAN_DYN.with(|c| c.borrow().clone())
}

thread_local! {
    /// Triggers of the last plan that sample a four-state source through a bit-copy chain
    /// (`carc_schedule::bitfwd`, the planner's `bit_alias_n`): its clock network is shared, which folding the wires of
    /// the network into their readers takes apart.
    static XCLOCK_ALIASED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The variables of those chains (the copies and their sources) of the last plan.
    static XCLOCK_VARS: std::cell::RefCell<std::collections::BTreeSet<usize>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    /// The chain variables of the plan the pass starts from: the pass keeps them (`apply`).
    static XCLOCK_KEEP: std::cell::RefCell<std::collections::BTreeSet<usize>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// Called by the planner: the number of triggers of the plan that follow a four-state bit-copy chain, and the
/// variables of the chains.
pub(crate) fn note_xclock_aliased(n: usize, vars: std::collections::BTreeSet<usize>) {
    XCLOCK_ALIASED.with(|c| c.set(n));
    XCLOCK_VARS.with(|c| *c.borrow_mut() = vars);
}

/// What `CARC_GATE_XCLOCK` says about a design whose clock network the planner shared.
#[derive(Clone, Copy, PartialEq, Eq)]
enum XClock {
    /// Default: fold the wires, keep the variables of the shared network.
    Keep,
    /// `off`: no wire folding at all (v9-xsched).
    Off,
    /// `1`/`all`: fold the network too (the pass as it was before v9-xsched).
    All,
}

fn xclock_mode(x_initial: bool) -> XClock {
    match std::env::var("CARC_GATE_XCLOCK").ok().as_deref() {
        // measured on EH1 asic dhry (v9-xsched2): with X initial values the pass and the exemption
        // are -3.4 % instructions, -9 % cycles, -19 % branch misses against the pass off; with
        // `--x-initial 0` (the sequential constant pass has already removed the constant wires) they
        // are +4 % instructions and cycles flat, so the pass stays off there
        None if x_initial => XClock::Keep,
        None => XClock::Off,
        Some("off") => XClock::Off,
        Some(_) => XClock::All,
    }
}

/// Does the default wire folding stay off for this design? Folding the gate outputs into the bank copies of a four-state
/// clock network the planner shared (EH1: 484 of its 879 clock triggers are copies of another) takes the sharing apart:
/// the plan after the pass samples 879 triggers again, instructions +12 % and cycles +5 % against the plan
/// without the pass (v9-xsched). The default keeps the pass and exempts the variables of the shared network
/// (`CARC_GATE_XCLOCK=off`: pass off, `=1`: the whole network folded, as before v9-xsched; with `--x-initial 0` the default is the pass off). `CARC_GATE` set decides the mode by itself (the exemption stays).
pub(crate) fn off_for_shared_xclock(x_initial: bool) -> bool {
    requested().is_none()
        && XCLOCK_ALIASED.with(|c| c.get()) > 0
        && xclock_mode(x_initial) == XClock::Off
}

/// Remember the chain variables of the plan the pass starts from (called once, before the rounds).
pub(crate) fn keep_xclock_vars(x_initial: bool) {
    let keep = if requested() != Some(Mode::Off)
        && XCLOCK_ALIASED.with(|c| c.get()) > 0
        && xclock_mode(x_initial) == XClock::Keep
    {
        XCLOCK_VARS.with(|c| c.borrow().clone())
    } else {
        Default::default()
    };
    if std::env::var_os("CARC_GATE_CENSUS").is_some() {
        eprintln!(
            "carc-gate: shared four-state clock network: {} chain variables kept ({} aliased triggers)",
            keep.len(),
            XCLOCK_ALIASED.with(|c| c.get())
        );
    }
    XCLOCK_KEEP.with(|c| *c.borrow_mut() = keep);
}

static CONFL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How much of a single-driver wire the pass may fold into its readers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    /// `CARC_NO_GATE=1`, and the default for a design whose state fits the L1d: nothing.
    Off,
    /// `CARC_GATE=copy`: only whole-variable copies and constants.
    Copy,
    /// The default for a design whose state is larger than [`BIG_STATE_BYTES`]: a wire with one read
    /// site takes its whole expression, a wire with several only a copy, constant or select (no
    /// arithmetic is duplicated). v8-vx3: Vortex mini loses 3 300 of its 9 700 written variables
    /// (22 KB of a 113 KB state) and a third of its L1d fills; BlackParrot 1x1 -12 % fills.
    Big,
    /// `CARC_GATE=1`: also several read sites with arithmetic (`CARC_GATE_DUP`, `CARC_GATE_SINGLE`).
    /// Measured on integ/v23 E902 cmark +22 % instructions: the folded readers lose the cutoff at the wire.
    Full,
}

/// A design whose state is smaller than this many bytes (twice the 32 KB L1d: the stack, the arrays and the
/// state's own sparse lines share it) gains little from folding wires, it mostly moves work (v8: VeeR-EL2 +3 % instructions
/// with copies, +29 % with one-site expressions; v9-xfgate re-measured it at -0.1 % instructions, -2 % cycles, see
/// [`mode_for_state_bytes`]). Vortex mini is 96 KB, BlackParrot 1x1 192 KB (both gain). `bitlane::fold_bit_lanes` reads this
/// constant and [`HUGE_STATE_BYTES`] as well, but on [`crate::bitlane::state_estimate`] (the design's value bytes, a different
/// measure); no other decision of the generator is keyed on the emitted state struct.
pub(crate) const BIG_STATE_BYTES: usize = 64 * 1024;

/// Above this (chosen between BlackParrot 1x1, 192 KB, which gains, and OpenTitan, 397 KB, which loses; two points)
/// the L1d is not what limits the run: folding one-site expressions then only loses the cutoff at the wire (OpenTitan hello +9.7 % instructions,
/// +9 % cycles; copies alone are neutral there, no gain), so the default is off again.
pub(crate) const HUGE_STATE_BYTES: usize = 256 * 1024;

/// The mode requested by the environment; `None`: not set, decide by the state size.
fn requested() -> Option<Mode> {
    if std::env::var_os("CARC_NO_GATE").is_some() {
        return Some(Mode::Off);
    }
    match std::env::var("CARC_GATE").ok().as_deref() {
        None => None,
        Some("copy") => Some(Mode::Copy),
        Some("big") => Some(Mode::Big),
        Some(_) => Some(Mode::Full),
    }
}

thread_local! {
    static MODE: std::cell::Cell<Mode> = const { std::cell::Cell::new(Mode::Off) };
}

/// The default mode of a design whose state struct has `n` bytes (as [`state_bytes`] counts them).
///
/// Measured in lane v9-xfgate (LRM default four-state unless marked `2s`; cycles min of 11 interleaved runs, Big against Off, same
/// generator): E902 21.7 KB +1.7 % (+0.55 % instructions); EL2 47.6 KB -2.1 % (2s, 32.3 KB: -2.7 %); EH1 asic 2s 55.6 KB +3.2 %
/// (-0.6 % instructions); EH1 hiperf 75.9 KB and EH2 asic 96.8 KB win clearly (EH2 asic 17.19 -> 13.76 G). Below 64 KB the sign
/// of the cycles is not monotone in the size (a +-3 % layout lottery on instruction counts that differ by under 1 %), so the
/// threshold stays where the clear wins start.
pub(crate) fn mode_for_state_bytes(n: usize) -> Mode {
    if (BIG_STATE_BYTES..=HUGE_STATE_BYTES).contains(&n) {
        Mode::Big
    } else {
        Mode::Off
    }
}

/// Choose the mode of this design: the environment wins, else [`Mode::Big`] when `state_bytes` (the state struct of
/// the design as first emitted) exceeds [`BIG_STATE_BYTES`].
pub(crate) fn decide(state_bytes: usize) -> Mode {
    let m = requested().unwrap_or(mode_for_state_bytes(state_bytes));
    if std::env::var_os("CARC_GATE_CENSUS").is_some() {
        eprintln!("carc-gate: state {state_bytes} bytes, mode {m:?}");
    }
    MODE.with(|c| c.set(m));
    m
}

fn mode() -> Mode {
    MODE.with(|c| c.get())
}

/// Bytes of the hot fields of `pub struct D0` in the emitted source (not the unknown planes; scalars and arrays of the plain integer types).
pub(crate) fn state_bytes(src: &str) -> usize {
    let Some(h) = src.find("pub struct D0 {\n") else {
        return 0;
    };
    let body = &src[h + "pub struct D0 {\n".len()..];
    let body = &body[..body.find("\n}\n").unwrap_or(body.len())];
    let unit = |t: &str| match t {
        "u8" | "i8" | "bool" => Some(1),
        "u16" | "i16" => Some(2),
        "u32" | "i32" => Some(4),
        "u64" | "i64" => Some(8),
        "u128" | "i128" => Some(16),
        _ => None,
    };
    body.lines()
        .filter_map(|l| {
            let (name, t) = l.trim().strip_prefix("pub ")?.split_once(": ")?;
            // the unknown planes (`qx<N>`) are cold, at the end of the struct: they do not compete for the L1d
            if name.starts_with("qx") || name.starts_with("nx") {
                return None;
            }
            let t = t.trim_end_matches(',');
            match t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                Some(a) => {
                    let (e, n) = a.split_once("; ")?;
                    // the X-present counters (`cx`) count as `u32` however narrow they are (lane v9-hpreg): the thresholds were
                    // measured with them wide, and the narrowing (v9-dlayout) took EH1 hiperf from 75.9 KB to 61.6 KB, below
                    // [`BIG_STATE_BYTES`], so the pass switched off (+17 % cycles)
                    let w = if name == "cx" { 4 } else { unit(e)? };
                    Some(w * n.parse::<usize>().ok()?)
                }
                None => unit(t),
            }
        })
        .sum()
}

pub(crate) fn enabled() -> bool {
    mode() != Mode::Off
}

fn env_usize(k: &str, d: usize) -> usize {
    std::env::var(k)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(d)
}

/// Units the schedule places statically, by process index.
pub(crate) struct Facts {
    pub reader_ok: Vec<bool>,
    pub driver_ok: Vec<bool>,
    pub rank: Vec<u32>,
    pub writes: Vec<Vec<VarId>>,
    pub dynamic: Vec<bool>,
    /// Per process: what it reads and writes, for the bit-precise reader/driver conflict test.
    pub reads_set: Vec<carc_analyze::AccessSet>,
    pub writes_set: Vec<carc_analyze::AccessSet>,
    /// Per process with non-blocking writes and no calls: the slots it writes *blocking*. A
    /// non-blocking write lands after every read of the unit, so it cannot change what a
    /// substituted expression reads. `None`: use every write.
    pub blocking: Vec<Option<Vec<carc_analyze::SlotId>>>,
    /// Statically scheduled combinational units (the units of the comb and ico steps).
    pub comb_units: usize,
}

pub(crate) fn facts(design: &Design, lay: &Layout, frozen: &HashSet<usize>) -> Facts {
    let _ = lay;
    let d = design;
    let an = carc_analyze::analyze_design(d, carc_analyze::AnalysisOptions::lean());
    let mut opaque: HashSet<(usize, usize)> = Default::default();
    for (di, def) in d.defs.iter_enumerated() {
        for (vid, _) in def.vars.iter_enumerated() {
            if crate::fast::nat_width(d, di, vid).is_none()
                && crate::fast::nat_array(d, di, vid).is_none()
            {
                opaque.insert((di.index(), vid.index()));
            }
        }
    }
    let so = carc_schedule::SchedOptions {
        boundary: std::env::var_os("CARC_NO_BOUNDARY").is_none(),
        opaque,
        ..Default::default()
    };
    let sch = carc_schedule::schedule(d, &an, &so);
    let top = d.tops[0];
    let da = &an.defs[d.insts[top].def];
    let n = d.defs[DefId::new(0)].procs.len();
    let mut f = Facts {
        reader_ok: vec![false; n],
        driver_ok: vec![false; n],
        rank: vec![0; n],
        writes: vec![Vec::new(); n],
        dynamic: vec![false; n],
        reads_set: Vec::with_capacity(n),
        writes_set: Vec::with_capacity(n),
        blocking: Vec::with_capacity(n),
        comb_units: 0,
    };
    let mut in_loop = vec![false; n];
    let mut next = 0u32;
    for s in sch.ico.iter().chain(sch.comb.iter()) {
        for u in s.units() {
            let i = u.unit.index();
            if i < n {
                f.rank[i] = next;
                next += 1;
                if matches!(s, CombStep::Loop { .. }) {
                    in_loop[i] = true;
                }
            }
        }
    }
    f.comb_units = next as usize;
    #[allow(clippy::needless_range_loop)]
    for i in 0..n {
        let uid = UnitId::new(i);
        let u = &da.units[uid];
        f.reads_set.push(u.reads.clone());
        f.writes_set.push(u.writes.clone());
        let body = &d.defs[DefId::new(0)].bodies[match u.origin {
            carc_analyze::UnitOrigin::Proc(p) => d.defs[DefId::new(0)].procs[p].body,
            carc_analyze::UnitOrigin::Conn { body, .. } => body,
        }];
        f.blocking.push(
            if u.writes_nba.is_empty()
                || body.values.iter().any(|v| {
                    matches!(
                        v.op,
                        Op::Call { .. } | Op::DpiCall { .. } | Op::SysCall(..) | Op::Agg { .. }
                    )
                })
            {
                None
            } else {
                let mut v: Vec<carc_analyze::SlotId> = Vec::new();
                for vd in body.values.iter() {
                    if let Op::Write { place, kind, .. } = &vd.op
                        && !matches!(kind, WriteKind::NonBlocking { .. })
                    {
                        carc_opt::util::place_vars(place, &mut |x| v.push(da.slots.var(x)));
                    }
                }
                Some(v)
            },
        );
        f.dynamic[i] = matches!(sch.placement(top, uid), Placement::Dynamic);
        f.writes[i] = u
            .writes
            .iter()
            .filter_map(|a| da.slots.as_var(a.slot))
            .collect();
        let stateless =
            u.kind == Some(ProcKind::ContAssign) || u.writes.subtract(&u.must_writes).is_empty();
        let pl = sch.placement(top, uid);
        let comb = matches!(pl, Placement::Comb | Placement::Ico);
        let clocked = matches!(pl, Placement::Clocked(_));
        f.reader_ok[i] = !u.incomplete
            && ((comb && u.class == UnitClass::Comb && stateless)
                || (clocked && u.class == UnitClass::Clocked));
        f.driver_ok[i] =
            comb && !in_loop[i] && !u.incomplete && u.class == UnitClass::Comb && stateless;
    }
    for &i in frozen {
        if i < n {
            f.reader_ok[i] = false;
            f.driver_ok[i] = false;
        }
    }
    f
}

/// Substitute wires of `design`. `frozen`: processes (indices in `design`) the pass must not touch. `None` when the design is not eligible or nothing changed.
pub(crate) fn apply(design: &Design, lay: &Layout, frozen: &HashSet<usize>) -> Option<Gated> {
    if !enabled()
        || design.insts.len() != 1
        || design.defs.len() != 1
        || design.tops.len() != 1
        || lay.vpi
        || crate::body::design_has_force(design)
    {
        return None;
    }
    let def = &design.defs[DefId::new(0)];
    let census = std::env::var_os("CARC_GATE_CENSUS").is_some();
    let f = facts(design, lay, frozen);
    let observed: Vec<bool> = def
        .vars
        .iter()
        .map(|v| {
            v.init.is_some()
                || v.attrs.public
                || v.attrs.public_rd
                || v.attrs.forceable
                || (lay.trace.is_some() && !v.attrs.no_trace)
                || match &v.kind {
                    VarKind::Port { .. } | VarKind::Param { .. } => true,
                    VarKind::Net { resolution, .. } => *resolution != Resolution::Wire,
                    VarKind::Variable { .. } => false,
                }
                || design.types.bits_info(v.ty).is_none()
        })
        .collect();
    let mut observed = observed;
    XCLOCK_KEEP.with(|k| {
        for v in k.borrow().iter() {
            if let Some(o) = observed.get_mut(*v) {
                *o = true;
            }
        }
    });
    // v9-eh1c: a two-state design (every definition elaborated two-state, Verilator's model) keeps every one-site arithmetic wire
    // (cap 0: EH1 hiperf 36.3 -> 27.2 G instructions, no code-size cliff there); `CARC_GATE_TS_CAP1=1` gives it the four-state cap
    let two_state = design.defs.iter().all(|d| !d.four_state);
    let budgeted = mode() == Mode::Big
        && std::env::var_os("CARC_NO_GATE_BUDGET").is_none()
        && std::env::var_os("CARC_GATE_BIGSINGLE").is_none()
        && !(two_state && std::env::var_os("CARC_GATE_TS_CAP1").is_some());
    let mut inp = carc_opt::gate::GateInput {
        def: DefId::new(0),
        reader_ok: &f.reader_ok,
        driver_ok: &f.driver_ok,
        rank: &f.rank,
        writes: &f.writes,
        conflict: &|r, p| {
            let c = match &f.blocking[r] {
                None => f.writes_set[r].overlaps(&f.reads_set[p]),
                Some(v) => v.iter().any(|s| f.reads_set[p].touches(*s)),
            };
            if c && census && CONFL.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
                let nm = |s: &carc_analyze::AccessSet| {
                    s.iter()
                        .take(4)
                        .map(|a| {
                            format!(
                                "{}[{}..{}]{}",
                                def.vars[VarId::new(a.slot.index())].name.as_str(),
                                a.lo,
                                a.hi,
                                if a.exact { "" } else { "~" }
                            )
                        })
                        .collect::<Vec<_>>()
                };
                eprintln!(
                    "carc-gate: conflict reader u{r} writes {:?} vs driver u{p} reads {:?}",
                    nm(&f.writes_set[r]),
                    nm(&f.reads_set[p])
                );
            }
            c
        },
        observed: &observed,
        max_dup: env_usize("CARC_GATE_DUP", if mode() == Mode::Full { 2 } else { 0 }),
        max_single: env_usize(
            "CARC_GATE_SINGLE",
            match mode() {
                Mode::Full => 200,
                Mode::Big if std::env::var_os("CARC_GATE_BIGSINGLE").is_some() => usize::MAX,
                Mode::Big if budgeted => 0,
                Mode::Big if two_state && std::env::var_os("CARC_GATE_TS_CAP1").is_none() => 0,
                Mode::Big => 1,
                _ => 0,
            },
        ),
        whole_only: mode() == Mode::Copy,
        sel_arith: false,
        // v9-eh1c: a wire with one read site takes an arithmetic expression of at most one operation in big mode (the reader would
        // wake on every input of a larger expression instead of on the wire); `CARC_GATE_BIGSINGLE=1` restores the old behaviour.
        // Cap 0 is 7.4 % fewer EH1 asic instructions but hiperf then grows past a code-size cliff (text 18.7 -> 24.9 MB, cycles +31 %);
        // caps 1 and 4 keep the footprint (CARC_GATE_SINGLE=n overrides the cap)
        cap_single: mode() == Mode::Big && std::env::var_os("CARC_GATE_BIGSINGLE").is_none(),
        census_only: false,
        keep_cap: 1,
        keep_budget: usize::MAX,
    };
    if budgeted && std::env::var_os("CARC_GATE_SINGLE").is_none() {
        // v9-gatebud: a probe run at cap 1 says how many comb units the design has after the cheap folding; the wires cap 0 keeps
        // on top of that must fit the unit budget
        let mut probe = design.clone();
        let mut pi = carc_opt::gate::GateInput {
            max_single: 1,
            ..inp_clone(&inp)
        };
        pi.keep_budget = usize::MAX;
        let r1 = carc_opt::gate::run(&mut probe, &pi);
        let units1 = f
            .comb_units
            .saturating_sub(r1.stats.removed_procs + r1.stats.dead_units);
        inp.keep_budget = keep_budget(units1, unit_limit());
        if census {
            eprintln!(
                "carc-gate: units {} -> {units1} at cap 1, limit {}, keep budget {}",
                f.comb_units,
                unit_limit(),
                inp.keep_budget
            );
        }
    }
    let mut d2 = design.clone();
    let res = carc_opt::gate::run(&mut d2, &inp);
    if census {
        let st = &res.stats;
        let nd = f.dynamic.iter().filter(|x| **x).count();
        eprintln!(
            "carc-gate: procs {} (dynamic {nd}, reader_ok {}, driver_ok {}), vars {}, single-driver vars {}",
            f.reader_ok.len(),
            f.reader_ok.iter().filter(|x| **x).count(),
            f.driver_ok.iter().filter(|x| **x).count(),
            st.vars,
            st.single_driver
        );
        eprintln!("carc-gate: driver shapes {:?}", st.shapes);
        eprintln!("carc-gate: rejected {:?}", st.rejected);
        eprintln!(
            "carc-gate: substituted {} (dead {}), sites {}, cloned ops {}, other dead units {}, procs removed {}",
            st.substituted, st.dead, st.sites, st.cloned_ops, st.dead_units, st.removed_procs
        );
    }
    if res.stats.substituted == 0 && res.stats.dead_units == 0 {
        return None;
    }
    // clean up the patched bodies (duplicate reads, folded selects)
    carc_opt::optimize(
        &mut d2,
        &carc_opt::Options {
            trace: lay.trace.is_some(),
            ..carc_opt::Options::default()
        },
    );
    Some(Gated {
        design: d2,
        proc_map: res.proc_map,
    })
}

/// Comb units a design may have after the pass (v9-gatebud): the budget aims at `stat::gate_cluster_budget()` clusters (3 072; the dirty
/// walk left its bit tests above that count before v9-bigdw, and the smaller plan stays faster); a cluster holds about three quarters of
/// `cluster_steps()` units after the cut.
pub(crate) fn unit_limit() -> usize {
    if let Some(n) = std::env::var("CARC_GATE_UNIT_LIMIT")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return n;
    }
    crate::stat::gate_cluster_budget() * crate::stat::cluster_steps() * 3 / 4
}

/// How many more wires than the cap-1 plan keeps may stay: the units that fit under `limit`.
pub(crate) fn keep_budget(units_at_cap1: usize, limit: usize) -> usize {
    limit.saturating_sub(units_at_cap1)
}

fn inp_clone<'a>(i: &carc_opt::gate::GateInput<'a>) -> carc_opt::gate::GateInput<'a> {
    carc_opt::gate::GateInput {
        def: i.def,
        reader_ok: i.reader_ok,
        driver_ok: i.driver_ok,
        rank: i.rank,
        writes: i.writes,
        conflict: i.conflict,
        observed: i.observed,
        max_dup: i.max_dup,
        max_single: i.max_single,
        whole_only: i.whole_only,
        sel_arith: i.sel_arith,
        cap_single: i.cap_single,
        census_only: i.census_only,
        keep_cap: i.keep_cap,
        keep_budget: i.keep_budget,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keep_budget_is_the_room_under_the_unit_limit() {
        assert_eq!(keep_budget(14_000, 27_000), 13_000);
        assert_eq!(keep_budget(30_000, 27_000), 0);
        assert_eq!(keep_budget(0, 0), 0);
    }

    #[test]
    fn the_state_size_counts_scalars_and_arrays() {
        let src = "pub struct D0 {\n    pub v1: u8,\n    pub v2: [u64; 3],\n    pub v3: u128,\n    pub q: Vec<u8>,\n}\n";
        assert_eq!(state_bytes(src), 1 + 24 + 16);
        assert_eq!(state_bytes("fn main() {}"), 0);
        // the narrowed X-present counters count as u32: the size must not move with `CARC_NO_CX_NARROW`
        let cx8 = "pub struct D0 {\n    pub v1: u8,\n    pub cx: [u8; 10],\n}\n";
        let cx32 = cx8.replace("[u8; 10]", "[u32; 10]");
        assert_eq!(state_bytes(cx8), 41);
        assert_eq!(state_bytes(cx8), state_bytes(&cx32));
    }

    /// The state size is the logical state: the value planes, the wide variables and the X-present bookkeeping, not the cold
    /// unknown planes and not the encoding of a counter. v9-dlayout narrowed `cx` and EH1 hiperf (75.9 KB) fell under the
    /// threshold; the pass went off and the design lost 17 % (v9-hpreg).
    #[test]
    fn the_mode_follows_the_logical_state_not_the_field_encoding() {
        let body = |cx: &str, qx: &str| {
            format!(
                "pub struct D0 {{\n    pub qv0: u64,\n    pub qv1: [u32; 4000],\n    pub xb: [u8; 4096],\n    pub cx: [{cx}; 9000],\n    pub qx0: {qx},\n    pub nx1: [u64; 1000],\n}}\n"
            )
        };
        let wide = body("u32", "u64");
        for s in [body("u8", "u64"), body("u16", "u64"), body("u32", "u8")] {
            assert_eq!(state_bytes(&s), state_bytes(&wide));
        }
        // 8 + 16 000 + 4 096 + 36 000
        assert_eq!(state_bytes(&wide), 56_104);
        // the sizes of the measured designs (E902, EL2 four-state, EH1 hiperf, EH2 asic, BlackParrot, OpenTitan)
        let modes: Vec<Mode> = [21_669, 47_594, 75_878, 96_803, 192_000, 397_000]
            .into_iter()
            .map(mode_for_state_bytes)
            .collect();
        assert_eq!(
            modes,
            [
                Mode::Off,
                Mode::Off,
                Mode::Big,
                Mode::Big,
                Mode::Big,
                Mode::Off
            ]
        );
    }
}
