// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Expressions. slang has already chosen every operand's context type, so the builder only
//! has to turn each `Conversion` into the node Verilator's `V3Width` would have inserted
//! (`EXTEND`/`EXTENDS`, a widened `CONST`, or nothing), pick the signed operator variants
//! and give every node its final data type.

use carc_ast::{NodeId, NodeKind, VAccess, VNumRange};
use carc_number::Number;
use carc_util::FileLineId;
use sv_lang::{BinaryOp, Expression, Type, UnaryOp};
use sv_lang_kinds::ExpressionKind;

use super::Builder;

/// `bitlen(width - 1)`, at least 1: the bit count of a select's lsb operand.
fn sel_width(from_width: u32) -> u32 {
    let m = from_width.saturating_sub(1);
    (32 - m.leading_zeros()).max(1)
}

fn is_literal(e: Expression<'_>) -> bool {
    matches!(
        e.kind(),
        ExpressionKind::IntegerLiteral | ExpressionKind::UnbasedUnsizedIntegerLiteral
    )
}

impl<'a, 'd> Builder<'a, 'd> {
    /// `VARREF` of `var`.
    pub(crate) fn var_ref(&mut self, fl: FileLineId, var: NodeId, name: &str, lv: bool) -> NodeId {
        let r = self.ast.new_node(NodeKind::VarRef, fl);
        {
            let d = self.ast.var_ref_data_mut(r);
            d.varp = Some(var);
            d.name = name.to_string();
            d.access = if lv { VAccess::WRITE } else { VAccess::READ };
        }
        let dt = self.ast.dtype(var);
        self.ast.set_dtype(r, dt);
        r
    }

    fn mk(&mut self, kind: NodeKind, fl: FileLineId, dt: Option<NodeId>) -> NodeId {
        let n = self.ast.new_node(kind, fl);
        self.ast.set_dtype(n, dt);
        n
    }

    fn unary_node(&mut self, kind: NodeKind, fl: FileLineId, dt: NodeId, a: NodeId) -> NodeId {
        let n = self.mk(kind, fl, Some(dt));
        self.ast.add_op1p(n, a);
        n
    }

    fn binary_node(
        &mut self,
        kind: NodeKind,
        fl: FileLineId,
        dt: NodeId,
        a: NodeId,
        b: NodeId,
    ) -> NodeId {
        let n = self.mk(kind, fl, Some(dt));
        self.ast.add_op1p(n, a);
        self.ast.add_op2p(n, b);
        n
    }

    fn type_dtype(&mut self, fl: FileLineId, e: Expression<'d>) -> Option<NodeId> {
        let t = e.expr_type()?;
        self.dtype_of(fl, t)
    }

    /// Build `e`; `lv` marks an assignment target (the base of selects is then `[LV]`).
    pub(crate) fn expr(&mut self, e: Expression<'d>, lv: bool) -> Option<NodeId> {
        let fl = self.fl(e.source_range());
        match e.kind() {
            ExpressionKind::Conversion => self.conversion(e, fl, lv),
            ExpressionKind::IntegerLiteral | ExpressionKind::UnbasedUnsizedIntegerLiteral => {
                let cv = e.integer_literal_value().or_else(|| e.constant_value())?;
                let sv = cv.as_integer()?;
                let n = Self::svint_to_number(sv);
                Some(self.make_const(fl, n, sv.has_unknown(), sv.bit_width(), sv.is_signed()))
            }
            ExpressionKind::NamedValue => {
                let name = e.referenced_symbol()?.name().to_string();
                match self.vars.get(&name).copied() {
                    Some(v) => Some(self.var_ref(fl, v, &name, lv)),
                    None => {
                        self.unsupported(fl, &format!("reference to '{name}'"));
                        None
                    }
                }
            }
            ExpressionKind::UnaryOp => self.unary(e, fl),
            ExpressionKind::BinaryOp => self.binary(e, fl),
            ExpressionKind::ConditionalOp => {
                let ops = e.operands();
                if ops.len() != 3 {
                    self.unsupported(fl, "pattern or multi-condition ConditionalOp");
                    return None;
                }
                let dt = self.type_dtype(fl, e)?;
                let c = self.expr(ops[0], false)?;
                let t = self.expr(ops[1], false)?;
                let f = self.expr(ops[2], false)?;
                let n = self.mk(NodeKind::Cond, fl, Some(dt));
                self.ast.add_op1p(n, c);
                self.ast.add_op2p(n, t);
                self.ast.add_op3p(n, f);
                Some(n)
            }
            ExpressionKind::Concatenation => {
                let dt = self.type_dtype(fl, e)?;
                let cat = self.concat_parts(e, fl, lv)?;
                if e.operands().len() == 1 {
                    return Some(cat);
                }
                let one = {
                    let n = Number::from_u64(32, 1);
                    self.make_const(fl, n, false, 32, false)
                };
                Some(self.binary_node(NodeKind::Replicate, fl, dt, cat, one))
            }
            ExpressionKind::Replication => {
                let dt = self.type_dtype(fl, e)?;
                let inner = e.replication_concat()?;
                let count = e.replication_count()?;
                let cnt = {
                    let cv = count.constant_value()?;
                    let sv = cv.as_integer()?;
                    let n = Self::svint_to_number(sv);
                    self.make_const(fl, n, sv.has_unknown(), sv.bit_width(), sv.is_signed())
                };
                let body = self.concat_parts(inner, fl, lv)?;
                Some(self.binary_node(NodeKind::Replicate, fl, dt, body, cnt))
            }
            ExpressionKind::ElementSelect | ExpressionKind::RangeSelect => self.select(e, fl, lv),
            ExpressionKind::Call => self.call(e, fl, lv),
            k => {
                self.unsupported(fl, &format!("{k:?}"));
                None
            }
        }
    }

