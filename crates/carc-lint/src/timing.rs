// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! ZERODLY: `#delay` whose zero-ness the scheduler cannot know.
//!
//! Verilator: V3Timing.cpp:983 `TimingControlVisitor::visit(AstDelay)` and the constructor at
//! :1518. With neither `--sched-zero-delay` nor `--no-sched-zero-delay`, every delay that is not
//! a constant and not provably non-zero (`staticallyNonZeroDelay`, :552) is remembered and
//! reported after the walk, unless the design also contains a literal `#0`. With
//! `--no-sched-zero-delay` a literal `#0` is reported at once. The pass only runs when timing
//! is enabled (`--timing`, or `--binary`).
//!
//! Departures: only `#delay` statements inside procedural blocks are inspected (not inside
//! tasks/functions or intra-assignment delays), and a real-valued constant counts as zero only
//! when it is exactly 0.0 (Verilator rounds to the time precision first).

use carc_util::Code;
use sv_lang::kinds::{ExpressionKind, StatementKind, TimingControlKind};
use sv_lang::{BinaryOp, Expression, SemNode};

use crate::ctx::{Ctx, PH_TIMING, line_col};
use crate::sem::walk;

fn const_is_zero(e: Expression<'_>) -> Option<bool> {
    let v = e.constant_value()?;
    if let Some(i) = v.as_integer() {
        return Some(i.as_u64() == Some(0) && !i.has_unknown());
    }
    v.as_f64().map(|f| f == 0.0)
}

fn statically_non_zero(e: Expression<'_>) -> bool {
    if let Some(z) = const_is_zero(e) {
        return !z;
    }
    match e.kind() {
        ExpressionKind::ConditionalOp => {
            let ops = e.operands();
            ops.len() == 3 && statically_non_zero(ops[1]) && statically_non_zero(ops[2])
        }
        ExpressionKind::BinaryOp if e.binary_op() == Some(BinaryOp::Multiply) => {
            let (Some(l), Some(r)) = (e.left(), e.right()) else {
                return false;
            };
            if const_is_zero(l) == Some(false) {
                return statically_non_zero(r);
            }
            if const_is_zero(r) == Some(false) {
                return statically_non_zero(l);
            }
            false
        }
        _ => false,
    }
}

pub fn run(cx: &mut Ctx<'_>) {
    let timing = cx.opts.timing == Some(true) || (cx.opts.binary && cx.opts.timing.is_none());
    if !timing {
        return;
    }
    let sched = cx.opts.flag_set("sched-zero-delay");
    if sched == Some(true) {
        return;
    }
    let blocks = cx.blocks().to_vec();
    // (block index, file, line, col, scope note)
    let mut unknown = Vec::new();
    let mut static_zero = false;
    for b in blocks {
        let Some(body) = b.sym.body() else { continue };
        let Some(src) = cx.source(&b.file) else {
            continue;
        };
        let mut delays = Vec::new();
        walk(body.as_sem_node(), &mut |n: SemNode<'_>| {
            if let Some(s) = n.as_statement()
                && s.kind() == StatementKind::Timed
                && let Some(tc) = s.timing_control()
                && tc.kind() == TimingControlKind::Delay
                && let Some(e) = tc
                    .children()
                    .into_iter()
                    .find_map(|c| c.as_expression())
            {
                delays.push((s.source_range().start.offset as usize, e));
            }
            true
        });
        for (off, e) in delays {
            let (line, col) = line_col(&src, off);
            if const_is_zero(e) == Some(true) {
                static_zero = true;
                if sched == Some(false) {
                    cx.phase = PH_TIMING;
                    cx.group = b.index;
                    cx.warn(
                        Code::ZERODLY,
                        &b.file,
                        line,
                        col,
                        1,
                        b.scope_note.as_deref(),
                        "Static #0 delay exists, but '--no-sched-zero-delay' was given.",
                        &["... Can proceed, but this will fail at runtime if executed."],
                    );
                }
            } else if sched.is_none() && !statically_non_zero(e) && e.constant_value().is_none() {
                unknown.push((b.index, b.file.clone(), line, col, b.scope_note.clone()));
            }
        }
    }
    if sched.is_none() && !static_zero {
        for (idx, file, line, col, note) in unknown {
            cx.phase = PH_TIMING + 1;
            cx.group = idx;
            cx.warn(
                Code::ZERODLY,
                &file,
                line,
                col,
                1,
                note.as_deref(),
                "Value of # delay control statically unknown. Assuming it can be #0.",
                &[
                    "... If all # delays are non-zero at runtime,",
                    "... use '--no-sched-zero-delay' for improved performance.",
                    "... If a real #0 is expected at runtime,",
                    "... use '--sched-zero-delay' to suppress this warning.",
                ],
            );
        }
    }
}
