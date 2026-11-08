// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Decoded writes (lane v8-xs2): a chain of `if (en && idx == k) <store>` over constant `k` is one
//! `Switch` on `idx` behind one test of `en`.
//!
//! # The shape
//!
//! Chisel6 writes a register file as one clocked block whose live arm is, for k = 0..1023,
//! `if (wen & (idx == k)) reg_k <= d_k;` (XiangShan's SSIT table, the BHT, the TLBs). In CIR each
//! entry is a diamond: a head block that reads `wen` and `idx`, compares, ANDs and branches, and a
//! one-block body that stores. Straight-line code is 1 024 compare-and-branch groups of about 40
//! instructions each, and the function carries thousands of locals.
//!
//! # The rewrite
//!
//! A *head* is a block whose terminator is `br c, T, N` with `c = P & (I == K)`: `K` a constant,
//! `I` and the conjuncts `P` made only of reads of whole variables, constants and pure ops. A
//! *chain* is heads `A_1 .. A_m` linked by the else edge (`N_j == A_{j+1}`) with the same `I` and the
//! same conjuncts `P` (structurally), pairwise different `K`, where every `T_j` is a block whose
//! only predecessor is `A_j` and whose ops are reads, constants, pure ops and plain non-blocking
//! writes, and either all `T_j` jump to `A_{j+1}` (independent `if`s) or all to one block (`else
//! if`). The chain becomes
//!
//! ```text
//! A_1: ...; br P, S, E          S: switch I { K_1 => T_1, ..., K_m => T_m, default => E }
//! ```
//!
//! (without `P` the switch is in `A_1`), `E` the else target of `A_m`, and the `T_j` of the
//! independent form jump to `E`. `A_2 .. A_m` become unreachable.
//!
//! # Exactness
//!
//! Two-state only: every conjunct and `I` must have a two-state type (an X index or enable would
//! take the `x_is` side of the branch, or merge in the `and`, and a switch on it would not). With
//! distinct constants at most one head fires, so skipping the later heads is exact for the
//! independent form (their `I == K` is false for the same `I`); `I` and `P` cannot change in the
//! chain because the `T_j` have no blocking write and no call. In the `else if` form the first match
//! wins, as in a switch. A value defined in `A_2 .. A_m` that is used anywhere else refuses the
//! chain. `CARC_NO_DECSW=1` turns the pass off, `CARC_DECSW_MIN` (default 8) is the shortest
//! chain, `CARC_DECSW_LOG=1` prints the census.

use crate::util;
use crate::{Cx, Pass, Stats};
use carc_ir::*;
use std::collections::{HashMap, HashSet};

/// The pass.
pub struct DecSw;

fn enabled() -> bool {
    std::env::var_os("CARC_NO_DECSW").is_none()
}

fn min_len() -> usize {
    std::env::var("CARC_DECSW_MIN")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8)
}

/// A parsed head.
struct Head {
    blk: BlockId,
    then_: BlockId,
    else_: BlockId,
    /// The compared value and the constant it is compared with.
    idx: ValueId,
    k: Vec<u64>,
    /// The other conjuncts.
    rest: Vec<ValueId>,
    /// Structural keys of `idx` and `rest` (equal across a chain).
    key: String,
    /// No op of the block has an effect: the block may be skipped (every head but the first).
    pure: bool,
}

/// Structural key of a pure expression of reads of whole variables; `None` for anything else.
fn key_of(body: &Body, v: ValueId, depth: u32, out: &mut String) -> Option<()> {
    use std::fmt::Write;
    if depth > 8 {
        return None;
    }
    let vd = &body.values[v];
    match &vd.op {
        Op::Read(Place::Var(x)) => {
            let _ = write!(out, "(r{} t{})", x.index(), vd.ty.index());
        }
        Op::Const(Const::Bits(c)) => {
            let _ = write!(out, "(c{:?}{:?} t{})", c.value, c.unknown, vd.ty.index());
        }
        Op::Un(o, a) => {
            let _ = write!(out, "(u{o:?} t{} ", vd.ty.index());
            key_of(body, *a, depth + 1, out)?;
            out.push(')');
        }
        Op::Bin(o, a, b) => {
            let _ = write!(out, "(b{o:?} t{} ", vd.ty.index());
            key_of(body, *a, depth + 1, out)?;
            key_of(body, *b, depth + 1, out)?;
            out.push(')');
        }
        Op::ZExt(a) | Op::SExt(a) | Op::Trunc(a) | Op::Cast(a) => {
            let _ = write!(
                out,
                "(x{} t{} ",
                match &vd.op {
                    Op::ZExt(_) => 'z',
                    Op::SExt(_) => 's',
                    Op::Trunc(_) => 't',
                    _ => 'c',
                },
                vd.ty.index()
            );
            key_of(body, *a, depth + 1, out)?;
            out.push(')');
        }
        _ => return None,
    }
    Some(())
}

