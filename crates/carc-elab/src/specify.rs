// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Specify blocks (IEEE 1800-2023 clause 30): module path delays.
//!
//! A path destination `y` keeps its port variable (the name the parent, hierarchical references
//! and the trace see) but the module's own logic drives and reads a hidden variable `y.__Vpd`.
//! Two synthesised processes sit between them:
//!
//! * the scheduler (`Item::PathSched`) records when each path source last changed, and when the
//!   hidden variable changes it selects the delay of the active paths (30.5.3, 30.5.1, 30.5.2),
//!   subtracts the time the distributed delays already took (30.6: the larger of the two
//!   applies) and schedules the update; a still pending update is cancelled (30.7: inertial
//!   pulse rejection);
//! * the lander (`Item::PathLand`) applies a scheduled update to the port variable when it
//!   matures, unless it was cancelled.
//!
//! The delays live in per-instance real variables so that an SDF annotation (clause 32) can
//! change them.

use sv_lang::Symbol as SSym;
use crate::expr::Lower;
use crate::expr::Cx;
use carc_ir::{
    Idx, BinOp, Body, BodyBuilder, Const, Edge, EventExpr, EventTerm, Op, Place, ProcKind, RealBinOp,
    Sensitivity, SysFn, TypeId, TypeTable, ValueId, VarId, WriteKind,
};
use sv_lang::{EdgeKind, Expression, SymbolId};

/// One distinct path source: an input terminal and the edge its paths are sensitive to.
pub(crate) struct Src<'d> {
    pub expr: Expression<'d>,
    pub sym: Option<SymbolId>,
    pub edge: EdgeKind,
    /// Value of the source at the previous evaluation, to detect its events.
    pub prev: VarId,
    pub pty: TypeId,
    /// Time of the last event, in the module's time unit (a very negative value before any).
    pub ts: VarId,
}

/// One module path declaration as seen by one destination.
pub(crate) struct SpecPath<'d> {
    /// The delay slots (1, 2, 3, 6 or 12 reals), in declaration order.
    pub slots: Vec<VarId>,
    pub cond: Option<Expression<'d>>,
    pub ifnone: bool,
}

/// A (source, path) pair of a destination.
pub(crate) struct Leg {
    pub path: usize,
    pub src: usize,
}

/// A module path destination.
pub(crate) struct SpecDest<'d> {
    pub port: VarId,
    pub int: VarId,
    pub ty: TypeId,
    pub width: u32,
    pub srcs: Vec<Src<'d>>,
    pub paths: Vec<SpecPath<'d>>,
    pub legs: Vec<Leg>,
    /// The hidden variable's value at the previous evaluation.
    pub yprev: VarId,
    /// `{token, value}` of the update that matures last.
    pub yq: VarId,
    /// Tokens handed out so far.
    pub ctr: VarId,
    /// Updates with a token below this are cancelled.
    pub live: VarId,
    /// Time the latest scheduled update matures (the module's time unit).
    pub pend: VarId,
}

/// The transitions of Table 30-2, in the order of the twelve-value form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tr {
    T01,
    T10,
    T0z,
    Tz1,
    T1z,
    Tz0,
    T0x,
    Tx1,
    T1x,
    Tx0,
    Txz,
    Tzx,
}

const ALL_TR: [Tr; 12] = [
    Tr::T01,
    Tr::T10,
    Tr::T0z,
    Tr::Tz1,
    Tr::T1z,
    Tr::Tz0,
    Tr::T0x,
    Tr::Tx1,
    Tr::T1x,
    Tr::Tx0,
    Tr::Txz,
    Tr::Tzx,
];

/// A delay of one transition as a function of the declared slots.
#[derive(Clone, Copy, Debug)]
enum DExpr {
    Slot(usize),
    Min(usize, usize),
    Max(usize, usize),
}

