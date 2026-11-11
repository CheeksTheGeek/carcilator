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
//! `l = r + k` where `r` is a read of `l` and `k` a positive constant. If every such increment sits in a block
//! entered only by the true edge of `r < N` (or `r <= N`) on that very read `r`, then every value `l` ever holds
//! is at most `max(constants, N - 1 + k)` (`N + k` for `<=`), whatever the number of iterations. A read value `r`
//! with such a test as its block's terminator is (as an immutable SSA value) below `N` at every block that the
//! then-edge dominates, so there the select index lies in `0 ..= N - 1`; elsewhere (the loop header itself, the
//! code after the loop) only the global bound holds. `CARC_NO_LOOPRANGE=1` (generation time) turns it off.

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
    let mut succ: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); n];
    for b in 0..n {
        for s in body.blocks[carc_ir::BlockId::new(b)].term.successors() {
            succ[b].push(s.index());
        }
    }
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
                && types
                    .bits_info(l.ty)
                    .is_some_and(|b| !b.four_state && b.width <= 63)
        })
        .collect();
    for p in &body.params {
        ok[p.index()] = false;
    }
    let mut reads: Vec<Vec<ValueId>> = vec![Vec::new(); nl];
    let mut writes: Vec<Vec<(usize, ValueId)>> = vec![Vec::new(); nl];
    let mut def_blk: HashMap<ValueId, usize> = HashMap::new();
    for (bi, blk) in body.blocks.iter().enumerate() {
        for &v in &blk.ops {
            def_blk.insert(v, bi);
            match &body.values[v].op {
                Op::Read(Place::Local(l)) => reads[l.index()].push(v),
                Op::Write {
                    place: Place::Local(l),
                    value,
                    kind: WriteKind::Blocking,
                } => writes[l.index()].push((bi, *value)),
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
    let dom = LoopRanges {
        idom: idom.clone(),
        ..LoopRanges::default()
    };
    let konst = |v: ValueId| -> Option<i128> {
        body.const_value(v)
            .filter(|c| *c <= LIM)
            .map(i128::from)
    };
    let mut out = LoopRanges {
        idom,
        ..LoopRanges::default()
    };
    for l in 0..nl {
        if !ok[l] || writes[l].is_empty() {
            continue;
        }
        let is_read_of = |v: ValueId| matches!(&body.values[v].op, Op::Read(Place::Local(x)) if x.index() == l);
        // the test `r < N` / `r <= N` that the block of the read `r` ends in: (then block, largest r in it)
        let guard = |r: ValueId| -> Option<(usize, i128)> {
            let bi = *def_blk.get(&r)?;
            let Terminator::Branch {
                cond,
                then_,
                x_is: _,
                else_: _,
            } = &body.blocks[carc_ir::BlockId::new(bi)].term
            else {
                return None;
            };
            let Op::Bin(op, a, b) = &body.values[*cond].op else {
                return None;
            };
            let bound = match (op, *a == r, *b == r) {
                (BinOp::Lt, true, false) => konst(*b)? - 1,
                (BinOp::Le, true, false) => konst(*b)?,
                (BinOp::Gt, false, true) => konst(*a)? - 1,
                (BinOp::Ge, false, true) => konst(*a)?,
                _ => return None,
            };
            let t = then_.index();
            (preds[t].len() == 1 && preds[t][0] == bi && t != bi).then_some((t, bound))
        };
        let mut hi: i128 = 0;
        let mut good = true;
        for &(wb, val) in &writes[l] {
            match &body.values[val].op {
                _ if konst(val).is_some() => hi = hi.max(konst(val).unwrap_or(0)),
                Op::Bin(BinOp::Add, a, b) => {
                    let (r, k) = match (is_read_of(*a), is_read_of(*b)) {
                        (true, false) => (*a, konst(*b)),
                        (false, true) => (*b, konst(*a)),
                        _ => (*a, None),
                    };
                    match (k, guard(r)) {
                        (Some(k), Some((t, bound))) if k >= 1 && out_dom(&dom, t, wb) => {
                            hi = hi.max(bound + k);
                        }
                        _ => good = false,
                    }
                }
                _ => good = false,
            }
            if !good {
                break;
            }
        }
        if !good || hi < 0 || hi > i128::from(LIM) * 2 {
            continue;
        }
        for &r in &reads[l] {
            out.global.insert(r, (0, hi));
            if let Some((t, bound)) = guard(r)
                && bound >= 0
            {
                out.guarded.insert(r, (t, 0, hi.min(bound)));
            }
        }
    }
    out
}

fn out_dom(d: &LoopRanges, t: usize, b: usize) -> bool {
    d.dominates(t, b)
}
