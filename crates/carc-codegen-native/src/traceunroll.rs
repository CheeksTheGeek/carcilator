// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Full unrolling of constant-control loops in clocked / event-driven process bodies (lane
//! `v8-nvdla4`).
//!
//! NVDLA's `NV_DW02_tree` (a carry-save adder tree, 3 700 instances in the CMAC arrays) is written
//! as nested `for` / `while` loops over module-scope `integer`s whose bounds, strides and even the
//! row count of each carry-save level (`num_in = num_in - num_in/3`) are constants of the
//! instance. Run as written the loop counters live in the state struct, every array access is a
//! checked index, and each level divides and takes remainders of signed 64-bit values: about 2 000
//! instructions per evaluation after the bit loops are folded (`bitfold.rs`), 8 000 before. Verilator
//! unrolls them (`V3Unroll`) and constant-folds the result (`V3Const`, the dataflow pass); its
//! generated code for the same tree is a few dozen word operations.
//!
//! This pass does the same for any process body whose control flow is decided by constants
//! computed in the body itself. It is a partial evaluation of one run of the body: it follows the
//! control-flow graph from the entry, keeps a value for every scalar variable / local that the
//! body has written with a constant, evaluates every pure op whose operands are constants (with
//! `carc_interp::pure::eval_pure_op`, the interpreter's own evaluator, like `carc-opt`'s fold),
//! decides every branch from its constant condition, and copies the ops that are not constants
//! into one straight-line block. The executed path is exactly the path the interpreter takes, so
//! nothing changes in what the body reads or writes: every write is kept (a write that is
//! overwritten before anything reads it is dropped), every read of storage the body did not write
//! itself is kept, reads of a scalar the body wrote with a constant become that constant.
//!
//! What stops it (the body is left as written): a branch or switch whose condition is not a
//! constant, any op other than plain reads, writes and pure arithmetic (calls, system tasks,
//! triggers, aggregates), a suspending terminator, more than `Config::stmts` executed ops, a
//! result longer than `Config::max_ops`. Only `always @(events)` bodies are touched (an implicit
//! sensitivity list is computed from the reads of the body, which this pass changes).
//!
//! `CARC_NO_TRACEUNROLL=1` (generation time) disables it.

use carc_interp::{Value, coerce, from_const};
use carc_ir::{
    Arg, Block, BlockId, Body, Const, Design, Idx, LocalId, Op, Place, ProcKind, Sensitivity,
    Terminator, Type, TypeId, TypeTable, ValueDef, ValueId, VarId, WriteKind,
};
use std::collections::{HashMap, HashSet};

/// Limits of the pass.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Most ops executed while following the control flow (Verilator's `--unroll-stmts`).
    pub stmts: u64,
    /// Longest straight-line body that replaces a loop.
    pub max_ops: usize,
    /// Off with `CARC_NO_TRACEUNROLL=1`.
    pub on: bool,
    /// Forward the constant-index element stores of an unpacked array to the later loads of the same element in the unrolled body
    /// (off with `CARC_NO_UNROLL_ELEM=1`).
    pub elem_fwd: bool,
    /// Drop the stores to array elements nothing reads (off with `CARC_NO_UNROLL_DEADELEM=1`; needs `elem_fwd`).
    pub drop_dead_elems: bool,
    /// Variables are observable from outside the model (trace, VPI, a C++ main): no store is dropped.
    pub observable: bool,
    /// Unroll `always_comb` bodies of a two-state design too (off with `CARC_NO_UNROLL_COMB2S=1`).
    pub comb_two_state: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            stmts: 30000,
            max_ops: std::env::var("CARC_UNROLL_MAXOPS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(8000),
            on: std::env::var_os("CARC_NO_TRACEUNROLL").is_none(),
            elem_fwd: std::env::var_os("CARC_NO_UNROLL_ELEM").is_none(),
            drop_dead_elems: std::env::var_os("CARC_NO_UNROLL_DEADELEM").is_none(),
            observable: false,
            comb_two_state: std::env::var_os("CARC_NO_UNROLL_COMB2S").is_none(),
        }
    }
}