    /// The `CONCAT` chain of a concatenation (left nested); one element is itself.
    fn concat_parts(&mut self, e: Expression<'d>, fl: FileLineId, lv: bool) -> Option<NodeId> {
        let parts = e.operands();
        let four = e.expr_type()?.is_four_state();
        let mut acc: Option<(NodeId, u32)> = None;
        for p in parts {
            let w = p.expr_type()?.bit_width() as u32;
            let n = self.expr(p, lv)?;
            acc = Some(match acc {
                None => (n, w),
                Some((l, lw)) => {
                    let dt = self.basic_dtype(fl, four, lw + w, false);
                    (self.binary_node(NodeKind::Concat, fl, dt, l, n), lw + w)
                }
            });
        }
        if acc.is_none() {
            self.unsupported(fl, "empty concatenation");
        }
        acc.map(|(n, _)| n)
    }

    /// `Conversion`: collapse a chain to its outermost target and innermost source, then
    /// insert the extension Verilator would.
    fn conversion(&mut self, e: Expression<'d>, fl: FileLineId, lv: bool) -> Option<NodeId> {
        let target: Type<'d> = e.expr_type()?;
        let mut inner = e;
        while inner.kind() == ExpressionKind::Conversion {
            if matches!(inner.conversion_kind(), Some(2) | Some(4)) {
                self.unsupported(fl, "streaming or bitstream conversion");
                return None;
            }
            inner = inner.operands().into_iter().next()?;
        }
        let src = inner.expr_type()?;
        if !target.is_integral() || !src.is_integral() {
            self.unsupported(fl, "non-integral conversion");
            return None;
        }
        let (tw, ts) = (target.bit_width() as u32, target.is_signed());
        let sw = src.bit_width() as u32;
        let child = self.expr(inner, lv)?;
        if tw <= sw {
            return Some(child);
        }
        if is_literal(inner) {
            let cv = inner
                .integer_literal_value()
                .or_else(|| inner.constant_value())?;
            let sv = cv.as_integer()?;
            self.ast.delete_tree(child);
            let n = Self::svint_to_number_width(sv, tw, false);
            return Some(self.make_const(fl, n, sv.has_unknown(), tw, ts));
        }
        let kind = if src.is_signed() {
            NodeKind::ExtendS
        } else {
            NodeKind::Extend
        };
        let dt = self.basic_dtype(fl, target.is_four_state(), tw, ts);
        Some(self.unary_node(kind, fl, dt, child))
    }

    fn unary(&mut self, e: Expression<'d>, fl: FileLineId) -> Option<NodeId> {
        let dt = self.type_dtype(fl, e)?;
        let op = e.unary_op()?;
        let arg = *e.operands().first()?;
        let (kind, negate) = match op {
            UnaryOp::Plus => return self.expr(arg, false),
            UnaryOp::Minus => (NodeKind::Negate, false),
            UnaryOp::BitwiseNot => (NodeKind::Not, false),
            UnaryOp::LogicalNot => (NodeKind::LogNot, false),
            UnaryOp::BitwiseAnd => (NodeKind::RedAnd, false),
            UnaryOp::BitwiseOr => (NodeKind::RedOr, false),
            UnaryOp::BitwiseXor => (NodeKind::RedXor, false),
            UnaryOp::BitwiseNand => (NodeKind::RedAnd, true),
            UnaryOp::BitwiseNor => (NodeKind::RedOr, true),
            UnaryOp::BitwiseXnor => (NodeKind::RedXor, true),
            other => {
                self.unsupported(fl, &format!("unary operator {other:?}"));
                return None;
            }
        };
        let a = self.expr(arg, false)?;
        let n = self.unary_node(kind, fl, dt, a);
        Some(if negate {
            self.unary_node(NodeKind::Not, fl, dt, n)
        } else {
            n
        })
    }

