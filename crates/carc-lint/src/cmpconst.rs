// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! CMPCONST and UNSIGNED: a relational compare whose result is fixed by the constant side.
//!
//! Verilator folds these in V3Const.cpp:4450-4457 and warns just before replacing them
//! (`replaceNumSigned` :1993, `replaceNumLimited` :2001). Both are unsigned compares (`AstLt`,
//! never `AstLtS`), so a pair with a signed operand on both sides is never reported:
//!
//! * UNSIGNED: `x < 0`, `x >= 0`, `0 > x`, `0 <= x` (the zero's width does not matter), unless
//!   both operands are constant;
//! * CMPCONST: `x > ONES`, `x <= ONES`, `ONES < x`, `ONES >= x`, where ONES is a constant of
//!   all ones whose width equals the common width of the compare (V3Const's
//!   `$lhsp->width()==$rhsp->width()`), i.e. the other operand is no wider.
//!
//! slang has four of its own warnings for such compares (out of range, limit, self, bitwise);
//! they fire on shapes Verilator never reports (`x != x`, `x >= 334` with an 8-bit `x`), so they
//! are dropped and this module decides instead.

use carc_util::Code;
use sv_lang::kinds::ExpressionKind;
use sv_lang::{BinaryOp, Bit, Expression};

use crate::ctx::{Ctx, PH_CONST};
use crate::exprs::{for_each_expr, unconverted};

/// `(is all ones, is zero, width)` of a constant operand.
fn const_class(e: Expression<'_>) -> Option<(bool, bool, u64)> {
    let cv = e.constant_value()?;
    let v = cv.as_integer()?;
    let bits = v.bits();
    if bits.iter().any(|b| b.is_unknown()) {
        return None;
    }
    let ones = bits.iter().all(|b| *b == Bit::One);
    let zero = bits.iter().all(|b| *b == Bit::Zero);
    Some((ones, zero, e.expr_type()?.bit_width()))
}

fn is_compare_const(e: Expression<'_>) -> bool {
    e.kind() == ExpressionKind::IntegerLiteral
        || e.kind() == ExpressionKind::UnbasedUnsizedIntegerLiteral
        || e.constant_value().is_some()
}

pub fn run(cx: &mut Ctx<'_>) {
    for_each_expr(cx, &mut |cx, e, inst| {
        if e.kind() != ExpressionKind::BinaryOp {
            return;
        }
        let Some(op) = e.binary_op() else { return };
        if !matches!(
            op,
            BinaryOp::LessThan
                | BinaryOp::LessThanEqual
                | BinaryOp::GreaterThan
                | BinaryOp::GreaterThanEqual
        ) {
            return;
        }
        let (Some(l0), Some(r0)) = (e.left(), e.right()) else {
            return;
        };
        let (l, r) = (unconverted(l0), unconverted(r0));
        let (Some(lt), Some(rt)) = (l.expr_type(), r.expr_type()) else {
            return;
        };
        if !lt.is_integral() || !rt.is_integral() || (lt.is_signed() && rt.is_signed()) {
            return;
        }
        let (lc, rc) = (
            is_compare_const(l).then(|| const_class(l)).flatten(),
            is_compare_const(r).then(|| const_class(r)).flatten(),
        );
        // Both constant: folded before any warning.
        if lc.is_some() && rc.is_some() {
            return;
        }
        // Normalise to `var <op> const` (the compare as if the constant were on the right).
        let (cls, var_w, op) = match (lc, rc) {
            (None, Some(c)) => (c, lt.bit_width(), op),
            (Some(c), None) => {
                let flipped = match op {
                    BinaryOp::LessThan => BinaryOp::GreaterThan,
                    BinaryOp::LessThanEqual => BinaryOp::GreaterThanEqual,
                    BinaryOp::GreaterThan => BinaryOp::LessThan,
                    _ => BinaryOp::LessThanEqual,
                };
                (c, rt.bit_width(), flipped)
            }
            _ => return,
        };
        let (ones, zero, cw) = cls;
        // `var <op> const` forms that are constant.
        let unsigned_cmp = zero && matches!(op, BinaryOp::LessThan | BinaryOp::GreaterThanEqual);
        let limited =
            ones && cw >= var_w && matches!(op, BinaryOp::GreaterThan | BinaryOp::LessThanEqual);
        if !unsigned_cmp && !limited {
            return;
        }
        let Some(loc) = operator_loc(cx, e, l0, r0, op_text(e, l0, r0)) else {
            return;
        };
        cx.phase = PH_CONST;
        cx.group = 0;
        let (code, msg) = if unsigned_cmp {
            (
                Code::UNSIGNED,
                "Comparison is constant due to unsigned arithmetic",
            )
        } else {
            (
                Code::CMPCONST,
                "Comparison is constant due to limited range",
            )
        };
        cx.warn(
            code,
            &loc.file.clone(),
            loc.line,
            loc.col,
            loc.len,
            Some(inst),
            msg,
            &[],
        );
    });
}

/// The operator spelling of the compare `e`.
fn op_text(e: Expression<'_>, _l: Expression<'_>, _r: Expression<'_>) -> &'static str {
    match e.binary_op() {
        Some(BinaryOp::LessThan) => "<",
        Some(BinaryOp::LessThanEqual) => "<=",
        Some(BinaryOp::GreaterThan) => ">",
        _ => ">=",
    }
}

/// Where the operator token sits, between the end of the left operand and the start of the right.
fn operator_loc(
    cx: &mut Ctx<'_>,
    _e: Expression<'_>,
    l: Expression<'_>,
    r: Expression<'_>,
    op: &str,
) -> Option<crate::ctx::Loc> {
    let ls = l.source_range();
    let (file, _, _) = cx.resolve(ls.start)?;
    let src = cx.source(&file)?;
    let from = ls.end.offset as usize;
    let to = (r.source_range().start.offset as usize).min(src.len());
    if from > to {
        return None;
    }
    let between = &src[from..to];
    let at = from + between.find(op)?;
    let (line, col) = cx.line_col_of(&file, &src, at);
    Some(crate::ctx::Loc {
        file,
        line,
        col,
        len: op.len(),
    })
}
