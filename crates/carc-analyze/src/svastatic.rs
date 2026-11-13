// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The whole-design soundness rule of static concurrent assertions (`docs/spikes/v9-svast2.md`,
//! `v9-svast3.md`).
//!
//! The elaborator lowers a single-clock concurrent assertion as a *static clocked unit* that reads
//! the variables of the property itself at the clock edge, instead of Preponed shadows
//! (`docs/spikes/v9-svast.md`). IEEE 1800-2023 16.5.1 defines the sampled value as the value in the
//! Preponed region, i.e. at the start of the time step. The live read is that value only if nothing
//! changes the variable in the time step before the clocked group of the edge runs. Which writers
//! can do that is a property of the whole design, which is why the check runs after elaboration,
//! over the [`GlobalView`] (every instance's units in one storage space); the instances whose
//! assertion fails get a definition that lowers it with the shadows.
//!
//! The rule is exact or it refuses: every case the analysis cannot prove keeps the shadows.
//!
//! # The model of a time step
//!
//! A static time step is a sequence of *rounds* (`carc_schedule::Schedule`): round 0 is everything
//! that runs before the first round (the event-driven units: delays, `initial`); in round `r >= 1`
//! the triggers are computed against the values after round `r - 1`, the clocked groups that fired
//! read the values left by the previous round, their non-blocking writes commit at the end of the
//! round, and the combinational logic settles. A clocked group that fires in round `r` therefore
//! reads, of a cell written by a group of round `w`, the new value iff `w < r`.
//!
//! # Per cell facts (a monotone fixpoint over the units)
//!
//! * **hi**: the latest round after which the cell may change (`CAP`: never before the end of the
//!   time step: written by a Reactive/Observed/Postponed process, a delayed assignment, a unit that
//!   waits on a named event). A clock cell with `hi = h` makes its groups fire in rounds up to
//!   `h + 1`.
//! * **lo**: the earliest round after which the cell may change (`INF`: nothing changes it in the
//!   round loop). Combinational logic passes the smallest input `lo` on, a clocked unit writes in
//!   round `1 + lo` of its clock, event-driven code writes blockingly in round 0 and by
//!   non-blocking assignment at the end of round 1.
//! * **domain**: when every change of the cell comes from clocked units with one and the same event
//!   expression (the same cells and edges), or from combinational logic of such cells, the cell
//!   changes exactly when that event fires, in the round of the event.
//! * **unstable**: the cell can change in the Active/Inactive region before a clocked group of the
//!   time step runs: written blockingly by an `initial`, delay-timed or edge-triggered process (not
//!   by a Preponed/Reactive/Observed/Postponed/final process, which run outside that window), by a
//!   delayed non-blocking assignment, forced, or by a unit that waits on a named event; and,
//!   transitively, every cell of a combinational unit that reads an unstable cell.
//!
//! # The rule
//!
//! A unit *family* is the assertion's clocked unit and the clocked units of its `$past`/`$rose`/...
//! chains; they write only variables of their own (the family cells). The family is sound iff every
//! unit `f` of it has a clock below `CAP` (it fires in rounds up to `g = 1 + max hi of its clock
//! cells`) and every data cell `c` it reads (not a family cell; a cell it only waits on is not
//! data) is a plain variable, not unstable, and
//!
//! 1. `lo(c) >= g`: no commit that can change `c` precedes the group, whichever round it fires in;
//!    or `c` is never changed in the round loop (`lo = INF`); or
//! 2. `c` is in the domain of the event of `f` and each clock cell of that event changes at most
//!    twice in a time step (`hi - lo <= 1`): `c` changes in the round in which `f` fires, after
//!    its read, and a clock with three or more changes could fire the event twice in one step; and
//! 3. at time 0: if some clock cell of `f` may have an edge in the first time step, the value the
//!    first evaluation reads of `c` must be its initial value (the Preponed value of the first
//!    step): `c` is not written blockingly by an `initial` block, and not by a combinational unit
//!    that does not provably compute its own initial value from the initial values of its inputs
//!    (`svaeval.rs`: an abstract evaluator with four-state values).
//!
//! # Latches
//!
//! A combinational unit that does not write on every path and has control reads (the clock-gate
//! `if (!clk) en = x;`) follows its control cells only when the output changes because the latch
//! opens, not because its data changes while it is open: that holds when the latch is open at a
//! level of a single one-bit control `c` (found by evaluating the body for `c = 0` and `c = 1`),
//! `c` changes in one round of a step, and every data cell of the latch changes only in the steps
//! in which `c` takes the closed level (its domain is the edge of `c` that leaves the latch
//! closed). Otherwise it follows all its inputs, as any combinational logic does.
//!
//! Anything the analysis cannot see disqualifies: a unit with an incomplete footprint or a DPI call
//! with unbounded reach anywhere in the design (it may write any variable), a unit touching package,
//! class, unresolved or variant storage, a family without clock cells.

use crate::access::AccessSet;
use crate::design::Analysis;
use crate::global::{CellId, CellKind, GlobalView, UnitRef};
use crate::svaeval::{self, Av};
use crate::units::{UnitClass, UnitId, UnitOrigin};
use carc_ir::*;
use std::collections::HashMap;

/// One static concurrent assertion of a Definition: the process items it came from and the
/// processes of its family (the clocked unit and its sampled-value chains).
#[derive(Clone, Debug)]
pub struct StaticSite {
    /// The Definition.
    pub def: DefId,
    /// The item of the Definition the assertion was lowered from (the elaborator's key).
    pub item: usize,
    /// The family's processes.
    pub procs: Vec<ProcId>,
}

/// Per Definition facts that need the IR bodies.
struct DefFacts {
    /// A delayed non-blocking assignment exists in some body of the Definition.
    delayed_nba: bool,
    /// Per process: the body waits on a named event.
    event_wait: Vec<bool>,
}

