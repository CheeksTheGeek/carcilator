// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Enum methods (LRM 6.19.5): `first`, `last`, `num`, `next(k)`, `prev(k)`, `name`.
//!
//! slang binds `e.name()` as a system call named `name` whose first operand is the receiver.
//! Verilator (V3Width.cpp `methodCallEnum`, `enumVarRefp`) lowers `name`/`next`/`prev` to lookups
//! in constant tables keyed by value; a value that is no member gives `""` (`name`) or 0
//! (`next`/`prev`), members with X/Z values are left out, `next(k)` is `next` applied `k` times and
//! `next(0)` is `next().prev()`. Here the lookup is a compare chain over the members: `Mux` for
//! the integral results, branches writing a local for `name`.

use crate::expr::Lower;
use carc_ir::{BinOp, Const, Place, TypeId, ValueId};
use sv_lang::Expression;

impl<'d> Lower<'_, '_, 'd, '_> {
    pub(crate) fn enum_method(
        &mut self,
        name: &str,
        e: Expression<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        if !matches!(name, "first" | "last" | "num" | "next" | "prev" | "name") {
            return None;
        }
        let args = e.operands();
        let recv = *args.first()?;
        let rt = recv.expr_type()?;
        if !rt.canonical().is_enum() {
            return None;
        }
        let (ety, members) = self.enum_members(&rt)?;
        let sp = e.source_range();
        if members.is_empty() {
            self.unsup(sp, "enum method on an enum without two-state members");
            return Some(self.poison(ty));
        }
        let n = members.len();
        let v = match name {
            "num" => {
                self.set_loc(sp);
                let c = self.b.sint(32, n as i64);
                self.convert(c, ty)
            }
            "first" | "last" => {
                let c = if name == "first" {
                    &members[0].1
                } else {
                    &members[n - 1].1
                };
                self.set_loc(sp);
                self.b.konst(ety, c.clone())
            }
            "next" | "prev" => {
                let steps = match args.get(1) {
                    None => 1,
                    Some(a) if a.kind() == sv_lang_kinds::ExpressionKind::EmptyArgument => 1,
                    Some(a) => match Self::const_i64(*a).and_then(|k| u32::try_from(k).ok()) {
                        Some(k) => k,
                        None => {
                            self.unsup(sp, "enum next/prev with a non-constant argument");
                            return Some(self.poison(ty));
                        }
                    },
                };
                let mut cur = self.expr(recv);
                self.set_loc(sp);
                if steps == 0 {
                    // Verilator: `next(0)` legalises like `$cast`, as `next().prev()`.
                    let fwd = self.enum_step(cur, ety, &members, true);
                    cur = self.enum_step(fwd, ety, &members, false);
                } else {
                    for _ in 0..steps {
                        cur = self.enum_step(cur, ety, &members, name == "next");
                    }
                }
                cur
            }
            _ => {
                let cur = self.expr(recv);
                self.set_loc(sp);
                self.enum_name_value(cur, ety, &members, false)
            }
        };
        Some(v)
    }

    /// The lowered type of enum type `rt` and its members with a two-state value, in declaration
    /// order (name, value).
    pub(crate) fn enum_members(
        &mut self,
        rt: &sv_lang::Type<'d>,
    ) -> Option<(TypeId, Vec<(String, Const)>)> {
        let ety = self.lty(rt).ok()?;
        let members = rt
            .canonical()
            .enum_members()
            .filter_map(|m| {
                let cv = m.constant_value()?;
                if cv.as_integer().is_some_and(|i| i.has_unknown()) {
                    return None;
                }
                Some((m.name().to_string(), crate::types::const_of(&cv, rt)?))
            })
            .collect();
        Some((ety, members))
    }

    /// `cur.name()`: the member name of `cur`; when it is none, `""` or (`decimal`, how `%p`
    /// prints an enum) the value in decimal.
    pub(crate) fn enum_name_value(
        &mut self,
        cur: ValueId,
        ety: TypeId,
        members: &[(String, Const)],
        decimal: bool,
    ) -> ValueId {
        let st = self.b.types().string();
        let out = self.b.local("$enum_name", st);
        let none = if decimal {
            self.b.emit(
                st,
                carc_ir::Op::SysCall(
                    carc_ir::SysFn::SFormatF { fmt: "%0d".into() },
                    vec![carc_ir::Arg::Val(cur)],
                ),
            )
        } else {
            self.b.konst(st, Const::Str(String::new()))
        };
        self.b.assign(Place::Local(out), none);
        let join = self.b.new_block();
        for (mname, c) in members {
            let k = self.b.konst(ety, c.clone());
            let eq = self.b.bin(BinOp::Eq, cur, k);
            let (hit, miss) = (self.b.new_block(), self.b.new_block());
            self.b.branch(eq, hit, miss);
            self.b.switch_to(hit);
            let s = self.b.konst(st, Const::Str(mname.clone()));
            self.b.assign(Place::Local(out), s);
            self.b.jump(join);
            self.b.switch_to(miss);
        }
        self.b.jump(join);
        self.b.switch_to(join);
        self.b.read(Place::Local(out), st)
    }

    /// One `next` (or `prev`) step of `cur` over `members`; a value that is no member gives 0.
    fn enum_step(
        &mut self,
        cur: ValueId,
        ety: TypeId,
        members: &[(String, Const)],
        fwd: bool,
    ) -> ValueId {
        let n = members.len();
        let w = self.b.types().bits_info(ety).map_or(32, |i| i.width);
        // Verilator's table (V3Width.cpp `enumSelect`): when the largest member value is at most
        // ENUM_LOOKUP_BITS (16) it is an array indexed by the low `log2b(max) + 1` bits, so a
        // value that is no member steps like the member sharing those bits; otherwise it is an
        // associative table and such a value gives 0.
        let low = |c: &Const| match c {
            Const::Bits(b) if w <= 64 => b.value.first().copied(),
            _ => None,
        };
        let max = members
            .iter()
            .map(|(_, c)| low(c))
            .try_fold(0u64, |m, v| v.map(|v| m.max(v)));
        let cur = match max {
            Some(max) if max <= 16 => {
                let selw = 64 - max.max(1).leading_zeros();
                let mask = self.b.konst(ety, Const::uint(w, (1u64 << selw) - 1));
                self.b.bin(BinOp::And, cur, mask)
            }
            _ => cur,
        };
        let mut acc = self.b.konst(ety, Const::uint(w, 0));
        for (i, (_, c)) in members.iter().enumerate() {
            let to = if fwd { (i + 1) % n } else { (i + n - 1) % n };
            let k = self.b.konst(ety, c.clone());
            let eq = self.b.bin(BinOp::Eq, cur, k);
            let r = self.b.konst(ety, members[to].1.clone());
            acc = self.b.mux(eq, r, acc);
        }
        acc
    }
}
