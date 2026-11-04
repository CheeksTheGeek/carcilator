// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The built-in `std::mailbox` and `std::semaphore` classes (IEEE 1800-2023 15.4, 15.3).
//!
//! slang gives these classes as body-less `BUILT_IN` methods. Verilator implements them in SV
//! (`include/verilated_std.sv`) with `wait (cond)` loops. This front end gives each specialization
//! a few synthesised fields and lowers every method call inline at the call site, as a loop that
//! re-checks its condition and waits for a change of a version counter field (`ver`) that every
//! mutating method bumps. The interpreter supports `@(change obj.field)` on object fields, which
//! is the only wake-up mechanism needed.
//!
//! Departures from Verilator: a semaphore `get` queues tickets rather than `process` handles (so
//! the killed-process cleanup is absent), and `process` is not synthesised.

use crate::expr::Lower;
use carc_ir::{
    AggOp, BinOp, BlockId, Edge, EventExpr, EventTerm, FieldId, Idx, Op, Place, Type, TypeId,
    TypeTable, ValueId,
};
use sv_lang::{Expression, Symbol};

/// Which built-in class.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StdKind {
    Mailbox,
    Semaphore,
    Process,
}

/// A built-in class specialization.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StdInfo {
    pub kind: StdKind,
    /// Mailbox element type.
    pub elem: Option<TypeId>,
}

// Mailbox fields.
const M_BOUND: usize = 0;
const M_Q: usize = 1;
const M_VER: usize = 2;
// Semaphore fields.
const S_KEYS: usize = 0;
const S_VER: usize = 1;
const S_TICK: usize = 2;
const S_REQ: usize = 3;
const S_NEXT: usize = 4;