/// The slot (or derived value) of transition `t` for a list of `n` declared delays
/// (Table 30-2, Table 30-3).
fn tr_expr(n: usize, t: Tr) -> DExpr {
    use DExpr::*;
    use Tr::*;
    // the six explicit transitions, by the number of declared values
    let base = |t: Tr| -> usize {
        match (n, t) {
            (1, _) => 0,
            (2, T01 | T0z | Tz1) => 0,
            (2, _) => 1,
            (3, T01 | Tz1) => 0,
            (3, T10 | Tz0) => 1,
            (3, _) => 2,
            (_, T01) => 0,
            (_, T10) => 1,
            (_, T0z) => 2,
            (_, Tz1) => 3,
            (_, T1z) => 4,
            (_, Tz0) => 5,
            _ => 0,
        }
    };
    match t {
        T01 | T10 | T0z | Tz1 | T1z | Tz0 => Slot(base(t)),
        _ if n == 12 => Slot(match t {
            T0x => 6,
            Tx1 => 7,
            T1x => 8,
            Tx0 => 9,
            Txz => 10,
            _ => 11,
        }),
        T0x => Min(base(T0z), base(T01)),
        T1x => Min(base(T1z), base(T10)),
        Tzx => Min(base(Tz1), base(Tz0)),
        Tx0 => Max(base(Tz0), base(T10)),
        Tx1 => Max(base(Tz1), base(T01)),
        Txz => Max(base(T1z), base(T0z)),
    }
}

/// Nonnegative real value of a constant delay expression, or `None`.
pub(crate) fn const_delay(e: Expression<'_>) -> Option<f64> {
    use sv_lang::ConstantValue as CV;
    let one = |c: &CV| -> Option<f64> {
        if let Some(r) = c.as_f64() {
            return Some(r);
        }
        let i = c.as_integer()?;
        i.as_i64().map(|v| v as f64)
    };
    // `min:typ:max` (11.11): the typical value
    if e.kind() == sv_lang_kinds::ExpressionKind::MinTypMax && e.operands().len() == 3 {
        return const_delay(e.operands()[1]);
    }
    let c = e.constant_value()?;
    one(&c)
}


/// The terminals of every path declaration naming an output: `(path, destination symbol)`.
pub(crate) fn path_outputs<'d>(body: SSym<'d>) -> Vec<(SSym<'d>, SSym<'d>)> {
    let mut out = Vec::new();
    for m in body.members() {
        if m.kind() != sv_lang_kinds::SymbolKind::SpecifyBlock {
            continue;
        }
        for p in m.members() {
            if p.kind() != sv_lang_kinds::SymbolKind::TimingPath {
                continue;
            }
            for o in p.timing_path_outputs() {
                if o.kind() == sv_lang_kinds::ExpressionKind::NamedValue
                    && let Some(s) = o.referenced_symbol()
                {
                    out.push((p, s));
                }
            }
        }
    }
    out
}

pub(crate) fn debug_dump(body: SSym<'_>) {
    for m in body.members() {
        if m.kind() != sv_lang_kinds::SymbolKind::SpecifyBlock {
            continue;
        }
        for p in m.members() {
            eprintln!(
                "spec member {:?} sd={} cond={} dl={:?}",
                p.kind(),
                p.timing_path_is_state_dependent(),
                p.timing_path_condition_expr().is_some(),
                p.timing_path_delays().map(const_delay).collect::<Vec<_>>()
            );
        }
    }
}

type Lw<'x, 'a, 'd, 't> = Lower<'x, 'a, 'd, 't>;

/// `if cond { f }` at the current block.
fn if_then<'x, 'a, 'd, 't>(
    lw: &mut Lw<'x, 'a, 'd, 't>,
    cond: ValueId,
    f: impl FnOnce(&mut Lw<'x, 'a, 'd, 't>),
) {
    let (then, join) = (lw.b.new_block(), lw.b.new_block());
    lw.b.branch(cond, then, join);
    lw.b.switch_to(then);
    f(lw);
    lw.b.jump(join);
    lw.b.switch_to(join);
}

