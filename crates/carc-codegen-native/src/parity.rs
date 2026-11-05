// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Parity folding: a chain `x[a] ^ x[b] ^ x[c] ^ ..` of single-bit selects of one vector becomes
//! `^(x & MASK)` (lane v8-veer).
//!
//! The ECC encoders and decoders of the VeeR cores (`rvecc_*`) are written as chains of 15-410
//! single-bit selects xor-ed together. Lowered as written, every select is a shift, a mask and an
//! xor, and one cluster function reaches 30 000 instructions (the hottest L1i-missing `dc`
//! functions of VeeR-EL2 asic).
//!
//! Verilator code read: `V3Const.cpp` `ConstBitOpTreeVisitor` (`matchBitOpTree`): a bit-op tree
//! whose leaves are selects of one variable becomes `(x & mask)` fed to a reduction
//! (`AstRedXor`), exactly this rewrite. Departure: only xor trees, only constant one-bit selects,
//! and a vector of at most 128 bits (the native generator's scalar word).
//!
//! Exact in four-state: a bit of the mask that is 0 turns the selected-out bit into 0 whatever it
//! held (`X & 0 = 0`), and `^` of a vector reduces to X when any remaining bit is X or Z, which is
//! what the chain of `^` gives when any of its operands is X or Z. A bit selected twice stays
//! out of the rewrite (`x[3] ^ x[3]` is 0 for a known bit and X for an unknown one; a mask cannot
//! say that), so a group with a repeated bit is left as written.
//!
//! `CARC_NO_PARITY=1` (at generation time) keeps every chain as written.

use carc_ir::{BinOp, Body, Const, ConstBits, Design, Idx, Op, UnOp, ValueDef, ValueId};
use std::collections::{BTreeMap, HashSet};

/// Smallest number of selects of one vector that is worth a mask and a reduction.
const MIN_BITS: usize = 4;

/// Widest source vector (the native scalar word).
const MAX_WIDTH: u32 = 128;

/// Fold the parity chains of every body of `d`; returns the number of masked reductions made.
pub fn fold_parity(d: &mut Design) -> usize {
    if std::env::var_os("CARC_NO_PARITY").is_some() {
        return 0;
    }
    let Design {
        types,
        defs,
        packages,
        ..
    } = d;
    let mut n = 0;
    for def in defs.iter_mut() {
        // a body whose process lists its events with indexes computed in the body keeps its value
        // numbers (the list names them, as in `carc_opt`)
        let mut pinned = vec![false; def.bodies.len()];
        for p in def.procs.iter() {
            if let carc_ir::Sensitivity::Explicit(e) = &p.sens {
                let mut any = false;
                for t in &e.terms {
                    t.place.values(&mut |_| any = true);
                }
                if any {
                    pinned[p.body.index()] = true;
                }
            }
        }
        for (bi, body) in def.bodies.iter_mut().enumerate() {
            if pinned[bi] {
                continue;
            }
            let k = fold_body(types, body);
            if k > 0 {
                carc_opt::util::compact_values(body);
                n += k;
            }
        }
    }
    for pkg in packages.iter_mut() {
        for body in pkg.bodies.iter_mut() {
            let k = fold_body(types, body);
            if k > 0 {
                carc_opt::util::compact_values(body);
                n += k;
            }
        }
    }
    n
}

fn bits_width(types: &carc_ir::TypeTable, v: &ValueDef) -> Option<u32> {
    types.bits_info(v.ty).map(|i| i.width)
}