fn def_facts(d: &Design, def: DefId) -> DefFacts {
    let df = &d.defs[def];
    let delayed_nba = df.bodies.iter().any(|b| {
        b.values.iter().any(|v| {
            matches!(
                v.op,
                Op::Write {
                    kind: WriteKind::NonBlocking { delay: Some(_) },
                    ..
                }
            )
        })
    });
    let event_wait = df
        .procs
        .iter()
        .map(|p| {
            df.bodies[p.body].blocks.iter().any(|b| match &b.term {
                Terminator::Wait { event, .. } => event.terms.iter().any(|t| t.edge == Edge::Event),
                _ => false,
            }) || matches!(&p.sens, Sensitivity::Explicit(e) if e.terms.iter().any(|t| t.edge == Edge::Event))
        })
        .collect();
    DefFacts {
        delayed_nba,
        event_wait,
    }
}

fn cells(s: &AccessSet) -> impl Iterator<Item = CellId> + '_ {
    let mut last = None;
    s.iter().filter_map(move |a| {
        if last == Some(a.slot) {
            None
        } else {
            last = Some(a.slot);
            Some(a.slot)
        }
    })
}

/// The rank of a cell that nothing earlier than the end of the time step settles.
const CAP: u16 = 64;
/// `lo` of a cell nothing changes in the round loop.
const INF: u16 = u16::MAX;

/// What changes a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dom {
    /// Nothing in the round loop.
    None,
    /// Only the event with this signature (and combinational logic of such cells).
    Sig(u32),
    /// Anything else.
    Mixed,
}

fn join(a: Dom, b: Dom) -> Dom {
    match (a, b) {
        (Dom::None, x) | (x, Dom::None) => x,
        (Dom::Sig(p), Dom::Sig(q)) if p == q => Dom::Sig(p),
        _ => Dom::Mixed,
    }
}

/// A combinational unit that may keep its old value and says which cells decide when it writes.
fn latch_control(u: &crate::units::Unit) -> Option<&AccessSet> {
    if !u.class.is_comb_like() || u.writes.subtract(&u.must_writes).is_empty() {
        return None;
    }
    u.control_reads.as_ref().filter(|c| !c.is_empty())
}

fn edge_code(e: Edge) -> u8 {
    match e {
        Edge::Change => 0,
        Edge::Pos => 1,
        Edge::Neg => 2,
        Edge::Event => 3,
    }
}

/// The variables a place names (`None`: a place the walk does not understand).
fn place_vars(p: &Place, out: &mut Vec<VarId>) -> bool {
    match p {
        Place::Var(v) => {
            out.push(*v);
            true
        }
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => place_vars(b, out),
        Place::Concat(ps) => ps.iter().all(|q| place_vars(q, out)),
        _ => false,
    }
}

/// What an event-driven body may write before it first suspends (at the time its process is first
/// run): the variable and, for a whole-variable store of a constant, the value; `None` when that
/// cannot be told (a call, a fork, a place of another kind).
fn pre_wait_writes(body: &Body) -> Option<Vec<(VarId, Option<Av>, bool)>> {
    let mut seen = vec![false; body.blocks.len()];
    let mut stack = vec![body.entry];
    let mut out = Vec::new();
    while let Some(b) = stack.pop() {
        if std::mem::replace(&mut seen[b.index()], true) {
            continue;
        }
        let blk = &body.blocks[b];
        for &v in &blk.ops {
            match &body.values[v].op {
                Op::Write { place, value, kind } => {
                    let nba = matches!(kind, WriteKind::NonBlocking { .. });
                    let mut vs = Vec::new();
                    if !place_vars(place, &mut vs) {
                        return None;
                    }
                    let k = match (&body.values[*value].op, place) {
                        (Op::Const(Const::Bits(c)), Place::Var(_)) if c.width <= 64 => {
                            let (x, u) = (
                                c.value.first().copied().unwrap_or(0),
                                c.unknown.first().copied().unwrap_or(0),
                            );
                            let m = if c.width >= 64 { u64::MAX } else { (1u64 << c.width) - 1 };
                            Some(Av {
                                w: c.width,
                                v: x & !u & m,
                                x: u & !x & m,
                                a: u & x & m,
                            })
                        }
                        _ => None,
                    };
                    out.extend(vs.into_iter().map(|v| (v, k, nba)));
                }
                Op::Call { .. } | Op::DpiCall { .. } | Op::Dpi(..) => return None,
                _ => {}
            }
        }
        match &blk.term {
            Terminator::Jump(t) => stack.push(*t),
            Terminator::Branch { then_, else_, .. } => {
                stack.push(*then_);
                stack.push(*else_);
            }
            Terminator::Switch { cases, default, .. } => {
                stack.extend(cases.iter().map(|(_, b)| *b));
                stack.push(*default);
            }
            Terminator::Return(_) => {}
            Terminator::Delay { .. }
            | Terminator::Wait { .. }
            | Terminator::WaitCond { .. }
            | Terminator::WaitFork { .. } => {}
            _ => return None,
        }
    }
    Some(out)
}

