// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Dead code elimination by mark-and-sweep over SSA values.
//!
//! Roots: ops with effects, terminator operands, and (in *anchored* bodies, see
//! [`crate::BodyInfo::anchors_reads`]) every read of non-local storage, because an
//! `Implicit` sensitivity list is computed from the reads in the body: deleting a dead read of
//! `a` would shrink the process's sensitivity and change when it runs. Verilator's `V3Dead`
//! (`V3Dead.cpp`, `deadifyAll*`) removes unused variables/modules/types and relies on
//! `isTreePureRecurse`/`isPure` (`V3Const.cpp`) for expressions; it never has this issue because
//! sensitivity is derived before the pass (`V3Active`). Reads of class fields are kept (a null
//! handle is an error). Everything else unmarked is deleted.

use crate::util::compact_values;
use crate::{Cx, Pass, Stats};
use carc_ir::*;

/// The pass.
pub struct Dce;

impl Pass for Dce {
    fn name(&self) -> &'static str {
        "dce"
    }

    fn run(&self, body: &mut Body, cx: &Cx, stats: &mut Stats) -> bool {
        let n = body.values.len();
        let mut marked = vec![false; n];
        let mut work: Vec<ValueId> = Vec::new();
        let anchored = cx.info.anchors_reads;
        for b in body.blocks.iter() {
            for &v in &b.ops {
                let op = &body.values[v].op;
                let root = (op.has_effect() && !pure_query(op))
                    || match op {
                        Op::Read(p) => {
                            matches!(p, Place::ClassField(..)) || (anchored && !is_local_rooted(p))
                        }
                        _ => false,
                    };
                if root && !marked[v.index()] {
                    marked[v.index()] = true;
                    work.push(v);
                }
            }
            b.term.operands(&mut |o| {
                if !marked[o.index()] {
                    marked[o.index()] = true;
                    work.push(o);
                }
            });
        }
        while let Some(v) = work.pop() {
            body.values[v].op.operands(&mut |o| {
                if !marked[o.index()] {
                    marked[o.index()] = true;
                    work.push(o);
                }
            });
        }
        let mut removed = 0u64;
        for b in body.blocks.iter_mut() {
            let before = b.ops.len();
            b.ops.retain(|v| marked[v.index()]);
            removed += (before - b.ops.len()) as u64;
        }
        if removed == 0 {
            return false;
        }
        stats.dead_ops += removed;
        compact_values(body);
        true
    }
}

fn is_local_rooted(p: &Place) -> bool {
    match p {
        Place::Local(_) => true,
        Place::Index(b, _) | Place::Slice(b, ..) | Place::Field(b, _) => is_local_rooted(b),
        Place::Concat(ps) => ps.iter().all(is_local_rooted),
        _ => false,
    }
}

/// A system function that only reads simulator state and has no operand places: unused, it is
/// dead (the `$assertoff` query in front of a constant-true assertion, `$time` of a message that
/// folded away). `CARC_NO_PURE_QUERY_DCE=1` keeps them as roots.
fn pure_query(op: &Op) -> bool {
    use carc_ir::SysFn;
    match op {
        Op::SysCall(f, args) => {
            args.iter().all(|a| matches!(a, carc_ir::Arg::Val(_)))
                && matches!(
                    f,
                    SysFn::AssertCtlGet { .. } | SysFn::Time | SysFn::STime | SysFn::RealTime
                )
                && std::env::var_os("CARC_NO_PURE_QUERY_DCE").is_none()
        }
        _ => false,
    }
}
