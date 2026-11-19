// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Expression objects of the VPI object model (`--vpi`, IEEE 1800-2023 37.58 and 37.59): constants,
//! operations (`vpiOperation` with `vpiOpType` and the `vpiOperand` iteration), references to
//! variables and nets, bit and part selects, and calls, built from slang's elaborated expression tree.
//! The same builder serves the right side of a continuous assignment (37.47) and the boolean leaves
//! and operands of property and sequence expressions (`vpiassert.rs`, 37.50-37.56).
//!
//! The objects live in a local table whose index 0 is a "patch" object: its relations are merged
//! into an object that already exists in `Design::vpi` (an assertion, a continuous assignment),
//! and every other index is rebased when the table is merged ([`Frag::merge`]).
use super::{SSym, YK, scope_key};
use carc_ir::VpiObj;
use sv_lang::{BinaryOp, Expression, UnaryOp};
use sv_lang_kinds::ExpressionKind as EK;

// sv_vpi_user.h (Annex M).
pub(crate) const VPI_CONSTANT: i32 = 7;
pub(crate) const VPI_OPERATION: i32 = 39;
pub(crate) const VPI_BIT_SELECT: i32 = 106;
pub(crate) const VPI_PART_SELECT: i32 = 42;
pub(crate) const VPI_INDEXED_PART_SELECT: i32 = 130;
pub(crate) const VPI_FUNC_CALL: i32 = 19;
pub(crate) const VPI_SYS_FUNC_CALL: i32 = 56;
pub(crate) const VPI_SYS_TASK_CALL: i32 = 57;
pub(crate) const VPI_ASSIGNMENT: i32 = 3;
pub(crate) const VPI_REG: i32 = 48;
pub(crate) const VPI_OP_TYPE: i32 = 39;
pub(crate) const VPI_CONST_TYPE: i32 = 40;
pub(crate) const VPI_DEC_CONST: i32 = 1;
pub(crate) const VPI_REAL_CONST: i32 = 2;
pub(crate) const VPI_STRING_CONST: i32 = 6;
pub(crate) const VPI_OPERAND: i32 = 97;
pub(crate) const VPI_ARGUMENT: i32 = 89;
pub(crate) const VPI_PARENT: i32 = 81;
pub(crate) const VPI_INDEX: i32 = 78;
pub(crate) const VPI_LEFT_RANGE: i32 = 79;
pub(crate) const VPI_RIGHT_RANGE: i32 = 83;
pub(crate) const VPI_SIZE: i32 = 4;
pub(crate) const VPI_RHS_REL: i32 = 82;
pub(crate) const VPI_LHS_REL: i32 = 77;
pub(crate) const VPI_INDEXED_PART_SELECT_TYPE: i32 = 72;
pub(crate) const VPI_COND_OP: i32 = 32;
/// Object class of a reference to a variable, net or parameter of the design: the handle of a
/// `Kind::Obj` of this type is the variable's own handle (resolved by name when asked for).
pub(crate) const K_VARREF: i32 = 0x7002;
/// Private string property of a [`K_VARREF`]: the variable's name relative to the declaring body.
pub(crate) const K_REF_KEY: i32 = 0x1_0001;
/// Private string property of a constant: its decimal value, or the text of a real or a string.
pub(crate) const K_VALUE: i32 = 0x1_0000;
/// Private integer property of a constant: 1 = the value is a string, 2 = a real number.
pub(crate) const K_IS_STR: i32 = 0x1_0002;

/// A table of objects built by one walk, merged into `Design::vpi.objs` afterwards.
pub(crate) struct Frag {
    pub objs: Vec<VpiObj>,
}

impl Frag {
    pub(crate) fn new() -> Self {
        Frag {
            objs: vec![VpiObj::default()],
        }
    }

    pub(crate) fn push(&mut self, o: VpiObj) -> u32 {
        self.objs.push(o);
        (self.objs.len() - 1) as u32
    }

