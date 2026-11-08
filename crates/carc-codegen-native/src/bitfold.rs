// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Bit-loop folding: a counted loop of single-bit assignments `y[f(i)] = g(x[h(i)])` with unit
//! strides becomes one word-wide assignment (lane `v8-unroll`).
//!
//! The Keccak state of OpenTitan's KMAC is moved between a flat 1 600-bit vector and a
//! `[4:0][4:0][63:0]` box by loops of 1 600 single-bit copies (`bitarray_to_box`,
//! `box_to_bitarray`) and theta xors the rows bit by bit; run as written each bit costs a few
//! dozen instructions (checked offsets, a one-bit `w_get`/`w_put`), 7.4 % of OpenTitan's cycles.
//!
//! Verilator code read: `V3Unroll.cpp` (`UnrollOneVisitor`, `V3Unroll::unrollAll`) unrolls a loop
//! with a constant trip count up to `--unroll-count` (and `--unroll-stmts` statements in total),
//! then `V3Const` joins the adjacent one-bit selects (`ifAdjacentSel`, `replaceConcatSel`,
//! `V3Const.cpp` ~4585) into word operations. Departure: the unrolled copies are not
//! materialised. The loop is recognised as a whole (a lane-wise map over the iterations) and the
//! words are produced directly: this is the result of unroll + adjacent-select merge for a
//! loop whose indices are affine with unit stride, without the `count x body` intermediate code.
//! `--unroll-count` and `--unroll-stmts` are honoured like Verilator's: a loop with more
//! iterations than `--unroll-count`, or more statements in total than `--unroll-stmts`, stays a
//! loop.
//!
//! # The rewrite
//! The shape (CFG, `H` header, `B` single-block body, `P` the only other predecessor of `H`):
//!
//! ```text
//! P: .. write iv, K; jump H        H: r = read iv; c = lt r, BND; br c, B, X
//! B: pure ops; write dst[..][a+iv] = f(extract(S1, b1+iv, 1), .., invariant bits);
//!    write iv, iv + 1; jump H
//! ```
//!
//! becomes `P: ..; jump G` with
//!
//! ```text
//! G: the invariant parts of the offsets at iv = K; g = every slice and extract is in range
//!    br g, F, H                    (H and B stay: they are the loop as written, the slow path)
//! F: write dst[..][a(K) +: N] = f(extract(S1, b1(K) +: N, 1), ..); write iv, K+N; jump H
//! ```
//!
//! (F jumps back to `H`, whose test now fails: the values `H` defines stay defined for what follows the loop.)
//!
//! where `N` is the trip count, `f` a bitwise expression (`& | ^ ~^ ~`) and the invariant one-bit
//! operands are replicated. The guard makes every select in range, so the word write equals the
//! `N` one-bit writes whatever clipping or X rule a partly out-of-range select would follow (the
//! slow path keeps the original semantics there). The destination root is a local (or a variable
//! when the loop reads no variable: ports may alias storage) that no other operand reads, so the
//! order of the bit writes cannot be observed. Two-state values only.
//!
//! `CARC_NO_BITFOLD=1` (at generation time) keeps every loop as written.

use carc_ir::{
    BinOp, Block, BlockId, Body, Const, ConstBits, Design, Idx, Op, Place, SliceDir, Terminator,
    TypeId, TypeTable, UnOp, ValueDef, ValueId, VarId, VarKind, WriteKind, XBranch,
};
use std::collections::{HashMap, HashSet};

/// Limits of the rewrite (Verilator's `--unroll-count`, `--unroll-stmts`).
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Longest trip count that is rewritten.
    pub count: u64,
    /// Most statements (trip count times body ops) that are rewritten.
    pub stmts: u64,
    /// Loops whose induction variable is a module-scope variable and whose destination is a
    /// variable that the loop does not read (Verilog-2001 `integer j; reg [W-1:0] r;`). Off with
    /// `CARC_NO_BITFOLD_VAR=1` at generation time.
    pub vars: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            count: 64,
            stmts: 30000,
            vars: std::env::var_os("CARC_NO_BITFOLD_VAR").is_none(),
        }
    }
}

