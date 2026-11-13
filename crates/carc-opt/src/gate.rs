// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Design-level wire substitution and dead-unit removal (`V3Gate`, `V3Dead`) for a design that is
//! one Definition and one instance (a flattened hierarchy, or a plain top module).
//!
//! The per-body passes of this crate cannot see across processes. After flattening, a design is
//! thousands of tiny combinational processes (`assign a = b;`, `assign c = ~d;`) each of which
//! costs a generated function, a store, a dirty mark and a reload in every reader. This pass
//! substitutes the value of a variable that exactly one combinational process drives into the
//! processes that read it and removes the driver.
//!
//! # Rules (a variable `w` driven by process `P`)
//!
//! * `w` is written by exactly one whole-variable blocking `Write` in `P`; nothing else in the
//!   design mentions `w` except plain whole-variable `Read`s in the bodies of processes (no
//!   partial select, event term, function or initialiser body, trigger, call argument, ...).
//! * `w` is not observable: not a top port, not `public`/`forceable`, not traced, has no
//!   initialiser, is a plain `wire` or variable.
//! * `P` is a straight-line pure expression: one block, only reads of variables, constants and
//!   pure value ops, then the single write; the written value has the variable's type; it does
//!   not read `w`. The caller guarantees `P` is a statically scheduled acyclic combinational unit
//!   ([`GateInput::driver_ok`]).
//! * Every reader process is a statically scheduled combinational or clocked unit that cannot
//!   retain state ([`GateInput::reader_ok`]) and writes nothing `P` reads, so the reads that
//!   replace `Read(w)` see the same values `w` had (the static schedule keeps `w == f(inputs)`
//!   whenever a unit runs). No reader waits between the read and the unit's start.
//! * Cost: substitute when the expression has no arithmetic (copies, constants, selects), or it
//!   is small enough to duplicate, or it has a single read site.
//!
//! Variables are handled consumers first (decreasing [`GateInput::rank`]), so chains collapse in
//! one sweep. All readers of `w` are patched or none: a variable some reader cannot take keeps its
//! driver. A variable with no reader at all is dead and its driver is removed.
//!
//! # Verilator code read
//!
//! * `V3Gate.cpp` (`GateVarVertex`, `GateLogicVertex`, `consumeReaders`, `isSimple`/`m_inlineWire`
//!   decisions around `optimizeSignals`): a signal with one driver and consumers is replaced in
//!   them; `V3Dead.cpp` removes what no longer has readers.
//!
//! Departure: Verilator decides on its own optimiser's dataflow graph and is two-state; here
//! eligibility comes from the carc-schedule classification (a dynamic reader or writer keeps the
//! wire), and every four-state value moves unchanged because the cloned ops are the driver's own.

use carc_ir::*;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What the caller knows from the analysis and the schedule. Indexed by `ProcId` / `VarId` of
/// the single Definition.
pub struct GateInput<'a> {
    /// The Definition (must be the only one, with one instance).
    pub def: DefId,
    /// May receive substituted expressions: a static combinational or clocked unit that keeps no
    /// state and is completely analysed.
    pub reader_ok: &'a [bool],
    /// May be removed: a static, acyclic, stateless combinational unit.
    pub driver_ok: &'a [bool],
    /// Position in the combinational order (later = larger); only meaningful for drivers.
    pub rank: &'a [u32],
    /// Variables each process may write (including through calls), as the analysis sees them.
    pub writes: &'a [Vec<VarId>],
    /// Does process `.0` (a reader) possibly write bits process `.1` (a driver) reads? Bit-precise
    /// where the analysis is; a reader that does cannot take the driver's expression.
    pub conflict: &'a dyn Fn(usize, usize) -> bool,
    /// Variables that must keep their storage.
    pub observed: &'a [bool],
    /// Largest number of extra copies of an arithmetic expression (`ops * (sites - 1)`).
    pub max_dup: usize,
    /// Largest expression substituted into a single read site.
    pub max_single: usize,
    /// Count a select of a variable as arithmetic: only whole-variable copies and constants are folded
    /// when `max_dup` and `max_single` are 0.
    pub whole_only: bool,
    /// Count a select of a variable as arithmetic (a wire that is a select is folded only where the arithmetic
    /// limits allow it), without the other limits of `whole_only`.
    pub sel_arith: bool,
    /// A wire with one read site also pays `max_single` (without it a single site takes any expression).
    pub cap_single: bool,
    /// Budget of kept wires (v9-gatebud): a one-site wire the cap keeps (`max_single < ops <= keep_cap`) stays a wire only
    /// while fewer than `keep_budget` such wires have been kept; the rest fold as under `keep_cap`. Each kept wire is one more
    /// comb unit. `keep_budget = usize::MAX`: no budget.
    pub keep_cap: usize,
    pub keep_budget: usize,
    /// Only count, change nothing.
    pub census_only: bool,
}

