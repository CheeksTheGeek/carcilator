// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Sequential constant propagation over a single-instance (flat) design (lane v8-seqconst).
//!
//! Finds variables that hold one value for the whole run after time-0 settle, and rewrites the
//! design so that nothing computes them again: their writes are deleted, their reads become
//! constants (and fold into the readers), and the processes that only wrote them disappear.
//!
//! # Two kinds of constant variable
//!
//! * **F (flop-like, "stable from the start")**: the assumed value is the variable's *storage
//!   initial value* (its initialiser, else 0, or X for a four-state variable when
//!   `Design::x_initial`). It is refuted when any write anywhere in the design can store a
//!   different value, evaluated under the current assumptions. It is **not** the reset value:
//!   `if (!rst) q <= 1; else q <= q;` starts at 0 and a clock edge before reset keeps it 0, so
//!   seeding at the reset value would be unsound; seeded at the initial value the reset arm
//!   (1 != 0) refutes it at once. That is exactly "keep the time before reset release": a flop
//!   whose reset value differs from its initial value is never folded. Greatest fixpoint
//!   (assume constant, refute), valid by induction over time: the base case is the initial
//!   state, the step is "every write stores the value the variable already holds".
//! * **K (settled comb value)**: every writer is a straight-line combinational process whose
//!   written value folds to one constant `c` under the current facts. The variable holds `c`
//!   from the end of the time-0 settle on. Least fixpoint (derived, never assumed), so the
//!   dependency among K variables must be acyclic: variables on a combinational cycle are not
//!   K candidates. A K variable whose `c` differs from its initial value changes at the
//!   settle, so an edge or event watcher that would see that change disqualifies it (the
//!   rewrite would remove an activation).
//!
//! F and K facts may depend on each other through time (a flop enabled by a tied-off wire);
//! that is sound by induction: after the settle every F cell holds its initial value and every
//! K cell its derived value, and one step of any process preserves both.
//!
//! # What is evaluated
//!
//! A body is evaluated by substituting the constant variables into a *copy*, running the real
//! optimiser pipeline on it (`fold` calls the interpreter's own operator evaluation, so the
//! four-state semantics are the interpreter's) and reading back the values of the writes to
//! candidate variables. No second evaluator exists. Work is incremental: a body is evaluated
//! again only when a variable it reads changed its status (variables only ever lose F, or gain
//! and lose K, finitely often), and a final full pass re-checks the fixpoint.
//!
//! # Eligible variables
//!
//! Plain `Bits`/enum variables written only as whole variables (`Place::Var(v)`), by `=`/`<=`
//! (no force, release, procedural assign, no `Arg::Place`/aggregate/trigger use anywhere);
//! not ports with an external driver (top `input`/`inout`/`ref`), not public/forceable/
//! `proc_tri`; nets only with exactly one driver. A constant with an x/z bit is never used
//! (F with an X initial value, K with x/z).
//!
//! # Not done
//! Partial writes (`q[3] <= ...`) disqualify a variable; unpacked aggregates; per-bit facts;
//! hierarchical designs (the caller runs it on the single instance the planner flattened).
//!
//! # Verilator code read
//! `V3Const.cpp` constant folding of tied-off logic and `V3Gate.cpp` constant-driver handling
//! (a variable with a single constant driver is replaced by the constant). Departure:
//! Verilator folds only combinational constants; this also proves *sequential* ones (flops
//! that never leave their initial value), which needs the inductive argument above.

use crate::util::{op_places, place_vars, term_places};
use crate::{
    BodyInfo, Options as OptOptions, Pass, body_infos, optimize_body, pipeline, sens_pinned,
};
use carc_ir::*;
use rayon::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// `CARC_NO_XCONST=1` (generation time): constants with an X/Z bit are not used (the pre-v9-xconst rule).
fn xconst_off() -> bool {
    std::env::var_os("CARC_NO_XCONST").is_some()
}

/// `CARC_XCONST_UNSAFE=1`: keep an X-valued variable constant although a write stores something else. Exists only so the
/// reducer can show it detects the unsound rule (it must go red); never set it otherwise.
fn xconst_unsafe() -> bool {
    std::env::var_os("CARC_XCONST_UNSAFE").is_some()
}

/// `CARC_XCONST_K=1` (generation time): also derive settled (K) constants for variables that start at X/z. Off by default:
/// measured +1.1 % instructions on E902 cmark and +2.1 % on EL2 dhry with it on (F facts alone: -0.04 %, branch misses -9 %).
fn xconst_k() -> bool {
    std::env::var_os("CARC_XCONST_K").is_some()
}

/// Options.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Print a census to stderr.
    pub log: bool,
    /// Write the names of the constant variables here (`F`/`K`, value, name per line).
    pub dump: Option<std::path::PathBuf>,
}

/// What the pass found and did.
#[derive(Clone, Debug, Default)]
pub struct Report {
    /// Variables of the Definition.
    pub vars: usize,
    /// Eligible variables (structure and initial value).
    pub eligible: usize,
    /// Variables that could be proved constant when assumed (F start).
    pub f_assumed: usize,
    /// Proved constant, assumed-initial kind.
    pub f_const: usize,
    /// Proved constant, derived-comb kind.
    pub k_const: usize,
    /// Constant variables with an unknown (x/z) bit that were not used.
    pub skipped_unknown: usize,
    /// Variables of an eligible type left out: partial or unusual writes, kind, attributes.
    pub skipped_bad: usize,
    pub skipped_kind: usize,
    /// Initial value not a constant.
    pub skipped_init: usize,
    /// Not constant, but every write stores either one constant different from the initial value
    /// (a reset value) or the variable's own value: it holds its initial value until the first
    /// such write and one other constant after (census of what a "constant after reset" variant
    /// could fold; this pass does not).
    pub two_valued: usize,
    /// Writes deleted.
    pub writes_removed: usize,
    /// Reads replaced by constants.
    pub reads_substituted: usize,
    /// Processes removed (or emptied).
    pub procs_removed: usize,
    /// Bodies evaluated by the fixpoint (with repeats).
    pub body_evals: usize,
    /// Fixpoint batches.
    pub batches: usize,
    /// `(name, kind 'F'/'K', value hex)` of every constant variable.
    pub names: Vec<(String, char, String)>,
}