/// The `(instance, item)` pairs of the static assertions that are not sound over the whole
/// design (see the module docs): the instances get the Preponed shadows for those items.
///
/// The `CARC_SVA_UNSAFE_OLD_*` switches restore one approximation of the rule of v9-svast2 each,
/// for the reducers of `carc-codegen-native/tests/svastatic.rs` (they turn red without the fix).
pub fn unsound_sites(d: &Design, a: &Analysis, sites: &[StaticSite]) -> Vec<(InstId, usize)> {
    if sites.is_empty() {
        return Vec::new();
    }
    let old_rank = std::env::var_os("CARC_SVA_UNSAFE_OLD_RANK").is_some();
    let old_t0 = std::env::var_os("CARC_SVA_UNSAFE_OLD_T0").is_some();
    let old_latch = std::env::var_os("CARC_SVA_UNSAFE_OLD_LATCH").is_some();
    let g: &GlobalView = &a.global;
    let nu = g.units.len();
    let nc = g.ncells();
    let facts: Vec<DefFacts> = d.defs.indices().map(|id| def_facts(d, id)).collect();

    // --- Per unit facts and seeds ---
    let mut unstable = vec![false; nc];
    let mut unknown_writer = false;
    let mut unst_q: Vec<usize> = Vec::new();
    let mut unst_by = vec![u32::MAX; nc];
    let mark_unst =
        |v: &mut Vec<bool>, q: &mut Vec<usize>, by_arr: &mut Vec<u32>, c: CellId, by: usize| {
            if !v[c.index()] {
                v[c.index()] = true;
                by_arr[c.index()] = by as u32;
                q.push(c.index());
            }
        };
    // `fixed[u]`: the unit's outputs are at the cap whatever its inputs are.
    let mut fixed = vec![false; nu];
    let mut comb_like = vec![false; nu];
    let mut edge_unit = vec![false; nu];
    // non-suspending `initial`: runs once, before round 1 of the first time step
    let mut time0 = vec![false; nu];
    // seeds of the cap, per cell
    let mut capped = vec![false; nc];
    let mut read_count = vec![0u32; nc + 1];
    let all_inputs = |u: &crate::units::Unit| -> Vec<CellId> {
        let mut v: Vec<CellId> = cells(&u.reads).chain(cells(&u.trigger)).collect();
        for w in &u.watches {
            v.extend(cells(&w.acc));
            v.extend(cells(&w.iff_reads));
        }
        v.sort_unstable();
        v.dedup();
        v
    };
    let mut inputs: Vec<Vec<CellId>> = Vec::with_capacity(nu);
    // the event signature of every edge unit
    let mut sig_ids: HashMap<Vec<(u32, u8)>, u32> = HashMap::new();
    let mut sig_cells: Vec<Vec<(CellId, Edge)>> = Vec::new();
    let mut unit_sig: Vec<Option<u32>> = vec![None; nu];
    for gi in 0..nu {
        let gid = UnitId::new(gi);
        let r = g.unit_ref(gid);
        let u = &g.units[gid];
        let def = d.insts[r.inst].def;
        let kind = match u.origin {
            UnitOrigin::Proc(p) => Some(d.defs[def].procs[p].kind),
            UnitOrigin::Conn { .. } => None,
        };
        let ev_wait = match u.origin {
            UnitOrigin::Proc(p) => facts[def.index()].event_wait[p.index()],
            UnitOrigin::Conn { .. } => false,
        };
        let outside_window = matches!(
            kind,
            Some(
                ProcKind::Preponed | ProcKind::Reactive | ProcKind::Observed | ProcKind::Postponed
            )
        ) || u.class == UnitClass::Final;
        let late_kind = matches!(
            kind,
            Some(ProcKind::Reactive | ProcKind::Observed | ProcKind::Postponed)
        );
        let is_comb = u.class.is_comb_like();
        comb_like[gi] = is_comb && !outside_window;
        edge_unit[gi] = u.class.is_edge() && !outside_window;
        if u.incomplete || u.flags.dpi || u.flags.opaque_calls {
            unknown_writer = true;
        }
        let delayed = facts[def.index()].delayed_nba;
        if late_kind || ev_wait {
            fixed[gi] = true;
        }
        if late_kind || ev_wait || delayed {
            for c in cells(&u.writes_nba) {
                capped[c.index()] = true;
            }
        }
        for c in cells(&u.forced) {
            capped[c.index()] = true;
        }
        if late_kind || ev_wait {
            for c in cells(&u.writes_blk) {
                capped[c.index()] = true;
            }
        }
        // An `initial` that never suspends runs once, at time 0, before the first round: its
        // blocking writes can only matter in the first time step (the time-0 rule below).
        time0[gi] = u.class == UnitClass::Initial && !u.flags.suspends && !ev_wait;
        if !time0[gi] && ((!outside_window && !is_comb) || ev_wait) {
            for c in cells(&u.writes_blk) {
                mark_unst(&mut unstable, &mut unst_q, &mut unst_by, c, gi);
            }
        }
        if ev_wait || delayed {
            for c in cells(&u.writes_nba) {
                mark_unst(&mut unstable, &mut unst_q, &mut unst_by, c, gi);
            }
        }
        for c in cells(&u.forced) {
            mark_unst(&mut unstable, &mut unst_q, &mut unst_by, c, gi);
        }
        let ins = all_inputs(u);
        for c in &ins {
            read_count[c.index() + 1] += 1;
        }
        inputs.push(ins);
    }
    // Reader index: cell -> units that read it or wait on it.
    for i in 0..nc {
        read_count[i + 1] += read_count[i];
    }
    let mut fill = read_count.clone();
    let mut readers = vec![0u32; read_count[nc] as usize];
    for (gi, ins) in inputs.iter().enumerate() {
        for c in ins {
            let p = &mut fill[c.index()];
            readers[*p as usize] = gi as u32;
            *p += 1;
        }
    }
    let readers_of = |c: usize| &readers[read_count[c] as usize..read_count[c + 1] as usize];

    // --- copies: a unit that only copies one cell into another of the same size (a port connection,
    // `assign a = b`) makes the two cells one signal as far as events go ---
    let rep = copy_classes(d, g, &comb_like);
    for gi in 0..nu {
        if !edge_unit[gi] {
            continue;
        }
        let u = &g.units[UnitId::new(gi)];
        let mut sc: Vec<(CellId, Edge)> = Vec::new();
        for w in &u.watches {
            sc.extend(cells(&w.acc).map(|c| (CellId::new(rep[c.index()] as usize), w.edge)));
        }
        sc.sort_by_key(|(c, e)| (c.index(), edge_code(*e)));
        sc.dedup();
        let key: Vec<(u32, u8)> = sc
            .iter()
            .map(|(c, e)| (c.index() as u32, edge_code(*e)))
            .collect();
        let n = sig_ids.len() as u32;
        let id = *sig_ids.entry(key).or_insert_with(|| {
            sig_cells.push(sc.clone());
            n
        });
        unit_sig[gi] = Some(id);
    }

    // --- hi / lo / domain: a monotone fixpoint, repeated while latches are proven ---
    let mut latch_safe = vec![false; nu];
    if old_latch {
        for gi in 0..nu {
            if latch_control(&g.units[UnitId::new(gi)]).is_some() {
                latch_safe[gi] = true;
            }
        }
    }
    let mut hi;
    let mut lo;
    let mut dom;
    loop {
        hi = vec![0u16; nc];
        lo = vec![INF; nc];
        dom = vec![Dom::None; nc];
        for c in 0..nc {
            if capped[c] {
                hi[c] = CAP;
                lo[c] = CAP;
                dom[c] = Dom::Mixed;
            }
        }
        let mut queue: Vec<u32> = (0..nu as u32).collect();
        let mut queued = vec![true; nu];
        while let Some(gi) = queue.pop() {
            let gi = gi as usize;
            queued[gi] = false;
            let u = &g.units[UnitId::new(gi)];
            // (late units are at the cap; the Preponed sampler and `final` bodies run outside the
            // round loop)
            if fixed[gi] || u.class == UnitClass::Final || u.kind == Some(ProcKind::Preponed) {
                continue;
            }
            let maxof = |s: &AccessSet| cells(s).map(|c| hi[c.index()]).max().unwrap_or(0);
            let minof = |s: &AccessSet| cells(s).map(|c| lo[c.index()]).min().unwrap_or(INF);
            let domof = |s: &AccessSet| {
                cells(s).fold(Dom::None, |acc, c| join(acc, dom[c.index()]))
            };
            // (hi blocking, hi non-blocking, lo blocking, lo non-blocking, domain)
            let (hb, hn, lb, ln, dm): (u16, u16, u16, u16, Dom);
            let bump = |x: u16| if x == INF { INF } else { (x + 1).min(CAP) };
            if edge_unit[gi] {
                let mut mh = maxof(&u.trigger);
                let mut ml = minof(&u.trigger);
                for w in &u.watches {
                    mh = mh.max(maxof(&w.acc)).max(maxof(&w.iff_reads));
                    ml = ml.min(minof(&w.acc));
                }
                let r_hi = (mh + 1).min(CAP);
                let r_lo = bump(ml);
                (hb, hn, lb, ln) = (r_hi, r_hi, r_lo, r_lo);
                dm = Dom::Sig(unit_sig[gi].unwrap());
            } else if comb_like[gi] {
                let (rh, rl, dd) = match latch_control(u).filter(|_| latch_safe[gi]) {
                    Some(ctl) => (maxof(ctl), minof(ctl), domof(ctl)),
                    None => {
                        let mut mh = maxof(&u.reads);
                        let mut ml = minof(&u.reads);
                        let mut dd = domof(&u.reads);
                        for w in &u.watches {
                            mh = mh.max(maxof(&w.acc)).max(maxof(&w.iff_reads));
                            ml = ml.min(minof(&w.acc)).min(minof(&w.iff_reads));
                            dd = join(dd, domof(&w.acc));
                        }
                        (mh, ml, dd)
                    }
                };
                (hb, hn, lb, ln, dm) = (rh, (rh + 1).min(CAP), rl, bump(rl), dd);
            } else {
                // event-driven code: blocking writes at the start of the step, non-blocking ones
                // commit at the end of round 1 at the earliest; what it waits on or reads (other
                // than what it writes itself) bounds the latest round
                let rd = u.reads.subtract(&u.writes);
                let mh = maxof(&rd);
                (hb, hn, lb, ln, dm) = (mh, (mh + 1).min(CAP), 0, 1, Dom::Mixed);
            }
            let (do_blk, do_nba) = if time0[gi] { (false, true) } else { (true, true) };
            let mut changed: Vec<usize> = Vec::new();
            let mut upd = |c: CellId, h: u16, l: u16| {
                let i = c.index();
                let mut ch = false;
                if hi[i] < h {
                    hi[i] = h;
                    ch = true;
                }
                if lo[i] > l {
                    lo[i] = l;
                    ch = true;
                }
                let nd = join(dom[i], dm);
                if nd != dom[i] {
                    dom[i] = nd;
                    ch = true;
                }
                if ch {
                    changed.push(i);
                }
            };
            if do_blk {
                for c in cells(&u.writes_blk) {
                    upd(c, hb, lb);
                }
            }
            if do_nba {
                for c in cells(&u.writes_nba) {
                    upd(c, hn, ln);
                }
            }
            for c in changed {
                for &x in readers_of(c) {
                    if !std::mem::replace(&mut queued[x as usize], true) {
                        queue.push(x);
                    }
                }
            }
        }
        // prove latches
        if old_latch {
            break;
        }
        let mut grew = false;
        for gi in 0..nu {
            if latch_safe[gi] || !comb_like[gi] {
                continue;
            }
            let u = &g.units[UnitId::new(gi)];
            let Some(ctl) = latch_control(u) else { continue };
            if prove_latch(d, g, gi, u, ctl, &hi, &lo, &dom, &sig_cells, &rep) {
                latch_safe[gi] = true;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }

    // --- Unstable: propagation through combinational logic ---
    let mut unit_unst = vec![false; nu];
    while let Some(c) = unst_q.pop() {
        for &ui in readers_of(c) {
            let ui = ui as usize;
            if !comb_like[ui] || std::mem::replace(&mut unit_unst[ui], true) {
                continue;
            }
            let u = &g.units[UnitId::new(ui)];
            for w in cells(&u.writes) {
                mark_unst(&mut unstable, &mut unst_q, &mut unst_by, w, ui);
            }
        }
    }

    // --- Time 0: which cells change in the first time step, and which first reads differ from the
    // initial values ---
    let (eq0, rise0, fall0) = if old_t0 {
        (vec![true; nc], vec![false; nc], vec![false; nc])
    } else {
        time0_facts(d, g, &comb_like, &edge_unit, &time0, &fixed, &readers, &read_count)
    };

    // --- The sites ---
    let mut by_def: Vec<Vec<InstId>> = vec![Vec::new(); d.defs.len()];
    for (iid, inst) in d.insts.iter_enumerated() {
        by_def[inst.def.index()].push(iid);
    }
    let debug = std::env::var_os("CARC_SVA_DEBUG").is_some();
    let name = |c: CellId| match g.cells[c].kind {
        CellKind::Var(i, v) => format!(
            "{}.{}",
            d.insts[i].name.as_str(),
            d.defs[d.insts[i].def].vars[v].name.as_str()
        ),
        k => format!("{k:?}"),
    };
    let why_unst = |start: CellId| -> String {
        let mut out = String::new();
        let mut cur = start;
        for hop in 0..300 {
            let by = unst_by[cur.index()];
            if by == u32::MAX {
                break;
            }
            let u = &g.units[UnitId::new(by as usize)];
            let r = g.unit_ref(UnitId::new(by as usize));
            let def = d.insts[r.inst].def;
            let kind = match u.origin {
                UnitOrigin::Proc(p) => format!("{:?}", d.defs[def].procs[p].kind),
                UnitOrigin::Conn { .. } => "Conn".to_string(),
            };
            let seed = !comb_like[by as usize]
                || !inputs[by as usize]
                    .iter()
                    .any(|c| unstable[c.index()] && *c != cur);
            if seed || !matches!(kind.as_str(), "Conn" | "ContAssign") {
                out += &format!(
                    " <-[{hop}] {}:{:?}/{kind}{}",
                    d.insts[r.inst].name.as_str(),
                    u.class,
                    if seed {
                        format!(" (seed {})", name(cur))
                    } else {
                        String::new()
                    }
                );
            }
            if seed {
                break;
            }
            match inputs[by as usize]
                .iter()
                .find(|c| unstable[c.index()] && **c != cur)
            {
                Some(n) => cur = *n,
                None => break,
            }
        }
        out
    };
    let ctx = Ctx {
        why_unst: &why_unst,
        g,
        hi: &hi,
        lo: &lo,
        dom: &dom,
        unstable: &unstable,
        eq0: &eq0,
        rise0: &rise0,
        fall0: &fall0,
        sig_cells: &sig_cells,
        unit_sig: &unit_sig,
        name: &name,
        debug,
        old_rank,
    };
    let mut out = Vec::new();
    for s in sites {
        let mut reasons: Vec<String> = Vec::new();
        let mut n = 0;
        for &inst in &by_def[s.def.index()] {
            let why = if unknown_writer {
                Some(
                    "a unit with an incomplete footprint or an unbounded DPI call exists"
                        .to_string(),
                )
            } else {
                why_unsound(&ctx, s, inst)
            };
            if let Some(w) = why {
                out.push((inst, s.item));
                n += 1;
                if debug && !reasons.contains(&w) && reasons.len() < 6 {
                    reasons.push(w);
                }
            }
        }
        if debug {
            eprintln!(
                "sva: def {} item {}: {n} of {} instances refused{}",
                d.defs[s.def].name.as_str(),
                s.item,
                by_def[s.def.index()].len(),
                if reasons.is_empty() {
                    String::new()
                } else {
                    format!(", e.g. {reasons:?}")
                }
            );
        }
    }
    out
}

/// The representative cell of every cell: a cell that a unit only copies from another cell of the
/// same size (and that nothing else writes) is the same signal as its source.
fn copy_classes(d: &Design, g: &GlobalView, comb_like: &[bool]) -> Vec<u32> {
    let nc = g.ncells();
    let mut writers = vec![0u32; nc];
    for u in g.units.iter() {
        for c in cells(&u.writes).chain(cells(&u.forced)) {
            writers[c.index()] += 1;
        }
    }
    let mut parent: Vec<u32> = (0..nc as u32).collect();
    fn find(parent: &mut [u32], mut x: u32) -> u32 {
        while parent[x as usize] != x {
            parent[x as usize] = parent[parent[x as usize] as usize];
            x = parent[x as usize];
        }
        x
    }
    for gi in 0..g.units.len() {
        if !comb_like[gi] {
            continue;
        }
        let u = &g.units[UnitId::new(gi)];
        if u.incomplete {
            continue;
        }
        let reads: Vec<CellId> = cells(&u.reads).collect();
        let writes: Vec<CellId> = cells(&u.writes).collect();
        let ([r], [w]) = (reads.as_slice(), writes.as_slice()) else {
            continue;
        };
        if r == w || writers[w.index()] != 1 || g.cells[*r].bits != g.cells[*w].bits {
            continue;
        }
        let inst = g.unit_ref(UnitId::new(gi)).inst;
        let def = &d.defs[d.insts[inst].def];
        let body = match u.origin {
            UnitOrigin::Proc(p) => &def.bodies[def.procs[p].body],
            UnitOrigin::Conn { body, .. } => &def.bodies[body],
        };
        let shape = body.blocks.len() == 1
            && body
                .values
                .iter()
                .all(|v| matches!(v.op, Op::Read(_) | Op::Write { .. } | Op::Cast(_)))
            && body
                .values
                .iter()
                .filter(|v| matches!(v.op, Op::Write { .. }))
                .count()
                == 1;
        if shape {
            let (a, b) = (find(&mut parent, w.index() as u32), find(&mut parent, r.index() as u32));
            if a != b {
                parent[a as usize] = b;
            }
        }
    }
    (0..nc as u32).map(|c| find(&mut parent, c)).collect()
}

/// The variable of instance `inst` that a cell stands for, if the instance has one (the cell of an
/// aliased port may belong to the instance that created it first).
fn var_of_cell(g: &GlobalView, inst: InstId, c: CellId, d: &Design) -> Option<VarId> {
    let nv = d.defs[d.insts[inst].def].vars.len();
    (0..nv)
        .map(VarId::new)
        .find(|v| g.var_cell(inst, *v) == c)
}

fn var_width(d: &Design, def: &Definition, v: VarId) -> Option<u32> {
    match d.types.get(def.vars[v].ty) {
        Type::Bits { width, .. } if *width <= 64 => Some(*width),
        _ => None,
    }
}

/// Is the latch `u` (control cells `ctl`) open at a level of one control cell, with every data
/// cell changing only in steps in which the control takes the closed level (module docs)?
#[allow(clippy::too_many_arguments)]
fn prove_latch(
    d: &Design,
    g: &GlobalView,
    gi: usize,
    u: &crate::units::Unit,
    ctl: &AccessSet,
    hi: &[u16],
    lo: &[u16],
    dom: &[Dom],
    sig_cells: &[Vec<(CellId, Edge)>],
    rep: &[u32],
) -> bool {
    let mut cc: Vec<CellId> = cells(ctl).collect();
    cc.dedup();
    let [c] = cc.as_slice() else { return false };
    let c = *c;
    let UnitOrigin::Proc(p) = u.origin else {
        return false;
    };
    let r = g.unit_ref(UnitId::new(gi));
    let def = &d.defs[d.insts[r.inst].def];
    let body = &def.bodies[def.procs[p].body];
    let Some(vc) = var_of_cell(g, r.inst, c, d) else {
        return false;
    };
    if var_width(d, def, vc) != Some(1) {
        return false;
    }
    // the level at which the latch writes
    let mut open = [false; 2];
    for (lvl, o) in open.iter_mut().enumerate() {
        let read = |v: VarId| {
            let w = var_width(d, def, v)?;
            Some(if v == vc {
                Av::known(1, lvl as u64)
            } else {
                Av::any(w)
            })
        };
        let Some(run) = svaeval::run(d, body, &read) else {
            return false;
        };
        *o = !run.writes.is_empty();
    }
    let open_level = match open {
        [true, false] => 0,
        [false, true] => 1,
        _ => return false,
    };
    // the control changes in one round of a step
    if lo[c.index()] == INF || lo[c.index()] != hi[c.index()] {
        return false;
    }
    // every data cell changes only in the steps that leave the latch closed
    for x in cells(&u.reads) {
        if x == c || lo[x.index()] == INF {
            continue;
        }
        let Dom::Sig(s) = dom[x.index()] else {
            return false;
        };
        let rc = rep[c.index()] as usize;
        let ok = matches!(
            sig_cells[s as usize].as_slice(),
            [(k, Edge::Pos)] if k.index() == rc && open_level == 0
        ) || matches!(
            sig_cells[s as usize].as_slice(),
            [(k, Edge::Neg)] if k.index() == rc && open_level == 1
        );
        if !ok {
            return false;
        }
    }
    true
}

/// How bit 0 of an abstract value can be seen by an edge detector.
#[derive(Clone, Copy, PartialEq, Eq)]
enum B {
    Zero,
    One,
    X,
    Any,
}

fn bit0(a: &Av) -> B {
    if a.a & 1 != 0 {
        B::Any
    } else if a.x & 1 != 0 {
        B::X
    } else if a.v & 1 != 0 {
        B::One
    } else {
        B::Zero
    }
}

/// May a cell go from `i` to `s` as a rising / falling edge of bit 0 (LRM 9.4.2: `posedge` is
/// 0 to 1, 0 or x to x or 1; `negedge` is 1 to 0, 1 or x to x or 0)?
fn directions(i: &Av, s: &Av) -> (bool, bool) {
    use B::*;
    let (i, s) = (bit0(i), bit0(s));
    let rise = matches!(
        (i, s),
        (Zero, One) | (Zero, X) | (X, One) | (Any, One) | (Any, X) | (Any, Any) | (Zero, Any) | (X, Any)
    );
    let fall = matches!(
        (i, s),
        (One, Zero) | (One, X) | (X, Zero) | (Any, Zero) | (Any, X) | (Any, Any) | (One, Any) | (X, Any)
    );
    (rise, fall)
}

/// Time 0. Returns, per cell: whether the value the first evaluation reads (after the combinational
/// settle, before the first commit) equals its initial value (`eq0`); and whether it may rise /
/// fall (`rise0`, `fall0`) in the first time step.
#[allow(clippy::too_many_arguments)]
fn time0_facts(
    d: &Design,
    g: &GlobalView,
    comb_like: &[bool],
    edge_unit: &[bool],
    time0: &[bool],
    fixed: &[bool],
    readers: &[u32],
    read_count: &[u32],
) -> (Vec<bool>, Vec<bool>, Vec<bool>) {
    let nu = g.units.len();
    let nc = g.ncells();
    let readers_of = |c: usize| &readers[read_count[c] as usize..read_count[c + 1] as usize];
    // the initial value of every variable cell, and its width
    let mut init0: Vec<Option<Av>> = vec![None; nc];
    for (ci, info) in g.cells.iter_enumerated() {
        if let CellKind::Var(i, v) = info.kind {
            init0[ci.index()] = svaeval::initial_value(d, &d.defs[d.insts[i].def], v);
        }
    }
    let any_of = |c: usize, init0: &[Option<Av>]| init0[c].map(|a| Av::any(a.w));
    // what event-driven code writes before it first suspends (and everything the `initial` that
    // never suspends writes): `None` per unit when it cannot be told
    let mut pre_writes: Vec<Option<Vec<(VarId, Option<Av>, bool)>>> = vec![None; nu];
    let mut dynamic = vec![false; nu];
    for gi in 0..nu {
        let u = &g.units[UnitId::new(gi)];
        if comb_like[gi]
            || edge_unit[gi]
            || fixed[gi]
            || u.class == UnitClass::Final
            || u.kind == Some(ProcKind::Preponed)
        {
            continue;
        }
        dynamic[gi] = true;
        let r = g.unit_ref(UnitId::new(gi));
        let def = &d.defs[d.insts[r.inst].def];
        pre_writes[gi] = match u.origin {
            UnitOrigin::Proc(p) => pre_wait_writes(&def.bodies[def.procs[p].body]),
            _ => None,
        };
    }
    // --- val0: what the first evaluation reads (a sound over-approximation) ---
    let mut val0: Vec<Option<Av>> = init0.clone();
    let mut comb_writers: Vec<Vec<usize>> = vec![Vec::new(); nc];
    let mut t0_written = vec![false; nc];
    for gi in 0..nu {
        let u = &g.units[UnitId::new(gi)];
        if time0[gi] {
            for c in cells(&u.writes_blk) {
                t0_written[c.index()] = true;
            }
        }
        if comb_like[gi] || (u.class.is_comb_like() && !fixed[gi]) {
            for c in cells(&u.writes) {
                comb_writers[c.index()].push(gi);
            }
        }
    }
    // a cell event-driven code writes at time 0 before the settle is unknown to it
    for gi in 0..nu {
        if !dynamic[gi] {
            continue;
        }
        let u = &g.units[UnitId::new(gi)];
        match &pre_writes[gi] {
            Some(ws) => {
                let inst = g.unit_ref(UnitId::new(gi)).inst;
                for (v, _, _) in ws {
                    t0_written[g.var_cell(inst, *v).index()] = true;
                }
            }
            None => {
                for c in cells(&u.writes) {
                    t0_written[c.index()] = true;
                }
            }
        }
    }
    for c in 0..nc {
        if t0_written[c] || !comb_writers[c].is_empty() {
            val0[c] = any_of(c, &init0);
        }
    }
    // the settled value a comb unit computes, per written cell (`None`: unknown)
    let eval_unit = |gi: usize, val0: &[Option<Av>]| -> Option<Vec<(CellId, Av)>> {
        let u = &g.units[UnitId::new(gi)];
        if u.incomplete {
            return None;
        }
        let r = g.unit_ref(UnitId::new(gi));
        let def = &d.defs[d.insts[r.inst].def];
        match u.origin {
            UnitOrigin::Proc(p) => {
                let body = &def.bodies[def.procs[p].body];
                let read = |v: VarId| -> Option<Av> {
                    let c = g.var_cell(r.inst, v);
                    let w = var_width(d, def, v)?;
                    val0[c.index()].filter(|a| a.w == w)
                };
                let run = svaeval::run(d, body, &read)?;
                let mut last: HashMap<usize, Av> = HashMap::new();
                for (v, a) in &run.writes {
                    last.insert(g.var_cell(r.inst, *v).index(), *a);
                }
                cells(&u.writes)
                    .map(|c| {
                        // a path that does not write the cell keeps its initial value
                        let v = last.get(&c.index()).copied().or(init0[c.index()])?;
                        Some((c, v))
                    })
                    .collect()
            }
            UnitOrigin::Conn { body, .. } => {
                let b = &def.bodies[body];
                let reads: Vec<CellId> = cells(&u.reads).collect();
                let writes: Vec<CellId> = cells(&u.writes).collect();
                let shape = b
                    .values
                    .iter()
                    .all(|v| matches!(v.op, Op::Read(_) | Op::Write { .. } | Op::Cast(_)))
                    && b.values
                        .iter()
                        .filter(|v| matches!(v.op, Op::Write { .. }))
                        .count()
                        == 1;
                match (reads.as_slice(), writes.as_slice()) {
                    ([rc], [wc]) if shape => {
                        let (a, w) = (val0[rc.index()]?, init0[wc.index()]?);
                        (a.w == w.w).then(|| vec![(*wc, a)])
                    }
                    _ => None,
                }
            }
        }
    };
    let mut queue: Vec<usize> = (0..nu).filter(|gi| comb_like[*gi]).collect();
    let mut queued: Vec<bool> = (0..nu).map(|gi| comb_like[gi]).collect();
    let mut budget = 40 * nu + 1000;
    while let Some(gi) = queue.pop() {
        queued[gi] = false;
        if budget == 0 {
            // no fixpoint in reasonable time: everything a comb unit writes is unknown
            for c in 0..nc {
                if !comb_writers[c].is_empty() {
                    val0[c] = any_of(c, &init0);
                }
            }
            break;
        }
        budget -= 1;
        let Some(vals) = eval_unit(gi, &val0) else {
            if std::env::var_os("CARC_SVA_DEBUG_T0").is_some() {
                let u = &g.units[UnitId::new(gi)];
                eprintln!("sva-t0: comb unit {gi} {:?} not evaluable, writes {:?}", u.origin, cells(&u.writes).map(|c| c.index()).collect::<Vec<_>>());
            }
            continue;
        };
        for (c, a) in vals {
            let i = c.index();
            // a cell with several writers or a time-0 blocking writer stays unknown
            if t0_written[i] || comb_writers[i].len() != 1 || val0[i] == Some(a) {
                continue;
            }
            val0[i] = Some(a);
            for &x in readers_of(i) {
                let x = x as usize;
                if comb_like[x] && !std::mem::replace(&mut queued[x], true) {
                    queue.push(x);
                }
            }
        }
    }
    let eq0: Vec<bool> = (0..nc)
        .map(|c| match (init0[c], val0[c]) {
            (Some(i), Some(v)) => v.a == 0 && v == i,
            _ => false,
        })
        .collect();

    // --- rise0 / fall0 ---
    // A change is *settled* when the value the first evaluation reads already shows it (a
    // combinational output computed at the settle, `val0`; a write of event-driven code before it
    // suspends): its readers are covered by their own entries. A *late* change comes from a unit
    // that fires in the first time step (a flop, a woken process) and lands after the settle.
    let mut rise0 = vec![false; nc];
    let mut fall0 = vec![false; nc];
    let mut late = vec![false; nc];
    let mut work: Vec<usize> = Vec::new();
    let mark = |c: usize,
                r: bool,
                f: bool,
                l: bool,
                rise0: &mut Vec<bool>,
                fall0: &mut Vec<bool>,
                late: &mut Vec<bool>,
                work: &mut Vec<usize>| {
        if (r && !rise0[c]) || (f && !fall0[c]) || (l && !late[c]) {
            rise0[c] |= r;
            fall0[c] |= f;
            late[c] |= l;
            work.push(c);
        }
    };
    for gi in 0..nu {
        if !dynamic[gi] {
            continue;
        }
        let u = &g.units[UnitId::new(gi)];
        let inst = g.unit_ref(UnitId::new(gi)).inst;
        match &pre_writes[gi] {
            Some(ws) => {
                for (v, k, nba) in ws {
                    let c = g.var_cell(inst, *v).index();
                    let (rr, ff) = match (init0[c], k) {
                        (Some(i), Some(k)) => directions(&i, k),
                        _ => (true, true),
                    };
                    // a non-blocking write commits after the settle
                    mark(c, rr, ff, *nba, &mut rise0, &mut fall0, &mut late, &mut work);
                }
            }
            None => {
                for c in cells(&u.writes) {
                    mark(c.index(), true, true, true, &mut rise0, &mut fall0, &mut late, &mut work);
                }
            }
        }
    }
    // combinational outputs that change when the logic first settles
    for gi in 0..nu {
        if !comb_like[gi] {
            continue;
        }
        for c in cells(&g.units[UnitId::new(gi)].writes) {
            let i = c.index();
            if eq0[i] {
                continue;
            }
            let (r, f) = match (init0[i], val0[i]) {
                (Some(a), Some(b)) => directions(&a, &b),
                _ => (true, true),
            };
            mark(i, r, f, false, &mut rise0, &mut fall0, &mut late, &mut work);
        }
    }
    while let Some(c) = work.pop() {
        for &x in readers_of(c) {
            let x = x as usize;
            let u = &g.units[UnitId::new(x)];
            let fires = if comb_like[x] {
                // a settled change is in the readers' own entries
                late[c]
            } else if edge_unit[x] {
                u.watches.iter().any(|w| {
                    cells(&w.acc).any(|k| k.index() == c)
                        && match w.edge {
                            Edge::Pos => rise0[c],
                            Edge::Neg => fall0[c],
                            _ => true,
                        }
                })
            } else {
                !fixed[x]
                    && !time0[x]
                    && u.class != UnitClass::Final
                    && u.kind != Some(ProcKind::Preponed)
            };
            if fires {
                for w in cells(&u.writes) {
                    mark(w.index(), true, true, true, &mut rise0, &mut fall0, &mut late, &mut work);
                }
            }
        }
    }
    (eq0, rise0, fall0)
}

struct Ctx<'a> {
    why_unst: &'a dyn Fn(CellId) -> String,
    g: &'a GlobalView,
    hi: &'a [u16],
    lo: &'a [u16],
    dom: &'a [Dom],
    unstable: &'a [bool],
    eq0: &'a [bool],
    rise0: &'a [bool],
    fall0: &'a [bool],
    sig_cells: &'a [Vec<(CellId, Edge)>],
    unit_sig: &'a [Option<u32>],
    name: &'a dyn Fn(CellId) -> String,
    debug: bool,
    old_rank: bool,
}

/// Why the family of `s` in `inst` is not sound, if it is not.
fn why_unsound(cx: &Ctx<'_>, s: &StaticSite, inst: InstId) -> Option<String> {
    let g = cx.g;
    let fam: Vec<UnitId> = s
        .procs
        .iter()
        .map(|p| {
            g.gid(UnitRef {
                inst,
                unit: UnitId::new(p.index()),
            })
        })
        .collect();
    let mut own: Vec<CellId> = Vec::new();
    for &f in &fam {
        own.extend(cells(&g.units[f].writes));
    }
    own.sort_unstable();
    own.dedup();
    fam.iter().find_map(|&f| {
        let u = &g.units[f];
        if u.incomplete || g.is_nonlocal(f) {
            return Some("incomplete or non-local unit".to_string());
        }
        let mut ks: Vec<CellId> = cells(&u.trigger).collect();
        for w in &u.watches {
            ks.extend(cells(&w.acc));
            ks.extend(cells(&w.iff_reads));
        }
        if ks.is_empty() {
            return Some("no clock cells".to_string());
        }
        let kr = ks.iter().map(|c| cx.hi[c.index()]).max().unwrap_or(0);
        if kr >= CAP {
            let c = ks.iter().find(|c| cx.hi[c.index()] >= CAP).copied()?;
            return Some(format!("clock {} is written after the first round", (cx.name)(c)));
        }
        let round = kr + 1;
        // an edge in the first time step: one of its terms may see the rise or fall of its cell
        let t0_clock = u.watches.iter().find_map(|w| {
            cells(&w.acc).find(|c| match w.edge {
                Edge::Pos => cx.rise0[c.index()],
                Edge::Neg => cx.fall0[c.index()],
                _ => cx.rise0[c.index()] || cx.fall0[c.index()],
            })
        });
        let t0 = t0_clock.is_some();
        // the event of the unit may fire only once per time step when no clock cell of it changes
        // three times
        let sig = cx.unit_sig[f.index()];
        let once = sig.is_some_and(|sg| {
            cx.sig_cells[sg as usize].iter().all(|(c, e)| {
                let (l, h) = (cx.lo[c.index()], cx.hi[c.index()]);
                l == INF
                    || match e {
                        Edge::Pos | Edge::Neg => h.saturating_sub(l) <= 1,
                        _ => h == l,
                    }
            })
        });
        cells(&u.reads_data).find_map(|c| {
            if own.binary_search(&c).is_ok() {
                return None;
            }
            if !matches!(g.cells[c].kind, CellKind::Var(..)) {
                return Some(format!("reads {}", (cx.name)(c)));
            }
            if cx.unstable[c.index()] {
                return Some(format!(
                    "unstable data {}{}",
                    (cx.name)(c),
                    if cx.debug { (cx.why_unst)(c) } else { String::new() }
                ));
            }
            if t0 && !cx.eq0[c.index()] {
                return Some(format!(
                    "data {} may differ at time 0 from its initial value, and the clock {} may have an edge there",
                    (cx.name)(c),
                    t0_clock
                        .map(|k| format!("{} (rise {} fall {})", (cx.name)(k), cx.rise0[k.index()], cx.fall0[k.index()]))
                        .unwrap_or_default()
                ));
            }
            let (l, h) = (cx.lo[c.index()], cx.hi[c.index()]);
            if cx.old_rank {
                // v9-svast2: the longest derivation path stands for every change of the cell
                return (h != 0 && h < round).then(|| {
                    format!("data {} (rank {h}) changes before the clock edge (round {round})", (cx.name)(c))
                });
            }
            if l == INF || l >= round {
                return None;
            }
            if once && sig.is_some_and(|sg| cx.dom[c.index()] == Dom::Sig(sg)) {
                return None;
            }
            Some(format!(
                "data {} (first change after round {l}) may change before the clock edge (round {round}) of {}{}",
                (cx.name)(c),
                (cx.name)(ks[0]),
                if cx.debug {
                    format!(
                        " [dom {:?}, hi {h}, sig {:?} {:?}, once {once}, clock lo/hi {:?}]",
                        cx.dom[c.index()],
                        sig,
                        sig.map(|sg| cx.sig_cells[sg as usize].iter().map(|(c, e)| ((cx.name)(*c), *e)).collect::<Vec<_>>()),
                        ks.iter().map(|k| (cx.lo[k.index()], cx.hi[k.index()])).collect::<Vec<_>>()
                    )
                } else {
                    String::new()
                }
            ))
        })
    })
}