fn conjuncts(body: &Body, v: ValueId, out: &mut Vec<ValueId>, depth: u32) {
    if depth < 6
        && let Op::Bin(BinOp::And, a, b) = &body.values[v].op
        && {
            let t = body.values[v].ty;
            body.values[*a].ty == t && body.values[*b].ty == t
        }
    {
        conjuncts(body, *a, out, depth + 1);
        conjuncts(body, *b, out, depth + 1);
        return;
    }
    out.push(v);
}

fn two_state(cx: &Cx, v: ValueId, body: &Body) -> bool {
    matches!(util::info(cx.types, body.values[v].ty), Some(i) if !i.four_state && i.width <= 128)
}

fn parse_head(body: &Body, cx: &Cx, b: BlockId) -> Option<Head> {
    let Terminator::Branch {
        cond, then_, else_, ..
    } = &body.blocks[b].term
    else {
        return None;
    };
    if then_ == else_ || *then_ == b || *else_ == b {
        return None;
    }
    let mut leaves = Vec::new();
    conjuncts(body, *cond, &mut leaves, 0);
    let mut eq = None;
    let mut rest = Vec::new();
    for l in leaves {
        if let Op::Bin(BinOp::Eq, x, y) = &body.values[l].op
            && eq.is_none()
        {
            let (i, c) = match (&body.values[*x].op, &body.values[*y].op) {
                (_, Op::Const(Const::Bits(c))) => (*x, c),
                (Op::Const(Const::Bits(c)), _) => (*y, c),
                _ => {
                    rest.push(l);
                    continue;
                }
            };
            if c.has_unknown() || body.values[i].ty != body.values[*x].ty {
                rest.push(l);
                continue;
            }
            eq = Some((i, c.value.clone()));
            continue;
        }
        rest.push(l);
    }
    let (idx, k) = eq?;
    // the compared value must be a plain read, the conjuncts must be keyable two-state values
    if !two_state(cx, idx, body) || !matches!(body.values[idx].op, Op::Read(Place::Var(_))) {
        return None;
    }
    for r in &rest {
        if !two_state(cx, *r, body) {
            return None;
        }
    }
    // the then block's type must be exactly 1 bit for the rebuilt conjunction
    let mut key = String::new();
    key_of(body, idx, 0, &mut key)?;
    key.push('|');
    let mut rk: Vec<String> = Vec::new();
    for r in &rest {
        let mut s = String::new();
        key_of(body, *r, 0, &mut s)?;
        rk.push(s);
    }
    rk.sort();
    key.push_str(&rk.join(","));
    let pure = body.blocks[b]
        .ops
        .iter()
        .all(|&o| !body.values[o].op.has_effect());
    Some(Head {
        blk: b,
        then_: *then_,
        else_: *else_,
        idx,
        k,
        rest,
        key,
        pure,
    })
}

/// A store block: reads, constants, pure ops and plain non-blocking writes; ends in a jump.
fn simple_then(body: &Body, t: BlockId) -> Option<BlockId> {
    let Terminator::Jump(n) = &body.blocks[t].term else {
        return None;
    };
    for &o in &body.blocks[t].ops {
        match &body.values[o].op {
            Op::Write {
                kind: WriteKind::NonBlocking { delay: None },
                ..
            } => {}
            op if !op.has_effect() => {}
            op => {
                if std::env::var_os("CARC_DECSW_LOG").is_some() {
                    eprintln!("declsw: store block op {op:?}");
                }
                return None;
            }
        }
    }
    Some(*n)
}