/// The rewritten design.
pub struct Out {
    /// The design.
    pub design: Design,
    /// What was done.
    pub report: Report,
}

type Cv = ConstBits;

fn norm(c: &Cv) -> Cv {
    let mut c = c.clone();
    c.signed = false;
    c.normalize();
    c
}

fn hex(c: &Cv) -> String {
    let mut s = String::new();
    for w in c.value.iter().rev() {
        s.push_str(&format!("{w:016x}"));
    }
    format!("{}'h{}", c.width, s.trim_start_matches('0'))
}

/// Per-body evaluation result.
#[derive(Clone, Debug, Default)]
struct BodyEval {
    /// Every whole-variable write of a candidate variable in the evaluated body: the variable
    /// and the constant written, if the written value folded to one.
    writes: Vec<WriteRec>,
    /// One block ending in `Return` with no effect besides the writes.
    straight: bool,
}

/// One write to a candidate variable found in an evaluated body.
#[derive(Clone, Debug)]
struct WriteRec {
    var: usize,
    /// The constant written, if the value folded to one.
    val: Option<Cv>,
    /// A non-blocking write with an intra-assignment delay.
    delayed: bool,
    /// A constant part select `(lsb, width)`; `None`: the whole variable.
    part: Option<(u32, u32)>,
    /// The value written is the variable's own current value (`q <= q`).
    hold: bool,
}

/// Bits `[off +: w]` of `c`.
fn slice_bits(c: &Cv, off: u32, w: u32) -> Option<Cv> {
    if w == 0 || off.checked_add(w)? > c.width {
        return None;
    }
    let mut out = Cv::zero(w);
    for i in 0..w {
        let (li, bi) = (((off + i) / 64) as usize, (off + i) % 64);
        let (lo, bo) = ((i / 64) as usize, i % 64);
        out.value[lo] |= ((c.value[li] >> bi) & 1) << bo;
        out.unknown[lo] |= ((c.unknown[li] >> bi) & 1) << bo;
    }
    Some(out)
}

#[derive(Default)]
struct Scan {
    /// Bodies writing each variable (deduplicated), and the number of write ops.
    writers: Vec<Vec<usize>>,
    nwrites: Vec<u32>,
    /// A use that disqualifies the variable.
    bad: Vec<bool>,
    /// Written by constant part selects (not a K candidate).
    partial: Vec<bool>,
    /// Bodies reading each variable (any place rooted at it).
    readers: Vec<Vec<usize>>,
    /// Edge terms watching the whole variable; any other watcher.
    watched: Vec<Vec<Edge>>,
    watched_other: Vec<bool>,
    /// Body is exactly the body of one combinational process and nothing else uses it.
    body_comb: Vec<bool>,
    /// Reads of each body (any place rooted at the variable).
    body_reads: Vec<Vec<usize>>,
    /// The body of an `always @*` (implicit sensitivity, runs only when a read changes): its
    /// reads are its sensitivity, so they are never folded away.
    body_implicit: Vec<bool>,
    /// Read by an `always @*`, directly or through the functions it calls. If a call cannot be
    /// followed every variable is.
    implicit_read: Vec<bool>,
    /// Written through `v[i]` somewhere (a place of one element of an unpacked array).
    elem_written: Vec<bool>,
}

fn is_comb_proc(p: &Process) -> bool {
    // `always @*` does not run at time 0 (only `always_comb` and continuous assigns do), so its
    // variables are not settled constants
    matches!(p.kind, ProcKind::ContAssign | ProcKind::AlwaysComb)
}

/// Only plain writes, no locals, and nothing read that the body also writes.
fn stateless(b: &Body, reads: &[usize]) -> bool {
    if !b.locals.is_empty() {
        return false;
    }
    let mut written: Vec<usize> = Vec::new();
    for blk in b.blocks.iter() {
        for &v in &blk.ops {
            match &b.values[v].op {
                Op::Write { place, .. } => place_vars(place, &mut |x| written.push(x.index())),
                op if op.has_effect() => return false,
                _ => {}
            }
        }
    }
    !reads.iter().any(|r| written.contains(r))
}

/// A placed read of storage that is not a body local: what an implicit sensitivity list is made of.
fn has_nonlocal_read(b: &Body) -> bool {
    b.blocks.iter().any(|blk| {
        blk.ops.iter().any(|v| {
            matches!(&b.values[*v].op, Op::Read(p) if !matches!(p.root(), Some(Place::Local(_))))
        })
    })
}

