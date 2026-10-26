// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! LATCH / NOLATCH, re-expressed from slang's inferred-latch analysis.
//!
//! Verilator: V3Active.cpp `ActiveLatchCheckVisitor` (v3_active.rs:352 in the frozen port):
//! `Latch inferred for signal 'x' (not all control paths of combinational always assign a
//! value)` at the `always` node, plus `Suggest use of always_latch for intentional latches`;
//! `No latches detected in always_latch block` at the always_latch node. slang decides whether
//! a variable is a latch; Verilator's message text and location (the block keyword, not the
//! assignment) are re-applied here.

use carc_util::Code;
use sv_lang::kinds::{ExpressionKind, StatementKind, diag};
use sv_lang::{Diagnostic, ProceduralBlockKind, SemNode, Statement, UniquePriorityCheck};

use crate::case::cover;
use crate::ctx::{Ctx, PH_ACTIVE};
use crate::sem::{kids, walk};
use crate::seq::written_symbols;

/// Verilator's latch graph (V3Active.cpp `LatchDetectGraph::latchCheckInternal`) collapsed to a
/// recursion: a sequence assigns when any statement in it does (a BLOCK is the OR of its
/// siblings); an `if`/`case` assigns when every arm does (a BRANCH is the AND of its two sides).
/// Loop bodies sit at the enclosing vertex, as in Verilator's visitor. A `case` without
/// `default` that is not exhaustive has an empty fall-through arm; an `unique if` chain without a
/// final `else` has an unreachable one (V3Active.cpp:359-366).
fn definitely_assigns(n: SemNode<'_>, name: &str) -> bool {
    if let Some(e) = n.as_expression()
        && e.kind() == ExpressionKind::Assignment
        && let Some(l) = e.left()
    {
        let mut w = Vec::new();
        written_symbols(l, &mut w);
        if w.iter().any(|s| s.name() == name) {
            return true;
        }
    }
    if let Some(s) = n.as_statement() {
        match s.kind() {
            StatementKind::Conditional => {
                let unique = s.check() == Some(UniquePriorityCheck::Unique);
                let then_ok = s
                    .then_branch()
                    .is_some_and(|t| definitely_assigns(t.as_sem_node(), name));
                let else_ok = match s.else_branch() {
                    Some(e) => definitely_assigns(e.as_sem_node(), name),
                    None => unique,
                };
                return then_ok && else_ok;
            }
            StatementKind::Case => {
                let check = s.check().unwrap_or(UniquePriorityCheck::None);
                let mut arms: Vec<Statement<'_>> =
                    s.case_items().iter().map(|i| i.stmt()).collect();
                let has_default = s.default_case().is_some();
                if let Some(d) = s.default_case() {
                    arms.push(d);
                }
                let sel_w = s
                    .expr()
                    .and_then(|e| e.expr_type())
                    .map_or(0, |t| t.bit_width() as u32);
                let full = has_default
                    || check == UniquePriorityCheck::Priority
                    || cover(s, sel_w).is_some_and(|c| c.exhaustive());
                return full
                    && arms
                        .iter()
                        .all(|a| definitely_assigns(a.as_sem_node(), name));
            }
            _ => {}
        }
    }
    kids(n).into_iter().any(|k| definitely_assigns(k, name))
}

/// Whether Verilator never reports LATCH for the block holding `body`.
///
/// V3Case.cpp:1215-1220: a `case` lowered through the generic if/else tree turns LATCH off for
/// the whole enclosing `always` when the case is proven exhaustive (default present, `priority`/
/// `full_case` default, or every value covered) or its details are not analysable (selector
/// wider than 16 bits, non-constant items). The bit-tree path (V3Case.cpp:1198-1211) keeps real
/// if/else branches and does not suppress. V3Active.cpp:359-366: a `unique if` without a final
/// `else` treats the missing `else` as unreachable. Departure: slang decides which variable
/// latches, so this drops the block's diagnostic wholesale rather than judging per variable; the
/// lookup-table and decoder lowerings (V3Case.cpp:1171-1195) are treated like the generic one.
fn verilator_never_latches(body: Statement<'_>) -> bool {
    let mut suppress = false;
    walk(body.as_sem_node(), &mut |n: SemNode<'_>| {
        let Some(s) = n.as_statement() else {
            return true;
        };
        match s.kind() {
            StatementKind::Case => {
                let check = s.check().unwrap_or(UniquePriorityCheck::None);
                let has_default =
                    s.default_case().is_some() || check == UniquePriorityCheck::Priority;
                let sel_w = s
                    .expr()
                    .and_then(|e| e.expr_type())
                    .map_or(0, |t| t.bit_width() as u32);
                match cover(s, sel_w) {
                    None => suppress = true,
                    Some(cv) => {
                        if has_default || cv.exhaustive() {
                            let n = cv.kept.len();
                            let fast_tree = n > 3 && !(cv.width >= 8 && n <= cv.width as usize + 1);
                            suppress |= !fast_tree;
                        }
                    }
                }
            }
            StatementKind::Conditional if s.check() == Some(UniquePriorityCheck::Unique) => {
                let mut cur = s;
                loop {
                    match cur.else_branch() {
                        None => {
                            suppress = true;
                            break;
                        }
                        Some(e) if e.kind() == StatementKind::Conditional => cur = e,
                        Some(_) => break,
                    }
                }
            }
            _ => {}
        }
        true
    });
    suppress
}

/// First `'quoted'` word of a slang message.
fn quoted(msg: &str) -> Option<&str> {
    let a = msg.find('\'')? + 1;
    let b = msg[a..].find('\'')? + a;
    Some(&msg[a..b])
}

pub fn run(cx: &mut Ctx<'_>, items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut rest = Vec::with_capacity(items.len());
    for d in items {
        let is_latch = d.code == diag::InferredLatch;
        let is_comb = d.code == diag::InferredComb;
        if !(is_latch || is_comb) {
            rest.push(d);
            continue;
        }
        let blk = cx
            .blocks()
            .iter()
            .find(|b| b.file == d.file && (b.body_lo..=b.body_hi).contains(&d.byte_offset))
            .cloned();
        let Some(b) = blk else {
            rest.push(d);
            continue;
        };
        let Some(name) = quoted(&d.message).map(str::to_string) else {
            rest.push(d);
            continue;
        };
        if is_latch
            && b.sym.body().is_some_and(|body| {
                verilator_never_latches(body) || definitely_assigns(body.as_sem_node(), &name)
            })
        {
            continue;
        }
        if is_latch {
            let msg = format!(
                "Latch inferred for signal '{name}' (not all control paths of combinational \
                 always assign a value)"
            );
            let inst = b.scope_note.as_deref();
            cx.phase = PH_ACTIVE;
            cx.group = b.index;
            cx.warn(
                Code::LATCH,
                &b.file,
                b.kw_line,
                b.kw_col,
                6,
                inst,
                &msg,
                &["... Suggest use of always_latch for intentional latches"],
            );
        } else if b.kind == ProceduralBlockKind::AlwaysLatch {
            cx.phase = PH_ACTIVE;
            cx.group = b.index;
            cx.warn(
                Code::NOLATCH,
                &b.file,
                b.kw_line,
                b.kw_col,
                6,
                b.scope_note.as_deref(),
                "No latches detected in always_latch block",
                &[],
            );
        }
    }
    rest
}
