// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! WIDTHTRUNC / WIDTHEXPAND on assignment-like conversions, decided with Verilator's rule.
//!
//! slang warns on every implicit integral conversion that changes width. Verilator's
//! `widthBad` (V3Width.cpp:9475-9491) is more forgiving, because every expression carries a
//! second width, `widthMin`, the bits its value can actually need:
//!
//! * a *sized* expression (width == widthMin) is bad when its width differs from the target;
//! * an *unsized* one (an unsized literal, or arithmetic that includes one: `counter + 1`)
//!   is bad only when `widthMin` exceeds the target.
//!
//! [`filter`] keeps slang's candidate diagnostic only when `widthBad` holds for the operand
//! of the conversion. `vmin` models `widthMin` for the expression kinds that matter:
//! literals (V3Number `widthToFit`), parameters without a declared type, add/sub/mul/bit ops
//! and their `max(lhs, rhs)` (V3Width.cpp:9198, 9261), unary minus/not, shifts (left operand),
//! `?:` (:732). Everything else is sized, as is every declared variable.

use std::collections::HashMap;

use sv_lang::kinds::{DiagCode, ExpressionKind, SymbolKind, diag};
use sv_lang::{BinaryOp, Bit, Diagnostic, Expression, UnaryOp};

use crate::ctx::Ctx;
use crate::exprs::{for_each_expr, unconverted};

const WIDTH_DIAGS: [DiagCode; 4] = [
    diag::WidthTruncate,
    diag::WidthExpand,
    diag::PortWidthTruncate,
    diag::PortWidthExpand,
];

/// `(width, widthMin)`; `widthMin == width` means sized.
type Vm = (u64, u64);

/// System functions whose result Verilator types as an unsized 32-bit value (it sets
/// `dtypeSetSigned32`-style types whose `widthMin` is 1): assigning them to a narrower
/// variable is silent. Names confirmed one by one against the reference.
const UNSIZED_SYSFUNCS: [&str; 10] = [
    "$fgetc",
    "$feof",
    "$ftell",
    "$fseek",
    "$test$plusargs",
    "$value$plusargs",
    "$fopen",
    "$ferror",
    "$ungetc",
    "$countones",
];

fn sig_bits(e: Expression<'_>) -> Option<u64> {
    let cv = e.constant_value()?;
    let v = cv.as_integer()?;
    let bits = v.bits();
    if bits.iter().any(|b| b.is_unknown()) {
        return Some(bits.len() as u64);
    }
    let top = bits
        .iter()
        .rposition(|b| *b == Bit::One)
        .map_or(0, |p| p + 1);
    Some((top as u64).max(1))
}

fn sized(e: Expression<'_>) -> Vm {
    let w = e.expr_type().map_or(1, |t| t.bit_width());
    (w, w)
}

fn vmin(e: Expression<'_>) -> Vm {
    let e = unconverted(e);
    let (w, _) = sized(e);
    match e.kind() {
        ExpressionKind::IntegerLiteral => {
            if e.is_declared_unsized() == Some(true) {
                (w, sig_bits(e).unwrap_or(w).min(w))
            } else {
                (w, w)
            }
        }
        ExpressionKind::NamedValue => {
            // A parameter without a declared type is an unsized constant to Verilator.
            if let Some(s) = e.referenced_symbol()
                && matches!(s.kind(), SymbolKind::Parameter | SymbolKind::Specparam)
                && !s.has_declared_type()
            {
                return (w, sig_bits(e).unwrap_or(w).min(w));
            }
            (w, w)
        }
        ExpressionKind::UnaryOp => match e.unary_op() {
            Some(UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitwiseNot) => {
                e.operand().map_or((w, w), |o| {
                    let (ow, om) = vmin(o);
                    (w.max(ow), om)
                })
            }
            _ => (w, w),
        },
        ExpressionKind::BinaryOp => {
            let (Some(l), Some(r)) = (e.left(), e.right()) else {
                return (w, w);
            };
            match e.binary_op() {
                Some(
                    BinaryOp::Add
                    | BinaryOp::Subtract
                    | BinaryOp::Multiply
                    | BinaryOp::Divide
                    | BinaryOp::Mod
                    | BinaryOp::BinaryAnd
                    | BinaryOp::BinaryOr
                    | BinaryOp::BinaryXor
                    | BinaryOp::BinaryXnor,
                ) => {
                    let (lw, lm) = vmin(l);
                    let (rw, rm) = vmin(r);
                    (lw.max(rw), lm.max(rm))
                }
                Some(
                    BinaryOp::LogicalShiftLeft
                    | BinaryOp::LogicalShiftRight
                    | BinaryOp::ArithmeticShiftLeft
                    | BinaryOp::ArithmeticShiftRight
                    | BinaryOp::Power,
                ) => vmin(l),
                _ => (w, w),
            }
        }
        ExpressionKind::ConditionalOp => {
            let (Some(t), Some(f)) = (e.true_value(), e.false_value()) else {
                return (w, w);
            };
            let (tw, tm) = vmin(t);
            let (fw, fm) = vmin(f);
            (tw.max(fw), tm.max(fm))
        }
        ExpressionKind::Call if e.is_system_call() == Some(true) => {
            match e.call_subroutine_name() {
                Some(n) if UNSIZED_SYSFUNCS.contains(&n.as_str()) => (w, 1),
                _ => (w, w),
            }
        }
        _ => (w, w),
    }
}