fn scan(def: &Definition) -> Scan {
    let nv = def.vars.len();
    let nb = def.bodies.len();
    let mut s = Scan {
        writers: vec![Vec::new(); nv],
        nwrites: vec![0; nv],
        bad: vec![false; nv],
        partial: vec![false; nv],
        readers: vec![Vec::new(); nv],
        watched: vec![Vec::new(); nv],
        watched_other: vec![false; nv],
        body_comb: vec![false; nb],
        body_reads: vec![Vec::new(); nb],
        body_implicit: vec![false; nb],
        implicit_read: vec![false; nv],
        elem_written: vec![false; nv],
    };
    // users of each body
    let mut users = vec![0u32; nb];
    for p in def.procs.iter() {
        users[p.body.index()] += 1;
    }
    for f in def.funcs.iter() {
        users[f.body.index()] += 1;
    }
    for v in def.vars.iter() {
        if let Some(b) = v.init {
            users[b.index()] += 1;
        }
    }
    fn watch_term(s: &mut Scan, users: &mut [u32], t: &EventTerm) {
        if let Some(b) = t.iff {
            users[b.index()] += 1;
        }
        match &t.place {
            Place::Var(v) => s.watched[v.index()].push(t.edge),
            p => place_vars(p, &mut |v| s.watched_other[v.index()] = true),
        }
    }
    for p in def.procs.iter() {
        if let Sensitivity::Explicit(e) = &p.sens {
            for t in &e.terms {
                watch_term(&mut s, &mut users, t);
            }
        }
    }
    let mut cond_bodies: Vec<usize> = Vec::new();
    for (bi, b) in def.bodies.iter_enumerated() {
        let mut reads: Vec<usize> = Vec::new();
        for blk in b.blocks.iter() {
            for &vid in &blk.ops {
                let op = &b.values[vid].op;
                match op {
                    Op::Read(p) => place_vars(p, &mut |v| reads.push(v.index())),
                    Op::Write { place, kind, .. } => match place {
                        Place::Var(v) => {
                            if matches!(kind, WriteKind::Blocking | WriteKind::NonBlocking { .. }) {
                                s.nwrites[v.index()] += 1;
                                if s.writers[v.index()].last() != Some(&bi.index()) {
                                    s.writers[v.index()].push(bi.index());
                                }
                            } else {
                                s.bad[v.index()] = true;
                            }
                        }
                        Place::Slice(base, lsb, _, _)
                            if matches!(**base, Place::Var(_))
                                && b.const_value(*lsb).is_some()
                                && matches!(
                                    kind,
                                    WriteKind::Blocking | WriteKind::NonBlocking { .. }
                                ) =>
                        {
                            let Place::Var(v) = **base else {
                                unreachable!()
                            };
                            s.nwrites[v.index()] += 1;
                            s.partial[v.index()] = true;
                            if s.writers[v.index()].last() != Some(&bi.index()) {
                                s.writers[v.index()].push(bi.index());
                            }
                        }
                        // one element of an unpacked array (constant-X folding of arrays, lane v9-xconst)
                        Place::Index(base, _)
                            if matches!(**base, Place::Var(_))
                                && matches!(
                                    kind,
                                    WriteKind::Blocking | WriteKind::NonBlocking { .. }
                                ) =>
                        {
                            let Place::Var(v) = **base else {
                                unreachable!()
                            };
                            s.nwrites[v.index()] += 1;
                            s.elem_written[v.index()] = true;
                            if s.writers[v.index()].last() != Some(&bi.index()) {
                                s.writers[v.index()].push(bi.index());
                            }
                        }
                        p => place_vars(p, &mut |v| s.bad[v.index()] = true),
                    },
                    _ => op_places(op, &mut |p| place_vars(p, &mut |v| s.bad[v.index()] = true)),
                }
            }
            match &blk.term {
                Terminator::Wait { event, .. } => {
                    for t in &event.terms {
                        watch_term(&mut s, &mut users, t);
                    }
                }
                Terminator::WaitCond { cond_body, .. } => {
                    users[cond_body.index()] += 1;
                    cond_bodies.push(cond_body.index());
                }
                _ => {}
            }
        }
        reads.sort_unstable();
        reads.dedup();
        for &v in &reads {
            s.readers[v].push(bi.index());
        }
        s.body_reads[bi.index()] = reads;
    }
    for cb in cond_bodies {
        for &v in &s.body_reads[cb].clone() {
            s.watched_other[v] = true;
        }
    }
    for p in def.procs.iter() {
        if is_comb_proc(p) && users[p.body.index()] == 1 {
            s.body_comb[p.body.index()] = true;
        }
    }
    // `always @*`: reads through the body and the functions it calls
    for p in def.procs.iter() {
        if p.kind != ProcKind::Always || !matches!(p.sens, Sensitivity::Implicit) {
            continue;
        }
        s.body_implicit[p.body.index()] = true;
        // A body that is a pure function of its reads (no effect but plain writes, no local
        // state, no variable both read and written) computes the same thing if it runs once
        // more, so the settle's change of a K variable it reads (an extra run in the original)
        // is unobservable: such a body does not exclude its K inputs.
        if stateless(&def.bodies[p.body], &s.body_reads[p.body.index()]) {
            continue;
        }
        let mut seen = vec![false; nb];
        let mut stack = vec![p.body.index()];
        while let Some(b) = stack.pop() {
            if std::mem::replace(&mut seen[b], true) {
                continue;
            }
            for &v in &s.body_reads[b].clone() {
                s.implicit_read[v] = true;
            }
            let body = &def.bodies[BodyId::new(b)];
            for blk in body.blocks.iter() {
                for &vid in &blk.ops {
                    match &body.values[vid].op {
                        Op::Call {
                            callee: Callee::Func(f),
                            ..
                        } => stack.push(def.funcs[*f].body.index()),
                        Op::Call { .. } => s.implicit_read.iter_mut().for_each(|x| *x = true),
                        _ => {}
                    }
                }
            }
        }
    }
    s
}

/// Replace the reads of constant variables in the placed ops of `body`; the number replaced.
fn subst_reads(body: &mut Body, types: &TypeTable, def: &Definition, val: &[Option<Cv>]) -> usize {
    subst_reads_k(body, types, def, val, false)
}

/// [`subst_reads`]; with `keep_x` the reads of constants with an X/Z bit stay reads (the rewrite only).
fn subst_reads_k(
    body: &mut Body,
    types: &TypeTable,
    def: &Definition,
    val: &[Option<Cv>],
    keep_x: bool,
) -> usize {
    let mut n = 0;
    let Body { blocks, values, .. } = body;
    for blk in blocks.iter() {
        for &v in &blk.ops {
            let vd = &mut values[v];
            if let Op::Read(Place::Index(base, _)) = &vd.op
                && let Place::Var(x) = &**base
                && let Some(c) = &val[x.index()]
                && !(keep_x && c.has_unknown())
                && elem_bits(types, def.vars[*x].ty).is_some_and(|i| i.width == c.width)
                && types.bits_info(vd.ty).is_some_and(|i| i.width == c.width)
            {
                vd.op = Op::Const(Const::Bits(c.clone()));
                n += 1;
                continue;
            }
            if let Op::Read(Place::Var(x)) = &vd.op
                && let Some(c) = &val[x.index()]
                && !(keep_x && c.has_unknown())
                && types.bits_info(vd.ty).is_some_and(|i| i.width == c.width)
                && types
                    .bits_info(def.vars[*x].ty)
                    .is_some_and(|i| i.width == c.width)
            {
                vd.op = Op::Const(Const::Bits(c.clone()));
                n += 1;
            }
        }
    }
    n
}