fn fold_body(types: &carc_ir::TypeTable, body: &mut Body) -> usize {
    // cheap filter: a body with fewer ops than MIN_BITS xors has nothing to fold
    let xors = body
        .values
        .iter()
        .filter(|v| matches!(v.op, Op::Bin(BinOp::Xor, ..)))
        .count();
    if xors + 1 < MIN_BITS {
        return 0;
    }
    // uses of every value (ops of the blocks, terminators)
    let mut uses = vec![0u32; body.values.len()];
    let mut xor_child = vec![false; body.values.len()];
    for b in body.blocks.iter() {
        for &v in &b.ops {
            let op = &body.values[v].op;
            op.operands(&mut |x| uses[x.index()] += 1);
            if let Op::Bin(BinOp::Xor, a, c) = op {
                xor_child[a.index()] = true;
                xor_child[c.index()] = true;
            }
        }
        b.term.operands(&mut |x| uses[x.index()] += 1);
    }
    // a node of a chain: an xor used once, by another xor
    let internal: Vec<bool> = (0..body.values.len())
        .map(|i| uses[i] == 1 && xor_child[i])
        .collect();
    let mut roots: Vec<ValueId> = Vec::new();
    for b in body.blocks.iter() {
        for &v in &b.ops {
            if matches!(body.values[v].op, Op::Bin(BinOp::Xor, ..)) && !internal[v.index()] {
                roots.push(v);
            }
        }
    }
    let mut made = 0usize;
    for root in roots {
        let Some(w) = bits_width(types, &body.values[root]) else {
            continue;
        };
        if w != 1 {
            continue;
        }
        // leaves of the chain below `root`
        let mut leaves: Vec<ValueId> = Vec::new();
        let mut nodes: Vec<ValueId> = Vec::new();
        let mut stack = vec![root];
        while let Some(v) = stack.pop() {
            match &body.values[v].op {
                Op::Bin(BinOp::Xor, a, c) if v == root || internal[v.index()] => {
                    nodes.push(v);
                    stack.push(*c);
                    stack.push(*a);
                }
                _ => leaves.push(v),
            }
        }
        if leaves.len() < MIN_BITS {
            continue;
        }
        // group the constant one-bit selects by source vector
        let mut groups: BTreeMap<usize, (ValueId, Vec<(u32, ValueId)>)> = BTreeMap::new();
        for &l in &leaves {
            if let Op::Extract {
                value,
                lsb,
                width: 1,
            } = body.values[l].op
                && let Some(bit) = body.const_value(lsb)
                && let Some(sw) = bits_width(types, &body.values[value])
                && sw <= MAX_WIDTH
                && bit < u64::from(sw)
            {
                groups
                    .entry(value.index())
                    .or_insert((value, Vec::new()))
                    .1
                    .push((bit as u32, l));
            }
        }
        // only a group of distinct bits, big enough
        groups.retain(|_, (_, bits)| {
            if bits.len() < MIN_BITS {
                return false;
            }
            let mut seen: Vec<u32> = bits.iter().map(|b| b.0).collect();
            seen.sort_unstable();
            seen.windows(2).all(|p| p[0] != p[1])
        });
        if groups.is_empty() {
            continue;
        }
        made += groups.len();
        let loc = body.values[root].loc;
        let root_ty = body.values[root].ty;
        let folded: HashSet<ValueId> = groups
            .values()
            .flat_map(|(_, bits)| bits.iter().map(|b| b.1))
            .collect();
        let others: Vec<ValueId> = leaves
            .iter()
            .copied()
            .filter(|l| !folded.contains(l))
            .collect();
        let mut new_ops: Vec<ValueId> = Vec::new();
        let mut reds: Vec<(ValueId, ValueId)> = Vec::new();
        for (src, bits) in groups.values() {
            let sty = body.values[*src].ty;
            let sw = bits_width(types, &body.values[*src]).unwrap_or(1);
            let mut m = ConstBits::zero(sw);
            for &(bit, _) in bits {
                m.value[(bit / 64) as usize] |= 1u64 << (bit % 64);
            }
            let mask = body.values.push(ValueDef {
                ty: sty,
                op: Op::Const(Const::Bits(m)),
                loc,
            });
            let anded = body.values.push(ValueDef {
                ty: sty,
                op: Op::Bin(BinOp::And, *src, mask),
                loc,
            });
            new_ops.push(mask);
            new_ops.push(anded);
            let red = body.values.push(ValueDef {
                ty: root_ty,
                op: Op::Un(UnOp::RedXor, anded),
                loc,
            });
            reds.push((red, anded));
        }
        if others.is_empty() && reds.len() == 1 {
            // the root itself is the reduction
            body.values[root].op = Op::Un(UnOp::RedXor, reds[0].1);
        } else {
            let mut pieces = others;
            for (red, _) in &reds {
                new_ops.push(*red);
                pieces.push(*red);
            }
            let mut acc = pieces[0];
            for (i, &p) in pieces.iter().enumerate().skip(1) {
                if i + 1 == pieces.len() {
                    body.values[root].op = Op::Bin(BinOp::Xor, acc, p);
                } else {
                    let x = body.values.push(ValueDef {
                        ty: root_ty,
                        op: Op::Bin(BinOp::Xor, acc, p),
                        loc,
                    });
                    new_ops.push(x);
                    acc = x;
                }
            }
        }
        // the inner xors and the selects leave the block (a select that something else reads
        // stays), the new ops go before the root
        let dead: HashSet<ValueId> = nodes
            .iter()
            .copied()
            .filter(|n| *n != root)
            .chain(folded.iter().copied().filter(|f| uses[f.index()] <= 1))
            .collect();
        for b in body.blocks.iter_mut() {
            let pos = b.ops.iter().position(|&v| v == root);
            let mut ops: Vec<ValueId> = Vec::with_capacity(b.ops.len() + new_ops.len());
            for (i, &v) in b.ops.iter().enumerate() {
                if Some(i) == pos {
                    ops.extend(new_ops.iter().copied());
                }
                if !dead.contains(&v) {
                    ops.push(v);
                }
            }
            b.ops = ops;
        }
        // constants (the select offsets) nothing reads any more leave too; `uses` is refreshed
        let mut cuses = vec![0u32; body.values.len()];
        for b in body.blocks.iter() {
            for &v in &b.ops {
                body.values[v].op.operands(&mut |x| cuses[x.index()] += 1);
            }
            b.term.operands(&mut |x| cuses[x.index()] += 1);
        }
        for b in body.blocks.iter_mut() {
            b.ops
                .retain(|&v| !(matches!(body.values[v].op, Op::Const(_)) && cuses[v.index()] == 0));
        }
        uses = cuses;
    }
    made
}
