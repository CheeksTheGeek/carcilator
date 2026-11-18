// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Ranges of the counters of constant-bound `for` loops (lane v8-xgap).
//!
//! The fast body of a dual unit may read a part of a four-state value (`a[i]`, `v[i*W +: W]`) only where the
//! select provably lies inside the value: a select outside reads X (LRM 11.5.1, 7.4.6), which the fast body cannot
//! make. `fast::irange` bounded constants, sums, products and masks but not a read of a local, so every
//! `for (int i = 0; i < 4; i++) .. a[i] ..` made the unit "have only a four-state body" (or one that must leave its
//! fast body at run time), which in turn left its whole cluster without a guarded fast branch.
//!
//! A body-local `l` (not a parameter, two-state, written only as a whole by blocking writes, never passed by
//! reference or used as an array) holds one of: its initial value 0, a constant written to it, or the result of
//! `l = r + d` where `r` is a read of `l` and `d` a non-zero constant (`i++`, `i += 2`, `i--`). If every step up
//! sits in a block entered only by the true edge of `r < N` (or `<=`) on that very read `r`, and every step down
//! in one entered by `r >= N` (or `>`), then every value `l` ever holds is at most `max(constants, N - 1 + d)` and
//! at least `min(constants, N + d)`, whatever the number of iterations. A read value `r` with such a test as its
//! block's terminator is (as an immutable SSA value) inside the bound at every block that the then-edge dominates,
//! so there a select index lies in `0 ..= N - 1`; elsewhere (the loop header itself, the code after the loop) only
//! the global bound holds. `CARC_NO_LOOPRANGE=1` (generation time) turns it off.

use carc_ir::{Arg, BinOp, Body, Idx, Op, Place, Terminator, TypeTable, ValueId, WriteKind};
use std::collections::HashMap;

/// The proved ranges of the reads of loop counters of one body.
#[derive(Default)]
pub(crate) struct LoopRanges {
    /// Read value -> (then block, lo, hi): the range at every block the then block dominates.
    guarded: HashMap<ValueId, (usize, i128, i128)>,
    /// Read value -> (lo, hi) at any block.
    global: HashMap<ValueId, (i128, i128)>,
    /// Immediate dominators by block index (the entry maps to itself, an unreachable block to `usize::MAX`).
    idom: Vec<usize>,
}

impl LoopRanges {
    /// The range of the value `v` where it is used in block `blk`, when proved.
    pub fn range(&self, v: ValueId, blk: usize) -> Option<(i128, i128)> {
        if let Some(&(t, lo, hi)) = self.guarded.get(&v)
            && self.dominates(t, blk)
        {
            return Some((lo, hi));
        }
        self.global.get(&v).copied()
    }

    fn dominates(&self, a: usize, mut b: usize) -> bool {
        loop {
            if a == b {
                return true;
            }
            match self.idom.get(b) {
                Some(&p) if p != b && p != usize::MAX => b = p,
                _ => return false,
            }
        }
    }
}

/// Largest constant (bound or step) the analysis accepts: keeps every range far from the width of the counter.
const LIM: u64 = 1 << 20;

