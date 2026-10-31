// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! COMBDLY, FINALDLY and BLKSEQ: assignment-kind lints on procedural blocks.
//!
//! Verilator: V3Active.cpp:394 `ActiveDlyVisitor::visit(AstAssignDly)` (non-blocking `<=` in a
//! combinational process or a `final` block; the process is combinational when it is
//! `always_comb`, `always_latch` or `always` with only level sensitivity) and
//! V3WidthCommit.cpp:457 `visit(AstAssign)` (blocking `=` under an `always` with an edge in its
//! sensitivity list). Both report at the assignment operator.
//!
//! Departures: the BLKSEQ exemption "the variable's declaration says lint_off BLKSEQ" is not
//! implemented (declaration locations are not available), and a level-sensitive `always` that
//! V3Active keeps as clocked because its body waits/delays is treated as combinational.

use std::collections::HashSet;

use carc_util::Code;
use sv_lang::kinds::{ExpressionKind, SymbolKind, TimingControlKind};
use sv_lang::{EdgeKind, Expression, ProceduralBlockKind, SemNode, TimingControl};

use crate::ctx::{Ctx, PH_ACTIVE, PH_WIDTHCOMMIT};
use crate::sem::walk;

fn has_edge(tc: TimingControl<'_>) -> bool {
    tc.edge() != EdgeKind::None
        || tc
            .children()
            .into_iter()
            .filter_map(|c| c.as_timing_control())
            .any(has_edge)
}

/// The variable a left-hand side writes, looking through selects.
pub(crate) fn written_symbols<'d>(e: Expression<'d>, out: &mut Vec<sv_lang::Symbol<'d>>) {
    match e.kind() {
        ExpressionKind::ElementSelect
        | ExpressionKind::RangeSelect
        | ExpressionKind::MemberAccess => {
            if let Some(f) = e.operands().into_iter().next() {
                written_symbols(f, out);
            }
        }
        ExpressionKind::Concatenation => {
            for o in e.operands() {
                written_symbols(o, out);
            }
        }
        _ => {
            if let Some(s) = e.referenced_symbol() {
                out.push(s);
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Comb,
    Edged,
    Final,
    Other,
}

pub fn run(cx: &mut Ctx<'_>) {
    let blocks = cx.blocks().to_vec();
    for b in blocks {
        let Some(body) = b.sym.body() else { continue };
        let class = match b.kind {
            ProceduralBlockKind::AlwaysComb | ProceduralBlockKind::AlwaysLatch => Class::Comb,
            ProceduralBlockKind::AlwaysFF => Class::Edged,
            ProceduralBlockKind::Final => Class::Final,
            ProceduralBlockKind::Always => match body.timing_control() {
                Some(tc) if has_edge(tc) => Class::Edged,
                // Only `@*` stays combinational with a non-blocking assignment in it: a level
                // list is combinational (V3Active.cpp visit(AstAssignDly)) only without one.
                Some(tc) if tc.kind() == TimingControlKind::ImplicitEvent => Class::Comb,
                Some(_) => Class::Other,
                None => Class::Other,
            },
            _ => Class::Other,
        };
        if class == Class::Other {
            continue;
        }
        let Some(src) = cx.source(&b.file) else {
            continue;
        };
        // Loop-header assignments (`for (i = 0; ...; i++)`) update loop indices, which BLKSEQ
        // ignores (`AstVar::isUsedLoopIdx`).
        let mut loop_hdr: HashSet<u64> = HashSet::new();
        let mut found: Vec<(Expression<'_>, bool)> = Vec::new();
        walk(body.as_sem_node(), &mut |n: SemNode<'_>| {
            if let Some(s) = n.as_statement() {
                for e in s
                    .for_loop_initializers()
                    .into_iter()
                    .chain(s.for_loop_steps())
                {
                    loop_hdr.insert(e.source_range().start.offset);
                }
            }
            if let Some(e) = n.as_expression()
                && let Some(nb) = e.is_nonblocking()
                // The write-back of a call's output argument is an assignment Verilator
                // creates itself and exempts (V3Task.cpp:526, :580 `modifyWarnOff(BLKSEQ)`).
                && e.is_lvalue_arg() != Some(true)
            {
                found.push((e, nb));
            }
            true
        });
        for (e, nb) in found {
            let Some(lhs) = e.left() else { continue };
            // The raw offset of a left-hand side from a macro is into the expansion buffer, not
            // into `src`; go through the resolved line/column, and skip other files.
            let Some((file, l, c)) = cx.resolve(lhs.source_range().end) else {
                continue;
            };
            if file != b.file {
                continue;
            }
            let pos = {
                let mut p = cx.offset_of_in(&b.file, &src, l, c);
                let bytes = src.as_bytes();
                while p < bytes.len() && (bytes[p].is_ascii_whitespace() || bytes[p] == b')') {
                    p += 1;
                }
                p
            };
            let (line, col) = cx.line_col_of(&b.file, &src, pos);
            let len = src
                .get(pos.min(src.len())..)
                .unwrap_or("")
                .bytes()
                .take_while(|c| b"<>=+-*/%&|^!".contains(c))
                .count();
            let inst = Some(b.inst.as_str());
            match (class, nb) {
                (Class::Comb, true) => {
                    cx.phase = PH_ACTIVE;
                    cx.group = b.index;
                    cx.warn(
                        Code::COMBDLY,
                        &b.file,
                        line,
                        col,
                        len,
                        b.scope_note.as_deref(),
                        "Non-blocking assignment '<=' in combinational logic process",
                        &["... This will be executed as a blocking assignment '='!"],
                    );
                }
                (Class::Final, true) => {
                    cx.phase = PH_ACTIVE;
                    cx.group = b.index;
                    cx.warn(
                        Code::FINALDLY,
                        &b.file,
                        line,
                        col,
                        len,
                        b.scope_note.as_deref(),
                        "Non-blocking assignment '<=' in final block",
                        &[],
                    )
                }
                (Class::Edged, false) => {
                    if loop_hdr.contains(&e.source_range().start.offset) {
                        continue;
                    }
                    let mut syms = Vec::new();
                    written_symbols(lhs, &mut syms);
                    // Variables declared inside the procedural block are exempt
                    // (V3LinkParse.cpp:516).
                    let local = !syms.is_empty()
                        && syms.iter().all(|s| {
                            s.parent()
                                .is_some_and(|p| p.kind() != SymbolKind::InstanceBody)
                        });
                    if local {
                        continue;
                    }
                    cx.phase = PH_WIDTHCOMMIT;
                    cx.group = b.index;
                    cx.warn(
                        Code::BLKSEQ,
                        &b.file,
                        line,
                        col,
                        len,
                        inst,
                        "Blocking assignment '=' in sequential logic process",
                        &["... Suggest using delayed assignment '<='"],
                    );
                }
                _ => {}
            }
        }
    }
}