/// Rewrite the bit loops of every body of `d`; returns the number of loops rewritten.
pub fn fold_bit_loops(d: &mut Design, cfg: &Config) -> usize {
    // the index-select loops (`idxsel.rs`) go through the same entry point
    let sel = crate::idxsel::rewrite_index_select_loops(d);
    if std::env::var_os("CARC_NO_BITFOLD").is_some() {
        return sel;
    }
    let mut n = sel;
    let Design {
        types,
        defs,
        packages,
        ..
    } = d;
    for def in defs.iter_mut() {
        let infos: Vec<Option<VarInfo>> = def
            .vars
            .iter()
            .map(|v| {
                types.bits_info(v.ty).map(|i| VarInfo {
                    width: i.width,
                    ty: v.ty,
                    // a variable of this module that no port connection can alias and nothing
                    // outside the model drives or observes
                    plain: matches!(v.kind, VarKind::Variable { .. })
                        && !v.attrs.public
                        && !v.attrs.proc_tri,
                })
            })
            .collect();
        for body in def.bodies.iter_mut() {
            n += fold_body(
                types,
                &|v: usize| infos.get(v).copied().flatten(),
                body,
                cfg,
            );
        }
    }
    for pkg in packages.iter_mut() {
        for body in pkg.bodies.iter_mut() {
            n += fold_body(types, &|_| None, body, cfg);
        }
    }
    n
}

/// What the rewrite needs to know about a variable of the owning definition.
#[derive(Clone, Copy)]
struct VarInfo {
    width: u32,
    ty: TypeId,
    /// A plain module variable: not a port, not a net, not `public`.
    plain: bool,
}

fn fold_body(
    types: &mut TypeTable,
    var_info: &dyn Fn(usize) -> Option<VarInfo>,
    body: &mut Body,
    cfg: &Config,
) -> usize {
    // quick filter: a body with a bit write in a block that jumps back is rare
    if body.blocks.len() < 3 {
        return 0;
    }
    let nblocks = body.blocks.len();
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); nblocks];
    for (b, blk) in body.blocks.iter_enumerated() {
        for s in blk.term.successors() {
            preds[s.index()].push(b.index());
        }
    }
    let mut done = 0;
    for h in 0..nblocks {
        if let Some(nb) = try_fold(types, var_info, body, h, &preds, cfg) {
            *body = nb;
            done += 1;
        }
    }
    done
}

/// What a lane of the loop computes: a width-1 bitwise expression of loads at `iv`-affine
/// positions and invariant bits.
enum Lane {
    Load { src: ValueId, lsb: ValueId },
    Not(Box<Lane>),
    Bin(BinOp, Box<Lane>, Box<Lane>),
    Inv(ValueId),
}

/// The induction variable: a local, or (Verilog-2001 `integer i;` at module scope) a variable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Iv {
    Local(carc_ir::LocalId),
    Var(VarId),
}

impl Iv {
    fn place(self) -> Place {
        match self {
            Iv::Local(l) => Place::Local(l),
            Iv::Var(v) => Place::Var(v),
        }
    }
    fn of(p: &Place) -> Option<Iv> {
        match p {
            Place::Local(l) => Some(Iv::Local(*l)),
            Place::Var(v) => Some(Iv::Var(*v)),
            _ => None,
        }
    }
}

struct Loop {
    h: usize,
    b: usize,
    p: usize,
    iv: Iv,
    iv_ty: TypeId,
    k: u64,
    n: u64,
}

fn two_state(types: &TypeTable, ty: TypeId) -> Option<u32> {
    let i = types.bits_info(ty)?;
    (!i.four_state).then_some(i.width)
}