/// The element type of a one-dimensional unpacked array of bit vectors.
fn elem_bits(types: &TypeTable, ty: TypeId) -> Option<BitsInfo> {
    match types.get(ty) {
        Type::Unpacked { elem, .. } => types.bits_info(*elem),
        _ => None,
    }
}

fn eval_body(
    def: &Definition,
    types: &TypeTable,
    b: usize,
    info: &BodyInfo,
    passes: &[Box<dyn Pass>],
    cand: &[bool],
    val: &[Option<Cv>],
) -> BodyEval {
    let mut body = def.bodies[BodyId::new(b)].clone();
    subst_reads(&mut body, types, def, val);
    let opts = OptOptions {
        parallel: false,
        dead_storage: false,
        ..OptOptions::default()
    };
    optimize_body(&mut body, types, info, &opts, passes);
    let mut ev = BodyEval::default();
    let mut pure = true;
    for blk in body.blocks.iter() {
        for &vid in &blk.ops {
            let vd = &body.values[vid];
            match &vd.op {
                Op::Write { place, value, kind } => {
                    let (v, part, known) = match place {
                        Place::Var(v) => (*v, None, true),
                        Place::Index(base, _) => match **base {
                            Place::Var(v) if cand[v.index()] => (v, None, true),
                            _ => continue,
                        },
                        Place::Slice(base, lsb, w, _) => match **base {
                            Place::Var(v) => match body.const_value(*lsb) {
                                Some(o) if o <= u32::MAX as u64 => (v, Some((o as u32, *w)), true),
                                // not resolvable any more: counts as a write of an unknown value
                                _ => (v, None, false),
                            },
                            _ => continue,
                        },
                        _ => continue,
                    };
                    if !cand[v.index()] {
                        continue;
                    }
                    let vw = types
                        .bits_info(def.vars[v].ty)
                        .or_else(|| elem_bits(types, def.vars[v].ty))
                        .map_or(0, |i| i.width);
                    let w = part.map_or(vw, |(_, w)| w);
                    let c = match &body.values[*value].op {
                        Op::Const(Const::Bits(cb)) if known => (cb.width == w).then(|| norm(cb)),
                        _ => None,
                    };
                    let delayed = matches!(kind, WriteKind::NonBlocking { delay: Some(_) });
                    let hold = part.is_none()
                        && matches!(&body.values[*value].op, Op::Read(Place::Var(x)) if *x == v);
                    ev.writes.push(WriteRec {
                        var: v.index(),
                        val: c,
                        delayed,
                        part,
                        hold,
                    });
                }
                op => {
                    if op.has_effect() {
                        pure = false;
                    }
                }
            }
        }
    }
    ev.straight = pure
        && body.blocks.len() == 1
        && matches!(body.blocks[body.entry].term, Terminator::Return(_));
    ev
}

/// Does `edge` fire when a watched variable goes from `from` to `to`? Bit 0 decides `posedge`/`negedge` with the
/// four-state rules of LRM 9.4.2 (Table 9-2): `posedge` is 0 -> 1/x/z and x/z -> 1, `negedge` is 1 -> 0/x/z and x/z -> 0.
/// `from` may hold X or Z bits (a variable that starts at X, lane v9-xconst).
fn edge_fires(edge: Edge, from: &Cv, to: &Cv) -> bool {
    // 0, 1 or 2 (x or z)
    let st = |c: &Cv| -> u8 {
        let (v, u) = (
            c.value.first().copied().unwrap_or(0) & 1,
            c.unknown.first().copied().unwrap_or(0) & 1,
        );
        if u != 0 { 2 } else { v as u8 }
    };
    let (f, t) = (st(from), st(to));
    match edge {
        Edge::Change => from.value != to.value || from.unknown != to.unknown,
        Edge::Pos => (f == 0 && t != 0) || (f == 2 && t == 1),
        Edge::Neg => (f == 1 && t != 1) || (f == 2 && t == 0),
        Edge::Event => true,
    }
}

/// The all-z constant of a four-state net.
fn z_of(width: u32) -> Cv {
    let mut z = Cv::zero(width);
    z.value.iter_mut().for_each(|x| *x = u64::MAX);
    z.unknown.iter_mut().for_each(|x| *x = u64::MAX);
    z.normalize();
    z
}

/// A four-state `wire` with no initialiser and no write at all.
fn undriven_net(d: &Design, v: &Var, nwrites: u32, nwriters: usize) -> bool {
    nwrites == 0
        && nwriters == 0
        && v.init.is_none()
        && matches!(
            &v.kind,
            VarKind::Net {
                resolution: Resolution::Wire,
                ..
            }
        )
        && d.types.bits_info(v.ty).is_some_and(|i| i.four_state)
}

fn default_init(d: &Design, ty: TypeId, w: u32) -> Cv {
    let four = d.types.bits_info(ty).is_some_and(|i| i.four_state);
    let mut c = Cv::zero(w);
    if four && d.x_initial {
        c.unknown.iter_mut().for_each(|u| *u = u64::MAX);
        c.normalize();
    }
    c
}

/// Tarjan SCC over the K candidates; marks the members of non-trivial cycles (and self loops).
fn cyclic(n: usize, edges: &[Vec<usize>]) -> Vec<bool> {
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let mut out = vec![false; n];
    let mut next = 0usize;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut call: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on[root] = true;
        while let Some(&(v, i)) = call.last() {
            if i < edges[v].len() {
                call.last_mut().unwrap().1 += 1;
                let w = edges[v][i];
                if w == v {
                    out[v] = true;
                }
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on[w] = true;
                    call.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
            } else {
                call.pop();
                if let Some(&(p, _)) = call.last() {
                    low[p] = low[p].min(low[v]);
                }
                if low[v] == index[v] {
                    let mut members = Vec::new();
                    while let Some(w) = stack.pop() {
                        on[w] = false;
                        members.push(w);
                        if w == v {
                            break;
                        }
                    }
                    if members.len() > 1 {
                        for m in members {
                            out[m] = true;
                        }
                    }
                }
            }
        }
    }
    out
}