impl Pass for DecSw {
    fn name(&self) -> &'static str {
        "declsw"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        if !enabled() || body.blocks.len() < 2 * min_len() {
            return false;
        }
        if body.blocks.iter().any(|b| {
            matches!(
                b.term,
                Terminator::Fork { .. } | Terminator::ScopeEnter { .. }
            )
        }) {
            return false;
        }
        let nb = body.blocks.len();
        let cfg = crate::cfg::Cfg::new(body);
        let mut heads: HashMap<BlockId, Head> = HashMap::new();
        for i in 0..nb {
            let b = BlockId::new(i);
            if cfg.num[i] == u32::MAX {
                continue;
            }
            if let Some(h) = parse_head(body, cx, b) {
                heads.insert(b, h);
            }
        }
        if stats.iterations == 1 && std::env::var("CARC_DECSW_LOG").is_ok_and(|v| v == "2") {
            census(body, cx, &heads);
        }
        if heads.len() < min_len() {
            return false;
        }
        // chain links: head -> next head through the else edge
        let mut linked: HashSet<BlockId> = HashSet::new();
        let mut next: HashMap<BlockId, BlockId> = HashMap::new();
        for (b, h) in &heads {
            if let Some(n) = heads.get(&h.else_)
                && n.key == h.key
                && n.pure
                && n.blk != h.blk
            {
                // the next head is reached from this head (else edge) and, for independent ifs,
                // from this head's store block: no other predecessor
                let ok = cfg.preds[n.blk.index()]
                    .iter()
                    .all(|p| *p == h.blk || *p == h.then_);
                if ok {
                    next.insert(*b, n.blk);
                    linked.insert(n.blk);
                }
            }
        }
        let mut order: Vec<BlockId> = heads.keys().copied().collect();
        order.sort_by_key(|b| b.index());
        let mut changed = false;
        let log = std::env::var_os("CARC_DECSW_LOG").is_some();
        for start in order {
            if linked.contains(&start) {
                continue;
            }
            // follow the chain, stopping at a repeated constant or a loop
            let mut chain = vec![start];
            let mut seen_k: HashSet<Vec<u64>> = HashSet::new();
            seen_k.insert(heads[&start].k.clone());
            let mut cur = start;
            while let Some(n) = next.get(&cur) {
                if chain.contains(n) || !seen_k.insert(heads[n].k.clone()) {
                    break;
                }
                chain.push(*n);
                cur = *n;
            }
            if chain.len() < min_len() {
                continue;
            }
            if self.rewrite(body, cx, &heads, &chain, &cfg, log) {
                changed = true;
                // block ids stay valid inside this pass (nothing is removed until the end), but
                // the CFG facts used above are stale for chains sharing blocks; chains are
                // disjoint by construction (a block has one else edge), so continue.
            }
        }
        if changed {
            crate::simplify_cfg::remove_unreachable(body);
        }
        changed
    }
}

