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

use carc_util::Code;
use sv_lang::kinds::SyntaxKind;
use sv_lang::kinds::{DiagCode, ExpressionKind, SymbolKind, diag};
use sv_lang::{BinaryOp, Bit, Diagnostic, Expression, Symbol, UnaryOp};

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
const UNSIZED_SYSFUNCS: [&str; 15] = [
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
    "$c",
    "$c8",
    "$c16",
    "$c32",
    "$c64",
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

/// Parameters declared without a type: to Verilator an unsized constant (V3Param substitutes an
/// `AstConst` of the value's own `widthMin`), unlike `parameter int P` or `parameter [7:0] P`.
pub(crate) struct Typeless<'a>(Vec<Symbol<'a>>);

pub(crate) fn vmin<'a>(e: Expression<'a>, tl: &Typeless<'a>) -> Vm {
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
            {
                if s.parameter_is_from_genvar() {
                    return (w, sig_bits(e).unwrap_or(w).min(w));
                }
                if tl.0.contains(&s) {
                    // The constant keeps the sizedness of the value it was given: `parameter
                    // P = 8'h1F` is a sized byte, `parameter P = 5` an unsized 5.
                    return match s.initializer() {
                        Some(init) => {
                            let (iw, im) = vmin(init, tl);
                            (w.max(iw), im.min(w))
                        }
                        None => (w, sig_bits(e).unwrap_or(w).min(w)),
                    };
                }
            }
            (w, w)
        }
        ExpressionKind::UnaryOp => match e.unary_op() {
            Some(UnaryOp::Plus | UnaryOp::Minus | UnaryOp::BitwiseNot) => {
                e.operand().map_or((w, w), |o| {
                    let (ow, om) = vmin(o, tl);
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
                    let (lw, lm) = vmin(l, tl);
                    let (rw, rm) = vmin(r, tl);
                    (lw.max(rw), lm.max(rm))
                }
                Some(
                    BinaryOp::LogicalShiftLeft
                    | BinaryOp::LogicalShiftRight
                    | BinaryOp::ArithmeticShiftLeft
                    | BinaryOp::ArithmeticShiftRight
                    | BinaryOp::Power,
                ) => vmin(l, tl),
                _ => (w, w),
            }
        }
        ExpressionKind::ConditionalOp => {
            let (Some(t), Some(f)) = (e.true_value(), e.false_value()) else {
                return (w, w);
            };
            let (tw, tm) = vmin(t, tl);
            let (fw, fm) = vmin(f, tl);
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

/// The syntax trees and the diagnostics spell one file differently (relative, `./`, absolute).
fn same_file(a: &str, b: &str) -> bool {
    let name = |f: &str| {
        std::path::Path::new(f)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    };
    name(a) == name(b)
}

fn from_to(msg: &str) -> Option<(u64, u64)> {
    let nums: Vec<u64> = msg
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty())
        .filter_map(|s| s.parse().ok())
        .collect();
    (nums.len() >= 2).then(|| (nums[nums.len() - 2], nums[nums.len() - 1]))
}

/// Every parameter of the design whose declaration names no type at all.
pub(crate) fn typeless_params<'a>(cx: &mut Ctx<'a>) -> Typeless<'a> {
    let trees = cx.design.syntax_trees();
    let mut out = Vec::new();
    // Every symbol, so that `$unit` and package parameters count too.
    cx.design.root().visit(|m| {
        if m.kind() == SymbolKind::Parameter {
            let typeless = trees.iter().any(|t| {
                m.declared_type_syntax(t).is_some_and(|n| {
                    n.kind() == SyntaxKind::ImplicitType && n.byte_range().is_empty()
                })
            });
            if typeless {
                out.push(m);
            }
        }
        sv_lang::Walk::Continue
    });
    Typeless(out)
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

/// One implicit integral conversion seen in the elaborated tree.
struct Conv {
    file: String,
    off: usize,
    line: usize,
    col: usize,
    len: usize,
    from: u64,
    to: u64,
    bad: bool,
    /// The operand is a constant of a sized type: slang is silent when the value fits, Verilator
    /// is not (V3Width.cpp:10251: only `widthBad` decides).
    sized_const: bool,
    /// The conversion is the right-hand side of an assignment or an initializer.
    assign_rhs: bool,
}

fn conv_of<'a>(
    cx: &mut Ctx<'a>,
    tl: &Typeless<'a>,
    e: Expression<'a>,
    assign_rhs: bool,
) -> Option<Conv> {
    if e.kind() != ExpressionKind::Conversion || e.conversion_is_implicit() != Some(true) {
        return None;
    }
    let (op, ty) = (e.conversion_operand()?, e.expr_type()?);
    let opty = op.expr_type()?;
    if !ty.is_integral() || !opty.is_integral() {
        return None;
    }
    let bare = unconverted(op);
    let range = bare.source_range();
    let (file, line, col) = cx.resolve(range.start)?;
    let vm = vmin(op, tl);
    let sized_const = vm.0 == vm.1
        && bare.constant_value().is_some()
        && !matches!(
            bare.kind(),
            ExpressionKind::StringLiteral | ExpressionKind::UnbasedUnsizedIntegerLiteral
        );
    let len = (range.end.offset.saturating_sub(range.start.offset)) as usize;
    Some(Conv {
        file,
        off: range.start.offset as usize,
        line,
        col,
        len: len.max(1),
        from: opty.bit_width(),
        to: ty.bit_width(),
        bad: width_bad(vm, ty.bit_width()),
        sized_const,
        assign_rhs,
    })
}