/// Unroll the loops of every eligible process body of `d`; returns the number of bodies rewritten.
pub fn unroll_const_loops(d: &mut Design, cfg: &Config) -> usize {
    if !cfg.on {
        return 0;
    }
    // `always_comb` bodies with constant-control loops too, in a four-state design (`CARC_NO_UNROLL_COMB=1` keeps them rolled): the
    // four-state body of a rolled loop selects and stores at run-time positions (generic limb code per iteration), where the
    // unrolled one has constant positions. A two-state design too (lane v10-eh1two; `CARC_NO_UNROLL_COMB2S=1` keeps its loops
    // rolled): LLVM leaves a 31-iteration loop over a 992-bit table (VeeR's `dec_gpr_ctl`) as a loop of `w_sel` calls on the state
    let comb_env = std::env::var_os("CARC_NO_UNROLL_COMB").is_none();
    // arrays that a hierarchical reference may name (by variable index, any definition: conservative)
    let hier_vars = if cfg.elem_fwd && cfg.drop_dead_elems && !cfg.observable {
        hier_referenced_vars(d)
    } else {
        HashSet::new()
    };
    let drop_ok = cfg.elem_fwd && cfg.drop_dead_elems && !cfg.observable;
    let Design { types, defs, .. } = d;
    let mut n = 0;
    for (di, def) in defs.iter_mut().enumerate() {
        let mut rewritten: Vec<carc_ir::BodyId> = Vec::new();
        let comb = comb_env && (def.four_state || cfg.comb_two_state);
        let var_ty: Vec<TypeId> = def.vars.iter().map(|v| v.ty).collect();
        // a variable of this module that no port connection can alias and nothing outside the model drives or observes
        let plain: Vec<bool> = def
            .vars
            .iter()
            .map(|v| {
                matches!(v.kind, carc_ir::VarKind::Variable { .. })
                    && !v.attrs.public
                    && !v.attrs.proc_tri
            })
            .collect();
        // bodies of `always @(events)` processes whose event list does not index with body values
        let mut cand: Vec<carc_ir::BodyId> = Vec::new();
        let mut users: HashMap<carc_ir::BodyId, usize> = HashMap::new();
        for p in def.procs.iter() {
            *users.entry(p.body).or_default() += 1;
            if comb && p.kind == ProcKind::AlwaysComb && matches!(p.sens, Sensitivity::Implicit) {
                cand.push(p.body);
                continue;
            }
            let Sensitivity::Explicit(e) = &p.sens else {
                continue;
            };
            if !matches!(p.kind, ProcKind::Always | ProcKind::AlwaysFF) {
                continue;
            }
            let mut idx = false;
            for t in &e.terms {
                t.place.values(&mut |_| idx = true);
                if t.iff.is_some() {
                    idx = true;
                }
            }
            if !idx {
                cand.push(p.body);
            }
        }
        // a body that anything else refers to (function, initializer, condition) is left alone
        let mut other: HashSet<carc_ir::BodyId> = HashSet::new();
        for f in def.funcs.iter() {
            other.insert(f.body);
        }
        for v in def.vars.iter() {
            if let Some(b) = v.init {
                other.insert(b);
            }
        }
        for body in def.bodies.iter() {
            for blk in body.blocks.iter() {
                match &blk.term {
                    Terminator::WaitCond { cond_body, .. } => {
                        other.insert(*cond_body);
                    }
                    Terminator::Wait { event, .. } => {
                        for t in &event.terms {
                            if let Some(b) = t.iff {
                                other.insert(b);
                            }
                        }
                    }
                    _ => {}
                }
            }
            for vd in body.values.iter() {
                if let Op::Agg { with: Some(b), .. } = &vd.op {
                    other.insert(*b);
                }
            }
        }
        for b in cand {
            if other.contains(&b) || users.get(&b) != Some(&1) {
                continue;
            }
            let body = &def.bodies[b];
            if !has_cycle(body) {
                continue;
            }
            if let Some(nb) = unroll_body(types, &var_ty, &plain, body, cfg) {
                def.bodies[b] = nb;
                rewritten.push(b);
                n += 1;
            }
        }
        if drop_ok && !rewritten.is_empty() {
            drop_dead_element_stores(types, def, di, &hier_vars, &rewritten);
        }
    }
    n
}

/// Every place an op names (reads, writes, addresses of arguments and targets).
fn op_places(op: &Op, f: &mut impl FnMut(&Place, bool)) {
    // the flag is true for a plain `Read` / `Write`, whose use of the place the caller classifies exactly
    let args = |a: &[Arg], f: &mut dyn FnMut(&Place, bool)| {
        for x in a {
            if let Arg::Place(p) = x {
                f(p, false);
            }
        }
    };
    match op {
        Op::Read(p) | Op::Write { place: p, .. } => f(p, true),
        Op::Agg { target, .. } => f(target, false),
        Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => f(p, false),
        Op::Call { args: a, .. } | Op::SysCall(_, a) | Op::DpiCall { args: a, .. } => {
            args(a, &mut |p, x| f(p, x))
        }
        _ => {}
    }
}

fn place_roots<'a>(p: &'a Place, out: &mut Vec<&'a Place>) {
    match p {
        Place::Concat(ps) => ps.iter().for_each(|q| place_roots(q, out)),
        _ => {
            if let Some(r) = p.root() {
                out.push(r);
            }
        }
    }
}

/// The instance a hierarchical path names, from instance `at`.
fn resolve_hier(d: &Design, at: carc_ir::InstId, p: &carc_ir::HierPath) -> Option<carc_ir::InstId> {
    let mut cur = match p.root {
        carc_ir::HierRoot::Up(n) => {
            let mut c = at;
            for _ in 0..n {
                c = d.insts[c].parent?;
            }
            c
        }
        carc_ir::HierRoot::Top(k) => *d.tops.get(k as usize)?,
    };
    for &s in &p.steps {
        cur = *d.insts[cur].children.get(s as usize)?;
    }
    Some(cur)
}

