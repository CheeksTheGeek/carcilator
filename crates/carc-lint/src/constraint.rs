// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CONSTRAINTIGN for power operators in constraints.
//!
//! Verilator: V3Randomize.cpp:2281 `handlePow`: in a constraint expression `a ** b` is lowered to
//! SMT only for a constant exponent (repeated multiply) or a constant base of 2 (shift); a
//! constant base other than 2 reports "Unsupported: Power (**) expression with non-2 base in
//! constraint" and a non-constant base with a non-constant exponent "... with non-constant
//! exponent in constraint", both at the operator.
//!
//! Departures: only classes declared in a compilation unit or directly in an instance/generate
//! scope are searched, and only the power operator is reported (the other CONSTRAINTIGN forms,
//! such as unique, array reductions, complex functions and the array limit, are not).

use carc_util::Code;
use sv_lang::kinds::{ExpressionKind, SymbolKind};
use sv_lang::{BinaryOp, SemNode, Symbol};

use crate::ctx::{Ctx, PH_RANDOMIZE};
use crate::sem::walk;

fn visit<'a>(n: SemNode<'a>, out: &mut Vec<(sv_lang::Expression<'a>, bool)>) {
    if let Some(c) = n.as_constraint() {
        for k in c.children() {
            visit(k, out);
        }
        if let Some(e) = c.expr() {
            visit(e.as_sem_node(), out);
        }
        if let Some(e) = c.predicate() {
            visit(e.as_sem_node(), out);
        }
        return;
    }
    walk(n, &mut |c: SemNode<'a>| {
        if let Some(e) = c.as_expression()
            && e.kind() == ExpressionKind::BinaryOp
            && e.binary_op() == Some(BinaryOp::Power)
            && let (Some(l), Some(r)) = (e.left(), e.right())
            && r.constant_value().is_none()
        {
            out.push((e, l.constant_value().is_some()));
        }
        true
    });
}

pub fn run(cx: &mut Ctx<'_>) {
    let mut classes: Vec<Symbol<'_>> = Vec::new();
    for cu in cx.design.compilation_units() {
        classes.extend(cu.members().filter(|m| m.kind() == SymbolKind::ClassType));
    }
    for sc in cx.scopes() {
        classes.extend(
            sc.scope
                .members()
                .filter(|m| m.kind() == SymbolKind::ClassType),
        );
    }
    for c in classes {
        for m in c.members() {
            let Some(tree) = m.constraint_block_constraints() else {
                continue;
            };
            let mut pows = Vec::new();
            visit(tree, &mut pows);
            for (e, const_base) in pows {
                let Some(l) = e.left() else {
                    continue;
                };
                let Some(start) = cx.resolve(l.source_range().end) else {
                    continue;
                };
                let (file, ..) = start;
                let Some(src) = cx.source(&file) else {
                    continue;
                };
                let mut p = l.source_range().end.offset as usize;
                let bytes = src.as_bytes();
                while p < bytes.len() && bytes[p] != b'*' {
                    p += 1;
                }

                let (line, col) = cx.line_col_of(&file, &src, p);
                // A constant base of 2 is lowered to a shift.
                let base2 = l
                    .constant_value()
                    .and_then(|v| v.as_integer().and_then(|i| i.as_u64()))
                    == Some(2);
                if const_base && base2 {
                    continue;
                }
                let msg = if const_base {
                    "Unsupported: Power (**) expression with non-2 base in constraint"
                } else {
                    "Unsupported: Power (**) expression with non-constant exponent in constraint"
                };
                cx.phase = PH_RANDOMIZE;
                cx.group = 0;
                cx.warn(Code::CONSTRAINTIGN, &file, line, col, 2, None, msg, &[]);
            }
        }
    }
}
