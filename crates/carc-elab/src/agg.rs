// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Methods of queues, dynamic arrays, associative arrays and fixed-size unpacked arrays.
//!
//! slang binds `q.push_back(x)` as a system call named `push_back` whose first operand is the
//! receiver. Each method becomes one `Op::Agg` on the receiver's place (docs/cir-spec.md,
//! "Containers"); the LRM status results of `first`/`next`/`last`/`prev` are built here.

use crate::expr::Lower;
use carc_ir::{AggOp, BinOp, Op, StrOp, Type, TypeId, ValueId, WriteKind};
use sv_lang::Expression;

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// Lower `name(args)` if it is a container method; `None` if the receiver is not a container
    /// or the method is not one (the caller then reports an unsupported system call).
    pub(crate) fn container_method(
        &mut self,
        name: &str,
        e: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let sp = e.source_range();
        let args = e.operands();
        let recv = *args.first()?;
        if !recv.expr_type()?.canonical().is_unpacked_array() {
            return None;
        }
        let void = self.b.types().void();
        let (target, bty) = self.place(recv)?;
        let cty = self.b.types().get(bty).clone();
        let elem = match &cty {
            Type::Unpacked { elem, .. }
            | Type::Dynamic { elem }
            | Type::Queue { elem, .. }
            | Type::Assoc { elem, .. } => *elem,
            _ => return None,
        };
        if e.iterator_expr().is_some() {
            self.unsup(sp, &format!("'{name}' with a 'with' clause"));
            return Some(self.poison(ty));
        }
        let agg = |this: &mut Self, op: AggOp, rty: TypeId, a: Vec<ValueId>| {
            this.set_loc(sp);
            this.b.emit(
                rty,
                Op::Agg {
                    op,
                    target: target.clone(),
                    args: a,
                    with: None,
                },
            )
        };
        let v = match name {
            "size" | "num" => {
                if let Type::Unpacked { range, .. } = &cty {
                    let n = self.b.sint(32, range.len() as i64);
                    self.fit(n, ty)
                } else {
                    agg(self, AggOp::Size, ty, vec![])
                }
            }
            "push_back" | "push_front" => {
                let x = self.expr(*args.get(1)?);
                let x = self.fit(x, elem);
                let op = if name == "push_back" {
                    AggOp::PushBack
                } else {
                    AggOp::PushFront
                };
                agg(self, op, void, vec![x])
            }
            "pop_back" => agg(self, AggOp::PopBack, ty, vec![]),
            "pop_front" => agg(self, AggOp::PopFront, ty, vec![]),
            "insert" => {
                let i = self.expr(*args.get(1)?);
                let x = self.expr(*args.get(2)?);
                let x = self.fit(x, elem);
                agg(self, AggOp::Insert, void, vec![i, x])
            }
            "delete" => match args.get(1) {
                None => agg(self, AggOp::DeleteAll, void, vec![]),
                Some(k) => {
                    let k = self.expr(*k);
                    agg(self, AggOp::Delete, void, vec![k])
                }
            },
            "exists" => {
                let k = self.expr(*args.get(1)?);
                agg(self, AggOp::Exists, ty, vec![k])
            }
            "first" | "last" | "next" | "prev" => {
                let (kp, kt) = self.place(*args.get(1)?)?;
                let cur = self.b.read(kp.clone(), kt);
                let op = match name {
                    "first" => AggOp::FirstKey,
                    "last" => AggOp::LastKey,
                    "next" => AggOp::NextKey,
                    _ => AggOp::PrevKey,
                };
                let new = agg(self, op, kt, vec![cur]);
                self.b.write(kp, new, WriteKind::Blocking);
                let found = if matches!(op, AggOp::FirstKey | AggOp::LastKey) {
                    let n = self.b.types().bits(32, true, false);
                    let size = agg(self, AggOp::Size, n, vec![]);
                    let z = self.b.sint(32, 0);
                    self.b.bin(BinOp::Ne, size, z)
                } else if self.is_bits(kt) {
                    self.b.bin(BinOp::Ne, new, cur)
                } else {
                    let bit = self.b.types().bits(1, false, false);
                    self.b.emit(bit, Op::Str(StrOp::Ne, vec![new, cur]))
                };
                self.convert(found, ty)
            }
            "sum" | "product" | "and" | "or" | "xor" => {
                let op = match name {
                    "sum" => AggOp::Sum,
                    "product" => AggOp::Product,
                    "and" => AggOp::And,
                    "or" => AggOp::Or,
                    _ => AggOp::Xor,
                };
                agg(self, op, ty, vec![])
            }
            "min" | "max" | "unique" | "unique_index" => {
                let op = match name {
                    "min" => AggOp::Min,
                    "max" => AggOp::Max,
                    "unique" => AggOp::Unique,
                    _ => AggOp::UniqueIndex,
                };
                agg(self, op, ty, vec![])
            }
            "sort" | "rsort" | "reverse" | "shuffle" => {
                let op = match name {
                    "sort" => AggOp::Sort,
                    "rsort" => AggOp::Rsort,
                    "reverse" => AggOp::Reverse,
                    _ => AggOp::Shuffle,
                };
                agg(self, op, void, vec![])
            }
            _ => return None,
        };
        Some(v)
    }

    /// `$size/$left/$right/$low/$high/$increment` of a dynamic array or queue (first dimension;
    /// an array bounds query on dynamic data is not constant-folded by slang). The bounds are
    /// `[0 : size-1]`, so `$increment` is -1 unless the array has at most one element.
    pub(crate) fn array_query(
        &mut self,
        name: &str,
        e: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        if !matches!(
            name,
            "$size" | "$left" | "$right" | "$low" | "$high" | "$increment"
        ) {
            return None;
        }
        let args = e.operands();
        let recv = *args.first()?;
        if let Some(d) = args.get(1) {
            // Only the first dimension is dynamic data here.
            if Self::const_i64(*d)? != 1 {
                return None;
            }
        }
        if !recv.expr_type()?.canonical().is_unpacked_array() {
            return None;
        }
        let (target, bty) = self.place(recv)?;
        if !matches!(
            self.b.types().get(bty),
            Type::Dynamic { .. } | Type::Queue { .. }
        ) {
            return None;
        }
        self.set_loc(e.source_range());
        let int = self.b.types().bits(32, true, false);
        let size = self.b.emit(
            int,
            Op::Agg {
                op: AggOp::Size,
                target,
                args: Vec::new(),
                with: None,
            },
        );
        let one = self.b.sint(32, 1);
        let v = match name {
            "$size" => size,
            "$left" | "$low" => self.b.sint(32, 0),
            "$right" | "$high" => self.b.bin(BinOp::Sub, size, one),
            _ => {
                // left (0) >= right (size - 1): +1, else -1
                let le = self.b.bin(BinOp::Le, size, one);
                let (p, m) = (self.b.sint(32, 1), self.b.sint(32, -1));
                self.b.mux(le, p, m)
            }
        };
        Some(self.fit(v, ty))
    }
}