/// `(definition index, variable index)` of every variable that some hierarchical place of the design names: each hierarchical place of
/// a body is resolved from every instance of the definition that owns the body (a hierarchical name in one module must not keep
/// the arrays of every other module that happens to have a variable with the same index), and an inout/ref port binding names its
/// target.
fn hier_referenced_vars(d: &Design) -> HashSet<(usize, usize)> {
    let mut out = HashSet::new();
    let mut by_def: Vec<Vec<(carc_ir::HierPath, VarId)>> = vec![Vec::new(); d.defs.len()];
    for (di, def) in d.defs.iter_enumerated() {
        let mut note = |p: &Place| {
            let mut roots = Vec::new();
            place_roots(p, &mut roots);
            for r in roots {
                if let Place::Hier(path, v) = r {
                    by_def[di.index()].push((path.clone(), *v));
                }
            }
        };
        for body in def.bodies.iter() {
            for blk in body.blocks.iter() {
                for &v in &blk.ops {
                    op_places(&body.values[v].op, &mut |p, _| note(p));
                }
                if let Terminator::Wait { event, .. } = &blk.term {
                    event.terms.iter().for_each(|t| note(&t.place));
                }
            }
        }
        for p in def.procs.iter() {
            if let Sensitivity::Explicit(e) = &p.sens {
                e.terms.iter().for_each(|t| note(&t.place));
            }
        }
        by_def[di.index()]
            .sort_by(|a, b| (a.1.index(), &a.0.steps).cmp(&(b.1.index(), &b.0.steps)));
        by_def[di.index()].dedup();
    }
    for (ii, inst) in d.insts.iter_enumerated() {
        for (path, v) in &by_def[inst.def.index()] {
            if let Some(t) = resolve_hier(d, ii, path) {
                out.insert((d.insts[t].def.index(), v.index()));
            }
        }
        for pb in inst.ports.iter() {
            if let carc_ir::PortBinding::Alias { target, .. } = pb
                && let Some(t) = resolve_hier(d, ii, &target.path)
            {
                out.insert((d.insts[t].def.index(), target.var.index()));
            }
        }
    }
    out
}

/// The element `(array, position)` that the place names when it is one whole element at a constant in-range index of a one-dimensional
/// unpacked array of vectors.
fn static_elem(
    types: &TypeTable,
    def: &carc_ir::Definition,
    body: &Body,
    p: &Place,
) -> Option<(VarId, u32)> {
    let Place::Index(b, i) = p else {
        return None;
    };
    let Place::Var(v) = &**b else {
        return None;
    };
    let Type::Unpacked { elem, range } = types.get(def.vars[*v].ty) else {
        return None;
    };
    types.bits_info(*elem)?;
    if range.left < 0 || range.right < 0 {
        return None;
    }
    let c = body.const_value(*i)?;
    let pos = range.position(i64::try_from(c).ok()?)?;
    Some((*v, pos))
}

/// Drop the stores of the rewritten bodies to array elements that nothing in the definition reads (`CARC_NO_UNROLL_DEADELEM=1` keeps
/// them). An array qualifies when it is a plain variable (not public, forceable, driven by procedures as a net), no hierarchical place
/// of the design names it, and every use of it in every body of the definition is a whole-element access at a constant index, or a
/// whole-element store; an element qualifies when none of those accesses is a read of it. The values the dropped stores fed, and
/// the reads feeding them, go with them: reads of elements the body never stored to (the `temp_array[6]` of NVDLA's carry-save
/// tree, X for the whole run) no longer keep the unit off its fast body.
fn drop_dead_element_stores(
    types: &mut TypeTable,
    def: &mut carc_ir::Definition,
    def_index: usize,
    hier_vars: &HashSet<(usize, usize)>,
    rewritten: &[carc_ir::BodyId],
) {
    let nv = def.vars.len();
    let mut cand: Vec<bool> = def
        .vars
        .iter()
        .enumerate()
        .map(|(i, v)| {
            matches!(v.kind, carc_ir::VarKind::Variable { .. })
                && !v.attrs.public
                && !v.attrs.public_rd
                && !v.attrs.forceable
                && !v.attrs.proc_tri
                && !hier_vars.contains(&(def_index, i))
                && matches!(types.get(v.ty), Type::Unpacked { .. })
        })
        .collect();
    // a variable used in a way this pass does not classify (whole-array access, indexed access, partial element access, an event
    // term or argument place) keeps every element
    let mut read: Vec<HashSet<u32>> = vec![HashSet::new(); nv];
    let esc_places = |p: &Place, cand: &mut Vec<bool>| {
        let mut roots = Vec::new();
        place_roots(p, &mut roots);
        for r in roots {
            if let Place::Var(v) = r {
                cand[v.index()] = false;
            }
        }
    };
    for body in def.bodies.iter() {
        for blk in body.blocks.iter() {
            for &v in &blk.ops {
                let vd = &body.values[v];
                match &vd.op {
                    Op::Read(p) => match static_elem(types, def, body, p) {
                        Some((a, pos)) => {
                            read[a.index()].insert(pos);
                        }
                        None => esc_places(p, &mut cand),
                    },
                    Op::Write {
                        place,
                        kind: WriteKind::Blocking,
                        ..
                    } if static_elem(types, def, body, place).is_some() => {}
                    op => op_places(op, &mut |p, _| esc_places(p, &mut cand)),
                }
            }
            if let Terminator::Wait { event, .. } = &blk.term {
                event
                    .terms
                    .iter()
                    .for_each(|t| esc_places(&t.place, &mut cand));
            }
        }
    }
    for p in def.procs.iter() {
        if let Sensitivity::Explicit(e) = &p.sens {
            e.terms.iter().for_each(|t| esc_places(&t.place, &mut cand));
        }
    }
    if !cand.iter().any(|c| *c) {
        return;
    }
    // reads that only fed a dropped store go away with it, which can free the stores to the elements they read: repeat
    for _ in 0..8 {
        let mut changed = false;
        for &b in rewritten {
            let body = &def.bodies[b];
            let mut drop_ops: HashSet<ValueId> = HashSet::new();
            for blk in body.blocks.iter() {
                for &v in &blk.ops {
                    if let Op::Write {
                        place,
                        kind: WriteKind::Blocking,
                        ..
                    } = &body.values[v].op
                        && let Some((a, pos)) = static_elem(types, def, body, place)
                        && cand[a.index()]
                        && !read[a.index()].contains(&pos)
                    {
                        drop_ops.insert(v);
                    }
                }
            }
            if drop_ops.is_empty() {
                continue;
            }
            changed = true;
            let body = &mut def.bodies[b];
            let term = body.blocks[body.entry].term.clone();
            let mut ops = std::mem::take(&mut body.blocks[body.entry].ops);
            ops.retain(|v| !drop_ops.contains(v));
            retain_live(body, &mut ops, &term);
            body.blocks[body.entry].ops = ops;
            carc_opt::util::compact_values(body);
        }
        if !changed {
            break;
        }
        // recompute the read sets of the whole definition after the drops
        for r in read.iter_mut() {
            r.clear();
        }
        for body in def.bodies.iter() {
            for blk in body.blocks.iter() {
                for &v in &blk.ops {
                    if let Op::Read(p) = &body.values[v].op
                        && let Some((a, pos)) = static_elem(types, def, body, p)
                    {
                        read[a.index()].insert(pos);
                    }
                }
            }
        }
    }
}