    /// Append the objects to `out`; the patch object (index 0) is merged into `out[target]`.
    /// Variable references are rewritten to be relative to `prefix` (the generate scope the
    /// object is listed under).
    pub(crate) fn merge(self, out: &mut Vec<VpiObj>, target: u32, prefix: &str) {
        let base = out.len() as u32;
        let map = |i: u32| if i == 0 { target } else { base + i - 1 };
        let mut it = self.objs.into_iter();
        let patch = it.next().unwrap_or_default();
        for mut o in it {
            for r in &mut o.rels {
                r.1 = map(r.1);
            }
            for l in &mut o.iters {
                for x in &mut l.1 {
                    *x = map(*x);
                }
            }
            if o.ty == K_VARREF {
                for s in &mut o.strs {
                    if s.0 == K_REF_KEY
                        && !prefix.is_empty()
                        && let Some(rest) = s.1.strip_prefix(prefix)
                    {
                        s.1 = rest.to_string();
                    }
                }
            }
            out.push(o);
        }
        let t = &mut out[target as usize];
        t.ints.extend(patch.ints);
        t.strs.extend(patch.strs);
        for (k, v) in patch.rels {
            t.rels.push((k, map(v)));
        }
        for (k, vs) in patch.iters {
            t.iters.push((k, vs.into_iter().map(map).collect()));
        }
    }
}

fn binary_op(op: BinaryOp) -> i32 {
    use BinaryOp as B;
    match op {
        B::Add => 24,
        B::Subtract => 11,
        B::Multiply => 25,
        B::Divide => 12,
        B::Mod => 13,
        B::BinaryAnd => 28,
        B::BinaryOr => 29,
        B::BinaryXor => 30,
        B::BinaryXnor => 31,
        B::Equality => 14,
        B::Inequality => 15,
        B::CaseEquality => 16,
        B::CaseInequality => 17,
        B::GreaterThanEqual => 19,
        B::GreaterThan => 18,
        B::LessThanEqual => 21,
        B::LessThan => 20,
        B::WildcardEquality => 69,
        B::WildcardInequality => 70,
        B::LogicalAnd => 26,
        B::LogicalOr => 27,
        B::LogicalImplication => 94,
        B::LogicalEquivalence => 68,
        B::LogicalShiftLeft => 22,
        B::LogicalShiftRight => 23,
        B::ArithmeticShiftLeft => 41,
        B::ArithmeticShiftRight => 42,
        B::Power => 43,
    }
}

fn unary_op(op: UnaryOp) -> i32 {
    use UnaryOp as U;
    match op {
        U::Plus => 2,
        U::Minus => 1,
        U::BitwiseNot => 4,
        U::BitwiseAnd => 5,
        U::BitwiseNand => 6,
        U::BitwiseOr => 7,
        U::BitwiseNor => 8,
        U::BitwiseXor => 9,
        U::BitwiseXnor => 10,
        U::LogicalNot => 3,
        U::Preincrement => 63,
        U::Predecrement => 65,
        U::Postincrement => 62,
        U::Postdecrement => 64,
    }
}

/// The value of a printed SystemVerilog integer literal (`2'b10`, `32'sd5`, `7`); `None` for a
/// literal with X or Z digits.
fn literal_value(t: &str) -> Option<u128> {
    let t = t.trim().replace('_', "");
    let Some((_, rest)) = t.split_once('\'') else {
        return t.parse().ok();
    };
    let rest = rest.trim_start_matches(['s', 'S']);
    let (base, digits) = rest.split_at(1);
    let radix = match base {
        "b" | "B" => 2,
        "o" | "O" => 8,
        "d" | "D" => 10,
        "h" | "H" => 16,
        _ => return None,
    };
    u128::from_str_radix(digits, radix).ok()
}

/// Builds the objects of expressions of one definition body.
pub(crate) struct ExprBuilder<'b, 'd> {
    pub frag: &'b mut Frag,
    /// The instance body the variable references are named relative to.
    pub body: SSym<'d>,
}

