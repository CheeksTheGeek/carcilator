// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! What a body touches: place footprints, function summaries and per-body read/write sets.
//!
//! A place is mapped to bit intervals of its root slot (the longest static prefix, LRM 11.5.3):
//! constant selects narrow the interval exactly; a non-constant select keeps the interval of the
//! prefix before it and marks the access inexact.

use crate::access::{Access, AccessBuf, AccessSet, SlotId};
use crate::layout::Layout;
use crate::slots::{Ctx, SlotTable};
use carc_ir::*;
use std::collections::HashMap;

mod must;
pub mod sym;

/// Everything a scan needs to know about the surrounding design.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    /// The design.
    pub d: &'a Design,
    /// The Definition under analysis.
    pub def: DefId,
    /// Type sizes.
    pub layout: &'a Layout,
    /// The Definition's slots.
    pub slots: &'a SlotTable,
}

/// Key of a function or task body: where it lives and which one.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct FKey(pub Ctx, pub FuncId);

impl<'a> Env<'a> {
    pub(crate) fn func(&self, k: FKey) -> Option<(&'a Func, &'a Body)> {
        match k.0 {
            Ctx::Def => {
                let def = &self.d.defs[self.def];
                let f = def.funcs.get(k.1)?;
                Some((f, def.bodies.get(f.body)?))
            }
            Ctx::Pkg(p) => {
                let pk = self.d.packages.get(p)?;
                let f = pk.funcs.get(k.1)?;
                Some((f, pk.bodies.get(f.body)?))
            }
        }
    }
}

/// Behavioural facts about a body.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Flags {
    /// Can suspend (`#`, `@`, `wait`, blocking fork).
    pub suspends: bool,
    /// Does something other than update storage (`$display`, `$finish`, files, DPI, `new`).
    pub side_effects: bool,
    /// Calls code the analysis cannot see into (hierarchical or class-method calls).
    pub opaque_calls: bool,
    /// Calls a DPI import whose reach the analysis cannot bound (a `context` import while an
    /// export lives outside this Definition, an import task): the unit stays on the kernel.
    pub dpi: bool,
    /// Calls any DPI import (reports only).
    pub dpi_call: bool,
    /// Uses `force`, `release` or procedural continuous assignment.
    pub forces: bool,
    /// Contains `fork`.
    pub forks: bool,
    /// Calls `$finish`/`$stop` or fatal severity.
    pub finishes: bool,
}

impl Flags {
    fn merge(&mut self, o: Flags) {
        self.suspends |= o.suspends;
        self.side_effects |= o.side_effects;
        self.opaque_calls |= o.opaque_calls;
        self.dpi |= o.dpi;
        self.dpi_call |= o.dpi_call;
        self.forces |= o.forces;
        self.forks |= o.forks;
        self.finishes |= o.finishes;
    }
}

/// One edge/level term of an event control, resolved to storage.
#[derive(Clone, Debug)]
pub struct Watch {
    /// Edge kind.
    pub edge: Edge,
    /// The watched bits (the place's footprint).
    pub acc: AccessSet,
    /// Reads of the `iff` guard.
    pub iff_reads: AccessSet,
}

/// Accumulated result of scanning a body.
#[derive(Clone, Default, Debug)]
pub struct Footprint {
    /// Direct reads, including by-reference call arguments (not callee internals).
    pub reads_direct: AccessSet,
    /// Direct reads excluding those that only feed timing controls.
    pub reads_trig: AccessSet,
    /// `reads_direct` with every constant bit/part select of a variable narrowed to the selected
    /// bits (`slice_marks()` only, else empty). Not used for scheduling.
    pub reads_nd: AccessSet,
    /// Reads inside called functions (transitively).
    pub reads_fn: AccessSet,
    /// Reads inside called tasks (transitively).
    pub reads_task: AccessSet,
    /// Blocking writes (direct and in callees).
    pub writes_b: AccessSet,
    /// Non-blocking writes (direct and in callees).
    pub writes_n: AccessSet,
    /// Writes by `force`, `release`, `assign`, `deassign`.
    pub forced: AccessSet,
    /// Writes performed inside called functions and tasks.
    pub writes_callee: AccessSet,
    /// Event controls met while scanning, in program order.
    pub watches: Vec<Watch>,
    /// Behavioural facts.
    pub flags: Flags,
    /// Number of IR values, a cost proxy.
    pub cost: u32,
    /// Resolved callees (key, is a function rather than a task).
    pub calls: Vec<(FKey, bool)>,
}

impl Footprint {
    /// All reads including callee internals.
    pub fn reads_narrow_all(&self) -> AccessSet {
        self.reads_nd.union(&self.reads_fn).union(&self.reads_task)
    }
    /// All reads including callee internals.
    pub fn reads_all(&self) -> AccessSet {
        self.reads_direct
            .union(&self.reads_fn)
            .union(&self.reads_task)
    }
    /// All procedural writes (blocking and non-blocking, not force).
    pub fn writes_all(&self) -> AccessSet {
        self.writes_b.union(&self.writes_n)
    }
}

/// Transitive footprint of a function or task.
#[derive(Clone, Debug, Default)]
pub struct FuncSummary {
    /// Is a function (as opposed to a task).
    pub is_function: bool,
    /// Everything read, transitively.
    pub reads: AccessSet,
    /// Blocking writes, transitively.
    pub writes_b: AccessSet,
    /// Non-blocking writes, transitively.
    pub writes_n: AccessSet,
    /// Flags, transitively.
    pub flags: Flags,
    /// Direction of each parameter.
    pub dirs: Vec<ArgDir>,
}

/// Summaries of every function reachable from the Definition's bodies.
#[derive(Clone, Debug, Default)]
pub struct Summaries {
    /// By key.
    pub map: HashMap<FKey, FuncSummary>,
}

/// Visit every place mentioned by a body (ops and event terms).
pub fn for_each_place(body: &Body, f: &mut impl FnMut(&Place)) {
    for v in body.values.iter() {
        match &v.op {
            Op::Read(p) | Op::Trigger(p) | Op::NbTrigger(p) | Op::Triggered(p) => f(p),
            Op::Write { place, .. } => f(place),
            Op::Agg { target, .. } => f(target),
            Op::Call { args, .. } | Op::SysCall(_, args) | Op::DpiCall { args, .. } => {
                for a in args {
                    if let Arg::Place(p) = a {
                        f(p);
                    }
                }
            }
            _ => {}
        }
    }
    for b in body.blocks.iter() {
        if let Terminator::Wait { event, .. } = &b.term {
            for t in &event.terms {
                f(&t.place);
            }
        }
    }
}

/// Callees of a body that the analysis can follow (`ctx` says where `Callee::Func` lives).
pub fn callees(env: Env<'_>, body: &Body, ctx: Ctx, out: &mut Vec<(FKey, bool)>) {
    for v in body.values.iter() {
        if let Op::DpiCall { import, .. } = &v.op
            && let Some(i) = env.d.imports.get(*import)
            && let Some(keys) = import_exports(env, i)
        {
            if i.context || i.is_task {
                out.extend(keys.into_iter().map(|k| (k, false)));
            }
            continue;
        }
        if let Op::Call { callee, .. } = &v.op {
            let key = match callee {
                Callee::Func(f) => FKey(ctx, *f),
                Callee::Pkg(p, f) => FKey(Ctx::Pkg(*p), *f),
                _ => continue,
            };
            let is_fn = env
                .func(key)
                .is_some_and(|(f, _)| f.kind == FuncKind::Function);
            out.push((key, is_fn));
        }
    }
}

/// Can the static code paths carry every argument and the result of `imp`? Two-state vectors of
/// at most 128 bits with the `int`/`bit`/vector C classes, and a void result. Anything else (reals,
/// strings, `chandle`, four-state `logic`) keeps the calling unit on the kernel, where the generic
/// marshalling lives (`Flags::dpi`).
pub fn dpi_static_ok(types: &TypeTable, imp: &DpiImport) -> bool {
    // The C class the marshalling will use (the interpreter's `to_dpi_c`, as `class_of` in the
    // native generator): the declared one for vectors, else inferred from the type.
    let class = |t: TypeId, c: DpiC| -> Option<(DpiC, u32)> {
        let i = types.bits_info(t)?;
        if i.four_state || !(1..=128).contains(&i.width) {
            return None;
        }
        let eff = match c {
            DpiC::Int { .. } | DpiC::Bit | DpiC::BitVec => c,
            DpiC::Logic | DpiC::LogicVec => return None,
            _ => match (i.width, i.signed) {
                (1, _) => DpiC::Bit,
                (8 | 16 | 32 | 64, true) => DpiC::Int {
                    bits: i.width as u8,
                    unsigned: false,
                },
                _ => DpiC::BitVec,
            },
        };
        match eff {
            DpiC::Int { .. } if i.width > 64 => None,
            _ => Some((eff, i.width)),
        }
    };
    let args_ok = imp
        .args
        .iter()
        .enumerate()
        .all(|(k, &t)| class(t, imp.arg_c.get(k).copied().unwrap_or_default()).is_some());
    let ret_ok = matches!(types.get(imp.ret), Type::Void)
        || class(imp.ret, imp.ret_c)
            .is_some_and(|(c, _)| matches!(c, DpiC::Int { .. } | DpiC::Bit));
    args_ok && ret_ok
}

