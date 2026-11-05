// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CFG simplification: constant branch/switch folding, jump threading, block merging and removal
//! of unreachable blocks.
//!
//! Verilator counterpart: `V3Const` folds `AstIf`/`AstCase` with constant conditions and
//! `V3Branch`/`V3Dead` drop the dead arms; here the same effect is obtained on the CFG.
//! Departure: Verilator's `if` on a 4-state condition has been lowered to 2-state by `V3Unknown`
//! before `V3Const` sees it, so it never has to decide what an X condition does. A CIR `Branch`
//! carries `x_is`, and an unknown constant condition is folded exactly like the interpreter does
//! (`BitVec::truth` plus `x_is`), so folding is X-correct.
//!
//! Blocks that are fork child entries or fork `resume` targets are *pinned*: the interpreter
//! gives them identity (a child ends when it enters `resume`), so they are never merged,
//! threaded through or renumbered away.

use crate::cfg::{Cfg, pinned_blocks};
use crate::{Cx, Pass, Stats};
use carc_interp::{Bit, BitVec, from_const};
use carc_ir::*;

/// The pass.
pub struct SimplifyCfg;

fn const_bits(body: &Body, types: &TypeTable, v: ValueId) -> Option<BitVec> {
    match &body.values[v].op {
        Op::Const(c @ Const::Bits(_)) => {
            match carc_interp::coerce(types, body.values[v].ty, from_const(c)) {
                carc_interp::Value::Bits(b) => Some(b),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Which case arm a constant selects (same rules as the interpreter's `pick_case`).
fn pick_case(
    body: &Body,
    types: &TypeTable,
    value: ValueId,
    cases: &[(CaseLabel, BlockId)],
    mode: CaseMode,
) -> Option<Option<BlockId>> {
    let v = const_bits(body, types, value)?;
    let vs = types
        .bits_info(body.values[value].ty)
        .is_some_and(|i| i.signed);
    for (label, target) in cases {
        for it in &label.items {
            let hit = match it {
                CaseItem::Value(x) => {
                    let l = const_bits(body, types, *x)?;
                    match mode {
                        CaseMode::Case => v.case_eq(&l).bit(0) == Bit::One,
                        CaseMode::CaseZ => v.casez_match(&l),
                        CaseMode::CaseX => v.casex_match(&l),
                        CaseMode::Inside => v.wild_eq(&l).bit(0) == Bit::One,
                    }
                }
                CaseItem::Range(lo, hi) => {
                    let (lo, hi) = (const_bits(body, types, *lo)?, const_bits(body, types, *hi)?);
                    v.ge(&lo, vs).and(&v.le(&hi, vs)).bit(0) == Bit::One
                }
            };
            if hit {
                return Some(Some(*target));
            }
        }
    }
    Some(None)
}

impl Pass for SimplifyCfg {
    fn name(&self) -> &'static str {
        "simplify-cfg"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        let mut changed = false;
        // 1. Fold terminators.
        for bi in 0..body.blocks.len() {
            let b = BlockId::new(bi);
            let new = match &body.blocks[b].term {
                Terminator::Branch {
                    cond,
                    then_,
                    else_,
                    x_is,
                } => {
                    if then_ == else_ {
                        Some(Terminator::Jump(*then_))
                    } else if let Some(c) = const_bits(body, cx.types, *cond) {
                        let t = match c.truth() {
                            Bit::One => true,
                            Bit::Zero => false,
                            _ => *x_is == XBranch::Then,
                        };
                        Some(Terminator::Jump(if t { *then_ } else { *else_ }))
                    } else {
                        None
                    }
                }
                Terminator::Switch {
                    value,
                    cases,
                    default,
                    mode,
                    check,
                } => {
                    // a `unique0` whose items cannot overlap checks nothing
                    if *check == UniqPrio::None
                        || (*check == UniqPrio::Unique0
                            && !carc_ir::switch_may_overlap(body, cases, *mode))
                    {
                        if cases.iter().all(|(_, t)| t == default) {
                            Some(Terminator::Jump(*default))
                        } else {
                            pick_case(body, cx.types, *value, cases, *mode)
                                .map(|t| Terminator::Jump(t.unwrap_or(*default)))
                        }
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(t) = new {
                body.blocks[b].term = t;
                stats.branches_folded += 1;
                changed = true;
            }
        }
        // 2. Thread jumps through empty forwarding blocks.
        let pinned = pinned_blocks(body);
        let n = body.blocks.len();
        let fwd: Vec<Option<BlockId>> = (0..n)
            .map(|i| {
                let b = &body.blocks[BlockId::new(i)];
                match b.term {
                    Terminator::Jump(t) if b.ops.is_empty() && !pinned[i] && t.index() != i => {
                        Some(t)
                    }
                    _ => None,
                }
            })
            .collect();
        let target_of = |mut b: BlockId| {
            let mut hops = 0;
            while let Some(t) = fwd[b.index()] {
                b = t;
                hops += 1;
                if hops > n {
                    break;
                }
            }
            b
        };
        let entry = body.entry;
        for bi in 0..n {
            let b = BlockId::new(bi);
            let mut touched = false;
            body.blocks[b].term.successors_mut(&mut |s| {
                let t = target_of(*s);
                if t != *s {
                    *s = t;
                    touched = true;
                }
            });
            changed |= touched;
        }
        let ne = target_of(entry);
        if ne != entry && !pinned[entry.index()] {
            body.entry = ne;
            changed = true;
        }
        // 3. Merge single-predecessor jump targets into their predecessor.
        loop {
            let cfg = Cfg::new(body);
            let pinned = pinned_blocks(body);
            let mut merged = false;
            for &a in &cfg.rpo {
                while let Terminator::Jump(b) = body.blocks[a].term {
                    if b == a
                        || b == body.entry
                        || pinned[b.index()]
                        || cfg.preds[b.index()].len() != 1
                        || !cfg.reachable(b)
                    {
                        break;
                    }
                    // `b` is consumed: move its ops and terminator into `a`.
                    let ops = std::mem::take(&mut body.blocks[b].ops);
                    let term = std::mem::replace(&mut body.blocks[b].term, Terminator::Unreachable);
                    let loc = body.blocks[b].term_loc;
                    body.blocks[a].ops.extend(ops);
                    body.blocks[a].term = term;
                    body.blocks[a].term_loc = loc;
                    stats.blocks_merged += 1;
                    merged = true;
                    // `b` is now an unreachable empty shell. Predecessor counts of its
                    // successors are unchanged (`a` replaces `b`), so the snapshot stays valid.
                }
            }
            if !merged {
                break;
            }
            changed = true;
        }
        // 4. Drop unreachable blocks.
        let before = body.blocks.len();
        remove_unreachable(body);
        if body.blocks.len() != before {
            stats.blocks_removed += (before - body.blocks.len()) as u64;
            changed = true;
        }
        changed
    }
}

/// Remove blocks unreachable from the entry and renumber the rest (order preserved).
pub fn remove_unreachable(body: &mut Body) {
    let cfg = Cfg::new(body);
    let n = body.blocks.len();
    if cfg.rpo.len() == n {
        return;
    }
    let mut map = vec![u32::MAX; n];
    let mut next = 0u32;
    for (i, m) in map.iter_mut().enumerate() {
        if cfg.num[i] != u32::MAX {
            *m = next;
            next += 1;
        }
    }
    let mut new: IndexVec<BlockId, Block> = IndexVec::new();
    for (i, b) in body.blocks.as_mut_slice().iter_mut().enumerate() {
        if map[i] != u32::MAX {
            let dummy = Block {
                ops: Vec::new(),
                term: Terminator::Unreachable,
                term_loc: b.term_loc,
            };
            new.push(std::mem::replace(b, dummy));
        }
    }
    body.blocks = new;
    body.entry = BlockId::new(map[body.entry.index()] as usize);
    for b in body.blocks.iter_mut() {
        b.term
            .successors_mut(&mut |s| *s = BlockId::new(map[s.index()] as usize));
    }
}
