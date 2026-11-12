// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Global value numbering / common subexpression elimination.
//!
//! Pure ops are numbered with a dominator-scoped hash table (the classic scoped-hash GVN of
//! Briggs/Cooper/Simpson, "Value Numbering"): an op is replaced by an equal op that dominates it.
//! Verilator counterparts: `V3Dfg` (`DfgCse`-style hash-consing of pure vertices in
//! `V3DfgPasses.cpp`) and `V3Combine`/`V3Gate` for shared sub-expressions. Commutative operators
//! are canonicalised (`a & b` and `b & a` share a number), which `V3Const` does by putting the
//! constant on the left.
//!
//! **Reads** are numbered only inside one basic block and are invalidated by anything that may
//! change storage. The alias rules are deliberately coarse and sound: a `Local` is only ever
//! aliased by the same local; any write, call, `Dpi`, aggregate op, `new`, trigger or system
//! call that may store through a place clears all non-local reads; pure system calls (`$display`,
//! `$time`, `$clog2`, ...) do not. Reads are never numbered across a suspension point because a
//! suspension ends the block.
//!
//! Precondition (shared with the verifier's dominance rule): a value is only used where its
//! defining op has executed since it was last (re)computed, which is how every frontend and
//! the structured test generator emit code.

use crate::cfg::Cfg;
use crate::util::{is_pure, place_locals, resolve};
use crate::{Cx, Pass, Stats};
use carc_ir::*;
use std::collections::HashMap;

/// The pass.
pub struct Gvn;

type Key = Box<[u64]>;

fn push_str(k: &mut Vec<u64>, s: &str) {
    k.push(s.len() as u64);
    for c in s.as_bytes().chunks(8) {
        let mut w = [0u8; 8];
        w[..c.len()].copy_from_slice(c);
        k.push(u64::from_le_bytes(w));
    }
}

fn v(x: ValueId) -> u64 {
    x.index() as u64 + 1
}

fn key_of(op: &Op, ty: TypeId) -> Option<Key> {
    let mut k: Vec<u64> = Vec::with_capacity(6);
    let t = ty.index() as u64;
    match op {
        Op::Const(Const::Bits(b)) => {
            k.extend([1, t, u64::from(b.width)]);
            k.extend(b.value.iter().copied());
            k.push(u64::MAX);
            k.extend(b.unknown.iter().copied());
        }
        Op::Const(Const::Real(r)) => k.extend([2, t, r.to_bits()]),
        Op::Const(_) => return None,
        Op::Un(o, a) => k.extend([3, t, *o as u64, v(*a)]),
        Op::Bin(o, a, b) => {
            use BinOp::*;
            let (mut a, mut b) = (v(*a), v(*b));
            if matches!(
                o,
                Add | Mul
                    | And
                    | Or
                    | Xor
                    | Xnor
                    | Eq
                    | Ne
                    | CaseEq
                    | CaseNe
                    | LogAnd
                    | LogOr
                    | LogEquiv
            ) && a > b
            {
                std::mem::swap(&mut a, &mut b);
            }
            k.extend([4, t, *o as u64, a, b]);
        }
        Op::Concat(vs) => {
            k.extend([5, t]);
            k.extend(vs.iter().map(|x| v(*x)));
        }
        Op::Replicate(a, n) => k.extend([6, t, v(*a), u64::from(*n)]),
        Op::Extract { value, lsb, width } => {
            k.extend([7, t, v(*value), v(*lsb), u64::from(*width)])
        }
        Op::ZExt(a) => k.extend([8, t, v(*a)]),
        Op::SExt(a) => k.extend([9, t, v(*a)]),
        Op::Trunc(a) => k.extend([10, t, v(*a)]),
        Op::Cast(a) => k.extend([11, t, v(*a)]),
        Op::Mux(c, a, b) => k.extend([12, t, v(*c), v(*a), v(*b)]),
        Op::Inside(a, items) => {
            k.extend([13, t, v(*a)]);
            for it in items {
                match it {
                    InsideItem::Value(x) => k.extend([1, v(*x)]),
                    InsideItem::Range(a, b) => k.extend([2, v(*a), v(*b)]),
                }
            }
        }
        Op::RealBin(..)
        | Op::RealUn(..)
        | Op::IntToReal(_)
        | Op::RealToInt(_)
        | Op::BitsToReal(_)
        | Op::RealToBits(_)
        | Op::BitsToShort(_)
        | Op::ShortToBits(_)
        | Op::Str(..) => {
            k.extend([14, t]);
            push_str(&mut k, &format!("{op:?}"));
        }
        _ => return None,
    }
    Some(k.into_boxed_slice())
}

