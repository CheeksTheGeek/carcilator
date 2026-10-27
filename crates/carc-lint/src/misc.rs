// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! IFDEPTH and INFINITELOOP: structural lints over procedural-block bodies.
//!
//! Verilator: V3Begin.cpp:417 `BeginVisitor::visit(AstIf)` (an `if` nested deeper than
//! `--if-depth` inside other plain `ifs`, reported once and counting stops below it; any
//! `unique`/`unique0`/`priority` if stops the count) and V3Const.cpp:4153 `visit(AstLoop)` (a
//! loop whose condition is constant true and that contains no break/continue/return/disable,
//! no timing control and no task or function call, `m_hasJumpDelay`).
//!
//! Departures: a `continue` in tail position of the loop body is ignored (V3Begin lowers it to
//! nothing); constant
//! truth comes from slang's constant evaluation plus the `unsigned >= 0` fold Verilator's
//! constifier performs.

use carc_util::Code;
use sv_lang::kinds::{ExpressionKind, StatementKind, SymbolKind};
use sv_lang::{BinaryOp, Expression, SemNode, Statement, UniquePriorityCheck};

use crate::ctx::{Ctx, PH_BEGIN, PH_CONST, ProcBlock};
use crate::sem::walk;

fn is_const_true(e: Expression<'_>) -> bool {
    if e.constant_value().is_some_and(|v| v.is_true()) {
        return true;
    }
    // `u >= 0` on an unsigned `u` is folded to 1 by V3Const.
    if e.kind() == ExpressionKind::BinaryOp
        && e.binary_op() == Some(BinaryOp::GreaterThanEqual)
        && let (Some(l), Some(r)) = (e.left(), e.right())
        && r.constant_value().is_some_and(|v| v.is_false())
        && l.expr_type().is_some_and(|t| !t.is_signed())
    {
        return true;
    }
    false
}

/// Offsets of `continue` statements in tail position of a loop body: Verilator drops those as
/// no-ops while lowering, so they never mark the loop as having a jump.
fn tail_continues(s: Statement<'_>, out: &mut Vec<u32>) {
    match s.kind() {
        StatementKind::Continue => out.push(s.source_range().start.offset as u32),
        StatementKind::Block | StatementKind::List => {
            if let Some(last) = s
                .children()
                .into_iter()
                .last()
                .and_then(|c| c.as_statement())
            {
                tail_continues(last, out);
            }
        }
        _ => {}
    }
}

/// True if anything in `n` counts as `m_hasJumpDelay` (a jump, a timing control or a call).
fn has_jump_delay(l: Statement<'_>) -> bool {
    let n = l.as_sem_node();
    let mut tails = Vec::new();
    if let Some(b) = l.body() {
        tail_continues(b, &mut tails);
    }
    let mut found = false;
    walk(n, &mut |c: SemNode<'_>| {
        if let Some(s) = c.as_statement() {
            use StatementKind as K;
            if s.kind() == K::Continue && tails.contains(&(s.source_range().start.offset as u32)) {
                return true;
            }
            if matches!(
                s.kind(),
                K::Break | K::Continue | K::Return | K::Disable | K::Timed | K::Wait | K::WaitFork
            ) {
                found = true;
            }
        }
        if let Some(e) = c.as_expression() {
            if e.kind() == ExpressionKind::Call
                && !e.call_subroutine_name().is_some_and(|n| n.starts_with('$'))
            {
                found = true;
            }
            // V3LinkJump.cpp:635-645 adds a jump to the end of the loop after `$finish`.
            if e.kind() == ExpressionKind::Call
                && e.call_subroutine_name().is_some_and(|n| n == "$finish")
            {
                found = true;
            }
            if e.assignment_timing().is_some() {
                found = true;
            }
        }
        if c.as_timing_control().is_some() {
            found = true;
        }
        !found
    });
    found
}

pub fn run(cx: &mut Ctx<'_>) {
    let blocks = cx.blocks().to_vec();
    let depth_limit = cx.opts.int("if-depth");
    for b in blocks {
        let Some(body) = b.sym.body() else { continue };
        let Some(src) = cx.source(&b.file) else {
            continue;
        };
        if depth_limit >= 1 {
            if_depth(cx, &b, &src, body, 0, depth_limit);
        }
        infinite_loops(cx, body, &src, &b.file, b.index, &b.inst);
    }
    for sc in cx.scopes() {
        for t in sc.scope.members() {
            if t.kind() != sc_sub() {
                continue;
            }
            let Some(body) = t.body() else { continue };
            let Some(loc) = cx.decl_loc(t) else { continue };
            let Some(src) = cx.source(&loc.file) else {
                continue;
            };
            infinite_loops(cx, body, &src, &loc.file, 1_000_000, &sc.inst);
        }
    }
}

fn sc_sub() -> SymbolKind {
    SymbolKind::Subroutine
}

fn infinite_loops(
    cx: &mut Ctx<'_>,
    body: Statement<'_>,
    src: &str,
    file: &str,
    group: usize,
    inst: &str,
) {
    let mut loops: Vec<Statement<'_>> = Vec::new();
    walk(body.as_sem_node(), &mut |n: SemNode<'_>| {
        if let Some(s) = n.as_statement()
            && matches!(
                s.kind(),
                StatementKind::ForeverLoop
                    | StatementKind::WhileLoop
                    | StatementKind::DoWhileLoop
                    | StatementKind::ForLoop
            )
        {
            loops.push(s);
        }
        true
    });
    for l in loops {
        let always_true = match l.kind() {
            StatementKind::ForeverLoop => true,
            StatementKind::ForLoop => l.condition().is_none_or(is_const_true),
            _ => l.condition().is_some_and(is_const_true),
        };
        if !always_true || has_jump_delay(l) {
            continue;
        }
        let off = l.source_range().start.offset as usize;
        let (line, col) = cx.line_col_of(file, src, off);
        let len = src[off..]
            .bytes()
            .take_while(|c| c.is_ascii_alphabetic())
            .count();
        cx.phase = PH_CONST;
        cx.group = group;
        cx.warn(
            Code::INFINITELOOP,
            file,
            line,
            col,
            len,
            Some(inst),
            "Infinite loop (condition always true)",
            &[],
        );
    }
}

/// `depth` is `m_ifDepth`; -1 means counting stopped.
fn if_depth(
    cx: &mut Ctx<'_>,
    b: &ProcBlock<'_>,
    src: &str,
    s: Statement<'_>,
    depth: i64,
    limit: i64,
) {
    let mut depth = depth;
    if s.kind() == StatementKind::Conditional && depth != -1 {
        if s.check().is_some_and(|c| c != UniquePriorityCheck::None) {
            depth = -1;
        } else {
            depth += 1;
            if depth > limit {
                // `if` keyword; a preceding `else` is not part of the node.
                let off = s.source_range().start.offset as usize;
                let (line, col) = cx.line_col_of(&b.file, src, off);
                cx.phase = PH_BEGIN;
                cx.group = b.index;
                cx.warn(
                    Code::IFDEPTH,
                    &b.file,
                    line,
                    col,
                    2,
                    Some(&b.inst),
                    "Deep 'if' statement; suggest unique/priority to avoid slow logic",
                    &[],
                );
                depth = -1;
            }
        }
    }
    for c in s.children() {
        if let Some(cs) = c.as_statement() {
            if_depth(cx, b, src, cs, depth, limit);
        }
    }
}