/// Does the control-flow graph of `body` have a back edge?
fn has_cycle(body: &Body) -> bool {
    if body.may_suspend() {
        return false;
    }
    let n = body.blocks.len();
    // 0 unseen, 1 on the stack, 2 done
    let mut state = vec![0u8; n];
    let mut stack: Vec<(usize, Vec<BlockId>)> =
        vec![(body.entry.index(), body.successors(body.entry))];
    state[body.entry.index()] = 1;
    while let Some((b, succ)) = stack.last_mut() {
        match succ.pop() {
            Some(s) => match state[s.index()] {
                1 => return true,
                0 => {
                    state[s.index()] = 1;
                    let ss = body.successors(s);
                    stack.push((s.index(), ss));
                }
                _ => {}
            },
            None => {
                state[*b] = 2;
                stack.pop();
            }
        }
    }
    false
}

/// A scalar the body may know the value of.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Key {
    Var(VarId),
    Local(LocalId),
}

fn key_of(p: &Place) -> Option<Key> {
    match p {
        Place::Var(v) => Some(Key::Var(*v)),
        Place::Local(l) => Some(Key::Local(*l)),
        _ => None,
    }
}

/// The ops whose value is a function of their operands alone.
fn foldable(op: &Op) -> bool {
    matches!(
        op,
        Op::Un(..)
            | Op::Bin(..)
            | Op::Inside(..)
            | Op::Concat(_)
            | Op::Replicate(..)
            | Op::Extract { .. }
            | Op::ZExt(_)
            | Op::SExt(_)
            | Op::Trunc(_)
            | Op::Cast(_)
            | Op::Mux(..)
    )
}

struct Tracer<'a> {
    types: &'a TypeTable,
    var_ty: &'a [TypeId],
    old: &'a Body,
    nb: Body,
    /// constant value of a new value (`Void` when it is not a constant)
    vals: Vec<Value>,
    /// the new value of an old value, in the current iteration
    map: HashMap<ValueId, ValueId>,
    /// scalars written with a constant
    mem: HashMap<Key, Value>,
    /// the ops of the straight-line block
    ops: Vec<ValueId>,
    /// the last whole-scalar write of a key that nothing has read since
    pending: HashMap<Key, ValueId>,
    dead: HashSet<ValueId>,
    /// four-state scalars written with a known constant are tracked (`CARC_NO_UNROLL_4S=1` clears it)
    four_state_ok: bool,
    /// the value last stored to a constant-index element of an unpacked array in this evaluation (lane v9-gnet2)
    elems: HashMap<(VarId, u32), ValueId>,
    /// element forwarding is on
    elem_fwd: bool,
}

