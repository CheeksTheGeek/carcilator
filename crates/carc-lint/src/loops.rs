// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! UNUSEDLOOP: "Loop condition is always false".
//!
//! Verilator: V3Const.cpp:4161 `visit(AstLoop)`: a loop whose first statement is a loop test
//! with a constant-zero condition is deleted with this warning. Only the conditions that are
//! constant by themselves are decided here (`while (0)`, a `const` variable, a parameter);
//! `for (i = 0; i < 0; ..)` needs the loop unroller's value of `i` and is not reported.

use carc_util::Code;
use sv_lang::kinds::StatementKind;
use sv_lang::{Bit, SemNode, Statement};

use crate::ctx::{Ctx, PH_CONST};
use crate::exprs::roots;
use crate::sem::walk;

fn constant_zero(s: Statement<'_>) -> bool {
    s.condition()
        .and_then(|c| c.constant_value())
        .and_then(|v| {
            v.as_integer()
                .map(|i| i.bits().iter().all(|b| *b == Bit::Zero))
        })
        .unwrap_or(false)
}

pub fn run(cx: &mut Ctx<'_>) {
    for root in roots(cx) {
        let mut loops: Vec<Statement<'_>> = Vec::new();
        walk(root.node, &mut |n: SemNode<'_>| {
            if let Some(s) = n.as_statement()
                && matches!(s.kind(), StatementKind::WhileLoop | StatementKind::ForLoop)
                && constant_zero(s)
            {
                loops.push(s);
            }
            true
        });
        for l in loops {
            let r = l.source_range();
            let Some(loc) = cx.loc_of(r.start, r.start) else {
                continue;
            };
            let src = cx.source(&loc.file);
            let off = src
                .as_deref()
                .map(|t| cx.offset_of_in(&loc.file, t, loc.line, loc.col));
            let len = off
                .and_then(|o| {
                    src.as_deref().map(|t| {
                        t[o.min(t.len())..]
                            .chars()
                            .take_while(|c| c.is_ascii_alphabetic())
                            .count()
                    })
                })
                .unwrap_or(1)
                .max(1);
            cx.phase = PH_CONST;
            cx.group = 0;
            cx.warn(
                Code::UNUSEDLOOP,
                &loc.file.clone(),
                loc.line,
                loc.col,
                len,
                Some(&root.inst),
                "Loop condition is always false",
                &[],
            );
        }
    }
}