    fn binary(&mut self, e: Expression<'d>, fl: FileLineId) -> Option<NodeId> {
        let dt = self.type_dtype(fl, e)?;
        let op = e.binary_op()?;
        let ops = e.operands();
        let (l, r) = (*ops.first()?, *ops.get(1)?);
        let lt = l.expr_type()?;
        let rt = r.expr_type()?;
        let both = lt.is_signed() && rt.is_signed();
        let res_signed = e.expr_type()?.is_signed();
        let mut negate = false;
        let kind = match op {
            BinaryOp::Add => NodeKind::Add,
            BinaryOp::Subtract => NodeKind::Sub,
            BinaryOp::Multiply if res_signed => NodeKind::MulS,
            BinaryOp::Multiply => NodeKind::Mul,
            BinaryOp::Divide if res_signed => NodeKind::DivS,
            BinaryOp::Divide => NodeKind::Div,
            BinaryOp::Mod if res_signed => NodeKind::ModDivS,
            BinaryOp::Mod => NodeKind::ModDiv,
            BinaryOp::BinaryAnd => NodeKind::And,
            BinaryOp::BinaryOr => NodeKind::Or,
            BinaryOp::BinaryXor => NodeKind::Xor,
            BinaryOp::BinaryXnor => {
                negate = true;
                NodeKind::Xor
            }
            BinaryOp::Equality => NodeKind::Eq,
            BinaryOp::Inequality => NodeKind::Neq,
            BinaryOp::CaseEquality => NodeKind::EqCase,
            BinaryOp::CaseInequality => NodeKind::NeqCase,
            BinaryOp::WildcardEquality => NodeKind::EqWild,
            BinaryOp::WildcardInequality => NodeKind::NeqWild,
            BinaryOp::GreaterThan if both => NodeKind::GtS,
            BinaryOp::GreaterThan => NodeKind::Gt,
            BinaryOp::GreaterThanEqual if both => NodeKind::GteS,
            BinaryOp::GreaterThanEqual => NodeKind::Gte,
            BinaryOp::LessThan if both => NodeKind::LtS,
            BinaryOp::LessThan => NodeKind::Lt,
            BinaryOp::LessThanEqual if both => NodeKind::LteS,
            BinaryOp::LessThanEqual => NodeKind::Lte,
            BinaryOp::LogicalAnd => NodeKind::LogAnd,
            BinaryOp::LogicalOr => NodeKind::LogOr,
            BinaryOp::LogicalImplication => NodeKind::LogIf,
            BinaryOp::LogicalEquivalence => NodeKind::LogEq,
            BinaryOp::LogicalShiftLeft | BinaryOp::ArithmeticShiftLeft => NodeKind::ShiftL,
            BinaryOp::LogicalShiftRight => NodeKind::ShiftR,
            BinaryOp::ArithmeticShiftRight if lt.is_signed() => NodeKind::ShiftRS,
            BinaryOp::ArithmeticShiftRight => NodeKind::ShiftR,
            BinaryOp::Power => match (lt.is_signed(), rt.is_signed()) {
                (true, true) => NodeKind::PowSS,
                (true, false) => NodeKind::PowSU,
                (false, true) => NodeKind::PowUS,
                (false, false) => NodeKind::Pow,
            },
        };
        let a = self.expr(l, false)?;
        let b = self.expr(r, false)?;
        let n = self.binary_node(kind, fl, dt, a, b);
        Some(if negate {
            self.unary_node(NodeKind::Not, fl, dt, n)
        } else {
            n
        })
    }

    /// `(hi, lo)` of the packed range a select indexes, and whether it is descending.
    fn packed_bounds(ty: Type<'d>) -> (i32, i32, bool) {
        if ty.is_packed_array() {
            let r = ty.packed_array_range();
            (r.left.max(r.right), r.left.min(r.right), r.left >= r.right)
        } else {
            (ty.bit_width() as i32 - 1, 0, true)
        }
    }