impl Tracer<'_> {
    fn push(&mut self, ty: TypeId, op: Op, loc: carc_ir::SrcLoc, val: Value) -> ValueId {
        let id = self.nb.values.push(ValueDef { ty, op, loc });
        self.vals.push(val);
        self.ops.push(id);
        id
    }

    fn konst(&self, v: ValueId) -> Option<&Value> {
        match &self.vals[v.index()] {
            Value::Void => None,
            x => Some(x),
        }
    }

    fn two_state(&self, ty: TypeId) -> bool {
        self.types.bits_info(ty).is_some_and(|i| !i.four_state)
    }

    /// A new constant op of type `ty`.
    fn emit_const(&mut self, ty: TypeId, val: Value, loc: carc_ir::SrcLoc) -> Option<ValueId> {
        let Value::Bits(b) = &val else {
            return None;
        };
        let i = self.types.bits_info(ty)?;
        if b.width() != i.width {
            return None;
        }
        let c = Const::Bits(b.to_const(i.signed));
        Some(self.push(ty, Op::Const(c), loc, val))
    }

    fn remap_op(&self, op: &mut Op) -> Option<()> {
        let mut ok = true;
        op.operands_mut(&mut |x| match self.map.get(x) {
            Some(n) => *x = *n,
            None => ok = false,
        });
        ok.then_some(())
    }

    /// A read or write through a place that is not a plain scalar: it may touch any key the place
    /// names, or (hierarchical, package, class places) anything.
    fn clobber_place(&mut self, p: &Place) {
        match p.root() {
            Some(r) => {
                if let Some(k) = key_of(r) {
                    self.mem.remove(&k);
                } else {
                    self.mem.clear();
                }
                self.forget_elems(r);
            }
            None => {
                self.mem.clear();
                self.elems.clear();
            }
        }
    }

    /// What is known of the elements of the array `root` names is gone (all of them when it is not a variable of this module).
    fn forget_elems(&mut self, root: &Place) {
        match root {
            Place::Var(v) => self.elems.retain(|k, _| k.0 != *v),
            _ => self.elems.clear(),
        }
    }

    /// The element of a one-dimensional unpacked array of vectors that the (already remapped) place `p` names with a known in-range
    /// index, and the element type.
    fn elem_key(&self, p: &Place) -> Option<((VarId, u32), TypeId)> {
        let Place::Index(b, i) = p else {
            return None;
        };
        let Place::Var(v) = &**b else {
            return None;
        };
        let Type::Unpacked { elem, range } = self.types.get(*self.var_ty.get(v.index())?) else {
            return None;
        };
        self.types.bits_info(*elem)?;
        let Some(Value::Bits(ib)) = self.konst(*i) else {
            return None;
        };
        let signed = self
            .types
            .bits_info(self.nb.values[*i].ty)
            .is_some_and(|x| x.signed);
        let pos = range.position(ib.to_i64(signed)?)?;
        Some(((*v, pos), *elem))
    }

    /// The pending write to `k` is read (or partly overwritten): it must stay.
    fn touch(&mut self, p: &Place) {
        match p.root() {
            Some(r) => match key_of(r) {
                Some(k) => {
                    self.pending.remove(&k);
                }
                None => self.pending.clear(),
            },
            None => self.pending.clear(),
        }
    }

    fn op(&mut self, v: ValueId) -> Option<()> {
        let vd = self.old.values[v].clone();
        let ValueDef { ty, mut op, loc } = vd;
        match &op {
            Op::Const(c) => {
                let val = coerce(self.types, ty, from_const(c));
                let id = self.push(ty, op, loc, val);
                self.map.insert(v, id);
                // `vals` holds the constant for Bits only; others stay opaque
                if !matches!(self.vals[id.index()], Value::Bits(_)) {
                    self.vals[id.index()] = Value::Void;
                }
            }
            _ if foldable(&op) => {
                self.remap_op(&mut op)?;
                // a select on a constant condition is one of its arms
                if let Op::Mux(c, a, b) = &op
                    && let Some(Value::Bits(cb)) = self.konst(*c)
                    && !cb.has_unknown()
                    && self.two_state(ty)
                {
                    let pick = if cb.to_u64().unwrap_or(0) != 0 {
                        *a
                    } else {
                        *b
                    };
                    if self.nb.values[pick].ty == ty {
                        self.map.insert(v, pick);
                        return Some(());
                    }
                }
                let mut all = true;
                op.operands(&mut |o| all &= self.konst(o).is_some());
                let id = self.push(ty, op, loc, Value::Void);
                if all {
                    let r = carc_interp::pure::eval_pure_op(
                        self.types,
                        &self.nb,
                        &self.vals,
                        &self.nb.values[id],
                    );
                    if let Ok(val) = r {
                        let val = coerce(self.types, ty, val);
                        if let Value::Bits(b) = &val
                            && self
                                .types
                                .bits_info(ty)
                                .is_some_and(|i| i.width == b.width())
                            && !b.has_unknown()
                        {
                            let i = self.types.bits_info(ty)?;
                            let c = Const::Bits(b.to_const(i.signed));
                            self.nb.values[id].op = Op::Const(c);
                            self.vals[id.index()] = val;
                        }
                    }
                }
                self.map.insert(v, id);
            }
            Op::Read(p) => {
                // a scalar the body wrote with a constant
                if let Some(k) = key_of(p)
                    && let Some(val) = self.mem.get(&k).cloned()
                    && let Some(id) = self.emit_const(ty, val, loc)
                {
                    self.map.insert(v, id);
                    return Some(());
                }
                let p = p.clone();
                self.remap_op(&mut op)?;
                // an element of an array the body stored to: the stored value (lane v9-gnet2); an element the body has not
                // stored to is read from the array, where the previous state is
                if self.elem_fwd
                    && let Op::Read(np) = &op
                    && let Some((ek, ety)) = self.elem_key(np)
                    && ety == ty
                    && let Some(&s) = self.elems.get(&ek)
                    && self.nb.values[s].ty == ty
                {
                    self.map.insert(v, s);
                    return Some(());
                }
                self.touch(&p);
                let id = self.push(ty, op, loc, Value::Void);
                self.map.insert(v, id);
            }
            Op::Write { place, value, kind } => {
                let (place, value, kind) = (place.clone(), *value, *kind);
                self.remap_op(&mut op)?;
                let Op::Write {
                    place: np,
                    value: nv,
                    ..
                } = &op
                else {
                    return None;
                };
                let nv = *nv;
                let blocking = matches!(kind, WriteKind::Blocking);
                // a whole element of an unpacked array at a known index (lane v9-gnet2)
                if self.elem_fwd
                    && blocking
                    && let Some((ek, ety)) = self.elem_key(np)
                {
                    if self.nb.values[nv].ty == ety {
                        self.elems.insert(ek, nv);
                    } else {
                        self.elems.remove(&ek);
                    }
                    self.mem.remove(&Key::Var(ek.0));
                    let id = self.push(ty, op, loc, Value::Void);
                    self.map.insert(v, id);
                    return Some(());
                }
                match (key_of(&place), blocking) {
                    (Some(k), true) => {
                        // a whole scalar written by a blocking store
                        let kt = match k {
                            Key::Var(x) => self.var_ty[x.index()],
                            Key::Local(l) => self.old.locals[l].ty,
                        };
                        // a four-state scalar too, when the constant has no unknown bit (`integer i` loop counters of
                        // NVDLA's `NV_DW02_tree`: lane v9-gnet; `CARC_NO_UNROLL_4S=1` keeps the two-state rule)
                        let known_4s = self.four_state_ok
                            && matches!(self.konst(nv), Some(Value::Bits(b)) if !b.has_unknown());
                        match self.konst(nv).cloned() {
                            Some(val) if self.two_state(kt) || known_4s => {
                                let val = coerce(self.types, kt, val);
                                self.mem.insert(k, val);
                            }
                            _ => {
                                self.mem.remove(&k);
                            }
                        }
                        if let Key::Var(x) = k {
                            self.elems.retain(|e, _| e.0 != x);
                        }
                        // the previous write of this scalar is dead if nothing read it since
                        if let Some(prev) = self.pending.remove(&k) {
                            self.dead.insert(prev);
                        }
                        let id = self.push(ty, op, loc, Value::Void);
                        self.pending.insert(k, id);
                        self.map.insert(v, id);
                    }
                    _ => {
                        // partial, indexed, non-blocking or other: forget what is known of its root
                        self.clobber_place(&place);
                        self.touch(&place);
                        let id = self.push(ty, op, loc, Value::Void);
                        self.map.insert(v, id);
                    }
                }
                let _ = value;
            }
            _ => return None,
        }
        Some(())
    }
}