/// Does every non-input local of a static function get assigned (whole) in the entry block before
/// any read of it? Then keeping its value between calls is unobservable. Output parameters count
/// as read (they are copied out). Reads through call arguments are treated as reads.
pub fn static_locals_fresh(types: &TypeTable, body: &Body) -> bool {
    let local_of = |p: &Place| match p.root() {
        Some(Place::Local(l)) => Some(*l),
        _ => None,
    };
    let entry = &body.blocks[body.entry];
    let mut inited = std::collections::HashSet::new();
    // Bits of a vector local assigned so far by constant selects (`x[7] = ..; x[6] = ..;`, how a
    // function result is often built up); the local counts as assigned once they cover it.
    let mut part: std::collections::HashMap<carc_ir::LocalId, u128> = Default::default();
    let const_of = |v: ValueId| match &body.values[v].op {
        Op::Const(Const::Bits(c)) if !c.has_unknown() && c.width <= 64 => Some(c.low_u64()),
        _ => None,
    };
    // `x = ...` and `x[w-1:0] = ...` (how a function result is assigned) set the whole local
    let whole = |p: &Place| match p {
        Place::Local(l) => Some(*l),
        Place::Slice(b, lsb, w, _) => match (&**b, &body.values[*lsb].op) {
            (Place::Local(l), Op::Const(Const::Bits(c)))
                if !c.has_unknown()
                    && c.low_u64() == 0
                    && types
                        .bits_info(body.locals[*l].ty)
                        .is_some_and(|i| i.width == *w) =>
            {
                Some(*l)
            }
            _ => None,
        },
        _ => None,
    };
    // The bits of a plain vector local a constant part or bit select assigns.
    let piece = |p: &Place| -> Option<(carc_ir::LocalId, u128, u32)> {
        let (b, lo, w) = match p {
            Place::Slice(b, lsb, w, _) => (b, const_of(*lsb)?, *w),
            Place::Index(b, i) => (b, const_of(*i)?, 1),
            _ => return None,
        };
        let Place::Local(l) = &**b else {
            return None;
        };
        let ty = body.locals[*l].ty;
        let info = types.bits_info(ty)?;
        if !matches!(types.get(ty), Type::Bits { view: None, .. }) || info.width > 128 {
            return None;
        }
        let hi = lo.checked_add(u64::from(w))?;
        if hi > u64::from(info.width) {
            return None;
        }
        let m = if w >= 128 {
            !0u128
        } else {
            ((1u128 << w) - 1) << lo
        };
        Some((*l, m, info.width))
    };
    for v in &entry.ops {
        match &body.values[*v].op {
            Op::Write {
                place,
                kind: WriteKind::Blocking,
                ..
            } if whole(place).is_none() && piece(place).is_some() => {
                let (l, m, wd) = piece(place).expect("piece");
                let e = part.entry(l).or_default();
                *e |= m;
                let full = if wd >= 128 { !0u128 } else { (1u128 << wd) - 1 };
                if *e == full {
                    inited.insert(l);
                }
            }
            Op::Write {
                place,
                kind: WriteKind::Blocking,
                ..
            } if whole(place).is_some() => {
                inited.insert(whole(place).expect("local"));
            }
            Op::Read(p) => {
                if let Some(l) = local_of(p)
                    && !inited.contains(&l)
                    && body.locals[l].dir.is_none()
                {
                    return false;
                }
            }
            _ => {}
        }
    }
    for (id, l) in body.locals.iter_enumerated() {
        let is_param = body.params.contains(&id);
        match l.dir {
            Some(ArgDir::Input | ArgDir::Inout) => continue,
            Some(_) if !inited.contains(&id) => return false,
            None if is_param => continue,
            _ => {}
        }
        // a non-parameter local read anywhere must have been initialised up front
        let read = body.values.iter().any(|vd| match &vd.op {
            Op::Read(p) => local_of(p) == Some(id),
            Op::Call { args, .. } | Op::DpiCall { args, .. } => args
                .iter()
                .any(|a| matches!(a, Arg::Place(p) if local_of(p) == Some(id))),
            _ => false,
        });
        if read && !inited.contains(&id) {
            return false;
        }
    }
    true
}

/// Can the static code carry the exports a `context` import may call? Each must be a function
/// (not a task) with no `ref` argument, two-state vector arguments and result of at most 128 bits
/// (the native types), no system call or other effect of its own (static code has no `Context`
/// to print to), and locals that are fresh at every call.
pub fn exports_static_ok(env: Env<'_>, keys: &[FKey]) -> bool {
    keys.iter().all(|k| {
        let Some((f, body)) = env.func(*k) else {
            return false;
        };
        let bits = |t: TypeId| {
            env.d
                .types
                .bits_info(t)
                .is_some_and(|i| !i.four_state && (1..=128).contains(&i.width))
        };
        f.kind == FuncKind::Function
            && (matches!(env.d.types.get(f.ret), Type::Void) || bits(f.ret))
            && body.params.iter().all(|p| {
                let l = &body.locals[*p];
                l.dir != Some(ArgDir::Ref) && bits(l.ty)
            })
            && !body
                .values
                .iter()
                .any(|v| matches!(v.op, Op::SysCall(..) | Op::DpiCall { .. }))
            && (f.lifetime != Lifetime::Static
                || static_locals_fresh_in(env.d, env.def, None, body))
    })
}

/// The exports a `context` (or task) import can reach, as functions of the Definition under
/// analysis, or `None` if some export lives elsewhere. The C side picks the export instance from
/// the calling scope (`svSetScope` can move it, and a lone instance elsewhere is found flat,
/// see the interpreter's `call_export`), so only exports homed in this very Definition (or in
/// the top instance's Definition when the export has no home) have a footprint known here.
pub fn import_exports(env: Env<'_>, imp: &DpiImport) -> Option<Vec<FKey>> {
    let top = env.d.tops.first().map(|t| env.d.insts[*t].def);
    // The native generator has one instance of the top Definition and one DPI scope; a unit of
    // any other Definition may run in several instances, so the callee's scope is not fixed.
    if top != Some(env.def) {
        return None;
    }
    let mut out = Vec::new();
    for e in &env.d.exports {
        let home = match (e.pkg, e.def) {
            (Some(_), _) => None,
            (None, Some(d)) => Some(d),
            (None, None) => top,
        };
        if home != Some(env.def) {
            return None;
        }
        out.push(FKey(Ctx::Def, e.func));
    }
    let _ = imp;
    Some(out)
}

#[derive(Clone, Copy)]
struct Loc {
    slot: SlotId,
    lo: u64,
    size: u64,
    ty: LTy,
    exact: bool,
    /// `count` copies of `[lo, lo+size)`, `stride` bits apart: the elements a run-time index of an
    /// unpacked array may name, narrowed by the constant selects that follow (write lanes).
    /// `count == 1` is an ordinary location. Never exact.
    stride: u64,
    count: u32,
}

#[derive(Clone, Copy)]
enum LTy {
    /// A typed object.
    Ty(TypeId),
    /// A raw run of bits (a slice or a bit of a packed vector).
    Raw,
    /// Selects cannot narrow further.
    Opaque,
}

struct Scan<'a> {
    env: Env<'a>,
    ctx: Ctx,
    body: &'a Body,
    /// Loop counters with a known value (see `counted`): a read of the place is that constant.
    subst: std::cell::RefCell<Vec<(Place, i64)>>,
    /// Everything the called functions read or write, when every call can be followed: a counted
    /// loop may then contain calls that do not touch its counter (`must_writes`).
    callee: Option<&'a AccessSet>,
    /// Record a constant select of a run-time-indexed unpacked array element as one lane per
    /// element (`place_into_lanes`) instead of the whole array.
    lanes: std::cell::Cell<bool>,
}