/// Drop the slang width diagnostics of `items` that Verilator would not report, and add the ones
/// it does report that slang skips: a sized constant whose value fits the narrower target
/// (`c <= 32'd3`) or fills the wider one is still a width mismatch to Verilator.
pub fn filter(cx: &mut Ctx<'_>, items: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut items = filter_inside_true(cx, items);
    let tl = typeless_params(cx);
    // Output/inout argument write-backs: Verilator builds these assignments itself and never
    // warns REALCVT on them (t_func_real_output).
    let mut writebacks: Vec<(String, usize, usize)> = Vec::new();
    // Covergroups: Verilator turns them into classes after its width pass and never reports
    // width mismatches inside (t_covergroup_with, t_covergroup_sized_bins).
    let mut covergroups: Vec<(String, usize, usize)> = Vec::new();
    {
        let mut syms = Vec::new();
        cx.design.root().visit(|m| {
            if m.kind() == SymbolKind::CovergroupType {
                syms.push(m);
            }
            sv_lang::Walk::Continue
        });
        for m in syms {
            if let Some(span) = cx.syntax_span(m) {
                covergroups.push(span);
            }
        }
    }
    let mut convs: Vec<Conv> = Vec::new();
    let mut rhs: Vec<(String, usize)> = Vec::new();
    for_each_expr(cx, &mut |cx, e, _inst| {
        if e.kind() == ExpressionKind::Assignment && e.is_lvalue_arg() == Some(true) {
            let r = e.source_range();
            if let Some((file, _, _)) = cx.resolve(r.start) {
                writebacks.push((file, r.start.offset as usize, r.end.offset as usize));
            }
        }
        if e.kind() == ExpressionKind::Assignment
            && let Some(r) = e.right()
            && r.kind() == ExpressionKind::Conversion
            && let Some(op) = r.conversion_operand()
            && let Some((file, _, _)) = cx.resolve(unconverted(op).source_range().start)
        {
            rhs.push((file, unconverted(op).source_range().start.offset as usize));
        }
        if let Some(c) = conv_of(cx, &tl, e, false) {
            convs.push(c);
        }
    });
    // Initializers (`logic [3:0] c = 32'd3;`) are roots of their own.
    for r in crate::exprs::roots(cx) {
        if let Some(e) = r.node.as_expression()
            && e.kind() == ExpressionKind::Conversion
            && let Some(op) = e.conversion_operand()
            && let Some((file, _, _)) = cx.resolve(unconverted(op).source_range().start)
        {
            rhs.push((file, unconverted(op).source_range().start.offset as usize));
        }
    }
    let rhs: std::collections::HashSet<(&str, usize)> =
        rhs.iter().map(|(f, o)| (f.as_str(), *o)).collect();
    for c in &mut convs {
        c.assign_rhs = rhs.contains(&(c.file.as_str(), c.off));
    }
    // (file, offset of the operand, from, to) -> verdict.
    let mut verdict: HashMap<(String, usize, u64, u64), bool> = HashMap::new();
    for c in &convs {
        // Several conversions can share a key (the same expression seen from two instances):
        // keep it if any says bad.
        *verdict
            .entry((c.file.clone(), c.off, c.from, c.to))
            .or_insert(false) |= c.bad;
    }
    let reported: std::collections::HashSet<(String, usize, u64, u64)> = items
        .iter()
        .filter(|d| WIDTH_DIAGS.contains(&d.code))
        .filter_map(|d| from_to(&d.message).map(|(f, t)| (d.file.clone(), d.byte_offset, f, t)))
        .collect();
    // A constant whose value changes is already reported by slang (`ConstantConversion`,
    // reworded to Verilator's WIDTH text in carc-front) at the assignment, not at the operand:
    // one WIDTH warning per assignment, as in Verilator.
    let value_changed: std::collections::HashSet<(String, usize)> = items
        .iter()
        .filter(|d| d.code == diag::ConstantConversion)
        .map(|d| (d.file.clone(), d.line))
        .collect();
    items.retain(|d| {
        if (WIDTH_DIAGS.contains(&d.code) || d.code == diag::FloatIntConv)
            && covergroups
                .iter()
                .any(|(f, lo, hi)| same_file(f, &d.file) && (*lo..*hi).contains(&d.byte_offset))
        {
            return false;
        }
        if d.code == diag::FloatIntConv {
            return !writebacks
                .iter()
                .any(|(f, lo, hi)| *f == d.file && (*lo..=*hi).contains(&d.byte_offset));
        }
        if !WIDTH_DIAGS.contains(&d.code) {
            return true;
        }
        let Some((from, to)) = from_to(&d.message) else {
            return true;
        };
        // Unknown to the walk (an expression kind it does not reach): keep slang's verdict.
        let key = (d.file.clone(), d.byte_offset, from, to);
        verdict.get(&key).copied().unwrap_or(true)
    });
    let mut added: std::collections::HashSet<(String, usize)> = std::collections::HashSet::new();
    for c in convs {
        if !(c.bad && c.sized_const && c.assign_rhs && c.from != c.to) {
            continue;
        }
        if reported.contains(&(c.file.clone(), c.off, c.from, c.to))
            || value_changed.contains(&(c.file.clone(), c.line))
            || !added.insert((c.file.clone(), c.off))
        {
            continue;
        }
        let (code, verb) = if c.from > c.to {
            (Code::WIDTHTRUNC, "truncates")
        } else {
            (Code::WIDTHEXPAND, "expands")
        };
        // `Diagnostic` cannot be built outside sv-lang, so the extra warnings are emitted
        // directly (after the routed ones: their relative order is not preserved).
        cx.phase = crate::ctx::PH_WIDTHCOMMIT;
        cx.group = 0;
        cx.warn(
            code,
            &c.file,
            c.line,
            c.col,
            c.len,
            None,
            &format!(
                "implicit conversion {verb} from {} to {} bits",
                c.from, c.to
            ),
            &[],
        );
    }
    cx.flush();
    items
}