impl StdInfo {
    /// The synthesised fields, in field-id order.
    pub(crate) fn fields(&self, types: &mut TypeTable) -> Vec<(&'static str, TypeId)> {
        let int = types.bits(32, true, false);
        match self.kind {
            StdKind::Mailbox => {
                let q = types.intern(Type::Queue {
                    elem: self.elem.unwrap_or(int),
                    bound: None,
                });
                vec![("m_bound", int), ("m_queue", q), ("m_ver", int)]
            }
            StdKind::Process => vec![("m_pid", int), ("m_ver", int)],
            StdKind::Semaphore => {
                let q = types.intern(Type::Queue {
                    elem: int,
                    bound: None,
                });
                vec![
                    ("m_keys", int),
                    ("m_ver", int),
                    ("m_tickets", q),
                    ("m_reqs", q),
                    ("m_next", int),
                ]
            }
        }
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    fn std_info_of(&mut self, ty: TypeId) -> Option<StdInfo> {
        let Type::Class(c) = self.b.types().get(ty).clone() else {
            return None;
        };
        self.cx.classes.std.get(&c).copied()
    }

    /// After `new(arg)` of a built-in class: store the bound or the initial key count.
    pub(crate) fn std_ctor(&mut self, obj: ValueId, ty: TypeId, args: &[Expression<'d>]) {
        if self.std_info_of(ty).is_none() {
            return;
        }
        let int = self.b.types().bits(32, true, false);
        let v = match args.first() {
            Some(&a) => {
                let v = self.expr(a);
                self.fit(v, int)
            }
            None => self.b.sint(32, 0),
        };
        self.b.assign(Place::ClassField(obj, FieldId::new(0)), v);
    }

    /// Lower a call of a built-in mailbox or semaphore method; `None` if `sub` is not one.
    pub(crate) fn std_call(
        &mut self,
        e: Expression<'d>,
        sub: Symbol<'d>,
        ty: TypeId,
    ) -> Option<ValueId> {
        let parent = sub.parent()?;
        let cid = *self.cx.classes.id.get(&parent.id())?;
        let info = *self.cx.classes.std.get(&cid)?;
        if info.kind == StdKind::Process {
            return self.process_method(e, sub, cid, ty);
        }
        let recv = e.call_this_class()?;
        let nformals = sub.subroutine_arguments().count();
        let mut args = e.operands();
        if args.len() > nformals {
            args.remove(0);
        }
        let sp = e.source_range();
        let hv = self.expr(recv);
        let cty = self.b.ty(hv);
        let hl = self.b.local("std_this", cty);
        self.b.assign(Place::Local(hl), hv);
        self.set_loc(sp);
        let name = sub.name().to_string();
        let r = match info.kind {
            StdKind::Mailbox => self.mailbox_method(&name, hl, cty, info, &args, ty),
            StdKind::Semaphore => self.semaphore_method(&name, hl, cty, &args, ty),
            StdKind::Process => None,
        };
        if r.is_none() {
            self.unsup(sp, &format!("call of '{name}' on a built-in class"));
        }
        Some(r.unwrap_or_else(|| self.b.uint(1, 0)))
    }

    /// `process::self()`, `p.status()`, `p.kill()`, `p.await()`.
    fn process_method(
        &mut self,
        e: Expression<'d>,
        sub: Symbol<'d>,
        cid: carc_ir::ClassId,
        ty: TypeId,
    ) -> Option<ValueId> {
        use carc_ir::{Arg, SysFn};
        let sp = e.source_range();
        let name = sub.name().to_string();
        let int = self.int();
        let void = self.b.types().void();
        let cty = self.b.types().intern(Type::Class(cid));
        if name == "self" {
            self.set_loc(sp);
            let cand = self.b.emit(
                cty,
                Op::New {
                    ty: cty,
                    args: Vec::new(),
                },
            );
            return Some(
                self.b
                    .emit(cty, Op::SysCall(SysFn::ProcSelf, vec![Arg::Val(cand)])),
            );
        }
        let recv = e.call_this_class()?;
        let hv = self.expr(recv);
        let hl = self.b.local("std_this", cty);
        self.b.assign(Place::Local(hl), hv);
        self.set_loc(sp);
        let sys = |this: &mut Self, f: SysFn, rty: TypeId| {
            let h = this.b.read(Place::Local(hl), cty);
            this.b.emit(rty, Op::SysCall(f, vec![Arg::Val(h)]))
        };
        match name.as_str() {
            "status" => {
                let v = sys(self, SysFn::ProcStatus, int);
                Some(self.fit(v, ty))
            }
            "kill" => Some(sys(self, SysFn::ProcKill, void)),
            "get_randstate" => {
                let st = self.b.types().string();
                Some(sys(self, SysFn::ProcRandstate, st))
            }
            "set_randstate" | "srandom" => {
                let nformals = sub.subroutine_arguments().count();
                let mut args = e.operands();
                if args.len() > nformals {
                    args.remove(0);
                }
                let x = self.expr(*args.first()?);
                let h = self.b.read(Place::Local(hl), cty);
                let f = if name == "srandom" {
                    SysFn::ProcSrandom
                } else {
                    SysFn::ProcSetRandstate
                };
                Some(
                    self.b
                        .emit(void, Op::SysCall(f, vec![Arg::Val(h), Arg::Val(x)])),
                )
            }
            "await" => {
                let (check, wait, done) =
                    (self.b.new_block(), self.b.new_block(), self.b.new_block());
                self.b.jump(check);
                self.b.switch_to(check);
                let st = sys(self, SysFn::ProcStatus, int);
                let z = self.b.sint(32, 0);
                let four = self.b.sint(32, 4);
                let fin = self.b.bin(BinOp::Eq, st, z);
                let kil = self.b.bin(BinOp::Eq, st, four);
                let ok = self.b.bin(BinOp::LogOr, fin, kil);
                self.b.branch(ok, done, wait);
                self.b.switch_to(wait);
                self.wait_ver(hl, cty, 1, check);
                self.b.switch_to(done);
                Some(self.b.uint(1, 0))
            }
            _ => None,
        }
    }

    fn fld(&mut self, hl: carc_ir::LocalId, cty: TypeId, f: usize) -> Place {
        let h = self.b.read(Place::Local(hl), cty);
        Place::ClassField(h, FieldId::new(f))
    }

    fn int(&mut self) -> TypeId {
        self.b.types().bits(32, true, false)
    }

    fn rd_int(&mut self, hl: carc_ir::LocalId, cty: TypeId, f: usize) -> ValueId {
        let p = self.fld(hl, cty, f);
        let int = self.int();
        self.b.read(p, int)
    }

    fn add_int(&mut self, hl: carc_ir::LocalId, cty: TypeId, f: usize, d: ValueId, sub: bool) {
        let cur = self.rd_int(hl, cty, f);
        let n = self
            .b
            .bin(if sub { BinOp::Sub } else { BinOp::Add }, cur, d);
        let int = self.int();
        let n = self.fit(n, int);
        let p = self.fld(hl, cty, f);
        self.b.assign(p, n);
    }

    fn bump(&mut self, hl: carc_ir::LocalId, cty: TypeId, ver: usize) {
        let one = self.b.sint(32, 1);
        self.add_int(hl, cty, ver, one, false);
    }

    fn agg(
        &mut self,
        hl: carc_ir::LocalId,
        cty: TypeId,
        f: usize,
        op: AggOp,
        rty: TypeId,
        a: Vec<ValueId>,
    ) -> ValueId {
        let target = self.fld(hl, cty, f);
        self.b.emit(
            rty,
            Op::Agg {
                op,
                target,
                args: a,
                with: None,
            },
        )
    }

    fn size_of(&mut self, hl: carc_ir::LocalId, cty: TypeId, f: usize) -> ValueId {
        let int = self.int();
        self.agg(hl, cty, f, AggOp::Size, int, vec![])
    }

    /// Wait for a change of the version counter, then continue at `resume`.
    fn wait_ver(&mut self, hl: carc_ir::LocalId, cty: TypeId, ver: usize, resume: BlockId) {
        let place = self.fld(hl, cty, ver);
        self.b.wait(
            EventExpr {
                terms: vec![EventTerm {
                    edge: Edge::Change,
                    place,
                    iff: None,
                }],
            },
            resume,
        );
    }

    /// `if (c) goto a else goto b`, then continue emitting in a.
    fn branch_to(&mut self, c: ValueId, a: BlockId, b: BlockId) {
        self.b.branch(c, a, b);
        self.b.switch_to(a);
    }

    fn mailbox_method(
        &mut self,
        name: &str,
        hl: carc_ir::LocalId,
        cty: TypeId,
        info: StdInfo,
        args: &[Expression<'d>],
        ty: TypeId,
    ) -> Option<ValueId> {
        let elem = info.elem?;
        let int = self.int();
        let void = self.b.types().void();
        match name {
            "num" => {
                let n = self.size_of(hl, cty, M_Q);
                Some(self.fit(n, ty))
            }
            "put" | "try_put" => {
                let blocking = name == "put";
                let item = self.expr(*args.first()?);
                let item = self.fit(item, elem);
                let il = self.b.local("item", elem);
                self.b.assign(Place::Local(il), item);
                let res = self.b.local("res", int);
                let zero = self.b.sint(32, 0);
                self.b.assign(Place::Local(res), zero);
                let (check, put, other, done) = (
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                );
                self.b.jump(check);
                self.b.switch_to(check);
                // room: bound == 0 || size < bound
                let bound = self.rd_int(hl, cty, M_BOUND);
                let sz = self.size_of(hl, cty, M_Q);
                let z = self.b.sint(32, 0);
                let unb = self.b.bin(BinOp::Eq, bound, z);
                let lt = self.b.bin(BinOp::Lt, sz, bound);
                let ok = self.b.bin(BinOp::LogOr, unb, lt);
                self.branch_to(ok, put, other);
                let v = self.b.read(Place::Local(il), elem);
                self.agg(hl, cty, M_Q, AggOp::PushBack, void, vec![v]);
                self.bump(hl, cty, M_VER);
                let one = self.b.sint(32, 1);
                self.b.assign(Place::Local(res), one);
                self.b.jump(done);
                self.b.switch_to(other);
                if blocking {
                    self.wait_ver(hl, cty, M_VER, check);
                } else {
                    self.b.jump(done);
                }
                self.b.switch_to(done);
                let r = self.b.read(Place::Local(res), int);
                Some(self.fit(r, ty))
            }
            "get" | "try_get" | "peek" | "try_peek" => {
                let blocking = !name.starts_with("try_");
                let take = name.ends_with("get");
                let res = self.b.local("res", int);
                let zero = self.b.sint(32, 0);
                self.b.assign(Place::Local(res), zero);
                let (check, have, other, done) = (
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                );
                self.b.jump(check);
                self.b.switch_to(check);
                let sz = self.size_of(hl, cty, M_Q);
                let z = self.b.sint(32, 0);
                let ok = self.b.bin(BinOp::Gt, sz, z);
                self.branch_to(ok, have, other);
                let (p, pty) = self.place(*args.first()?)?;
                let v = if take {
                    self.agg(hl, cty, M_Q, AggOp::PopFront, elem, vec![])
                } else {
                    let q = self.fld(hl, cty, M_Q);
                    let z = self.b.sint(32, 0);
                    self.b.read(Place::Index(Box::new(q), z), elem)
                };
                let v = self.fit(v, pty);
                self.b.assign(p, v);
                if take {
                    self.bump(hl, cty, M_VER);
                }
                let one = self.b.sint(32, 1);
                self.b.assign(Place::Local(res), one);
                self.b.jump(done);
                self.b.switch_to(other);
                if blocking {
                    self.wait_ver(hl, cty, M_VER, check);
                } else {
                    self.b.jump(done);
                }
                self.b.switch_to(done);
                let r = self.b.read(Place::Local(res), int);
                Some(self.fit(r, ty))
            }
            _ => None,
        }
    }

    fn semaphore_method(
        &mut self,
        name: &str,
        hl: carc_ir::LocalId,
        cty: TypeId,
        args: &[Expression<'d>],
        ty: TypeId,
    ) -> Option<ValueId> {
        let int = self.int();
        let void = self.b.types().void();
        let count = |this: &mut Self| match args.first() {
            Some(&a) => {
                let v = this.expr(a);
                this.fit(v, int)
            }
            None => this.b.sint(32, 1),
        };
        match name {
            "put" => {
                let n = count(self);
                self.add_int(hl, cty, S_KEYS, n, false);
                self.bump(hl, cty, S_VER);
                Some(self.b.uint(1, 0))
            }
            "try_get" => {
                let n = count(self);
                let nl = self.b.local("n", int);
                self.b.assign(Place::Local(nl), n);
                let res = self.b.local("res", int);
                let zero = self.b.sint(32, 0);
                self.b.assign(Place::Local(res), zero);
                let (take, done) = (self.b.new_block(), self.b.new_block());
                let keys = self.rd_int(hl, cty, S_KEYS);
                let n = self.b.read(Place::Local(nl), int);
                let ok = self.b.bin(BinOp::Ge, keys, n);
                self.branch_to(ok, take, done);
                let n = self.b.read(Place::Local(nl), int);
                self.add_int(hl, cty, S_KEYS, n, true);
                self.bump(hl, cty, S_VER);
                let one = self.b.sint(32, 1);
                self.b.assign(Place::Local(res), one);
                self.b.jump(done);
                self.b.switch_to(done);
                let r = self.b.read(Place::Local(res), int);
                Some(self.fit(r, ty))
            }
            "get" => {
                let n = count(self);
                let nl = self.b.local("n", int);
                self.b.assign(Place::Local(nl), n);
                let tl = self.b.local("ticket", int);
                let (slow, check_head, head, check_keys, keys_ok, done) = (
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                    self.b.new_block(),
                );
                let (w_head, w_keys, try_fast) =
                    (self.b.new_block(), self.b.new_block(), self.b.new_block());
                // Fast path: keys fit and nobody is queued ahead (or the head wants more).
                let keys = self.rd_int(hl, cty, S_KEYS);
                let n = self.b.read(Place::Local(nl), int);
                let fits = self.b.bin(BinOp::Ge, keys, n);
                self.b.branch(fits, try_fast, slow);
                self.b.switch_to(try_fast);
                let sz = self.size_of(hl, cty, S_TICK);
                let z = self.b.sint(32, 0);
                let empty = self.b.bin(BinOp::Eq, sz, z);
                let (hd, take) = (self.b.new_block(), self.b.new_block());
                self.b.branch(empty, take, hd);
                self.b.switch_to(hd);
                let q = self.fld(hl, cty, S_REQ);
                let z = self.b.sint(32, 0);
                let head_req = self.b.read(Place::Index(Box::new(q), z), int);
                let n = self.b.read(Place::Local(nl), int);
                let gt = self.b.bin(BinOp::Gt, head_req, n);
                self.b.branch(gt, take, slow);
                self.b.switch_to(take);
                let n = self.b.read(Place::Local(nl), int);
                self.add_int(hl, cty, S_KEYS, n, true);
                self.bump(hl, cty, S_VER);
                self.b.jump(done);
                // Slow path: take a ticket.
                self.b.switch_to(slow);
                let t = self.rd_int(hl, cty, S_NEXT);
                self.b.assign(Place::Local(tl), t);
                let one = self.b.sint(32, 1);
                self.add_int(hl, cty, S_NEXT, one, false);
                let t = self.b.read(Place::Local(tl), int);
                self.agg(hl, cty, S_TICK, AggOp::PushBack, void, vec![t]);
                let n = self.b.read(Place::Local(nl), int);
                self.agg(hl, cty, S_REQ, AggOp::PushBack, void, vec![n]);
                self.bump(hl, cty, S_VER);
                self.b.jump(check_head);
                // Wait until our ticket is at the head.
                self.b.switch_to(check_head);
                let q = self.fld(hl, cty, S_TICK);
                let z = self.b.sint(32, 0);
                let hd_t = self.b.read(Place::Index(Box::new(q), z), int);
                let t = self.b.read(Place::Local(tl), int);
                let mine = self.b.bin(BinOp::Eq, hd_t, t);
                self.b.branch(mine, head, w_head);
                self.b.switch_to(w_head);
                self.wait_ver(hl, cty, S_VER, check_head);
                self.b.switch_to(head);
                self.b.jump(check_keys);
                // Wait until enough keys.
                self.b.switch_to(check_keys);
                let keys = self.rd_int(hl, cty, S_KEYS);
                let n = self.b.read(Place::Local(nl), int);
                let ok = self.b.bin(BinOp::Ge, keys, n);
                self.b.branch(ok, keys_ok, w_keys);
                self.b.switch_to(w_keys);
                self.wait_ver(hl, cty, S_VER, check_keys);
                self.b.switch_to(keys_ok);
                let n = self.b.read(Place::Local(nl), int);
                self.add_int(hl, cty, S_KEYS, n, true);
                self.agg(hl, cty, S_TICK, AggOp::PopFront, int, vec![]);
                self.agg(hl, cty, S_REQ, AggOp::PopFront, int, vec![]);
                self.bump(hl, cty, S_VER);
                self.b.jump(done);
                self.b.switch_to(done);
                Some(self.b.uint(1, 0))
            }
            _ => None,
        }
    }
}