fn rd(lw: &mut Lw<'_, '_, '_, '_>, v: VarId, ty: TypeId) -> ValueId {
    lw.b.read(Place::Var(v), ty)
}

fn rbin(lw: &mut Lw<'_, '_, '_, '_>, op: RealBinOp, a: ValueId, b: ValueId) -> ValueId {
    let ty = if op.is_predicate() {
        lw.b.types().bits(1, false, false)
    } else {
        lw.b.types().real()
    };
    lw.b.emit(ty, Op::RealBin(op, a, b))
}

fn rconst(lw: &mut Lw<'_, '_, '_, '_>, x: f64) -> ValueId {
    let t = lw.b.types().real();
    lw.b.konst(t, Const::Real(x))
}

/// `min`/`max` of two reals.
fn rsel(lw: &mut Lw<'_, '_, '_, '_>, a: ValueId, b: ValueId, min: bool) -> ValueId {
    let real = lw.b.types().real();
    let res = lw.b.local("$sel", real);
    lw.b.assign(Place::Local(res), a);
    let c = rbin(lw, if min { RealBinOp::Lt } else { RealBinOp::Gt }, b, a);
    if_then(lw, c, |lw| {
        lw.b.assign(Place::Local(res), b);
    });
    lw.b.read(Place::Local(res), real)
}

/// The delay of the output transition `old -> new` under the declared slots of a path.
fn trans_delay(
    lw: &mut Lw<'_, '_, '_, '_>,
    slots: &[VarId],
    old: ValueId,
    new: ValueId,
    w: u32,
) -> ValueId {
    let real = lw.b.types().real();
    let n = slots.len();
    let res = lw.b.local("$pdly", real);
    let join = lw.b.new_block();
    let val = |lw: &mut Lw<'_, '_, '_, '_>, d: DExpr| -> ValueId {
        match d {
            DExpr::Slot(i) => rd(lw, slots[i], real),
            DExpr::Min(i, j) => {
                let (a, b) = (rd(lw, slots[i], real), rd(lw, slots[j], real));
                rsel(lw, a, b, true)
            }
            DExpr::Max(i, j) => {
                let (a, b) = (rd(lw, slots[i], real), rd(lw, slots[j], real));
                rsel(lw, a, b, false)
            }
        }
    };
    let arm = |lw: &mut Lw<'_, '_, '_, '_>, c: ValueId, d: DExpr| {
        let (then, next) = (lw.b.new_block(), lw.b.new_block());
        lw.b.branch(c, then, next);
        lw.b.switch_to(then);
        let v = val(lw, d);
        lw.b.assign(Place::Local(res), v);
        lw.b.jump(join);
        lw.b.switch_to(next);
    };
    if n == 1 {
        let v = val(lw, DExpr::Slot(0));
        lw.b.assign(Place::Local(res), v);
        lw.b.jump(join);
    } else if w == 1 {
        let class = |lw: &mut Lw<'_, '_, '_, '_>, v: ValueId| -> ValueId {
            // 0: '0', 1: '1', 2: 'z', 3: 'x'
            let c0 = lw.b.lit("1'b0");
            let c1 = lw.b.lit("1'b1");
            let cz = lw.b.lit("1'bz");
            let e0 = lw.b.bin(BinOp::CaseEq, v, c0);
            let e1 = lw.b.bin(BinOp::CaseEq, v, c1);
            let ez = lw.b.bin(BinOp::CaseEq, v, cz);
            let (k0, k1, k2, k3) = (
                lw.b.uint(2, 0),
                lw.b.uint(2, 1),
                lw.b.uint(2, 2),
                lw.b.uint(2, 3),
            );
            let m2 = lw.b.mux(ez, k2, k3);
            let m1 = lw.b.mux(e1, k1, m2);
            lw.b.mux(e0, k0, m1)
        };
        let (oc, nc) = (class(lw, old), class(lw, new));
        let fourx = lw.b.uint(4, 4);
        let ocx = lw.b.zext(oc, 4);
        let ocs = lw.b.bin(BinOp::Mul, ocx, fourx);
        let ncx = lw.b.zext(nc, 4);
        let code = lw.b.bin(BinOp::Add, ocs, ncx);
        for t in ALL_TR {
            let (o, nn) = match t {
                Tr::T01 => (0, 1),
                Tr::T10 => (1, 0),
                Tr::T0z => (0, 2),
                Tr::Tz1 => (2, 1),
                Tr::T1z => (1, 2),
                Tr::Tz0 => (2, 0),
                Tr::T0x => (0, 3),
                Tr::Tx1 => (3, 1),
                Tr::T1x => (1, 3),
                Tr::Tx0 => (3, 0),
                Tr::Txz => (3, 2),
                Tr::Tzx => (2, 3),
            };
            let k = lw.b.uint(4, o * 4 + nn);
            let c = lw.b.bin(BinOp::Eq, code, k);
            arm(lw, c, tr_expr(n, t));
        }
        let v = val(lw, DExpr::Slot(0));
        lw.b.assign(Place::Local(res), v);
        lw.b.jump(join);
    } else {
        // a vector: falls when it becomes all zero, turns off when it becomes all z, else rises
        let zero = lw.b.lit(&format!("{w}'b{}", "0".repeat(w as usize)));
        let allz = lw.b.lit(&format!("{w}'b{}", "z".repeat(w as usize)));
        let nz = lw.b.bin(BinOp::CaseEq, new, zero);
        let nzz = lw.b.bin(BinOp::CaseEq, new, allz);
        let _ = old;
        arm(lw, nz, tr_expr(n, Tr::T10));
        arm(lw, nzz, tr_expr(n, Tr::T0z));
        let v = val(lw, tr_expr(n, Tr::T01));
        lw.b.assign(Place::Local(res), v);
        lw.b.jump(join);
    }
    lw.b.switch_to(join);
    lw.b.read(Place::Local(res), real)
}

