// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Self-determined width and minimum width of an expression (IEEE 1800-2023 11.6.1,
//! bottom-up), the quantity Verilator calls `width()` / `widthMin()` before context
//! propagation. slang only exposes the *propagated* type of each node, so the self-determined
//! shape is recomputed here, looking through `Conversion(Propagated)` wrappers (those are the
//! context-extension leaves slang inserted after the fact).

use sv_lang::{BinaryOp, Expression, UnaryOp};
use sv_lang_kinds::ExpressionKind;

/// Width, minimum width and signedness of an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    /// Self-determined width in bits.
    pub width: u32,
    /// Fewest bits that hold every value (`widthMin`); `<= width`.
    pub min: u32,
    /// Whether the expression is signed.
    pub signed: bool,
}

impl Shape {
    /// A shape whose minimum equals its width.
    pub fn exact(width: u32, signed: bool) -> Shape {
        Shape {
            width,
            min: width,
            signed,
        }
    }
}

/// Operands of `+ - * / % & | ^ ~^`: widths are the larger, signed only if both are.
pub fn combine_arith(a: Shape, b: Shape) -> Shape {
    Shape {
        width: a.width.max(b.width),
        min: a.min.max(b.min),
        signed: a.signed && b.signed,
    }
}

/// `?:`: the larger branch, signed only if both branches are.
pub fn combine_cond(t: Shape, f: Shape) -> Shape {
    combine_arith(t, f)
}

/// `{a, b, ...}`: widths add, result is unsigned.
pub fn concat(parts: &[Shape]) -> Shape {
    let width = parts.iter().map(|p| p.width).sum();
    let min = parts.iter().map(|p| p.min).sum();
    Shape {
        width,
        min,
        signed: false,
    }
}

/// `{n{x}}`: `n` copies of `x`, unsigned.
pub fn replicate(count: u32, x: Shape) -> Shape {
    Shape {
        width: count.saturating_mul(x.width),
        min: count.saturating_mul(x.min),
        signed: false,
    }
}

/// Comparisons, logical operators and reductions: one unsigned bit.
pub fn one_bit() -> Shape {
    Shape::exact(1, false)
}

/// Strip `Conversion(Propagated)` (the context-extension leaves slang adds).
pub fn strip_propagated<'d>(mut e: Expression<'d>) -> Expression<'d> {
    while e.kind() == ExpressionKind::Conversion && e.conversion_kind() == Some(1) {
        match e.operands().into_iter().next() {
            Some(inner) => e = inner,
            None => break,
        }
    }
    e
}

/// The self-determined shape of `e`.
pub fn self_determined(e: Expression<'_>) -> Shape {
    let e = strip_propagated(e);
    let ty = e.expr_type();
    let (tw, ts) = ty
        .map(|t| (t.bit_width() as u32, t.is_signed()))
        .unwrap_or((1, false));
    let ops = e.operands();
    match e.kind() {
        ExpressionKind::IntegerLiteral => {
            let v = e.integer_literal_value();
            let w = v
                .as_ref()
                .and_then(|c| c.as_integer().map(|i| (i.bit_width(), i.active_bits())));
            match w {
                // An unsized decimal literal is 32 bits wide but needs only its active bits.
                Some((32, active)) if ts => Shape {
                    width: 32,
                    min: active.max(1),
                    signed: true,
                },
                _ => Shape::exact(tw, ts),
            }
        }
        ExpressionKind::BinaryOp => {
            let (l, r) = match (ops.first(), ops.get(1)) {
                (Some(l), Some(r)) => (self_determined(*l), self_determined(*r)),
                _ => return Shape::exact(tw, ts),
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
                ) => combine_arith(l, r),
                Some(
                    BinaryOp::LogicalShiftLeft
                    | BinaryOp::LogicalShiftRight
                    | BinaryOp::ArithmeticShiftLeft
                    | BinaryOp::ArithmeticShiftRight
                    | BinaryOp::Power,
                ) => l,
                _ => one_bit(),
            }
        }
        ExpressionKind::UnaryOp => match (e.unary_op(), ops.first()) {
            (Some(UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitwiseNot), Some(o)) => {
                self_determined(*o)
            }
            _ => one_bit(),
        },
        ExpressionKind::ConditionalOp => match (ops.get(1), ops.get(2)) {
            (Some(t), Some(f)) => combine_cond(self_determined(*t), self_determined(*f)),
            _ => Shape::exact(tw, ts),
        },
        ExpressionKind::Concatenation => {
            let parts: Vec<Shape> = ops.iter().map(|o| self_determined(*o)).collect();
            concat(&parts)
        }
        ExpressionKind::Replication => match e.replication_concat() {
            Some(c) => {
                let inner = self_determined(c);
                let count = tw.checked_div(inner.width).unwrap_or(0);
                replicate(count, inner)
            }
            None => Shape::exact(tw, false),
        },
        _ => Shape::exact(tw, ts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(w: u32, signed: bool) -> Shape {
        Shape::exact(w, signed)
    }

    #[test]
    fn arithmetic_takes_the_wider_operand_and_needs_both_signed() {
        let r = combine_arith(s(4, true), s(8, true));
        assert_eq!((r.width, r.signed), (8, true));
        let r = combine_arith(s(4, true), s(8, false));
        assert_eq!((r.width, r.signed), (8, false));
    }

    #[test]
    fn minimum_width_tracks_the_larger_minimum() {
        let a = Shape {
            width: 32,
            min: 1,
            signed: true,
        };
        let r = combine_arith(a, s(4, true));
        assert_eq!((r.width, r.min), (32, 4));
    }

    #[test]
    fn concat_adds_and_is_unsigned() {
        let r = concat(&[s(1, false), s(4, true), s(3, false)]);
        assert_eq!((r.width, r.signed), (8, false));
    }

    #[test]
    fn replicate_multiplies() {
        let r = replicate(3, s(4, true));
        assert_eq!((r.width, r.min, r.signed), (12, 12, false));
    }
}