/// A body is empty of effects when nothing in it can be observed: no effect op, and control
/// flow only by plain jumps, branches, waits and returns.
fn effectless(b: &Body) -> bool {
    b.blocks.iter().all(|blk| {
        blk.ops.iter().all(|v| !b.values[*v].op.has_effect())
            && matches!(
                blk.term,
                Terminator::Jump(_)
                    | Terminator::Branch { .. }
                    | Terminator::Return(_)
                    | Terminator::Wait { .. }
            )
    })
}

/// Run the pass on a single-instance design. `None`: not applicable or nothing found.
pub fn run(d: &Design, opts: &Options) -> Option<Out> {
    let t0 = std::time::Instant::now();
    if d.insts.len() != 1
        || d.defs.len() != 1
        || d.tops.len() != 1
        || !d.exports.is_empty()
        || !d.inline_c.is_empty()
    {
        return None;
    }
    let did = DefId::new(0);
    let def = &d.defs[did];
    let types = &d.types;
    let nv = def.vars.len();
    let nb = def.bodies.len();
    let mut sc = scan(def);
    // The design has one instance, so a hierarchical place names one of this definition's
    // variables. A class declared in the module reaches them that way from its own bodies
    // (methods, static initialisers), and module code may too: such a variable stays as it is.
    fn hier_vars(p: &Place, f: &mut impl FnMut(VarId)) {
        match p {
            Place::Hier(_, v) => f(*v),
            Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => hier_vars(b, f),
            Place::Concat(ps) => ps.iter().for_each(|p| hier_vars(p, f)),
            _ => {}
        }
    }
    let class_bodies = d.classes.iter().flat_map(|c| c.bodies.iter());
    for b in def.bodies.iter().chain(class_bodies) {
        for blk in b.blocks.iter() {
            for &vid in &blk.ops {
                op_places(&b.values[vid].op, &mut |p| {
                    hier_vars(p, &mut |v| sc.bad[v.index()] = true)
                });
            }
            term_places(&blk.term, &mut |p| {
                hier_vars(p, &mut |v| sc.bad[v.index()] = true)
            });
        }
    }
    for b in d.classes.iter().flat_map(|c| c.bodies.iter()) {
        for blk in b.blocks.iter() {
            for &vid in &blk.ops {
                op_places(&b.values[vid].op, &mut |p| {
                    place_vars(p, &mut |v| sc.bad[v.index()] = true)
                });
            }
        }
    }
    let mut rep = Report {
        vars: nv,
        ..Report::default()
    };

    // -- structure and initial values -------------------------------------------------------
    let passes = pipeline(&OptOptions {
        dead_storage: false,
        ..OptOptions::default()
    });
    let infos = body_infos(def, Arc::from(Vec::new()), false);
    let pinned = sens_pinned(def);
    let mut init: Vec<Option<Cv>> = vec![None; nv];
    let mut cand = vec![false; nv];
    let mut arr = vec![false; nv];
    let mut kind_hist: std::collections::BTreeMap<(String, usize), usize> = Default::default();
    for (vid, v) in def.vars.iter_enumerated() {
        let i = vid.index();
        let Some(bi) = types.bits_info(v.ty) else {
            // A one-dimensional unpacked array of four-state elements that starts at X (LRM 6.8) and is only ever
            // written X is constant X. Only all-X: an out-of-range read of a four-state array is X (LRM 7.4.6),
            // which equals the constant only then.
            if !xconst_off()
                && d.x_initial
                && let Some(eb) = elem_bits(types, v.ty)
                && eb.four_state
                && matches!(v.kind, VarKind::Variable { .. })
                && v.init.is_none()
                && !sc.bad[i]
                && !(v.attrs.public || v.attrs.public_rd || v.attrs.forceable || v.attrs.proc_tri)
            {
                let mut c = Cv::zero(eb.width);
                c.unknown.iter_mut().for_each(|x| *x = u64::MAX);
                c.normalize();
                init[i] = Some(c);
                cand[i] = true;
                arr[i] = true;
                rep.eligible += 1;
            }
            continue;
        };
        if sc.elem_written[i] {
            // a bit or element select write of a packed vector: not handled
            rep.skipped_bad += 1;
            continue;
        }
        let kind_ok = match &v.kind {
            VarKind::Param { .. } => false,
            VarKind::Port { dir } => *dir == PortDir::Output && sc.nwrites[i] == 1,
            VarKind::Net { resolution, .. } => {
                *resolution == Resolution::Wire
                    && ((sc.nwrites[i] == 1 && sc.writers[i].len() == 1)
                        // a net nothing drives is z for the whole run (LRM 6.6)
                        || (undriven_net(d, v, sc.nwrites[i], sc.writers[i].len()) && !xconst_off()))
            }
            VarKind::Variable { .. } => true,
        };
        if !kind_ok {
            if opts.log {
                let k = match &v.kind {
                    VarKind::Port { dir } => format!("port {dir:?}"),
                    VarKind::Net { resolution, .. } => format!("net {resolution:?}"),
                    VarKind::Param { .. } => "param".into(),
                    VarKind::Variable { .. } => "var".into(),
                };
                *kind_hist
                    .entry((k, sc.nwrites[i].min(3) as usize))
                    .or_insert(0usize) += 1;
            }
            rep.skipped_kind += 1;
            continue;
        }
        if sc.bad[i] {
            rep.skipped_bad += 1;
            continue;
        }
        if v.attrs.public || v.attrs.public_rd || v.attrs.forceable || v.attrs.proc_tri {
            continue;
        }
        let c = match v.init {
            // a four-state net starts at z (the interpreter's cell), driven or not (LRM 6.6)
            None if matches!(
                v.kind,
                VarKind::Net {
                    resolution: Resolution::Wire,
                    ..
                }
            ) && bi.four_state =>
            {
                let mut z = Cv::zero(bi.width);
                z.value.iter_mut().for_each(|x| *x = u64::MAX);
                z.unknown.iter_mut().for_each(|x| *x = u64::MAX);
                z.normalize();
                Some(z)
            }
            None => Some(default_init(d, v.ty, bi.width)),
            Some(b) => {
                let mut body = def.bodies[b].clone();
                let o = OptOptions {
                    parallel: false,
                    dead_storage: false,
                    ..OptOptions::default()
                };
                optimize_body(&mut body, types, &infos[b.index()], &o, &passes);
                match &body.blocks[body.entry].term {
                    Terminator::Return(Some(r)) => match &body.values[*r].op {
                        Op::Const(Const::Bits(cb)) if cb.width == bi.width => Some(norm(cb)),
                        _ => None,
                    },
                    _ => None,
                }
            }
        };
        if c.is_none() {
            rep.skipped_init += 1;
        }
        // Lane v9-t0e (LRM 6.6, 4.9.1): `wire w = 1'b0;` is a continuous assignment, the net is z until the time-0 settle, and an edge
        // control armed on it sees z -> 0 (Table 9-2) once. Folding the net to its initial value would drop that edge.
        if let Some(k) = &c
            && v.init.is_some()
            && matches!(
                v.kind,
                VarKind::Net {
                    resolution: Resolution::Wire,
                    ..
                }
            )
            && bi.four_state
            && d.x_initial
            && !k.has_unknown()
            && !carc_interp::t0const::disabled()
            && sc.watched[i]
                .iter()
                .any(|e| matches!(e, Edge::Pos | Edge::Neg) && edge_fires(*e, &z_of(bi.width), k))
        {
            continue;
        }
        if let Some(c) = c {
            if c.has_unknown() {
                rep.skipped_unknown += 1;
                // Constant-X folding (lane v9-xconst): a variable that starts at X (LRM 6.8, Table 6-7)
                // and is only ever written X is the constant X; F facts only (the settle of a K fact
                // to an X/Z value could fire an edge or change event, see `edge_fires`).
                if xconst_off() {
                    continue;
                }
            }
            init[i] = Some(c);
            cand[i] = true;
            rep.eligible += 1;
        }
    }
    if opts.log {
        eprintln!("carc-seqconst: kind-skipped (kind, writes capped at 3): {kind_hist:?}");
    }
    rep.f_assumed = rep.eligible;
    // K eligibility: every writer is the body of a comb process; no cycles among them
    let mut k_elig: Vec<bool> = (0..nv)
        .map(|i| {
            cand[i]
                && !arr[i]
                && !sc.writers[i].is_empty()
                && sc.writers[i].iter().all(|&b| sc.body_comb[b])
                && !sc.partial[i]
                && !sc.watched_other[i]
                && !sc.implicit_read[i]
        })
        .collect();
    {
        let ids: Vec<usize> = (0..nv).filter(|&i| k_elig[i]).collect();
        let pos: HashMap<usize, usize> = ids.iter().enumerate().map(|(n, &v)| (v, n)).collect();
        let mut edges: Vec<Vec<usize>> = vec![Vec::new(); ids.len()];
        for (n, &v) in ids.iter().enumerate() {
            for &b in &sc.writers[v] {
                for r in &sc.body_reads[b] {
                    if let Some(&m) = pos.get(r) {
                        edges[m].push(n);
                    }
                }
            }
        }
        let cy = cyclic(ids.len(), &edges);
        for (n, &v) in ids.iter().enumerate() {
            if cy[n] {
                k_elig[v] = false;
            }
        }
    }
    if rep.eligible == 0 {
        return None;
    }
    // bodies that write a candidate
    let mut writer_body = vec![false; nb];
    for (i, c) in cand.iter().enumerate() {
        if *c {
            for &b in &sc.writers[i] {
                writer_body[b] = true;
            }
        }
    }

    // -- fixpoint -----------------------------------------------------------------------------
    let mut val: Vec<Option<Cv>> = (0..nv).map(|i| init[i].clone()).collect();
    let mut f_alive: Vec<bool> = cand.clone();
    let mut contrib: Vec<Option<BodyEval>> = vec![None; nb];
    let mut queue: Vec<usize> = (0..nb).filter(|&b| writer_body[b]).collect();
    let mut verified = false;
    let mut guard = 0;
    loop {
        guard += 1;
        if guard > 100_000 {
            return None;
        }
        rep.batches += 1;
        rep.body_evals += queue.len();
        let snapshot = &val;
        let results: Vec<(usize, BodyEval)> = queue
            .par_iter()
            .map(|&b| {
                (
                    b,
                    eval_body(def, types, b, &infos[b], &passes, &cand, snapshot),
                )
            })
            .collect();
        let mut touched: Vec<usize> = Vec::new();
        for (b, ev) in results {
            for w in &ev.writes {
                touched.push(w.var);
            }
            if let Some(old) = &contrib[b] {
                for w in &old.writes {
                    touched.push(w.var);
                }
            }
            contrib[b] = Some(ev);
        }
        touched.sort_unstable();
        touched.dedup();
        let mut changed: Vec<usize> = Vec::new();
        for &v in &touched {
            let ini = init[v].as_ref().unwrap();
            let mut all_init = true;
            let mut kc: Option<Cv> = None;
            let mut k_ok =
                k_elig[v] && !sc.writers[v].is_empty() && !(ini.has_unknown() && !xconst_k());
            for &b in &sc.writers[v] {
                let ev = contrib[b]
                    .as_ref()
                    .expect("every writer body was evaluated");
                if !ev.straight {
                    k_ok = false;
                }
                for w in &ev.writes {
                    if w.var != v {
                        continue;
                    }
                    if w.delayed || w.part.is_some() {
                        k_ok = false;
                    }
                    match &w.val {
                        Some(c) => {
                            let want = match w.part {
                                None => Some(ini.clone()),
                                Some((o, n)) => slice_bits(ini, o, n),
                            };
                            if want.as_ref() != Some(c) {
                                all_init = false;
                            }
                            match &kc {
                                None => kc = Some(c.clone()),
                                Some(o) if o == c => {}
                                Some(_) => k_ok = false,
                            }
                        }
                        None => {
                            all_init = false;
                            k_ok = false;
                        }
                    }
                }
            }
            if !all_init && !(ini.has_unknown() && xconst_unsafe()) {
                f_alive[v] = false;
            }
            let mut newv: Option<Cv> = None;
            if f_alive[v] {
                newv = Some(ini.clone());
            } else if k_ok && let Some(c) = &kc {
                let fires = sc.watched[v].iter().any(|e| edge_fires(*e, ini, c));
                if !c.has_unknown() && !fires {
                    newv = Some(c.clone());
                }
            }
            if newv != val[v] {
                val[v] = newv;
                changed.push(v);
            }
        }
        if changed.is_empty() {
            if verified {
                break;
            }
            // quiescent: check every body again under the final facts
            verified = true;
            queue = (0..nb).filter(|&b| writer_body[b]).collect();
            continue;
        }
        verified = false;
        let mut next: Vec<usize> = Vec::new();
        for &v in &changed {
            for &b in &sc.readers[v] {
                if writer_body[b] {
                    next.push(b);
                }
            }
        }
        next.sort_unstable();
        next.dedup();
        queue = next;
    }

    if let Some(pat) = std::env::var_os("CARC_SEQCONST_WHY") {
        let pat = pat.to_string_lossy().to_string();
        let mut shown = 0;
        for v in 0..nv {
            let name = def.vars[VarId::new(v)].name.as_str();
            if !cand[v] || val[v].is_some() || !name.contains(&pat) || shown >= 40 {
                continue;
            }
            shown += 1;
            let mut why = Vec::new();
            for &b in &sc.writers[v] {
                for w in contrib[b]
                    .as_ref()
                    .into_iter()
                    .flat_map(|e| e.writes.iter())
                {
                    if w.var == v {
                        why.push(format!(
                            "body{b}:{}{}",
                            match &w.val {
                                Some(c) => hex(c),
                                None => "non-const".to_string(),
                            },
                            if w.hold { " hold" } else { "" }
                        ));
                    }
                }
            }
            if shown <= 2 && std::env::var_os("CARC_SEQCONST_WHY_BODY").is_some() {
                for &b in &sc.writers[v] {
                    let mut body = def.bodies[BodyId::new(b)].clone();
                    subst_reads(&mut body, types, def, &val);
                    let o = OptOptions {
                        parallel: false,
                        dead_storage: false,
                        ..OptOptions::default()
                    };
                    optimize_body(&mut body, types, &infos[b], &o, &passes);
                    for (bi, blk) in body.blocks.iter_enumerated() {
                        for &vid in &blk.ops {
                            let op = &body.values[vid].op;
                            let txt = match op {
                                Op::Read(Place::Var(x)) => format!(
                                    "Read {} (const {})",
                                    def.vars[*x].name.as_str(),
                                    val[x.index()].is_some()
                                ),
                                o => format!("{o:?}"),
                            };
                            eprintln!(
                                "carc-seqconst-body b{b} blk{} v{}: {}",
                                bi.index(),
                                vid.index(),
                                &txt[..txt.len().min(200)]
                            );
                        }
                        eprintln!(
                            "carc-seqconst-body b{b} blk{} term {:?}",
                            bi.index(),
                            blk.term
                        );
                    }
                }
            }
            eprintln!(
                "carc-seqconst-why: {name} init {} writers {}: {}",
                init[v].as_ref().map_or(String::new(), hex),
                sc.writers[v].len(),
                why.join(", ")
            );
        }
    }
    // -- result ---------------------------------------------------------------------------------
    let mut consts: Vec<(usize, char)> = Vec::new();
    for i in 0..nv {
        if val[i].is_some() {
            let kind = if f_alive[i] { 'F' } else { 'K' };
            consts.push((i, kind));
            if kind == 'F' {
                rep.f_const += 1;
            } else {
                rep.k_const += 1;
            }
            rep.names.push((
                def.vars[VarId::new(i)].name.as_str().to_string(),
                kind,
                hex(val[i].as_ref().unwrap()),
            ));
        }
    }
    for v in 0..nv {
        if !cand[v] || val[v].is_some() || sc.writers[v].is_empty() {
            continue;
        }
        let mut consts: Vec<&Cv> = Vec::new();
        let mut ok = true;
        for &b in &sc.writers[v] {
            for w in contrib[b]
                .as_ref()
                .into_iter()
                .flat_map(|e| e.writes.iter())
            {
                if w.var != v {
                    continue;
                }
                match &w.val {
                    Some(c) if w.part.is_none() => {
                        if !consts.contains(&c) {
                            consts.push(c)
                        }
                    }
                    None if w.hold => {}
                    _ => ok = false,
                }
            }
        }
        if ok && consts.len() == 1 && Some(consts[0]) != init[v].as_ref() {
            rep.two_valued += 1;
        }
    }
    if let Some(path) = &opts.dump {
        let mut s = String::new();
        for (n, k, v) in &rep.names {
            s.push_str(&format!("{k} {v} {n}\n"));
        }
        let _ = std::fs::write(path, s);
    }
    if opts.log {
        eprintln!(
            "carc-seqconst: vars {}, eligible {} (left out: partial/other writes {}, kind {}, init {}, x/z {}), proved constant {} (F {}, K {}), reset-valued but not constant {}, {} body evals in {} batches, {:.2} s",
            rep.vars,
            rep.eligible,
            rep.skipped_bad,
            rep.skipped_kind,
            rep.skipped_init,
            rep.skipped_unknown,
            consts.len(),
            rep.f_const,
            rep.k_const,
            rep.two_valued,
            rep.body_evals,
            rep.batches,
            t0.elapsed().as_secs_f64()
        );
    }
    if consts.is_empty() {
        return None;
    }

    // -- rewrite --------------------------------------------------------------------------------
    let keep_x = std::env::var_os("CARC_XCONST_KEEP_READS").is_some();
    let mut d2 = d.clone();
    let is_const: Vec<bool> = (0..nv).map(|i| val[i].is_some()).collect();
    let mut removed_writes = 0usize;
    let mut subst = 0usize;
    let mut touched_body = vec![false; nb];
    {
        let Design { types, defs, .. } = &mut d2;
        let types: &TypeTable = types;
        let def2 = &mut defs[did];
        let results: Vec<(usize, usize, bool)> = def2
            .bodies
            .as_mut_slice()
            .par_iter_mut()
            .enumerate()
            .map(|(bi, body)| {
                let mut rm = 0usize;
                for blk in body.blocks.iter_mut() {
                    let values = &body.values;
                    let before = blk.ops.len();
                    blk.ops.retain(|&v| {
                        !matches!(&values[v].op,
                            Op::Write { place: Place::Var(x), .. } if is_const[x.index()])
                            && !matches!(&values[v].op,
                            Op::Write { place: Place::Index(base, _), .. }
                                if matches!(**base, Place::Var(x) if is_const[x.index()]))
                            && !matches!(&values[v].op,
                            Op::Write { place: Place::Slice(base, ..), .. }
                                if matches!(**base, Place::Var(x) if is_const[x.index()]))
                    });
                    rm += before - blk.ops.len();
                }
                let n = if sc.body_implicit[bi] {
                    // an `always @*` keeps a non-empty event list: with every read folded away
                    // it would never run (LRM 9.4.2.2), where it ran at time 0
                    let mut k = 0;
                    if !pinned[bi] {
                        let mut trial = body.clone();
                        let n = subst_reads_k(&mut trial, types, def, &val, keep_x);
                        if n > 0 {
                            let o = OptOptions {
                                parallel: false,
                                dead_storage: false,
                                ..OptOptions::default()
                            };
                            optimize_body(&mut trial, types, &infos[bi], &o, &passes);
                            if has_nonlocal_read(&trial) {
                                *body = trial;
                                k = n;
                            }
                        }
                    }
                    k
                } else {
                    subst_reads_k(body, types, def, &val, keep_x)
                };
                let changed = rm > 0 || n > 0;
                if changed && !pinned[bi] {
                    let o = OptOptions {
                        parallel: false,
                        dead_storage: false,
                        ..OptOptions::default()
                    };
                    optimize_body(body, types, &infos[bi], &o, &passes);
                }
                (rm, n, changed)
            })
            .collect();
        for (bi, (rm, n, ch)) in results.into_iter().enumerate() {
            removed_writes += rm;
            subst += n;
            touched_body[bi] = ch && rm > 0;
        }
    }
    rep.writes_removed = removed_writes;
    rep.reads_substituted = subst;
    // the constant variables: K values that differ from the initial one become the initialiser
    for &(i, kind) in &consts {
        let vid = VarId::new(i);
        let c = val[i].clone().unwrap();
        let def2 = &mut d2.defs[did];
        if kind == 'K' {
            let ty = def2.vars[vid].ty;
            let body = const_body(ty, c);
            match def2.vars[vid].init {
                Some(b) => def2.bodies[b] = body,
                None => {
                    let b = def2.bodies.push(body);
                    def2.vars[vid].init = Some(b);
                }
            }
        }
        // a net with no driver left is plain storage now
        if matches!(def2.vars[vid].kind, VarKind::Net { .. }) {
            def2.vars[vid].kind = VarKind::Variable {
                lifetime: Lifetime::Static,
            };
        }
    }
    // processes that only wrote constants
    let nprocs = d2.defs[did].procs.len();
    let mut removed = vec![false; nprocs];
    {
        let def2 = &d2.defs[did];
        for (pid, p) in def2.procs.iter_enumerated() {
            if touched_body[p.body.index()] && effectless(&def2.bodies[p.body]) {
                removed[pid.index()] = true;
            }
        }
    }
    let has_proc_target = d2.defs[did].bodies.iter().any(|b| {
        b.blocks.iter().any(|blk| {
            matches!(&blk.term, Terminator::Disable(Target::Process(_)))
                || blk
                    .ops
                    .iter()
                    .any(|v| matches!(&b.values[*v].op, Op::Disable(Target::Process(_))))
        })
    });
    let def2 = &mut d2.defs[did];
    if has_proc_target {
        for (i, r) in removed.iter().enumerate() {
            if *r {
                let b = def2.procs[ProcId::new(i)].body;
                let blk = def2.bodies[b].entry;
                def2.bodies[b].blocks[blk].ops.clear();
            }
        }
    } else {
        let mut newprocs: IndexVec<ProcId, Process> = IndexVec::new();
        let mut newid: Vec<Option<ProcId>> = vec![None; nprocs];
        let mut kept: Vec<usize> = Vec::new();
        for (pid, p) in def2.procs.iter_enumerated() {
            if removed[pid.index()] {
                continue;
            }
            newid[pid.index()] = Some(newprocs.push(p.clone()));
            kept.push(pid.index());
        }
        def2.procs = newprocs;
        d2.remap_static_rng(did, &kept);
        let def2 = &mut d2.defs[did];
        def2.drives = def2
            .drives
            .iter()
            .filter_map(|(p, s)| newid[p.index()].map(|n| (n, *s)))
            .collect();
    }
    rep.procs_removed = removed.iter().filter(|r| **r).count();
    if opts.log {
        eprintln!(
            "carc-seqconst: {} writes removed, {} reads replaced, {} processes removed, {:.2} s in all",
            rep.writes_removed,
            rep.reads_substituted,
            rep.procs_removed,
            t0.elapsed().as_secs_f64()
        );
    }
    Some(Out {
        design: d2,
        report: rep,
    })
}

/// A body returning the constant `c` of type `ty`.
fn const_body(ty: TypeId, c: Cv) -> Body {
    let mut values: IndexVec<ValueId, ValueDef> = IndexVec::new();
    let v = values.push(ValueDef {
        ty,
        op: Op::Const(Const::Bits(c)),
        loc: SrcLoc::NONE,
    });
    let mut blocks: IndexVec<BlockId, Block> = IndexVec::new();
    let entry = blocks.push(Block {
        ops: vec![v],
        term: Terminator::Return(Some(v)),
        term_loc: SrcLoc::NONE,
    });
    Body {
        blocks,
        values,
        locals: IndexVec::new(),
        entry,
        params: Vec::new(),
        time_unit: None,
        no_time0: false,
    }
}