fn places_of(op: &Op, f: &mut impl FnMut(&Place)) {
    match op {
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

fn root_locals(p: &Place, out: &mut Vec<usize>) {
    match p {
        Place::Local(l) => out.push(l.index()),
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => root_locals(b, out),
        Place::Concat(ps) => ps.iter().for_each(|q| root_locals(q, out)),
        _ => {}
    }
}

/// Immediate dominators of the blocks reachable from the entry (Cooper, Harvey, Kennedy).
fn dominators(body: &Body) -> (Vec<usize>, Vec<Vec<usize>>) {
    let n = body.blocks.len();
    let succ: Vec<Vec<usize>> = (0..n)
        .map(|b| {
            let t = &body.blocks[carc_ir::BlockId::new(b)].term;
            t.successors().iter().map(|s| s.index()).collect()
        })
        .collect();
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    // reverse post-order from the entry
    let entry = body.entry.index();
    let mut order: Vec<usize> = Vec::new();
    let mut seen = vec![false; n];
    let mut stack: Vec<(usize, usize)> = vec![(entry, 0)];
    seen[entry] = true;
    while let Some(&mut (b, ref mut i)) = stack.last_mut() {
        if *i < succ[b].len() {
            let s = succ[b][*i];
            *i += 1;
            if !seen[s] {
                seen[s] = true;
                stack.push((s, 0));
            }
        } else {
            order.push(b);
            stack.pop();
        }
    }
    order.reverse();
    let mut rpo = vec![usize::MAX; n];
    for (i, &b) in order.iter().enumerate() {
        rpo[b] = i;
    }
    for &b in &order {
        for &s in &succ[b] {
            preds[s].push(b);
        }
    }
    let mut idom = vec![usize::MAX; n];
    idom[entry] = entry;
    let mut changed = true;
    while changed {
        changed = false;
        for &b in order.iter().skip(1) {
            let mut new = usize::MAX;
            for &p in &preds[b] {
                if idom[p] == usize::MAX {
                    continue;
                }
                new = if new == usize::MAX {
                    p
                } else {
                    let (mut x, mut y) = (p, new);
                    while x != y {
                        while rpo[x] > rpo[y] {
                            x = idom[x];
                        }
                        while rpo[y] > rpo[x] {
                            y = idom[y];
                        }
                    }
                    x
                };
            }
            if new != idom[b] {
                idom[b] = new;
                changed = true;
            }
        }
    }
    (idom, preds)
}

/// The ranges of the loop counters of `body` (empty when it suspends, or the analysis is off).
pub(crate) fn analyse(body: &Body, types: &TypeTable) -> LoopRanges {
    if body.may_suspend() || std::env::var_os("CARC_NO_LOOPRANGE").is_some() {
        return LoopRanges::default();
    }
    let nl = body.locals.len();
    if nl == 0 {
        return LoopRanges::default();
    }
    // the locals that qualify by type, and every read value and whole write of each
    let mut ok: Vec<bool> = body
        .locals
        .iter()
        .map(|l| {
            l.dir.is_none()
                && types.bits_info(l.ty).is_some_and(|b| b.width <= 63)
        })
        .collect();
    // (a four-state local -- `integer i` -- qualifies below when every read is dominated by a write)
    let four: Vec<bool> = body
        .locals
        .iter()
        .map(|l| types.bits_info(l.ty).is_some_and(|b| b.four_state))
        .collect();
    for p in &body.params {
        ok[p.index()] = false;
    }
    let mut reads: Vec<Vec<ValueId>> = vec![Vec::new(); nl];
    let mut writes: Vec<Vec<(usize, ValueId, usize)>> = vec![Vec::new(); nl];
    let mut pos: HashMap<ValueId, usize> = HashMap::new();
    let mut def_blk: HashMap<ValueId, usize> = HashMap::new();
    for (bi, blk) in body.blocks.iter().enumerate() {
        for (pi, &v) in blk.ops.iter().enumerate() {
            def_blk.insert(v, bi);
            pos.insert(v, pi);
            match &body.values[v].op {
                Op::Read(Place::Local(l)) => reads[l.index()].push(v),
                Op::Write {
                    place: Place::Local(l),
                    value,
                    kind: WriteKind::Blocking,
                } => writes[l.index()].push((bi, *value, pi)),
                op => {
                    let mut roots = Vec::new();
                    places_of(op, &mut |p| root_locals(p, &mut roots));
                    for l in roots {
                        ok[l] = false;
                    }
                }
            }
        }
    }
    if !ok.iter().any(|b| *b) {
        return LoopRanges::default();
    }
    let (idom, preds) = dominators(body);
    let succ: Vec<Vec<usize>> = (0..body.blocks.len())
        .map(|b| {
            body.blocks[carc_ir::BlockId::new(b)]
                .term
                .successors()
                .iter()
                .map(|s| s.index())
                .collect()
        })
        .collect();
    let dom = LoopRanges {
        idom: idom.clone(),
        ..LoopRanges::default()
    };
    // A four-state counter (`for (integer i = 0; ..)`) starts as X: it holds only the known values that are written to it
    // when no read can run before a write, i.e. a write block dominates every read (and precedes it in the same block).
    for l in 0..nl {
        if ok[l] && four[l] {
            ok[l] = reads[l].iter().all(|r| {
                let (Some(&b), Some(&rp)) = (def_blk.get(r), pos.get(r)) else {
                    return false;
                };
                writes[l]
                    .iter()
                    .any(|&(w, _, wp)| dom.dominates(w, b) && (w != b || wp < rp))
            });
        }
    }
    // a constant as a signed integer of its own width
    let konst = |v: ValueId| -> Option<i128> {
        let c = body.const_value(v)?;
        let w = types.bits_info(body.values[v].ty)?.width;
        if w == 0 || w > 63 {
            return None;
        }
        let c = i128::from(c) & ((1i128 << w) - 1);
        let c = if c >= (1i128 << (w - 1)) {
            c - (1i128 << w)
        } else {
            c
        };
        (c.unsigned_abs() <= u128::from(LIM)).then_some(c)
    };
    let mut out = LoopRanges {
        idom,
        ..LoopRanges::default()
    };
    for l in 0..nl {
        if !ok[l] || writes[l].is_empty() {
            continue;
        }
        let Some(info) = types.bits_info(body.locals[carc_ir::LocalId::new(l)].ty) else {
            continue;
        };
        let (tlo, thi) = if info.signed {
            (
                -(1i128 << (info.width - 1)),
                (1i128 << (info.width - 1)) - 1,
            )
        } else {
            (0, (1i128 << info.width) - 1)
        };
        let is_read_of =
            |v: ValueId| matches!(&body.values[v].op, Op::Read(Place::Local(x)) if x.index() == l);
        // the test that the block of the read `r` ends in: `r < N`, `r <= N` (an upper bound of `r` in the then
        // block) or `r > N`, `r >= N` (a lower bound), on the then block and the bound
        let guard = |r: ValueId| -> Option<Guard> {
            let bi = *def_blk.get(&r)?;
            let Terminator::Branch { cond, then_, .. } =
                &body.blocks[carc_ir::BlockId::new(bi)].term
            else {
                return None;
            };
            let Op::Bin(op, a, b) = &body.values[*cond].op else {
                return None;
            };
            // the operand may be the read through a cast of the same width: `int i; i < 4u` compares `(unsigned)i`.
            // A signed value cast to unsigned and bounded above is also at least 0; the other casts are not followed.
            let via = |v: ValueId| -> Option<(ValueId, bool)> {
                match &body.values[v].op {
                    Op::Cast(x) => {
                        let (from, to) = (
                            types.bits_info(body.values[*x].ty)?,
                            types.bits_info(body.values[v].ty)?,
                        );
                        (from.width == to.width
                            && (from.signed == to.signed || (from.signed && !to.signed)))
                            .then_some((*x, from.signed != to.signed))
                    }
                    _ => Some((v, false)),
                }
            };
            let ((ra, ca), (rb, cb)) = (via(*a)?, via(*b)?);
            let g = match (op, ra == r, rb == r) {
                (BinOp::Lt, true, false) => (true, konst(*b)? - 1, ca),
                (BinOp::Le, true, false) => (true, konst(*b)?, ca),
                (BinOp::Gt, false, true) => (true, konst(*a)? - 1, cb),
                (BinOp::Ge, false, true) => (true, konst(*a)?, cb),
                (BinOp::Gt, true, false) if !ca => (false, konst(*b)? + 1, false),
                (BinOp::Ge, true, false) if !ca => (false, konst(*b)?, false),
                (BinOp::Lt, false, true) if !cb => (false, konst(*a)? + 1, false),
                (BinOp::Le, false, true) if !cb => (false, konst(*a)?, false),
                _ => return None,
            };
            let t = then_.index();
            (preds[t].len() == 1 && preds[t][0] == bi && t != bi).then_some(Guard {
                then_: t,
                upper: g.0,
                bound: g.1,
                nonneg: g.2,
            })
        };
        // the reads whose block ends in a test of them, and the guard each other read of the local can borrow
        let direct: Vec<(usize, Guard)> = reads[l]
            .iter()
            .filter_map(|&r| guard(r).map(|g| (def_blk[&r], g)))
            .collect();
        // The guard of a read `r`: its own block's test, or (a later read, as the body of a nested loop reads the
        // outer counter again: the optimiser does not merge reads across blocks) that of a block `h` whose then block
        // is above `r` when no write to the local can run between `h` and `r`: a write in `h` or before `r` in
        // `r`'s block, or a write block that reaches `r`'s block without passing through `h` again (a path through
        // `h` reads the local anew), voids it.
        let find_guard = |r: ValueId| -> Option<Guard> {
            if let Some(g) = guard(r) {
                return Some(g);
            }
            let b = *def_blk.get(&r)?;
            let rp = *pos.get(&r)?;
            direct.iter().find_map(|(h, g)| {
                (dom.dominates(g.then_, b)
                    && writes[l].iter().all(|&(w, _, wp)| {
                        w != *h && (w != b || wp > rp) && !reaches_avoiding(&succ, w, b, *h)
                    }))
                .then_some(Guard {
                    then_: g.then_,
                    upper: g.upper,
                    bound: g.bound,
                    nonneg: g.nonneg,
                })
            })
        };
        let (mut lo, mut hi): (i128, i128) = (0, 0);
        let mut good = true;
        for &(wb, val, _) in &writes[l] {
            if let Some(c) = konst(val) {
                lo = lo.min(c);
                hi = hi.max(c);
                continue;
            }
            // `l = r + d` / `l = r - d` for a read `r` of `l` and a non-zero constant step
            let (r, d) = match &body.values[val].op {
                Op::Bin(BinOp::Add, a, b) if is_read_of(*a) => (*a, konst(*b)),
                Op::Bin(BinOp::Add, a, b) if is_read_of(*b) => (*b, konst(*a)),
                Op::Bin(BinOp::Sub, a, b) if is_read_of(*a) => (*a, konst(*b).map(|k| -k)),
                _ => (val, None),
            };
            match (d, find_guard(r)) {
                (Some(d), Some(g)) if d != 0 && dom.dominates(g.then_, wb) => {
                    if d > 0 && g.upper {
                        hi = hi.max(g.bound + d);
                    } else if d < 0 && !g.upper {
                        lo = lo.min(g.bound + d);
                    } else {
                        good = false;
                    }
                }
                _ => good = false,
            }
            if !good {
                break;
            }
        }
        if !good || lo < tlo || hi > thi {
            continue;
        }
        for &r in &reads[l] {
            out.global.insert(r, (lo, hi));
            if let Some(g) = find_guard(r) {
                let (glo, ghi) = if g.upper {
                    (if g.nonneg { lo.max(0) } else { lo }, hi.min(g.bound))
                } else {
                    (lo.max(g.bound), hi)
                };
                if glo <= ghi {
                    out.guarded.insert(r, (g.then_, glo, ghi));
                }
            }
        }
    }
    out
}

/// A test that bounds a read value in the block entered by its true edge.
struct Guard {
    then_: usize,
    /// An upper bound (`r < N`, `r <= N`) or a lower bound (`r > N`, `r >= N`).
    upper: bool,
    bound: i128,
    /// The test was an unsigned one on a signed `r`: `r` is also at least 0 in the then block.
    nonneg: bool,
}

/// Is `to` reachable from the successors of `from` without entering `cut`?
fn reaches_avoiding(succ: &[Vec<usize>], from: usize, to: usize, cut: usize) -> bool {
    let mut seen = vec![false; succ.len()];
    let mut stack: Vec<usize> = succ[from].clone();
    while let Some(b) = stack.pop() {
        if b == cut || seen[b] {
            continue;
        }
        if b == to {
            return true;
        }
        seen[b] = true;
        stack.extend(succ[b].iter().copied());
    }
    false
}
