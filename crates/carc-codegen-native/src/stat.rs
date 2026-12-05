// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The static partition: per-Definition state structs, one function per (Definition, unit), and
//! the generated `static_eval` that walks the `carc-schedule` schedule (design-v2 sections 3.3
//! and 3.6): triggers are sampled by comparing current and previous values, the units of fired
//! clocked groups run with non-blocking writes going to shadow fields that are then committed,
//! and the combinational steps run in topological order as plain calls (a settle loop only for a
//! strongly connected component).
//!
//! Verilator code read and departures. Read: `V3Sched.cpp` (`schedule`, the `ico`/`act`/`nba`
//! regions and the trigger vector), `V3SchedTiming`-free paths only,
//! `createEvalRegion` (113) and `createEval` (582-660) (the act/nba iteration loop and trigger
//! computation by comparing each trigger's previous expression with its current value),
//! `V3Delayed.cpp` (shadow `__Vdly__` variables, written by the delayed
//! assignment and committed after the clocked logic). Departures: the shadow fields are copied
//! from the live field before every clocked iteration instead of Verilator's "assign shadow at
//! first write" (equal results for whole-variable NBAs, which is what both do; partial NBAs
//! read-modify-write the shadow, which has the live value); the iteration limit is
//! `converge_limit` (10000, `--converge-limit` default 100 in Verilator) because the schedule
//! owns it. Input changes by the dynamic part are applied when it drains (see the kernel hook),
//! so a pulse shorter than one time step is not seen by the static part, as in Verilator.

use crate::fast::{
    ChildMap, FMode, Fast, Funcs, TRIG_ARR, inline_array, nat_array, nat_width, needs_ctx, quad_w,
    tbits, ttyd, ty, tyd, tzero, zero,
};
use crate::ty::{Res, unsup};
use carc_analyze::units::UnitOrigin;
use carc_ir::{Design, Edge, HierRoot, Idx, InstId, Op, Place, PortBinding};
use carc_schedule::{CombStep, DynReason, Placement, Schedule, UnitRef};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

/// What the static partition contributes to the generated crate.
#[derive(Clone)]
pub(crate) struct Plan {
    /// Structs, unit functions, initialisers and `static_eval`.
    pub code: String,
    /// Per-Definition source: its state struct `D<n>`, unit functions and child initialisers.
    /// Self-contained (needs only `PRELUDE_PURE`), so it can live in a group crate.
    pub def_code: BTreeMap<usize, String>,
    /// Definition to the Definitions of its child instances.
    pub deps: BTreeMap<usize, Vec<usize>>,
    /// Native variables of the top Definition: index to width.
    pub nat: HashMap<usize, u32>,
    /// Unpacked arrays of the top Definition stored as native `Vec` fields (index to element
    /// width): only fast-emitted dynamic code may touch them.
    pub nat_arr: HashMap<usize, u32>,
    /// Top variables the static part reads: a dynamic write sets `static_dirty`.
    pub inputs: std::rc::Rc<BTreeSet<usize>>,
    /// Processes of the top Definition run by the static part (not spawned as threads).
    pub skip: BTreeSet<usize>,
    /// Top Definition id.
    pub top_def: usize,
    /// Static units / ops emitted / functions emitted.
    pub units: usize,
    pub ops: usize,
    pub functions: usize,
    /// Ops of the largest unit function.
    pub max_fn_ops: usize,
    /// Top variables only a copy-only port connection writes and only plain dynamic reads use:
    /// the copy is not run; dynamic reads go to the canonical source path (`s.cK.vN`, rooted at
    /// the top state) instead.
    pub lazy: HashMap<usize, String>,
    /// DPI imports the static units call directly (`dpis<i>` wrappers, `dpi_stat.rs`). Their
    /// text refers to the top crate (`dpi_c`, `dpi_user`), so a plan with any is not grouped.
    pub dpi_imports: BTreeSet<usize>,
    /// Exports with a static entry (`dpi_stat::export_*`): non-empty when a `context` import is
    /// called from static code.
    pub dpi_exports: BTreeSet<usize>,
    /// Processes of the top Definition that run as a static prefix plus an event-driven
    /// continuation, by process index. They are not in `skip`: their thread exists but is never
    /// armed.
    pub splits: BTreeMap<usize, SplitProc>,
    /// Associative arrays the static code reaches: (state path, instance, variable). The code
    /// generator of the `World` writes `assoc_ptrs`, which points the state at their cells.
    pub assoc_vars: Vec<(String, usize, usize)>,
    /// Units the emitter could not express, kept on the event kernel (`DynReason::Incomplete`).
    pub forced: usize,
    /// Lane v9-t0e: `(instance, variable, bit 0)` of the nets the event-kernel threads' time-0 edge controls see an edge on
    /// (`carc_interp::t0const::time0_edge_cells`).
    pub t0_const: Vec<(usize, usize, u8)>,
}

/// A static unit whose body suspends (`always @(negedge clk) begin A; #d; B end`): the prefix runs
/// in the static evaluation, the rest as the process's event-driven function (`docs/static-coverage.md`
/// section 4).
#[derive(Clone)]
pub(crate) struct SplitProc {
    /// Ordinal among the split units (state fields `busy<n>`, `sp<n>`, ...).
    pub n: usize,
    /// Statements the thread runs when the activation completes (it does not re-arm).
    pub completion: String,
}

struct SplitUnit {
    n: usize,
    pid: usize,
    /// (`sp` code, statements) per suspension of the prefix.
    epilogue: Vec<(usize, String)>,
}

struct Inst {
    path: String,
    def: carc_ir::DefId,
}

/// A writer unit key `(inst, unit)` and whether all its writes to the variable are non-blocking.
type UnitFlag = ((usize, usize), bool);

/// Units that report on some path (`$display`, `$error`, ...) are skippable while their last run
/// printed nothing and their inputs are unchanged (v8-vx, v8-compat, default since v8-bp3).
/// `CARC_NO_SILENT_SKIP=1` makes them "always" units again.
pub(crate) fn silent_skip_enabled() -> bool {
    std::env::var_os("CARC_NO_SILENT_SKIP").is_none()
}

/// The body of a static concurrent-assertion unit: it asks for the `Pristine` state of the assertion control (`elab/assertion.rs`).
fn is_sva_body(body: &carc_ir::Body) -> bool {
    body.values.iter().any(|vd| {
        matches!(
            &vd.op,
            Op::SysCall(
                carc_ir::SysFn::AssertCtlGet {
                    query: carc_ir::AssertQuery::Pristine,
                    ..
                },
                _
            )
        )
    })
}

/// A static assertion unit (it makes system calls and stores two-state targets in place) keeps the fast body of its first emission
/// when it is emitted again with its direct targets (lane v9-sva2). `CARC_NO_SVA_DUAL=1` restores the old rule.
fn sva_keep_dual() -> bool {
    std::env::var_os("CARC_NO_SVA_DUAL").is_none()
}

fn walk(
    d: &Design,
    inst: InstId,
    path: String,
    out: &mut HashMap<InstId, Inst>,
    kids: &mut ChildMap,
) -> Res<()> {
    let i = &d.insts[inst];
    for pb in &i.ports {
        if matches!(pb, PortBinding::Alias { .. }) {
            return unsup("aliased port in the static path");
        }
    }
    let cd: Vec<carc_ir::DefId> = i.children.iter().map(|c| d.insts[*c].def).collect();
    match kids.get(&i.def) {
        Some(prev) if *prev != cd => {
            return unsup("instances of one Definition with different children");
        }
        Some(_) => {}
        None => {
            kids.insert(i.def, cd);
        }
    }
    out.insert(
        inst,
        Inst {
            path: path.clone(),
            def: i.def,
        },
    );
    for (k, c) in i.children.iter().enumerate() {
        walk(d, *c, format!("{path}.c{k}"), out, kids)?;
    }
    Ok(())
}

/// Largest native array that gets an `arr_sync` function: the whole array is compared with the
/// last reported copy whenever a writer marked it.
const ARRAY_SYNC_MAX: usize = 1024;

fn var_cell(p: &Place) -> Option<usize> {
    match p.root() {
        Some(Place::Var(v)) => Some(v.index()),
        _ => None,
    }
}

/// The variable cells a place stores to or reads: [`var_cell`] of the place, or of every member of
/// an lvalue concatenation `{a, b} = ..` (which has no single root).
fn var_cells(p: &Place, out: &mut Vec<usize>) {
    match p {
        Place::Concat(ps) => ps.iter().for_each(|q| var_cells(q, out)),
        _ => out.extend(var_cell(p)),
    }
}

/// A static unit that cannot run statically: it stays on the event kernel (replanned).
/// `CARC_NATIVE_LOG` names it with the reason (the census of the `Incomplete` units).
/// The guarded data reads of a unit: for every top variable all of whose reads are under facts, the
/// distinct conjunctions (at most two atoms each, the most selective) under which it is read.
fn read_guards(
    rd: &[(String, usize, carc_ir::DefId)],
    facts: &[Vec<crate::guard::Atom>],
    top_def: carc_ir::DefId,
) -> HashMap<usize, Vec<Vec<crate::guard::Atom>>> {
    let mut by: HashMap<usize, Option<Vec<Vec<crate::guard::Atom>>>> = HashMap::new();
    for (i, (pre, v, o)) in rd.iter().enumerate() {
        if pre != "s" || *o != top_def {
            continue;
        }
        let f = facts.get(i).map_or(&[][..], |f| f.as_slice());
        let e = by.entry(*v).or_insert_with(|| Some(Vec::new()));
        if f.is_empty() {
            *e = None;
            continue;
        }
        if let Some(l) = e {
            let mut c: Vec<crate::guard::Atom> = f.to_vec();
            c.sort_by_key(|a| (std::cmp::Reverse(a.score()), *a));
            c.truncate(2);
            c.sort();
            if !l.contains(&c) {
                l.push(c);
            }
            if l.len() > 4 {
                *e = None;
            }
        }
    }
    by.into_iter()
        .filter_map(|(v, l)| l.map(|l| (v, l)))
        .collect()
}

fn unit_failed(key: (usize, usize), why: &str) {
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: unit u{}_{} forced dynamic: {why}",
            key.0, key.1
        );
    }
    UNIT_FAILED.with(|c| c.borrow_mut().push(key));
}

/// Per static unit `(Definition, unit)`: the native variables it reads (prefix, variable, owner)
/// and writes (prefix, variable, owner, non-blocking, partial).
type UnitIo = BTreeMap<
    (usize, usize),
    (
        Vec<(String, usize, carc_ir::DefId)>,
        Vec<(String, usize, carc_ir::DefId, bool, bool)>,
    ),
>;

/// Do the dynamic and the static writers of top variable `v` write disjoint bits, so that the
/// two sides can share its native field? Every dynamic writer needs a unit with exact bit
/// footprints (`dyn_units` as long as `ndyn`: writers without a unit, such as DPI exports and
/// initialisers, count against it), every static writer too, none of the static writers queues a
/// non-blocking write (its shadow commit would take the other side's bits along), and no
/// interval of one side meets one of the other. Writes of different bits commute, and the waiters
/// of the field are told the whole value by whichever side changed it.
#[allow(clippy::too_many_arguments)]
fn bit_disjoint_writers(
    d: &Design,
    an: &carc_analyze::Analysis,
    top_def: carc_ir::DefId,
    v: usize,
    dyn_units: Option<&[Option<usize>]>,
    ndyn: usize,
    statics: &[UnitRef],
    top: InstId,
    fn_io: &UnitIo,
) -> bool {
    if std::env::var_os("CARC_NO_DISJOINT_WRITERS").is_some() {
        return false;
    }
    let da = &an.defs[top_def];
    let var = carc_ir::VarId::new(v);
    let bits = |unit: usize| -> Option<Vec<(u64, u64)>> {
        let mut out = Vec::new();
        for a in da.units[carc_analyze::UnitId::new(unit)].writes.iter() {
            if da.slots.as_var(a.slot) == Some(var) {
                // An inexact interval is the static prefix of a dynamic select: the touched bits
                // lie within it, so it bounds the write for an overlap test (the conflict
                // analysis uses it the same way). `CARC_NO_HULL_DISJOINT=1` refuses it.
                if !a.exact && std::env::var_os("CARC_NO_HULL_DISJOINT").is_some() {
                    return None;
                }
                out.push((a.lo, a.hi));
            }
        }
        (!out.is_empty()).then_some(out)
    };
    let Some(dyn_units) = dyn_units else {
        return false;
    };
    if dyn_units.len() != ndyn {
        return false;
    }
    let mut dbits: Vec<(u64, u64)> = Vec::new();
    for u in dyn_units {
        let Some(u) = u else { return false };
        // An event-driven unit that only forces/releases the variable (a follower of a `force`
        // site, or a forcing process that is dynamic for another variable) leaves the bits to the
        // force mask, as the static ones below do.
        if std::env::var_os("CARC_NO_FORCE_MIXED").is_none()
            && let Some(carc_analyze::Unit {
                origin: carc_analyze::UnitOrigin::Proc(p),
                ..
            }) = da.units.get(carc_analyze::UnitId::new(*u))
        {
            let dd = &d.defs[top_def];
            if forced_only_cells(top_def, &dd.bodies[dd.procs[*p].body]).contains(&v) {
                continue;
            }
        }
        let Some(b) = bits(*u) else { return false };
        dbits.extend(b);
    }
    for st in statics {
        if st.inst != top {
            continue;
        }
        let Some((_, wr)) = fn_io.get(&(top_def.index(), st.unit.index())) else {
            continue;
        };
        let mine: Vec<_> = wr
            .iter()
            .filter(|x| x.0 == "s" && x.1 == v && x.2 == top_def)
            .collect();
        if mine.is_empty() {
            continue;
        }
        if mine.iter().any(|x| x.3) {
            return false;
        }
        // A unit that only forces/releases the variable (a force mask on a native field, honoured
        // by the dynamic stores too) does not compete for its bits (lane v8-cal5;
        // `CARC_NO_FORCE_MIXED=1` restores the refusal).
        if std::env::var_os("CARC_NO_FORCE_MIXED").is_none()
            && let Some(carc_analyze::Unit {
                origin: carc_analyze::UnitOrigin::Proc(p),
                ..
            }) = da.units.get(carc_analyze::UnitId::new(st.unit.index()))
        {
            let dd = &d.defs[top_def];
            if forced_only_cells(top_def, &dd.bodies[dd.procs[*p].body]).contains(&v) {
                continue;
            }
        }
        let Some(sb) = bits(st.unit.index()) else {
            return false;
        };
        if sb
            .iter()
            .any(|(lo, hi)| dbits.iter().any(|(dlo, dhi)| lo < dhi && dlo < hi))
        {
            return false;
        }
    }
    true
}

/// What a cluster needs to know of a dual unit: whether its fast body can leave for the four-state body, and
/// the unknown-plane tests of its entry (the top variable each reads, when it is one, and the `u64` expression).
struct DualRec {
    /// Length of the unit's four-state body text (a size class for the writer-set marks, `umark`).
    slen: usize,
    bail: bool,
    /// The unit has an inline copy of its four-state body, `<name>_q` (`xq.rs`): the slow sequence of a cluster runs it
    /// without the entry test.
    xq: Option<crate::xq::Info>,
    tests: Vec<(Option<usize>, String, bool)>,
    /// The tests of the unit's own entry (`dual_unit`): `tests` with the field-grain test of a variable in place of its whole-variable bitmap
    /// bit (lane v9-xfield2). A guard that stands for the entry of the unit (a run of units of a slow sequence, an arm) uses these; the
    /// guard of a cluster's fast branch keeps `tests`, which it refines over the whole cluster.
    wtests: Option<Vec<(Option<usize>, String, bool)>>,
    /// The fast body as text between the braces (`fuse::unit_body`), for a cluster that inlines it.
    fbody: Option<crate::fuse::UnitBody>,
    /// The fast body as text between the braces with no scan of the state fields (`fuse::unit_body_text`), for a clocked arm that
    /// inlines it (lane v9-crun).
    abody: Option<String>,
}

/// Writer-set unit marks (lane v9-xram, opt-in: `CARC_UMARK=1`, `CARC_NO_UMARK=1` off): a dual unit step of a cluster with a guarded slow
/// sequence gets a bit of `s.um`. Every writer that marks the reader cluster of a variable the unit reads sets the
/// unit's bit with it (the same flag, the same OR: `marks_parts` kind `"um"`), a unit of the same cluster that runs sets
/// the bits of the later units that read what it writes, and the slow sequence runs a unit only when its bit is up
/// (and clears it): a unit none of whose inputs changed since it last ran stores what it already stores.
#[derive(Default)]
struct UmPlan {
    /// step -> bit number in `s.um`
    bit: HashMap<usize, usize>,
    /// step -> bits (of the same word) of the later steps of its cluster that read what it writes
    cons: HashMap<usize, u64>,
    /// cluster -> word of `s.um` that holds the bits of its steps
    word: HashMap<usize, usize>,
    /// number of words of `s.um`
    words: usize,
}

impl DualRec {
    /// The tests of the unit's own entry ([`DualRec::wtests`]), else the recorded ones.
    fn entry_tests(&self) -> &[(Option<usize>, String, bool)] {
        self.wtests.as_deref().unwrap_or(&self.tests)
    }
}

/// The guarded fast branch of a cluster whose steps are all dual units (or plain units): one test of the bitmap
/// bits of everything the cluster reads from outside, then the fast bodies inlined into the cluster function with
/// no per-unit test and no per-store X check (lane v8-xsplitC).
struct FastCl {
    /// The unknown-plane tests of the cluster's outside inputs: (variable, `u64` test, a bitmap bit test).
    tests: Vec<(Option<usize>, String, bool)>,
    /// The unit numbers of the dual units (their calls become `_f` calls where a body is not inlined).
    duals: Vec<usize>,
    /// Step -> fast body text (between the braces) with the checks of the `epi` and local variables cut out.
    fused: HashMap<usize, String>,
    /// Variables that live in the fast branch only (their state is not touched).
    locals: BTreeSet<usize>,
    /// Split variables the fast bodies store whole on every path with the store check cut out: the epilogue
    /// clears their unknown plane and bitmap bit when the bit is set.
    epi: BTreeSet<usize>,
    /// The outputs whose store checks were cut and whose bitmap bits joined the guard (lane v8-xtwin): their unknown planes
    /// are zero at the entry of the fast branch and stay so, so only the guarded slow sequence compares them.
    clean: BTreeSet<usize>,
    /// Some inlined body can leave for its four-state body (`Fast::bail`): the branch is abandoned there (`bail`)
    /// and the cluster's guarded slow sequence runs from its start (every output marked changed).
    bail: bool,
    /// Field-grain tests (lane v9-xfield): the bitmap bits of the variables whose bit tests became plane tests, and the `u64`
    /// plane tests or-ed. The guard tests the bitmap bits of every variable it names first (one counter load), and only when one is
    /// set the plane tests and the remaining tests.
    xf: Option<(BTreeMap<usize, u8>, String)>,
}

thread_local! {
    /// Lane v9-xfield2: the entry tests of the unit `dual_unit` wrapped last (see `DualRec::wtests`).
    #[allow(clippy::type_complexity)]
    static XF_WT: std::cell::RefCell<Option<Vec<(Option<usize>, String, bool)>>> = const { std::cell::RefCell::new(None) };
}

thread_local! {
    /// Lane v9-xfield2: the narrowed read ranges (`unit_reads_of`) of each top variable the unit being wrapped reads; absent: whole or unknown.
    static XF_UNIT: std::cell::RefCell<HashMap<usize, Vec<(u64, u64)>>> = std::cell::RefCell::new(HashMap::new());
}

thread_local! {
    /// Lane v9-xfield2: the top definition and the bits of each of its variables some unit writes (the same set as `xf_written`), for the
    /// entry guards of the unit wrappers (`dual_unit`).
    #[allow(clippy::type_complexity)]
    static XF_WRITTEN: std::cell::RefCell<(Option<carc_ir::DefId>, HashMap<usize, Vec<(u64, u64)>>)> =
        std::cell::RefCell::new((None, HashMap::new()));
}

/// Set [`XF_UNIT`] for the unit `uid` of `def` about to be wrapped: the narrowed read ranges of each top variable in `rd` it reads.
fn set_xf_unit(
    an: &carc_analyze::Analysis,
    def: carc_ir::DefId,
    top_def: carc_ir::DefId,
    uid: carc_analyze::UnitId,
    rd: &[(String, usize, carc_ir::DefId)],
    cfwd: &carc_schedule::fwd::CopyFwd,
) {
    XF_WT.with(|c| *c.borrow_mut() = None);
    XF_UNIT.with(|c| {
        let mut m = c.borrow_mut();
        m.clear();
        if def == top_def {
            let da = &an.defs[def];
            for v in rd.iter().filter(|r| r.0 == "s").map(|r| r.1) {
                if let UnitReads::Ranges(r) = unit_reads_of(da, &da.units[uid], v, cfwd) {
                    m.insert(v, r.into_iter().map(|(a, b, _)| (a, b)).collect());
                }
            }
        }
    });
}

/// The cap of [`xf_extra_ok`]: the most units that may read a variable in part (`CARC_XF_CAP`, default 32).
fn xf_cap() -> usize {
    std::env::var("CARC_XF_CAP")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(32)
}

/// May the field-grain test of the `qw`-bit variable `v` be emitted although every bit of it is written by some unit (lane
/// v9-xfgate2, OPT-IN: `CARC_XFEXTRA=1` at generation time; default off because it is a net loss, see docs/spikes/v9-xfield.md
/// section 6)? Yes for a bus of at most `CARC_XF_QW` (256) bits that at most `CARC_XF_CAP` (32) units read in part and that
/// [`xf_taint`] says an X can reach (`CARC_XF_NOTAINT=1` skips that test). Vortex mini wins (struct buses `*_if.data`, `req_data`
/// with a known header and an X payload: instructions -1.4 %), BlackParrot, Servant, EL2 and E902 pay +0.8..1.3 % instructions.
fn xf_extra_ok(v: usize, qw: u64) -> bool {
    if std::env::var_os("CARC_XFEXTRA").is_none() {
        return false;
    }
    let wmax = std::env::var("CARC_XF_QW")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(256u64);
    qw <= wmax
        && xf_partial_readers(v, qw) <= xf_cap()
        && (std::env::var_os("CARC_XF_NOTAINT").is_some()
            || XF_TAINT.with(|c| c.borrow().as_ref().is_none_or(|t| t.contains(&v))))
}

thread_local! {
    /// Lane v9-xfgate2: per top variable, the (unit, lo, hi) writes of the top definition's units (the gate's writer structure).
    #[allow(clippy::type_complexity)]
    static XF_WU: std::cell::RefCell<HashMap<usize, Vec<(usize, u64, u64, bool)>>> = std::cell::RefCell::new(HashMap::new());
}

thread_local! {
    /// Lane v9-xfgate2: per top variable, the (unit, lo, hi) reads of the top definition's units (narrowed where known).
    #[allow(clippy::type_complexity)]
    static XF_RU: std::cell::RefCell<HashMap<usize, Vec<(usize, u64, u64)>>> = std::cell::RefCell::new(HashMap::new());
}

fn read_units(
    an: &carc_analyze::Analysis,
    top_def: carc_ir::DefId,
) -> HashMap<usize, Vec<(usize, u64, u64)>> {
    let mut m: HashMap<usize, Vec<(usize, u64, u64)>> = HashMap::new();
    let da = &an.defs[top_def];
    for (ui, un) in da.units.iter().enumerate() {
        for a in un.reads_narrow.as_ref().unwrap_or(&un.reads).iter() {
            if let carc_analyze::slots::SlotKind::Var(vv) = &da.slots.slots[a.slot].kind {
                m.entry(vv.index()).or_default().push((ui, a.lo, a.hi));
            }
        }
    }
    m
}

thread_local! {
    /// Lane v9-xfgate2: the top variables an X can reach within a few hops of units from a source of X that no reset removes (see
    /// [`xf_taint`]); `None` until the plan sets it.
    static XF_TAINT: std::cell::RefCell<Option<HashSet<usize>>> = const { std::cell::RefCell::new(None) };
}

/// The variables a literal X / Z or an unwritten storage reaches within `CARC_XF_HOPS` (default 4) hops of units (a unit that reads a
/// reached variable reaches everything it writes): sources are the variables a unit with a literal that has X or Z bits writes, the
/// variables only written through dynamic selects (storage that keeps its X until an entry is written) and the variables no unit
/// writes. A profile-free stand-in for "X persists in this bus": the ungated rule costs code size where X is transient.
fn xf_taint(d: &Design, an: &carc_analyze::Analysis, top_def: carc_ir::DefId) -> HashSet<usize> {
    let dd = &d.defs[top_def];
    let da = &an.defs[top_def];
    let var_of = |a: &carc_analyze::Access| match &da.slots.slots[a.slot].kind {
        carc_analyze::slots::SlotKind::Var(vv) => Some(vv.index()),
        _ => None,
    };
    let mut unit_w: Vec<Vec<usize>> = vec![Vec::new(); da.units.len()];
    let mut writers: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut seeds: HashSet<usize> = HashSet::new();
    for (ui, un) in da.units.iter().enumerate() {
        let bid = match un.origin {
            UnitOrigin::Proc(p) => dd.procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        let has_x = dd.bodies[bid].values.iter().any(|vd| {
            matches!(&vd.op, carc_ir::Op::Const(carc_ir::Const::Bits(b)) if b.unknown.iter().any(|u| *u != 0))
        });
        for set in [&un.writes, &un.writes_nba] {
            for a in set.iter() {
                if let Some(v) = var_of(a) {
                    unit_w[ui].push(v);
                    let e = writers.entry(v).or_default();
                    e.0 += 1;
                    if a.exact {
                        e.1 += 1;
                    }
                    if has_x {
                        seeds.insert(v);
                    }
                }
            }
        }
    }
    for (v, (_, exact)) in &writers {
        if *exact == 0 {
            seeds.insert(*v);
        }
    }
    let mut readers: HashMap<usize, Vec<usize>> = HashMap::new();
    for (ui, un) in da.units.iter().enumerate() {
        for a in un.reads_narrow.as_ref().unwrap_or(&un.reads).iter() {
            if let Some(v) = var_of(a) {
                if !writers.contains_key(&v) {
                    seeds.insert(v);
                }
                readers.entry(v).or_default().push(ui);
            }
        }
    }
    let hops: usize = std::env::var("CARC_XF_HOPS")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(4);
    let mut taint = seeds.clone();
    let mut frontier: Vec<usize> = seeds.into_iter().collect();
    for _ in 0..hops {
        let mut next = Vec::new();
        for v in &frontier {
            for &u in readers.get(v).map(Vec::as_slice).unwrap_or(&[]) {
                for &w in &unit_w[u] {
                    if taint.insert(w) {
                        next.push(w);
                    }
                }
            }
        }
        frontier = next;
    }
    taint
}

/// The number of units of the top definition that read only part of the `qw`-bit variable `v`.
fn xf_partial_readers(v: usize, qw: u64) -> usize {
    XF_RU.with(|c| {
        c.borrow()
            .get(&v)
            .map(|rs| {
                rs.iter()
                    .filter(|(_, a, b)| *a > 0 || *b < qw)
                    .map(|(u, _, _)| *u)
                    .collect::<BTreeSet<_>>()
                    .len()
            })
            .unwrap_or(0)
    })
}

fn written_units(
    an: &carc_analyze::Analysis,
    top_def: carc_ir::DefId,
) -> HashMap<usize, Vec<(usize, u64, u64, bool)>> {
    let mut m: HashMap<usize, Vec<(usize, u64, u64, bool)>> = HashMap::new();
    let da = &an.defs[top_def];
    for (ui, un) in da.units.iter().enumerate() {
        for set in [&un.writes, &un.writes_nba] {
            for a in set.iter() {
                if let carc_analyze::slots::SlotKind::Var(vv) = &da.slots.slots[a.slot].kind {
                    m.entry(vv.index())
                        .or_default()
                        .push((ui, a.lo, a.hi, a.exact));
                }
            }
        }
    }
    m
}

/// Features of the writers of top variable `v` (`qw` bits) against the read ranges `ivs` (lane v9-xfgate2).
#[derive(Default, Debug, Clone, Copy)]
struct XfFeat {
    /// Bits no unit writes.
    unw: u64,
    /// Bits written by no unit exactly (only dynamic-select writers, or none).
    unex: u64,
    /// Distinct writer units.
    nw: usize,
    /// Writers that write the whole variable exactly.
    whole_ex: usize,
    /// Writers with an inexact (dynamic select) write.
    inex: usize,
    /// Writers touching the read bits.
    touch: usize,
    /// Read bits.
    rb: u64,
    /// Bits outside the read bits that no writer touching the read bits writes.
    indep: u64,
}

fn xf_features(v: usize, qw: u64, ivs: &[(u64, u64)]) -> XfFeat {
    let rbit = |m: &mut Vec<bool>, a: u64, b: u64| {
        for x in a..b.min(qw) {
            m[x as usize] = true;
        }
    };
    let mut read = vec![false; qw as usize];
    for &(a, b) in ivs {
        rbit(&mut read, a, b);
    }
    let mut wrt = vec![false; qw as usize];
    let mut wex = vec![false; qw as usize];
    let mut tw = vec![false; qw as usize];
    let mut units: BTreeSet<usize> = BTreeSet::new();
    let mut whole: BTreeSet<usize> = BTreeSet::new();
    let mut inex: BTreeSet<usize> = BTreeSet::new();
    let mut touch: BTreeSet<usize> = BTreeSet::new();
    XF_WU.with(|c| {
        let c = c.borrow();
        let ws = c.get(&v).map(Vec::as_slice).unwrap_or(&[]);
        for &(u, a, b, ex) in ws {
            units.insert(u);
            rbit(&mut wrt, a, b);
            if ex {
                rbit(&mut wex, a, b);
                if a == 0 && b >= qw {
                    whole.insert(u);
                }
            } else {
                inex.insert(u);
            }
            if (a..b.min(qw)).any(|x| read[x as usize]) {
                touch.insert(u);
            }
        }
        for &(u, a, b, _) in ws {
            if touch.contains(&u) {
                rbit(&mut tw, a, b);
            }
        }
    });
    XfFeat {
        unw: wrt.iter().filter(|x| !**x).count() as u64,
        unex: wex.iter().filter(|x| !**x).count() as u64,
        nw: units.len(),
        whole_ex: whole.len(),
        inex: inex.len(),
        touch: touch.len(),
        rb: read.iter().filter(|x| **x).count() as u64,
        indep: (0..qw as usize).filter(|&i| !tw[i] && !read[i]).count() as u64,
    }
}

/// The bits of each top variable some unit of the top definition writes (blocking or nonblocking).
fn written_bits(
    an: &carc_analyze::Analysis,
    top_def: carc_ir::DefId,
) -> HashMap<usize, Vec<(u64, u64)>> {
    let mut m: HashMap<usize, Vec<(u64, u64)>> = HashMap::new();
    let da = &an.defs[top_def];
    for un in da.units.iter() {
        for set in [&un.writes, &un.writes_nba] {
            for a in set.iter() {
                if let carc_analyze::slots::SlotKind::Var(vv) = &da.slots.slots[a.slot].kind {
                    m.entry(vv.index()).or_default().push((a.lo, a.hi));
                }
            }
        }
    }
    m
}

/// The entry test of a unit wrapper over the unknown plane of `v` (lane v9-xfield2, default on, `CARC_NO_XF2=1` off at generation time):
/// the unit's fast body reads only the constant parts `ivs` of `v` (`XSpan::Bits`, exact: the fast body leaves nothing of `v` unread),
/// and some bit of `v` outside them is never written, so the whole-variable bitmap bit is set for the whole run while those parts
/// are known. LRM 6.8 / 11.4: a result is X only where an operand bit it depends on is X or Z. The test is `if <bit> != 0 { planes & mask }`:
/// while the variable is clean (the common case) it is the one bitmap load, as before. `None`: keep the whole-variable test.
fn xf2_entry_test(def: carc_ir::DefId, v: usize, qw: u32) -> Option<String> {
    if std::env::var_os("CARC_NO_XF2").is_some() || std::env::var_os("CARC_NO_XFIELD").is_some() {
        return None;
    }
    let ivs = XF_UNIT.with(|c| c.borrow().get(&v).cloned());
    if std::env::var_os("CARC_XF2_LOG").is_some() {
        eprintln!("XF2T v{v} ranges={ivs:?}");
    }
    let ivs = ivs?;
    let ivs = &ivs[..];
    if ivs.is_empty() {
        return None;
    }
    if std::env::var_os("CARC_XFG_LOG").is_some() {
        let f = xf_features(v, u64::from(qw), ivs);
        eprintln!(
            "XFG UE v{v} qw={qw} rb={} nr={} unw={} nw={} whole={} touch={} unex={} inex={} indep={} nrd={}",
            f.rb,
            ivs.len(),
            f.unw,
            f.nw,
            f.whole_ex,
            f.touch,
            f.unex,
            f.inex,
            f.indep,
            xf_partial_readers(v, u64::from(qw))
        );
    }
    // (the split fields `s.qx<v>` exist for the two-plane variables of the top definition that have a native field; the struct is
    // emitted after the units, so `qsplit_w` does not know them yet)
    let qw = u64::from(qw);
    let bit = crate::fast::xb_test("s", v)?;
    let words = qw.div_ceil(64) as usize;
    let mut seen = vec![0u64; words];
    let mut limbs = vec![0u64; words];
    let mark = |m: &mut Vec<u64>, a: u64, b: u64| {
        for x in a..b.min(qw) {
            m[(x / 64) as usize] |= 1u64 << (x % 64);
        }
    };
    for &(a, b) in ivs {
        mark(&mut limbs, a, b);
    }
    seen.clone_from(&limbs);
    let all = XF_WRITTEN.with(|c| {
        let c = c.borrow();
        if c.0 != Some(def) {
            return false;
        }
        for &(a, b) in c.1.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
            mark(&mut seen, a, b);
        }
        true
    });
    if std::env::var_os("CARC_XF2_LOG").is_some() {
        eprintln!("XF2V v{v} all={all}");
    }
    let ue_all = std::env::var_os("CARC_XFIELD_ALL").is_some()
        || std::env::var_os("CARC_XFALL_UE").is_some();
    if !all && !ue_all {
        return None;
    }
    let covered = |m: &[u64]| m.iter().map(|l| u64::from(l.count_ones())).sum::<u64>();
    if covered(&limbs) == 0 || covered(&limbs) >= qw {
        return None;
    }
    if !ue_all && covered(&seen) >= qw {
        return None;
    }
    // (`CARC_XF2_UNSAFE=lowbit`, UNSOUND, for the reducer that proves the test matters: only the lowest read bit is tested)
    if std::env::var("CARC_XF2_UNSAFE").is_ok_and(|x| x == "lowbit") {
        let first = limbs.iter().position(|l| *l != 0)?;
        let low = limbs[first] & limbs[first].wrapping_neg();
        limbs.iter_mut().for_each(|l| *l = 0);
        limbs[first] = low;
    }
    let plane = if qw <= u64::from(crate::fast::MAX_QUAD) {
        format!("((s.qx{v} as u64) & {:#x}u64)", limbs[0])
    } else {
        let terms: Vec<String> = limbs
            .iter()
            .enumerate()
            .filter(|(_, m)| **m != 0)
            .map(|(i, m)| format!("(s.qx{v}[{i}] & {m:#x}u64)"))
            .collect();
        format!("({})", terms.join(" | "))
    };
    Some(format!("(if {bit} != 0 {{ {plane} }} else {{ 0u64 }})"))
}

thread_local! {
    /// `CARC_XSPEC_STATS=3` (lane v9-xdom, measurement only): the bitmap-bit tests of the top variables the unit being wrapped writes.
    static XS_OUT_TESTS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The unit `name` as two functions behind one entry: `slow` (the four-state emitter's code, now
/// `<name>_s`) and `ftext` (the same unit as integer code, `<name>_f`), chosen by one test of the
/// unknown planes of the two-plane variables the unit reads. On known inputs every operation equals
/// its two-state counterpart and the fast body has no operation that creates X (`xbirth`), so both
/// give the same result; a variable stored by the fast body gets a zero unknown plane.
#[allow(clippy::too_many_arguments)]
fn dual_unit(
    d: &Design,
    def: carc_ir::DefId,
    name: &str,
    slow: String,
    ftext: &str,
    rd: &[(String, usize, carc_ir::DefId)],
    frd: &[(String, usize, carc_ir::DefId)],
    xreads: &[(String, usize, carc_ir::DefId, crate::fast::XSpan)],
    class: &carc_analyze::UnitClass,
    body: &carc_ir::Body,
    recs: &mut Vec<(Option<usize>, String, bool)>,
    lazy: Option<(&str, &str, &str)>,
) -> String {
    let head = format!("pub fn {name}(");
    let Some(i) = slow.find(&head) else {
        return slow;
    };
    // the parameter list and what follows it: only the plain `{` body is wrapped
    let Some(close) = slow[i..].find(") {\n").map(|j| i + j) else {
        return slow;
    };
    let params = &slow[i + head.len()..close];
    let args: Vec<&str> = params
        .split(',')
        .filter_map(|p| p.split(':').next())
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .collect();
    let first = if matches!(
        class,
        carc_analyze::UnitClass::Comb | carc_analyze::UnitClass::Latch
    ) {
        body.written_first_vars()
    } else {
        Vec::new()
    };
    let mut tests: Vec<String> = Vec::new();
    // the arrays whose bit guards the unit: the four-state body counts its entries (`fast::xarr_tick`)
    let mut ticks: Vec<usize> = Vec::new();
    // which of `tests` read the X-present bitmap (the guard `xn != 0 && ..` covers those); the others scan planes
    let mut bit_tests: BTreeSet<String> = BTreeSet::new();
    // lane v9-xfield2: whole-variable bitmap test -> the field-grain test this wrapper uses instead (the recorded test stays the bit)
    let mut xf2: HashMap<String, String> = HashMap::new();
    let mut wrecs: Vec<(Option<usize>, String, bool)> = Vec::new();
    // `CARC_XSPEC_STATS=2`: per test the attribution tuple (field address, variable name, test)
    let mut attr: Vec<String> = Vec::new();
    for (pre, v, o) in rd {
        let vid = carc_ir::VarId::new(*v);
        // the reads the fast body made of this variable: when every one of them is a recorded
        // constant part, only those parts need to be known to take the fast body
        let mine: Vec<&crate::fast::XSpan> = xreads
            .iter()
            .filter(|x| x.0 == *pre && x.1 == *v && x.2 == *o)
            .map(|x| &x.3)
            .collect();
        let mut nfast = frd
            .iter()
            .filter(|x| x.0 == *pre && x.1 == *v && x.2 == *o)
            .count();
        // the reads that the fast body tests itself when the other operand of an `&&`, `||`, `&` or `|` does not decide the
        // result (lane v9-dom) are not tested at the entry
        let nlazy = mine
            .iter()
            .filter(|x| matches!(x, crate::fast::XSpan::Lazy(_)))
            .count();
        let mine: Vec<&crate::fast::XSpan> = mine
            .into_iter()
            .filter(|x| !matches!(x, crate::fast::XSpan::Lazy(_)))
            .collect();
        nfast -= nlazy.min(nfast);
        // the variables of the lazy reads are guarded at the entry once their fast-body tests lose (`fast::xd_helpers`)
        let mut lazy_ts: Vec<String> = Vec::new();
        if nlazy > 0 && crate::fast::xdom_adapt_on() {
            for x in xreads
                .iter()
                .filter(|x| x.0 == *pre && x.1 == *v && x.2 == *o)
            {
                if let crate::fast::XSpan::Lazy(inner) = &x.3
                    && let Some((t, b)) =
                        crate::fast::dom_test(d, def, &(x.0.clone(), x.1, x.2, (**inner).clone()))
                {
                    let t = crate::fast::xd_entry(pre, b, &t, None);
                    if !lazy_ts.contains(&t) {
                        lazy_ts.push(t);
                    }
                }
            }
        }
        if mine.is_empty() && nlazy > 0 {
            for t in lazy_ts {
                if !tests.contains(&t) {
                    recs.push(((pre == "s").then_some(*v), t.clone(), false));
                    tests.push(t);
                }
            }
            continue;
        }
        let precise = !mine.is_empty()
            && mine.len() == nfast
            && !mine.contains(&&crate::fast::XSpan::All)
            && std::env::var_os("CARC_NO_XSPEC_PARTS").is_none();
        let mut ts: Vec<String> = Vec::new();
        let mut ts_bit = false;
        if let Some(qw) = crate::fast::quad_arr(d, *o, vid) {
            // lane v9-xcen: reads at a run-time index that the fast body checks itself (`XSpan::Dyn`: it leaves for the four-state
            // body when the element it selects has an unknown bit) need no entry test of the array's bit: the entry tests the
            // elements read at constant positions only
            let mut dyn_only = false;
            if precise {
                let mut es: Vec<usize> = mine
                    .iter()
                    .filter_map(|x| match x {
                        crate::fast::XSpan::Elem(i) => Some(*i),
                        _ => None,
                    })
                    .collect();
                es.sort_unstable();
                es.dedup();
                if es.len() <= 8 {
                    ts.extend(
                        es.iter()
                            .map(|i| crate::fast::xarr_elem_test(pre, *v, *i, qw)),
                    );
                    dyn_only = es.is_empty() && mine.contains(&&crate::fast::XSpan::Dyn);
                }
            }
            if dyn_only
                && pre == "s"
                && *o == def
                && crate::fast::xarr_adapt_on()
                && let (Some(bt), Some(b)) = (crate::fast::xb_test(pre, *v), crate::fast::xbit(*v))
            {
                // lane v9-dom: an array whose reads hit an unknown element too often (`fast::xd_helpers`) sends its readers to the
                // four-state body at the entry again, which then counts and rescans
                ts.push(crate::fast::xd_entry(
                    pre,
                    b,
                    &format!("{bt} != 0"),
                    Some(*v),
                ));
            }
            if ts.is_empty() && !dyn_only {
                // one bit of the X-present bitmap for the whole array (lane v8-xarr); the entry of the four-state body
                // counts and rescans (`fast::xarr_helpers`)
                match crate::fast::xb_test(pre, *v) {
                    Some(b) if pre == "s" && *o == def && crate::fast::xarr_on() => {
                        ts.push(b);
                        ts_bit = true;
                        ticks.push(*v);
                    }
                    _ => ts.push(crate::fast::xarr_unk_test(pre, *v, qw)),
                }
            }
        } else if let Some(qw) = quad_w(d, *o, vid) {
            if *o == def && pre == "s" && first.iter().any(|x| x.index() == *v) {
                continue;
            }
            if std::env::var_os("CARC_XF2_LOG").is_some() {
                eprintln!(
                    "XF2 {name} v{v} pre={pre} precise={precise} mine={mine:?} nfast={nfast}"
                );
            }
            if precise
                && pre == "s"
                && nat_width(d, *o, vid).is_some()
                && mine
                    .iter()
                    .all(|x| matches!(x, crate::fast::XSpan::Bits(..)))
                && let Some(t) = xf2_entry_test(*o, *v, qw)
            {
                if let Some(b) = crate::fast::xb_test(pre, *v) {
                    xf2.insert(b, t.clone());
                }
                ts.push(t);
            }
            if ts.is_empty() && precise && qw > crate::fast::MAX_QUAD {
                // the unknown limbs that cover the bits read
                let k = qw.div_ceil(64) as u64;
                let mut ranges: Vec<(u64, u64)> = mine
                    .iter()
                    .filter_map(|x| match x {
                        crate::fast::XSpan::Bits(lo, hi) if hi > lo => {
                            Some((lo / 64, (hi - 1) / 64))
                        }
                        _ => None,
                    })
                    .collect();
                ranges.sort_unstable();
                ranges.dedup();
                if ranges.len() <= 8 {
                    ts.extend(ranges.iter().map(|(a, b)| {
                        // limbs of the unknown plane `qx<N>`
                        // the limbs cover the whole plane: the plane is non-zero exactly when the bitmap bit is set
                        // (the invariant `CARC_XB_CHECK` verifies), so the test is the bit, not a scan of the limbs
                        if *a == 0
                            && *b + 1 == k
                            && std::env::var_os("CARC_NO_WHOLE_PLANE_BIT").is_none()
                            && let Some(bt) = crate::fast::xb_test(pre, *v)
                        {
                            return bt;
                        }
                        let t = if a == b {
                            format!("{pre}.qx{v}[{a}]")
                        } else {
                            format!("({pre}.qx{v}[{a}..={b}].iter().fold(0u64, |a, e| a | *e))")
                        };
                        // the limbs are read only when the bitmap says the plane may be non-zero
                        match crate::fast::xb_test(pre, *v) {
                            Some(b) => format!("(if {b} != 0 {{ {t} }} else {{ 0u64 }})"),
                            None => t,
                        }
                    }));
                    ts_bit = crate::fast::xbit(*v).is_some();
                }
            }
            if ts.is_empty() {
                match crate::fast::xb_test(pre, *v) {
                    Some(b) => {
                        ts.push(b);
                        ts_bit = true;
                    }
                    None => ts.push(crate::fast::qf_unk_test(pre, *v, qw)),
                }
            }
        } else {
            continue;
        }
        ts.extend(lazy_ts);
        for t in ts {
            if !tests.contains(&t) {
                attr.push(format!(
                    "(&{pre}.v{v} as *const _ as usize, \"{}.{}\", {t} != 0)",
                    d.defs[*o].name, d.defs[*o].vars[vid].name
                ));
                // a field-grain wrapper test is recorded as the whole-variable bit it refines (the clusters refine it themselves)
                match xf2.iter().find(|(_, r)| **r == t) {
                    Some((b, _)) => {
                        wrecs.push((Some(*v), t.clone(), false));
                        recs.push((Some(*v), b.clone(), true));
                        bit_tests.insert(b.clone());
                    }
                    None => {
                        wrecs.push(((pre == "s").then_some(*v), t.clone(), ts_bit));
                        recs.push(((pre == "s").then_some(*v), t.clone(), ts_bit));
                        if ts_bit {
                            bit_tests.insert(t.clone());
                        }
                    }
                }
                tests.push(t);
            }
        }
    }
    // The fast body is the code that runs: a small one is inlined into the cluster function (a call, the
    // spills around it and the reload of the state cost several times what a unit of a few operations does,
    // measured on VeeR-EL2: 55 instructions per entry against 14 for the two-state model); the four-state
    // body is rare and stays out of line (`CARC_NO_XINLINE=1` keeps the old attributes).
    let inline_fast = std::env::var_os("CARC_NO_XINLINE").is_none();
    let q_text = if crate::xq::eligible(&slow, name) {
        crate::xq::inline_copy(&slow, name)
    } else {
        None
    };
    let slow = slow.replacen(&head, &format!("fn {name}_s("), 1);
    // wide variables filled piece by piece are held in a local and stored once (`CARC_NO_QACC=1` off)
    let slow = crate::qacc::accumulate(&slow, name);
    let slow = if ticks.is_empty() {
        slow
    } else {
        let sig = format!("fn {name}_s(");
        match slow
            .find(&sig)
            .and_then(|i| slow[i..].find(") {\n").map(|j| i + j + 4))
        {
            Some(at) => {
                let st = args.first().copied().unwrap_or("s");
                // one tick per array: a unit that reads an array twice enters its four-state body once
                let mut seen: Vec<usize> = Vec::new();
                let t: String = ticks
                    .iter()
                    .filter(|v| {
                        !crate::fast::xat_cheap() || {
                            let fresh = !seen.contains(v);
                            seen.push(**v);
                            fresh
                        }
                    })
                    .map(|v| format!("{}\n", crate::fast::xarr_tick(st, *v)))
                    .collect();
                let mut slow = slow;
                slow.insert_str(at, &t);
                slow
            }
            None => slow,
        }
    };
    let slow = if inline_fast {
        slow.replacen("#[inline]\n", "#[inline(never)]\n", 1)
    } else {
        slow
    };
    let ftext = ftext.replacen(&format!("pub fn {name}_f("), &format!("fn {name}_f("), 1);
    let ftext = if inline_fast {
        ftext.replacen("#[inline]\n", "#[inline(always)]\n", 1)
    } else {
        ftext
    };
    if lazy.is_none() {
        XF_WT.with(|c| *c.borrow_mut() = Some(wrecs));
    }
    let call = args.join(", ");
    // The tests of the bitmap bit of a whole variable (a clean unknown plane, the common test) are merged by 8-byte word of the
    // bitmap: one masked `u64` load for the bits of a word, not one masked byte load for each (a unit that tests twelve
    // variables of one module tests two or three words). `CARC_NO_UXWORD=1` (generation time) keeps the byte tests.
    let (tests, bit_tests) = if std::env::var_os("CARC_NO_UXWORD").is_none() {
        let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
        let mut rest: Vec<String> = Vec::new();
        let mut nb = 0usize;
        for (v, t, isbit) in recs.iter() {
            if let Some(r) = xf2.get(t) {
                rest.push(r.clone());
            } else if let Some(v) = v
                && *isbit
                && crate::fast::xb_test("s", *v).as_ref() == Some(t)
                && let Some((byte, mask)) = crate::fast::xb_byte_mask(*v)
            {
                *bits.entry(byte).or_default() |= mask;
                nb += 1;
            } else {
                rest.push(t.clone());
            }
        }
        if nb >= 2 {
            let merged = unit_xany(&bits);
            let mut bt: BTreeSet<String> = bit_tests
                .iter()
                .filter(|t| rest.contains(*t))
                .cloned()
                .collect();
            bt.insert(merged.clone());
            rest.insert(0, merged);
            (rest, bt)
        } else {
            (tests, bit_tests)
        }
    } else {
        (tests, bit_tests)
    };
    let stats = std::env::var_os("CARC_XSPEC_STATS").is_some();
    // Lane v10-hotsel: the recorder build marks the cluster run that takes a unit's four-state body (`xres::slow_mark`)
    let rec_slow = !stats && crate::xres::recorder_wanted() && !crate::tiers::active();
    let hit = |slow: bool| {
        if stats {
            let id: String = name.rsplit('_').next().unwrap_or("0").to_string();
            format!("carcilator_rt::native::quad::xs_hit({id}, {slow}); ")
        } else if rec_slow {
            // lane v10-formsel: per-unit counts (`xres::unit_mark`), the key of `name` (`u<def>_<unit>`)
            match crate::xres::unit_key(name) {
                Some(k) => format!(
                    "#[cfg(carc_xres)] carcilator_rt::native::xres::unit_mark({k}, {slow}); "
                ),
                None if slow => {
                    "#[cfg(carc_xres)] carcilator_rt::native::xres::slow_mark(); ".to_string()
                }
                None => "#[cfg(carc_xres)] carcilator_rt::native::xres::unit_fast(1); ".to_string(),
            }
        } else {
            String::new()
        }
    };
    let attribute = std::env::var("CARC_XSPEC_STATS").is_ok_and(|v| v == "2" || v == "3");
    let out_ct = std::env::var("CARC_XSPEC_STATS").is_ok_and(|v| v == "3");
    let out_test = XS_OUT_TESTS.with(|c| c.borrow().join(" | "));
    // lane v9-xdom: a run that no entry test sends to the four-state body takes the lazy fast body `{name}_fl` only while a variable
    // whose unknown bits it tests there may hold one (`lz`); otherwise the plain fast body
    let fast_call = match lazy {
        Some((_, lz, ox)) => format!(
            "if {lz} {{ if {ox} {{ {name}_s({call}) }} else {{ {name}_fl({call}) }} }} else {{ {name}_f({call}) }}"
        ),
        None => format!("{name}_f({call})"),
    };
    // `CARC_XUNIT=1` (generation time, measurement only; lane v8-xlive): per unit, how often it ran with an input changed since its
    // previous run and how often with none (`quad::xu_enter`), for the fast and the four-state body separately.
    let xunit = std::env::var_os("CARC_XUNIT").is_some();
    let xu_ins: String = if xunit {
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        rd.iter()
            .filter(|(pre, v, o)| {
                pre == "s"
                    && *o == def
                    && crate::fast::nat_array(d, *o, carc_ir::VarId::new(*v)).is_none()
                    && crate::fast::quad_arr(d, *o, carc_ir::VarId::new(*v)).is_none()
                    && seen.insert(*v)
            })
            .map(|(_, v, _)| {
                let px = crate::fast::plane_x(*v).map_or("&[][..]".to_string(), |(x, _, _)| {
                    format!("carcilator_rt::native::quad::xw_raw(&{x})")
                });
                format!(
                    "(carcilator_rt::native::quad::xw_raw(&{}), {px}),",
                    crate::fast::plane_val(*v)
                )
            })
            .collect()
    } else {
        String::new()
    };
    let sel = if xunit && !attribute {
        let id: String = name.rsplit('_').next().unwrap_or("0").to_string();
        let cond = if tests.is_empty() {
            "false".to_string()
        } else {
            guard_text(&tests, &bit_tests)
        };
        format!(
            "let sl = {cond}; carcilator_rt::native::quad::xu_enter({id}, sl, &[{xu_ins}]); if sl {{ {name}_s({call}) }} else {{ {fast_call} }}"
        )
    } else if attribute && !tests.is_empty() {
        format!(
            "if carcilator_rt::native::quad::xs_run(\"{name}\", &[{}]) {{ {name}_s({call}); {} }} else {{ {fast_call} }}",
            attr.join(", "),
            if out_ct {
                let t = if out_test.is_empty() {
                    "0u64".to_string()
                } else {
                    out_test.clone()
                };
                format!("carcilator_rt::native::quad::xs_out(\"{name}\", ({t}) != 0);")
            } else {
                String::new()
            }
        )
    } else if tests.is_empty() {
        format!("{}{fast_call}", hit(false))
    } else {
        format!(
            "if {} {{ {}{name}_s({call}) }} else {{ {}{fast_call} }}",
            guard_text(&tests, &bit_tests),
            hit(true),
            hit(false)
        )
    };
    let wrap_attr = if inline_fast {
        "#[inline(always)]"
    } else {
        "#[inline]"
    };
    // plane-closed unit (`xq.rs`): the inline copy of the four-state body that a guarded slow sequence runs without the entry test
    let qcopy = if tests.is_empty() {
        String::new()
    } else {
        q_text.unwrap_or_default()
    };
    let lazy_text = lazy.map_or("", |l| l.0);
    format!(
        "{slow}\n{qcopy}\n{ftext}\n{lazy_text}\n{wrap_attr}\npub fn {name}({params}) {{\n{sel}\n}}\n"
    )
}

/// The test that sends a run of plane-closed units (`xq.rs`) of a slow sequence to their inline four-state bodies: the unknown-plane tests of
/// everything the units read, as the entry of the unit would make them (the bitmap bits merged by byte and word), or-ed. Empty when
/// no unit has a test.
fn xq_guard(dual_info: &BTreeMap<(usize, usize), DualRec>, tdef: usize, units: &[usize]) -> String {
    let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
    let mut other: Vec<String> = Vec::new();
    for n in units {
        let Some(r) = dual_info.get(&(tdef, *n)) else {
            continue;
        };
        for (v, t, isbit) in r.entry_tests() {
            match (v, isbit) {
                (Some(v), true) if crate::fast::xb_test("s", *v).as_ref() == Some(t) => {
                    if let Some((byte, mask)) = crate::fast::xb_byte_mask(*v) {
                        *bits.entry(byte).or_default() |= mask;
                        continue;
                    }
                    if !other.contains(t) {
                        other.push(t.clone());
                    }
                }
                _ => {
                    if !other.contains(t) {
                        other.push(t.clone());
                    }
                }
            }
        }
    }
    let mut g: Vec<String> = Vec::new();
    if !bits.is_empty() {
        g.push(unit_xany(&bits));
    }
    g.extend(other);
    if g.is_empty() {
        String::new()
    } else {
        // (no `xl` hint: inside a slow sequence an unknown bit is present somewhere, the layout is left to the compiler)
        format!("(({}) != 0)", g.join(" | "))
    }
}

/// The condition that sends a unit or a cluster to its four-state body: the tests that read the X-present bitmap
/// (`bit_tests`) and the plane scans are both plain tests (no count precheck: it was one more branch per site).
fn guard_text(tests: &[String], bit_tests: &BTreeSet<String>) -> String {
    let (b, o): (Vec<&String>, Vec<&String>) = tests.iter().partition(|t| bit_tests.contains(*t));
    let join = |v: &[&String]| v.iter().map(|t| t.as_str()).collect::<Vec<_>>().join(" | ");
    let c = match (b.is_empty(), o.is_empty()) {
        (_, true) => format!("({}) != 0", join(&b)),
        (true, false) => format!("({}) != 0", join(&o)),
        (false, false) => format!("((({}) != 0) || ({}) != 0)", join(&b), join(&o)),
    };
    format!("carcilator_rt::native::quad::xl({c})")
}

/// The `u64` expression that is non-zero when a bit of `bits` of the X-present bitmap is set, for a guard of a clocked arm or one of its
/// units (lane v9-xarm): the counter `s.cx[k]` of the set when the counters are on (`xflip` keeps it), else the masked loads of the
/// bitmap. `CARC_NO_XARM_CX=1` (generation time) keeps the loads for these guards.
fn arm_xany(bits: &BTreeMap<usize, u8>) -> String {
    if std::env::var_os("CARC_NO_XARM_CX").is_some() {
        return crate::fast::xb_any("s", bits);
    }
    XSets.any(bits)
}

/// The guard of a unit entry or of a run of units of a slow sequence over the bitmap bits `bits` (lane v9-xseq): when the bits span
/// two or more 8-byte words of the bitmap (`CARC_XUNIT_CX_WORDS=<n>` sets the minimum, default 2) the maintained counter `s.cx[k]` of the
/// set (one load and a compare; `xflip` keeps it), else the masked load. `CARC_NO_XUNIT_CX=1` (generation time) keeps the loads.
fn unit_xany(bits: &BTreeMap<usize, u8>) -> String {
    let min: usize = std::env::var("CARC_XUNIT_CX_WORDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(2);
    let words: BTreeSet<usize> = bits.keys().map(|b| b / 8).collect();
    if std::env::var_os("CARC_NO_XUNIT_CX").is_some() || words.len() < min {
        return crate::fast::xb_any("s", bits);
    }
    XSets.any(bits)
}

/// The commits of one bit of `ccm` behind one test of the bitmap bits of their targets and shadows (lane v9-crun): when none of the
/// variables or their shadows may hold an unknown bit every commit copies the value plane alone. `t` is the merged text (one commit
/// per line); a line that is not a commit of a split target leaves it as it is.
fn xcommit_guard(t: &str, fast: &HashMap<String, (String, usize)>) -> String {
    let mut ft = String::new();
    let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
    let mut any = false;
    for l in t.split_inclusive('\n') {
        if l.trim().is_empty() {
            continue;
        }
        match fast.get(l.trim()) {
            Some((f, v)) => {
                let Some((byte, mask)) = crate::fast::xb_byte_mask(*v) else {
                    return t.to_string();
                };
                *bits.entry(byte).or_default() |= mask;
                ft.push_str(f);
                any = true;
            }
            None => return t.to_string(),
        }
    }
    if !any {
        return t.to_string();
    }
    let g = format!(
        "carcilator_rt::native::quad::xl((({}) | ({})) != 0)",
        crate::fast::bm_any("s", "nb", &bits),
        arm_xany(&bits)
    );
    format!("    if {g} {{\n{t}    }} else {{\n{ft}    }}\n")
}

/// Source bytes of X-free arm copies a design may carry (lane v9-c906c). Every dispatch bit whose units all have an X-free branch repeats those
/// branches behind one guard (`arm_bit_guard`); the repetition is straight-line code that runs only while its inputs hold no unknown bit.
/// On a design whose executed code already exceeds the L2 (XuanTie-C906: 1.2 MB of executed lines against 1 MB, 77 L1i fills from beyond
/// the L2 per 1 000 instructions against 11 for Verilator) the copies are what pushes it over: without them the beyond-L2 fills fall by a
/// tenth for 1 % more instructions. `CARC_XARM_BIT_BUDGET=<bytes>` sets it (0 = no limit, the rule of v9-crun as it was).
fn arm_bit_budget() -> usize {
    std::env::var("CARC_XARM_BIT_BUDGET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .map_or(ARM_BIT_BUDGET, |v| if v == 0 { usize::MAX } else { v })
}

/// Default of [`arm_bit_budget`].
const ARM_BIT_BUDGET: usize = 1 << 20;

/// The dispatch bits whose X-free arm copy is left out so that the copies kept total at most [`arm_bit_budget`] bytes: least benefit
/// first, the benefit of a copy being the guards it saves (one per unit) per byte it costs. Deterministic (ties by bit).
#[allow(clippy::type_complexity)]
fn arm_bit_drops(
    fast: &HashMap<usize, (bool, usize, Vec<(Option<usize>, String, bool)>, String)>,
    on: bool,
) -> HashSet<usize> {
    let mut out = HashSet::new();
    if !on {
        return out;
    }
    let mut cand: Vec<(usize, usize, usize)> = fast
        .iter()
        .filter(|(_, e)| e.0 && e.1 >= 2)
        .map(|(b, e)| (*b, e.1, e.3.len().max(1)))
        .collect();
    let mut total: usize = cand.iter().map(|c| c.2).sum();
    let budget = arm_bit_budget();
    if total <= budget {
        return out;
    }
    // ascending n/len: compare n1*len2 < n2*len1
    cand.sort_by(|a, b| (a.1 * b.2).cmp(&(b.1 * a.2)).then(a.0.cmp(&b.0)));
    for (b, _, len) in cand {
        if total <= budget {
            break;
        }
        total -= len;
        out.insert(b);
    }
    out
}

/// The arm of dispatch bit `gb` behind one guard over everything its units test, when every one of its (two or more) units has an
/// X-free branch: the X-free branches run in order when it passes, else the per-unit arms (each with its own guard).
#[allow(clippy::type_complexity)]
fn arm_bit_guard(
    fast: &HashMap<usize, (bool, usize, Vec<(Option<usize>, String, bool)>, String)>,
    on: bool,
    gb: usize,
    t: String,
    dropped: bool,
) -> String {
    match fast.get(&gb) {
        Some((true, n, tests, ft)) if on && *n >= 2 => {
            format!("if {} {{ {t} }} else {{ {ft} }}", merged_guard(tests))
        }
        // `CARC_XARM_BIT_UNSAFE=1` (generation time, UNSOUND, for the reducer that proves the guard load-bearing): an arm left out of
        // the budget runs its X-free copy with no test at all
        Some((true, n, _, ft))
            if *n >= 2 && std::env::var_os("CARC_XARM_BIT_UNSAFE").is_some() && dropped =>
        {
            ft.clone()
        }
        _ => t,
    }
}

/// [`guard_text`] with the bitmap-bit tests of top variables merged by 8-byte word of the bitmap: one masked `u64` load per word.
fn merged_guard(tests: &[(Option<usize>, String, bool)]) -> String {
    let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
    let mut rest: Vec<String> = Vec::new();
    let mut bit_tests: BTreeSet<String> = BTreeSet::new();
    for (v, t, isbit) in tests {
        if let Some(v) = v
            && *isbit
            && crate::fast::xb_test("s", *v).as_ref() == Some(t)
            && let Some((byte, mask)) = crate::fast::xb_byte_mask(*v)
        {
            *bits.entry(byte).or_default() |= mask;
        } else {
            if !rest.contains(t) {
                rest.push(t.clone());
            }
            if *isbit {
                bit_tests.insert(t.clone());
            }
        }
    }
    if !bits.is_empty() {
        // (lane v9-xarm: the counter of the set, one load, where the bitmap test is a masked load per word; `CARC_NO_XARM_CX=1`
        // keeps the bitmap test)
        let merged = arm_xany(&bits);
        bit_tests.insert(merged.clone());
        rest.insert(0, merged);
    }
    if rest.is_empty() {
        return "false".to_string();
    }
    guard_text(&rest, &bit_tests)
}

/// `CARC_XSPEC_STATS=2`: a unit with only a four-state body counts its entries (`xs_hit(id, true)`,
/// the counter of the units that are always on the four-state body).
fn count_entries(slow: String, name: &str) -> String {
    let head = format!("pub fn {name}(");
    let Some(i) = slow.find(&head) else {
        return slow;
    };
    let Some(close) = slow[i..].find(") {\n").map(|j| i + j) else {
        return slow;
    };
    let id: String = name.rsplit('_').next().unwrap_or("0").to_string();
    let at = close + ") {\n".len();
    let mut s = slow;
    s.insert_str(
        at,
        &format!("carcilator_rt::native::quad::xs_nofast(\"{name}\", {id});\n"),
    );
    let _ = id;
    s
}

/// `CARC_XSPEC_STATS`: the entry of unit `name` counts one run (`quad::xs_hit`).
fn add_entry_count(text: &mut String, name: &str, ui: usize) {
    let sig = format!("pub fn {name}(");
    if let Some(i) = text.find(&sig)
        && let Some(j) = text[i..].find("{\n")
    {
        text.insert_str(
            i + j + 2,
            &format!("carcilator_rt::native::quad::xs_hit({ui}, false);\n"),
        );
    }
}

/// A unit that queues `unique`/`priority` reports flushes its own pending ones each time it runs
/// (a violation report flush point, LRM 12.5.3.1). A dual unit (`{name}_f` fast body, `{name}_s`
/// four-state body, the entry `{name}` chooses) flushes in both bodies: a cluster calls the fast
/// body directly, and a pending report of an earlier four-state run must go then too.
fn add_flush(text: &mut String, name: &str, id: u32) {
    if !text.contains("pend_warn(") {
        return;
    }
    let dual = text.contains(&format!("fn {name}_f(")) && text.contains(&format!("fn {name}_s("));
    let sigs = if dual {
        vec![format!("fn {name}_f("), format!("fn {name}_s(")]
    } else {
        vec![format!("pub fn {name}(")]
    };
    for sig in sigs {
        insert_flush(text, &sig, id);
    }
}

/// `flush_warn(id);` as the first statement of the function that starts with `sig`.
fn insert_flush(text: &mut String, sig: &str, id: u32) {
    if let Some(i) = text.find(sig)
        && let Some(j) = text[i..].find("{\n")
    {
        text.insert_str(i + j + 2, &format!("flush_warn({id});\n"));
    }
}

/// A unit that draws random numbers runs as the process it is (a guard puts the previous
/// process's RNG back when it ends).
fn add_rng_scope(text: &mut String, name: &str, idx: usize, key: u64) {
    let sig = format!("pub fn {name}(");
    if let Some(i) = text.find(&sig)
        && let Some(j) = text[i..].find("{\n")
    {
        text.insert_str(
            i + j + 2,
            &format!("let _rg = c.rng_scope_unit({idx}, {key}u64);\n"),
        );
    }
}

/// Record the units of the clocked groups that wait on trigger `ti` as unable to run statically.
fn fail_trigger_users(sch: &Schedule, ti: usize, insts: &HashMap<InstId, Inst>) {
    for g in &sch.clocked {
        if g.triggers.iter().any(|t| t.index() == ti) {
            for u in &g.units {
                unit_failed(
                    (insts[&u.inst].def.index(), u.unit.index()),
                    "waits on a trigger the static evaluation cannot sample",
                );
            }
        }
    }
}

/// Does every path of the continuation `live` (the blocks after a suspension) that ends the
/// process pass a `$finish` first? (A cycle without an exit never ends and counts as finishing.)
fn continuation_always_finishes(
    body: &carc_ir::Body,
    live: &std::collections::HashSet<carc_ir::BlockId>,
) -> bool {
    let entries: Vec<carc_ir::BlockId> = live
        .iter()
        .copied()
        .filter(|b| {
            !live
                .iter()
                .any(|o| body.blocks[*o].term.successors().contains(b))
        })
        .collect();
    if entries.is_empty() {
        return false;
    }
    fn go(
        body: &carc_ir::Body,
        b: carc_ir::BlockId,
        seen: &mut std::collections::HashSet<carc_ir::BlockId>,
    ) -> bool {
        if !seen.insert(b) {
            return true;
        }
        let blk = &body.blocks[b];
        if blk.ops.iter().any(|v| {
            matches!(
                body.values[*v].op,
                carc_ir::Op::SysCall(carc_ir::SysFn::Finish { .. }, _)
            )
        }) {
            return true;
        }
        let succ = blk.term.successors();
        if succ.is_empty() {
            return false;
        }
        succ.into_iter().all(|n| go(body, n, seen))
    }
    entries
        .into_iter()
        .all(|e| go(body, e, &mut std::collections::HashSet::new()))
}

/// What the functions made by [`chunked_c`] take besides the state.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChunkArgs {
    /// Only the state `s`.
    State,
    /// The state and the context `c`.
    Context,
    /// The state and the kernel `k`.
    Kernel,
}

/// Statements per function when a list of one-line statements is cut (`chunk_stmt_fns`).
const STMT_CHUNK: usize = 500;

/// The one-line statements `stmts` as the body of a function; beyond twice [`STMT_CHUNK`] lines
/// every [`STMT_CHUNK`] become an `#[inline(never)]` function `<name>_<k>(s: &mut D0)` appended
/// to `code` and the result is the list of calls. A shorter list is returned as it is.
fn chunk_stmt_fns(name: &str, stmts: &str, code: &mut String, functions: &mut usize) -> String {
    let lines: Vec<&str> = stmts.lines().collect();
    if lines.len() <= 2 * STMT_CHUNK || std::env::var_os("CARC_NO_TRIG_CHUNK").is_some() {
        return stmts.to_string();
    }
    let mut calls = String::new();
    for (k, ch) in lines.chunks(STMT_CHUNK).enumerate() {
        let _ = write!(
            code,
            "#[inline(never)]\nfn {name}_{k}(s: &mut D0) {{\n{}\n}}\n\n",
            ch.join("\n")
        );
        let _ = writeln!(calls, "    {name}_{k}(s);");
        *functions += 1;
    }
    calls
}

/// What a clocked unit's body does besides computing values (lane v8-vx).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum UnitFx {
    /// A call, trigger test, DPI call or a system task whose result or effect a skipped run would lose.
    Impure,
    /// Pure system functions at most (`$countones`...): a run with unchanged inputs is a no-op.
    Pure,
    /// Reports through `$display`/`$error`/`$finish`... on some path: a run with unchanged inputs is a
    /// no-op as long as the previous run reported nothing (see [`silent_ok`]).
    Reports,
}

fn unit_fx(body: &carc_ir::Body) -> UnitFx {
    use carc_ir::{DisplayKind, SysFn};
    let mut fx = UnitFx::Pure;
    for vd in body.values.iter() {
        match &vd.op {
            Op::Triggered(_) | Op::Call { .. } | Op::DpiCall { .. } => return UnitFx::Impure,
            Op::SysCall(f, _) => match f {
                SysFn::CountOnes
                | SysFn::OneHot
                | SysFn::OneHot0
                | SysFn::IsUnknown
                | SysFn::Clog2 => {}
                SysFn::Display {
                    kind: DisplayKind::Display | DisplayKind::Write,
                    fd: false,
                    ..
                }
                | SysFn::Severity { .. }
                | SysFn::Finish { .. }
                | SysFn::FinishLevel(_)
                | SysFn::Stop { .. }
                | SysFn::StopIgnored
                | SysFn::AssertCtlGet { .. }
                | SysFn::Time
                | SysFn::STime
                | SysFn::RealTime
                | SysFn::SFormatF { .. } => fx = UnitFx::Reports,
                _ => return UnitFx::Impure,
            },
            _ => {}
        }
    }
    fx
}

/// A unit whose reports may be skipped while its inputs are unchanged and its last run reported
/// nothing: the time is read only to be printed (a condition on `$time` is an input no variable
/// shows), and the report is not made on every run (a `$display` in the entry block would print at
/// every edge, so the unit would never be skipped and only pay for the bookkeeping).
fn silent_ok(body: &carc_ir::Body) -> bool {
    use carc_ir::SysFn;
    let reports = |op: &Op| {
        matches!(
            op,
            Op::SysCall(
                SysFn::Display { .. }
                    | SysFn::Severity { .. }
                    | SysFn::Finish { .. }
                    | SysFn::FinishLevel(_)
                    | SysFn::Stop { .. },
                _
            )
        )
    };
    if body.blocks[body.entry]
        .ops
        .iter()
        .any(|v| reports(&body.values[*v].op))
    {
        return false;
    }
    // values derived from the time may reach the arguments of a report and nothing else
    let mut tainted: BTreeSet<carc_ir::ValueId> = body
        .values
        .iter_enumerated()
        .filter(|(_, vd)| {
            matches!(
                vd.op,
                Op::SysCall(SysFn::Time | SysFn::STime | SysFn::RealTime, _)
            )
        })
        .map(|(id, _)| id)
        .collect();
    let mut grew = true;
    while grew {
        grew = false;
        for (id, vd) in body.values.iter_enumerated() {
            if tainted.contains(&id) {
                continue;
            }
            let mut uses = false;
            vd.op.operands(&mut |x| uses |= tainted.contains(&x));
            if !uses {
                continue;
            }
            match &vd.op {
                op if reports(op) => {}
                Op::SysCall(SysFn::SFormatF { .. }, _) => {
                    // a formatted string reaches a report, or something this check cannot follow
                    tainted.insert(id);
                    grew = true;
                }
                op if op.has_effect() => return false,
                _ => {
                    tainted.insert(id);
                    grew = true;
                }
            }
        }
    }
    for b in body.blocks.iter() {
        let mut uses = false;
        b.term.operands(&mut |x| uses |= tainted.contains(&x));
        if uses {
            return false;
        }
    }
    // a tainted string must end in a report as well
    true
}

/// The variables a body counts with: a store `v <= v + k` / `v - k` (`k` built from constants only),
/// on any path. A free-running counter changes at every edge of its clock, so a reporting unit that
/// reads one (`cycle_count % LIMIT == 0`, `cycle >= max_cycles`) is dirty at every edge and gains
/// nothing from being skipped (lane v8-compat).
fn counted_vars(body: &carc_ir::Body, out: &mut BTreeSet<usize>) {
    use carc_ir::{BinOp, Place};
    // does the tree of `v` hold a read of variable `x`?
    fn reads(body: &carc_ir::Body, v: carc_ir::ValueId, x: usize, depth: u32) -> bool {
        if depth > 12 {
            return false;
        }
        let op = &body.values[v].op;
        if let Op::Read(pl) = op {
            return matches!(pl.root(), Some(Place::Var(y)) if y.index() == x);
        }
        let mut hit = false;
        op.operands(&mut |o| hit = hit || reads(body, o, x, depth + 1));
        hit
    }
    // is the tree of `v` made of constants only?
    fn constant(body: &carc_ir::Body, v: carc_ir::ValueId, depth: u32) -> bool {
        if depth > 12 {
            return false;
        }
        let op = &body.values[v].op;
        match op {
            Op::Const(_) => true,
            Op::Read(_) | Op::Write { .. } | Op::SysCall(..) | Op::Call { .. } => false,
            _ => {
                let mut all = true;
                op.operands(&mut |o| all = all && constant(body, o, depth + 1));
                all
            }
        }
    }
    // does the tree of `v` hold an add/sub of a read of `x` and a constant?
    fn steps(body: &carc_ir::Body, v: carc_ir::ValueId, x: usize, depth: u32) -> bool {
        if depth > 12 {
            return false;
        }
        let op = &body.values[v].op;
        if let Op::Bin(BinOp::Add | BinOp::Sub, a, b) = op
            && ((reads(body, *a, x, 0) && constant(body, *b, 0))
                || (reads(body, *b, x, 0) && constant(body, *a, 0)))
        {
            return true;
        }
        let mut hit = false;
        op.operands(&mut |o| hit = hit || steps(body, o, x, depth + 1));
        hit
    }
    for vd in body.values.iter() {
        if let Op::Write { place, value, .. } = &vd.op
            && let Some(Place::Var(x)) = place.root()
            && steps(body, *value, x.index(), 0)
        {
            out.insert(x.index());
        }
    }
}

/// The one top variable a trigger expression is a pure function of: `s.v12`, or a bit of it such as
/// `((s.v12) & 0x1u8)` / `((((s.v12) >> 3)) & 0x1u8)` (NVDLA: one trigger per bit of a vector).
/// Nothing else may appear but parentheses, `&`, `>>` and integer literals.
fn trig_source(cur: &str) -> Option<usize> {
    // a bit of a wide variable: `(w_get(&s.v25391, 288, 1, 1) as u8)`
    if let Some(r) = cur
        .strip_prefix("(w_get(&s.v")
        .and_then(|r| r.strip_suffix(", 1) as u8)"))
    {
        let mut it = r.split(", ");
        let v = it.next()?.parse::<usize>().ok()?;
        let (w, k) = (it.next()?, it.next()?);
        if it.next().is_none()
            && w.bytes().all(|c| c.is_ascii_digit())
            && k.bytes().all(|c| c.is_ascii_digit())
        {
            return Some(v);
        }
        return None;
    }
    let b = cur.as_bytes();
    let mut var: Option<usize> = None;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if let Some(r) = cur[i..].strip_prefix("w_get(&s.v") {
            // a bit of a wide variable, or of one half of a two-plane one (value `[..K]`, unknown `[K..]`):
            // `w_get(&s.vN[..K], W, B, 1)`; a pure function of the variable (`CARC_NO_WTRIG_MARK=1` leaves it unmarked)
            if std::env::var_os("CARC_NO_WTRIG_MARK").is_some() {
                return None;
            }
            let n = r.bytes().take_while(u8::is_ascii_digit).count();
            let v: usize = r[..n].parse().ok()?;
            if var.replace(v).is_some_and(|o| o != v) {
                return None;
            }
            let mut r = &r[n..];
            if let Some(h) = r.strip_prefix('[') {
                let e = h.find(']')?;
                let (lo, hi) = h[..e].split_once("..")?;
                if !(lo.is_empty() ^ hi.is_empty())
                    || !lo.bytes().chain(hi.bytes()).all(|c| c.is_ascii_digit())
                {
                    return None;
                }
                r = &h[e + 1..];
            }
            let r = r.strip_prefix(", ")?;
            let e = r.find(')')?;
            let mut it = r[..e].split(", ");
            for _ in 0..3 {
                if !it.next()?.bytes().all(|c| c.is_ascii_digit()) {
                    return None;
                }
            }
            if it.next().is_some() {
                return None;
            }
            i = cur.len() - (r.len() - e - 1);
            continue;
        }
        if c == b's' {
            if !cur[i..].starts_with("s.v") {
                return None;
            }
            let n = cur[i + 3..].bytes().take_while(u8::is_ascii_digit).count();
            let v: usize = cur[i + 3..i + 3 + n].parse().ok()?;
            if var.replace(v).is_some_and(|o| o != v) {
                return None;
            }
            i += 3 + n;
        } else if c.is_ascii_digit() {
            // a literal: digits, `0x` hex digits, then an optional `u<bits>` suffix
            let mut j = i;
            if cur[j..].starts_with("0x") {
                j += 2;
                while j < b.len() && b[j].is_ascii_hexdigit() {
                    j += 1;
                }
            } else {
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
            }
            if j < b.len() && b[j] == b'u' {
                j += 1;
                while j < b.len() && b[j].is_ascii_digit() {
                    j += 1;
                }
            }
            i = j;
        } else if cur[i..].starts_with("as u") {
            // a cast to an unsigned width: `(x as u8)`
            i += 4;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        } else if matches!(c, b'(' | b')' | b'&' | b'>' | b'<' | b'|' | b' ') {
            i += 1;
        } else {
            return None;
        }
    }
    var
}

/// Close a segment of dispatching clocked groups: the flag masks of its groups, then a call of each
/// `crun` word of the segment in order to `run`, and the commits of the targets of the units that
/// ran to `commit`.
fn flush_seg(run: &mut String, commit: &mut String, fw_set: &mut String, words: (usize, usize)) {
    run.push_str(fw_set);
    fw_set.clear();
    for w in words.0..words.1 {
        let _ = writeln!(run, "        if fw[{w}] != 0 {{ crun{w}(s, k, fw[{w}]); }}");
        let _ = writeln!(commit, "        if s.rn[{w}] != 0 {{ ccm{w}(s); }}");
    }
}

/// The arms of one `cm` word in bit order, the bodies of the units sharing a bit one after the
/// other (a cluster of clocked units).
/// The bits a variable's change sets: (array, word) -> mask.
type MarkParts = BTreeMap<(&'static str, usize), u64>;

/// A unit of a cold clocked arm (lane v10-arm2s): its text without the marks (copy-in, snapshots, fast body) and its outputs as
/// (changed test, marks of a change).
type ColdUnit = (String, Vec<ColdOut>);

/// An output of a cold arm unit: (variable, changed test, marks of a change).
type ColdOut = (usize, String, MarkParts);

/// A cold arm record: (every unit has a cold text, the texts of the units, the outputs).
type ColdArm = (bool, Vec<String>, Vec<ColdOut>);

/// An arm of a `crun` dispatch longer than this (bytes of source) is outlined.
const CRUN_ARM_OUTLINE: usize = 4096;

/// Dirty-bit dispatch by bit tests (lane v8-bpperf3): the words of the comb clusters (`dw`) test each
/// bit in turn, in bit order, with a direct call behind each, instead of calling through a table on
/// the first set bit. Which bit is first is data, so the indirect call mispredicted: VeeR-EL2 dhry
/// had 25 M of its 28 M branch misses on indirect branches, Vortex 91 M of 142 M, BlackParrot 40 M of
/// 55 M; the tests leave 10 M, 107 M and 38 M, for 3 % more instructions.
///
/// At every size (lane v9-bigdw; before it only up to 3 072 clusters, `CARC_DW_SEQ_MAX=<n>` still sets a limit, above which a
/// word calls through a table). The limit came from OpenTitan (4 436 clusters then, tests 7 % slower than the table), but the
/// table's one indirect call per set bit is data dependent and goes wrong half the time wherever words are dense: EH1 hiperf
/// (2 743 clusters, 32 of 64 bits set per word pass) 36.0 G cycles with the table against 26.0 G with the tests (189 M against 5 M
/// indirect misses). On a sparse design the dispatch is a small part of the run: OpenTitan at the LRM default (11 564 clusters,
/// 3.5 bits per word pass) has the tests 1.2 % faster than the table (64.0 G against 64.7 G cycles for 2e5 ticks). So no size
/// moves a design to the table by itself. `CARC_DISPATCH_TABLE=1` (or `=dw`) keeps the table for an A/B run.
fn dispatch_seq_dw(clusters: usize) -> bool {
    clusters <= dw_seq_max()
        && !std::env::var("CARC_DISPATCH_TABLE").is_ok_and(|v| v == "1" || v == "dw")
}

/// The same for the clocked arms (`crun`) and their commits (`ccm`), opt in with
/// `CARC_DISPATCH_SEQ=1`: OpenTitan hello was 50 % slower with it (cycles, 9.6 G against 6.3 G; 52 M
/// branch misses against 18 M) and VeeR-EL2 dhry 5 % slower (15.5 G against 14.96 G).
fn dispatch_seq() -> bool {
    std::env::var_os("CARC_DISPATCH_SEQ").is_some()
}

pub(crate) fn dw_seq_max() -> usize {
    std::env::var("CARC_DW_SEQ_MAX")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(DW_SEQ_MAX)
}

/// The most clusters whose dirty words use bit tests: no limit.
const DW_SEQ_MAX: usize = usize::MAX;

/// The cluster count that the wire-folding unit budget ([`crate::gate::unit_limit`]) aims at (lane v9-gatebud: the budget kept
/// EH1 hiperf at 2 362 clusters, 24.5 G cycles against 26.0 G for the unbudgeted 2 743, with the old 3 072 limit; the dispatch no
/// longer has one, the budget stays because the smaller plan is faster by itself). `CARC_DW_SEQ_MAX=<n>` sets it too.
pub(crate) fn gate_cluster_budget() -> usize {
    std::env::var("CARC_DW_SEQ_MAX")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(GATE_CLUSTER_BUDGET)
}

const GATE_CLUSTER_BUDGET: usize = 3072;

/// Bits per group test in a dirty word of bit tests (lane v8-front): the tests of 8 clusters sit
/// behind one test of the 8 bits. The BlackParrot census (LBR, entry rates of the 1 655 clusters)
/// models 1 664 -> 634 tests per pass of the 26 words (-62 %), 3 % of the instructions.
/// `CARC_DW_GROUP=<n>` sets the size (`0` or `1` = no groups).
const DW_GROUP: usize = 8;

fn dw_group_bits() -> usize {
    std::env::var("CARC_DW_GROUP")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(DW_GROUP)
        .min(64)
}

/// Find-first-set dirty walk for a design whose cluster code does not fit the L2 (lane v9-dwffs; `CARC_NO_DW_FFS=1` at generation time
/// keeps the bit-test sweep). The sweep runs the test of every cluster of a word, so one pass strides through the text of every
/// cluster with the bodies between the tests: C906's `dw` is 1.9 MB of code, 44 % of its beyond-L2 instruction fills
/// (41 per 1000 instructions against 7 for Verilator). The table walk (`trailing_zeros`, one indirect call through a table of the
/// out-of-line cluster functions) touches only the dirty clusters' code: C906 memcpy -10 to -11 % cycles, BlackParrot 1x1 cmark -2 %.
/// Where the code fits the L2 the sweep's direct calls predict and the table's indirect call does not, so it stays: EL2 dhry +9 %,
/// E902 cmark +3 %, E906 memcpy +2 % with the table (a run-time check of the word's population does not help: EH1 hiperf and C906
/// both have dense words, only the code footprint tells them apart, and the density test with the inlined bodies kept for the sweep
/// still cost EL2 +4 %, E906 +5 % in cycles). The choice is made from the cluster count (above [`DW_FFS_MIN_CLUSTERS`], 3 072, the
/// size that [`gate_cluster_budget`] aims at; C906 has about 3 200, E906 2 400, BlackParrot 1x1 1 650, EL2 1 300, E902 960; the
/// generated source is no guide: BlackParrot's 1.3 MB of `dw` text is 7 MB of source, E906's 1.1 MB is 11 MB). `CARC_DW_FFS_MIN=<n>`
/// sets the count. The cluster bodies are out of line (not inlined into the walk) with the table.
fn dw_ffs_on() -> bool {
    std::env::var_os("CARC_NO_DW_FFS").is_none()
}

/// Clusters from which the dirty walk uses the table.
const DW_FFS_MIN_CLUSTERS: usize = 3072;

fn dw_ffs_min() -> usize {
    std::env::var("CARC_DW_FFS_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DW_FFS_MIN_CLUSTERS)
}

/// The clusters that run without the test of their dirty bit (lane v8-bpperf4, `hot.rs` has the
/// cost model). `CARC_UNCOND=off|static|profile` picks where the dirty rates come from: `static`
/// estimates them from the cluster graph, `profile` reads `CARC_HOT_PROFILE=<prefix>` (the
/// `<prefix>.counts` and `<prefix>.words` that a `CARC_PROF_CL=<prefix>` build of the same design
/// and options wrote at exit; a profile of another design is refused). With only
/// `CARC_HOT_PROFILE` set the mode is `profile`; the default is [`UNCOND_DEFAULT`].
/// `CARC_HOT_LOG=<file>` writes one line per cluster (`c safe cost p_est p_used hot`), in any mode.
fn hot_clusters(cl: &[crate::hot::ClInfo]) -> Vec<bool> {
    let prefix = std::env::var("CARC_HOT_PROFILE").ok();
    let mode = match std::env::var("CARC_UNCOND").ok().as_deref() {
        Some("off") => "off",
        Some("static") => "static",
        Some("profile") => "profile",
        _ if prefix.is_some() => "profile",
        _ => UNCOND_DEFAULT,
    };
    let log = std::env::var_os("CARC_HOT_LOG");
    if mode == "off" && log.is_none() {
        return vec![false; cl.len()];
    }
    let pol = crate::hot::Policy::from_env();
    let prof = match (mode, prefix.as_deref()) {
        // The planner may generate more than once (a trial plan with another cluster count first):
        // a profile of another clustering skips the pass with a message, so the last line of the
        // build log says whether the profile fitted the design that was built.
        ("profile", Some(p)) => match crate::hot::Profile::read(p, cl.len()) {
            Ok(pr) => Some(pr),
            Err(e) => {
                eprintln!("carc-native: unconditional clusters: profile not used: {e}");
                return vec![false; cl.len()];
            }
        },
        ("profile", None) => panic!("CARC_UNCOND=profile needs CARC_HOT_PROFILE=<prefix>"),
        _ => None,
    };
    let (hot, rates) = crate::hot::choose(cl, prof.as_ref(), &pol);
    if let Some(path) = log {
        let est = crate::hot::estimate(cl, &pol);
        let written: BTreeSet<usize> = cl.iter().flat_map(|i| i.writes.iter().copied()).collect();
        let mut o = String::new();
        for (c, i) in cl.iter().enumerate() {
            // the reads no comb cluster writes (registers, inputs): where the activity comes from
            let nsrc = i.reads.iter().filter(|v| !written.contains(v)).count();
            let _ = writeln!(
                o,
                "{c} {} {} {:.4} {:.4} {} {} {} {}",
                u8::from(i.safe),
                i.cost,
                est[c],
                rates[c],
                u8::from(hot[c]),
                i.reads.len(),
                nsrc,
                i.writes.len()
            );
        }
        let _ = std::fs::write(path, o);
    }
    if mode == "off" {
        return vec![false; cl.len()];
    }
    eprintln!(
        "carc-native: unconditional clusters: {} of {} ({mode} rates, {} safe)",
        hot.iter().filter(|h| **h).count(),
        cl.len(),
        cl.iter().filter(|i| i.safe).count()
    );
    hot
}

/// What `CARC_UNCOND` means when it is not set.
const UNCOND_DEFAULT: &str = "off";

fn merge_arms(arms: &[(usize, String)]) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = Vec::new();
    for (b, t) in arms {
        match out.iter_mut().find(|(ob, _)| ob == b) {
            Some((_, ot)) => ot.push_str(t),
            None => out.push((*b, t.clone())),
        }
    }
    out
}

/// Lane v9-calperf2: the units of one dispatch arm that store the same wide variable each wrap their call in a snapshot of it
/// (`let b<N> = s.v<N>;`, a copy of the whole variable: a 3.5 KB `memcpy` per unit for Caliptra's key-vault bus, 4 units per arm) and a
/// compare with it afterwards. The marks of a variable do not depend on the unit, and the units of an arm run one after the other with
/// nothing between them that reads a mark, so one snapshot before the first unit serves every compare: a change by an earlier unit
/// sets the same marks again (they are or-ed), a change a later unit reverts sets nothing more than the marks already set.
/// The snapshots of such a variable are taken out of the units and made once at the start of the arm. `CARC_NO_WSNAP_HOIST=1` keeps them.
fn hoist_wide_snaps(t: String, wide: &dyn Fn(usize) -> bool) -> String {
    if std::env::var_os("CARC_NO_WSNAP_HOIST").is_some() || !t.contains("let b") {
        return t;
    }
    let mut counts: BTreeMap<usize, usize> = BTreeMap::new();
    let mut from = 0;
    while let Some(i) = t[from..].find("let b") {
        let at = from + i + 5;
        from = at;
        let d = t[at..].bytes().take_while(u8::is_ascii_digit).count();
        if d == 0 {
            continue;
        }
        let n = &t[at..at + d];
        if t[at + d..].starts_with(&format!(" = s.v{n}; "))
            && let Ok(v) = n.parse::<usize>()
        {
            *counts.entry(v).or_default() += 1;
        }
    }
    let mut pre = String::new();
    let mut t = t;
    for (v, n) in counts {
        let snap = format!("let b{v} = s.v{v}; ");
        if n < 2 || !wide(v) || t.matches(&format!("&b{v})")).count() != n {
            continue;
        }
        t = t.replace(&snap, "");
        pre.push_str(&snap);
    }
    if pre.is_empty() {
        t
    } else {
        format!("{{ {pre}{t} }}")
    }
}

/// [`merge_arms`] for the commit arms (`ccm`): the units of one arm that write the slices of one variable each commit
/// it, and a second copy of a commit line finds `v == n` and changes nothing, so it is left out
/// (`CARC_NO_ARM_DEDUP=1` keeps it). Only whole commit lines are compared ([`is_commit_line`]).
fn merge_commit_arms(arms: &[(usize, String)]) -> Vec<(usize, String)> {
    if std::env::var_os("CARC_NO_ARM_DEDUP").is_some() {
        return merge_arms(arms);
    }
    let mut out: Vec<(usize, String)> = Vec::new();
    for (b, t) in arms {
        match out.iter_mut().find(|(ob, _)| ob == b) {
            Some((_, ot)) => {
                for l in t.split_inclusive('\n') {
                    if !(is_commit_line(l) && ot.contains(l)) {
                        ot.push_str(l);
                    }
                }
            }
            None => out.push((*b, t.clone())),
        }
    }
    out
}

/// A one-line commit of a non-blocking target (`{ let ch = ((X.vN != X.nN) as u64)...; X.vN = X.nN; ... }` or
/// `if X.vN != X.nN { X.vN = X.nN; ... }`), which is idempotent: running it twice in a row equals running it once.
fn is_commit_line(l: &str) -> bool {
    /// `("X", "12")` for `X.v12` (`c == 'v'`) or `X.n12`.
    fn field(x: &str, c: char) -> Option<(&str, &str)> {
        let (pre, post) = x.rsplit_once('.').unwrap_or(("", x));
        let post = post.strip_prefix(c)?;
        (!post.is_empty() && post.bytes().all(|b| b.is_ascii_digit())).then_some((pre, post))
    }
    let t = l.trim();
    if let Some((lhs, rhs)) = t.strip_suffix(';').and_then(|t| t.split_once(" = ")) {
        // `X.vN = X.nN;`
        return field(lhs, 'v').is_some_and(|a| field(rhs, 'n') == Some(a));
    }
    (t.starts_with("{ let ch = ((") || t.starts_with("if "))
        && (t.contains(" != ") || t.contains("ne_all("))
        && t.contains(" = ")
        && t.ends_with('}')
        && !t.contains("pcnt")
}

/// Split a long list of statements into functions of at most `n` statements; returns the
/// functions' text and the statement calling them.
/// `CARC_NO_COLD=1` (generation time) leaves the once-run settle functions unmarked.
fn cold_names() -> bool {
    std::env::var_os("CARC_NO_COLD").is_none()
}

/// Lane v8-xlayout: a cluster function `dc<N>` has one call site, the dirty walk `dw<w>` (`if s.dm[w] & bit != 0 { .. dc<N>(s, k); }`),
/// and is `#[inline(always)]` into it. EL2 at the LRM default runs 27 M cluster runs of about 100 instructions; with the call out of line each
/// run costs a taken `call`, a taken `ret`, the callee-saved pushes and pops and a fetch restart at a line the L1i does not hold (the model
/// streams its 1 MB of executed code from the L2: 372 M L1i fills). Inlined, EL2's taken branches fall 202 M -> 176 M, decoder redirects
/// 6.4 M -> 3.2 M, instructions -3.1 %, cycles -3 to -5 % (min of 15 interleaved runs); E902 instructions -2.7 %. Only for a design scheduled
/// in small clusters ([`DC_INLINE_STEPS`]): the two-state EL2 (32-step clusters, 7 KB median) runs 1 to 5 % slower with its bodies between
/// the walk's bit tests, and `--x-initial 0` gains nothing. `CARC_NO_DC_INLINE=1` (generation time) keeps the call. A cluster function whose
/// text is over [`DC_INLINE_MAX`] bytes (`CARC_DC_INLINE_MAX=<n>` overrides it) stays a call, and so does every cluster that would take its
/// dirty-walk word's inlined text over [`DW_INLINE_BUDGET`] (`CARC_DW_INLINE_BUDGET=<n>`): one walk function is one unit of LLVM work, so a
/// word with 64 clusters of 6 KB is the long pole of the build (E902 at 600 000 bytes: build wall 57 s -> 112 s, +21 % compiler instructions;
/// at 256 000: 95 s, +15 %, the same -2.7 % run instructions; at 128 000: 79 s, +5 %, -1.6 %; EL2: +6 %).
fn dc_inline_on() -> bool {
    std::env::var_os("CARC_NO_DC_INLINE").is_none()
}

/// The rule is for designs scheduled in small clusters (`cluster_steps`: 12 for the LRM default with X initial values): a cluster of 32 steps
/// (two-state, `--x-initial 0`) is 7 KB at the median and runs 1 to 5 % slower with its bodies between the walk's bit tests.
const DC_INLINE_STEPS: usize = 16;

/// The largest cluster function (bytes of generated source) that is inlined into its dirty-walk word.
const DC_INLINE_MAX: usize = 24_000;

fn dc_inline_max() -> usize {
    std::env::var("CARC_DC_INLINE_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DC_INLINE_MAX)
}

fn dw_inline_budget() -> usize {
    std::env::var("CARC_DW_INLINE_BUDGET")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DW_INLINE_BUDGET)
}

/// The most generated source one dirty-walk word (64 clusters) takes by inlining.
const DW_INLINE_BUDGET: usize = 256_000;

fn chunked(
    name: &str,
    defn: usize,
    stmts: &[String],
    out: &mut String,
    fns: &mut usize,
    n: usize,
) -> String {
    chunked_c(name, defn, stmts, out, fns, ChunkArgs::State, n)
}

/// As [`chunked`]; with `ctx` the functions take (and the statements use) the context as `c`.
fn chunked_c(
    name: &str,
    defn: usize,
    stmts: &[String],
    out: &mut String,
    fns: &mut usize,
    args: ChunkArgs,
    n: usize,
) -> String {
    // The long-standing 400-statement cap stays the ceiling; a smaller `max_ops_per_fn` lowers it.
    let n = n.clamp(1, 400);
    let (decl, arg) = match args {
        ChunkArgs::Context => (", c: &mut Context", ", c"),
        ChunkArgs::Kernel => (", k: &mut Kernel<World>", ", k"),
        ChunkArgs::State => ("", ""),
    };
    if stmts.is_empty() {
        return String::new();
    }
    if stmts.len() <= n {
        return stmts.join("\n");
    }
    let mut call = String::new();
    for (j, ch) in stmts.chunks(n).enumerate() {
        // the initial-settle chunks run once: `#[cold]` puts them in `.text.unlikely`, away from the
        // hot cluster functions (2.9 MB of BlackParrot's 7.8 MB of text)
        let cold = if cold_names() && (name.starts_with("ico") || name.starts_with("set")) {
            "#[cold]\n"
        } else {
            ""
        };
        let _ = writeln!(
            out,
            "{cold}#[inline(never)]\nfn {name}_{j}(s: &mut D{defn}{decl}) {{\n{}\n}}\n",
            ch.join("\n")
        );
        *fns += 1;
        let _ = writeln!(call, "{name}_{j}(s{arg});");
    }
    call
}

/// `CARC_SCHED_DPI_REPORT=<abs path>`: append one line saying how many units call a DPI import
/// and how many of those the schedule left on the kernel (before the static DPI path every one
/// of them was dynamic), with the reasons.
fn report_dpi(d: &Design, an: &carc_analyze::Analysis, sch: &Schedule, path: &std::ffi::OsStr) {
    use std::io::Write;
    let mut calling = 0usize;
    let mut dynamic = 0usize;
    let mut reasons: BTreeMap<String, usize> = BTreeMap::new();
    for (iid, inst) in d.insts.iter_enumerated() {
        for (uid, u) in an.defs[inst.def].units.iter_enumerated() {
            if !u.flags.dpi_call {
                continue;
            }
            calling += 1;
            if !sch.is_static(iid, uid) {
                dynamic += 1;
            }
        }
    }
    for du in &sch.dynamic {
        let def = d.insts[du.inst].def;
        if an.defs[def].units[du.unit].flags.dpi_call {
            for r in &du.reasons {
                *reasons.entry(format!("{r:?}")).or_default() += 1;
            }
        }
    }
    let line = format!("CARC_SCHED_DPI calling={calling} dynamic={dynamic} reasons={reasons:?}\n");
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = f.write_all(line.as_bytes());
    }
}

/// Plan the static partition of `design`. `Ok(None)` when there is nothing static to run.
/// `keep_empty`: a design whose units are all dynamic still gets a (static-free) plan, for the
/// typed model a testbench drives.
///
/// `all_dynamic`: every unit stays on the event kernel (a static-free plan for a testbench driving
/// a design whose values the static path cannot hold, e.g. `real`; needs `keep_empty`).
pub(crate) fn plan(
    design: &Design,
    lazy_ok: bool,
    keep_empty: bool,
    all_dynamic: bool,
    max_ops: usize,
) -> Res<Option<Plan>> {
    // A unit the emitter cannot express (a value wider than 128 bits, an unsupported place, ...)
    // stays on the event kernel instead of failing the whole plan: it is reported by
    // `UNIT_FAILED`, scheduled dynamic, and the plan is made again.
    let mut dynamic: std::collections::HashSet<(usize, usize)> = Default::default();
    // (the told copies belong to the plan being made; a plan that does not get that far has none)
    crate::fast::set_np_sync(Default::default());
    loop {
        UNIT_FAILED.with(|c| c.borrow_mut().clear());
        crate::fast::clear_dly_sites();
        let r = plan_with(design, lazy_ok, keep_empty, all_dynamic, max_ops, &dynamic);
        if let Err(e) = &r
            && std::env::var_os("CARC_NATIVE_LOG").is_some()
        {
            eprintln!("carc-native: static plan failed: {e}");
        }
        crate::memlog("plan_with returned");
        if r.is_err() {
            let failed = UNIT_FAILED.with(|c| std::mem::take(&mut *c.borrow_mut()));
            let before = dynamic.len();
            dynamic.extend(failed);
            if dynamic.len() > before || NATIVE_CHANGED.with(|c| c.replace(false)) {
                continue;
            }
        }
        return r;
    }
}

/// Associative arrays an event control or a `wait (..)` depends on: `(true, _)` when one reaches an
/// array through a path the scan does not follow (everything stays opaque), else the `(Definition,
/// variable)` pairs. Static stores go straight to the kernel cell with no notification, so a waiter
/// on the array would never wake; such an array keeps the kernel's own access.
fn assoc_watched(d: &Design) -> (bool, std::collections::HashSet<(usize, usize)>) {
    use carc_ir::Terminator;
    let mut set: std::collections::HashSet<(usize, usize)> = Default::default();
    let mut all = false;
    for (di, def) in d.defs.iter_enumerated() {
        let mut roots =
            |p: &Place, set: &mut std::collections::HashSet<(usize, usize)>| match p.root() {
                Some(Place::Var(v)) => {
                    set.insert((di.index(), v.index()));
                }
                _ => all = true,
            };
        for b in def.bodies.iter() {
            for blk in b.blocks.iter() {
                match &blk.term {
                    Terminator::Wait { event, .. } => {
                        for t in &event.terms {
                            roots(&t.place, &mut set);
                        }
                    }
                    Terminator::WaitCond { cond_body, .. } => {
                        for v in def.bodies[*cond_body].values.iter() {
                            if let Op::Read(p) = &v.op {
                                roots(p, &mut set);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        for pr in def.procs.iter() {
            if let carc_ir::Sensitivity::Explicit(ev) = &pr.sens {
                for t in &ev.terms {
                    roots(&t.place, &mut set);
                }
            }
        }
    }
    (all, set)
}

/// The static units that call function `fid` of Definition `di` (directly or through other
/// functions of the Definition) when anything that is not a static unit also calls it: an
/// event-driven process, a variable initialiser, a hierarchical call. Empty when every caller is
/// static. The kept locals of such a function are state of the static code only.
fn persist_callers_not_static(
    d: &Design,
    an: &carc_analyze::Analysis,
    di: usize,
    fid: usize,
    statics: &BTreeSet<(usize, usize)>,
) -> Vec<(usize, usize)> {
    use carc_ir::{Callee, FuncId};
    let def = carc_ir::DefId::new(di);
    let dd = &d.defs[def];
    let calls = |b: &carc_ir::Body, set: &BTreeSet<usize>| {
        b.values.iter().any(|v| {
            matches!(&v.op, Op::Call { callee: Callee::Func(f), .. } if set.contains(&f.index()))
        })
    };
    // the function and the functions of the Definition that call it
    let mut fs: BTreeSet<usize> = BTreeSet::from([fid]);
    loop {
        let before = fs.len();
        for (f, func) in dd.funcs.iter_enumerated() {
            if calls(&dd.bodies[func.body], &fs) {
                fs.insert(f.index());
            }
        }
        if fs.len() == before {
            break;
        }
    }
    // a call through a hierarchical path from anywhere resolves to some Definition: refuse
    let hier_call = d.defs.iter().any(|x| {
        x.bodies.iter().any(|b| {
            b.values.iter().any(|v| {
                matches!(&v.op, Op::Call { callee: Callee::Hier(_, f), .. } if fs.contains(&f.index()))
            })
        })
    });
    let func_body = |b: carc_ir::BodyId| dd.funcs.iter().any(|f| f.body == b);
    let mut users: Vec<(usize, usize)> = Vec::new();
    let mut outside = hier_call;
    for (bid, b) in dd.bodies.iter_enumerated() {
        if !calls(b, &fs) {
            continue;
        }
        if func_body(bid) {
            continue;
        }
        let unit = an.defs[def]
            .units
            .iter_enumerated()
            .find(|(_, u)| match u.origin {
                UnitOrigin::Proc(p) => dd.procs[p].body == bid,
                UnitOrigin::Conn { body, .. } => body == bid,
            });
        match unit {
            Some((u, _)) if statics.contains(&(di, u.index())) => users.push((di, u.index())),
            _ => outside = true,
        }
    }
    let _: Option<FuncId> = None;
    if outside { users } else { Vec::new() }
}

/// `CARC_NO_REAL_PRECHECK=1` leaves the `real` units to the emitter's own refusal.
fn real_pre_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("CARC_NO_REAL_PRECHECK").is_none())
}

/// Whether the body of `unit` holds a value of type `real`, which the static emitter cannot hold.
fn unit_has_real(d: &Design, def: carc_ir::DefId, unit: &carc_analyze::Unit) -> bool {
    let bid = match unit.origin {
        UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
        UnitOrigin::Conn { body, .. } => body,
    };
    d.defs[def].bodies[bid]
        .values
        .iter()
        .any(|v| matches!(d.types.get(v.ty), carc_ir::Type::Real(_)))
}

/// A setting of a unit's emitter (split, system tasks) applied again to the two-plane emitter.
type UnitCfg<'a> = Box<dyn Fn(Fast<'a>) -> Fast<'a> + 'a>;

/// The message of the two-state emitter's refusal of a four-state value or two-plane variable.
const Q_RETRY: &str = "four-state value in the static path";

thread_local! {
    /// A variable left the native fields during the plan being made: plan again.
    static NATIVE_CHANGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The `(Definition, unit)` whose emission failed in the plan being made.
    static UNIT_FAILED: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Tracing or VPI is on: every variable is an observer, no logic is dead
    /// (`carc_schedule::dead`).
    static OBSERVE_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Make every variable an observer (a traced or VPI model): dead-logic elimination is off.
pub(crate) fn set_observe_all(on: bool) {
    OBSERVE_ALL.with(|c| c.set(on));
}

thread_local! {
    /// The design the caller asked to keep the analysis of (`AnalysisCache`), and the analysis once made.
    static AN_CACHE: std::cell::RefCell<(usize, Option<std::rc::Rc<carc_analyze::Analysis>>)> =
        const { std::cell::RefCell::new((0, None)) };
}

/// While alive, the analysis of `design` is made once for all plans over it (the rounds that
/// exclude arrays and plan the same flattened design again: the analysis does not depend on the
/// excluded arrays or the dynamic set). `CARC_NO_AN_CACHE=1` recomputes it every round.
pub(crate) struct AnalysisCache;

impl AnalysisCache {
    pub(crate) fn new(design: &Design) -> Self {
        if std::env::var_os("CARC_NO_AN_CACHE").is_none() {
            AN_CACHE.with(|c| *c.borrow_mut() = (design as *const Design as usize, None));
        }
        AnalysisCache
    }
}

impl Drop for AnalysisCache {
    fn drop(&mut self) {
        AN_CACHE.with(|c| *c.borrow_mut() = (0, None));
    }
}

fn analysis_for(d: &Design) -> std::rc::Rc<carc_analyze::Analysis> {
    let key = d as *const Design as usize;
    if let Some(a) = AN_CACHE.with(|c| {
        let c = c.borrow();
        (c.0 == key).then(|| c.1.clone()).flatten()
    }) {
        return a;
    }
    let a = std::rc::Rc::new(carc_analyze::analyze_design(
        d,
        carc_analyze::AnalysisOptions::lean(),
    ));
    AN_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.0 == key {
            c.1 = Some(a.clone());
        }
    });
    a
}

fn plan_with(
    design: &Design,
    lazy_ok: bool,
    keep_empty: bool,
    all_dynamic: bool,
    max_ops: usize,
    dynamic: &std::collections::HashSet<(usize, usize)>,
) -> Res<Option<Plan>> {
    let d = design;
    // `CARC_DUMP_CIR=<file>`: the design the plan is made over, in the textual form (for mapping the
    // variable and unit numbers of the generated code back to SystemVerilog names).
    if let Some(path) = std::env::var_os("CARC_DUMP_CIR") {
        let _ = std::fs::write(path, carc_ir::print::print(d));
    }
    crate::fast::set_wide_native(Default::default());
    crate::fast::set_rng_keys(d);
    if d.tops.len() != 1 {
        return unsup("more than one top");
    }
    let top = d.tops[0];
    // The per-Definition path refuses an aliased port and instances of one Definition with
    // different children. `walk` below finds that after the analysis and the schedule (OpenTitan:
    // 4.7 s of a plan that always fails); the check needs only the design, so it is made first.
    // `CARC_NO_EARLY_WALK=1` makes it where it was.
    if std::env::var_os("CARC_NO_EARLY_WALK").is_none() {
        walk(d, top, "s".into(), &mut HashMap::new(), &mut HashMap::new())?;
    }
    // `CARC_CELL_NAMES=325122,312575`: the variables of a flattened design behind the cell
    // numbers `CARC_RT_STATS=cells` reports
    if let Ok(l) = std::env::var("CARC_CELL_NAMES") {
        let dd = &d.defs[d.insts[top].def];
        for x in l.split(',').filter_map(|x| x.trim().parse::<usize>().ok()) {
            if let Some(v) = dd.vars.get(carc_ir::VarId::new(x)) {
                let w = d.types.bits_info(v.ty).map_or(0, |i| i.width);
                eprintln!("carc-native: cell {x} is `{}` ({w} bits)", v.name.as_str());
            }
        }
    }
    crate::memlog("plan_with: analysis start");
    let an = analysis_for(d);
    crate::memlog("plan_with: analysis done");
    carc_schedule::xfree::census(d, &an);
    #[allow(unused_mut)]
    // `CARC_RELAXED=1` (read by `SchedOptions::default`) selects `Strictness::Relaxed`.
    // The event-driven side reads and writes the native fields of the top state directly
    // (`inputs`, `sync_out` below): a variable without a native field cannot cross that boundary.
    let mut opaque: std::collections::HashSet<(usize, usize)> = Default::default();
    crate::fast::set_assoc_watched(assoc_watched(d));
    // Wide variables event-driven code touches are native fields too (the thread bodies convert
    // at the boundary: `bvw`/`ubw`), so they are not opaque to the schedule.
    let wide_threads = wide_threads_enabled(d);
    if wide_threads {
        crate::fast::set_wide_native(wide_candidates(d, d.insts[top].def));
    }
    // Four-state variables that are two-plane fields whatever the schedule is (a variable, or a net
    // with one writer, that has no declaration initialiser): they cross the boundary like two-state
    // ones. Before this the set was the previous plan's (empty at the first), every four-state
    // variable was opaque, and one written by event-driven code (a testbench input, a DPI result)
    // made all its readers dynamic: Vortex `sane` kept 1661 of 252958 units static, two-state 99 %.
    // `CARC_NO_QUAD_PRESET=1` restores the old order.
    if std::env::var_os("CARC_NO_QUAD_PRESET").is_none() {
        let mut kids0: ChildMap = HashMap::new();
        let pre = if walk(d, top, "s".into(), &mut HashMap::new(), &mut kids0).is_ok() {
            quad_native_set(d, &an, None, top, d.insts[top].def, &kids0)
        } else {
            Default::default()
        };
        crate::fast::set_quad_native(pre);
    }
    for (di, def) in d.defs.iter_enumerated() {
        for (vid, _) in def.vars.iter_enumerated() {
            if nat_width(d, di, vid).is_none()
                && nat_array(d, di, vid).is_none()
                && crate::fast::nat_assoc(d, di, vid).is_none()
            {
                opaque.insert((di.index(), vid.index()));
            }
        }
    }
    let static_force = crate::fast::forced_native_set();
    if std::env::var_os("CARC_NATIVE_LOG").is_some() && !static_force.is_empty() {
        eprintln!(
            "carc-native: {} forced native variables ({} of them two-plane)",
            static_force.len(),
            static_force
                .iter()
                .filter(
                    |(df, v)| quad_w(d, carc_ir::DefId::new(*df), carc_ir::VarId::new(*v))
                        .is_some()
                )
                .count()
        );
    }
    let so = carc_schedule::SchedOptions {
        dynamic: dynamic.clone(),
        boundary: std::env::var_os("CARC_NO_BOUNDARY").is_none(),
        opaque,
        static_force,
        ..Default::default()
    };
    crate::memlog("plan_with: schedule start");
    let mut sch: Schedule = carc_schedule::schedule(d, &an, &so);
    crate::memlog("plan_with: schedule done");
    // `CARC_ATTR=1`: global unit id -> process number, to join `SCHED-ATTR` with the profile
    if std::env::var_os("CARC_ATTR").is_some() {
        for (iid, inst) in d.insts.iter_enumerated() {
            for (uid, u) in an.defs[inst.def].units.iter_enumerated() {
                if let carc_analyze::UnitOrigin::Proc(p) = u.origin {
                    let g = an.global.gid(carc_analyze::global::UnitRef {
                        inst: iid,
                        unit: uid,
                    });
                    eprintln!("CARC-GID {} p{} {:?}", g.index(), p.index(), u.kind);
                }
            }
        }
    }
    {
        // depth of each combinational process, for the event kernel's comb queue
        let mut lv: std::collections::HashMap<(usize, usize), u32> = Default::default();
        for (iid, inst) in d.insts.iter_enumerated() {
            for (uid, u) in an.defs[inst.def].units.iter_enumerated() {
                let n = match u.origin {
                    carc_analyze::UnitOrigin::Proc(p) => p.index(),
                    carc_analyze::UnitOrigin::Conn { body, .. } => {
                        d.defs[inst.def].procs.len() + body.index()
                    }
                };
                let g = an.global.gid(carc_analyze::global::UnitRef {
                    inst: iid,
                    unit: uid,
                });
                if let Some(l) = an.global.comb.level.get(g.index()).copied()
                    && l != u32::MAX
                    && l > 0
                {
                    lv.insert((iid.index(), n), l);
                }
            }
        }
        crate::fast::set_comb_levels(lv);
    }
    // Logic nothing observes is not evaluated (docs/skipping.md, trick 2). `CARC_NO_DEAD=1` keeps it.
    if carc_schedule::dead::enabled() && !all_dynamic {
        let rep = carc_schedule::dead::prune_dead(&mut sch, d, &an, OBSERVE_ALL.with(|c| c.get()));
        if std::env::var_os("CARC_NATIVE_LOG").is_some()
            || std::env::var_os("CARC_SCHED_DEBUG").is_some()
        {
            eprintln!("carc-native: dead logic: {rep:?}");
        }
    }
    crate::gate::note_dynamic(&sch, dynamic);
    if all_dynamic {
        sch.ico.clear();
        sch.comb.clear();
        sch.clocked.clear();
        for i in sch.insts.iter_mut() {
            for p in i.placement.iter_mut() {
                if matches!(p, Placement::Ico | Placement::Comb | Placement::Clocked(_)) {
                    *p = Placement::Dynamic;
                }
            }
        }
    }
    if let Some(path) = std::env::var_os("CARC_SCHED_DPI_REPORT") {
        report_dpi(d, &an, &sch, &path);
    }
    crate::memlog("plan_with: dead/gate done");
    let mut insts: HashMap<InstId, Inst> = HashMap::new();
    let mut kids: ChildMap = HashMap::new();
    walk(d, top, "s".into(), &mut insts, &mut kids)?;
    let top_def = d.insts[top].def;
    XF_WRITTEN.with(|c| *c.borrow_mut() = (Some(top_def), written_bits(&an, top_def)));
    XF_WU.with(|c| *c.borrow_mut() = written_units(&an, top_def));
    XF_RU.with(|c| *c.borrow_mut() = read_units(&an, top_def));
    XF_TAINT.with(|c| {
        *c.borrow_mut() = Some(xf_taint(d, &an, top_def));
    });
    if std::env::var_os("CARC_XFG_LOG").is_some() {
        XF_TAINT.with(|c| eprintln!("XFG TAINT {}", c.borrow().as_ref().map_or(0, |t| t.len())));
    }
    // The pointers of the static state to the `Value` cells of associative arrays (kernel storage,
    // see `fast::AssocMode::Static`), set on entry to every static evaluation: the `World` may
    // have moved since it was built.
    let mut assoc_vars: Vec<(String, usize, usize)> = Vec::new();
    {
        let mut order: Vec<(&InstId, &Inst)> = insts.iter().collect();
        order.sort_by_key(|(i, _)| i.index());
        for (iid, inst) in order {
            for (vid, _) in d.defs[inst.def].vars.iter_enumerated() {
                if crate::fast::nat_assoc(d, inst.def, vid).is_some() {
                    assoc_vars.push((inst.path.clone(), iid.index(), vid.index()));
                }
            }
        }
    }
    let assoc_init = if assoc_vars.is_empty() {
        ""
    } else {
        "    assoc_ptrs(w);\n"
    };
    if !wide_threads {
        crate::fast::set_wide_native(wide_native_set(d, &an, &sch, top, top_def, &kids));
    }
    crate::fast::set_quad_native(quad_native_set(d, &an, Some(&sch), top, top_def, &kids));

    // ---- which units are static ------------------------------------------------------------
    let mut statics: Vec<UnitRef> = Vec::new();
    let mut ico_steps: Vec<&CombStep> = Vec::new();
    for s in &sch.ico {
        ico_steps.push(s);
        statics.extend_from_slice(s.units());
    }
    let mut comb_steps: Vec<&CombStep> = Vec::new();
    for s in &sch.comb {
        comb_steps.push(s);
        statics.extend_from_slice(s.units());
    }
    for g in &sch.clocked {
        statics.extend_from_slice(&g.units);
    }
    crate::LAST_DYNAMIC.with(|c| c.set(sch.counts().0));
    crate::fast::set_xarr_elem_units(sch.counts().1);
    if std::env::var_os("CARC_NATIVE_LOG").is_some()
        || std::env::var_os("CARC_SCHED_DEBUG").is_some()
    {
        let (ndyn, ntotal) = sch.counts();
        eprintln!(
            "carc-native: schedule has {} static units (ico {}, comb {}, clocked groups {}), {ndyn} of {ntotal} dynamic, {} forced dynamic",
            statics.len(),
            sch.ico.len(),
            sch.comb.len(),
            sch.clocked.len(),
            dynamic.len()
        );
        // the schedule's own dynamic units by their first reason
        let mut hist: BTreeMap<String, usize> = BTreeMap::new();
        for u in &sch.dynamic {
            let r = u.reasons.first().map_or("none".to_string(), |r| {
                let t = format!("{r:?}");
                t.split(['(', ' ', '{']).next().unwrap_or("").to_string()
            });
            *hist.entry(r).or_default() += 1;
        }
        eprintln!("carc-native: schedule dynamic by first reason: {hist:?}");
        if std::env::var_os("CARC_NATIVE_LOG_DYN").is_some() {
            // by (reason, Definition): where the schedule's dynamic units are
            let mut by_def: BTreeMap<(String, String), usize> = BTreeMap::new();
            for u in &sch.dynamic {
                let r = u.reasons.first().map_or("none".to_string(), |r| {
                    let t = format!("{r:?}");
                    t.split(['(', ' ', '{']).next().unwrap_or("").to_string()
                });
                let df = d.insts[u.inst].def;
                let un = &an.defs[df].units[u.unit];
                let w0 = un
                    .writes
                    .iter()
                    .next()
                    .map_or(String::new(), |a| an.defs[df].slots.name(d, df, a.slot));
                // where its first system task sits (the body's source line)
                let at = match un.origin {
                    UnitOrigin::Proc(p) => {
                        let b = &d.defs[df].bodies[d.defs[df].procs[p].body];
                        b.values
                            .iter()
                            .find(|v| matches!(v.op, carc_ir::Op::SysCall(..)))
                            .map_or(String::new(), |v| {
                                format!(" @{}:{}", d.files.file_name(v.loc), v.loc.line)
                            })
                    }
                    _ => String::new(),
                };
                let dn = format!("{:?} {}{at} (u{})", un.kind, w0, u.unit.index());
                *by_def.entry((r, dn)).or_default() += 1;
            }
            for ((r, dn), n) in &by_def {
                eprintln!("carc-native: dynamic {r} {dn}: {n}");
            }
        }
    }
    if statics.is_empty() && !keep_empty {
        return Ok(None);
    }
    let mut pre_failed = false;
    for (iid, inst) in &insts {
        let ds = &an.defs[inst.def];
        for (uid, _) in ds.units.iter_enumerated() {
            let pl = sch.placement(*iid, uid);
            let is_top = *iid == top;
            match pl {
                Placement::Ico | Placement::Comb | Placement::Clocked(_) => {
                    // `always @*` that reads nothing waits on an empty event list and never
                    // runs (LRM 9.4.2.2; unlike `always_comb` there is no time-0 run), but a
                    // static comb evaluation runs every unit once.
                    if ds.units[uid].kind == Some(carc_ir::ProcKind::Always)
                        && ds.units[uid].trigger.is_empty()
                    {
                        // this unit stays on the event kernel (replanned)
                        unit_failed(
                            (inst.def.index(), uid.index()),
                            "`always @*` with an empty event list",
                        );
                        pre_failed = true;
                    } else if real_pre_check() && unit_has_real(d, inst.def, &ds.units[uid]) {
                        // the emitter refuses every `real` value (`non-bit value in the static
                        // path`) only after it has emitted every unit before this one in
                        // order (OpenTitan: 6 s of a round that then fails on 4 units)
                        unit_failed(
                            (inst.def.index(), uid.index()),
                            "real value in the static path",
                        );
                        pre_failed = true;
                    }
                }
                Placement::Initial | Placement::Final | Placement::Dynamic if is_top => {
                    if matches!(ds.units[uid].origin, UnitOrigin::Conn { .. }) {
                        return unsup("dynamic port connection");
                    }
                }
                _ => return unsup("a unit of a child instance runs dynamically"),
            }
        }
    }

    if pre_failed {
        return unsup("a unit the static path cannot run (replanned with it dynamic)");
    }

    // ---- unit functions ------------------------------------------------------------------
    let mut code = String::new();
    let mut def_code: BTreeMap<usize, String> = BTreeMap::new();
    let mut functions = 0usize;
    let mut ops_total = 0usize;
    let mut max_fn_ops = 0usize;
    // (def, unit) -> (reads, writes) with prefix relative to the instance.
    type Rd = Vec<(String, usize, carc_ir::DefId)>;
    type Wr = Vec<(String, usize, carc_ir::DefId, bool, bool)>;
    let mut fn_io: BTreeMap<(usize, usize), (Rd, Wr)> = BTreeMap::new();
    // guarded data reads of the units (`guard.rs`): variable -> the conjunctions under which a
    // unit reads it (only variables every read of which is under facts)
    let mut fn_gd: BTreeMap<(usize, usize), HashMap<usize, crate::guard::Conjs>> = BTreeMap::new();
    let mut uniq: BTreeSet<(usize, usize)> = BTreeSet::new();
    // Clocked units that print or finish take the context as an extra argument `c`.
    let mut sys_units: BTreeSet<(usize, usize)> = BTreeSet::new();
    // static units that draw: their number (the context keeps the RNG slot by it) and RNG key
    let mut rng_units: HashMap<(usize, usize), (usize, u64)> = HashMap::new();
    let sys_cfg = |di: usize| -> (u64, i32, Option<String>) {
        let def = &d.defs[carc_ir::DefId::new(di)];
        let e = i32::from(def.time_unit.0) - i32::from(d.timescale.precision.0);
        let tf = if e > 0 {
            10u64.saturating_pow(e as u32)
        } else {
            1
        };
        let scope = (di == top_def.index()).then(|| d.insts[top].name.as_str().to_string());
        (tf, i32::from(def.time_unit.0), scope)
    };
    let mut alias_ok: BTreeSet<(usize, usize)> = BTreeSet::new();
    // the alias units that are continuous assignments (not port connections)
    let mut alias_cont: BTreeSet<(usize, usize)> = BTreeSet::new();
    for u in &statics {
        uniq.insert((insts[&u.inst].def.index(), u.unit.index()));
    }
    // Units that run only on a clock edge: a `unique` violation warning there is not a glitch.
    let mut clocked_units: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut other_units: BTreeSet<(usize, usize)> = BTreeSet::new();
    for g in &sch.clocked {
        for u in &g.units {
            clocked_units.insert((insts[&u.inst].def.index(), u.unit.index()));
        }
    }
    for s in sch.ico.iter().chain(sch.comb.iter()) {
        for u in s.units() {
            other_units.insert((insts[&u.inst].def.index(), u.unit.index()));
        }
    }
    // Static readers of a plain copy read its source (docs/skipping.md; `CARC_NO_FWD=1` keeps the
    // reads). Single-instance designs only: the variable numbers are those of the top Definition.
    let cfwd = if insts.len() == 1
        && std::env::var_os("CARC_NO_DIRTY").is_none()
        && !all_dynamic
        && !OBSERVE_ALL.with(|c| c.get())
        && carc_schedule::fwd::enabled()
    {
        carc_schedule::fwd::copy_forwards(&sch, d, &an)
    } else {
        Default::default()
    };
    if std::env::var_os("CARC_NATIVE_LOG").is_some()
        || std::env::var_os("CARC_SCHED_DEBUG").is_some()
    {
        eprintln!(
            "carc-native: copy forwarding: {} variables, selection forwarding: {} variables",
            cfwd.map.len(),
            cfwd.sel.len()
        );
    }
    let selfwd = std::rc::Rc::new(cfwd.sel.clone());
    let mut unit_text: BTreeMap<(usize, usize), (String, usize)> = BTreeMap::new();
    let mut level_fields: BTreeMap<usize, (String, String)> = BTreeMap::new();
    // the event terms of every Level unit: (expression, width, root variable)
    #[allow(clippy::type_complexity)]
    let mut level_info: BTreeMap<(usize, usize), Vec<(String, u32, usize)>> = BTreeMap::new();
    // the level-sensitive units whose body is not a function of their event terms alone (it reads something else, stores with `<=`, prints...): they must run once per change, not on every pass of their cluster
    let mut level_guard: BTreeSet<(usize, usize)> = BTreeSet::new();
    // the `always @*` units (LRM 9.2.2.2.2: no run at time 0 without an event) whose body is a pure function of what it reads
    // (`carc_ir::star_comb`): the wrapper runs the body only on a change until it has run once (`lvr`), then they are inlined
    // like a combinational unit, whose fast body forwards to the wrapper until then (`CARC_NO_STAR_FAST=1`: guarded wrapper)
    let mut star_fast: BTreeSet<(usize, usize)> = BTreeSet::new();
    // functions called by the units, generated once each
    let fsink: Funcs = Funcs::default();
    let mut failed_units = false;
    // units emitted by the two-plane emitter (four-state values or two-plane variables)
    let mut quad_units: BTreeSet<(usize, usize)> = BTreeSet::new();
    // the dual units (a fast and a four-state body behind one entry): their unknown-plane tests
    let mut dual_info: BTreeMap<(usize, usize), DualRec> = BTreeMap::new();
    let mut split_units: BTreeMap<(usize, usize), SplitUnit> = BTreeMap::new();
    for &(di, ui) in &uniq {
        let def = carc_ir::DefId::new(di);
        let uid = carc_analyze::UnitId::new(ui);
        let unit = &an.defs[def].units[uid];
        let bid = match unit.origin {
            UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        let body = &d.defs[def].bodies[bid];
        // a combinational unit may hold a `unique`/`priority` case too: its no-match warning is queued and
        // told after the static evaluation like a clocked unit's (CSR file of the CVA6 core: its
        // `always_comb` stayed on the event kernel for it). `CARC_NO_COMB_UNIQUE_WARN=1` keeps them out.
        let ctx_ok = clocked_units.contains(&(di, ui)) && !other_units.contains(&(di, ui));
        let warn_ok = ctx_ok || std::env::var_os("CARC_NO_COMB_UNIQUE_WARN").is_none();
        // The emitter of this unit: the two-state one, or (`quad`) the one that also holds
        // four-state values as `Q`s and reads and writes the native two-plane variables.
        let mk = |quad: bool| {
            let mut f = Fast::new(d, def, &kids, body, "s")
                .with_warn(warn_ok, ((di as u32) << 20) | ui as u32)
                .with_funcs(fsink.clone());
            // An associative array is reached through a pointer to its kernel cell, which no
            // dirty bit covers: only a unit that runs on its own trigger (a clocked body) reads it.
            if clocked_units.contains(&(di, ui)) {
                f = f.with_assoc(crate::fast::AssocMode::Static);
            }
            if def == top_def && !cfwd.map.is_empty() {
                f = f.with_fwd(cfwd.map.clone());
            }
            if def == top_def && !cfwd.sel.is_empty() {
                f = f.with_selfwd(selfwd.clone());
            }
            // delayed non-blocking writes (`q <= #1 d`) of the top Definition's clocked units are
            // queued to the kernel through `s.dq` (`docs/static-coverage.md` section 5)
            if def == top_def
                && clocked_units.contains(&(di, ui))
                && std::env::var_os("CARC_NO_DLY_STATIC").is_none()
            {
                f = f.with_dly(sys_cfg(di).0);
            }
            if quad {
                f.with_quad(Default::default())
            } else {
                f
            }
        };
        let mut f = mk(false);
        let mut cfgs: Vec<UnitCfg<'_>> = Vec::new();
        // A clocked unit that suspends inside its body: prefix here, continuation event-driven.
        let split_pid = match unit.origin {
            UnitOrigin::Proc(p)
                if body.may_suspend()
                    && matches!(d.defs[def].procs[p].sens, carc_ir::Sensitivity::Explicit(_)) =>
            {
                Some(p)
            }
            _ => None,
        };
        let split_n = split_units.len();
        if let Some(p) = split_pid {
            if di != top_def.index() || !clocked_units.contains(&(di, ui)) {
                unit_failed((di, ui), "split unit outside the top clocked groups");
                failed_units = true;
                continue;
            }
            let tf0 = sys_cfg(di).0;
            f = f.with_split(crate::fast::SplitCfg {
                n: split_n,
                tf: tf0,
            });
            cfgs.push(Box::new(move |f| {
                f.with_split(crate::fast::SplitCfg {
                    n: split_n,
                    tf: tf0,
                })
            }));
            let _ = p;
        }
        // `$countones` and kin need no context outside the clocked groups: no `c` argument, no
        // warning scope
        let pure_only = !ctx_ok && crate::fast::only_pure_sys(body);
        if crate::fast::draws_rng(d, def, None, body) {
            // A draw belongs to a process (18.14.1). A unit of a Definition with one instance runs
            // as that process (its RNG key is the instance and process index); anything else is
            // run by the event kernel, which knows which process draws.
            let one = {
                let mut it = d.insts.iter_enumerated().filter(|(_, i)| i.def == def);
                match (it.next(), it.next()) {
                    (Some((ii, _)), None) => Some(ii.index()),
                    _ => None,
                }
            };
            match (one, unit.origin) {
                (Some(ii), UnitOrigin::Proc(p)) => {
                    let n = rng_units.len();
                    rng_units.insert((di, ui), (n, crate::fast::rng_key_for(ii, p.index())));
                }
                _ => {
                    unit_failed((di, ui), "random draw in a static unit (per-process RNG)");
                    failed_units = true;
                    continue;
                }
            }
        }
        if needs_ctx(d, def, None, body) && !pure_only {
            if !ctx_ok {
                // the unit stays on the event kernel (replanned)
                let what = body
                    .values
                    .iter()
                    .find_map(|v| match &v.op {
                        carc_ir::Op::SysCall(f, _) => Some(format!("{f:?}")),
                        _ => None,
                    })
                    .unwrap_or_else(|| "a called function".into());
                let what: String = what.chars().take(60).collect();
                unit_failed(
                    (di, ui),
                    &format!("system task context without a warning scope ({what})"),
                );
                failed_units = true;
                continue;
            }
            let (tf, unit, scope) = sys_cfg(di);
            f = f.with_sys(tf, unit, scope.clone());
            cfgs.push(Box::new(move |f| f.with_sys(tf, unit, scope.clone())));
            sys_units.insert((di, ui));
        }
        let name = format!("u{di}_{ui}");
        let mut emitted = f.function_io_g(&name, FMode::Unit, None);
        // A unit over four-state values or native two-plane variables is emitted again with the
        // two-plane emitter (the two-state one refuses them with this message).
        if let Err(crate::GenError::Unsupported(m)) = &emitted
            && m.contains(Q_RETRY)
        {
            let mut fq = mk(true);
            for c in &cfgs {
                fq = c(fq);
            }
            emitted = fq.function_io_g(&name, FMode::Unit, None);
            if emitted.is_ok() {
                quad_units.insert((di, ui));
            }
            // Speculative two-state: the same unit emitted as plain integer code, used when every
            // four-state input is known (`dual_unit`).
            if crate::fast::xspec_on()
                && let Ok((slow, n, rd, wr, facts)) = emitted
            {
                let mut ff = mk(false);
                for c in &cfgs {
                    ff = c(ff);
                }
                // a combinational unit the four-state body can redo from the start: an operation that
                // would create X leaves the fast body for it (`Fast::bail`)
                if matches!(
                    unit.class,
                    carc_analyze::UnitClass::Comb | carc_analyze::UnitClass::Clocked
                ) && !sys_units.contains(&(di, ui))
                    && split_pid.is_none()
                {
                    match crate::fast::unit_redo_why(
                        d,
                        def,
                        body,
                        unit.class == carc_analyze::UnitClass::Clocked,
                    ) {
                        None => ff = ff.with_bail(format!("{name}_s")),
                        Some(why) if std::env::var_os("CARC_NATIVE_LOG").is_some() => {
                            eprintln!("carc-native: unit {name} cannot leave its fast body: {why}");
                        }
                        Some(_) => {}
                    }
                } else if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                    eprintln!(
                        "carc-native: unit {name} cannot leave its fast body: class {:?}, sys {}, split {}",
                        unit.class,
                        sys_units.contains(&(di, ui)),
                        split_pid.is_some()
                    );
                }
                crate::fast::set_xfast(true);
                let fast = ff.function_io_g(&format!("{name}_f"), FMode::Unit, None);
                crate::fast::set_xfast(false);
                let birth = crate::fast::take_xbirth();
                let xreads = crate::fast::take_xreads();
                // lane v10-tiers2: a variable written by a unit with no fast body (a constant with X/Z bits, an out-of-range select, ..)
                // can hold X whatever the training run saw: tier S treats it as hot (`tiers::note_birth`)
                crate::tiers::note_flow(
                    unit.class == carc_analyze::UnitClass::Clocked,
                    rd.iter()
                        .filter(|w| w.0 == "s" && w.2 == def)
                        .map(|w| w.1)
                        .collect(),
                    wr.iter()
                        .filter(|w| w.0 == "s" && w.2 == def)
                        .map(|w| w.1)
                        .collect(),
                );
                if birth.is_some() || fast.is_err() {
                    crate::tiers::note_birth(
                        wr.iter().filter(|w| w.0 == "s" && w.2 == def).map(|w| w.1),
                    );
                }
                // lane v9-xdom: the same fast body with the lazy tests of the dominated operands (`fast::lazy_dom_operand`): the
                // entry that runs outside a cluster's guarded branch (the slow sequences) uses it, so an operand that a known
                // deciding operand makes irrelevant does not send the unit to its four-state body. The clusters' guards and
                // their inlined bodies keep the full tests (a lazy test leaving a cluster's fast branch costs a redo).
                let lazy = if crate::fast::xdom_env()
                    && fast.is_ok()
                    && birth.is_none()
                    && unit.class == carc_analyze::UnitClass::Comb
                    && !sys_units.contains(&(di, ui))
                    && split_pid.is_none()
                    && body.blocks.len() == 1
                    && crate::fast::unit_redo_why(d, def, body, false).is_none()
                {
                    let mut fl = mk(false);
                    for c in &cfgs {
                        fl = c(fl);
                    }
                    fl = fl.with_bail(format!("{name}_s"));
                    crate::fast::set_xfast(true);
                    crate::fast::set_xdom_lazy(true);
                    let r = fl.function_io_g(&format!("{name}_fl"), FMode::Unit, None);
                    crate::fast::set_xdom_lazy(false);
                    crate::fast::set_xfast(false);
                    let b = crate::fast::take_xbirth();
                    let xr = crate::fast::take_xreads();
                    // the bitmap bits of the variables the lazy body tests, merged: the plain fast body runs while none is set
                    let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
                    let mut ok = true;
                    for x in &xr {
                        if matches!(x.3, crate::fast::XSpan::Lazy(_)) {
                            match crate::fast::xb_byte_mask(x.1) {
                                Some((byte, mask)) if x.0 == "s" && x.2 == def => {
                                    *bits.entry(byte).or_default() |= mask;
                                }
                                _ => ok = false,
                            }
                        }
                    }
                    // the bitmap bits of the variables the unit writes: a unit whose output held an unknown bit at its last run is
                    // sent to its four-state body at once (the lazy tests would most likely leave it for it anyway)
                    let mut obits: BTreeMap<usize, u8> = BTreeMap::new();
                    for w in wr.iter().filter(|w| w.0 == "s" && w.2 == def) {
                        match crate::fast::xb_byte_mask(w.1) {
                            Some((byte, mask)) => *obits.entry(byte).or_default() |= mask,
                            None => ok = false,
                        }
                    }
                    match (r, b) {
                        (Ok((ft, _, lfrd, ..)), None)
                            if ok
                                && !bits.is_empty()
                                && !obits.is_empty()
                                && !ft.contains("pend_warn(") =>
                        {
                            Some((
                                crate::fast::dedup_xmarks(&ft),
                                format!("(({}) != 0)", crate::fast::xb_any("s", &bits)),
                                format!("(({}) != 0)", crate::fast::xb_any("s", &obits)),
                                lfrd,
                                xr,
                            ))
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                XS_OUT_TESTS.with(|c| {
                    *c.borrow_mut() = wr
                        .iter()
                        .filter(|w| w.0 == "s" && w.2 == def)
                        .filter_map(|w| crate::fast::xb_test("s", w.1))
                        .collect();
                });
                if std::env::var("CARC_XSPEC_STATS").is_ok_and(|v| v == "2" || v == "3") {
                    // why the unit has no fast body (lane v9-opdhry): the X-creating operation, or the refusal of the fast emitter
                    match (&fast, &birth) {
                        (_, Some(b)) => eprintln!("XBIRTH {name} {b}"),
                        (Err(e), None) => eprintln!("XFASTERR {name} {e:?}"),
                        _ => {}
                    }
                    eprintln!(
                        "XSU {name} def={} kind={:?} class={:?} writes={:?}",
                        d.defs[def].name,
                        unit.kind,
                        unit.class,
                        unit.writes
                            .iter()
                            .take(4)
                            .map(|a| an.defs[def].slots.name(d, def, a.slot))
                            .collect::<Vec<_>>()
                    );
                }
                let slow = match (fast, birth) {
                    (Ok((ftext, _, frd, ..)), None) => {
                        let ftext = crate::fast::dedup_xmarks(&ftext);
                        let mut recs = Vec::new();
                        let slen = slow.len();
                        let slow_for_lazy = lazy.as_ref().map(|_| slow.clone());
                        // lane v9-xfield2: the narrowed read ranges of each top variable the unit reads (`xf2_entry_test`)
                        set_xf_unit(&an, def, top_def, uid, &rd, &cfwd);
                        let text = dual_unit(
                            d,
                            def,
                            &name,
                            slow,
                            &ftext,
                            // the reads of both bodies (the fast one also reads two-plane arrays)
                            &rd.iter().chain(frd.iter()).cloned().collect::<Vec<_>>(),
                            &frd,
                            &xreads,
                            &an.defs[def].units[uid].class,
                            body,
                            &mut recs,
                            None,
                        );
                        // the standalone text carries the lazy fast body and its entry (the recorded tests above stay the full ones)
                        let final_text = match (&lazy, slow_for_lazy) {
                            (Some((lt, lz, ox, lfrd, lxr)), Some(sl)) => dual_unit(
                                d,
                                def,
                                &name,
                                sl,
                                &ftext,
                                &rd.iter().chain(lfrd.iter()).cloned().collect::<Vec<_>>(),
                                lfrd,
                                lxr,
                                &an.defs[def].units[uid].class,
                                body,
                                &mut Vec::new(),
                                Some((lt, lz, ox)),
                            ),
                            _ => text,
                        };
                        XF_UNIT.with(|c| c.borrow_mut().clear());
                        dual_info.insert(
                            (di, ui),
                            DualRec {
                                wtests: XF_WT.with(|c| c.take()),
                                slen,
                                xq: crate::xq::info_of(&final_text, &name),
                                // the fast body leaves for the four-state body (`Fast::bail`): it can write
                                // an unknown value although every input is known
                                bail: ftext.contains(&format!("{name}_s(s); return;")),
                                tests: recs,
                                abody: (!ftext.contains("pend_warn("))
                                    .then(|| {
                                        crate::fuse::unit_body_text(
                                            &ftext,
                                            &format!("{name}_f"),
                                            di,
                                        )
                                    })
                                    .flatten(),
                                // (the call of the four-state body that a fast body that can leave makes becomes the
                                // abandonment of the cluster's fast branch where the body is inlined)
                                // A body inlined into a cluster runs instead of the `{name}_f` function, so it
                                // flushes the unit's pending `unique` reports itself (LRM 12.5.3.1): the flush
                                // `add_flush` puts in `{name}_f` is not in this copy.
                                fbody: crate::fuse::unit_body(
                                    &{
                                        let mut t = ftext.replace(
                                            &format!("{name}_s(s); return;"),
                                            "bail = true; break 'fc;",
                                        );
                                        if t.contains("pend_warn(") {
                                            insert_flush(
                                                &mut t,
                                                &format!("fn {name}_f("),
                                                ((di as u32) << 20) | ui as u32,
                                            );
                                        }
                                        t
                                    },
                                    &format!("{name}_f"),
                                    di,
                                ),
                            },
                        );
                        final_text
                    }
                    (fast, birth) => {
                        let why = birth.unwrap_or_else(|| format!("{:?}", fast.err()));
                        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                            eprintln!("carc-native: unit {name} has no fast body: {why}");
                        }
                        if std::env::var("CARC_XSPEC_STATS").is_ok_and(|v| v == "2") {
                            eprintln!("XSN {name} {why}");
                            count_entries(slow, &name)
                        } else {
                            slow
                        }
                    }
                };
                emitted = Ok((slow, n, rd, wr, facts));
            }
        }
        let (mut text, n, mut rd, wr, rd_facts) = match emitted {
            Ok(x) => x,
            Err(e) => {
                if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                    eprintln!(
                        "carc-native: static unit {name} ({:?}, class {:?}, writes {:?}) cannot be emitted: {e}",
                        unit.kind,
                        unit.class,
                        unit.writes
                            .iter()
                            .take(3)
                            .map(|a| an.defs[def].slots.name(d, def, a.slot))
                            .collect::<Vec<_>>()
                    );
                    // `CARC_NATIVE_LOG_BODY=<unit name>`: the body of one failing unit (Debug of its values)
                    if std::env::var("CARC_NATIVE_LOG_BODY").is_ok_and(|v| v == name) {
                        for (i, vd) in body.values.iter_enumerated() {
                            eprintln!(
                                "carc-native: body {name} %{}: {:?} : {:?}",
                                i.index(),
                                vd.op,
                                vd.ty
                            );
                        }
                    }
                }
                UNIT_FAILED.with(|c| c.borrow_mut().push((di, ui)));
                failed_units = true;
                let _ = e;
                continue;
            }
        };
        if let Some(p) = split_pid {
            // The continuation must be expressible as the plain typed process function and the
            // resumption (delay or event terms) buildable from the static state; else the unit
            // stays event-driven (replanned).
            let (tf, tunit, _) = sys_cfg(di);
            let cfg = crate::fast::ProcCfg {
                pid: p.index(),
                tf,
                unit: tunit,
                scope: String::new(),
                dirty: Default::default(),
                completion: String::new(),
                split: true,
            };
            let mut trial = Fast::new(d, def, &kids, body, "w.sd").proc_function(cfg.clone());
            // a continuation over four-state values: the two-plane typed process (`design.rs` does the same)
            if trial.is_err() && !crate::fast::no_quad() {
                let tq = Fast::new(d, def, &kids, body, "w.sd")
                    .with_quad(Default::default())
                    .proc_function(cfg);
                if tq.is_ok() {
                    trial = tq;
                } else if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                    eprintln!(
                        "carc-native: split unit {name} quad trial: {:?}",
                        tq.as_ref().err()
                    );
                }
            }
            let mut epi = Fast::new(d, def, &kids, body, "s").split_epilogue(split_n);
            // the event terms over two-plane variables
            if epi.is_err() && !crate::fast::no_quad() {
                let eq = Fast::new(d, def, &kids, body, "s")
                    .with_quad(Default::default())
                    .split_epilogue(split_n);
                if eq.is_ok() {
                    epi = eq;
                }
            }
            match (trial, epi) {
                (Ok(_), Ok(epilogue)) if !epilogue.is_empty() => {
                    split_units.insert(
                        (di, ui),
                        SplitUnit {
                            n: split_n,
                            pid: p.index(),
                            epilogue,
                        },
                    );
                }
                (t, e) => {
                    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                        eprintln!(
                            "carc-native: split unit {name} stays event-driven: trial {:?} epilogue {:?}",
                            t.err(),
                            e.err()
                        );
                    }
                    unit_failed((di, ui), "split unit stays event-driven");
                    failed_units = true;
                    continue;
                }
            }
        }
        if matches!(
            unit.class,
            carc_analyze::UnitClass::Comb | carc_analyze::UnitClass::Latch
        ) {
            // A variable the unit assigns before anything reads it is not an input: blocks that
            // share a module-level loop variable (`for (ii = 0; ...)`, each ending with its own
            // bound) would otherwise mark one another dirty for ever.
            let first = body.written_first_vars();
            rd.retain(|(pre, v, o)| {
                !(pre == "s" && *o == def && first.iter().any(|x| x.index() == *v))
            });
        }
        if unit.class == carc_analyze::UnitClass::Level {
            // `always @(a or b)` runs once per change of its event terms (not at time 0 without
            // one, LRM 9.4.2, Verilator #8911); the static evaluation calls every unit whose
            // reads moved, so the body is gated on the previous value of the terms (per
            // instance: the fields live in the Definition's struct). Verilator: V3Sched turns
            // the terms into change triggers on `__Vtrigprevexpr_*`.
            if sys_units.contains(&(di, ui)) {
                unit_failed((di, ui), "level-sensitive unit with a system task");
                failed_units = true;
                continue;
            }
            let sens = match unit.origin {
                UnitOrigin::Proc(p) => Some(&d.defs[def].procs[p].sens),
                UnitOrigin::Conn { .. } => None,
            };
            let terms = level_terms(d, def, &kids, body, sens)?;
            // The terms are reads for the incremental evaluation: a change of a watched variable
            // that the body never reads must still run the unit.
            for (_, _, v) in &terms {
                let r = ("s".to_string(), *v, def);
                if !rd.contains(&r) {
                    rd.push(r);
                }
            }
            let inner = format!("{name}_b");
            text = text.replacen(&format!("pub fn {name}("), &format!("fn {inner}("), 1);
            level_info.insert((di, ui), terms.clone());
            let (fl, il) = level_fields.entry(di).or_default();
            let _ = writeln!(fl, "    pub lvi{ui}: bool,");
            let _ = writeln!(il, "            lvi{ui}: false,");
            let (mut cur, mut diff, mut upd) = (String::new(), Vec::new(), String::new());
            for (k, (e, w, _)) in terms.iter().enumerate() {
                let _ = writeln!(fl, "    pub lp{ui}_{k}: {},", ttyd(*w));
                let _ = writeln!(il, "            lp{ui}_{k}: {},", tzero(*w));
                let _ = writeln!(cur, "    let c{k} = {e};");
                diff.push(format!("c{k} != s.lp{ui}_{k}"));
                let _ = write!(upd, " s.lp{ui}_{k} = c{k};");
            }
            // The first call runs the body only for a process Verilator makes combinational
            // (`carc_ir::runs_at_time0`) or under `--x-initial-edge`; any other `always @(x)`
            // just records its terms and waits for a change (LRM 9.4.2, Verilator #8911).
            let ev = match (sens, &body.blocks[body.entry].term) {
                (Some(carc_ir::Sensitivity::Explicit(ev)), _) => Some(ev),
                (_, carc_ir::Terminator::Wait { event, .. }) => Some(event),
                _ => None,
            };
            let comb0 = ev.is_none_or(|ev| {
                carc_ir::runs_at_time0(&d.defs[def], body, ev, |c| match c {
                    carc_ir::Callee::Func(f) => {
                        d.defs[def].funcs[*f].kind == carc_ir::FuncKind::Task
                    }
                    _ => true,
                })
            });
            let star = !comb0
                && std::env::var_os("CARC_NO_STAR_FAST").is_none()
                && ev.is_some_and(|ev| {
                    carc_ir::star_comb(&d.defs[def], body, ev, |c| match c {
                        carc_ir::Callee::Func(f) => {
                            d.defs[def].funcs[*f].kind == carc_ir::FuncKind::Task
                        }
                        _ => true,
                    })
                })
                && text.contains(&format!("fn {name}_f(s: &mut D{di}) {{"));
            if star {
                star_fast.insert((di, ui));
                let _ = writeln!(fl, "    pub lvr{ui}: bool,");
                let _ = writeln!(il, "            lvr{ui}: false,");
            } else if !comb0 {
                level_guard.insert((di, ui));
            }
            let cond = if diff.is_empty() {
                "false".to_string()
            } else {
                diff.join(" || ")
            };
            // A blocking write of the body to one of its own terms is no event (the process is not waiting while it runs, LRM 9.4.2):
            // after the body the memo takes the term's new value (`always @* n++` would otherwise rerun for ever).
            let post: String = {
                use carc_ir::{Op, Place, WriteKind};
                let mut own: Vec<usize> = Vec::new();
                for v in body.values.iter() {
                    if let Op::Write {
                        place,
                        kind: WriteKind::Blocking,
                        ..
                    } = &v.op
                        && let Some(Place::Var(x)) = place.root()
                    {
                        own.push(x.index());
                    }
                }
                // (only for an `always @*` turned into a change-event process: an explicit `always @(a or b)` keeps reacting to its
                // own write, as before: `driver_main::comb_blocks_reading_before_writing_agree`)
                terms
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, _, v))| body.no_time0 && own.contains(v))
                    .map(|(k, (e, _, _))| format!(" s.lp{ui}_{k} = {e};"))
                    .collect()
            };
            let first_run = comb0 || crate::ty::x_init_edge();
            // `CARC_PROF_LEVEL=1` (measurement): per Level unit the calls of the wrapper and the
            // runs of its body, printed to stderr at exit as `LVPROF <def> <unit> <calls> <runs> terms <t> values <v>`
            let (pc, pr) = if std::env::var_os("CARC_PROF_LEVEL").is_some() {
                let _ = write!(
                    text,
                    "static LVC_{di}_{ui}: [std::sync::atomic::AtomicU64; 2] = [const {{ std::sync::atomic::AtomicU64::new(0) }}; 2];\nfn lvd_{di}_{ui}() {{ eprintln!(\"LVPROF {di} {ui} {{}} {{}} terms {{}} values {{}}\", LVC_{di}_{ui}[0].load(std::sync::atomic::Ordering::Relaxed), LVC_{di}_{ui}[1].load(std::sync::atomic::Ordering::Relaxed), {}, {}); }}\n",
                    terms.len(),
                    body.values.len()
                );
                (
                    format!(
                        "    if LVC_{di}_{ui}[0].fetch_add(1, std::sync::atomic::Ordering::Relaxed) == 0 {{ carcilator_rt::native::kernel::at_exit(lvd_{di}_{ui}); }}\n"
                    ),
                    format!(
                        "LVC_{di}_{ui}[1].fetch_add(1, std::sync::atomic::Ordering::Relaxed); "
                    ),
                )
            } else {
                (String::new(), String::new())
            };
            // The terms are stored once: the first call and a changed call share the store
            // (`CARC_NO_MEMO_ONCE=1`, generation time, keeps the two copies for an A/B run). A
            // memo of 129 terms is 129 compares and 129 stores of code, not 258. The shared form
            // costs a flag on the path that runs the body, which a memo of a few terms does not
            // earn back (the mac16 reducer: +0.3 % instructions, +4 % cycles with 3-term memos):
            // it is used from `CARC_MEMO_ONCE_MIN` terms (default 8).
            let once_min: usize = std::env::var("CARC_MEMO_ONCE_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8);
            if std::env::var_os("CARC_NO_MEMO_ONCE").is_none() && terms.len() >= once_min {
                let body_call = if first_run {
                    format!("{pr}{inner}(s);{post}")
                } else if star {
                    format!("if !first || s.lvr{ui} {{ s.lvr{ui} = true; {pr}{inner}(s);{post} }}")
                } else {
                    format!("if !first {{ {pr}{inner}(s);{post} }}")
                };
                let _ = write!(
                    text,
                    "#[inline(never)]\npub fn {name}(s: &mut D{di}) {{\n{pc}{cur}    let first = !s.lvi{ui};\n    if first || {cond} {{\n        s.lvi{ui} = true;{upd}\n        {body_call}\n    }}\n}}\n"
                );
            } else {
                let first_call = if first_run {
                    format!("\n        {inner}(s);{post}")
                } else if star {
                    format!("\n        if s.lvr{ui} {{ {inner}(s);{post} }}")
                } else {
                    String::new()
                };
                let mark = if star {
                    format!(" s.lvr{ui} = true;")
                } else {
                    String::new()
                };
                let _ = write!(
                    text,
                    "#[inline(never)]\npub fn {name}(s: &mut D{di}) {{\n{pc}{cur}    if !s.lvi{ui} {{\n        s.lvi{ui} = true;{upd}{first_call}\n    }} else if {cond} {{\n        {pr}{upd}{mark}\n        {inner}(s);{post}\n    }}\n}}\n"
                );
            }
            // until the body has run once on an event, every entry a cluster calls directly (the inlined fast body, the four-state
            // bodies of the guarded slow sequence) forwards to the wrapper, which runs the body only on a change and sets `lvr`
            // before it does (so a forwarded call never comes back here)
            if star {
                for suf in ["f", "s", "qn", "qx"] {
                    let sig = format!("fn {name}_{suf}(s: &mut D{di}) {{");
                    text = text.replacen(
                        &sig,
                        &format!("{sig} if !s.lvr{ui} {{ {name}(s); return; }}"),
                        1,
                    );
                }
            }
        }
        if let Some((n, key)) = rng_units.get(&(di, ui)) {
            add_rng_scope(&mut text, &name, *n, *key);
        }
        add_flush(&mut text, &name, ((di as u32) << 20) | ui as u32);
        // `CARC_XSPEC_STATS` (also in a two-state design): every unit that is not a dual one counts its entries,
        // so the entries of the two models can be compared
        if std::env::var_os("CARC_XSPEC_STATS").is_some()
            && !text.contains(&format!("fn {name}_f("))
        {
            add_entry_count(&mut text, &name, ui);
        }
        // LRM 10.6.2: a released variable that a procedure writes keeps its value until the procedure next
        // runs, i.e. until one of its inputs changes. A cluster re-runs every unit it holds when any of
        // them is dirty, so a comb unit that writes a forced variable is gated while the variable is in
        // the released state (`rl<v>`, set by `release`): it runs only when an input differs from the
        // snapshot taken after its last run. Only units that write a force target pay for it.
        if unit.class == carc_analyze::UnitClass::Comb && def == top_def {
            let forced: Vec<usize> = wr
                .iter()
                .filter(|(pre, v, o, nba, _)| {
                    pre == "s" && *o == def && !*nba && crate::fast::is_forced_native(o.index(), *v)
                })
                .map(|w| w.1)
                .collect();
            let plain_rd = rd.iter().all(|(pre, _, o)| pre == "s" && *o == def);
            if !forced.is_empty() && plain_rd && !rd.is_empty() {
                let mut terms: Vec<(String, u32)> = Vec::new();
                let mut ok = true;
                for (_, v, _) in &rd {
                    let mut f = Fast::new(d, def, &kids, body, "s").with_quad(Default::default());
                    f.seed_consts();
                    match f.trigger_read(&Place::Var(carc_ir::VarId::new(*v))) {
                        Ok(t) => terms.push(t),
                        Err(_) => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    let inner = format!("{name}_b");
                    text = text.replacen(&format!("pub fn {name}("), &format!("fn {inner}("), 1);
                    let (fl, il) = level_fields.entry(di).or_default();
                    let mut cur = String::new();
                    let mut diff = Vec::new();
                    let mut upd = String::new();
                    for (k, (e, w)) in terms.iter().enumerate() {
                        // (a whole array is sampled as a `Vec` of its elements)
                        let e = if *w & TRIG_ARR != 0 {
                            e.replace(".clone()", ".to_vec()")
                        } else {
                            e.clone()
                        };
                        let _ = writeln!(fl, "    pub rq{ui}_{k}: {},", ttyd(*w));
                        let _ = writeln!(il, "            rq{ui}_{k}: {},", tzero(*w));
                        let _ = writeln!(cur, "        let c{k} = {e};");
                        diff.push(format!("c{k} != s.rq{ui}_{k}"));
                        let _ = write!(upd, " s.rq{ui}_{k} = {e};");
                    }
                    let join = |pfx: &str, sep: &str| {
                        forced
                            .iter()
                            .map(|v| format!("{pfx}{v}"))
                            .collect::<Vec<_>>()
                            .join(sep)
                    };
                    let rl_any = join("s.rl", " || ");
                    let fa_any = join("s.fa", " || ");
                    let rl_clr = forced
                        .iter()
                        .map(|v| format!("s.rl{v} = false;"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _ = write!(
                        text,
                        "#[inline]\npub fn {name}(s: &mut D{di}) {{\n    if {rl_any} {{\n{cur}        if !({fa_any}) && !({}) {{ return; }}\n        {rl_clr}\n    }}\n    {inner}(s);\n    {upd}\n}}\n",
                        diff.join(" || ")
                    );
                }
            }
        }

        unit_text.insert((di, ui), (text, n));
        // A port connection that only copies one variable to an equally wide one is an alias; so is
        // a continuous assignment that does (`assign clk_out = clk_in;`, the gate cells of the
        // XuanTie cores). Verilator inlines both, after which they are one name.
        // `CARC_NO_CONT_ALIAS=1` (generation time) keeps the assignments out, for an A/B run.
        let copy_origin = match unit.origin {
            UnitOrigin::Conn { .. } => true,
            UnitOrigin::Proc(_) => {
                unit.kind == Some(carc_ir::ProcKind::ContAssign)
                    && std::env::var_os("CARC_NO_CONT_ALIAS").is_none()
            }
        };
        if copy_origin && n == 2 && rd.len() == 1 && wr.len() == 1 && !wr[0].3 && !wr[0].4 {
            let wd =
                |t: &(String, usize, carc_ir::DefId)| nat_width(d, t.2, carc_ir::VarId::new(t.1));
            let w0 = nat_width(d, wr[0].2, carc_ir::VarId::new(wr[0].1));
            // (a continuous-assignment copy is aliased only for one-bit signals: clocks and resets)
            let cont = matches!(unit.origin, UnitOrigin::Proc(_));
            let same_planes = quad_w(d, rd[0].2, carc_ir::VarId::new(rd[0].1))
                == quad_w(d, wr[0].2, carc_ir::VarId::new(wr[0].1));
            // (a one-bit four-state signal is a two-plane field of two bits: `quad_w` is its width)
            let one_bit = w0 == Some(1)
                || (crate::fast::xfwd_on()
                    && quad_w(d, wr[0].2, carc_ir::VarId::new(wr[0].1)) == Some(1));
            if w0.is_some() && wd(&rd[0]) == w0 && same_planes && (!cont || one_bit) {
                alias_ok.insert((di, ui));
                if cont {
                    alias_cont.insert((di, ui));
                }
            }
        }
        fn_gd.insert((di, ui), read_guards(&rd, &rd_facts, top_def));
        fn_io.insert((di, ui), (rd, wr));
    }
    // A variable a static unit writes with a delay lands through the kernel; another static unit
    // that writes it (commit pass) would order its store against the landing differently from the
    // interpreter (creation order): that writer goes to the event kernel, where both are kernel
    // stores in creation order.
    let dly_vars: BTreeSet<usize> = crate::fast::dly_sites().iter().map(|st| st.v).collect();
    if !dly_vars.is_empty() {
        for ((di, ui), (_, wr)) in &fn_io {
            if *di == top_def.index()
                && wr
                    .iter()
                    .any(|x| x.0 == "s" && x.2 == top_def && dly_vars.contains(&x.1))
            {
                unit_failed(
                    (*di, *ui),
                    "writes a variable another static unit writes with a delay",
                );
                failed_units = true;
            }
        }
    }
    if failed_units {
        return unsup("a static unit cannot be emitted (replanned with it dynamic)");
    }

    let dd = &d.defs[top_def];
    let mut skip: BTreeSet<usize> = BTreeSet::new();
    for (pid, _) in dd.procs.iter_enumerated() {
        if let Some(Some(u)) = sch.defs[top_def].proc_unit.get(pid.index())
            && matches!(
                sch.placement(top, *u),
                Placement::Ico | Placement::Comb | Placement::Clocked(_)
            )
        {
            skip.insert(pid.index());
        }
    }
    // A split unit's process keeps its thread (the continuation); only its prefix is static.
    let split_pids: BTreeSet<usize> = split_units.values().map(|u| u.pid).collect();
    for p in &split_pids {
        skip.remove(p);
    }
    // Variables referenced by the threads that stay dynamic.
    let mut dyn_refs: BTreeSet<usize> = BTreeSet::new();
    // Top variables dynamic code waits on, and (further down) those a variable initialiser reads.
    let mut dyn_evt: BTreeSet<usize> = BTreeSet::new();
    // Top variables event-driven code may be woken by without naming them in an event control:
    // what an implicitly sensitive process (`always @*`, a continuous assignment) and the
    // condition of a `wait (..)` read.
    let mut dyn_wait_refs: BTreeSet<usize> = BTreeSet::new();
    let mut init_refs: BTreeSet<usize> = BTreeSet::new();
    let mut dyn_writes: BTreeSet<usize> = BTreeSet::new();
    // The part of `dyn_writes` that can happen after the first clock edge: everything but the
    // variables written only by a non-suspending `initial` body (placed `Initial`: runs once before
    // any edge) and by variable initialisers. A clocked unit whose outputs are in `dyn_writes`
    // only because of those still runs at its first fire (`cm` starts all ones) and rewrites its
    // outputs there, so it may be skipped afterwards (`CARC_NO_INIT_SKIP=1` restores the old rule).
    let mut dyn_writes_late: BTreeSet<usize> = BTreeSet::new();
    // How many dynamic bodies write each variable (a net with one writer needs no resolution).
    let mut dyn_writers: HashMap<usize, usize> = HashMap::new();
    // The unit of each dynamic writer of a variable (`None`: no unit known), one entry per count
    // of `dyn_writers` that has a unit: the bits a static writer may share with it.
    let mut dyn_wunits: HashMap<usize, Vec<Option<usize>>> = HashMap::new();
    // How many dynamic bodies wait on each variable.
    let mut dyn_readers: HashMap<usize, usize> = HashMap::new();
    // Writes that may overlap static writes of the same variable: those of a stimulus-like
    // process (the schedule kept it out of any conflict: reasons only `Timed`/`Suspends`) and of
    // variable initialisers run away from the static instants (precondition 1 of the equivalence
    // rule in `carc-schedule`), so they are notified through the dynamic store path but do not
    // reject the design.
    let mut dyn_writes_excl: BTreeSet<usize> = BTreeSet::new();
    // The delayed non-blocking writes of static units (`q <= #1 d`) land through the kernel like
    // an event-driven store: the variable is written by "dynamic" code that no static code
    // overlaps (every write of the unit to it goes through the same queue; a second static
    // writer is refused below), so, like a stimulus store, it is notified, not rejected.
    for st in &crate::fast::dly_sites() {
        dyn_writes_late.insert(st.v);
        if dyn_writes.insert(st.v) {
            *dyn_writers.entry(st.v).or_default() += 1;
            dyn_wunits.entry(st.v).or_default().push(None);
        }
    }
    for (pid, p) in dd.procs.iter_enumerated() {
        if skip.contains(&pid.index()) {
            continue;
        }
        let mut w = BTreeSet::new();
        let mut proc_refs: BTreeSet<usize> = BTreeSet::new();
        let mut proc_evt: BTreeSet<usize> = BTreeSet::new();
        let is_split = split_pids.contains(&pid.index());
        // a split unit: the thread runs the blocks after a suspension, and waits on the event
        // terms of its suspensions
        let live = is_split.then(|| {
            Fast::new(d, top_def, &kids, &dd.bodies[p.body], "w.sd").continuation_blocks()
        });
        scan_refs(
            d,
            top_def,
            &dd.bodies[p.body],
            live.as_ref(),
            &mut proc_refs,
            &mut w,
            &mut proc_evt,
            &mut BTreeSet::new(),
        );
        for v in &proc_evt {
            *dyn_readers.entry(*v).or_default() += 1;
        }
        dyn_evt.extend(proc_evt.iter().copied());
        if matches!(p.sens, carc_ir::Sensitivity::Implicit) {
            dyn_wait_refs.extend(proc_refs.iter().copied());
        }
        for b in dd.bodies[p.body].blocks.iter() {
            if let carc_ir::Terminator::WaitCond { cond_body, .. } = &b.term {
                // what the condition reads is read by a thread that stays dynamic: a static
                // unit that writes it must tell the waiter (`np` / `om` below)
                let mut cond_reads = BTreeSet::new();
                scan_refs(
                    d,
                    top_def,
                    &dd.bodies[*cond_body],
                    None,
                    &mut cond_reads,
                    &mut BTreeSet::new(),
                    &mut BTreeSet::new(),
                    &mut BTreeSet::new(),
                );
                if std::env::var_os("CARC_WAIT_LOG").is_some() {
                    eprintln!(
                        "carc-native: wait cond of p{} reads {cond_reads:?}",
                        pid.index()
                    );
                }
                dyn_wait_refs.extend(cond_reads.iter().copied());
                proc_refs.extend(cond_reads);
            }
        }
        // Native unpacked arrays are reached by the typed fast emitter only. A process it cannot
        // take (the general emitter has no access to them) must not touch one: take the arrays
        // it references out of the native fields now rather than after a failed emission.
        if proc_refs
            .iter()
            .chain(w.iter())
            .any(|v| nat_array(d, top_def, carc_ir::VarId::new(*v)).is_some())
        {
            let kids = ChildMap::new();
            let cfg = crate::fast::ProcCfg {
                pid: pid.index(),
                tf: 1,
                unit: 0,
                scope: String::new(),
                dirty: Default::default(),
                completion: String::new(),
                split: false,
            };
            let fa = Fast::new(d, top_def, &kids, &dd.bodies[p.body], "w.sd");
            let r = fa.proc_function(cfg);
            if let Err(e) = &r
                && std::env::var_os("CARC_FAST_LOG").is_some()
            {
                eprintln!("FAST-ARRAY-PROC p{}: {e}", pid.index());
            }
            // The general emitter reaches native array elements itself (`body.rs`, typed
            // threads): a process the typed emitter refuses does not take its arrays out of the
            // native fields. When that emitter cannot either, emission fails with `NATARR:<var>`
            // and `design.rs` replans without the array.
            if r.is_err() && !crate::fast::typed_threads() {
                for v in proc_refs.iter().chain(w.iter()) {
                    if nat_array(d, top_def, carc_ir::VarId::new(*v)).is_some()
                        && crate::fast::exclude_native(top_def.index(), *v)
                    {
                        NATIVE_CHANGED.with(|c| c.set(true));
                    }
                }
            }
        }
        dyn_refs.extend(proc_refs.iter().copied());
        let unit = sch.defs[top_def]
            .proc_unit
            .get(pid.index())
            .copied()
            .flatten();
        // A non-suspending `initial` body the schedule placed `Initial` runs once before any edge
        // (the carc-schedule rule for `ProceduralShared` with one clocked writer), so like
        // stimulus it cannot overlap a static write of the same variable.
        let initial_once = unit.is_some_and(|u| *sch.placement(top, u) == Placement::Initial);
        let stimulus = initial_once
            || unit.and_then(|u| sch.reasons(top, u)).is_some_and(|r| {
                !r.is_empty()
                    && r.iter()
                        .all(|x| matches!(x, DynReason::Timed | DynReason::Suspends))
            });
        if std::env::var_os("CARC_DYN_LOG").is_some() {
            eprintln!(
                "DYN-PROC p{} unit {:?} writes {:?} reasons {:?}",
                pid.index(),
                unit,
                w.iter()
                    .map(|v| dd.vars[carc_ir::VarId::new(*v)].name.as_str().to_string())
                    .collect::<Vec<_>>(),
                unit.and_then(|u| sch.reasons(top, u))
            );
        }
        // A split unit whose continuation always ends the run (`#10; $display(..); $finish;`) may
        // write what its own prefix writes. The overlap rule exists because an event-driven NBA of
        // the continuation lands after the static commit of a later round, where the interpreter
        // applies the two in activation order; that needs the unit to run again, or another static
        // unit to write the variable, after the continuation. The unit is busy until the
        // continuation completes and `static_eval` starts no round once the run is finishing, so
        // the prefix cannot write again, and no other static unit writes the variable (checked).
        let mut exempt: BTreeSet<usize> = BTreeSet::new();
        if is_split
            && !stimulus
            && live
                .as_ref()
                .is_some_and(|l| continuation_always_finishes(&dd.bodies[p.body], l))
            && std::env::var_os("CARC_NO_FIN_SPLIT").is_none()
        {
            for v in &w {
                let own_only = statics.iter().all(|u| {
                    u.inst != top
                        || !fn_io
                            .get(&(top_def.index(), u.unit.index()))
                            .is_some_and(|(_, wr)| {
                                wr.iter().any(|x| x.0 == "s" && x.1 == *v && x.2 == top_def)
                            })
                        || split_units
                            .get(&(top_def.index(), u.unit.index()))
                            .is_some_and(|su| su.pid == pid.index())
                });
                if own_only {
                    exempt.insert(*v);
                }
            }
        }
        // `force`/`release` of a forced native variable is the force mask's business, not a second
        // writer of the value (`fast::force_fix`)
        let force_only = forced_only_cells(top_def, &dd.bodies[p.body]);
        if !stimulus {
            dyn_writes_excl.extend(
                w.iter()
                    .copied()
                    .filter(|v| !exempt.contains(v) && !force_only.contains(v)),
            );
        }
        if let Some(pat) = std::env::var_os("CARC_DYN_WRITER_LOG") {
            for v in &w {
                let nm = dd.vars[carc_ir::VarId::new(*v)].name.as_str();
                if nm.contains(pat.to_string_lossy().as_ref()) {
                    eprintln!(
                        "carc-native: dynamic writer of `{nm}`: proc {} {:?} unit {:?} stimulus {stimulus} force_only {}",
                        pid.index(),
                        p.kind,
                        unit.map(|u| u.index()),
                        forced_only_cells(top_def, &dd.bodies[p.body]).contains(v)
                    );
                }
            }
        }
        for v in &w {
            *dyn_writers.entry(*v).or_default() += 1;
            dyn_wunits
                .entry(*v)
                .or_default()
                .push(unit.map(|u| u.index()));
        }
        if !initial_once || std::env::var_os("CARC_NO_INIT_SKIP").is_some() {
            dyn_writes_late.extend(w.iter().copied());
        }
        dyn_writes.extend(w);
        if !is_split && let carc_ir::Sensitivity::Explicit(ev) = &p.sens {
            for t in &ev.terms {
                if let Some(c) = var_cell(&t.place) {
                    dyn_refs.insert(c);
                    dyn_evt.insert(c);
                    *dyn_readers.entry(c).or_default() += 1;
                }
            }
        }
    }
    for (vid, var) in dd.vars.iter_enumerated() {
        if let Some(b) = var.init {
            let mut iw = BTreeSet::new();
            scan_refs(
                d,
                top_def,
                &dd.bodies[b],
                None,
                &mut init_refs,
                &mut iw,
                &mut dyn_evt,
                &mut BTreeSet::new(),
            );
            for v in &iw {
                *dyn_writers.entry(*v).or_default() += 1;
                dyn_wunits.entry(*v).or_default().push(None);
            }
            dyn_writes.extend(iw);
            let _ = vid;
        }
    }
    // A wide native variable that dynamic code reaches after all (the plan assumed none does):
    // take it out of the native fields and plan again.
    for v in dyn_refs
        .iter()
        .chain(&dyn_writes)
        .chain(&init_refs)
        .chain(&dyn_evt)
    {
        let id = carc_ir::VarId::new(*v);
        let wide = !wide_threads
            && (nat_width(d, top_def, id).is_some_and(|w| w > 128)
                || nat_array(d, top_def, id).is_some_and(|a| a.ew > 128));
        if wide && crate::fast::exclude_native(top_def.index(), *v) {
            NATIVE_CHANGED.with(|c| c.set(true));
            return unsup("a wide variable reached by dynamic code (replanned)");
        }
    }
    // A DPI export runs inside an import call. When a `context` import is called from code that
    // stays dynamic, the export runs as dynamic code: what it reads and writes counts like the
    // references of the threads that stay dynamic, it may run at any instant, so its writes can
    // overlap static writes of the same variable and are not excluded. When every such call is in
    // a static unit, the export runs as a static function inside that unit instead (its footprint
    // is part of the unit's) and the dynamic export code is not generated at all.
    let dyn_ctx = ctx_dpi_dynamic(d, top_def, &skip);
    let static_exports = !fsink.borrow().exports.is_empty() && !dyn_ctx;
    for e in &d.exports {
        if e.pkg.is_some() || e.def.is_some_and(|x| x != top_def) {
            return unsup("DPI export outside the top definition");
        }
        if static_exports {
            continue;
        }
        let fb = dd.funcs[e.func].body;
        let mut w = BTreeSet::new();
        scan_refs(
            d,
            top_def,
            &dd.bodies[fb],
            None,
            &mut dyn_refs,
            &mut w,
            &mut dyn_evt,
            &mut BTreeSet::new(),
        );
        for v in &w {
            *dyn_writers.entry(*v).or_default() += 2;
        }
        dyn_writes_excl.extend(w.iter().copied());
        dyn_writes_late.extend(w.iter().copied());
        dyn_writes.extend(w);
    }
    dyn_refs.extend(init_refs.iter().copied());
    // Native arrays event-driven code waits on: they keep their native fields and get an
    // `arr_sync<v>` function that tells the waiters which element changed (the array boundary).
    // Flat designs only (the dirty-driven evaluation marks the writers' `om` bits); a larger
    // array is compared element by element on every marked write, so the size is bounded.
    // `CARC_NO_ARRAY_SYNC=1` restores the old rule: such an array leaves the native fields.
    let mut sync_arrs: BTreeMap<usize, crate::fast::ArrInfo> = BTreeMap::new();
    let mut sync_set: std::collections::HashSet<(usize, usize)> = Default::default();
    if insts.len() == 1
        && std::env::var_os("CARC_NO_DIRTY").is_none()
        && std::env::var_os("CARC_NO_ARRAY_SYNC").is_none()
        && crate::fast::typed_threads()
    {
        for v in dyn_evt.iter().chain(dyn_wait_refs.iter()) {
            if let Some(a) = nat_array(d, top_def, carc_ir::VarId::new(*v))
                && a.ew <= crate::fast::max_wide()
                && a.len <= ARRAY_SYNC_MAX
                && dd.vars[carc_ir::VarId::new(*v)].init.is_none()
            {
                sync_arrs.insert(*v, a);
                sync_set.insert((top_def.index(), *v));
            }
        }
    }
    // the waited-on arrays no static unit writes: an event-driven element store reports that element alone
    // (`CARC_NO_ELEM_SYNC=1`, generation time, scans the whole array on every store)
    let mut elem_set: std::collections::HashSet<(usize, usize)> = Default::default();
    if std::env::var_os("CARC_NO_ELEM_SYNC").is_none() {
        let mut stat_written: BTreeSet<usize> = BTreeSet::new();
        for (_, wr) in fn_io.values() {
            for x in wr {
                if x.2 == top_def {
                    stat_written.insert(x.1);
                }
            }
        }
        for v in sync_arrs.keys() {
            if !stat_written.contains(v) {
                elem_set.insert((top_def.index(), *v));
            }
        }
    }
    crate::fast::set_elem_sync_arrays(elem_set.clone());
    crate::fast::set_sync_arrays(sync_set);
    if NATIVE_CHANGED.with(|c| c.get()) {
        return unsup("arrays reached by the general emitter leave the native fields (replanned)");
    }

    // ---- aliases: `child.port = parent.var` copies ----------------------------------------------
    // Verilator inlines modules, so a port connection costs nothing. Here a copy-only connection
    // whose target nothing else writes lets triggers on the target sample the source instead,
    // and the copy itself is dropped when nothing reads the target.
    let fullp = |i: &Inst, pre: &str, v: usize| format!("{}{}.v{v}", i.path, &pre[1..]);
    let mut nwriters: HashMap<String, usize> = HashMap::new();
    let mut reads_all: BTreeSet<String> = BTreeSet::new();
    for u in &statics {
        let i = &insts[&u.inst];
        if let Some((rd, wr)) = fn_io.get(&(i.def.index(), u.unit.index())) {
            for (pre, v, _, _, _) in wr {
                *nwriters.entry(fullp(i, pre, *v)).or_default() += 1;
            }
            for (pre, v, _) in rd {
                reads_all.insert(fullp(i, pre, *v));
            }
        }
    }
    let mut alias: HashMap<String, String> = HashMap::new();
    let mut cont_taken = 0usize;
    // targets of aliases that are continuous assignments: their copy stays (the readers that are
    // not triggers, dynamic code among them, read it); only the triggers sample the source
    let mut cont_targets: BTreeSet<String> = BTreeSet::new();
    let mut alias_unit: HashMap<String, (usize, usize)> = HashMap::new();
    for u in &statics {
        let i = &insts[&u.inst];
        let key = (i.def.index(), u.unit.index());
        if !alias_ok.contains(&key) {
            continue;
        }
        let (rd, wr) = &fn_io[&key];
        let (wp, rp) = (fullp(i, &wr[0].0, wr[0].1), fullp(i, &rd[0].0, rd[0].1));
        // A copy by continuous assignment aliases a plain variable or a single-driver wire (a resolved
        // net - pads, `tri`, `inout` - is no native field a trigger could sample), and only a target
        // that no event-driven code writes (a forced or deposited copy differs from its source).
        if alias_cont.contains(&key) {
            let src = &d.defs[rd[0].2].vars[carc_ir::VarId::new(rd[0].1)];
            let plain = match &src.kind {
                carc_ir::VarKind::Net { resolution, .. } => {
                    *resolution == carc_ir::Resolution::Wire
                }
                _ => true,
            };
            if !plain || (wr[0].2 == top_def && dyn_writes.contains(&wr[0].1)) {
                continue;
            }
        }
        if alias_cont.contains(&key) {
            // bisect knob for a plan that fails with aliases: accept only the first N
            let lim: usize = std::env::var("CARC_ALIAS_LIMIT")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(usize::MAX);
            if cont_taken >= lim {
                continue;
            }
            cont_taken += 1;
            if std::env::var_os("CARC_ALIAS_LOG").is_some() && cont_taken <= 5 {
                eprintln!("ALIAS taken #{cont_taken}: {wp} <- {rp}");
            }
        }
        if wp != rp && nwriters.get(&wp) == Some(&1) {
            if alias_cont.contains(&key) {
                cont_targets.insert(wp.clone());
            }
            alias.insert(wp.clone(), rp);
            alias_unit.insert(wp, (u.inst.index(), u.unit.index()));
        }
    }
    if std::env::var_os("CARC_ALIAS_LOG").is_some() {
        eprintln!(
            "ALIAS alias_ok units {} aliases {} nwriters entries {}",
            alias_ok.len(),
            alias.len(),
            nwriters.len()
        );
        let mut shown = 0;
        for u in &statics {
            let i = &insts[&u.inst];
            let key = (i.def.index(), u.unit.index());
            if alias_ok.contains(&key)
                && (shown < 6 || {
                    let (rd, wr) = &fn_io[&key];
                    fullp(i, &wr[0].0, wr[0].1).contains("pad")
                        || fullp(i, &rd[0].0, rd[0].1).contains("pad")
                })
            {
                let (rd, wr) = &fn_io[&key];
                let (wp, rp) = (fullp(i, &wr[0].0, wr[0].1), fullp(i, &rd[0].0, rd[0].1));
                let nm = |t: &(String, usize, carc_ir::DefId)| {
                    d.defs[t.2].vars[carc_ir::VarId::new(t.1)]
                        .name
                        .as_str()
                        .to_string()
                };
                eprintln!(
                    "ALIAS unit {key:?}: {wp} <- {rp} ({} <- {}) cont {} nwriters {:?}",
                    d.defs[wr[0].2].vars[carc_ir::VarId::new(wr[0].1)]
                        .name
                        .as_str(),
                    nm(&rd[0]),
                    alias_cont.contains(&key),
                    nwriters.get(&wp)
                );
                shown += 1;
            }
        }
    }
    let canon = |x: &str| -> String {
        let mut x = x.to_string();
        for _ in 0..64 {
            match alias.get(&x) {
                Some(y) => x = y.clone(),
                None => break,
            }
        }
        x
    };
    let is_plain = |e: &str| {
        e.starts_with('s')
            && e.rsplit_once(".v")
                .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()))
            && e.split('.').all(|p| {
                p == "s"
                    || p.starts_with('c')
                        && p[1..].bytes().all(|c| c.is_ascii_digit())
                        && p.len() > 1
                    || p.starts_with('v')
                        && p[1..].bytes().all(|c| c.is_ascii_digit())
                        && p.len() > 1
            })
    };
    // Trigger sources, canonicalised through the aliases.
    let mut trig_cur: Vec<String> = Vec::new();
    // per trigger: the logical width of its packed two-plane sample (`trigger_q4`)
    let mut trig_q4: Vec<Option<u32>> = Vec::new();
    for t in &sch.triggers {
        let (raw, raw_w) = trigger_expr(d, &an, &insts, &kids, t)?;
        trig_q4.push(trigger_q4(d, &insts, t, raw_w));
        if is_plain(&raw) {
            trig_cur.push(canon(&raw));
        } else {
            for k in alias.keys() {
                if mentions(&raw, k) {
                    reads_all.insert(k.clone());
                }
            }
            trig_cur.push(raw);
        }
    }
    // Triggers on a bit that is a copy of a one-bit source (the gate cells and replications of a
    // clock network, `carc_schedule::bitfwd`) sample the source: same value at every sampling
    // point, so the same edges, and the clocked groups they start merge with the source's.
    let mut bit_alias_n = 0usize;
    let mut xalias_n = 0usize;
    let mut xclock_vars: std::collections::BTreeSet<usize> = Default::default();
    let mut bit_units: HashMap<UnitRef, usize> = HashMap::new();
    if insts.len() == 1
        && carc_schedule::bitfwd::enabled()
        && std::env::var_os("CARC_NO_DIRTY").is_none()
        && !all_dynamic
    {
        let bcs = carc_schedule::bitfwd::bit_copies(&sch, d, &an);
        let log = std::env::var_os("CARC_TRIG_LOG").is_some();
        if log {
            eprintln!("BITCOPY links {}", bcs.len());
        }
        if !bcs.is_empty() {
            bit_units = bcs.units();
            let tdef = &d.defs[top_def];
            for (ti, t) in sch.triggers.iter().enumerate() {
                if !matches!(t.edge, Edge::Pos | Edge::Neg) {
                    continue;
                }
                let inst = &insts[&t.unit.inst];
                let Some(body) = (match an.defs[inst.def].units[t.unit.unit].origin {
                    UnitOrigin::Proc(p) => {
                        Some(&d.defs[inst.def].bodies[d.defs[inst.def].procs[p].body])
                    }
                    UnitOrigin::Conn { .. } => None,
                }) else {
                    continue;
                };
                if log && trig_cur[ti] != "s.v0" && bit_alias_n < 12 {
                    eprintln!("BITTRY t{ti} {} place {:?}", trig_cur[ti], t.place);
                }
                let (v, bit) = match &t.place {
                    Place::Var(v) if bcs.var_bits(v.index()) == Some(1) => (v.index(), 0u64),
                    Place::Slice(b, i, 1, _) | Place::Index(b, i) => {
                        let Place::Var(v) = &**b else { continue };
                        let plain = matches!(
                            d.types.get(tdef.vars[*v].ty),
                            carc_ir::Type::Bits { view: None, .. }
                        );
                        let Some(c) = carc_schedule::bitfwd::const_value(d, inst.def, body, *i)
                        else {
                            continue;
                        };
                        if !plain || c < 0 || bcs.var_bits(v.index()).is_none_or(|w| c as u64 >= w)
                        {
                            continue;
                        }
                        (v.index(), c as u64)
                    }
                    _ => continue,
                };
                let Some(r) = bcs.resolve(v, bit) else {
                    if log && trig_cur[ti] != "s.v0" && bit_alias_n < 12 {
                        eprintln!("BITMISS t{ti} {} var {v} bit {bit}", trig_cur[ti]);
                    }
                    continue;
                };
                if log && bcs.var_bits(r.var) != Some(1) && bit_alias_n < 12 {
                    eprintln!(
                        "BITWIDE t{ti} var {v} -> var {} bit {} bits {:?} chain {}",
                        r.var,
                        r.bit,
                        bcs.var_bits(r.var),
                        r.units.len()
                    );
                }
                // The chain is all two-state variables, or (`CARC_NO_BITFWD_X=1` refuses) all native
                // two-plane fields: a copy of a four-state bit moves both planes, so the sample of
                // the source is the sample of the copy, unknown bit included (LRM 9.4.2 edges on X/Z
                // are those of the source's).
                let nq = r
                    .vars
                    .iter()
                    .filter(|x| quad_w(d, top_def, carc_ir::VarId::new(**x)).is_some())
                    .count();
                // (an element type of an unpacked array counts: `wire [3:0] gc [1:0]` is a link of a chain)
                let all_two = r.vars.iter().all(|x| {
                    let mut ty = tdef.vars[carc_ir::VarId::new(*x)].ty;
                    while let carc_ir::Type::Unpacked { elem, .. } = d.types.get(ty) {
                        ty = *elem;
                    }
                    d.types.bits_info(ty).is_some_and(|i| !i.four_state)
                });
                let chain_ok = (nq == 0 && all_two)
                    || (nq == r.vars.len() && carc_schedule::bitfwd::four_state_enabled());
                if bcs.var_bits(r.var) != Some(1) || !chain_ok {
                    continue;
                }
                if nq > 0 && trig_q4[ti].is_some() {
                    // the sample of a one-bit two-plane variable
                    trig_q4[ti] = Some(1);
                }
                let new = canon(&format!("s.v{}", r.var));
                if new != trig_cur[ti] {
                    if nq > 0 {
                        xalias_n += 1;
                        xclock_vars.extend(r.vars.iter().copied());
                    }
                    if log && bit_alias_n < 8 {
                        eprintln!("BITALIAS t{ti} {} -> {new}", trig_cur[ti]);
                    }
                    trig_cur[ti] = new;
                    bit_alias_n += 1;
                }
            }
        }
        if log {
            eprintln!("BITCOPY triggers aliased {bit_alias_n}");
        }
    }
    crate::gate::note_xclock_aliased(xalias_n, xclock_vars);
    if std::env::var_os("CARC_TRIG_LOG").is_some() {
        for (ti, t) in sch.triggers.iter().enumerate() {
            let inst = &insts[&t.unit.inst];
            let root = t.place.root().and_then(|r| match r {
                Place::Var(v) | Place::Hier(_, v) => Some(v.index()),
                _ => None,
            });
            let name = root.map_or("?".to_string(), |v| {
                d.defs[inst.def].vars[carc_ir::VarId::new(v)]
                    .name
                    .as_str()
                    .to_string()
            });
            eprintln!(
                "TRIG t{ti} {:?} cur {} src {}.{} def {}",
                t.edge,
                trig_cur[ti],
                inst.path,
                name,
                d.defs[inst.def].name.as_str()
            );
        }
    }
    // Clocked groups whose triggers are the same after aliasing run under one flag (`mgroups`, in
    // the order they run). The trigger aliases are decided first because the bits of the units
    // below follow this order.
    let mut early_leader: HashMap<(Edge, String), usize> = HashMap::new();
    for (ti, t) in sch.triggers.iter().enumerate() {
        early_leader
            .entry((t.edge, trig_cur[ti].clone()))
            .or_insert(ti);
    }
    let mut mgroups: Vec<(Vec<usize>, Vec<UnitRef>)> = Vec::new();
    {
        let mut gmap: HashMap<Vec<usize>, usize> = HashMap::new();
        for g in &sch.clocked {
            let mut lead: Vec<usize> = g
                .triggers
                .iter()
                .map(|t| early_leader[&(sch.triggers[t.index()].edge, trig_cur[t.index()].clone())])
                .collect();
            lead.sort_unstable();
            lead.dedup();
            match gmap.get(&lead) {
                Some(&i) => mgroups[i].1.extend(g.units.iter().cloned()),
                None => {
                    gmap.insert(lead.clone(), mgroups.len());
                    mgroups.push((lead, g.units.clone()));
                }
            }
        }
    }
    // ---- non-blocking targets without a shadow --------------------------------------------------
    // A variable with one writer, a clocked unit that stores to it non-blockingly, and no other
    // clocked reader in the design needs no `n` field and no commit pass: the unit computes the
    // new value in a local and stores it when it returns (every reader that remains runs after the
    // clocked groups, and trigger sampling runs before them). Decided per variable. Departure:
    // Verilator keeps a `__Vdly` shadow and a commit in the nba region; this uses the whole-design
    // reader sets the schedule already has.
    {
        let fp = |i: &Inst, pre: &str, v: usize| format!("{}{}.v{v}", i.path, &pre[1..]);
        let mut clocked_count: HashMap<(usize, usize), usize> = HashMap::new();
        for g in &sch.clocked {
            for u in &g.units {
                *clocked_count
                    .entry((u.inst.index(), u.unit.index()))
                    .or_default() += 1;
            }
        }
        // full variable path -> writer units with "all its writes are non-blocking"
        let mut writers: HashMap<String, Vec<UnitFlag>> = HashMap::new();
        let mut readers: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        // every static unit reading a variable (clocked or not)
        let mut all_rd: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
        for u in &statics {
            let i = &insts[&u.inst];
            let key = (u.inst.index(), u.unit.index());
            let Some((rd, wr)) = fn_io.get(&(i.def.index(), u.unit.index())) else {
                continue;
            };
            let mut mine: HashMap<String, bool> = HashMap::new();
            for (pre, v, _, nba, _) in wr {
                let e = mine.entry(fp(i, pre, *v)).or_insert(true);
                *e &= *nba;
            }
            for (f, all_nba) in mine {
                writers.entry(f).or_default().push((key, all_nba));
            }
            if clocked_count.contains_key(&key) {
                for (pre, v, _) in rd {
                    readers.entry(fp(i, pre, *v)).or_default().push(key);
                }
            }
            for (pre, v, _) in rd {
                all_rd.entry(fp(i, pre, *v)).or_default().push(key);
            }
        }
        // Execution order. The units of a clocked group read the values from before the edge, so
        // their order is free except for side effects and blocking stores: within each run of
        // pure non-blocking units the readers of a variable are put before its writer
        // (reverse postorder of the reader -> writer graph; a cycle leaves some reader after its
        // writer), so the writer can store in place (`direct`) with no `n` shadow and no commit.
        // `CARC_OLD_DIRECT=1` (generation time) keeps the schedule order and the rule "no other
        // clocked reader".
        let ordered = std::env::var_os("CARC_OLD_DIRECT").is_none();
        if ordered {
            // A unit may move within its run when it has no call (callee effects unknown) and
            // its stores are non-blocking, or blocking to a variable only it reads and writes
            // (the `sum` of a printing unit). Units that print or store blocking keep their
            // relative order (`chained`).
            let unit_class = |u: &UnitRef| -> Option<bool> {
                let i = &insts[&u.inst];
                let fk = (i.def.index(), u.unit.index());
                let key = (u.inst.index(), u.unit.index());
                if clocked_count.get(&key) != Some(&1) {
                    return None;
                }
                let (_, wr) = fn_io.get(&fk)?;
                let mut chained = false;
                for (pre, v, _, nba, _) in wr {
                    if *nba {
                        continue;
                    }
                    let f = fp(i, pre, *v);
                    if writers.get(&f).is_none_or(|w| w.len() != 1)
                        || all_rd.get(&f).is_some_and(|r| r.iter().any(|k| *k != key))
                        || dyn_refs.contains(v)
                        || dyn_writes.contains(v)
                    {
                        return None;
                    }
                    chained = true;
                }
                let dfn = carc_ir::DefId::new(fk.0);
                let un = &an.defs[dfn].units[carc_analyze::UnitId::new(fk.1)];
                let bid = match un.origin {
                    UnitOrigin::Proc(p) => d.defs[dfn].procs[p].body,
                    UnitOrigin::Conn { body, .. } => body,
                };
                let ops = &d.defs[dfn].bodies[bid].values;
                if ops.iter().any(|vd| {
                    matches!(
                        vd.op,
                        Op::Triggered(_) | Op::Call { .. } | Op::DpiCall { .. }
                    )
                }) {
                    return None;
                }
                if sys_units.contains(&fk) || ops.iter().any(|vd| matches!(vd.op, Op::SysCall(..)))
                {
                    chained = true;
                }
                Some(chained)
            };
            let permutable = |u: &UnitRef| unit_class(u).is_some();
            for (_, us) in mgroups.iter_mut() {
                let mut out: Vec<UnitRef> = Vec::with_capacity(us.len());
                let mut seg: Vec<UnitRef> = Vec::new();
                let flush = |seg: &mut Vec<UnitRef>, out: &mut Vec<UnitRef>| {
                    if seg.len() > 1 && seg.len() <= 50_000 {
                        let n = seg.len();
                        let at: HashMap<(usize, usize), usize> = seg
                            .iter()
                            .enumerate()
                            .map(|(j, u)| ((u.inst.index(), u.unit.index()), j))
                            .collect();
                        // edge a -> b: `a` reads a variable `b` writes, so `a` runs first
                        let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
                        for (j, u) in seg.iter().enumerate() {
                            let i = &insts[&u.inst];
                            if let Some((rd, _)) = fn_io.get(&(i.def.index(), u.unit.index())) {
                                for (pre, v, _) in rd {
                                    if let Some(ws) = writers.get(&fp(i, pre, *v)) {
                                        for (wk, _) in ws {
                                            if let Some(&b) = at.get(wk)
                                                && b != j
                                                && !adj[j].contains(&b)
                                            {
                                                adj[j].push(b);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // units with effects keep their relative order
                        let mut prev: Option<usize> = None;
                        for (j, u) in seg.iter().enumerate() {
                            if unit_class(u) == Some(true) {
                                if let Some(p) = prev
                                    && !adj[p].contains(&j)
                                {
                                    adj[p].push(j);
                                }
                                prev = Some(j);
                            }
                        }
                        let mut state = vec![0u8; n];
                        let mut post: Vec<usize> = Vec::with_capacity(n);
                        for r in 0..n {
                            if state[r] != 0 {
                                continue;
                            }
                            let mut stack: Vec<(usize, usize)> = vec![(r, 0)];
                            state[r] = 1;
                            while let Some((x, k)) = stack.pop() {
                                if k < adj[x].len() {
                                    stack.push((x, k + 1));
                                    let y = adj[x][k];
                                    if state[y] == 0 {
                                        state[y] = 1;
                                        stack.push((y, 0));
                                    }
                                } else {
                                    post.push(x);
                                }
                            }
                        }
                        for &j in post.iter().rev() {
                            out.push(seg[j]);
                        }
                    } else {
                        out.extend(seg.iter().copied());
                    }
                    seg.clear();
                };
                for u in us.iter() {
                    if permutable(u) {
                        seg.push(*u);
                    } else {
                        flush(&mut seg, &mut out);
                        out.push(*u);
                    }
                }
                flush(&mut seg, &mut out);
                *us = out;
            }
        }
        // position of each clocked unit in the run order (first and last occurrence)
        let mut pos_first: HashMap<(usize, usize), usize> = HashMap::new();
        let mut pos_last: HashMap<(usize, usize), usize> = HashMap::new();
        for (n, u) in mgroups.iter().flat_map(|(_, us)| us.iter()).enumerate() {
            let k = (u.inst.index(), u.unit.index());
            pos_first.entry(k).or_insert(n);
            pos_last.insert(k, n);
        }
        // (def, unit) -> (prefix, var) -> eligible in every instance running the unit
        let mut elig: BTreeMap<(usize, usize), BTreeMap<(String, usize), bool>> = BTreeMap::new();
        for u in &statics {
            let i = &insts[&u.inst];
            let key = (u.inst.index(), u.unit.index());
            let Some((_, wr)) = fn_io.get(&(i.def.index(), u.unit.index())) else {
                continue;
            };
            for (pre, v, o, nba, _) in wr {
                if !*nba {
                    continue;
                }
                let f = fp(i, pre, *v);
                // `CARC_DQ_UNSAFE=order` (generation time; UNSOUND, for the reducer that proves the rule): a two-plane
                // target is stored in place whatever clocked units read it
                let unordered =
                    unsafe_dq("order") && quad_w(d, *o, carc_ir::VarId::new(*v)).is_some();
                let ok = clocked_count.get(&key) == Some(&1)
                    && writers[&f].len() == 1
                    && writers[&f][0].1
                    && (unordered
                        || readers.get(&f).is_none_or(|r| {
                            r.iter().all(|k| {
                                *k == key
                                    || (ordered
                                        && pos_last
                                            .get(k)
                                            .zip(pos_first.get(&key))
                                            .is_some_and(|(rl, wf)| rl < wf))
                            })
                        }));
                let e = elig
                    .entry((i.def.index(), u.unit.index()))
                    .or_default()
                    .entry((pre.clone(), *v))
                    .or_insert(true);
                *e &= ok;
            }
        }
        for ((di, ui), vars) in elig {
            if split_units.contains_key(&(di, ui)) {
                continue;
            }
            // two-plane targets the unit may store in place (`Fast::plan_dq` decides per unit whether it reads them)
            let mut direct_q: Vec<(String, usize)> = Vec::new();
            let direct: Vec<(String, usize, u32)> = vars
                .into_iter()
                .filter(|(_, ok)| *ok)
                .filter_map(|((pre, v), _)| {
                    let owner = fn_io[&(di, ui)]
                        .1
                        .iter()
                        .find(|w| w.0 == pre && w.1 == v)
                        .map(|w| w.2)?;
                    // a two-plane variable is stored whole from the unit's `Q` (no local copy); one the unit never
                    // reads is stored in place, as a blocking store of its planes
                    if quad_w(d, owner, carc_ir::VarId::new(v)).is_some() {
                        if !crate::fast::is_forced_native(owner.index(), v)
                            && crate::fast::xspec_on()
                            && crate::fast::xbit(v).is_some()
                            && std::env::var_os("CARC_NO_DQ").is_none()
                        {
                            direct_q.push((pre, v));
                        }
                        return None;
                    }
                    // a forced native variable keeps its shadow: the commit pass applies the
                    // force mask (`fast::force_fix_shadow`), a local written back would not
                    if crate::fast::is_forced_native(owner.index(), v) {
                        return None;
                    }
                    nat_width(d, owner, carc_ir::VarId::new(v)).map(|w| (pre, v, w))
                })
                .collect();
            if direct.is_empty() && direct_q.is_empty() {
                continue;
            }
            let def = carc_ir::DefId::new(di);
            let uid = carc_analyze::UnitId::new(ui);
            let unit = &an.defs[def].units[uid];
            let bid = match unit.origin {
                UnitOrigin::Proc(p) => d.defs[def].procs[p].body,
                UnitOrigin::Conn { body, .. } => body,
            };
            let body = &d.defs[def].bodies[bid];
            // a combinational unit may hold a `unique`/`priority` case too: its no-match warning is queued and
            // told after the static evaluation like a clocked unit's (CSR file of the CVA6 core: its
            // `always_comb` stayed on the event kernel for it). `CARC_NO_COMB_UNIQUE_WARN=1` keeps them out.
            let ctx_ok = clocked_units.contains(&(di, ui)) && !other_units.contains(&(di, ui));
            let warn_ok = ctx_ok || std::env::var_os("CARC_NO_COMB_UNIQUE_WARN").is_none();
            // the emitter of the unit with its direct targets: the two-state one, or (`quad`) the four-state one
            let build = |quad: bool, direct_q: &[(String, usize)]| {
                let mut f = Fast::new(d, def, &kids, body, "s")
                    .with_warn(warn_ok, ((di as u32) << 20) | ui as u32)
                    .with_funcs(fsink.clone())
                    .with_direct(direct.clone())
                    .with_direct_q(direct_q.to_vec());
                if clocked_units.contains(&(di, ui)) {
                    f = f.with_assoc(crate::fast::AssocMode::Static);
                }
                // (the same forwarding as the first emission: the copy may be gone)
                if def == top_def && !cfwd.map.is_empty() {
                    f = f.with_fwd(cfwd.map.clone());
                }
                if def == top_def && !cfwd.sel.is_empty() {
                    f = f.with_selfwd(selfwd.clone());
                }
                if def == top_def
                    && clocked_units.contains(&(di, ui))
                    && std::env::var_os("CARC_NO_DLY_STATIC").is_none()
                {
                    f = f.with_dly(sys_cfg(di).0);
                }
                if sys_units.contains(&(di, ui)) {
                    let (tf, unit, scope) = sys_cfg(di);
                    f = f.with_sys(tf, unit, scope);
                }
                if quad {
                    f = f.with_quad(Default::default());
                }
                f
            };
            let uname = format!("u{di}_{ui}");
            let quad_unit = quad_units.contains(&(di, ui));
            // (an in-place store that the emitter cannot express leaves the unit as the first emission made it)
            let emitted = match build(quad_unit, &direct_q).function_io_g(&uname, FMode::Unit, None)
            {
                Err(_) if direct.is_empty() => continue,
                e => e?,
            };
            let (mut text, n, rd, wr, rd_facts) = emitted;
            // a unit that had a fast body keeps it: the same unit as integer code with the same direct targets
            let mut dual_text = None;
            // (lane v9-sva2: a clocked unit with a system call or only two-state direct targets keeps its fast body too: the
            // static assertion units hold both, and the four-state body of each ran at every clock edge)
            let keep_dual = sva_keep_dual()
                && an.defs[def].units[uid].class == carc_analyze::UnitClass::Clocked
                && is_sva_body(body);
            if quad_unit
                && crate::fast::xspec_on()
                && dual_info.contains_key(&(di, ui))
                && (!direct_q.is_empty() || keep_dual)
                && (!sys_units.contains(&(di, ui)) || keep_dual)
                && an.defs[def].units[uid].class != carc_analyze::UnitClass::Comb
            {
                let ff = build(false, &direct_q);
                crate::fast::set_xfast(true);
                let fast = ff.function_io_g(&format!("{uname}_f"), FMode::Unit, None);
                crate::fast::set_xfast(false);
                let birth = crate::fast::take_xbirth();
                let xreads = crate::fast::take_xreads();
                if let (Ok((ftext, _, frd, ..)), None) = (fast, birth) {
                    let mut recs = Vec::new();
                    set_xf_unit(&an, def, top_def, uid, &rd, &cfwd);
                    let t = dual_unit(
                        d,
                        def,
                        &uname,
                        text.clone(),
                        &ftext,
                        &rd.iter().chain(frd.iter()).cloned().collect::<Vec<_>>(),
                        &frd,
                        &xreads,
                        &an.defs[def].units[uid].class,
                        body,
                        &mut recs,
                        None,
                    );
                    let bail = ftext.contains(&format!("{uname}_s(s); return;"));
                    XF_UNIT.with(|c| c.borrow_mut().clear());
                    dual_info.insert(
                        (di, ui),
                        DualRec {
                            wtests: XF_WT.with(|c| c.take()),
                            slen: 0,
                            xq: crate::xq::info_of(&t, &uname),
                            bail,
                            tests: recs,
                            abody: (!ftext.contains("pend_warn("))
                                .then(|| {
                                    crate::fuse::unit_body_text(&ftext, &format!("{uname}_f"), di)
                                })
                                .flatten(),
                            fbody: crate::fuse::unit_body(
                                &ftext.replace(
                                    &format!("{uname}_s(s); return;"),
                                    "bail = true; break 'fc;",
                                ),
                                &format!("{uname}_f"),
                                di,
                            ),
                        },
                    );
                    dual_text = Some(t);
                } else {
                    dual_info.remove(&(di, ui));
                }
            } else if dual_info.contains_key(&(di, ui)) {
                // (a unit with direct two-state targets was emitted again without its fast body before too)
                dual_info.remove(&(di, ui));
            }
            if let Some(t) = dual_text {
                text = t;
            }
            fn_gd.insert((di, ui), read_guards(&rd, &rd_facts, top_def));
            if let Some((n, key)) = rng_units.get(&(di, ui)) {
                add_rng_scope(&mut text, &uname, *n, *key);
            }
            add_flush(&mut text, &uname, ((di as u32) << 20) | ui as u32);
            unit_text.insert((di, ui), (text, n));
            fn_io.insert((di, ui), (rd, wr));
        }
    }
    for ((di, _), out) in &fsink.borrow().done {
        // package functions (key above every Definition index) go with the top Definition
        let di = if *di >= crate::fast::PKG_KEY {
            top_def.index()
        } else {
            *di
        };
        def_code.entry(di).or_default().push_str(&out.text);
        functions += 1;
    }
    for ((di, _), (text, n)) in &unit_text {
        ops_total += n;
        max_fn_ops = max_fn_ops.max(*n);
        def_code.entry(*di).or_default().push_str(text);
        functions += 1;
    }

    let mut dead: BTreeSet<(usize, usize)> = BTreeSet::new();
    // A forwarded copy nothing reads any more (no emitted read, trigger or event-driven use)
    for (b, u) in &cfwd.unit {
        let w = format!("s.v{b}");
        if crate::fast::xfwd_unsafe() {
            dead.insert((u.inst.index(), u.unit.index()));
            continue;
        }
        let trig_use = trig_cur
            .iter()
            .any(|t| *t == w || (!is_plain(t) && mentions(t, &w)));
        if !reads_all.contains(&w)
            && !trig_use
            && !dyn_refs.contains(b)
            && !dyn_evt.contains(b)
            && !dyn_writes.contains(b)
            && !init_refs.contains(b)
        {
            dead.insert((u.inst.index(), u.unit.index()));
        }
    }
    // The alias rules below (a copy dead when no unit reads its target, dynamic reads redirected to
    // the source) were decided for designs whose static units read the copy: keep deciding them as
    // if the forwarded reads were still there.
    if std::env::var_os("CARC_FWD_LOG").is_some() {
        let dead_copies = cfwd
            .unit
            .values()
            .filter(|u| dead.contains(&(u.inst.index(), u.unit.index())))
            .count();
        eprintln!(
            "carc-native: copy forwarding: {} copy units dead of {}",
            dead_copies,
            cfwd.unit.len()
        );
        if std::env::var("CARC_FWD_LOG").is_ok_and(|v| v == "all") {
            for (b, u) in &cfwd.unit {
                if !dead.contains(&(u.inst.index(), u.unit.index())) {
                    let nm = d.defs[top_def].vars[carc_ir::VarId::new(*b)].name.as_str();
                    let w = format!("s.v{b}");
                    eprintln!(
                        "fwd-live: v{b} {nm} (reads_all {} trig {} dyn_refs {} dyn_evt {} dyn_writes {} init {})",
                        reads_all.contains(&w),
                        trig_cur
                            .iter()
                            .any(|t| *t == w || (!is_plain(t) && mentions(t, &w))),
                        dyn_refs.contains(b),
                        dyn_evt.contains(b),
                        dyn_writes.contains(b),
                        init_refs.contains(b)
                    );
                    for t in trig_cur.iter().filter(|t| **t == w || mentions(t, &w)) {
                        eprintln!("fwd-live-trig: {t}");
                    }
                }
            }
        }
    }
    for b in &cfwd.was_read {
        reads_all.insert(format!("s.v{b}"));
    }
    for (w, u) in &alias_unit {
        // Top variables may be read by dynamic code, so only child variables can die.
        if !reads_all.contains(w) && w.contains(".c") {
            dead.insert(*u);
        }
    }
    // A top variable the copy of which only plain dynamic reads need: those reads use the source.
    let mut lazy: HashMap<usize, String> = HashMap::new();
    if lazy_ok {
        for (w, u) in &alias_unit {
            let Some(v) = w.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok()) else {
                continue;
            };
            if !reads_all.contains(w)
                && !cont_targets.contains(w)
                && !dyn_evt.contains(&v)
                && !dyn_writes.contains(&v)
                && !init_refs.contains(&v)
                && let Some(src) = alias.get(w)
            {
                lazy.insert(v, canon(src));
                dead.insert(*u);
            }
        }
    }
    if std::env::var_os("CARC_LAZY_LOG").is_some() {
        eprintln!("LAZY {} variables (lazy_ok {lazy_ok})", lazy.len());
        for (v, src) in lazy.iter().take(8) {
            let var = &d.defs[top_def].vars[carc_ir::VarId::new(*v)];
            eprintln!(
                "LAZY v{v} {} quad {:?} <- {src}",
                var.name.as_str(),
                quad_w(d, top_def, carc_ir::VarId::new(*v))
            );
        }
    }
    // Bit copies (`carc_schedule::bitfwd`): the clock-network units whose destination nothing
    // reads any more once the triggers sample the source. A variable dies when no static unit
    // that stays reads it, no trigger samples it, no event-driven code touches it and every
    // static writer of it is a bit copy; its copy units then stop reading their sources, which
    // can free the next link of the chain. Nothing observes a dropped variable (the tracing and
    // VPI planners keep every unit: `OBSERVE_ALL`).
    if !bit_units.is_empty() && !OBSERVE_ALL.with(|c| c.get()) && bit_alias_n > 0 {
        let key = |u: &UnitRef| (u.inst.index(), u.unit.index());
        // `CARC_BITFWD_X_UNSAFE=dropall` (generation time, unsound, for the proof test): the copy units of
        // four-state bits leave the schedule whether or not a unit still reads their destination.
        if std::env::var("CARC_BITFWD_X_UNSAFE").is_ok_and(|v| v == "dropall") {
            for (u, v) in &bit_units {
                if quad_w(d, top_def, carc_ir::VarId::new(*v)).is_some() {
                    dead.insert(key(u));
                }
            }
        }
        let mut by_dst: BTreeMap<usize, Vec<UnitRef>> = BTreeMap::new();
        for (u, v) in &bit_units {
            by_dst.entry(*v).or_default().push(*u);
        }
        // readers per variable among the units that stay
        let reads_of = |u: &UnitRef| -> BTreeSet<String> {
            let i = &insts[&u.inst];
            fn_io
                .get(&(i.def.index(), u.unit.index()))
                .map(|(rd, _)| rd.iter().map(|(pre, v, _)| fullp(i, pre, *v)).collect())
                .unwrap_or_default()
        };
        let mut rd_cnt: HashMap<String, usize> = HashMap::new();
        for u in &statics {
            if dead.contains(&key(u)) {
                continue;
            }
            for p in reads_of(u) {
                *rd_cnt.entry(p).or_default() += 1;
            }
        }
        let mut changed = true;
        let mut killed = 0usize;
        while changed {
            changed = false;
            for (v, us) in &by_dst {
                let w = format!("s.v{v}");
                if us.iter().all(|u| dead.contains(&key(u)))
                    || rd_cnt.get(&w).copied().unwrap_or(0) > 0
                    || nwriters.get(&w).copied().unwrap_or(0) != us.len()
                    || trig_cur
                        .iter()
                        .any(|t| *t == w || (!is_plain(t) && mentions(t, &w)))
                    || dyn_refs.contains(v)
                    || dyn_evt.contains(v)
                    || dyn_writes.contains(v)
                    || init_refs.contains(v)
                {
                    continue;
                }
                for u in us {
                    if dead.insert(key(u)) {
                        killed += 1;
                        for p in reads_of(u) {
                            if let Some(c) = rd_cnt.get_mut(&p) {
                                *c = c.saturating_sub(1);
                            }
                        }
                    }
                }
                changed = true;
            }
        }
        if std::env::var_os("CARC_TRIG_LOG").is_some() {
            eprintln!("BITCOPY dead copy units {killed} of {}", bit_units.len());
        }
    }
    let live = |st: &&CombStep| !matches!(st, CombStep::Unit(u) if dead.contains(&(u.inst.index(), u.unit.index())));
    ico_steps.retain(live);
    comb_steps.retain(live);

    // ---- shadow and blocking write sets, per owner Definition ------------------------------------
    let mut nba_vars: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut blk_vars: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for ((di, ui), (_, wr)) in &fn_io {
        // The blocking store of a `force` of a forced native variable is the force mask's
        // business: the commit of a non-blocking writer of the same variable puts the forced
        // bits back (`force_fix_shadow`), so it does not make the variable "mixed" (lane
        // v8-cal5; `CARC_NO_FORCE_MIXED=1` restores the refusal).
        let force_only = if std::env::var_os("CARC_NO_FORCE_MIXED").is_none()
            && let Some(da) = an.defs.get(carc_ir::DefId::new(*di))
            && let Some(u) = da.units.get(carc_analyze::UnitId::new(*ui))
            && let carc_analyze::UnitOrigin::Proc(p) = u.origin
        {
            let dd = &d.defs[carc_ir::DefId::new(*di)];
            forced_only_cells(carc_ir::DefId::new(*di), &dd.bodies[dd.procs[p].body])
        } else {
            BTreeSet::new()
        };
        for (_, v, o, nba, _) in wr {
            if *nba {
                nba_vars.entry(o.index()).or_default().insert(*v);
            } else if !(o.index() == *di && force_only.contains(v)) {
                blk_vars.entry(o.index()).or_default().insert(*v);
            }
        }
    }
    // A variable with a shadow (non-blocking writers) cannot also be stored blockingly: every
    // static unit writing it goes to the event kernel (replanned).
    let mut mixed = false;
    for (o, ns) in &nba_vars {
        if let Some(bs) = blk_vars.get(o) {
            // An unpacked array has no shadow: its non-blocking writes are queued and committed, its
            // blocking writes land at once, so elements written either way do not clash.
            let both: BTreeSet<usize> = ns
                .intersection(bs)
                .copied()
                .filter(|v| {
                    nat_array(d, carc_ir::DefId::new(*o), carc_ir::VarId::new(*v)).is_none()
                })
                .collect();
            if both.is_empty() {
                continue;
            }
            // Disjoint exact bits, the blocking ones written by combinational units only
            // (`assign q[0] = ..;` beside `q[i+1] <= q[i]` flops): the shadow is copied from the
            // variable just before its non-blocking writer runs and committed right after, and no
            // combinational unit runs in between, so the committed copy carries the other bits
            // unchanged. `CARC_NO_MIXED_BITS=1` keeps the rejection.
            let clocked_units: BTreeSet<(usize, usize)> = sch
                .clocked
                .iter()
                .flat_map(|g| g.units.iter())
                .map(|u| (insts[&u.inst].def.index(), u.unit.index()))
                .collect();
            // the units writing each variable of this Definition, in `fn_io` order (one pass; a scan
            // of every unit per variable took OpenPiton 8x8, 1.4M units, an hour)
            let mut writers_of: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
            for (key, (_, wr)) in &fn_io {
                for x in wr.iter().filter(|x| x.2.index() == *o) {
                    let e = writers_of.entry(x.1).or_default();
                    if e.last() != Some(key) {
                        e.push(*key);
                    }
                }
            }
            let disjoint = |v: usize| -> bool {
                if std::env::var_os("CARC_NO_MIXED_BITS").is_some() || dyn_writes.contains(&v) {
                    return false;
                }
                let def = carc_ir::DefId::new(*o);
                let da = &an.defs[def];
                let var = carc_ir::VarId::new(v);
                let mut nb: Vec<(u64, u64)> = Vec::new();
                let mut bl: Vec<(u64, u64)> = Vec::new();
                for key in writers_of.get(&v).into_iter().flatten() {
                    let ((di, ui), (_, wr)) = (key, &fn_io[key]);
                    let mine: Vec<_> = wr
                        .iter()
                        .filter(|x| x.2.index() == *o && x.1 == v)
                        .collect();
                    if mine.is_empty() {
                        continue;
                    }
                    if *di != *o
                        || mine.iter().any(|x| x.0 != "s")
                        || (mine.iter().any(|x| x.3) && mine.iter().any(|x| !x.3))
                        || (!mine[0].3 && clocked_units.contains(&(*di, *ui)))
                    {
                        return false;
                    }
                    let mut iv = Vec::new();
                    let u = &da.units[carc_analyze::UnitId::new(*ui)];
                    for a in u.writes.iter() {
                        if da.slots.as_var(a.slot) == Some(var) {
                            if !a.exact {
                                return false;
                            }
                            iv.push((a.lo, a.hi));
                        }
                    }
                    if iv.is_empty() {
                        return false;
                    }
                    if mine[0].3 {
                        nb.extend(iv)
                    } else {
                        bl.extend(iv)
                    }
                }
                !bl.iter()
                    .any(|(l, h)| nb.iter().any(|(nl, nh)| l < nh && nl < h))
            };
            let both: BTreeSet<usize> = both.into_iter().filter(|v| !disjoint(*v)).collect();
            if both.is_empty() {
                continue;
            }
            mixed = true;
            if std::env::var_os("CARC_MIXED_LOG").is_some() {
                for v in &both {
                    eprintln!(
                        "carc-native: mixed blocking/non-blocking variable {}",
                        d.defs[carc_ir::DefId::new(*o)].vars[carc_ir::VarId::new(*v)].name
                    );
                }
            }
            for (key, (_, wr)) in &fn_io {
                if wr.iter().any(|x| x.2.index() == *o && both.contains(&x.1)) {
                    unit_failed(*key, "variable written blocking and non-blocking");
                }
            }
        }
    }
    if mixed {
        return unsup("a variable written both blocking and non-blocking by static units");
    }

    // Top variables that the input-combo and comb steps read but no static unit writes: the
    // only way those steps need re-running on entry is one of these changing (a dynamic write).
    let mut top_written: BTreeSet<usize> = BTreeSet::new();
    for u in &statics {
        if u.inst == top
            && let Some((_, wr)) = fn_io.get(&(top_def.index(), u.unit.index()))
        {
            for (pre, v, o, _, _) in wr {
                if pre == "s" && *o == top_def {
                    top_written.insert(*v);
                }
            }
        }
    }
    // How many edge/change terms wait on each top variable. Verilator inlines a net with a lone
    // trigger term into it (`@(posedge w)` alone samples the expression that drives `w`: no
    // edge at time 0, measured with 5.053), so only a net with several terms (`posedge` and
    // `negedge`, as `bsg_nonsynth_reset_gen`) stays a variable whose `__Vtrigprevexpr`
    // temporary starts at the value before the time-0 settle.
    let mut readers: HashMap<usize, usize> = dyn_readers.clone();
    // The same per trigger source, whatever its path (a child's variable reads `s.c0.v3`).
    let mut trig_terms: HashMap<String, usize> = HashMap::new();
    {
        let mut seen: std::collections::HashSet<(Edge, &str)> = std::collections::HashSet::new();
        for (t, cur) in sch.triggers.iter().zip(&trig_cur) {
            if seen.insert((t.edge, cur.as_str())) {
                *trig_terms.entry(cur.clone()).or_default() += 1;
                if let Some(c) = cur
                    .strip_prefix("s.v")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    *readers.entry(c).or_default() += 1;
                }
            }
        }
    }
    let mut comb_in: BTreeSet<usize> = BTreeSet::new();
    for st in ico_steps.iter().chain(comb_steps.iter()) {
        let us: Vec<&UnitRef> = match st {
            CombStep::Unit(u) => vec![u],
            CombStep::Loop { units: us, .. } => us.iter().collect(),
        };
        for u in us {
            if u.inst == top
                && let Some((rd, _)) = fn_io.get(&(top_def.index(), u.unit.index()))
            {
                for (pre, v, o) in rd {
                    // A variable the static part also writes is still an input when dynamic code
                    // writes it too (an `initial` setting a register a clocked unit updates).
                    if pre == "s"
                        && *o == top_def
                        && (!top_written.contains(v) || dyn_writes.contains(v))
                    {
                        comb_in.insert(*v);
                    }
                }
            }
        }
    }
    // Activity-driven evaluation (flattened designs): clocked units run only when something they
    // read changed, so the inputs they read that event-driven code writes are watched too.
    let dirty_ok = insts.len() == 1 && std::env::var_os("CARC_NO_DIRTY").is_none();
    if dirty_ok {
        for g in &sch.clocked {
            for u in &g.units {
                if let Some((rd, _)) = fn_io.get(&(top_def.index(), u.unit.index())) {
                    for (pre, v, o) in rd {
                        // arrays are not compared: a unit reading one that event-driven code
                        // writes is never skipped (see `clk_bit`)
                        if pre == "s"
                            && *o == top_def
                            && (dyn_writes.contains(v) || !top_written.contains(v))
                            && nat_array(d, top_def, carc_ir::VarId::new(*v)).is_none()
                        {
                            comb_in.insert(*v);
                        }
                    }
                }
            }
        }
    }
    // A wide native variable nobody writes (no static unit, no event-driven code) is a constant.
    comb_in.retain(|v| {
        nat_width(d, top_def, carc_ir::VarId::new(*v))
            .is_none_or(|w| w <= 128 || (wide_threads && dyn_writes.contains(v)))
    });
    // Top variables that are trigger sources and that no static unit writes: dynamic code moves them.
    let mut trig_top: BTreeSet<usize> = BTreeSet::new();
    for cur in &trig_cur {
        if let Some(c) = cur
            .strip_prefix("s.v")
            .and_then(|n| n.parse::<usize>().ok())
            && is_plain(cur)
            && !top_written.contains(&c)
        {
            trig_top.insert(c);
        } else if !is_plain(cur) && std::env::var_os("CARC_NO_SELECT_WATCH").is_none() {
            // A trigger on a part of a variable (`posedge sel[20]`, a computed source): the
            // top-level variables its expression names are trigger sources too. Without them in
            // the watch set a store by event-driven code never asks the static part to sample.
            for c in top_vars_named(cur) {
                if !top_written.contains(&c) {
                    trig_top.insert(c);
                }
            }
        }
    }
    let watch: BTreeSet<usize> = comb_in.union(&trig_top).copied().collect();
    // Trigger sources whose changes are marked (`tg`): a variable some trigger samples, that no
    // event-driven code writes unseen (a watched input, or a static-only variable). A round
    // samples only the marked ones (an unmarked source did not change since the last sample, so
    // it has no edge): not every trigger of the design. Off by default (`CARC_TG=1` at generation
    // time turns it on): measured a loss on C906, where nearly every gated clock follows the clock
    // and so is marked in every round (docs/perf-dynamic.md).
    // `sparse_on` (default for a design of at least `sparse::min_groups()` triggers plus groups,
    // `CARC_NO_SPARSE_TRIG=1` at generation time turns it off, the same variable at run time
    // selects the dense passes of the one binary): the marks drive the sample and a bitset of fired
    // groups drives the copy, run and commit passes (`sparse.rs`).
    // lane v9-piton: also a design with many distinct change terms (`sparse::min_change`), whatever its size
    let n_change_terms = {
        let mut seen: HashSet<&str> = HashSet::new();
        sch.triggers
            .iter()
            .zip(&trig_cur)
            .filter(|(t, cur)| t.edge == Edge::Change && seen.insert(cur.as_str()))
            .count()
    };
    let sparse_on = dirty_ok
        && std::env::var_os("CARC_NO_SPARSE_TRIG").is_none()
        && std::env::var_os("CARC_OLD_STATEVAL").is_none()
        && (sch.triggers.len() + mgroups.len() >= crate::sparse::min_groups()
            || n_change_terms >= crate::sparse::min_change());
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: trigger census: {} triggers ({} distinct change terms), {} groups, sparse round {}",
            sch.triggers.len(),
            n_change_terms,
            mgroups.len(),
            if sparse_on { "on" } else { "off" }
        );
    }
    let tg_dense = std::env::var_os("CARC_TG").is_some() && !sparse_on;
    // Dense round only (not the sparse or marked-source samplers, not the split `static_eval` of a
    // design with thousands of groups): `trigsplit` samples a round with neither a deferred time-0
    // evaluation (`dfr`) nor an initial edge (`xie`) by the bare edge terms and keeps the general
    // text for the rounds that have one (`CARC_NO_TRIGSPLIT=1` at generation time keeps the one
    // text). `fwfuse` ORs a trigger's flag into the dispatch words of every group it fires, instead of
    // building one flag per group and one mask statement per group (`CARC_NO_FWFUSE=1`).
    let dense_plain = !sparse_on
        && !tg_dense
        && sch.triggers.len() + mgroups.len() < crate::evalsplit::min_groups();
    let trigsplit = dense_plain && std::env::var_os("CARC_NO_TRIGSPLIT").is_none();
    let mut tg_bit: BTreeMap<usize, usize> = BTreeMap::new();
    if dirty_ok
        && (sparse_on || tg_dense)
        && std::env::var_os("CARC_OLD_STATEVAL").is_none()
        && (sparse_on || sch.triggers.len() + mgroups.len() <= crate::evalsplit::MIN_GROUPS)
    {
        for cur in &trig_cur {
            // (sparse: a bit of a vector counts as the vector, `trig_source`)
            let src = if sparse_on {
                trig_source(cur)
            } else if is_plain(cur) {
                cur.strip_prefix("s.v")
                    .and_then(|n| n.parse::<usize>().ok())
            } else {
                None
            };
            if let Some(v) = src
                && nat_array(d, top_def, carc_ir::VarId::new(v)).is_none()
                && (trig_top.contains(&v) || (top_written.contains(&v) && !dyn_writes.contains(&v)))
            {
                let n = tg_bit.len();
                tg_bit.entry(v).or_insert(n);
            }
        }
    }
    if sparse_on && std::env::var_os("CARC_NATIVE_LOG").is_some() {
        // why a trigger has no mark: census for the log
        let mut cat: BTreeMap<&str, (usize, Vec<String>)> = BTreeMap::new();
        for cur in &trig_cur {
            let v = trig_source(cur);
            let why = match v {
                None => "not a function of one top variable",
                Some(v) if nat_array(d, top_def, carc_ir::VarId::new(v)).is_some() => "array",
                Some(v) if tg_bit.contains_key(&v) => "marked",
                Some(v) if dyn_writes.contains(&v) && !trig_top.contains(&v) => {
                    "written by dynamic code"
                }
                Some(v) if !top_written.contains(&v) && !trig_top.contains(&v) => "never written",
                Some(_) => "other",
            };
            let e = cat.entry(why).or_default();
            e.0 += 1;
            let skel: String = cur
                .chars()
                .map(|c| if c.is_ascii_digit() { '#' } else { c })
                .take(90)
                .collect();
            if e.1.len() < 6 && !e.1.contains(&skel) {
                e.1.push(skel);
            }
        }
        for (why, (n, ex)) in &cat {
            eprintln!("carc-native: trigger sources, {why}: {n} (e.g. {ex:?})");
        }
    }
    let tg_words = tg_bit.len().div_ceil(64);
    // Input-change detection. Every store the event-driven side makes to a variable the static
    // part reads calls `k.dirty_in` (the dirty list), a store of a model API (the `push_in` of
    // the port shadows) does not. With the dirty list the entry of `static_eval` and `static_comb`
    // visit only the variables stored to since the last visit (`dirty_scan`); the one mechanism
    // replaces the compare of every watched variable against its `ip` shadow on every
    // evaluation. A variable the static units write too is not compared (the compare would need
    // the `ip` shadow resynchronised after each commit): a store to it marks its readers
    // unconditionally. `CARC_OLD_STATEVAL=1` (generation time) keeps the compare of every
    // variable for an A/B run of one binary.
    let new_entry = dirty_ok && std::env::var_os("CARC_OLD_STATEVAL").is_none();
    // Variables compared against an `ip` shadow, and the ones compared at the entry of
    // `static_eval` even when the dirty list is used (ports: a model API store is no `dirty_in`).
    let ipvars: BTreeSet<usize> = watch
        .iter()
        .copied()
        .filter(|v| !new_entry || !top_written.contains(v))
        .collect();
    let port_in = |v: usize| {
        matches!(
            d.defs[top_def].vars[carc_ir::VarId::new(v)].kind,
            carc_ir::VarKind::Port { dir } if dir != carc_ir::PortDir::Output
        )
    };
    // Reads of a top variable through a child's port-connection unit use the child's path:
    // rather than track them, any unit outside the top instance reading outside its own state
    // is covered because connections are units of the parent (def of `u.inst`).

    // ---- split units: the triggers that arm them again --------------------------------------
    // (the leaders of the group's triggers, as the sampling below names them)
    let mut split_trigs: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    let use_disp_ok = dirty_ok
        && std::env::var_os("CARC_NO_SKIP").is_none()
        && std::env::var_os("CARC_OLD_RUN").is_none();
    if !split_units.is_empty() {
        let mut el: HashMap<(Edge, String), usize> = HashMap::new();
        for (ti, t) in sch.triggers.iter().enumerate() {
            el.entry((t.edge, trig_cur[ti].clone())).or_insert(ti);
        }
        let mut bad = false;
        for g in &sch.clocked {
            for u in &g.units {
                let key = (insts[&u.inst].def.index(), u.unit.index());
                if !split_units.contains_key(&key) {
                    continue;
                }
                let mut lead: Vec<usize> = g
                    .triggers
                    .iter()
                    .map(|t| el[&(sch.triggers[t.index()].edge, trig_cur[t.index()].clone())])
                    .collect();
                lead.sort_unstable();
                lead.dedup();
                // the re-arm records the value of each term when the continuation completes: a
                // plain variable of at most 128 bits, sampled as the trigger does
                let ok = lead.iter().all(|&ti| {
                    is_plain(&trig_cur[ti])
                        && trigger_width(d, &an, &insts, &kids, &sch.triggers[ti])
                            .is_ok_and(|w| w <= 128)
                });
                if !ok {
                    unit_failed(key, "split unit the static evaluation cannot re-arm");
                    bad = true;
                }
                split_trigs.insert(key, lead);
            }
        }
        if bad || !use_disp_ok {
            for key in split_units.keys() {
                unit_failed(*key, "split unit the static evaluation cannot re-arm");
            }
            return unsup("a split unit the static evaluation cannot re-arm (replanned)");
        }
    }

    // ---- static functions that keep locals ---------------------------------------------------
    // The kept locals live in the state of the static code: every call of the function must be
    // static, or the event-driven side would use a second copy. Else the static callers go to the
    // event kernel (replan).
    {
        let mut bad: Vec<(usize, usize)> = Vec::new();
        for ((fdi, fid), out) in fsink.borrow().done.iter() {
            if out.persist.is_empty() || *fdi >= crate::fast::PKG_KEY {
                continue;
            }
            bad.extend(persist_callers_not_static(d, &an, *fdi, *fid, &uniq));
        }
        if !bad.is_empty() {
            for k in bad {
                unit_failed(k, "caller of a static function with kept locals");
            }
            return unsup(
                "a static function with kept locals is also called by event-driven code (replanned)",
            );
        }
    }

    // ---- state structs ------------------------------------------------------------------------
    let mut defs_seen: BTreeSet<usize> = BTreeSet::new();
    for i in insts.values() {
        defs_seen.insert(i.def.index());
    }
    // lane v9-trig: `(trigger, source variable)` of the vectorisable leader triggers, in trigger order (filled with the
    // top struct's fields)
    let trigvec_on = dense_plain && trigsplit && trigvec_enabled();
    let mut trig_vec: Vec<(usize, usize)> = Vec::new();
    // Triggers: previous-value fields live in the top struct.
    let mut tfields = String::new();
    for (ti, t) in sch.triggers.iter().enumerate() {
        let tw = trigger_width(d, &an, &insts, &kids, t)?;
        let tt = if t.edge == Edge::Change {
            ttyd(tw)
        } else {
            "u8".to_string()
        };
        let _ = writeln!(tfields, "    pub tp{ti}: {tt},");
    }
    // Static outputs event-driven code watches: the combinational settle notifies a change only.
    let mut np_vars: BTreeSet<usize> = BTreeSet::new();
    for u in &statics {
        if u.inst != top {
            continue;
        }
        if let Some((_, wr)) = fn_io.get(&(top_def.index(), u.unit.index())) {
            for (pre, v, o, _, _) in wr {
                if pre == "s" && *o == top_def && dyn_refs.contains(v) {
                    np_vars.insert(*v);
                }
            }
        }
    }
    crate::fast::set_np_sync(np_vars.iter().map(|v| (top_def.index(), *v)).collect());
    let mut nat_top: HashMap<usize, u32> = HashMap::new();
    let mut nat_arr: HashMap<usize, u32> = HashMap::new();
    crate::fast::qsplit_reset();
    for &di in &defs_seen {
        let def = carc_ir::DefId::new(di);
        let mut fields = String::new();
        let mut inits = String::new();
        let mut qx_fields = String::new();
        let mut qx_inits = String::new();
        for (vid, var) in d.defs[def].vars.iter_enumerated() {
            if let Some(a) = nat_array(d, def, vid) {
                let i = vid.index();
                if var.init.is_some() {
                    return unsup("initialised unpacked array in the static path");
                }
                // a two-plane array starts as X (unknown plane all ones) or 0, as a `BitVec` would
                let einit = match a.qw {
                    // an element of more than 64 bits is `[u64; 2K]`
                    Some(qw) if qw > crate::fast::MAX_QUAD => crate::fast::qf_init(
                        qw,
                        matches!(var.kind, carc_ir::VarKind::Net { .. }),
                        crate::ty::x_init(),
                    ),
                    Some(qw) if crate::ty::x_init() => {
                        // an array of nets starts as Z (both planes), a variable as X
                        let ones = (1u128 << qw) - 1;
                        let z = if matches!(var.kind, carc_ir::VarKind::Net { .. }) {
                            ones
                        } else {
                            0
                        };
                        format!("0x{:x}{}", (ones << qw) | z, ty(a.ew))
                    }
                    _ => zero(a.ew),
                };
                if inline_array(&a) {
                    let _ = writeln!(fields, "    pub v{i}: [{}; {}],", tyd(a.ew), a.len);
                    let _ = writeln!(inits, "            v{i}: [{einit}; {}],", a.len);
                } else {
                    let _ = writeln!(fields, "    pub v{i}: Vec<{}>,", tyd(a.ew));
                    // a non-zero integer fill (a four-state array starts as X): zeroed allocation and a vectorised fill
                    // (`carcilator_rt::native::filled_vec`), not `Vec::extend_with` element by element
                    let int_fill = einit.starts_with("0x")
                        && !einit.starts_with("0x0u")
                        && ["u8", "u16", "u32", "u64", "u128"]
                            .iter()
                            .any(|t| einit.ends_with(t));
                    if int_fill && std::env::var_os("CARC_NO_FILLED_VEC").is_none() {
                        // reducer instrument (`tests/xspec.rs`): the fill is dropped, the elements start as zero
                        let fill = if std::env::var_os("CARC_FILLED_VEC_UNSAFE").is_some() {
                            "Default::default()".to_string()
                        } else {
                            einit.clone()
                        };
                        let _ = writeln!(
                            inits,
                            "            v{i}: carcilator_rt::native::filled_vec({fill}, {}),",
                            a.len
                        );
                    } else {
                        let _ = writeln!(inits, "            v{i}: vec![{einit}; {}],", a.len);
                    }
                }
                if nba_vars.get(&di).is_some_and(|s| s.contains(&i))
                    || (def == top_def && crate::fast::qloc_has(i))
                {
                    // wide elements queue (position, value, mask) as limb arrays
                    let t = tyd(a.ew);
                    let _ = writeln!(fields, "    pub q{i}: Vec<(usize, {t}, {t})>,");
                    let _ = writeln!(inits, "            q{i}: Vec::new(),");
                }
                if def == top_def {
                    nat_arr.insert(i, a.ew);
                    if let Some(qw) = a.qw
                        && crate::fast::xbit(i).is_some()
                        && crate::fast::xarr_on()
                    {
                        // the array has a bit of the X-present bitmap (lane v8-xarr)
                        crate::fast::qarr_note(i, qw, a.len);
                    }
                    // Flattened designs mark the readers of an array that event-driven code
                    // stored to through the dirty list (`k.dirty_in`, no value to compare).
                    if watch.contains(&i) && !dirty_ok {
                        return unsup("unpacked array moved by dynamic code and read by comb");
                    }
                }
                continue;
            }
            if let Some(w) = nat_width(d, def, vid) {
                let i = vid.index();
                // A two-plane variable is two fields: the value plane `qv<i>` (where `v<i>` was, typed
                // like the two-state variable) and the unknown plane `qx<i>`, last in the struct.
                let qwi = quad_w(d, def, vid);
                if let Some(qw) = qwi {
                    let _ = writeln!(fields, "    pub qv{i}: {},", crate::fast::qplane_ty(qw));
                    let _ = writeln!(qx_fields, "    pub qx{i}: {},", crate::fast::qplane_ty(qw));
                    if def == top_def {
                        crate::fast::qsplit_note(i, qw);
                    }
                } else {
                    let _ = writeln!(fields, "    pub v{i}: {},", tyd(w));
                }
                // A two-plane variable starts as X (`--x-initial` default of a four-state variable,
                // LRM 6.8) or 0, as the `BitVec` cell would (`ty::storage`): the unknown plane
                // sits above the value plane.
                // A `trireg` net starts as X, not Z (LRM 6.6.4).
                let is_trireg = matches!(
                    var.kind,
                    carc_ir::VarKind::Net {
                        resolution: carc_ir::Resolution::Trireg,
                        ..
                    }
                );
                let qinit = qwi.map(|qw| {
                    crate::fast::qf_init(
                        qw,
                        matches!(var.kind, carc_ir::VarKind::Net { .. })
                            && !crate::fast::is_proc_net(def.index(), i)
                            && !is_trireg,
                        crate::ty::x_init() || is_trireg,
                    )
                });
                // An undriven `tri1`/`supply1` net reads all ones (a `tri0` zero, the default).
                let init = match &var.kind {
                    _ if qinit.is_some() => qinit.unwrap_or_default(),
                    carc_ir::VarKind::Net {
                        resolution: carc_ir::Resolution::Tri1,
                        ..
                    } if w < 128 => format!("0x{:x}{}", (1u128 << w) - 1, ty(w)),
                    carc_ir::VarKind::Net {
                        resolution: carc_ir::Resolution::Tri1,
                        ..
                    } => format!("{}::MAX", ty(w)),
                    _ => zero(w),
                };
                if let Some(qw) = qwi {
                    let z = matches!(var.kind, carc_ir::VarKind::Net { .. })
                        && !crate::fast::is_proc_net(def.index(), i)
                        && !is_trireg;
                    let _ = writeln!(
                        inits,
                        "            qv{i}: {},",
                        crate::fast::qv_init(qw, z, crate::ty::x_init() || is_trireg)
                    );
                    let _ = writeln!(
                        qx_inits,
                        "            qx{i}: {},",
                        crate::fast::qx_init(qw, crate::ty::x_init() || is_trireg)
                    );
                } else {
                    let _ = writeln!(inits, "            v{i}: {init},");
                }
                if nba_vars.get(&di).is_some_and(|s| s.contains(&i))
                    || (def == top_def && crate::fast::qloc_has(i))
                {
                    match qwi.filter(|qw| crate::fast::nshadow_split(*qw)) {
                        // the shadow of a narrow two-plane variable is two fields like the variable: the value
                        // plane `nv<i>` and the unknown plane `nx<i>` (last in the struct)
                        Some(qw) => {
                            if def == top_def {
                                crate::fast::nshadow_note(i);
                            }
                            let _ =
                                writeln!(fields, "    pub nv{i}: {},", crate::fast::qplane_ty(qw));
                            let _ = writeln!(
                                qx_fields,
                                "    pub nx{i}: {},",
                                crate::fast::qplane_ty(qw)
                            );
                            let _ = writeln!(inits, "            nv{i}: 0,");
                            let _ = writeln!(qx_inits, "            nx{i}: 0,");
                        }
                        None => {
                            let _ = writeln!(fields, "    pub n{i}: {},", tyd(w));
                            let _ = writeln!(inits, "            n{i}: {},", zero(w));
                        }
                    }
                }
                if def == top_def {
                    nat_top.insert(i, w);
                }
            }
        }
        // locals of static functions that keep their value between calls
        for ((fdi, _), out) in &fsink.borrow().done {
            if *fdi != di {
                continue;
            }
            for (name, w) in &out.persist {
                let _ = writeln!(fields, "    pub {name}: {},", tyd(*w));
                let _ = writeln!(inits, "            {name}: {},", zero(*w));
            }
        }
        for (vid, _) in d.defs[def].vars.iter_enumerated() {
            if crate::fast::nat_assoc(d, def, vid).is_some() {
                let i = vid.index();
                let _ = writeln!(fields, "    pub am{i}: *mut Value,");
                let _ = writeln!(inits, "            am{i}: std::ptr::null_mut(),");
            }
        }
        if let Some((fl, il)) = level_fields.get(&di) {
            fields.push_str(fl);
            inits.push_str(il);
        }
        for (k, cd) in kids.get(&def).into_iter().flatten().enumerate() {
            let _ = writeln!(fields, "    pub c{k}: D{},", cd.index());
            let _ = writeln!(inits, "            c{k}: D{}::new(),", cd.index());
        }
        if def == top_def {
            // lane v9-trig: the leader triggers whose source is a one-bit-wide two-plane variable (`trigvec`): the
            // previous samples `tp<ti>` of those come first, in trigger order, one contiguous run (the sources' value
            // and unknown planes get the same order in `fieldorder`)
            if trigvec_on {
                let mut seen: HashSet<(Edge, String)> = HashSet::new();
                let mut seen_var: HashSet<usize> = HashSet::new();
                for (ti, t) in sch.triggers.iter().enumerate() {
                    if !seen.insert((t.edge, trig_cur[ti].clone())) {
                        continue;
                    }
                    // (a source two leaders share, a posedge and a negedge of one variable, is the run's once)
                    if let Some(n) = trigvec_source(t, &trig_cur[ti], trig_q4[ti])
                        && seen_var.insert(n)
                    {
                        trig_vec.push((ti, n));
                    }
                }
                if trig_vec.len() >= trigvec_min() {
                    let mut head = String::new();
                    for (ti, _) in &trig_vec {
                        let _ = writeln!(head, "    pub tp{ti}: u8,");
                    }
                    let rest: String = tfields
                        .lines()
                        .filter(|l| {
                            !trig_vec
                                .iter()
                                .any(|(ti, _)| *l == format!("    pub tp{ti}: u8,"))
                        })
                        .map(|l| format!("{l}\n"))
                        .collect();
                    tfields = head + &rest;
                } else {
                    trig_vec.clear();
                }
            }
            fields.push_str(&tfields);
            for (key, su) in &split_units {
                let n = su.n;
                let _ = writeln!(
                    fields,
                    "    pub busy{n}: bool,\n    pub sp{n}: u32,\n    pub spt{n}: u64,\n    pub sptid{n}: u32,\n    pub rf{n}: bool,\n    pub rv{n}: bool,"
                );
                let _ = writeln!(
                    inits,
                    "            busy{n}: false,\n            sp{n}: 0,\n            spt{n}: 0,\n            sptid{n}: 0,\n            rf{n}: false,\n            rv{n}: false,"
                );
                for (k, &ti) in split_trigs[key].iter().enumerate() {
                    let t = &sch.triggers[ti];
                    if t.edge == Edge::Change {
                        let tw = trigger_width(d, &an, &insts, &kids, t)?;
                        let _ = writeln!(fields, "    pub rb{n}_{k}: {},", ttyd(tw));
                        let _ = writeln!(inits, "            rb{n}_{k}: {},", tzero(tw));
                    } else {
                        let _ = writeln!(fields, "    pub rb{n}_{k}: u8,");
                        let _ = writeln!(inits, "            rb{n}_{k}: 0,");
                    }
                }
            }
            fields.push_str("    pub dq: Vec<(u32, u64, u128, u128)>,\n");
            inits.push_str("            dq: Vec::new(),\n");
            fields.push_str(
                "    pub init_done: bool,\n    pub rp0: bool,\n    pub tp_pre: bool,\n    pub again: bool,\n    pub ph1: bool,\n    pub pm: bool,\n    pub cfire: bool,\n",
            );
            for v in &ipvars {
                if let Some(w) = nat_top.get(v) {
                    let _ = writeln!(fields, "    pub ip{v}: {},", tyd(*w));
                    let _ = writeln!(inits, "            ip{v}: {},", zero(*w));
                }
            }
            for v in &np_vars {
                if let Some(w) = nat_top.get(v) {
                    let _ = writeln!(fields, "    pub np{v}: {},", tyd(*w));
                    let _ = writeln!(inits, "            np{v}: {},", zero(*w));
                }
            }
            // the force mask of a forced native variable (`fast::force_fix`)
            let mut forced_nat: Vec<(&usize, &u32)> = nat_top
                .iter()
                .filter(|(v, _)| crate::fast::is_forced_native(top_def.index(), **v))
                .collect();
            forced_nat.sort();
            for (v, w) in forced_nat {
                // a two-plane field: the mask has the logical width (it applies to both planes), the forced
                // value the layout of the field
                let ew = quad_w(d, top_def, carc_ir::VarId::new(*v)).unwrap_or(*w);
                let _ = writeln!(
                    fields,
                    "    pub fa{v}: bool,\n    pub rl{v}: bool,\n    pub fe{v}: {},\n    pub fv{v}: {},",
                    tyd(ew),
                    tyd(*w)
                );
                let _ = writeln!(
                    inits,
                    "            fa{v}: false,\n            rl{v}: false,\n            fe{v}: {},\n            fv{v}: {},",
                    zero(ew),
                    zero(*w)
                );
            }
            for (v, a) in &sync_arrs {
                let _ = writeln!(fields, "    pub np{v}: Vec<{}>,", tyd(a.ew));
                let _ = writeln!(inits, "            np{v}: vec![{}; {}],", zero(a.ew), a.len);
            }
            for v in np_vars
                .iter()
                .filter(|v| dyn_evt.contains(v) && readers.get(v).copied().unwrap_or(0) >= 2)
            {
                if let Some(w) = nat_top.get(v) {
                    let _ = writeln!(fields, "    pub ps{v}: {},", tyd(*w));
                    let _ = writeln!(inits, "            ps{v}: {},", zero(*w));
                }
            }
            for (ti, t) in sch.triggers.iter().enumerate() {
                let z = if t.edge == Edge::Change {
                    tzero(trigger_width(d, &an, &insts, &kids, t)?)
                } else {
                    "0".to_string()
                };
                let _ = writeln!(inits, "            tp{ti}: {z},");
            }
            inits.push_str(
                "            init_done: false,\n            rp0: false,\n            tp_pre: false,\n            again: false,\n            ph1: false,\n            pm: false,\n            cfire: false,\n",
            );
        }
        fields.push_str(&qx_fields);
        inits.push_str(&qx_inits);
        if def == top_def {
            // the X-present bitmap and its count, first in the struct (the entry tests and the change tests read
            // them, the unknown planes only when a bit is set); every plane starts unknown under `--x-initial x`
            let qs = crate::fast::qsplit_vars();
            if crate::fast::xb_present() {
                let nw = crate::fast::xb_words();
                let mut words = vec![0u8; nw];
                let mut cnt = 0u64;
                if crate::ty::x_init() {
                    // (an array of four-state elements starts unknown too: LRM 6.8, 7.4.6)
                    for v in qs
                        .iter()
                        .map(|(v, _)| *v)
                        .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
                    {
                        if let Some(b) = crate::fast::xbit(v) {
                            words[b >> 3] |= 1u8 << (b & 7);
                            cnt += 1;
                        }
                    }
                }
                let ws: Vec<String> = words.iter().map(|w| format!("{w:#x}")).collect();
                // (the counters of set bits per tested set: `XCX_F`/`XCX_I` are replaced when the sets are known)
                let cx = if crate::fast::xcount_on() {
                    "    pub cx: [/*XCX_T*/; /*XCX_N*/],\n"
                } else {
                    ""
                };
                let cxi = if crate::fast::xcount_on() {
                    "            cx: /*XCX_I*/,\n"
                } else {
                    ""
                };
                // the rescan counters of the two-plane arrays (`fast::xarr_helpers`)
                let na = crate::fast::xarr_count();
                let (xa, xai) = if na > 0 {
                    (
                        format!("    pub xa: [u32; {na}],\n"),
                        format!("            xa: [0u32; {na}],\n"),
                    )
                } else {
                    (String::new(), String::new())
                };
                // the run-time decision of the guards of the fast bodies' own tests (`fast::xd_helpers`; the opt-in rules only)
                let (xa, xai) = if crate::fast::xd_state_on() {
                    (
                        format!(
                            "{xa}    pub xm: [u8; {nw}],\n    pub xd: [[u32; 2]; {}],\n",
                            nw * 8
                        ),
                        format!(
                            "{xai}            xm: [0u8; {nw}],\n            xd: [[0u32; 2]; {}],\n",
                            nw * 8
                        ),
                    )
                } else {
                    (xa, xai)
                };
                let (tf, ti) = crate::tiers::state_fields();
                fields = format!(
                    "    pub xn: u64,\n    pub xb: [u8; {nw}],\n    pub nb: [u8; {nw}],\n{cx}{xa}{tf}{fields}"
                );
                inits = format!(
                    "            xn: {cnt},\n            xb: [{}],\n            nb: [0u8; {nw}],\n{cxi}{xai}{ti}{inits}",
                    ws.join(", ")
                );
            }
        }
        let _ = write!(
            def_code.entry(di).or_default(),
            "#[derive(Clone)]\npub struct D{di} {{\n{fields}}}\n\nimpl D{di} {{\n    pub fn new() -> Self {{\n        D{di} {{\n{inits}        }}\n    }}\n}}\n\n"
        );
    }

    // Variable initialisers of child instances (the top's are run by the dynamic initialisers).
    let mut init_calls = String::new();
    for (iid, inst) in &insts {
        if *iid == top {
            continue;
        }
        let def = inst.def;
        for (vid, var) in d.defs[def].vars.iter_enumerated() {
            let Some(b) = var.init else { continue };
            if matches!(var.kind, carc_ir::VarKind::Param { .. }) {
                continue;
            }
            let Some(w) = nat_width(d, def, vid) else {
                return unsup("initialised non-native variable in a child instance");
            };
            let name = format!("vi{}_{}", def.index(), vid.index());
            if !def_code
                .get(&def.index())
                .is_some_and(|c| c.contains(&format!("fn {name}(")))
            {
                let body = &d.defs[def].bodies[b];
                let f = Fast::new(d, def, &kids, body, "s");
                let (t, n) = f.function(&name, FMode::Value, Some(w))?;
                ops_total += n;
                def_code.entry(def.index()).or_default().push_str(&t);
                functions += 1;
            }
            let _ = writeln!(
                init_calls,
                "    {{ let v = {name}(&mut {}); {}.v{} = v; }}",
                inst.path.replace('s', "w.sd"),
                inst.path.replace('s', "w.sd"),
                vid.index()
            );
        }
    }
    let _ = writeln!(
        code,
        "pub fn static_init(w: &mut World) {{\n{init_calls}}}\n"
    );

    // ---- the eval function ------------------------------------------------------------------------
    let call = |u: &UnitRef| -> String {
        let i = &insts[&u.inst];
        let arg = if i.path == "s" {
            "s".to_string()
        } else {
            format!("&mut {}", i.path)
        };
        if sys_units.contains(&(i.def.index(), u.unit.index())) {
            format!("u{}_{}({arg}, c);", i.def.index(), u.unit.index())
        } else {
            format!("u{}_{}({arg});", i.def.index(), u.unit.index())
        }
    };
    let tdi = top_def.index();
    // The start-up passes (`eval_ico` runs on the first evaluation only, `static_settle` once) call the four-state body
    // of a dual unit directly: it is right for any input, and the wrapper would inline the fast body once more into
    // every chunk (EL2 four-state: the chunks were 43 % of the hot crate's 3.5 M IR lines, in code that runs once).
    // `CARC_XCOLD_WRAP=1` keeps the wrapper.
    let cold_s = |u: &UnitRef| -> String {
        let key = (insts[&u.inst].def.index(), u.unit.index());
        let c = call(u);
        // a level-sensitive unit (`always @(s)`) is called through its guard: the first call only records the
        // previous values of the event terms (no change at initialisation, LRM 9.4.2); the four-state body
        // is behind the guard, so calling it directly would count the initial value as a change
        if dual_info.contains_key(&key)
            && !level_info.contains_key(&key)
            && std::env::var_os("CARC_XCOLD_WRAP").is_none()
        {
            c.replacen('(', "_s(", 1)
        } else {
            c
        }
    };
    // A Level unit that Verilator makes combinational (`carc_ir::runs_at_time0`: not in `level_guard`) is inlined into the guarded
    // fast branch of its cluster as the unguarded `_f` body, while its four-state path calls the wrapper that compares the event
    // terms with the memo of the last run (`lvi`/`lp`). The fast branch does not refresh the memo, so the first four-state pass
    // after fast passes could find the terms equal to the last four-state pass's and skip a body whose output the fast passes
    // had overwritten (XuanTie-C910 `ct_idu_id_split_short`, docs/spikes/v9-c910.md). The fast branch drops the memo instead:
    // the next wrapper call runs the body (`first`). `CARC_NO_LEVEL_MEMO_INVAL=1` (generation time) keeps the old branch.
    let level_memo_inval = |n: usize| -> String {
        if level_info.contains_key(&(top_def.index(), n))
            && std::env::var_os("CARC_NO_LEVEL_MEMO_INVAL").is_none()
        {
            format!("s.lvi{n} = false; ")
        } else {
            String::new()
        }
    };
    let steps = |list: &[&CombStep], tag: &str, code: &mut String, fns: &mut usize| -> String {
        let startup = matches!(tag, "ico" | "set" | "setc");
        let call = |u: &UnitRef| if startup { cold_s(u) } else { call(u) };
        let mut stmts: Vec<String> = Vec::new();
        for (si, st) in list.iter().enumerate() {
            match st {
                CombStep::Unit(u) => stmts.push(call(u)),
                CombStep::Loop { units: us, .. } => {
                    // Settle loop: iterate until the variables the members write stop changing.
                    let mut snap = Vec::new();
                    for u in us {
                        let i = &insts[&u.inst];
                        if let Some((_, wr)) = fn_io.get(&(i.def.index(), u.unit.index())) {
                            for (pre, v, _, _, _) in wr {
                                let full = format!("{}{}", i.path, &pre[1..]);
                                let e = format!("{full}.v{v}.clone()");
                                if !snap.contains(&e) {
                                    snap.push(e);
                                }
                            }
                        }
                    }
                    // tuples compare only up to 12 elements: nest them
                    let snap_len = snap.len();
                    let mut level = snap;
                    while level.len() > 12 {
                        level = level
                            .chunks(12)
                            .map(|c| format!("({},)", c.join(", ")))
                            .collect();
                    }
                    let tuple = format!("({},)", level.join(", "));
                    // A loop of thousands of members (OpenTitan: 14 000 units) is a function of its
                    // own size when every unit is inlined into it: LLVM took 20 s on it. The body is
                    // cut into chunks of at most 400 calls like the rest of the schedule, and a long
                    // snapshot is built by one function (it was written twice). `CARC_NO_LOOP_CHUNKS=1`
                    // keeps the single function.
                    let split_loop = std::env::var_os("CARC_NO_LOOP_CHUNKS").is_none();
                    let calls: Vec<String> = us.iter().map(&call).collect();
                    let body = if split_loop {
                        chunked_c(
                            &format!("{tag}lb{si}"),
                            tdi,
                            &calls,
                            code,
                            fns,
                            ChunkArgs::Kernel,
                            max_ops,
                        )
                    } else {
                        calls.join("\n")
                    };
                    let (snap_fn, take) = if split_loop && snap_len > 64 {
                        *fns += 1;
                        (
                            format!(
                                "#[inline(never)]\nfn {tag}snap{si}(s: &D{tdi}) -> impl PartialEq + use<> {{ {tuple} }}\n\n"
                            ),
                            format!("{tag}snap{si}(s)"),
                        )
                    } else {
                        (String::new(), tuple.clone())
                    };
                    let lim = sch.options.converge_limit;
                    let cold = if cold_names() { "#[cold]\n" } else { "" };
                    let f = format!(
                        "{snap_fn}{cold}#[inline(never)]\nfn {tag}loop{si}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    let mut r = 0u32;\n    loop {{\n        let before = {take};\n        {body}\n        if before == {take} {{ break; }}\n        r += 1;\n        if r >= {lim} {{ k.fail(\"DIDNOTCONVERGE: combinational logic did not converge after '--converge-limit' of {lim} tries\".to_string()); break; }}\n    }}\n}}\n"
                    );
                    code.push_str(&f);
                    *fns += 1;
                    stmts.push(format!("{tag}loop{si}(s, k);"));
                }
            }
        }
        chunked_c(
            &format!("{tag}chunk"),
            tdi,
            &stmts,
            code,
            fns,
            ChunkArgs::Kernel,
            max_ops,
        )
    };
    // Incremental comb evaluation: only the steps downstream of what changed need to run.
    let step_io = |st: &CombStep| -> (BTreeSet<String>, BTreeSet<String>) {
        let us: Vec<&UnitRef> = match st {
            CombStep::Unit(u) => vec![u],
            CombStep::Loop { units: us, .. } => us.iter().collect(),
        };
        let (mut r, mut w) = (BTreeSet::new(), BTreeSet::new());
        for u in us {
            let i = &insts[&u.inst];
            if let Some((rd, wr)) = fn_io.get(&(i.def.index(), u.unit.index())) {
                for (pre, v, _) in rd {
                    r.insert(format!("{}{}.v{v}", i.path, &pre[1..]));
                }
                for (pre, v, _, _, _) in wr {
                    w.insert(format!("{}{}.v{v}", i.path, &pre[1..]));
                }
            }
        }
        (r, w)
    };
    let closure = |list: &[&CombStep], seed: &BTreeSet<String>| -> Vec<CombStep> {
        let mut seen = seed.clone();
        let mut out = Vec::new();
        for st in list {
            let (r, w) = step_io(st);
            if r.intersection(&seen).next().is_some() {
                seen.extend(w);
                out.push((*st).clone());
            }
        }
        out
    };
    let mut clocked_w: BTreeSet<String> = BTreeSet::new();
    for g in &sch.clocked {
        for u in &g.units {
            let i = &insts[&u.inst];
            if let Some((_, wr)) = fn_io.get(&(i.def.index(), u.unit.index())) {
                for (pre, v, _, _, _) in wr {
                    clocked_w.insert(format!("{}{}.v{v}", i.path, &pre[1..]));
                }
            }
        }
    }
    // `ico` and `comb` are two subsequences of one topological order, but a step that reads an input
    // and a comb output is `ico` although it must run after that output: merge them again by
    // write-to-read dependencies (stable, `ico` first) so one list is valid everywhere.
    let both_owned: Vec<CombStep> = {
        let all: Vec<&CombStep> = ico_steps.iter().chain(comb_steps.iter()).copied().collect();
        let io: Vec<_> = all.iter().map(|st| step_io(st)).collect();
        let n = all.len();
        let mut indeg = vec![0usize; n];
        let mut succ: Vec<Vec<usize>> = vec![vec![]; n];
        // An edge a -> b for every pair whose writes meet the other's reads: found through an
        // index of the writers of each variable (the all-pairs set intersection it replaces took
        // 16 minutes on the 71k-unit VeeR-EH2 hiperf, 60% of the whole generation).
        let mut writers: HashMap<&str, Vec<usize>> = HashMap::new();
        for (a, (_, w)) in io.iter().enumerate() {
            for k in w {
                writers.entry(k.as_str()).or_default().push(a);
            }
        }
        for (b, (r, _)) in io.iter().enumerate() {
            let mut from: Vec<usize> = r
                .iter()
                .filter_map(|k| writers.get(k.as_str()))
                .flatten()
                .copied()
                .filter(|a| *a != b)
                .collect();
            from.sort_unstable();
            from.dedup();
            for a in from {
                succ[a].push(b);
                indeg[b] += 1;
            }
        }
        // the order of the successors of a step is the one the all-pairs loop made
        for s in &mut succ {
            s.sort_unstable();
        }
        let mut ready: std::collections::BTreeSet<usize> =
            (0..n).filter(|i| indeg[*i] == 0).collect();
        let mut order = Vec::with_capacity(n);
        while let Some(i) = ready.pop_first() {
            order.push(i);
            for &b in &succ[i] {
                indeg[b] -= 1;
                if indeg[b] == 0 {
                    ready.insert(b);
                }
            }
        }
        if order.len() != n {
            order = (0..n).collect(); // a cycle through two steps: keep the scheduler's order
        }
        order.into_iter().map(|i| all[i].clone()).collect()
    };
    let both: Vec<&CombStep> = both_owned.iter().collect();
    // The activity-driven evaluation runs the members of a *proven* settle loop (stateless, one
    // fixed point for every input: `CombStep::Loop::proven`) as ordinary steps in the loop's
    // order. A member runs only when something it reads changed, the passes of `run_dirty` repeat
    // until no mark is left, and a proven loop cannot oscillate, so neither the iteration limit
    // nor the snapshot comparison of the settle loop is needed. An unproved loop stays one step.
    // `CARC_NO_PROVEN_LOOPS=1` (generation time) keeps every loop as a settle loop for an A/B run.
    // A proven loop through a native unpacked array is expanded too (`array_loops`): the arrays
    // its members both read and write are compared per element when a cluster that writes them
    // ends, and a changed element marks the readers that can read it, before or after the writer
    // (see the marks of `dc<N>`). `CARC_ARRAY_LOOP_SETTLE=1` (generation time) keeps such a loop
    // one settle step, as does `CARC_OLD_MARKS=1` (the branchy marks have no element compare).
    let array_loop_settle = std::env::var_os("CARC_ARRAY_LOOP_SETTLE").is_some()
        || std::env::var_os("CARC_OLD_MARKS").is_some();
    let loop_arrays_of = |units: &[UnitRef]| -> BTreeSet<usize> {
        let (mut rd, mut wr): (BTreeSet<usize>, BTreeSet<usize>) = Default::default();
        for u in units {
            let (r, w) = step_io(&CombStep::Unit(*u));
            let var = |x: &String| x.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok());
            rd.extend(r.iter().filter_map(var));
            wr.extend(w.iter().filter_map(var));
        }
        rd.intersection(&wr)
            .copied()
            .filter(|v| nat_array(d, top_def, carc_ir::VarId::new(*v)).is_some())
            .collect()
    };
    let through_array = |units: &[UnitRef]| -> bool { !loop_arrays_of(units).is_empty() };
    let dbg_min: usize = std::env::var("CARC_PROVEN_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let dbg_max: usize = std::env::var("CARC_PROVEN_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(usize::MAX);
    if std::env::var_os("CARC_LOOP_LOG").is_some() {
        for st in &both {
            if let CombStep::Loop { units, proven, .. } = st
                && units.len() >= 2
            {
                eprintln!(
                    "LOOP size {} proven {proven} through_array {}",
                    units.len(),
                    through_array(units)
                );
            }
        }
    }
    // the arrays the expanded loops iterate through, and a name for each expanded array loop
    // (its first member's first written variable) with its members
    // `CARC_EXPAND_LOOPS=1` (generation time, test knob): unproven loops through arrays are
    // expanded as well (iterated to quiescence under the converge limit).
    let expand_unproven = std::env::var_os("CARC_EXPAND_LOOPS").is_some();
    let mut loop_arrays: BTreeSet<usize> = BTreeSet::new();
    let mut array_loop_names: Vec<(String, BTreeSet<(usize, usize)>)> = Vec::new();
    // Time-0 settle: pure continuous assignments and port connections evaluate before any
    // `initial` block runs (V3Sched `createSettle`; the interpreter's first spawn passes), so an
    // initial block reads settled nets. Everything else waits for the first `static_eval`.
    let pure_step = |st: &&CombStep| -> bool {
        st.units().iter().all(|u| {
            let def = insts[&u.inst].def;
            let unit = &an.defs[def].units[u.unit];
            let bid = match unit.origin {
                UnitOrigin::Proc(p) if unit.kind == Some(carc_ir::ProcKind::ContAssign) => {
                    d.defs[def].procs[p].body
                }
                UnitOrigin::Conn { body, .. } => body,
                UnitOrigin::Proc(_) => return false,
            };
            d.defs[def].bodies[bid].values.iter().all(|vd| {
                !matches!(
                    vd.op,
                    Op::Triggered(_) | Op::Call { .. } | Op::SysCall(..) | Op::DpiCall { .. }
                )
            })
        })
    };
    // Constant steps leave the steady-state clusters (v8-bpperf2). A pure continuous assignment that reads nothing
    // (`assign mask = {1'b1, 4096'b0};`, HardFloat's `lowMask`) runs in the time-0 settle and again in the first
    // evaluation (`eval_ico` runs every step); when every writer of every variable it writes is such a step (no
    // clocked, dynamic, forced or public writer), the variable holds that value for the whole run, and re-running
    // the step with its before/after snapshot and compare on every run of its cluster (BlackParrot 1x1: two 4097-bit
    // constants in the clusters of HardFloat's `lowMask_roundMask`, 513-byte snapshot and compare each) is waste.
    // Only huge constants (`HOIST_MIN_BITS`): a constant written in its readers' cluster is a local there and LLVM
    // folds it into them, while a field read back from memory is not folded (VeeR-EL2 dhry: hoisting every constant
    // was +6.2 % instructions, the 32 constants of 256 bits and more +0.8 %).
    // `CARC_NO_HOIST_CONST=1` (generation time) keeps them.
    let hoisted: std::collections::HashSet<(usize, usize)> =
        if dirty_ok && std::env::var_os("CARC_NO_HOIST_CONST").is_none() {
            let ios: Vec<(BTreeSet<String>, BTreeSet<String>)> =
                both.iter().map(|st| step_io(st)).collect();
            let is_const = |k: usize| -> bool {
                matches!(both[k], CombStep::Unit(_))
                    && ios[k].0.is_empty()
                    && !ios[k].1.is_empty()
                    && pure_step(&&*both[k])
            };
            // writers of each variable that are not constant steps
            let mut other_writers: BTreeSet<&str> = BTreeSet::new();
            for (k, (_, w)) in ios.iter().enumerate() {
                if !is_const(k) {
                    other_writers.extend(w.iter().map(String::as_str));
                }
            }
            let steady = |x: &String| -> bool {
                let Some(n) = x.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok()) else {
                    return false;
                };
                let var = &d.defs[top_def].vars[carc_ir::VarId::new(n)];
                !other_writers.contains(x.as_str())
                    && !clocked_w.contains(x)
                    && !dyn_writes.contains(&n)
                    && !dyn_writes_late.contains(&n)
                    && !dyn_writes_excl.contains(&n)
                    && !init_refs.contains(&n)
                    && nat_array(d, top_def, carc_ir::VarId::new(n)).is_none()
                    && nat_top.get(&n).is_some_and(|w| *w >= HOIST_MIN_BITS)
                    && !var.attrs.public
                    && !var.attrs.public_rd
                    && !var.attrs.forceable
                    && matches!(
                        var.kind,
                        carc_ir::VarKind::Variable { .. }
                            | carc_ir::VarKind::Net {
                                resolution: carc_ir::Resolution::Wire,
                                ..
                            }
                    )
            };
            let mut out = std::collections::HashSet::new();
            for (k, st) in both.iter().enumerate() {
                if let CombStep::Unit(u) = st
                    && is_const(k)
                    && ios[k].1.iter().all(steady)
                {
                    out.insert((u.inst.index(), u.unit.index()));
                }
            }
            if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                eprintln!("carc-native: hoisted constant steps: {}", out.len());
            }
            out
        } else {
            Default::default()
        };
    let mut dsteps_owned: Vec<CombStep> = Vec::new();
    for st in both.iter().filter(|st| match st {
        CombStep::Unit(u) => !hoisted.contains(&(u.inst.index(), u.unit.index())),
        CombStep::Loop { .. } => true,
    }) {
        match st {
            CombStep::Loop {
                units,
                proven,
                settled,
            } if (*proven || *settled || expand_unproven)
                && dirty_ok
                && units.len() >= dbg_min
                && units.len() <= dbg_max =>
            {
                let la = loop_arrays_of(units);
                if !*proven && !*settled && la.is_empty() {
                    dsteps_owned.push((*st).clone());
                    continue;
                }
                if !la.is_empty() || *settled {
                    if array_loop_settle && !la.is_empty() {
                        dsteps_owned.push((*st).clone());
                        continue;
                    }
                    let name = units
                        .iter()
                        .find_map(|u| {
                            let i = &insts[&u.inst];
                            fn_io
                                .get(&(i.def.index(), u.unit.index()))
                                .and_then(|(_, wr)| wr.first())
                                .map(|(_, v, o, _, _)| {
                                    d.defs[*o].vars[carc_ir::VarId::new(*v)]
                                        .name
                                        .as_str()
                                        .to_string()
                                })
                        })
                        .unwrap_or_default();
                    array_loop_names.push((
                        format!(
                            "{} units {} {name}",
                            units.len(),
                            if la.is_empty() {
                                "settled at"
                            } else {
                                "through"
                            }
                        ),
                        units
                            .iter()
                            .map(|u| (u.inst.index(), u.unit.index()))
                            .collect(),
                    ));
                    loop_arrays.extend(la);
                }
                dsteps_owned.extend(units.iter().map(|u| CombStep::Unit(*u)));
            }
            st => dsteps_owned.push((*st).clone()),
        }
    }
    // Cluster fusion keeps a wire a local only when its readers sit in its writer's cluster:
    // the steps are put in another topological order, one that keeps every pair that shares a
    // variable in the order it had (so the evaluation is the same) and places the cone of
    // producers of a step right before it (`fuse::cone_order`).
    let prof = if dirty_ok {
        crate::fuse::pgo_profile()
    } else {
        None
    };
    // the old whole-order replacement (`CARC_PGO_REPLACE=1`, and the cone oracle): the profile's classes order every
    // step with fixed clusters; by default the profile only gives the class of each step inside the default pipeline
    let pgo = prof
        .as_ref()
        .filter(|_| crate::fuse::cone_enabled() || std::env::var_os("CARC_PGO_REPLACE").is_some());
    // `CARC_DOMAIN`: clusters by wake domain (no profile) with variable size, see `fuse::domain_order`.
    let domain_on = dirty_ok && pgo.is_none() && crate::fuse::domain_clusters();
    // `CARC_CONE=1`: groups of consecutive busy clusters become one straight-line cluster (`fuse::cone_groups`).
    let cone_on = dirty_ok && pgo.is_none() && !domain_on && crate::fuse::cone_enabled();
    // Default on (`CARC_NO_CLKSEP=1` off): steps that read a clock (a trigger source no comb step writes) get clusters of their own.
    let clksep_on =
        dirty_ok && pgo.is_none() && !domain_on && !cone_on && crate::fuse::clksep_enabled();
    let wakes_eval = crate::fuse::pgo_profile_env("CARC_WAKES").is_some();
    let mut domain_starts: Option<Vec<usize>> = None;
    let dsteps_owned = if dirty_ok
        && (prof.is_some()
            || domain_on
            || cone_on
            || clksep_on
            || std::env::var_os("CARC_DOMAIN_DUMP").is_some()
            || wakes_eval
            || (!crate::fuse::disabled() && crate::fuse::order_mode() != 0))
    {
        let profile_wakes = |p: &HashMap<(usize, usize), u64>, i: usize| -> u64 {
            dsteps_owned[i].units().first().map_or(0, |u| {
                p.get(&(insts[&u.inst].def.index(), u.unit.index()))
                    .copied()
                    .unwrap_or(0)
            })
        };
        let ios: Vec<(BTreeSet<String>, BTreeSet<String>)> =
            dsteps_owned.iter().map(&step_io).collect();
        let mut ids: HashMap<String, usize> = HashMap::new();
        let mut rw: Vec<(Vec<usize>, Vec<usize>)> = Vec::with_capacity(ios.len());
        for (r, w) in &ios {
            let mut id = |k: &String| {
                let n = ids.len();
                *ids.entry(k.clone()).or_insert(n)
            };
            let rr: Vec<usize> = r.iter().map(&mut id).collect();
            let ww: Vec<usize> = w.iter().map(&mut id).collect();
            rw.push((rr, ww));
        }
        // the first variable a step writes (else reads), by name: the instance it belongs to
        let step_name = |i: usize| -> String {
            let (r, w) = &ios[i];
            w.iter()
                .chain(r.iter())
                .find_map(|x| x.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok()))
                .map(|v| {
                    d.defs[top_def].vars[carc_ir::VarId::new(v)]
                        .name
                        .as_str()
                        .to_string()
                })
                .unwrap_or_default()
        };
        let step_key = |i: usize| -> String {
            dsteps_owned[i].units().first().map_or(String::new(), |u| {
                format!("u{}_{}", insts[&u.inst].def.index(), u.unit.index())
            })
        };
        // kind and width of every variable id for the cluster cost model (`mincut.rs`)
        let mc_vars = |rw: &[(Vec<usize>, Vec<usize>)]| -> (Vec<u8>, Vec<u32>) {
            let mut var_of_id: Vec<Option<usize>> = vec![None; ids.len()];
            let mut name_of_id: Vec<&str> = vec![""; ids.len()];
            for (k, id) in &ids {
                var_of_id[*id] = k.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok());
                name_of_id[*id] = k.as_str();
            }
            let kind = crate::mincut::var_kinds(
                rw,
                ids.len(),
                &|id| clocked_w.contains(name_of_id[id]),
                &|id| var_of_id[id].is_some_and(|v| trig_top.contains(&v)),
            );
            let bits = (0..ids.len())
                .map(|id| {
                    var_of_id[id]
                        .and_then(|v| nat_top.get(&v).copied())
                        .unwrap_or(0)
                })
                .collect();
            (kind, bits)
        };
        let dmode = std::env::var("CARC_DOMAIN").unwrap_or_default();
        let dom: Vec<crate::fuse::Domain> = match dmode.as_str() {
            "3" => {
                let depth: usize = std::env::var("CARC_DOM_DEPTH")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(4);
                (0..rw.len())
                    .map(|i| crate::fuse::path_domain(&step_name(i), depth))
                    .collect()
            }
            _ => crate::fuse::wake_domains(&rw, ids.len()),
        };
        if let Some(path) = std::env::var_os("CARC_DOMAIN_DUMP") {
            // per step (original order): unit key, estimated roots, class, written variable
            let mut text = String::new();
            for (i, d) in dom.iter().enumerate() {
                let _ = writeln!(
                    text,
                    "{} {:.1} {} {}",
                    step_key(i),
                    crate::fuse::domain_weight(d),
                    crate::fuse::domain_class(d),
                    step_name(i)
                );
            }
            let _ = std::fs::write(path, text);
        }
        let (order, starts): (Vec<usize>, Option<Vec<usize>>) = if cone_on {
            // the schedule's own order; the fixed clusters of `CARC_CLUSTER` steps merged where busy
            let cs: usize = cluster_steps();
            (
                (0..rw.len()).collect(),
                Some(crate::fuse::cone_groups(&dom, cs)),
            )
        } else if domain_on && dmode == "4" {
            // the schedule's own order, cut where the wake domains say it pays
            let g = |k: &str, d: f64| {
                std::env::var(k)
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(d)
            };
            let starts = crate::fuse::segment_by_domain(
                &dom,
                g("CARC_DOM_FIXED", 8.0),
                g("CARC_DOM_LAMBDA", 0.05),
                crate::fuse::domain_bounds().1,
            );
            ((0..rw.len()).collect(), Some(starts))
        } else if domain_on {
            let (min, max) = crate::fuse::domain_bounds();
            let (o, starts) =
                crate::fuse::domain_order(&rw, ids.len(), &dom, min, max, dmode == "2");
            (o, Some(starts))
        } else if let Some(pgo) = pgo {
            // activity classes from the profile (`CARC_PGO`), cluster size as below
            let cs: usize = cluster_steps();
            let class: Vec<u32> = (0..rw.len())
                .map(|i| crate::fuse::activity_class(profile_wakes(pgo, i)))
                .collect();
            let order = crate::fuse::activity_order(&rw, ids.len(), &class, cs);
            // `CARC_CONE=1` with a profile: the busy clusters of the activity order merge
            // (oracle for the cone mode: perfect knowledge of which steps run on most evaluations)
            let starts = crate::fuse::cone_enabled().then(|| {
                let cyc: f64 = std::env::var("CARC_CONE_CYC")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1.0);
                let rmin: f64 = std::env::var("CARC_CONE_R")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.9);
                let n = order.len();
                let sizes: Vec<usize> = (0..n.div_ceil(cs)).map(|c| cs.min(n - c * cs)).collect();
                let hot: Vec<bool> = sizes
                    .iter()
                    .enumerate()
                    .map(|(c, sz)| {
                        order[c * cs..c * cs + sz]
                            .iter()
                            .all(|&i| profile_wakes(pgo, i) as f64 >= rmin * cyc)
                    })
                    .collect();
                if std::env::var_os("CARC_CONE_LOG").is_some() {
                    let line: String = hot.iter().map(|h| if *h { '#' } else { '.' }).collect();
                    eprintln!("CONE hot {line}");
                }
                let max = std::env::var("CARC_CONE_MAX")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(256);
                crate::fuse::cone_merge(&hot, &sizes, max)
            });
            (order, starts)
        } else if clksep_on && crate::fuse::order_mode() == 0 {
            let cs: usize = cluster_steps();
            let class: Vec<u32> = if let Some(p) = &prof {
                // measured activity classes (`CARC_PGO`)
                (0..rw.len())
                    .map(|i| crate::fuse::activity_class(profile_wakes(p, i)))
                    .collect()
            } else if crate::fuse::rdsep_mode() != 0 {
                // `CARC_RDSEP`: a class per dominant read (`fuse::read_classes`)
                let mut clock = vec![false; ids.len()];
                for (k, id) in &ids {
                    if let Some(v) = k.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok()) {
                        clock[*id] = trig_top.contains(&v);
                    }
                }
                let min_fan: usize = std::env::var("CARC_RDSEP_MIN")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(4);
                crate::fuse::read_classes(
                    &rw,
                    ids.len(),
                    &clock,
                    min_fan,
                    crate::fuse::rdsep_mode(),
                )
            } else {
                ios.iter()
                    .map(|(r, _)| {
                        u32::from(
                            r.iter()
                                .filter_map(|x| {
                                    x.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok())
                                })
                                .any(|v| trig_top.contains(&v)),
                        )
                    })
                    .collect()
            };
            if std::env::var_os("CARC_CLKSEP_LOG").is_some() {
                // measurement: which trigger sources the class-1 steps read, and how many steps
                let mut by_src: BTreeMap<String, usize> = BTreeMap::new();
                for (i, (r, _)) in ios.iter().enumerate() {
                    if class[i] != 1 {
                        continue;
                    }
                    for v in r
                        .iter()
                        .filter_map(|x| x.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok()))
                        .filter(|v| trig_top.contains(v))
                    {
                        let nm = d.defs[top_def].vars[carc_ir::VarId::new(v)]
                            .name
                            .to_string();
                        *by_src.entry(nm).or_default() += 1;
                    }
                }
                eprintln!(
                    "CLKSEP {} of {} steps read a trigger source: {:?}",
                    class.iter().filter(|c| **c == 1).count(),
                    class.len(),
                    by_src
                );
            }
            // `CARC_CLKSEP_MIN=<n>` (default 0, off): keep the schedule's own order when fewer than `n`
            // steps read a clock. With a handful of readers (E902 5, EL2 7 of 11-14 k steps) the
            // reorder only moves every later cluster boundary; the effect is +0.4 % instructions on
            // E902 and -0.4 % on EL2 (v8-wake2.md section 4), so no default.
            let min_clk: usize = std::env::var("CARC_CLKSEP_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            if let Some(xl) = crate::fuse::xlive_profile() {
                // `CARC_XLIVE=<file>` (lane v8-xbody): the steps that take their four-state body often fill small clusters
                // (`CARC_XLIVE_STEPS`, default 4) and the others larger ones (`CARC_XLIVE_DEAD`, default 16)
                let live: Vec<bool> = (0..rw.len())
                    .map(|i| {
                        dsteps_owned[i].units().first().is_some_and(|u| {
                            xl.contains(&(insts[&u.inst].def.index(), u.unit.index()))
                        })
                    })
                    .collect();
                let cap = |k: &str, d: usize| -> usize {
                    std::env::var(k)
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .filter(|v: &usize| *v >= 1)
                        .unwrap_or(d)
                };
                // (EL2 at the LRM default, cycles: live 1/dead 12 2.50 G, 4/12 1.99 G, 4/16 1.89 G, 4/24 1.89 G, 4/32 1.95 G,
                // the design's 12 everywhere 2.00 G)
                let (cap_live, cap_dead) = (
                    cap("CARC_XLIVE_STEPS", XLIVE_STEPS),
                    cap("CARC_XLIVE_DEAD", XLIVE_DEAD),
                );
                let class2: Vec<u32> = (0..rw.len())
                    .map(|i| class[i] + if live[i] { 2 } else { 0 })
                    .collect();
                let order = crate::fuse::activity_order(&rw, ids.len(), &class2, cap_dead);
                let starts = crate::fuse::xlive_starts(&order, &live, cap_live, cap_dead);
                if std::env::var_os("CARC_XLIVE_LOG").is_some() {
                    eprintln!(
                        "XLIVE steps {} live {} clusters {}",
                        live.len(),
                        live.iter().filter(|l| **l).count(),
                        starts.len() - 1
                    );
                }
                (order, Some(starts))
            } else if crate::fuse::rdsep_mode() == 0
                && class.iter().filter(|c| **c != 0).count() < min_clk
            {
                ((0..rw.len()).collect(), None)
            } else {
                // lane v10-foot (`CARC_TIERS` with an X region): the steps that read or write a variable of the region are the hot
                // ones; the activity order keeps them apart from the cold ones and the cluster cut never mixes them (`tier_clus`)
                // `CARC_TIER_CLUS=units` (lane v11, docs/design/x-cost.md A): a step is hot when one of its units took its four-state body
                // in at least `CARC_TIER_CLUS_UNIT_PCT` % (default 50) of its recorded runs (the training run's `U` records), so the cut
                // keeps the units that do the X work of a slow run apart from the ones that only ride along (no cap on the hot share)
                // unset: on when the training run's cluster runs were mostly slow (`CARC_TIER_CLUS_AUTO_PCT`, default 50: Servant's 56 %
                // gains 11 %, Vortex's 33 % and BlackParrot's 23 % lose 3-11 %, docs/spikes/v11-analysis.md); `units` forces it, any other
                // value keeps the region cut
                let unit_cut = crate::tiers::active()
                    && match std::env::var("CARC_TIER_CLUS").ok().as_deref() {
                        Some("units") => true,
                        Some(_) => false,
                        None => {
                            let pct: u64 = std::env::var("CARC_TIER_CLUS_AUTO_PCT")
                                .ok()
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(50);
                            let (f, s) = crate::xres::cluster_counts()
                                .values()
                                .fold((0u64, 0u64), |a, x| (a.0 + x.0, a.1 + x.1));
                            s > 0 && s * 100 >= pct * (f + s)
                        }
                    };
                let unit_hot: Option<Vec<bool>> = unit_cut.then(|| {
                    let pct: u64 = std::env::var("CARC_TIER_CLUS_UNIT_PCT")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(50);
                    (0..ios.len())
                        .map(|i| {
                            dsteps_owned[i].units().iter().any(|u| {
                                let nm =
                                    format!("u{}_{}", insts[&u.inst].def.index(), u.unit.index());
                                crate::xres::unit_counts(&nm)
                                    .is_some_and(|(f, s)| s > 0 && s * 100 >= pct * (f + s))
                            })
                        })
                        .collect()
                });
                if let (Some(h), true) = (&unit_hot, std::env::var_os("CARC_NATIVE_LOG").is_some())
                {
                    eprintln!(
                        "carc-native: CARC_TIER_CLUS=units: {} of {} steps hot",
                        h.iter().filter(|x| **x).count(),
                        h.len()
                    );
                }
                let hot_step: Option<Vec<bool>> = if unit_hot.is_some() {
                    unit_hot
                } else {
                    crate::tiers::clus_hot(
                        ios.len(),
                        &|i| {
                            ios[i]
                                .0
                                .iter()
                                .chain(ios[i].1.iter())
                                .filter_map(|x| {
                                    x.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok())
                                })
                                .collect()
                        },
                        &|v| {
                            d.defs[top_def].vars[carc_ir::VarId::new(v)]
                                .name
                                .to_string()
                        },
                    )
                };
                let class: Vec<u32> = match &hot_step {
                    Some(h) => class
                        .iter()
                        .zip(h)
                        .map(|(c, h)| c + if *h { 8 } else { 0 })
                        .collect(),
                    None => class,
                };
                // `CARC_MC_ORDER=orig`: cut the schedule's own order instead of the activity order
                let order = if crate::mincut::enabled() && crate::mincut::order_orig() {
                    (0..rw.len()).collect()
                } else if crate::mincut::enabled() && crate::mincut::block_size() > 0 {
                    // (lane v9-bp16: the cut points of identical instances must be the same steps, so the key is the written
                    // variable's hierarchical name without the instance indices, not the unit number of the flattened design)
                    let canon = crate::mincut::canonical_blocks(rw.len());
                    let keys: Vec<u64> = (0..rw.len())
                        .map(|i| {
                            let name = if canon { step_name(i) } else { String::new() };
                            if name.is_empty() {
                                crate::mincut::key_hash(&step_key(i))
                            } else {
                                crate::mincut::key_hash(&crate::mincut::strip_indices(&name))
                            }
                        })
                        .collect();
                    let bs = crate::mincut::block_starts(&keys, crate::mincut::block_size());
                    crate::fuse::blocked_activity_order(&rw, ids.len(), &class, cs, &bs)
                } else {
                    crate::fuse::activity_order(&rw, ids.len(), &class, cs)
                };
                // lane v9-mincut: the sequence is cut by the cost model (`mincut.rs`), not every `cs` steps
                let starts = (crate::mincut::enabled() && !order.is_empty()).then(|| {
                    let mp = crate::mincut::Params::from_env(cs);
                    let (kind, bits) = mc_vars(&rw);
                    let orw: Vec<(Vec<usize>, Vec<usize>)> =
                        order.iter().map(|&i| rw[i].clone()).collect();
                    let dv = crate::mincut::activity(&orw, &kind, &bits, &mp);
                    let xv = crate::mincut::crossing_costs(&kind, &bits, &mp);
                    let g = crate::mincut::Graph {
                        rw: &orw,
                        d: &dv,
                        x: &xv,
                    };
                    let hot_pos: Option<Vec<bool>> = hot_step
                        .as_ref()
                        .map(|h| order.iter().map(|&i| h[i]).collect());
                    let ty = hot_pos.as_ref().map(|h| crate::mincut::Typed {
                        hot: h,
                        min: mp.cold_min,
                        max: mp.cold_max,
                    });
                    let starts = crate::mincut::segment_typed(&g, &mp, ty.as_ref());
                    if let Some(h) = &hot_pos
                        && std::env::var_os("CARC_NATIVE_LOG").is_some()
                    {
                        eprintln!(
                            "carc-native: tier clusters: {} of {} steps hot, {} clusters ({} hot-step clusters)",
                            h.iter().filter(|x| **x).count(),
                            h.len(),
                            starts.len() - 1,
                            starts.windows(2).filter(|w| h[w[0]]).count()
                        );
                        let mut hist: std::collections::BTreeMap<(bool, usize), usize> = Default::default();
                        for w in starts.windows(2) {
                            *hist.entry((h[w[0]], (w[1] - w[0]).next_power_of_two())).or_default() += 1;
                        }
                        eprintln!("carc-native: tier cluster sizes (hot, <=n steps): {hist:?}");
                    }
                    if std::env::var_os("CARC_MINCUT_LOG").is_some() {
                        let fixed: Vec<usize> = (0..order.len())
                            .step_by(cs.max(1))
                            .chain(std::iter::once(order.len()))
                            .collect();
                        eprintln!(
                            "MINCUT steps {} clusters {} (fixed {}) model cost {:.0} (fixed {:.0})",
                            order.len(),
                            starts.len() - 1,
                            fixed.len() - 1,
                            crate::mincut::partition_cost(&g, &starts, &mp),
                            crate::mincut::partition_cost(&g, &fixed, &mp)
                        );
                    }
                    starts
                });
                (order, starts)
            }
        } else if crate::fuse::order_mode() == 0 {
            // only the measurement dump asked for the block: the schedule's own order
            ((0..rw.len()).collect(), None)
        } else {
            (crate::fuse::cone_order(&rw, ids.len()), None)
        };
        // lane v10-eh2t (`CARC_TIERS=1 CARC_TIER_CLUSTER=<cap>`): neighbouring clusters with no step in the X region merge up to `cap` steps
        let starts = match starts {
            Some(st)
                if crate::tiers::cold_cluster_cap() > 0
                    && crate::tiers::region_hot_name("").is_some() =>
            {
                let mut var_of_id: Vec<Option<usize>> = vec![None; ids.len()];
                for (k, id) in &ids {
                    var_of_id[*id] = k.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok());
                }
                let hot_var: Vec<bool> = var_of_id
                    .iter()
                    .map(|v| match v {
                        None => true,
                        Some(v) => {
                            let name = d.defs[top_def].vars[carc_ir::VarId::new(*v)]
                                .name
                                .to_string();
                            crate::tiers::region_hot_name(&name).unwrap_or(true)
                                || crate::tiers::is_birth(*v)
                        }
                    })
                    .collect();
                let live = |i: usize| rw[i].0.iter().chain(rw[i].1.iter()).any(|&id| hot_var[id]);
                let merged = crate::tiers::merge_cold_clusters(
                    &st,
                    &order,
                    &live,
                    crate::tiers::cold_cluster_cap(),
                );
                if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                    eprintln!(
                        "carc-native: CARC_TIER_CLUSTER: {} clusters -> {} (cap {})",
                        st.len() - 1,
                        merged.len() - 1,
                        crate::tiers::cold_cluster_cap()
                    );
                }
                Some(merged)
            }
            other => other,
        };
        if let Some(wk) = crate::fuse::pgo_profile_env("CARC_WAKES") {
            // measurement: cost proxy of the clustering = sum over clusters of size x the most
            // wakes of a member (a cluster runs at least as often as its busiest step)
            let bounds: Vec<usize> = starts.clone().unwrap_or_else(|| {
                let mut v: Vec<usize> = (0..order.len()).step_by(32).collect();
                v.push(order.len());
                v
            });
            let (mut cost, mut ideal) = (0u128, 0u128);
            for w in bounds.windows(2) {
                let mx = order[w[0]..w[1]]
                    .iter()
                    .map(|&i| profile_wakes(&wk, i))
                    .max()
                    .unwrap_or(0);
                cost += (w[1] - w[0]) as u128 * u128::from(mx);
            }
            for i in 0..order.len() {
                ideal += u128::from(profile_wakes(&wk, i));
            }
            eprintln!(
                "DOMAIN-COST clusters {} cost {cost} ideal {ideal} ratio {:.3}",
                bounds.len() - 1,
                cost as f64 / ideal.max(1) as f64
            );
        }
        if std::env::var_os("CARC_DOMAIN_LOG").is_some() {
            let mut hist: std::collections::BTreeMap<usize, usize> = Default::default();
            if let Some(starts) = &starts {
                for w in starts.windows(2) {
                    *hist.entry((w[1] - w[0]).next_power_of_two()).or_default() += 1;
                }
            }
            let nd: std::collections::HashSet<_> = dom.iter().collect();
            eprintln!(
                "DOMAIN steps {} domains {} clusters {} size hist {:?}",
                dom.len(),
                nd.len(),
                starts.as_ref().map_or(0, |s| s.len() - 1),
                hist
            );
        }
        if let Some(path) = std::env::var_os("CARC_MINCUT_GRAPH") {
            // measurement (lane v9-mincut): the graph the cluster model sees, in the final step order:
            // `V <id> <kind> <bits> <var>` (kind 0 comb-written, 1 clocked-written, 2 trigger source, 3 other
            // root), `S <position> <unit key> <reads> | <writes>`, `C <cluster start>`
            let mut written = vec![false; ids.len()];
            for (_, w) in &rw {
                for &v in w {
                    written[v] = true;
                }
            }
            let mut text = String::new();
            let mut names: Vec<(usize, &String)> = ids.iter().map(|(k, v)| (*v, k)).collect();
            names.sort();
            for (id, k) in names {
                let var = k.strip_prefix("s.v").and_then(|n| n.parse::<usize>().ok());
                let kind = if var.is_some_and(|v| trig_top.contains(&v)) {
                    2
                } else if clocked_w.contains(k) {
                    1
                } else if written[id] {
                    0
                } else {
                    3
                };
                let bits = var.and_then(|v| nat_top.get(&v).copied()).unwrap_or(0);
                let _ = writeln!(text, "V {id} {kind} {bits} {k}");
            }
            for (p, &i) in order.iter().enumerate() {
                let (r, w) = &rw[i];
                let j = |x: &Vec<usize>| {
                    x.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(",")
                };
                let _ = writeln!(text, "S {p} {} {} | {}", step_key(i), j(r), j(w));
            }
            let cs_dump = cluster_steps();
            match &starts {
                Some(s) => {
                    for x in s {
                        let _ = writeln!(text, "C {x}");
                    }
                }
                None => {
                    for x in (0..order.len()).step_by(cs_dump.max(1)) {
                        let _ = writeln!(text, "C {x}");
                    }
                    let _ = writeln!(text, "C {}", order.len());
                }
            }
            let _ = std::fs::write(path, text);
        }
        domain_starts = starts;
        order.into_iter().map(|i| dsteps_owned[i].clone()).collect()
    } else {
        dsteps_owned
    };
    let dsteps: Vec<&CombStep> = dsteps_owned.iter().collect();
    let ico_body = steps(&both, "ico", &mut code, &mut functions);
    let comb_body = String::new();
    // (`pure_step`, above)
    let settle_list: Vec<&CombStep> = both.iter().copied().filter(pure_step).collect();
    // The trigger terms' previous values are taken before the settle moves the nets they sample
    // (V3SenExprBuilder `m_inits`: the `__Vtrigprevexpr` temporaries are initialised in the
    // static initialisation, before `createSettle`'s region runs), so a net the settle computes
    // away from its initial value is seen as an edge at time 0. Steps that read nothing are
    // constants: Verilator folds them into the variable's initial value, so they run first and
    // give no edge.
    let (settle_const, settle_rest): (Vec<&CombStep>, Vec<&CombStep>) = settle_list
        .iter()
        .copied()
        .partition(|st| step_io(st).0.is_empty());
    // the copies the waiters of an array are told changes against start as the array stands
    let arr_np_init: String = sync_arrs
        .keys()
        .map(|v| format!("    s.np{v}.copy_from_slice(&s.v{v});\n"))
        .collect();
    let settle_const_body = steps(&settle_const, "setc", &mut code, &mut functions);
    let settle_body = steps(&settle_rest, "set", &mut code, &mut functions);
    let _ = write!(
        code,
        "#[inline(never)]\npub fn static_settle(w: &mut World, k: &mut Kernel<World>) {{\n{assoc_init}    let s = &mut w.sd;\n{settle_const_body}\n    trig_pre(s);\n{settle_body}\n{arr_np_init}}}\n\n"
    );
    functions += 1;
    let post_list = closure(&both, &clocked_w);
    // ---- activity-driven combinational evaluation (a flattened design) -------------------------
    // Every combinational step has a dirty bit (`s.dm`); a step runs only when one of the
    // variables it reads changed since it last ran: the writers compare their outputs with the
    // values before (comb steps), after (clocked units, the commit of non-blocking targets) or
    // when the event-driven code stored an input, and set the bits of the readers. The pass goes
    // through the bits in topological order, so one pass settles the logic unless a mark goes
    // backwards (then it repeats). Departure from Verilator, whose `_eval_nba` runs the whole
    // combinational region whenever a clocked trigger fired (V3Sched.cpp `createEval`): this is
    // the activity-based skipping of ESSENT (docs/design-v2.md section 3.6).
    let var_of = |k: &str| -> Option<usize> { k.strip_prefix("s.v").and_then(|n| n.parse().ok()) };
    // Static outputs that event-driven code watches: the writers set a bit (`s.om`) when they
    // change one, and the notification pass visits only those.
    let mut om_idx: BTreeMap<usize, usize> = BTreeMap::new();
    if dirty_ok {
        let mut wr_top: BTreeSet<usize> = BTreeSet::new();
        for u in &statics {
            if u.inst == top
                && let Some((_, wr)) = fn_io.get(&(top_def.index(), u.unit.index()))
            {
                for (pre, v, o, _, _) in wr {
                    if pre == "s" && *o == top_def {
                        wr_top.insert(*v);
                    }
                }
            }
        }
        if let Ok(l) = std::env::var("CARC_WAIT_LOG") {
            for v in l.split(',').filter_map(|x| x.parse::<usize>().ok()) {
                eprintln!(
                    "carc-native: var {v}: written by a static top unit {}, dyn_refs {}, nat_top {:?}, lazy {}",
                    wr_top.contains(&v),
                    dyn_refs.contains(&v),
                    nat_top.get(&v),
                    lazy.contains_key(&v)
                );
            }
        }
        for v in wr_top.intersection(&dyn_refs) {
            if nat_top.get(v).is_some_and(|w| *w <= 128 || wide_threads) && !lazy.contains_key(v) {
                let n = om_idx.len();
                om_idx.insert(*v, n);
            }
        }
        // a waited-on array a static unit writes: the writers mark it, the notification pass
        // compares it element by element (`arr_sync<v>`)
        for v in sync_arrs.keys() {
            if wr_top.contains(v) && !om_idx.contains_key(v) {
                let n = om_idx.len();
                om_idx.insert(*v, n);
            }
        }
    }
    let om_words = om_idx.len().div_ceil(64);
    // Clocked units that run only when dirty: a unit with side effects, or one that writes a
    // variable another unit or event-driven code also writes (a re-run would restore its value),
    // always runs.
    // Unit-driven clocked rounds (`use_disp`): every clocked unit of a flattened design has a bit of
    // `s.cm`; the units to run in a round are the set bits of `cm & fired-groups`, visited in bit
    // order (= the order of the groups and of the units in them) through a `match`, and the
    // non-blocking targets are committed for the units that ran (`s.rn`) only. The scan over all
    // groups of every round, which touched the whole 400 KB of code of a large design to find the
    // few units with work, is gone. `CARC_OLD_RUN=1` (generation time) keeps the scan for an A/B run.
    let use_disp = dirty_ok
        && std::env::var_os("CARC_NO_SKIP").is_none()
        && std::env::var_os("CARC_OLD_RUN").is_none();
    let mut clk_bit: HashMap<(usize, usize), usize> = HashMap::new();
    let mut clk_readers: HashMap<usize, Vec<usize>> = HashMap::new();
    // Guarded wake (`guard.rs`): variable -> the bits of `cm` whose members read it only under facts,
    // with the conjunctions (the bit is also in `clk_readers`: sites that do not test the facts wake it)
    let mut clk_gd: HashMap<usize, Vec<(usize, crate::guard::Conjs)>> = HashMap::new();
    // bits of the units that run whenever their group fires (side effects, several writers)
    let mut clk_always: Vec<usize> = Vec::new();
    // skippable clocked units that report on some path (`$error`...): they rerun after a run that printed
    let mut silent_units: BTreeSet<(usize, usize)> = BTreeSet::new();
    // the number of bits including the gaps that start segments on a fresh word
    let mut clk_bit_total = 0usize;
    // the bits handed out (units of a cluster share one)
    let mut clk_nbits = 0usize;
    let clcl: usize = std::env::var("CARC_CLCLK")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &usize| *v >= 1)
        .unwrap_or(4);
    // the cluster size of units with guarded reads (`CARC_GDCL`): a bit wakes for the facts of any
    // member, so a small cluster wakes less
    let svcl: usize = std::env::var("CARC_SVA_CL")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &usize| *v >= 1)
        .unwrap_or(64);
    let gdcl: usize = std::env::var("CARC_GDCL")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &usize| *v >= 1)
        .unwrap_or(1);
    if dirty_ok && std::env::var_os("CARC_NO_SKIP").is_none() {
        let mut writers: HashMap<usize, BTreeSet<(usize, usize)>> = HashMap::new();
        for u in &statics {
            let key = (insts[&u.inst].def.index(), u.unit.index());
            if let Some((_, wr)) = fn_io.get(&key) {
                for (_, v, _, _, _) in wr {
                    writers.entry(*v).or_default().insert(key);
                }
            }
        }
        let unit_body = |def: usize, unit: usize| -> &carc_ir::Body {
            let dfn = carc_ir::DefId::new(def);
            let u = &an.defs[dfn].units[carc_analyze::UnitId::new(unit)];
            let bid = match u.origin {
                UnitOrigin::Proc(p) => d.defs[dfn].procs[p].body,
                UnitOrigin::Conn { body, .. } => body,
            };
            &d.defs[dfn].bodies[bid]
        };
        let sva_unit = |def: usize, unit: usize| -> bool { is_sva_body(unit_body(def, unit)) };
        // On by default since v8-bp3 (`CARC_NO_SILENT_SKIP=1` refuses): -3.1 % instructions / -7.3 %
        // cycles on BlackParrot, -0.4 % on Vortex, exactly 0 on E902/EH1/EL2 with the counter rule
        // (docs/spikes/v8-compat.md), +0.17 % on OpenTitan.
        let silent_on = silent_skip_enabled();
        // the clocked units that may be skipped when nothing they read changed, with what they read
        // Several units write one variable, each its own slice (an unrolled pipeline: `q[i] <= q[i-1]`
        // per stage): a re-run of one restores only its own bits, so each may still be skipped when
        // the bit intervals of every pair of writers are disjoint. `CARC_NO_SLICE_WRITERS=1` refuses.
        let slice_writers_disjoint =
            |v: usize, me: (usize, usize), all: &BTreeSet<(usize, usize)>| -> bool {
                if std::env::var_os("CARC_NO_SLICE_WRITERS").is_some() {
                    return false;
                }
                let var = carc_ir::VarId::new(v);
                let ivs = |k: (usize, usize)| -> Option<Vec<(u64, u64)>> {
                    if k.0 != top_def.index() {
                        return None;
                    }
                    let da = &an.defs[top_def];
                    let mut out = Vec::new();
                    for a in da.units[carc_analyze::UnitId::new(k.1)].writes.iter() {
                        if da.slots.as_var(a.slot) == Some(var) {
                            out.push((a.lo, a.hi));
                        }
                    }
                    (!out.is_empty()).then_some(out)
                };
                let Some(mine) = ivs(me) else {
                    return false;
                };
                all.iter().filter(|k| **k != me).all(|k| {
                    ivs(*k).is_some_and(|o| {
                        o.iter()
                            .all(|(l2, h2)| mine.iter().all(|(l, h)| h <= l2 || h2 <= l))
                    })
                })
            };
        let mut skip_rd: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
        // `CARC_NATIVE_LOG`: why a clocked unit is not skippable (it runs at every edge of its group)
        let mut always_why: std::collections::BTreeMap<&'static str, usize> = Default::default();
        silent_units.clear();
        // variables some clocked unit of the top definition counts with (`CARC_NO_COUNTER_RULE=1`
        // refuses the rule: a reporting unit reading one is then skippable like any other)
        let mut counters: BTreeSet<usize> = BTreeSet::new();
        if silent_on && std::env::var_os("CARC_NO_COUNTER_RULE").is_none() {
            for g in &sch.clocked {
                for u in &g.units {
                    let key = (insts[&u.inst].def.index(), u.unit.index());
                    if key.0 == top_def.index() {
                        counted_vars(unit_body(key.0, key.1), &mut counters);
                    }
                }
            }
        }
        let mut skip_gd: HashMap<(usize, usize), HashMap<usize, crate::guard::Conjs>> =
            HashMap::new();
        let is_arr_var = |v: usize| nat_array(d, top_def, carc_ir::VarId::new(v)).is_some();
        // (heuristic only) a reset is almost never asserted: a test of it is wasted at the writer
        let g_name_skip = |v: usize| {
            let n = d.defs[top_def].vars[carc_ir::VarId::new(v)].name.as_str();
            n.contains("reset") || n.contains("rst")
        };
        let no_guard = !crate::guard::guard_wake();
        for g in &sch.clocked {
            for u in &g.units {
                let key = (insts[&u.inst].def.index(), u.unit.index());
                // (a split unit has state of its own: a run that starts a delay is not repeated by
                // skipping the next one)
                if skip_rd.contains_key(&key) {
                    continue;
                }
                let fx = unit_fx(unit_body(key.0, key.1));
                // without the switch every system function pins the unit, as before
                let fx = if !silent_on
                    && unit_body(key.0, key.1)
                        .values
                        .iter()
                        .any(|vd| matches!(vd.op, Op::SysCall(..)))
                {
                    UnitFx::Impure
                } else {
                    fx
                };
                // a reporting unit that reads a free-running counter is dirty at every edge: it stays
                // "always" and pays no skip bookkeeping
                let counting = fx == UnitFx::Reports
                    && silent_on
                    && fn_io.get(&key).is_some_and(|(rd, _)| {
                        rd.iter()
                            .any(|(pre, v, o)| pre == "s" && *o == top_def && counters.contains(v))
                    });
                let silent = fx == UnitFx::Reports
                    && silent_on
                    && !counting
                    && sys_units.contains(&key)
                    && silent_ok(unit_body(key.0, key.1));
                let why: Option<&'static str> = if fx == UnitFx::Reports && !silent {
                    Some(if counting {
                        "reports and reads a free-running counter"
                    } else {
                        "system task unit"
                    })
                } else if fx == UnitFx::Impure {
                    Some("impure op (call/trigger/syscall)")
                } else if split_units.contains_key(&key) {
                    Some("split (timing control)")
                } else if !fn_io.contains_key(&key) {
                    Some("no access sets")
                } else {
                    let (rd, wr) = &fn_io[&key];
                    if wr.iter().any(|(pre, _, _, _, _)| pre != "s") {
                        Some("writes outside s")
                    } else if wr.iter().any(|(_, v, _, _, _)| dyn_writes_late.contains(v)) {
                        Some("writes a dynamically written variable")
                    } else if wr.iter().any(|(_, v, _, _, _)| {
                        writers
                            .get(v)
                            .is_none_or(|w| w.len() > 1 && !slice_writers_disjoint(*v, key, w))
                    }) {
                        Some("writes a variable another unit writes")
                    } else if rd.iter().any(|(pre, _, o)| pre != "s" || *o != top_def) {
                        Some("reads outside the top state")
                    } else if rd.iter().any(|(_, v, _)| {
                        dyn_writes.contains(v)
                            && nat_array(d, top_def, carc_ir::VarId::new(*v)).is_some()
                    }) {
                        Some("reads a dynamically written array")
                    } else {
                        None
                    }
                };
                if let Some(w) = why {
                    *always_why.entry(w).or_default() += 1;
                    // `CARC_PROF_UNITS=1`: why the unit is not skippable (`UWHY u<def>_<unit> <reason>`)
                    if std::env::var_os("CARC_PROF_UNITS").is_some() {
                        eprintln!("UWHY u{}_{} {w}", key.0, key.1);
                    }
                    continue;
                }
                let (rd, wr) = &fn_io[&key];
                if silent {
                    silent_units.insert(key);
                    if std::env::var_os("CARC_SILENT_LOG").is_some() {
                        let names: Vec<String> = rd
                            .iter()
                            .filter(|(pre, _, o)| pre == "s" && *o == top_def)
                            .map(|(_, v, _)| {
                                d.defs[top_def].vars[carc_ir::VarId::new(*v)]
                                    .name
                                    .to_string()
                            })
                            .collect();
                        eprintln!("carc-native: silent unit {key:?} reads {names:?}");
                    }
                }
                skip_rd.insert(key, rd.iter().map(|(_, v, _)| *v).collect());
                // the guarded data reads of the unit whose facts are all about variables it reads
                // and does not write (a guard change wakes the unit; a read under a guard that
                // the unit itself moves is not tested)
                if let Some(gm) = fn_gd.get(&key) {
                    let rds: BTreeSet<usize> = rd.iter().map(|(_, v, _)| *v).collect();
                    let wrs: BTreeSet<usize> = wr.iter().map(|(_, v, _, _, _)| *v).collect();
                    let mut ok: HashMap<usize, Vec<Vec<crate::guard::Atom>>> = HashMap::new();
                    for (v, conjs) in gm {
                        // (dropping an atom of a conjunction only weakens the test)
                        let usable = |a: &crate::guard::Atom| {
                            rds.contains(&a.var)
                                && !wrs.contains(&a.var)
                                && !is_arr_var(a.var)
                                && !crate::fast::is_forced_native(top_def.index(), a.var)
                                && !g_name_skip(a.var)
                        };
                        let cs: Vec<Vec<crate::guard::Atom>> = conjs
                            .iter()
                            .map(|c| c.iter().copied().filter(|a| usable(a)).collect())
                            .collect();
                        if !wrs.contains(v) && !is_arr_var(*v) && cs.iter().all(|c| !c.is_empty()) {
                            ok.insert(*v, cs);
                        }
                    }
                    if std::env::var_os("CARC_PROF_GUARD").is_some() {
                        for (v, c) in gm {
                            eprintln!(
                                "UGRD u{}_{} v{v} {} {:?}",
                                key.0,
                                key.1,
                                if ok.contains_key(v) { "ok" } else { "refused" },
                                c
                            );
                        }
                    }
                    if !ok.is_empty() {
                        skip_gd.insert(key, ok);
                    }
                }
            }
        }
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: clocked units: {} skippable ({} of them report on some path and rerun after a report), not skippable by reason {:?}",
                skip_rd.len(),
                silent_units.len(),
                always_why
            );
        }
        // Only a variable with many guarded readers is tested at its writers (a table of entries
        // with one-hot enables: the test costs a few instructions per reader, a wake of a unit
        // that does nothing costs several times more; one or two readers do not pay for the code at
        // every writer). `CARC_GD_MIN` (default 16) is the number of units. A unit whose guarded
        // variables all fall below it is an ordinary unit (it shares its dispatch bit).
        let gd_min: usize = std::env::var("CARC_GD_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(16);
        {
            let mut cnt: HashMap<usize, usize> = HashMap::new();
            for m in skip_gd.values() {
                for v in m.keys() {
                    *cnt.entry(*v).or_default() += 1;
                }
            }
            for m in skip_gd.values_mut() {
                m.retain(|v, _| cnt[v] >= gd_min);
            }
            skip_gd.retain(|_, m| !m.is_empty());
        }
        let order: Vec<(usize, &UnitRef, bool)> = if use_disp {
            // A body with timing controls is a coroutine in Verilator's active region: it runs
            // before the clocked logic of the NBA region, and the coroutines of one trigger in
            // reverse process order (what the event kernel does for `static_always` threads).
            let is_split = |u: &UnitRef| {
                split_units.contains_key(&(insts[&u.inst].def.index(), u.unit.index()))
            };
            let mut sp: Vec<&UnitRef> = mgroups
                .iter()
                .flat_map(|(_, us)| us.iter())
                .filter(|u| is_split(u))
                .collect();
            sp.sort_by_key(|u| std::cmp::Reverse((u.inst.index(), u.unit.index())));
            let mut o: Vec<(usize, &UnitRef, bool)> =
                sp.into_iter().map(|u| (usize::MAX, u, true)).collect();
            for (gi, (_, us)) in mgroups.iter().enumerate() {
                // a split unit between two plain ones breaks a cluster: the bits of the group
                // are numbered in the order of its units
                let mut barrier = false;
                for u in us {
                    if is_split(u) {
                        barrier = true;
                    } else {
                        o.push((gi, u, barrier));
                        barrier = false;
                    }
                }
            }
            o
        } else {
            sch.clocked
                .iter()
                .flat_map(|g| g.units.iter())
                .map(|u| (usize::MAX, u, true))
                .collect()
        };
        // Consecutive units of one group that run on the same terms (skippable, or all always)
        // share a bit of `cm`: one dispatch for `CARC_CLCLK` units (default 4; 1 keeps one bit per
        // unit). Running a clean unit again is a no-op (it is skippable because nothing it reads
        // moved), so the cluster runs whenever any member is dirty. A split unit keeps its own bit.
        // Measured (docs/skipping.md 5b): C906 memcpy 10.2 -> 6.2 G cycles (the dispatch `match` is
        // the mispredicted indirect jump; one arm per cluster halves the branch misses), E906 -10%,
        // E902 -5%, EL2 -1%; 8 and 16 are within noise of 4 except on E906, where 16 loses.
        let mut open: Option<(usize, bool, usize, usize, bool, bool)> = None;
        // The variables the first member of the open cluster reads, and the least overlap (percent of
        // the union) another unit needs to join it (`CARC_CLJ`, default 0: any): members that wake
        // for different reasons make the cluster run all of them for each reason (mini-chisel6, 100
        // iterations, instructions: cluster of 4 any units 37.34 G, of 2 36.00 G, of 1 35.06 G, of 4
        // units with half their reads in common 34.92 G). Off by default: OpenTitan runs the same
        // instructions but about 7 % more cycles with the smaller clusters (docs/spikes/v8-guard.md).
        let mut open_rd: Vec<usize> = Vec::new();
        let clj: usize = std::env::var("CARC_CLJ")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(50);
        // overlap (percent of the union) of the reads of `b` with those of the sorted, deduplicated `a`
        let overlap = |a: &[usize], b: &[usize]| -> usize {
            let mut b: Vec<usize> = b.to_vec();
            b.sort_unstable();
            b.dedup();
            let inter = b.iter().filter(|x| a.binary_search(x).is_ok()).count();
            let union = a.len() + b.len() - inter;
            (inter * 100).checked_div(union).unwrap_or(100)
        };
        let mut open_sz = 0usize;
        let cls: usize = std::env::var("CARC_CLS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(32);
        let similar = |a: &[usize], b: &[usize]| -> bool { clj == 0 || overlap(a, b) >= clj };
        // `CARC_NATIVE_LOG`: overlap and size census of the units that could join an open cluster
        let census_on = std::env::var_os("CARC_NATIVE_LOG").is_some();
        let mut census_ov = [0usize; 11];
        let mut census_sz: Vec<usize> = Vec::new();
        let mut census_rd = 0usize;
        let mut gd_acc: BTreeMap<(usize, usize), Option<Vec<Vec<crate::guard::Atom>>>> =
            BTreeMap::new();
        let dbg_g: Option<usize> = std::env::var("CARC_CLCLK_G")
            .ok()
            .and_then(|v| v.parse().ok());
        let dbg_ok = |gi: usize, _n: usize| dbg_g.is_none_or(|g| g == gi);
        // (a unit in several groups would run with the others' fire flags: it keeps its own bit)
        let mut seen_in: HashMap<(usize, usize), usize> = HashMap::new();
        for (_, us) in &mgroups {
            for u in us {
                *seen_in
                    .entry((insts[&u.inst].def.index(), u.unit.index()))
                    .or_default() += 1;
            }
        }
        for (gi, u, barrier) in order {
            let key = (insts[&u.inst].def.index(), u.unit.index());
            if clk_bit.contains_key(&key) {
                continue;
            }
            let rd = skip_rd.get(&key);
            if rd.is_none() && !use_disp {
                continue;
            }
            let always = rd.is_none();
            let splitu =
                split_units.contains_key(&key) || seen_in.get(&key).is_some_and(|n| *n > 1);
            // (units with guarded reads share a bit only with each other: one unguarded member
            // would wake the whole bit for every change of the variable)
            let gfl = skip_gd.contains_key(&key) && !no_guard;
            let my_sz = unit_body(key.0, key.1).values.len();
            if census_on && let Some(r) = rd {
                census_sz.push(unit_body(key.0, key.1).values.len());
                census_rd += r.len();
                if let Some((g, a, _, n, gf, _)) = open
                    && !splitu
                    && !barrier
                    && g == gi
                    && gf == gfl
                    && a == always
                    && n < clcl
                {
                    census_ov[overlap(&open_rd, r) / 10] += 1;
                }
            }
            // a static assertion unit: it does nothing while its operands are known and no assertion control has run, so a
            // long cluster of them is one dispatch with one test (lane v9-sva2; `CARC_SVA_CL=<n>`, default 64, 1 = off)
            let sv = svcl > 1 && always && sva_unit(key.0, key.1);
            let idx = match open {
                Some((g, a, b, n, gf, osv))
                    if use_disp
                        && !splitu
                        && !barrier
                        && g == gi
                        && gf == gfl
                        && a == always
                        && osv == sv
                        && n < if sv {
                            svcl
                        } else if gfl {
                            gdcl
                        } else {
                            clcl
                        }
                        && clcl > 1
                        && rd.is_none_or(|r| {
                            similar(&open_rd, r) || (my_sz <= cls && open_sz <= cls)
                        })
                        && dbg_ok(gi, n) =>
                {
                    open = Some((g, a, b, n + 1, gf, osv));
                    b
                }
                _ => {
                    let b = clk_nbits;
                    clk_nbits += 1;
                    open = (!splitu && gi != usize::MAX).then_some((gi, always, b, 1, gfl, sv));
                    open_sz = my_sz;
                    open_rd = rd.map_or_else(Vec::new, |r| {
                        let mut r = r.clone();
                        r.sort_unstable();
                        r.dedup();
                        r
                    });
                    b
                }
            };
            clk_bit.insert(key, idx);
            match rd {
                Some(rd) => {
                    for v in rd {
                        let e = clk_readers.entry(*v).or_default();
                        if !e.contains(&idx) {
                            e.push(idx);
                        }
                        // the bit's guard for the variable: the conjunctions of its members, or
                        // none once a member reads it unguarded
                        let g = skip_gd.get(&key).and_then(|m| m.get(v));
                        let slot = gd_acc.entry((*v, idx)).or_insert_with(|| Some(Vec::new()));
                        match (g, slot.as_mut()) {
                            (Some(cs), Some(l)) if !no_guard => {
                                for c in cs {
                                    if !l.contains(c) {
                                        l.push(c.clone());
                                    }
                                }
                                if l.len() > 6 {
                                    *slot = None;
                                }
                            }
                            _ => *slot = None,
                        }
                    }
                }
                None => {
                    if !clk_always.contains(&idx) {
                        clk_always.push(idx);
                    }
                }
            }
        }
        if census_on && !census_sz.is_empty() {
            census_sz.sort_unstable();
            let n = census_sz.len();
            eprintln!(
                "carc-native: cluster census: {n} skippable units in {clk_nbits} dispatch bits, reads/unit {:.1}, body values p25/p50/p75/p90 {}/{}/{}/{}, overlap of a joiner with the first member by tens of percent {:?}",
                census_rd as f64 / n as f64,
                census_sz[n / 4],
                census_sz[n / 2],
                census_sz[n * 3 / 4],
                census_sz[n * 9 / 10],
                census_ov
            );
        }
        for ((v, b), cs) in gd_acc {
            if let Some(cs) = cs
                && !cs.is_empty()
            {
                clk_gd.entry(v).or_default().push((b, cs));
            }
        }
        clk_gd.retain(|_, l| l.len() >= gd_min);
        // `CARC_PROF_UNITS=1`: the guarded data reads (`UGUARD`)
        if std::env::var_os("CARC_PROF_UNITS").is_some() {
            let pairs: usize = skip_rd.values().map(|r| r.len()).sum();
            let gpairs: usize = skip_gd.values().map(|m| m.len()).sum();
            let gbits: usize = clk_gd.values().map(|l| l.len()).sum();
            let rbits: usize = clk_readers.values().map(|l| l.len()).sum();
            eprintln!(
                "UGUARD units {} skippable {} unit-var-reads {pairs} guarded {gpairs} bit-var-pairs {rbits} guarded {gbits} vars {}",
                fn_io.len(),
                skip_rd.len(),
                clk_gd.len()
            );
            let mut top: Vec<(usize, usize)> = clk_gd.iter().map(|(v, l)| (l.len(), *v)).collect();
            top.sort_by_key(|x| std::cmp::Reverse(*x));
            for (n, v) in top.into_iter().take(40) {
                eprintln!(
                    "UGVAR {n} of {} v{v} {}",
                    clk_readers.get(&v).map_or(0, |l| l.len()),
                    d.defs[top_def].vars[carc_ir::VarId::new(v)].name
                );
            }
        }
    }
    // Every clocked unit runs whenever its group fires (nothing is skippable: the units write
    // variables event-driven code also writes, or have side effects): the dirty bits, the
    // dispatch loop and the second commit loop only cost. The groups are then straight-line:
    // the units of a fired group one after the other, then its commits (Verilator's
    // `_nba_sequent`). A design with skippable units keeps the dispatch, where a round runs the
    // few units with work. `CARC_OLD_STRAIGHT=1` (generation time) keeps the dispatch always.
    // a unit that may suspend (`split_units`) hands its continuation to the kernel in the dispatch
    // epilogue, which a straight-line group (holding `k.ctx` borrowed) cannot do: its group keeps
    // the dispatch
    let has_split = |us: &[UnitRef]| {
        us.iter()
            .any(|u| split_units.contains_key(&(insts[&u.inst].def.index(), u.unit.index())))
    };
    let straight = use_disp
        && !clk_bit.is_empty()
        && clk_always.len() == clk_nbits
        && !mgroups.iter().any(|(_, us)| has_split(us))
        && std::env::var_os("CARC_OLD_STRAIGHT").is_none();
    if straight {
        clk_bit.clear();
        clk_always.clear();
    }
    let use_disp = use_disp && !straight;
    // A group whose units all run whenever it fires needs no bit and no dispatch even beside groups
    // that keep them (`gdisp[g]` false): it is emitted straight-line at its place in the run order.
    // The groups that dispatch are numbered per segment of consecutive dispatching groups, each
    // segment starting on a fresh `cm` word, so `crun` words never span a straight group and the
    // run and commit order stay the order of the groups. `CARC_OLD_GROUPS=1` (generation time)
    // keeps the rule per design for an A/B run.
    let mut gdisp: Vec<bool> = vec![use_disp; mgroups.len()];
    // for every group: the `cm` words of its segment, in order of the segments
    let mut gseg: Vec<usize> = vec![0; mgroups.len()];
    let mut seg_words: Vec<(usize, usize)> = Vec::new();
    if use_disp && std::env::var_os("CARC_OLD_GROUPS").is_none() {
        let always: BTreeSet<usize> = clk_always.iter().copied().collect();
        let mut remap: HashMap<usize, usize> = HashMap::new();
        let mut next = 0usize;
        let mut in_seg = false;
        for (gi, (_, us)) in mgroups.iter().enumerate() {
            let bits: Vec<usize> = us
                .iter()
                .filter_map(|u| clk_bit.get(&(insts[&u.inst].def.index(), u.unit.index())))
                .copied()
                .collect();
            if !bits.is_empty() && bits.iter().all(|b| always.contains(b)) && !has_split(us) {
                gdisp[gi] = false;
                in_seg = false;
                continue;
            }
            if !in_seg {
                next = next.div_ceil(64) * 64;
                seg_words.push((next / 64, next / 64));
                in_seg = true;
            }
            gseg[gi] = seg_words.len() - 1;
            for b in bits {
                if let std::collections::hash_map::Entry::Vacant(e) = remap.entry(b) {
                    e.insert(next);
                    next += 1;
                }
            }
            let last = seg_words.last_mut().expect("segment");
            last.1 = next.div_ceil(64).max(last.0);
        }
        if gdisp.iter().any(|d| !d) {
            clk_bit.retain(|_, b| remap.contains_key(b));
            for b in clk_bit.values_mut() {
                *b = remap[b];
            }
            clk_always.retain(|b| remap.contains_key(b));
            for b in &mut clk_always {
                *b = remap[b];
            }
            clk_readers = clk_readers
                .into_iter()
                .filter_map(|(v, rs)| {
                    let rs: Vec<usize> = rs.iter().filter_map(|r| remap.get(r).copied()).collect();
                    (!rs.is_empty()).then_some((v, rs))
                })
                .collect();
            for l in clk_gd.values_mut() {
                l.retain_mut(|(b, _)| match remap.get(b) {
                    Some(nb) => {
                        *b = *nb;
                        true
                    }
                    None => false,
                });
            }
            clk_gd.retain(|_, l| !l.is_empty());
            clk_bit_total = next;
        } else {
            seg_words.clear();
        }
    }
    // `CARC_PROF_UNITS=1`: the variables most clocked-unit bits wait on (`UREAD <readers> <name>`)
    if std::env::var_os("CARC_PROF_UNITS").is_some() {
        let mut top: Vec<(usize, usize)> = clk_readers.iter().map(|(v, r)| (r.len(), *v)).collect();
        top.sort_by_key(|x| std::cmp::Reverse(*x));
        for (n, v) in top.into_iter().take(60) {
            eprintln!(
                "UREAD {n} v{v} {}",
                d.defs[top_def].vars[carc_ir::VarId::new(v)].name
            );
        }
    }
    let clk_words = clk_bit_total.max(clk_nbits).div_ceil(64);
    if use_disp && seg_words.is_empty() {
        seg_words.push((0, clk_words));
    }
    let dirty_readers: Option<HashMap<usize, Vec<usize>>> = if dirty_ok {
        let mut readers: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, st) in dsteps.iter().enumerate() {
            for x in step_io(st).0 {
                if let Some(v) = var_of(&x) {
                    readers.entry(v).or_default().push(i);
                }
            }
        }
        Some(readers)
    } else {
        None
    };
    // Steps are evaluated in clusters of `cs` consecutive steps of the topological order: one
    // dirty bit per cluster, the outputs compared once per cluster instead of once per step.
    let cs: usize = cluster_steps();
    // Branch-free marks (a changed flag as a mask, one OR per dirty word) instead of one
    // data-dependent branch per output: `CARC_OLD_MARKS=1` (generation time) keeps the branches.
    let cl_bf = std::env::var_os("CARC_OLD_MARKS").is_none();
    // Cluster `c` is the steps `cl_start[c]..cl_start[c + 1]`; `cl_of[i]` is the cluster of step `i`.
    let cl_start: Vec<usize> = domain_starts.unwrap_or_else(|| {
        let mut v: Vec<usize> = (0..dsteps.len().div_ceil(cs)).map(|c| c * cs).collect();
        v.push(dsteps.len());
        v
    });
    let ncl = cl_start.len() - 1;
    let cl_of: Vec<usize> = (0..ncl)
        .flat_map(|c| std::iter::repeat_n(c, cl_start[c + 1] - cl_start[c]))
        .collect();
    let dirty_nw = ncl.div_ceil(64);
    // Level units (`always @(a or b)`) called from a cluster get a bit of `s.lm`: a change of one of
    // their event terms sets it (the writers' marks, like the cluster's own `dm` bit), and the
    // unit's memo compare of every term runs only when the bit is up (or a term is written inside
    // the unit's own cluster, which marks nothing). A clear bit means no term variable changed
    // since the unit last ran, so the compare could not find a difference: exact.
    // Off by default (measured: the mark groups it adds cost more than the compares it skips); `CARC_LM=1` (generation time) turns it on.
    let mut lm_bit: HashMap<usize, usize> = HashMap::new();
    let mut lm_vars: HashMap<usize, BTreeSet<usize>> = HashMap::new();
    let lm_min: usize = std::env::var("CARC_LM_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1);
    if dirty_ok && std::env::var_os("CARC_LM").is_some() {
        for (i, st) in dsteps.iter().enumerate() {
            let CombStep::Unit(u) = st else { continue };
            if u.inst != top {
                continue;
            }
            let key = (top_def.index(), u.unit.index());
            if let Some(t) = level_info.get(&key)
                && !sys_units.contains(&key)
                && t.len() >= lm_min
            {
                lm_bit.insert(i, cl_of[i]);
                lm_vars.insert(i, t.iter().map(|x| x.2).collect());
            }
        }
    }
    let lm_words = if lm_bit.is_empty() {
        0
    } else {
        ncl.div_ceil(64)
    };
    // The writer-set unit marks (`UmPlan`): filled once the cluster plans are known, read by `marks_parts`.
    let um_plan: std::cell::RefCell<UmPlan> = std::cell::RefCell::new(UmPlan::default());
    // The bits a change of variable `v` sets, as (array, word) -> mask with the arrays `dm` (dirty
    // clusters), `cm` (clocked units) and `om` (outputs event-driven code watches).
    let marks_parts = |v: usize, skip: Option<usize>| -> BTreeMap<(&'static str, usize), u64> {
        let mut out: BTreeMap<(&'static str, usize), u64> = BTreeMap::new();
        if let Some(rs) = dirty_readers.as_ref().and_then(|r| r.get(&v)) {
            // An array write cannot tell which element changed and always marks its readers: only
            // the readers after the writer in the topological order, or two units touching
            // different elements of one array would mark each other for ever.
            let arr = nat_array(d, top_def, carc_ir::VarId::new(v)).is_some();
            for &r in rs {
                let r = cl_of[r];
                let skipped = match skip {
                    Some(i) if arr => r <= i,
                    Some(i) => r == i,
                    None => false,
                };
                if !skipped {
                    *out.entry(("dm", r / 64)).or_default() |= 1u64 << (r % 64);
                }
            }
            for &r in rs {
                if let Some(&b) = lm_bit.get(&r)
                    && lm_vars[&r].contains(&v)
                {
                    let rc = cl_of[r];
                    let skipped = match skip {
                        Some(i) if arr => rc <= i,
                        Some(i) => rc == i,
                        None => false,
                    };
                    if !skipped {
                        *out.entry(("lm", b / 64)).or_default() |= 1u64 << (b % 64);
                    }
                }
            }
            // the unit marks of the readers that have one (a writer's own cluster sets them itself, step by step)
            let ump = um_plan.borrow();
            for &r in rs {
                if let Some(&b) = ump.bit.get(&r)
                    && Some(cl_of[r]) != skip
                    // (`CARC_UMARK_UNSAFE=nowriter`, generation time, UNSOUND: for the test that proves the reducer sees the defect)
                    && !std::env::var("CARC_UMARK_UNSAFE").is_ok_and(|v| v == "nowriter")
                {
                    *out.entry(("um", b / 64)).or_default() |= 1u64 << (b % 64);
                }
            }
        }
        if let Some(rs) = clk_readers.get(&v) {
            for &r in rs {
                *out.entry(("cm", r / 64)).or_default() |= 1u64 << (r % 64);
            }
        }
        if let Some(i) = om_idx.get(&v) {
            *out.entry(("om", i / 64)).or_default() |= 1u64 << (i % 64);
        }
        if let Some(i) = tg_bit.get(&v) {
            *out.entry(("tg", i / 64)).or_default() |= 1u64 << (i % 64);
        }
        out
    };
    // Statements setting the dirty bits of the readers of variable `v` (not of cluster `skip`,
    // the writer's own; an array write marks only the clusters after the writer's).
    let marks_for = |v: usize, skip: Option<usize>| -> String {
        let parts = marks_parts(v, skip);
        let mut out: Vec<String> = Vec::new();
        for kind in ["dm", "um", "lm", "cm", "om", "tg"] {
            out.extend(
                parts
                    .iter()
                    .filter(|((k, _), _)| *k == kind)
                    .map(|((k, w), m)| format!("s.{k}[{w}] |= {m:#x}u64;")),
            );
        }
        out.join(" ")
    };
    // The statements setting the bits of `parts` when the flag `ch` (all ones or zero) is up.
    let bf_marks = |parts: &BTreeMap<(&'static str, usize), u64>| -> String {
        let mut out = String::new();
        for kind in ["dm", "um", "lm", "cm", "om", "tg"] {
            for ((k, w), m) in parts.iter().filter(|((k, _), _)| *k == kind) {
                let _ = write!(out, " s.{k}[{w}] |= ch & {m:#x}u64;");
            }
        }
        out
    };
    // The `cm` bits of variable `v` whose members read it only under facts, by word: the mask and the
    // expression of the bits whose facts hold now (`guard.rs`). A writer that tests them wakes only
    // those; a change of a variable of the facts always wakes the unit through its own marks.
    let gd_marks = |v: usize| -> BTreeMap<usize, (u64, String)> {
        // (word, facts) -> the bits with those facts: one test per distinct facts
        type Facts<'a> = &'a Vec<Vec<crate::guard::Atom>>;
        let mut by: BTreeMap<(usize, Facts), u64> = BTreeMap::new();
        for (bit, conjs) in clk_gd.get(&v).into_iter().flatten() {
            *by.entry((bit / 64, conjs)).or_default() |= 1u64 << (bit % 64);
        }
        let mut out: BTreeMap<usize, (u64, String)> = BTreeMap::new();
        for ((w, conjs), m) in by {
            let any: Vec<String> = conjs
                .iter()
                .map(|c| {
                    let t: Vec<String> = c.iter().map(|a| a.expr()).collect();
                    format!("({})", t.join(" & "))
                })
                .collect();
            let e = out.entry(w).or_default();
            e.0 |= m;
            if !e.1.is_empty() {
                e.1.push_str(" | ");
            }
            let _ = write!(
                e.1,
                "((({}) as u64).wrapping_neg() & {m:#x}u64)",
                any.join(" | ")
            );
        }
        out
    };
    // The marks of `v` without the bits of its guarded readers, and those bits by word as (their
    // expression); the writer ORs `flag & expr` into the word.
    #[allow(clippy::type_complexity)]
    let split_gd = |parts: BTreeMap<(&'static str, usize), u64>,
                    v: usize|
     -> (
        BTreeMap<(&'static str, usize), u64>,
        BTreeMap<usize, String>,
    ) {
        let gdm = gd_marks(v);
        let mut p = parts;
        for (w, (gm, _)) in &gdm {
            if let Some(m) = p.get_mut(&("cm", *w)) {
                *m &= !gm;
                if *m == 0 {
                    p.remove(&("cm", *w));
                }
            }
        }
        (p, gdm.into_iter().map(|(w, (_, e))| (w, e)).collect())
    };
    // [`bf_marks`] of the marks of `v`, with the bits of its guarded readers tested
    let bf_marks_g = |parts: &BTreeMap<(&'static str, usize), u64>, v: usize| -> String {
        let (p, gdm) = split_gd(parts.clone(), v);
        let mut out = bf_marks(&p);
        if !gdm.is_empty() {
            out.push_str(" if ch != 0 {");
            for (w, e) in &gdm {
                let _ = write!(out, " s.cm[{w}] |= {e};");
            }
            out.push_str(" }");
        }
        out
    };
    // (`CARC_GD_NO_COMB=1`: the comb clusters do not test the facts, for an A/B run)
    let gd_comb = std::env::var_os("CARC_GD_NO_COMB").is_none();
    let is_arr = |v: usize| nat_array(d, top_def, carc_ir::VarId::new(v)).is_some();
    // a top variable of more than 128 bits is a `[u64; N]` (`ne_txt`)
    let is_wide_top = |v: usize| !is_arr(v) && nat_top.get(&v).is_some_and(|w| *w > 128);
    // A narrow split two-plane output a clocked unit stores in place: its change is a change of the value plane, or of
    // the unknown plane when the bitmap says either the old or the new one may be non-zero (a clear bit means a
    // zero plane, so the plane is not read in the common case).
    let wrap_q = |v: usize| -> bool {
        !is_arr(v)
            && crate::fast::qsplit_w(v).is_some_and(|w| w <= crate::fast::MAX_QUAD)
            && crate::fast::xb_gate("s", v).is_some()
    };
    // (set while the arm's X-free text is built: the outputs are known to be X-free, so the two-state snapshot and compare)
    let wrap_fast = std::cell::Cell::new(false);
    // v9-vfoot: the stores of the X-free branch of an arm known to be X-free also hold for a wide split output (more than
    // 64 bits, a bit in the X-present bitmap, in the marks of the unit's fast body, so in the guard): its unknown plane is zero
    // before and after the branch, so the snapshot is the value plane (half of `qpack`'s) and so is the compare. The snapshot of
    // the four-state branch is then the only `qpack` left, and it is no longer hoisted over both branches (`CARC_NO_WSNAP_X=1`).
    let wsnap_x = std::env::var_os("CARC_NO_WSNAP_X").is_none();
    let fast_marks: std::cell::RefCell<BTreeSet<usize>> = std::cell::RefCell::new(BTreeSet::new());
    let wrap_w = |v: usize| -> bool {
        wsnap_x
            && wrap_fast.get()
            && !is_arr(v)
            && is_wide_top(v)
            && crate::fast::qsplit_w(v).is_some_and(|w| w > crate::fast::MAX_QUAD)
            && crate::fast::xb_byte_mask(v).is_some()
            && fast_marks.borrow().contains(&v)
    };
    // (lane v9-qbody, `CARC_NO_QWRAP2=1` off) narrow two-plane outputs: snapshot and compare both planes unconditionally
    let qwrap2 = std::env::var_os("CARC_NO_QWRAP2").is_none();
    let wrap_snap = |v: usize| -> String {
        if wrap_w(v) || (wrap_q(v) && (probe_floor("nowrapx") || wrap_fast.get())) {
            format!("let bq{v} = s.qv{v}; ")
        } else if wrap_q(v) && qwrap2 {
            // v9-qbody: a narrow plane is read whole (a zero plane when the bit is clear, so no test of the bitmap)
            format!("let bq{v} = s.qv{v}; let bx{v} = s.qx{v}; ")
        } else if wrap_q(v) {
            let g = crate::fast::xb_gate("s", v).unwrap_or_default();
            format!(
                "let bq{v} = s.qv{v}; let bg{v} = {g}; let bx{v} = if bg{v} {{ carcilator_rt::native::quad::xld(&s.qx{v}) }} else {{ 0 }}; "
            )
        } else {
            format!("let b{v} = s.v{v}; ")
        }
    };
    let wrap_ne = |v: usize| -> String {
        if wrap_w(v) {
            format!("carcilator_rt::native::track::ne_all(&s.qv{v}, &bq{v})")
        } else if wrap_q(v) && (probe_floor("nowrapx") || wrap_fast.get()) {
            format!("(s.qv{v} != bq{v})")
        } else if wrap_q(v) && qwrap2 {
            format!("((s.qv{v} != bq{v}) | (s.qx{v} != bx{v}))")
        } else if wrap_q(v) {
            let g = crate::fast::xb_gate("s", v).unwrap_or_default();
            format!(
                "((s.qv{v} != bq{v}) | ((bg{v} | {g}) && carcilator_rt::native::quad::xld(&s.qx{v}) != bx{v}))"
            )
        } else {
            ne_txt(is_wide_top(v), &format!("s.v{v}"), &format!("b{v}"))
        }
    };
    // ---- loop arrays: which readers a changed element wakes ------------------------------------
    // For every array a proven loop iterates through (`loop_arrays`): per element the dirty bits
    // of the readers that can read it (the access intervals of the units, in elements), and the
    // marks every change sets (readers of the whole array, clocked readers, watched outputs).
    // Arrays of more than 65536 elements, and readers whose reads are not found, mark as a whole.
    struct LoopArr {
        len: usize,
        ty: String,
        zero: String,
        /// the array is a fixed `[T; N]` field of the state, so is its snapshot (`CARC_SN_VEC=1`
        /// keeps a `Vec` snapshot, the entry copy of which is a call of `memcpy`)
        inline: bool,
        /// bits per element (0 when the slot is not a whole number of elements)
        ewl: u64,
        /// offsets into `ents` per element (`len + 1`)
        offs: Vec<u32>,
        ents: Vec<(u32, u64)>,
        /// marks of every change: (array name, word, mask)
        common: Vec<(&'static str, usize, u64)>,
    }
    let mut loop_arr: BTreeMap<usize, LoopArr> = BTreeMap::new();
    for &v in &loop_arrays {
        let info = nat_array(d, top_def, carc_ir::VarId::new(v)).expect("native array");
        let len = info.len;
        let slot_bits = an.defs[top_def].slots.slots[carc_analyze::access::SlotId::new(v)].bits;
        let ewl = if len > 0 && slot_bits.is_multiple_of(len as u64) {
            slot_bits / len as u64
        } else {
            0
        };
        let mut per_elem: Vec<BTreeMap<usize, u64>> = if len <= 65536 && ewl > 0 {
            vec![BTreeMap::new(); len]
        } else {
            Vec::new()
        };
        let mut common: BTreeMap<(&'static str, usize), u64> = BTreeMap::new();
        let mut budget = 500_000usize;
        for &r in dirty_readers
            .as_ref()
            .and_then(|m| m.get(&v))
            .into_iter()
            .flatten()
        {
            let (w, m) = (cl_of[r] / 64, 1u64 << (cl_of[r] % 64));
            // the element interval the step can read, None when unknown
            let mut hull: Option<(u64, u64)> = None;
            let mut found = false;
            for u in dsteps[r].units() {
                let da = &an.defs[insts[&u.inst].def];
                let un = &da.units[u.unit];
                for acc in un.reads.iter().chain(un.trigger.iter()) {
                    if let carc_analyze::slots::SlotKind::Var(vv) = &da.slots.slots[acc.slot].kind
                        && vv.index() == v
                    {
                        found = true;
                        hull = Some(match hull {
                            None => (acc.lo, acc.hi),
                            Some((l, h)) => (l.min(acc.lo), h.max(acc.hi)),
                        });
                    }
                }
            }
            let range = match (found, hull) {
                (true, Some((lo, hi))) if !per_elem.is_empty() => {
                    let e0 = (lo / ewl) as usize;
                    let e1 = (hi.div_ceil(ewl) as usize).min(len);
                    (e0 < e1 && e1 - e0 < len && e1 - e0 <= budget).then_some((e0, e1))
                }
                _ => None,
            };
            match range {
                Some((e0, e1)) => {
                    budget -= e1 - e0;
                    for pe in &mut per_elem[e0..e1] {
                        *pe.entry(w).or_default() |= m;
                    }
                }
                None => *common.entry(("dm", w)).or_default() |= m,
            }
        }
        // clocked readers, watched outputs and triggers wake on every change
        for ((k, w), m) in marks_parts(v, None) {
            if k != "dm" {
                *common.entry((k, w)).or_default() |= m;
            }
        }
        let mut offs = Vec::with_capacity(len + 1);
        let mut ents: Vec<(u32, u64)> = Vec::new();
        for e in 0..len {
            offs.push(ents.len() as u32);
            if let Some(pe) = per_elem.get(e) {
                ents.extend(pe.iter().map(|(w, m)| (*w as u32, *m)));
            }
        }
        offs.push(ents.len() as u32);
        loop_arr.insert(
            v,
            LoopArr {
                len,
                ty: tyd(info.ew),
                zero: zero(info.ew),
                inline: crate::fast::inline_array(&info)
                    && std::env::var_os("CARC_SN_VEC").is_none(),
                ewl,
                offs,
                ents,
                common: common.into_iter().map(|((k, w), m)| (k, w, m)).collect(),
            },
        );
    }
    for (v, la) in &loop_arr {
        let offs: Vec<String> = la.offs.iter().map(u32::to_string).collect();
        let ents: Vec<String> = la
            .ents
            .iter()
            .map(|(w, m)| format!("({w}, {m:#x})"))
            .collect();
        let _ = writeln!(
            code,
            "static LAO{v}: [u32; {}] = [{}];\nstatic LAE{v}: [(u32, u64); {}] = [{}];",
            la.offs.len(),
            offs.join(", "),
            la.ents.len(),
            ents.join(", ")
        );
    }
    // The elements of the loop array `v` that the steps `steps` (a cluster) can write, as sorted
    // disjoint `[lo, hi)` element ranges (at most 4, closer ones merged); `None` when that is not
    // known, or the ranges cover most of the array.
    let written_elems =
        |la: &LoopArr, v: usize, steps: std::ops::Range<usize>| -> Option<Vec<(usize, usize)>> {
            if la.ewl == 0 || std::env::var_os("CARC_SN_WHOLE").is_some() {
                return None;
            }
            let mut ivs: Vec<(usize, usize)> = Vec::new();
            for st in &dsteps[steps] {
                for u in st.units() {
                    let def = insts[&u.inst].def;
                    if def != top_def {
                        return None;
                    }
                    let un = &an.defs[def].units[u.unit];
                    if un.incomplete {
                        return None;
                    }
                    for acc in un.writes.iter() {
                        if let carc_analyze::slots::SlotKind::Var(vv) =
                            &an.defs[def].slots.slots[acc.slot].kind
                            && vv.index() == v
                        {
                            let e0 = (acc.lo / la.ewl) as usize;
                            let e1 = (acc.hi.div_ceil(la.ewl) as usize).min(la.len);
                            if e0 < e1 {
                                ivs.push((e0, e1));
                            }
                        }
                    }
                }
            }
            ivs.sort_unstable();
            let mut out: Vec<(usize, usize)> = Vec::new();
            for (a, b) in ivs {
                match out.last_mut() {
                    Some(l) if a <= l.1 => l.1 = l.1.max(b),
                    _ => out.push((a, b)),
                }
            }
            while out.len() > 4 {
                // merge the two closest ranges
                let i = (1..out.len())
                    .min_by_key(|&i| out[i].0 - out[i - 1].1)
                    .unwrap_or(1);
                out[i - 1].1 = out[i].1;
                out.remove(i);
            }
            let total: usize = out.iter().map(|(a, b)| b - a).sum();
            (total * 2 <= la.len && !out.is_empty()).then_some(out)
        };
    let fuse_on = dirty_readers.is_some()
        && !crate::fuse::disabled()
        && !crate::fuse::observed()
        && d.exports.is_empty()
        && !d.imports.iter().any(|i| i.context);
    // ---- slice marks (default on, `CARC_NO_SLICE_MARKS=1` off): a wide variable that comb steps write and read by
    // constant bit selects wakes only the readers of the bytes that changed. For each such variable
    // the byte pieces with their reader clusters; the writer cluster compares the pieces it can
    // write (`track::ne_range`) and sets the marks of the readers of the changed pieces. The
    // readers' byte intervals come from the narrowed read sets of the analysis (`Unit::reads_narrow`),
    // which only this code looks at (the schedule keeps the whole-variable reads).
    struct SlicePiece {
        b0: usize,
        b1: usize,
        readers: Vec<usize>,
    }
    let mut slice_info: HashMap<usize, Vec<SlicePiece>> = HashMap::new();
    let bit_pieces = crate::fuse::slice_bit_pieces();
    if fuse_on && cl_bf && lm_bit.is_empty() && carc_analyze::footprint::slice_marks() {
        let max_pieces: usize = std::env::var("CARC_SLICE_MAX")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1024);
        // variables wider than 128 bit; with `CARC_SLICE_WIDE` also those of 65..128 bit (a `u128`)
        let slice_min: u32 = crate::fuse::slice_min_bits();
        let slice_quad_log = std::env::var_os("CARC_SLICE_QUAD_LOG").is_some();
        let slice_quad = std::env::var_os("CARC_NO_SLICE_QUAD").is_none();
        let slice_nquad = std::env::var_os("CARC_NO_SLICE_NQUAD").is_none();
        let slice_nq_fan: usize = std::env::var("CARC_SLICE_NQ_FAN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(16);
        let slice_nq_min: u32 = std::env::var("CARC_SLICE_NQ_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(9);
        let slice_wide_min: usize = std::env::var("CARC_SLICE_WIDE_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8);
        let mut cand: Vec<usize> = dirty_readers
            .as_ref()
            .map(|r| r.keys().copied().collect())
            .unwrap_or_default();
        cand.sort_unstable();
        for v in cand {
            let vid = carc_ir::VarId::new(v);
            let Some(&w) = nat_top.get(&v) else { continue };
            if std::env::var_os("CARC_SLICE_WHY").is_some() {
                // measurement (lane v9-bpx): `SLW v <nat width> <array> <quad> <reader clusters>` before any rule decides
                let rs: BTreeSet<usize> = dirty_readers.as_ref().expect("readers")[&v]
                    .iter()
                    .map(|r| cl_of[*r])
                    .collect();
                eprintln!(
                    "SLW {v} {w} arr={} quad={} {:?}",
                    nat_array(d, top_def, vid).is_some(),
                    crate::fast::quad_w(d, top_def, vid).is_some(),
                    rs
                );
            }
            // lane v9-bpx: a wide split two-plane variable (four-state default) is sliced like a two-state one: its value plane
            // in byte pieces, its unknown plane compared whole (any change of it marks every reader). `CARC_NO_SLICE_QUAD=1` off.
            let is_quad = crate::fast::quad_w(d, top_def, vid).is_some();
            let qsw = crate::fast::qsplit_w(v);
            let quad_ok = slice_quad && qsw.is_some_and(|q| q > 128);
            // lane v10-rwake (`CARC_NO_SLICE_NQUAD=1` off): a narrow four-state variable (logical width of at most 128 bit, a
            // plane of one integer or of two limbs) is sliced in bits like a narrow two-state one: its value plane by bit pieces
            // (a masked xor), its unknown plane whole (any X change wakes every reader), exactly as for a wide one.
            let nq =
                is_quad && !quad_ok && slice_nquad && bit_pieces && qsw.is_some_and(|q| q <= 128);
            // (`CARC_SLICE_NQ_MIN=<bits>`: the smallest logical width of a narrow four-state variable that is sliced, default 9 =
            // the physical width above `slice_min`)
            let too_small = if nq {
                qsw.unwrap_or(0) < slice_nq_min
            } else {
                w <= slice_min
            };
            if too_small
                || nat_array(d, top_def, vid).is_some()
                || (is_quad && !quad_ok && !nq && !slice_quad_log)
            {
                continue;
            }
            // piece unit: one bit for a variable of at most 128 bit (compared with a mask), one
            // byte for the wider ones (`ne_range`)
            let unit: u64 = if nq || (bit_pieces && w <= 128) { 1 } else { 8 };
            let size = if nq {
                qsw.unwrap_or(w) as usize
            } else if unit == 1 {
                w as usize
            } else if let (true, Some(pb)) = (quad_ok, crate::fast::plane_bytes(v)) {
                pb
            } else {
                crate::fast::tbits(w) as usize / 8
            };
            // intervals per reader cluster (None: the whole variable)
            let mut by_cl: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
            let mut ok = true;
            for &r in &dirty_readers.as_ref().expect("readers")[&v] {
                let mut ivs: Vec<(usize, usize)> = Vec::new();
                let mut whole = false;
                for u in dsteps[r].units() {
                    let inst = &insts[&u.inst];
                    if inst.def != top_def {
                        whole = true;
                        break;
                    }
                    let da = &an.defs[inst.def];
                    let un = &da.units[u.unit];
                    // (the reads of forwarded wires count as reads of their sources: `unit_reads_of`)
                    let narrow = match unit_reads_of(da, un, v, &cfwd) {
                        UnitReads::Ranges(r) => r,
                        UnitReads::None | UnitReads::Whole => {
                            whole = true;
                            break;
                        }
                    };
                    for (lo, hi, _) in narrow {
                        ivs.push(((lo / unit) as usize, (hi.div_ceil(unit) as usize).min(size)));
                    }
                }
                if whole {
                    ivs = vec![(0, size)];
                }
                if ivs.iter().any(|(a, b)| a >= b) {
                    ok = false;
                    break;
                }
                by_cl.entry(cl_of[r]).or_default().extend(ivs);
            }
            if !ok {
                continue;
            }
            let mut cuts: BTreeSet<usize> = BTreeSet::from([0, size]);
            for ivs in by_cl.values() {
                for &(a, b) in ivs {
                    cuts.insert(a);
                    cuts.insert(b);
                }
            }
            let cuts: Vec<usize> = cuts.into_iter().collect();
            let mut pieces: Vec<SlicePiece> = Vec::new();
            for wnd in cuts.windows(2) {
                let (a, b) = (wnd[0], wnd[1]);
                let readers: Vec<usize> = by_cl
                    .iter()
                    .filter(|(_, ivs)| ivs.iter().any(|&(x, y)| x < b && a < y))
                    .map(|(c, _)| *c)
                    .collect();
                match pieces.last_mut() {
                    Some(l) if l.readers == readers && l.b1 == a => l.b1 = b,
                    _ => pieces.push(SlicePiece {
                        b0: a,
                        b1: b,
                        readers,
                    }),
                }
            }
            // a `u128` leaves its contiguous block and pays an entry copy and a compare per piece at
            // its writer: only worth it when many reader clusters hang on it (`CARC_SLICE_WIDE_MIN`)
            let readers: usize = pieces.iter().map(|p| p.readers.len()).sum();
            if (w <= 128 || nq) && readers < slice_wide_min {
                continue;
            }
            // (a narrow four-state variable pays a snapshot, a masked compare and a mark group per piece at every run of
            // its writers, so it is sliced only when many clusters hang on it: `CARC_SLICE_NQ_FAN` distinct reader clusters)
            if nq {
                let fan: BTreeSet<usize> = pieces
                    .iter()
                    .flat_map(|p| p.readers.iter().copied())
                    .collect();
                if fan.len() < slice_nq_fan {
                    continue;
                }
            }
            if is_quad && !quad_ok && !nq {
                // `CARC_SLICE_QUAD_LOG=1` (measurement, lane v9-bpx): the wide four-state variables a slice mark could serve
                let rd: Vec<String> = pieces
                    .iter()
                    .map(|p| format!("{}-{}:{:?}", p.b0, p.b1, p.readers))
                    .collect();
                eprintln!("SLQ v{v} w{w} pieces {} {}", pieces.len(), rd.join(" "));
                continue;
            }
            if pieces.len() > 1 && pieces.len() <= max_pieces {
                slice_info.insert(v, pieces);
            }
        }
        if std::env::var_os("CARC_SLICE_LOG").is_some() {
            for (v, ps) in &slice_info {
                eprintln!(
                    "SLICE v{v} {} pieces readers {:?}",
                    ps.len(),
                    ps.iter().map(|p| p.readers.len()).collect::<Vec<_>>()
                );
            }
            eprintln!("SLICE {} variables", slice_info.len());
        }
    }
    // ---- contiguous output blocks (`region.rs`): the cluster compares one block of bytes instead
    // of a scalar snapshot per output. `CARC_NO_REGION=1` (generation time) keeps the scalars.
    let ios: Vec<(BTreeSet<String>, BTreeSet<String>)> = if dirty_readers.is_some() {
        dsteps.iter().map(|st| step_io(st)).collect()
    } else {
        Vec::new()
    };
    // `CARC_PROF_LEVEL=1` (measurement, with the per-unit counters of the Level wrappers): for every
    // Level unit the inputs its cluster has besides the unit's own event terms
    // (`LVCL <def> <unit> cluster <c> steps <n> ext <inputs> extra <inputs that are not terms>`).
    if std::env::var_os("CARC_PROF_LEVEL").is_some() && dirty_readers.is_some() {
        for (i, st) in dsteps.iter().enumerate() {
            let CombStep::Unit(u) = st else { continue };
            if u.inst != top {
                continue;
            }
            let key = (top_def.index(), u.unit.index());
            let Some(t) = level_info.get(&key) else {
                continue;
            };
            let c = cl_of[i];
            let (lo, hi) = (cl_start[c], cl_start[c + 1]);
            let terms: BTreeSet<usize> = t.iter().map(|x| x.2).collect();
            let mut done: BTreeSet<&String> = BTreeSet::new();
            let mut ext: BTreeSet<usize> = BTreeSet::new();
            for io in &ios[lo..hi] {
                for r in &io.0 {
                    if !done.contains(r)
                        && let Some(v) = var_of(r)
                    {
                        ext.insert(v);
                    }
                }
                done.extend(io.1.iter());
            }
            let extra = ext.iter().filter(|v| !terms.contains(v)).count();
            // the units that write the terms, and how many of those are clocked
            let mut writers: BTreeSet<(usize, usize)> = BTreeSet::new();
            for (k, (_, wr)) in &fn_io {
                if wr
                    .iter()
                    .any(|x| x.0 == "s" && x.2 == top_def && terms.contains(&x.1))
                {
                    writers.insert(*k);
                }
            }
            let wclk = writers
                .iter()
                .filter(|k| clocked_units.contains(*k))
                .count();
            eprintln!(
                "LVCL {} {} cluster {c} steps {} ext {} extra {extra} wr {} wclk {wclk}",
                key.0,
                key.1,
                hi - lo,
                ext.len(),
                writers.len()
            );
        }
    }
    let any_skip = std::env::var_os("CARC_NO_ANY_SKIP").is_none();
    let anyskip_free: usize = if std::env::var_os("CARC_NO_ANYSKIP_FREE").is_some() {
        0
    } else {
        std::env::var("CARC_ANYSKIP_FREE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(16)
    };
    // `CARC_NO_UNIT_ANY=1` (generation time): one compare-and-mark per output of a unit's wrapper
    let wrap_any = std::env::var_os("CARC_NO_UNIT_ANY").is_none();
    let region_on = dirty_readers.is_some()
        && cl_bf
        && !crate::fuse::disabled()
        && !crate::fuse::observed()
        && d.exports.is_empty()
        && !d.imports.iter().any(|i| i.context)
        && std::env::var_os("CARC_NO_REGION").is_none();
    // Lane v9-noop (`CARC_NO_BACKEDGE=1` off): is there a backward edge on variable `v` in the steps `lo..hi` at the grain of
    // bits? A step `i` that reads bits of `v` before a later step `j > i` that writes (some of) those bits needs another pass over
    // the cluster when they changed (`self_remark`). A reader and a later writer of disjoint bits (a prefix scan `t[k] = f(t[k-1])`
    // written one bit per step, a one-hot encoder tree) have none, and the pass the variable-level rule orders is a run that finds
    // nothing changed (BlackParrot cmark: 8.8 M of the 9.0 M cluster runs whose inputs did not change, 5.4 % of all runs). The read
    // ranges are those of the slice marks (`unit_reads_of`: narrowed sets, copy and selection forwardings re-rooted), the write
    // ranges those of `Unit::writes`; a unit of another definition, a write or a read the analysis gives no range for, and a
    // non-blocking write are the whole variable.
    let back_edge_on = std::env::var_os("CARC_NO_BACKEDGE").is_none();
    let back_cache: std::cell::RefCell<HashMap<(usize, usize, usize), bool>> =
        std::cell::RefCell::new(HashMap::new());
    // (`CARC_BACKEDGE_UNSAFE=1`, UNSOUND, for the reducer that proves a true backward edge matters: no edge is ever found)
    let back_unsafe = std::env::var_os("CARC_BACKEDGE_UNSAFE").is_some();
    let bit_back = |v: usize, lo: usize, hi: usize| -> bool {
        if back_unsafe {
            return false;
        }
        if !back_edge_on {
            return true;
        }
        if let Some(r) = back_cache.borrow().get(&(v, lo, hi)) {
            return *r;
        }
        let cf = &cfwd;
        // per step: the bit ranges read (None: the whole variable) and written (None: the whole variable)
        let mut reads: Vec<Option<Vec<(u64, u64)>>> = Vec::new();
        let mut writes: Vec<Option<Vec<(u64, u64)>>> = Vec::new();
        let key = format!("s.v{v}");
        for i in lo..hi {
            let mut rd: Option<Vec<(u64, u64)>> = Some(Vec::new());
            let mut wr: Option<Vec<(u64, u64)>> = Some(Vec::new());
            let reads_v = ios[i].0.contains(&key);
            let writes_v = ios[i].1.contains(&key);
            if !reads_v && !writes_v {
                reads.push(rd);
                writes.push(wr);
                continue;
            }
            let mut found_r = false;
            // a loop step iterates its members to a fixed point inside the step: whole
            if matches!(dsteps[i], CombStep::Loop { .. }) {
                reads.push(None);
                writes.push(None);
                continue;
            }
            for u in dsteps[i].units() {
                let inst = &insts[&u.inst];
                if inst.def != top_def {
                    rd = None;
                    wr = None;
                    break;
                }
                let da = &an.defs[inst.def];
                let un = &da.units[u.unit];
                match unit_reads_of(da, un, v, cf) {
                    UnitReads::None => {}
                    UnitReads::Whole => {
                        found_r = true;
                        rd = None;
                    }
                    UnitReads::Ranges(r) => {
                        found_r = true;
                        if let Some(x) = rd.as_mut() {
                            x.extend(r.into_iter().map(|(a, b, _)| (a, b)));
                        }
                    }
                }
                let mut found_w = false;
                for a in un.writes.iter().chain(un.writes_nba.iter()) {
                    if matches!(&da.slots.slots[a.slot].kind,
                        carc_analyze::slots::SlotKind::Var(vv) if vv.index() == v)
                    {
                        found_w = true;
                        if let Some(x) = wr.as_mut() {
                            x.push((a.lo, a.hi));
                        }
                    }
                }
                if !un.writes_nba.is_empty() && found_w {
                    wr = None;
                }
                // a step the variable-level sets say writes it, with no range from the analysis: the whole variable
                let _ = found_w;
            }
            if reads_v && !found_r {
                rd = None;
            }
            if writes_v && wr.as_ref().is_some_and(Vec::is_empty) {
                wr = None;
            }
            reads.push(rd);
            writes.push(wr);
        }
        let overlap = |a: &Option<Vec<(u64, u64)>>, b: &Option<Vec<(u64, u64)>>| -> bool {
            match (a, b) {
                (Some(x), Some(y)) => x
                    .iter()
                    .any(|(l1, h1)| y.iter().any(|(l2, h2)| l1 < h2 && l2 < h1)),
                (Some(x), None) | (None, Some(x)) => !x.is_empty(),
                (None, None) => true,
            }
        };
        if std::env::var_os("CARC_BACKEDGE_LOG").is_some() {
            for i in 0..reads.len() {
                eprintln!(
                    "BACKEDGE {lo}-{hi} v{v} step {}: reads {:?} writes {:?} (var sets: r {} w {})",
                    lo + i,
                    reads[i],
                    writes[i],
                    ios[lo + i].0.contains(&key),
                    ios[lo + i].1.contains(&key)
                );
            }
        }
        let mut res = false;
        'o: for i in 0..reads.len() {
            if !ios[lo + i].0.contains(&key) {
                continue;
            }
            for j in i + 1..writes.len() {
                if ios[lo + j].1.contains(&key) && overlap(&reads[i], &writes[j]) {
                    res = true;
                    break 'o;
                }
            }
        }
        back_cache.borrow_mut().insert((v, lo, hi), res);
        res
    };
    // outputs of a cluster: the variables it writes that something reads elsewhere (or itself
    // earlier: `self_remark`, a backward edge)
    let cluster_outs = |c: usize| -> Vec<usize> {
        let lo = cl_start[c];
        let hi = cl_start[c + 1];
        let mut written: BTreeSet<usize> = BTreeSet::new();
        for io in &ios[lo..hi] {
            written.extend(io.1.iter().filter_map(|x| var_of(x)));
        }
        let self_remark = |v: usize| -> bool {
            if is_arr(v) {
                return false;
            }
            let key = format!("s.v{v}");
            let Some(lw) = (lo..hi).rev().find(|i| ios[*i].1.contains(&key)) else {
                return false;
            };
            dirty_readers
                .as_ref()
                .and_then(|r| r.get(&v))
                .is_some_and(|rs| rs.iter().any(|r| (lo..hi).contains(r) && *r < lw))
                && bit_back(v, lo, hi)
        };
        written
            .iter()
            .copied()
            .filter(|v| !marks_for(*v, Some(c)).is_empty() || self_remark(*v))
            .collect()
    };
    // Bytes a scalar output takes in a contiguous block: its field's, which for a split two-plane variable is the
    // value plane `qv<v>` (the unknown plane is compared apart, through the X-present bitmap); `None`: no block.
    let plane_bytes = |v: usize, nat: Option<u32>| -> Option<u32> {
        let w = match crate::fast::qsplit_w(v) {
            Some(qw) => (qw <= crate::fast::MAX_QUAD).then_some(qw)?,
            None => nat.filter(|w| *w <= 128)?,
        };
        Some(crate::fast::tbits(w) / 8)
    };
    // lane v9-trig: the sources of the vector sampler stay out of the contiguous output blocks (their own run)
    let trig_vec_vars: HashSet<usize> = trig_vec.iter().map(|(_, n)| *n).collect();
    // the first `trig_nv` of them (a multiple of 16) are sampled by the vector sampler; the dispatch words must be the fused ones
    let trig_nv = trig_vec.len() / 16 * 16;
    let vec_active = trigvec_on
        && trig_nv >= trigvec_min()
        && use_disp
        && dense_plain
        && std::env::var_os("CARC_NO_FWFUSE").is_none();
    let mut blocks: Vec<crate::region::Block> = Vec::new();
    let mut cl_blocks: Vec<Vec<usize>> = vec![Vec::new(); ncl];
    // variable -> (block, byte offset in it)
    let mut var_block: HashMap<usize, (usize, u32)> = HashMap::new();
    // `CARC_REGION_CL=lo:hi` (generation time, diagnostics): only clusters `lo..hi` get contiguous blocks (bisecting a
    // block defect over the clusters)
    let region_cl: Option<(usize, usize)> = std::env::var("CARC_REGION_CL").ok().and_then(|v| {
        let (a, b) = v.split_once(':')?;
        Some((a.parse().ok()?, b.parse().ok()?))
    });
    if region_on {
        for (c, cb) in cl_blocks.iter_mut().enumerate() {
            if region_cl.is_some_and(|(lo, hi)| c < lo || c >= hi) {
                continue;
            }
            let cand: Vec<(usize, u32)> = cluster_outs(c)
                .into_iter()
                .filter(|v| {
                    !is_arr(*v)
                        && !var_block.contains_key(v)
                        && !slice_info.contains_key(v)
                        && !trig_vec_vars.contains(v)
                })
                .filter_map(|v| Some((v, plane_bytes(v, nat_top.get(&v).copied())?)))
                .collect();
            for b in crate::region::blocks_of(cand) {
                let k = blocks.len();
                for (v, off, _) in b.offsets() {
                    var_block.insert(v, (k, off));
                }
                cb.push(k);
                blocks.push(b);
            }
        }
    }
    // The scalar outputs of a clocked unit that something reads (the variables its wrapper compares
    // before and after the call) go to contiguous blocks too: one snapshot and one vector compare per
    // 64 bytes instead of a copy, a spill and a compare per output (XiangShan mini-chisel6: units
    // with hundreds of byte registers). `CARC_NO_UNIT_BLOCKS=1` keeps the scalar wrappers;
    // `CARC_UNIT_BLOCK_MIN` (default 8) is the number of outputs from which a unit gets blocks.
    let mut unit_blocks: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    if region_on
        && wrap_any
        && std::env::var_os("CARC_NO_UNIT_BLOCKS").is_none()
        && !mgroups.is_empty()
    {
        let min: usize = std::env::var("CARC_UNIT_BLOCK_MIN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8usize)
            .max(2);
        for (_, gunits) in &mgroups {
            for u in gunits {
                let i = &insts[&u.inst];
                let ukey = (i.def.index(), u.unit.index());
                if unit_blocks.contains_key(&ukey) {
                    continue;
                }
                let Some((_, wr)) = fn_io.get(&ukey) else {
                    continue;
                };
                let mut seen = BTreeSet::new();
                let mut cand: Vec<(usize, u32)> = Vec::new();
                for (_, v, _, nba, _) in wr {
                    if *nba
                        || is_arr(*v)
                        || var_block.contains_key(v)
                        || slice_info.contains_key(v)
                        || marks_for(*v, None).is_empty()
                        || !seen.insert(*v)
                    {
                        continue;
                    }
                    // (the unit wrappers keep the per-variable compare of the split two-plane variables)
                    if crate::fast::qsplit_w(*v).is_none()
                        && let Some(n) = plane_bytes(*v, nat_top.get(v).copied())
                    {
                        cand.push((*v, n));
                    }
                }
                if cand.len() < min {
                    continue;
                }
                let mut ks = Vec::new();
                for b in crate::region::blocks_of(cand) {
                    let k = blocks.len();
                    for (v, off, _) in b.offsets() {
                        var_block.insert(v, (k, off));
                    }
                    ks.push(k);
                    blocks.push(b);
                }
                unit_blocks.insert(ukey, ks);
            }
        }
    }
    // ---- cluster fusion (`fuse.rs`): which unit bodies are inlined into their cluster function and
    // which variables become locals of it. `CARC_NO_FUSE=1` (generation time) keeps every unit a
    // call and every variable stored.
    let mut fuse_unit: HashMap<usize, crate::fuse::UnitBody> = HashMap::new();
    let mut fuse_locals: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); ncl];
    let mut fast_plans: Vec<Option<FastCl>> = (0..ncl).map(|_| None).collect();
    // the sets of X-present bits the clusters test, each with a counter of its set bits (`xcount`)
    let mut xs = XSets;
    if fuse_on {
        let fuse_ops: usize = std::env::var("CARC_FUSE_OPS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(120);
        let tdef = top_def.index();
        let fuse_max_bits: u32 = std::env::var("CARC_FUSE_MAX_BITS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(128);
        // the units whose text is inlined
        for (i, st) in dsteps.iter().enumerate() {
            let CombStep::Unit(u) = st else { continue };
            if u.inst != top {
                continue;
            }
            let key = (tdef, u.unit.index());
            let unit = &an.defs[top_def].units[u.unit];
            if unit.class == carc_analyze::UnitClass::Level
                || sys_units.contains(&key)
                || split_units.contains_key(&key)
            {
                continue;
            }
            let Some((text, n)) = unit_text.get(&key) else {
                continue;
            };
            if *n > fuse_ops {
                continue;
            }
            if let Some(b) = crate::fuse::unit_body(text, &format!("u{tdef}_{}", key.1), tdef) {
                fuse_unit.insert(i, b);
            }
        }
        // variables something other than comb units reads or writes, or storage observes
        let mut blocked: BTreeSet<usize> = BTreeSet::new();
        for set in [
            &dyn_refs,
            &dyn_writes,
            &dyn_writes_excl,
            &init_refs,
            &dyn_evt,
            &watch,
            &np_vars,
            &ipvars,
        ] {
            blocked.extend(set.iter().copied());
        }
        blocked.extend(lazy.keys().copied());
        blocked.extend(tg_bit.keys().copied());
        blocked.extend(om_idx.keys().copied());
        // a variable a class or package body (or another Definition) names by a hierarchical path is
        // read from storage the cluster function never writes: no local (t_class_nested_split_var; a
        // `class` task that reads `assign z = ..` printed the initial value)
        for (di, v) in carc_opt::deadstore::externally_referenced(d) {
            if di == top_def {
                blocked.insert(v.index());
            }
        }
        for cur in &trig_cur {
            // every `s.v<N>` the trigger expression names
            let mut rest = cur.as_str();
            while let Some(p) = rest.find("s.v") {
                rest = &rest[p + 3..];
                let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                if let Ok(v) = n.parse::<usize>() {
                    blocked.insert(v);
                }
            }
        }
        for (vid, var) in d.defs[top_def].vars.iter_enumerated() {
            if matches!(var.kind, carc_ir::VarKind::Port { .. }) || var.attrs.public {
                blocked.insert(vid.index());
            }
        }
        // every static unit that reads or writes a top variable
        let mut rd_units: HashMap<usize, BTreeSet<(usize, usize)>> = HashMap::new();
        let mut wr_units: HashMap<usize, BTreeSet<(usize, usize)>> = HashMap::new();
        for u in &statics {
            let key = (insts[&u.inst].def.index(), u.unit.index());
            let Some((rd, wr)) = fn_io.get(&key) else {
                continue;
            };
            let at = (u.inst.index(), u.unit.index());
            for (pre, v, o) in rd {
                if pre == "s" && *o == top_def && insts[&u.inst].path == "s" {
                    rd_units.entry(*v).or_default().insert(at);
                } else if *o == top_def {
                    // a child's path: not a top variable access of this kind, stay safe
                    blocked.insert(*v);
                }
            }
            for (pre, v, o, _, _) in wr {
                if pre == "s" && *o == top_def && insts[&u.inst].path == "s" {
                    wr_units.entry(*v).or_default().insert(at);
                } else if *o == top_def {
                    blocked.insert(*v);
                }
            }
        }
        // The dual units of cluster steps `lo..hi` when every step is one that a single guard can cover (a dual
        // unit whose fast body cannot leave for the four-state body, or a plain unit), with the unknown-plane tests
        // of the variables the cluster reads from outside: those an earlier unit assigns on every path are known
        // when its fast body ran, so a later unit's test of one is false.
        // Whether the steps `lo..hi` can run again from their start after some of them ran (a fast body that
        // leaves for its four-state body abandons the branch): a unit never reads, before writing it, a variable
        // that a later unit writes, and one that reads what it writes itself before writing it (a loop that
        // accumulates into a variable) is a unit that can run again by itself (`unit_redo_why`).
        let redoable = |lo: usize, hi: usize| -> bool {
            let var_set = |acc: &carc_analyze::access::AccessSet, def: carc_ir::DefId| {
                let da = &an.defs[def];
                acc.iter()
                    .filter_map(|a| match &da.slots.slots[a.slot].kind {
                        carc_analyze::slots::SlotKind::Var(v) => Some(v.index()),
                        _ => None,
                    })
                    .collect::<BTreeSet<usize>>()
            };
            let mut exposed: Vec<BTreeSet<usize>> = Vec::new();
            let mut writes: Vec<BTreeSet<usize>> = Vec::new();
            let mut own_ok: Vec<bool> = Vec::new();
            for st in dsteps.iter().take(hi).skip(lo) {
                let CombStep::Unit(u) = st else {
                    return false;
                };
                let unit = &an.defs[top_def].units[u.unit];
                let bid = match unit.origin {
                    UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                    UnitOrigin::Conn { body, .. } => body,
                };
                let body = &d.defs[top_def].bodies[bid];
                let first: BTreeSet<usize> = if matches!(
                    unit.class,
                    carc_analyze::UnitClass::Comb | carc_analyze::UnitClass::Latch
                ) {
                    body.written_first_vars()
                        .iter()
                        .map(|v| v.index())
                        .collect()
                } else {
                    BTreeSet::new()
                };
                exposed.push(
                    var_set(&unit.reads, top_def)
                        .difference(&first)
                        .copied()
                        .collect(),
                );
                writes.push(var_set(&unit.writes, top_def));
                own_ok.push(
                    unit.class == carc_analyze::UnitClass::Comb
                        && crate::fast::unit_redo_why(d, top_def, body, false).is_none(),
                );
            }
            let mut later: BTreeSet<usize> = BTreeSet::new();
            for j in (0..exposed.len()).rev() {
                let log = std::env::var_os("CARC_NATIVE_LOG").is_some();
                if let Some(v) = exposed[j].intersection(&later).next() {
                    if log {
                        eprintln!(
                            "carc-native: cluster step {} reads {} before a later step writes it",
                            lo + j,
                            d.defs[top_def].vars[carc_ir::VarId::new(*v)].name
                        );
                    }
                    return false;
                }
                if !own_ok[j]
                    && let Some(v) = exposed[j].intersection(&writes[j]).next()
                {
                    if log {
                        eprintln!(
                            "carc-native: cluster step {} reads {} before it writes it and cannot run again by itself",
                            lo + j,
                            d.defs[top_def].vars[carc_ir::VarId::new(*v)].name
                        );
                    }
                    return false;
                }
                later.extend(writes[j].iter().copied());
            }
            true
        };
        #[allow(clippy::type_complexity)]
        let dual_plan = |lo: usize,
                         hi: usize|
         -> Option<(Vec<usize>, Vec<(Option<usize>, String, bool)>, bool)> {
            if dual_info.is_empty() || std::env::var_os("CARC_NO_XCLUSTER").is_some() {
                return None;
            }
            let mut duals: Vec<usize> = Vec::new();
            let mut tests: Vec<(Option<usize>, String, bool)> = Vec::new();
            let mut defined_so_far: BTreeSet<usize> = BTreeSet::new();
            let mut any_bail = false;
            let log = std::env::var_os("CARC_NATIVE_LOG").is_some();
            for st in dsteps.iter().take(hi).skip(lo) {
                let CombStep::Unit(u) = st else {
                    if log {
                        eprintln!(
                            "carc-native: cluster steps {lo}..{hi} has no guarded fast branch: a step that is not a unit"
                        );
                    }
                    return None;
                };
                let key = (insts[&u.inst].def.index(), u.unit.index());
                if u.inst != top {
                    if log {
                        eprintln!(
                            "carc-native: cluster steps {lo}..{hi} has no guarded fast branch: unit u{}_{} of a child instance",
                            key.0, key.1
                        );
                    }
                    return None;
                }
                // A level-sensitive unit (`always @(mem[k])`) runs once per change of its event terms (LRM 9.4.2): its
                // wrapper compares the terms with the values of the last run and then runs its own dual body, so in the
                // fast branch it stays a call of the wrapper (the inlined `_f` body would run on every pass of the
                // cluster). It adds no test and defines nothing the later tests may skip. A unit whose body is a function
                // of its event terms alone (`carc_ir::runs_at_time0`: Verilator makes it combinational) gives the same
                // result on every pass, so it is inlined as before.
                // `CARC_NO_LEVEL_GUARD=1` (generation time) restores the unguarded fast branch for an A/B run.
                if level_guard.contains(&key) && std::env::var_os("CARC_NO_LEVEL_GUARD").is_none() {
                    // It still adds the X tests of what its body reads: the wrapper runs the unit's fast body, which writes
                    // the value planes only, so a pass with an unknown bit in a read variable must take the slow branch
                    // (LRM 9.2.2.2.2 turns `always @*` into such a unit; xspec_xchg)
                    if let Some(r) = dual_info.get(&key)
                        && (!r.bail || r.fbody.is_some())
                    {
                        for (v, t, isbit) in &r.tests {
                            if v.is_some_and(|v| defined_so_far.contains(&v)) {
                                continue;
                            }
                            if !tests.iter().any(|x| &x.1 == t) {
                                tests.push((*v, t.clone(), *isbit));
                            }
                        }
                    }
                    continue;
                }
                match dual_info.get(&key) {
                    Some(r) if !r.bail || r.fbody.is_some() => {
                        any_bail |= r.bail;
                        duals.push(key.1);
                        for (v, t, isbit) in &r.tests {
                            if v.is_some_and(|v| defined_so_far.contains(&v)) {
                                continue;
                            }
                            if !tests.iter().any(|x| &x.1 == t) {
                                tests.push((*v, t.clone(), *isbit));
                            }
                        }
                        let unit = &an.defs[top_def].units[u.unit];
                        let bid = match unit.origin {
                            UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                            UnitOrigin::Conn { body, .. } => body,
                        };
                        defined_so_far
                            .extend(crate::fuse::defined_vars(&d.defs[top_def].bodies[bid]));
                    }
                    // a unit with only a four-state body, or one that may leave its fast body
                    Some(_) => {
                        if log {
                            eprintln!(
                                "carc-native: cluster steps {lo}..{hi} has no guarded fast branch: unit u{}_{} may leave its fast body for the four-state body",
                                key.0, key.1
                            );
                        }
                        return None;
                    }
                    None if quad_units.contains(&key) => {
                        if log {
                            eprintln!(
                                "carc-native: cluster steps {lo}..{hi} has no guarded fast branch: unit u{}_{} has only a four-state body",
                                key.0, key.1
                            );
                        }
                        return None;
                    }
                    None => {}
                }
            }
            if any_bail && !redoable(lo, hi) {
                if log {
                    eprintln!(
                        "carc-native: cluster steps {lo}..{hi} has no guarded fast branch: a unit may leave its fast body and the steps cannot run again from their start"
                    );
                }
                return None;
            }
            (!duals.is_empty()).then_some((duals, tests, any_bail))
        };
        // ---- field-grain X guard (lane v9-xfield, default on, `CARC_NO_XFIELD=1` off): the guard of a cluster tests, for a
        // variable it only reads, the unknown plane over the bits its units read (constant part selects and struct fields of
        // the footprint's narrowed read sets) instead of the one X-present bit of the whole variable. LRM 6.8 / 11.4.12:
        // a result is X only when an operand bit it depends on is X or Z, so a reader of known bits of a variable whose
        // other bits are X has a known result. The test reads the plane itself, so it cannot say "known" when a read bit holds X
        // or Z, whatever the bitmap says; it says "maybe X" for the bits of every read range, never fewer.
        // The bits the units of steps `lo..hi` read or write of variable `v` (the narrowed read sets of the analysis, the
        // write intervals; a dynamic select gives the interval of its static prefix, a superset); `Err(why)` when a unit
        // reads it whole or the sets do not say, or a step is not a unit of the top instance.
        let xf_ranges = |lo: usize, hi: usize, v: usize| -> Result<Vec<(u64, u64)>, &'static str> {
            let mut ivs: Vec<(u64, u64)> = Vec::new();
            for st in dsteps.iter().take(hi).skip(lo) {
                let CombStep::Unit(u) = st else {
                    return Err("step is not a unit");
                };
                let inst = &insts[&u.inst];
                if inst.def != top_def {
                    return Err("child instance");
                }
                let da = &an.defs[inst.def];
                let un = &da.units[u.unit];
                let of_var = |set: &carc_analyze::AccessSet| -> Vec<(u64, u64)> {
                    set.iter()
                        .filter(|a| {
                            matches!(&da.slots.slots[a.slot].kind,
                                carc_analyze::slots::SlotKind::Var(vv) if vv.index() == v)
                        })
                        .map(|a| (a.lo, a.hi))
                        .collect()
                };
                ivs.extend(of_var(&un.writes));
                match unit_reads_of(da, un, v, &cfwd) {
                    UnitReads::None => continue,
                    UnitReads::Whole => return Err("reads the whole variable"),
                    UnitReads::Ranges(r) => ivs.extend(r.into_iter().map(|(a, b, _)| (a, b))),
                }
            }
            if ivs.is_empty() {
                Err("no access")
            } else {
                Ok(ivs)
            }
        };
        // Where a refinement pays (lane v9-xfgate): the bits of each variable some unit of the design ever writes. A bit nobody
        // writes keeps its initial X for ever, so a variable with such a bit outside the ranges of a cluster has its bitmap bit
        // set for the whole run while the cluster's own bits are known: the narrowed test then sends the cluster down the
        // fast branch every time and the whole variable's bit would send it down the slow one every time. A variable whose bits
        // are all written is X only where a writer's result is, and then the narrowed test only turns the one data-dependent
        // branch of the guard into two (EH1 hiperf: 2 435 guarded clusters, branch misses 37 -> 73 M, cycles +6 %).
        // `CARC_XFIELD_ALL=1` (generation time) refines every variable as v9-xfield did.
        let xf_written: HashMap<usize, Vec<(u64, u64)>> = {
            let mut m: HashMap<usize, Vec<(u64, u64)>> = HashMap::new();
            let da = &an.defs[top_def];
            for un in da.units.iter() {
                for set in [&un.writes, &un.writes_nba] {
                    for a in set.iter() {
                        if let carc_analyze::slots::SlotKind::Var(vv) = &da.slots.slots[a.slot].kind
                        {
                            m.entry(vv.index()).or_default().push((a.lo, a.hi));
                        }
                    }
                }
            }
            m
        };
        // `CARC_XCDEP=<file>` (generation time, measurement only; lane v9-bpx): the variable-level dependence graph of the top
        // definition, one line per unit: `U <unit> <nba> W <var>:<lo>-<hi>,.. R <var>,..` (reads: the narrowed set when known),
        // plus `V <var> <width> <name>` for every variable with an X-present bit.
        if let Some(path) = std::env::var_os("CARC_XCDEP") {
            use std::fmt::Write as _;
            let mut o = String::new();
            let da = &an.defs[top_def];
            let vname = |s: &carc_analyze::AccessSet| -> Vec<(usize, u64, u64)> {
                s.iter()
                    .filter_map(|a| match &da.slots.slots[a.slot].kind {
                        carc_analyze::slots::SlotKind::Var(vv) => Some((vv.index(), a.lo, a.hi)),
                        _ => None,
                    })
                    .collect()
            };
            for (i, un) in da.units.iter().enumerate() {
                let w = vname(&un.writes);
                if w.is_empty() {
                    continue;
                }
                let nba = u8::from(!un.writes_nba.iter().next().is_none());
                let r = vname(un.reads_narrow.as_ref().unwrap_or(&un.reads));
                let _ = write!(o, "U {i} {nba} W ");
                for (v, a, b) in &w {
                    let _ = write!(o, "{v}:{a}-{b},");
                }
                let _ = write!(o, " R ");
                let mut seen = BTreeSet::new();
                for (v, _, _) in &r {
                    if seen.insert(*v) {
                        let _ = write!(o, "{v},");
                    }
                }
                o.push('\n');
            }
            for (i, vr) in d.defs[top_def].vars.iter().enumerate() {
                let qw = crate::fast::qsplit_w(i).unwrap_or(0);
                let _ = writeln!(o, "V {i} {qw} {}", vr.name);
            }
            let _ = std::fs::write(path, o);
        }
        let xf_all = std::env::var_os("CARC_XFIELD_ALL").is_some()
            || std::env::var_os("CARC_XFALL_CL").is_some();
        // Does some bit of `v` outside `ivs` stay unwritten by every unit (so its X never goes away)?
        let xf_pays = |v: usize, ivs: &[(u64, u64)]| -> bool {
            if xf_all {
                return true;
            }
            let Some(qw) = crate::fast::qsplit_w(v).map(u64::from) else {
                return true;
            };
            let words = qw.div_ceil(64) as usize;
            let mut seen = vec![0u64; words];
            let mut mark = |a: u64, b: u64| {
                for bit in a..b.min(qw) {
                    seen[(bit / 64) as usize] |= 1u64 << (bit % 64);
                }
            };
            for &(a, b) in ivs {
                mark(a, b);
            }
            for &(a, b) in xf_written.get(&v).map(Vec::as_slice).unwrap_or(&[]) {
                mark(a, b);
            }
            let covered: u64 = seen.iter().map(|l| u64::from(l.count_ones())).sum();
            // a variable few units read in part (the cap): the refinement costs a few guards and X in the unread bits is likely
            // to be a field of a bus assembled from separately driven parts (lane v9-xfgate2)
            covered < qw || xf_extra_ok(v, qw)
        };
        // The `u64` test of the unknown plane of `v` over `ivs`; `None` when the ranges cover the whole variable.
        let xf_test = |v: usize, ivs: &[(u64, u64)]| -> Option<String> {
            let qw = u64::from(crate::fast::qsplit_w(v)?);
            let mut limbs = vec![0u64; qw.div_ceil(64) as usize];
            for &(a, b) in ivs {
                for bit in a..b.min(qw) {
                    limbs[(bit / 64) as usize] |= 1u64 << (bit % 64);
                }
            }
            let covered: u64 = limbs.iter().map(|l| u64::from(l.count_ones())).sum();
            if covered >= qw || covered == 0 {
                return None;
            }
            // (`CARC_XFIELD_UNSAFE=lowbit`, UNSOUND, for the reducer that proves the test matters: only the lowest read bit is tested)
            if std::env::var("CARC_XFIELD_UNSAFE").is_ok_and(|x| x == "lowbit") {
                let first = limbs.iter().position(|l| *l != 0)?;
                let low = limbs[first] & limbs[first].wrapping_neg();
                limbs.iter_mut().for_each(|l| *l = 0);
                limbs[first] = low;
            }
            Some(if qw <= u64::from(crate::fast::MAX_QUAD) {
                format!("((s.qx{v} as u64) & {:#x}u64)", limbs[0])
            } else {
                let terms: Vec<String> = limbs
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| **m != 0)
                    .map(|(i, m)| format!("(s.qx{v}[{i}] & {m:#x}u64)"))
                    .collect();
                format!("({})", terms.join(" | "))
            })
        };
        let mut stats = [0usize; 12];
        let mut part_ios: HashMap<(usize, usize), Option<crate::fuse::PartIo>> = HashMap::new();
        let mut defined: HashMap<usize, BTreeSet<usize>> = HashMap::new();
        let mut cand_all: BTreeSet<usize> = BTreeSet::new();
        // The logical width of a candidate local: the plane of a split two-plane variable, else the field.
        let local_w = |v: usize| -> Option<u32> {
            crate::fast::qsplit_w(v).or_else(|| nat_top.get(&v).copied())
        };
        // The variables of cluster `c` that become locals of its function when the unit bodies that `inlined`
        // names (`inlined(step, None)`: the step is one; `inlined(step, Some(v))`: and it names variable `v`)
        // are inlined into it: written by one inlined unit, read only by inlined units at or after it.
        let mut pick = |c: usize,
                        inlined: &dyn Fn(usize, Option<usize>) -> bool,
                        stats: &mut [usize; 12],
                        cand_all: &mut BTreeSet<usize>|
         -> BTreeSet<usize> {
            let lo = cl_start[c];
            let hi = cl_start[c + 1];
            // step position of each inlined unit of the cluster
            let mut pos: HashMap<(usize, usize), usize> = HashMap::new();
            #[allow(clippy::needless_range_loop)]
            for i in lo..hi {
                if inlined(i, None)
                    && let CombStep::Unit(u) = dsteps[i]
                {
                    pos.insert((u.inst.index(), u.unit.index()), i);
                }
            }
            let mut cand: BTreeSet<usize> = BTreeSet::new();
            #[allow(clippy::needless_range_loop)]
            for i in lo..hi {
                let CombStep::Unit(u) = dsteps[i] else {
                    continue;
                };
                if !inlined(i, None) {
                    continue;
                }
                let key = (u.inst.index(), u.unit.index());
                let dv = defined.entry(key.1).or_insert_with(|| {
                    let unit = &an.defs[top_def].units[u.unit];
                    let bid = match unit.origin {
                        UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                        UnitOrigin::Conn { body, .. } => body,
                    };
                    crate::fuse::defined_vars(&d.defs[top_def].bodies[bid])
                });
                for v in dv.iter() {
                    cand.insert(*v);
                }
                stats[0] += 1;
            }
            cand_all.extend(cand.iter().copied());
            let mut locals: BTreeSet<usize> = BTreeSet::new();
            for v in cand {
                stats[1] += 1;
                if blocked.contains(&v)
                    || local_w(v).is_none_or(|w| w > fuse_max_bits)
                    || is_arr(v)
                    || lazy.contains_key(&v)
                {
                    stats[5] += 1;
                    continue;
                }
                if !marks_for(v, Some(c)).is_empty() {
                    stats[6] += 1;
                    continue;
                }
                let (Some(ws), rs) = (wr_units.get(&v), rd_units.get(&v)) else {
                    continue;
                };
                // one writer, an inlined unit of this cluster that names the variable itself
                if ws.len() != 1 {
                    stats[7] += 1;
                    continue;
                }
                let w = *ws.iter().next().expect("one writer");
                let Some(&wp) = pos.get(&w) else { continue };
                if !inlined(wp, Some(v)) {
                    continue;
                }
                stats[2] += 1;
                // every reader: an inlined unit of this cluster at or after the writer
                let ok = rs.is_none_or(|rs| {
                    rs.iter().all(|r| {
                        pos.get(r)
                            .is_some_and(|&rp| rp >= wp && inlined(rp, Some(v)))
                    })
                });
                if ok {
                    locals.insert(v);
                    stats[3] += 1;
                } else {
                    stats[8] += 1;
                }
            }
            // Coverage locals: a variable the cluster assembles from constant-position part writes
            // (the bit selects of a bit-blasted `assign x[i] = ..`, an `|` reduction of selected bits)
            // and only reads after the last bit is written holds nothing of its previous value either.
            // Every writer and reader is an inlined unit of this cluster, every writer a straight-line
            // body `fuse::part_io` follows, every reader after the unit that completes the coverage.
            // `CARC_NO_COVER_LOCALS=1` (generation time) turns it off.
            if std::env::var_os("CARC_NO_COVER_LOCALS").is_none() {
                #[derive(Default)]
                struct Cov {
                    mask: u128,
                    full_at: Option<usize>,
                    bad: bool,
                }
                let mut cov: BTreeMap<usize, Cov> = BTreeMap::new();
                let full = |w: u32| {
                    if w >= 128 {
                        u128::MAX
                    } else {
                        (1u128 << w) - 1
                    }
                };
                #[allow(clippy::needless_range_loop)]
                for i in lo..hi {
                    let CombStep::Unit(u) = dsteps[i] else {
                        continue;
                    };
                    if !inlined(i, None) {
                        continue;
                    }
                    let key = (u.inst.index(), u.unit.index());
                    let info = part_ios.entry(key).or_insert_with(|| {
                        let unit = &an.defs[top_def].units[u.unit];
                        let bid = match unit.origin {
                            UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                            UnitOrigin::Conn { body, .. } => body,
                        };
                        crate::fuse::part_io(&d.defs[top_def].bodies[bid], &|x| {
                            matches!(
                                d.types.get(d.defs[top_def].vars[carc_ir::VarId::new(x)].ty),
                                carc_ir::Type::Bits { view: None, .. }
                            )
                        })
                    });
                    let Some(io) = info else { continue };
                    for &x in &io.reads {
                        let e = cov.entry(x).or_default();
                        if e.full_at.is_none() {
                            e.bad = true;
                        }
                    }
                    for &x in &io.whole {
                        let e = cov.entry(x).or_default();
                        if io.reads.contains(&x) {
                            e.bad = true;
                        }
                        e.full_at.get_or_insert(i);
                    }
                    for &(x, lsb, w) in &io.ranges {
                        let Some(xw) = local_w(x) else {
                            cov.entry(x).or_default().bad = true;
                            continue;
                        };
                        let e = cov.entry(x).or_default();
                        if io.reads.contains(&x) {
                            e.bad = true;
                        }
                        if lsb < xw {
                            let m = full(w.min(xw - lsb)) << lsb;
                            e.mask |= m;
                        }
                        if e.mask == full(xw) {
                            e.full_at.get_or_insert(i);
                        }
                    }
                    for &x in &io.other {
                        cov.entry(x).or_default().bad = true;
                    }
                }
                for (x, e) in cov {
                    let Some(fa) = e.full_at else { continue };
                    if e.bad || locals.contains(&x) {
                        continue;
                    }
                    if blocked.contains(&x)
                        || local_w(x).is_none_or(|w| w > fuse_max_bits)
                        || is_arr(x)
                        || lazy.contains_key(&x)
                        || !marks_for(x, Some(c)).is_empty()
                    {
                        continue;
                    }
                    let (Some(ws), rs) = (wr_units.get(&x), rd_units.get(&x)) else {
                        continue;
                    };
                    // every writer: an analysed unit of this cluster that names the variable
                    let wok = ws.iter().all(|w| {
                        pos.get(w).is_some_and(|&wp| {
                            inlined(wp, Some(x)) && part_ios.get(w).is_some_and(Option::is_some)
                        })
                    });
                    // every reader: an inlined unit of this cluster after the covering unit
                    let rok = rs.is_none_or(|rs| {
                        rs.iter().all(|r| {
                            pos.get(r)
                                .is_some_and(|&rp| rp > fa && inlined(rp, Some(x)))
                        })
                    });
                    if wok && rok {
                        locals.insert(x);
                        stats[9] += 1;
                    }
                }
            }
            locals
        };
        // The guarded fast branch of each cluster of dual units (`FastCl`): the fast bodies inlined with their own
        // locals, run after one guard.
        let fast_off = std::env::var_os("CARC_NO_XFUSE").is_some();
        let mut defined_f: HashMap<usize, BTreeSet<usize>> = HashMap::new();
        let mut part_f: HashMap<usize, Option<crate::fuse::PartIo>> = HashMap::new();
        let cover_on = std::env::var_os("CARC_NO_XCOVER").is_none();
        for c in 0..ncl {
            let (lo, hi) = (cl_start[c], cl_start[c + 1]);
            fuse_locals[c] = pick(
                c,
                &|i, v| {
                    fuse_unit
                        .get(&i)
                        .is_some_and(|b| v.is_none_or(|v| b.vars.contains(&v)))
                },
                &mut stats,
                &mut cand_all,
            );
            if fast_off {
                continue;
            }
            let Some((duals, mut tests, any_bail)) = dual_plan(lo, hi) else {
                continue;
            };
            // the fast bodies that are inlined: a plain function of the state, not too long
            let mut fb: HashMap<usize, &crate::fuse::UnitBody> = HashMap::new();
            let mut dset_all: BTreeSet<usize> = BTreeSet::new();
            let mut cov_masks: BTreeMap<usize, u128> = BTreeMap::new();
            let mut marks: BTreeSet<usize> = BTreeSet::new();
            #[allow(clippy::needless_range_loop)]
            for i in lo..hi {
                let CombStep::Unit(u) = dsteps[i] else {
                    continue;
                };
                let key = (insts[&u.inst].def.index(), u.unit.index());
                // a level-sensitive unit is called through its guarded wrapper (see `dual_plan`); an `always @*` one keeps its
                // gated fast body as a call (fused text would lose the gate)
                if (level_guard.contains(&key) && std::env::var_os("CARC_NO_LEVEL_GUARD").is_none())
                    || star_fast.contains(&key)
                {
                    continue;
                }
                let Some(b) = dual_info.get(&key).and_then(|r| r.fbody.as_ref()) else {
                    continue;
                };
                if unit_text.get(&key).is_none_or(|(_, n)| *n > fuse_ops) {
                    continue;
                }
                fb.insert(i, b);
                marks.extend(crate::fast::xmarked(&b.text));
                let dv = defined_f.entry(key.1).or_insert_with(|| {
                    let unit = &an.defs[top_def].units[u.unit];
                    let bid = match unit.origin {
                        UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                        UnitOrigin::Conn { body, .. } => body,
                    };
                    crate::fuse::defined_vars(&d.defs[top_def].bodies[bid])
                });
                dset_all.extend(dv.iter().copied());
                // Partial stores that together cover every bit of a variable (constant positions, straight-line bodies
                // of this cluster's fast branch) store it whole: the epilogue clears its unknown plane, so the
                // per-store X-clear checks go (`CARC_NO_XCOVER=1`, generation time, keeps them). A read of the
                // variable before it is covered is tested by the guard, the same as for a whole store.
                if cover_on {
                    let io = part_f.entry(key.1).or_insert_with(|| {
                        let unit = &an.defs[top_def].units[u.unit];
                        let bid = match unit.origin {
                            UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                            UnitOrigin::Conn { body, .. } => body,
                        };
                        crate::fuse::part_io(&d.defs[top_def].bodies[bid], &|x| {
                            matches!(
                                d.types.get(d.defs[top_def].vars[carc_ir::VarId::new(x)].ty),
                                carc_ir::Type::Bits { view: None, .. }
                            )
                        })
                    });
                    if let Some(io) = io {
                        for &(x, lsb, w) in &io.ranges {
                            let Some(xw) = crate::fast::qsplit_w(x) else {
                                continue;
                            };
                            if lsb >= xw || xw > 128 || io.other.contains(&x) {
                                continue;
                            }
                            let w = w.min(xw - lsb);
                            let m = if w >= 128 {
                                u128::MAX
                            } else {
                                (1u128 << w) - 1
                            };
                            *cov_masks.entry(x).or_default() |= m << lsb;
                        }
                    }
                }
            }
            for (x, m) in &cov_masks {
                let xw = crate::fast::qsplit_w(*x).unwrap_or(0);
                let full = if xw >= 128 {
                    u128::MAX
                } else {
                    (1u128 << xw) - 1
                };
                if *m == full {
                    dset_all.insert(*x);
                }
            }
            let mut dset: BTreeSet<usize> = dset_all.intersection(&marks).copied().collect();
            let mut locals = pick(
                c,
                &|i, v| {
                    fuse_unit
                        .get(&i)
                        .map(|b| &b.vars)
                        .or_else(|| fb.get(&i).map(|b| &b.vars))
                        .is_some_and(|vs| v.is_none_or(|v| vs.contains(&v)))
                },
                &mut [0usize; 12],
                &mut BTreeSet::new(),
            );
            // Clean outputs (lane v8-xtwin): the variables whose store checks are left (stored in part, in a loop or on
            // some paths only) join the guard instead: when the bitmap bits of the inputs AND of these outputs are
            // all clear, every store of the branch stores known bits into a plane that is zero, so the branch is
            // the two-state text with no check at all. An output that holds X sends the cluster to the guarded slow
            // sequence (per-unit tests, the per-unit `_f` bodies keep their checks), which clears it as it stores.
            // `CARC_NO_XCLEAN=1` (generation time) keeps the checks.
            let mut clean: BTreeSet<usize> = BTreeSet::new();
            if std::env::var_os("CARC_NO_XCLEAN").is_none() {
                for v in &marks {
                    if !dset.contains(v)
                        && !locals.contains(v)
                        && crate::fast::xb_byte_mask(*v).is_some()
                        && let Some(t) = crate::fast::xb_test("s", *v)
                    {
                        clean.insert(*v);
                        // `CARC_XCLEAN_UNSAFE=noguard` (generation time, UNSOUND, for the test that proves the reducer sees
                        // the defect): the checks are cut but the outputs do not join the guard
                        if std::env::var("CARC_XCLEAN_UNSAFE").is_ok_and(|x| x == "noguard") {
                            continue;
                        }
                        if !tests.iter().any(|(tv, _, _)| *tv == Some(*v)) {
                            tests.push((Some(*v), t, true));
                        }
                    }
                }
            }
            let mut xf: Option<(BTreeMap<usize, u8>, String)> = None;
            // field-grain guard (see `xf_ranges`): an input of the cluster, or a clean output it stores in part: the plane is
            // tested over the bits the steps read or write. A store of known bits into a plane that is zero over the stored bits
            // leaves the whole plane as it was, so a clean output needs no more than that (the bits it does not touch may stay X).
            // The narrowed tests run only when a bitmap bit of a variable the guard names is set (`FastCl::xf`): while none is
            // (the common case) the guard costs the one counter load, as before, and not a plane load per variable.
            if std::env::var_os("CARC_NO_XFIELD").is_none() {
                let mut refined: Vec<usize> = Vec::new();
                let mut gate: BTreeMap<usize, u8> = BTreeMap::new();
                let mut planes: Vec<String> = Vec::new();
                for (n, t) in tests.iter().enumerate() {
                    let xlog = std::env::var("CARC_XFIELD_LOG").is_ok_and(|x| x == "2");
                    let (Some(v), isb) = (t.0, t.2) else {
                        continue;
                    };
                    if !isb {
                        if xlog {
                            eprintln!(
                                "XFWHY {c} {v} not a bit test: {}",
                                t.1.chars().take(60).collect::<String>()
                            );
                        }
                        continue;
                    }
                    if (marks.contains(&v) && !clean.contains(&v))
                        || dset_all.contains(&v)
                        || locals.contains(&v)
                        || crate::fast::xb_test("s", v).as_ref() != Some(&t.1)
                    {
                        if xlog {
                            eprintln!(
                                "XFWHY {c} {v} excluded clean={} marks={} dset={} locals={} nobit={}",
                                clean.contains(&v),
                                marks.contains(&v),
                                dset_all.contains(&v),
                                locals.contains(&v),
                                crate::fast::xb_test("s", v).as_ref() != Some(&t.1)
                            );
                        }
                        continue;
                    }
                    let Some((byte, mask)) = crate::fast::xb_byte_mask(v) else {
                        continue;
                    };
                    let rg = xf_ranges(lo, hi, v);
                    if xlog && let Err(why) = &rg {
                        eprintln!("XFWHY {c} {v} ranges: {why}");
                    }
                    if std::env::var_os("CARC_XFG_LOG").is_some()
                        && let Ok(ivs) = &rg
                        && let Some(qw) = crate::fast::qsplit_w(v)
                    {
                        let f = xf_features(v, u64::from(qw), ivs);
                        eprintln!(
                            "XFG CL c{c} v{v} {} qw={qw} rb={} nr={} unw={} nw={} whole={} touch={} unex={} inex={} indep={} nrd={} pays={}",
                            d.defs[top_def].vars[carc_ir::VarId::new(v)].name,
                            f.rb,
                            ivs.len(),
                            f.unw,
                            f.nw,
                            f.whole_ex,
                            f.touch,
                            f.unex,
                            f.inex,
                            f.indep,
                            xf_partial_readers(v, u64::from(qw)),
                            xf_pays(v, ivs)
                        );
                    }
                    if let Some(new) = rg
                        .ok()
                        .filter(|ivs| xf_pays(v, ivs))
                        .and_then(|ivs| xf_test(v, &ivs))
                    {
                        if xlog {
                            eprintln!(
                                "XFREF {c} {v} w={} {new}",
                                crate::fast::qsplit_w(v).unwrap_or(0)
                            );
                        }
                        *gate.entry(byte).or_default() |= mask;
                        planes.push(new);
                        refined.push(n);
                    }
                }
                if !refined.is_empty() {
                    for &n in &refined {
                        tests[n].1 = "0u64".to_string();
                        tests[n].2 = false;
                    }
                    if std::env::var_os("CARC_XFIELD_LOG").is_some() {
                        eprintln!(
                            "XFIELD cluster {c}: {} of {} bit tests narrowed",
                            refined.len(),
                            tests.iter().filter(|t| t.2).count() + refined.len()
                        );
                    }
                    xf = Some((gate, planes.join(" | ")));
                }
            }
            let mut strip_set = dset.clone();
            strip_set.extend(clean.iter().copied());
            // a body that leaves for its four-state body abandons the whole branch instead (`bail`)
            let mut fused: HashMap<usize, String> = HashMap::new();
            for (i, b) in &fb {
                let CombStep::Unit(u) = dsteps[*i] else {
                    continue;
                };
                let name = format!("u{}_{}", insts[&u.inst].def.index(), u.unit.index());
                let _ = name;
                fused.insert(*i, crate::fast::strip_xmarks(&b.text, &strip_set));
            }
            if any_bail
                && (lo..hi).any(|i| {
                    !fused.contains_key(&i)
                        && matches!(dsteps[i], CombStep::Unit(u)
                            if dual_info.get(&(insts[&u.inst].def.index(), u.unit.index())).is_some_and(|r| r.bail))
                })
            {
                // a bail unit that cannot be inlined would leave for its four-state body inside the branch
                if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                    eprintln!("carc-native: cluster steps {lo}..{hi} has no guarded fast branch: a unit that may leave its fast body is not inlined");
                }
                continue;
            }
            // a local that still names its unknown plane keeps its state (cannot happen once the checks are
            // cut; the guard against a text that mentions `s.qx<N>` outside a mark)
            locals.retain(|v| {
                let pat = format!("s.qx{v}");
                !fused.values().any(|t| {
                    t.match_indices(&pat).any(|(p, _)| {
                        !t.as_bytes()
                            .get(p + pat.len())
                            .is_some_and(u8::is_ascii_digit)
                    })
                })
            });
            dset.retain(|v| {
                fb.values()
                    .any(|b| crate::fast::xmarked(&b.text).contains(v))
            });
            let epi: BTreeSet<usize> = dset.difference(&locals).copied().collect();
            fast_plans[c] = Some(FastCl {
                tests,
                duals,
                fused,
                locals,
                epi,
                clean: if std::env::var("CARC_XCLEAN_UNSAFE").is_ok_and(|x| x == "noguard") {
                    BTreeSet::new()
                } else {
                    clean
                },
                bail: any_bail,
                xf,
            });
        }
        // ---- writer-set unit marks (`UmPlan`): OFF unless `CARC_UMARK=1` (measured: no profile-free choice of the clusters
        // pays, docs/spikes/v9-xram.md); `CARC_NO_UMARK=1` wins over it, `CARC_UMARK_MIN=<bytes>` is the smallest four-state
        // body, `CARC_UMARK_DEPTH`/`CARC_UMARK_WIDE`/`CARC_UMARK_ONLY` choose the clusters, `CARC_UMARK_LOG=1` prints the
        // verdict per step ----
        if std::env::var_os("CARC_UMARK").is_some()
            && std::env::var_os("CARC_NO_UMARK").is_none()
            && std::env::var_os("CARC_PROF_STEP").is_none()
            && std::env::var_os("CARC_PROF_WAKE").is_none()
            && lm_bit.is_empty()
        {
            let umin: usize = std::env::var("CARC_UMARK_MIN")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let ulog = std::env::var_os("CARC_UMARK_LOG").is_some();
            // the bit ranges every static unit may write of each top variable
            type WRanges = HashMap<usize, Vec<((usize, usize), Vec<(u64, u64)>)>>;
            let mut wranges: WRanges = HashMap::new();
            for u in &statics {
                if insts[&u.inst].def != top_def || insts[&u.inst].path != "s" {
                    continue;
                }
                let da = &an.defs[top_def];
                let mut by: BTreeMap<usize, Vec<(u64, u64)>> = BTreeMap::new();
                for a in da.units[u.unit].writes.iter() {
                    if let carc_analyze::slots::SlotKind::Var(v) = &da.slots.slots[a.slot].kind {
                        by.entry(v.index()).or_default().push((a.lo, a.hi));
                    }
                }
                for (v, r) in by {
                    wranges
                        .entry(v)
                        .or_default()
                        .push(((u.inst.index(), u.unit.index()), r));
                }
            }
            // the bits of `v` that no other unit may write (a unit that writes only its own bits of a variable can be
            // skipped without the others noticing)
            let exclusive = |at: (usize, usize), v: usize| -> bool {
                let Some(ws) = wranges.get(&v) else {
                    return false;
                };
                let Some((_, mine)) = ws.iter().find(|(k, _)| *k == at) else {
                    return false;
                };
                ws.iter().filter(|(k, _)| *k != at).all(|(_, o)| {
                    o.iter()
                        .all(|(a, b)| mine.iter().all(|(x, y)| b <= x || y <= a))
                })
            };
            // the comb steps by their distance (in steps) from the outputs of clocked units that read an array (RAM macros)
            let max_depth: usize = std::env::var("CARC_UMARK_DEPTH")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(10);
            let mut depth: HashMap<usize, usize> = HashMap::new();
            {
                let mut seeds: BTreeSet<usize> = BTreeSet::new();
                for u in &statics {
                    if insts[&u.inst].def != top_def || insts[&u.inst].path != "s" {
                        continue;
                    }
                    let key = (top_def.index(), u.unit.index());
                    if let Some((rd, wr)) = fn_io.get(&key)
                        && rd
                            .iter()
                            .any(|(pre, v, o)| pre == "s" && *o == top_def && is_arr(*v))
                    {
                        seeds.extend(
                            wr.iter()
                                .filter(|(pre, v, o, _, _)| {
                                    pre == "s" && *o == top_def && !is_arr(*v)
                                })
                                .map(|(_, v, ..)| *v),
                        );
                    }
                }
                let mut frontier: Vec<usize> = Vec::new();
                for v in &seeds {
                    for &r in dirty_readers
                        .as_ref()
                        .and_then(|m| m.get(v))
                        .into_iter()
                        .flatten()
                    {
                        if depth.insert(r, 1).is_none() {
                            frontier.push(r);
                        }
                    }
                }
                let mut dd = 1usize;
                while !frontier.is_empty() {
                    dd += 1;
                    let mut next = Vec::new();
                    for i in frontier {
                        for v in ios[i].1.iter().filter_map(|x| var_of(x)) {
                            for &r in dirty_readers
                                .as_ref()
                                .and_then(|m| m.get(&v))
                                .into_iter()
                                .flatten()
                            {
                                if let std::collections::hash_map::Entry::Vacant(e) = depth.entry(r)
                                {
                                    e.insert(dd);
                                    next.push(r);
                                }
                            }
                        }
                    }
                    frontier = next;
                }
                if ulog {
                    eprintln!(
                        "UMSEEDS {} variables, {} steps reached",
                        seeds.len(),
                        depth.len()
                    );
                }
            }
            let mut plan = UmPlan::default();
            let mut next_bit = 0usize;
            let (mut n_clusters, mut n_steps) = (0usize, 0usize);
            for c in 0..ncl {
                let Some(fp) = fast_plans[c].as_ref() else {
                    continue;
                };
                if fp.tests.is_empty() {
                    continue;
                }
                // only the clusters within `max_depth` comb steps of an array-reading clocked unit's outputs (the memory
                // read cones: their X comes from words nothing wrote, and the known inputs change every cycle)
                let dmin = (cl_start[c]..cl_start[c + 1])
                    .filter_map(|i| depth.get(&i).copied())
                    .min();
                // `CARC_UMARK_WIDE=1`: instead of the depth, the cluster must touch a variable wider than 128 bits (its
                // four-state bodies are limb loops: a skipped run saves the most there); `=2`: both
                let wide_mode: u32 = std::env::var("CARC_UMARK_WIDE")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0);
                let touches_wide = (cl_start[c]..cl_start[c + 1]).any(|i| {
                    ios[i]
                        .0
                        .iter()
                        .chain(ios[i].1.iter())
                        .filter_map(|x| var_of(x))
                        .any(|v| {
                            crate::fast::qsplit_w(v)
                                .or_else(|| nat_top.get(&v).copied())
                                .unwrap_or(0)
                                > 128
                        })
                });
                let by_depth = dmin.is_some_and(|d| d <= max_depth);
                let take = match wide_mode {
                    1 => touches_wide,
                    2 => touches_wide && by_depth,
                    _ => by_depth,
                };
                if !take {
                    continue;
                }
                // `CARC_UMARK_ONLY=<c1,c2,..>` (generation time, measurement only): only these clusters get unit marks
                if let Ok(sel) = std::env::var("CARC_UMARK_ONLY")
                    && !sel.split(',').any(|x| x.trim().parse() == Ok(c))
                {
                    continue;
                }
                let (lo, hi) = (cl_start[c], cl_start[c + 1]);
                if ulog {
                    // features of the cluster for the selection rule: four-state body bytes, the widest input, the
                    // number of guard tests and of wide (more than 128 bit) inputs
                    let mut slen = 0usize;
                    let mut slen_max = 0usize;
                    #[allow(clippy::needless_range_loop)]
                    for i in lo..hi {
                        if let CombStep::Unit(u) = dsteps[i]
                            && let Some(r) =
                                dual_info.get(&(insts[&u.inst].def.index(), u.unit.index()))
                        {
                            slen += r.slen;
                            slen_max = slen_max.max(r.slen);
                        }
                    }
                    let ins: BTreeSet<usize> = (lo..hi)
                        .flat_map(|i| ios[i].0.iter().filter_map(|x| var_of(x)))
                        .collect();
                    let wmax = ins
                        .iter()
                        .map(|v| {
                            crate::fast::qsplit_w(*v)
                                .or_else(|| nat_top.get(v).copied())
                                .unwrap_or(0)
                        })
                        .max()
                        .unwrap_or(0);
                    let nwide = ins
                        .iter()
                        .filter(|v| {
                            crate::fast::qsplit_w(**v)
                                .or_else(|| nat_top.get(*v).copied())
                                .unwrap_or(0)
                                > 128
                        })
                        .count();
                    let dmin = (lo..hi)
                        .filter_map(|i| depth.get(&i).copied())
                        .min()
                        .unwrap_or(0);
                    eprintln!(
                        "UMFEAT cluster {c} slen {slen} slen_max {slen_max} wmax {wmax} nwide {nwide} tests {} depth {dmin}",
                        fp.tests.len()
                    );
                }
                let wvars: Vec<BTreeSet<usize>> = (lo..hi)
                    .map(|i| ios[i].1.iter().filter_map(|x| var_of(x)).collect())
                    .collect();
                let rvars: Vec<BTreeSet<usize>> = (lo..hi)
                    .map(|i| ios[i].0.iter().filter_map(|x| var_of(x)).collect())
                    .collect();
                // loop arrays, array outputs and backward edges (the cluster runs again after itself): not here
                let written: BTreeSet<usize> = wvars.iter().flatten().copied().collect();
                let back = written.iter().any(|v| {
                    loop_arr.contains_key(v)
                        || is_arr(*v)
                        || dirty_readers
                            .as_ref()
                            .and_then(|r| r.get(v))
                            .is_some_and(|rs| {
                                let lw = (lo..hi).rev().find(|i| wvars[i - lo].contains(v));
                                lw.is_some_and(|lw| {
                                    rs.iter().any(|r| (lo..hi).contains(r) && *r < lw)
                                })
                            })
                });
                if back {
                    if ulog {
                        eprintln!("UMARK cluster {c} no: array or backward edge");
                    }
                    continue;
                }
                let mut ok = vec![false; hi - lo];
                #[allow(clippy::needless_range_loop)]
                for i in lo..hi {
                    let why = (|| -> Result<(), String> {
                        let CombStep::Unit(u) = dsteps[i] else {
                            return Err("not a unit".into());
                        };
                        if u.inst != top {
                            return Err("child instance".into());
                        }
                        let key = (insts[&u.inst].def.index(), u.unit.index());
                        let Some(r) = dual_info.get(&key) else {
                            return Err("not a dual unit".into());
                        };
                        if r.slen < umin {
                            return Err(format!("small four-state body ({} bytes)", r.slen));
                        }
                        if fuse_unit.contains_key(&i)
                            || sys_units.contains(&key)
                            || split_units.contains_key(&key)
                        {
                            return Err("fused, system or split".into());
                        }
                        let un = &an.defs[top_def].units[u.unit];
                        let f = &un.flags;
                        if un.class != carc_analyze::UnitClass::Comb
                            || f.suspends
                            || f.side_effects
                            || f.opaque_calls
                            || f.dpi
                            || f.dpi_call
                            || f.forces
                            || f.forks
                            || f.finishes
                            || !un.writes_nba.is_empty()
                            || un.incomplete
                        {
                            return Err("not a plain combinational unit".into());
                        }
                        if let Some(v) = rvars[i - lo].iter().find(|v| {
                            is_arr(**v)
                                || crate::fast::quad_arr(d, top_def, carc_ir::VarId::new(**v))
                                    .is_some()
                                || lazy.contains_key(*v)
                        }) {
                            return Err(format!("reads an array or lazy variable v{v}"));
                        }
                        for v in &wvars[i - lo] {
                            if dyn_writes.contains(v) || lazy.contains_key(v) {
                                return Err(format!("v{v} is written by event-driven code"));
                            }
                            if !exclusive((u.inst.index(), u.unit.index()), *v) {
                                return Err(format!("another unit may write bits of v{v}"));
                            }
                        }
                        for j in lo..i {
                            if !ok[j - lo]
                                && wvars[j - lo].intersection(&rvars[i - lo]).next().is_some()
                            {
                                return Err(format!(
                                    "reads what the always-running step {j} writes"
                                ));
                            }
                        }
                        Ok(())
                    })();
                    match why {
                        Ok(()) => ok[i - lo] = true,
                        Err(w) if ulog => eprintln!("UMARK cluster {c} step {i} no: {w}"),
                        Err(_) => {}
                    }
                }
                let elig: Vec<usize> = (lo..hi).filter(|i| ok[i - lo]).collect();
                if elig.is_empty() {
                    continue;
                }
                if next_bit % 64 + elig.len() > 64 {
                    next_bit = next_bit.div_ceil(64) * 64;
                }
                for (k, &i) in elig.iter().enumerate() {
                    plan.bit.insert(i, next_bit + k);
                    if ulog && let CombStep::Unit(u) = dsteps[i] {
                        let key = (insts[&u.inst].def.index(), u.unit.index());
                        eprintln!(
                            "UMSTEP cluster {c} step {i} unit {} slen {}",
                            key.1,
                            dual_info.get(&key).map_or(0, |r| r.slen)
                        );
                    }
                }
                for &i in &elig {
                    let mut m = 0u64;
                    for &j in elig.iter().filter(|j| **j > i) {
                        if wvars[i - lo].intersection(&rvars[j - lo]).next().is_some() {
                            m |= 1u64 << (plan.bit[&j] % 64);
                        }
                    }
                    plan.cons.insert(i, m);
                }
                plan.word.insert(c, next_bit / 64);
                if ulog {
                    eprintln!("UMARK cluster {c} word {} steps {:?}", next_bit / 64, elig);
                }
                next_bit += elig.len();
                n_clusters += 1;
                n_steps += elig.len();
            }
            plan.words = next_bit.div_ceil(64);
            if ulog || std::env::var_os("CARC_NATIVE_LOG").is_some() {
                eprintln!(
                    "carc-native: unit marks: {n_steps} steps of {n_clusters} clusters, {} words",
                    plan.words
                );
            }
            *um_plan.borrow_mut() = plan;
        }
        // `CARC_STATE_CENSUS=<file>` (measurement only): one line per top variable with its width, the
        // clusters that write and read it, whether clocked units do, and whether it is a fusion local.
        if let Some(path) = std::env::var_os("CARC_STATE_CENSUS") {
            let clk_set: BTreeSet<(usize, usize)> = sch
                .clocked
                .iter()
                .flat_map(|g| g.units.iter())
                .map(|u| (u.inst.index(), u.unit.index()))
                .collect();
            let mut wcl: HashMap<usize, BTreeSet<usize>> = HashMap::new();
            let mut rcl: HashMap<usize, BTreeSet<usize>> = HashMap::new();
            for (i, st) in dsteps.iter().enumerate() {
                let (r, w) = step_io(st);
                for x in w {
                    if let Some(v) = var_of(&x) {
                        wcl.entry(v).or_default().insert(cl_of[i]);
                    }
                }
                for x in r {
                    if let Some(v) = var_of(&x) {
                        rcl.entry(v).or_default().insert(cl_of[i]);
                    }
                }
            }
            let local_of: HashMap<usize, usize> = fuse_locals
                .iter()
                .enumerate()
                .flat_map(|(c, s)| s.iter().map(move |v| (*v, c)))
                .collect();
            let mut text = String::new();
            let join = |s: Option<&BTreeSet<usize>>| {
                s.map_or("-".to_string(), |s| {
                    s.iter().map(usize::to_string).collect::<Vec<_>>().join(",")
                })
            };
            for (vid, var) in d.defs[top_def].vars.iter_enumerated() {
                let v = vid.index();
                let wk = wr_units
                    .get(&v)
                    .map_or(0, |s| s.iter().filter(|x| clk_set.contains(x)).count());
                let rk = rd_units
                    .get(&v)
                    .map_or(0, |s| s.iter().filter(|x| clk_set.contains(x)).count());
                let _ = writeln!(
                    text,
                    "{v} {} w={} arr={} blk={} local={} wcl={} rcl={} wclk={wk} rclk={rk} cand={} name={}",
                    nat_top.get(&v).copied().unwrap_or(0),
                    nat_top.contains_key(&v) as u8,
                    is_arr(v) as u8,
                    blocked.contains(&v) as u8,
                    local_of.get(&v).map_or("-".to_string(), usize::to_string),
                    join(wcl.get(&v)),
                    join(rcl.get(&v)),
                    cand_all.contains(&v) as u8,
                    var.name
                );
            }
            let _ = std::fs::write(path, text);
        }
        if std::env::var_os("CARC_FUSE_LOG").is_some() {
            let written: BTreeSet<usize> = wr_units.keys().copied().collect();
            eprintln!(
                "FUSE steps {} inlined {} (units in clusters {}), written vars {}, candidates {}, one-writer-in-cluster {}, locals {} (+{} by coverage); rejected: blocked/wide {} marks {} writers {} reader-outside {}",
                dsteps.len(),
                fuse_unit.len(),
                stats[0],
                written.len(),
                stats[1],
                stats[2],
                stats[3],
                stats[9],
                stats[5],
                stats[6],
                stats[7],
                stats[8]
            );
        }
    }
    // ---- use-ordered field layout (`fieldorder.rs`); `CARC_LAYOUT=old` (generation time) keeps the declaration order ----
    // rank of a variable: the cluster that writes it, else the first that reads it, else the first
    // static unit (a clocked one) that touches it, else it is cold
    let layout_rank: HashMap<usize, usize> =
        if dirty_readers.is_some() && !std::env::var("CARC_LAYOUT").is_ok_and(|v| v == "old") {
            let mut wr_at: HashMap<usize, usize> = HashMap::new();
            let mut rd_at: HashMap<usize, usize> = HashMap::new();
            for (i, io) in ios.iter().enumerate() {
                for v in io.1.iter().filter_map(|x| var_of(x)) {
                    wr_at
                        .entry(v)
                        .or_insert(cl_of.get(i).copied().unwrap_or(i / cs));
                }
                for v in io.0.iter().filter_map(|x| var_of(x)) {
                    rd_at
                        .entry(v)
                        .or_insert(cl_of.get(i).copied().unwrap_or(i / cs));
                }
            }
            let mut other: HashMap<usize, usize> = HashMap::new();
            for (n, u) in statics.iter().enumerate() {
                if u.inst != top {
                    continue;
                }
                if let Some((rd, wr)) = fn_io.get(&(top_def.index(), u.unit.index())) {
                    for (pre, v, o) in rd.iter().map(|t| (&t.0, t.1, t.2)) {
                        if pre == "s" && o == top_def {
                            other.entry(v).or_insert(ncl + n);
                        }
                    }
                    for (pre, v, o) in wr.iter().map(|t| (&t.0, t.1, t.2)) {
                        if pre == "s" && o == top_def {
                            other.entry(v).or_insert(ncl + n);
                        }
                    }
                }
            }
            let mut all: HashMap<usize, usize> = other;
            for (v, c) in rd_at {
                all.insert(v, c);
            }
            for (v, c) in wr_at {
                all.insert(v, c);
            }
            // a fusion local lives in a register of its cluster function: its field is never
            // touched, so it is cold (it used to keep a hot slot between the fields of its cluster)
            for v in fuse_locals.iter().flatten() {
                all.remove(v);
            }
            all
        } else {
            HashMap::new()
        };
    // the variables a clocked unit reads or writes: those units run on every edge of their clock,
    // so these fields are touched on every cycle; they go first (`fieldorder.rs`)
    let layout_hot: std::collections::HashSet<usize> =
        if layout_rank.is_empty() || std::env::var("CARC_LAYOUT_ARMS").is_ok_and(|v| v == "0") {
            std::collections::HashSet::new()
        } else {
            let clk: std::collections::HashSet<(usize, usize)> = sch
                .clocked
                .iter()
                .flat_map(|g| g.units.iter())
                .filter(|u| u.inst == top)
                .map(|u| (top_def.index(), u.unit.index()))
                .collect();
            let mut hot = std::collections::HashSet::new();
            for key in &clk {
                if let Some((rd, wr)) = fn_io.get(key) {
                    for (pre, v, o) in rd.iter().map(|t| (&t.0, t.1, t.2)) {
                        if pre == "s" && o == top_def {
                            hot.insert(v);
                        }
                    }
                    for (pre, v, o) in wr.iter().map(|t| (&t.0, t.1, t.2)) {
                        if pre == "s" && o == top_def {
                            hot.insert(v);
                        }
                    }
                }
            }
            for v in fuse_locals.iter().flatten() {
                hot.remove(v);
            }
            hot
        };
    if !layout_rank.is_empty()
        && let Some(src) = def_code.get_mut(&tdi)
        && let Some(n) = crate::fieldorder::sort_fields(
            src,
            tdi,
            &layout_rank,
            &layout_hot,
            &trig_vec.iter().map(|(_, n)| *n).collect::<Vec<_>>(),
        )
    {
        *src = n;
    }
    if let Some(path) = std::env::var_os("CARC_LAYOUT_DUMP")
        && !ios.is_empty()
    {
        // measurement: rank/hot of every variable and the reads/writes of every cluster, for offline layout studies
        let mut t = String::new();
        let mut vs: Vec<_> = layout_rank.iter().collect();
        vs.sort();
        for (v, r) in vs {
            let _ = writeln!(t, "R {v} {r} {}", u8::from(layout_hot.contains(v)));
        }
        for (c, ch) in ios.chunks(cs.max(1)).enumerate() {
            let rd: BTreeSet<usize> = ch
                .iter()
                .flat_map(|io| io.0.iter())
                .filter_map(|x| var_of(x))
                .collect();
            let wr: BTreeSet<usize> = ch
                .iter()
                .flat_map(|io| io.1.iter())
                .filter_map(|x| var_of(x))
                .collect();
            let j = |s: &BTreeSet<usize>| {
                s.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            let _ = writeln!(t, "C {c} {} ; {}", j(&rd), j(&wr));
        }
        let _ = std::fs::write(path, t);
    }
    if std::env::var_os("CARC_LAYOUT_STATS").is_some()
        && !ios.is_empty()
        && let Some(src) = def_code.get(&tdi)
    {
        let clusters: Vec<Vec<usize>> = ios
            .chunks(cs.max(1))
            .map(|c| {
                c.iter()
                    .flat_map(|io| io.0.iter().chain(io.1.iter()))
                    .filter_map(|x| var_of(x))
                    .collect()
            })
            .collect();
        if let Some(t) = crate::fieldorder::layout_stats(src, tdi, &clusters) {
            eprintln!("{t}");
        }
    }
    if let Some(src) = def_code.get_mut(&tdi) {
        if dirty_readers.is_some() {
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("    pub dm: [u64; {dirty_nw}],\n    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("            dm: [0; {dirty_nw}],\n            init_done: false,"),
                1,
            );
        }
        if um_plan.borrow().words > 0 {
            let nw = um_plan.borrow().words;
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("    pub um: [u64; {nw}],\n    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("            um: [!0u64; {nw}],\n            init_done: false,"),
                1,
            );
        }
        // one splice for all the arrays: a `replacen` per array copied the whole state struct text each
        // time (OpenPiton 8x8: thousands of arrays)
        let (mut fields, mut inits) = (String::new(), String::new());
        for (v, la) in &loop_arr {
            let (sty, sinit) = if la.inline {
                (
                    format!("[{}; {}]", la.ty, la.len),
                    format!("[{}; {}]", la.zero, la.len),
                )
            } else {
                (
                    format!("Vec<{}>", la.ty),
                    format!("vec![{}; {}]", la.zero, la.len),
                )
            };
            let _ = writeln!(fields, "    pub sn{v}: {sty},");
            let _ = writeln!(inits, "            sn{v}: {sinit},");
        }
        if !loop_arr.is_empty() {
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("{fields}    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("{inits}            init_done: false,"),
                1,
            );
        }
        if !blocks.is_empty() {
            match crate::region::reorder(src, tdi, &blocks) {
                Some(n) => *src = n,
                None => {
                    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
                        eprintln!(
                            "carc-native: contiguous output blocks dropped: the struct fields are not `v<N>` (split two-plane `qv<N>`)"
                        );
                    }
                    // the struct text is not in the expected format: keep the scalars
                    blocks.clear();
                    cl_blocks.iter_mut().for_each(Vec::clear);
                    var_block.clear();
                    unit_blocks.clear();
                }
            }
        }
        if vec_active {
            // the three runs are read as bytes: the declared order is the layout
            let head = format!("pub struct D{tdi} {{\n");
            if let Some(h) = src.find(&head)
                && src[..h].ends_with("#[derive(Clone)]\n")
            {
                src.insert_str(h, "#[repr(C)]\n");
            }
            *src = src.replacen(
                "    pub init_done: bool,",
                "    pub tvk: u8,\n    pub tvq: u32,\n    pub tvx: u32,\n    pub tvt: u32,\n    pub init_done: bool,",
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                "            tvk: 0,\n            tvq: 0,\n            tvx: 0,\n            tvt: 0,\n            init_done: false,",
                1,
            );
        }
        if lm_words > 0 {
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("    pub lm: [u64; {lm_words}],\n    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("            lm: [!0u64; {lm_words}],\n            init_done: false,"),
                1,
            );
        }
        if std::env::var_os("CARC_PROF_GEN").is_some() {
            *src = src.replacen(
                "    pub init_done: bool,",
                "    pub pcnt: [u64; 4],\n    pub init_done: bool,",
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                "            pcnt: [0; 4],\n            init_done: false,",
                1,
            );
        }
        if sparse_on {
            *src = src.replacen(
                "    pub init_done: bool,",
                "    pub sp: bool,\n    pub init_done: bool,",
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                "            sp: std::env::var_os(\"CARC_NO_SPARSE_TRIG\").is_none(),\n            init_done: false,",
                1,
            );
        }
        if tg_words > 0 {
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("    pub tg: [u64; {tg_words}],\n    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("            tg: [!0; {tg_words}],\n            init_done: false,"),
                1,
            );
        }
        if om_words > 0 {
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("    pub om: [u64; {om_words}],\n    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("            om: [0; {om_words}],\n            init_done: false,"),
                1,
            );
        }
        if clk_words > 0 {
            *src = src.replacen(
                "    pub init_done: bool,",
                &format!("    pub cm: [u64; {clk_words}],\n    pub rn: [u64; {clk_words}],\n    pub init_done: bool,"),
                1,
            );
            *src = src.replacen(
                "            init_done: false,",
                &format!("            cm: [!0u64; {clk_words}],\n            rn: [0; {clk_words}],\n            init_done: false,"),
                1,
            );
        }
    }
    // the pending bits of the non-blocking queues (`fast::qpend`); the emission is complete here
    let qp_words = crate::fast::qp_freeze();
    if qp_words > 0
        && let Some(src) = def_code.get_mut(&tdi)
    {
        *src = src.replacen(
            "    pub init_done: bool,",
            &format!("    pub qp: [u64; {qp_words}],\n    pub init_done: bool,"),
            1,
        );
        *src = src.replacen(
            "            init_done: false,",
            &format!("            qp: [0; {qp_words}],\n            init_done: false,"),
            1,
        );
    }
    let mut in_fns = String::new();
    if dirty_readers.is_some() {
        let prof_gen = std::env::var_os("CARC_PROF_GEN").is_some();
        // `CARC_PROF_CL=<file>` (generation time, measurement only): per-cluster run and
        // changed-output counts, written to `<file>.counts` at exit; `<file>` gets the map of
        // clusters to steps/units/written variables.
        let prof_cl_path = std::env::var_os("CARC_PROF_CL");
        let prof_cl = prof_cl_path.is_some() && cl_bf;
        // `CARC_PROF_WAKE=<file>` (measurement only): per cluster, how often the run saw a change of a
        // read bit (class 2), of an unread bit only (1), of nothing (0), the first run (3), crossed with
        // whether an output changed; per read variable the same by variable. `<file>.wake` at exit.
        struct Wk {
            total: usize,
            map: String,
            steps: String,
        }
        let prof_wake_path = std::env::var_os("CARC_PROF_WAKE");
        let mut prof_wake: Option<Wk> = (prof_wake_path.is_some() && cl_bf).then(|| Wk {
            total: 0,
            map: String::new(),
            steps: String::new(),
        });
        // `CARC_PROF_STEP=<file>` (measurement only): per comb step, how often the step changed a
        // variable it writes (hash compare of the state variables / fused locals around its text).
        // `<file>` is the map (step, cluster, number of measured variables, first written name),
        // `<file>.stepc` the counts `<step> <changed>` at exit. The runs of a step are those of its
        // cluster (`CARC_PROF_CL`).
        let prof_step_path = std::env::var_os("CARC_PROF_STEP");
        let prof_step = prof_step_path.is_some() && cl_bf;
        let mut step_map = String::new();
        // `CARC_PROF_WIDECHG=<file>` (measurement only): per change-detection site of the comb
        // clusters (whole compare, byte-range compare, bit-piece compare, block diff) how often it
        // ran and found a change. `<file>` is the map (`id cluster kind var bits extra readers`),
        // `<file>.wc` the counts `id runs changed` at exit.
        let prof_wc_path = std::env::var_os("CARC_PROF_WIDECHG");
        let prof_wc = prof_wc_path.is_some() && cl_bf;
        let mut wc_n = 0usize;
        let mut wc_map = String::new();
        let wc_always = std::env::var_os("CARC_WC_ALWAYS").is_some();
        let mut wc_wrap = |kind: &str,
                           c: usize,
                           v: String,
                           bits: u32,
                           extra: String,
                           rd: (u32, bool),
                           e: String|
         -> String {
            let rd_fwd = rd.1;
            let rd = rd.0;
            let e = if wc_always && rd_fwd && bits > 128 && kind != "block" {
                "true".to_string()
            } else {
                e
            };
            if !prof_wc {
                return e;
            }
            let id = wc_n;
            wc_n += 1;
            let _ = writeln!(wc_map, "{id} {c} {kind} {v} {bits} {extra} {rd}");
            if kind == "block" {
                format!("wcb({id}, {e})")
            } else {
                format!("wcc({id}, {e})")
            }
        };
        // The ranges (in units of `unit` bits, merged, at most four) of variable `v` that the steps `lo..hi`
        // can write, from the analysis' write sets; `None` when a writer is not known by its write set
        // (every bit may change). Bits outside them cannot differ between the entry and the end of the
        // cluster, so the change detection looks at these only (`CARC_NO_NARROW_CMP=1` off).
        let write_ranges = |v: usize,
                            lo: usize,
                            hi: usize,
                            unit: u64,
                            size: usize,
                            mirror: bool|
         -> Option<Vec<(usize, usize)>> {
            let key = format!("s.v{v}");
            let mut wr: Vec<(usize, usize)> = Vec::new();
            for i in lo..hi {
                if !ios[i].1.contains(&key) {
                    continue;
                }
                for u in dsteps[i].units() {
                    let inst = &insts[&u.inst];
                    let da = &an.defs[inst.def];
                    let mut any = false;
                    if inst.def == top_def {
                        for a in da.units[u.unit].writes.iter() {
                            if matches!(&da.slots.slots[a.slot].kind,
                                carc_analyze::slots::SlotKind::Var(vv) if vv.index() == v)
                            {
                                any = true;
                                wr.push((
                                    (a.lo / unit) as usize,
                                    (a.hi.div_ceil(unit) as usize).min(size),
                                ));
                            }
                        }
                    }
                    if !any {
                        return None;
                    }
                }
            }
            // A native two-plane variable holds its unknown plane in the upper half of the object:
            // a write to bits `lo..hi` changes those bits of both planes (X -> 0 changes only the
            // unknown plane, which the value-plane range alone would never see: LRM 10.3.2, a
            // continuous assignment follows every change of its source).
            // (a split variable has two separate planes: `mirror` is false, `size` is the value plane's)
            if mirror
                && unit == 8
                && crate::fast::quad_w(d, top_def, carc_ir::VarId::new(v)).is_some()
            {
                let half = size / 2;
                let mirrored: Vec<(usize, usize)> = wr
                    .iter()
                    .filter(|(a, _)| *a < half)
                    .map(|(a, b)| (a + half, (b + half).min(size)))
                    .collect();
                wr.extend(mirrored);
            }
            wr.retain(|(a, b)| a < b);
            wr.sort_unstable();
            let mut out: Vec<(usize, usize)> = Vec::new();
            for (a, b) in wr {
                match out.last_mut() {
                    Some(l) if a <= l.1 => l.1 = l.1.max(b),
                    _ => out.push((a, b)),
                }
            }
            while out.len() > 4 {
                let i = (1..out.len())
                    .min_by_key(|&i| out[i].0 - out[i - 1].1)
                    .unwrap_or(1);
                out[i - 1].1 = out[i].1;
                out.remove(i);
            }
            Some(out)
        };
        let narrow_cmp = std::env::var_os("CARC_NO_NARROW_CMP").is_none();
        let slice_self = std::env::var_os("CARC_NO_SLICE_SELF").is_none();
        // (number of reader bits, whether every reader cluster comes after `c`) of a mark set
        let rdinfo = |parts: &BTreeMap<(&str, usize), u64>, c: usize| -> (u32, bool) {
            let n = parts.values().map(|m| m.count_ones()).sum();
            let fwd = parts.iter().all(|((k, w), m)| {
                *k != "dm" || (0..64).all(|b| m >> b & 1 == 0 || w * 64 + b > c)
            });
            (n, fwd)
        };
        let mut cl_map = String::new();
        // bytes of cluster-function source inlined into each dirty-walk word (`dc_inline_on`)
        let mut dw_inl: BTreeMap<usize, usize> = BTreeMap::new();
        let mut cl_calls: Vec<String> = Vec::with_capacity(ncl);
        // what the policy of `hot.rs` needs of each cluster
        let mut cl_info: Vec<crate::hot::ClInfo> = Vec::with_capacity(ncl);
        let mut skip_masks_out: Option<String> =
            std::env::var_os("CARC_SKIP_MASKS").map(|_| String::new());
        #[allow(clippy::needless_range_loop)]
        // the guard of a cluster whose steps are all X-live is hinted as taken (`CARC_XLIVE_NO_HINT=1` keeps the rare hint)
        let xlive_hint = std::env::var_os("CARC_XLIVE_NO_HINT").is_none();
        let xlive_set = if xlive_hint {
            crate::fuse::xlive_profile().unwrap_or_default()
        } else {
            Default::default()
        };
        for c in 0..ncl {
            let lo = cl_start[c];
            let hi = cl_start[c + 1];
            // variables the cluster writes, in a stable order
            let mut written: BTreeSet<usize> = BTreeSet::new();
            for io in &ios[lo..hi] {
                written.extend(io.1.iter().filter_map(|x| var_of(x)));
            }
            // A reader of the variable before its last writer inside the cluster needs another
            // pass over the cluster when the variable changed (a backward edge, which only a
            // loop whose members run as separate steps has).
            // the variable-level backward edge: a reader before the last writer of `v`
            let self_vl = |v: usize| -> bool {
                if is_arr(v) {
                    return false;
                }
                let key = format!("s.v{v}");
                let Some(lw) = (lo..hi).rev().find(|i| ios[*i].1.contains(&key)) else {
                    return false;
                };
                dirty_readers
                    .as_ref()
                    .and_then(|r| r.get(&v))
                    .is_some_and(|rs| rs.iter().any(|r| (lo..hi).contains(r) && *r < lw))
            };
            let self_remark = |v: usize| -> bool { self_vl(v) && bit_back(v, lo, hi) };
            let outs: Vec<usize> = written
                .iter()
                .copied()
                .filter(|v| !loop_arr.contains_key(v))
                .filter(|v| !marks_for(*v, Some(c)).is_empty() || self_remark(*v))
                .collect();
            // the loop arrays this cluster writes: snapshot at entry, element compare at the end
            let la_c: Vec<usize> = written
                .iter()
                .copied()
                .filter(|v| loop_arr.contains_key(v))
                .collect();
            // `CARC_SKIP_MASKS=<file>` (measurement only, docs/skipping.md): one line per cluster
            // with the bit intervals of every variable its units read (`v<var>:<lo>-<hi>`, a `*`
            // marks an inexact interval) and the variables it writes.
            if skip_masks_out.is_some() {
                let mut line = format!("c {c} units {}", hi - lo);
                let mut rd: BTreeMap<usize, Vec<(u64, u64, bool)>> = BTreeMap::new();
                for st in &dsteps[lo..hi] {
                    for u in st.units() {
                        let def = insts[&u.inst].def;
                        let da = &an.defs[def];
                        let un = &da.units[u.unit];
                        for acc in un.reads.iter().chain(un.trigger.iter()) {
                            if let carc_analyze::slots::SlotKind::Var(v) =
                                &da.slots.slots[acc.slot].kind
                            {
                                rd.entry(v.index())
                                    .or_default()
                                    .push((acc.lo, acc.hi, acc.exact));
                            }
                        }
                    }
                }
                line.push_str(" r");
                for (v, ivs) in &rd {
                    let mut ivs = ivs.clone();
                    ivs.sort_unstable();
                    ivs.dedup();
                    for (l, h, ex) in ivs {
                        let _ = write!(line, " v{v}:{l}-{h}{}", if ex { "" } else { "*" });
                    }
                }
                line.push_str(" w");
                for v in &written {
                    let _ = write!(line, " v{v}");
                }
                if let Some(o) = skip_masks_out.as_mut() {
                    o.push_str(&line);
                    o.push('\n');
                }
            }
            let mut a = String::new();
            // the elements of each loop array the cluster can write (`None`: all of them); only
            // those are snapshotted and compared (`CARC_SN_WHOLE=1` keeps the whole array)
            let la_ranges: BTreeMap<usize, Option<Vec<(usize, usize)>>> = la_c
                .iter()
                .map(|v| (*v, written_elems(&loop_arr[v], *v, lo..hi)))
                .collect();
            for v in &la_c {
                match &la_ranges[v] {
                    Some(rs) => {
                        for &(e0, e1) in rs {
                            if e1 - e0 == 1 {
                                let _ = write!(a, "s.sn{v}[{e0}] = s.v{v}[{e0}]; ");
                            } else {
                                let _ = write!(
                                    a,
                                    "s.sn{v}[{e0}..{e1}].copy_from_slice(&s.v{v}[{e0}..{e1}]); "
                                );
                            }
                        }
                    }
                    None if loop_arr[v].inline => {
                        let _ = write!(a, "s.sn{v} = s.v{v}; ");
                    }
                    None => {
                        let _ = write!(a, "s.sn{v}.copy_from_slice(&s.v{v}); ");
                    }
                }
            }
            // Late snapshots (cluster fusion): the value before the first writer of an output is
            // the value at the cluster's entry, so the snapshot is taken right before that step and
            // compared right after the last writer into a flag of the output's mark group: no
            // snapshot lives across the cluster (it was spilled to the stack). An output read
            // before a later writer (`self_remark`) keeps the entry snapshot.
            let late = cl_bf && fuse_on;
            if (lo..hi).any(|i| lm_bit.contains_key(&i)) {
                // the Level units' memo compares run only when a term changed outside this
                // cluster (the bit is cleared here: every Level unit below compares or is skipped
                // knowing its terms are unchanged)
                let _ = write!(
                    a,
                    "let lmf = s.lm[{}] & {:#x}u64 != 0; s.lm[{}] &= !{:#x}u64; ",
                    c / 64,
                    1u64 << (c % 64),
                    c / 64,
                    1u64 << (c % 64)
                );
            }
            let mut pre: HashMap<usize, String> = HashMap::new();
            let mut post: HashMap<usize, String> = HashMap::new();
            let mut group_of: HashMap<usize, usize> = HashMap::new();
            #[allow(clippy::type_complexity)]
            let mut groups: Vec<(BTreeMap<(&str, usize), u64>, Vec<usize>)> = Vec::new();
            let mut fixed: BTreeMap<(&str, usize), u64> = BTreeMap::new();
            #[allow(clippy::type_complexity)]
            let mut sliced: Vec<(
                usize,
                Vec<(usize, usize, BTreeMap<(&str, usize), u64>)>,
            )> = Vec::new();
            let mut sliced_chk: HashMap<usize, Vec<(usize, usize, usize)>> = HashMap::new();
            #[allow(clippy::type_complexity)]
            let mut sliced_wr: HashMap<usize, (u64, Option<Vec<(usize, usize)>>)> = HashMap::new();
            // per group: the guarded `cm` bits by word, as an expression of the state
            let mut group_gd: Vec<BTreeMap<usize, String>> = Vec::new();
            if cl_bf {
                // outputs that set the same bits share one changed flag
                #[allow(clippy::type_complexity)]
                let mut by_marks: BTreeMap<
                    (BTreeMap<(&str, usize), u64>, BTreeMap<usize, String>),
                    Vec<usize>,
                > = BTreeMap::new();
                for (j, v) in outs.iter().enumerate() {
                    let mut parts = marks_parts(*v, Some(c));
                    // (lane v9-bpx, `CARC_NO_SLICE_SELF=1` off: a variable the cluster reads before a later writer of it is sliced
                    // too; the cluster is then a reader of the pieces it reads itself, so it runs again only when one of those changed)
                    if let Some(pcs) = slice_info.get(v)
                        && late
                        && (!self_remark(*v) || slice_self)
                    {
                        let selfr = self_remark(*v);
                        // the bytes this cluster can write (None: all of them)
                        let size = pcs.last().map_or(0, |p| p.b1);
                        let unit: u64 = if bit_pieces
                            && (nat_top[v] <= 128
                                || crate::fast::qsplit_w(*v).is_some_and(|q| q <= 128))
                        {
                            1
                        } else {
                            8
                        };
                        let wr = write_ranges(
                            *v,
                            lo,
                            hi,
                            unit,
                            size,
                            crate::fast::qsplit_w(*v).is_none(),
                        );
                        sliced_wr.insert(j, (unit, wr.clone()));
                        #[allow(clippy::type_complexity)]
                        let mut items: Vec<(
                            usize,
                            usize,
                            BTreeMap<(&str, usize), u64>,
                        )> = Vec::new();
                        for p in pcs {
                            if let Some(w) = &wr
                                && !w.iter().any(|&(a, b)| a < p.b1 && p.b0 < b)
                            {
                                continue;
                            }
                            let mut pp: BTreeMap<(&str, usize), u64> = parts
                                .iter()
                                .filter(|((k, _), _)| *k != "dm")
                                .map(|(k, m)| (*k, *m))
                                .collect();
                            for &r in &p.readers {
                                if r != c || selfr {
                                    *pp.entry(("dm", r / 64)).or_default() |= 1u64 << (r % 64);
                                }
                            }
                            if !pp.is_empty() {
                                items.push((p.b0, p.b1, pp));
                            }
                        }
                        sliced.push((j, items));
                        // (`CARC_SLICE_QUAD_UNSAFE=noxgroup`, UNSOUND, for the reducer that proves the unknown plane matters)
                        if crate::fast::plane_x(*v).is_some()
                            && !std::env::var("CARC_SLICE_QUAD_UNSAFE")
                                .is_ok_and(|x| x == "noxgroup")
                        {
                            // the unknown plane is compared whole (`xouts`): its flag marks every reader of the variable
                            let (parts, gdm) = if gd_comb {
                                split_gd(marks_parts(*v, Some(c)), *v)
                            } else {
                                (marks_parts(*v, Some(c)), BTreeMap::new())
                            };
                            by_marks.entry((parts, gdm)).or_default().push(j);
                        }
                        continue;
                    }
                    if !is_arr(*v) && self_remark(*v) {
                        *parts.entry(("dm", c / 64)).or_default() |= 1u64 << (c % 64);
                    }
                    if is_arr(*v) {
                        for (k, m) in parts {
                            *fixed.entry(k).or_default() |= m;
                        }
                    } else {
                        // (the readers that wake only under facts are tested at the end of the
                        // cluster: outputs with the same facts share a flag)
                        let (parts, gdm) = if gd_comb {
                            split_gd(parts, *v)
                        } else {
                            (parts, BTreeMap::new())
                        };
                        by_marks.entry((parts, gdm)).or_default().push(j);
                    }
                }
                for (gi, ((parts, gdm), js)) in by_marks.into_iter().enumerate() {
                    for j in &js {
                        group_of.insert(*j, gi);
                    }
                    groups.push((parts, js));
                    group_gd.push(gdm);
                }
                // the pieces of the sliced outputs: one flag per distinct mark set
                for (j, items) in &sliced {
                    let mut chk: Vec<(usize, usize, usize)> = Vec::new();
                    for (b0, b1, pp) in items {
                        let gi = match groups.iter().position(|(q, _)| q == pp) {
                            Some(gi) => gi,
                            None => {
                                groups.push((pp.clone(), Vec::new()));
                                groups.len() - 1
                            }
                        };
                        if !groups[gi].1.contains(j) {
                            groups[gi].1.push(*j);
                        }
                        match sliced_wr.get(j) {
                            Some((8, Some(w))) if narrow_cmp => {
                                // only the bytes of the piece that the cluster can write
                                for &(a, b) in w {
                                    let (x0, x1) = (a.max(*b0), b.min(*b1));
                                    if x0 < x1 {
                                        chk.push((x0, x1, gi));
                                    }
                                }
                            }
                            _ => chk.push((*b0, *b1, gi)),
                        }
                    }
                    sliced_chk.insert(*j, chk);
                }
                group_gd.resize(groups.len(), BTreeMap::new());
            }
            let mut end_cmp = String::new();
            // outputs that live in one of this cluster's contiguous blocks: one snapshot of the
            // block at entry, one compare at the end (`carcilator_rt::native::track`)
            let in_region = |v: usize| -> bool {
                late && var_block
                    .get(&v)
                    .is_some_and(|(k, _)| cl_blocks[c].contains(k))
            };
            // (group, block) -> bytes of the group's outputs in the block
            let mut gb: BTreeMap<(usize, usize), u64> = BTreeMap::new();
            for (j, v) in outs.iter().enumerate() {
                if in_region(*v) {
                    let (k, off) = var_block[v];
                    let n = u64::from(plane_bytes(*v, nat_top.get(v).copied()).unwrap_or(0));
                    let bits = ((1u64 << n) - 1) << off;
                    *gb.entry((group_of[&j], k)).or_default() |= bits;
                }
            }
            if late && std::env::var_os("CARC_CHGST_LOG").is_some() {
                // census line (measurement): cluster, steps, outputs, how they are tracked
                let n_reg = outs.iter().filter(|v| in_region(**v)).count();
                let n_arr = outs.iter().filter(|v| is_arr(**v)).count();
                let n_wide = outs
                    .iter()
                    .filter(|v| nat_top.get(v).is_some_and(|w| *w > 128))
                    .count();
                let bbytes: u32 = cl_blocks[c].iter().map(|k| blocks[*k].size()).sum();
                eprintln!(
                    "CHGST c {c} steps {} outs {} in_block {n_reg} arr {n_arr} wide {n_wide} blocks {} block_bytes {bbytes} groups {}",
                    hi - lo,
                    outs.len(),
                    cl_blocks[c].len(),
                    groups.len()
                );
            }
            for &k in &cl_blocks[c] {
                if late {
                    let b = &blocks[k];
                    let first = b.vars[0].0;
                    if b.scalar() {
                        a.push_str(&b.snap_scalar(k, "rb"));
                    } else {
                        let _ = write!(
                            a,
                            "let rb{k}: [u8; {}] = carcilator_rt::native::track::snap(&{}); ",
                            b.size(),
                            crate::fast::plane_val(first)
                        );
                    }
                }
            }
            // Write-time change detection (`widechg.rs`): the wide outputs whose every writer is a fused
            // unit body with recognised stores set their flags where they store; no entry copy, no
            // compare after the last writer.
            let wchg_max: usize = std::env::var("CARC_WCHG_MAX")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(2);
            let mut wscan: HashMap<usize, Vec<crate::widechg::Occ>> = HashMap::new();
            let mut wtrack: HashMap<usize, crate::widechg::Track> = HashMap::new();
            if late && crate::widechg::enabled() {
                let cand: BTreeSet<usize> = outs
                    .iter()
                    .copied()
                    .filter(|v| {
                        nat_top.get(v).is_some_and(|w| *w > 128)
                            && !is_arr(*v)
                            && !self_remark(*v)
                            && crate::fast::quad_w(d, top_def, carc_ir::VarId::new(*v)).is_none()
                    })
                    .collect();
                if !cand.is_empty() {
                    for i in lo..hi {
                        if let Some(ub) = fuse_unit.get(&i)
                            && ub.vars.iter().any(|v| cand.contains(v))
                        {
                            wscan.insert(i, crate::widechg::scan(&ub.text, &|v| cand.contains(&v)));
                        }
                    }
                    for (j, v) in outs.iter().enumerate() {
                        if !cand.contains(v) {
                            continue;
                        }
                        let key = format!("s.v{v}");
                        let writers: Vec<usize> =
                            (lo..hi).filter(|i| ios[*i].1.contains(&key)).collect();
                        let mut wrote = false;
                        let mut nputs = 0usize;
                        let ok = !writers.is_empty()
                            && writers.iter().all(|i| fuse_unit.contains_key(i))
                            && (lo..hi).all(|i| {
                                wscan.get(&i).is_none_or(|os| {
                                    os.iter().filter(|o| o.var == *v).all(|o| match o.kind {
                                        crate::widechg::Kind::Bad => false,
                                        crate::widechg::Kind::Read => true,
                                        crate::widechg::Kind::Assign { .. } => {
                                            wrote = true;
                                            true
                                        }
                                        _ => {
                                            wrote = true;
                                            nputs += 1;
                                            true
                                        }
                                    })
                                })
                            });
                        if !ok || !wrote || nputs > wchg_max {
                            continue;
                        }
                        let tr = match sliced_chk.get(&j) {
                            Some(chk) => crate::widechg::Track {
                                pieces: chk.clone(),
                                whole: false,
                            },
                            None => crate::widechg::Track {
                                pieces: vec![(0, 0, group_of[&j])],
                                whole: true,
                            },
                        };
                        wtrack.insert(*v, tr);
                    }
                }
            }
            // the unknown planes of the split outputs, compared apart (see below): (output, group, variable)
            let mut xouts: Vec<(usize, usize, usize)> = Vec::new();
            for (j, v) in outs.iter().enumerate() {
                if is_arr(*v) {
                    continue;
                }
                if late && crate::fast::plane_x(*v).is_some() && group_of.contains_key(&j) {
                    xouts.push((j, group_of[&j], *v));
                }
                if in_region(*v) || wtrack.contains_key(v) {
                    continue;
                }
                let key = format!("s.v{v}");
                let first = (lo..hi).find(|i| ios[*i].1.contains(&key));
                let last = (lo..hi).rev().find(|i| ios[*i].1.contains(&key));
                if let Some(chk) = sliced_chk.get(&j) {
                    // a sliced wide output: the entry copy, the pieces compared after the last writer
                    if let (Some(f), Some(l)) = (first, last) {
                        let cur = crate::fast::plane_pair(*v);
                        let _ = write!(pre.entry(f).or_default(), "let o{j} = {cur}; ");
                        // (a split variable: the width of its value plane)
                        let wv = crate::fast::qsplit_w(*v).unwrap_or(nat_top[v]);
                        // several pieces of a value of at most 64 bytes: one vector compare gives a byte
                        // mask and each piece tests its bits (`CARC_NO_NARROW_CMP=1` keeps a compare per piece)
                        let by_mask = narrow_cmp
                            && !(bit_pieces && wv <= 128)
                            && chk.len() >= 2
                            && crate::fast::tbits(wv) / 8 <= 64
                            && wv > 128;
                        if by_mask {
                            let _ = write!(
                                post.entry(l).or_default(),
                                "let dm{j} = carcilator_rt::native::track::diff_t(&{cur}, &o{j}); "
                            );
                        }
                        for (b0, b1, gi) in chk {
                            if by_mask {
                                let n = *b1 - *b0;
                                let mask: u64 = if n >= 64 {
                                    !0
                                } else {
                                    ((1u64 << n) - 1) << *b0
                                };
                                let rd = rdinfo(&groups[*gi].0, c);
                                let e = wc_wrap(
                                    "slice-mask",
                                    c,
                                    format!("v{v}"),
                                    wv,
                                    format!("{b0}-{b1}"),
                                    rd,
                                    format!("dm{j} & {mask:#x}u64 != 0"),
                                );
                                let _ = write!(post.entry(l).or_default(), "f{gi} |= {e}; ");
                                continue;
                            }
                            if bit_pieces && wv <= 128 {
                                // bit pieces: a masked xor
                                let mask = if *b1 - *b0 >= 128 {
                                    u128::MAX
                                } else {
                                    ((1u128 << (*b1 - *b0)) - 1) << *b0
                                };
                                let rd = rdinfo(&groups[*gi].0, c);
                                let e = wc_wrap(
                                    "slice-bit",
                                    c,
                                    format!("v{v}"),
                                    wv,
                                    format!("{b0}-{b1}"),
                                    rd,
                                    if wv > 64 && crate::fast::qsplit_w(*v).is_some() {
                                        // the value plane of a split variable of 65..128 bit is `[u64; 2]`
                                        format!(
                                            "carcilator_rt::native::track::ne_bits(&{cur}, &o{j}, {mask:#x}u128)"
                                        )
                                    } else {
                                        format!(
                                            "({cur} ^ o{j}) & {} != 0",
                                            crate::fast::lit(mask, wv)
                                        )
                                    },
                                );
                                let _ = write!(post.entry(l).or_default(), "f{gi} |= {e}; ");
                            } else {
                                let rd = rdinfo(&groups[*gi].0, c);
                                let e = wc_wrap(
                                    "slice-byte",
                                    c,
                                    format!("v{v}"),
                                    wv,
                                    format!("{b0}-{b1}"),
                                    rd,
                                    format!(
                                        "carcilator_rt::native::track::ne_range(&{cur}, &o{j}, {b0}, {b1})"
                                    ),
                                );
                                let _ = write!(post.entry(l).or_default(), "f{gi} |= {e}; ");
                            }
                        }
                    }
                    continue;
                }
                // a wide output that the cluster writes in small parts: only those bytes are compared
                // a split two-plane variable is compared on its planes (`plane_pair`)
                let split = crate::fast::plane_pair(*v) != format!("s.v{v}");
                // v9-widet R1: the value plane of a wide split variable is narrowed like a plain wide value (the fast
                // branch leaves the unknown plane alone and the slow compare of `xouts` takes it whole), `CARC_NO_WIDET_SPLIT=1` off
                let split_narrow = split && widet_on("split");
                let narrowed: Option<Vec<(usize, usize)>> =
                    if narrow_cmp && nat_top[v] > 128 && (!split || split_narrow) {
                        let size = crate::fast::tbits(nat_top[v]) as usize / 8;
                        // a split variable: the value plane alone is `size / 2` bytes and holds no mirror of the
                        // unknown plane (v9-cyc: the mirrored ranges read past a 16-byte plane, EH2 asic did not converge)
                        let (size, mirror) = match crate::fast::plane_bytes(*v) {
                            Some(pb) if split => (pb, false),
                            _ => (size, true),
                        };
                        write_ranges(*v, lo, hi, 8, size, mirror)
                            .filter(|w| w.iter().map(|(a, b)| b - a).sum::<usize>() * 2 <= size)
                            .map(|w| {
                                if widet_unsafe("ranges") {
                                    w.into_iter().map(|(a, _)| (a, a)).collect()
                                } else {
                                    w
                                }
                            })
                    } else {
                        None
                    };
                // v9-widet R2: a narrowed output saves only the bytes it compares (a whole `[u64; K]` entry copy above
                // 128 bytes is a libc `memcpy`), `CARC_NO_WIDET_SNAP=1` off. Needs the pre/post form (or `late`): the
                // unfused paths below compare the whole entry copy `o{j}`.
                let snap_rs: Option<&Vec<(usize, usize)>> = narrowed
                    .as_ref()
                    .filter(|w| widet_on("snap") && w.iter().all(|(a, b)| b - a <= 128))
                    .filter(|_| late);
                let snap_decl = |cur: &str| -> String {
                    let mut t = String::new();
                    for (r, (a, b)) in snap_rs.into_iter().flatten().enumerate() {
                        let _ = write!(
                            t,
                            "let o{j}_{r}: [u8; {n}] = carcilator_rt::native::track::snap_at(&{cur}, {a}); ",
                            n = b - a
                        );
                    }
                    t
                };
                let (cmp_kind, cmp_extra, cmp_e) = match &narrowed {
                    Some(w) if snap_rs.is_some() => (
                        "narrow",
                        w.iter()
                            .map(|(a, b)| format!("{a}-{b}"))
                            .collect::<Vec<_>>()
                            .join(","),
                        w.iter()
                            .enumerate()
                            .map(|(r, (a, _))| {
                                format!(
                                    "carcilator_rt::native::track::ne_at(&{}, {a}, &o{j}_{r})",
                                    crate::fast::plane_pair(*v)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" | "),
                    ),
                    Some(w) => (
                        "narrow",
                        w.iter()
                            .map(|(a, b)| format!("{a}-{b}"))
                            .collect::<Vec<_>>()
                            .join(","),
                        w.iter()
                            .map(|(a, b)| {
                                format!(
                                    "carcilator_rt::native::track::ne_range(&{}, &o{j}, {a}, {b})",
                                    crate::fast::plane_pair(*v)
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" | "),
                    ),
                    None if nat_top[v] > 128 && narrow_cmp && !split => (
                        "whole",
                        "-".to_string(),
                        format!("carcilator_rt::native::track::ne_all(&s.v{v}, &o{j})"),
                    ),
                    // the value plane of a wide split variable is `[u64; K]` (K >= 3): its `!=` is a call to libc
                    // `bcmp`, the inline compare of `track::ne_all` is not (`CARC_NO_WIDE_PLANE_NE=1`: the call)
                    None if split
                        && nat_top[v] > 128
                        && std::env::var_os("CARC_NO_WIDE_PLANE_NE").is_none() =>
                    {
                        (
                            "whole",
                            "-".to_string(),
                            format!(
                                "carcilator_rt::native::track::ne_all(&{}, &o{j})",
                                crate::fast::plane_pair(*v)
                            ),
                        )
                    }
                    None => (
                        "whole",
                        "-".to_string(),
                        format!("{} != o{j}", crate::fast::plane_pair(*v)),
                    ),
                };
                match (late && !self_remark(*v), first, last) {
                    (true, Some(f), Some(l)) => {
                        let gi = group_of[&j];
                        let cur = crate::fast::plane_pair(*v);
                        let rd = rdinfo(&groups[gi].0, c);
                        let e = wc_wrap(
                            cmp_kind,
                            c,
                            format!("v{v}"),
                            nat_top[v],
                            cmp_extra,
                            rd,
                            cmp_e,
                        );
                        if snap_rs.is_some() {
                            let _ = write!(pre.entry(f).or_default(), "{}", snap_decl(&cur));
                        } else {
                            let _ = write!(pre.entry(f).or_default(), "let o{j} = {cur}; ");
                        }
                        let _ = write!(post.entry(l).or_default(), "f{gi} |= {e}; ");
                    }
                    _ => {
                        let cur = crate::fast::plane_pair(*v);
                        if snap_rs.is_some() {
                            a.push_str(&snap_decl(&cur));
                        } else {
                            let _ = write!(a, "let o{j} = {cur}; ");
                        }
                        if late {
                            let gi = group_of[&j];
                            let rd = rdinfo(&groups[gi].0, c);
                            let e = wc_wrap(
                                if narrowed.is_some() {
                                    "narrow-end"
                                } else {
                                    "whole-end"
                                },
                                c,
                                format!("v{v}"),
                                nat_top[v],
                                cmp_extra,
                                rd,
                                cmp_e,
                            );
                            let _ = write!(end_cmp, "f{gi} |= {e}; ");
                        }
                    }
                }
            }
            // `xf` exists only where a design has split two-plane variables (a two-state design with a four-state net has a
            // fast branch that can bail out and no flag to name): every use below follows this one decision
            let xf_decl = late && xf_on() && crate::fast::qsplit_any();
            if late {
                for gi in 0..groups.len() {
                    let _ = write!(a, "let mut f{gi} = false; ");
                }
                // `xf`: an unknown-plane compare, an epilogue clear or the guarded slow sequence set a flag of a group
                // whose value planes sit in a region block: those flags need no test of their own in the any-changed
                // condition (`CARC_NO_XF=1` keeps one test per flag)
                // (a two-state design has no unknown planes: its clusters stay as they were)
                if xf_decl {
                    a.push_str("let mut xf = false; ");
                }
            }
            // The unknown planes of the outputs: each is read only when the X-present bit of its variable is set
            // (at the entry or at the exit); a clear bit means the plane is zero, so the value planes decide.
            // The outputs the guarded fast branch clears in its epilogue (`FastCl::epi`) are compared inside the
            // guarded slow branch only: the fast branch's epilogue flags a variable whose bit was set (its
            // unknown plane went from non-zero to zero: a change).
            let epi_vars: BTreeSet<usize> = fast_plans[c]
                .as_ref()
                .filter(|_| !prof_step)
                .map(|p| p.epi.clone())
                .unwrap_or_default();
            let mut slow_x_pre = String::new();
            let mut slow_x_post = String::new();
            // One test of the bitmap bits of all the variables of a set at the entry and at the exit; only when
            // one of them is set are the unknown planes read at the entry and compared at the exit (a variable
            // whose bit is clear has a zero plane, so no per-variable select or compare runs in the common case).
            let mut x_sets: [Vec<(usize, usize, usize)>; 2] = [Vec::new(), Vec::new()];
            let clean_vars: BTreeSet<usize> = fast_plans[c]
                .as_ref()
                .filter(|_| !prof_step)
                .map(|p| p.clean.clone())
                .unwrap_or_default();
            // The outputs of the slow sequence whose unknown plane every writer stores through a planes-only body with a change
            // flag (`xq.rs` `_qc`): the flag replaces the snapshot at the entry and the compare at the exit (lane v9-xslow,
            // `CARC_NO_XCHG=1` off). Every step that writes the variable is one dual unit with such a body, so every store of
            // the sequence is flagged; the fast arm of a run flags a variable whose bitmap bit is set (it clears the plane).
            let tdef_x = top_def.index();
            let xchg: BTreeSet<usize> = if crate::xq::xchg_enabled()
                && !crate::xq::unsafe_variant()
                && fast_plans[c].is_some()
                && !prof_step
            {
                xouts
                    .iter()
                    .map(|(_, _, v)| *v)
                    .filter(|v| epi_vars.contains(v) || clean_vars.contains(v))
                    .filter(|v| {
                        let key = format!("s.v{v}");
                        let mut writers = 0usize;
                        let ok = (lo..hi).filter(|i| ios[*i].1.contains(&key)).all(|i| {
                            writers += 1;
                            let us = dsteps[i].units();
                            us.len() == 1
                                && insts[&us[0].inst].def.index() == tdef_x
                                && dual_info
                                    .get(&(tdef_x, us[0].unit.index()))
                                    .and_then(|r| r.xq)
                                    .is_some_and(|q| q.qc == Some(*v) && q.tail.is_some())
                        });
                        ok && writers > 0
                    })
                    .collect()
            } else {
                BTreeSet::new()
            };
            for (j, gi, v) in &xouts {
                if xchg.contains(v) {
                    continue;
                }
                if crate::fast::plane_x(*v).is_some() {
                    // (a clean output keeps a zero unknown plane through the fast branch: only the slow sequence compares it)
                    x_sets[usize::from(epi_vars.contains(v) || clean_vars.contains(v))]
                        .push((*j, *gi, *v));
                }
            }
            for (si, set) in x_sets.iter().enumerate() {
                // (`noxs`, UNSOUND, measurement only: the slow sequence without the snapshot and compare of the unknown planes)
                if set.is_empty()
                    || (si == 0 && probe_floor("noxo"))
                    || (si == 1 && probe_floor("noxs"))
                {
                    continue;
                }
                let (pre_s, post_s): (&mut String, &mut String) = if si == 1 {
                    (&mut slow_x_pre, &mut slow_x_post)
                } else {
                    (&mut a, &mut end_cmp)
                };
                let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
                let mut all_bits = true;
                for (_, _, v) in set {
                    match crate::fast::xb_byte_mask(*v) {
                        Some((byte, mask)) => *bits.entry(byte).or_default() |= mask,
                        None => all_bits = false,
                    }
                }
                let any = if all_bits {
                    format!("({}) != 0", xs.any(&bits))
                } else {
                    "true".to_string()
                };
                let mut decls = String::new();
                let mut loads = String::new();
                let mut cmps = String::new();
                for (j, gi, v) in set {
                    let (px, t, z) = crate::fast::plane_x(*v).expect("split variable");
                    let _ = write!(decls, "let mut ox{j}: {t} = {z}; ");
                    let _ = write!(loads, "ox{j} = carcilator_rt::native::quad::xld(&{px}); ");
                    if si == 0 && xf_decl {
                        let _ = write!(
                            cmps,
                            "{{ let xc = carcilator_rt::native::quad::xne(&{px}, &ox{j}); f{gi} |= xc; {}}} ",
                            if xf_unsafe() { "" } else { "xf |= xc; " }
                        );
                    } else {
                        let _ = write!(
                            cmps,
                            "f{gi} |= carcilator_rt::native::quad::xne(&{px}, &ox{j}); "
                        );
                    }
                }
                let _ = write!(
                    pre_s,
                    "let xo{si} = {any}; {decls}if carcilator_rt::native::quad::xl(xo{si}) {{ {loads}}} "
                );
                let _ = write!(
                    post_s,
                    "if carcilator_rt::native::quad::xl(xo{si} | ({any})) {{ {cmps}}} "
                );
            }
            for (_, gi, v) in xouts.iter().filter(|x| xchg.contains(&x.2)) {
                let _ = write!(slow_x_post, "f{gi} |= cu{v}; ");
            }
            // variables that live in this function only
            let locals: HashMap<usize, String> = fuse_locals[c]
                .iter()
                .map(|v| (*v, format!("fv{v}")))
                .collect();
            for v in &fuse_locals[c] {
                // a split two-plane variable keeps its unknown plane in the struct: its local is the value plane, typed
                // like the plane (not like the packed field `nat_top` sizes: u16 against u8 for 8 bits)
                match crate::fast::qplane_local(*v) {
                    Some(t) => a.push_str(&t),
                    None => {
                        let w = nat_top[v];
                        let _ = write!(a, "let mut fv{v}: {} = {}; ", tyd(w), zero(w));
                    }
                }
            }
            let seq_start = a.len();
            // the text of each step's body as the slow sequence holds it (the guarded fast branch reuses the calls)
            let mut step_body: HashMap<usize, String> = HashMap::new();
            for (i, st) in dsteps.iter().enumerate().take(hi).skip(lo) {
                let mut step_meas: Vec<String> = Vec::new();
                if prof_step {
                    let mut first = String::from("-");
                    for x in &ios[i].1 {
                        let Some(v) = var_of(x) else { continue };
                        if is_arr(v) {
                            continue;
                        }
                        if step_meas.is_empty() {
                            first = d.defs[top_def].vars[carc_ir::VarId::new(v)]
                                .name
                                .to_string();
                        }
                        step_meas.push(if fuse_locals[c].contains(&v) {
                            format!("fv{v}")
                        } else {
                            format!("s.v{v}")
                        });
                    }
                    step_meas.sort();
                    step_meas.dedup();
                    let _ = writeln!(step_map, "s {i} {c} {} {first}", step_meas.len());
                    if !step_meas.is_empty() {
                        let hs: Vec<String> = step_meas
                            .iter()
                            .map(|e| format!("wk_h(st_raw(&{e}))"))
                            .collect();
                        let _ = write!(a, "let sh{i} = 0u64 ^ {}; ", hs.join(" ^ "));
                    }
                }
                if let Some(t) = pre.get(&i) {
                    a.push_str(t);
                }
                if let Some(ub) = fuse_unit.get(&i) {
                    let txt = match wscan.get(&i) {
                        Some(os) if !wtrack.is_empty() => {
                            std::borrow::Cow::Owned(crate::widechg::rewrite(&ub.text, os, &wtrack))
                        }
                        _ => std::borrow::Cow::Borrowed(ub.text.as_str()),
                    };
                    let _ = writeln!(
                        a,
                        "'u{i}: {{\n{}}}",
                        crate::fuse::rewrite(&txt, &locals, &format!("u{i}"))
                    );
                } else if let (Some(&_b), CombStep::Unit(u)) = (lm_bit.get(&i), st) {
                    // a Level unit: the memo compare only when a term changed outside this
                    // cluster (`lm` bit) or a term is written inside it
                    let key = (top_def.index(), u.unit.index());
                    let ui = u.unit.index();
                    let hot: Vec<String> = level_info[&key]
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| {
                            let k = format!("s.v{}", t.2);
                            (lo..hi).any(|j| ios[j].1.contains(&k))
                        })
                        .map(|(k, t)| format!("({} != s.lp{ui}_{k})", t.0))
                        .collect();
                    let mut cond = "f".to_string();
                    for h in &hot {
                        let _ = write!(cond, " || {h}");
                    }
                    let lc = if prof_gen { "k.counts[13] += 1; " } else { "" };
                    let _ = writeln!(
                        code,
                        "#[inline(never)]\nfn lg{i}(s: &mut D{tdi}, f: bool) {{ if {cond} {{ {} }} }}\n",
                        call(u)
                    );
                    functions += 1;
                    let _ = write!(a, "{lc}lg{i}(s, lmf); ");
                    step_body.insert(i, format!("{lc}lg{i}(s, lmf); "));
                } else {
                    let body = steps(&[*st], &format!("dc{i}_"), &mut code, &mut functions);
                    // a step with a unit mark: the slow sequence guards it (`um_guard`)
                    let um_here = um_plan.borrow().bit.contains_key(&i);
                    if um_here {
                        let _ = write!(a, "/*UM{i}*/");
                    }
                    a.push_str(&body.replace('\n', " "));
                    if um_here {
                        a.push_str("/*UME*/");
                    }
                    a.push(' ');
                    step_body.insert(i, format!("{} ", body.replace('\n', " ")));
                }
                if prof_step && !step_meas.is_empty() {
                    let hs: Vec<String> = step_meas
                        .iter()
                        .map(|e| format!("wk_h(st_raw(&{e}))"))
                        .collect();
                    let _ = write!(
                        a,
                        "if sh{i} != (0u64 ^ {}) {{ step_reg(); STEPC[{i}].store(STEPC[{i}].load(Ordering::Relaxed) + 1, Ordering::Relaxed); }} ",
                        hs.join(" ^ ")
                    );
                }
                if let Some(t) = post.get(&i) {
                    a.push_str(t);
                }
            }
            // Dual units (a fast and a four-state body each, tested at its entry): when every step of the
            // cluster is one and none can leave its fast body, the tests of the variables the cluster does not
            // write are made once for the whole sequence, and the fast bodies run without their own tests.
            // The variables the cluster writes are known while its fast bodies run, so a unit's test of them
            // would be false.
            if let Some(plan) = fast_plans[c].as_ref().filter(|_| !prof_step) {
                let seq = um_guard(
                    &a[seq_start..],
                    &um_plan.borrow(),
                    um_plan.borrow().word.get(&c).copied(),
                );
                let tdef = top_def.index();
                // plane-closed units (`xq.rs`) run their four-state body inline, without the entry test, in the slow sequence
                let seq = if crate::xq::enabled() {
                    let decl: String = xchg
                        .iter()
                        .map(|v| format!("let mut cu{v} = false; "))
                        .collect();
                    format!(
                        "{decl}{}",
                        crate::xq::rewrite_seq(
                            &seq,
                            tdef,
                            &|n| dual_info.get(&(tdef, n)).and_then(|r| r.xq),
                            &|us| xq_guard(&dual_info, tdef, us),
                            &|v| xchg.contains(&v),
                            &crate::fast::plane_x,
                        )
                    )
                } else {
                    seq
                };
                // The fast branch: its locals, the steps (the fast bodies and the plain units inlined with the
                // branch's own locals; a body that cannot be inlined stays a call of its `_f` function), and the
                // epilogue: the store checks of the `epi` variables were cut out of the bodies, so their unknown
                // planes and bitmap bits are cleared here, one test of the bitmap words they live in.
                let flocals: HashMap<usize, String> =
                    plan.locals.iter().map(|v| (*v, format!("fv{v}"))).collect();
                let mut fast = String::new();
                if plan.bail {
                    fast.push_str("let mut bail = false; 'fc: { ");
                }
                for v in &plan.locals {
                    match crate::fast::qplane_local(*v) {
                        Some(t) => fast.push_str(&t),
                        None => {
                            let w = nat_top[v];
                            let _ = write!(fast, "let mut fv{v}: {} = {}; ", tyd(w), zero(w));
                        }
                    }
                }
                for i in lo..hi {
                    if let Some(t) = pre.get(&i) {
                        fast.push_str(t);
                    }
                    if let Some(t) = plan.fused.get(&i) {
                        let _ = writeln!(
                            fast,
                            "'u{i}: {{\n{}}}",
                            crate::fuse::rewrite(t, &flocals, &format!("u{i}"))
                        );
                        if let CombStep::Unit(u) = dsteps[i] {
                            fast.push_str(&level_memo_inval(u.unit.index()));
                        }
                    } else if let Some(ub) = fuse_unit.get(&i) {
                        let _ = writeln!(
                            fast,
                            "'u{i}: {{\n{}}}",
                            crate::fuse::rewrite(&ub.text, &flocals, &format!("u{i}"))
                        );
                    } else {
                        let mut t = step_body[&i].clone();
                        for n in &plan.duals {
                            t = t.replace(
                                &format!("u{tdef}_{n}(s);"),
                                &format!("u{tdef}_{n}_f(s); {}", level_memo_inval(*n)),
                            );
                        }
                        fast.push_str(&t);
                    }
                    if let Some(t) = post.get(&i) {
                        fast.push_str(t);
                    }
                }
                // `CARC_XEPI_OFF=1` (generation time; UNSOUND, for the test that proves the reducers see the defect):
                // the checks are cut but the epilogue is not emitted, so an unknown plane never clears
                // lane v9-foot: when the cluster has a guard of its own and no field-grain gate, the unknown-plane bits of the
                // epilogue's variables join the guard's set instead (one test at the entry, no epilogue in the fast branch): a
                // run that starts with one of them set takes the slow sequence, which compares and clears every unknown plane
                // itself; a run that starts with all clear cannot set one (the fast bodies store known values only).
                // `CARC_NO_XEPI_GUARD=1` (generation time) keeps the epilogue.
                let mut epi_guard: Option<BTreeMap<usize, u8>> = None;
                let merge_epi = std::env::var_os("CARC_NO_XEPI_GUARD").is_none()
                    && std::env::var_os("CARC_XEPI_OFF").is_none()
                    && plan.xf.is_none()
                    && !plan.tests.is_empty()
                    && !probe_floor("noguard");
                // lane v10-div (`CARC_TIERS=1`): a two-plane variable that lives in this cluster only (a fused local) is kept in a register by
                // the fast branch, which never stores its planes: the unknown bit that the slow sequence set while the inputs were X (the
                // start-up) would stay in the bitmap for ever and keep tier S from being entered. Its bit joins the epilogue (or the guard),
                // so the first run after the inputs became known takes the slow sequence, whose `_f` bodies clear it. No reader outside
                // the cluster exists (a local), so no flag. `CARC_NO_TIER_LOCAL_CLEAN=1` (generation time) keeps the old text (the test that
                // proves the reducer sees the defect).
                let epi_all: BTreeSet<usize> = if crate::tiers::active()
                    && std::env::var_os("CARC_NO_TIER_LOCAL_CLEAN").is_none()
                {
                    plan.epi
                        .iter()
                        .copied()
                        .chain(plan.locals.iter().copied().filter(|v| {
                            crate::fast::qsplit_w(*v).is_some()
                                && crate::fast::xbit(*v).is_some()
                                && crate::fast::xb_byte_mask(*v).is_some()
                        }))
                        .collect()
                } else {
                    plan.epi.clone()
                };
                if std::env::var_os("CARC_NATIVE_LOG").is_some() && crate::tiers::active() {
                    eprintln!(
                        "carc-native: cluster {c}: {} epilogue variables, {} fused locals, {} in the epilogue/guard (merge {merge_epi})",
                        plan.epi.len(),
                        plan.locals.len(),
                        epi_all.len()
                    );
                }
                if !epi_all.is_empty() && merge_epi {
                    let mut eb: BTreeMap<usize, u8> = BTreeMap::new();
                    for v in &epi_all {
                        if let (Some(_), Some((byte, mask))) =
                            (crate::fast::xbit(*v), crate::fast::xb_byte_mask(*v))
                        {
                            *eb.entry(byte).or_default() |= mask;
                        }
                    }
                    if !eb.is_empty() {
                        epi_guard = Some(eb);
                    }
                }
                if !epi_all.is_empty()
                    && epi_guard.is_none()
                    && std::env::var_os("CARC_XEPI_OFF").is_none()
                {
                    let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
                    let mut body = String::new();
                    for v in &epi_all {
                        let (Some(b), Some((byte, mask))) =
                            (crate::fast::xbit(*v), crate::fast::xb_byte_mask(*v))
                        else {
                            continue;
                        };
                        *bits.entry(byte).or_default() |= mask;
                        let clear = if crate::fast::qsplit_w(*v)
                            .is_some_and(|w| w > crate::fast::MAX_QUAD)
                        {
                            format!("s.qx{v}.fill(0);")
                        } else {
                            format!("s.qx{v} = 0;")
                        };
                        // an unknown plane that went from non-zero to zero is a change for the readers
                        let flag = xouts.iter().find(|(_, _, x)| x == v).map_or(
                            String::new(),
                            |(_, gi, _)| {
                                if xf_decl && !xf_unsafe() {
                                    format!(" f{gi} = true; xf = true;")
                                } else {
                                    format!(" f{gi} = true;")
                                }
                            },
                        );
                        let _ = write!(
                            body,
                            "if {} {{ {clear}{flag} }} ",
                            crate::fast::xb_clr_txt("s", b)
                        );
                    }
                    let _ = write!(
                        fast,
                        "if carcilator_rt::native::quad::xl({} != 0) {{ {body}}} ",
                        xs.any(&bits)
                    );
                }
                // flags to set when the branch bails: the old text sets every group's flag; after a bail the groups
                // whose outputs all sit in region blocks need none (their value planes are compared against the
                // snapshot taken at the entry of the cluster, which the branch's stores do not disturb, and the
                // guarded slow sequence returns the flags of their unknown planes), so only the other groups are set
                // (`CARC_NO_BAILFLAGS=1`: all of them, the old text)
                let mut bail_part = String::new();
                if plan.bail {
                    // the branch was abandoned by a body that leaves for its four-state body (an operation that
                    // would create X): the guarded slow sequence runs from its start (`FastCl::bail`; the steps
                    // can run again, `redoable`)
                    let exact = |gi: usize| {
                        std::env::var_os("CARC_NO_BAILFLAGS").is_none()
                            && !groups[gi].1.is_empty()
                            && groups[gi].1.iter().all(|j| in_region(outs[*j]))
                    };
                    let all: String = if late {
                        (0..groups.len())
                            .map(|gi| format!("f{gi} = true; "))
                            .chain((xf_decl && !xf_unsafe()).then(|| "xf = true; ".to_string()))
                            .collect()
                    } else {
                        String::new()
                    };
                    if late {
                        bail_part = (0..groups.len())
                            .filter(|gi| !exact(*gi))
                            .map(|gi| format!("f{gi} = true; "))
                            .collect();
                        if !bail_part.is_empty() && xf_decl && !xf_unsafe() {
                            bail_part.push_str("xf = true; ");
                        }
                    }
                    let _ = write!(
                        fast,
                        "}} if bail {{ /*BAILALL*/{all}/*BAILALLE*//*BAILSEQ*/ }} "
                    );
                }
                a.truncate(seq_start);
                // the guard: the bitmap bits of the plain variables merged by byte (one masked load per byte or
                // `u64` word), then the other tests (array elements, limbs of wide variables)
                let mut bits: BTreeMap<usize, u8> = BTreeMap::new();
                let mut guard: Vec<String> = Vec::new();
                let mut other: Vec<String> = Vec::new();
                for (v, t, isbit) in &plan.tests {
                    match (v, isbit) {
                        (Some(v), true) if crate::fast::xb_test("s", *v).as_ref() == Some(t) => {
                            if let Some((byte, mask)) = crate::fast::xb_byte_mask(*v) {
                                *bits.entry(byte).or_default() |= mask;
                            }
                        }
                        _ => other.push(t.clone()),
                    }
                }
                if let Some((gate, planes)) = &plan.xf {
                    // field-grain tests (`xf_ranges`): one counter load of the bitmap bits of every variable the guard names; when
                    // it is zero the cluster is fast, as before; when not, the plane tests over the read bits decide
                    let mut all = bits.clone();
                    for (b, m) in gate {
                        *all.entry(*b).or_default() |= *m;
                    }
                    let mut inner: Vec<String> = Vec::new();
                    if !bits.is_empty() {
                        inner.push(crate::fast::xb_any("s", &bits));
                    }
                    inner.extend(other);
                    inner.push(planes.clone());
                    guard.push(format!(
                        "(if {} != 0 {{ {} }} else {{ 0u64 }})",
                        xs.any(&all),
                        inner.join(" | ")
                    ));
                } else {
                    if let Some(eb) = &epi_guard {
                        for (b, m) in eb {
                            *bits.entry(*b).or_default() |= *m;
                        }
                    }
                    if !bits.is_empty() {
                        guard.push(xs.any(&bits));
                    }
                    guard.extend(other);
                }
                if probe_floor("noguard") {
                    guard.clear();
                }
                // `CARC_XCL_STATS=1` (generation time, measurement only): per cluster the fast and slow runs and which
                // test of the guard fired (key = variable number; 1000000 + n for a test that names no variable)
                // Lane v10-hotsel: the recorder build (`--cfg carc_xres`) of a design that will be tiered counts the UNIT runs of a cluster run that took
                // the X-free body (`xres::unit_fast`, all the units of the cluster) or their four-state body (a wrapper's `xres::slow_mark`);
                // `dc<N>` adds them to its totals when it ends (`xres::cl_leave`), which the hot-form chooser reads from the recording
                let (stat_slow, stat_fast) = if std::env::var_os("CARC_XCL_STATS").is_none()
                    && crate::xres::recorder_wanted()
                    && !crate::tiers::active()
                {
                    // (a unit run of the slow branch is counted by its own wrapper; the X-free branch runs every unit fast)
                    let keys: Vec<String> = dsteps
                        .iter()
                        .take(hi)
                        .skip(lo)
                        .flat_map(|st| st.units())
                        .filter(|u| {
                            dual_info.contains_key(&(insts[&u.inst].def.index(), u.unit.index()))
                        })
                        .map(|u| {
                            crate::xres::unit_key(&format!(
                                "u{}_{}",
                                insts[&u.inst].def.index(),
                                u.unit.index()
                            ))
                            .unwrap_or(0)
                            .to_string()
                        })
                        .collect();
                    // (the slow sequence runs the units' four-state bodies inline or through `_s` / `_qn` calls, not through their
                    // wrappers, so no wrapper marks it: the slow branch counts all the dual units of the cluster, as the fast branch does)
                    (
                        format!(
                            "#[cfg(carc_xres)] carcilator_rt::native::xres::units_slow(&[{}]); ",
                            keys.join(", ")
                        ),
                        format!(
                            "#[cfg(carc_xres)] carcilator_rt::native::xres::units_fast(&[{}]); ",
                            keys.join(", ")
                        ),
                    )
                } else if std::env::var_os("CARC_XCL_STATS").is_some() {
                    for (v, _, _) in &plan.tests {
                        if let Some(v) = v {
                            eprintln!(
                                "XCLVAR {v} {}",
                                d.defs[top_def].vars[carc_ir::VarId::new(*v)].name
                            );
                            // `XCLRD <cluster> <var> <lo-hi,..|W>`: the bits of the variable the cluster's units read
                            // (constant selects narrowed, `W` = the whole variable or not known), lane v9-xfield
                            let mut ivs: Vec<(u64, u64)> = Vec::new();
                            let mut whole = false;
                            for st in dsteps.iter().take(hi).skip(lo) {
                                for u in st.units() {
                                    let inst = &insts[&u.inst];
                                    if inst.def != top_def {
                                        whole = true;
                                        break;
                                    }
                                    let da = &an.defs[inst.def];
                                    let un = &da.units[u.unit];
                                    let of_var =
                                        |set: &carc_analyze::AccessSet| -> Vec<(u64, u64)> {
                                            set.iter()
                                            .filter(|a| {
                                                matches!(&da.slots.slots[a.slot].kind,
                                                    carc_analyze::slots::SlotKind::Var(vv) if vv.index() == *v)
                                            })
                                            .map(|a| (a.lo, a.hi))
                                            .collect()
                                        };
                                    if of_var(&un.reads).is_empty() {
                                        continue;
                                    }
                                    let narrow =
                                        un.reads_narrow.as_ref().map(of_var).unwrap_or_default();
                                    if narrow.is_empty() {
                                        whole = true;
                                        break;
                                    }
                                    ivs.extend(narrow);
                                }
                            }
                            ivs.sort_unstable();
                            ivs.dedup();
                            eprintln!(
                                "XCLRD {c} {v} {}",
                                if whole || ivs.is_empty() {
                                    "W".to_string()
                                } else {
                                    ivs.iter()
                                        .map(|(a, b)| format!("{a}-{b}"))
                                        .collect::<Vec<_>>()
                                        .join(",")
                                }
                            );
                        }
                    }
                    let items: Vec<String> = plan
                        .tests
                        .iter()
                        .enumerate()
                        .map(|(n, (v, t, _))| {
                            format!("({}u64, ({t}) != 0)", v.map_or(1_000_000 + n, |v| v))
                        })
                        .collect();
                    (
                        format!(
                            "carcilator_rt::native::quad::xs_cl_slow({c}, &[{}]); xs_slow = true; ",
                            items.join(", ")
                        ),
                        format!("carcilator_rt::native::quad::xs_cl_fast({c}); "),
                    )
                } else {
                    (String::new(), String::new())
                };
                // The guarded slow sequence (the units with their own tests, the unknown-plane compares) runs out of
                // line when it needs no local of this function but the changed flags (they come back as a mask): the
                // fast branch is then a function of its own, without the slow code's register pressure and spills
                // (`CARC_NO_XSLOW_OOL=1`: inline, the old shape).
                // (the recorder's counter, `stat_slow`, stays in front of the sequence, outside the out-of-line function: its
                // `#[cfg(..)]` and path names are not locals, and in the sequence they kept every slow sequence of a recorder
                // build inline)
                let slow_full = format!("{slow_x_pre}{seq}{slow_x_post}");
                // Inline, the sequence sets the flags of its groups but not `xf`, which stands for the flags the any-changed
                // condition leaves out: it runs with fresh flags (`xq_f<N>`) that are merged afterwards, as the out-of-line call's
                // returned mask is.
                let mut slow_call = if xf_decl && !xf_unsafe() {
                    inline_slow_with_xf(&slow_full)
                } else {
                    slow_full.clone()
                };
                let mut bail_call = seq.clone();
                let mut bail_ool: Option<String> = None;
                if std::env::var_os("CARC_NO_XSLOW_OOL").is_none()
                    && !guard.is_empty()
                    && let Some(free) = free_locals(&slow_full)
                {
                    let is_flag = |n: &str| {
                        n.len() > 1
                            && n.starts_with('f')
                            && n[1..].bytes().all(|c| c.is_ascii_digit())
                    };
                    // a cluster-internal variable (`fv<N>`) the sequence uses: declared again in the function
                    let fvar = |n: &str| -> Option<usize> {
                        let v: usize = n.strip_prefix("fv")?.parse().ok()?;
                        fuse_locals[c].contains(&v).then_some(v)
                    };
                    // (the changed flags come back as the bits of one integer: at most 64 of them; the outputs
                    // a clean fast branch compares only here made the count of some clusters pass 32)
                    if free
                        .iter()
                        .all(|n| n == "s" || n == "k" || is_flag(n) || fvar(n).is_some())
                        && free.iter().filter(|n| is_flag(n)).count() <= 64
                    {
                        let flags: Vec<&String> = free.iter().filter(|n| is_flag(n)).collect();
                        let mut decl: String = flags
                            .iter()
                            .map(|f| format!("let mut {f} = false; "))
                            .collect();
                        for n in free.iter().filter_map(|n| fvar(n)) {
                            match crate::fast::qplane_local(n) {
                                Some(t) => decl.push_str(&t),
                                None => {
                                    let w = nat_top[&n];
                                    let _ =
                                        write!(decl, "let mut fv{n}: {} = {}; ", tyd(w), zero(w));
                                }
                            }
                        }
                        // (`CARC_XFLAGS_U32=1`, generation time: the old `u32` of the flags, for the test that proves the reducer
                        // needs the wide one)
                        let (rt, rz) = if std::env::var_os("CARC_XFLAGS_U32").is_some() {
                            ("u32", "0u32")
                        } else {
                            ("u64", "0u64")
                        };
                        let ret = if flags.is_empty() {
                            rz.to_string()
                        } else {
                            flags
                                .iter()
                                .enumerate()
                                .map(|(j, f)| format!("(({f} as {rt}) << {j})"))
                                .collect::<Vec<_>>()
                                .join(" | ")
                        };
                        // `CARC_PROF_CL`: the entries of the out-of-line slow sequence are counted at index `2 * ncl + c`
                        let slow_cnt = if prof_cl {
                            let i = 2 * ncl + c;
                            format!(
                                "CCNT[{i}].store(CCNT[{i}].load(Ordering::Relaxed) + 1, Ordering::Relaxed); "
                            )
                        } else {
                            String::new()
                        };
                        let _ = writeln!(
                            code,
                            "#[inline(never)]\n#[allow(unused_variables, unused_assignments, unused_mut)]\nfn dc{c}_x(s: &mut D{tdi}, k: &mut Kernel<World>) -> {rt} {{ {slow_cnt}{decl}{slow_full} {ret} }}\n"
                        );
                        functions += 1;
                        slow_call = if flags.is_empty() {
                            format!("dc{c}_x(s, k);")
                        } else {
                            let merge: String = flags
                                .iter()
                                .enumerate()
                                .map(|(j, f)| format!("{f} |= (fx >> {j}) & 1 != 0; "))
                                .collect();
                            let xf = if xf_decl && !xf_unsafe() {
                                "xf |= fx != 0; "
                            } else {
                                ""
                            };
                            format!("let fx = dc{c}_x(s, k); {merge}{xf}")
                        };
                        bail_call = format!("dc{c}_x(s, k);");
                        // the sequence out of line returns the flags it set: after a bail they are the flags of the
                        // groups it can set, merged as in the guarded slow branch (`late` only)
                        if late {
                            bail_ool = Some(slow_call.clone());
                        }
                    }
                }
                let slow_call = format!("{stat_slow}{slow_call}");
                let bail_call = if std::env::var_os("CARC_XCL_STATS").is_some() {
                    format!("carcilator_rt::native::quad::xs_cl_bail({c}); {bail_call}")
                } else {
                    bail_call
                };
                let fast = match bail_ool {
                    Some(call) if plan.bail => {
                        // keep only the flags of the groups the slow sequence does not decide
                        let (a0, a1) = (
                            fast.find("/*BAILALL*/").unwrap_or(0),
                            fast.find("/*BAILALLE*/").unwrap_or(0),
                        );
                        let mut f = fast.clone();
                        if a1 > a0 {
                            f.replace_range(a0..a1 + "/*BAILALLE*/".len(), &bail_part);
                        }
                        // `bail_call` of the stats build starts with the counter: keep it
                        let pre = bail_call
                            .strip_suffix(&format!("dc{c}_x(s, k);"))
                            .unwrap_or("");
                        f.replace("/*BAILSEQ*/", &format!("{pre}{call}"))
                    }
                    _ => fast
                        .replace("/*BAILALL*/", "")
                        .replace("/*BAILALLE*/", "")
                        .replace("/*BAILSEQ*/", &bail_call),
                };
                if guard.is_empty() {
                    a.push_str(&stat_fast);
                    a.push_str(&fast);
                } else {
                    // a cluster of X-live steps (`CARC_XLIVE`) takes the slow sequence in most runs: the hint says so
                    let hint = if xlive_hint
                        && dsteps[lo..hi].iter().all(|st| {
                            st.units().first().is_some_and(|u| {
                                xlive_set.contains(&(insts[&u.inst].def.index(), u.unit.index()))
                            })
                        }) {
                        "xh"
                    } else {
                        "xl"
                    };
                    // v9-cmp: the compare and marks that follow are repeated inside the slow branch (`/*XTAIL*/`, filled in
                    // after the tail is built), so the fast path has no join with the slow call's flags
                    let xt = if late && std::env::var_os("CARC_NO_XTAIL").is_none() {
                        "/*XTAIL*/"
                    } else {
                        ""
                    };
                    let _ = write!(
                        a,
                        "if carcilator_rt::native::quad::{hint}(({}) != 0) {{ {slow_call}{xt} }} else {{ {stat_fast}{fast} }} ",
                        guard.join(" | ")
                    );
                }
            } else if !dual_info.is_empty() && std::env::var_os("CARC_NO_XCLUSTER").is_none() {
                let mut eligible = true;
                let mut duals: Vec<usize> = Vec::new();
                let mut tests: Vec<String> = Vec::new();
                let mut bit_tests: BTreeSet<String> = BTreeSet::new();
                // the variables an earlier unit of the sequence assigns on every path: known when its fast
                // body ran, so a later unit's test of one is false
                let mut defined_so_far: BTreeSet<usize> = BTreeSet::new();
                for st in dsteps.iter().take(hi).skip(lo) {
                    let CombStep::Unit(u) = st else {
                        eligible = false;
                        break;
                    };
                    let key = (insts[&u.inst].def.index(), u.unit.index());
                    if u.inst != top {
                        eligible = false;
                        break;
                    }
                    // a level-sensitive unit stays a call of its guarded wrapper (see `dual_plan`)
                    if level_guard.contains(&key)
                        && std::env::var_os("CARC_NO_LEVEL_GUARD").is_none()
                    {
                        continue;
                    }
                    match dual_info.get(&key) {
                        Some(r) if !r.bail => {
                            duals.push(key.1);
                            for (v, t, isbit) in r.entry_tests() {
                                if v.is_some_and(|v| defined_so_far.contains(&v)) {
                                    continue;
                                }
                                if !tests.contains(t) {
                                    tests.push(t.clone());
                                    if *isbit {
                                        bit_tests.insert(t.clone());
                                    }
                                }
                            }
                            let unit = &an.defs[top_def].units[u.unit];
                            let bid = match unit.origin {
                                UnitOrigin::Proc(p) => d.defs[top_def].procs[p].body,
                                UnitOrigin::Conn { body, .. } => body,
                            };
                            defined_so_far
                                .extend(crate::fuse::defined_vars(&d.defs[top_def].bodies[bid]));
                        }
                        // a unit with only a four-state body, or one that may leave its fast body
                        Some(_) => {
                            eligible = false;
                            break;
                        }
                        None if quad_units.contains(&key) => {
                            eligible = false;
                            break;
                        }
                        None => {}
                    }
                }
                if eligible && !duals.is_empty() {
                    let seq = um_strip(&a[seq_start..]);
                    let mut fast = seq.clone();
                    let seq = if crate::xq::enabled() {
                        let tdef = top_def.index();
                        crate::xq::rewrite_seq(
                            &seq,
                            tdef,
                            &|n| dual_info.get(&(tdef, n)).and_then(|r| r.xq),
                            &|us| xq_guard(&dual_info, tdef, us),
                            &|_| false,
                            &|_| None,
                        )
                    } else {
                        seq
                    };
                    for n in &duals {
                        fast = fast.replace(
                            &format!("u{tdef}_{n}(s);", tdef = top_def.index()),
                            &format!(
                                "u{tdef}_{n}_f(s); {}",
                                level_memo_inval(*n),
                                tdef = top_def.index()
                            ),
                        );
                    }
                    a.truncate(seq_start);
                    if tests.is_empty() {
                        a.push_str(&fast);
                    } else {
                        let _ = write!(
                            a,
                            "if {} {{ {seq} }} else {{ {fast} }} ",
                            guard_text(&tests, &bit_tests)
                        );
                    }
                }
            }
            if a.contains("/*UM") {
                a = um_strip(&a);
            }
            let tail_start = a.len();
            a.push_str(&end_cmp);
            if late {
                for &k in &cl_blocks[c] {
                    let b = &blocks[k];
                    let first = b.vars[0].0;
                    let cmp = if b.scalar() {
                        b.mask_scalar(k, "rb")
                    } else {
                        format!(
                            "carcilator_rt::native::track::diff(&rb{k}, &carcilator_rt::native::track::snap::<_, {}>(&{}))",
                            b.size(),
                            crate::fast::plane_val(first)
                        )
                    };
                    let e = wc_wrap(
                        "block",
                        c,
                        format!("b{k}"),
                        b.size() * 8,
                        format!("{}vars", b.vars.len()),
                        (0, false),
                        cmp,
                    );
                    let _ = write!(a, "let rm{k} = {e}; ");
                }
                for ((gi, k), bits) in &gb {
                    let _ = write!(a, "f{gi} |= (rm{k} & {bits:#x}u64) != 0; ");
                }
            }
            if !la_c.is_empty() {
                // A loop array: a changed element wakes the readers that can read it (before or
                // after this cluster), the cluster itself only when one of its steps reads the
                // array before the last step that writes it (the bit is cleared when this
                // function is entered, so restoring it undoes the readers' marks of this cluster).
                let (cw, cbit) = (c / 64, 1u64 << (c % 64));
                let _ = write!(
                    a,
                    "let own = s.dm[{cw}] & {cbit:#x}u64; let mut again = false; "
                );
                for v in &la_c {
                    let la = &loop_arr[v];
                    let key = format!("s.v{v}");
                    let lw = (lo..hi).rev().find(|i| ios[*i].1.contains(&key));
                    let self_needs = lw.is_some_and(|lw| (lo..lw).any(|i| ios[i].0.contains(&key)));
                    let mut ch = String::new();
                    for (k, w, m) in &la.common {
                        let _ = write!(ch, "s.{k}[{w}] |= {m:#x}u64; ");
                    }
                    if self_needs {
                        ch.push_str("again = true; ");
                    }
                    match &la_ranges[v] {
                        Some(rs) => {
                            let _ = write!(a, "{{ let mut ch = false; ");
                            for &(e0, e1) in rs {
                                if e1 - e0 == 1 {
                                    let ents =
                                        &la.ents[la.offs[e0] as usize..la.offs[e0 + 1] as usize];
                                    let marks: String = ents
                                        .iter()
                                        .map(|(w, m)| format!("s.dm[{w}] |= {m:#x}u64; "))
                                        .collect();
                                    let _ = write!(
                                        a,
                                        "if s.v{v}[{e0}] != s.sn{v}[{e0}] {{ ch = true; {marks}}} "
                                    );
                                } else {
                                    let _ = write!(
                                        a,
                                        "for e in {e0}..{e1} {{ if s.v{v}[e] != s.sn{v}[e] {{ ch = true; for &(w, m) in &LAE{v}[LAO{v}[e] as usize..LAO{v}[e + 1] as usize] {{ s.dm[w as usize] |= m; }} }} }} "
                                    );
                                }
                            }
                            let _ = write!(a, "if ch {{ {ch}}} }} ");
                        }
                        None => {
                            let _ = write!(
                                a,
                                "{{ let mut ch = false; for (e, (x, y)) in s.v{v}.iter().zip(s.sn{v}.iter()).enumerate() {{ if x != y {{ ch = true; for &(w, m) in &LAE{v}[LAO{v}[e] as usize..LAO{v}[e + 1] as usize] {{ s.dm[w as usize] |= m; }} }} }} if ch {{ {ch}}} }} "
                            );
                        }
                    }
                }
                let _ = write!(
                    a,
                    "s.dm[{cw}] = (s.dm[{cw}] & !{cbit:#x}u64) | own; if again {{ s.dm[{cw}] |= {cbit:#x}u64; }} "
                );
            }
            if cl_bf {
                // Branch-free marks: the changed flags of the cluster's outputs are masks, and
                // every dirty word the cluster can set is updated by one OR (no data-dependent
                // branch per output, one read-modify-write per word instead of one per output).
                let mut terms: BTreeMap<(&str, usize), Vec<String>> = BTreeMap::new();
                let marks_at = a.len();
                // a one-bit mask is a shift of the flag (`CARC_NO_SHIFT_MARK=1` keeps the mask form)
                let shift_marks = late && std::env::var_os("CARC_NO_SHIFT_MARK").is_none();
                for (gi, (parts, js)) in groups.iter().enumerate() {
                    if late {
                        let need_c = !shift_marks || parts.values().any(|m| m.count_ones() != 1);
                        if need_c {
                            let _ = write!(a, "let c{gi} = (f{gi} as u64).wrapping_neg(); ");
                        }
                    } else {
                        let diff: Vec<String> = js
                            .iter()
                            .map(|j| format!("(s.v{} != o{j})", outs[*j]))
                            .collect();
                        let _ = write!(
                            a,
                            "let c{gi} = (({}) as u64).wrapping_neg(); ",
                            diff.join(" | ")
                        );
                    }
                    for (k, m) in parts {
                        let t = if shift_marks && m.count_ones() == 1 {
                            format!("((f{gi} as u64) << {})", m.trailing_zeros())
                        } else {
                            format!("(c{gi} & {m:#x}u64)")
                        };
                        terms.entry(*k).or_default().push(t);
                    }
                }
                let keys: BTreeSet<(&str, usize)> =
                    fixed.keys().chain(terms.keys()).copied().collect();
                for kind in ["dm", "um", "lm", "cm", "om", "tg"] {
                    for (k, w) in keys.iter().filter(|(k, _)| *k == kind) {
                        let mut parts: Vec<String> = Vec::new();
                        if let Some(m) = fixed.get(&(*k, *w)) {
                            parts.push(format!("{m:#x}u64"));
                        }
                        if let Some(t) = terms.get(&(*k, *w)) {
                            parts.extend(t.iter().cloned());
                        }
                        let _ = write!(a, "s.{k}[{w}] |= {}; ", parts.join(" | "));
                    }
                }
                // the readers that wake only under facts: the tests run only when the group changed
                for (gi, gdm) in group_gd.iter().enumerate() {
                    if gdm.is_empty() {
                        continue;
                    }
                    if shift_marks {
                        let _ = write!(a, "if f{gi} {{ ");
                    } else {
                        let _ = write!(a, "if c{gi} != 0 {{ ");
                    }
                    for (w, e) in gdm {
                        let _ = write!(a, "s.cm[{w}] |= {e}; ");
                    }
                    a.push_str("} ");
                }
                if prof_cl && late {
                    // `CARC_PROF_CL=1`: runs of this cluster in which an output changed
                    let mut conds: Vec<String> =
                        cl_blocks[c].iter().map(|k| format!("rm{k} != 0")).collect();
                    for (gi, (_, js)) in groups.iter().enumerate() {
                        // a region output whose unknown plane is compared apart (`xouts`) or cleared by the epilogue sets
                        // its flag without a change of the block
                        if js
                            .iter()
                            .any(|j| !in_region(outs[*j]) || xouts.iter().any(|x| x.0 == *j))
                        {
                            conds.push(format!("f{gi}"));
                        }
                    }
                    if !fixed.is_empty() {
                        conds.push("true".to_string());
                    }
                    if conds.is_empty() {
                        conds.push("false".to_string());
                    }
                    let _ = write!(
                        a,
                        "CCNT[{}].store(CCNT[{}].load(Ordering::Relaxed) + u64::from({}), Ordering::Relaxed); ",
                        2 * c + 1,
                        2 * c + 1,
                        conds.join(" || ")
                    );
                }
                // when no output changed (`CARC_NO_ANY_SKIP=1` keeps the arithmetic), the mask arithmetic is skipped
                if any_skip && late && !cl_blocks[c].is_empty() {
                    // the groups with a scalar-compared member are flags of their own
                    let mut conds: Vec<String> =
                        cl_blocks[c].iter().map(|k| format!("rm{k} != 0")).collect();
                    let mut need_xf = false;
                    for (gi, (_, js)) in groups.iter().enumerate() {
                        // a region output whose unknown plane is compared apart (`xouts`) or cleared by the epilogue sets
                        // its flag without a change of the block
                        if js.iter().any(|j| !in_region(outs[*j])) {
                            conds.push(format!("f{gi}"));
                        } else if js.iter().any(|j| xouts.iter().any(|x| x.0 == *j)) {
                            if xf_decl {
                                need_xf = true;
                            } else {
                                conds.push(format!("f{gi}"));
                            }
                        }
                    }
                    if need_xf {
                        conds.push("xf".to_string());
                    }
                    // v9-chgreg: a cluster whose marks are cheap (few words and groups) runs them every time: the
                    // "nothing changed" branch is a coin flip on designs where about half the runs change something
                    // (EH1: 59 %), and a mispredict costs more than the mark arithmetic. `CARC_ANYSKIP_FREE=<n>`: the
                    // largest mark cost (words + groups + group parts) without the branch (default 16: EH1 dhry -6 %, EL2 -2 %,
                    // BlackParrot cmark -4 %; unbounded costs E902 +3.5 %), 0 keeps the branch always.
                    let mark_cost =
                        keys.len() + groups.len() + groups.iter().map(|g| g.0.len()).sum::<usize>();
                    if fixed.is_empty() && groups.len() > 1 && mark_cost > anyskip_free {
                        let tail = a.split_off(marks_at);
                        let _ = write!(a, "if {} {{ {tail} }} ", conds.join(" || "));
                    }
                }
            } else {
                for (j, v) in outs.iter().enumerate() {
                    let mut m = marks_for(*v, Some(c));
                    // a reader of the cluster before a later writer of the variable inside it
                    // needs another pass over the cluster
                    if !is_arr(*v)
                        && let Some(rs) = dirty_readers.as_ref().and_then(|r| r.get(v))
                    {
                        let key = format!("s.v{v}");
                        let last_w = (lo..hi).rev().find(|i| ios[*i].1.contains(&key));
                        if let Some(lw) = last_w
                            && rs.iter().any(|r| (lo..hi).contains(r) && *r < lw)
                        {
                            let _ = write!(m, " s.dm[{}] |= {:#x}u64;", c / 64, 1u64 << (c % 64));
                        }
                    }
                    if is_arr(*v) {
                        let _ = write!(a, " {m}");
                    } else {
                        let _ = write!(a, "if s.v{v} != o{j} {{ {m} }} ");
                    }
                }
            }
            if a.contains("/*XTAIL*/") {
                let tail = a.split_off(tail_start);
                let body = a.trim_end().strip_suffix('}').map(str::to_string);
                match body {
                    Some(b) if xtail_ok(&tail) && b.matches("/*XTAIL*/").count() == 1 => {
                        // the tail goes after the slow call (in place of the marker) and after the fast branch
                        a = format!("{}{tail}}} ", b.replace("/*XTAIL*/", &format!(" {tail}")));
                    }
                    _ => {
                        a.push_str(&tail);
                        a = a.replace("/*XTAIL*/", "");
                    }
                }
            }
            let mut cnt = if prof_gen {
                format!("k.counts[0] += {}; ", hi - lo)
            } else {
                String::new()
            };
            if prof_cl {
                let _ = write!(
                    cnt,
                    "CCNT[{}].store(CCNT[{}].load(Ordering::Relaxed) + 1, Ordering::Relaxed); ",
                    2 * c,
                    2 * c
                );
                let mut line = format!("c {c} steps {lo}-{hi}");
                for st in &dsteps[lo..hi] {
                    for u in st.units() {
                        let def = insts[&u.inst].def;
                        let _ = write!(line, " u{}_{}", def.index(), u.unit.index());
                    }
                }
                let _ = write!(line, " w");
                for v in &written {
                    let _ = write!(
                        line,
                        " {}",
                        d.defs[top_def].vars[carc_ir::VarId::new(*v)].name
                    );
                }
                cl_map.push_str(&line);
                cl_map.push('\n');
            }
            let mut fname = format!("dc{c}");
            if let Some(wk) = prof_wake.as_mut() {
                // `CARC_PROF_WAKE=<file>` (measurement only): the real function becomes `dc<c>b`, the
                // wrapper `dc<c>` classifies the run (see `wake_wrapper`).
                let rvars: Vec<usize> = {
                    let mut rs: BTreeSet<usize> = BTreeSet::new();
                    for io in &ios[lo..hi] {
                        rs.extend(io.0.iter().filter_map(|x| var_of(x)));
                    }
                    rs.into_iter()
                        .filter(|v| !fuse_locals[c].contains(v))
                        .filter(|v| {
                            nat_array(d, top_def, carc_ir::VarId::new(*v))
                                .is_none_or(|a| crate::fast::inline_array(&a))
                        })
                        .collect()
                };
                let mut ivs: Vec<String> = Vec::new();
                for &v in &rvars {
                    let four = crate::fast::quad_w(d, top_def, carc_ir::VarId::new(v)).is_some();
                    let mut all = (four && crate::fast::plane_x(v).is_none()) || is_arr(v);
                    let mut list: Vec<(u64, u64)> = Vec::new();
                    let key = format!("s.v{v}");
                    if !all {
                        for i in lo..hi {
                            if !ios[i].0.contains(&key) {
                                continue;
                            }
                            let mut found = false;
                            for u in dsteps[i].units() {
                                let da = &an.defs[insts[&u.inst].def];
                                let un = &da.units[u.unit];
                                // the narrowed read set (what the slice marks use) when the analysis has it
                                let rset = un.reads_narrow.as_ref().unwrap_or(&un.reads);
                                // `CARC_PROF_WAKE_NARROW=1` (lane v10-rwake): the narrowed reads alone. The trigger set of a
                                // continuous assignment is its whole read set (every select of `d_n[i]` reads all of `d_n`), so
                                // with it no change of a wide variable is ever "slice only" and the class says nothing about
                                // the mark grain.
                                let trig = if std::env::var_os("CARC_PROF_WAKE_NARROW").is_some() {
                                    None
                                } else {
                                    Some(un.trigger.iter())
                                };
                                for acc in rset.iter().chain(trig.into_iter().flatten()) {
                                    if let carc_analyze::slots::SlotKind::Var(vv) =
                                        &da.slots.slots[acc.slot].kind
                                        && vv.index() == v
                                    {
                                        found = true;
                                        list.push((acc.lo, acc.hi));
                                    }
                                }
                            }
                            if !found {
                                all = true;
                            }
                        }
                    }
                    list.sort_unstable();
                    list.dedup();
                    if all {
                        list.clear();
                    }
                    let body: String = list.iter().map(|(l, h)| format!("({l},{h}),")).collect();
                    ivs.push(format!("&[{body}]"));
                }
                let outv: Vec<usize> = outs.iter().copied().filter(|v| !is_arr(*v)).collect();
                let allw: Vec<usize> = written
                    .iter()
                    .copied()
                    .filter(|v| !is_arr(*v) && !fuse_locals[c].contains(v))
                    .collect();
                let wk_ext = |t: &str, v: usize| -> String {
                    match crate::fast::plane_x(v) {
                        Some((x, _, _)) => format!(
                            "{t}.extend_from_slice(wk_raw(&s.qv{v})); {t}.extend_from_slice(wk_raw(&{x})); "
                        ),
                        None => format!("{t}.extend_from_slice(wk_raw(&s.v{v})); "),
                    }
                };
                // one source per plane: a split two-plane variable is two (value plane, unknown plane)
                let mut rsrc: Vec<(usize, String, usize, &str)> = Vec::new();
                for (k, v) in rvars.iter().enumerate() {
                    if let Some((x, _, _)) = crate::fast::plane_x(*v) {
                        rsrc.push((*v, format!("wk_raw(&s.qv{v})"), k, "#v"));
                        rsrc.push((*v, format!("wk_raw(&{x})"), k, "#x"));
                    } else if is_arr(*v) {
                        rsrc.push((*v, format!("wk_raw_s(&s.v{v}[..])"), k, ""));
                    } else {
                        rsrc.push((*v, format!("wk_raw(&s.v{v})"), k, ""));
                    }
                }
                let base = wk.total;
                wk.total += 13 + 6 * rsrc.len();
                let sr = outs.iter().any(|v| self_remark(*v));
                let mut line = format!("c {c} base {base} steps {lo}-{hi} sr {} r", u8::from(sr));
                for (v, _, k, sfx) in &rsrc {
                    let _ = write!(
                        line,
                        " {v}|{}{sfx}|{}|{}",
                        d.defs[top_def].vars[carc_ir::VarId::new(*v)].name,
                        nat_top.get(v).copied().unwrap_or(0),
                        ivs[*k].trim_start_matches("&[").trim_end_matches(']')
                    );
                }
                wk.map.push_str(&line);
                wk.map.push('\n');
                for i in lo..hi {
                    let _ = write!(wk.steps, "s {c} {i}");
                    for x in &ios[i].0 {
                        if let Some(v) = var_of(x) {
                            let _ = write!(wk.steps, " {v}");
                        }
                    }
                    wk.steps.push_str(" w");
                    for x in &ios[i].1 {
                        if let Some(v) = var_of(x) {
                            let _ = write!(wk.steps, " {v}");
                        }
                    }
                    for u in dsteps[i].units() {
                        let _ = write!(
                            wk.steps,
                            " u{}_{}",
                            insts[&u.inst].def.index(),
                            u.unit.index()
                        );
                    }
                    wk.steps.push('\n');
                }
                let mut w = String::new();
                let _ = write!(
                    w,
                    "let wb = unsafe {{ &mut *std::ptr::addr_of_mut!(WKB{c}) }}; let wfirst = wb.is_empty(); let mut wofs = 0usize; let mut vr = [0u8; {}]; ",
                    rsrc.len()
                );
                let _ = write!(
                    w,
                    "let wo = unsafe {{ &mut *std::ptr::addr_of_mut!(WKO{c}) }}; wo.clear(); "
                );
                for v in &outv {
                    w.push_str(&wk_ext("wo", *v));
                }
                let _ = write!(
                    w,
                    "let wo0 = wo.clone(); let wp = unsafe {{ &mut *std::ptr::addr_of_mut!(WKP{c}) }}; wp.clear(); "
                );
                for v in &allw {
                    w.push_str(&wk_ext("wp", *v));
                }
                let _ = write!(w, "let wp0 = wp.clone(); ");
                let mut cmp = String::new();
                let mut cpy = String::new();
                for (k, (_, src, ik, _)) in rsrc.iter().enumerate() {
                    let _ = write!(
                        cmp,
                        "{{ let r = {src}; if wfirst {{ wb.extend_from_slice(r); }} else {{ vr[{k}] = wk_cmp(r, &wb[wofs..wofs + r.len()], {}); }} wofs += r.len(); }} ",
                        ivs[*ik]
                    );
                    let _ = write!(
                        cpy,
                        "{{ let r = {src}; wb[wofs..wofs + r.len()].copy_from_slice(r); wofs += r.len(); }} "
                    );
                }
                w.push_str(&cmp);
                let _ = write!(w, "dc{c}b(s, k); ");
                let _ = write!(
                    w,
                    "wo.clear(); wofs = 0; let wo = unsafe {{ &mut *std::ptr::addr_of_mut!(WKO{c}) }}; "
                );
                for v in &outv {
                    w.push_str(&wk_ext("wo", *v));
                }
                let _ = write!(w, "wp.clear(); ");
                for v in &allw {
                    w.push_str(&wk_ext("wp", *v));
                }
                let _ = write!(
                    w,
                    "let chg2 = (*wp != wp0) as usize; let chg = (*wo != wo0) as usize; let st = if chg == 1 {{ 0 }} else if chg2 == 1 {{ 1 }} else {{ 2 }}; let cls = if wfirst {{ 3 }} else {{ vr.iter().copied().max().unwrap_or(0) as usize }}; wk_reg(); WKC[{base}].fetch_add(1, Ordering::Relaxed); WKC[{base} + 1 + cls * 3 + st].fetch_add(1, Ordering::Relaxed); let nreal = vr.iter().filter(|r| **r == 2).count(); {{ let mut hm = 0u64; for (k, r) in vr.iter().enumerate().take(64) {{ if *r == 2 {{ hm |= 1u64 << k; }} }} if cls == 2 {{ let h = unsafe {{ &mut *std::ptr::addr_of_mut!(WKH) }}; let e = h.get_or_insert_with(Default::default).entry(({base}usize, hm)).or_insert((0u64, 0u64)); e.0 += 1; if st == 2 {{ e.1 += 1; }} }} }} for (k, r) in vr.iter().enumerate() {{ let b = {base} + 13 + 6 * k; if *r == 2 {{ WKC[b].fetch_add(1, Ordering::Relaxed); if st == 2 {{ WKC[b + 1].fetch_add(1, Ordering::Relaxed); }} if nreal == 1 {{ WKC[b + 4].fetch_add(1, Ordering::Relaxed); if st == 2 {{ WKC[b + 5].fetch_add(1, Ordering::Relaxed); }} }} }} else if *r == 1 {{ WKC[b + 2].fetch_add(1, Ordering::Relaxed); if st == 2 {{ WKC[b + 3].fetch_add(1, Ordering::Relaxed); }} }} }} "
                );
                w.push_str(&cpy);
                let _ = writeln!(
                    code,
                    "static mut WKB{c}: Vec<u8> = Vec::new();\nstatic mut WKO{c}: Vec<u8> = Vec::new();\nstatic mut WKP{c}: Vec<u8> = Vec::new();\n#[inline(never)]\n#[allow(unused_variables, unused_assignments, unused_mut, static_mut_refs)]\nfn dc{c}(s: &mut D{tdi}, k: &mut Kernel<World>) {{ {w} }}\n"
                );
                functions += 1;
                fname = format!("dc{c}b");
            }
            // Lane v10-hotsel: the recorder build wraps every cluster in `xres::cl_enter` / `xres::cl_leave` (runs with a slow mark are slow)
            if prof_wake.is_none()
                && fname == format!("dc{c}")
                && std::env::var_os("CARC_XCL_STATS").is_none()
                && std::env::var_os("CARC_XWAKE").is_none()
                && crate::xres::recorder_wanted()
                && !crate::tiers::active()
            {
                let _ = writeln!(
                    code,
                    // (only the recorder build keeps the wrapper out of line: elsewhere it is the cluster itself, inlined as before)
                    "#[cfg_attr(carc_xres, inline(never))]\n#[cfg_attr(not(carc_xres), inline(always))]\n#[allow(unused_variables, unused_assignments, unused_mut)]\nfn dc{c}(s: &mut D{tdi}, k: &mut Kernel<World>) {{ #[cfg(carc_xres)] carcilator_rt::native::xres::cl_enter(); dc{c}b(s, k); #[cfg(carc_xres)] carcilator_rt::native::xres::cl_leave({c}); }}\n"
                );
                functions += 1;
                fname = format!("dc{c}b");
            }
            // `CARC_XWAKE=<c1,c2,..|all>` (generation time, measurement only): the clusters named get a wrapper that
            // compares the planes of their inputs with those of the previous run (`quad::xw_enter`/`xw_leave`)
            if prof_wake.is_none()
                && let Ok(sel) = std::env::var("CARC_XWAKE")
                && (sel == "all" || sel.split(',').any(|x| x.trim().parse() == Ok(c)))
            {
                let plane_x = |v: usize| -> String {
                    crate::fast::plane_x(v).map_or("&[]".to_string(), |(x, _, _)| {
                        format!("carcilator_rt::native::quad::xw_raw(&{x})")
                    })
                };
                let plane_v = |v: usize| -> String {
                    format!(
                        "carcilator_rt::native::quad::xw_raw(&{})",
                        crate::fast::plane_val(v)
                    )
                };
                let planes = |v: usize| -> String { format!("({}, {})", plane_v(v), plane_x(v)) };
                let mut rs: BTreeSet<usize> = BTreeSet::new();
                for io in &ios[lo..hi] {
                    rs.extend(io.0.iter().filter_map(|x| var_of(x)));
                }
                let rv: Vec<usize> = rs
                    .into_iter()
                    .filter(|v| !fuse_locals[c].contains(v) && !is_arr(*v))
                    .collect();
                let wv: Vec<usize> = written
                    .iter()
                    .copied()
                    .filter(|v| !is_arr(*v) && !fuse_locals[c].contains(v))
                    .collect();
                let names: String = rv
                    .iter()
                    .map(|v| format!("{:?},", d.defs[top_def].vars[carc_ir::VarId::new(*v)].name))
                    .collect();
                let ins: String = rv.iter().map(|v| format!("{},", planes(*v))).collect();
                let snap: String = wv
                    .iter()
                    .map(|v| {
                        format!(
                            "o.extend_from_slice({}); o.extend_from_slice({}); ",
                            plane_v(*v),
                            plane_x(*v)
                        )
                    })
                    .collect();
                let _ = writeln!(
                    code,
                    "#[inline(never)]\n#[allow(unused_variables, unused_assignments, unused_mut)]\nfn dc{c}(s: &mut D{tdi}, k: &mut Kernel<World>) {{ const NM: &[&str] = &[{names}]; carcilator_rt::native::quad::xw_enter({c}, NM, &[{ins}]); let pre = {{ let mut o: Vec<u8> = Vec::new(); {snap}o }}; dc{c}b(s, k); let post = {{ let mut o: Vec<u8> = Vec::new(); {snap}o }}; carcilator_rt::native::quad::xw_leave({c}, pre != post); }}\n"
                );
                functions += 1;
                fname = format!("dc{c}b");
            }
            // `CARC_BACKEDGE_CHECK=1` (generation time, a checking build): a cluster whose variable-level backward edges the
            // bit-level rule all dropped (`bit_back`; a cluster that keeps one reruns when it changed, and then a second pass
            // may legitimately change the others) runs its body twice, and the second run must change none of the variables the
            // cluster writes (a pass that finds something to change is a wake the rule lost).
            if prof_wake.is_none()
                && fname == format!("dc{c}")
                && std::env::var_os("CARC_BACKEDGE_CHECK").is_some()
                && written.iter().any(|v| self_vl(*v) && !self_remark(*v))
                && !written.iter().any(|v| self_remark(*v))
            {
                let wv: Vec<usize> = written
                    .iter()
                    .copied()
                    .filter(|v| !is_arr(*v) && !fuse_locals[c].contains(v))
                    .collect();
                let snap: String = wv
                    .iter()
                    .map(|v| match crate::fast::plane_x(*v) {
                        Some((x, _, _)) => format!(
                            "o.push((carcilator_rt::native::quad::xw_raw(&s.qv{v}).to_vec(), carcilator_rt::native::quad::xw_raw(&{x}).to_vec())); "
                        ),
                        None => format!(
                            "o.push((carcilator_rt::native::quad::xw_raw(&s.v{v}).to_vec(), Vec::new())); "
                        ),
                    })
                    .collect();
                let names: String = wv
                    .iter()
                    .map(|v| format!("{:?},", d.defs[top_def].vars[carc_ir::VarId::new(*v)].name))
                    .collect();
                let _ = writeln!(
                    code,
                    "#[inline(never)]\n#[allow(unused_variables, unused_assignments, unused_mut)]\nfn dc{c}(s: &mut D{tdi}, k: &mut Kernel<World>) {{ const NM: &[&str] = &[{names}]; dc{c}b(s, k); let pre = {{ let mut o: Vec<(Vec<u8>, Vec<u8>)> = Vec::new(); {snap}o }}; dc{c}b(s, k); let post = {{ let mut o: Vec<(Vec<u8>, Vec<u8>)> = Vec::new(); {snap}o }}; if pre != post {{ for (i, (a, b)) in pre.iter().zip(post.iter()).enumerate() {{ if a != b {{ eprintln!(\"BACKEDGE-CHECK: cluster {c} changed {{}} on a second pass: value plane {{:x?}} -> {{:x?}}, unknown plane {{:x?}} -> {{:x?}}\", NM[i], a.0, b.0, a.1, b.1); }} }} std::process::abort(); }} }}\n"
                );
                functions += 1;
                fname = format!("dc{c}b");
            }
            // `#[inline(DCI)]` is resolved after the loop, when the total size is known (`dw_ffs_on`)
            let inl = if fname == format!("dc{c}")
                && dc_inline_on()
                && cluster_steps() <= DC_INLINE_STEPS
                && a.len() <= dc_inline_max()
                && *dw_inl.entry(c / 64).or_default() + a.len() <= dw_inline_budget()
            {
                *dw_inl.entry(c / 64).or_default() += a.len();
                "DCI"
            } else {
                "never"
            };
            // `CARC_XCL_STATS` (measurement): whether a slow run of the cluster set any change flag at all
            let (xs_head, xs_tail) =
                if std::env::var_os("CARC_XCL_STATS").is_some() && a.contains("xs_slow = true;") {
                    let mut fl: Vec<String> = Vec::new();
                    for (i, _) in a.match_indices("let mut f") {
                        let n: String = a[i + 9..]
                            .chars()
                            .take_while(|ch| ch.is_ascii_digit())
                            .collect();
                        if !n.is_empty()
                            && a[i + 9 + n.len()..].starts_with(" = false;")
                            && !fl.contains(&n)
                        {
                            fl.push(n);
                        }
                    }
                    let mut any: Vec<String> = fl.iter().map(|n| format!("f{n}")).collect();
                    if a.contains("let mut xf = false;") {
                        any.push("xf".to_string());
                    }
                    let any = if any.is_empty() {
                        "true".to_string()
                    } else {
                        any.join(" || ")
                    };
                    (
                        "let mut xs_slow = false; ".to_string(),
                        format!(
                            " if xs_slow {{ carcilator_rt::native::quad::xs_cl_chg({c}, {any}); }}"
                        ),
                    )
                } else {
                    (String::new(), String::new())
                };
            let _ = writeln!(
                code,
                "#[inline({inl})]\n#[allow(unused_variables, unused_assignments, unused_mut)]\nfn {fname}(s: &mut D{tdi}, k: &mut Kernel<World>) {{ {xs_head}{cnt}{a}{xs_tail} }}\n"
            );
            functions += 1;
            {
                // Unconditional execution (`hot.rs`) is the same as skipping only for a cluster that is
                // a pure function of what it reads: plain combinational units without side effects
                // (a Level unit and a latch keep a memo), no array output (those mark their readers on
                // every run), no loop, no output read before its last writer.
                let safe = cl_bf
                    && fixed.is_empty()
                    && la_c.is_empty()
                    && !(lo..hi).any(|i| lm_bit.contains_key(&i))
                    && outs.iter().all(|v| !self_remark(*v))
                    && dsteps[lo..hi].iter().all(|st| match st {
                        CombStep::Unit(u) => {
                            let un = &an.defs[insts[&u.inst].def].units[u.unit];
                            let f = &un.flags;
                            un.class == carc_analyze::UnitClass::Comb
                                && !(f.suspends
                                    || f.side_effects
                                    || f.opaque_calls
                                    || f.dpi
                                    || f.dpi_call
                                    || f.forces
                                    || f.forks
                                    || f.finishes)
                                && un.writes_nba.is_empty()
                        }
                        CombStep::Loop { .. } => false,
                    });
                let mut rd: BTreeSet<usize> = BTreeSet::new();
                for io in &ios[lo..hi] {
                    rd.extend(io.0.iter().filter_map(|x| var_of(x)));
                }
                cl_info.push(crate::hot::ClInfo {
                    reads: rd.difference(&written).copied().collect(),
                    writes: written.iter().copied().collect(),
                    cost: a.len(),
                    safe,
                });
            }
            cl_calls.push(format!(
                "    if s.dm[{}] & {:#x}u64 != 0 {{ s.dm[{}] &= !{:#x}u64; dc{c}(s, k); }}",
                c / 64,
                1u64 << (c % 64),
                c / 64,
                1u64 << (c % 64)
            ));
        }
        let dw_ffs =
            dw_ffs_on() && dispatch_seq_dw(cl_calls.len()) && cl_calls.len() > dw_ffs_min();
        if std::env::var_os("CARC_DW_FFS_LOG").is_some() {
            eprintln!("dw_ffs: {} clusters, table walk {dw_ffs}", cl_calls.len());
        }
        code = code.replace(
            "#[inline(DCI)]",
            if dw_ffs {
                "#[inline(never)]"
            } else {
                "#[inline(always)]"
            },
        );
        if prof_cl || prof_step || prof_wake.is_some() || prof_wc {
            // one import for the three measurement dumps (`CARC_PROF_CL`, `_STEP`, `_WAKE`)
            code.push_str("use std::sync::atomic::{AtomicU64, Ordering};\n");
        }
        if let (true, Some(p)) = (prof_cl, prof_cl_path.as_ref()) {
            let _ = std::fs::write(p, &cl_map);
            let out = format!("{}.counts", p.to_string_lossy());
            let outw = format!("{}.words", p.to_string_lossy());
            let ncl2 = 2 * ncl;
            let _ = writeln!(
                code,
                "static CCNT: [AtomicU64; {}] = [const {{ AtomicU64::new(0) }}; {}];\nstatic WCNT: [AtomicU64; {dirty_nw}] = [const {{ AtomicU64::new(0) }}; {dirty_nw}];\nstatic CCREG: AtomicU64 = AtomicU64::new(0);\nfn ccdump() {{\n    let mut o = String::new();\n    for c in 0..{ncl} {{ o.push_str(&format!(\"{{c}} {{}} {{}} {{}}\\n\", CCNT[2 * c].load(Ordering::Relaxed), CCNT[2 * c + 1].load(Ordering::Relaxed), CCNT[{ncl2} + c].load(Ordering::Relaxed))); }}\n    let _ = std::fs::write({out:?}, o);\n    let mut o = String::from(\"clusters {ncl}\\n\");\n    for w in 0..{dirty_nw} {{ o.push_str(&format!(\"{{w}} {{}}\\n\", WCNT[w].load(Ordering::Relaxed))); }}\n    let _ = std::fs::write({outw:?}, o);\n}}\nfn cc_reg() {{ if CCREG.swap(1, Ordering::Relaxed) == 0 {{ carcilator_rt::native::kernel::at_exit(ccdump); }} }}\n",
                3 * ncl,
                3 * ncl
            );
        }
        if let (true, Some(p)) = (prof_wc, prof_wc_path.as_ref()) {
            let _ = std::fs::write(p, &wc_map);
            let out = format!("{}.wc", p.to_string_lossy());
            let n = wc_n.max(1);
            let _ = writeln!(
                code,
                r#"static WCC: [AtomicU64; {m}] = [const {{ AtomicU64::new(0) }}; {m}];
static WCREG: AtomicU64 = AtomicU64::new(0);
fn wcdump() {{
    let mut o = String::new();
    for i in 0..{n} {{ o.push_str(&format!("{{i}} {{}} {{}}\n", WCC[2 * i].load(Ordering::Relaxed), WCC[2 * i + 1].load(Ordering::Relaxed))); }}
    let _ = std::fs::write({out:?}, o);
}}
#[inline(always)]
fn wcc(i: usize, x: bool) -> bool {{
    if WCREG.swap(1, Ordering::Relaxed) == 0 {{ carcilator_rt::native::kernel::at_exit(wcdump); }}
    WCC[2 * i].store(WCC[2 * i].load(Ordering::Relaxed) + 1, Ordering::Relaxed);
    WCC[2 * i + 1].store(WCC[2 * i + 1].load(Ordering::Relaxed) + u64::from(x), Ordering::Relaxed);
    x
}}
#[inline(always)]
fn wcb(i: usize, m: u64) -> u64 {{ wcc(i, m != 0); m }}
"#,
                m = 2 * n
            );
        }
        if let (true, Some(p)) = (prof_step, prof_step_path.as_ref()) {
            let _ = std::fs::write(p, &step_map);
            let out = format!("{}.stepc", p.to_string_lossy());
            let n = dsteps.len().max(1);
            let _ = writeln!(
                code,
                r#"static STEPC: [AtomicU64; {n}] = [const {{ AtomicU64::new(0) }}; {n}];
static STEPREG: AtomicU64 = AtomicU64::new(0);
fn stepdump() {{
    let mut o = String::new();
    for i in 0..{n} {{ let x = STEPC[i].load(Ordering::Relaxed); if x != 0 {{ o.push_str(&format!("{{i}} {{x}}\n")); }} }}
    let _ = std::fs::write({out:?}, o);
}}
fn step_reg() {{ if STEPREG.swap(1, Ordering::Relaxed) == 0 {{ carcilator_rt::native::kernel::at_exit(stepdump); }} }}
fn st_raw<T>(x: &T) -> &[u8] {{ unsafe {{ std::slice::from_raw_parts(x as *const T as *const u8, std::mem::size_of::<T>()) }} }}
fn wk_h(b: &[u8]) -> u64 {{
    let mut h = 0xcbf29ce484222325u64;
    let mut it = b.chunks_exact(8);
    for c in &mut it {{ h = (h ^ u64::from_le_bytes(c.try_into().unwrap())).wrapping_mul(0x100000001b3).rotate_left(23); }}
    for &x in it.remainder() {{ h = (h ^ u64::from(x)).wrapping_mul(0x100000001b3); }}
    h
}}
"#
            );
        }
        if let (Some(wk), Some(p)) = (prof_wake.as_ref(), prof_wake_path.as_ref()) {
            let _ = std::fs::write(p, &wk.map);
            let _ = std::fs::write(format!("{}.steps", p.to_string_lossy()), &wk.steps);
            let out = format!("{}.wake", p.to_string_lossy());
            let _ = writeln!(
                code,
                r#"static WKC: [AtomicU64; {n}] = [const {{ AtomicU64::new(0) }}; {n}];
static WKREG: AtomicU64 = AtomicU64::new(0);
static mut WKH: Option<std::collections::HashMap<(usize, u64), (u64, u64)>> = None;
fn wkdump() {{
    let mut o = String::new();
    for i in 0..{n} {{ let x = WKC[i].load(Ordering::Relaxed); if x != 0 {{ o.push_str(&format!("{{i}} {{x}}\n")); }} }}
    let _ = std::fs::write({out:?}, o);
    let mut h = String::new();
    if let Some(m) = unsafe {{ (*std::ptr::addr_of!(WKH)).as_ref() }} {{ for ((b, k), (r, w)) in m {{ h.push_str(&format!("{{b}} {{k:x}} {{r}} {{w}}\n")); }} }}
    let _ = std::fs::write(format!("{{}}.hist", {out:?}), h);
}}
fn wk_reg() {{ if WKREG.swap(1, Ordering::Relaxed) == 0 {{ carcilator_rt::native::kernel::at_exit(wkdump); }} }}
fn wk_raw<T>(x: &T) -> &[u8] {{ unsafe {{ std::slice::from_raw_parts(x as *const T as *const u8, std::mem::size_of::<T>()) }} }}
fn wk_raw_s<T>(x: &[T]) -> &[u8] {{ unsafe {{ std::slice::from_raw_parts(x.as_ptr() as *const u8, std::mem::size_of_val(x)) }} }}
fn wk_cmp(cur: &[u8], last: &[u8], iv: &[(u64, u64)]) -> u8 {{
    if cur == last {{ return 0; }}
    if iv.is_empty() {{ return 2; }}
    for (i, (a, b)) in cur.iter().zip(last.iter()).enumerate() {{
        let d = a ^ b;
        if d == 0 {{ continue; }}
        let b0 = (i as u64) * 8;
        for &(lo, hi) in iv {{
            if hi <= b0 || lo >= b0 + 8 {{ continue; }}
            let l = lo.max(b0) - b0;
            let h = hi.min(b0 + 8) - b0;
            let m = (((1u16 << h) - 1) & !((1u16 << l) - 1)) as u8;
            if d & m != 0 {{ return 2; }}
        }}
    }}
    1
}}
"#,
                n = wk.total.max(1)
            );
        }
        if let (Some(o), Some(p)) = (skip_masks_out.as_ref(), std::env::var_os("CARC_SKIP_MASKS")) {
            let _ = std::fs::write(p, o);
        }
        // A word of dirty bits: visit the set bits in ascending order, a bit set by a cluster at a
        // higher position in the same pass is seen in that pass, one at a lower position in the next
        // (what a scan over the 64 bits did, without testing the clear ones). `CARC_OLD_DW=1`
        // (generation time) keeps the scan for an A/B run.
        let old_dw = std::env::var_os("CARC_OLD_DW").is_some();
        // Loops through arrays iterate to quiescence: a bounded number of passes (the
        // `--converge-limit`), then DIDNOTCONVERGE naming the loop (`dirty_fail`).
        let bounded = !array_loop_names.is_empty();
        let lim = sch.options.converge_limit;
        if bounded {
            let mut unit_loop: HashMap<(usize, usize), usize> = HashMap::new();
            for (li, (_, us)) in array_loop_names.iter().enumerate() {
                for u in us {
                    unit_loop.insert(*u, li);
                }
            }
            let mut by_cluster: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
            for (i, st) in dsteps.iter().enumerate() {
                if let CombStep::Unit(u) = st
                    && let Some(li) = unit_loop.get(&(u.inst.index(), u.unit.index()))
                {
                    by_cluster.entry(cl_of[i]).or_default().insert(*li);
                }
            }
            let mut arms = String::new();
            for (c, lis) in &by_cluster {
                let li = lis.iter().next().expect("one loop");
                let _ = writeln!(arms, "        {c} => {:?},", array_loop_names[*li].0);
            }
            let _ = writeln!(
                code,
                "#[cold]\n#[inline(never)]\nfn dirty_fail(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    let mut what = \"\";\n    'f: for w in 0..{dirty_nw} {{\n        for b in 0..64usize {{\n            if s.dm[w] >> b & 1 != 0 {{\n                what = match w * 64 + b {{\n{arms}        _ => \"\",\n                }};\n                if !what.is_empty() {{ break 'f; }}\n            }}\n        }}\n    }}\n    s.dm = [0; {dirty_nw}];\n    k.fail(format!(\"DIDNOTCONVERGE: combinational logic ({{what}}) did not converge after '--converge-limit' of {lim} tries\"));\n}}\n"
            );
            functions += 1;
        }
        // The dispatch of a dirty word is one indirect call through a table of the cluster
        // functions (a `match` is an indirect jump, a direct call and a jump back, and 64 arms of
        // code per word: EL2 dhry L1i misses 6.3 M -> 3.5 M). `CARC_DW_MATCH=1` (generation time)
        // keeps the `match` for an A/B run.
        let dw_table = std::env::var_os("CARC_DW_MATCH").is_none();
        let dw_group = dw_group_bits();
        // Clusters that run without the test of their dirty bit (`hot.rs`), for the bit-test words.
        let cl_hot: Vec<bool> = if old_dw || !dispatch_seq_dw(cl_calls.len()) {
            vec![false; cl_calls.len()]
        } else {
            let h = hot_clusters(&cl_info);
            if prof_cl { vec![false; h.len()] } else { h }
        };
        // the passes over a word, counted by a `CARC_PROF_CL` build (the tests of each cluster's bit)
        let prof_w = if prof_cl {
            "        WCNT[{w}].store(WCNT[{w}].load(Ordering::Relaxed) + 1, Ordering::Relaxed);\n"
        } else {
            ""
        };
        for (w, chunk) in cl_calls.chunks(64).enumerate() {
            if old_dw {
                let _ = writeln!(
                    code,
                    "#[inline(never)]\nfn dw{w}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n  while s.dm[{w}] != 0 {{\n{}\n  }}\n}}\n",
                    chunk.join("\n")
                );
            } else if dispatch_seq_dw(cl_calls.len()) && !dw_ffs {
                // the clusters of the word in bit order, each behind its own
                // test of the dirty bit (a direct call behind a conditional branch) instead of an
                // indirect call through a table that is indexed by the first dirty bit
                let (bd, bc) = if bounded {
                    (
                        "    let mut np = 0u32;\n",
                        format!(
                            "        np += 1;\n        if np > {lim} {{ dirty_fail(s, k); return; }}\n"
                        ),
                    )
                } else {
                    ("", String::new())
                };
                let mut body = String::new();
                // Groups of `dw_group` bits behind one test (the word is sparse: BlackParrot runs
                // about 15 % of its clusters per cycle, so most groups are empty and their tests are
                // skipped). A group is tested when its first bit is reached, in bit order, so a
                // mark that an earlier group's cluster sets in a later group is still seen, and a
                // mark into an earlier bit is picked up by the next pass of the word as before.
                // A group that holds an unconditional cluster is not skipped.
                let g = dw_group.max(1);
                for g0 in (0..chunk.len()).step_by(g) {
                    let g1 = (g0 + g).min(chunk.len());
                    let skip = g > 1 && g1 - g0 > 1 && !(g0..g1).any(|b| cl_hot[w * 64 + b]);
                    let ind = if skip {
                        let gm = (g0..g1).fold(0u64, |m, b| m | (1u64 << b));
                        let _ = writeln!(body, "        if s.dm[{w}] & {gm:#x}u64 != 0 {{");
                        "    "
                    } else {
                        ""
                    };
                    for b in g0..g1 {
                        if cl_hot[w * 64 + b] {
                            let _ = writeln!(
                                body,
                                "        {ind}s.dm[{w}] &= !{bit:#x}u64; dc{}(s, k);",
                                w * 64 + b,
                                bit = 1u64 << b
                            );
                            continue;
                        }
                        let _ = writeln!(
                            body,
                            "        {ind}if s.dm[{w}] & {bit:#x}u64 != 0 {{ s.dm[{w}] &= !{bit:#x}u64; dc{}(s, k); }}",
                            w * 64 + b,
                            bit = 1u64 << b
                        );
                    }
                    if skip {
                        body.push_str("        }\n");
                    }
                }
                let pw = prof_w.replace("{w}", &w.to_string());
                let _ = writeln!(
                    code,
                    "#[inline(never)]\nfn dw{w}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{bd}    while s.dm[{w}] != 0 {{\n{pw}{bc}{body}    }}\n}}\n"
                );
            } else if dw_table {
                let tab: String = (0..chunk.len())
                    .map(|b| format!("dc{}, ", w * 64 + b))
                    .collect();
                let (bd, bc) = if bounded {
                    (
                        "    let mut np = 0u32;\n",
                        format!(
                            "        np += 1;\n        if np > {lim} {{ dirty_fail(s, k); return; }}\n"
                        ),
                    )
                } else {
                    ("", String::new())
                };
                let pw = prof_w.replace("{w}", &w.to_string());
                let _ = writeln!(
                    code,
                    "static DT{w}: [fn(&mut D{tdi}, &mut Kernel<World>); {}] = [{tab}];\n#[inline(never)]\nfn dw{w}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{bd}    while s.dm[{w}] != 0 {{\n{pw}{bc}        let mut hi = u64::MAX;\n        loop {{\n            let m = s.dm[{w}] & hi;\n            if m == 0 {{\n                break;\n            }}\n            let b = m.trailing_zeros() as usize;\n            s.dm[{w}] &= !(1u64 << b);\n            DT{w}[b](s, k);\n            hi = !1u64 << b;\n        }}\n    }}\n}}\n",
                    chunk.len()
                );
            } else {
                let arms: String = (0..chunk.len())
                    .map(|b| format!("        {b} => dc{}(s, k),\n", w * 64 + b))
                    .collect();
                let (bd, bc) = if bounded {
                    (
                        "    let mut np = 0u32;\n",
                        format!(
                            "        np += 1;\n        if np > {lim} {{ dirty_fail(s, k); return; }}\n"
                        ),
                    )
                } else {
                    ("", String::new())
                };
                let _ = writeln!(
                    code,
                    "#[inline(never)]\nfn dw{w}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{bd}    while s.dm[{w}] != 0 {{\n{bc}        let mut pos = 0u32;\n        loop {{\n            let m = s.dm[{w}] & (u64::MAX << pos);\n            if m == 0 {{\n                break;\n            }}\n            let b = m.trailing_zeros();\n            s.dm[{w}] &= !(1u64 << b);\n            match b {{\n{arms}                _ => {{}}\n            }}\n            if b == 63 {{\n                break;\n            }}\n            pos = b + 1;\n        }}\n    }}\n}}\n"
                );
            }
            functions += 1;
        }
        let cnt1 = if prof_gen {
            "    k.counts[1] += 1;\n"
        } else {
            ""
        };
        let ccreg = if prof_cl { "    cc_reg();\n" } else { "" };
        let mut pass = String::new();
        // `CARC_DW_UNSAFE=skipword` (generation time, UNSOUND, for the reducer that proves the dispatch visits every word):
        // the last word of dirty bits is never walked.
        let skip_w = std::env::var("CARC_DW_UNSAFE")
            .is_ok_and(|v| v == "skipword")
            .then(|| dirty_nw.saturating_sub(1));
        for w in 0..dirty_nw {
            if skip_w == Some(w) {
                continue;
            }
            let _ = writeln!(
                pass,
                "        if s.dm[{w}] != 0 {{ any = true; dw{w}(s, k); }}"
            );
        }
        let (rd, rc) = if bounded {
            (
                "    let mut np = 0u32;\n",
                format!("        np += 1;\n        if np > {lim} {{ dirty_fail(s, k); break; }}\n"),
            )
        } else {
            ("", String::new())
        };
        let _ = writeln!(
            code,
            "#[inline(never)]\nfn run_dirty_go(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{cnt1}{rd}{ccreg}    loop {{\n        #[allow(unused_mut)] let mut any = false;\n{pass}        if !any {{ break; }}\n{rc}    }}\n}}\n"
        );
        // The empty call is the common one (a clock edge stores an input that marks no cluster: the first pass of a static
        // evaluation): the test is inline, the pass loop out of line. Not with the profiling counters, which count calls.
        let any_dirty = (0..dirty_nw)
            .map(|w| format!("s.dm[{w}]"))
            .collect::<Vec<_>>()
            .join(" | ");
        let _ = writeln!(
            code,
            "#[inline(always)]\nfn run_dirty(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    if {} {{\n        run_dirty_go(s, k);\n    }}\n}}\n",
            if prof_gen
                || prof_cl
                || dirty_nw == 0
                || dirty_nw > 4
                || std::env::var_os("CARC_NO_EMPTY_GUARD").is_some()
            {
                "true".to_string()
            } else {
                format!("({any_dirty}) != 0")
            }
        );
        functions += 1;
        let _ = writeln!(
            code,
            "#[inline(always)]\nfn eval_post(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    run_dirty(s, k);\n}}\n"
        );
    } else {
        let post_refs: Vec<&CombStep> = post_list.iter().collect();
        let post_body = steps(&post_refs, "post", &mut code, &mut functions);
        for v in &comb_in {
            let seed: BTreeSet<String> = std::iter::once(format!("s.v{v}")).collect();
            let l = closure(&both, &seed);
            let refs: Vec<&CombStep> = l.iter().collect();
            let body = steps(&refs, &format!("in{v}_"), &mut code, &mut functions);
            let _ = writeln!(
                in_fns,
                "#[inline(never)]\nfn ein{v}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{body}\n}}\n"
            );
            functions += 1;
        }
        code.push_str(&in_fns);
        code.push_str(&format!(
            "#[inline(never)]\nfn eval_post(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{post_body}\n}}\n"
        ));
        functions += 1;
    }
    // (the table block of the counters of the bit sets moved after the clocked arms: their guards register sets too)
    let xchk = std::env::var_os("CARC_XB_CHECK").is_some() && crate::fast::xb_present();
    let xc = |w: &str| {
        if xchk {
            format!("xb_check(s, \"{w}\");\n")
        } else {
            String::new()
        }
    };
    let mut xcm = xc("eval");
    // `CARC_XCENSUS=1` (generation time, measurement only; lane v8-xlive): at the end of every evaluation the X-present bitmap is
    // sampled: per variable how many samples had its bit set and how many times it turned on / off between samples.
    if std::env::var_os("CARC_XCENSUS").is_some() && crate::fast::xb_present() {
        let mut names: BTreeMap<usize, String> = BTreeMap::new();
        for v in crate::fast::qsplit_vars()
            .iter()
            .map(|(v, _)| *v)
            .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
        {
            if let Some(b) = crate::fast::xbit(v) {
                names.insert(
                    b,
                    d.defs[top_def].vars[carc_ir::VarId::new(v)]
                        .name
                        .to_string(),
                );
            }
        }
        let nb = names.keys().next_back().map_or(0, |b| b + 1);
        let mut tab = vec![String::from("\"\""); nb];
        for (b, n) in &names {
            tab[*b] = format!("{n:?}");
        }
        let _ = writeln!(
            code,
            "static XC_NAMES: [&str; {nb}] = [{}];\n#[inline(never)]\nfn xcensus(s: &D{tdi}) {{ carcilator_rt::native::quad::xc_sample(&s.xb, &XC_NAMES); }}\n",
            tab.join(", ")
        );
        xcm.push_str("    xcensus(s);\n");
        // lane v9-xfield: the unknown planes of the variables whose bit is set, OR-ed over the samples (`XCMASK` at exit)
        let ents: Vec<String> = crate::fast::qsplit_vars()
            .iter()
            .filter_map(|(v, qw)| {
                let b = crate::fast::xbit(*v)?;
                let limbs = if *qw > crate::fast::MAX_QUAD {
                    format!("&s.qx{v}[..]")
                } else {
                    format!("&[s.qx{v} as u64, ((s.qx{v} as u128) >> 64) as u64]")
                };
                Some(format!(
                    "    if s.xb[{}] >> {} & 1 != 0 {{ carcilator_rt::native::quad::xc_mask({b}, {limbs}); }}\n",
                    b >> 3,
                    b & 7
                ))
            })
            .collect();
        let mut calls = String::new();
        for (k, c) in ents.chunks(256).enumerate() {
            let _ = writeln!(
                code,
                "#[inline(never)]\nfn xcm{k}(s: &D{tdi}) {{\n{}}}",
                c.concat()
            );
            let _ = writeln!(calls, "    xcm{k}(s);");
        }
        xcm.push_str(&format!(
            "    if carcilator_rt::native::quad::xc_want() {{\n{calls}    }}\n"
        ));
    }
    // The X-residency recorder (lane v10-xres, `docs/spikes/v10-xres.md`): per two-plane variable (and array) the table the
    // recorder reads and the functions that read the unknown planes. It exists only in a model built with
    // `--cfg carc_xres` (the instrumented self-profile build); a normal build contains none of it, and a recorded
    // run needs `CARC_XRES_OUT=<file>`.
    if crate::fast::xb_present() {
        let mut ents: Vec<(usize, usize, u32, usize)> = Vec::new(); // (bit, var, qw, array length or 0)
        for (v, qw) in crate::fast::qsplit_vars() {
            if let Some(b) = crate::fast::xbit(v) {
                ents.push((b, v, qw, 0));
            }
        }
        for (v, qw, n) in crate::fast::qarr_vars() {
            if let Some(b) = crate::fast::xbit(v) {
                ents.push((b, v, qw, n.max(1)));
            }
        }
        ents.sort_unstable();
        let name_of = |v: usize| {
            d.defs[top_def].vars[carc_ir::VarId::new(v)]
                .name
                .to_string()
        };
        let names: Vec<String> = ents.iter().map(|e| name_of(e.1)).collect();
        // `CARC_XRES_IN` / `set_xregion`: map a recording onto this plan
        let plan: Vec<(usize, &str, u32, u32)> = ents
            .iter()
            .zip(&names)
            .map(|(e, n)| (e.1, n.as_str(), e.2, e.3 as u32))
            .collect();
        crate::xres::map_plan(&plan);
        // `CARC_XB_REFRESH=<n>` (generation time, measurement): every n-th static evaluation, every set X-present bit of a scalar whose
        // unknown plane is all zero is cleared. Exact (the bitmap stays a superset); it sizes the cost of bits that stay set after their
        // variable became known (v11 analysis section 29).
        if let Some(every) = std::env::var("CARC_XB_REFRESH")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|n| *n > 0)
        {
            let mut arms: Vec<String> = Vec::new();
            for (b, v, qw, n) in &ents {
                if *n != 0 {
                    continue;
                }
                let zero = if *qw > crate::fast::MAX_QUAD {
                    format!("s.qx{v}.iter().all(|x| *x == 0)")
                } else {
                    format!("s.qx{v} == 0")
                };
                arms.push(format!(
                    "    if s.xb[{}] & {:#x} != 0 && {zero} {{ xbp(s, {b}, false); }}\n",
                    b >> 3,
                    1u8 << (b & 7)
                ));
            }
            let mut calls = String::new();
            for (k, c) in arms.chunks(256).enumerate() {
                let _ = writeln!(
                    code,
                    "#[inline(never)]\nfn xbr{k}(s: &mut D{tdi}) {{\n{}}}",
                    c.concat()
                );
                let _ = writeln!(calls, "        xbr{k}(s);");
            }
            let _ = writeln!(
                code,
                "#[inline(never)]\nfn xb_refresh(s: &mut D{tdi}) {{\n    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);\n    if N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % {every} == 0 {{\n{calls}    }}\n}}\n"
            );
            xcm.push_str("    xb_refresh(s);\n");
        }
        if crate::xres::recorder_wanted() {
            let rows: Vec<String> = ents
            .iter()
            .zip(&names)
            .map(|((b, _, qw, n), name)| {
                format!("carcilator_rt::native::xres::XVar {{ name: {name:?}, bit: {b}, qw: {qw}, len: {n} }}")
            })
            .collect();
            let _ = writeln!(
                code,
                "#[cfg(carc_xres)]\nstatic XR_VARS: [carcilator_rt::native::xres::XVar; {}] = [{}];",
                rows.len(),
                rows.join(",\n")
            );
            let (mut pl, mut ar): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
            for (i, (_, v, qw, n)) in ents.iter().enumerate() {
                if *n == 0 {
                    let limbs = if *qw > crate::fast::MAX_QUAD {
                        format!("out.extend_from_slice(&s.qx{v}[..]);")
                    } else {
                        format!("out.push(s.qx{v} as u64);")
                    };
                    pl.push(format!("        {i} => {{ {limbs} }}\n"));
                } else {
                    let body = if *qw > crate::fast::MAX_QUAD {
                        let k = crate::fast::kw(*qw);
                        format!(
                            "let u = &e[{k}..]; if u.iter().any(|x| *x != 0) {{ acc.add(j, u); }}"
                        )
                    } else {
                        format!("let u = (*e >> {qw}) as u64; if u != 0 {{ acc.add(j, &[u]); }}")
                    };
                    ar.push(format!(
                        "        {i} => for (j, e) in s.v{v}.iter().enumerate() {{ {body} }}\n"
                    ));
                }
            }
            for (what, arms, sig, args) in [
                ("xr_plane", &pl, "out: &mut Vec<u64>", "out"),
                (
                    "xr_arr",
                    &ar,
                    "acc: &mut carcilator_rt::native::xres::ArrAcc<'_>",
                    "acc",
                ),
            ] {
                let body = |a: &[String]| a.concat();
                let mut disp = String::new();
                for (k, c) in arms.chunks(128).enumerate() {
                    let _ = writeln!(
                        code,
                        "#[cfg(carc_xres)]\n#[inline(never)]\nfn {what}_{k}(s: &D{tdi}, i: usize, {sig}) {{\n    match i {{\n{}        _ => {{}}\n    }}\n}}",
                        body(c)
                    );
                    let _ = writeln!(disp, "        {k} => {what}_{k}(s, i, {args}),");
                }
                let _ = writeln!(
                    code,
                    "#[cfg(carc_xres)]\n#[inline(never)]\nfn {what}(s: &D{tdi}, i: usize, {sig}) {{\n    match i / 128 {{\n{disp}        _ => {{}}\n    }}\n}}"
                );
            }
            let _ = writeln!(
                code,
                "#[cfg(carc_xres)]\n#[inline(never)]\nfn xres_tick(s: &D{tdi}) {{ carcilator_rt::native::xres::tick(&s.xb, &XR_VARS, &|i, o| xr_plane(s, i, o), &|i, a| xr_arr(s, i, a)); }}\n"
            );
            xcm.push_str("    #[cfg(carc_xres)]\n    xres_tick(s);\n");
            let _ = writeln!(
                code,
                "#[cfg(carc_xres)]\n#[inline(never)]\nfn xres_mid(s: &D{tdi}) {{ carcilator_rt::native::xres::mid(&s.xb, &s.nb, &XR_VARS); }}\n"
            );
        }
    }
    // The comb/ico functions that contain settle loops take the kernel; keep one signature.
    let comb_fn = format!(
        "#[inline(never)]\nfn eval_comb(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{}\n{}}}\n",
        comb_body,
        xc("comb")
    );
    let ico_fn = format!(
        "#[inline(never)]\nfn eval_ico(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{}\n{}}}\n",
        ico_body,
        xc("ico")
    );
    code.push_str(&comb_fn);
    code.push_str(&ico_fn);
    functions += 2;

    // The variables the static units themselves write (clocked commits, comb steps after them): a
    // trigger that reads one can fire in the round after the one that wrote it.
    let mut moved_by_static: BTreeSet<String> = clocked_w.clone();
    for st in &post_list {
        moved_by_static.extend(step_io(st).1);
    }
    let moved_by_static_keyed = moved_keys_are_paths(&moved_by_static);
    // Per trigger source that static code can move: has it changed since the sample? Only then is
    // another round of sampling due (a round that cannot fire anything is skipped).
    let mut round_checks: Vec<String> = Vec::new();
    // Triggers and groups.
    let mut sample = String::new();
    let mut first = String::new();
    let mut first_post = String::new();
    let mut leader: HashMap<(Edge, String), usize> = HashMap::new();
    // the triggers sampled from the marks (`tg`): per source bit the statements sampling them, the
    // checks a round that may be due again runs, and the trigger set per word of the fired bits
    let mut tg_arms: BTreeMap<usize, String> = BTreeMap::new();
    let mut tg_chk: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut tg_moved: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    let mut tg_trig: BTreeSet<usize> = BTreeSet::new();
    // the sparse round (`sparse.rs`): per marked source the statements sampling its triggers, the
    // statements of the triggers without a mark, and what a trigger fires (its groups' bits)
    let mut sp_arms: BTreeMap<usize, String> = BTreeMap::new();
    let mut sp_resid: Vec<String> = Vec::new();
    let mut sp_resid_moved: Vec<String> = Vec::new();
    let mut fast_s = String::new();
    let mut slow_s = String::new();
    let mut alias_s = String::new();
    // lane v9-trig: trigger -> its position in the vector sampler's run
    let mut vec_slow: HashMap<usize, String> = HashMap::new();
    let mut vec_fast: HashMap<usize, String> = HashMap::new();
    let mut vec_moved: Vec<(usize, String)> = Vec::new();
    let vec_pos: HashMap<usize, usize> = if vec_active {
        trig_vec[..trig_nv]
            .iter()
            .enumerate()
            .map(|(j, (ti, _))| (*ti, j))
            .collect()
    } else {
        HashMap::new()
    };
    // trigger -> the leader whose flag it copies (`let tN = tLead;`)
    let mut alias_of: HashMap<usize, usize> = HashMap::new();
    let mut sp_check: Vec<(usize, String)> = Vec::new();
    let fire_of: Vec<String> = {
        let mut gl: Vec<Vec<usize>> = vec![Vec::new(); sch.triggers.len()];
        if sparse_on {
            for (gi, (gtrigs, _)) in mgroups.iter().enumerate() {
                for t in gtrigs {
                    gl[*t].push(gi);
                }
            }
        }
        gl.iter()
            .map(|g| crate::sparse::fire_stmts(g, "t"))
            .collect()
    };
    // lane v9-t0e: the edge terms on a net that settles to a known constant see its time-0 edge
    // (z/x -> constant, Table 9-2) once: their previous value is the opposite known bit, kept from
    // before the settle like that of a net with several terms (`dfr`, then the second evaluation).
    let t0_const: HashMap<usize, u8> = t0_const_triggers(d, &an, &sch);
    for (ti, t) in sch.triggers.iter().enumerate() {
        if t.iff.is_some() {
            // the units that wait on it stay on the event kernel (replanned)
            fail_trigger_users(&sch, ti, &insts);
            return unsup("trigger with an iff guard");
        }
        let cur = trig_cur[ti].clone();
        let key = (t.edge, cur.clone());
        if let Some(&lead) = leader.get(&key) {
            if !tg_trig.contains(&lead) {
                alias_of.insert(ti, alias_of.get(&lead).copied().unwrap_or(lead));
                let _ = writeln!(
                    if trigsplit { &mut alias_s } else { &mut sample },
                    "        let t{ti} = t{lead};"
                );
            }
            continue;
        }
        leader.insert(key, ti);
        let tw = trigger_width(d, &an, &insts, &kids, t)?;
        if tw & TRIG_ARR != 0 && t.edge != Edge::Change {
            fail_trigger_users(&sch, ti, &insts);
            return unsup("edge trigger on an unpacked array");
        }
        // an edge samples bit 0 of the value (of word 0 of a wide one)
        let q4 = trig_q4[ti];
        let lsb = if tw > 128 { "c[0]" } else { "c" };
        // Only a variable with several consumers keeps its previous value from before the
        // settle; a lone trigger term samples the settled value (see `readers`).
        let t0c = t0_const.get(&ti).copied();
        let lone = t0c.is_none()
            && match cur
                .strip_prefix("s.v")
                .and_then(|n| n.parse::<usize>().ok())
            {
                Some(c) => readers.get(&c).copied().unwrap_or(0) < 2,
                None => is_plain(&cur) && trig_terms.get(&cur).copied().unwrap_or(0) < 2,
            };
        if let Some(b) = t0c {
            // the opposite known bit: 1 -> 0 is the negedge, 0 -> 1 the posedge, of z -> constant
            let _ = writeln!(first, "    s.tp{ti} = {};", 1 - b);
        } else {
            let _ = writeln!(
                if lone { &mut first_post } else { &mut first },
                "    {{ let c = {cur}; s.tp{ti} = {}; }}",
                {
                    if t.edge == Edge::Change {
                        "c".to_string()
                    } else if let Some(qw) = q4 {
                        format!("((c & 1) | (((c >> {qw}) & 1) << 1)) as u8")
                    } else {
                        format!("({lsb} & 1) as u8")
                    }
                }
            );
        }
        let lsb_cur = if let Some(qw) = q4 {
            format!("((({cur} & 1) | ((({cur} >> {qw}) & 1) << 1)) as u8)")
        } else if tw > 128 {
            format!("((({cur})[0] & 1) as u8)")
        } else {
            format!("((({cur}) & 1) as u8)")
        };
        let ne = if t.edge == Edge::Change {
            format!("({cur} != s.tp{ti})")
        } else {
            format!("({lsb_cur} != s.tp{ti})")
        };
        let tgb = if sparse_on {
            trig_source(&cur)
        } else {
            cur.strip_prefix("s.v")
                .and_then(|n| n.parse::<usize>().ok())
        }
        .and_then(|v| tg_bit.get(&v).copied());
        let tgb_d = if tg_dense { tgb } else { None };
        if mentions_any(&cur, &moved_by_static, moved_by_static_keyed) {
            match tgb_d {
                Some(b) => tg_moved.entry(b).or_default().push(ne.clone()),
                None => {
                    if let Some(j) = vec_pos.get(&ti) {
                        // (checked by `rmvv`, sixteen at a time)
                        vec_moved.push((*j, ne.clone()));
                    } else {
                        round_checks.push(ne.clone());
                    }
                }
            }
            if sparse_on {
                match tgb {
                    Some(b) => tg_moved.entry(b).or_default().push(ne.clone()),
                    None => sp_resid_moved.push(ne.clone()),
                }
            }
        }
        let ptp = format!("s.tp{ti}");
        let pos_e = if q4.is_some() {
            q4_edge(true, &ptp, "c")
        } else {
            format!("({ptp} == 0 && c == 1)")
        };
        let neg_e = if q4.is_some() {
            q4_edge(false, &ptp, "c")
        } else {
            format!("({ptp} == 1 && c == 0)")
        };
        // A four-state edge whose source has a clear bit in the unknown-plane bitmap reads one plane: with a
        // known sample `c` (0 or 1) the table 9-2 terms reduce to `c == 1 && prev != 1` (posedge) and
        // `c == 0 && prev != 0` (negedge). `CARC_NO_TRIGFAST=1` keeps the general terms.
        let tfast = if q4.is_some() && std::env::var_os("CARC_NO_TRIGFAST").is_none() {
            trig_known_parts(&cur)
        } else {
            None
        };
        let (c_init, pos_e, neg_e) = match tfast {
            Some((gate, qv)) => (
                format!(
                    "let xg = {gate}; let c = if xg {{ {lsb_cur} }} else {{ (({qv}) & 1) as u8 }};"
                ),
                format!("(if xg {{ {pos_e} }} else {{ (c != 0) & ({ptp} != 1) }})"),
                format!("(if xg {{ {neg_e} }} else {{ (c == 0) & ({ptp} != 0) }})"),
            ),
            None => (format!("let c = {lsb_cur};"), pos_e, neg_e),
        };
        if sparse_on {
            let fire = &fire_of[ti];
            let stmt = match t.edge {
                Edge::Pos => Some(format!(
                    "{{ {c_init} let t = ({pos_e} & !dfr) | xie; s.tp{ti} = if dfr {{ s.tp{ti} }} else {{ c }}; {fire}}} "
                )),
                Edge::Neg => Some(format!(
                    "{{ {c_init} let t = ({neg_e} & !dfr) | xie; s.tp{ti} = if dfr {{ s.tp{ti} }} else {{ c }}; {fire}}} "
                )),
                Edge::Change => Some(format!(
                    "{{ let c = {cur}; let t = (s.tp{ti} != c) | xie | cf; s.tp{ti} = c; {fire}}} "
                )),
                Edge::Event => None,
            };
            if let Some(stmt) = stmt {
                match tgb {
                    Some(b) => {
                        if std::env::var_os("CARC_TG_CHECK").is_some() {
                            sp_check.push((b, ne.clone()));
                        }
                        sp_arms.entry(b).or_default().push_str(&stmt)
                    }
                    None => sp_resid.push(format!("    {stmt}\n")),
                }
            }
        }
        if let Some(b) = tgb_d {
            let stmt = match t.edge {
                Edge::Pos => format!(
                    "{{ {c_init} let t = ({pos_e} && !dfr) || xie; if !dfr {{ s.tp{ti} = c; }} tf[{}] |= u64::from(t) << {}; }} ",
                    ti / 64,
                    ti % 64
                ),
                Edge::Neg => format!(
                    "{{ {c_init} let t = ({neg_e} && !dfr) || xie; if !dfr {{ s.tp{ti} = c; }} tf[{}] |= u64::from(t) << {}; }} ",
                    ti / 64,
                    ti % 64
                ),
                Edge::Change => format!(
                    "{{ let c = {cur}; let t = s.tp{ti} != c || xie || cf; s.tp{ti} = c; tf[{}] |= u64::from(t) << {}; }} ",
                    ti / 64,
                    ti % 64
                ),
                Edge::Event => {
                    fail_trigger_users(&sch, ti, &insts);
                    return unsup("named event trigger");
                }
            };
            tg_arms.entry(b).or_default().push_str(&stmt);
            tg_chk.entry(b).or_default().push(ne);
            tg_trig.insert(ti);
            continue;
        }
        match t.edge {
            Edge::Pos | Edge::Neg if trigsplit => {
                let e = if t.edge == Edge::Pos { &pos_e } else { &neg_e };
                let _ = writeln!(sample, "        let t{ti};");
                let slow_line = format!(
                    "            {{ {c_init} t{ti} = ({e} && !dfr) || xie; if !dfr {{ s.tp{ti} = c; }} }}\n"
                );
                if vec_pos.contains_key(&ti) {
                    vec_slow.insert(ti, slow_line);
                } else {
                    slow_s.push_str(&slow_line);
                }
                if vec_pos.contains_key(&ti) {
                    vec_fast.insert(
                        ti,
                        format!("            {{ {c_init} t{ti} = {e}; s.tp{ti} = c; }}\n"),
                    );
                } else {
                    let _ = writeln!(
                        fast_s,
                        "            {{ {c_init} t{ti} = {e}; s.tp{ti} = c; }}"
                    );
                }
            }
            Edge::Pos => {
                let _ = writeln!(
                    sample,
                    "        let t{ti}; {{ {c_init} t{ti} = ({pos_e} && !dfr) || xie; if !dfr {{ s.tp{ti} = c; }} }}"
                );
            }
            Edge::Neg => {
                let _ = writeln!(
                    sample,
                    "        let t{ti}; {{ {c_init} t{ti} = ({neg_e} && !dfr) || xie; if !dfr {{ s.tp{ti} = c; }} }}"
                );
            }
            Edge::Change => {
                let _ = writeln!(
                    sample,
                    "        let t{ti}; {{ let c = {cur}; t{ti} = s.tp{ti} != c || xie || cf; s.tp{ti} = c; }}"
                );
            }
            Edge::Event => {
                fail_trigger_users(&sch, ti, &insts);
                return unsup("named event trigger");
            }
        }
    }
    if !tg_arms.is_empty() {
        // one pass over the marked sources fills `tf`, the fired triggers; the flags of the groups
        // read it
        let tfw = sch.triggers.len().div_ceil(64);
        let mut arms = String::new();
        for (b, st) in &tg_arms {
            let _ = writeln!(arms, "                {b} => {{ {st}}}");
        }
        let chk = if std::env::var_os("CARC_TG_CHECK").is_some() {
            // generation-time self check: an unmarked source must agree with its recorded sample
            let mut c = String::new();
            for (b, ne) in &tg_chk {
                let _ = writeln!(
                    c,
                    "    if s.tg[{}] & {:#x}u64 == 0 && ({}) {{ panic!(\"trigger source {b} moved without a mark\"); }}",
                    b / 64,
                    1u64 << (b % 64),
                    ne.join(" || ")
                );
            }
            c
        } else {
            String::new()
        };
        let _ = write!(
            code,
            "#[inline(never)]\nfn trig_sample(s: &mut D{tdi}, tf: &mut [u64; {tfw}], dfr: bool, xie: bool, cf: bool) {{\n{chk}    for w in 0..{tg_words}usize {{\n        let mut m = s.tg[w];\n        if m == 0 {{\n            continue;\n        }}\n        s.tg[w] = 0;\n        while m != 0 {{\n            let b = m.trailing_zeros() as usize;\n            m &= m - 1;\n            match w * 64 + b {{\n{arms}                _ => {{}}\n            }}\n        }}\n    }}\n    if dfr {{\n        s.tg = [!0u64; {tg_words}];\n    }}\n}}\n\n"
        );
        functions += 1;
        let _ = writeln!(
            sample,
            "        let mut tf = [0u64; {tfw}];\n        trig_sample(s, &mut tf, dfr, xie, cf);"
        );
    }
    // Has a source that static code moves changed since the sample (its recorded value differs)?
    let mut sp_round_checks: Vec<String> = Vec::new();
    if !tg_moved.is_empty() {
        let mut mm = vec![0u64; tg_words];
        let mut marms: Vec<(usize, String)> = Vec::new();
        for (b, ne) in &tg_moved {
            mm[b / 64] |= 1u64 << (b % 64);
            marms.push((*b, ne.join(" || ")));
        }
        let mmc: Vec<String> = mm.iter().map(|m| format!("{m:#x}u64")).collect();
        let disp = crate::sparse::any_fns(
            "tmv",
            &format!("s: &D{tdi}"),
            "s",
            "i",
            &marms,
            &mut code,
            &mut functions,
        );
        let _ = write!(
            code,
            "#[inline(never)]\nfn trig_moved(s: &D{tdi}) -> bool {{\n    const MM: [u64; {tg_words}] = [{}];\n    for w in 0..{tg_words}usize {{\n        let mut m = s.tg[w] & MM[w];\n        while m != 0 {{\n            let b = m.trailing_zeros() as usize;\n            m &= m - 1;\n            let i = w * 64 + b;\n{disp}        }}\n    }}\n    false\n}}\n\n",
            mmc.join(", ")
        );
        functions += 1;
        if sparse_on {
            sp_round_checks.push("trig_moved(s)".to_string());
        } else {
            round_checks.push("trig_moved(s)".to_string());
        }
    }
    if vec_active {
        // the leaders the vector sampler does not take (and, in a general round, none) keep the two texts
        if !fast_s.is_empty() {
            let _ = write!(
                sample,
                "        if carcilator_rt::native::quad::xl(dfr || xie) {{\n{slow_s}        }} else {{\n{fast_s}        }}\n"
            );
        }
        let nv = trig_nv;
        let tw = nv.div_ceil(64);
        let _ = write!(
            sample,
            "        let mut fw = [0u64; {clk_words}];\n        let mut tw = [0u64; {tw}];\n        let slow_round = carcilator_rt::native::quad::xl(dfr || xie);\n        let (oqv, oqx, otp) = (s.tvq as usize, s.tvx as usize, s.tvt as usize);\n"
        );
        for c in 0..nv / 16 {
            let mut slow = String::new();
            let mut fast = String::new();
            let mut join = String::new();
            let mut ext = String::new();
            for k in 0..16 {
                let (ti, _) = trig_vec[c * 16 + k];
                slow.push_str(&vec_slow[&ti]);
                fast.push_str(&vec_fast[&ti]);
                let _ = write!(
                    join,
                    "{}(t{ti} as u64) << {k}",
                    if k == 0 { "" } else { " | " }
                );
                let _ = writeln!(ext, "                t{ti} = (m >> {k}) & 1 != 0;");
            }
            let _ = write!(
                sample,
                "        {{\n            let m: u64 = if slow_round {{\n{slow}                {join}\n            }} else if carcilator_rt::native::quad::xl(s.tvk != 1 || unsafe {{ carcilator_rt::native::trigv::x16((s as *const D{tdi}).cast::<u8>().add(oqx + {o})) }}) {{\n{fast}                {join}\n            }} else {{\n                let m = unsafe {{ carcilator_rt::native::trigv::sample16((s as *const D{tdi}).cast::<u8>().add(oqv + {o}), (s as *mut D{tdi}).cast::<u8>().add(otp + {o}), TVPOL.as_ptr().add({o})) }} as u64;\n{ext}                m\n            }};\n            tw[{wi}] |= m << {sh};\n        }}\n",
                o = c * 16,
                wi = (c * 16) / 64,
                sh = (c * 16) % 64
            );
        }
        sample.push_str("        //@FWVEC@\n");
    } else if !fast_s.is_empty() {
        let _ = write!(
            sample,
            "        if carcilator_rt::native::quad::xl(dfr || xie) {{\n{slow_s}        }} else {{\n{fast_s}        }}\n"
        );
    }
    sample.push_str(&alias_s);
    sample.push_str("        xie = false;\n");
    // A split unit re-armed by its continuation compares the first sample after that with the value
    // the continuation recorded (`rv`: the flag as of the start of this round).
    let split_pre = {
        let mut pre = String::new();
        for su in split_units.values() {
            let _ = writeln!(pre, "        s.rv{n} = s.rf{n}; s.rf{n} = false;", n = su.n);
        }
        sample.insert_str(0, &pre);
        pre
    };
    // Dynamic waiters on a static net subscribe after the time-0 settle moved it: they are told
    // the move once the `initial` blocks have run (`Kernel::replay_change`).
    let mut ps_save = String::new();
    let mut ps_replay = String::new();
    for v in np_vars
        .iter()
        .filter(|v| dyn_evt.contains(v) && readers.get(v).copied().unwrap_or(0) >= 2)
    {
        if let Some(w) = nat_top.get(v) {
            let _ = writeln!(ps_save, "    s.ps{v} = s.v{v};");
            let _ = writeln!(
                ps_replay,
                "        if s.ps{v} != s.v{v} && k.watched({v}) {{ {} }}",
                if let Some(qw) = quad_w(d, top_def, carc_ir::VarId::new(*v)) {
                    // a two-plane field: the waiters see the four-state values
                    format!(
                        "k.replay_change_bv({v}, &{}, &{});",
                        crate::fast::qf_bv(qw, &format!("s.ps{v}")),
                        crate::fast::qf_bv(qw, &format!("s.v{v}"))
                    )
                } else if *w > 128 {
                    format!("k.replay_change_bv({v}, &bvw({w}, &s.ps{v}), &bvw({w}, &s.v{v}));")
                } else {
                    format!("k.replay_change({v}, {w}, s.ps{v} as u128, s.v{v} as u128);")
                }
            );
        }
    }
    // Thousands of triggers: one function of 15 000 statements is 1.4 MB and rustc needed 8 GB
    // for it (NVDLA); each 500 statements become a function of their own.
    let first_post = chunk_stmt_fns("trig_post", &first_post, &mut code, &mut functions);
    let first = chunk_stmt_fns("trig_pre", &first, &mut code, &mut functions);
    let _ = write!(
        code,
        "#[inline(never)]\nfn trig_post(s: &mut D0) {{\n{first_post}}}\n\n"
    );
    let _ = write!(
        code,
        "#[inline(never)]\nfn trig_pre(s: &mut D0) {{\n    s.tp_pre = true;\n    s.rp0 = true;\n{first}{ps_save}}}\n\n"
    );
    functions += 1;
    let mut gflags = String::new();
    let mut any_sys = false;
    let mut any = Vec::new();
    let mut copyin = String::new();
    let mut run = String::new();
    let mut commit = String::new();
    let mut fw_set = String::new();
    // `fwfuse`: per flag token (`tN`, `cl`) the dispatch words it raises; the groups' own flags no
    // longer feed them
    let fwfuse = dense_plain && use_disp && std::env::var_os("CARC_NO_FWFUSE").is_none();
    let mut tok_fw: BTreeMap<String, BTreeMap<usize, u64>> = BTreeMap::new();
    let mut fwfuse_s = String::new();
    let mut open_seg: Option<usize> = None;
    let clk_words_n = clk_words;
    let mut arm_run: Vec<Vec<(usize, String)>> = vec![Vec::new(); clk_words_n];
    // lane v10-arm2s (tiers only): per dispatch bit, (every unit has a cold text, the units' text, the outputs)
    let mut arm_cold: HashMap<usize, ColdArm> = HashMap::new();
    let mut arm_commit: Vec<Vec<(usize, String)>> = vec![Vec::new(); clk_words_n];
    // lane v9-crun: per dispatch bit, whether every unit of the arm has an X-free branch, how many, the union of their guard tests and
    // the X-free branches in order (`CARC_NO_XARM_BIT=1` leaves the per-unit guards alone)
    #[allow(clippy::type_complexity)]
    let mut arm_fast: HashMap<
        usize,
        (bool, usize, Vec<(Option<usize>, String, bool)>, String),
    > = HashMap::new();
    let xarm_bit = std::env::var_os("CARC_NO_XARM_BIT").is_none();
    // lane v9-crun: the commit line of a split two-plane target (trimmed) -> its value-plane-only line and the variable
    let mut commit_fast: HashMap<String, (String, usize)> = HashMap::new();
    // Array targets committed by the end of their writer's own dispatch arm instead of the second
    // pass (`ccm`): the array has one writer unit, which is the only clocked unit reading it, and
    // no event-driven code writes it. The queue still holds the writes until the unit returns, so
    // its own reads see the old contents; no other clocked unit runs between the unit and the
    // pass, and comb logic runs after both, so nothing can tell the commit moved. The marks the
    // commit sets (the unit's own bit, the comb readers) are only consumed after the run phase.
    // `CARC_NO_INLINE_ARR=1` (generation time) keeps the pass, for an A/B run.
    let mut inline_arr: BTreeSet<((usize, usize), usize)> = BTreeSet::new();
    if use_disp && std::env::var_os("CARC_NO_INLINE_ARR").is_none() {
        let mut in_groups: HashMap<(usize, usize), usize> = HashMap::new();
        for (_, us) in &mgroups {
            for u in us {
                *in_groups
                    .entry((insts[&u.inst].def.index(), u.unit.index()))
                    .or_default() += 1;
            }
        }
        let mut wr_u: HashMap<String, BTreeSet<(usize, usize)>> = HashMap::new();
        let mut rd_u: HashMap<String, BTreeSet<(usize, usize)>> = HashMap::new();
        for u in &statics {
            let i = &insts[&u.inst];
            let key = (i.def.index(), u.unit.index());
            let Some((rd, wr)) = fn_io.get(&key) else {
                continue;
            };
            for (pre, v, _, _, _) in wr {
                wr_u.entry(fullp(i, pre, *v)).or_default().insert(key);
            }
            if clocked_units.contains(&key) {
                for (pre, v, _) in rd {
                    rd_u.entry(fullp(i, pre, *v)).or_default().insert(key);
                }
            }
        }
        for (_, us) in &mgroups {
            for u in us {
                let i = &insts[&u.inst];
                let key = (i.def.index(), u.unit.index());
                let Some((_, wr)) = fn_io.get(&key) else {
                    continue;
                };
                for (pre, v, owner, nba, _) in wr {
                    if !*nba
                        || nat_array(d, *owner, carc_ir::VarId::new(*v)).is_none()
                        || in_groups.get(&key) != Some(&1)
                        || (pre == "s" && *owner == top_def && dyn_writes.contains(v))
                    {
                        continue;
                    }
                    let full = fullp(i, pre, *v);
                    let only_me = |m: Option<&BTreeSet<(usize, usize)>>| {
                        m.is_none_or(|m| m.iter().all(|k| *k == key))
                    };
                    if wr_u
                        .get(&full)
                        .is_some_and(|w| w.len() == 1 && w.contains(&key))
                        && only_me(rd_u.get(&full))
                    {
                        inline_arr.insert((key, *v));
                    }
                }
            }
        }
    }
    let no_silent_skip = !silent_skip_enabled();
    let unit_body_of = |def: usize, unit: usize| -> &carc_ir::Body {
        let dfn = carc_ir::DefId::new(def);
        let u = &an.defs[dfn].units[carc_analyze::UnitId::new(unit)];
        let bid = match u.origin {
            UnitOrigin::Proc(p) => d.defs[dfn].procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        &d.defs[dfn].bodies[bid]
    };
    let xarm_on = std::env::var_os("CARC_NO_XARM").is_none();
    let xarm_ops: usize = std::env::var("CARC_XARM_OPS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400);
    // `CARC_XARM_UNSAFE=noguard` (generation time, UNSOUND, for the reducer that proves it sees the defect): the store checks are
    // cut but the stored variables do not join the guard
    let xarm_noguard = std::env::var("CARC_XARM_UNSAFE").is_ok_and(|x| x == "noguard");
    // (tests of the guard, the shadows whose `nb` bit joins it, fast body) of the arm of unit `ukey`, when it has an X-free branch
    #[allow(clippy::type_complexity)]
    let xarm_fast = |ukey: &(usize, usize),
                     in_top: bool,
                     plain: bool|
     -> Option<(Vec<(Option<usize>, String, bool)>, BTreeSet<usize>, String)> {
        if !xarm_on || !in_top || !plain || split_units.contains_key(ukey) {
            return None;
        }
        let r = dual_info.get(ukey)?;
        let fb = r.abody.as_ref().filter(|_| !r.bail)?;
        if unit_text.get(ukey).is_none_or(|(_, n)| *n > xarm_ops) {
            return None;
        }
        let marks = crate::fast::xmarked(fb);
        // every stored variable needs a bit of the bitmap
        if !marks
            .iter()
            .all(|v| crate::fast::xb_byte_mask(*v).is_some())
        {
            return None;
        }
        *fast_marks.borrow_mut() = marks.clone();
        let nbv: BTreeSet<usize> = crate::fast::nbmarked(fb)
            .into_iter()
            .filter(|v| crate::fast::xb_byte_mask(*v).is_some())
            .collect();
        let mut tests = r.entry_tests().to_vec();
        if !xarm_noguard {
            for v in &marks {
                if let Some(t) = crate::fast::xb_test("s", *v)
                    && !tests.iter().any(|x| x.1 == t)
                {
                    tests.push((Some(*v), t, true));
                }
            }
        }
        let body = crate::fuse::rewrite(
            &crate::fast::strip_nbmarks(&crate::fast::strip_xmarks(fb, &marks), &nbv),
            &HashMap::new(),
            &format!("ux{}_{}", ukey.0, ukey.1),
        );
        Some((tests, nbv, body))
    };
    let mut gp = crate::sparse::Groups::new(mgroups.len());
    for (gi, (gtrigs, gunits)) in mgroups.iter().enumerate() {
        let mut cond: Vec<String> = gtrigs
            .iter()
            .filter(|t| !tg_trig.contains(t))
            .map(|t| format!("t{t}"))
            .collect();
        let mut tfm: BTreeMap<usize, u64> = BTreeMap::new();
        for t in gtrigs.iter().filter(|t| tg_trig.contains(t)) {
            *tfm.entry(*t / 64).or_default() |= 1u64 << (*t % 64);
        }
        if !tfm.is_empty() {
            let m: Vec<String> = tfm
                .iter()
                .map(|(w, m)| format!("(tf[{w}] & {m:#x}u64)"))
                .collect();
            cond.insert(0, format!("(({}) != 0)", m.join(" | ")));
        }
        // a rewritten `always_latch` also runs once at time 0 (LRM 9.2.2.3)
        if gunits.iter().any(|u| {
            let df = insts[&u.inst].def;
            matches!(an.defs[df].units[u.unit].origin, UnitOrigin::Proc(p)
                if crate::nbalatch::is_time0_latch(df.index(), p.index()))
        }) {
            cond.push("cl".to_string());
            gp.cl.push(gi);
        }
        let _ = writeln!(
            gflags,
            "        let g{gi} = {};",
            if cond.is_empty() {
                "false".into()
            } else {
                cond.join(" | ")
            }
        );
        any.push(format!("g{gi}"));
        if std::env::var_os("CARC_SCHED_DEBUG").is_some() {
            eprintln!(
                "SCHED-GROUP g{gi}: {} units, triggers {:?}",
                gunits.len(),
                gtrigs
                    .iter()
                    .map(|t| format!("{:?} {}", sch.triggers[*t].edge, trig_cur[*t]))
                    .collect::<Vec<_>>()
            );
        }
        let gd = gdisp[gi];
        if !gd && let Some(sg) = open_seg.take() {
            flush_seg(&mut run, &mut commit, &mut fw_set, seg_words[sg]);
        }
        if gd {
            open_seg = Some(gseg[gi]);
        }
        let mut ucalls = Vec::new();
        let mut shadow_seen: BTreeSet<String> = BTreeSet::new();
        let mut partial_seen: BTreeSet<String> = BTreeSet::new();
        let (mut gcopy, mut gcommit) = (String::new(), String::new());
        let mut gbits: Vec<usize> = Vec::new();
        for u in gunits {
            let i = &insts[&u.inst];
            // Blocking (and direct) stores of the unit that comb steps read set their dirty bits. Built twice for a unit whose
            // arm has an X-free branch (`fastv`: the snapshots and compares of the two-state arm, lane v9-crun).
            let mk_wrap = |fastv: bool| -> (String, String, Option<Vec<ColdOut>>) {
                wrap_fast.set(fastv);
                let mut wrap_pre = String::new();
                let mut wrap_post = String::new();
                // (lane v10-arm2s) the outputs as (changed test, marks) when the unit's whole post is the plain per-output compare:
                // the cold arm of tier S merges them over the arm's units
                let mut simple = cl_bf && std::env::var_os("CARC_PROF_UNITS").is_none();
                // the scalar outputs of the unit with their marks (branch-free case), for `wrap_any`
                let mut wrap_vars: Vec<(usize, MarkParts)> = Vec::new();
                if dirty_readers.is_some()
                    && let Some((_, wr)) = fn_io.get(&(i.def.index(), u.unit.index()))
                {
                    let mut seen = BTreeSet::new();
                    for (_, v, _, nba, _) in wr {
                        let m = marks_for(*v, None);
                        if *nba || m.is_empty() || !seen.insert(*v) {
                            continue;
                        }
                        if is_arr(*v) {
                            simple = false;
                            let _ = write!(wrap_post, " {m}");
                        } else if cl_bf {
                            // an output in one of the unit's blocks is compared with its block
                            let blocked = !wrap_q(*v)
                                && var_block.get(v).is_some_and(|(k, _)| {
                                    unit_blocks
                                        .get(&(i.def.index(), u.unit.index()))
                                        .is_some_and(|ks| ks.contains(k))
                                });
                            if !blocked {
                                wrap_pre.push_str(&wrap_snap(*v));
                            } else {
                                simple = false;
                            }
                            wrap_vars.push((*v, marks_parts(*v, None)));
                        } else {
                            wrap_pre.push_str(&wrap_snap(*v));
                            let ne = wrap_ne(*v);
                            let _ = write!(wrap_post, " if {ne} {{ {m} }}");
                        }
                    }
                }
                if !wrap_vars.is_empty() {
                    if wrap_any && wrap_vars.len() >= 2 {
                        // One changed flag per set of outputs with the same marks, one test of
                        // "anything changed" (the mask arithmetic is skipped when nothing did), and
                        // one OR per dirty word instead of one per output.
                        let mut grp: BTreeMap<&BTreeMap<(&'static str, usize), u64>, Vec<usize>> =
                            BTreeMap::new();
                        for (v, parts) in &wrap_vars {
                            grp.entry(parts).or_default().push(*v);
                        }
                        let mut flags = String::new();
                        let mut terms: BTreeMap<(&str, usize), Vec<String>> = BTreeMap::new();
                        // the unit's blocks: one snapshot before the call, one compare after it
                        let ukey = (i.def.index(), u.unit.index());
                        let in_block = |v: &usize| -> Option<(usize, u32)> {
                            if wrap_q(*v) {
                                return None;
                            }
                            var_block.get(v).copied().filter(|(k, _)| {
                                unit_blocks.get(&ukey).is_some_and(|ks| ks.contains(k))
                            })
                        };
                        let mut used_blocks: BTreeSet<usize> = BTreeSet::new();
                        for vs in grp.values() {
                            for v in vs {
                                if let Some((k, _)) = in_block(v) {
                                    used_blocks.insert(k);
                                }
                            }
                        }
                        for &k in &used_blocks {
                            let b = &blocks[k];
                            let first = b.vars[0].0;
                            let n = b.size();
                            if b.scalar() {
                                wrap_pre.push_str(&b.snap_scalar(k, "ub"));
                                let _ = write!(flags, "let um{k} = {}; ", b.mask_scalar(k, "ub"));
                            } else {
                                let _ = write!(
                                    wrap_pre,
                                    "let ub{k}: [u8; {n}] = carcilator_rt::native::track::snap(&s.v{first}); "
                                );
                                let _ = write!(
                                    flags,
                                    "let ua{k}: [u8; {n}] = carcilator_rt::native::track::snap(&s.v{first}); let um{k} = carcilator_rt::native::track::diff(&ub{k}, &ua{k}); "
                                );
                            }
                        }
                        for (gi, (parts, vs)) in grp.iter().enumerate() {
                            let mut cmp: Vec<String> = Vec::new();
                            let mut bits: BTreeMap<usize, u64> = BTreeMap::new();
                            for v in vs {
                                match in_block(v) {
                                    Some((k, off)) => {
                                        let n = u64::from(crate::fast::tbits(nat_top[v]) / 8);
                                        *bits.entry(k).or_default() |= ((1u64 << n) - 1) << off;
                                    }
                                    None => cmp.push(format!("({})", wrap_ne(*v))),
                                }
                            }
                            for (k, m) in &bits {
                                cmp.push(format!("((um{k} & {m:#x}u64) != 0)"));
                            }
                            let _ = write!(flags, "let uf{gi} = {}; ", cmp.join(" | "));
                            for ((k, w), m) in parts.iter() {
                                terms
                                    .entry((*k, *w))
                                    .or_default()
                                    .push(format!("(uc{gi} & {m:#x}u64)"));
                            }
                        }
                        let any: Vec<String> = (0..grp.len()).map(|g| format!("uf{g}")).collect();
                        let mut body = String::new();
                        for gi in 0..grp.len() {
                            let _ = write!(body, "let uc{gi} = (uf{gi} as u64).wrapping_neg(); ");
                        }
                        for kind in ["dm", "um", "lm", "cm", "om", "tg"] {
                            for ((k, w), t) in terms.iter().filter(|((k, _), _)| *k == kind) {
                                let _ = write!(body, "s.{k}[{w}] |= {}; ", t.join(" | "));
                            }
                        }
                        // `CARC_PROF_UNITS=1`: runs of this unit in which an output changed (`UCHG`)
                        let uchg = match clk_bit.get(&ukey) {
                            Some(b) if std::env::var_os("CARC_PROF_UNITS").is_some() => {
                                format!("uchg({b}); ")
                            }
                            _ => String::new(),
                        };
                        let _ = write!(
                            wrap_post,
                            " {{ {flags}if {} {{ {uchg}{body}}} }}",
                            any.join(" | ")
                        );
                    } else {
                        let uchg1 = match clk_bit.get(&(i.def.index(), u.unit.index())) {
                            Some(b) if std::env::var_os("CARC_PROF_UNITS").is_some() => {
                                format!(" if ch != 0 {{ uchg({b}); }}")
                            }
                            _ => String::new(),
                        };
                        for (v, parts) in &wrap_vars {
                            let _ = write!(
                                wrap_post,
                                " {{ let ch = (({}) as u64).wrapping_neg();{}{uchg1} }}",
                                wrap_ne(*v),
                                bf_marks(parts)
                            );
                        }
                    }
                }
                let outs = simple.then(|| {
                    wrap_vars
                        .iter()
                        .map(|(v, parts)| (*v, wrap_ne(*v), parts.clone()))
                        .collect::<Vec<_>>()
                });
                wrap_fast.set(false);
                (wrap_pre, wrap_post, outs)
            };
            let (wrap_pre, wrap_post, _) = mk_wrap(false);
            let inner = if wrap_pre.is_empty() && wrap_post.is_empty() {
                call(u)
            } else {
                format!("{{ {wrap_pre}{}{wrap_post} }}", call(u))
            };
            let plain_inner = inner.clone();
            let prof_gen = std::env::var_os("CARC_PROF_GEN").is_some();
            let ukey = (i.def.index(), u.unit.index());
            // `CARC_PROF_UNITS=1`: a change at the commit of one of the unit's targets counts the run once
            let uchg_stmt = |ukey: (usize, usize), cond: &str| -> String {
                match clk_bit.get(&ukey) {
                    Some(b) if std::env::var_os("CARC_PROF_UNITS").is_some() => {
                        format!(" if {cond} {{ uchg({b}); }}")
                    }
                    _ => String::new(),
                }
            };
            // A split unit: skipped while its continuation runs (it is not waiting on its event
            // control); run once, then the suspension it reached becomes a kernel action.
            let inner = match split_units.get(&ukey) {
                Some(su) => {
                    let n = su.n;
                    let trigs = &split_trigs[&ukey];
                    let edge_ok: Vec<String> = trigs
                        .iter()
                        .enumerate()
                        .map(|(k, &ti)| {
                            let (prev, cur) = (format!("s.rb{n}_{k}"), format!("s.tp{ti}"));
                            match sch.triggers[ti].edge {
                                // a two-plane variable: bit 0 as 0, 1, X, Z (LRM table 9-2)
                                Edge::Pos if trig_q4[ti].is_some() => q4_edge(true, &prev, &cur),
                                Edge::Neg if trig_q4[ti].is_some() => q4_edge(false, &prev, &cur),
                                Edge::Pos => format!("({prev} == 0 && {cur} == 1)"),
                                Edge::Neg => format!("({prev} == 1 && {cur} == 0)"),
                                _ => format!("({prev} != {cur})"),
                            }
                        })
                        .collect();
                    let mut arms = String::new();
                    for (code, stmt) in &su.epilogue {
                        let _ = write!(arms, "{code} => {{ {stmt} }} ");
                    }
                    format!(
                        "if !s.busy{n} && (!s.rv{n} || {}) {{ {inner} let r = std::mem::take(&mut s.sp{n}); match r {{ {arms}_ => {{}} }} }}",
                        edge_ok.join(" || ")
                    )
                }
                None => inner,
            };
            // A unit that reports on some path (`$error`...) is skipped while its inputs are unchanged,
            // except after a run that printed: it then keeps its bit, so that a failing assertion is
            // reported at every edge it fails at (`CARC_NO_SILENT_SKIP=1` refuses it).
            let inner = match clk_bit.get(&ukey) {
                Some(b) if silent_units.contains(&ukey) => format!(
                    "{{ let fx = c.fx; {inner} if c.fx != fx {{ s.cm[{}] |= {:#x}u64; }} }}",
                    b / 64,
                    1u64 << (b % 64)
                ),
                _ => inner,
            };
            // a unit that changes the assertion-control state wakes the silent units that follow it in
            // this round (the round-start check only sees changes made before the round)
            let inner = if !silent_units.is_empty()
                && !no_silent_skip
                && clk_bit.contains_key(&ukey)
                && unit_body_of(ukey.0, ukey.1)
                    .values
                    .iter()
                    .any(|vd| matches!(vd.op, Op::SysCall(carc_ir::SysFn::AssertCtl { .. }, _)))
            {
                format!("{{ {inner} if c.assert_changed() {{ silent_wake(s); }} }}")
            } else {
                inner
            };
            // The X-free branch of the arm (lane v9-crun, `CARC_NO_XARM=1` off): one test of the X-present bits of everything the
            // unit reads and every variable it stores; when they are all clear every store of the fast body stores known bits into
            // a zero unknown plane, so the branch is the two-state arm (the unit's fast body inlined with no store check, the
            // value planes snapshotted and compared, no unknown plane read). Otherwise the arm runs as before.
            let xarm = xarm_fast(&ukey, u.inst == top, gd && inner == plain_inner).map(
                |(tests, nbv, body)| {
                    let (fpre, fpost, fouts) = mk_wrap(true);
                    // (`CARC_XSPEC_STATS`: the runs of the X-free branch count as fast runs of the unit, the wrapper counts the others)
                    let hit = if std::env::var_os("CARC_XSPEC_STATS").is_some() {
                        format!("carcilator_rt::native::quad::xs_hit({}, false); ", ukey.1)
                    } else {
                        String::new()
                    };
                    let fast_inner = format!(
                        "{{ {hit}{fpre}'ux{}_{}: {{\n{body}}} {fpost} }}",
                        ukey.0, ukey.1
                    );
                    // the unit without its marks, for the merged cold arm (lane v10-arm2s)
                    let cold = fouts.map(|o| {
                        (
                            format!("{hit}{fpre}'ux{}_{}: {{\n{body}}} ", ukey.0, ukey.1),
                            o,
                        )
                    });
                    (tests, nbv, fast_inner, cold)
                },
            );
            type XArm = (
                Vec<(Option<usize>, String, bool)>,
                BTreeSet<usize>,
                String,
                Option<ColdUnit>,
            );
            let mut pending_arm: Option<(usize, String, String, Option<XArm>)> = None;
            let mut ucopy_vs: Vec<(String, usize)> = Vec::new();
            if gd {
                // run from the dispatch of the unit's `cm` word; the unit's bit is cleared there
                let b = clk_bit[&ukey];
                let cdecl = if sys_units.contains(&ukey) {
                    "let c = &mut k.ctx; "
                } else {
                    ""
                };
                let cnt = if prof_gen { "s.pcnt[0] += 1; " } else { "" };
                // `CARC_PROF_UNITS=1`: a counter per dispatch bit (dumped at exit as `UFIRE`)
                let ucnt = if std::env::var_os("CARC_PROF_UNITS").is_some() {
                    let wn = fn_io
                        .get(&ukey)
                        .and_then(|(_, wr)| wr.first())
                        .map_or(String::new(), |(_, v, o, _, _)| {
                            d.defs[*o].vars[carc_ir::VarId::new(*v)].name.to_string()
                        });
                    eprintln!("UBIT {b} u{}_{} g{gi} {wn}", ukey.0, ukey.1);
                    format!("ufire({b}); ")
                } else {
                    String::new()
                };
                pending_arm = Some((b, format!("{cdecl}{cnt}{ucnt}"), inner.clone(), xarm));
                gbits.push(b);
            } else {
                match clk_bit.get(&ukey) {
                    Some(b) if prof_gen => ucalls.push(format!(
                        "if s.cm[{}] & {:#x}u64 != 0 {{ s.cm[{}] &= !{:#x}u64; s.pcnt[0] += 1; {inner} }} else {{ s.pcnt[1] += 1; }}",
                        b / 64,
                        1u64 << (b % 64),
                        b / 64,
                        1u64 << (b % 64)
                    )),
                    Some(b) => ucalls.push(format!(
                        "if s.cm[{}] & {:#x}u64 != 0 {{ s.cm[{}] &= !{:#x}u64; {inner} }}",
                        b / 64,
                        1u64 << (b % 64),
                        b / 64,
                        1u64 << (b % 64)
                    )),
                    None => ucalls.push(inner),
                }
            }
            // the commit of the unit's non-blocking targets (use_disp: run for the units that ran)
            let mut ucommit = String::new();
            let mut uinline = String::new();
            let mut ucopy = String::new();
            let mut unit_seen: BTreeSet<String> = BTreeSet::new();
            if let Some((_, wr)) = fn_io.get(&ukey) {
                for (pre, v, owner, nba, partial) in wr {
                    if *nba {
                        let full = format!("{}{}", i.path, &pre[1..]);
                        let key = format!("{full}.{v}");
                        let first = if gd {
                            unit_seen.insert(key.clone())
                        } else {
                            shadow_seen.insert(key.clone())
                        };
                        if first {
                            let m = marks_for(*v, None);
                            let out = if gd {
                                if inline_arr.contains(&(ukey, *v)) {
                                    &mut uinline
                                } else {
                                    &mut ucommit
                                }
                            } else {
                                &mut gcommit
                            };
                            // a forced native variable: the shadow takes the forced bits first
                            // (`fast::force_fix_shadow`), so a forced bit never changes
                            if crate::fast::is_forced_native(owner.index(), *v)
                                && let Some(bi) = d
                                    .types
                                    .bits_info(d.defs[*owner].vars[carc_ir::VarId::new(*v)].ty)
                            {
                                let fx = match quad_w(d, *owner, carc_ir::VarId::new(*v)) {
                                    Some(qw) => crate::fast::force_fix_q(&full, 'n', *v, qw),
                                    None => crate::fast::force_fix_shadow(&full, *v, bi.width),
                                };
                                let _ = write!(out, "            {fx}");
                            }
                            let wide_v = nat_array(d, *owner, carc_ir::VarId::new(*v)).is_none()
                                && d.types
                                    .bits_info(d.defs[*owner].vars[carc_ir::VarId::new(*v)].ty)
                                    .is_some_and(|bi| bi.width > 128);
                            if let Some(na) = nat_array(d, *owner, carc_ir::VarId::new(*v)) {
                                let upd = if na.ew > 128 {
                                    "for k in 0..e.len() { e[k] = (e[k] & !m[k]) | (x[k] & m[k]); }"
                                } else {
                                    "*e = (*e & !m) | (x & m);"
                                };
                                // a queue with a pending bit is tested there, not by its header
                                let (test, clr) = match crate::fast::qp_bit(*v) {
                                    Some((w, b)) if full == "s" => (
                                        format!("s.qp[{w}] & {b:#x}u64 != 0"),
                                        format!("s.qp[{w}] &= !{b:#x}u64; "),
                                    ),
                                    _ => (format!("!{full}.q{v}.is_empty()"), String::new()),
                                };
                                assert!(
                                    !crate::fast::qp_violation(),
                                    "a non-blocking queue was pushed through another state prefix after its pending bit was sized"
                                );
                                let _ = writeln!(
                                    out,
                                    "            if {test} {{ {clr}for i in 0..{full}.q{v}.len() {{ let (p, x, m) = {full}.q{v}[i]; let e = &mut {full}.v{v}[p]; {upd} }} {full}.q{v}.clear(); {m} }}"
                                );
                            } else if m.is_empty() {
                                let _ = writeln!(out, "            {full}.v{v} = {full}.n{v};");
                            } else if prof_gen {
                                let _ = writeln!(
                                    out,
                                    "            s.pcnt[3] += 1; if {} {{ s.pcnt[2] += 1; {full}.v{v} = {full}.n{v}; {m} }}",
                                    ne_txt(
                                        wide_v,
                                        &format!("{full}.v{v}"),
                                        &format!("{full}.n{v}")
                                    )
                                );
                            } else if cl_bf {
                                let line = format!(
                                    "            {{ let ch = (({}) as u64).wrapping_neg(); {}{}{} }}\n",
                                    ne_txt(
                                        wide_v,
                                        &format!("{full}.v{v}"),
                                        &format!("{full}.n{v}")
                                    ),
                                    // a wide target is copied only when it changed (`v == n` otherwise: the copy and the
                                    // bitmap sync it brings are no-ops; lane v9-calperf2, `CARC_NO_WCOMMIT=1`)
                                    if wide_v && crate::qsplit::wcommit_on() {
                                        format!("if ch != 0 {{ {full}.v{v} = {full}.n{v}; }}")
                                    } else {
                                        format!("{full}.v{v} = {full}.n{v};")
                                    },
                                    bf_marks_g(&marks_parts(*v, None), *v),
                                    uchg_stmt(ukey, "ch != 0")
                                );
                                // The commit of a split two-plane target when neither the variable nor its shadow holds an unknown
                                // bit (lane v9-crun): the value planes alone. `ccm` runs it behind one test of the bitmap bits of
                                // the arm's targets (`xcommit_guard`).
                                if gd
                                    && xarm_on
                                    && full == "s"
                                    && !wide_v
                                    && crate::fast::qsplit_w(*v).is_some_and(|w| {
                                        w <= crate::fast::MAX_QUAD && crate::fast::nshadow_split(w)
                                    })
                                    && crate::fast::xb_byte_mask(*v).is_some()
                                {
                                    let fast = format!(
                                        "            {{ let ch = ((s.qv{v} != s.nv{v}) as u64).wrapping_neg(); s.qv{v} = s.nv{v};{}{} }}\n",
                                        bf_marks_g(&marks_parts(*v, None), *v),
                                        uchg_stmt(ukey, "ch != 0")
                                    );
                                    commit_fast.insert(line.trim().to_string(), (fast, *v));
                                }
                                out.push_str(&line);
                            } else {
                                let _ = writeln!(
                                    out,
                                    "            if {} {{ {full}.v{v} = {full}.n{v}; {m}{} }}",
                                    ne_txt(
                                        wide_v,
                                        &format!("{full}.v{v}"),
                                        &format!("{full}.n{v}")
                                    ),
                                    uchg_stmt(ukey, "true")
                                );
                            }
                        }
                        // A shadow needs the old value only when some store leaves bits or
                        // paths unwritten.
                        if *partial && partial_seen.insert(key) {
                            // The only static writer of the variable copies it just before it runs
                            // (nothing else can leave `n` stale in between); several writers share
                            // one copy per group, before the first of them.
                            if gd
                                && nwriters.get(&format!("{full}.v{v}")) == Some(&1)
                                && std::env::var_os("CARC_OLD_COPYIN").is_none()
                            {
                                let _ = write!(ucopy, "{full}.n{v} = {full}.v{v}; ");
                                ucopy_vs.push((full.clone(), *v));
                            } else {
                                let _ = writeln!(gcopy, "            {full}.n{v} = {full}.v{v};");
                            }
                        }
                    }
                }
            }
            if let Some((b, pre, inner, xarm)) = pending_arm.take() {
                // the X-free branch: the guard also tests the bitmap bits of the shadows the unit copies in and stores into (`nb`,
                // `xb`), so the copy-in is the value plane alone and the shadow-X check of a store is gone
                let mut cold_piece: Option<ColdUnit> = None;
                let xtext = xarm.and_then(|(mut tests, nbv, fast_inner, cold)| {
                    let mut nbits: BTreeMap<usize, u8> = BTreeMap::new();
                    let mut nb_vars: BTreeSet<usize> = nbv.clone();
                    let mut ucopy_f = String::new();
                    for (full, v) in &ucopy_vs {
                        let split = full == "s"
                            && crate::fast::qsplit_w(*v)
                                .is_some_and(|w| w <= crate::fast::MAX_QUAD && crate::fast::nshadow_split(w))
                            && crate::fast::xb_byte_mask(*v).is_some();
                        if !split {
                            return None;
                        }
                        if let Some((byte, mask)) = crate::fast::xb_byte_mask(*v) {
                            *nbits.entry(byte).or_default() |= mask;
                        }
                        nb_vars.insert(*v);
                        let _ = write!(ucopy_f, "s.nv{v} = s.qv{v}; ");
                    }
                    for v in &nbv {
                        if let Some((byte, mask)) = crate::fast::xb_byte_mask(*v) {
                            *nbits.entry(byte).or_default() |= mask;
                        }
                    }
                    if !nbits.is_empty() && !xarm_noguard {
                        let t = crate::fast::bm_any("s", "nb", &nbits);
                        tests.push((None, t, true));
                        // (the same bits of `xb`, for a copy-in that moves the unknown plane)
                        for v in nb_vars {
                            if let Some(t) = crate::fast::xb_test("s", v)
                                && !tests.iter().any(|x| x.1 == t)
                            {
                                tests.push((Some(v), t, true));
                            }
                        }
                    }
                    let guard = merged_guard(&tests);
                    // the guard has already seen the unit's inputs: its four-state body is called directly (the wrapper would test
                    // them again and inline the fast body a second time) (`CARC_NO_XARM_S=1` keeps the wrapper)
                    let slow = if std::env::var_os("CARC_NO_XARM_S").is_none() {
                        inner.replacen(
                            &format!("u{}_{}(s);", ukey.0, ukey.1),
                            &format!("u{}_{}_s(s);", ukey.0, ukey.1),
                            1,
                        )
                    } else {
                        inner.clone()
                    };
                    // (the merged cold arm needs the unit's own text only: no inline array commit, no wrapper text before it)
                    cold_piece = cold
                        .filter(|_| uinline.is_empty())
                        .map(|(t, o)| (format!("{ucopy_f}{t}"), o));
                    Some((
                        format!(
                            "if {guard} {{ {ucopy}{slow}{uinline} }} else {{ {ucopy_f}{fast_inner}{uinline} }}"
                        ),
                        tests,
                        format!("{ucopy_f}{fast_inner}{uinline}"),
                    ))
                });
                if crate::tiers::active() && crate::tiers_cold::on() {
                    let e = arm_cold.entry(b).or_insert((true, Vec::new(), Vec::new()));
                    match cold_piece {
                        Some((t, o)) if xtext.is_some() && pre.is_empty() => {
                            e.1.push(t);
                            e.2.extend(o);
                        }
                        _ => e.0 = false,
                    }
                }
                // (the arm of the whole bit has its own guard when every unit of the bit has an X-free branch: `arm_bit_guard`)
                let ent = arm_fast
                    .entry(b)
                    .or_insert((true, 0, Vec::new(), String::new()));
                match xtext {
                    Some((t, tests, fast_only)) => {
                        arm_run[b / 64].push((b % 64, format!("{{ {pre}{t} }}")));
                        ent.1 += 1;
                        for x in tests {
                            if !ent.2.iter().any(|y| y.1 == x.1) {
                                ent.2.push(x);
                            }
                        }
                        let _ = write!(ent.3, "{{ {pre}{fast_only} }}");
                    }
                    None => {
                        ent.0 = false;
                        arm_run[b / 64]
                            .push((b % 64, format!("{{ {pre}{ucopy}{inner}{uinline} }}")));
                    }
                }
            }
            if gd && !ucommit.is_empty() {
                let b = clk_bit[&ukey];
                arm_commit[b / 64].push((b % 64, ucommit));
            }
        }
        let mut gfns = 0;
        let gsys = gunits
            .iter()
            .any(|u| sys_units.contains(&(insts[&u.inst].def.index(), u.unit.index())));
        any_sys |= gsys;
        if gd {
            // the group's units become runnable when its flag is up: one branch-free OR per word
            let mut masks: BTreeMap<usize, u64> = BTreeMap::new();
            for b in &gbits {
                *masks.entry(b / 64).or_default() |= 1u64 << (b % 64);
            }
            gp.seg[gi] = Some(gseg[gi]);
            let fuse_here = fwfuse
                && !masks.is_empty()
                && cond.iter().all(|c| {
                    c == "cl"
                        || c.strip_prefix('t')
                            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                });
            if fuse_here && any.last().is_some_and(|l| *l == format!("g{gi}")) {
                any.pop();
            }
            for (w, m) in masks {
                gp.fw[gi].push((w, m));
                if fuse_here {
                    for c in &cond {
                        let key = match c.strip_prefix('t').and_then(|n| n.parse::<usize>().ok()) {
                            Some(n) => format!("t{}", alias_of.get(&n).copied().unwrap_or(n)),
                            None => c.clone(),
                        };
                        *tok_fw.entry(key).or_default().entry(w).or_default() |= m;
                    }
                } else {
                    let _ = writeln!(
                        fw_set,
                        "        fw[{w}] |= (g{gi} as u64).wrapping_neg() & {m:#x}u64;"
                    );
                }
            }
        } else {
            let body = chunked_c(
                &format!("grp{gi}"),
                tdi,
                &ucalls,
                &mut code,
                &mut gfns,
                if gsys {
                    ChunkArgs::Context
                } else {
                    ChunkArgs::State
                },
                max_ops,
            );
            functions += gfns;
            let cdecl = if gsys { "let c = &mut k.ctx; " } else { "" };
            let gcnt = if std::env::var_os("CARC_PROF_GEN").is_some() {
                "k.counts[4] += 1; "
            } else {
                ""
            };
            gp.run[gi] = format!("{gcnt}{cdecl}\n{body}\n");
            let _ = writeln!(run, "        if g{gi} {{ {gcnt}{cdecl}\n{body}\n        }}");
        }
        // One statement per line; long lists become functions so no function grows past the
        // cap of docs/spikes/s1-build-time.md.
        let lines = |t: &str| -> Vec<String> { t.lines().map(str::to_string).collect() };
        if !gcopy.is_empty() {
            let b = chunked(
                &format!("gcp{gi}"),
                tdi,
                &crate::fast::group_copy_in(&lines(&gcopy)),
                &mut code,
                &mut functions,
                max_ops,
            );
            gp.copy[gi] = format!("{b}\n");
            let _ = writeln!(copyin, "        if g{gi} {{\n{b}\n        }}");
        }
        if !gcommit.is_empty() {
            let b = chunked(
                &format!("gcm{gi}"),
                tdi,
                &lines(&gcommit),
                &mut code,
                &mut functions,
                max_ops,
            );
            gp.commit[gi] = format!("{b}\n");
            let _ = writeln!(commit, "        if g{gi} {{\n{b}\n        }}");
        }
    }
    if fwfuse {
        let mut words: BTreeSet<usize> = BTreeSet::new();
        if !vec_active {
            let _ = writeln!(fwfuse_s, "        let mut fw = [0u64; {clk_words}];");
        }
        // lane v9-trig: the vector sampler's triggers with at most two dispatch words raise them from a table, one fired bit
        // at a time; the others keep the mask statements
        let mut tv_w: Vec<[usize; 2]> = vec![[0; 2]; trig_nv];
        let mut tv_m: Vec<[u64; 2]> = vec![[0; 2]; trig_nv];
        let mut tv_light: HashSet<String> = HashSet::new();
        if vec_active {
            for (ti, j) in &vec_pos {
                let tok = format!("t{ti}");
                if let Some(ws) = tok_fw.get(&tok)
                    && ws.len() <= 2
                {
                    if !(trigvec_unsafe() && *j == 0) {
                        for (k, (w, m)) in ws.iter().enumerate() {
                            tv_w[*j][k] = *w;
                            tv_m[*j][k] = *m;
                        }
                    }
                    tv_light.insert(tok);
                }
            }
        }
        for (tok, ws) in &tok_fw {
            for (w, m) in ws {
                words.insert(*w);
                if vec_active && tv_light.contains(tok) {
                    continue;
                }
                let _ = writeln!(
                    fwfuse_s,
                    "        fw[{w}] |= ({tok} as u64).wrapping_neg() & {m:#x}u64;"
                );
            }
        }
        if vec_active {
            let tw = trig_nv.div_ceil(64);
            let pol: Vec<String> = trig_vec[..trig_nv]
                .iter()
                .map(|(ti, _)| u8::from(sch.triggers[*ti].edge == Edge::Pos).to_string())
                .collect();
            let tvw: Vec<String> = tv_w
                .iter()
                .map(|e| format!("[{}, {}]", e[0], e[1]))
                .collect();
            let tvm: Vec<String> = tv_m
                .iter()
                .map(|e| format!("[{:#x}, {:#x}]", e[0], e[1]))
                .collect();
            let _ = writeln!(
                code,
                "static TVPOL: [u8; {nv}] = [{pol}];\nstatic TVW: [[u16; 2]; {nv}] = [{tvw}];\nstatic TVM: [[u64; 2]; {nv}] = [{tvm}];",
                nv = trig_nv,
                pol = pol.join(", "),
                tvw = tvw.join(", "),
                tvm = tvm.join(", ")
            );
            let mut fw_fast = String::new();
            let _ = writeln!(
                fw_fast,
                "        for wi in 0..{tw}usize {{\n                let mut m = tw[wi];\n                while m != 0 {{\n                    let j = wi * 64 + m.trailing_zeros() as usize;\n                    m &= m - 1;\n                    fw[TVW[j][0] as usize] |= TVM[j][0];\n                    fw[TVW[j][1] as usize] |= TVM[j][1];\n                }}\n            }}"
            );
            sample = sample.replacen("        //@FWVEC@\n", &fw_fast, 1);
            // the run of the sources is verified once: the three runs (value planes, unknown planes, previous samples) must be
            // contiguous bytes, else every round takes the general text
            let addr = |f: &dyn Fn(usize, usize) -> String| -> String {
                trig_vec[..trig_nv]
                    .iter()
                    .map(|(ti, n)| format!("std::ptr::addr_of!(s.{}) as usize", f(*ti, *n)))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let qv = addr(&|_, n| format!("qv{n}"));
            let qx = addr(&|_, n| format!("qx{n}"));
            let tp = addr(&|ti, _| format!("tp{ti}"));
            let _ = write!(
                code,
                "#[inline(never)]\nfn trigv_init(s: &mut D{tdi}) {{\n    let b = (s as *const D{tdi}) as usize;\n    let qv: [usize; {nv}] = [{qv}];\n    let qx: [usize; {nv}] = [{qx}];\n    let tp: [usize; {nv}] = [{tp}];\n    let run = |a: &[usize; {nv}]| a[0] >= b && a.windows(2).all(|w| w[1] == w[0] + 1);\n    if run(&qv) && run(&qx) && run(&tp) {{\n        s.tvq = (qv[0] - b) as u32;\n        s.tvx = (qx[0] - b) as u32;\n        s.tvt = (tp[0] - b) as u32;\n        s.tvk = 1;\n    }} else {{\n        s.tvk = 2;\n    }}\n    if std::env::var_os(\"CARC_TRIGV_LOG\").is_some() {{\n        eprintln!(\"carc-trigv: {nv} triggers, runs {{}} {{}} {{}}, state {{}}\", run(&qv), run(&qx), run(&tp), s.tvk);\n    }}\n}}\n\n",
                nv = trig_nv
            );
            functions += 1;
        }
        if !words.is_empty() {
            let e: Vec<String> = words.iter().map(|w| format!("fw[{w}]")).collect();
            any.push(format!("(({}) != 0)", e.join(" | ")));
        }
    }
    // lane v9-c906c: the X-free copies of the arms (`arm_bit_guard`) share a code budget; the ones of least benefit per byte go first
    let xarm_bit_drop = arm_bit_drops(&arm_fast, xarm_bit);
    if std::env::var_os("CARC_NATIVE_LOG").is_some() && xarm_bit {
        let all: usize = arm_fast
            .values()
            .filter(|e| e.0 && e.1 >= 2)
            .map(|e| e.3.len())
            .sum();
        eprintln!(
            "carc-native: X-free arm copies {all} bytes of source, {} of {} arms dropped (budget {})",
            xarm_bit_drop.len(),
            arm_fast.values().filter(|e| e.0 && e.1 >= 2).count(),
            arm_bit_budget()
        );
    }
    let outline_arms = std::env::var_os("CARC_NO_CRUN_OUTLINE").is_none();
    let outline_bytes: usize = std::env::var("CARC_CRUN_OUTLINE_BYTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(CRUN_ARM_OUTLINE);
    if use_disp {
        // one function per `cm` word: run the dirty units of the fired groups in bit order, then
        // (a second function) commit the targets of the units that ran
        let always: Vec<u64> = (0..clk_words)
            .map(|w| {
                clk_always
                    .iter()
                    .filter(|b| *b / 64 == w)
                    .fold(0u64, |m, b| m | (1u64 << (b % 64)))
            })
            .collect();
        for w in 0..clk_words {
            // An arm with a long body becomes a function of its own: a function of a megabyte or
            // more puts its whole crate on the huge-function opt-level 0 (`crates::HUGE_FN_BYTES`),
            // and with up to 64 arms of 30 KB each `crun` was one (XiangShan mini-chisel6: 35.9 % of
            // the instructions, at -O0). `CARC_NO_CRUN_OUTLINE=1` keeps the arms in the dispatch.
            let mut arms = String::new();
            for (b, t) in merge_arms(&arm_run[w]) {
                let t = arm_bit_guard(
                    &arm_fast,
                    xarm_bit && !xarm_bit_drop.contains(&(w * 64 + b)),
                    w * 64 + b,
                    t,
                    xarm_bit_drop.contains(&(w * 64 + b)),
                );
                let t = hoist_wide_snaps(t, &is_wide_top);
                if outline_arms && t.len() > outline_bytes {
                    let _ = write!(
                        code,
                        "#[allow(unused_variables)]\n#[inline(never)]\nfn cra{w}_{b}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n{t}\n}}\n\n"
                    );
                    functions += 1;
                    // lane v10-arm2s: the cold form of the arm, for the tier pass (`tiers_cold.rs`)
                    if crate::tiers::active()
                        && crate::tiers_cold::on()
                        && let Some((true, units, outs)) = arm_cold.get(&(w * 64 + b))
                        && !outs.is_empty()
                    {
                        code.push_str(&crate::tiers_cold::arm_fn(
                            w,
                            b,
                            &tdi.to_string(),
                            units,
                            outs,
                        ));
                    }
                    let _ = writeln!(arms, "            {b} => {{ cra{w}_{b}(s, k); }}");
                } else {
                    let _ = writeln!(arms, "            {b} => {{ {t} }}");
                }
            }
            // only the units with a commit left for the second pass leave a bit for it
            let rn_mask = arm_commit[w].iter().fold(0u64, |m, (b, _)| m | (1u64 << b));
            let rn_line = if rn_mask != 0 {
                format!("        s.rn[{w}] |= bit & {rn_mask:#x}u64;\n")
            } else {
                String::new()
            };
            let or_always = if always[w] != 0 {
                format!("    s.cm[{w}] |= {:#x}u64;\n", always[w])
            } else {
                String::new()
            };
            if dispatch_seq() {
                // each arm behind its own test of its bit, in bit order (a
                // bit that no arm handles is only cleared)
                let mut body = String::new();
                let mut armed = 0u64;
                // in bit order: the table picks the lowest set bit, the arms are not stored sorted
                let mut merged = merge_arms(&arm_run[w]);
                merged.sort_by_key(|(b, _)| *b);
                for (b, t) in merged {
                    let t = arm_bit_guard(
                        &arm_fast,
                        xarm_bit && !xarm_bit_drop.contains(&(w * 64 + b)),
                        w * 64 + b,
                        t,
                        xarm_bit_drop.contains(&(w * 64 + b)),
                    );
                    let t = hoist_wide_snaps(t, &is_wide_top);
                    let bit = 1u64 << b;
                    armed |= bit;
                    let rn = if rn_mask & bit != 0 {
                        format!("s.rn[{w}] |= {bit:#x}u64; ")
                    } else {
                        String::new()
                    };
                    let call = if outline_arms && t.len() > outline_bytes {
                        format!("cra{w}_{b}(s, k);")
                    } else {
                        t
                    };
                    let _ = writeln!(
                        body,
                        "    if s.cm[{w}] & fw & {bit:#x}u64 != 0 {{ s.cm[{w}] &= !{bit:#x}u64; {rn}{{ {call} }} }}"
                    );
                }
                let _ = write!(
                    code,
                    "#[inline(never)]\nfn crun{w}(s: &mut D{tdi}, k: &mut Kernel<World>, fw: u64) {{\n{or_always}{body}    s.cm[{w}] &= !(fw & {:#x}u64);\n}}\n\n",
                    !armed
                );
            } else {
                let _ = write!(
                    code,
                    "#[inline(never)]\nfn crun{w}(s: &mut D{tdi}, k: &mut Kernel<World>, fw: u64) {{\n{or_always}    let mut pos = 0u32;\n    loop {{\n        let m = s.cm[{w}] & fw & (u64::MAX << pos);\n        if m == 0 {{\n            break;\n        }}\n        let b = m.trailing_zeros();\n        let bit = 1u64 << b;\n        s.cm[{w}] &= !bit;\n{rn_line}        match b {{\n{arms}            _ => {{}}\n        }}\n        if b == 63 {{\n            break;\n        }}\n        pos = b + 1;\n    }}\n}}\n\n"
                );
            }
            functions += 1;
            if dispatch_seq() {
                let mut body = String::new();
                let mut merged = merge_commit_arms(&arm_commit[w]);
                merged.sort_by_key(|(b, _)| *b);
                for (b, t) in merged {
                    let t = xcommit_guard(&t, &commit_fast);
                    let _ = writeln!(body, "    if m & {:#x}u64 != 0 {{\n{t}    }}", 1u64 << b);
                }
                let _ = write!(
                    code,
                    "#[inline(never)]\nfn ccm{w}(s: &mut D{tdi}) {{\n    let m = s.rn[{w}];\n    s.rn[{w}] = 0;\n{body}}}\n\n"
                );
            } else {
                let arms: String = merge_commit_arms(&arm_commit[w])
                    .iter()
                    .map(|(b, t)| {
                        format!(
                            "            {b} => {{\n{}            }}\n",
                            xcommit_guard(t, &commit_fast)
                        )
                    })
                    .collect();
                let _ = write!(
                    code,
                    "#[inline(never)]\nfn ccm{w}(s: &mut D{tdi}) {{\n    let mut m = s.rn[{w}];\n    s.rn[{w}] = 0;\n    while m != 0 {{\n        let b = m.trailing_zeros();\n        m &= m - 1;\n        match b {{\n{arms}            _ => {{}}\n        }}\n    }}\n}}\n\n"
                );
            }
            functions += 1;
        }
        if let Some(sg) = open_seg.take() {
            flush_seg(&mut run, &mut commit, &mut fw_set, seg_words[sg]);
        }
        // the assertion-control state decides whether a silent unit would report: when it changes,
        // the units that skip on that ground run again
        let mut silent_w = vec![0u64; clk_words];
        for k in &silent_units {
            if let Some(b) = clk_bit.get(k) {
                silent_w[b / 64] |= 1u64 << (b % 64);
            }
        }
        let mut ctl = String::new();
        if silent_w.iter().any(|m| *m != 0) {
            let mut f = format!("#[inline(never)]\nfn silent_wake(s: &mut D{tdi}) {{\n");
            for (w, m) in silent_w.iter().enumerate() {
                if *m != 0 {
                    let _ = writeln!(f, "    s.cm[{w}] |= {m:#x}u64;");
                }
            }
            f.push_str("}\n\n");
            code.push_str(&f);
            functions += 1;
            ctl.push_str(
                "        if k.ctx.assert_changed() {\n            silent_wake(s);\n        }\n",
            );
        }
        run = if fwfuse {
            format!("{ctl}{run}")
        } else {
            format!("        let mut fw = [0u64; {clk_words}];\n{ctl}{run}")
        };
    }
    // The counters of the bit sets the clusters test (`xs`): their number, their start values, the tables of which
    // sets a bit belongs to and the functions that flip a bit and keep the counters (lane v8-xfloor).
    let mut cx_chk = String::new();
    if crate::fast::xb_present() && crate::fast::xcount_on() {
        let nbits = crate::fast::xb_words() * 8;
        let xs_sets = xs.sets();
        let n = xs_sets.len();
        // lane v10-tiers (`CARC_TIERS=1`): the cold mask, the tier runtime and the hook of `xflip`
        let tier_rt = crate::tiers::prepare(tdi, &xs_sets, xchk, &|v| {
            d.defs[top_def]
                .vars
                .get(carc_ir::VarId::new(v))
                .map(|x| x.name.to_string())
                .unwrap_or_default()
        });
        code.push_str(&tier_rt);
        // a counter never exceeds the number of bits of its set: the narrowest integer that holds the largest set
        // (`CARC_NO_CX_NARROW=1` keeps `u32`; the counters are touched by every cluster entry, so their lines are hot)
        let max_bits: usize = xs_sets
            .iter()
            .map(|set| {
                set.iter()
                    .map(|(_, m)| m.count_ones() as usize)
                    .sum::<usize>()
            })
            .max()
            .unwrap_or(0);
        let cxt = if std::env::var_os("CARC_NO_CX_NARROW").is_some()
            || max_bits > usize::from(u16::MAX)
        {
            "u32"
        } else if max_bits > usize::from(u8::MAX) {
            "u16"
        } else {
            "u8"
        };
        let init = if crate::ty::x_init() {
            // every variable starts unknown: each counter starts at the number of bits of its set that name a variable
            let live: BTreeSet<usize> = crate::fast::qsplit_vars()
                .iter()
                .map(|(v, _)| *v)
                .chain(crate::fast::qarr_vars().iter().map(|(v, ..)| *v))
                .filter_map(crate::fast::xbit)
                .collect();
            let cs: Vec<String> = xs_sets
                .iter()
                .map(|set| {
                    set.iter()
                        .map(|(byte, mask)| {
                            (0..8)
                                .filter(|i| {
                                    mask & (1u8 << i) != 0 && live.contains(&(byte * 8 + i))
                                })
                                .count()
                        })
                        .sum::<usize>()
                        .to_string()
                })
                .collect();
            // (the last counter is the sink of the padded fan-out lists of `xflip`)
            if cs.is_empty() {
                "[0]".to_string()
            } else {
                format!("[{}, 0]", cs.join(", "))
            }
        } else {
            format!("[0{cxt}; {}]", n + 1)
        };
        if let Some(t) = def_code.get_mut(&tdi) {
            *t = t
                .replacen("/*XCX_T*/", cxt, 1)
                .replacen("/*XCX_N*/", &(n + 1).to_string(), 1)
                .replacen("/*XCX_I*/", &init, 1);
        }
        let mut of_bit: Vec<Vec<usize>> = vec![Vec::new(); nbits];
        for (k, set) in xs_sets.iter().enumerate() {
            for (byte, mask) in set {
                for i in 0..8 {
                    if mask & (1u8 << i) != 0 {
                        of_bit[byte * 8 + i].push(k);
                    }
                }
            }
        }
        // The fan-out lists: the first `FAN` counters of each bit sit in a padded row (`XF4`, the sink counter `n` fills it up), so a
        // flip adds to `FAN` counters without a loop; only a longer list goes through `XFL` (lane v9-xseq; `CARC_XFLIP_FAN=<k>`,
        // 0 keeps the loop over the whole list).
        let fan: usize = std::env::var("CARC_XFLIP_FAN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(4);
        let mut offs: Vec<String> = Vec::with_capacity(nbits + 1);
        let mut list: Vec<String> = Vec::new();
        let mut rows: Vec<String> = Vec::with_capacity(nbits);
        for ks in &of_bit {
            offs.push(list.len().to_string());
            let (a, b) = ks.split_at(ks.len().min(fan));
            let mut row: Vec<String> = a.iter().map(|k| k.to_string()).collect();
            row.resize(fan, n.to_string());
            rows.push(format!("[{}]", row.join(", ")));
            list.extend(b.iter().map(|k| k.to_string()));
        }
        offs.push(list.len().to_string());
        let _ = writeln!(
            code,
            "static XFO: [u32; {}] = [{}];\nstatic XFL: [u32; {}] = [{}];\n",
            offs.len(),
            offs.join(", "),
            list.len().max(1),
            if list.is_empty() {
                "0".to_string()
            } else {
                list.join(", ")
            }
        );
        // the row entries index `cx` (n + 1 counters with the sink): u16 when they fit, which halves the table the flips read (its loads
        // were most of `xflip`'s samples on BlackParrot; `CARC_XF4_U32=1` keeps u32)
        let xft = if n < u16::MAX as usize && std::env::var_os("CARC_XF4_U32").is_none() {
            "u16"
        } else {
            "u32"
        };
        if fan > 0 {
            let _ = writeln!(
                code,
                "static XF4: [[{xft}; {fan}]; {nbits}] = [{}];\n",
                rows.join(", ")
            );
        }
        // `CARC_XCOUNT_UNSAFE=noinc` (generation time; UNSOUND, for the reducer that proves the counters load-bearing):
        // a bit that turns on does not raise the counters of its sets
        let noinc = std::env::var("CARC_XCOUNT_UNSAFE").is_ok_and(|v| v == "noinc");
        let up = if noinc { "0" } else { "1" };
        let row_adds: String = (0..fan)
            .map(|i| {
                format!("    {{ let k = e[{i}] as usize; s.cx[k] = s.cx[k].wrapping_add(d); }}\n")
            })
            .collect();
        // the bit is flipped by one 8-byte read-modify-write of its word: the guards read the bitmap as `u64` words, and a word load
        // that covers a byte that was just stored cannot be forwarded from the store buffer (lane v9-xseq; `CARC_NO_XFLIP_WORD=1`)
        let flipx = if std::env::var_os("CARC_NO_XFLIP_WORD").is_some() {
            "    s.xb[b >> 3] ^= 1u8 << (b & 7);\n"
        } else {
            "    carcilator_rt::native::quad::xb_flip_word(&mut s.xb, b);\n"
        };
        let body = if fan > 0 {
            format!(
                "{flipx}    let d: {cxt} = if on {{ {up} }} else {{ {cxt}::MAX }};\n    if on {{ s.xn += 1; }} else {{ s.xn -= 1; }}\n    let e = &XF4[b];\n{row_adds}    let (lo, hi) = (XFO[b] as usize, XFO[b + 1] as usize);\n    for &k in &XFL[lo..hi] {{ let k = k as usize; s.cx[k] = s.cx[k].wrapping_add(d); }}\n"
            )
        } else {
            let inc = if noinc {
                ""
            } else {
                "for &k in &XFL[lo..hi] { s.cx[k as usize] += 1; }"
            };
            format!(
                "{flipx}    let (lo, hi) = (XFO[b] as usize, XFO[b + 1] as usize);\n    if on {{\n        s.xn += 1;\n        {inc}\n    }} else {{\n        s.xn -= 1;\n        for &k in &XFL[lo..hi] {{ s.cx[k as usize] -= 1; }}\n    }}\n"
            )
        };
        let body = format!("{}{body}", crate::tiers::xflip_hook());
        // `CARC_XFLIP_COUNT=1` (generation time, measurement): every flip counted per bit, dumped at exit with `CARC_RT_STATS=1`
        let body = if std::env::var_os("CARC_XFLIP_COUNT").is_some() {
            format!("    carcilator_rt::native::quad::xflip_count(b, on);\n{body}")
        } else {
            body
        };
        // lane v10-div: `CARC_TIER_DUMP=1` traces every `xbp`/`xbc` call of the bits in `CARC_XTRACE` (run time)
        let (xtp, xtc) = if std::env::var_os("CARC_TIER_DUMP").is_some() && crate::tiers::on() {
            (
                "    xtrace_call(s, b, on, 0);\n",
                "    xtrace_call(s, b, false, 1);\n",
            )
        } else {
            ("", "")
        };
        let _ = writeln!(
            code,
            "#[cold]\n#[inline(never)]\npub fn xflip(s: &mut D{tdi}, b: usize, on: bool) {{\n{body}}}\n\n#[inline(always)]\npub fn xbp(s: &mut D{tdi}, b: usize, on: bool) {{\n{xtp}    if (s.xb[b >> 3] & (1u8 << (b & 7)) != 0) != on {{\n        xflip(s, b, on);\n    }}\n}}\n\n#[inline(always)]\npub fn xbc(s: &mut D{tdi}, b: usize) -> bool {{\n{xtc}    if s.xb[b >> 3] & (1u8 << (b & 7)) == 0 {{\n        return false;\n    }}\n    xflip(s, b, false);\n    true\n}}\n"
        );
        functions += 3;
        // the counters against the bitmap, in chunks (`CARC_XB_CHECK`)
        for (c, chunk) in xs_sets.chunks(128).enumerate() {
            let mut body = String::new();
            for (j, set) in chunk.iter().enumerate() {
                let bits: Vec<String> = set
                    .iter()
                    .map(|(b, m)| format!("({b}, {m:#x}u8)"))
                    .collect();
                let _ = writeln!(
                    body,
                    "    carcilator_rt::native::quad::xb_verify_set(&s.xb, &[{}], s.cx[{}] as u32, what);",
                    bits.join(", "),
                    c * 128 + j
                );
            }
            let _ = writeln!(
                cx_chk,
                "#[inline(never)]\nfn cx_chk{c}(s: &D{tdi}, what: &str) {{\n{body}}}"
            );
        }
    }
    // the functions of the per-array X-present bits (lane v8-xarr)
    let xa_fns = crate::fast::xarr_helpers(tdi);
    if !xa_fns.is_empty() {
        code.push_str(&xa_fns);
        functions += crate::fast::qarr_vars().len() * 4;
    }
    // `CARC_XB_CHECK=1` (generation time): the X-present bitmap is verified against the unknown planes at the end of
    // every evaluation function (a writer of a plane that forgot the bitmap panics there)
    let xchk_fn = if xchk {
        let ents: Vec<String> = crate::fast::qsplit_vars()
            .iter()
            .filter_map(|(v, qw)| {
                let b = crate::fast::xbit(*v)?;
                Some(if *qw > crate::fast::MAX_QUAD {
                    format!("({b}, carcilator_rt::native::quad::plane_nz(&s.qx{v}))")
                } else {
                    format!("({b}, s.qx{v} != 0)")
                })
            })
            .collect();
        // an array's bit may be set while no element has an unknown bit (the rescan is lazy), never the other way round
        let aents: Vec<String> = crate::fast::qarr_vars()
            .iter()
            .filter_map(|(v, ..)| Some(format!("({}, xau{v}(s))", crate::fast::xbit(*v)?)))
            .collect();
        let nents: Vec<String> = crate::fast::nshadow_vars()
            .iter()
            .filter_map(|v| Some(format!("({}, s.nx{v} != 0)", crate::fast::xbit(*v)?)))
            .collect();
        // chunks of 256 entries: one function over every variable of a big design takes rustc minutes
        let mut fns = String::new();
        let mut calls = String::new();
        // lane v10-tiers2: while tier S runs the hot bits are only a superset (always set): that check covers the cold bits
        let mut calls_s = String::new();
        let mut calls_rest = String::new();
        let ents_cold: Vec<String> = crate::fast::qsplit_vars()
            .iter()
            .filter(|(v, _)| crate::tiers::var_is_cold(*v))
            .filter_map(|(v, qw)| {
                let b = crate::fast::xbit(*v)?;
                Some(if *qw > crate::fast::MAX_QUAD {
                    format!("({b}, carcilator_rt::native::quad::plane_nz(&s.qx{v}))")
                } else {
                    format!("({b}, s.qx{v} != 0)")
                })
            })
            .collect();
        for (k, c) in ents_cold.chunks(256).enumerate() {
            let _ = writeln!(
                fns,
                "#[inline(never)]\nfn xb_chkc{k}(s: &D{tdi}, what: &str) {{\n    carcilator_rt::native::quad::xb_verify_bits(&s.xb, &[{}], what);\n}}",
                c.join(", ")
            );
            let _ = writeln!(calls_s, "    xb_chkc{k}(s, what);");
        }
        for (k, c) in ents.chunks(256).enumerate() {
            let _ = writeln!(
                fns,
                "#[inline(never)]\nfn xb_chk{k}(s: &D{tdi}, what: &str) {{\n    carcilator_rt::native::quad::xb_verify_bits(&s.xb, &[{}], what);\n}}",
                c.join(", ")
            );
            let _ = writeln!(calls, "    xb_chk{k}(s, what);");
        }
        for (k, c) in aents.chunks(256).enumerate() {
            let _ = writeln!(
                fns,
                "#[inline(never)]\nfn xa_chk{k}(s: &D{tdi}, what: &str) {{\n    carcilator_rt::native::quad::xb_verify_sup(&s.xb, &[{}], what);\n}}",
                c.join(", ")
            );
            let _ = writeln!(calls_rest, "    xa_chk{k}(s, what);");
        }
        for (k, c) in nents.chunks(256).enumerate() {
            let _ = writeln!(
                fns,
                "#[inline(never)]\nfn nb_chk{k}(s: &D{tdi}, what: &str) {{\n    carcilator_rt::native::quad::nb_verify(&s.nb, &[{}], what);\n}}",
                c.join(", ")
            );
            let _ = writeln!(calls_rest, "    nb_chk{k}(s, what);");
        }
        for c in 0..xs.sets().len().div_ceil(128) {
            let _ = writeln!(calls_rest, "    cx_chk{c}(s, what);");
        }
        let calls = if crate::tiers::on() && crate::tiers::hot_twins() {
            format!(
                "    if s.tier_s {{\n{calls_s}{calls_rest}    }} else {{\n{calls}{calls_rest}    }}\n"
            )
        } else {
            format!("{calls}{calls_rest}")
        };
        let tier_verify = crate::tiers::verify_call();
        format!(
            "{fns}{cx_chk}#[inline(never)]\nfn xb_check(s: &D{tdi}, what: &str) {{\n{calls}    carcilator_rt::native::quad::xb_verify_count(&s.xb, s.xn, what);\n{tier_verify}}}\n"
        )
    } else {
        String::new()
    };
    code.push_str(&xchk_fn);
    let any_expr = if any.is_empty() {
        "false".to_string()
    } else if any.len() > 96 {
        // thousands of terms in one expression: rustc time is far more than linear (NVDLA)
        let mut e = String::from("{ let mut a = false; ");
        for chunk in any.chunks(64) {
            let _ = write!(e, "a |= {}; ", chunk.join(" | "));
        }
        e.push_str("a }");
        e
    } else {
        any.join(" | ")
    };
    // Which top variables dynamic code must hear about, which the static part reads.
    let mut inputs: BTreeSet<usize> = BTreeSet::new();
    let mut written: BTreeSet<usize> = BTreeSet::new();
    for u in &statics {
        if u.inst != top {
            continue;
        }
        if let Some((rd, wr)) = fn_io.get(&(top_def.index(), u.unit.index())) {
            for (pre, v, o) in rd {
                if pre == "s" && *o == top_def {
                    inputs.insert(*v);
                }
            }
            for (pre, v, o, _, _) in wr {
                if pre == "s" && *o == top_def {
                    written.insert(*v);
                }
            }
        }
    }
    for t in &sch.triggers {
        if t.unit.inst == top
            && let Some(c) = var_cell(&t.place)
        {
            inputs.insert(c);
        }
    }
    for cur in &trig_cur {
        if let Some(c) = cur
            .strip_prefix("s.v")
            .and_then(|n| n.parse::<usize>().ok())
            && is_plain(cur)
        {
            inputs.insert(c);
        }
    }
    let mut dropped: Vec<String> = Vec::new();
    // Every variable written by both sides is reported in one plan: the replan moves all their
    // static writers at once (flat OpenTitan needed one plan of 17 s per variable otherwise).
    let mut both_written = false;
    for w in &dyn_writes {
        if written.contains(w)
            && dyn_writes_excl.contains(w)
            && !bit_disjoint_writers(
                d,
                &an,
                top_def,
                *w,
                dyn_wunits.get(w).map(Vec::as_slice),
                dyn_writers.get(w).copied().unwrap_or(0),
                &statics,
                top,
                &fn_io,
            )
        {
            // the static writers of the variable go to the event kernel (replan)
            for u in &statics {
                if u.inst == top
                    && fn_io
                        .get(&(top_def.index(), u.unit.index()))
                        .is_some_and(|(_, wr)| {
                            wr.iter().any(|x| x.0 == "s" && x.1 == *w && x.2 == top_def)
                        })
                {
                    unit_failed(
                        (top_def.index(), u.unit.index()),
                        &format!(
                            "writes `{}`, which dynamic code also writes",
                            dd.vars[carc_ir::VarId::new(*w)].name.as_str()
                        ),
                    );
                }
            }
            both_written = true;
            continue;
        }
        // A resolved net that dynamic code drives is the kernel's: the event-driven stores
        // resolve the drivers, which a native field cannot. It leaves the native fields; what
        // static code touches it then goes to the event kernel (replan).
        // Procedural writes of a net share one driver (last write wins, `PROC_DRIVER`), so a wire
        // that static clocked code writes and only stimulus-like dynamic code (an `initial` body
        // that runs once before any edge) also writes behaves as a variable does: the native field
        // takes both. (`output reg` ports of a flattened bus model: `arready = 1` at time zero,
        // `arready <= ..` on the clock.) `CARC_NO_NET_STIM=1` restores the old rule.
        let net_stim = written.contains(w)
            && !dyn_writes_excl.contains(w)
            && std::env::var_os("CARC_NO_NET_STIM").is_none();
        let nd = matches!(
            dd.vars[carc_ir::VarId::new(*w)].kind,
            carc_ir::VarKind::Net { resolution, .. }
                if !((!written.contains(w) || net_stim)
                    && (dyn_writers.get(w).copied().unwrap_or(0) <= 1 || net_stim)
                    && resolution == carc_ir::Resolution::Wire)
        );
        if nd && nat_top.contains_key(w) {
            if crate::fast::exclude_native(top_def.index(), *w) {
                NATIVE_CHANGED.with(|c| c.set(true));
            }
            dropped.push(dd.vars[carc_ir::VarId::new(*w)].name.as_str().to_string());
            continue;
        }
        if !inputs.contains(w) && !written.contains(w) {
            continue;
        }
        // A net with one dynamic driver and no static one resolves to that driver's value.
        let single =
            (!written.contains(w) && dyn_writers.get(w).copied().unwrap_or(0) <= 1) || net_stim;
        if matches!(
            dd.vars[carc_ir::VarId::new(*w)].kind,
            carc_ir::VarKind::Net { resolution, .. }
                if !(single && resolution == carc_ir::Resolution::Wire)
        ) {
            return unsup(format!(
                "dynamic write to net `{}`",
                dd.vars[carc_ir::VarId::new(*w)].name.as_str()
            ));
        }
    }
    if both_written {
        return unsup("a variable written by both dynamic and static code");
    }
    if !dropped.is_empty() {
        return unsup(format!(
            "nets driven by dynamic code leave the native fields: {}",
            dropped.join(", ")
        ));
    }
    // Dynamic code reads and writes the native fields directly; waiters on a static result are
    // told after the evaluation (an unchanged value does not wake edge or change terms).
    let mut sync_out = String::new();
    // `np` is the value the waiters of a variable were last told. It follows the variable
    // whether or not anything waits (a waiter subscribes with the value it read, so a later
    // change back to an old `np` would otherwise be dropped), and starts at the value the first
    // evaluation computed, not at 0.
    let mut np_init = String::new();
    for (v, a) in &sync_arrs {
        // the element-wise report of a waited-on array (also called by the stores of event-driven
        // code): the waiters are told what changed against the copy they were last told
        // (an element above 128 bits is a `[u64; K]`: the waiters get it as a `BitVec`)
        let notify = if let Some(qw) = a.qw {
            format!(
                "k.notify_elem_big({v}, e as u32, &{});",
                crate::fast::qf_bv(qw, "x")
            )
        } else if a.ew > 128 {
            format!("k.notify_elem_big({v}, e as u32, &bvw({}, &x));", a.ew)
        } else {
            format!("k.notify_elem({v}, e as u32, {}, x as u128);", a.ew)
        };
        // eight elements at a time are compared as one slice (a vector compare): a store marks the array, the
        // scan then finds the one element of 256 that changed without visiting the others one by one
        // (`CARC_NO_ARRSYNC_CHUNK=1` scans element by element)
        let chunk = std::env::var_os("CARC_NO_ARRSYNC_CHUNK").is_none() && a.len >= 16;
        if chunk {
            let full = a.len / 8 * 8;
            let cmp = format!("s.v{v}[b..b + 8] != s.np{v}[b..b + 8]");
            let _ = write!(
                code,
                "#[inline(never)]\nfn arr_sync{v}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    for c in 0..{nc}usize {{\n        let b = c * 8;\n        if {cmp} {{\n            for e in b..b + 8 {{\n                let x = s.v{v}[e];\n                if x != s.np{v}[e] {{\n                    s.np{v}[e] = x;\n                    if k.watched({v}) {{ {notify} }}\n                }}\n            }}\n        }}\n    }}\n    for e in {full}usize..{len}usize {{\n        let x = s.v{v}[e];\n        if x != s.np{v}[e] {{\n            s.np{v}[e] = x;\n            if k.watched({v}) {{ {notify} }}\n        }}\n    }}\n}}\n\n",
                nc = a.len / 8,
                len = a.len
            );
        } else {
            let _ = write!(
                code,
                "#[inline(never)]\nfn arr_sync{v}(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    for e in 0..{len}usize {{\n        let x = s.v{v}[e];\n        if x != s.np{v}[e] {{\n            s.np{v}[e] = x;\n            if k.watched({v}) {{ {notify} }}\n        }}\n    }}\n}}\n\n",
                len = a.len
            );
        }
        functions += 1;
        if elem_set.contains(&(top_def.index(), *v)) {
            let _ = write!(
                code,
                "#[inline(never)]\nfn arr_sync_e{v}(s: &mut D{tdi}, k: &mut Kernel<World>, e: usize) {{\n    let x = s.v{v}[e];\n    if x != s.np{v}[e] {{\n        s.np{v}[e] = x;\n        if k.watched({v}) {{ {notify} }}\n    }}\n}}\n\n"
            );
            functions += 1;
        }
        let _ = writeln!(np_init, "        s.np{v}.copy_from_slice(&s.v{v});");
    }
    if dirty_ok {
        // only the outputs a writer marked changed are visited
        if om_words > 0 {
            // One `match` of 89 000 arms (flat NVDLA) is more than rustc's borrow checker holds
            // (SIGKILL at 20 GB): above `SYNC_ARMS` arms the match is cut into functions of that
            // many arms and a short `match` on the quotient picks one.
            const SYNC_ARMS: usize = 2048;
            let chunked = om_idx.len() > SYNC_ARMS;
            let mut arms: Vec<(usize, String)> = Vec::new();
            let mut parts: BTreeMap<usize, Vec<(usize, String)>> = BTreeMap::new();
            for (v, i) in &om_idx {
                let body = if sync_arrs.contains_key(v) {
                    format!("arr_sync{v}(s, k)")
                } else {
                    let w = nat_top[v];
                    let b = format!(
                        "{{ if {} {{ s.np{v} = s.v{v}; if k.watched({v}) {{ {} }} }} }}",
                        ne_txt(is_wide_top(*v), &format!("s.v{v}"), &format!("s.np{v}")),
                        notify_call(d, top_def, *v, &w, "s.v")
                    );
                    let _ = writeln!(np_init, "        s.np{v} = s.v{v};");
                    b
                };
                if chunked {
                    parts.entry(*i / SYNC_ARMS).or_default().push((*i, body));
                } else {
                    arms.push((*i, body));
                }
            }
            let dispatch = if chunked {
                let mut calls = String::new();
                for (c, body) in &parts {
                    let _ = write!(
                        code,
                        "#[inline(never)]\nfn sync_out_{c}(s: &mut D{tdi}, k: &mut Kernel<World>, i: usize) {{\n{}\n}}\n\n",
                        dispatch_tree("i", body)
                    );
                    functions += 1;
                    let _ = writeln!(calls, "            {c} => sync_out_{c}(s, k, w * 64 + b),");
                }
                format!(
                    "            match (w * 64 + b) / {SYNC_ARMS} {{\n{calls}            _ => {{}}\n            }}\n"
                )
            } else {
                format!(
                    "            let i = w * 64 + b;\n{}\n",
                    dispatch_tree("i", &arms)
                )
            };
            let om_any = if om_words <= 4 && std::env::var_os("CARC_NO_EMPTY_GUARD").is_none() {
                format!(
                    "({}) != 0",
                    (0..om_words)
                        .map(|w| format!("s.om[{w}]"))
                        .collect::<Vec<_>>()
                        .join(" | ")
                )
            } else {
                "true".to_string()
            };
            let _ = write!(
                code,
                "#[inline(always)]\nfn sync_out(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    if {om_any} {{\n        sync_out_go(s, k);\n    }}\n}}\n#[inline(never)]\nfn sync_out_go(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    for w in 0..{om_words}usize {{\n        let mut m = s.om[w];\n        if m == 0 {{\n            continue;\n        }}\n        s.om[w] = 0;\n        while m != 0 {{\n            let b = m.trailing_zeros() as usize;\n            m &= m - 1;\n{dispatch}        }}\n    }}\n}}\n\n"
            );
            functions += 1;
            sync_out.push_str("    sync_out(s, k);\n");
        }
    } else {
        for v in written.intersection(&dyn_refs) {
            let Some(w) = nat_top.get(v) else { continue };
            if lazy.contains_key(v) {
                continue;
            }
            let _ = writeln!(
                sync_out,
                "    if {} {{ s.np{v} = s.v{v}; if k.watched({v}) {{ {} }} }}",
                ne_txt(is_wide_top(*v), &format!("s.v{v}"), &format!("s.np{v}")),
                notify_call(d, top_def, *v, w, "s.v")
            );
            let _ = writeln!(np_init, "        s.np{v} = s.v{v};");
        }
    }
    // Event-driven code that watches or reads what the static part writes sees each round of
    // clocked logic as the interpreter's active/NBA iterations do: after one round (sample, run,
    // commit, settle) the kernel runs the woken threads and the event-driven non-blocking writes
    // of the step, then calls `static_eval` again for the next round (a derived clock that the
    // round moved). Without such code the rounds repeat in place.
    let one_round = if sync_out.is_empty() {
        String::new()
    } else {
        "        if moved {\n            s.again = true;\n            k.static_dirty = true;\n            break;\n        }\n".to_string()
    };
    // Combinational logic settles in the active region, ahead of the clocked sampling: the
    // threads its change wakes (a dynamic flop on a gated clock) run before the NBA commit and
    // read the values the interpreter's active region shows them. When the settle woke any, the
    // evaluation yields to the kernel and continues with the sampling on its next call.
    let notify = sync_out;
    let lim = sch.options.converge_limit;
    let mut save = String::new();
    let mut incr = String::new();
    let mut incr_comb: Vec<(usize, String)> = Vec::new();
    // Arrays that event-driven code writes (a testbench loading a RAM model): there is no value
    // to compare, the store's `k.dirty_in` is the change; both entry points consume it.
    let mut arr_arms: Vec<(usize, String)> = Vec::new();
    for v in watch.iter().filter(|v| is_arr(**v)) {
        let call = if (comb_in.contains(v) || tg_bit.contains_key(v)) && dirty_readers.is_some() {
            format!(" {}", marks_for(*v, None))
        } else {
            String::new()
        };
        arr_arms.push((*v, format!("{{{call} s.pm = true; }}")));
    }
    for v in watch.iter().filter(|v| !is_arr(**v)) {
        let call = if (comb_in.contains(v) || tg_bit.contains_key(v)) && dirty_readers.is_some() {
            format!(" {}", marks_for(*v, None))
        } else if comb_in.contains(v) {
            format!(" ein{v}(s, k);")
        } else {
            String::new()
        };
        if !ipvars.contains(v) {
            // written by static units too: a store marks the readers, no value to compare
            incr_comb.push((*v, format!("{{{call} s.pm = true; }}")));
            continue;
        }
        let _ = write!(save, " s.ip{v} = s.v{v};");
        if !new_entry || port_in(*v) {
            let _ = writeln!(
                incr,
                "        if {} {{ s.ip{v} = s.v{v};{call} moved = true; }}",
                ne_txt(is_wide_top(*v), &format!("s.v{v}"), &format!("s.ip{v}"))
            );
        }
        incr_comb.push((
            *v,
            format!(
                "{{ if {} {{ s.ip{v} = s.v{v};{call} s.pm = true; }} }}",
                ne_txt(is_wide_top(*v), &format!("s.v{v}"), &format!("s.ip{v}"))
            ),
        ));
    }
    // Can the static units themselves move a trigger source (derived clocks)?
    // `CARC_OLD_ROUNDS=1`: sample again after every round that can move a trigger source, whether
    // or not one moved (the behaviour before the precise check), for an A/B run of one binary.
    if !vec_moved.is_empty() {
        let mut mask = vec![0u8; trig_nv];
        for (j, _) in &vec_moved {
            mask[*j] = 0xff;
        }
        let mut chunks = String::new();
        for c in 0..trig_nv / 16 {
            if mask[c * 16..c * 16 + 16].iter().any(|m| *m != 0) {
                let o = c * 16;
                let _ = write!(
                    chunks,
                    "{}carcilator_rt::native::trigv::moved16(b.add(oqv + {o}), b.add(oqx + {o}), b.add(otp + {o}), TVMOV.as_ptr().add({o}))",
                    if chunks.is_empty() { "" } else { " || " }
                );
            }
        }
        let scalar: Vec<&str> = vec_moved.iter().map(|(_, ne)| ne.as_str()).collect();
        let ms: Vec<String> = mask.iter().map(u8::to_string).collect();
        let _ = write!(
            code,
            "static TVMOV: [u8; {nv}] = [{ms}];\n#[inline(never)]\nfn rmvv(s: &D{tdi}) -> bool {{\n    if s.tvk == 1 {{\n        let (oqv, oqx, otp) = (s.tvq as usize, s.tvx as usize, s.tvt as usize);\n        let b = (s as *const D{tdi}).cast::<u8>();\n        unsafe {{ {chunks} }}\n    }} else {{\n        {sc}\n    }}\n}}\n\n",
            nv = trig_nv,
            ms = ms.join(", "),
            sc = scalar.join(" || ")
        );
        functions += 1;
        round_checks.push("rmvv(s)".to_string());
    }
    let round_check = if round_checks.is_empty() {
        "false".to_string()
    } else if std::env::var_os("CARC_OLD_ROUNDS").is_some() {
        "true".to_string()
    } else if round_checks.len() > 96 {
        // A `||` chain of thousands of terms in one expression (NVDLA: one trigger per RAM bit)
        // took rustc more than two hours; chunked into functions it is linear.
        for (ci, chunk) in round_checks.chunks(64).enumerate() {
            let _ = write!(
                code,
                "#[inline(never)]\nfn rmv{ci}(s: &D{tdi}) -> bool {{\n    {}\n}}\n\n",
                chunk.join(" || ")
            );
            functions += 1;
        }
        let calls: Vec<String> = (0..round_checks.len().div_ceil(64))
            .map(|ci| format!("rmv{ci}(s)"))
            .collect();
        let _ = write!(
            code,
            "#[inline(never)]\nfn round_moved(s: &D{tdi}) -> bool {{\n    {}\n}}\n\n",
            calls.join(" || ")
        );
        functions += 1;
        "round_moved(s)".to_string()
    } else {
        round_checks.join(" || ")
    };
    let round_check = if sparse_on {
        // the sparse round asks the marked sources (`trig_moved`) and the sources without a mark
        if !sp_resid_moved.is_empty() {
            if sp_resid_moved.len() > 96 {
                for (ci, chunk) in sp_resid_moved.chunks(64).enumerate() {
                    let _ = write!(
                        code,
                        "#[inline(never)]\nfn rmvs{ci}(s: &D{tdi}) -> bool {{\n    {}\n}}\n\n",
                        chunk.join(" || ")
                    );
                    functions += 1;
                    sp_round_checks.push(format!("rmvs{ci}(s)"));
                }
            } else {
                sp_round_checks.push(format!("({})", sp_resid_moved.join(" || ")));
            }
        }
        let sp_check = if sp_round_checks.is_empty() {
            "false".to_string()
        } else {
            sp_round_checks.join(" || ")
        };
        format!("if s.sp {{ {sp_check} }} else {{ {round_check} }}")
    } else {
        round_check
    };
    let why_cnt = if std::env::var_os("CARC_PROF_GEN").is_some() {
        "    k.counts[5] += u64::from(s.again);\n    k.counts[6] += u64::from(s.ph1);\n"
    } else {
        ""
    };
    let pre = format!(
        "    let first = !s.init_done;\n{why_cnt}    let mut moved = first || s.again || std::mem::take(&mut s.pm);\n    s.again = false;\n    let resumed = std::mem::take(&mut s.ph1);\n    let mut xie = first && k.x_initial_edge;\n    // An edge the time-0 settle made waits for the first activation of the `initial` blocks, as in\n    // Verilator (`_eval_initial`, then `_eval_settle`, then the act region): the previous values\n    // stay as they were and a second evaluation (`Kernel::late_static`) fires it. Every evaluation before that one defers the same way (the hierarchy emitter's start-up settles again once a dynamic comb block dirties the static part).\n    let dfr = (first || k.late_static) && !k.x_initial_edge;\n    // The change terms of an `always @(a or b)` fire once at initialisation, after the `initial`\n    // blocks ran (V3SenExprBuilder: a change/hybrid term is true in the first act iteration).\n    let cl = !dfr && std::mem::take(&mut s.cfire);\n    let cf = cl && k.change_init;\n    if s.rp0 && !first {{\n        s.rp0 = false;\n{ps_replay}    }}\n"
    );
    let rd_call = if dirty_readers.is_some() {
        "    run_dirty(s, k);\n"
    } else {
        ""
    };
    let all_arms: Vec<(usize, String)> = incr_comb.iter().chain(arr_arms.iter()).cloned().collect();
    let dsp_all = dispatch_tree("vs", &all_arms);
    let dsp_arr = dispatch_tree("vs", &arr_arms);
    // An arm that calls into the kernel (`ein0(s, k)`: the input event of a hierarchy) cannot sit in a closure that `drain_dirty`
    // runs while it holds `k`: those arms take `k` from `drain_dirty_k`.
    let (dm_arr, dp_arr) = drain_form(&dsp_arr);
    let (dm_all, dp_all) = drain_form(&dsp_all);
    let arr_in = if arr_arms.is_empty() {
        String::new()
    } else {
        format!(
            "        k.{dm_arr}(|{dp_arr}| {{\n            let vs = v as usize;\n{dsp_arr}\n        }});\n"
        )
    };
    let entry = if new_entry {
        format!(
            "    if first {{{save}\n        eval_ico(s, k);\n        eval_comb(s, k);\n{np_init}    }} else {{\n        dirty_scan(s, k);\n{incr}        if std::mem::take(&mut s.pm) {{ moved = true; }}\n    }}\n{rd_call}"
        )
    } else {
        format!(
            "    if first {{{save}\n        eval_ico(s, k);\n        eval_comb(s, k);\n{np_init}    }} else {{\n{arr_in}{incr}    }}\n{rd_call}"
        )
    };
    // A watched variable the static units write too: its own commits are not input changes.
    let mut resync = String::new();
    for v in comb_in
        .iter()
        .filter(|v| top_written.contains(v) && !is_arr(**v) && ipvars.contains(v))
    {
        let _ = writeln!(resync, "    s.ip{v} = s.v{v};");
    }
    let phase1 = if notify.is_empty() {
        String::new()
    } else {
        let notify_s = notify.replace("w.sd.", "s.");
        format!(
            "    if !first && !resumed {{\n{notify_s}        if k.has_active() {{\n            s.again = true;\n            s.ph1 = true;\n            k.static_dirty = true;\n{resync}            drain_warns_now(k);\n            return;\n        }}\n    }}\n"
        )
    };
    let fin = if any_sys {
        "        if k.ctx.got_finish { k.status.get_or_insert(if k.ctx.got_error { Exit::Stop } else { Exit::Finish }); }\n"
    } else {
        ""
    };
    // The combinational part alone: what the inputs the event-driven code stored since the last
    // settle change downstream, run before a thread that may read it.
    let notify_c = if dirty_ok {
        if om_words > 0 {
            "    sync_out(s, k);\n".to_string()
        } else {
            String::new()
        }
    } else {
        let mut t = String::new();
        for v in written.intersection(&dyn_refs) {
            let Some(w) = nat_top.get(v) else { continue };
            if lazy.contains_key(v) {
                continue;
            }
            let _ = writeln!(
                t,
                "    if {} {{ s.np{v} = s.v{v}; if k.watched({v}) {{ {} }} }}",
                ne_txt(is_wide_top(*v), &format!("s.v{v}"), &format!("s.np{v}")),
                notify_call(d, top_def, *v, w, "s.v")
            );
        }
        t
    };
    if new_entry {
        // A few inputs (a testbench's clock, a reset): the match leaves the drain loop, where LLVM hoists every arm's previous-value
        // loads and stores into the loop prologue (about 55 instructions for the one clock input a toggle stores). Designs with
        // many inputs keep the match in the loop (v9-step: no gain measured on E902, VeeR-EL2, BlackParrot).
        // `CARC_NO_DIRTY_ONE=1` (generation time) keeps the loop form everywhere, `CARC_DIRTY_ONE=1` splits everywhere.
        let few_arms = all_arms.len() <= DIRTY_ONE_ARMS && dm_all == "drain_dirty";
        if std::env::var_os("CARC_NO_DIRTY_ONE").is_some()
            || (!few_arms && std::env::var_os("CARC_DIRTY_ONE").is_none())
        {
            let _ = write!(
                code,
                "#[inline(always)]\nfn dirty_scan(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    if !k.dirty_vars.is_empty() {{\n        dirty_scan_go(s, k);\n    }}\n}}\n#[inline(never)]\nfn dirty_scan_go(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    k.{dm_all}(|{dp_all}| {{\n        let vs = v as usize;\n{dsp_all}\n    }});\n}}\n\n"
            );
        } else {
            let _ = write!(
                code,
                "#[inline(always)]\nfn dirty_scan(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    if !k.dirty_vars.is_empty() {{\n        dirty_scan_go(s, k);\n    }}\n}}\n#[inline(always)]\nfn dirty_scan_go(s: &mut D{tdi}, k: &mut Kernel<World>) {{\n    k.drain_dirty(|v| dirty_one(s, v as usize));\n}}\n// One input per call: the match arms stay out of the drain loop, where LLVM hoisted every arm's loads and stores of the\n// previous-value fields into the loop prologue (about 55 instructions for the one clock input a toggle stores).\n#[inline(never)]\nfn dirty_one(s: &mut D{tdi}, vs: usize) {{\n{dsp_all}\n}}\n\n"
            );
        }
        let _ = write!(
            code,
            "#[inline(never)]\npub fn static_comb(w: &mut World, k: &mut Kernel<World>) {{\n{assoc_init}    let s = &mut w.sd;\n    if !s.init_done {{\n        return;\n    }}\n    dirty_scan(s, k);\n{rd_call}{resync}{notify_c}}}\n\n"
        );
        functions += 1;
    } else {
        let _ = write!(
            code,
            "#[inline(never)]\npub fn static_comb(w: &mut World, k: &mut Kernel<World>) {{\n{assoc_init}    let s = &mut w.sd;\n    if !s.init_done {{\n        return;\n    }}\n    k.{dm_all}(|{dp_all}| {{\n        let vs = v as usize;\n{dsp_all}\n    }});\n{rd_call}{resync}{notify_c}}}\n\n"
        );
    }
    functions += 1;
    // `CARC_PROF_GEN=1`: the generated evaluation tells the kernel's SIGPROF sampler which part
    // it is in (`CARC_RT_PROF=1` then splits the static-eval time).
    let pf = |n: u8| {
        if std::env::var_os("CARC_PROF_GEN").is_some() {
            format!("        k.prof({n});\n")
        } else {
            String::new()
        }
    };
    let c3 = if std::env::var_os("CARC_PROF_GEN").is_some() {
        "        k.counts[3] += 1;\n"
    } else {
        ""
    };
    let citer = if std::env::var_os("CARC_PROF_GEN").is_some() {
        "    k.counts[7] += u64::from(iter);\n"
    } else {
        ""
    };
    let pcn = if std::env::var_os("CARC_PROF_GEN").is_some() {
        "    k.counts[8] = s.pcnt[0];\n    k.counts[9] = s.pcnt[1];\n    k.counts[10] = s.pcnt[2];\n    k.counts[11] = s.pcnt[3];\n"
    } else {
        ""
    };
    let (p5, p6, p7, p8, p9, p10) = (pf(5), pf(6), pf(7), pf(8), pf(9), pf(10));
    // thousands of clocked groups: the flags move into arrays and the sections into functions
    // (`evalsplit.rs`), so no single function holds the whole schedule
    // adjacent flags with one body (the drain of one write queue under five groups) run it once
    let (copyin, commit) = if std::env::var_os("CARC_NO_SPARSE_TRIG").is_some() {
        (copyin, commit)
    } else {
        (
            crate::sparse::merge_identical_blocks(&copyin),
            crate::sparse::merge_identical_blocks(&commit),
        )
    };
    let sparse_round = if sparse_on {
        let split_pre_s = split_pre.clone();
        let pfx = |n: u8| pf(n);
        let mut by_bit: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (b, ne) in &sp_check {
            by_bit.entry(*b).or_default().push(ne.clone());
        }
        let sp_check_stmts: Vec<String> = by_bit
            .iter()
            .map(|(b, ne)| {
                format!(
                    "    if s.tg[{}] & {:#x}u64 == 0 && ({}) {{ panic!(\"trigger source {b} moved without a mark\"); }}\n",
                    b / 64,
                    1u64 << (b % 64),
                    ne.join(" || ")
                )
            })
            .collect();
        let sp = crate::sparse::build(&crate::sparse::Input {
            tdi,
            n_grp: mgroups.len(),
            tg_words,
            arms: &sp_arms,
            resid: &sp_resid,
            groups: &gp,
            check: &sp_check_stmts,
            seg_words: &seg_words,
            clk_words,
            prof: &pfx,
            split_pre: &split_pre_s,
            c3,
            fin,
        });
        code.push_str(&sp.code);
        functions += sp.functions;
        if let Some(f) = std::env::var_os("CARC_SPARSE_LOG") {
            // one line per design that got the sparse round (the regress runs count them)
            use std::io::Write as _;
            if let Ok(mut fh) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(f)
            {
                let _ = writeln!(
                    fh,
                    "sparse {} triggers {} groups {} segments",
                    sch.triggers.len(),
                    mgroups.len(),
                    seg_words.len()
                );
            }
        }
        if std::env::var_os("CARC_NATIVE_LOG").is_some() {
            eprintln!(
                "carc-native: sparse round: {} triggers ({} marked sources, {} without a mark), {} groups ({} straight-line, {} dispatching in {} segments), {} functions",
                sch.triggers.len(),
                sp_arms.len(),
                sp_resid.len(),
                mgroups.len(),
                gp.seg.iter().filter(|s| s.is_none()).count(),
                gp.seg.iter().filter(|s| s.is_some()).count(),
                seg_words.len(),
                sp.functions
            );
        }
        Some(sp.round)
    } else {
        None
    };
    let (sample, gflags, copyin, run, commit, any_expr) = match crate::evalsplit::split(
        tdi,
        sch.triggers.len(),
        mgroups.len(),
        &sample,
        &gflags,
        &copyin,
        &run,
        &commit,
    ) {
        Some(sp) => {
            code.push_str(&sp.code);
            functions += sp.functions;
            (
                sp.sample,
                sp.gflags,
                sp.copyin,
                sp.run,
                sp.commit,
                sp.any_expr,
            )
        }
        None => (sample, gflags, copyin, run, commit, any_expr),
    };
    let ufire_reg = if std::env::var_os("CARC_PROF_UNITS").is_some() {
        // (atomics, and the dump registered through the runtime's `at_exit`: an `extern "C" fn`
        // item would pin the profile to the binary crate and refuse the crate split)
        code.push_str(&format!(
            "static UFIRE: [std::sync::atomic::AtomicU64; {n}] = [const {{ std::sync::atomic::AtomicU64::new(0) }}; {n}];\nstatic UCHGL: [std::sync::atomic::AtomicU64; {n}] = [const {{ std::sync::atomic::AtomicU64::new(0) }}; {n}];\nstatic UCHG: [std::sync::atomic::AtomicU64; {n}] = [const {{ std::sync::atomic::AtomicU64::new(0) }}; {n}];\n#[inline(never)] pub fn ufire(b: usize) {{ UFIRE[b].fetch_add(1, std::sync::atomic::Ordering::Relaxed); }}\n#[inline(never)] pub fn uchg(b: usize) {{ let f = UFIRE[b].load(std::sync::atomic::Ordering::Relaxed); if UCHGL[b].swap(f, std::sync::atomic::Ordering::Relaxed) != f {{ UCHG[b].fetch_add(1, std::sync::atomic::Ordering::Relaxed); }} }}\nfn ufire_dump() {{ for i in 0..{n}usize {{ let (f, c) = (UFIRE[i].load(std::sync::atomic::Ordering::Relaxed), UCHG[i].load(std::sync::atomic::Ordering::Relaxed)); if f > 0 {{ eprintln!(\"UFIRE {{}} {{}} {{}}\", i, f, c); }} }} }}\n",
            n = (clk_words * 64).max(1)
        ));
        "        carcilator_rt::native::kernel::at_exit(ufire_dump);\n"
    } else {
        ""
    };
    // The delayed non-blocking writes the round's units queued go to the kernel's timed queue.
    // (Every site registered so far: a unit re-emitted for its direct targets registers again, the
    // earlier sites are then unused.)
    let dly_sites = crate::fast::dly_sites();
    let dly_drain = if dly_sites.is_empty() {
        ""
    } else {
        "        if !s.dq.is_empty() {\n            k.nba_dly(&mut s.dq, dly_dispatch);\n        }\n"
    };
    let tvinit = if vec_active {
        "        trigv_init(s);\n"
    } else {
        ""
    };
    let dense_round = format!(
        "{p7}{sample}{gflags}{fwfuse_s}        if !({any_expr}) {{ break; }}\n        k.static_nba = true;\n{c3}{p8}{copyin}{run}{p9}{commit}{fin}"
    );
    let round = match sparse_round {
        Some(sp) => {
            // The dense round is only the run-time fallback (`CARC_NO_SPARSE_TRIG=1`), but its locals are in this function's frame:
            // in a crate built at opt-level 0 (huge functions) nothing reuses a stack slot, and NVDLA's 58 000-line dense round made
            // `static_eval` a 19 MB frame whose stack probe touched every page on every call (39 % of gnet). A closure called at
            // once is its own function at opt-level 0 (its frame exists only when it runs) and is inlined back above it. Its one
            // `break` becomes `return true`; any other exit keeps the round inline. `CARC_NO_DENSE_CLOSURE=1` keeps it inline.
            let body = dense_round.replacen("{ break; }", "{ return true; }", 1);
            // (`?` is not searched: it occurs in generated string literals; the generated statements use no `?` operator)
            let exits = body == dense_round
                || ["break", "continue", "return"]
                    .iter()
                    .any(|w| body.matches(w).count() != usize::from(*w == "return"));
            if exits || std::env::var_os("CARC_NO_DENSE_CLOSURE").is_some() {
                format!("        if s.sp {{\n{sp}        }} else {{\n{dense_round}        }}\n")
            } else {
                format!(
                    "        if s.sp {{\n{sp}        }} else {{\n        let brk = (|| -> bool {{\n{body}        false\n        }})();\n        if brk {{ break; }}\n        }}\n"
                )
            }
        }
        None => dense_round,
    };
    // `xres_mid` exists only when the design has two-plane variables (above): a call without its definition does not compile
    // (the instrumented self-profile build of a two-state design failed with "cannot find function `xres_mid`")
    let xres_mid_call = if crate::fast::xb_present() && crate::xres::recorder_wanted() {
        "        #[cfg(carc_xres)]\n        xres_mid(s);\n"
    } else {
        ""
    };
    let _ = write!(
        code,
        r#"pub fn static_eval(w: &mut World, k: &mut Kernel<World>) {{
    k.mature_viol = Some(drain_warns);
{assoc_init}    let s = &mut w.sd;
{pre}    if !s.init_done {{
        s.init_done = true;
        if !s.tp_pre {{
            trig_pre(s);
        }}
        trig_post(s);
{tvinit}{ufire_reg}    }}
{p5}{entry}{p6}{phase1}    let mut iter = 0u32;
    while moved {{
        moved = false;
{round}{xres_mid_call}{p10}{dly_drain}        eval_post(s, k);
        moved = {round_check};
        iter += 1;
        if iter >= {lim} {{
            k.fail("DIDNOTCONVERGE: clocked logic did not converge after '--converge-limit' of {lim} tries".to_string());
            break;
        }}
{one_round}    }}
{citer}{pcn}{p6}{resync}{notify}{xcm}    if dfr {{
        s.pm = true;
        s.cfire = true;
        k.late_static = true;
    }}
    drain_warns_now(k);
}}

"#
    );
    functions += 1;
    // The thread of a split unit: when the activation completes it hands the trigger back to the
    // static evaluation (no re-arm), recording what the event control holds now (the value an
    // armed wait would have taken as its previous value). A thread that ends the run (`$finish`
    // in its continuation) ends: the unit stays busy and does not start again on the edge that
    // coincides with the finish (the interpreter's process is gone).
    let mut splits: BTreeMap<usize, SplitProc> = BTreeMap::new();
    for (key, su) in &split_units {
        let n = su.n;
        let mut c = String::new();
        for (k, &ti) in split_trigs[key].iter().enumerate() {
            let cur = format!("w.sd.{}", &trig_cur[ti][2..]);
            if sch.triggers[ti].edge == Edge::Change {
                let _ = writeln!(c, "w.sd.rb{n}_{k} = {cur};");
            } else if let Some(qw) = trig_q4[ti] {
                let _ = writeln!(
                    c,
                    "w.sd.rb{n}_{k} = (((({cur}) & 1) | ((({cur} >> {qw}) & 1) << 1)) as u8);"
                );
            } else {
                let _ = writeln!(c, "w.sd.rb{n}_{k} = ((({cur}) & 1) as u8);");
            }
        }
        let _ = writeln!(
            c,
            "w.sd.rf{n} = true;\nif k.finishing() {{ k.end(tc.tid); }} else {{ w.sd.busy{n} = false; }}"
        );
        splits.insert(su.pid, SplitProc { n, completion: c });
    }
    if !dly_sites.is_empty() {
        // One function per site: the update lands in the NBA region of its time step, stores the
        // bits and tells the readers as an event-driven store of a native variable does (waiters
        // of the kernel, the static part's dirty list), only when the value changed.
        let mut disp = String::from(
            "pub(crate) fn dly_dispatch(site: u32, w: &mut World, k: &mut Kernel<World>, v: u128, x: u128) {\n    match site {\n",
        );
        let mut fns = String::new();
        for (i, st) in dly_sites.iter().enumerate() {
            if st.quad {
                // a whole narrow two-plane variable: the packed field (the split-plane rewrite of
                // `qsplit.rs` turns the accesses into the planes), the waiters told with both planes
                let _ = writeln!(disp, "        {i} => dly_{i}(w, k, v, x),");
                let t = crate::fast::ty(2 * st.rw);
                let dirty = if inputs.contains(&st.v) {
                    format!("        k.dirty_in({});\n", st.v)
                } else {
                    String::new()
                };
                let np = if st.np {
                    format!("        s.np{v} = s.v{v};\n", v = st.v)
                } else {
                    String::new()
                };
                let _ = write!(
                    fns,
                    "#[inline(never)]\nfn dly_{i}(w: &mut World, k: &mut Kernel<World>, nvu: u128, nxu: u128) {{\n    let s = &mut w.sd;\n    let old = {x};\n    {x} = (nvu as {t}) | ((nxu as {t}) << {rw});\n    if {x} != old {{\n        if k.watched({v}) {{ {notify} }}\n{np}{dirty}    }}\n}}\n\n",
                    x = st.x,
                    rw = st.rw,
                    v = st.v,
                    notify = crate::fast::qf_notify(st.v as u32, st.rw, &st.x),
                );
                continue;
            }
            let _ = writeln!(disp, "        {i} => dly_{i}(w, k, v),");
            let stmt = crate::fast::bits_stmt(
                &st.x,
                &crate::fast::Off::Const(st.off),
                st.w,
                st.rw,
                "nvv",
                false,
            );
            let dirty = if inputs.contains(&st.v) {
                format!("        k.dirty_in({});\n", st.v)
            } else {
                String::new()
            };
            let _ = write!(
                fns,
                "#[inline(never)]\nfn dly_{i}(w: &mut World, k: &mut Kernel<World>, nvu: u128) {{\n    let s = &mut w.sd;\n    let old = {x};\n    let nvv = nvu as {t};\n    {stmt}    if {x} != old {{\n        if k.watched({v}) {{ k.notify_u({v}, {rw}, {x} as u128); }}\n{dirty}    }}\n}}\n\n",
                x = st.x,
                t = crate::fast::ty(st.rw),
                v = st.v,
                rw = st.rw,
            );
        }
        disp.push_str("        _ => {}\n    }\n}\n\n");
        code.push_str(&disp);
        code.push_str(&fns);
        functions += dly_sites.len() + 1;
    }
    let deps: BTreeMap<usize, Vec<usize>> = kids
        .iter()
        .map(|(k, v)| (k.index(), v.iter().map(|c| c.index()).collect()))
        .collect();
    Ok(Some(Plan {
        code,
        def_code,
        deps,
        nat: nat_top,
        nat_arr,
        inputs: std::rc::Rc::new(inputs),
        skip,
        top_def: tdi,
        units: statics.len(),
        ops: ops_total,
        functions,
        max_fn_ops,
        lazy,
        dpi_imports: fsink.borrow().dpi.clone(),
        dpi_exports: fsink.borrow().exports.clone(),
        splits,
        assoc_vars,
        forced: dynamic.len(),
        t0_const: carc_interp::t0const::time0_edge_cells(d, &an),
    }))
}

/// Lane v9-t0e: [`Plan::t0_const`] of a design that has no plan (the event-kernel emitters alone).
pub(crate) fn t0_const_unplanned(d: &Design) -> Vec<(usize, usize, u8)> {
    if !d.x_initial || carc_interp::t0const::disabled() {
        return Vec::new();
    }
    let an = carc_analyze::analyze_design(d, carc_analyze::AnalysisOptions::lean());
    carc_interp::t0const::time0_edge_cells(d, &an)
}

/// The generated statement that hands the kernel the cells of `list` (kernel cell id, bit 0).
pub(crate) fn t0_const_stmt(list: impl Iterator<Item = (usize, u8)>) -> String {
    let items: Vec<String> = list.map(|(c, b)| format!("({c}u32, {b}u8)")).collect();
    if items.is_empty() {
        String::new()
    } else {
        format!("    k.t0_const = vec![{}];\n", items.join(", "))
    }
}

/// Does any code outside the static units of the top Definition call a `context` (or task)
/// import? Checked syntactically over the dynamic processes and variable initialisers of the top
/// Definition (following function calls) and over every body of the other Definitions and the
/// packages.
fn ctx_dpi_dynamic(d: &Design, top_def: carc_ir::DefId, skip: &BTreeSet<usize>) -> bool {
    fn body_calls(
        d: &Design,
        funcs: &carc_ir::IndexVec<carc_ir::FuncId, carc_ir::Func>,
        bodies: &carc_ir::IndexVec<carc_ir::BodyId, carc_ir::Body>,
        body: &carc_ir::Body,
        seen: &mut BTreeSet<usize>,
    ) -> bool {
        body.values.iter().any(|vd| match &vd.op {
            Op::DpiCall { import, .. } => d
                .imports
                .get(*import)
                .is_none_or(|i| i.context || i.is_task),
            Op::Dpi(import, _) => d
                .imports
                .get(*import)
                .is_none_or(|i| i.context || i.is_task),
            Op::Call {
                callee: carc_ir::Callee::Func(f),
                ..
            } => {
                seen.insert(f.index())
                    && body_calls(d, funcs, bodies, &bodies[funcs[*f].body], seen)
            }
            Op::Call { .. } => true,
            _ => false,
        })
    }
    let dd = &d.defs[top_def];
    for (pid, p) in dd.procs.iter_enumerated() {
        if !skip.contains(&pid.index())
            && body_calls(
                d,
                &dd.funcs,
                &dd.bodies,
                &dd.bodies[p.body],
                &mut BTreeSet::new(),
            )
        {
            return true;
        }
    }
    for var in dd.vars.iter() {
        if let Some(b) = var.init
            && body_calls(
                d,
                &dd.funcs,
                &dd.bodies,
                &dd.bodies[b],
                &mut BTreeSet::new(),
            )
        {
            return true;
        }
    }
    // Any import call in another Definition: conservatively dynamic.
    for (di, def) in d.defs.iter_enumerated() {
        if di != top_def
            && def.bodies.iter().any(|b| {
                b.values
                    .iter()
                    .any(|vd| matches!(vd.op, Op::DpiCall { .. } | Op::Dpi(..)))
            })
        {
            return true;
        }
    }
    d.packages.iter().any(|p| {
        p.bodies.iter().any(|b| {
            b.values
                .iter()
                .any(|vd| matches!(vd.op, Op::DpiCall { .. } | Op::Dpi(..)))
        })
    })
}

#[allow(clippy::too_many_arguments)]
fn scan_refs(
    d: &Design,
    def: carc_ir::DefId,
    body: &carc_ir::Body,
    live: Option<&std::collections::HashSet<carc_ir::BlockId>>,
    reads: &mut BTreeSet<usize>,
    writes: &mut BTreeSet<usize>,
    evt: &mut BTreeSet<usize>,
    seen: &mut BTreeSet<usize>,
) {
    let dd = &d.defs[def];
    // `live`: only the operations of these blocks (the event terms of every wait count anyway)
    let ops: Vec<&carc_ir::ValueDef> = match live {
        None => body.values.iter().collect(),
        Some(l) => body
            .blocks
            .iter_enumerated()
            .filter(|(b, _)| l.contains(b))
            .flat_map(|(_, b)| b.ops.iter().map(|v| &body.values[*v]))
            .collect(),
    };
    for vd in ops {
        match &vd.op {
            Op::Read(pl) => {
                if let Some(c) = var_cell(pl) {
                    reads.insert(c);
                }
            }
            Op::Triggered(pl) => {
                if let Some(c) = var_cell(pl) {
                    reads.insert(c);
                    evt.insert(c);
                }
            }
            Op::Write { place, .. } => {
                crate::design::written_cells(place, &mut |c| {
                    writes.insert(c);
                });
            }
            Op::SysCall(_, args) | Op::Call { args, .. } | Op::DpiCall { args, .. } => {
                for a in args {
                    if let carc_ir::Arg::Place(p) = a {
                        let mut cs = Vec::new();
                        var_cells(p, &mut cs);
                        for c in cs {
                            reads.insert(c);
                            writes.insert(c);
                        }
                    }
                }
                if let Op::Call {
                    callee: carc_ir::Callee::Func(f),
                    ..
                } = &vd.op
                    && seen.insert(f.index())
                {
                    scan_refs(
                        d,
                        def,
                        &dd.bodies[dd.funcs[*f].body],
                        None,
                        reads,
                        writes,
                        evt,
                        seen,
                    );
                }
            }
            _ => {}
        }
    }
    for b in body.blocks.iter() {
        if let carc_ir::Terminator::Wait { event, .. } = &b.term {
            for t in &event.terms {
                if let Some(c) = var_cell(&t.place) {
                    reads.insert(c);
                    evt.insert(c);
                }
            }
        }
    }
}

/// The event terms of a level-sensitive unit's leading `@(a or b)`: the expression sampling each
/// (in the unit function's own state `s`) and its width.
fn level_terms(
    d: &Design,
    def: carc_ir::DefId,
    kids: &ChildMap,
    body: &carc_ir::Body,
    sens: Option<&carc_ir::Sensitivity>,
) -> Res<Vec<(String, u32, usize)>> {
    let b = &body.blocks[body.entry];
    let event = match (sens, &b.term) {
        (Some(carc_ir::Sensitivity::Explicit(ev)), _) => ev,
        (_, carc_ir::Terminator::Wait { event, .. }) => event,
        _ => return unsup("level-sensitive process without a leading event control"),
    };
    let mut out = Vec::new();
    for t in &event.terms {
        if t.edge != Edge::Change || t.iff.is_some() {
            return unsup("level-sensitive process with an edge or `iff` term");
        }
        // The root variable; constant selects of it are sampled as such.
        fn root(p: &Place) -> Option<usize> {
            match p {
                Place::Var(v) => Some(v.index()),
                Place::Hier(h, v) if matches!(h.root, HierRoot::Up(0)) => Some(v.index()),
                Place::Index(b, _) | Place::Slice(b, _, _, _) => root(b),
                _ => None,
            }
        }
        let Some(v) = root(&t.place) else {
            return unsup("level term on something other than a variable");
        };
        let mut f = Fast::new(d, def, kids, body, "s").with_quad(Default::default());
        f.seed_consts();
        let (e, w) = f.trigger_read(&t.place).map_err(|e| match e {
            crate::GenError::Unsupported(m) => {
                refuse_quad(d, def, v);
                crate::GenError::Unsupported(format!(
                    "{m} (level term `{}` of {})",
                    d.defs[def].vars[carc_ir::VarId::new(v)].name.as_str(),
                    d.defs[def].name.as_str()
                ))
            }
            e => e,
        })?;
        out.push((e, w, v));
    }
    Ok(out)
}

/// Width of the value a trigger samples.
/// lane v9-trig: the vector sampler of the dense round (default on; `CARC_NO_TRIGVEC=1` at generation time keeps the
/// per-trigger samples).
fn trigvec_enabled() -> bool {
    std::env::var_os("CARC_NO_TRIGVEC").is_none()
}

/// `CARC_TRIGVEC_UNSAFE=1` (generation time, UNSOUND, for the proof test): the table drops the dispatch words of the first
/// vectorised trigger, so its edge never raises its group.
fn trigvec_unsafe() -> bool {
    std::env::var_os("CARC_TRIGVEC_UNSAFE").is_some()
}

/// Fewest vectorisable leader triggers for which the sources get a contiguous run.
fn trigvec_min() -> usize {
    std::env::var("CARC_TRIGVEC_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(32usize)
        .max(16)
}

/// The variable of a vectorisable trigger: an edge on bit 0 of a whole one-byte two-plane variable (`s.v<N>` with both
/// planes a `u8`), sampled with the packed four-state code (`q4`).
fn trigvec_source(t: &carc_schedule::Trigger, cur: &str, q4: Option<u32>) -> Option<usize> {
    if t.iff.is_some() || !matches!(t.edge, Edge::Pos | Edge::Neg) || q4.is_none() {
        return None;
    }
    let n: usize = cur.strip_prefix("s.v")?.parse().ok()?;
    let w = crate::fast::qsplit_w(n)?;
    (w <= 8 && trig_known_parts(cur).is_some()).then_some(n)
}

fn trigger_width(
    d: &Design,
    an: &carc_analyze::Analysis,
    insts: &HashMap<InstId, Inst>,
    kids: &ChildMap,
    t: &carc_schedule::Trigger,
) -> Res<u32> {
    Ok(trigger_expr(d, an, insts, kids, t)?.1)
}

/// Lane v9-t0e: the triggers (index -> bit 0 of the constant) whose net settles to a known constant at time 0 and whose
/// edge z/x -> constant is one of Table 9-2 (`negedge` of a net that settles to 0, `posedge` of one that settles to 1).
/// Four-state default only (`Design::x_initial`); `CARC_NO_T0_CONST_EDGE=1` turns it off.
fn t0_const_triggers(
    d: &Design,
    an: &carc_analyze::Analysis,
    sch: &Schedule,
) -> HashMap<usize, u8> {
    let mut out = HashMap::new();
    if !d.x_initial || carc_interp::t0const::disabled() {
        return out;
    }
    let mut sc: Option<carc_interp::t0const::SettledConst> = None;
    for (ti, t) in sch.triggers.iter().enumerate() {
        if !matches!(t.edge, Edge::Pos | Edge::Neg)
            || t.iff.is_some()
            || !matches!(t.place, Place::Var(_) | Place::Hier(..))
            || t.slots.len() != 1
        {
            continue;
        }
        let sc = sc.get_or_insert_with(|| carc_interp::t0const::SettledConst::new(d, an));
        let Some(b) = sc.bit0(t.slots[0].index()) else {
            continue;
        };
        if (t.edge == Edge::Pos && b == 1) || (t.edge == Edge::Neg && b == 0) {
            out.insert(ti, b);
        }
    }
    if std::env::var_os("CARC_NATIVE_LOG").is_some() {
        eprintln!(
            "carc-native: time-0 constant-net edges (v9-t0e): {} of {} static triggers",
            out.len(),
            sch.triggers.len()
        );
    }
    out
}

/// Logical width of the packed two-plane sample of an edge trigger (`posedge x` of a whole
/// four-state variable of at most 64 bits, or of a constant select of one): the sample holds the
/// value plane below and the unknown plane above, and the edge is that of its four-state bit 0 (see
/// `Q4_POS`). `tw` is the width `trigger_expr` returned, twice the logical width of a packed sample.
fn trigger_q4(
    d: &Design,
    insts: &HashMap<InstId, Inst>,
    t: &carc_schedule::Trigger,
    tw: u32,
) -> Option<u32> {
    if t.edge == Edge::Change || !crate::fast::xspec_on() {
        return None;
    }
    let root = t.place.root().and_then(|r| match r {
        Place::Var(v) | Place::Hier(_, v) => Some(*v),
        _ => None,
    })?;
    // an edge of a wide two-plane field is not sampled (`trigger_expr` refuses it)
    quad_w(d, insts[&t.unit.inst].def, root).filter(|_| tw <= 128)?;
    Some(tw / 2)
}

/// The "bit 0 may be unknown" test and the value-plane place of the two-plane trigger source `cur` (a packed `s.v<N>`
/// whose variable is split into planes `s.qv<N>`, `s.qx<N>`); `None` for another shape.
fn trig_known_parts(cur: &str) -> Option<(String, String)> {
    let n: usize = cur.strip_prefix("s.v")?.parse().ok()?;
    let w = crate::fast::qsplit_w(n)?;
    if w > crate::fast::MAX_QUAD {
        return None;
    }
    let (qx, _, _) = crate::fast::plane_x(n)?;
    Some((
        format!("carcilator_rt::native::quad::xl((({qx}) as u64 & 1) != 0)"),
        format!("s.qv{n}"),
    ))
}

/// An edge on a four-state bit (LRM 9.4.2, table 9-2) between two samples of its state (0 is 0,
/// 1 is 1, 2 and 3 are X and Z): `0 -> 1/X/Z` and `X/Z -> 1` are positive edges, `1 -> 0/X/Z` and
/// `X/Z -> 0` negative ones.
fn q4_edge(pos: bool, tp: &str, c: &str) -> String {
    if pos {
        format!("((({tp} == 0) & ({c} != 0)) | (({tp} >= 2) & ({c} == 1)))")
    } else {
        format!("((({tp} == 1) & ({c} != 1)) | (({tp} >= 2) & ({c} == 0)))")
    }
}

/// Expression reading a trigger's place from the state of its instance, and its width.
/// `CARC_NO_XF=1` (generation time): one test per flag in the any-changed condition of a cluster, as before lane v8-xfwd.
fn xf_on() -> bool {
    std::env::var_os("CARC_NO_XF").is_none()
}

/// `CARC_XF_UNSAFE=1` (generation time, unsound, for the proof test): the any-changed condition tests `xf` but nothing sets it, so a
/// cluster whose only change is an unknown plane (X to known with equal value planes) does not mark its readers.
fn xf_unsafe() -> bool {
    std::env::var_os("CARC_XF_UNSAFE").is_some()
}

/// The guarded slow sequence kept inline (it needs a local of its function, or the out-of-line form is off), with the merge the
/// out-of-line call does: its changed flags `f<N>` are fresh locals `xq_f<N>`, ORed into the cluster's flags after it, and `xf` is
/// set when any of them is (the any-changed condition leaves out the flags `xf` stands for, so a sequence that sets one of
/// those without `xf` loses the change).
fn inline_slow_with_xf(seq: &str) -> String {
    let b = seq.as_bytes();
    let id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut flags = BTreeSet::new();
    let mut out = String::with_capacity(seq.len() + 64);
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            // a string literal is copied as it is
            let st = i;
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i = (i + 1).min(b.len());
            out.push_str(&seq[st..i]);
        } else if id(b[i]) {
            let st = i;
            while i < b.len() && id(b[i]) {
                i += 1;
            }
            let w = &seq[st..i];
            let pre = seq[..st].trim_end();
            let is_flag = w.len() > 1
                && w.starts_with('f')
                && w[1..].bytes().all(|c| c.is_ascii_digit())
                && !pre.ends_with('.')
                && !pre.ends_with("::")
                && !pre.ends_with('\'');
            if is_flag {
                flags.insert(w.to_string());
                out.push_str("xq_");
            }
            out.push_str(w);
        } else {
            let st = i;
            while i < b.len() && b[i] != b'"' && !id(b[i]) {
                i += 1;
            }
            out.push_str(&seq[st..i]);
        }
    }
    if flags.is_empty() {
        return seq.to_string();
    }
    let decl: String = flags
        .iter()
        .map(|f| format!("let mut xq_{f} = false; "))
        .collect();
    let merge: String = flags.iter().map(|f| format!("{f} |= xq_{f}; ")).collect();
    let any: Vec<String> = flags.iter().map(|f| format!("xq_{f}")).collect();
    format!("{{ {decl}{out} {merge}xf |= {}; }} ", any.join(" || "))
}

/// v9-widet rules, default on; `CARC_NO_WIDET_<RULE>=1` (generation time) turns one off. Rules: `split` (narrowed change
/// detection of the value plane of a wide split variable), `snap` (the entry copy of a narrowed output keeps only the compared
/// ranges).
pub(crate) fn widet_on(rule: &str) -> bool {
    std::env::var_os(format!("CARC_NO_WIDET_{}", rule.to_uppercase())).is_none()
}

/// `CARC_WIDET_UNSAFE=<rule>` (generation time, UNSOUND, for the proof tests): `ranges` compares an empty range instead of
/// the written ones of a narrowed output, so a cluster that changes it does not mark its readers.
pub(crate) fn widet_unsafe(rule: &str) -> bool {
    std::env::var("CARC_WIDET_UNSAFE").is_ok_and(|v| v.split(',').any(|r| r == rule))
}

fn trigger_expr(
    d: &Design,
    an: &carc_analyze::Analysis,
    insts: &HashMap<InstId, Inst>,
    kids: &ChildMap,
    t: &carc_schedule::Trigger,
) -> Res<(String, u32)> {
    let inst = &insts[&t.unit.inst];
    // The unit's own body resolves the constant indices of a bit or part select (`posedge clk[3]`).
    let body = match an.defs[inst.def].units[t.unit.unit].origin {
        UnitOrigin::Proc(p) => &d.defs[inst.def].bodies[d.defs[inst.def].procs[p].body],
        UnitOrigin::Conn { .. } => return unsup("trigger of a port connection"),
    };
    fn plain(p: &Place) -> bool {
        match p {
            Place::Var(_) => true,
            Place::Hier(h, _) => matches!(h.root, HierRoot::Up(0)),
            Place::Index(b, _) | Place::Slice(b, _, _, _) => plain(b),
            _ => false,
        }
    }
    if !plain(&t.place) {
        return unsup("trigger on something other than a variable");
    }
    let root = t.place.root().and_then(|r| match r {
        Place::Var(v) | Place::Hier(_, v) => Some(v.index()),
        _ => None,
    });
    // An edge of a two-plane variable (`0 -> X` and `X -> 1` are edges) is sampled as its four-state
    // bit 0 (`trigger_q4`) when it is a whole variable of at most 64 bits or a select of a variable of
    // any width that `trigger_read` can sample as a packed two-plane value (`always_ff @(posedge clk
    // or negedge hwif_in.reset_b)`, the register blocks of Caliptra); anything else leaves the native
    // fields and the plan is made again. `CARC_NO_QSEL_EDGE=1` (generation time) refuses the selects.
    let is_quad = root.is_some_and(|v| quad_w(d, inst.def, carc_ir::VarId::new(v)).is_some());
    if let Some(v) = root
        && t.edge != Edge::Change
        && is_quad
    {
        let whole_ok = matches!(t.place, Place::Var(_))
            && quad_w(d, inst.def, carc_ir::VarId::new(v))
                .is_some_and(|w| w <= crate::fast::MAX_QUAD);
        let select_ok =
            !matches!(t.place, Place::Var(_)) && std::env::var_os("CARC_NO_QSEL_EDGE").is_none();
        if !(crate::fast::xspec_on() && (whole_ok || select_ok)) {
            refuse_quad(d, inst.def, v);
            return unsup("edge trigger on a four-state variable");
        }
    }
    let mut f = Fast::new(d, inst.def, kids, body, inst.path.clone()).with_quad(Default::default());
    f.seed_consts();
    let sample = f.trigger_read(&t.place).map_err(|e| {
        if let Some(v) = root {
            refuse_quad(d, inst.def, v);
        }
        match (e, &t.place) {
            (crate::GenError::Unsupported(m), Place::Var(v)) => {
                crate::GenError::Unsupported(format!(
                    "{m} (clock trigger `{}` of {})",
                    d.defs[inst.def].vars[*v].name.as_str(),
                    d.defs[inst.def].name.as_str()
                ))
            }
            (e, _) => e,
        }
    })?;
    // a packed sample holds both planes in at most 128 bits; a whole wide two-plane field is `[u64; 2K]`
    if t.edge != Edge::Change
        && is_quad
        && sample.1 > 128
        && let Some(v) = root
    {
        refuse_quad(d, inst.def, v);
        return unsup("edge trigger on a wide four-state variable");
    }
    Ok(sample)
}

/// A two-plane variable that a trigger or level term cannot sample leaves the native two-plane
/// fields and the plan is made again (its users then run event-driven).
fn refuse_quad(d: &Design, def: carc_ir::DefId, v: usize) {
    if quad_w(d, def, carc_ir::VarId::new(v)).is_some()
        && crate::fast::exclude_native(def.index(), v)
    {
        NATIVE_CHANGED.with(|c| c.set(true));
    }
}

#[allow(dead_code)]
fn unused(_: u32) -> usize {
    tbits(1) as usize
}

/// Does the generated expression `e` mention the field path `k` (as a whole token)?
/// The top-level variables (`s.v<N>`) an emitted expression names.
fn top_vars_named(e: &str) -> Vec<usize> {
    let b = e.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = e[from..].find("s.v") {
        let at = from + i;
        from = at + 3;
        let own = at == 0
            || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_' || b[at - 1] == b'.');
        let digits: String = e[from..].chars().take_while(char::is_ascii_digit).collect();
        if own && let Ok(n) = digits.parse::<usize>() {
            out.push(n);
        }
    }
    out
}

/// Whether every key is a field path (`s.v12`, `s.g3.v12`): the form `mentions_any` can look up.
fn moved_keys_are_paths(keys: &BTreeSet<String>) -> bool {
    keys.iter().all(|k| {
        k.starts_with("s.")
            && k.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
    })
}

/// `keys.iter().any(|k| mentions(e, k))`. With `paths` (see `moved_keys_are_paths`) it looks the
/// field paths of `e` up in the set instead of scanning every key (a trigger scanned the whole
/// moved set: OpenPiton 8x8 spent an hour in this loop).
fn mentions_any(e: &str, keys: &BTreeSet<String>, paths: bool) -> bool {
    if !paths {
        return keys.iter().any(|k| mentions(e, k));
    }
    let b = e.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    for (at, _) in e.match_indices("s.") {
        // the run of path characters from here; each prefix that ends at a word boundary is a candidate
        let mut end = at + 2;
        while end < b.len() && (word(b[end]) || b[end] == b'.') {
            end += 1;
        }
        for stop in at + 2..=end {
            if (stop == b.len() || !word(b[stop])) && keys.contains(&e[at..stop]) {
                return true;
            }
        }
    }
    false
}

fn mentions(e: &str, k: &str) -> bool {
    let b = e.as_bytes();
    let mut from = 0;
    while let Some(i) = e[from..].find(k) {
        let end = from + i + k.len();
        if end >= b.len() || !b[end].is_ascii_alphanumeric() && b[end] != b'_' {
            return true;
        }
        from = from + i + 1;
    }
    false
}

/// The arrays the replan of `design.rs` takes out of the native fields after `ex` (the arrays
/// event-driven code reached), without another plan: a unit that touches an excluded array cannot
/// be emitted statically (`variable is not a native field`) and runs on the event kernel; an
/// implicitly sensitive unit there (`assign`, `always_comb`) subscribes to every array it reads,
/// and a native array has no cell to subscribe to, so those leave the native fields too, and the
/// units touching them in turn. Flat OpenTitan has chains of hundreds of such arrays, one per
/// plan (a plan takes a minute and a half) when only the failed emission names them. The result
/// only anticipates what the emission reports, so it cannot exclude an array the replan would
/// keep native: the units it concerns are the ones the plan would send to the kernel anyway.
pub(crate) fn array_cascade(
    d: &Design,
    top_def: carc_ir::DefId,
    ex: &mut std::collections::HashSet<(usize, usize)>,
) -> usize {
    let dd = &d.defs[top_def];
    let is_arr = |v: usize| {
        matches!(
            d.types.get(dd.vars[carc_ir::VarId::new(v)].ty),
            carc_ir::Type::Unpacked { .. }
        )
    };
    // per implicitly sensitive process: the arrays it reads and the arrays it touches
    let mut procs: Vec<(Vec<usize>, Vec<usize>)> = Vec::new();
    for p in dd.procs.iter() {
        if !matches!(p.sens, carc_ir::Sensitivity::Implicit) {
            continue;
        }
        let (mut r, mut w, mut ev) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
        scan_refs(
            d,
            top_def,
            &dd.bodies[p.body],
            None,
            &mut r,
            &mut w,
            &mut ev,
            &mut BTreeSet::new(),
        );
        let reads: Vec<usize> = r.iter().copied().filter(|v| is_arr(*v)).collect();
        let touch: Vec<usize> = r
            .iter()
            .chain(w.iter())
            .copied()
            .filter(|v| is_arr(*v))
            .collect();
        if !reads.is_empty() {
            procs.push((reads, touch));
        }
    }
    let before = ex.len();
    loop {
        let mut changed = false;
        for (reads, touch) in &procs {
            if touch.iter().any(|v| ex.contains(&(top_def.index(), *v))) {
                for v in reads {
                    changed |= ex.insert((top_def.index(), *v));
                }
            }
        }
        if !changed {
            break;
        }
    }
    ex.len() - before
}

/// Wide (more than 128 bits) variables of the top Definition that become native `[u64; K]`
/// fields: no code outside the static units touches them, so no kernel interface is needed.
/// They stay in the schedule's `opaque` set (the closure rules still apply to a wide variable a
/// dynamic unit uses, which then keeps all its users dynamic); here they are the ones left
/// without any dynamic user. Only a design flattened into one instance takes them.
/// The forced native variables `body` only `force`s or `release`s (no other store names them).
fn forced_only_cells(def: carc_ir::DefId, body: &carc_ir::Body) -> BTreeSet<usize> {
    let (mut forces, mut plain) = (BTreeSet::new(), BTreeSet::new());
    for vd in body.values.iter() {
        if let Op::Write { place, kind, .. } = &vd.op {
            let into = if matches!(
                kind,
                carc_ir::WriteKind::Force | carc_ir::WriteKind::Release
            ) {
                &mut forces
            } else {
                &mut plain
            };
            crate::design::written_cells(place, &mut |c| {
                into.insert(c);
            });
        }
    }
    forces
        .into_iter()
        .filter(|c| !plain.contains(c) && crate::fast::is_forced_native(def.index(), *c))
        .collect()
}

/// For each variable of `bus` the number of uses in the Definition's bodies that are not a
/// constant-offset slice: a read of the whole variable that something other than constant
/// `Extract`s consumes, a whole-variable store, a store or a read at a run-time offset, or an
/// argument of a call. A bus with few of them is a native `[u64; K]` field: each lane is read and
/// written in place (`w_sel`, `w_ins`), and the few whole copies cost one memcpy each.
fn bus_irregular_uses(
    dd: &carc_ir::Definition,
    bus: &BTreeSet<usize>,
) -> std::collections::BTreeMap<usize, usize> {
    use carc_ir::Place;
    let mut out: std::collections::BTreeMap<usize, usize> = Default::default();
    // A place made only of constant-offset selects (bit, part, element, member) of `Var(v)`: the
    // lane of a bus, `bus[y][x][r].fwd`. `Some((v, whole))`, whole for the variable itself.
    fn lane(body: &carc_ir::Body, p: &Place) -> Option<(usize, bool)> {
        match p {
            Place::Var(v) => Some((v.index(), true)),
            Place::Slice(b, k, _, _) | Place::Index(b, k) => {
                body.const_value(*k)?;
                lane(body, b).map(|(v, _)| (v, false))
            }
            Place::Field(b, _) => lane(body, b).map(|(v, _)| (v, false)),
            _ => None,
        }
    }
    let log = std::env::var_os("CARC_BUS_LOG").is_some();
    let mut shown: BTreeSet<usize> = BTreeSet::new();
    for body in dd.bodies.iter() {
        let ext = body.const_extract_reads();
        for vd in body.values.iter() {
            match &vd.op {
                Op::Read(p) | Op::Triggered(p) => {
                    let Some(r) = p.root() else { continue };
                    let Place::Var(v) = r else {
                        continue;
                    };
                    if !bus.contains(&v.index()) {
                        continue;
                    }
                    let ok = match lane(body, p) {
                        Some((_, true)) => matches!(vd.op, Op::Read(_)) && ext.contains_key(v),
                        Some(_) => true,
                        None => false,
                    };
                    if !ok {
                        *out.entry(v.index()).or_default() += 1;
                        if log && shown.insert(v.index()) {
                            eprintln!("carc-native: bus use not a constant slice: read {p:?}");
                        }
                    }
                }
                Op::Write { place, .. } => {
                    let mut stack = vec![place];
                    while let Some(p) = stack.pop() {
                        if let Place::Concat(ps) = p {
                            stack.extend(ps.iter());
                            continue;
                        }
                        let Some(Place::Var(v)) = p.root() else {
                            continue;
                        };
                        if bus.contains(&v.index()) && lane(body, p).is_none_or(|(_, whole)| whole)
                        {
                            *out.entry(v.index()).or_default() += 1;
                            if log && shown.insert(v.index()) {
                                eprintln!("carc-native: bus use not a constant slice: write {p:?}");
                            }
                        }
                    }
                }
                Op::SysCall(_, args) | Op::Call { args, .. } | Op::DpiCall { args, .. } => {
                    for a in args {
                        if let carc_ir::Arg::Place(p) = a {
                            let mut cs = Vec::new();
                            var_cells(p, &mut cs);
                            for c in cs {
                                if bus.contains(&c) {
                                    *out.entry(c).or_default() += 1;
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    out
}

/// Of the candidates `cand` (variable indices of `top_def`) those wider than `PLAIN_WIDE` that are
/// not buses: more than `CARC_BUS_WHOLE_MAX` (default 256) uses that are not a constant-offset
/// slice ([`bus_irregular_uses`]). They stay kernel values.
fn bus_rejected(
    d: &Design,
    top_def: carc_ir::DefId,
    cand: impl Iterator<Item = usize>,
) -> Vec<usize> {
    let dd = &d.defs[top_def];
    let width = |v: usize| crate::fast::wide_candidate(d, top_def, carc_ir::VarId::new(v));
    let bus: BTreeSet<usize> = cand
        .filter(|v| width(*v).is_some_and(|w| w > crate::fast::PLAIN_WIDE))
        .collect();
    if bus.is_empty() {
        return Vec::new();
    }
    let irregular = bus_irregular_uses(dd, &bus);
    let max: usize = std::env::var("CARC_BUS_WHOLE_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(256);
    let log = std::env::var_os("CARC_NATIVE_LOG").is_some();
    let mut out = Vec::new();
    for v in bus {
        let n = irregular.get(&v).copied().unwrap_or(0);
        if log {
            eprintln!(
                "carc-native: bus `{}` ({} bits): {n} whole or non-constant uses ({})",
                dd.vars[carc_ir::VarId::new(v)].name.as_str(),
                width(v).unwrap_or(0),
                if n <= max { "native" } else { "kernel value" }
            );
        }
        if n > max {
            out.push(v);
        }
    }
    out
}

fn wide_native_set(
    d: &Design,
    an: &carc_analyze::Analysis,
    sch: &Schedule,
    top: InstId,
    top_def: carc_ir::DefId,
    kids: &ChildMap,
) -> std::collections::HashSet<(usize, usize)> {
    use carc_ir::{Resolution, VarKind};
    let mut out = std::collections::HashSet::new();
    if std::env::var_os("CARC_NO_WIDE").is_some()
        || d.insts.len() != 1
        || kids.get(&top_def).is_some_and(|k| !k.is_empty())
    {
        return out;
    }
    let dd = &d.defs[top_def];
    let mut cand: BTreeSet<usize> = BTreeSet::new();
    for (vid, var) in dd.vars.iter_enumerated() {
        if var.init.is_some() || crate::fast::is_excluded(top_def.index(), vid.index()) {
            continue;
        }
        match &var.kind {
            VarKind::Variable { .. }
            | VarKind::Net {
                resolution: Resolution::Wire,
                ..
            } => {}
            // a port of the flattened top itself is reached by the model's accessors
            VarKind::Port { .. } if var.name.as_str().contains('.') => {}
            _ => continue,
        }
        if crate::fast::wide_candidate(d, top_def, vid).is_some() {
            cand.insert(vid.index());
        }
    }
    // a variable above `PLAIN_WIDE` is a native field only as a bus
    for v in bus_rejected(d, top_def, cand.iter().copied()) {
        cand.remove(&v);
    }
    if cand.is_empty() {
        return out;
    }
    let is_static = |u: carc_analyze::UnitId| {
        matches!(
            sch.placement(top, u),
            Placement::Ico | Placement::Comb | Placement::Clocked(_)
        )
    };
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    // `CARC_NATIVE_LOG`: which event-driven units keep each wide candidate a kernel value
    let log = std::env::var_os("CARC_NATIVE_LOG").is_some();
    let mut why: std::collections::BTreeMap<usize, (usize, String)> = Default::default();
    let scan = |body: &carc_ir::Body, touched: &mut BTreeSet<usize>| {
        let (mut w, mut ev) = (BTreeSet::new(), BTreeSet::new());
        scan_refs(
            d,
            top_def,
            body,
            None,
            touched,
            &mut w,
            &mut ev,
            &mut BTreeSet::new(),
        );
        touched.extend(w);
        touched.extend(ev);
    };
    for (pid, p) in dd.procs.iter_enumerated() {
        let unit = sch.defs[top_def]
            .proc_unit
            .get(pid.index())
            .copied()
            .flatten();
        if unit.is_some_and(is_static) {
            continue;
        }
        scan(&dd.bodies[p.body], &mut touched);
        if let carc_ir::Sensitivity::Explicit(ev) = &p.sens {
            for t in &ev.terms {
                if let Some(c) = var_cell(&t.place) {
                    touched.insert(c);
                }
            }
        }
        if log {
            let mut mine = BTreeSet::new();
            scan(&dd.bodies[p.body], &mut mine);
            for c in mine.intersection(&cand) {
                let e = why.entry(*c).or_insert_with(|| {
                    (
                        0,
                        format!(
                            "first: proc {} ({:?}, unit {:?})",
                            pid.index(),
                            p.kind,
                            unit
                        ),
                    )
                });
                e.0 += 1;
            }
        }
    }
    for var in dd.vars.iter() {
        if let Some(b) = var.init {
            scan(&dd.bodies[b], &mut touched);
        }
    }
    for (uid, unit) in an.defs[top_def].units.iter_enumerated() {
        if let UnitOrigin::Conn { body, .. } = unit.origin
            && !is_static(uid)
        {
            scan(&dd.bodies[body], &mut touched);
        }
    }
    for v in cand {
        if !touched.contains(&v) {
            out.insert((top_def.index(), v));
        }
    }
    if log {
        let mut rows: Vec<_> = why.iter().collect();
        rows.sort_by_key(|(_, (n, _))| std::cmp::Reverse(*n));
        eprintln!(
            "carc-native: wide candidates {}, native {}, kept as kernel values by event-driven units {}",
            out.len() + rows.len(),
            out.len(),
            rows.len()
        );
        for (c, (n, first)) in rows.iter().take(25) {
            eprintln!(
                "carc-native:   wide `{}` touched by {n} event-driven procs, {first}",
                dd.vars[carc_ir::VarId::new(**c)].name.as_str()
            );
        }
    }
    out
}

/// Four-state variables (of at most [`crate::fast::MAX_QUAD`] bits) of the top Definition that
/// become native two-plane fields (`fast::nat_width`): no code outside the static units touches
/// them, so no kernel interface (cells, notification, `BitVec` conversion) is needed. Only a design
/// flattened into one instance takes them. A net or port has one writer unit (a second one is a
/// driver the kernel resolves), a variable with a declaration initialiser, a `public`, `forceable`
/// or `proc_tri` one is the kernel's. Like [`wide_native_set`] the set is made from the schedule
/// of this plan; a unit that then fails to emit runs dynamic, and the plan is made again without
/// the variables it touches. `CARC_NO_Q4STATIC=1` empties the set.
/// A net or port may be a two-plane field with one driver unit; with none it starts as Z (or a
/// pulled value), which only the kernel cell knows (speculative two-state keeps it there).
fn net_writers_ok(n: usize) -> bool {
    // (a net nobody drives starts as Z in its field: `fast::qf_init`; `CARC_NO_QNET_UNDRIVEN=1`
    // keeps it in the kernel)
    if crate::fast::xspec_on() && std::env::var_os("CARC_NO_QNET_UNDRIVEN").is_some() {
        n == 1
    } else {
        n <= 1
    }
}

/// Is the variable's type a four-state one (for the `CARC_NATIVE_LOG` census)?
fn var_is_four_state(d: &Design, var: &carc_ir::Var) -> bool {
    d.types.bits_info(var.ty).is_some_and(|i| i.four_state)
}

/// The variables every write to which, in every unit, is a blocking store of the same constant bit
/// pattern without X or Z bits (and that at least one unit writes).
fn equal_const_nets(
    d: &Design,
    top_def: carc_ir::DefId,
    an: &carc_analyze::Analysis,
) -> BTreeSet<usize> {
    use carc_ir::{Const, Place};
    let dd = &d.defs[top_def];
    let mut seen: HashMap<usize, Option<carc_ir::ConstBits>> = HashMap::new();
    for (_, unit) in an.defs[top_def].units.iter_enumerated() {
        let bid = match unit.origin {
            UnitOrigin::Proc(p) => dd.procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        let body = &dd.bodies[bid];
        for vd in body.values.iter() {
            let Op::Write { place, value, kind } = &vd.op else {
                continue;
            };
            let mut cells = Vec::new();
            var_cells(place, &mut cells);
            let konst = match (&body.values[*value].op, place, kind) {
                (Op::Const(Const::Bits(b)), Place::Var(_), carc_ir::WriteKind::Blocking)
                    if b.unknown.iter().all(|u| *u == 0) =>
                {
                    Some(b.clone())
                }
                _ => None,
            };
            for c in cells {
                match (seen.get(&c), &konst) {
                    (None, k) => {
                        seen.insert(c, k.clone());
                    }
                    (Some(Some(a)), Some(b)) if a == b => {}
                    _ => {
                        seen.insert(c, None);
                    }
                }
            }
        }
    }
    seen.into_iter().filter_map(|(v, k)| k.map(|_| v)).collect()
}

fn quad_native_set(
    d: &Design,
    an: &carc_analyze::Analysis,
    sch: Option<&Schedule>,
    top: InstId,
    top_def: carc_ir::DefId,
    kids: &ChildMap,
) -> std::collections::HashSet<(usize, usize)> {
    use carc_ir::{Resolution, VarKind};
    let mut out = std::collections::HashSet::new();
    crate::fast::set_proc_nets(Default::default());
    if !crate::fast::quad_static_ok()
        || d.insts.len() != 1
        || kids.get(&top_def).is_some_and(|k| !k.is_empty())
    {
        return out;
    }
    let dd = &d.defs[top_def];
    // units writing each variable (any unit, static or not)
    let mut writers: HashMap<usize, usize> = HashMap::new();
    // nets written by a procedural unit (an `initial` or `always` writing a variable that a port connection
    // aliases to the net, as `output reg arready` of a module does)
    let mut proc_written: BTreeSet<usize> = BTreeSet::new();
    // the exact bit intervals each net's writers drive, to see whether they are disjoint parts
    let mut parts: HashMap<usize, Vec<(u64, u64, bool)>> = HashMap::new();
    for (_, unit) in an.defs[top_def].units.iter_enumerated() {
        let procedural = matches!(unit.origin, UnitOrigin::Proc(p) if dd.procs[p].kind != carc_ir::ProcKind::ContAssign);
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        for a in unit.writes.iter() {
            seen.insert(a.slot.index());
            parts
                .entry(a.slot.index())
                .or_default()
                .push((a.lo, a.hi, a.exact));
        }
        for v in seen {
            // the procedural writers of one slot are one driver (the variable behind the port), however many
            // processes write it: only continuous drivers add to the count
            if procedural {
                if proc_written.insert(v) {
                    *writers.entry(v).or_default() += 1;
                }
            } else {
                *writers.entry(v).or_default() += 1;
            }
        }
    }
    // Several drivers that each drive their own bits (`assign v[3:0] = a; assign v[7:4] = b;`, a
    // generate loop of `assign v[i] = ..`) resolve to the plain store of each part (LRM 6.5: a bit
    // with one driver takes its value). `CARC_NO_QNET_PARTS=1` keeps such nets in the kernel.
    let part_nets: BTreeSet<usize> = if std::env::var_os("CARC_NO_QNET_PARTS").is_some() {
        BTreeSet::new()
    } else {
        parts
            .iter()
            .filter(|(_, p)| {
                let mut p = (*p).clone();
                p.sort_unstable();
                p.iter().all(|x| x.2) && p.windows(2).all(|w| w[0].1 <= w[1].0)
            })
            .map(|(v, _)| *v)
            .collect()
    };
    // Nets whose every driver stores the same known constant (`assign fill = {N{1'b0}};` once per
    // level of a prefix tree): any number of equal strong known values resolve to that value
    // (LRM 28.12), so the field is the plain store of each driver. `CARC_NO_QNET_CONST=1` keeps them
    // in the kernel.
    let const_nets: BTreeSet<usize> = if std::env::var_os("CARC_NO_QNET_CONST").is_some() {
        BTreeSet::new()
    } else {
        equal_const_nets(d, top_def, an)
    };
    let writers_ok = |v: usize| {
        let n = writers.get(&v).copied().unwrap_or(0);
        net_writers_ok(n)
            || (crate::fast::xspec_on() && (part_nets.contains(&v) || const_nets.contains(&v)))
    };
    // nets a unit drives with a literal that has X or Z bits (`wire w = 'z`): their value before the
    // driver ran is the kernel's to resolve
    let mut zdriven: BTreeSet<usize> = BTreeSet::new();
    for (_, unit) in an.defs[top_def].units.iter_enumerated() {
        let bid = match unit.origin {
            UnitOrigin::Proc(p) => dd.procs[p].body,
            UnitOrigin::Conn { body, .. } => body,
        };
        let has_x = dd.bodies[bid].values.iter().any(|vd| {
            matches!(&vd.op, carc_ir::Op::Const(carc_ir::Const::Bits(b)) if b.unknown.iter().any(|u| *u != 0))
        });
        if has_x {
            zdriven.extend(unit.writes.iter().map(|a| a.slot.index()));
        }
    }
    let mut cand: BTreeSet<usize> = BTreeSet::new();
    let mut arr_cand: BTreeSet<usize> = BTreeSet::new();
    let mut net_arr: BTreeSet<usize> = BTreeSet::new();
    for (vid, var) in dd.vars.iter_enumerated() {
        if (var.init.is_some() && !crate::fast::xspec_on())
            || var.attrs.public
            || var.attrs.public_rd
            || var.attrs.forceable
            || var.attrs.proc_tri
        {
            continue;
        }
        match &var.kind {
            VarKind::Variable { .. } => {}
            VarKind::Net {
                resolution: Resolution::Wire,
                ..
            } if writers_ok(vid.index()) => {}
            VarKind::Port { .. } if var.name.as_str().contains('.') && writers_ok(vid.index()) => {}
            _ => {
                if sch.is_some()
                    && std::env::var_os("CARC_NATIVE_LOG").is_some()
                    && (var_is_four_state(d, var)
                        || crate::fast::quad_arr_candidate(d, top_def, vid).is_some())
                {
                    eprintln!(
                        "carc-native: two-plane rejected `{}`: {} kind, {} writer units",
                        var.name.as_str(),
                        match &var.kind {
                            VarKind::Net { .. } => "net",
                            VarKind::Port { .. } => "port",
                            _ => "other",
                        },
                        writers.get(&vid.index()).copied().unwrap_or(0)
                    );
                }
                continue;
            }
        }
        if crate::fast::quad_candidate(d, top_def, vid).is_some() {
            cand.insert(vid.index());
        }
        // a four-state unpacked array (a memory): a two-plane array that only static units touch
        if crate::fast::xspec_on()
            && matches!(var.kind, VarKind::Variable { .. })
            && crate::fast::quad_arr_candidate(d, top_def, vid).is_some()
        {
            arr_cand.insert(vid.index());
        } else if sch.is_some()
            && std::env::var_os("CARC_NATIVE_LOG").is_some()
            && crate::fast::quad_arr_candidate(d, top_def, vid).is_some()
            && !matches!(var.kind, VarKind::Net { .. })
        {
            eprintln!(
                "carc-native: four-state array `{}` is not a two-plane candidate: {} kind",
                var.name.as_str(),
                if matches!(var.kind, VarKind::Port { .. }) {
                    "port"
                } else {
                    "other"
                }
            );
        }
        // an array of nets whose elements are driven one by one (`wire [3:0] a [8]; assign a[i] = ..`)
        // and that no event-driven code touches: the same two-plane array, starting as Z
        if crate::fast::xspec_on()
            && matches!(
                var.kind,
                VarKind::Net {
                    resolution: Resolution::Wire,
                    ..
                }
            )
            && writers_ok(vid.index())
            && crate::fast::quad_arr_candidate(d, top_def, vid).is_some()
        {
            net_arr.insert(vid.index());
            arr_cand.insert(vid.index());
        }
    }
    if cand.is_empty() && arr_cand.is_empty() {
        return out;
    }
    // Without a schedule (the set the schedule itself is made with) no unit counts as static, so
    // `touched` is a superset: the set is a subset of the one made after the schedule.
    let is_static = |u: carc_analyze::UnitId| {
        sch.is_some_and(|sch| {
            matches!(
                sch.placement(top, u),
                Placement::Ico | Placement::Comb | Placement::Clocked(_)
            )
        })
    };
    let mut conn_touched: BTreeSet<usize> = BTreeSet::new();
    let dyn_written: std::cell::RefCell<BTreeSet<usize>> = Default::default();
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    // `CARC_NATIVE_LOG`: which event-driven units keep each wide candidate a kernel value
    let log = sch.is_some() && std::env::var_os("CARC_NATIVE_LOG").is_some();
    let mut why: std::collections::BTreeMap<usize, (usize, String)> = Default::default();
    let scan = |body: &carc_ir::Body, touched: &mut BTreeSet<usize>| {
        let (mut w, mut ev) = (BTreeSet::new(), BTreeSet::new());
        scan_refs(
            d,
            top_def,
            body,
            None,
            touched,
            &mut w,
            &mut ev,
            &mut BTreeSet::new(),
        );
        dyn_written.borrow_mut().extend(w.iter().copied());
        touched.extend(w);
        touched.extend(ev);
    };
    for (pid, p) in dd.procs.iter_enumerated() {
        let unit = sch
            .and_then(|sch| sch.defs[top_def].proc_unit.get(pid.index()).copied())
            .flatten();
        if unit.is_some_and(is_static) {
            continue;
        }
        scan(&dd.bodies[p.body], &mut touched);
        if let carc_ir::Sensitivity::Explicit(ev) = &p.sens {
            for t in &ev.terms {
                if let Some(c) = var_cell(&t.place) {
                    touched.insert(c);
                }
            }
        }
        if log {
            let mut mine = BTreeSet::new();
            scan(&dd.bodies[p.body], &mut mine);
            for c in mine.intersection(&cand) {
                let e = why.entry(*c).or_insert_with(|| {
                    (
                        0,
                        format!(
                            "first: proc {} ({:?}, unit {:?})",
                            pid.index(),
                            p.kind,
                            unit
                        ),
                    )
                });
                e.0 += 1;
            }
        }
    }
    for var in dd.vars.iter() {
        if let Some(b) = var.init {
            scan(&dd.bodies[b], &mut touched);
        }
    }
    for (uid, unit) in an.defs[top_def].units.iter_enumerated() {
        if let UnitOrigin::Conn { body, .. } = unit.origin {
            scan(&dd.bodies[body], &mut conn_touched);
            if !is_static(uid) {
                scan(&dd.bodies[body], &mut touched);
            }
        }
    }
    // DPI exports run as event-driven code
    for e in &d.exports {
        if e.pkg.is_none() && e.def == Some(top_def) {
            scan(&dd.bodies[dd.funcs[e.func].body], &mut touched);
        }
    }
    let log = sch.is_some() && std::env::var_os("CARC_NATIVE_LOG").is_some();
    // Speculative two-state: event-driven code reads and writes a two-plane field through
    // `bvq`/`ubq` (`body.rs`) and the static side notifies the waiters of one with its four-state
    // value, so such variables stay native (`CARC_NO_XSPEC=1` restores the exclusion).
    let xspec = crate::fast::xspec_on();
    // a net with one writer (`net_writers_ok`) that event-driven code drives takes that writer's
    // plain store (no driver resolution): `CARC_NO_QNET_DYN=1` keeps such nets in the kernel
    let no_dyn_nets = std::env::var_os("CARC_NO_QNET_DYN").is_some();
    let xspec_arr = xspec && std::env::var_os("CARC_NO_QARR_EVENTS").is_none();
    // arrays of wide four-state elements that event-driven code touches (the cache RAMs of OpenPiton: an `initial` loop zeroes
    // them): the elements are reached as limb fields; a shape the thread emitters cannot express replans the array out
    // (`CARC_NO_WIDE_ARR_EVENTS=1` keeps them out of the native fields)
    let wide_arr_events = xspec_arr && std::env::var_os("CARC_NO_WIDE_ARR_EVENTS").is_none();
    // arrays: a variable initialiser keeps it a kernel value (`CARC_NO_QARR_EVENTS=1`: event-driven
    // code cannot reach one either)
    for v in arr_cand {
        // event-driven code reaches the elements through `bvq`/`ubq` (`body.rs`) and the waiters
        // are told by `arr_sync`; a shape it cannot express replans the array out (`NATARR`)
        let net = net_arr.contains(&v);
        // an array of wide elements (`[u64; 2K]`) is reached by static units only: event-driven code accesses
        // the elements of a narrow one through `bvq`/`ubq`
        let wide_el = crate::fast::quad_arr_candidate(d, top_def, carc_ir::VarId::new(v))
            .is_some_and(|(w, _)| w > crate::fast::MAX_QUAD);
        if (xspec_arr || !touched.contains(&v))
            && (!wide_el || !touched.contains(&v) || wide_arr_events)
            && dd.vars[carc_ir::VarId::new(v)].init.is_none()
            && (!net || (!touched.contains(&v) && !zdriven.contains(&v)))
        {
            out.insert((top_def.index(), v));
        } else if log {
            eprintln!(
                "carc-native: four-state array `{}` stays out of the native fields (touched by event-driven code {}, net {}, z-driven {}, initialiser {}, wide elements {})",
                dd.vars[carc_ir::VarId::new(v)].name.as_str(),
                touched.contains(&v),
                net,
                zdriven.contains(&v),
                dd.vars[carc_ir::VarId::new(v)].init.is_some(),
                wide_el
            );
        }
    }
    for v in cand {
        // a port keeps the rule that no event-driven code touches it: its time-0 value comes
        // from the connection (a Z literal, a pull) that the kernel cell resolves
        let is_var = !matches!(dd.vars[carc_ir::VarId::new(v)].kind, VarKind::Port { .. })
            && !conn_touched.contains(&v)
            && (matches!(
                dd.vars[carc_ir::VarId::new(v)].kind,
                VarKind::Variable { .. }
            ) || !(dyn_written.borrow().contains(&v) && no_dyn_nets || zdriven.contains(&v)));
        if (xspec && is_var) || !touched.contains(&v) {
            out.insert((top_def.index(), v));
        } else if log {
            eprintln!(
                "carc-native: two-plane candidate `{}` is touched by event-driven code (port {}, conn-touched {}, dyn-written {}, z-driven {}, kind {:?})",
                dd.vars[carc_ir::VarId::new(v)].name.as_str(),
                matches!(dd.vars[carc_ir::VarId::new(v)].kind, VarKind::Port { .. }),
                conn_touched.contains(&v),
                dyn_written.borrow().contains(&v),
                zdriven.contains(&v),
                std::mem::discriminant(&dd.vars[carc_ir::VarId::new(v)].kind)
            );
        }
    }
    if log {
        eprintln!("carc-native: {} native two-plane variables", out.len());
    }
    crate::fast::set_proc_nets(
        proc_written
            .iter()
            .filter(|v| writers.get(v).copied() == Some(1))
            .map(|v| (top_def.index(), *v))
            .collect(),
    );
    out
}

/// The kernel notification of a static output `s.v<v>` of width `w`: an integer without a
/// `BitVec` up to 128 bits, the limb array converted above.
fn notify_call(d: &Design, top_def: carc_ir::DefId, v: usize, w: &u32, cur: &str) -> String {
    // a two-plane field: the waiters get the four-state value, not the packed integer
    if let Some(qw) = quad_w(d, top_def, carc_ir::VarId::new(v)) {
        return crate::fast::qf_notify(v as u32, qw, &format!("{cur}{v}"));
    }
    if *w > 128 {
        format!("k.notify({v}, &bvw({w}, &{cur}{v}));")
    } else {
        format!("k.notify_u({v}, {w}, {cur}{v} as u128);")
    }
}

/// Do wide variables that event-driven code touches stay native `[u64; K]` fields? A design
/// flattened into one instance without VPI or trace tables; `CARC_NO_WIDE_THREADS=1` (generation
/// time) restores the older rule of [`wide_native_set`] (no event-driven user at all).
fn wide_threads_enabled(d: &Design) -> bool {
    std::env::var_os("CARC_NO_WIDE_THREADS").is_none()
        && std::env::var_os("CARC_NO_WIDE").is_none()
        && d.insts.len() == 1
        && !OBSERVE_ALL.with(|c| c.get())
}

/// The wide (> 128 bit) variables and arrays of the top Definition that can be native fields:
/// the plan decides before the schedule, not after it ([`wide_threads_enabled`]).
fn wide_candidates(
    d: &Design,
    top_def: carc_ir::DefId,
) -> std::collections::HashSet<(usize, usize)> {
    use carc_ir::{Resolution, VarKind};
    let mut out = std::collections::HashSet::new();
    for (vid, var) in d.defs[top_def].vars.iter_enumerated() {
        // a scalar's declaration initialiser is stored by the dynamic initialisers (`ubw`); an
        // initialised array is not a native field
        let init_arr =
            var.init.is_some() && matches!(d.types.get(var.ty), carc_ir::Type::Unpacked { .. });
        if init_arr || crate::fast::is_excluded(top_def.index(), vid.index()) {
            continue;
        }
        match &var.kind {
            VarKind::Variable { .. }
            | VarKind::Net {
                resolution: Resolution::Wire,
                ..
            } => {}
            VarKind::Port { .. } if var.name.as_str().contains('.') => {}
            _ => continue,
        }
        if crate::fast::wide_candidate(d, top_def, vid).is_some() {
            out.insert((top_def.index(), vid.index()));
        }
    }
    let cand: Vec<usize> = out.iter().map(|(_, v)| *v).collect();
    for v in bus_rejected(d, top_def, cand.into_iter()) {
        out.remove(&(top_def.index(), v));
    }
    out
}

/// What a unit reads of variable `v`, for the interval computations that look at the analysis (slice marks, the field-grain X
/// guard). The analysis sees the reads the source text has, before copy and selection forwarding (`carc_schedule::fwd`); the
/// emitted code reads the source of a forwarded wire instead, so a read of the wire `b` is also a read of the re-rooted bits
/// of its source (every forwarding the source has, transitively; a read that spans several segments or reaches a bit that is no
/// bit of another variable stays a read of `b` as well, which is a superset). Without this a reader of `a[23:20]` and of the
/// forwarded `b = a[7:4]` would be woken by the bits of `a[23:20]` only (lane v9-fwdwake).
pub(crate) enum UnitReads {
    /// The unit does not read the variable.
    None,
    /// The unit reads it whole, or the narrowed sets do not say.
    Whole,
    /// The bit ranges `(lo, hi, exact)` it reads.
    Ranges(Vec<(u64, u64, bool)>),
}

pub(crate) fn unit_reads_of(
    da: &carc_analyze::design::DefAnalysis,
    un: &carc_analyze::units::Unit,
    v: usize,
    fwd: &carc_schedule::fwd::CopyFwd,
) -> UnitReads {
    // (variable, lo, hi) the read of `b[lo..hi]` is a read of, `b` itself included
    fn reroot(
        fwd: &carc_schedule::fwd::CopyFwd,
        b: usize,
        lo: u64,
        hi: u64,
        depth: u32,
        out: &mut Vec<(usize, u64, u64)>,
    ) {
        out.push((b, lo, hi));
        if depth >= 8 {
            return;
        }
        if let Some(&src) = fwd.map.get(&b) {
            reroot(fwd, src, lo, hi, depth + 1, out);
        }
        if let Some(segs) = fwd.sel.get(&b) {
            for sg in segs {
                let (slo, shi) = (lo.max(u64::from(sg.lo)), hi.min(u64::from(sg.lo + sg.len)));
                if slo < shi {
                    let off = u64::from(sg.src_lo) - u64::from(sg.lo);
                    reroot(fwd, sg.src, slo + off, shi + off, depth + 1, out);
                }
            }
        }
    }
    let collect = |set: &carc_analyze::AccessSet| -> (Vec<(u64, u64, bool)>, BTreeSet<usize>) {
        let mut ivs = Vec::new();
        let mut slots = BTreeSet::new();
        for a in set.iter() {
            let carc_analyze::slots::SlotKind::Var(b) = &da.slots.slots[a.slot].kind else {
                continue;
            };
            let mut roots = Vec::new();
            reroot(fwd, b.index(), a.lo, a.hi, 0, &mut roots);
            for (x, lo, hi) in roots {
                if x == v {
                    ivs.push((lo, hi, a.exact));
                    slots.insert(a.slot.index());
                }
            }
        }
        (ivs, slots)
    };
    let (full, full_slots) = collect(&un.reads);
    if full.is_empty() {
        return UnitReads::None;
    }
    let (narrow, narrow_slots) = un.reads_narrow.as_ref().map(collect).unwrap_or_default();
    // every slot that reads the variable (itself or through a forwarding) must have its narrowed ranges
    if narrow.is_empty() || !full_slots.is_subset(&narrow_slots) {
        return UnitReads::Whole;
    }
    UnitReads::Ranges(narrow)
}

/// Steps per cluster: `CARC_CLUSTER`, else 32, or `XCLUSTER_STEPS` for a design with two-plane variables and X initial values (the LRM
/// default). A cluster that takes its slow sequence runs the entry test and the four-state body of every unit it holds, and a design
/// that starts with X in never-written RAM contents (EL2 at the LRM default: the I-cache and ICCM read paths) takes it in most runs of
/// those clusters, so its clusters are cheaper the fewer units each holds. A design that starts from zero (`--x-initial 0`) or a
/// two-state one pays more for the extra clusters' dirty tests, marks and mispredicted any-changed branches than it saves (EL2 x0
/// cycles: 32 steps 1.48 G, 12 steps 1.62 G, 8 steps 1.90 G).
pub(crate) fn cluster_steps() -> usize {
    std::env::var("CARC_CLUSTER")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|v: &usize| *v >= 1)
        .unwrap_or(if crate::fast::quad_native_any() && crate::ty::x_init() {
            XCLUSTER_STEPS
        } else {
            32
        })
}

/// Steps per cluster of a design with two-plane variables and X initial values (see [`cluster_steps`]).
const XCLUSTER_STEPS: usize = 12;

/// Steps of a cluster of X-live steps and of the others when a `CARC_XLIVE` profile is given (see [`crate::fuse::xlive_profile`]).
const XLIVE_STEPS: usize = 4;
const XLIVE_DEAD: usize = 16;

/// The sets of bits of the X-present bitmap that cluster functions test (the guard, the unknown-plane compare of the
/// outputs, the epilogue), each with a counter `s.cx[k]` of its set bits that every flip of a bit updates
/// (`xflip`): a test is one load and a compare, where a test of the bits is a masked load per 8 bytes (lane v8-xfloor).
struct XSets;

type XSetList = (Vec<Vec<(usize, u8)>>, HashMap<Vec<(usize, u8)>, usize>);

thread_local! {
    /// The registry behind [`XSets`]: the unit entry tests (`dual_unit`) register their sets while the unit texts are
    /// made, the cluster tests while the clusters are; reset with the set of native two-plane variables (the bit
    /// numbers change with it).
    static XCXSETS: std::cell::RefCell<XSetList> = std::cell::RefCell::new(Default::default());
}

/// Forget the registered sets (the bit numbers of the bitmap are about to change).
pub(crate) fn xsets_reset() {
    XCXSETS.with(|c| *c.borrow_mut() = Default::default());
}

/// The counter of the set `bits` (byte -> mask).
fn xsets_reg(bits: &BTreeMap<usize, u8>) -> usize {
    let key: Vec<(usize, u8)> = bits.iter().map(|(b, m)| (*b, *m)).collect();
    XCXSETS.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(k) = c.1.get(&key) {
            return *k;
        }
        let k = c.0.len();
        c.0.push(key.clone());
        c.1.insert(key, k);
        k
    })
}

impl XSets {
    /// The counter of the set `bits` (byte -> mask).
    fn reg(&mut self, bits: &BTreeMap<usize, u8>) -> usize {
        xsets_reg(bits)
    }

    /// The registered sets, in counter order.
    fn sets(&self) -> Vec<Vec<(usize, u8)>> {
        XCXSETS.with(|c| c.borrow().0.clone())
    }

    /// The `u64` expression that is non-zero when a bit of `bits` is set.
    fn any(&mut self, bits: &BTreeMap<usize, u8>) -> String {
        if !crate::fast::xcount_on() {
            return crate::fast::xb_any("s", bits);
        }
        if bits.is_empty() {
            return "0u64".to_string();
        }
        format!("(s.cx[{}] as u64)", self.reg(bits))
    }
}

/// The identifiers `text` uses as plain variables without declaring them (`let` inside it): the locals it needs from the
/// function it sits in. Function names, fields, methods, paths, labels, macros, literals, keywords and primitive types
/// are not variables. `None` when the text holds a construct the scan does not follow (a closure, a `for` binding).
/// `text` without the unit-mark markers (`/*UM<step>*/` .. `/*UME*/`): every step runs.
fn um_strip(text: &str) -> String {
    if !text.contains("/*UM") {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find("/*UM") {
        out.push_str(&rest[..p]);
        let r = &rest[p + 4..];
        let e = r.find("*/").expect("marker end");
        rest = &r[e + 2..];
        if let Some(q) = rest.find("/*UME*/")
            && !rest[..q].contains("/*UM")
        {
            out.push_str(&rest[..q]);
            rest = &rest[q + 7..];
        }
    }
    out.push_str(rest);
    out
}

/// The slow sequence `text` of a cluster whose bits live in word `word` of `s.um` with its marked steps guarded: the step
/// between `/*UM<i>*/` and `/*UME*/` runs only when its bit is up, clears it and raises the bits of the later steps that
/// read what it writes; the word is loaded once at the start and stored once at the end.
fn um_guard(text: &str, plan: &UmPlan, word: Option<usize>) -> String {
    let (Some(w), true) = (word, text.contains("/*UM")) else {
        return um_strip(text);
    };
    let mut out = format!("let mut um = s.um[{w}]; ");
    let mut rest = text;
    while let Some(p) = rest.find("/*UM") {
        out.push_str(&rest[..p]);
        let r = &rest[p + 4..];
        let e = r.find("*/").expect("marker end");
        let step: usize = r[..e].parse().expect("marker step");
        let r = &r[e + 2..];
        let q = r.find("/*UME*/").expect("marker close");
        let body = &r[..q];
        let bit = 1u64 << (plan.bit[&step] % 64);
        // (`CARC_UMARK_UNSAFE=nocons`: UNSOUND, the later steps are not told that this one ran)
        let cons = if std::env::var("CARC_UMARK_UNSAFE").is_ok_and(|v| v == "nocons") {
            0
        } else {
            plan.cons.get(&step).copied().unwrap_or(0)
        };
        if std::env::var_os("CARC_UMARK_STATS").is_some() {
            let _ = write!(
                out,
                "if um & {bit:#x}u64 != 0 {{ carcilator_rt::native::quad::um_count({step}, true); um = (um & !{bit:#x}u64) | {cons:#x}u64; {body}}} else {{ carcilator_rt::native::quad::um_count({step}, false); }} "
            );
        } else {
            let _ = write!(
                out,
                "if um & {bit:#x}u64 != 0 {{ um = (um & !{bit:#x}u64) | {cons:#x}u64; {body}}} "
            );
        }
        rest = &r[q + 7..];
    }
    out.push_str(rest);
    let _ = write!(out, " s.um[{w}] = um; ");
    out
}

fn free_locals(text: &str) -> Option<BTreeSet<String>> {
    // `carc_xres` is the cfg name of the recorder's statements (`#[cfg(carc_xres)] ..units_slow(..);`), not a local: the recorder build
    // outlines the same sequences as the normal one (lane v10-c906rec)
    const SKIP: [&str; 32] = [
        "let",
        "mut",
        "if",
        "else",
        "true",
        "false",
        "as",
        "for",
        "in",
        "while",
        "loop",
        "break",
        "continue",
        "return",
        "match",
        "u8",
        "u16",
        "u32",
        "u64",
        "u128",
        "usize",
        "i8",
        "i16",
        "i32",
        "i64",
        "i128",
        "isize",
        "bool",
        "ref",
        "unsafe",
        "None",
        "carc_xres",
    ];
    let b = text.as_bytes();
    let id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let (mut used, mut declared) = (BTreeSet::new(), BTreeSet::new());
    let mut i = 0;
    let mut prev_let = false;
    while i < b.len() {
        let c = b[i];
        if c == b'|' && text[i..].starts_with("|a") {
            return None;
        }
        if c.is_ascii_digit() {
            while i < b.len() && id(b[i]) {
                i += 1;
            }
            continue;
        }
        if c == b'\'' {
            // a label (`'u12`) or a char literal: skip the identifier
            i += 1;
            while i < b.len() && id(b[i]) {
                i += 1;
            }
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let st = i;
            while i < b.len() && id(b[i]) {
                i += 1;
            }
            let w = &text[st..i];
            let before = text[..st].trim_end();
            let after = text[i..].trim_start();
            if w == "for" {
                return None;
            }
            if w == "let" {
                prev_let = true;
                continue;
            }
            if w == "mut" && prev_let {
                continue;
            }
            if prev_let {
                declared.insert(w.to_string());
                prev_let = false;
                continue;
            }
            let path = before.ends_with("::") || after.starts_with("::");
            let member = before.ends_with('.');
            let call = after.starts_with('(') || after.starts_with('!');
            if !(path || member || call || SKIP.contains(&w)) {
                used.insert(w.to_string());
            }
            continue;
        }
        i += 1;
    }
    Some(used.difference(&declared).cloned().collect())
}

/// `CARC_XFLOOR_PROBE=<list>` (generation time; UNSOUND, measurement only: the build computes wrong results when X is
/// live): `noguard` (every guarded cluster takes its fast branch), `noxo` (no unknown-plane compare of the outputs
/// of the fast branch), `nowrapx` (the wrapper of a unit stored in place compares the value plane only). With `CARC_XEPI_OFF=1` it measures what each part of the four-state floor costs.
pub(crate) fn probe_floor(what: &str) -> bool {
    std::env::var("CARC_XFLOOR_PROBE").is_ok_and(|v| v.split(',').any(|r| r == what))
}

/// `CARC_DQ_UNSAFE` names a rule of the in-place two-plane stores to break (`order`, `reads`), for the reducers that
/// prove each rule load-bearing (generation time; unsound).
pub(crate) fn unsafe_dq(rule: &str) -> bool {
    std::env::var("CARC_DQ_UNSAFE").is_ok_and(|v| v.split(',').any(|r| r == rule))
}

/// A constant step is hoisted out of the clusters only when it writes a variable of at least this many bits.
const HOIST_MIN_BITS: u32 = 1024;

/// `a != b` for two values of one type; a value of more than 128 bits is a `[u64; N]`, whose `!=` is a call to libc `bcmp`
/// (40-50 instructions and a length-dependent branch for 33-80 bytes: BlackParrot 1x1 made 64 k such calls in a 900 k-call
/// sample and Vortex:mini spent 9 % of its cycles and 10 % of its branch misses in libc), so it is `track::ne_all`, inline.
fn ne_txt(wide: bool, a: &str, b: &str) -> String {
    if wide {
        format!("carcilator_rt::native::track::ne_all(&{a}, &{b})")
    } else {
        format!("{a} != {b}")
    }
}

/// The `Kernel` method and closure parameters that run the dirty-input arms `dsp`: [`Kernel::drain_dirty`] when no arm names `k`,
/// else [`Kernel::drain_dirty_k`], which hands the kernel to the closure.
fn drain_form(dsp: &str) -> (&'static str, &'static str) {
    let b = dsp.as_bytes();
    let id = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let uses_k = (0..b.len())
        .any(|i| b[i] == b'k' && (i == 0 || !id(b[i - 1])) && (i + 1 == b.len() || !id(b[i + 1])));
    if uses_k {
        ("drain_dirty_k", "k, v")
    } else {
        ("drain_dirty", "v")
    }
}

/// Most dirty-input arms for which `dirty_scan_go` calls one out-of-line `dirty_one` per input.
const DIRTY_ONE_ARMS: usize = 8;

/// `match scrut { k => body, .. _ => {} }` over `arms` as a balanced decision tree of `if`s with at
/// most [`TREE_LEAF`] arms per `match`. The generated crates beyond the size budget are compiled
/// at opt-level 0, where a `match` on thousands of sparse integers is a linear chain of compares
/// (XiangShan: `dirty_scan` over 15 000 arms was 92 % of the run, O(units) per dirty variable);
/// the tree is O(log arms) at any optimisation level. `CARC_LINEAR_MATCH=1` keeps the single
/// `match` (A/B switch). The first arm of a repeated key wins, as in a `match`.
fn dispatch_tree(scrut: &str, arms: &[(usize, String)]) -> String {
    const TREE_LEAF: usize = 6;
    let mut sorted: Vec<&(usize, String)> = Vec::with_capacity(arms.len());
    let mut seen = std::collections::HashSet::new();
    for a in arms {
        if seen.insert(a.0) {
            sorted.push(a);
        }
    }
    if std::env::var_os("CARC_LINEAR_MATCH").is_none() {
        sorted.sort_by_key(|a| a.0);
    }
    fn leaf(scrut: &str, arms: &[&(usize, String)]) -> String {
        let mut t = format!("match {scrut} {{\n");
        for (k, b) in arms.iter().map(|a| (a.0, &a.1)) {
            let _ = writeln!(t, "{k} => {b},");
        }
        t.push_str("_ => {}\n}");
        t
    }
    fn tree(scrut: &str, arms: &[&(usize, String)]) -> String {
        if arms.len() <= TREE_LEAF {
            return leaf(scrut, arms);
        }
        let mid = arms.len() / 2;
        format!(
            "if {scrut} < {} {{\n{}\n}} else {{\n{}\n}}",
            arms[mid].0,
            tree(scrut, &arms[..mid]),
            tree(scrut, &arms[mid..])
        )
    }
    if std::env::var_os("CARC_LINEAR_MATCH").is_some() {
        leaf(scrut, &sorted)
    } else {
        tree(scrut, &sorted)
    }
}

#[cfg(test)]
mod mentions_tests {
    use super::*;

    /// A trigger on a bit of a vector names the vector as its source (`trig_source`).
    #[test]
    fn bit_triggers_name_their_vector() {
        assert_eq!(trig_source("s.v12"), Some(12));
        assert_eq!(trig_source("((s.v4840) & 0x1u8)"), Some(4840));
        assert_eq!(trig_source("((((s.v4823) >> 3)) & 0x1u8)"), Some(4823));
        assert_eq!(trig_source("((((s.v7) >> 12)) & 0x1u64)"), Some(7));
        // two variables, a field of a child, a call or a cast is no pure bit of one vector
        assert_eq!(trig_source("(s.v1 & s.v2)"), None);
        assert_eq!(trig_source("s.c3.v5"), None);
        assert_eq!(trig_source("f(s.v5)"), None);
        assert_eq!(trig_source("((((s.v385) as u8)) & 0x1u8)"), Some(385));
        assert_eq!(
            trig_source("((((((s.v385) >> 2)) as u8)) & 0x1u8)"),
            Some(385)
        );
        assert_eq!(trig_source("(s.v5 as f64)"), None);
        assert_eq!(trig_source("(s.v5 & cf)"), None);
        assert_eq!(trig_source("0x1u8"), None);
        assert_eq!(
            trig_source("(w_get(&s.v25391, 288, 1, 1) as u8)"),
            Some(25391)
        );
        assert_eq!(trig_source("(w_get(&s.v25391, 288, 1, 2) as u8)"), None);
        assert_eq!(trig_source("(w_get(&s.v25391, x, 1, 1) as u8)"), None);
    }

    /// The lookup form equals the scan over every key.
    #[test]
    fn path_lookup_equals_the_scan() {
        let keys: BTreeSet<String> = ["s.v5", "s.v50", "s.g3.v12", "s.g3", "s.v7"]
            .iter()
            .map(|k| k.to_string())
            .collect();
        assert!(moved_keys_are_paths(&keys));
        for e in [
            "s.v5",
            "s.v50",
            "s.v500",
            "s.v6",
            "(s.v5 & 1) as u8",
            "s.v5.clone()",
            "s.g3.v12",
            "s.g3.v120",
            "s.g3.v1",
            "s.g4.v12",
            "x(s.v7, s.v9)",
            "ks.v7",
            "s.v",
            "s.",
            "",
            "foo(s.g3).bar",
            "s.g3x",
        ] {
            assert_eq!(
                mentions_any(e, &keys, true),
                keys.iter().any(|k| mentions(e, k)),
                "{e}"
            );
        }
        let odd: BTreeSet<String> = ["a+b".to_string()].into_iter().collect();
        assert!(!moved_keys_are_paths(&odd));
    }

    #[test]
    fn free_locals_names_the_locals_a_slow_sequence_needs_from_its_function() {
        let seq = "let xo1 = (s.cx[3] as u64) != 0; let mut ox0: u8 = 0; if carcilator_rt::native::quad::xl(xo1) { ox0 = carcilator_rt::native::quad::xld(&s.g9.qx381); } u0_313(s); let o8 = s.g6.qv23434; u0_11370(s); f3 |= s.g6.qv23434 != o8; 'u5: { let v0: u8 = s.g1.qv2 as u8; fv7 = v0; break 'u5; } lg4(s, lmf);";
        let free = free_locals(seq).unwrap();
        let want: BTreeSet<String> = ["s", "f3", "fv7", "lmf"]
            .iter()
            .map(|x| x.to_string())
            .collect();
        assert_eq!(free, want);
        // a closure or a `for` binding is not followed
        assert!(free_locals("x.iter().fold(0u64, |a, e| a | *e);").is_none());
        assert!(free_locals("for i in 0..3 { s.a = i; }").is_none());
        // the recorder's cfg-gated statement names no local
        let rec =
            format!("#[cfg(carc_xres)] carcilator_rt::native::xres::units_slow(&[1, 2]); {seq}");
        assert_eq!(free_locals(&rec).unwrap(), want);
    }

    #[test]
    fn an_inline_slow_sequence_sets_xf_for_the_flags_it_sets() {
        let seq = "u0_4_f(s); f0 |= carcilator_rt::native::quad::xne(&s.qx4, &ox0); 'u5: { s.f3 = 0x1f2u64; break 'u5; } \
                   carcilator_rt::print(\"f1 é\"); f2 |= s.g.f9 != o;";
        let t = inline_slow_with_xf(seq);
        assert_eq!(
            t,
            "{ let mut xq_f0 = false; let mut xq_f2 = false; u0_4_f(s); xq_f0 |= carcilator_rt::native::quad::xne(&s.qx4, &ox0); \
             'u5: { s.f3 = 0x1f2u64; break 'u5; } carcilator_rt::print(\"f1 é\"); xq_f2 |= s.g.f9 != o; f0 |= xq_f0; f2 |= xq_f2; \
             xf |= xq_f0 || xq_f2; } "
        );
        // no flag: unchanged
        assert_eq!(inline_slow_with_xf("u0_4_f(s); "), "u0_4_f(s); ");
    }
}

#[cfg(test)]
mod hoist_tests {
    use super::*;

    const UNIT: &str = "{ let b7 = s.v7; let b9 = s.v9; u0_1(s); { let ch = ((carcilator_rt::native::track::ne_all(&s.v7, &b7)) as u64).wrapping_neg(); s.dm[0] |= ch & 0x1u64; } }";

    /// The snapshots of a wide variable that every unit of an arm takes are made once, at the start of the arm; a variable of one
    /// unit, a narrow one and a variable whose compare count differs stay where they are.
    #[test]
    fn the_snapshots_of_a_wide_variable_shared_by_the_units_of_an_arm_are_taken_once() {
        let arm = format!(
            "{UNIT}{}{}",
            UNIT.replace("u0_1", "u0_2"),
            UNIT.replace("u0_1", "u0_3")
        );
        let wide = |v: usize| v == 7;
        let out = hoist_wide_snaps(arm.clone(), &wide);
        assert_eq!(out.matches("let b7 = s.v7; ").count(), 1, "{out}");
        assert!(out.starts_with("{ let b7 = s.v7; { "), "{out}");
        // the compares are still there, one per unit
        assert_eq!(out.matches("&b7)").count(), 3, "{out}");
        // the narrow variable 9 (and only-once variables) are untouched
        assert_eq!(out.matches("let b9 = s.v9; ").count(), 3, "{out}");
        // one unit: nothing to share
        assert_eq!(hoist_wide_snaps(UNIT.to_string(), &wide), UNIT);
        // not wide: untouched
        assert_eq!(hoist_wide_snaps(arm.clone(), &|_| false), arm);
        // a compare that is not matched by a snapshot (a different shape) keeps the units as they are
        let odd = format!("{arm}{{ if ne_all(&s.v7, &b7) {{}} }}");
        assert_eq!(hoist_wide_snaps(odd.clone(), &wide), odd);
    }
}

/// May the compare-and-mark tail of a cluster be repeated inside the slow branch? Only when it names no variable
/// that is declared inside one branch (`o<j>` entry copies of the non-late compare, `fv<N>` cluster locals).
fn xtail_ok(tail: &str) -> bool {
    let b = tail.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut i = 0;
    while i < b.len() {
        if ident(b[i]) && (i == 0 || !ident(b[i - 1])) {
            let mut j = i;
            while j < b.len() && ident(b[j]) {
                j += 1;
            }
            let w = &tail[i..j];
            let num = |p: &str| {
                w.strip_prefix(p)
                    .is_some_and(|r| !r.is_empty() && r.bytes().all(|c| c.is_ascii_digit()))
            };
            if num("o") || num("fv") {
                return false;
            }
            i = j;
        } else {
            i += 1;
        }
    }
    true
}