/// Counters.
#[derive(Clone, Default, Debug)]
pub struct GateStats {
    /// Variables of the Definition.
    pub vars: usize,
    /// Variables with exactly one whole blocking writer in a process body.
    pub single_driver: usize,
    /// Why variables were not substituted.
    pub rejected: BTreeMap<&'static str, usize>,
    /// Driver shapes among eligible-by-structure drivers: copy / const / tiny / other.
    pub shapes: BTreeMap<&'static str, usize>,
    /// Variables substituted (including dead ones).
    pub substituted: usize,
    /// Of those, with no reader at all.
    pub dead: usize,
    /// Read sites replaced.
    pub sites: usize,
    /// Ops cloned into readers.
    pub cloned_ops: usize,
    /// Processes removed.
    pub removed_procs: usize,
    /// Units removed because nothing reads anything they write (beyond single-driver wires).
    pub dead_units: usize,
}

/// Result.
pub struct GateResult {
    /// New process index to old process index (identity when nothing was removed).
    pub proc_map: Vec<usize>,
    /// Counters.
    pub stats: GateStats,
}

struct Expr {
    /// Value ids of the driver's body to clone, in order (the write excluded).
    ops: Vec<ValueId>,
    /// The value written.
    result: ValueId,
    /// Variables the expression reads.
    reads: Vec<VarId>,
    /// Arithmetic ops (everything but reads and constants).
    arith: usize,
}

fn pure_ok(op: &Op) -> bool {
    match op {
        Op::Read(p) => place_simple(p),
        Op::Const(_)
        | Op::Un(..)
        | Op::Bin(..)
        | Op::Inside(..)
        | Op::Concat(_)
        | Op::Replicate(..)
        | Op::Extract { .. }
        | Op::ZExt(_)
        | Op::SExt(_)
        | Op::Trunc(_)
        | Op::Cast(_)
        | Op::Mux(..) => true,
        _ => false,
    }
}

fn place_simple(p: &Place) -> bool {
    match p {
        Place::Var(_) => true,
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => place_simple(b),
        _ => false,
    }
}

fn reject(st: &mut GateStats, why: &'static str) {
    *st.rejected.entry(why).or_default() += 1;
}

/// The driver's expression, or why it is not one.
fn expr_of(
    def: &Definition,
    p: &Process,
    wv: ValueId,
    w: VarId,
    whole_only: bool,
) -> Result<Expr, &'static str> {
    if !matches!(p.sens, Sensitivity::Implicit) {
        return Err("driver: explicit sensitivity");
    }
    let body = &def.bodies[p.body];
    if body.blocks.len() != 1 || !body.locals.is_empty() {
        return Err("driver: control flow or locals");
    }
    let blk = &body.blocks[body.entry];
    let Some((&last, init)) = blk.ops.split_last() else {
        return Err("driver: empty");
    };
    if last != wv {
        return Err("driver: write is not last");
    }
    let Op::Write { value, .. } = &body.values[wv].op else {
        return Err("driver: not a write");
    };
    let mut reads = Vec::new();
    let mut arith = 0;
    for &v in init {
        let op = &body.values[v].op;
        if !pure_ok(op) {
            return Err("driver: impure or unsupported op");
        }
        match op {
            Op::Read(pl) => {
                crate::util::place_vars(pl, &mut |x| reads.push(x));
                // a select of a variable is a wake on any change of the whole variable
                if whole_only && !matches!(pl, Place::Var(_)) {
                    arith += 1;
                }
            }
            Op::Const(_) => {}
            _ => arith += 1,
        }
    }
    if reads.contains(&w) {
        return Err("driver: reads its own output");
    }
    if body.values[*value].ty != def.vars[w].ty {
        return Err("driver: value type differs from the variable");
    }
    if !init.contains(value) {
        return Err("driver: value not computed in the body");
    }
    reads.sort_unstable();
    reads.dedup();
    Ok(Expr {
        ops: init.to_vec(),
        result: *value,
        reads,
        arith,
    })
}

