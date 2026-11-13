// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `string` operators and methods (IEEE 1800-2023 6.16).
//!
//! slang binds `s.len()` as a system call named `len` whose first operand is the receiver. The
//! value-returning methods become one `Op::Str`; the ones that modify the receiver (`putc`,
//! `itoa`, `hextoa`, `octtoa`, `bintoa`, `realtoa`) compute the new string and write it back.

use crate::expr::Lower;
use carc_ir::{Op, StrOp, Type, TypeId, ValueId, WriteKind};
use sv_lang::Expression;

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// An integral value as a string (each non-zero byte, most significant first, LRM 6.16);
    /// strings are returned unchanged.
    pub(crate) fn as_string_value(&mut self, v: ValueId) -> ValueId {
        let ty = self.b.ty(v);
        if self.b.types().bits_info(ty).is_none() {
            return v;
        }
        let st = self.b.types().string();
        self.b.emit(st, Op::Str(StrOp::FromBits, vec![v]))
    }

    #[inline(never)]
    pub(crate) fn string_concat(&mut self, e: Expression<'d>, ty: TypeId) -> ValueId {
        let vs: Vec<ValueId> = e
            .operands()
            .iter()
            .map(|o| {
                let v = self.expr(*o);
                self.as_string_value(v)
            })
            .collect();
        self.set_loc(e.source_range());
        self.b.emit(ty, Op::Str(StrOp::Concat, vs))
    }

    #[inline(never)]
    pub(crate) fn string_replicate(
        &mut self,
        cnt: Expression<'d>,
        inner: Expression<'d>,
        ty: TypeId,
    ) -> ValueId {
        let (n, v) = (self.expr(cnt), self.expr(inner));
        let v = self.as_string_value(v);
        self.set_loc(cnt.source_range());
        self.b.emit(ty, Op::Str(StrOp::Replicate, vec![v, n]))
    }

    /// `a OP b` where an operand is a string; `None` if neither is.
    #[inline(never)]
    pub(crate) fn string_binary(
        &mut self,
        op: sv_lang::BinaryOp,
        a: ValueId,
        b: ValueId,
        ty: TypeId,
    ) -> Option<ValueId> {
        let is_str = |me: &mut Self, v: ValueId| {
            let t = me.b.ty(v);
            matches!(me.b.types().get(t), Type::String)
        };
        if !is_str(self, a) && !is_str(self, b) {
            return None;
        }
        use sv_lang::BinaryOp as B;
        let sop = match op {
            B::Equality | B::CaseEquality => StrOp::Eq,
            B::Inequality | B::CaseInequality => StrOp::Ne,
            B::LessThan => StrOp::Lt,
            B::LessThanEqual => StrOp::Le,
            B::GreaterThan => StrOp::Gt,
            B::GreaterThanEqual => StrOp::Ge,
            _ => return None,
        };
        let a = self.as_string_value(a);
        let b = self.as_string_value(b);
        let bit = self.b.types().bits(1, false, false);
        let v = self.b.emit(bit, Op::Str(sop, vec![a, b]));
        Some(self.convert(v, ty))
    }

    /// Lower the string method `name(args)` (receiver first); `None` if the receiver is not a
    /// string or the method is not one.
    pub(crate) fn string_method(
        &mut self,
        name: &str,
        e: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let sp = e.source_range();
        let args = e.operands();
        let recv = *args.first()?;
        if !recv.expr_type()?.canonical().is_string() {
            return None;
        }
        let int = self.b.types().bits(32, true, false);
        let byte = self.b.types().bits(8, true, false);
        let st = self.b.types().string();
        let rd = |me: &mut Self| me.expr(recv);
        let v = match name {
            "len" => {
                let s = rd(self);
                self.set_loc(sp);
                let v = self.b.emit(int, Op::Str(StrOp::Len, vec![s]));
                self.convert(v, ty)
            }
            "toupper" | "tolower" => {
                let s = rd(self);
                self.set_loc(sp);
                let op = if name == "toupper" {
                    StrOp::ToUpper
                } else {
                    StrOp::ToLower
                };
                self.b.emit(st, Op::Str(op, vec![s]))
            }
            "substr" => {
                let s = rd(self);
                let (lo, hi) = (self.expr(*args.get(1)?), self.expr(*args.get(2)?));
                self.set_loc(sp);
                self.b.emit(st, Op::Str(StrOp::Substr, vec![s, lo, hi]))
            }
            "getc" => {
                let s = rd(self);
                let i = self.expr(*args.get(1)?);
                self.set_loc(sp);
                let v = self.b.emit(byte, Op::Str(StrOp::Getc, vec![s, i]));
                self.convert(v, ty)
            }
            "compare" | "icompare" => {
                let s = rd(self);
                let o = self.expr(*args.get(1)?);
                self.set_loc(sp);
                let op = if name == "compare" {
                    StrOp::Compare
                } else {
                    StrOp::ICompare
                };
                let v = self.b.emit(int, Op::Str(op, vec![s, o]));
                self.convert(v, ty)
            }
            "atoi" | "atohex" | "atooct" | "atobin" => {
                let s = rd(self);
                self.set_loc(sp);
                let lrm = self.cx.mode.lrm_strict;
                let op = match name {
                    "atoi" if lrm => StrOp::AtoLrm(10),
                    "atohex" if lrm => StrOp::AtoLrm(16),
                    "atooct" if lrm => StrOp::AtoLrm(8),
                    "atobin" if lrm => StrOp::AtoLrm(2),
                    "atoi" => StrOp::Atoi,
                    "atohex" => StrOp::Atohex,
                    "atooct" => StrOp::Atooct,
                    _ => StrOp::Atobin,
                };
                let v = self.b.emit(int, Op::Str(op, vec![s]));
                self.convert(v, ty)
            }
            "atoreal" => {
                let s = rd(self);
                self.set_loc(sp);
                self.b.emit(ty, Op::Str(StrOp::Atoreal, vec![s]))
            }
            "putc" | "itoa" | "hextoa" | "octtoa" | "bintoa" | "realtoa" => {
                let (p, pty) = self.place(recv)?;
                let s = self.b.read(p.clone(), pty);
                let x: Vec<ValueId> = args[1..].iter().map(|a| self.expr(*a)).collect();
                self.set_loc(sp);
                let (op, ops) = match name {
                    "putc" => (StrOp::Putc, vec![s, *x.first()?, *x.get(1)?]),
                    "itoa" => (StrOp::Itoa, vec![*x.first()?]),
                    "hextoa" => (StrOp::Hextoa, vec![*x.first()?]),
                    "octtoa" => (StrOp::Octtoa, vec![*x.first()?]),
                    "bintoa" => (StrOp::Bintoa, vec![*x.first()?]),
                    _ => (StrOp::Realtoa, vec![*x.first()?]),
                };
                let new = self.b.emit(st, Op::Str(op, ops));
                self.b.write(p, new, WriteKind::Blocking);
                self.b.uint(1, 0)
            }
            _ => return None,
        };
        Some(v)
    }

    /// `s[i] = c` on a string: `s.putc(i, c)` (IEEE 1800-2023 6.16: no change for an index out
    /// of range or a 0 byte). The assignment's value is the stored byte.
    pub(crate) fn string_elem_assign(
        &mut self,
        lhs: Expression<'d>,
        rhs: Expression<'d>,
    ) -> Option<ValueId> {
        if lhs.kind() != sv_lang_kinds::ExpressionKind::ElementSelect {
            return None;
        }
        let base = lhs.select_value()?;
        if !base.expr_type()?.canonical().is_string() {
            return None;
        }
        let sel = lhs.selector()?;
        let sp = lhs.source_range();
        let (p, pty) = self.place(base)?;
        let s = self.b.read(p.clone(), pty);
        let i = self.expr(sel);
        let byte = self.b.types().bits(8, true, false);
        let c = self.expr(rhs);
        let c = self.fit(c, byte);
        self.set_loc(sp);
        let st = self.b.types().string();
        let new = self.b.emit(st, Op::Str(StrOp::Putc, vec![s, i, c]));
        self.b.write(p, new, WriteKind::Blocking);
        Some(c)
    }
}