/// Longest unpacked array whose run-time index is expanded into one interval per element.
const LANE_MAX: u32 = 4096;

/// `CARC_NO_ARR_LANES=1`: a constant select behind a run-time array index widens to the whole
/// array again (the behaviour before v8-cal3).
fn arr_lanes() -> bool {
    std::env::var_os("CARC_NO_ARR_LANES").is_none()
}

impl<'a> Scan<'a> {
    fn new(env: Env<'a>, ctx: Ctx, body: &'a Body) -> Self {
        Scan {
            env,
            ctx,
            body,
            subst: std::cell::RefCell::new(Vec::new()),
            callee: None,
            lanes: std::cell::Cell::new(false),
        }
    }

    fn cval(&self, v: ValueId, depth: u8) -> Option<i64> {
        if depth > 12 {
            return None;
        }
        let vd = self.body.values.get(v)?;
        let fit = |x: i64, w: u32, signed: bool| -> i64 {
            if w >= 64 {
                x
            } else if signed {
                let sh = 64 - w;
                (x << sh) >> sh
            } else {
                x & ((1i64 << w) - 1)
            }
        };
        let width_of = |v: ValueId| {
            self.body
                .values
                .get(v)
                .and_then(|x| self.env.d.types.bits_info(x.ty))
        };
        match &vd.op {
            Op::Const(Const::Bits(c)) => {
                if c.has_unknown() || c.width > 64 {
                    return None;
                }
                Some(fit(c.low_u64() as i64, c.width, c.signed))
            }
            Op::Read(p) if self.subst.borrow().iter().any(|(q, _)| q == p) => self
                .subst
                .borrow()
                .iter()
                .rev()
                .find(|(q, _)| q == p)
                .map(|(_, k)| *k),
            Op::Read(Place::Var(p)) if self.ctx == Ctx::Def => {
                match &self.env.d.defs[self.env.def].vars.get(*p)?.kind {
                    VarKind::Param {
                        value: Const::Bits(c),
                    } if !c.has_unknown() && c.width <= 64 => {
                        Some(fit(c.low_u64() as i64, c.width, c.signed))
                    }
                    _ => None,
                }
            }
            Op::ZExt(a) => {
                let x = self.cval(*a, depth + 1)?;
                let w = width_of(*a)?.width;
                Some(fit(x, w, false))
            }
            Op::SExt(a) => {
                let x = self.cval(*a, depth + 1)?;
                let w = width_of(*a)?.width;
                Some(fit(x, w, true))
            }
            Op::Trunc(a) => {
                let x = self.cval(*a, depth + 1)?;
                let t = width_of(v)?;
                Some(fit(x, t.width, t.signed))
            }
            Op::Cast(a) => {
                let x = self.cval(*a, depth + 1)?;
                let t = width_of(v)?;
                Some(fit(x, t.width, t.signed))
            }
            Op::Bin(op, a, b) => {
                let (x, y) = (self.cval(*a, depth + 1)?, self.cval(*b, depth + 1)?);
                let r = match op {
                    BinOp::Add => x.checked_add(y)?,
                    BinOp::Sub => x.checked_sub(y)?,
                    BinOp::Mul => x.checked_mul(y)?,
                    _ => return None,
                };
                let t = width_of(v)?;
                Some(fit(r, t.width, t.signed))
            }
            _ => None,
        }
    }

    /// The successors of a terminator that an activation can take. The `default` arm of a `case`
    /// over a two-state selector whose labels name every value (`case (cur_state) 1'b0: ..;
    /// 1'b1: ..; endcase` without `default`) is never taken, so a path through it does not
    /// exist: a block that assigns on both labelled arms assigns on every path.
    fn live_successors(&self, t: &Terminator) -> Vec<BlockId> {
        let Terminator::Switch {
            value,
            cases,
            default,
            mode,
            ..
        } = t
        else {
            return t.successors();
        };
        if !self.switch_exhaustive(*value, cases, *mode) {
            return t.successors();
        }
        let mut v: Vec<BlockId> = cases.iter().map(|(_, b)| *b).collect();
        v.sort_unstable();
        v.dedup();
        let _ = default;
        v
    }

    /// Do the labels of a `case` name every value of its two-state selector (at most 16 bits)?
    fn switch_exhaustive(
        &self,
        value: ValueId,
        cases: &[(CaseLabel, BlockId)],
        mode: CaseMode,
    ) -> bool {
        if !matches!(mode, CaseMode::Case | CaseMode::CaseZ | CaseMode::CaseX) {
            return false;
        }
        let Some(vd) = self.body.values.get(value) else {
            return false;
        };
        let Some(bi) = self.env.d.types.bits_info(vd.ty) else {
            return false;
        };
        if bi.four_state || bi.width == 0 || bi.width > 16 {
            return false;
        }
        let mask = (1i64 << bi.width) - 1;
        let mut seen = std::collections::HashSet::new();
        for (lab, _) in cases {
            for it in &lab.items {
                let CaseItem::Value(iv) = it else {
                    return false;
                };
                let Some(c) = self.cval(*iv, 0) else {
                    return false;
                };
                seen.insert(c & mask);
            }
        }
        seen.len() as u64 == 1u64 << bi.width
    }