/// Does `op` possibly modify non-local storage (so cached reads of it become stale)?
fn clobbers_storage(op: &Op) -> bool {
    match op {
        Op::Write { .. }
        | Op::Agg { .. }
        | Op::Call { .. }
        | Op::Dpi(..)
        | Op::DpiCall { .. }
        | Op::New { .. }
        | Op::Trigger(_)
        | Op::NbTrigger(_)
        | Op::Disable(_) => true,
        Op::SysCall(f, args) => {
            args.iter().any(|a| matches!(a, Arg::Place(_)))
                || matches!(f, SysFn::ReadMem { .. } | SysFn::ValuePlusargs { .. })
        }
        _ => false,
    }
}

impl Pass for Gvn {
    fn name(&self) -> &'static str {
        "gvn"
    }

    fn run(&self, body: &mut Body, _cx: &Cx, stats: &mut Stats) -> bool {
        let cfg = Cfg::new(body);
        let children = cfg.dom_children();
        let mut repl: Vec<Option<ValueId>> = vec![None; body.values.len()];
        let mut removed = vec![false; body.values.len()];
        let mut table: HashMap<Key, ValueId> = HashMap::new();
        let mut undo: Vec<Key> = Vec::new();
        // (block, undo mark); mark == usize::MAX means "entering".
        let mut stack: Vec<(BlockId, usize)> = vec![(body.entry, usize::MAX)];
        let mut n = 0u64;
        while let Some((b, mark)) = stack.pop() {
            if mark != usize::MAX {
                while undo.len() > mark {
                    let k = undo.pop().expect("undo");
                    table.remove(&k);
                }
                continue;
            }
            stack.push((b, undo.len()));
            for &c in children[b.index()].iter().rev() {
                stack.push((c, usize::MAX));
            }
            // Local read cache for this block.
            let mut reads: HashMap<(Place, TypeId), ValueId> = HashMap::new();
            let ops = body.blocks[b].ops.clone();
            for val in ops {
                body.values[val]
                    .op
                    .operands_mut(&mut |o| *o = resolve(&repl, *o));
                let vd = &body.values[val];
                if is_pure(&vd.op) {
                    if let Some(k) = key_of(&vd.op, vd.ty) {
                        if let Some(&l) = table.get(&k) {
                            repl[val.index()] = Some(l);
                            removed[val.index()] = true;
                            n += 1;
                        } else {
                            table.insert(k.clone(), val);
                            undo.push(k);
                        }
                    }
                    continue;
                }
                match &vd.op {
                    Op::Read(p) => {
                        let key = (p.clone(), vd.ty);
                        if let Some(&l) = reads.get(&key) {
                            repl[val.index()] = Some(l);
                            removed[val.index()] = true;
                            n += 1;
                        } else {
                            reads.insert(key, val);
                        }
                    }
                    op if clobbers_storage(op) => {
                        // Local places are only aliased by themselves.
                        let mut touched: Vec<LocalId> = Vec::new();
                        crate::util::op_places(op, &mut |p| {
                            place_locals(p, &mut |l| touched.push(l))
                        });
                        let non_local_write = match op {
                            Op::Write { place, .. } => {
                                let mut only_local = true;
                                let mut any = false;
                                walk_roots(place, &mut |root| {
                                    any = true;
                                    only_local &= matches!(root, Place::Local(_));
                                });
                                !(any && only_local)
                            }
                            _ => true,
                        };
                        if non_local_write {
                            reads.retain(|(p, _), _| is_local_rooted(p));
                        }
                        if !touched.is_empty() {
                            reads.retain(|(p, _), _| {
                                let mut hit = false;
                                place_locals(p, &mut |l| hit |= touched.contains(&l));
                                !hit
                            });
                        }
                    }
                    _ => {}
                }
            }
            body.blocks[b]
                .term
                .operands_mut(&mut |o| *o = resolve(&repl, *o));
        }
        if n == 0 {
            return false;
        }
        stats.cse += n;
        for b in body.blocks.iter_mut() {
            b.ops.retain(|v| !removed[v.index()]);
        }
        crate::util::replace_uses(body, &repl);
        true
    }
}

fn walk_roots<'a>(p: &'a Place, f: &mut impl FnMut(&'a Place)) {
    match p {
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => walk_roots(b, f),
        Place::Concat(ps) => ps.iter().for_each(|p| walk_roots(p, f)),
        other => f(other),
    }
}

fn is_local_rooted(p: &Place) -> bool {
    let mut all = true;
    let mut any = false;
    walk_roots(p, &mut |r| {
        any = true;
        all &= matches!(r, Place::Local(_));
    });
    any && all
}