/// The edge `src.edge` between `prev` and `cur` (the least significant bits), LRM 9.4.2.
fn edge_event(lw: &mut Lw<'_, '_, '_, '_>, edge: EdgeKind, prev: ValueId, cur: ValueId) -> ValueId {
    let z32 = lw.b.uint(32, 0);
    let p0 = lw.b.extract(prev, z32, 1);
    let c0 = lw.b.extract(cur, z32, 1);
    let l0 = lw.b.lit("1'b0");
    let l1 = lw.b.lit("1'b1");
    let (hi, lo) = if edge == EdgeKind::PosEdge {
        (l1, l0)
    } else {
        (l0, l1)
    };
    // posedge: 0 -> {1,x,z}, {x,z} -> 1; negedge mirrors it
    let a = lw.b.bin(BinOp::CaseEq, p0, lo);
    let b = lw.b.bin(BinOp::CaseNe, c0, lo);
    let ab = lw.b.bin(BinOp::LogAnd, a, b);
    let c = lw.b.bin(BinOp::CaseEq, c0, hi);
    let d = lw.b.bin(BinOp::CaseNe, p0, hi);
    let cd = lw.b.bin(BinOp::LogAnd, c, d);
    lw.b.bin(BinOp::LogOr, ab, cd)
}

/// The scheduler process of path destination `k` (`Item::PathSched`).
pub(crate) fn lower_path_sched<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    let info = cx.info();
    let d = &info.pdests[k];
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let real = lw.b.types().real();
    let bit = lw.b.types().bits(1, false, false);
    let u32t = lw.b.types().bits(32, false, false);
    let now = lw.sys_emit(real, SysFn::RealTime, vec![]);
    // 1. when did each source last have its event?
    let mut terms = Vec::new();
    for s in &d.srcs {
        let Some((place, _)) = lw.place(s.expr) else {
            lw.b.ret(None);
            return (ProcKind::Always, Sensitivity::None, lw.b.finish());
        };
        terms.push(EventTerm {
            edge: Edge::Change,
            place,
            iff: None,
        });
        let cur = lw.expr(s.expr);
        let cur = lw.fit(cur, s.pty);
        let prev = rd(&mut lw, s.prev, s.pty);
        let neq = lw.b.bin(BinOp::CaseNe, cur, prev);
        let (ts, edge) = (s.ts, s.edge);
        if_then(&mut lw, neq, |lw| {
            if edge == EdgeKind::PosEdge || edge == EdgeKind::NegEdge {
                let ev = edge_event(lw, edge, prev, cur);
                if_then(lw, ev, |lw| {
                    lw.b.assign(Place::Var(ts), now);
                });
            } else {
                lw.b.assign(Place::Var(ts), now);
            }
        });
        lw.b.assign(Place::Var(s.prev), cur);
    }
    terms.push(EventTerm {
        edge: Edge::Change,
        place: Place::Var(d.int),
        iff: None,
    });
    // 2. did the module's own logic change the output?
    let yn = rd(&mut lw, d.int, d.ty);
    let ypv = rd(&mut lw, d.yprev, d.ty);
    let neq = lw.b.bin(BinOp::CaseNe, yn, ypv);
    if_then(&mut lw, neq, |lw| {
        lw.b.assign(Place::Var(d.yprev), yn);
        // which paths are active (30.5.3)
        let mut condv: Vec<ValueId> = Vec::new();
        for (li, leg) in d.legs.iter().enumerate() {
            let p = &d.paths[leg.path];
            let one = lw.b.uint(1, 1);
            let c = match (p.cond, p.ifnone) {
                (Some(c), _) => {
                    let v = lw.expr(c);
                    lw.cond_bit(v)
                }
                (None, true) => {
                    // no other conditional path from this source to the output holds
                    let mut any = lw.b.uint(1, 0);
                    for (lj, other) in d.legs.iter().enumerate() {
                        if lj != li
                            && other.src == leg.src
                            && !d.paths[other.path].ifnone
                            && d.paths[other.path].cond.is_some()
                        {
                            any = lw.b.bin(BinOp::LogOr, any, condv[lj]);
                        }
                    }
                    lw.b.un(carc_ir::UnOp::LogNot, any)
                }
                (None, false) => one,
            };
            let _ = bit;
            condv.push(c);
        }
        let tmax = lw.b.local("$tmax", real);
        let m1 = rconst(lw, -1.0);
        lw.b.assign(Place::Local(tmax), m1);
        for (li, leg) in d.legs.iter().enumerate() {
            let ts = rd(lw, d.srcs[leg.src].ts, real);
            let cur = lw.b.read(Place::Local(tmax), real);
            let gt = rbin(lw, RealBinOp::Gt, ts, cur);
            let c = lw.b.bin(BinOp::LogAnd, condv[li], gt);
            if_then(lw, c, |lw| {
                lw.b.assign(Place::Local(tmax), ts);
            });
        }
        let tm = lw.b.read(Place::Local(tmax), real);
        let dsel = lw.b.local("$dsel", real);
        let big = rconst(lw, 1.0e300);
        lw.b.assign(Place::Local(dsel), big);
        for (li, leg) in d.legs.iter().enumerate() {
            let p = &d.paths[leg.path];
            let ts = rd(lw, d.srcs[leg.src].ts, real);
            let same = rbin(lw, RealBinOp::Eq, ts, tm);
            let c = lw.b.bin(BinOp::LogAnd, condv[li], same);
            if_then(lw, c, |lw| {
                let dl = trans_delay(lw, &p.slots, ypv, yn, d.width);
                let cur = lw.b.read(Place::Local(dsel), real);
                let lt = rbin(lw, RealBinOp::Lt, dl, cur);
                if_then(lw, lt, |lw| {
                    lw.b.assign(Place::Local(dsel), dl);
                });
            });
        }
        // the time left: the module path delay counts from the source event, the distributed
        // delays have used up part of it already (30.6)
        let rem = lw.b.local("$rem", real);
        let zero = rconst(lw, 0.0);
        lw.b.assign(Place::Local(rem), zero);
        let zr = rconst(lw, 0.0);
        let seen = rbin(lw, RealBinOp::Ge, tm, zr);
        if_then(lw, seen, |lw| {
            let ds = lw.b.read(Place::Local(dsel), real);
            let due = rbin(lw, RealBinOp::Add, tm, ds);
            let left = rbin(lw, RealBinOp::Sub, due, now);
            let z = rconst(lw, 0.0);
            let pos = rbin(lw, RealBinOp::Gt, left, z);
            if_then(lw, pos, |lw| {
                lw.b.assign(Place::Local(rem), left);
            });
        });
        let remv = lw.b.read(Place::Local(rem), real);
        let z = rconst(lw, 0.0);
        let immediate = rbin(lw, RealBinOp::Le, remv, z);
        let ctr = rd(lw, d.ctr, u32t);
        let one = lw.b.uint(32, 1);
        let tok = lw.b.bin(BinOp::Add, ctr, one);
        lw.b.assign(Place::Var(d.ctr), tok);
        let packed = lw.b.concat(&[tok, yn]);
        let qty = info.var_ty[d.yq.index()];
        let packed = lw.fit(packed, qty);
        let (imm, del, join) = (lw.b.new_block(), lw.b.new_block(), lw.b.new_block());
        lw.b.branch(immediate, imm, del);
        lw.b.switch_to(imm);
        // the update is due now: it overtakes everything still pending
        lw.b.assign(Place::Var(d.live), tok);
        lw.b.assign(Place::Var(d.yq), packed);
        let m1 = rconst(lw, -1.0);
        lw.b.assign(Place::Var(d.pend), m1);
        lw.b.jump(join);
        lw.b.switch_to(del);
        // a transition still pending when this one is scheduled forms a pulse narrower than
        // the delay: the earlier one is cancelled (30.7, default pulse limits)
        let pend = rd(lw, d.pend, real);
        let unmatured = rbin(lw, RealBinOp::Gt, pend, now);
        if_then(lw, unmatured, |lw| {
            lw.b.assign(Place::Var(d.live), tok);
        });
        lw.b.write(
            Place::Var(d.yq),
            packed,
            WriteKind::NonBlocking { delay: Some(remv) },
        );
        let at = rbin(lw, RealBinOp::Add, now, remv);
        lw.b.assign(Place::Var(d.pend), at);
        lw.b.jump(join);
        lw.b.switch_to(join);
    });
    let done = lw.b.new_block();
    lw.b.wait(EventExpr { terms }, done);
    lw.b.switch_to(done);
    lw.b.ret(None);
    (ProcKind::Always, Sensitivity::None, lw.b.finish())
}

/// The lander process of path destination `k` (`Item::PathLand`): the update that matured drives
/// the port, unless a later one cancelled it.
pub(crate) fn lower_path_land<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    let info = cx.info();
    let d = &info.pdests[k];
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let u32t = lw.b.types().bits(32, false, false);
    let qty = info.var_ty[d.yq.index()];
    let q = rd(&mut lw, d.yq, qty);
    let lsb = lw.b.uint(32, u64::from(d.width));
    let tok = lw.b.extract(q, lsb, 32);
    let z = lw.b.uint(32, 0);
    let val = lw.b.extract(q, z, d.width);
    let live = rd(&mut lw, d.live, u32t);
    let ok = lw.b.bin(BinOp::Ge, tok, live);
    let val = lw.fit(val, d.ty);
    if_then(&mut lw, ok, |lw| {
        lw.b.assign(Place::Var(d.port), val);
    });
    lw.b.ret(None);
    (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
}
