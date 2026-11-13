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

use crate::expr::Cx;
use crate::expr::Lower;
use carc_ir::{
    BinOp, Body, BodyBuilder, Const, Edge, EventExpr, EventTerm, Idx, LocalId, Op, Place, ProcKind,
    RealBinOp, Sensitivity, SliceDir, SysFn, TypeId, TypeTable, ValueId, VarId, WriteKind,
};
use sv_lang::Symbol as SSym;
use sv_lang::{EdgeKind, Expression, SymbolId};

/// One distinct path source: an input terminal and the edge its paths are sensitive to.
pub(crate) struct Src<'d> {
    pub name: String,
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
    /// Canonical text of the condition (`cond_key`), for SDF matching.
    pub cond_key: Option<String>,
    /// The twelve transition delays of Table 30-2 (`Tr` order), a real array.
    pub arr: VarId,
    /// Pulse limits per transition: 12 reject limits then 12 error limits (30.7); a negative
    /// value means the limit equals the delay (the default).
    pub lim: VarId,
    pub cond: Option<Expression<'d>>,
    pub ifnone: bool,
    /// The declared delay expressions (they can name specparams that SDF `LABEL` changes).
    pub dexprs: Vec<Expression<'d>>,
}

/// A port with select path destinations: the port, its hidden variable, its type and the runs
/// `(lsb, width)` of bits no select covers.
pub(crate) type PassRuns = (VarId, VarId, TypeId, Vec<(u32, u32)>);

/// A specparam that SDF `LABEL` can annotate (32.4.3).
pub(crate) struct Sparam {
    pub name: String,
    pub var: VarId,
    /// The value it was declared with.
    pub init: f64,
}

/// A (source, path) pair of a destination.
pub(crate) struct Leg {
    pub path: usize,
    pub src: usize,
}

/// A module path destination.
pub(crate) struct SpecDest<'d> {
    /// `pulsestyle_ondetect` and `showcancelled` of the destination (30.7.4).
    pub ondetect: bool,
    pub showcancelled: bool,
    /// A module input port delay (SDF interconnect, 32.4.4): `int` is the port, `port` the
    /// delayed copy the module's logic reads; the one path has the port itself as its source.
    pub mipd: bool,
    pub name: String,
    pub port: VarId,
    pub int: VarId,
    /// The type of the destination (`width` bits): of the whole port unless `slice`.
    pub ty: TypeId,
    pub width: u32,
    /// A bit- or part-select destination (30.4): the least significant bit within the port
    /// and the type of the whole port.
    pub slice: Option<(u32, TypeId)>,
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

/// One event of a system timing check: a terminal, the transitions that count, a condition.
pub(crate) struct TcEv<'d> {
    pub name: String,
    /// `posedge`, `negedge`, `edge`, `01,10`..., or empty (no edge): for SDF matching.
    pub edge_txt: String,
    pub cond_key: Option<String>,
    pub expr: Expression<'d>,
    pub cond: Option<Expression<'d>>,
    /// Transitions that count (bit `from * 3 + to` over the classes 0, 1, x/z), or any value
    /// change when `any`.
    pub mask: u16,
    pub any: bool,
    pub prev: VarId,
    pub pty: TypeId,
    pub ts: VarId,
    /// The delayed version of the signal (negative-limit option, 31.9): index into `dlys`.
    pub dly: Option<usize>,
}

/// A delayed copy of a reference or data signal of the negative-limit option (31.9.1): `q`
/// holds the signal as it was `delay` ago; the delay is solved at run time from the limits.
pub(crate) struct DlySig<'d> {
    pub sym: SymbolId,
    pub src: Expression<'d>,
    pub ty: TypeId,
    pub q: VarId,
}

/// A `$setuphold`/`$recrem` check as a constraint on delays (31.9.1): the delayed reference
/// `a` and delayed data `b` must satisfy `d[a] - d[b] >= -setup` and `d[b] - d[a] >= -hold`,
/// so that the adjusted limits are not negative.
pub(crate) struct NegCons {
    pub a: usize,
    pub b: usize,
    pub ls: VarId,
    pub lh: VarId,
}

/// A system timing check (clause 31).
pub(crate) struct TcCheck<'d> {
    pub cname: String,
    pub kind: sv_lang::SystemTimingCheckKind,
    pub evs: Vec<TcEv<'d>>,
    /// Limits as real variables (reals, the module's time unit).
    pub lims: Vec<VarId>,
    pub ntf: Option<Expression<'d>>,
    pub text: String,
    /// `$nochange`: time of the last trailing edge of the reference.
    pub extra: Vec<VarId>,
    /// Delayed reference and data signals of `$setuphold`/`$recrem` (31.9): `(delayed, original)`.
    /// Without the negative-limit option they are copies of the original signals.
    pub copies: Vec<(Expression<'d>, Expression<'d>, usize)>,
    /// `$setuphold`/`$recrem` timestamp and timecheck conditions (31.9.2).
    pub tsccond: [Option<Expression<'d>>; 2],
    /// `$timeskew`/`$fullskew`: `[event_based_flag, remain_active_flag]`.
    pub flags: [bool; 2],
    /// The limit expressions as written (they can name specparams).
    pub lim_exprs: Vec<Option<Expression<'d>>>,
    /// The check's constraint index among `negc` (`$setuphold`/`$recrem` with the negative-limit option).
    pub ci: Option<usize>,
}

/// The transitions of Table 30-2, in the order of the twelve-value form.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Tr {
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

