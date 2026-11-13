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
        // slang lists the `with` expression among the operands of an iterator method.
        let with_expr = e.iterator_expr();
        let args: Vec<Expression<'d>> = e
            .operands()
            .into_iter()
            .filter(|a| with_expr.is_none_or(|w| a.source_range() != w.source_range()))
            .collect();
        let recv = *args.first()?;
        if !recv.expr_type()?.canonical().is_unpacked_array() {
            return None;
        }
        let void = self.b.types().void();
        let (target, bty) = if matches!(
            recv.kind(),
            sv_lang_kinds::ExpressionKind::RangeSelect | sv_lang_kinds::ExpressionKind::Call
        ) {
            // A value receiver (`q[2:$].size()`): spill it into a temporary.
            let v = self.expr(recv);
            let vt = self.b.ty(v);
            let l = self.b.local("recv", vt);
            self.b
                .write(carc_ir::Place::Local(l), v, WriteKind::Blocking);
            (carc_ir::Place::Local(l), vt)
        } else {
            self.place(recv)?
        };
        let cty = self.b.types().get(bty).clone();
        let elem = match &cty {
            Type::Unpacked { elem, .. }
            | Type::Dynamic { elem }
            | Type::Queue { elem, .. }
            | Type::Assoc { elem, .. } => *elem,
            _ => return None,
        };
        // The `with` clause of an array locator or reduction method (7.12) is expanded in place
        // into a loop over the array (`locator_loop`).
        if let Some(we) = with_expr {
            if let Some(v) = self.locator_loop(name, e, we, target.clone(), bty, ty) {
                return Some(v);
            }
            if matches!(name, "unique" | "unique_index")
                && let Some(v) =
                    self.unique_with_loop(name == "unique_index", e, we, target.clone(), bty, ty)
            {
                return Some(v);
            }
            if matches!(name, "sort" | "rsort")
                && let Some(v) = self.sort_with_loop(name == "rsort", e, we, target.clone(), bty)
            {
                return Some(v);
            }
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
                    if matches!(self.b.types().get(kt), carc_ir::Type::Class(_)) {
                        self.handle_compare(new, cur, true, bit)
                    } else {
                        self.b.emit(bit, Op::Str(StrOp::Ne, vec![new, cur]))
                    }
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

    /// `arr.find... with (e)` and `arr.sum/product/and/or/xor with (e)` as an inline loop over
    /// the elements in index order (7.12.1, 7.12.3): `item` and `item.index` are locals the
    /// clause reads, so the clause may name the enclosing body's locals too. `find`, `find_index`
    /// build a queue of the elements or indices for which `e` is true; the `_first`/`_last`
    /// forms keep the first/last such one. The reductions fold `e` (or the element) over the
    /// array; an empty array reduces to 0. `None` for methods this does not cover.
    fn locator_loop(
        &mut self,
        name: &str,
        call: Expression<'d>,
        we: Expression<'d>,
        base: carc_ir::Place,
        bty: TypeId,
        ty: TypeId,
    ) -> Option<ValueId> {
        use carc_ir::Place;
        #[derive(Clone, Copy, PartialEq)]
        enum Mode {
            Find {
                index: bool,
                first: bool,
                last: bool,
            },
            Fold(BinOp),
            /// `min`/`max with`: the queue holds the first element of the extreme `with` value.
            MinMax {
                max: bool,
            },
            /// `map with`: the `with` value of every element.
            Map,
        }
        let mode = match name {
            "find" => Mode::Find {
                index: false,
                first: false,
                last: false,
            },
            "find_index" => Mode::Find {
                index: true,
                first: false,
                last: false,
            },
            "find_first" => Mode::Find {
                index: false,
                first: true,
                last: false,
            },
            "find_first_index" => Mode::Find {
                index: true,
                first: true,
                last: false,
            },
            "find_last" => Mode::Find {
                index: false,
                first: false,
                last: true,
            },
            "find_last_index" => Mode::Find {
                index: true,
                first: false,
                last: true,
            },
            "min" => Mode::MinMax { max: false },
            "max" => Mode::MinMax { max: true },
            "map" => Mode::Map,
            "sum" => Mode::Fold(BinOp::Add),
            "product" => Mode::Fold(BinOp::Mul),
            "and" => Mode::Fold(BinOp::And),
            "or" => Mode::Fold(BinOp::Or),
            "xor" => Mode::Fold(BinOp::Xor),
            _ => return None,
        };
        let iter = call.iterator_var()?;
        let sp = call.source_range();
        let cty = self.b.types().get(bty).clone();
        let int = self.b.types().bits(32, true, false);
        let bit = self.b.types().bits(1, false, false);
        let void = self.b.types().void();
        // (element type, index type, fixed range, associative)
        let (elem, vty, range, assoc) = match &cty {
            Type::Unpacked { elem, range } => (*elem, int, Some(*range), false),
            Type::Dynamic { elem } | Type::Queue { elem, .. } => (*elem, int, None, false),
            Type::Assoc { elem, key } => (*elem, key.unwrap_or(int), None, true),
            _ => return None,
        };
        if assoc && !self.is_bits(vty) && !matches!(self.b.types().get(vty), Type::String) {
            return None;
        }
        let item_l = self.b.local("item", elem);
        let var_l = self.b.local("index", vty);
        let var = Place::Local(var_l);
        let acc_l = self.b.local("acc", ty);
        let seen_l = self.b.local("seen", bit);
        // Result and accumulator start.
        let res_elem = match self.b.types().get(ty).clone() {
            Type::Queue { elem, .. } | Type::Dynamic { elem } => Some(elem),
            _ => None,
        };
        match mode {
            Mode::Find { .. } | Mode::MinMax { .. } | Mode::Map => {
                res_elem?;
                if matches!(mode, Mode::MinMax { .. }) {
                    let f = self.b.uint(1, 0);
                    self.b.write(Place::Local(seen_l), f, WriteKind::Blocking);
                }
                self.set_loc(sp);
                self.b.emit(
                    void,
                    Op::Agg {
                        op: AggOp::DeleteAll,
                        target: Place::Local(acc_l),
                        args: vec![],
                        with: None,
                    },
                );
            }
            Mode::Fold(_) => {
                let z = self.b.sint(32, 0);
                let z = self.fit(z, ty);
                self.b.write(Place::Local(acc_l), z, WriteKind::Blocking);
                let f = self.b.uint(1, 0);
                self.b.write(Place::Local(seen_l), f, WriteKind::Blocking);
            }
        }
        let (cond_blk, body_blk, step_blk, exit) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        match (&range, assoc) {
            (Some(r), _) => {
                let l = self.b.sint(32, r.left as i64);
                self.b.write(var.clone(), l, WriteKind::Blocking);
            }
            (None, false) => {
                let z = self.b.sint(32, 0);
                self.b.write(var.clone(), z, WriteKind::Blocking);
            }
            (None, true) => {
                let cur = self.b.read(var.clone(), vty);
                let first = self.b.emit(
                    vty,
                    Op::Agg {
                        op: AggOp::FirstKey,
                        target: base.clone(),
                        args: vec![cur],
                        with: None,
                    },
                );
                self.b.write(var.clone(), first, WriteKind::Blocking);
            }
        }
        self.b.jump(cond_blk);
        self.b.switch_to(cond_blk);
        let cur = self.b.read(var.clone(), vty);
        let c = match (&range, assoc) {
            (Some(r), _) => {
                let rt = self.b.sint(32, r.right as i64);
                let op = if r.left >= r.right {
                    BinOp::Ge
                } else {
                    BinOp::Le
                };
                self.b.bin(op, cur, rt)
            }
            (None, false) => {
                let size = self.b.emit(
                    int,
                    Op::Agg {
                        op: AggOp::Size,
                        target: base.clone(),
                        args: vec![],
                        with: None,
                    },
                );
                self.b.bin(BinOp::Lt, cur, size)
            }
            (None, true) => self.b.emit(
                bit,
                Op::Agg {
                    op: AggOp::Exists,
                    target: base.clone(),
                    args: vec![cur],
                    with: None,
                },
            ),
        };
        self.set_loc(sp);
        self.b.branch(c, body_blk, exit);
        self.b.switch_to(body_blk);
        let at = self.b.read(var.clone(), vty);
        let ev = self
            .b
            .read(carc_ir::BodyBuilder::index(base.clone(), at), elem);
        self.b.write(Place::Local(item_l), ev, WriteKind::Blocking);
        let saved = (
            self.locals.insert(iter.id(), (item_l, elem)),
            self.with_index.replace((var_l, vty)),
        );
        let w = self.expr(we);
        match saved.0 {
            Some(old) => self.locals.insert(iter.id(), old),
            None => self.locals.remove(&iter.id()),
        };
        self.with_index = saved.1;
        match mode {
            Mode::Find { index, first, last } => {
                let truth = self.cond_bit(w);
                let (hit, next) = (self.b.new_block(), step_blk);
                self.b.branch(truth, hit, next);
                self.b.switch_to(hit);
                if last {
                    self.b.emit(
                        void,
                        Op::Agg {
                            op: AggOp::DeleteAll,
                            target: Place::Local(acc_l),
                            args: vec![],
                            with: None,
                        },
                    );
                }
                let pushed = if index {
                    let i = self.b.read(var.clone(), vty);
                    self.fit(i, res_elem?)
                } else {
                    let it = self.b.read(Place::Local(item_l), elem);
                    self.fit(it, res_elem?)
                };
                self.b.emit(
                    void,
                    Op::Agg {
                        op: AggOp::PushBack,
                        target: Place::Local(acc_l),
                        args: vec![pushed],
                        with: None,
                    },
                );
                if first {
                    self.b.jump(exit);
                } else {
                    self.b.jump(step_blk);
                }
            }
            Mode::Map => {
                let pushed = self.fit(w, res_elem?);
                self.b.emit(
                    void,
                    Op::Agg {
                        op: AggOp::PushBack,
                        target: Place::Local(acc_l),
                        args: vec![pushed],
                        with: None,
                    },
                );
                self.b.jump(step_blk);
            }
            Mode::MinMax { max } => {
                let wty = self.b.ty(w);
                if !self.is_bits(wty) {
                    self.unsup(sp, "'min'/'max' with a non-integral 'with' value");
                    return Some(self.poison(ty));
                }
                let best_l = self.b.local("best", wty);
                let seen = self.b.read(Place::Local(seen_l), bit);
                let best = self.b.read(Place::Local(best_l), wty);
                let better = self.b.bin(if max { BinOp::Gt } else { BinOp::Lt }, w, best);
                let unseen = self.b.un(carc_ir::UnOp::LogNot, seen);
                let take = self.b.bin(BinOp::LogOr, unseen, better);
                let take = self.cond_bit(take);
                let hit = self.b.new_block();
                self.b.branch(take, hit, step_blk);
                self.b.switch_to(hit);
                self.b.write(Place::Local(best_l), w, WriteKind::Blocking);
                let t = self.b.uint(1, 1);
                self.b.write(Place::Local(seen_l), t, WriteKind::Blocking);
                self.b.emit(
                    void,
                    Op::Agg {
                        op: AggOp::DeleteAll,
                        target: Place::Local(acc_l),
                        args: vec![],
                        with: None,
                    },
                );
                let it = self.b.read(Place::Local(item_l), elem);
                let pushed = self.fit(it, res_elem?);
                self.b.emit(
                    void,
                    Op::Agg {
                        op: AggOp::PushBack,
                        target: Place::Local(acc_l),
                        args: vec![pushed],
                        with: None,
                    },
                );
                self.b.jump(step_blk);
            }
            Mode::Fold(op) => {
                let w = self.fit(w, ty);
                let acc = self.b.read(Place::Local(acc_l), ty);
                let seen = self.b.read(Place::Local(seen_l), bit);
                let combined = self.b.bin(op, acc, w);
                let combined = self.fit(combined, ty);
                // The first element is the start value (matters for `and`, `product`).
                let v = self.b.mux(seen, combined, w);
                self.b.write(Place::Local(acc_l), v, WriteKind::Blocking);
                let t = self.b.uint(1, 1);
                self.b.write(Place::Local(seen_l), t, WriteKind::Blocking);
                self.b.jump(step_blk);
            }
        }
        self.b.switch_to(step_blk);
        let cur = self.b.read(var.clone(), vty);
        match (&range, assoc) {
            (Some(r), _) => {
                let d = if r.left >= r.right { -1 } else { 1 };
                let one = self.b.sint(32, d);
                let n = self.b.bin(BinOp::Add, cur, one);
                let n = self.fit(n, vty);
                self.b.write(var, n, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            (None, false) => {
                let one = self.b.sint(32, 1);
                let n = self.b.bin(BinOp::Add, cur, one);
                let n = self.fit(n, vty);
                self.b.write(var, n, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            (None, true) => {
                let next = self.b.emit(
                    vty,
                    Op::Agg {
                        op: AggOp::NextKey,
                        target: base,
                        args: vec![cur],
                        with: None,
                    },
                );
                let moved = if self.is_bits(vty) {
                    self.b.bin(BinOp::Ne, next, cur)
                } else {
                    if matches!(self.b.types().get(vty), carc_ir::Type::Class(_)) {
                        self.handle_compare(next, cur, true, bit)
                    } else {
                        self.b.emit(bit, Op::Str(StrOp::Ne, vec![next, cur]))
                    }
                };
                self.b.write(var, next, WriteKind::Blocking);
                self.b.branch(moved, cond_blk, exit);
            }
        }
        self.b.switch_to(exit);
        Some(self.b.read(Place::Local(acc_l), ty))
    }

    /// `arr.unique with (key)` / `arr.unique_index with (key)` (7.12.1): the first element (or
    /// its index) of each distinct key value, in index order. The keys seen so far are kept in a
    /// temporary queue that every new key is compared against.
    fn unique_with_loop(
        &mut self,
        index: bool,
        call: Expression<'d>,
        we: Expression<'d>,
        base: carc_ir::Place,
        bty: TypeId,
        ty: TypeId,
    ) -> Option<ValueId> {
        use carc_ir::Place;
        let iter = call.iterator_var()?;
        let sp = call.source_range();
        let cty = self.b.types().get(bty).clone();
        let int = self.b.types().bits(32, true, false);
        let bit = self.b.types().bits(1, false, false);
        let void = self.b.types().void();
        let (elem, range) = match &cty {
            Type::Unpacked { elem, range } => (*elem, Some(*range)),
            Type::Dynamic { elem } | Type::Queue { elem, .. } => (*elem, None),
            _ => return None,
        };
        let res_elem = match self.b.types().get(ty).clone() {
            Type::Queue { elem, .. } | Type::Dynamic { elem } => elem,
            _ => return None,
        };
        let kty = self.lty(&we.expr_type()?).ok()?;
        let kq = self.b.types().intern(Type::Queue {
            elem: kty,
            bound: None,
        });
        let is_str = matches!(self.b.types().get(kty), Type::String);
        let item_l = self.b.local("item", elem);
        let (i_l, j_l) = (self.b.local("i", int), self.b.local("j", int));
        let (keys_l, acc_l) = (self.b.local("keys", kq), self.b.local("acc", ty));
        let key_l = self.b.local("key", kty);
        let keys = Place::Local(keys_l);
        for t in [&keys, &Place::Local(acc_l)] {
            self.set_loc(sp);
            self.b.emit(
                void,
                Op::Agg {
                    op: AggOp::DeleteAll,
                    target: t.clone(),
                    args: vec![],
                    with: None,
                },
            );
        }
        let n_of = |this: &mut Self| -> ValueId {
            match &range {
                Some(r) => this.b.sint(32, r.len() as i64),
                None => this.b.emit(
                    int,
                    Op::Agg {
                        op: AggOp::Size,
                        target: base.clone(),
                        args: vec![],
                        with: None,
                    },
                ),
            }
        };
        let z = self.b.sint(32, 0);
        self.b.write(Place::Local(i_l), z, WriteKind::Blocking);
        let (oc, ob, ic, icb, hit, add, os, ex) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        self.b.jump(oc);
        self.b.switch_to(oc);
        let i = self.b.read(Place::Local(i_l), int);
        let n = n_of(self);
        let c = self.b.bin(BinOp::Lt, i, n);
        self.b.branch(c, ob, ex);
        self.b.switch_to(ob);
        let i = self.b.read(Place::Local(i_l), int);
        let at = match &range {
            Some(r) => {
                let d = if r.left >= r.right { -1 } else { 1 };
                let (dv, l) = (self.b.sint(32, d), self.b.sint(32, r.left as i64));
                let m = self.b.bin(BinOp::Mul, i, dv);
                let a = self.b.bin(BinOp::Add, l, m);
                self.fit(a, int)
            }
            None => i,
        };
        let ev = self
            .b
            .read(carc_ir::BodyBuilder::index(base.clone(), at), elem);
        self.b.write(Place::Local(item_l), ev, WriteKind::Blocking);
        let saved = (
            self.locals.insert(iter.id(), (item_l, elem)),
            self.with_index.replace((i_l, int)),
        );
        let w = self.expr(we);
        match saved.0 {
            Some(old) => self.locals.insert(iter.id(), old),
            None => self.locals.remove(&iter.id()),
        };
        self.with_index = saved.1;
        let w = self.fit(w, kty);
        self.b.write(Place::Local(key_l), w, WriteKind::Blocking);
        let z = self.b.sint(32, 0);
        self.b.write(Place::Local(j_l), z, WriteKind::Blocking);
        self.b.jump(ic);
        // for (j = 0; j < keys.size(); j++) if (keys[j] == key) skip
        self.b.switch_to(ic);
        let j = self.b.read(Place::Local(j_l), int);
        let ks = self.b.emit(
            int,
            Op::Agg {
                op: AggOp::Size,
                target: keys.clone(),
                args: vec![],
                with: None,
            },
        );
        let c = self.b.bin(BinOp::Lt, j, ks);
        self.b.branch(c, icb, add);
        self.b.switch_to(icb);
        let j = self.b.read(Place::Local(j_l), int);
        let kj = self
            .b
            .read(carc_ir::BodyBuilder::index(keys.clone(), j), kty);
        let key = self.b.read(Place::Local(key_l), kty);
        let same = if is_str {
            self.b.emit(bit, Op::Str(StrOp::Eq, vec![kj, key]))
        } else {
            let c = self.b.bin(BinOp::Eq, kj, key);
            self.cond_bit(c)
        };
        let nxt = self.b.new_block();
        self.b.branch(same, os, nxt);
        self.b.switch_to(nxt);
        let j = self.b.read(Place::Local(j_l), int);
        let one = self.b.sint(32, 1);
        let j1 = self.b.bin(BinOp::Add, j, one);
        let j1 = self.fit(j1, int);
        self.b.write(Place::Local(j_l), j1, WriteKind::Blocking);
        self.b.jump(ic);
        // A new key: remember it and keep the element (or its index).
        self.b.switch_to(add);
        let key = self.b.read(Place::Local(key_l), kty);
        self.b.emit(
            void,
            Op::Agg {
                op: AggOp::PushBack,
                target: keys.clone(),
                args: vec![key],
                with: None,
            },
        );
        let kept = if index {
            let i = self.b.read(Place::Local(i_l), int);
            self.fit(i, res_elem)
        } else {
            let it = self.b.read(Place::Local(item_l), elem);
            self.fit(it, res_elem)
        };
        self.b.emit(
            void,
            Op::Agg {
                op: AggOp::PushBack,
                target: Place::Local(acc_l),
                args: vec![kept],
                with: None,
            },
        );
        self.b.jump(os);
        let _ = hit;
        self.b.switch_to(os);
        let i = self.b.read(Place::Local(i_l), int);
        let one = self.b.sint(32, 1);
        let i1 = self.b.bin(BinOp::Add, i, one);
        let i1 = self.fit(i1, int);
        self.b.write(Place::Local(i_l), i1, WriteKind::Blocking);
        self.b.jump(oc);
        self.b.switch_to(ex);
        Some(self.b.read(Place::Local(acc_l), ty))
    }

    /// `arr.sort with (key)` / `arr.rsort with (key)` (7.12.2) in place: the key of every element
    /// is computed once into a temporary queue (`item` is the element), then the elements are
    /// ordered by it with a stable insertion sort, swapping the keys along. Dynamic arrays,
    /// queues and fixed-size arrays; `None` for associative arrays (they have no order to
    /// permute).
    fn sort_with_loop(
        &mut self,
        descending: bool,
        call: Expression<'d>,
        we: Expression<'d>,
        base: carc_ir::Place,
        bty: TypeId,
    ) -> Option<ValueId> {
        use carc_ir::Place;
        let iter = call.iterator_var()?;
        let sp = call.source_range();
        let cty = self.b.types().get(bty).clone();
        let int = self.b.types().bits(32, true, false);
        let void = self.b.types().void();
        let (elem, range) = match &cty {
            Type::Unpacked { elem, range } => (*elem, Some(*range)),
            Type::Dynamic { elem } | Type::Queue { elem, .. } => (*elem, None),
            _ => return None,
        };
        let kty = self.lty(&we.expr_type()?).ok()?;
        let kq = self.b.types().intern(Type::Queue {
            elem: kty,
            bound: None,
        });
        let is_str = matches!(self.b.types().get(kty), Type::String);
        let (item_l, idx_l) = (self.b.local("item", elem), self.b.local("index", int));
        let (keys_l, i_l, j_l) = (
            self.b.local("keys", kq),
            self.b.local("i", int),
            self.b.local("j", int),
        );
        let (tmp_e, tmp_k) = (self.b.local("tmp_e", elem), self.b.local("tmp_k", kty));
        let keys = Place::Local(keys_l);
        // The n-th position of the array (0-based) as a place.
        let pos = |this: &mut Self, k: ValueId| -> Place {
            let at = match &range {
                Some(r) => {
                    let d = if r.left >= r.right { -1 } else { 1 };
                    let (dv, l) = (this.b.sint(32, d), this.b.sint(32, r.left as i64));
                    let m = this.b.bin(BinOp::Mul, k, dv);
                    let a = this.b.bin(BinOp::Add, l, m);
                    this.fit(a, int)
                }
                None => k,
            };
            carc_ir::BodyBuilder::index(base.clone(), at)
        };
        let size = |this: &mut Self| -> ValueId {
            match &range {
                Some(r) => this.b.sint(32, r.len() as i64),
                None => this.b.emit(
                    int,
                    Op::Agg {
                        op: AggOp::Size,
                        target: base.clone(),
                        args: vec![],
                        with: None,
                    },
                ),
            }
        };
        self.set_loc(sp);
        self.b.emit(
            void,
            Op::Agg {
                op: AggOp::DeleteAll,
                target: keys.clone(),
                args: vec![],
                with: None,
            },
        );
        let z = self.b.sint(32, 0);
        self.b.write(Place::Local(i_l), z, WriteKind::Blocking);
        let (c1, b1, s1, ex1) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        self.b.jump(c1);
        self.b.switch_to(c1);
        let i = self.b.read(Place::Local(i_l), int);
        let n = size(self);
        let c = self.b.bin(BinOp::Lt, i, n);
        self.b.branch(c, b1, ex1);
        // Keys.
        self.b.switch_to(b1);
        let i = self.b.read(Place::Local(i_l), int);
        let ev_p = pos(self, i);
        let ev = self.b.read(ev_p, elem);
        self.b.write(Place::Local(item_l), ev, WriteKind::Blocking);
        self.b.write(Place::Local(idx_l), i, WriteKind::Blocking);
        let saved = (
            self.locals.insert(iter.id(), (item_l, elem)),
            self.with_index.replace((idx_l, int)),
        );
        let w = self.expr(we);
        match saved.0 {
            Some(old) => self.locals.insert(iter.id(), old),
            None => self.locals.remove(&iter.id()),
        };
        self.with_index = saved.1;
        let w = self.fit(w, kty);
        self.b.emit(
            void,
            Op::Agg {
                op: AggOp::PushBack,
                target: keys.clone(),
                args: vec![w],
                with: None,
            },
        );
        self.b.jump(s1);
        self.b.switch_to(s1);
        let i = self.b.read(Place::Local(i_l), int);
        let one = self.b.sint(32, 1);
        let n1 = self.b.bin(BinOp::Add, i, one);
        let n1 = self.fit(n1, int);
        self.b.write(Place::Local(i_l), n1, WriteKind::Blocking);
        self.b.jump(c1);
        self.b.switch_to(ex1);
        // Stable insertion sort.
        let one = self.b.sint(32, 1);
        self.b.write(Place::Local(i_l), one, WriteKind::Blocking);
        let (oc, ob, oc2, cmp, swp, os, ex2) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        self.b.jump(oc);
        self.b.switch_to(oc);
        let i = self.b.read(Place::Local(i_l), int);
        let n = size(self);
        let c = self.b.bin(BinOp::Lt, i, n);
        self.b.branch(c, ob, ex2);
        self.b.switch_to(ob);
        let i = self.b.read(Place::Local(i_l), int);
        self.b.write(Place::Local(j_l), i, WriteKind::Blocking);
        self.b.jump(oc2);
        // while (j > 0 && out_of_order(keys[j-1], keys[j]))
        self.b.switch_to(oc2);
        let j = self.b.read(Place::Local(j_l), int);
        let z = self.b.sint(32, 0);
        let c = self.b.bin(BinOp::Gt, j, z);
        self.b.branch(c, cmp, os);
        self.b.switch_to(cmp);
        let j = self.b.read(Place::Local(j_l), int);
        let one = self.b.sint(32, 1);
        let jm = self.b.bin(BinOp::Sub, j, one);
        let jm = self.fit(jm, int);
        let a = self
            .b
            .read(carc_ir::BodyBuilder::index(keys.clone(), jm), kty);
        let b = self
            .b
            .read(carc_ir::BodyBuilder::index(keys.clone(), j), kty);
        // sort: swap when a > b; rsort: when a < b (equal keys keep their order).
        let out_of_order = if is_str {
            let bit = self.b.types().bits(1, false, false);
            let op = if descending { StrOp::Lt } else { StrOp::Gt };
            self.b.emit(bit, Op::Str(op, vec![a, b]))
        } else {
            let op = if descending { BinOp::Lt } else { BinOp::Gt };
            let c = self.b.bin(op, a, b);
            self.cond_bit(c)
        };
        self.b.branch(out_of_order, swp, os);
        self.b.switch_to(swp);
        let j = self.b.read(Place::Local(j_l), int);
        let one = self.b.sint(32, 1);
        let jm = self.b.bin(BinOp::Sub, j, one);
        let jm = self.fit(jm, int);
        let (pa, pb) = (pos(self, jm), pos(self, j));
        let (ka, kb) = (
            carc_ir::BodyBuilder::index(keys.clone(), jm),
            carc_ir::BodyBuilder::index(keys.clone(), j),
        );
        let t = self.b.read(pa.clone(), elem);
        self.b.write(Place::Local(tmp_e), t, WriteKind::Blocking);
        let v = self.b.read(pb.clone(), elem);
        self.b.write(pa, v, WriteKind::Blocking);
        let t = self.b.read(Place::Local(tmp_e), elem);
        self.b.write(pb, t, WriteKind::Blocking);
        let t = self.b.read(ka.clone(), kty);
        self.b.write(Place::Local(tmp_k), t, WriteKind::Blocking);
        let v = self.b.read(kb.clone(), kty);
        self.b.write(ka, v, WriteKind::Blocking);
        let t = self.b.read(Place::Local(tmp_k), kty);
        self.b.write(kb, t, WriteKind::Blocking);
        self.b.write(Place::Local(j_l), jm, WriteKind::Blocking);
        self.b.jump(oc2);
        self.b.switch_to(os);
        let i = self.b.read(Place::Local(i_l), int);
        let one = self.b.sint(32, 1);
        let n1 = self.b.bin(BinOp::Add, i, one);
        let n1 = self.fit(n1, int);
        self.b.write(Place::Local(i_l), n1, WriteKind::Blocking);
        self.b.jump(oc);
        self.b.switch_to(ex2);
        Some(self.b.uint(1, 0))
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
            "$size" | "$left" | "$right" | "$low" | "$high" | "$increment" | "$bits"
        ) {
            return None;
        }
        let args = e.operands();
        let recv = *args.first()?;
        if name != "$bits"
            && let Some(d) = args.get(1)
        {
            if Self::const_i64(*d).is_none() {
                return self.array_query_dyn_dim(name, e);
            }
            // Only the first dimension is dynamic data here.
            if Self::const_i64(*d)? != 1 {
                return None;
            }
        }
        if name == "$bits" && args.len() != 1 {
            return None;
        }
        // 20.6.2: a string counts 8 bits per character it holds now.
        if name == "$bits" && recv.expr_type()?.canonical().is_string() {
            self.set_loc(e.source_range());
            let int = self.b.types().bits(32, true, false);
            let s = self.expr(recv);
            let len = self.b.emit(int, Op::Str(StrOp::Len, vec![s]));
            let eight = self.b.sint(32, 8);
            let v = self.b.bin(BinOp::Mul, len, eight);
            return Some(self.fit(v, ty));
        }
        if recv.expr_type()?.canonical().is_associative_array()
            && matches!(
                name,
                "$size" | "$left" | "$right" | "$increment" | "$low" | "$high"
            )
            && args.get(1).is_none_or(|d| Self::const_i64(*d) == Some(1))
        {
            return self.assoc_query(name, e, ty);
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
        if name == "$bits" {
            // 20.6.2: a dynamically sized array counts the elements it holds now.
            let el = recv.expr_type()?.canonical().element_type()?;
            if el.is_dynamically_sized_array() || el.is_associative_array() || el.is_queue() {
                return None;
            }
            let w = self.b.sint(32, el.bit_width() as i64);
            let v = self.b.bin(BinOp::Mul, size, w);
            return Some(self.fit(v, ty));
        }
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
    /// `$size/$left/$right/$increment` of an associative array with an integral index (20.7): the
    /// number of entries, 0, the highest possible index value, and -1. (`$low`/`$high` read the
    /// allocated keys.)
    fn assoc_query(&mut self, name: &str, e: Expression<'d>, ty: TypeId) -> Option<ValueId> {
        let recv = *e.operands().first()?;
        let (target, bty) = self.place(recv)?;
        let Type::Assoc { key, .. } = self.b.types().get(bty).clone() else {
            return None;
        };
        self.set_loc(e.source_range());
        let int = self.b.types().bits(32, true, false);
        let v = match name {
            "$size" => self.b.emit(
                int,
                Op::Agg {
                    op: AggOp::Size,
                    target,
                    args: Vec::new(),
                    with: None,
                },
            ),
            "$left" => self.b.sint(32, 0),
            "$increment" => self.b.sint(32, -1),
            "$low" | "$high" => {
                // the smallest / largest allocated key, 'x when there is none
                let kt = key?;
                let kinfo = self.b.types().bits_info(kt)?;
                let k0 = self.b.konst(
                    kt,
                    carc_ir::Const::Bits(carc_ir::ConstBits::zero(kinfo.width)),
                );
                let op = if name == "$low" {
                    AggOp::FirstKey
                } else {
                    AggOp::LastKey
                };
                let end = self.b.emit(
                    kt,
                    Op::Agg {
                        op,
                        target: target.clone(),
                        args: vec![k0],
                        with: None,
                    },
                );
                let n = self.b.emit(
                    int,
                    Op::Agg {
                        op: AggOp::Size,
                        target,
                        args: Vec::new(),
                        with: None,
                    },
                );
                let zero = self.b.sint(32, 0);
                let some = self.b.bin(BinOp::Ne, n, zero);
                // `integer`: the 'x of an empty array survives in a four-state run (slang types the
                // call `int`; `expr` keeps the value's own type for it)
                let four = self.cx.mode.four_state;
                let it = self.b.types().bits(32, true, four);
                let end = self.fit(end, it);
                let x = self.b.lit("32'sbx");
                let x = self.fit(x, it);
                let v = self.b.mux(some, end, x);
                return Some(if four { v } else { self.fit(v, ty) });
            }
            _ => {
                // the highest value of the (integral) index type, saturated to `integer`
                let info = self.b.types().bits_info(key?)?;
                let bits = if info.signed {
                    info.width - 1
                } else {
                    info.width
                };
                self.b.sint(
                    32,
                    if bits >= 31 {
                        i64::from(i32::MAX)
                    } else {
                        (1i64 << bits) - 1
                    },
                )
            }
        };
        Some(self.fit(v, ty))
    }
    /// `$left(arr, d)` & co. with a run-time dimension number `d` (20.7): the value of each static
    /// dimension of the array type selected by a mux chain, and `x` when `d` is out of range.
    fn array_query_dyn_dim(&mut self, name: &str, e: Expression<'d>) -> Option<ValueId> {
        let args = e.operands();
        let recv = *args.first()?;
        let d = *args.get(1)?;
        let mut dims: Vec<(i32, i32)> = Vec::new();
        let mut cur = recv.expr_type()?.canonical();
        loop {
            if cur.is_dynamically_sized_array() || cur.is_associative_array() || cur.is_queue() {
                return None;
            }
            if cur.is_unpacked_array() || cur.is_packed_array() {
                let r = cur.fixed_range();
                dims.push((r.left, r.right));
                cur = cur.element_type()?.canonical();
            } else {
                if cur.is_integral() && !cur.is_scalar() {
                    dims.push((cur.bit_width() as i32 - 1, 0));
                }
                break;
            }
        }
        self.set_loc(e.source_range());
        let dv = self.expr(d);
        let mut acc = self.b.lit("32'sbx");
        for (i, &(l, r)) in dims.iter().enumerate().rev() {
            let val = match name {
                "$size" => (l - r).abs() + 1,
                "$left" => l,
                "$right" => r,
                "$low" => l.min(r),
                "$high" => l.max(r),
                _ => {
                    if l >= r {
                        1
                    } else {
                        -1
                    }
                }
            };
            let k = self.b.sint(32, i as i64 + 1);
            let c = self.b.bin(BinOp::Eq, dv, k);
            let vv = self.b.sint(32, i64::from(val));
            acc = self.b.mux(c, vv, acc);
        }
        Some(acc)
    }
}
