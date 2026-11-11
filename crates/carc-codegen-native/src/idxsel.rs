// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Index-select loops: a counted loop whose every effect sits behind an equality of a
//! loop-invariant value with the induction variable runs only the iterations that can match
//! (lane `v8-snap`).
//!
//! A register-file or table read is often written as
//!
//! ```text
//! for (int j = 0; j < D; j++) if (addr == D'(j)) rd = mem[j];
//! ```
//!
//! (VeeR EL2's `BHT_rd_mux`: 256 iterations, one of which does anything; as written the generated
//! code runs 256 compares and one wide select per iteration). Verilator unrolls such a loop only up
//! to `--unroll-count` (V3Unroll.cpp) and runs it as a loop beyond that; the result is the same
//! 256 tests. Here the loop is kept as written, and a block in front of its header skips to the
//! next iteration that a guard can take:
//!
//! ```text
//! P: .. write iv, K; jump S          L: .. write iv, iv + 1; jump S       (every edge into H)
//! S: t_k = zext(inv_k) for each guard k   (the invariant operands, recomputed here)
//!    next = min over k of { t_k : iv <= t_k < N }, or N when there is none
//!    write iv, next; jump H
//! ```
//!
//! H, the body and the guards stay as they are, so the iterations that run are exactly the ones the
//! original runs, with the same values, in the same order; the skipped iterations had every guard
//! false and nothing else in them has an effect. It holds when
//! * the body is a chain of blocks whose only branches are guards `inv == f(iv)`, `f` a
//!   truncation (and re-typing) of the induction variable to `m` bits, `N <= 2^m` so that at most
//!   one iteration matches a given `inv`, and `inv` two-state;
//! * the region behind a guard leaves only to the guard's join block, has no other entry, and holds
//!   only pure ops and blocking writes to variables or locals (no calls, no waits, no NBAs);
//! * everything outside the guards' regions is pure (apart from the increment of the induction
//!   variable, the only write of it);
//! * `inv` is a pure expression of values defined before the loop and reads of variables or
//!   locals that no region writes (and none of them is an alias port: an alias is another name for
//!   storage a region may write).
//!
//! `CARC_NO_IDXSEL=1` (generation time) keeps every loop as written.

use carc_ir::Idx;
use carc_ir::{
    BinOp, Block, BlockId, Body, Const, ConstBits, Design, Op, Place, Terminator, TypeId,
    TypeTable, ValueDef, ValueId, WriteKind,
};
use std::collections::{HashMap, HashSet};

/// Rewrite the index-select loops of every body of `d`; returns the number of loops rewritten.
pub fn rewrite_index_select_loops(d: &mut Design) -> usize {
    if std::env::var_os("CARC_NO_IDXSEL").is_some() {
        return 0;
    }
    // (definition, variable) that alias other storage
    let mut alias: HashSet<(usize, usize)> = HashSet::new();
    for inst in d.insts.iter() {
        for p in &inst.ports {
            if let carc_ir::PortBinding::Alias { port, .. } = p {
                alias.insert((inst.def.index(), port.index()));
            }
        }
    }
    let mut n = 0;
    let Design { types, defs, .. } = d;
    for (di, def) in defs.iter_mut().enumerate() {
        let is_alias = |v: usize| alias.contains(&(di, v));
        for body in def.bodies.iter_mut() {
            n += rewrite_body(types, &is_alias, body);
        }
    }
    n
}

fn rewrite_body(types: &mut TypeTable, is_alias: &dyn Fn(usize) -> bool, body: &mut Body) -> usize {
    if body.blocks.len() < 5 {
        return 0;
    }
    let mut n = 0;
    // several loops in one body: the CFG changes after a rewrite, so redo the predecessor lists
    for h in 0..body.blocks.len() {
        let mut preds: Vec<Vec<usize>> = vec![Vec::new(); body.blocks.len()];
        for (b, blk) in body.blocks.iter_enumerated() {
            for s in blk.term.successors() {
                preds[s.index()].push(b.index());
            }
        }
        if let Some(nb) = try_rewrite(types, is_alias, body, h, &preds) {
            *body = nb;
            n += 1;
        }
    }
    n
}

/// The pure ops that may be copied.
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