    /// The storage read in the operand cones of `roots`.
    fn cone(&self, roots: &[ValueId]) -> AccessSet {
        let mut seen = vec![false; self.body.values.len()];
        let mut work: Vec<ValueId> = roots.to_vec();
        let mut buf = AccessBuf::default();
        while let Some(x) = work.pop() {
            if std::mem::replace(&mut seen[x.index()], true) {
                continue;
            }
            let op = &self.body.values[x].op;
            match op {
                Op::Read(p) => self.place_into(p, &mut buf),
                // `read v; extract v, c, w` is the form of a constant bit/part select of a
                // whole variable: only those bits decide the value.
                Op::Extract { value, lsb, width } => {
                    match (&self.body.values[*value].op, self.cval(*lsb, 0)) {
                        (Op::Read(p), Some(c)) if c >= 0 && self.place_plain(p) => {
                            let (lo, hi) = (c as u64, c as u64 + u64::from(*width));
                            for a in self.place_set(p).iter() {
                                buf.push(if a.exact {
                                    Access {
                                        lo: a.lo + lo.min(a.hi - a.lo),
                                        hi: a.lo + hi.min(a.hi - a.lo),
                                        ..*a
                                    }
                                } else {
                                    *a
                                });
                            }
                            continue;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            op.operands(&mut |o| work.push(o));
        }
        buf.finish()
    }

    fn base_locs(&self, p: &Place, out: &mut Vec<Loc>) {
        match p {
            Place::Local(_) => {}
            Place::Concat(parts) => {
                for q in parts {
                    self.locs(q, out);
                }
            }
            root => {
                let Some(slot) = self.env.slots.root_slot(self.ctx, root) else {
                    return;
                };
                let info = &self.env.slots.slots[slot];
                if info.constant {
                    return;
                }
                let ty = match root {
                    Place::Var(v) => match self.ctx {
                        Ctx::Def => self.env.d.defs[self.env.def].vars.get(*v).map(|x| x.ty),
                        Ctx::Pkg(pk) => self
                            .env
                            .d
                            .packages
                            .get(pk)
                            .and_then(|x| x.vars.get(*v))
                            .map(|x| x.ty),
                    },
                    Place::Pkg(pk, v) => self
                        .env
                        .d
                        .packages
                        .get(*pk)
                        .and_then(|x| x.vars.get(*v))
                        .map(|x| x.ty),
                    Place::Hier(..) => match &info.kind {
                        crate::slots::SlotKind::Hier {
                            inst: Some(i), var, ..
                        } => self
                            .env
                            .d
                            .defs
                            .get(self.env.d.insts[*i].def)
                            .and_then(|df| df.vars.get(*var))
                            .map(|x| x.ty),
                        crate::slots::SlotKind::Var(v) => {
                            self.env.d.defs[self.env.def].vars.get(*v).map(|x| x.ty)
                        }
                        _ => None,
                    },
                    _ => None,
                };
                out.push(Loc {
                    slot,
                    lo: 0,
                    size: info.bits,
                    ty: ty.map_or(LTy::Opaque, LTy::Ty),
                    exact: !matches!(root, Place::ClassField(..)),
                    stride: 0,
                    count: 1,
                });
            }
        }
    }

    /// May a constant select narrow `l`: an exact location, or the elements of a run-time index.
    fn narrowable(l: &Loc) -> bool {
        l.exact || l.count > 1
    }

    fn hull(l: Loc) -> Loc {
        Loc {
            ty: LTy::Opaque,
            exact: false,
            ..l
        }
    }

    fn locs(&self, p: &Place, out: &mut Vec<Loc>) {
        match p {
            Place::Index(b, i) => {
                let mut base = Vec::new();
                self.locs(b, &mut base);
                let c = self.cval(*i, 0);
                for l in base {
                    if let Some(n) = self.index(l, c) {
                        out.push(n);
                    }
                }
            }
            Place::Slice(b, lsb, w, _) => {
                let mut base = Vec::new();
                self.locs(b, &mut base);
                let c = self.cval(*lsb, 0);
                for l in base {
                    if !Self::narrowable(&l) || !matches!(l.ty, LTy::Ty(_) | LTy::Raw) {
                        out.push(l);
                        continue;
                    }
                    match c {
                        Some(c) if c >= 0 => {
                            let lo = l.lo + c as u64;
                            let hi = (lo + u64::from(*w)).min(l.lo + l.size);
                            if lo < hi {
                                out.push(Loc {
                                    lo,
                                    size: hi - lo,
                                    ty: LTy::Raw,
                                    ..l
                                });
                            }
                        }
                        Some(_) => {}
                        None => out.push(Self::hull(l)),
                    }
                }
            }
            Place::Field(b, idx) => {
                let mut base = Vec::new();
                self.locs(b, &mut base);
                for l in base {
                    out.push(self.field(l, *idx));
                }
            }
            other => self.base_locs(other, out),
        }
    }

    /// Does `p` index with constants only (its footprint does not depend on a run-time value)?
    fn place_plain(&self, p: &Place) -> bool {
        let mut plain = true;
        p.values(&mut |v| plain &= self.cval(v, 0).is_some());
        plain
    }

    fn index(&self, l: Loc, c: Option<i64>) -> Option<Loc> {
        let types = &self.env.d.types;
        let lay = self.env.layout;
        let LTy::Ty(t) = l.ty else {
            return match (l.ty, c) {
                (LTy::Raw, Some(i)) if Self::narrowable(&l) => (i >= 0 && (i as u64) < l.size)
                    .then(|| Loc {
                        lo: l.lo + i as u64,
                        size: 1,
                        ..l
                    }),
                (LTy::Raw, None) => Some(Self::hull(l)),
                _ => Some(Self::hull(l)),
            };
        };
        if !Self::narrowable(&l) {
            return Some(l);
        }
        match types.get(t) {
            Type::Unpacked { elem, range } => {
                let es = lay.bits(*elem);
                match c {
                    None if l.exact
                        && self.lanes.get()
                        && range.len() <= LANE_MAX
                        && range.len() > 1
                        && es > 0 =>
                    {
                        Some(Loc {
                            size: es,
                            ty: LTy::Ty(*elem),
                            exact: false,
                            stride: es,
                            count: range.len(),
                            ..l
                        })
                    }
                    Some(i) => {
                        let pos = range.position(i)?;
                        Some(Loc {
                            lo: l.lo + u64::from(pos) * es,
                            size: es,
                            ty: LTy::Ty(*elem),
                            ..l
                        })
                    }
                    None => Some(Self::hull(l)),
                }
            }
            Type::Bits {
                view: Some(PackedView::Array { range, elem }),
                ..
            } => {
                let es = lay.bits(*elem);
                match c {
                    Some(i) => {
                        let off = range.offset(i)?;
                        Some(Loc {
                            lo: l.lo + u64::from(off) * es,
                            size: es,
                            ty: LTy::Ty(*elem),
                            ..l
                        })
                    }
                    None => Some(Self::hull(l)),
                }
            }
            Type::Bits { .. } | Type::Enum { .. } => match c {
                Some(i) => (i >= 0 && (i as u64) < l.size).then(|| Loc {
                    lo: l.lo + i as u64,
                    size: 1,
                    ty: LTy::Raw,
                    ..l
                }),
                None => Some(Self::hull(l)),
            },
            _ => Some(Self::hull(l)),
        }
    }

    fn field(&self, l: Loc, idx: u32) -> Loc {
        let types = &self.env.d.types;
        let LTy::Ty(t) = l.ty else {
            return Self::hull(l);
        };
        if !Self::narrowable(&l) {
            return l;
        }
        match types.get(t) {
            Type::Struct { .. } | Type::Union { .. } => {
                match self.env.layout.field_offset(types, t, idx) {
                    Some((off, ft)) => Loc {
                        lo: l.lo + off,
                        size: self.env.layout.bits(ft),
                        ty: LTy::Ty(ft),
                        ..l
                    },
                    None => Self::hull(l),
                }
            }
            Type::Bits {
                view: Some(PackedView::Struct(fs) | PackedView::Union(fs)),
                ..
            } => match fs.get(idx as usize) {
                Some(f) => Loc {
                    lo: l.lo + u64::from(f.lsb),
                    size: self.env.layout.bits(f.ty),
                    ty: LTy::Ty(f.ty),
                    ..l
                },
                None => Self::hull(l),
            },
            _ => Self::hull(l),
        }
    }

    fn place_into(&self, p: &Place, buf: &mut AccessBuf) {
        let mut v = Vec::new();
        self.locs(p, &mut v);
        for l in v {
            if l.count > 1 && l.size < l.stride {
                for k in 0..u64::from(l.count) {
                    let lo = l.lo + k * l.stride;
                    buf.push(Access {
                        slot: l.slot,
                        lo,
                        hi: lo + l.size,
                        exact: false,
                    });
                }
                continue;
            }
            let n = if l.count > 1 { u64::from(l.count) } else { 1 };
            buf.push(Access {
                slot: l.slot,
                lo: l.lo,
                hi: l.lo + l.size * n,
                exact: l.exact,
            });
        }
    }

    /// `place_into` for a write: a constant select behind a run-time array index is recorded as
    /// the lane of each element it can name (`array[addr][5]`: bit 5 of every element), so two
    /// writers of different lanes do not overlap.
    fn place_into_w(&self, p: &Place, buf: &mut AccessBuf) {
        let was = self.lanes.replace(arr_lanes());
        self.place_into(p, buf);
        self.lanes.set(was);
    }

    fn place_set(&self, p: &Place) -> AccessSet {
        let mut b = AccessBuf::default();
        self.place_into(p, &mut b);
        b.finish()
    }
}

#[derive(Default)]
struct Bufs {
    reads_direct: AccessBuf,
    reads_nd: AccessBuf,
    reads_trig: AccessBuf,
    reads_fn: AccessBuf,
    reads_task: AccessBuf,
    writes_b: AccessBuf,
    writes_n: AccessBuf,
    forced: AccessBuf,
    writes_callee: AccessBuf,
}

fn pure_sysfn(f: &SysFn) -> bool {
    matches!(
        f,
        SysFn::SFormatF { .. }
            | SysFn::Time
            | SysFn::STime
            | SysFn::RealTime
            | SysFn::Clog2
            | SysFn::CountOnes
            | SysFn::OneHot
            | SysFn::OneHot0
            | SysFn::IsUnknown
            | SysFn::TestPlusargs
    )
}

fn timing_needed(body: &Body) -> Vec<bool> {
    let n = body.values.len();
    let mut need = vec![false; n];
    let mut work: Vec<ValueId> = Vec::new();
    let mark = |v: ValueId, need: &mut Vec<bool>, work: &mut Vec<ValueId>| {
        if !need[v.index()] {
            need[v.index()] = true;
            work.push(v);
        }
    };
    for (id, vd) in body.values.iter_enumerated() {
        if vd.op.has_effect() {
            mark(id, &mut need, &mut work);
        }
    }
    for b in body.blocks.iter() {
        match &b.term {
            Terminator::Delay { .. } | Terminator::Wait { .. } => {}
            t => t.operands(&mut |v| mark(v, &mut need, &mut work)),
        }
    }
    while let Some(v) = work.pop() {
        body.values[v]
            .op
            .operands(&mut |o| mark(o, &mut need, &mut work));
    }
    need
}

/// Scan `body` and accumulate its footprint. `sums` resolves callee summaries (pass an empty one
/// while computing the summaries themselves).
/// The bits `body` assigns with blocking writes on every path from its entry to its end, found
/// by a must-dataflow over the CFG. Only writes to statically known bits (exact accesses) count:
/// `x = 0;`, `x[7:0] = y;` and `x[c][r] = z;` with constant selects. Whatever a call or a
/// suspension might add is ignored, so the result can only be too small.
///
/// `callee` is everything the called functions read or write (`Footprint::reads_fn | reads_task |
/// writes_callee`), or `None` when some call cannot be followed. With it, a counted loop may
/// contain calls with input-only arguments that do not touch the loop counter: such a call adds
/// writes the analysis ignores and cannot change the trip count.
pub fn must_writes<'a>(
    env: Env<'a>,
    ctx: Ctx,
    body: &'a Body,
    callee: Option<&'a AccessSet>,
) -> AccessSet {
    let mut sc = Scan::new(env, ctx, body);
    sc.callee = callee;
    must::run(&sc)
}

/// The dependencies of a combinational body (see [`write_deps`]).
#[derive(Clone, Debug)]
pub struct CombDeps {
    /// One entry per store.
    pub stores: Vec<WriteDep>,
    /// The storage that decides which stores happen and where they land: the reads in the
    /// operand cone of every branch condition and of every store address. A change of other
    /// reads changes the stored values, never the path taken.
    pub control: AccessSet,
}

/// Bits `body` uses as private temporaries: assigned (blocking, statically known bits) and never
/// read before being assigned on the same path, so no activation sees a value left by another
/// activation or by another process, and the body does not suspend. The loop counter `integer i`
/// that several `always` blocks of a module share is the usual case.
///
/// A call with input-only arguments is allowed when `callee` (everything the called functions
/// read or write, `Footprint::reads_fn | reads_task | writes_callee`) does not touch the
/// candidate: the callee then neither sees nor changes the temporary, so the call cannot make it
/// observable. Empty when the body contains anything the analysis does not follow (a DPI call,
/// aggregates, suspension, `output`-style arguments). The second set is the unit's `covered` bits
/// (see `Unit::covered`). `calls_followed`: no call of the body is
/// opaque (`Flags::opaque_calls` clear), so `callee` is everything the calls touch.
pub fn private_temps(
    env: Env<'_>,
    ctx: Ctx,
    body: &Body,
    callee: &AccessSet,
    calls_followed: bool,
) -> (AccessSet, AccessSet) {
    let mut sc = Scan::new(env, ctx, body);
    // with every call resolved, a counted loop may contain calls with input-only arguments that
    // do not touch the counter (`region_match[i] = ... f(cfg[i])`): they stay in the loop
    // instead of making it an ordinary cycle that contributes no must-write
    sc.callee =
        (calls_followed && std::env::var_os("CARC_NO_TEMPS_CALLS").is_none()).then_some(callee);
    for vd in body.values.iter() {
        match &vd.op {
            Op::Call { args, .. } if args.iter().any(|a| matches!(a, Arg::Place(_))) => {
                return (AccessSet::new(), AccessSet::new());
            }
            Op::DpiCall { .. } | Op::Dpi(..) | Op::Agg { .. } => {
                return (AccessSet::new(), AccessSet::new());
            }
            Op::SysCall(_, args) if args.iter().any(|a| matches!(a, Arg::Place(_))) => {
                return (AccessSet::new(), AccessSet::new());
            }
            // `force`/`release` do not read or assign a temporary (the caller takes the forced
            // places out of the result); `CARC_NO_FORCE_TEMPS=1` keeps the old refusal.
            Op::Write {
                kind: WriteKind::Force | WriteKind::Release,
                ..
            } if std::env::var_os("CARC_NO_FORCE_TEMPS").is_none() => {}
            Op::Write { kind, .. }
                if !matches!(kind, WriteKind::Blocking | WriteKind::NonBlocking { .. }) =>
            {
                return (AccessSet::new(), AccessSet::new());
            }
            _ => {}
        }
    }
    // A body that only waits at its entry (`always @(negedge clk)` as `wait; body`) is analysed
    // from the block after the wait, when it has a `force`/`release` (they alone made it refuse
    // before; `CARC_NO_FORCE_TEMPS=1` keeps the old refusal).
    let mut start = body.entry;
    if body.may_suspend() {
        let has_force = body.values.iter().any(|vd| {
            matches!(
                vd.op,
                Op::Write {
                    kind: WriteKind::Force | WriteKind::Release,
                    ..
                }
            )
        });
        match crate::units::entry_wait(body) {
            Some((_, resume)) if has_force && std::env::var_os("CARC_NO_FORCE_TEMPS").is_none() => {
                start = resume;
            }
            _ => return (AccessSet::new(), AccessSet::new()),
        }
    }
    let (t, c) = must::temps(&sc, start);
    if callee.is_empty() {
        (t, c)
    } else {
        (t.subtract(callee), c.subtract(callee))
    }
}

/// What one store of a combinational body depends on.
#[derive(Clone, Debug)]
pub struct WriteDep {
    /// The bits the store assigns (every bit it may touch).
    pub writes: AccessSet,
    /// The storage that decides the stored value, the address and whether the store happens:
    /// the reads in the operand cone of the value and the place, and in the conditions of every
    /// branch of the body.
    pub reads: AccessSet,
    /// Reads that map bit for bit onto the written bits: write bit `b` reads bit `b + off` of
    /// the slot (absolute bit positions; the store has one exact written interval then). They
    /// are part of `reads`; `rest` holds the other reads, which decide every written bit.
    pub aligned: Vec<(SlotId, i64)>,
    /// See `aligned`.
    pub rest: AccessSet,
}

/// Per-store dependencies of a combinational body made of plain bit-vector operations, or `None`
/// when anything else is in it (calls, aggregates, body-local storage, suspension): then only
/// the unit-level footprint is known. A store lists the reads of its value cone and of every
/// branch condition (control dependence is over-approximated by all of them), so a dependency
/// that exists is never missing; a spurious one only makes a cycle look real.
/// The inputs of each store of a unit, with the bits the unit uses as temporaries (`temps`)
/// resolved: a store that reads a temporary depends on whatever the stores that assign it
/// depend on. Returns `(writes, inputs)` per store, `None` for a unit with too many stores.
pub fn inputs_through_temps(
    deps: &[WriteDep],
    temps: &AccessSet,
) -> Option<Vec<(AccessSet, AccessSet, WriteDep)>> {
    if deps.len() > 1500 {
        return None;
    }
    let mut r: Vec<AccessSet> = deps.iter().map(|d| d.reads.clone()).collect();
    if !temps.is_empty() {
        loop {
            let mut changed = false;
            for i in 0..deps.len() {
                let t = r[i].subtract(&r[i].subtract(temps));
                if t.is_empty() {
                    continue;
                }
                for j in 0..deps.len() {
                    if j != i && deps[j].writes.overlaps(&t) {
                        let u = r[i].union(&r[j]);
                        if u != r[i] {
                            r[i] = u;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
    }
    Some(
        deps.iter()
            .zip(r)
            .map(|(d, r)| {
                // the bit-for-bit reads survive only when they do not go through a temporary
                let split = d.aligned.iter().all(|(s, _)| !temps.touches(*s)) && d.reads == r;
                let mut d2 = d.clone();
                if split {
                    d2.rest = d.rest.subtract(temps);
                } else {
                    d2.aligned.clear();
                    d2.rest = r.subtract(temps);
                }
                (d.writes.clone(), r.subtract(temps), d2)
            })
            .collect(),
    )
}

pub fn write_deps(env: Env<'_>, ctx: Ctx, body: &Body) -> Option<CombDeps> {
    must::deps(&Scan::new(env, ctx, body))
}

/// For each value, the values that use it as an operand, and whether a terminator uses it.
fn value_users(body: &Body) -> (Vec<Vec<ValueId>>, Vec<bool>) {
    let mut uses: Vec<Vec<ValueId>> = vec![Vec::new(); body.values.len()];
    for (id, vd) in body.values.iter_enumerated() {
        vd.op.operands(&mut |o| uses[o.index()].push(id));
    }
    let mut term_used = vec![false; body.values.len()];
    for b in body.blocks.iter() {
        b.term.operands(&mut |o| term_used[o.index()] = true);
    }
    (uses, term_used)
}

/// The part of the bits `acc` read by `v` that its users look at: `read x; extract x, c, w` with a
/// constant `c` needs only those bits, which is how a bit or field select of a whole vector or
/// packed struct is lowered. All users must be such extracts of `v` (else the whole `acc`).
fn needed_bits(
    sc: &Scan<'_>,
    users: &(Vec<Vec<ValueId>>, Vec<bool>),
    v: ValueId,
    acc: AccessSet,
) -> AccessSet {
    let (uses, term_used) = users;
    let uses = &uses[v.index()];
    if term_used[v.index()] || uses.is_empty() {
        return acc;
    }
    let mut buf = AccessBuf::default();
    for u in uses {
        let Op::Extract { value, lsb, width } = &sc.body.values[*u].op else {
            return acc;
        };
        let Some(c) = sc.cval(*lsb, 0).filter(|c| *value == v && *c >= 0) else {
            return acc;
        };
        let (lo, hi) = (c as u64, c as u64 + u64::from(*width));
        for a in acc.iter() {
            buf.push(if a.exact {
                Access {
                    lo: a.lo + lo.min(a.hi - a.lo),
                    hi: a.lo + hi.min(a.hi - a.lo),
                    ..*a
                }
            } else {
                *a
            });
        }
    }
    buf.finish()
}

/// The bit ranges of the value `v` that its users look at, following chains of constant extracts (`read f; extract
/// f, 4*a, 4; extract that, b, 1` is how `f[a][b]` of a two-dimensional packed vector is lowered), or `None` when
/// every bit may be looked at (a user that is not a constant extract of `v`, a terminator operand, no user).
fn needed_ranges(
    sc: &Scan<'_>,
    users: &(Vec<Vec<ValueId>>, Vec<bool>),
    v: ValueId,
    depth: u8,
) -> Option<Vec<(u64, u64)>> {
    let (uses, term_used) = users;
    let uses = &uses[v.index()];
    if depth > 6 || term_used[v.index()] || uses.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for u in uses {
        let Op::Extract { value, lsb, width } = &sc.body.values[*u].op else {
            return None;
        };
        let c = sc.cval(*lsb, 0).filter(|c| *value == v && *c >= 0)?;
        let (lo, hi) = (c as u64, c as u64 + u64::from(*width));
        match needed_ranges(sc, users, *u, depth + 1) {
            None => out.push((lo, hi)),
            Some(rs) => {
                for (l, h) in rs {
                    let (l2, h2) = (lo + l, (lo + h).min(hi));
                    if l2 < h2 {
                        out.push((l2, h2));
                    }
                }
            }
        }
    }
    Some(out)
}

/// [`needed_bits`] through chains of constant extracts (`CARC_NO_DEEP_NEEDED=1` keeps the single level). Only the
/// idempotence question (`Unit::covered`) uses it: the read sets the native generator marks by keep the single level.
fn needed_bits_deep(
    sc: &Scan<'_>,
    users: &(Vec<Vec<ValueId>>, Vec<bool>),
    v: ValueId,
    acc: AccessSet,
) -> AccessSet {
    if std::env::var_os("CARC_NO_DEEP_NEEDED").is_some() {
        return needed_bits(sc, users, v, acc);
    }
    let Some(rs) = needed_ranges(sc, users, v, 0) else {
        return acc;
    };
    let mut buf = AccessBuf::default();
    for (lo, hi) in rs {
        for a in acc.iter() {
            buf.push(if a.exact {
                Access {
                    lo: a.lo + lo.min(a.hi - a.lo),
                    hi: a.lo + hi.min(a.hi - a.lo),
                    ..*a
                }
            } else {
                *a
            });
        }
    }
    buf.finish()
}

/// `CARC_NARROW_READS=1`: record a constant field select of a variable as a read of only those
/// bits. Off by default: the finer read sets reorder the comb schedule and cost 19 % (EL2 dhry)
/// and 17 % (OpenTitan hello) more instructions, and the idempotence check it was added for
/// (v8-temps, `a_abstractcs`) is covered by `Unit::covered` without it.
/// On unless `CARC_NO_SLICE_MARKS=1`: also record the narrowed read sets (`Footprint::reads_nd`) so the native
/// generator can wake the readers of a wide variable by the bytes that changed.
pub fn slice_marks() -> bool {
    std::env::var_os("CARC_NO_SLICE_MARKS").is_none()
}

fn narrow_reads() -> bool {
    std::env::var_os("CARC_NARROW_READS").is_some()
}

pub fn scan_body(env: Env<'_>, ctx: Ctx, body: &Body, sums: &Summaries) -> Footprint {
    let sc = Scan::new(env, ctx, body);
    let mut bufs = Bufs::default();
    let mut fp = Footprint {
        cost: body.values.len() as u32,
        ..Default::default()
    };
    fp.flags.suspends = body.may_suspend();
    let timing = body
        .blocks
        .iter()
        .any(|b| matches!(b.term, Terminator::Delay { .. } | Terminator::Wait { .. }));
    let narrow = narrow_reads();
    let slice = slice_marks();
    let users = if narrow || slice {
        value_users(body)
    } else {
        (Vec::new(), Vec::new())
    };
    let need = if timing {
        timing_needed(body)
    } else {
        Vec::new()
    };

    // the stores of counted loops, per value of the counter (`must::loop_may_writes`)
    let lw = must::loop_may_writes(&sc);
    if let Some(l) = &lw {
        bufs.writes_b.extend_set(&l.blocking);
        bufs.writes_n.extend_set(&l.nba);
    }

    for (id, vd) in body.values.iter_enumerated() {
        match &vd.op {
            Op::Write {
                kind: WriteKind::Blocking | WriteKind::NonBlocking { .. },
                ..
            } if lw.as_ref().is_some_and(|l| l.covered[id.index()]) => {}
            Op::Read(p) => {
                let mut tmp = AccessBuf::default();
                sc.place_into(p, &mut tmp);
                let mut set = tmp.finish();
                if slice {
                    let ns = if sc.place_plain(p) && set.iter().count() == 1 {
                        needed_bits(&sc, &users, id, set.clone())
                    } else {
                        set.clone()
                    };
                    bufs.reads_nd.extend_set(&ns);
                }
                if narrow {
                    // a constant field/bit select reads only those bits (`a_abstractcs.cmderr`)
                    if sc.place_plain(p) && set.iter().count() == 1 {
                        set = needed_bits(&sc, &users, id, set);
                    }
                }
                bufs.reads_direct.extend_set(&set);
                if !timing || need[id.index()] {
                    bufs.reads_trig.extend_set(&set);
                }
            }
            Op::Write { place, kind, .. } => match kind {
                WriteKind::Blocking => sc.place_into_w(place, &mut bufs.writes_b),
                WriteKind::NonBlocking { .. } => sc.place_into_w(place, &mut bufs.writes_n),
                _ => {
                    fp.flags.forces = true;
                    sc.place_into(place, &mut bufs.forced);
                }
            },
            Op::Agg { op, target, .. } => {
                let mutator = !matches!(
                    op,
                    AggOp::Size
                        | AggOp::Exists
                        | AggOp::FirstKey
                        | AggOp::LastKey
                        | AggOp::NextKey
                        | AggOp::PrevKey
                );
                sc.place_into(target, &mut bufs.reads_direct);
                sc.place_into(target, &mut bufs.reads_nd);
                sc.place_into(target, &mut bufs.reads_trig);
                if mutator {
                    sc.place_into(target, &mut bufs.writes_b);
                }
            }
            Op::Trigger(p) | Op::NbTrigger(p) => {
                let nb = matches!(vd.op, Op::NbTrigger(_));
                sc.place_into(
                    p,
                    if nb {
                        &mut bufs.writes_n
                    } else {
                        &mut bufs.writes_b
                    },
                );
            }
            Op::Triggered(p) => {
                sc.place_into(p, &mut bufs.reads_direct);
                sc.place_into(p, &mut bufs.reads_nd);
                sc.place_into(p, &mut bufs.reads_trig);
            }
            Op::Dpi(..) => {
                fp.flags.dpi = true;
                fp.flags.dpi_call = true;
                fp.flags.side_effects = true;
            }
            Op::DpiCall { import, args } => {
                // LRM 35.5.3: only a `context` import may reach SystemVerilog state (through
                // exports), so any other import is a plain call with a side effect (`pure`,
                // LRM 35.5.2: none). A `context` import is the union of every export it can
                // call, which must all be homed in this Definition (`import_exports`); anything
                // else is opaque and keeps the unit on the kernel (`Flags::dpi`).
                fp.flags.dpi_call = true;
                let imp = env.d.imports.get(*import);
                // (`CARC_NO_DPI_SIDEFX=1`: every import a pure call, the old rule; A/B, reducers)
                let pure = imp.is_some_and(|i| i.pure_fn && !i.context)
                    || std::env::var_os("CARC_NO_DPI_SIDEFX").is_some();
                fp.flags.side_effects |= !pure;
                // A `$c` with Rust text (`--inline-rust`) gets the scoped model handle and may
                // touch any public variable: it runs on the kernel, never in static code.
                if !imp.is_some_and(|i| {
                    dpi_static_ok(&env.d.types, i) && !i.is_task && (!i.inline_rust || i.pure_fn)
                }) {
                    fp.flags.dpi = true;
                }
                match imp {
                    Some(i) if i.context || i.is_task => match import_exports(env, i) {
                        Some(keys) => {
                            if !exports_static_ok(env, &keys) {
                                fp.flags.dpi = true;
                            }
                            for k in keys {
                                fp.calls.push((k, false));
                                if let Some(s) = sums.map.get(&k) {
                                    bufs.reads_task.extend_set(&s.reads);
                                    bufs.writes_b.extend_set(&s.writes_b);
                                    bufs.writes_n.extend_set(&s.writes_n);
                                    bufs.writes_callee.extend_set(&s.writes_b);
                                    bufs.writes_callee.extend_set(&s.writes_n);
                                    fp.flags.merge(s.flags);
                                    // Static code has no `Context`: an export that prints or
                                    // finishes (directly or by calls) stays on the kernel.
                                    if s.flags.side_effects {
                                        fp.flags.dpi = true;
                                    }
                                }
                            }
                        }
                        None => {
                            fp.flags.dpi = true;
                            fp.flags.opaque_calls = true;
                        }
                    },
                    Some(_) => {}
                    None => {
                        fp.flags.dpi = true;
                        fp.flags.opaque_calls = true;
                    }
                }
                // The by-pointer arguments are conservatively both read and written.
                for a in args {
                    if let Arg::Place(p) = a {
                        sc.place_into(p, &mut bufs.writes_b);
                        sc.place_into(p, &mut bufs.reads_direct);
                        sc.place_into(p, &mut bufs.reads_nd);
                        sc.place_into(p, &mut bufs.reads_trig);
                    }
                }
            }
            Op::New { .. } => fp.flags.side_effects = true,
            Op::Disable(_) => {
                fp.flags.side_effects = true;
                fp.flags.forks = true;
            }
            Op::ScopeLeave(_) => {}
            Op::SysCall(f, args) => {
                if !pure_sysfn(f) {
                    fp.flags.side_effects = true;
                }
                if matches!(
                    f,
                    SysFn::Finish { .. }
                        | SysFn::Stop { .. }
                        | SysFn::Severity {
                            sev: Severity::Fatal,
                            ..
                        }
                ) {
                    fp.flags.finishes = true;
                }
                for a in args {
                    if let Arg::Place(p) = a {
                        match f {
                            SysFn::ReadMem { .. } | SysFn::ValuePlusargs { .. } => {
                                sc.place_into(p, &mut bufs.writes_b)
                            }
                            SysFn::Random | SysFn::Urandom => {
                                sc.place_into(p, &mut bufs.writes_b);
                                sc.place_into(p, &mut bufs.reads_direct);
                                sc.place_into(p, &mut bufs.reads_nd);
                                sc.place_into(p, &mut bufs.reads_trig);
                            }
                            _ => {
                                sc.place_into(p, &mut bufs.reads_direct);
                                sc.place_into(p, &mut bufs.reads_nd);
                                sc.place_into(p, &mut bufs.reads_trig);
                            }
                        }
                    }
                }
            }
            Op::Call { callee, args } => {
                let key = match callee {
                    Callee::Func(f) => Some(FKey(ctx, *f)),
                    Callee::Pkg(p, f) => Some(FKey(Ctx::Pkg(*p), *f)),
                    _ => None,
                };
                let sum = key.and_then(|k| sums.map.get(&k));
                if key.is_none() {
                    fp.flags.opaque_calls = true;
                    fp.flags.side_effects = true;
                }
                if let Some(k) = key {
                    let is_fn = sum.map_or_else(
                        || {
                            env.func(k)
                                .is_some_and(|(f, _)| f.kind == FuncKind::Function)
                        },
                        |s| s.is_function,
                    );
                    fp.calls.push((k, is_fn));
                    if let Some(s) = sum {
                        if is_fn {
                            bufs.reads_fn.extend_set(&s.reads);
                        } else {
                            bufs.reads_task.extend_set(&s.reads);
                        }
                        bufs.writes_b.extend_set(&s.writes_b);
                        bufs.writes_n.extend_set(&s.writes_n);
                        bufs.writes_callee.extend_set(&s.writes_b);
                        bufs.writes_callee.extend_set(&s.writes_n);
                        fp.flags.merge(s.flags);
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    if let Arg::Place(p) = a {
                        let dir = sum
                            .and_then(|s| s.dirs.get(i).copied())
                            .or(if key.is_some() {
                                None
                            } else {
                                Some(ArgDir::Inout)
                            })
                            .unwrap_or(ArgDir::Input);
                        let rd = !matches!(dir, ArgDir::Output);
                        let wr = !matches!(dir, ArgDir::Input);
                        if rd {
                            sc.place_into(p, &mut bufs.reads_direct);
                            sc.place_into(p, &mut bufs.reads_nd);
                            sc.place_into(p, &mut bufs.reads_trig);
                        }
                        if wr {
                            sc.place_into(p, &mut bufs.writes_b);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for b in body.blocks.iter() {
        match &b.term {
            Terminator::Wait { event, .. } => {
                for t in &event.terms {
                    let acc = sc.place_set(&t.place);
                    let iff_reads = t
                        .iff
                        .map_or_else(AccessSet::new, |ib| scan_aux(env, ctx, ib, sums));
                    // The wait observes its event cells (LRM 9.4.2: the process resumes on their
                    // change): dead-logic elimination must keep the combinational step that
                    // drives them, also when the wait sits in a task the process calls (a
                    // function summary carries `reads_direct` to its callers). Without this the
                    // port copy `ifc.clk = clk` of an interface whose only reader is such a
                    // wait was dropped, and the waiter never woke (lane v8-calhang).
                    bufs.reads_direct.extend_set(&acc);
                    bufs.reads_nd.extend_set(&acc);
                    bufs.reads_direct.extend_set(&iff_reads);
                    bufs.reads_nd.extend_set(&iff_reads);
                    fp.watches.push(Watch {
                        edge: t.edge,
                        acc,
                        iff_reads,
                    });
                }
            }
            Terminator::WaitCond { cond_body, .. } => {
                let acc = scan_aux(env, ctx, *cond_body, sums);
                // The condition is read by the process: a net it reads is observed (dead-logic
                // elimination would otherwise drop the combinational step that drives it).
                bufs.reads_direct.extend_set(&acc);
                bufs.reads_nd.extend_set(&acc);
                fp.watches.push(Watch {
                    edge: Edge::Change,
                    acc,
                    iff_reads: AccessSet::new(),
                });
            }
            Terminator::Fork { .. } | Terminator::ScopeEnter { .. } => fp.flags.forks = true,
            Terminator::Finish(_) => fp.flags.finishes = true,
            _ => {}
        }
    }
    fp.reads_direct = bufs.reads_direct.finish();
    fp.reads_trig = bufs.reads_trig.finish();
    fp.reads_nd = bufs.reads_nd.finish();
    fp.reads_fn = bufs.reads_fn.finish();
    fp.reads_task = bufs.reads_task.finish();
    fp.writes_b = bufs.writes_b.finish();
    fp.writes_n = bufs.writes_n.finish();
    fp.forced = bufs.forced.finish();
    fp.writes_callee = bufs.writes_callee.finish();
    fp
}

/// Reads of an auxiliary body (an `iff` guard or a `wait (cond)` body) of the same context.
fn scan_aux(env: Env<'_>, ctx: Ctx, id: BodyId, sums: &Summaries) -> AccessSet {
    let bodies = match ctx {
        Ctx::Def => &env.d.defs[env.def].bodies,
        Ctx::Pkg(p) => &env.d.packages[p].bodies,
    };
    let Some(b) = bodies.get(id) else {
        return AccessSet::new();
    };
    let fp = scan_body(env, ctx, b, sums);
    fp.reads_all()
}

/// Discover every function reachable from `roots` (bodies and the context they live in).
pub fn discover_funcs(env: Env<'_>, roots: &[(&Body, Ctx)]) -> Vec<FKey> {
    let mut order: Vec<FKey> = Vec::new();
    let mut seen: HashMap<FKey, ()> = HashMap::new();
    let mut work: Vec<(FKey, bool)> = Vec::new();
    for (b, c) in roots {
        callees(env, b, *c, &mut work);
    }
    while let Some((k, _)) = work.pop() {
        if seen.insert(k, ()).is_some() {
            continue;
        }
        let Some((_, body)) = env.func(k) else {
            continue;
        };
        order.push(k);
        callees(env, body, k.0, &mut work);
    }
    order
}

/// Scan every discovered function and iterate the summaries to a fixpoint.
pub fn solve_summaries(env: Env<'_>, order: &[FKey]) -> Summaries {
    let mut sums = Summaries::default();
    let mut direct: Vec<(FKey, Footprint, Vec<ArgDir>, bool)> = Vec::new();
    let empty = Summaries::default();
    for &k in order {
        let Some((f, body)) = env.func(k) else {
            continue;
        };
        let fp = scan_body(env, k.0, body, &empty);
        let dirs: Vec<ArgDir> = body
            .params
            .iter()
            .map(|l| body.locals[*l].dir.unwrap_or(ArgDir::Input))
            .collect();
        sums.map.insert(
            k,
            FuncSummary {
                is_function: f.kind == FuncKind::Function,
                dirs: dirs.clone(),
                ..Default::default()
            },
        );
        direct.push((k, fp, dirs, f.kind == FuncKind::Function));
    }
    // Fixpoint.
    let mut changed = true;
    let mut rounds = 0;
    while changed && rounds <= direct.len() + 1 {
        changed = false;
        rounds += 1;
        for (k, fp, dirs, isf) in &direct {
            let mut reads = AccessBuf::default();
            let mut wb = AccessBuf::default();
            let mut wn = AccessBuf::default();
            reads.extend_set(&fp.reads_direct);
            wb.extend_set(&fp.writes_b);
            wn.extend_set(&fp.writes_n);
            let mut flags = fp.flags;
            for (ck, _) in &fp.calls {
                if let Some(s) = sums.map.get(ck) {
                    reads.extend_set(&s.reads);
                    wb.extend_set(&s.writes_b);
                    wn.extend_set(&s.writes_n);
                    flags.merge(s.flags);
                }
            }
            let ns = FuncSummary {
                is_function: *isf,
                reads: reads.finish(),
                writes_b: wb.finish(),
                writes_n: wn.finish(),
                flags,
                dirs: dirs.clone(),
            };
            let old = &sums.map[k];
            if old.reads != ns.reads
                || old.writes_b != ns.writes_b
                || old.writes_n != ns.writes_n
                || old.flags != ns.flags
            {
                changed = true;
            }
            sums.map.insert(*k, ns);
        }
    }
    sums
}

/// Resolve the terms of an explicit event control (`Sensitivity::Explicit`, or the `Wait` at the
/// head of an `always`) to storage. Constants of `body` are used to fold index values.
pub fn event_watches(
    env: Env<'_>,
    ctx: Ctx,
    body: &Body,
    ev: &EventExpr,
    sums: &Summaries,
) -> Vec<Watch> {
    let sc = Scan::new(env, ctx, body);
    ev.terms
        .iter()
        .map(|t| Watch {
            edge: t.edge,
            acc: sc.place_set(&t.place),
            iff_reads: t
                .iff
                .map_or_else(AccessSet::new, |ib| scan_aux(env, ctx, ib, sums)),
        })
        .collect()
}

/// Footprint of the reads of the value `v` (its operand cone): which storage decides it.
pub fn value_cone_reads(
    env: Env<'_>,
    ctx: Ctx,
    body: &Body,
    v: ValueId,
    _sums: &Summaries,
) -> AccessSet {
    let sc = Scan::new(env, ctx, body);
    let mut seen = vec![false; body.values.len()];
    let mut work = vec![v];
    let mut buf = AccessBuf::default();
    while let Some(x) = work.pop() {
        if std::mem::replace(&mut seen[x.index()], true) {
            continue;
        }
        let op = &body.values[x].op;
        if let Op::Read(p) = op {
            sc.place_into(p, &mut buf);
        }
        op.operands(&mut |o| work.push(o));
    }
    buf.finish()
}

/// [`static_locals_fresh`] for a body in a design, with a data-flow fallback: every non-input
/// local is definitely assigned (whole) on every path before any read of it, so the value a static
/// function keeps between calls (LRM 13.3.1) is never observed. The entry-block rule above covers
/// straight-line code; this one covers locals assigned inside `for` initialisers and branches
/// (`for (i = a; ..)`, `if (..) begin bit [38:0] data; data = ..`) and by output arguments of
/// calls. A call argument whose direction is not known counts as a read.
/// `CARC_NO_STATIC_FLOW=1` switches the fallback off (A/B runs).
pub fn static_locals_fresh_in(d: &Design, def: DefId, pkg: Option<PkgId>, body: &Body) -> bool {
    if static_locals_fresh(&d.types, body) {
        return true;
    }
    if std::env::var_os("CARC_NO_STATIC_FLOW").is_some() {
        return false;
    }
    let n = body.locals.len();
    let local_of = |p: &Place| match p.root() {
        Some(Place::Local(l)) => Some(l.index()),
        _ => None,
    };
    // locals that need a definite assignment before their first read
    let needs: Vec<bool> = body
        .locals
        .iter_enumerated()
        .map(|(id, l)| match l.dir {
            Some(ArgDir::Input | ArgDir::Inout) => false,
            None => !body.params.contains(&id),
            _ => true,
        })
        .collect();
    let callee_dirs = |callee: &Callee| -> Option<Vec<Option<ArgDir>>> {
        let (p, f) = match (callee, pkg) {
            (Callee::Func(f), None) => (None, f),
            (Callee::Func(f), Some(p)) => (Some(p), f),
            (Callee::Pkg(p, f), _) => (Some(*p), f),
            _ => return None,
        };
        let (func, bodies) = match p {
            None => (&d.defs[def].funcs[*f], &d.defs[def].bodies),
            Some(p) => (&d.packages[p].funcs[*f], &d.packages[p].bodies),
        };
        let cb = &bodies[func.body];
        Some(cb.params.iter().map(|p| cb.locals[*p].dir).collect())
    };
    // one block: apply its ops to `set`; false if a needing local is read before assigned
    let step = |b: &Block, set: &mut Vec<bool>, check: bool| -> bool {
        for v in &b.ops {
            match &body.values[*v].op {
                Op::Write {
                    place: Place::Local(l),
                    kind: WriteKind::Blocking,
                    ..
                } => set[l.index()] = true,
                Op::Read(p) => {
                    if let Some(l) = local_of(p)
                        && check
                        && needs[l]
                        && !set[l]
                    {
                        return false;
                    }
                }
                Op::Call { callee, args } => {
                    let dirs = callee_dirs(callee);
                    for (k, a) in args.iter().enumerate() {
                        let Arg::Place(p) = a else { continue };
                        let Some(l) = local_of(p) else { continue };
                        let dir = dirs.as_ref().and_then(|ds| ds.get(k).copied().flatten());
                        match (dir, p) {
                            (Some(ArgDir::Output), Place::Local(_)) => set[l] = true,
                            _ => {
                                if check && needs[l] && !set[l] {
                                    return false;
                                }
                            }
                        }
                    }
                }
                Op::DpiCall { args, .. } => {
                    for a in args {
                        if let Arg::Place(p) = a
                            && let Some(l) = local_of(p)
                            && check
                            && needs[l]
                            && !set[l]
                        {
                            return false;
                        }
                    }
                }
                _ => {}
            }
        }
        true
    };
    // must-assigned sets at block entry: the intersection over the predecessors
    let nb = body.blocks.len();
    let mut inn: Vec<Option<Vec<bool>>> = vec![None; nb];
    inn[body.entry.index()] = Some(vec![false; n]);
    let mut work = vec![body.entry];
    while let Some(b) = work.pop() {
        let mut out = inn[b.index()].clone().expect("entry set");
        step(&body.blocks[b], &mut out, false);
        for s in body.blocks[b].term.successors() {
            let changed = match &mut inn[s.index()] {
                slot @ None => {
                    *slot = Some(out.clone());
                    true
                }
                Some(cur) => {
                    let mut ch = false;
                    for (c, o) in cur.iter_mut().zip(&out) {
                        if *c && !*o {
                            *c = false;
                            ch = true;
                        }
                    }
                    ch
                }
            };
            if changed {
                work.push(s);
            }
        }
    }
    for (b, set) in inn.iter().enumerate() {
        let Some(set) = set else { continue };
        let blk = &body.blocks[BlockId::new(b)];
        let mut cur = set.clone();
        if !step(blk, &mut cur, true) {
            return false;
        }
        // outputs are copied out at every return
        if matches!(blk.term, Terminator::Return(_))
            && body
                .locals
                .iter_enumerated()
                .any(|(id, l)| matches!(l.dir, Some(ArgDir::Output)) && !cur[id.index()])
        {
            return false;
        }
    }
    true
}
