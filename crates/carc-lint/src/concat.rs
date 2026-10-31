// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! WIDTHCONCAT: unsized operands of a concatenation or replication, and oversized replications.
//!
//! * V3Width.cpp:851, :871, :1080: a `{..}` whose result dtype is not sized (some operand has
//!   `widthMin != width`: an unsized literal or a parameter declared without a type) warns
//!   "Unsized numbers/parameters not allowed in concatenations."; the operand of `{N{..}}`
//!   warns with "in replications." instead.
//! * V3Number.cpp:1714 `opRepl`: a replication count above `--replication-limit`, whether
//!   written (`{32768{1'b1}}`) or produced by widening an unbased unsized `'0`/`'1`
//!   (V3Width.cpp:9604 `fixAutoExtend`).

use carc_util::Code;
use sv_lang::kinds::ExpressionKind;
use sv_lang::{Bit, Expression};

use crate::ctx::{Ctx, PH_WIDTHCOMMIT};
use crate::exprs::{for_each_expr_in, unconverted};
use crate::width::{Typeless, typeless_params, vmin};

fn warn_at(cx: &mut Ctx<'_>, e: Expression<'_>, inst: &str, msg: &str) {
    let r = e.source_range();
    let Some((file, line, col)) = cx.resolve(r.start) else {
        return;
    };
    let len = (r.end.offset.saturating_sub(r.start.offset)) as usize;
    cx.phase = PH_WIDTHCOMMIT;
    cx.group = 0;
    cx.warn(
        Code::WIDTHCONCAT,
        &file,
        line,
        col,
        len.max(1),
        Some(inst),
        msg,
        &[],
    );
}

pub fn run(cx: &mut Ctx<'_>) {
    let tl: Typeless<'_> = typeless_params(cx);
    let limit = cx.opts.int("replication-limit");
    // Concatenations that are the body of a replication: reported as "replications".
    let mut repl_bodies: Vec<(String, usize)> = Vec::new();
    for_each_expr_in(cx, true, true, &mut |cx, e, inst| {
        match e.kind() {
            ExpressionKind::Replication => {
                if let Some(body) = e.replication_concat()
                    && let Some((file, _, _)) = cx.resolve(body.source_range().start)
                {
                    repl_bodies.push((file, body.source_range().start.offset as usize));
                }
                if let Some(n) = e
                    .replication_count()
                    .and_then(|c| c.constant_value())
                    .and_then(|v| v.as_i64())
                    && limit != 0
                    && n > limit
                    && let Some(body) = e.replication_concat()
                {
                    warn_at(
                        cx,
                        body,
                        inst,
                        &format!(
                            "Replication of more that --replication-limit {limit} is suspect: {n}"
                        ),
                    );
                }
            }
            ExpressionKind::Concatenation
                if e.expr_type()
                    .is_some_and(|t| t.is_integral() && !t.is_string()) =>
            {
                let in_repl = cx.resolve(e.source_range().start).is_some_and(|(f, _, _)| {
                    repl_bodies
                        .iter()
                        .any(|(rf, ro)| *rf == f && *ro == e.source_range().start.offset as usize)
                });
                let text = if in_repl {
                    "Unsized numbers/parameters not allowed in replications."
                } else {
                    "Unsized numbers/parameters not allowed in concatenations."
                };
                // `$bits(..)` is an unsized constant here although it is a sized one on the right of
                // an assignment (t_packed_concat_bad).
                let unsized_op = |op: &Expression<'_>| {
                    let (w, m) = vmin(*op, &tl);
                    let bare = unconverted(*op);
                    w != m
                        || (bare.kind() == ExpressionKind::Call
                            && bare.call_subroutine_name().as_deref() == Some("$bits"))
                };
                if let Some(op) = e.operands().into_iter().find(unsized_op) {
                    warn_at(cx, unconverted(op), inst, text);
                }
            }
            ExpressionKind::UnbasedUnsizedIntegerLiteral | ExpressionKind::Conversion => {
                // `'0` / `'1` widened past the replication limit: slang either types the literal
                // itself or wraps it in a conversion.
                let lit = if e.kind() == ExpressionKind::Conversion {
                    e.conversion_operand()
                        .filter(|o| o.kind() == ExpressionKind::UnbasedUnsizedIntegerLiteral)
                } else {
                    Some(e)
                };
                if let Some(lit) = lit
                    && let Some(w) = e.expr_type().map(|t| t.bit_width())
                    && limit != 0
                    && w > limit as u64
                    && lit
                        .unbased_unsized_literal_bit()
                        .is_some_and(|b| b != Bit::Z)
                {
                    warn_at(
                        cx,
                        lit,
                        inst,
                        &format!(
                            "Replication of more that --replication-limit {limit} is suspect: {w}"
                        ),
                    );
                }
            }
            _ => {}
        }
    });
}