fn shape(def: &Definition, p: &Process) -> &'static str {
    let b = &def.bodies[p.body];
    let n = b.values.len();
    let reads = b
        .values
        .iter()
        .filter(|v| matches!(v.op, Op::Read(_)))
        .count();
    let consts = b
        .values
        .iter()
        .filter(|v| matches!(v.op, Op::Const(_)))
        .count();
    if b.blocks.len() == 1 && n == 2 && reads == 1 {
        "copy"
    } else if b.blocks.len() == 1 && n == 2 && consts == 1 {
        "const"
    } else if n <= 4 {
        "tiny"
    } else if b.blocks.len() == 1 {
        "straight"
    } else {
        "control"
    }
}

/// Run the pass on `d` (see the module docs).
pub fn run(d: &mut Design, inp: &GateInput) -> GateResult {
    let mut st = GateStats::default();
    let nprocs = d.defs[inp.def].procs.len();
    let identity = |n: usize| (0..n).collect::<Vec<_>>();
    if d.defs.len() != 1 || d.insts.len() != 1 {
        return GateResult {
            proc_map: identity(nprocs),
            stats: st,
        };
    }
    let nvars = d.defs[inp.def].vars.len();
    st.vars = nvars;
    // ---- index: who reads, who writes, who else mentions each variable --------------------
    let (mut sites, drv, mut bad, pinned, why, used) = {
        let def = &d.defs[inp.def];
        let mut refs = vec![0u32; def.bodies.len()];
        let mut owner: Vec<Option<ProcId>> = vec![None; def.bodies.len()];
        let mut pinned = vec![false; nprocs];
        for (pid, p) in def.procs.iter_enumerated() {
            refs[p.body.index()] += 1;
            owner[p.body.index()] = Some(pid);
            if let Sensitivity::Explicit(e) = &p.sens {
                for t in &e.terms {
                    if let Some(b) = t.iff {
                        refs[b.index()] += 2;
                    }
                    t.place.values(&mut |_| pinned[pid.index()] = true);
                }
            }
        }
        for f in def.funcs.iter() {
            refs[f.body.index()] += 2;
        }
        for v in def.vars.iter() {
            if let Some(b) = v.init {
                refs[b.index()] += 2;
            }
        }
        for b in def.bodies.iter() {
            for blk in b.blocks.iter() {
                match &blk.term {
                    Terminator::WaitCond { cond_body, .. } => refs[cond_body.index()] += 2,
                    Terminator::Wait { event, .. } => {
                        for t in &event.terms {
                            if let Some(i) = t.iff {
                                refs[i.index()] += 2;
                            }
                        }
                    }
                    _ => {}
                }
                for &v in &blk.ops {
                    if let Op::Agg { with: Some(w), .. } = &b.values[v].op {
                        refs[w.index()] += 2;
                    }
                }
            }
        }
        let mut sites: Vec<Vec<(ProcId, ValueId)>> = vec![Vec::new(); nvars];
        let mut drv: Vec<Vec<(ProcId, ValueId)>> = vec![Vec::new(); nvars];
        let mut bad = vec![false; nvars];
        let mut why = vec![0u8; nvars];
        let mut used = vec![false; nvars];
        for pr in def.procs.iter() {
            if let Sensitivity::Explicit(e) = &pr.sens {
                for t in &e.terms {
                    crate::util::place_vars(&t.place, &mut |v| {
                        bad[v.index()] = true;
                        used[v.index()] = true;
                        why[v.index()] = 2;
                    });
                }
            }
        }
        for (bi, b) in def.bodies.iter_enumerated() {
            let ex = if refs[bi.index()] == 1 {
                owner[bi.index()]
            } else {
                None
            };
            for blk in b.blocks.iter() {
                crate::util::term_places(&blk.term, &mut |p| {
                    crate::util::place_vars(p, &mut |v| {
                        bad[v.index()] = true;
                        used[v.index()] = true;
                        why[v.index()] = 2;
                    })
                });
                for &v in &blk.ops {
                    let vd = &b.values[v];
                    match &vd.op {
                        Op::Read(Place::Var(x)) => match ex {
                            Some(p) if def.vars[*x].ty == vd.ty => sites[x.index()].push((p, v)),
                            _ => {
                                bad[x.index()] = true;
                                used[x.index()] = true;
                                if why[x.index()] == 0 {
                                    why[x.index()] = 3;
                                }
                            }
                        },
                        Op::Write {
                            place: Place::Var(x),
                            kind: WriteKind::Blocking,
                            ..
                        } if ex.is_some() => drv[x.index()].push((ex.expect("some"), v)),
                        Op::Read(pl) if ex.is_some() && !matches!(pl, Place::Concat(_)) => {
                            crate::util::place_vars(pl, &mut |v| {
                                bad[v.index()] = true;
                                used[v.index()] = true;
                                if why[v.index()] == 0 {
                                    why[v.index()] = 1;
                                }
                            })
                        }
                        op => crate::util::op_places(op, &mut |p| {
                            crate::util::place_vars(p, &mut |v| {
                                bad[v.index()] = true;
                                // a write target is not a use of the variable
                                if !matches!(op, Op::Write { place, .. } if !matches!(place, Place::Concat(_)))
                                {
                                    used[v.index()] = true;
                                }
                                if why[v.index()] == 0 {
                                    why[v.index()] = 4;
                                }
                            })
                        }),
                    }
                }
            }
        }
        (sites, drv, bad, pinned, why, used)
    };
    // ---- candidates ------------------------------------------------------------------------
    let mut cands: Vec<(u32, usize, VarId, ProcId, ValueId)> = Vec::new();
    {
        let def = &d.defs[inp.def];
        let driven: HashSet<ProcId> = def.drives.iter().map(|(p, _)| *p).collect();
        for (w, var) in def.vars.iter_enumerated() {
            let i = w.index();
            if drv[i].len() != 1 {
                continue;
            }
            st.single_driver += 1;
            let (p, wv) = drv[i][0];
            if let Some(pr) = def.procs.get(p) {
                *st.shapes.entry(shape(def, pr)).or_default() += 1;
            }
            if bad[i] {
                reject(
                    &mut st,
                    match why[i] {
                        1 => "var: partial-select read in a process body",
                        2 => "var: event term / sensitivity",
                        3 => "var: read outside a process body (function, init, shared)",
                        _ => "var: other place use (partial write, call argument, ...)",
                    },
                );
            } else if inp.observed[i] {
                reject(
                    &mut st,
                    "var: observable (port, public, traced, init, kind)",
                );
            } else if !matches!(
                var.kind,
                VarKind::Net { .. } | VarKind::Variable { .. } | VarKind::Port { .. }
            ) {
                reject(&mut st, "var: kind");
            } else if !inp.driver_ok[p.index()] {
                reject(&mut st, "driver: not a static acyclic comb unit");
            } else if driven.contains(&p) {
                reject(&mut st, "driver: drive strength");
            } else {
                cands.push((inp.rank[p.index()], i, w, p, wv));
            }
        }
    }
    cands.sort_unstable_by_key(|c| (std::cmp::Reverse(c.0), c.1));
    let mut removed = vec![false; nprocs];
    // bodies patched (value ids are recorded in `sites` until the sweep ends)
    let mut touched: HashSet<ProcId> = HashSet::new();
    let mut kept = 0usize;
    // ---- substitute -------------------------------------------------------------------------
    for (_, _, w, p, wv) in cands {
        let i = w.index();
        let expr = match expr_of(
            &d.defs[inp.def],
            &d.defs[inp.def].procs[p],
            wv,
            w,
            inp.whole_only || inp.sel_arith,
        ) {
            Ok(e) => e,
            Err(why) => {
                reject(&mut st, why);
                continue;
            }
        };
        let rs = std::mem::take(&mut sites[i]);
        let nsites = rs.len();
        let procs: Vec<ProcId> = {
            let mut v: Vec<ProcId> = rs.iter().map(|s| s.0).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        let mut why = None;
        let mut pending_keep = false;
        if nsites > 0 {
            let dup = expr.arith * (nsites - 1);
            // a single read site always passed `dup > max_dup` (dup is 0): `whole_only` makes every
            // arithmetic expression pay the limits
            let over = if inp.whole_only {
                true
            } else {
                dup > inp.max_dup || (nsites == 1 && inp.cap_single)
            };
            if expr.arith > 0 && over && !(nsites == 1 && expr.arith <= inp.max_single) {
                if nsites == 1 && expr.arith <= inp.keep_cap && kept >= inp.keep_budget {
                    // over budget: the wire folds
                } else {
                    why = Some("cost: expression too large to duplicate");
                    if nsites == 1 && expr.arith <= inp.keep_cap {
                        pending_keep = true;
                    }
                }
            }
            for &r in &procs {
                let ri = r.index();
                if r == p || removed[ri] || !inp.reader_ok[ri] || pinned[ri] {
                    why = Some("reader: dynamic, stateful or pinned");
                } else if (inp.conflict)(ri, p.index()) {
                    why = Some("reader: writes an input of the expression");
                } else {
                    // a read in a block that waits cannot be moved
                    let b = &d.defs[inp.def].bodies[d.defs[inp.def].procs[r].body];
                    let waits = b.blocks.iter().any(|blk| {
                        blk.term.is_suspending()
                            && blk.ops.iter().any(|v| rs.iter().any(|s| s.1 == *v))
                    });
                    if waits
                        || b.may_suspend()
                            && !matches!(d.defs[inp.def].procs[r].sens, Sensitivity::None)
                    {
                        why = Some("reader: suspends");
                    }
                }
                if why.is_some() {
                    break;
                }
            }
        }
        if let Some(why) = why {
            if pending_keep && why == "cost: expression too large to duplicate" {
                kept += 1;
            }
            sites[i] = rs;
            reject(&mut st, why);
            continue;
        }
        st.substituted += 1;
        if nsites == 0 {
            st.dead += 1;
        }
        if inp.census_only {
            sites[i] = rs;
            continue;
        }
        st.sites += nsites;
        // patch every reader body
        let def = &mut d.defs[inp.def];
        let pbody = def.bodies[def.procs[p].body].clone();
        for &r in &procs {
            let mine: HashSet<ValueId> = rs.iter().filter(|s| s.0 == r).map(|s| s.1).collect();
            let bid = def.procs[r].body;
            let body = &mut def.bodies[bid];
            let mut repl: Vec<Option<ValueId>> = vec![None; body.values.len()];
            let mut newsites: Vec<(VarId, ValueId)> = Vec::new();
            for bi in 0..body.blocks.len() {
                if !body.blocks[BlockId::new(bi)]
                    .ops
                    .iter()
                    .any(|v| mine.contains(v))
                {
                    continue;
                }
                let old = std::mem::take(&mut body.blocks[BlockId::new(bi)].ops);
                let mut out = Vec::with_capacity(old.len() + expr.ops.len());
                for v in old {
                    if !mine.contains(&v) {
                        out.push(v);
                        continue;
                    }
                    let mut map: HashMap<ValueId, ValueId> = HashMap::new();
                    for &o in &expr.ops {
                        let mut vd = pbody.values[o].clone();
                        vd.op.operands_mut(&mut |x| *x = map[x]);
                        let isread = if let Op::Read(Place::Var(x)) = &vd.op {
                            Some(*x)
                        } else {
                            None
                        };
                        let nid = body.values.push(vd);
                        if let Some(x) = isread {
                            newsites.push((x, nid));
                        }
                        map.insert(o, nid);
                        out.push(nid);
                        st.cloned_ops += 1;
                    }
                    if repl.len() < body.values.len() {
                        repl.resize(body.values.len(), None);
                    }
                    repl[v.index()] = Some(map[&expr.result]);
                }
                body.blocks[BlockId::new(bi)].ops = out;
            }
            repl.resize(body.values.len(), None);
            crate::util::replace_uses(body, &repl);
            touched.insert(r);
            for (x, nid) in newsites {
                sites[x.index()].push((r, nid));
            }
        }
        // the driver is gone: it no longer reads anything
        removed[p.index()] = true;
        for &x in &expr.reads {
            sites[x.index()].retain(|s| s.0 != p);
        }
        bad[i] = true;
    }
    for &r in &touched {
        let b = d.defs[inp.def].procs[r].body;
        crate::util::compact_values(&mut d.defs[inp.def].bodies[b]);
    }
    // ---- dead units: every variable the unit writes is read by nobody -------------------------
    // (`V3Dead`). Consumers first, so a chain of dead units goes in one sweep.
    {
        let def = &d.defs[inp.def];
        let mut order: Vec<usize> = (0..nprocs).filter(|&i| inp.driver_ok[i]).collect();
        order.sort_unstable_by_key(|&i| std::cmp::Reverse(inp.rank[i]));
        let driven: HashSet<ProcId> = def.drives.iter().map(|(p, _)| *p).collect();
        for i in order {
            let p = ProcId::new(i);
            if removed[i] || driven.contains(&p) || inp.writes[i].is_empty() {
                continue;
            }
            let dead = inp.writes[i].iter().all(|w| {
                let wi = w.index();
                !inp.observed[wi] && !used[wi] && sites[wi].is_empty()
            });
            if !dead {
                continue;
            }
            st.dead_units += 1;
            if inp.census_only {
                continue;
            }
            removed[i] = true;
            let pb = &def.bodies[def.procs[p].body];
            let mut rv: Vec<VarId> = Vec::new();
            for blk in pb.blocks.iter() {
                for &v in &blk.ops {
                    if let Op::Read(pl) = &pb.values[v].op {
                        crate::util::place_vars(pl, &mut |x| rv.push(x));
                    }
                }
            }
            for x in rv {
                sites[x.index()].retain(|x| x.0 != p);
            }
        }
    }
    // ---- remove dead processes ----------------------------------------------------------------
    let mut map: Vec<usize> = Vec::new();
    if !removed.iter().any(|r| *r) || inp.census_only {
        return GateResult {
            proc_map: identity(nprocs),
            stats: st,
        };
    }
    let has_proc_target = d.defs[inp.def].bodies.iter().any(|b| {
        b.blocks.iter().any(|blk| {
            matches!(&blk.term, Terminator::Disable(Target::Process(_)))
                || blk
                    .ops
                    .iter()
                    .any(|v| matches!(&b.values[*v].op, Op::Disable(Target::Process(_))))
        })
    });
    if has_proc_target {
        // process ids are named inside bodies: leave the processes in place, emptied
        let def = &mut d.defs[inp.def];
        for (i, r) in removed.iter().enumerate() {
            if *r {
                let b = def.procs[ProcId::new(i)].body;
                let blk = def.bodies[b].entry;
                def.bodies[b].blocks[blk].ops.clear();
            }
        }
        return GateResult {
            proc_map: identity(nprocs),
            stats: st,
        };
    }
    let def = &mut d.defs[inp.def];
    let mut newprocs: IndexVec<ProcId, Process> = IndexVec::new();
    let mut newid: Vec<Option<ProcId>> = vec![None; nprocs];
    for (pid, p) in def.procs.iter_enumerated() {
        if removed[pid.index()] {
            st.removed_procs += 1;
            continue;
        }
        newid[pid.index()] = Some(newprocs.push(p.clone()));
        map.push(pid.index());
    }
    def.procs = newprocs;
    d.remap_static_rng(inp.def, &map);
    let def = &mut d.defs[inp.def];
    def.drives = def
        .drives
        .iter()
        .filter_map(|(p, s)| newid[p.index()].map(|n| (n, *s)))
        .collect();
    GateResult {
        proc_map: map,
        stats: st,
    }
}