/// V3Width.cpp:9475 `widthBad` for an operand `(w, min)` against a target of `target` bits.
fn width_bad((w, min): Vm, target: u64) -> bool {
    if w == target {
        return false;
    }
    if w == min {
        return true;
    }
    min > target
}

fn from_to(msg: &str) -> Option<(u64, u64)> {
    let nums: Vec<u64> = msg
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    (nums.len() >= 2).then(|| (nums[nums.len() - 2], nums[nums.len() - 1]))
}

/// INSIDETRUE is raised by `AstInsideRange::newAndFromInside` (V3AstNodes.cpp:1990), i.e. for
/// the `inside` operator only; slang also reports `[$:$]` in covergroup bins and `with` clauses.
/// Keep the diagnostic only when it lies within an `inside` expression.
fn filter_inside_true(cx: &mut Ctx<'_>, items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    if !items.iter().any(|d| d.code == diag::ValueRangeUnbounded) {
        return items;
    }
    let mut spans: Vec<(String, usize, usize)> = Vec::new();
    for_each_expr(cx, &mut |cx, e, _| {
        if e.kind() == ExpressionKind::Inside {
            let r = e.source_range();
            if let Some((file, _, _)) = cx.resolve(r.start) {
                spans.push((file, r.start.offset as usize, r.end.offset as usize));
            }
        }
    });
    items
        .into_iter()
        .filter(|d| {
            d.code != diag::ValueRangeUnbounded
                || spans
                    .iter()
                    .any(|(f, lo, hi)| *f == d.file && (*lo..=*hi).contains(&d.byte_offset))
        })
        .collect()
}

/// Drop the slang width diagnostics of `items` that Verilator would not report.
pub fn filter(cx: &mut Ctx<'_>, items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let items = filter_inside_true(cx, items);
    if !items.iter().any(|d| WIDTH_DIAGS.contains(&d.code)) {
        return items;
    }
    // (file, offset of the operand, from, to) -> verdict.
    let mut verdict: HashMap<(String, usize, u64, u64), bool> = HashMap::new();
    for_each_expr(cx, &mut |cx, e, _inst| {
        if e.kind() != ExpressionKind::Conversion || e.conversion_is_implicit() != Some(true) {
            return;
        }
        let (Some(op), Some(ty)) = (e.conversion_operand(), e.expr_type()) else {
            return;
        };
        let Some(opty) = op.expr_type() else { return };
        if !ty.is_integral() || !opty.is_integral() {
            return;
        }
        let range = unconverted(op).source_range();
        let Some((file, _, _)) = cx.resolve(range.start) else {
            return;
        };
        let bad = width_bad(vmin(op), ty.bit_width());
        let key = (
            file,
            range.start.offset as usize,
            opty.bit_width(),
            ty.bit_width(),
        );
        // Several conversions can share a key (the same expression seen from two instances):
        // keep it if any says bad.
        *verdict.entry(key).or_insert(false) |= bad;
    });
    items
        .into_iter()
        .filter(|d| {
            if !WIDTH_DIAGS.contains(&d.code) {
                return true;
            }
            let Some((from, to)) = from_to(&d.message) else {
                return true;
            };
            // Unknown to the walk (an expression kind it does not reach): keep slang's verdict.
            let key = (d.file.clone(), d.byte_offset, from, to);
            verdict.get(&key).copied().unwrap_or(true)
        })
        .collect()
}