/// The loop with header `h`, rewritten on a copy of the body.
fn try_fold(
    types: &mut TypeTable,
    var_info: &dyn Fn(usize) -> Option<VarInfo>,
    body: &Body,
    h: usize,
    preds: &[Vec<usize>],
    cfg: &Config,
) -> Option<Body> {
    let l = find_loop(types, var_info, body, h, preds, cfg.vars)?;
    if l.n < 2 || l.n > cfg.count {
        return None;
    }
    let bblk = &body.blocks[BlockId::new(l.b)];
    if l.n.saturating_mul(bblk.ops.len() as u64) > cfg.stmts {
        return None;
    }
    // values defined in the loop (H and B)
    let inner: HashSet<ValueId> = body.blocks[BlockId::new(l.h)]
        .ops
        .iter()
        .chain(bblk.ops.iter())
        .copied()
        .collect();
    let ivread: HashSet<ValueId> = inner
        .iter()
        .copied()
        .filter(|v| matches!(&body.values[*v].op, Op::Read(p) if Iv::of(p) == Some(l.iv)))
        .collect();
    // B: pure ops, one write, the increment last
    let (last, rest) = bblk.ops.split_last()?;
    let Op::Write {
        place: w_iv,
        value: inc,
        kind: WriteKind::Blocking,
    } = &body.values[*last].op
    else {
        return None;
    };
    if Iv::of(w_iv) != Some(l.iv) {
        return None;
    }
    let Op::Bin(BinOp::Add, a, c) = &body.values[*inc].op else {
        return None;
    };
    let one = |v: &ValueId| body.const_value(*v) == Some(1);
    if !((ivread.contains(a) && one(c)) || (ivread.contains(c) && one(a))) {
        return None;
    }
    let mut store: Option<ValueId> = None;
    for v in rest {
        let op = &body.values[*v].op;
        if op.has_effect() {
            if store.is_some() {
                return None;
            }
            store = Some(*v);
        } else if !pure_ok(op) {
            return None;
        }
    }
    let store = store?;
    let Op::Write {
        place,
        value,
        kind: WriteKind::Blocking,
    } = &body.values[store].op
    else {
        return None;
    };
    let dep = |v: ValueId| depends(body, &inner, &ivread, v);
    // the destination: a chain of slices over a local (or variable)
    let mut chain: Vec<(ValueId, u32, SliceDir)> = Vec::new();
    let mut p = place;
    let root = loop {
        match p {
            Place::Slice(base, lsb, w, dir) => {
                chain.push((*lsb, *w, *dir));
                p = base;
            }
            Place::Local(_) | Place::Var(_) => break p,
            _ => return None,
        }
    };
    let (outer_lsb, outer_w, _) = *chain.first()?;
    if outer_w != 1 || !wide_chain(types, body, &inner, &ivread, outer_lsb) {
        return None;
    }
    for (lsb, _, _) in chain.iter().skip(1) {
        if dep(*lsb) {
            return None;
        }
    }
    let root_w = match root {
        Place::Local(id) => two_state(types, body.locals[*id].ty)?,
        Place::Var(v) => var_info(v.index())?.width,
        _ => return None,
    };
    // the lane expression
    let mut loads: Vec<(ValueId, ValueId)> = Vec::new();
    let lane = build_lane(types, body, &inner, &ivread, *value, None, &mut loads)?;
    if loads.is_empty() {
        return None;
    }
    // what the invariant parts read must not alias the destination
    let mut reads_var = false;
    let mut cloned: Vec<ValueId> = Vec::new();
    collect_invariant(&lane, &chain, &mut cloned);
    for (s, lsb) in &loads {
        cloned.push(*s);
        cloned.push(*lsb);
    }
    let mut seen: HashSet<ValueId> = HashSet::new();
    let mut work = cloned.clone();
    while let Some(v) = work.pop() {
        if !inner.contains(&v) || !seen.insert(v) {
            continue;
        }
        let op = &body.values[v].op;
        if !pure_ok(op) {
            return None;
        }
        two_state(types, body.values[v].ty)?;
        if let Op::Read(rp) = op {
            match rp.root()? {
                Place::Local(x) => {
                    if matches!(root, Place::Local(r) if r == x) {
                        return None;
                    }
                }
                Place::Var(x) => {
                    reads_var = true;
                    if matches!(root, Place::Var(r) if r == x) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        op.operands(&mut |x| work.push(x));
    }
    if reads_var
        && let Place::Var(v) = root
        && !(cfg.vars && var_info(v.index()).is_some_and(|vi| vi.plain))
    {
        return None;
    }
    // the iterations split where a select of an offset (`z == 0 ? 63 : z - 1`) changes its arm:
    // each piece has unit-stride offsets
    let mut cuts: Vec<u64> = vec![l.k, l.k + l.n];
    breakpoints(body, &inner, &ivread, outer_lsb, &mut cuts);
    for (_, lsb) in &loads {
        breakpoints(body, &inner, &ivread, *lsb, &mut cuts);
    }
    cuts.retain(|c| *c >= l.k && *c <= l.k + l.n);
    cuts.sort_unstable();
    cuts.dedup();
    if cuts.len() > 5 {
        return None;
    }
    // build on a copy
    let mut nb = body.clone();
    let bit_ty = body.values[*value].ty;
    let cond_ty = body.values[match &body.blocks[BlockId::new(l.h)].term {
        Terminator::Branch { cond, .. } => *cond,
        _ => return None,
    }]
    .ty;
    let loc = body.values[store].loc;
    let void_ty = body.values[store].ty;
    let iv_w = types.bits_info(l.iv_ty)?.width;
    let mut gops: Vec<ValueId> = Vec::new();
    let mut fops: Vec<ValueId> = Vec::new();
    let mut gcond: Option<ValueId> = None;
    for seg in cuts.windows(2) {
        let (s0, e0) = (seg[0], seg[1]);
        let n = (e0 - s0) as u32;
        let nty = types.bits(n, false, false);
        // the offsets of this piece must be unit-stride
        let mut seg_loads: Vec<(ValueId, ValueId)> = Vec::new();
        if n >= 2 && affine(body, &inner, &ivread, outer_lsb, s0 as i64)? != 1 {
            return None;
        }
        let seg_lane = build_lane(
            types,
            body,
            &inner,
            &ivread,
            *value,
            (n >= 2).then_some(s0 as i64),
            &mut seg_loads,
        )?;
        let mut cx = Cloner {
            body: &mut nb,
            inner: &inner,
            ivread: &ivread,
            iv_w,
            k: s0,
            memo: HashMap::new(),
            out: Vec::new(),
        };
        // the destination place with every offset taken at iv = first of the piece
        let mut guards: Vec<(ValueId, u32, u32)> = Vec::new(); // (lsb value, parent width, width)
        let mut new_chain: Vec<(ValueId, u32, SliceDir)> = Vec::new();
        for (i, (lsb, w, dir)) in chain.iter().enumerate() {
            let lsb0 = cx.clone_val(*lsb)?;
            let parent_w = if i + 1 < chain.len() {
                chain[i + 1].1
            } else {
                root_w
            };
            let width = if i == 0 { n } else { *w };
            if parent_w < width {
                return None;
            }
            guards.push((lsb0, parent_w, width));
            new_chain.push((lsb0, width, *dir));
        }
        let mut load_ids: HashMap<(ValueId, ValueId), (ValueId, ValueId)> = HashMap::new();
        for (s, lsb) in &seg_loads {
            let sv = cx.clone_val(*s)?;
            let lsb0 = cx.clone_val(*lsb)?;
            let sw = two_state(types, cx.body.values[sv].ty)?;
            if sw < n {
                return None;
            }
            guards.push((lsb0, sw, n));
            load_ids.insert((*s, *lsb), (sv, lsb0));
        }
        let mut inv_ids: HashMap<ValueId, ValueId> = HashMap::new();
        let mut invs: Vec<ValueId> = Vec::new();
        lane_invariants(&seg_lane, &mut invs);
        for v in invs {
            let c = cx.clone_val(v)?;
            inv_ids.insert(v, c);
        }
        gops.append(&mut cx.out);
        for (lsb0, pw, w) in guards {
            let lty = cx.body.values[lsb0].ty;
            let li = types.bits_info(lty)?;
            if li.four_state || li.width < 32 || u64::from(pw) >= (1u64 << (li.width - 1).min(62)) {
                return None;
            }
            let uty = types.bits(li.width, false, false);
            let u = if li.signed {
                push(cx.body, uty, Op::Cast(lsb0), loc, &mut gops)
            } else {
                lsb0
            };
            let lim = push(
                cx.body,
                uty,
                Op::Const(Const::Bits(ConstBits::from_u64(
                    li.width,
                    u64::from(pw - w),
                ))),
                loc,
                &mut gops,
            );
            let c = push(cx.body, cond_ty, Op::Bin(BinOp::Le, u, lim), loc, &mut gops);
            gcond = Some(match gcond {
                None => c,
                Some(g) => push(cx.body, cond_ty, Op::Bin(BinOp::And, g, c), loc, &mut gops),
            });
        }
        // the word write of this piece
        let nv = emit_lane(
            cx.body, &seg_lane, &load_ids, &inv_ids, n, nty, bit_ty, loc, &mut fops,
        )?;
        let mut place = root.clone();
        for (lsb0, w, dir) in new_chain.iter().rev() {
            place = Place::Slice(Box::new(place), *lsb0, *w, *dir);
        }
        push(
            cx.body,
            void_ty,
            Op::Write {
                place,
                value: nv,
                kind: WriteKind::Blocking,
            },
            loc,
            &mut fops,
        );
    }
    let gcond = gcond?;
    let fin = push(
        &mut nb,
        l.iv_ty,
        Op::Const(Const::Bits(ConstBits::from_u64(iv_w, l.k + l.n))),
        loc,
        &mut fops,
    );
    push(
        &mut nb,
        void_ty,
        Op::Write {
            place: l.iv.place(),
            value: fin,
            kind: WriteKind::Blocking,
        },
        loc,
        &mut fops,
    );
    let term_loc = nb.blocks[BlockId::new(l.p)].term_loc;
    let f = nb.blocks.push(Block {
        ops: fops,
        term: Terminator::Jump(BlockId::new(l.h)),
        term_loc,
    });
    let g = nb.blocks.push(Block {
        ops: gops,
        term: Terminator::Branch {
            cond: gcond,
            then_: f,
            else_: BlockId::new(l.h),
            x_is: XBranch::Else,
        },
        term_loc,
    });
    nb.blocks[BlockId::new(l.p)].term = Terminator::Jump(g);
    Some(nb)
}

fn push(
    body: &mut Body,
    ty: TypeId,
    op: Op,
    loc: carc_ir::SrcLoc,
    out: &mut Vec<ValueId>,
) -> ValueId {
    let v = body.values.push(ValueDef { ty, op, loc });
    out.push(v);
    v
}

/// Ops that may be copied to another block: no effect, only the arithmetic the lanes use.
fn pure_ok(op: &Op) -> bool {
    matches!(
        op,
        Op::Read(_)
            | Op::Const(Const::Bits(_))
            | Op::Un(..)
            | Op::Bin(..)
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

/// Does `v` (a value of H or B) depend on the induction variable?
fn depends(body: &Body, inner: &HashSet<ValueId>, ivread: &HashSet<ValueId>, v: ValueId) -> bool {
    if !inner.contains(&v) {
        return false;
    }
    if ivread.contains(&v) {
        return true;
    }
    let mut dep = false;
    body.values[v]
        .op
        .operands(&mut |x| dep = dep || depends(body, inner, ivread, x));
    dep
}

/// The coefficient of the induction variable in the offset `v` (0 when it does not depend on it),
/// or `None` when `v` is not a plain affine expression of it. Every step of a dependent chain is
/// 32 bits or wider, so with the guard (the offsets at the first iteration are in range and small)
/// nothing wraps.
fn affine(
    body: &Body,
    inner: &HashSet<ValueId>,
    ivread: &HashSet<ValueId>,
    v: ValueId,
    z0: i64,
) -> Option<i64> {
    if !depends(body, inner, ivread, v) {
        return Some(0);
    }
    if ivread.contains(&v) {
        return Some(1);
    }
    let rec = |x: ValueId| affine(body, inner, ivread, x, z0);
    match &body.values[v].op {
        Op::ZExt(a) | Op::SExt(a) | Op::Cast(a) => rec(*a),
        Op::Bin(BinOp::Add, a, b) => Some(rec(*a)? + rec(*b)?),
        Op::Bin(BinOp::Sub, a, b) => Some(rec(*a)? - rec(*b)?),
        Op::Bin(BinOp::Mul, a, b) => {
            let (ca, cb) = (rec(*a)?, rec(*b)?);
            match (ca, cb) {
                (0, c) => Some(c * i64::try_from(body.const_value(*a)?).ok()?),
                (c, 0) => Some(c * i64::try_from(body.const_value(*b)?).ok()?),
                _ => None,
            }
        }
        Op::Mux(c, a, b) => {
            if cond_at(body, inner, ivread, *c, z0)? {
                rec(*a)
            } else {
                rec(*b)
            }
        }
        _ => None,
    }
}

/// `iv <op> const` evaluated at `iv = z0` (the only select conditions the pieces are cut at).
fn cond_at(
    body: &Body,
    inner: &HashSet<ValueId>,
    ivread: &HashSet<ValueId>,
    c: ValueId,
    z0: i64,
) -> Option<bool> {
    if depends(body, inner, ivread, c) {
        let Op::Bin(op, a, b) = &body.values[c].op else {
            return None;
        };
        if !ivread.contains(a) {
            return None;
        }
        let k = i64::try_from(body.const_value(*b)?).ok()?;
        return match op {
            BinOp::Eq => Some(z0 == k),
            BinOp::Ne => Some(z0 != k),
            BinOp::Lt => Some(z0 < k),
            BinOp::Le => Some(z0 <= k),
            BinOp::Gt => Some(z0 > k),
            BinOp::Ge => Some(z0 >= k),
            _ => None,
        };
    }
    None
}

/// Iterations at which a select of the offset `v` may change its arm.
fn breakpoints(
    body: &Body,
    inner: &HashSet<ValueId>,
    ivread: &HashSet<ValueId>,
    v: ValueId,
    out: &mut Vec<u64>,
) {
    if !depends(body, inner, ivread, v) {
        return;
    }
    if let Op::Mux(c, ..) = &body.values[v].op
        && let Op::Bin(op, a, b) = &body.values[*c].op
        && ivread.contains(a)
        && let Some(k) = body.const_value(*b)
    {
        match op {
            BinOp::Eq | BinOp::Ne => out.extend([k, k + 1]),
            BinOp::Lt | BinOp::Ge => out.push(k),
            BinOp::Le | BinOp::Gt => out.push(k + 1),
            _ => {}
        }
    }
    let mut args = Vec::new();
    body.values[v].op.operands(&mut |x| args.push(x));
    for x in args {
        breakpoints(body, inner, ivread, x, out);
    }
}

fn build_lane(
    types: &TypeTable,
    body: &Body,
    inner: &HashSet<ValueId>,
    ivread: &HashSet<ValueId>,
    v: ValueId,
    z0: Option<i64>,
    loads: &mut Vec<(ValueId, ValueId)>,
) -> Option<Lane> {
    let info = types.bits_info(body.values[v].ty)?;
    if info.width != 1 || info.four_state || info.signed {
        return None;
    }
    if !depends(body, inner, ivread, v) {
        return Some(Lane::Inv(v));
    }
    match &body.values[v].op {
        Op::Extract {
            value,
            lsb,
            width: 1,
        } => {
            if depends(body, inner, ivread, *value)
                || z0.is_some_and(|z0| affine(body, inner, ivread, *lsb, z0) != Some(1))
            {
                return None;
            }
            // every step of the offset must be wide enough not to wrap
            if !wide_chain(types, body, inner, ivread, *lsb) {
                return None;
            }
            loads.push((*value, *lsb));
            Some(Lane::Load {
                src: *value,
                lsb: *lsb,
            })
        }
        Op::Un(UnOp::Not, a) => Some(Lane::Not(Box::new(build_lane(
            types, body, inner, ivread, *a, z0, loads,
        )?))),
        Op::Bin(op @ (BinOp::And | BinOp::Or | BinOp::Xor | BinOp::Xnor), a, b) => Some(Lane::Bin(
            *op,
            Box::new(build_lane(types, body, inner, ivread, *a, z0, loads)?),
            Box::new(build_lane(types, body, inner, ivread, *b, z0, loads)?),
        )),
        _ => None,
    }
}

/// Every dependent value of the offset chain is at least 32 bits wide and two-state.
fn wide_chain(
    types: &TypeTable,
    body: &Body,
    inner: &HashSet<ValueId>,
    ivread: &HashSet<ValueId>,
    v: ValueId,
) -> bool {
    if !depends(body, inner, ivread, v) {
        return true;
    }
    let Some(i) = types.bits_info(body.values[v].ty) else {
        return false;
    };
    if i.four_state || i.width < 32 {
        return false;
    }
    let mut ok = true;
    let mut visit = |x: ValueId| ok = ok && wide_chain(types, body, inner, ivread, x);
    match &body.values[v].op {
        // the condition of a select is a bit: only its arms are offsets
        Op::Mux(_, a, b) => {
            visit(*a);
            visit(*b);
        }
        op => op.operands(&mut visit),
    }
    ok
}

fn collect_invariant(lane: &Lane, chain: &[(ValueId, u32, SliceDir)], out: &mut Vec<ValueId>) {
    for (l, _, _) in chain {
        out.push(*l);
    }
    lane_invariants(lane, out);
}

fn lane_invariants(lane: &Lane, out: &mut Vec<ValueId>) {
    match lane {
        Lane::Load { .. } => {}
        Lane::Not(a) => lane_invariants(a, out),
        Lane::Bin(_, a, b) => {
            lane_invariants(a, out);
            lane_invariants(b, out);
        }
        Lane::Inv(v) => out.push(*v),
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_lane(
    body: &mut Body,
    lane: &Lane,
    loads: &HashMap<(ValueId, ValueId), (ValueId, ValueId)>,
    invs: &HashMap<ValueId, ValueId>,
    n: u32,
    nty: TypeId,
    bit_ty: TypeId,
    loc: carc_ir::SrcLoc,
    out: &mut Vec<ValueId>,
) -> Option<ValueId> {
    let _ = bit_ty;
    Some(match lane {
        Lane::Load { src, lsb } => {
            let (s0, lsb0) = loads[&(*src, *lsb)];
            push(
                body,
                nty,
                Op::Extract {
                    value: s0,
                    lsb: lsb0,
                    width: n,
                },
                loc,
                out,
            )
        }
        Lane::Not(a) => {
            let a = emit_lane(body, a, loads, invs, n, nty, bit_ty, loc, out)?;
            push(body, nty, Op::Un(UnOp::Not, a), loc, out)
        }
        Lane::Bin(op, a, b) => {
            let a = emit_lane(body, a, loads, invs, n, nty, bit_ty, loc, out)?;
            let b = emit_lane(body, b, loads, invs, n, nty, bit_ty, loc, out)?;
            push(body, nty, Op::Bin(*op, a, b), loc, out)
        }
        Lane::Inv(v) => push(body, nty, Op::Replicate(invs[v], n), loc, out),
    })
}

/// Copies the pure ops of the loop that an offset or an invariant bit is computed from, with the
/// induction variable replaced by its first value.
struct Cloner<'a> {
    body: &'a mut Body,
    inner: &'a HashSet<ValueId>,
    ivread: &'a HashSet<ValueId>,
    iv_w: u32,
    k: u64,
    memo: HashMap<ValueId, ValueId>,
    out: Vec<ValueId>,
}

impl Cloner<'_> {
    fn clone_val(&mut self, v: ValueId) -> Option<ValueId> {
        if !self.inner.contains(&v) {
            return Some(v);
        }
        if let Some(c) = self.memo.get(&v) {
            return Some(*c);
        }
        let ValueDef { ty, op, loc } = self.body.values[v].clone();
        let new = if self.ivread.contains(&v) {
            ValueDef {
                ty,
                op: Op::Const(Const::Bits(ConstBits::from_u64(self.iv_w, self.k))),
                loc,
            }
        } else {
            if !pure_ok(&op) {
                return None;
            }
            let mut op = op;
            let mut args = Vec::new();
            op.operands(&mut |x| args.push(x));
            let mut map: HashMap<ValueId, ValueId> = HashMap::new();
            for a in args {
                if let std::collections::hash_map::Entry::Vacant(e) = map.entry(a) {
                    e.insert(self.clone_val(a)?);
                }
            }
            op.operands_mut(&mut |x| *x = map[x]);
            ValueDef { ty, op, loc }
        };
        let id = self.body.values.push(new);
        self.out.push(id);
        self.memo.insert(v, id);
        Some(id)
    }
}

/// The counted loop headed by block `h`, if it has the canonical shape.
fn find_loop(
    types: &TypeTable,
    var_info: &dyn Fn(usize) -> Option<VarInfo>,
    body: &Body,
    h: usize,
    preds: &[Vec<usize>],
    vars: bool,
) -> Option<Loop> {
    let hb = &body.blocks[BlockId::new(h)];
    let Terminator::Branch {
        cond,
        then_: b,
        else_: x,
        ..
    } = &hb.term
    else {
        return None;
    };
    let b = b.index();
    if b == h || x.index() == h || x.index() == b {
        return None;
    }
    let bblk = &body.blocks[BlockId::new(b)];
    if !matches!(&bblk.term, Terminator::Jump(t) if t.index() == h) {
        return None;
    }
    let mut hp: Vec<usize> = preds[h].clone();
    hp.sort_unstable();
    hp.dedup();
    if hp.len() != 2 || !hp.contains(&b) || preds[b] != [h] {
        return None;
    }
    let p = *hp.iter().find(|q| **q != b)?;
    if !matches!(&body.blocks[BlockId::new(p)].term, Terminator::Jump(t) if t.index() == h) {
        return None;
    }
    // H: pure ops and the compare
    for v in &hb.ops {
        let ok = matches!(
            &body.values[*v].op,
            Op::Read(Place::Local(_) | Place::Var(_))
                | Op::Const(Const::Bits(_))
                | Op::Bin(..)
                | Op::Un(..)
                | Op::Cast(_)
                | Op::ZExt(_)
                | Op::SExt(_)
                | Op::Trunc(_)
        );
        if !ok {
            return None;
        }
    }
    let Op::Bin(cmp @ (BinOp::Lt | BinOp::Le), r, bnd) = &body.values[*cond].op else {
        return None;
    };
    let Op::Read(ivp) = &body.values[*r].op else {
        return None;
    };
    let iv = Iv::of(ivp)?;
    let iv_ty = match iv {
        Iv::Local(l) => body.locals[l].ty,
        Iv::Var(v) => {
            let vi = var_info(v.index())?;
            if !vars || !vi.plain {
                return None;
            }
            vi.ty
        }
    };
    let info = types.bits_info(iv_ty)?;
    if info.four_state
        || info.width < 32
        || types.bits_info(body.values[*r].ty)?.width != info.width
    {
        return None;
    }
    let bnd = body.const_value(*bnd)?;
    if bnd >= 1 << 30 {
        return None;
    }
    // P: the last write of the induction variable is a constant
    let pb = &body.blocks[BlockId::new(p)];
    let mut k = None;
    for v in pb.ops.iter().rev() {
        if let Op::Write { place, value, kind } = &body.values[*v].op
            && Iv::of(place) == Some(iv)
        {
            if *kind != WriteKind::Blocking {
                return None;
            }
            k = Some(body.const_value(*value)?);
            break;
        }
    }
    let k = k?;
    if k >= 1 << 30 {
        return None;
    }
    let end = if matches!(cmp, BinOp::Le) {
        bnd + 1
    } else {
        bnd
    };
    if end <= k {
        return None;
    }
    Some(Loop {
        h,
        b,
        p,
        iv,
        iv_ty,
        k,
        n: end - k,
    })
}