fn unroll_body(
    types: &mut TypeTable,
    var_ty: &[TypeId],
    plain: &[bool],
    old: &Body,
    cfg: &Config,
) -> Option<Body> {
    let nb = Body {
        blocks: carc_ir::IndexVec::new(),
        values: carc_ir::IndexVec::new(),
        locals: old.locals.clone(),
        entry: BlockId::new(0),
        params: old.params.clone(),
        time_unit: old.time_unit,
        no_time0: old.no_time0,
    };
    let mut t = Tracer {
        types: &*types,
        var_ty,
        old,
        nb,
        vals: Vec::new(),
        map: HashMap::new(),
        mem: HashMap::new(),
        ops: Vec::new(),
        pending: HashMap::new(),
        dead: HashSet::new(),
        four_state_ok: std::env::var_os("CARC_NO_UNROLL_4S").is_none(),
        elems: HashMap::new(),
        elem_fwd: cfg.elem_fwd,
    };
    let mut cur = old.entry;
    let mut steps = 0u64;
    let term = loop {
        let blk = &old.blocks[cur];
        for v in &blk.ops {
            steps += 1;
            if steps > cfg.stmts {
                return None;
            }
            t.op(*v)?;
        }
        match &blk.term {
            Terminator::Jump(n) => cur = *n,
            Terminator::Branch {
                cond, then_, else_, ..
            } => {
                let c = *t.map.get(cond)?;
                let Value::Bits(b) = t.konst(c)? else {
                    return None;
                };
                if b.has_unknown() {
                    return None;
                }
                cur = if b.to_u64().is_some_and(|x| x != 0) {
                    *then_
                } else {
                    *else_
                };
                steps += 1;
            }
            Terminator::Return(r) => {
                let r = match r {
                    Some(x) => Some(*t.map.get(x)?),
                    None => None,
                };
                break (Terminator::Return(r), blk.term_loc);
            }
            _ => return None,
        }
        if steps > cfg.stmts {
            return None;
        }
    };
    // drop the dead writes, then every value nothing uses
    let mut ops: Vec<ValueId> = t
        .ops
        .iter()
        .copied()
        .filter(|v| !t.dead.contains(v))
        .collect();
    let Tracer { mut nb, .. } = t;
    retain_live(&nb, &mut ops, &term.0);
    // runs of single-bit copies `d[k] = s[c + k]` (the bit loops of `NV_DW02_tree`, left as loops by `bitfold` in a four-state
    // design) become one word copy (`CARC_NO_UNROLL_MERGE=1` keeps the bits)
    if std::env::var_os("CARC_NO_UNROLL_MERGE").is_none() {
        merge_bit_copies(types, var_ty, plain, &mut nb, &mut ops, &term.0);
    }
    retain_live(&nb, &mut ops, &term.0);
    if std::env::var_os("CARC_UNROLL_LOG").is_some() {
        eprintln!(
            "unroll: {} ops (steps {steps}, limit {})",
            ops.len(),
            cfg.max_ops
        );
    }
    if ops.len() > cfg.max_ops {
        return None;
    }
    nb.blocks.push(Block {
        ops,
        term: term.0,
        term_loc: term.1,
    });
    carc_opt::util::compact_values(&mut nb);
    Some(nb)
}