/// The width of a value of the loop's invariant side. Four-state values are admitted (lane v8-xtwin, `CARC_NO_IDXSEL_X=1`
/// refuses them as before): the equality `inv == f(iv)` is 1 only when every bit of `inv` is known and equal, so an
/// invariant with an unknown bit takes no iteration and the jump to the next iteration, computed from the invariant with its
/// unknown bits read as 0 (`Cast` to a two-state type), skips only iterations whose guards are false whatever the bits.
fn inv_width(types: &TypeTable, ty: TypeId) -> Option<u32> {
    let i = types.bits_info(ty)?;
    (!i.four_state || std::env::var_os("CARC_NO_IDXSEL_X").is_none()).then_some(i.width)
}

struct Guard {
    /// the invariant operand of the equality
    inv: ValueId,
    /// blocks of the guarded region
    region: Vec<usize>,
}

fn try_rewrite(
    types: &mut TypeTable,
    is_alias: &dyn Fn(usize) -> bool,
    body: &Body,
    h: usize,
    preds: &[Vec<usize>],
) -> Option<Body> {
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
    let (b, x) = (b.index(), x.index());
    if b == h || x == h || b == x || preds[b] != [h] {
        return None;
    }
    let mut hp = preds[h].clone();
    hp.sort_unstable();
    hp.dedup();
    if hp.len() != 2 {
        return None;
    }
    // H: pure ops and `iv < N`
    for v in &hb.ops {
        let ok = matches!(
            &body.values[*v].op,
            Op::Read(Place::Local(_))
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
    // the induction variable may be re-typed (`cast`) for an unsigned compare
    let mut r = r;
    while let Op::Cast(x) = &body.values[*r].op {
        r = x;
    }
    let Op::Read(Place::Local(iv)) = &body.values[*r].op else {
        return None;
    };
    let iv = *iv;
    let iv_ty = body.locals[iv].ty;
    let iv_info = types.bits_info(iv_ty)?;
    if iv_info.four_state
        || iv_info.width < 32
        || iv_info.width > 63
        || types.bits_info(body.values[*r].ty)?.width != iv_info.width
    {
        return None;
    }
    let iv_w = iv_info.width;
    let bnd = body.const_value(*bnd)?;
    if bnd >= 1 << 30 {
        return None;
    }
    let end = if matches!(cmp, BinOp::Le) {
        bnd + 1
    } else {
        bnd
    };
    // P: a jump to H whose last write of the induction variable is a constant K
    let mut found: Option<(usize, usize)> = None; // (P, L)
    for (p, l) in [(hp[0], hp[1]), (hp[1], hp[0])] {
        if matches!(&body.blocks[BlockId::new(p)].term, Terminator::Jump(t) if t.index() == h)
            && matches!(&body.blocks[BlockId::new(l)].term, Terminator::Jump(t) if t.index() == h)
            && const_init(body, p, iv).is_some()
            && reaches_from(body, b, l, h)
            && !reaches_from(body, b, p, h)
        {
            found = Some((p, l));
        }
    }
    let (p, l) = found?;
    let k = const_init(body, p, iv)?;
    if k >= end || k >= 1 << 30 {
        return None;
    }
    // the loop's blocks: reachable from B without passing H; nothing may leave them but the
    // jump of L to H
    let mut lb: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut work = vec![b];
    while let Some(c) = work.pop() {
        if c == h || !seen.insert(c) {
            continue;
        }
        if c == x || c == p {
            return None;
        }
        lb.push(c);
        match &body.blocks[BlockId::new(c)].term {
            Terminator::Jump(_) | Terminator::Branch { .. } => {
                for s in body.blocks[BlockId::new(c)].term.successors() {
                    work.push(s.index());
                }
            }
            _ => return None,
        }
    }
    for c in &lb {
        if preds[*c].iter().any(|q| *q != h && !seen.contains(q)) {
            return None;
        }
    }
    // values defined in the loop
    let mut inner: HashSet<ValueId> = hb.ops.iter().copied().collect();
    for c in &lb {
        inner.extend(body.blocks[BlockId::new(*c)].ops.iter().copied());
    }
    let ivread: HashSet<ValueId> = inner
        .iter()
        .copied()
        .filter(|v| matches!(&body.values[*v].op, Op::Read(Place::Local(q)) if *q == iv))
        .collect();
    // the induction variable is written only by the increment at the end of L
    let lblk = &body.blocks[BlockId::new(l)];
    let last = *lblk.ops.last()?;
    let Op::Write {
        place: Place::Local(w_iv),
        value: inc,
        kind: WriteKind::Blocking,
    } = &body.values[last].op
    else {
        return None;
    };
    if *w_iv != iv {
        return None;
    }
    let Op::Bin(BinOp::Add, a, c) = &body.values[*inc].op else {
        return None;
    };
    let one = |v: &ValueId| body.const_value(*v) == Some(1);
    if !((ivread.contains(a) && one(c)) || (ivread.contains(c) && one(a))) {
        return None;
    }
    // walk the chain of skeleton blocks from B: pure ops, guards, ends with L
    let mut guards: Vec<Guard> = Vec::new();
    let mut skeleton: HashSet<usize> = HashSet::new();
    let mut cur = b;
    loop {
        if !skeleton.insert(cur) {
            return None;
        }
        let blk = &body.blocks[BlockId::new(cur)];
        for v in &blk.ops {
            if cur == l && *v == last {
                continue;
            }
            if !pure_ok(&body.values[*v].op) {
                return None;
            }
        }
        match &blk.term {
            Terminator::Jump(t) if t.index() == h => {
                if cur != l {
                    return None;
                }
                break;
            }
            Terminator::Jump(t) => cur = t.index(),
            Terminator::Branch {
                cond, then_, else_, ..
            } => {
                let inv = guard_operand(types, body, &inner, &ivread, *cond, iv_w, end)?;
                let join = else_.index();
                if join == h || join == x || preds[then_.index()] != [cur] {
                    return None;
                }
                let region = region_of(body, then_.index(), join, h, preds)?;
                guards.push(Guard { inv, region });
                cur = join;
            }
            _ => return None,
        }
    }
    if guards.is_empty() || guards.len() > 6 {
        return None;
    }
    // every block of the loop is the skeleton or a region, regions are disjoint
    let mut accounted = skeleton.clone();
    for g in &guards {
        for r in &g.region {
            if !accounted.insert(*r) {
                return None;
            }
        }
    }
    if accounted.len() != lb.len() || lb.iter().any(|c| !accounted.contains(c)) {
        return None;
    }
    // regions: pure ops and blocking writes of variables and locals; no write of iv
    let mut wvars: HashSet<usize> = HashSet::new();
    let mut wlocals: HashSet<usize> = HashSet::new();
    for g in &guards {
        for r in &g.region {
            for v in &body.blocks[BlockId::new(*r)].ops {
                match &body.values[*v].op {
                    Op::Write {
                        place,
                        kind: WriteKind::Blocking,
                        ..
                    } => match place.root()? {
                        Place::Var(q) => {
                            wvars.insert(q.index());
                        }
                        Place::Local(q) if *q != iv => {
                            wlocals.insert(q.index());
                        }
                        _ => return None,
                    },
                    op if pure_ok(op) => {}
                    _ => return None,
                }
            }
            if matches!(body.blocks[BlockId::new(*r)].term, Terminator::Return(_)) {
                return None;
            }
        }
    }
    if wvars.iter().any(|q| is_alias(*q)) {
        return None;
    }
    // the invariant operands: pure, independent of iv, reading nothing a region writes
    for g in &guards {
        let mut stack = vec![g.inv];
        let mut vis: HashSet<ValueId> = HashSet::new();
        while let Some(v) = stack.pop() {
            if !inner.contains(&v) || !vis.insert(v) {
                continue;
            }
            if ivread.contains(&v) {
                return None;
            }
            let op = &body.values[v].op;
            if !pure_ok(op) {
                return None;
            }
            inv_width(types, body.values[v].ty)?;
            if let Op::Read(rp) = op {
                match rp.root()? {
                    Place::Var(q) => {
                        if wvars.contains(&q.index()) || is_alias(q.index()) {
                            return None;
                        }
                    }
                    Place::Local(q) => {
                        if *q == iv || wlocals.contains(&q.index()) {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
            op.operands(&mut |o| stack.push(o));
        }
    }
    // ---- build S on a copy ----
    let mut nb = body.clone();
    let loc = body.values[last].loc;
    let void_ty = body.values[last].ty;
    let cond_ty = if types.bits_info(body.values[*cond].ty)?.four_state {
        types.bits(1, false, false)
    } else {
        body.values[*cond].ty
    };
    let u64_ty = types.bits(64, false, false);
    let uiv_ty = types.bits(iv_w, false, false);
    let mut ops: Vec<ValueId> = Vec::new();
    let mut memo: HashMap<ValueId, ValueId> = HashMap::new();
    let cst = |nb: &mut Body, ops: &mut Vec<ValueId>, v: u64| -> ValueId {
        push(
            nb,
            u64_ty,
            Op::Const(Const::Bits(ConstBits::from_u64(64, v))),
            loc,
            ops,
        )
    };
    // the current induction variable as an unsigned 64-bit value
    let cur_iv = push(&mut nb, iv_ty, Op::Read(Place::Local(iv)), loc, &mut ops);
    let cur_u = push(&mut nb, uiv_ty, Op::Cast(cur_iv), loc, &mut ops);
    let cur64 = push(&mut nb, u64_ty, Op::ZExt(cur_u), loc, &mut ops);
    let end_c = cst(&mut nb, &mut ops, end);
    let mut best = end_c;
    for g in &guards {
        let inv = clone_val(&mut nb, &inner, &mut memo, &mut ops, g.inv)?;
        let w = inv_width(types, nb.values[inv].ty)?;
        if w > 64 {
            return None;
        }
        // a four-state invariant is read as a two-state value (unknown bits as 0)
        let inv = if types.bits_info(nb.values[inv].ty)?.four_state {
            let t2 = types.bits(w, false, false);
            push(&mut nb, t2, Op::Cast(inv), loc, &mut ops)
        } else {
            inv
        };
        let t = if w == 64 {
            inv
        } else {
            push(&mut nb, u64_ty, Op::ZExt(inv), loc, &mut ops)
        };
        // valid: cur <= t < end
        let ge = push(
            &mut nb,
            cond_ty,
            Op::Bin(BinOp::Ge, t, cur64),
            loc,
            &mut ops,
        );
        let lt = push(
            &mut nb,
            cond_ty,
            Op::Bin(BinOp::Lt, t, end_c),
            loc,
            &mut ops,
        );
        let ok = push(&mut nb, cond_ty, Op::Bin(BinOp::And, ge, lt), loc, &mut ops);
        let cand = push(&mut nb, u64_ty, Op::Mux(ok, t, end_c), loc, &mut ops);
        let less = push(
            &mut nb,
            cond_ty,
            Op::Bin(BinOp::Lt, cand, best),
            loc,
            &mut ops,
        );
        best = push(&mut nb, u64_ty, Op::Mux(less, cand, best), loc, &mut ops);
    }
    let next = push(&mut nb, iv_ty, Op::Trunc(best), loc, &mut ops);
    push(
        &mut nb,
        void_ty,
        Op::Write {
            place: Place::Local(iv),
            value: next,
            kind: WriteKind::Blocking,
        },
        loc,
        &mut ops,
    );
    let term_loc = nb.blocks[BlockId::new(p)].term_loc;
    let s = nb.blocks.push(Block {
        ops,
        term: Terminator::Jump(BlockId::new(h)),
        term_loc,
    });
    nb.blocks[BlockId::new(p)].term = Terminator::Jump(s);
    nb.blocks[BlockId::new(l)].term = Terminator::Jump(s);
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

/// Copy `v` and the values of the loop it is computed from (all pure, none depends on the
/// induction variable: checked by the caller).
fn clone_val(
    nb: &mut Body,
    inner: &HashSet<ValueId>,
    memo: &mut HashMap<ValueId, ValueId>,
    out: &mut Vec<ValueId>,
    v: ValueId,
) -> Option<ValueId> {
    if !inner.contains(&v) {
        return Some(v);
    }
    if let Some(c) = memo.get(&v) {
        return Some(*c);
    }
    let ValueDef { ty, mut op, loc } = nb.values[v].clone();
    if !pure_ok(&op) {
        return None;
    }
    let mut args = Vec::new();
    op.operands(&mut |x| args.push(x));
    let mut map: HashMap<ValueId, ValueId> = HashMap::new();
    for a in args {
        if let std::collections::hash_map::Entry::Vacant(e) = map.entry(a) {
            e.insert(clone_val(nb, inner, memo, out, a)?);
        }
    }
    op.operands_mut(&mut |x| *x = map[x]);
    let id = push(nb, ty, op, loc, out);
    memo.insert(v, id);
    Some(id)
}

/// The constant the last write of `iv` in block `p` stores.
fn const_init(body: &Body, p: usize, iv: carc_ir::LocalId) -> Option<u64> {
    for v in body.blocks[BlockId::new(p)].ops.iter().rev() {
        if let Op::Write {
            place: Place::Local(q),
            value,
            kind,
        } = &body.values[*v].op
            && *q == iv
        {
            if *kind != WriteKind::Blocking {
                return None;
            }
            return body.const_value(*value);
        }
    }
    None
}

/// Does `to` follow from `from` without passing `stop`?
fn reaches_from(body: &Body, from: usize, to: usize, stop: usize) -> bool {
    let mut seen: HashSet<usize> = HashSet::new();
    let mut work = vec![from];
    while let Some(c) = work.pop() {
        if c == stop || !seen.insert(c) {
            continue;
        }
        if c == to {
            return true;
        }
        for s in body.blocks[BlockId::new(c)].term.successors() {
            work.push(s.index());
        }
    }
    false
}

/// The blocks of the region that starts at `start` and ends at `join`: everything reachable from
/// `start` without passing `join`, closed (no exit but `join`, no entry from outside but at
/// `start` from the guard block).
fn region_of(
    body: &Body,
    start: usize,
    join: usize,
    h: usize,
    preds: &[Vec<usize>],
) -> Option<Vec<usize>> {
    if start == join {
        return None;
    }
    let mut region: Vec<usize> = Vec::new();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut work = vec![start];
    while let Some(c) = work.pop() {
        if c == join || !seen.insert(c) {
            continue;
        }
        if c == h {
            return None;
        }
        region.push(c);
        match &body.blocks[BlockId::new(c)].term {
            Terminator::Jump(_) | Terminator::Branch { .. } => {
                for s in body.blocks[BlockId::new(c)].term.successors() {
                    work.push(s.index());
                }
            }
            _ => return None,
        }
    }
    // entries only at `start` (from outside)
    for c in &region {
        for q in &preds[*c] {
            if !seen.contains(q) && !(*c == start) {
                return None;
            }
        }
    }
    Some(region)
}

/// If `cond` is `inv == f(iv)` (either operand order) with `f` the induction variable truncated
/// to `m` bits and re-typed, `end <= 2^m`, and `inv` two-state, the value `inv`.
fn guard_operand(
    types: &TypeTable,
    body: &Body,
    inner: &HashSet<ValueId>,
    ivread: &HashSet<ValueId>,
    cond: ValueId,
    iv_w: u32,
    end: u64,
) -> Option<ValueId> {
    let Op::Bin(BinOp::Eq, a, c) = &body.values[cond].op else {
        return None;
    };
    for (img, inv) in [(*a, *c), (*c, *a)] {
        let Some(m) = image_bits(types, body, ivread, img, iv_w) else {
            continue;
        };
        if depends(body, inner, ivread, inv) {
            continue;
        }
        let w = inv_width(types, body.values[inv].ty)?;
        let iw = inv_width(types, body.values[img].ty)?;
        if w != iw || m > w || w > 64 || (m < 64 && end > (1u64 << m)) {
            return None;
        }
        return Some(inv);
    }
    None
}

/// `v` is the induction variable zero-extended, truncated to `m` bits and re-typed: its
/// significant bits `m`.
fn image_bits(
    types: &TypeTable,
    body: &Body,
    ivread: &HashSet<ValueId>,
    v: ValueId,
    iv_w: u32,
) -> Option<u32> {
    if ivread.contains(&v) {
        return Some(iv_w);
    }
    let wv = inv_width(types, body.values[v].ty)?;
    match &body.values[v].op {
        Op::Trunc(a) => {
            let m = image_bits(types, body, ivread, *a, iv_w)?;
            (wv < inv_width(types, body.values[*a].ty)?).then_some(m.min(wv))
        }
        Op::Cast(a) => {
            let m = image_bits(types, body, ivread, *a, iv_w)?;
            (wv == inv_width(types, body.values[*a].ty)?).then_some(m)
        }
        Op::ZExt(a) => image_bits(types, body, ivread, *a, iv_w),
        _ => None,
    }
}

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