impl<'d> ExprBuilder<'_, 'd> {
    fn operation(&mut self, op: i32, kids: &[Expression<'d>], width: u32) -> u32 {
        let operands: Vec<u32> = kids.iter().map(|k| self.expr(*k)).collect();
        self.op_of(op, operands, width)
    }

    /// An operation over operands that are already objects.
    pub(crate) fn op_of(&mut self, op: i32, operands: Vec<u32>, width: u32) -> u32 {
        self.frag.push(VpiObj {
            ty: VPI_OPERATION,
            ints: vec![(VPI_OP_TYPE, op), (VPI_SIZE, width as i32)],
            iters: if operands.is_empty() {
                Vec::new()
            } else {
                vec![(VPI_OPERAND, operands)]
            },
            ..VpiObj::default()
        })
    }

    fn width(e: &Expression<'d>) -> u32 {
        e.expr_type().map_or(0, |t| t.bit_width() as u32)
    }

    /// A reference to the symbol `s`: the variable's own handle where the design has it, a named
    /// object without storage otherwise (a package variable, an assertion local variable).
    fn symbol(&mut self, s: sv_lang::Symbol<'d>, e: &Expression<'d>) -> u32 {
        let name = s.name().to_string();
        if matches!(
            s.kind(),
            YK::Variable | YK::Net | YK::Parameter | YK::Port | YK::EnumValue
        ) && let Some(key) = scope_key(s, self.body)
            && s.kind() != YK::EnumValue
        {
            return self.frag.push(VpiObj {
                ty: K_VARREF,
                name: Some(name),
                strs: vec![(K_REF_KEY, key)],
                ..VpiObj::default()
            });
        }
        if s.kind() == YK::EnumValue {
            return self.constant(e);
        }
        self.frag.push(VpiObj {
            ty: VPI_REG,
            name: Some(name),
            ints: vec![(VPI_SIZE, Self::width(e) as i32)],
            ..VpiObj::default()
        })
    }

    fn constant(&mut self, e: &Expression<'d>) -> u32 {
        let mut o = VpiObj {
            ty: VPI_CONSTANT,
            ints: vec![(VPI_SIZE, Self::width(e) as i32)],
            ..VpiObj::default()
        };
        match e.kind() {
            EK::RealLiteral => {
                o.ints.push((VPI_CONST_TYPE, VPI_REAL_CONST));
                if let Some(r) = e.real_literal_value() {
                    o.strs.push((K_VALUE, r.to_string()));
                    o.ints.push((K_IS_STR, 2));
                }
            }
            EK::StringLiteral => {
                o.ints.push((VPI_CONST_TYPE, VPI_STRING_CONST));
                let txt = e.constant().unwrap_or_default();
                o.strs.push((K_VALUE, txt.trim_matches('"').to_string()));
                o.ints.push((K_IS_STR, 1));
            }
            _ => {
                o.ints.push((VPI_CONST_TYPE, VPI_DEC_CONST));
                if let Some(v) = e.constant().as_deref().and_then(literal_value) {
                    o.strs.push((K_VALUE, v.to_string()));
                }
            }
        }
        self.frag.push(o)
    }

    /// The object of expression `e`.
    pub(crate) fn expr(&mut self, e: Expression<'d>) -> u32 {
        let w = Self::width(&e);
        match e.kind() {
            EK::IntegerLiteral
            | EK::RealLiteral
            | EK::TimeLiteral
            | EK::UnbasedUnsizedIntegerLiteral
            | EK::StringLiteral => self.constant(&e),
            EK::NullLiteral | EK::UnboundedLiteral => self.constant(&e),
            EK::NamedValue | EK::HierarchicalValue => match e.referenced_symbol() {
                Some(s) => self.symbol(s, &e),
                None => self.constant(&e),
            },
            EK::UnaryOp => match e.unary_op() {
                Some(op) => self.operation(unary_op(op), &e.operands(), w),
                None => self.operation(36, &e.operands(), w),
            },
            EK::BinaryOp => match e.binary_op() {
                Some(op) => self.operation(binary_op(op), &e.operands(), w),
                None => self.operation(36, &e.operands(), w),
            },
            EK::ConditionalOp => self.operation(VPI_COND_OP, &e.operands(), w),
            EK::Concatenation => self.operation(33, &e.operands(), w),
            EK::Replication => self.operation(34, &e.operands(), w),
            EK::Inside => self.operation(95, &e.operands(), w),
            EK::MinTypMax => self.operation(38, &e.operands(), w),
            EK::Streaming => self.operation(71, &e.operands(), w),
            EK::SimpleAssignmentPattern
            | EK::StructuredAssignmentPattern
            | EK::ReplicatedAssignmentPattern => self.operation(75, &e.operands(), w),
            EK::Conversion => match (e.conversion_kind(), e.conversion_operand()) {
                // An implicit or propagated conversion is not in the source.
                (Some(0 | 1), Some(inner)) | (None, Some(inner)) => self.expr(inner),
                (_, Some(inner)) => self.operation(67, &[inner], w),
                _ => self.constant(&e),
            },
            EK::ElementSelect => {
                let (base, idx) = (e.select_value(), e.selector());
                let mut o = VpiObj {
                    ty: VPI_BIT_SELECT,
                    ..VpiObj::default()
                };
                let b = base.map(|b| self.expr(b));
                let i = idx.map(|i| self.expr(i));
                if let Some(b) = b {
                    o.rels.push((VPI_PARENT, b));
                }
                if let Some(i) = i {
                    o.rels.push((VPI_INDEX, i));
                    o.iters.push((VPI_INDEX, vec![i]));
                }
                o.ints.push((VPI_SIZE, w as i32));
                self.frag.push(o)
            }
            EK::RangeSelect => {
                let indexed = e.range_selection_kind().is_some_and(|k| k != 0);
                let mut o = VpiObj {
                    ty: if indexed {
                        VPI_INDEXED_PART_SELECT
                    } else {
                        VPI_PART_SELECT
                    },
                    ..VpiObj::default()
                };
                if let Some(b) = e.select_value() {
                    let b = self.expr(b);
                    o.rels.push((VPI_PARENT, b));
                }
                if let Some(l) = e.range_left() {
                    let l = self.expr(l);
                    o.rels.push((VPI_LEFT_RANGE, l));
                }
                if let Some(r) = e.range_right() {
                    let r = self.expr(r);
                    o.rels.push((VPI_RIGHT_RANGE, r));
                }
                if indexed {
                    o.ints.push((
                        VPI_INDEXED_PART_SELECT_TYPE,
                        if e.range_selection_kind() == Some(1) {
                            1
                        } else {
                            2
                        },
                    ));
                }
                o.ints.push((VPI_SIZE, w as i32));
                self.frag.push(o)
            }
            EK::Call => {
                let args: Vec<u32> = e.operands().into_iter().map(|a| self.expr(a)).collect();
                let (ty, name) = if let Some(sm) = e.system_subroutine() {
                    (
                        if sm.is_task() {
                            VPI_SYS_TASK_CALL
                        } else {
                            VPI_SYS_FUNC_CALL
                        },
                        sm.name(),
                    )
                } else {
                    (
                        VPI_FUNC_CALL,
                        e.call_subroutine()
                            .map(|s| s.name().to_string())
                            .unwrap_or_default(),
                    )
                };
                self.frag.push(VpiObj {
                    ty,
                    name: Some(name),
                    ints: vec![(VPI_SIZE, w as i32)],
                    iters: if args.is_empty() {
                        Vec::new()
                    } else {
                        vec![(VPI_ARGUMENT, args)]
                    },
                    ..VpiObj::default()
                })
            }
            EK::Assignment => {
                let (l, r) = (e.left(), e.right());
                let mut o = VpiObj {
                    ty: VPI_ASSIGNMENT,
                    ..VpiObj::default()
                };
                if let Some(l) = l {
                    let l = self.expr(l);
                    o.rels.push((VPI_LHS_REL, l));
                }
                if let Some(r) = r {
                    let r = self.expr(r);
                    o.rels.push((VPI_RHS_REL, r));
                }
                self.frag.push(o)
            }
            _ => self.operation(36, &e.operands(), w),
        }
    }
}