/// One single-bit copy `dst[d] = src[c]` of the straight-line body.
struct BitCopy {
    /// the write, the extract, the read of the source, and the two constant positions
    w: ValueId,
    e: ValueId,
    r: ValueId,
    cw: ValueId,
    ce: ValueId,
    src: Place,
    dst: Place,
    dir: carc_ir::SliceDir,
    c: u64,
    d: u64,
}

/// Merge runs of adjacent single-bit copies of the straight-line body `ops` into word copies (Verilator: `V3Const`
/// `ifAdjacentSel`). The unrolled `for (j = 0; j < W; j = j + 1) slice[j] = INPUT[i * W + j];` of a four-state design (`bitfold` only
/// takes two-state loops) is `W` times `read; extract c+j, 1; write slice[j +: 1]`; with constant positions that is one
/// `extract c, W` and one `slice[0 +: W]` (a `[W-1:0]`) write. The two places must have different roots, the destination a plain variable (or
/// local) so that no write of the run can change what a later bit of the run reads, every position must lie inside its value, and
/// nothing else may run between two bits of the run. Bit by bit equals word at a time in four-state too (the planes move together).
fn merge_bit_copies(
    types: &mut TypeTable,
    var_ty: &[TypeId],
    plain: &[bool],
    nb: &mut Body,
    ops: &mut Vec<ValueId>,
    term: &Terminator,
) {
    let uses = {
        let mut u: HashMap<ValueId, usize> = HashMap::new();
        for &o in ops.iter() {
            nb.values[o]
                .op
                .operands(&mut |x| *u.entry(x).or_default() += 1);
        }
        term.operands(&mut |x| *u.entry(x).or_default() += 1);
        u
    };
    let used_once = |v: ValueId| uses.get(&v).copied().unwrap_or(0) == 1;
    // the candidates, in op order
    let mut cands: Vec<(usize, BitCopy)> = Vec::new();
    for (pi, &v) in ops.iter().enumerate() {
        let Op::Write {
            place: Place::Slice(base, lsb, 1, dir),
            value,
            kind: WriteKind::Blocking,
        } = &nb.values[v].op
        else {
            continue;
        };
        if matches!(dir, carc_ir::SliceDir::Down) {
            continue;
        }
        let Op::Extract {
            value: rv,
            lsb: ce,
            width: 1,
        } = &nb.values[*value].op
        else {
            continue;
        };
        let Op::Read(src) = &nb.values[*rv].op else {
            continue;
        };
        let (Some(d), Some(c)) = (nb.const_value(*lsb), nb.const_value(*ce)) else {
            continue;
        };
        if d >= 1 << 30 || c >= 1 << 30 || !used_once(*value) {
            continue;
        }
        // roots: distinct, and the destination one this body alone can see
        let ok_dst = match &**base {
            Place::Var(x) => plain.get(x.index()).copied().unwrap_or(false),
            Place::Local(_) => true,
            _ => false,
        };
        let src_root = match src {
            Place::Var(x) => Some(Key::Var(*x)),
            Place::Local(x) => Some(Key::Local(*x)),
            _ => None,
        };
        if !ok_dst || src_root.is_none() || src_root == key_of(base) {
            continue;
        }
        cands.push((
            pi,
            BitCopy {
                w: v,
                e: *value,
                r: *rv,
                cw: *lsb,
                ce: *ce,
                src: src.clone(),
                dst: (**base).clone(),
                dir: *dir,
                c,
                d,
            },
        ));
    }
    if cands.len() < 2 {
        return;
    }
    let dst_w = |types: &TypeTable, nb: &Body, p: &Place| -> Option<u32> {
        let ty = match p {
            Place::Var(x) => *var_ty.get(x.index())?,
            Place::Local(l) => nb.locals[*l].ty,
            _ => return None,
        };
        types.bits_info(ty).map(|i| i.width)
    };
    let mut remove: HashSet<ValueId> = HashSet::new();
    // position of the last write of a run -> the new ops that replace it
    let mut insert: HashMap<usize, Vec<ValueId>> = HashMap::new();
    let mut i = 0;
    while i < cands.len() {
        // extend the run while the next candidate is the next bit and nothing else sits between
        let mut j = i + 1;
        while j < cands.len() {
            let (pp, prev) = (cands[j - 1].0, &cands[j - 1].1);
            let (cp, cur) = (cands[j].0, &cands[j].1);
            let adjacent = cur.src == prev.src
                && cur.dst == prev.dst
                && cur.dir == prev.dir
                && cur.c == prev.c + 1
                && cur.d == prev.d + 1
                && nb.values[cur.e].ty == nb.values[prev.e].ty
                && ((pp + 1)..cp).all(|q| {
                    let o = ops[q];
                    o == cur.e || o == cur.r || o == cur.cw || o == cur.ce
                });
            if !adjacent {
                break;
            }
            j += 1;
        }
        let n = j - i;
        if n >= 2 {
            let (fi, la) = (&cands[i].1, &cands[j - 1].1);
            let ety = nb.values[fi.e].ty;
            let (Some(ei), Some(sw), Some(dw)) = (
                types.bits_info(ety),
                types.bits_info(nb.values[fi.r].ty).map(|b| b.width),
                dst_w(types, nb, &fi.dst),
            ) else {
                i = j;
                continue;
            };
            let nn = n as u32;
            let inside = fi.c + n as u64 <= u64::from(sw) && fi.d + n as u64 <= u64::from(dw);
            let cty = nb.values[fi.ce].ty;
            let dty = nb.values[fi.cw].ty;
            let (Some(ci), Some(di)) = (types.bits_info(cty), types.bits_info(dty)) else {
                i = j;
                continue;
            };
            if ei.width != 1 || ei.signed || !inside {
                i = j;
                continue;
            }
            let wty = types.bits(nn, false, ei.four_state);
            let (loc_e, loc_w, wt) = (nb.values[fi.e].loc, nb.values[la.w].loc, nb.values[la.w].ty);
            let (fr, fc, fd, fdst, fdir) = (fi.r, fi.c, fi.d, fi.dst.clone(), fi.dir);
            let mk = |nb: &mut Body, ty: TypeId, op: Op, loc: carc_ir::SrcLoc| -> ValueId {
                nb.values.push(ValueDef { ty, op, loc })
            };
            let c1 = mk(
                nb,
                cty,
                Op::Const(Const::Bits(carc_ir::ConstBits::from_u64(ci.width, fc))),
                loc_e,
            );
            let e1 = mk(
                nb,
                wty,
                Op::Extract {
                    value: fr,
                    lsb: c1,
                    width: nn,
                },
                loc_e,
            );
            let d1 = mk(
                nb,
                dty,
                Op::Const(Const::Bits(carc_ir::ConstBits::from_u64(di.width, fd))),
                loc_w,
            );
            let w1 = mk(
                nb,
                wt,
                Op::Write {
                    place: Place::Slice(Box::new(fdst), d1, nn, fdir),
                    value: e1,
                    kind: WriteKind::Blocking,
                },
                loc_w,
            );
            for (k, (_, b)) in cands.iter().enumerate().take(j).skip(i) {
                remove.insert(b.w);
                remove.insert(b.e);
                // a later copy's own read of the source goes with it; the first one feeds the new extract
                if k > i && used_once(b.r) {
                    remove.insert(b.r);
                }
            }
            insert.insert(cands[j - 1].0, vec![c1, e1, d1, w1]);
        }
        i = j;
    }
    if remove.is_empty() {
        return;
    }
    let mut out: Vec<ValueId> = Vec::with_capacity(ops.len());
    for (q, &o) in ops.iter().enumerate() {
        if !remove.contains(&o) {
            out.push(o);
        }
        if let Some(v) = insert.get(&q) {
            out.extend(v.iter().copied());
        }
    }
    *ops = out;
}

/// Keep the ops of `ops` that a side effect or the terminator needs.
fn retain_live(nb: &Body, ops: &mut Vec<ValueId>, term: &Terminator) {
    let mut live: HashSet<ValueId> = HashSet::new();
    let mut work: Vec<ValueId> = Vec::new();
    term.operands(&mut |x| work.push(x));
    for &v in ops.iter() {
        if nb.values[v].op.has_effect() {
            work.push(v);
        }
    }
    while let Some(v) = work.pop() {
        if !live.insert(v) {
            continue;
        }
        nb.values[v].op.operands(&mut |x| work.push(x));
    }
    ops.retain(|v| live.contains(v));
}