impl DecSw {
    fn rewrite(
        &self,
        body: &mut Body,
        _cx: &Cx,
        heads: &HashMap<BlockId, Head>,
        chain: &[BlockId],
        cfg: &crate::cfg::Cfg,
        log: bool,
    ) -> bool {
        let m = chain.len();
        let fail = |why: &str| {
            if log {
                eprintln!("declsw: chain of {m} refused: {why}");
            }
            false
        };
        let first = &heads[&chain[0]];
        let last = &heads[&chain[m - 1]];
        // form: independent ifs (store blocks jump to the next head) or else-if (all to one block)
        let mut thens = Vec::with_capacity(m);
        for c in chain {
            thens.push(heads[c].then_);
        }
        let mut targets = Vec::with_capacity(m);
        for t in &thens {
            if cfg.preds[t.index()].len() != 1 || chain.contains(t) {
                return fail("store block shared");
            }
            let Some(n) = simple_then(body, *t) else {
                return fail("store block not simple");
            };
            targets.push(n);
        }
        let end = last.else_;
        let independent = (0..m).all(|j| {
            if j + 1 < m {
                targets[j] == chain[j + 1]
            } else {
                targets[j] == end
            }
        });
        let elseif = !independent
            && targets.iter().all(|t| *t == targets[0])
            && !chain.contains(&targets[0]);
        if !independent && !elseif {
            return fail("store blocks do not join");
        }
        if chain.contains(&end) || thens.contains(&end) {
            return fail("end block inside");
        }
        // values defined in A_2..A_m must not be used outside them (and not by their own
        // store blocks)
        let mut interior: HashSet<ValueId> = HashSet::new();
        for c in &chain[1..] {
            for &o in &body.blocks[*c].ops {
                interior.insert(o);
            }
        }
        let inside: HashSet<BlockId> = chain[1..].iter().copied().collect();
        let mut leaked: HashSet<ValueId> = HashSet::new();
        for (bi, blk) in body.blocks.iter().enumerate() {
            if inside.contains(&BlockId::new(bi)) {
                continue;
            }
            for &o in &blk.ops {
                body.values[o].op.operands(&mut |x| {
                    if interior.contains(&x) {
                        leaked.insert(x);
                    }
                });
            }
            blk.term.operands(&mut |x| {
                if interior.contains(&x) {
                    leaked.insert(x);
                }
            });
        }
        // a constant shared by value numbering is hoisted to the first head (which dominates
        // every use); any other value defined in a later head and used outside refuses the chain
        if leaked
            .iter()
            .any(|v| !matches!(body.values[*v].op, Op::Const(_)))
        {
            return fail("value of a later head used elsewhere");
        }
        if !leaked.is_empty() {
            for c in &chain[1..] {
                body.blocks[*c].ops.retain(|o| !leaked.contains(o));
            }
            let mut hoist: Vec<ValueId> = leaked.into_iter().collect();
            hoist.sort_by_key(|v| v.index());
            let ops = &mut body.blocks[chain[0]].ops;
            ops.splice(0..0, hoist);
        }
        // build the switch
        let idx = first.idx;
        let idx_ty = body.values[idx].ty;
        let loc = body.blocks[chain[0]].term_loc;
        // constants in the switch block
        let sw_blk = if first.rest.is_empty() {
            chain[0]
        } else {
            let nbk = body.blocks.push(Block {
                ops: Vec::new(),
                term: Terminator::Unreachable,
                term_loc: loc,
            });
            nbk
        };
        let mut cases = Vec::with_capacity(m);
        let width = util::info(_cx.types, idx_ty).map(|i| i.width).unwrap_or(0);
        for (j, c) in chain.iter().enumerate() {
            let h = &heads[c];
            let cv = ConstBits {
                width,
                signed: false,
                value: h.k.clone(),
                unknown: vec![0; h.k.len()],
            };
            let v = body.values.push(ValueDef {
                ty: idx_ty,
                op: Op::Const(Const::Bits(cv)),
                loc,
            });
            body.blocks[sw_blk].ops.push(v);
            cases.push((
                CaseLabel {
                    items: vec![CaseItem::Value(v)],
                },
                thens[j],
            ));
        }
        let sw = Terminator::Switch {
            value: idx,
            cases,
            default: end,
            mode: CaseMode::Case,
            check: UniqPrio::None,
        };
        if first.rest.is_empty() {
            body.blocks[chain[0]].term = sw;
        } else {
            // P = AND of the conjuncts, computed in A_1 (their ops are in A_1 already)
            let mut p = first.rest[0];
            for r in &first.rest[1..] {
                let ty = body.values[p].ty;
                let v = body.values.push(ValueDef {
                    ty,
                    op: Op::Bin(BinOp::And, p, *r),
                    loc,
                });
                body.blocks[chain[0]].ops.push(v);
                p = v;
            }
            body.blocks[sw_blk].term = sw;
            let Terminator::Branch { x_is, .. } = body.blocks[chain[0]].term.clone() else {
                return false;
            };
            body.blocks[chain[0]].term = Terminator::Branch {
                cond: p,
                then_: sw_blk,
                else_: end,
                x_is,
            };
        }
        if independent {
            for t in &thens {
                body.blocks[*t].term = Terminator::Jump(end);
            }
        }
        if log {
            eprintln!(
                "declsw: chain of {m} (idx width {width}, {} extra conjuncts, {})",
                first.rest.len(),
                if independent {
                    "independent"
                } else {
                    "else-if"
                }
            );
        }
        true
    }
}

/// `CARC_DECSW_LOG=2`: one line per body with at least 64 branches, for the shape census of a
/// design (`declsw-census body blocks branches heads eqconst-branches other-branches ladders`):
/// `ladders` counts heads whose else edge leads to a head with another key (a multi-port write
/// port: `if (en0 & a0 == k) .. else if (en1 & a1 == k) ..`).
fn census(body: &Body, cx: &Cx, heads: &HashMap<BlockId, Head>) {
    let mut branches = 0usize;
    let mut eqconst = 0usize;
    for blk in body.blocks.iter() {
        if let Terminator::Branch { cond, .. } = &blk.term {
            branches += 1;
            let mut leaves = Vec::new();
            conjuncts(body, *cond, &mut leaves, 0);
            if leaves.iter().any(|l| {
                matches!(&body.values[*l].op, Op::Bin(BinOp::Eq, x, y)
                    if matches!(body.values[*x].op, Op::Const(_)) || matches!(body.values[*y].op, Op::Const(_)))
            }) {
                eqconst += 1;
            }
        }
    }
    if branches < 64 {
        return;
    }
    let ladders = heads
        .values()
        .filter(|h| heads.get(&h.else_).is_some_and(|n| n.key != h.key))
        .count();
    let _ = cx;
    eprintln!(
        "declsw-census blocks={} branches={branches} heads={} eqconst={eqconst} ladders={ladders}",
        body.blocks.len(),
        heads.len()
    );
}