    fn select(&mut self, e: Expression<'d>, fl: FileLineId, lv: bool) -> Option<NodeId> {
        let ops = e.operands();
        let base = *ops.first()?;
        let bt = base.expr_type()?.canonical();
        let is_elem = e.kind() == ExpressionKind::ElementSelect;
        if is_elem && bt.is_unpacked_array() {
            let dt = self.type_dtype(fl, e)?;
            let b = self.expr(base, lv)?;
            let i = self.expr(*ops.get(1)?, false)?;
            return Some(self.binary_node(NodeKind::ArraySel, fl, dt, b, i));
        }
        if !bt.is_integral() {
            self.unsupported(fl, "select of a non-integral value");
            return None;
        }
        let (hi, lo, desc) = Self::packed_bounds(bt);
        if !desc {
            self.unsupported(fl, "select of an ascending packed range");
            return None;
        }
        let from_w = bt.bit_width() as u32;
        let selw = sel_width(from_w);
        let ew = e.expr_type()?.bit_width() as u32;
        let dt = self.type_dtype(fl, e)?;
        // Flatten multi-dimensional packed selects onto the whole vector.
        let (hi, lo, scale) = if ew > 1 && is_elem {
            (from_w as i32 - 1, 0, ew as i32)
        } else {
            (hi, lo, 1)
        };
        let base_node = self.expr(base, lv)?;
        let lsb = if is_elem {
            let sel = *ops.get(1)?;
            if is_literal(sel) {
                let v = sel.constant_value()?.as_integer()?.as_i64()?;
                let rel = (v - i64::from(if scale > 1 { 0 } else { lo })) * i64::from(scale);
                let n = Number::from_u64(selw as i32, rel as u64);
                self.make_const(fl, n, false, selw, true)
            } else if scale > 1 {
                self.unsupported(fl, "variable select of a multi-dimensional packed array");
                return None;
            } else {
                self.dynamic_lsb(fl, sel, lo, selw)?
            }
        } else {
            if e.range_selection_kind() != Some(0) {
                self.unsupported(fl, "indexed part select");
                return None;
            }
            let l = ops.get(1)?.constant_value()?.as_integer()?.as_i64()?;
            let r = ops.get(2)?.constant_value()?.as_integer()?.as_i64()?;
            let rel = l.min(r) - i64::from(lo);
            let n = Number::from_u64(selw as i32, rel as u64);
            self.make_const(fl, n, false, selw, true)
        };
        let sel = self.binary_node(NodeKind::Sel, fl, dt, base_node, lsb);
        let d = self.ast.sel_data_mut(sel);
        d.width_const = ew as i32;
        d.decl_range = VNumRange::with_hi_lo(hi, lo, false);
        Some(sel)
    }

    /// A non-literal lsb: the expression itself when it already has `selw` bits, else
    /// truncated through an inner `SEL(expr, 0)` (or extended).
    fn dynamic_lsb(
        &mut self,
        fl: FileLineId,
        sel: Expression<'d>,
        lo: i32,
        selw: u32,
    ) -> Option<NodeId> {
        let mut inner = self.expr(sel, false)?;
        let idt = self.ast.dtype(inner)?;
        let iw = self.dtype_width(idt) as u32;
        if lo != 0 {
            let n = Number::from_u64(iw as i32, lo as u32 as u64);
            let c = self.make_const(fl, n, false, iw, false);
            inner = self.binary_node(NodeKind::Sub, fl, idt, inner, c);
        }
        if iw == selw {
            return Some(inner);
        }
        if iw < selw {
            let dt = self.basic_dtype(fl, false, selw, false);
            return Some(self.unary_node(NodeKind::Extend, fl, dt, inner));
        }
        let dt = self.basic_dtype(fl, false, selw, true);
        let zero = {
            let n = Number::from_u64(32, 0);
            self.make_const(fl, n, false, 32, false)
        };
        let s = self.binary_node(NodeKind::Sel, fl, dt, inner, zero);
        self.ast.sel_data_mut(s).width_const = selw as i32;
        Some(s)
    }

    fn call(&mut self, e: Expression<'d>, fl: FileLineId, lv: bool) -> Option<NodeId> {
        let name = e.call_subroutine_name().unwrap_or_default();
        match name.as_str() {
            "$signed" | "$unsigned" => {
                let dt = self.type_dtype(fl, e)?;
                let arg = *e.operands().first()?;
                let n = self.expr(arg, lv)?;
                self.ast.set_dtype(n, Some(dt));
                Some(n)
            }
            _ => {
                self.unsupported(fl, &format!("call to '{name}'"));
                None
            }
        }
    }
}