pub(crate) const ALL_TR: [Tr; 12] = [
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

/// The value of transition `t` for a list of `m` given values, `None` when a value it needs is
/// missing.
pub(crate) fn tr_pick(m: usize, t: Tr, get: impl Fn(usize) -> Option<f64>) -> Option<f64> {
    match tr_expr(m, t) {
        DExpr::Slot(k) => get(k),
        DExpr::Min(a, b) => Some(get(a)?.min(get(b)?)),
        DExpr::Max(a, b) => Some(get(a)?.max(get(b)?)),
    }
}

/// The twelve transition delays (in `ALL_TR` order) of a declared list of 1, 2, 3, 6 or 12 values.
pub(crate) fn expand_delays(v: &[f64]) -> [f64; 12] {
    let n = v.len();
    let mut out = [0.0; 12];
    for (i, t) in ALL_TR.iter().enumerate() {
        out[i] = match tr_expr(n, *t) {
            DExpr::Slot(k) => v[k],
            DExpr::Min(a, b) => v[a].min(v[b]),
            DExpr::Max(a, b) => v[a].max(v[b]),
        };
    }
    out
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

/// A constant bit-select, part-select or indexed part-select of a named packed value:
/// `(the value's symbol, lsb, width)` in bits (30.4: a path destination may be one).
pub(crate) fn select_target<'d>(e: Expression<'d>) -> Option<(SSym<'d>, u32, u32)> {
    use sv_lang_kinds::ExpressionKind as EK;
    if !matches!(e.kind(), EK::ElementSelect | EK::RangeSelect) {
        return None;
    }
    let base = e.select_value()?;
    if base.kind() != EK::NamedValue {
        return None;
    }
    let sym = base.referenced_symbol()?;
    let bt = base.expr_type()?;
    if !bt.canonical().is_integral() || bt.canonical().is_unpacked_array() {
        return None;
    }
    let (l, r, ew) = Lower::packed_dim(&bt);
    let desc = l >= r;
    let pos = |i: i64| -> i64 {
        (if desc {
            i - i64::from(r)
        } else {
            i64::from(r) - i
        }) * i64::from(ew)
    };
    let (lsb, w) = match e.kind() {
        EK::ElementSelect => (pos(Lower::const_i64(e.selector()?)?), ew),
        _ => {
            let kind = e.range_selection_kind().unwrap_or(0);
            let (a, b) = (
                Lower::const_i64(e.range_left()?)?,
                Lower::const_i64(e.range_right()?)?,
            );
            if kind == 0 {
                (pos(a).min(pos(b)), e.expr_type()?.bit_width() as u32)
            } else {
                // `[base +: width]` / `[base -: width]`
                let lo = match (kind, desc) {
                    (1, true) | (2, false) => a,
                    (1, false) => a + b - 1,
                    _ => a - b + 1,
                };
                (pos(lo), (b as u32) * ew)
            }
        }
    };
    let whole = bt.bit_width() as i64;
    if lsb < 0 || i64::from(w) == 0 || lsb + i64::from(w) > whole {
        return None;
    }
    Some((sym, lsb as u32, w))
}

/// The names of the specparams `e` refers to.
pub(crate) fn specparams_of(e: Expression<'_>, out: &mut Vec<String>) {
    use sv_lang_kinds::ExpressionKind as EK;
    if e.kind() == EK::NamedValue
        && let Some(s) = e.referenced_symbol()
        && s.kind() == sv_lang_kinds::SymbolKind::Specparam
    {
        out.push(s.name().to_string());
    }
    for o in e.operands() {
        specparams_of(o, out);
    }
    if e.kind() == EK::Conversion
        && let Some(o) = e.conversion_operand()
    {
        specparams_of(o, out);
    }
}

/// `e` as a real number with the specparams read through `ov` (`None`: unknown, 32.4.3 re-evaluation
/// of a delay or limit expression after a `LABEL` annotation).
pub(crate) fn eval_with(e: Expression<'_>, ov: &dyn Fn(&str) -> Option<f64>) -> Option<f64> {
    use sv_lang::{BinaryOp, UnaryOp};
    use sv_lang_kinds::ExpressionKind as EK;
    let mut names = Vec::new();
    specparams_of(e, &mut names);
    if names.is_empty() {
        return const_delay(e);
    }
    match e.kind() {
        EK::NamedValue => ov(e.referenced_symbol()?.name()),
        EK::Conversion => eval_with(e.conversion_operand()?, ov),
        EK::MinTypMax if e.operands().len() == 3 => eval_with(e.operands()[1], ov),
        EK::UnaryOp => {
            let a = eval_with(*e.operands().first()?, ov)?;
            match e.unary_op()? {
                UnaryOp::Minus => Some(-a),
                UnaryOp::Plus => Some(a),
                _ => None,
            }
        }
        EK::BinaryOp => {
            let ops = e.operands();
            let (a, b) = (eval_with(*ops.first()?, ov)?, eval_with(*ops.get(1)?, ov)?);
            match e.binary_op()? {
                BinaryOp::Add => Some(a + b),
                BinaryOp::Subtract => Some(a - b),
                BinaryOp::Multiply => Some(a * b),
                BinaryOp::Divide if b != 0.0 => Some(a / b),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The stored form of a pulse limit that is a percentage of the delay (30.7.2): `-1` is 100%,
/// `-(2 + p)` is `p` percent, a non-negative value is an absolute limit.
pub(crate) fn pct_marker(p: i64) -> f64 {
    if p >= 100 {
        -1.0
    } else {
        -(2.0 + p.max(0) as f64)
    }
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
                } else if let Some((s, _, _)) = select_target(o) {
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
                "spec member {:?} {} cv={:?} init={:?} sd={} cond={} dl={:?}",
                p.kind(),
                p.name(),
                p.constant_value().map(|c| format!("{c:?}")),
                p.initializer().map(|i| (i.kind(), i.operands().len())),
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

/// The delay of the output transition `old -> new` under the declared slots of a path.
fn trans_delay(
    lw: &mut Lw<'_, '_, '_, '_>,
    arr: VarId,
    old: ValueId,
    new: ValueId,
    w: u32,
) -> (ValueId, ValueId) {
    let real = lw.b.types().real();
    let i32t = lw.b.types().bits(32, false, false);
    let res = lw.b.local("$pdly", real);
    let kres = lw.b.local("$ptr", i32t);
    let join = lw.b.new_block();
    let val = |lw: &mut Lw<'_, '_, '_, '_>, t: Tr| -> ValueId {
        let k = ALL_TR.iter().position(|x| *x == t).unwrap_or(0) as i64;
        let i = lw.b.sint(32, k);
        let p = Place::Index(Box::new(Place::Var(arr)), i);
        lw.b.read(p, real)
    };
    let arm = |lw: &mut Lw<'_, '_, '_, '_>, c: ValueId, d: Tr| {
        let (then, next) = (lw.b.new_block(), lw.b.new_block());
        lw.b.branch(c, then, next);
        lw.b.switch_to(then);
        let v = val(lw, d);
        lw.b.assign(Place::Local(res), v);
        let ki = ALL_TR.iter().position(|x| *x == d).unwrap_or(0) as u64;
        let kc = lw.b.uint(32, ki);
        lw.b.assign(Place::Local(kres), kc);
        lw.b.jump(join);
        lw.b.switch_to(next);
    };
    if w == 1 {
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
            arm(lw, c, t);
        }
        let v = val(lw, Tr::T01);
        lw.b.assign(Place::Local(res), v);
        let kc = lw.b.uint(32, 0);
        lw.b.assign(Place::Local(kres), kc);
        lw.b.jump(join);
    } else {
        // a vector: falls when it becomes all zero, turns off when it becomes all z, else rises
        let zero = lw.b.lit(&format!("{w}'b{}", "0".repeat(w as usize)));
        let allz = lw.b.lit(&format!("{w}'b{}", "z".repeat(w as usize)));
        let nz = lw.b.bin(BinOp::CaseEq, new, zero);
        let nzz = lw.b.bin(BinOp::CaseEq, new, allz);
        let _ = old;
        arm(lw, nz, Tr::T10);
        arm(lw, nzz, Tr::T0z);
        let v = val(lw, Tr::T01);
        lw.b.assign(Place::Local(res), v);
        let kc = lw.b.uint(32, 0);
        lw.b.assign(Place::Local(kres), kc);
        lw.b.jump(join);
    }
    lw.b.switch_to(join);
    let d = lw.b.read(Place::Local(res), real);
    let k = lw.b.read(Place::Local(kres), i32t);
    (d, k)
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
    let yn = match d.slice {
        Some((lo, full)) => {
            let whole = rd(&mut lw, d.int, full);
            let at = lw.b.uint(32, u64::from(lo));
            lw.b.extract(whole, at, d.width)
        }
        None => rd(&mut lw, d.int, d.ty),
    };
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
            let ts = if d.mipd {
                now
            } else {
                rd(lw, d.srcs[leg.src].ts, real)
            };
            let cur = lw.b.read(Place::Local(tmax), real);
            let gt = rbin(lw, RealBinOp::Gt, ts, cur);
            let c = lw.b.bin(BinOp::LogAnd, condv[li], gt);
            if_then(lw, c, |lw| {
                lw.b.assign(Place::Local(tmax), ts);
            });
        }
        let tm = lw.b.read(Place::Local(tmax), real);
        let dsel = lw.b.local("$dsel", real);
        let rejs = lw.b.local("$rejs", real);
        let errs = lw.b.local("$errs", real);
        let big = rconst(lw, 1.0e300);
        lw.b.assign(Place::Local(dsel), big);
        let neg1 = rconst(lw, -1.0);
        lw.b.assign(Place::Local(rejs), neg1);
        lw.b.assign(Place::Local(errs), neg1);
        for (li, leg) in d.legs.iter().enumerate() {
            let p = &d.paths[leg.path];
            let ts = if d.mipd {
                now
            } else {
                rd(lw, d.srcs[leg.src].ts, real)
            };
            let same = rbin(lw, RealBinOp::Eq, ts, tm);
            let c = lw.b.bin(BinOp::LogAnd, condv[li], same);
            if_then(lw, c, |lw| {
                let (dl, kix) = trans_delay(lw, p.arr, ypv, yn, d.width);
                let cur = lw.b.read(Place::Local(dsel), real);
                let lt = rbin(lw, RealBinOp::Lt, dl, cur);
                if_then(lw, lt, |lw| {
                    lw.b.assign(Place::Local(dsel), dl);
                    let pr = Place::Index(Box::new(Place::Var(p.lim)), kix);
                    let r = lw.b.read(pr, real);
                    lw.b.assign(Place::Local(rejs), r);
                    let twelve = lw.b.uint(32, 12);
                    let ke = lw.b.bin(BinOp::Add, kix, twelve);
                    let pe = Place::Index(Box::new(Place::Var(p.lim)), ke);
                    let e = lw.b.read(pe, real);
                    lw.b.assign(Place::Local(errs), e);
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
        // A transition still pending when this one is scheduled forms a pulse with it (30.7):
        // its width is the time between the two output edges. Narrower than the reject limit:
        // both vanish; between the limits: the pulse becomes x; at least the error limit: it
        // passes. By default both limits are the delay, so every such pulse is rejected.
        let tokn = lw.b.local("$tokn", u32t);
        lw.b.assign(Place::Local(tokn), tok);
        // when the new value lands: at its own time, but not before the x it follows
        let yndel = lw.b.local("$yndel", real);
        lw.b.assign(Place::Local(yndel), remv);
        let pend = rd(lw, d.pend, real);
        let unmatured = rbin(lw, RealBinOp::Gt, pend, now);
        let at = rbin(lw, RealBinOp::Add, now, remv);
        if_then(lw, unmatured, |lw| {
            let width = rbin(lw, RealBinOp::Sub, at, pend);
            let ds = lw.b.read(Place::Local(dsel), real);
            let zr = rconst(lw, 0.0);
            let rr = lw.b.read(Place::Local(rejs), real);
            let ee = lw.b.read(Place::Local(errs), real);
            // a negative limit is the delay itself, or a percentage of it (`pct_marker`)
            let rej = lw.b.local("$rej", real);
            let err = lw.b.local("$err", real);
            for (x, out) in [(rr, rej), (ee, err)] {
                lw.b.assign(Place::Local(out), x);
                let neg = rbin(lw, RealBinOp::Lt, x, zr);
                if_then(lw, neg, |lw| {
                    lw.b.assign(Place::Local(out), ds);
                    let m15 = rconst(lw, -1.5);
                    let pct = rbin(lw, RealBinOp::Le, x, m15);
                    if_then(lw, pct, |lw| {
                        let two = rconst(lw, 2.0);
                        let hundred = rconst(lw, 100.0);
                        let nx = rbin(lw, RealBinOp::Sub, zr, x);
                        let p = rbin(lw, RealBinOp::Sub, nx, two);
                        let f = rbin(lw, RealBinOp::Mul, p, ds);
                        let v = rbin(lw, RealBinOp::Div, f, hundred);
                        lw.b.assign(Place::Local(out), v);
                    });
                });
            }
            // the error limit is at least the reject limit
            let rejv = lw.b.read(Place::Local(rej), real);
            let errv0 = lw.b.read(Place::Local(err), real);
            let lt = rbin(lw, RealBinOp::Lt, errv0, rejv);
            if_then(lw, lt, |lw| {
                lw.b.assign(Place::Local(err), rejv);
            });
            let errv = lw.b.read(Place::Local(err), real);
            let below_rej = rbin(lw, RealBinOp::Lt, width, rejv);
            let below_err = rbin(lw, RealBinOp::Lt, width, errv);
            let pass = lw.b.un(carc_ir::UnOp::LogNot, below_err);
            let negw = rbin(lw, RealBinOp::Le, width, zr);
            let to_x = lw.b.local("$tox", bit);
            // between the limits ...
            let nrej = lw.b.un(carc_ir::UnOp::LogNot, below_rej);
            let mid = lw.b.bin(BinOp::LogAnd, nrej, below_err);
            lw.b.assign(Place::Local(to_x), mid);
            // ... or a negative pulse under `showcancelled`
            let mut kill_pass = pass;
            if d.showcancelled {
                let sc = lw.b.bin(BinOp::LogOr, mid, negw);
                lw.b.assign(Place::Local(to_x), sc);
                let nn = lw.b.un(carc_ir::UnOp::LogNot, negw);
                kill_pass = lw.b.bin(BinOp::LogAnd, pass, nn);
            }
            let kill = lw.b.un(carc_ir::UnOp::LogNot, kill_pass);
            if_then(lw, kill, |lw| {
                lw.b.assign(Place::Var(d.live), tok);
                let tx = lw.b.read(Place::Local(to_x), bit);
                if_then(lw, tx, |lw| {
                    // the pulse is x: from the leading edge (on-event) or from now (on-detect)
                    // until the trailing edge
                    let tok2 = lw.b.bin(BinOp::Add, tok, one);
                    lw.b.assign(Place::Var(d.ctr), tok2);
                    lw.b.assign(Place::Local(tokn), tok2);
                    let xs =
                        lw.b.lit(&format!("{}'b{}", d.width, "x".repeat(d.width as usize)));
                    let xp = lw.b.concat(&[tok, xs]);
                    let xp = lw.fit(xp, qty);
                    // a negative pulse (the trailing edge is due first): x from the trailing
                    // edge to the leading one, then the new value
                    let lead = rbin(lw, RealBinOp::Sub, pend, now);
                    let neg = rbin(lw, RealBinOp::Le, width, zr);
                    let xdel = lw.b.local("$xdel", real);
                    lw.b.assign(Place::Local(xdel), lead);
                    if_then(lw, neg, |lw| {
                        lw.b.assign(Place::Local(xdel), remv);
                        lw.b.assign(Place::Local(yndel), lead);
                    });
                    if d.ondetect {
                        lw.b.assign(Place::Var(d.yq), xp);
                    } else {
                        let xd = lw.b.read(Place::Local(xdel), real);
                        lw.b.write(
                            Place::Var(d.yq),
                            xp,
                            WriteKind::NonBlocking { delay: Some(xd) },
                        );
                    }
                });
            });
        });
        let tn = lw.b.read(Place::Local(tokn), u32t);
        let packed = lw.b.concat(&[tn, yn]);
        let packed = lw.fit(packed, qty);
        let yd = lw.b.read(Place::Local(yndel), real);
        lw.b.write(
            Place::Var(d.yq),
            packed,
            WriteKind::NonBlocking { delay: Some(yd) },
        );
        let land = rbin(lw, RealBinOp::Add, now, yd);
        lw.b.assign(Place::Var(d.pend), land);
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
    if_then(&mut lw, ok, |lw| match d.slice {
        Some((lo, _)) => {
            let at = lw.b.uint(32, u64::from(lo));
            let p = Place::Slice(Box::new(Place::Var(d.port)), at, d.width, SliceDir::Fixed);
            lw.b.assign(p, val);
        }
        None => {
            lw.b.assign(Place::Var(d.port), val);
        }
    });
    lw.b.ret(None);
    (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
}

/// The bits of a port that no bit- or part-select path covers follow the module's own value
/// at once (`Item::PathPass`).
pub(crate) fn lower_path_pass<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    let info = cx.info();
    let (port, int, full, runs) = &info.ppass[k];
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let whole = rd(&mut lw, *int, *full);
    for &(lo, w) in runs {
        let at = lw.b.uint(32, u64::from(lo));
        let v = lw.b.extract(whole, at, w);
        let p = Place::Slice(Box::new(Place::Var(*port)), at, w, SliceDir::Fixed);
        lw.b.assign(p, v);
    }
    lw.b.ret(None);
    (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
}

/// The transitions an edge specification selects, as a set over the classes 0, 1, x/z
/// (`from * 3 + to`), and whether it is no edge at all (any value change).
pub(crate) fn edge_mask(edge: EdgeKind, desc: &[String]) -> (u16, bool) {
    let bit = |a: usize, b: usize| 1u16 << (a * 3 + b);
    let class = |c: char| match c {
        '0' => 0,
        '1' => 1,
        _ => 2,
    };
    if !desc.is_empty() {
        let mut m = 0;
        for d in desc {
            let cs: Vec<char> = d.chars().collect();
            if cs.len() == 2 {
                m |= bit(class(cs[0]), class(cs[1]));
            }
        }
        return (m, false);
    }
    let pos = bit(0, 1) | bit(0, 2) | bit(2, 1);
    let neg = bit(1, 0) | bit(1, 2) | bit(2, 0);
    match edge {
        EdgeKind::PosEdge => (pos, false),
        EdgeKind::NegEdge => (neg, false),
        EdgeKind::BothEdges => (pos | neg, false),
        EdgeKind::None => (0, true),
    }
}

/// The class of the least significant bit of `v`: 0, 1, or 2 for x/z.
fn bit_class(lw: &mut Lw<'_, '_, '_, '_>, v: ValueId) -> ValueId {
    let z = lw.b.uint(32, 0);
    let b0 = lw.b.extract(v, z, 1);
    let c0 = lw.b.lit("1'b0");
    let c1 = lw.b.lit("1'b1");
    let e0 = lw.b.bin(BinOp::CaseEq, b0, c0);
    let e1 = lw.b.bin(BinOp::CaseEq, b0, c1);
    let (k0, k1, k2) = (lw.b.uint(2, 0), lw.b.uint(2, 1), lw.b.uint(2, 2));
    let m1 = lw.b.mux(e1, k1, k2);
    lw.b.mux(e0, k0, m1)
}

/// Did the event `ev` occur between `prev` and `cur` (edge and condition, 31.5, 31.7)?
fn tc_fired<'d>(
    lw: &mut Lw<'_, '_, 'd, '_>,
    ev: &TcEv<'d>,
    prev: ValueId,
    cur: ValueId,
) -> ValueId {
    tc_fired_mask(lw, ev.any, ev.mask, ev.cond, prev, cur)
}

fn tc_fired_mask<'d>(
    lw: &mut Lw<'_, '_, 'd, '_>,
    any: bool,
    mask: u16,
    cond: Option<Expression<'d>>,
    prev: ValueId,
    cur: ValueId,
) -> ValueId {
    let mut fired = if any {
        lw.b.bin(BinOp::CaseNe, cur, prev)
    } else {
        let (pc, cc) = (bit_class(lw, prev), bit_class(lw, cur));
        let mut any = lw.b.uint(1, 0);
        for a in 0..3u64 {
            for b in 0..3u64 {
                if a != b && mask & (1 << (a * 3 + b)) != 0 {
                    let ka = lw.b.uint(2, a);
                    let kb = lw.b.uint(2, b);
                    let ea = lw.b.bin(BinOp::Eq, pc, ka);
                    let eb = lw.b.bin(BinOp::Eq, cc, kb);
                    let both = lw.b.bin(BinOp::LogAnd, ea, eb);
                    any = lw.b.bin(BinOp::LogOr, any, both);
                }
            }
        }
        any
    };
    if let Some(c) = cond {
        let en = cond_enabled(lw, c);
        fired = lw.b.bin(BinOp::LogAnd, fired, en);
    }
    fired
}

/// Is the condition `c` enabling (31.7)? `==` and `!=` are nondeterministic: an x condition
/// enables the check.
fn cond_enabled<'d>(lw: &mut Lw<'_, '_, 'd, '_>, c: Expression<'d>) -> ValueId {
    let v = lw.expr(c);
    let nondet = matches!(
        c.binary_op(),
        Some(sv_lang::BinaryOp::Equality | sv_lang::BinaryOp::Inequality)
    );
    let en = lw.cond_bit(v);
    if nondet {
        let z = lw.b.uint(32, 0);
        let b0 = lw.b.extract(v, z, 1);
        let x = lw.b.lit("1'bx");
        let isx = lw.b.bin(BinOp::CaseEq, b0, x);
        lw.b.bin(BinOp::LogOr, en, isx)
    } else {
        en
    }
}

/// A timing violation: toggle the notifier (31.6) and report it.
fn tc_violation<'d>(lw: &mut Lw<'_, '_, 'd, '_>, c: &TcCheck<'d>) {
    if let Some(n) = c.ntf
        && let Some((p, ty)) = lw.place(n)
    {
        let cur = lw.b.read(p.clone(), ty);
        let one = lw.b.lit("1'b1");
        let zero = lw.b.lit("1'b0");
        let zz = lw.b.lit("1'bz");
        let w = lw.b.info(cur).width;
        let z0 = lw.b.uint(32, 0);
        let b0 = lw.b.extract(cur, z0, 1);
        let is1 = lw.b.bin(BinOp::CaseEq, b0, one);
        let is0 = lw.b.bin(BinOp::CaseEq, b0, zero);
        let isz = lw.b.bin(BinOp::CaseEq, b0, zz);
        let m2 = lw.b.mux(isz, zz, zero);
        let m1 = lw.b.mux(is0, one, m2);
        let nv = lw.b.mux(is1, zero, m1);
        let _ = w;
        let nv = lw.fit(nv, ty);
        lw.b.write(p, nv, WriteKind::Blocking);
    }
    let void = lw.b.types().void();
    let fmt = format!("Warning: timing violation in %m at %0t: {}", c.text);
    let t = lw.b.types().real();
    let now = lw.sys_emit(t, SysFn::RealTime, vec![]);
    lw.sys_emit(
        void,
        SysFn::Display {
            kind: carc_ir::DisplayKind::Display,
            fmt,
            fd: false,
        },
        vec![carc_ir::Arg::Val(now)],
    );
}

/// `lo (<|<=) dt (<|<=) hi`
fn in_window(
    lw: &mut Lw<'_, '_, '_, '_>,
    dt: ValueId,
    lo: ValueId,
    lo_incl: bool,
    hi: ValueId,
    hi_incl: bool,
) -> ValueId {
    let a = rbin(
        lw,
        if lo_incl {
            RealBinOp::Ge
        } else {
            RealBinOp::Gt
        },
        dt,
        lo,
    );
    let b = rbin(
        lw,
        if hi_incl {
            RealBinOp::Le
        } else {
            RealBinOp::Lt
        },
        dt,
        hi,
    );
    lw.b.bin(BinOp::LogAnd, a, b)
}

/// `w` and the check's timestamp and timecheck conditions, when it has them.
fn with_conds<'d>(lw: &mut Lw<'_, '_, 'd, '_>, c: &TcCheck<'d>, w: ValueId) -> ValueId {
    let mut w = w;
    for e in c.tsccond.iter().flatten() {
        let en = cond_enabled(lw, *e);
        w = lw.b.bin(BinOp::LogAnd, w, en);
    }
    w
}

/// The process of system timing check `k` (`Item::TimingCheck`).
pub(crate) fn lower_timing_check<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    use sv_lang::SystemTimingCheckKind as K;
    let info = cx.info();
    let c = &info.tchecks[k];
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let real = lw.b.types().real();
    let now = lw.sys_emit(real, SysFn::RealTime, vec![]);
    let mut terms = Vec::new();
    let mut fired = Vec::new();
    let mut opp_fired = None;
    let mut raw_fired = Vec::new();
    let t0 = rconst(&mut lw, 0.0);
    let started = rbin(&mut lw, RealBinOp::Gt, now, t0);
    // the negative-limit option (31.9): the check runs on the delayed signals with adjusted limits
    let sol = if matches!(
        c.kind,
        K::Setup | K::Hold | K::SetupHold | K::Removal | K::Recovery | K::RecRem
    ) && c.evs.len() >= 2
        && c.evs[0].dly.is_some()
        && c.evs[1].dly.is_some()
    {
        Some(emit_solve(&mut lw, info))
    } else {
        None
    };
    // what each event of this check did
    for (i, ev) in c.evs.iter().enumerate() {
        let dq = ev.dly.map(|d| &info.dlys[d]);
        let placed = match dq {
            Some(q) => Some((Place::Var(q.q), q.ty)),
            None => lw.place(ev.expr),
        };
        let Some((place, _)) = placed else {
            lw.b.ret(None);
            return (ProcKind::Always, Sensitivity::None, lw.b.finish());
        };
        if !terms.iter().any(|t: &EventTerm| t.place == place) {
            terms.push(EventTerm {
                edge: Edge::Change,
                place,
                iff: None,
            });
        }
        let cur = match dq {
            Some(q) => rd(&mut lw, q.q, q.ty),
            None => lw.expr(ev.expr),
        };
        let cur = lw.fit(cur, ev.pty);
        let prev = rd(&mut lw, ev.prev, ev.pty);
        let f = tc_fired(&mut lw, ev, prev, cur);
        // Values set at time 0 (declaration initializers, the first port transfers) are the
        // initial state, not events.
        let f = lw.b.bin(BinOp::LogAnd, f, started);
        let bit1 = lw.b.types().bits(1, false, false);
        let loc = lw.b.local(&format!("$fired{i}"), bit1);
        lw.b.assign(Place::Local(loc), f);
        fired.push(loc);
        // the opposite edge of a reference: `$width`'s timecheck event, `$nochange`'s trailing edge
        if i == 0 && matches!(c.kind, K::Width | K::NoChange) {
            let mut opp = 0u16;
            for a in 0..3 {
                for bb in 0..3 {
                    if ev.mask & (1 << (a * 3 + bb)) != 0 {
                        opp |= 1 << (bb * 3 + a);
                    }
                }
            }
            let f = tc_fired_mask(&mut lw, false, opp, None, prev, cur);
            let f = lw.b.bin(BinOp::LogAnd, f, started);
            let loc = lw.b.local("$firedo", bit1);
            lw.b.assign(Place::Local(loc), f);
            opp_fired = Some(loc);
        }
        if matches!(c.kind, K::TimeSkew | K::FullSkew) {
            // the event without its condition: a false condition still ends or ignores a window
            let r = tc_fired_mask(&mut lw, ev.any, ev.mask, None, prev, cur);
            let r = lw.b.bin(BinOp::LogAnd, r, started);
            let loc = lw.b.local(&format!("$raw{i}"), bit1);
            lw.b.assign(Place::Local(loc), r);
            raw_fired.push(loc);
        }
        lw.b.assign(Place::Var(ev.prev), cur);
    }
    let bit = lw.b.types().bits(1, false, false);
    let fl = |lw: &mut Lw<'_, '_, 'd, '_>, i: usize| lw.b.read(Place::Local(fired[i]), bit);
    let zero = rconst(&mut lw, 0.0);
    // `$width` and `$period` take their second event from the first terminal
    let lim = |lw: &mut Lw<'_, '_, 'd, '_>, i: usize| rd(lw, c.lims[i], real);
    match c.kind {
        K::Setup | K::Hold | K::SetupHold | K::Removal | K::Recovery | K::RecRem => {
            // dt = (data time) - (reference time); a violation when it lies in the window
            let (r, d) = (0usize, 1usize);
            let (tr, td) = (c.evs[r].ts, c.evs[d].ts);
            let lim = |lw: &mut Lw<'_, '_, 'd, '_>, i: usize| adj_lim(lw, c, &sol, i);
            let window = |lw: &mut Lw<'_, '_, 'd, '_>, dt: ValueId| -> ValueId {
                let l0 = lim(lw, 0);
                match c.kind {
                    K::Setup | K::Removal => {
                        let lo = rbin(lw, RealBinOp::Sub, zero, l0);
                        in_window(lw, dt, lo, false, zero, false)
                    }
                    K::Hold | K::Recovery => in_window(lw, dt, zero, true, l0, false),
                    K::SetupHold => {
                        let l1 = lim(lw, 1);
                        let lo = rbin(lw, RealBinOp::Sub, zero, l0);
                        in_window(lw, dt, lo, false, l1, false)
                    }
                    _ => {
                        // $recrem(ref, data, recovery, removal)
                        let l1 = lim(lw, 1);
                        let lo = rbin(lw, RealBinOp::Sub, zero, l1);
                        in_window(lw, dt, lo, false, l0, false)
                    }
                }
            };
            // the reference event: look back at the data
            let f = fl(&mut lw, r);
            if_then(&mut lw, f, |lw| {
                let t = rd(lw, td, real);
                let seen = rbin(lw, RealBinOp::Ge, t, zero);
                if_then(lw, seen, |lw| {
                    let dt = rbin(lw, RealBinOp::Sub, t, now);
                    let w = window(lw, dt);
                    let w = with_conds(lw, c, w);
                    if_then(lw, w, |lw| tc_violation(lw, c));
                });
                lw.b.assign(Place::Var(tr), now);
            });
            // the data event: look back at the reference
            let f = fl(&mut lw, d);
            if_then(&mut lw, f, |lw| {
                let t = rd(lw, tr, real);
                let seen = rbin(lw, RealBinOp::Ge, t, zero);
                if_then(lw, seen, |lw| {
                    let dt = rbin(lw, RealBinOp::Sub, now, t);
                    let w = window(lw, dt);
                    let w = with_conds(lw, c, w);
                    if_then(lw, w, |lw| tc_violation(lw, c));
                });
                lw.b.assign(Place::Var(td), now);
            });
        }
        K::Skew => {
            let (tr, td) = (c.evs[0].ts, c.evs[1].ts);
            let f = fl(&mut lw, 0);
            if_then(&mut lw, f, |lw| {
                lw.b.assign(Place::Var(tr), now);
            });
            let f = fl(&mut lw, 1);
            if_then(&mut lw, f, |lw| {
                let t = rd(lw, tr, real);
                let seen = rbin(lw, RealBinOp::Ge, t, zero);
                if_then(lw, seen, |lw| {
                    let dt = rbin(lw, RealBinOp::Sub, now, t);
                    let l0 = lim(lw, 0);
                    let late = rbin(lw, RealBinOp::Gt, dt, l0);
                    if_then(lw, late, |lw| tc_violation(lw, c));
                });
                lw.b.assign(Place::Var(td), now);
            });
        }
        K::TimeSkew | K::FullSkew => {
            // 31.4.2, 31.4.3: a window starts at a timestamp event; it ends in a violation when
            // the limit elapses (timer-based) or when a timecheck event comes too late
            // (event-based), and ends silently when a timecheck event comes within the limit
            let full = c.kind == K::FullSkew;
            let [event_based, remain] = c.flags;
            let u32t = lw.b.types().bits(32, false, false);
            let (act, tsev, tok, tmq) = (c.extra[0], c.extra[1], c.extra[2], c.extra[3]);
            let ts = c.evs[0].ts;
            let one32 = lw.b.uint(32, 1);
            let zero32 = lw.b.uint(32, 0);
            terms.push(EventTerm {
                edge: Edge::Change,
                place: Place::Var(tmq),
                iff: None,
            });
            // the timer of the open window ran out
            let a = rd(&mut lw, act, u32t);
            let tm = rd(&mut lw, tmq, u32t);
            let tk = rd(&mut lw, tok, u32t);
            let same = lw.b.bin(BinOp::Eq, tm, tk);
            let open = lw.b.bin(BinOp::Ne, a, zero32);
            let exp = lw.b.bin(BinOp::LogAnd, same, open);
            if_then(&mut lw, exp, |lw| {
                tc_violation(lw, c);
                lw.b.assign(Place::Var(act), zero32);
            });
            let _ = ts;
            for (e, raw_l) in raw_fired.iter().copied().enumerate() {
                // timeskew: the reference starts windows, the data event checks them
                let can_start = full || e == 0;
                let can_check = full || e == 1;
                let raw = lw.b.read(Place::Local(raw_l), bit);
                let f = fl(&mut lw, e);
                let ev_idx = lw.b.uint(32, e as u64);
                if_then(&mut lw, raw, |lw| {
                    let (done, noc) = (lw.b.new_block(), lw.b.new_block());
                    let (yes, no) = (lw.b.new_block(), lw.b.new_block());
                    lw.b.branch(f, yes, no);
                    // the condition holds
                    lw.b.switch_to(yes);
                    let started_here = lw.b.local("$stw", bit);
                    let f0 = lw.b.uint(1, 0);
                    lw.b.assign(Place::Local(started_here), f0);
                    if can_check {
                        let a = rd(lw, act, u32t);
                        let isopen = lw.b.bin(BinOp::Ne, a, zero32);
                        let tse = rd(lw, tsev, u32t);
                        let other = if full {
                            lw.b.bin(BinOp::Ne, tse, ev_idx)
                        } else {
                            lw.b.uint(1, 1)
                        };
                        let chk = lw.b.bin(BinOp::LogAnd, isopen, other);
                        if_then(lw, chk, |lw| {
                            let t = rd(lw, ts, real);
                            let dt = rbin(lw, RealBinOp::Sub, now, t);
                            let l0 = lim(lw, 0);
                            let l = if full {
                                let l1 = lim(lw, 1);
                                // the limit of the window the timestamp event started
                                let z = lw.b.uint(32, 0);
                                let ref_first = lw.b.bin(BinOp::Eq, tse, z);
                                let r = lw.b.local("$lm", real);
                                lw.b.assign(Place::Local(r), l1);
                                if_then(lw, ref_first, |lw| {
                                    lw.b.assign(Place::Local(r), l0);
                                });
                                lw.b.read(Place::Local(r), real)
                            } else {
                                l0
                            };
                            let late = rbin(lw, RealBinOp::Gt, dt, l);
                            let clear = !(event_based && remain && !full);
                            if_then(lw, late, |lw| {
                                // only an event-based check sees a late event: the timer
                                // has already ended the window otherwise
                                tc_violation(lw, c);
                                if !(event_based && remain && !full) {
                                    lw.b.assign(Place::Var(act), zero32);
                                }
                            });
                            let ontime = lw.b.un(carc_ir::UnOp::LogNot, late);
                            if_then(lw, ontime, |lw| {
                                if clear {
                                    lw.b.assign(Place::Var(act), zero32);
                                }
                                let one = lw.b.uint(1, 1);
                                lw.b.assign(Place::Local(started_here), one);
                            });
                        });
                    }
                    if can_start {
                        // a timecheck event within the limit does not open a new window
                        let sw = lw.b.read(Place::Local(started_here), bit);
                        let fresh = lw.b.un(carc_ir::UnOp::LogNot, sw);
                        if_then(lw, fresh, |lw| {
                            let tkv = rd(lw, tok, u32t);
                            let nt = lw.b.bin(BinOp::Add, tkv, one32);
                            lw.b.assign(Place::Var(tok), nt);
                            lw.b.assign(Place::Var(act), one32);
                            lw.b.assign(Place::Var(tsev), ev_idx);
                            lw.b.assign(Place::Var(ts), now);
                            if !event_based {
                                let l = lim(lw, if full { e } else { 0 });
                                lw.b.write(
                                    Place::Var(tmq),
                                    nt,
                                    WriteKind::NonBlocking { delay: Some(l) },
                                );
                            }
                        });
                    }
                    lw.b.jump(done);
                    // the condition is false: the event is ignored, or it ends the window
                    lw.b.switch_to(no);
                    if can_start && !remain {
                        lw.b.assign(Place::Var(act), zero32);
                    }
                    lw.b.jump(done);
                    lw.b.switch_to(noc);
                    lw.b.jump(done);
                    lw.b.switch_to(done);
                });
            }
        }
        K::Period => {
            let tr = c.evs[0].ts;
            let f = fl(&mut lw, 0);
            if_then(&mut lw, f, |lw| {
                let t = rd(lw, tr, real);
                let seen = rbin(lw, RealBinOp::Ge, t, zero);
                if_then(lw, seen, |lw| {
                    let dt = rbin(lw, RealBinOp::Sub, now, t);
                    let l0 = lim(lw, 0);
                    let short = rbin(lw, RealBinOp::Lt, dt, l0);
                    if_then(lw, short, |lw| tc_violation(lw, c));
                });
                lw.b.assign(Place::Var(tr), now);
            });
        }
        K::Width => {
            // $width(edge, limit, threshold): the pulse that starts at the reference edge and
            // ends at the opposite edge must not be shorter than the limit, unless it is a
            // glitch not longer than the threshold (31.4.4)
            let tr = c.evs[0].ts;
            let f = fl(&mut lw, 0);
            if_then(&mut lw, f, |lw| {
                lw.b.assign(Place::Var(tr), now);
            });
            let fo =
                lw.b.read(Place::Local(opp_fired.expect("opposite edge")), bit);
            if_then(&mut lw, fo, |lw| {
                let t = rd(lw, tr, real);
                let seen = rbin(lw, RealBinOp::Ge, t, zero);
                if_then(lw, seen, |lw| {
                    let dt = rbin(lw, RealBinOp::Sub, now, t);
                    let (l0, thr) = (lim(lw, 0), lim(lw, 1));
                    let w = in_window(lw, dt, thr, false, l0, false);
                    if_then(lw, w, |lw| tc_violation(lw, c));
                });
            });
        }
        K::NoChange => {
            // $nochange(edge, data, start_offset, end_offset): a data event between the leading
            // edge (less the start offset) and the trailing edge (plus the end offset) of the
            // reference violates (31.4.6).
            let (tl, td, tt) = (c.evs[0].ts, c.evs[1].ts, c.extra[0]);
            let (so, eo) = (lim(&mut lw, 0), lim(&mut lw, 1));
            // the leading edge: a data event up to `so` earlier violates
            let f = fl(&mut lw, 0);
            if_then(&mut lw, f, |lw| {
                let t = rd(lw, td, real);
                let seen = rbin(lw, RealBinOp::Ge, t, zero);
                if_then(lw, seen, |lw| {
                    let dt = rbin(lw, RealBinOp::Sub, now, t);
                    let w = in_window(lw, dt, zero, false, so, false);
                    if_then(lw, w, |lw| tc_violation(lw, c));
                });
                lw.b.assign(Place::Var(tl), now);
            });
            let fo =
                lw.b.read(Place::Local(opp_fired.expect("trailing edge")), bit);
            if_then(&mut lw, fo, |lw| {
                lw.b.assign(Place::Var(tt), now);
            });
            // a data event: while the reference is active, or within `eo` after it ended
            let f = fl(&mut lw, 1);
            if_then(&mut lw, f, |lw| {
                let lead = rd(lw, tl, real);
                let trail = rd(lw, tt, real);
                let started = rbin(lw, RealBinOp::Ge, lead, zero);
                let active = rbin(lw, RealBinOp::Gt, lead, trail);
                let later = rbin(lw, RealBinOp::Gt, now, lead);
                let a = lw.b.bin(BinOp::LogAnd, started, active);
                let a = lw.b.bin(BinOp::LogAnd, a, later);
                // after the trailing edge, within the end offset
                let ended = rbin(lw, RealBinOp::Ge, trail, zero);
                let inactive = rbin(lw, RealBinOp::Ge, trail, lead);
                let since = rbin(lw, RealBinOp::Sub, now, trail);
                let within = rbin(lw, RealBinOp::Lt, since, eo);
                let e = lw.b.bin(BinOp::LogAnd, ended, inactive);
                let e = lw.b.bin(BinOp::LogAnd, e, within);
                let v = lw.b.bin(BinOp::LogOr, a, e);
                if_then(lw, v, |lw| tc_violation(lw, c));
                lw.b.assign(Place::Var(td), now);
            });
        }
        K::Unknown => {}
    }
    let _ = (&terms, &zero);
    let done = lw.b.new_block();
    lw.b.wait(EventExpr { terms }, done);
    lw.b.switch_to(done);
    lw.b.ret(None);
    (ProcKind::Always, Sensitivity::None, lw.b.finish())
}

fn strip_conv<'d>(mut e: Expression<'d>) -> Expression<'d> {
    while e.kind() == sv_lang_kinds::ExpressionKind::Conversion {
        match e.operands().first() {
            Some(c) => e = *c,
            None => break,
        }
    }
    e
}

/// A canonical text of a path or timing-check condition (`mode`, `!mode`, `a==1`), the form the
/// SDF side is reduced to as well (32.4).
pub(crate) fn cond_key(e: Expression<'_>) -> String {
    use sv_lang::{BinaryOp, UnaryOp};
    use sv_lang_kinds::ExpressionKind as EK;
    let e = strip_conv(e);
    match e.kind() {
        EK::NamedValue => e
            .referenced_symbol()
            .map_or("?".to_string(), |s| s.name().to_string()),
        EK::UnaryOp => {
            let inner = e
                .operands()
                .first()
                .map_or("?".to_string(), |x| cond_key(*x));
            match e.unary_op() {
                Some(UnaryOp::LogicalNot | UnaryOp::BitwiseNot) => format!("!{inner}"),
                _ => format!("?{inner}"),
            }
        }
        EK::BinaryOp => {
            let ops = e.operands();
            if ops.len() == 2 {
                let (a, b) = (cond_key(ops[0]), cond_key(ops[1]));
                match e.binary_op() {
                    Some(BinaryOp::Equality | BinaryOp::CaseEquality) => format!("{a}=={b}"),
                    Some(BinaryOp::Inequality | BinaryOp::CaseInequality) => format!("{a}!={b}"),
                    _ => "?".to_string(),
                }
            } else {
                "?".to_string()
            }
        }
        EK::IntegerLiteral => e
            .constant_value()
            .and_then(|c| c.as_integer().and_then(|i| i.as_i64()))
            .map_or("?".to_string(), |v| v.to_string()),
        _ => "?".to_string(),
    }
}

/// A delayed signal of a negative timing check, driven as a copy of the original (31.9.4), or,
/// with the negative-limit option, as a copy of the really delayed signal (31.9.1).
pub(crate) fn lower_tc_copy<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    k: usize,
    j: usize,
) -> (ProcKind, Sensitivity, Body) {
    let info = cx.info();
    let (dst, src, ei) = info.tchecks[k].copies[j];
    let dly = info.tchecks[k].evs[ei].dly;
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    if let Some((p, ty)) = lw.place(dst) {
        let v = match dly {
            Some(i) => {
                let q = &info.dlys[i];
                rd(&mut lw, q.q, q.ty)
            }
            None => lw.expr(src),
        };
        let v = lw.fit(v, ty);
        lw.b.write(p, v, WriteKind::Blocking);
    }
    lw.b.ret(None);
    (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
}

/// The solved state of the delays of the negative-limit option: the delay of each delayed
/// signal and the limits in effect (31.9.1).
pub(crate) struct Solved {
    pub d: Vec<LocalId>,
    pub s: Vec<LocalId>,
    pub h: Vec<LocalId>,
    pub bad: LocalId,
}

/// One round of the delay solver: the least non-negative delays with `d[a] >= d[b] - s` and
/// `d[b] >= d[a] - h` for every check (longest paths by Bellman-Ford), and whether the system
/// has no solution (a positive cycle).
fn solve_round(lw: &mut Lw<'_, '_, '_, '_>, info: &crate::defs::DefInfo<'_>, sol: &Solved) {
    let real = lw.b.types().real();
    let bit = lw.b.types().bits(1, false, false);
    let zero = rconst(lw, 0.0);
    for &d in &sol.d {
        lw.b.assign(Place::Local(d), zero);
    }
    let relax = |lw: &mut Lw<'_, '_, '_, '_>, x: LocalId, y: LocalId, l: LocalId| {
        let dy = lw.b.read(Place::Local(y), real);
        let lv = lw.b.read(Place::Local(l), real);
        let t = rbin(lw, RealBinOp::Sub, dy, lv);
        let dx = lw.b.read(Place::Local(x), real);
        let gt = rbin(lw, RealBinOp::Gt, t, dx);
        if_then(lw, gt, |lw| {
            lw.b.assign(Place::Local(x), t);
        });
    };
    for _ in 0..info.dlys.len().max(1) {
        for (i, c) in info.negc.iter().enumerate() {
            relax(lw, sol.d[c.a], sol.d[c.b], sol.s[i]);
            relax(lw, sol.d[c.b], sol.d[c.a], sol.h[i]);
        }
    }
    let f0 = lw.b.uint(1, 0);
    lw.b.assign(Place::Local(sol.bad), f0);
    let eps = rconst(lw, 1e-9);
    for (i, c) in info.negc.iter().enumerate() {
        for (x, y, l) in [(c.a, c.b, sol.s[i]), (c.b, c.a, sol.h[i])] {
            let dy = lw.b.read(Place::Local(sol.d[y]), real);
            let lv = lw.b.read(Place::Local(l), real);
            let t = rbin(lw, RealBinOp::Sub, dy, lv);
            let dx = lw.b.read(Place::Local(sol.d[x]), real);
            let te = rbin(lw, RealBinOp::Sub, t, eps);
            let viol = rbin(lw, RealBinOp::Gt, te, dx);
            if_then(lw, viol, |lw| {
                let f1 = lw.b.uint(1, 1);
                lw.b.assign(Place::Local(sol.bad), f1);
            });
        }
    }
    let _ = bit;
}

/// 31.9.1: change the smallest negative limits to 0 (`all`: every negative limit).
fn zero_negatives(lw: &mut Lw<'_, '_, '_, '_>, sol: &Solved, all: bool) {
    let real = lw.b.types().real();
    let zero = rconst(lw, 0.0);
    let best = lw.b.local("$nbest", real);
    let big = rconst(lw, 1e300);
    lw.b.assign(Place::Local(best), big);
    let lims: Vec<LocalId> = sol.s.iter().chain(sol.h.iter()).copied().collect();
    if !all {
        for &l in &lims {
            let v = lw.b.read(Place::Local(l), real);
            let neg = rbin(lw, RealBinOp::Lt, v, zero);
            let mag = rbin(lw, RealBinOp::Sub, zero, v);
            let b0 = lw.b.read(Place::Local(best), real);
            let less = rbin(lw, RealBinOp::Lt, mag, b0);
            let both = lw.b.bin(BinOp::LogAnd, neg, less);
            if_then(lw, both, |lw| {
                lw.b.assign(Place::Local(best), mag);
            });
        }
    }
    for &l in &lims {
        let v = lw.b.read(Place::Local(l), real);
        let neg = rbin(lw, RealBinOp::Lt, v, zero);
        let hit = if all {
            neg
        } else {
            let mag = rbin(lw, RealBinOp::Sub, zero, v);
            let b0 = lw.b.read(Place::Local(best), real);
            let le = rbin(lw, RealBinOp::Le, mag, b0);
            lw.b.bin(BinOp::LogAnd, neg, le)
        };
        if_then(lw, hit, |lw| {
            lw.b.assign(Place::Local(l), zero);
        });
    }
}

fn solve_retry(
    lw: &mut Lw<'_, '_, '_, '_>,
    info: &crate::defs::DefInfo<'_>,
    sol: &Solved,
    depth: u32,
) {
    let bit = lw.b.types().bits(1, false, false);
    let bad = lw.b.read(Place::Local(sol.bad), bit);
    if_then(lw, bad, |lw| {
        if depth == 0
            && let Some(w) = info.neg_warn
        {
            let u32t = lw.b.types().bits(32, false, false);
            let wv = rd(lw, w, u32t);
            let z = lw.b.uint(32, 0);
            let first = lw.b.bin(BinOp::Eq, wv, z);
            if_then(lw, first, |lw| {
                let one = lw.b.uint(32, 1);
                lw.b.assign(Place::Var(w), one);
                let void = lw.b.types().void();
                lw.sys_emit(
                    void,
                    SysFn::Display {
                        kind: carc_ir::DisplayKind::Display,
                        fmt: "Warning: inconsistent negative timing check limits in %m: the smallest negative limits are changed to 0 (IEEE 1800-2023 31.9.1)".to_string(),
                        fd: false,
                    },
                    vec![],
                );
            });
        }
        zero_negatives(lw, sol, depth >= 2);
        solve_round(lw, info, sol);
        if depth < 2 {
            solve_retry(lw, info, sol, depth + 1);
        }
    });
}

/// Emit the solver of the delays of the delayed signals (31.9.1) into the current process: the
/// delays, and the limits in effect, are left in locals.
pub(crate) fn emit_solve(lw: &mut Lw<'_, '_, '_, '_>, info: &crate::defs::DefInfo<'_>) -> Solved {
    let real = lw.b.types().real();
    let bit = lw.b.types().bits(1, false, false);
    let mut sol = Solved {
        d: Vec::new(),
        s: Vec::new(),
        h: Vec::new(),
        bad: lw.b.local("$nbad", bit),
    };
    for i in 0..info.dlys.len() {
        sol.d.push(lw.b.local(&format!("$nd{i}"), real));
    }
    for (i, c) in info.negc.iter().enumerate() {
        let sl = lw.b.local(&format!("$ns{i}"), real);
        let hl = lw.b.local(&format!("$nh{i}"), real);
        let sv = rd(lw, c.ls, real);
        let hv = rd(lw, c.lh, real);
        lw.b.assign(Place::Local(sl), sv);
        lw.b.assign(Place::Local(hl), hv);
        sol.s.push(sl);
        sol.h.push(hl);
    }
    solve_round(lw, info, &sol);
    solve_retry(lw, info, &sol, 0);
    sol
}

/// The delayed copy process of delayed signal `i` (`Item::TcDelay`, 31.9.1): the signal
/// reaches `q` after its solved delay (a transport delay: every edge arrives); changes at time 0
/// are the initial state and arrive at once.
pub(crate) fn lower_tc_delay<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    i: usize,
) -> (ProcKind, Sensitivity, Body) {
    let info = cx.info();
    let dl = &info.dlys[i];
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let real = lw.b.types().real();
    let Some((place, _)) = lw.place(dl.src) else {
        lw.b.ret(None);
        return (ProcKind::Always, Sensitivity::None, lw.b.finish());
    };
    let terms = vec![EventTerm {
        edge: Edge::Change,
        place,
        iff: None,
    }];
    let now = lw.sys_emit(real, SysFn::RealTime, vec![]);
    let cur = lw.expr(dl.src);
    let cur = lw.fit(cur, dl.ty);
    let sol = emit_solve(&mut lw, info);
    let dv = lw.b.read(Place::Local(sol.d[i]), real);
    let zero = rconst(&mut lw, 0.0);
    let pos = rbin(&mut lw, RealBinOp::Gt, dv, zero);
    let late = rbin(&mut lw, RealBinOp::Gt, now, zero);
    let delayed = lw.b.bin(BinOp::LogAnd, pos, late);
    let (yes, no, join) = (lw.b.new_block(), lw.b.new_block(), lw.b.new_block());
    lw.b.branch(delayed, yes, no);
    lw.b.switch_to(yes);
    lw.b.write(
        Place::Var(dl.q),
        cur,
        WriteKind::NonBlocking { delay: Some(dv) },
    );
    lw.b.jump(join);
    lw.b.switch_to(no);
    lw.b.assign(Place::Var(dl.q), cur);
    lw.b.jump(join);
    lw.b.switch_to(join);
    let done = lw.b.new_block();
    lw.b.wait(EventExpr { terms }, done);
    lw.b.switch_to(done);
    lw.b.ret(None);
    (ProcKind::Always, Sensitivity::None, lw.b.finish())
}

/// A limit of check `c` as adjusted for the delayed signals (31.9.1): the setup side grows by
/// the delay of the reference less that of the data, the hold side by the reverse; below 0 it is 0.
fn adj_lim(
    lw: &mut Lw<'_, '_, '_, '_>,
    c: &TcCheck<'_>,
    sol: &Option<Solved>,
    i: usize,
) -> ValueId {
    use sv_lang::SystemTimingCheckKind as K;
    let real = lw.b.types().real();
    let raw = rd(lw, c.lims[i], real);
    let (Some(sol), Some(a), Some(b)) = (sol, c.evs[0].dly, c.evs.get(1).and_then(|e| e.dly))
    else {
        return raw;
    };
    let setup_side = match c.kind {
        K::SetupHold => i == 0,
        K::RecRem => i == 1,
        K::Setup | K::Removal => true,
        _ => false,
    };
    let base = match c.ci {
        Some(ci) => lw.b.read(
            Place::Local(if setup_side { sol.s[ci] } else { sol.h[ci] }),
            real,
        ),
        None => raw,
    };
    let (da, db) = (
        lw.b.read(Place::Local(sol.d[a]), real),
        lw.b.read(Place::Local(sol.d[b]), real),
    );
    let shift = if setup_side {
        rbin(lw, RealBinOp::Sub, da, db)
    } else {
        rbin(lw, RealBinOp::Sub, db, da)
    };
    let v = rbin(lw, RealBinOp::Add, base, shift);
    let r = lw.b.local("$adj", real);
    lw.b.assign(Place::Local(r), v);
    let z = rconst(lw, 0.0);
    let neg = rbin(lw, RealBinOp::Lt, v, z);
    if_then(lw, neg, |lw| {
        lw.b.assign(Place::Local(r), z);
    });
    lw.b.read(Place::Local(r), real)
}
