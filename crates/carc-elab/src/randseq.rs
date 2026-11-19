// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! `randsequence` (IEEE 1800-2023 18.17).
//!
//! Follows `V3RandSequence.cpp`: a production is a task whose body is its rules.
//!
//! * One rule: run it when its weight is not 0 (`IF(weight != 0, ...)`); several rules: a
//!   `randcase` over the rules' weights (default 1), all-zero weights are the `randcase` error.
//! * `if`/`case`/`repeat` productions are ordinary control flow; a code block is the statements
//!   of its block (`Symbol::statement_block_body`, BR-randseq-1).
//! * `return` leaves the current production; `break` leaves the whole `randsequence`.
//! * `rand join [(w)] a b ...` interleaves the first rule's items of the productions `a b ...`
//!   at random, keeping each production's order, with Verilator's repick algorithm: before each
//!   step the list picked last is kept with probability `w` (default 0.5) while it has steps left.
//!
//! Productions are inlined at their call site. A production that (directly or through others)
//! calls itself cannot be: it is lowered once as shared blocks of the enclosing body (a code block
//! reads and writes the surrounding variables, so it cannot become a separate function), a call
//! pushes a return id on a stack and jumps to the entry, and the production's exit pops the id and
//! switches to the block after the call (`RecState`). Each activation keeps its own arguments: a
//! call saves the formals on a per-formal stack and the return restores them (18.17.1, 18.17.6).

use crate::expr::{Lower, RandSeqRuleVars};
use carc_ir::{AggOp, BinOp, BlockId, CaseItem, CaseLabel, CaseMode, Const, LocalId, Op, Place};
use carc_ir::{SysFn, Terminator, Type, TypeId, UniqPrio, ValueId, WriteKind};
use std::collections::HashMap;
use sv_lang::{Expression, RandSeqProd, RandSeqProdKind, SourceSpan, Statement, Symbol, SymbolId};

/// One recursive production lowered once as shared blocks.
pub(crate) struct RecProd<'d> {
    sym: Symbol<'d>,
    entry: BlockId,
    ret_blk: BlockId,
    ret: Option<(LocalId, TypeId)>,
    /// The formals: place, type and the queue that keeps the caller's value across a call.
    formals: Vec<(Place, TypeId, LocalId)>,
    /// `(return id, block after the call)` of every call site.
    rets: Vec<(u64, BlockId)>,
}

/// The recursive productions of the `randsequence` statement being lowered.
#[derive(Default)]
pub(crate) struct RecState<'d> {
    prods: HashMap<SymbolId, RecProd<'d>>,
    /// Creation order (deterministic output).
    order: Vec<SymbolId>,
    /// Productions whose body is still to be emitted.
    pending: Vec<SymbolId>,
    /// The return-id stack (a queue of `u32`).
    stack: Option<LocalId>,
    next_id: u64,
}

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// Does production `p` reach itself through the productions its rules name?
    fn is_recursive(p: Symbol<'d>) -> bool {
        let mut seen: Vec<SymbolId> = Vec::new();
        let mut work = vec![p];
        while let Some(q) = work.pop() {
            let mut named: Vec<(Symbol<'d>, u32)> = Vec::new();
            for i in 0..q.randseq_rule_count() {
                for item in q.randseq_rule_prods(i) {
                    count_named(item, &mut named);
                }
            }
            for (t, _) in named {
                if t.id() == p.id() {
                    return true;
                }
                if !seen.contains(&t.id()) {
                    seen.push(t.id());
                    work.push(t);
                }
            }
        }
        false
    }

    fn rec_agg(
        &mut self,
        op: AggOp,
        q: LocalId,
        ty: carc_ir::TypeId,
        args: Vec<ValueId>,
    ) -> ValueId {
        self.b.emit(
            ty,
            Op::Agg {
                op,
                target: Place::Local(q),
                args,
                with: None,
            },
        )
    }

    fn queue_of(&mut self, elem: TypeId) -> TypeId {
        self.b.types().intern(Type::Queue { elem, bound: None })
    }

    /// A call of the recursive production `p`: save the caller's formals, bind the arguments, push a
    /// return id and jump to the shared body.
    fn call_recursive(
        &mut self,
        p: Symbol<'d>,
        args: &[Expression<'d>],
        sp: SourceSpan,
    ) -> Option<ValueId> {
        let id = p.id();
        let u32t = self.b.types().bits(32, false, false);
        let void = self.b.types().void();
        if !self.randseq_rec.prods.contains_key(&id) {
            let mut formals = Vec::new();
            for f in p.randseq_arguments() {
                let (place, ty) = self.sym_place(f, sp)?;
                let qty = self.queue_of(ty);
                let q = self.b.local("$prod_save", qty);
                formals.push((place, ty, q));
            }
            // 18.17.7: the variables that hold the values of the productions a rule names belong
            // to the activation too: a call saves them with the formals, the return restores them
            for i in 0..p.randseq_rule_count() {
                let Some(b) = p.randseq_rule_block(i) else {
                    continue;
                };
                let mut counts: Vec<(Symbol<'d>, u32)> = Vec::new();
                for item in p.randseq_rule_prods(i) {
                    count_named(item, &mut counts);
                }
                for (prod, _) in counts {
                    if prod.randseq_return_type().is_none_or(|t| t.is_void()) {
                        continue;
                    }
                    let var = b.members().find(|m| {
                        m.kind() == sv_lang_kinds::SymbolKind::Variable && m.name() == prod.name()
                    });
                    if let Some(v) = var
                        && let Some((place, ty)) = self.sym_place(v, sp)
                    {
                        let qty = self.queue_of(ty);
                        let q = self.b.local("$prod_save", qty);
                        formals.push((place, ty, q));
                    }
                }
            }
            let ret_ty = p
                .randseq_return_type()
                .filter(|t| !t.is_void())
                .and_then(|t| self.lty(&t).ok());
            let ret = ret_ty.map(|t| (self.b.local("$prod_ret", t), t));
            let (entry, ret_blk) = (self.b.new_block(), self.b.new_block());
            self.randseq_rec.prods.insert(
                id.clone(),
                RecProd {
                    sym: p,
                    entry,
                    ret_blk,
                    ret,
                    formals,
                    rets: Vec::new(),
                },
            );
            self.randseq_rec.order.push(id.clone());
            self.randseq_rec.pending.push(id.clone());
        }
        if self.randseq_rec.stack.is_none() {
            let qty = self.queue_of(u32t);
            self.randseq_rec.stack = Some(self.b.local("$prod_rets", qty));
        }
        let stack = self.randseq_rec.stack?;
        let (formals, entry, ret) = {
            let r = &self.randseq_rec.prods[&id];
            (r.formals.clone(), r.entry, r.ret)
        };
        // the actuals are read before any formal changes (they may name the caller's formals)
        let mut vals = Vec::new();
        for ((_, ty, _), actual) in formals.iter().zip(args) {
            let v = self.expr(*actual);
            vals.push(self.fit(v, *ty));
        }
        for (place, ty, q) in &formals {
            let cur = self.b.read(place.clone(), *ty);
            self.rec_agg(AggOp::PushBack, *q, void, vec![cur]);
        }
        for ((place, _, _), v) in formals.iter().zip(vals) {
            self.b.write(place.clone(), v, WriteKind::Blocking);
        }
        let rid = self.randseq_rec.next_id;
        self.randseq_rec.next_id += 1;
        let idv = self.b.uint(32, rid);
        self.rec_agg(AggOp::PushBack, stack, void, vec![idv]);
        let after = self.b.new_block();
        self.randseq_rec.prods.get_mut(&id)?.rets.push((rid, after));
        self.b.jump(entry);
        self.b.switch_to(after);
        ret.map(|(l, t)| self.b.read(Place::Local(l), t))
    }

    /// Emit the shared bodies of the recursive productions and their return dispatch. The current
    /// block is the sequence's end (already terminated); `exit` is the block `break` leaves to.
    fn finish_recursive(&mut self, exit: BlockId, sp: SourceSpan) {
        while let Some(id) = self.randseq_rec.pending.pop() {
            let (p, entry, ret_blk, ret) = {
                let r = &self.randseq_rec.prods[&id];
                (r.sym, r.entry, r.ret_blk, r.ret)
            };
            self.b.switch_to(entry);
            let (saved_exit, saved_ret) = (self.exit_blk, self.ret);
            self.exit_blk = Some(ret_blk);
            self.ret = ret;
            let saved_active = std::mem::take(&mut self.randseq_active);
            self.prod_body(p, sp);
            self.randseq_active = saved_active;
            self.exit_blk = saved_exit;
            self.ret = saved_ret;
            self.b.jump(ret_blk);
        }
        let u32t = self.b.types().bits(32, false, false);
        let order = self.randseq_rec.order.clone();
        let stack = self.randseq_rec.stack;
        for id in &order {
            let (ret_blk, formals, rets) = {
                let r = &self.randseq_rec.prods[id];
                (r.ret_blk, r.formals.clone(), r.rets.clone())
            };
            self.b.switch_to(ret_blk);
            for (place, ty, q) in &formals {
                let old = self.rec_agg(AggOp::PopBack, *q, *ty, vec![]);
                self.b.write(place.clone(), old, WriteKind::Blocking);
            }
            let Some(stack) = stack else { continue };
            let rid = self.rec_agg(AggOp::PopBack, stack, u32t, vec![]);
            let mut cases = Vec::new();
            for (n, blk) in &rets {
                let c = self.b.uint(32, *n);
                cases.push((
                    CaseLabel {
                        items: vec![CaseItem::Value(c)],
                    },
                    *blk,
                ));
            }
            self.b.terminate(Terminator::Switch {
                value: rid,
                cases,
                default: exit,
                mode: CaseMode::Case,
                check: UniqPrio::None,
            });
        }
    }

    /// At the sequence's exit (also reached by `break`): empty the stacks of the recursive calls.
    fn clear_recursive(&mut self) {
        let void = self.b.types().void();
        let mut qs: Vec<LocalId> = self.randseq_rec.stack.into_iter().collect();
        for id in &self.randseq_rec.order {
            qs.extend(self.randseq_rec.prods[id].formals.iter().map(|f| f.2));
        }
        for q in qs {
            self.rec_agg(AggOp::DeleteAll, q, void, vec![]);
        }
    }

    /// A `randsequence (start) ... endsequence` statement.
    pub(crate) fn randsequence(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let Some(first) = s.randsequence_first_production() else {
            return;
        };
        let exit = self.b.new_block();
        // `break` in a code block ends the whole sequence (18.17.6); a loop inside a code block
        // pushes its own entry on top.
        self.loops.push((exit, exit));
        let saved = self.randseq_active.clone();
        self.randseq_active.clear();
        let saved_rec = std::mem::take(&mut self.randseq_rec);
        let _ = self.run_production(first, &[], sp);
        self.randseq_active = saved;
        self.b.jump(exit);
        self.finish_recursive(exit, sp);
        self.loops.pop();
        self.b.switch_to(exit);
        self.clear_recursive();
        self.randseq_rec = saved_rec;
    }

    /// Inline production `p` called with `args`.
    fn run_production(
        &mut self,
        p: Symbol<'d>,
        args: &[Expression<'d>],
        sp: SourceSpan,
    ) -> Option<ValueId> {
        let id: SymbolId = p.id();
        if Self::is_recursive(p) {
            return self.call_recursive(p, args, sp);
        }
        if self.randseq_active.contains(&id) {
            self.unsup(
                sp,
                &format!("recursive randsequence production '{}'", p.name()),
            );
            return None;
        }
        for (formal, actual) in p.randseq_arguments().zip(args) {
            let Some((place, ty)) = self.sym_place(formal, actual.source_range()) else {
                continue;
            };
            let v = self.expr(*actual);
            let v = self.fit(v, ty);
            self.b.write(place, v, WriteKind::Blocking);
        }
        self.randseq_active.push(id);
        let exit = self.b.new_block();
        let (saved_exit, saved_ret) = (self.exit_blk, self.ret);
        self.exit_blk = Some(exit);
        // 18.17.7: a production with a return type keeps the value of its `return` in a local
        let ret_ty = p
            .randseq_return_type()
            .filter(|t| !t.is_void())
            .and_then(|t| self.lty(&t).ok());
        self.ret = ret_ty.map(|t| (self.b.local("$prod_ret", t), t));
        let ret_here = self.ret;

        self.prod_body(p, sp);

        self.b.jump(exit);
        self.b.switch_to(exit);
        self.exit_blk = saved_exit;
        self.ret = saved_ret;
        self.randseq_active.pop();
        ret_here.map(|(l, t)| self.b.read(Place::Local(l), t))
    }

    /// The rules of production `p`: one rule runs unless its weight is 0, several are a weighted pick.
    fn prod_body(&mut self, p: Symbol<'d>, sp: SourceSpan) {
        let n = p.randseq_rule_count();
        if n == 1 && p.randseq_rule_is_rand_join(0) {
            self.rand_join(p, sp);
        } else if n == 1 {
            self.rule_if_weighted(p, 0, sp);
        } else if n > 1 {
            let u = self.b.types().bits(32, false, false);
            let mut ws = Vec::new();
            for i in 0..n {
                ws.push(self.rule_weight(p, i, u));
            }
            self.weighted_pick(sp, &ws, &mut |l, i| l.rule(p, i as u32, sp));
        }
    }

    /// The weight of rule `i` as a `u32` (1 when it has none).
    fn rule_weight(&mut self, p: Symbol<'d>, i: u32, u: carc_ir::TypeId) -> ValueId {
        match p.randseq_rule_weight_expr(i) {
            Some(e) => {
                let w = self.expr(e);
                self.convert(w, u)
            }
            None => self.b.uint(32, 1),
        }
    }

    /// The only rule of a production: skipped when its weight is 0.
    fn rule_if_weighted(&mut self, p: Symbol<'d>, i: u32, sp: SourceSpan) {
        let Some(e) = p.randseq_rule_weight_expr(i) else {
            self.rule(p, i, sp);
            return;
        };
        let w = self.expr(e);
        let nz = self.cond_bit(w);
        let (run, done) = (self.b.new_block(), self.b.new_block());
        self.b.branch(nz, run, done);
        self.b.switch_to(run);
        self.rule(p, i, sp);
        self.b.jump(done);
        self.b.switch_to(done);
    }

    /// Rule `i` of `p`: the weight's code block, then the productions in order.
    fn rule(&mut self, p: Symbol<'d>, i: u32, sp: SourceSpan) {
        if let Some(b) = p.randseq_rule_block(i) {
            self.block_inits(b);
        }
        if let Some(cb) = p.randseq_rule_code_block(i) {
            self.code_block(cb);
        }
        // the variables slang declares for the values of the productions this rule names
        let mut counts: Vec<(Symbol<'d>, u32)> = Vec::new();
        for item in p.randseq_rule_prods(i) {
            count_named(item, &mut counts);
        }
        let mut vars = RandSeqRuleVars::new();
        if let Some(b) = p.randseq_rule_block(i) {
            for (prod, n) in counts {
                if prod.randseq_return_type().is_none_or(|t| t.is_void()) {
                    continue;
                }
                let var = b.members().find(|m| {
                    m.kind() == sv_lang_kinds::SymbolKind::Variable && m.name() == prod.name()
                });
                if let Some(v) = var {
                    vars.insert(prod.id(), (v, n, 0));
                }
            }
        }
        self.randseq_rules.push(vars);
        for item in p.randseq_rule_prods(i) {
            self.prod_item(item, sp);
        }
        self.randseq_rules.pop();
    }

    /// Keep the value `v` a production just returned in the rule's variable for it.
    fn keep_prod_value(&mut self, prod: Symbol<'d>, v: ValueId, sp: SourceSpan) {
        let Some((var, n, k)) = self
            .randseq_rules
            .last_mut()
            .and_then(|m| m.get_mut(&prod.id()))
            .map(|e| {
                e.2 += 1;
                (e.0, e.1, e.2)
            })
        else {
            return;
        };
        let Some((place, ty)) = self.sym_place(var, sp) else {
            return;
        };
        let (place, ety) = if n > 1 {
            // `v[1] .. v[n]`: the k-th occurrence in the rule
            let idx = self.b.uint(32, u64::from(k));
            match self.b.types().get(ty).clone() {
                carc_ir::Type::Unpacked { elem, .. } => (Place::Index(Box::new(place), idx), elem),
                _ => return,
            }
        } else {
            (place, ty)
        };
        let v = self.fit(v, ety);
        self.b.write(place, v, WriteKind::Blocking);
    }

    fn code_block(&mut self, cb: RandSeqProd<'d>) {
        let Some(blk) = cb.code_block_block() else {
            return;
        };
        self.block_inits(blk);
        if let Some(st) = blk.statement_block_body() {
            self.stmt(st);
        }
    }

    /// One element of a rule.
    fn prod_item(&mut self, item: RandSeqProd<'d>, sp: SourceSpan) {
        match item.kind() {
            RandSeqProdKind::Item => {
                if let Some(t) = item.item_target() {
                    let args: Vec<_> = item.item_args().collect();
                    if let Some(v) = self.run_production(t, &args, sp) {
                        self.keep_prod_value(t, v, sp);
                    }
                }
            }
            RandSeqProdKind::CodeBlock => self.code_block(item),
            RandSeqProdKind::IfElse => {
                let Some(c) = item.if_else_expr() else { return };
                let c = self.expr(c);
                let c = self.cond_bit(c);
                let (then_b, else_b, join) =
                    (self.b.new_block(), self.b.new_block(), self.b.new_block());
                self.b.branch(c, then_b, else_b);
                self.b.switch_to(then_b);
                if let Some(t) = item.if_else_if_item() {
                    self.prod_item(t, sp);
                }
                self.b.jump(join);
                self.b.switch_to(else_b);
                if item.if_else_has_else_item()
                    && let Some(e) = item.if_else_else_item()
                {
                    self.prod_item(e, sp);
                }
                self.b.jump(join);
                self.b.switch_to(join);
            }
            RandSeqProdKind::Repeat => self.repeat_prod(item, sp),
            RandSeqProdKind::Case => self.case_prod(item, sp),
        }
    }

    /// `repeat (n) item`: `n` is evaluated once.
    fn repeat_prod(&mut self, item: RandSeqProd<'d>, sp: SourceSpan) {
        let (Some(e), Some(body)) = (item.repeat_expr(), item.repeat_item()) else {
            return;
        };
        let t = self.b.types().bits(64, true, false);
        let v = self.expr(e);
        let Some(i) = self.bi(v) else {
            self.unsup(sp, "randsequence repeat count of this type");
            return;
        };
        let v = if i.four_state {
            let two = self.b.types().bits(i.width, i.signed, false);
            self.convert(v, two)
        } else {
            v
        };
        let v = self.convert(v, t);
        let l = self.b.local("repeat", t);
        self.b.write(Place::Local(l), v, WriteKind::Blocking);
        let (head, work, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let cur = self.b.read(Place::Local(l), t);
        let zero = self.b.sint(64, 0);
        let more = self.b.bin(BinOp::Gt, cur, zero);
        self.b.branch(more, work, done);
        self.b.switch_to(work);
        let one = self.b.sint(64, 1);
        let dec = self.b.bin(BinOp::Sub, cur, one);
        let dec = self.convert(dec, t);
        self.b.write(Place::Local(l), dec, WriteKind::Blocking);
        self.prod_item(body, sp);
        self.b.jump(head);
        self.b.switch_to(done);
    }

    /// `case (e) a, b : item ... default : item`: plain `case` equality at the common width.
    fn case_prod(&mut self, item: RandSeqProd<'d>, sp: SourceSpan) {
        let Some(subj) = item.case_expr() else { return };
        let sv = self.expr(subj);
        if self.bi(sv).is_none() {
            self.unsup(sp, "randsequence case on a non-integral value");
            return;
        }
        let join = self.b.new_block();
        let n = item.case_item_count();
        let mut w = self.b.info(sv).width;
        let mut sg = self.b.info(sv).signed;
        let mut fs = self.b.info(sv).four_state;
        for k in 0..n {
            for e in item.case_item_expressions(k) {
                if let Some(t) = self.expr_ty(e)
                    && let Some(i) = self.b.types().bits_info(t)
                {
                    w = w.max(i.width);
                    sg &= i.signed;
                    fs |= i.four_state;
                }
            }
        }
        let ct = self.b.types().bits(w, sg, fs);
        let sv = self.convert_as(sv, ct);
        let mut cases = Vec::new();
        let mut arms = Vec::new();
        for k in 0..n {
            let mut items = Vec::new();
            for e in item.case_item_expressions(k) {
                let v = self.expr_wild(e);
                let v = if self.is_bits(self.b.ty(v)) {
                    self.convert_as(v, ct)
                } else {
                    v
                };
                items.push(CaseItem::Value(v));
            }
            let blk = self.b.new_block();
            cases.push((CaseLabel { items }, blk));
            arms.push((blk, item.case_item_item(k)));
        }
        let default = if item.case_has_default_item() {
            self.b.new_block()
        } else {
            join
        };
        self.b.terminate(Terminator::Switch {
            value: sv,
            cases,
            default,
            mode: CaseMode::Case,
            check: UniqPrio::None,
        });
        for (blk, it) in arms {
            self.b.switch_to(blk);
            if let Some(it) = it {
                self.prod_item(it, sp);
            }
            self.b.jump(join);
        }
        if item.case_has_default_item() {
            self.b.switch_to(default);
            if let Some(d) = item.case_default_item() {
                self.prod_item(d, sp);
            }
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// `rand join` over the first rule of each production in `p`'s only rule.
    fn rand_join(&mut self, p: Symbol<'d>, sp: SourceSpan) {
        if let Some(b) = p.randseq_rule_block(0) {
            self.block_inits(b);
        }
        if let Some(cb) = p.randseq_rule_code_block(0) {
            self.code_block(cb);
        }
        // The steps of each listed production: its first rule's elements.
        let mut lists: Vec<Vec<RandSeqProd<'d>>> = Vec::new();
        for item in p.randseq_rule_prods(0) {
            let Some(t) = item
                .item_target()
                .filter(|_| item.kind() == RandSeqProdKind::Item)
            else {
                self.unsup(sp, "randsequence rand join of a non-production element");
                return;
            };
            if t.randseq_rule_count() > 1 {
                self.unsup(
                    sp,
                    "randsequence rand join of a production with several rules",
                );
                return;
            }
            lists.push(t.randseq_rule_prods(0).collect());
        }
        let u32t = self.b.types().bits(32, false, false);
        let u1 = self.b.types().bits(1, false, false);
        let one = self.b.uint(32, 1);
        let zero = self.b.uint(32, 0);
        let t1 = self.b.uint(1, 1);
        let f1 = self.b.uint(1, 0);
        let repick = self.b.local("_Vjoin_repick", u1);
        let picked = self.b.local("_Vjoin_picked_elist", u32t);
        let sel = self.b.local("_Vjoin_sel_elist", u32t);
        let elig = self.b.local("_Vjoin_nlists_eligible", u32t);
        let nleft: Vec<_> = (0..lists.len())
            .map(|i| self.b.local(&format!("_Vjoin_nleft_{i}"), u32t))
            .collect();
        self.b.write(Place::Local(repick), t1, WriteKind::Blocking);
        for (l, steps) in nleft.iter().zip(&lists) {
            let n = self.b.uint(32, steps.len() as u64);
            self.b.write(Place::Local(*l), n, WriteKind::Blocking);
        }
        // The threshold above which a fresh random draw forces a repick: 0xffffffff * weight.
        let u64t = self.b.types().bits(64, false, false);
        let real = self.b.types().real();
        let weight = match p.randseq_rule_rand_join_expr(0) {
            Some(e) => {
                let w = self.expr(e);
                let wt = self.b.ty(w);
                if self.b.types().bits_info(wt).is_some() {
                    self.b.emit(real, carc_ir::Op::IntToReal(w))
                } else {
                    w
                }
            }
            None => self.b.konst(real, Const::Real(0.5)),
        };
        let max = self.b.konst(real, Const::Real(f64::from(u32::MAX)));
        let scaled = self.b.emit(
            real,
            carc_ir::Op::RealBin(carc_ir::RealBinOp::Mul, weight, max),
        );
        let thr = self.b.emit(u64t, carc_ir::Op::RealToInt(scaled));

        let (head, done) = (self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        // LRM 18.17.5: every step picks among the lists with a weight that favours the longer
        // (ratio 1.0) or the shorter (ratio 0.0) remaining sequence. Verilator reads the ratio as the
        // probability of staying with the last list, which is the opposite end of the scale
        // (`--verilator-compat` keeps that).
        let lrm = self.cx.mode.lrm_strict;
        if lrm {
            self.b.write(Place::Local(repick), t1, WriteKind::Blocking);
        } else {
            let r = self.sys_emit(u32t, SysFn::Urandom, vec![]);
            let r64 = self.convert(r, u64t);
            let over = self.b.bin(BinOp::Gt, r64, thr);
            let (set, after) = (self.b.new_block(), self.b.new_block());
            self.b.branch(over, set, after);
            self.b.switch_to(set);
            self.b.write(Place::Local(repick), t1, WriteKind::Blocking);
            self.b.jump(after);
            self.b.switch_to(after);
        }

        let rp = self.b.read(Place::Local(repick), u1);
        let (pick, keep) = (self.b.new_block(), self.b.new_block());
        self.b.branch(rp, pick, keep);
        self.b.switch_to(pick);
        self.b.write(Place::Local(elig), zero, WriteKind::Blocking);
        for l in &nleft {
            let n = self.b.read(Place::Local(*l), u32t);
            let live = self.b.bin(BinOp::Ne, n, zero);
            let live = self.convert(live, u32t);
            let e = self.b.read(Place::Local(elig), u32t);
            let sum = self.b.bin(BinOp::Add, e, live);
            let sum = self.convert(sum, u32t);
            self.b.write(Place::Local(elig), sum, WriteKind::Blocking);
        }
        let e = self.b.read(Place::Local(elig), u32t);
        let none = self.b.bin(BinOp::Eq, e, zero);
        let (finish, choose) = (self.b.new_block(), self.b.new_block());
        self.b.branch(none, finish, choose);
        self.b.switch_to(finish);
        self.b.jump(done);
        self.b.switch_to(choose);
        let r2 = self.sys_emit(u32t, SysFn::Urandom, vec![]);
        let pk = if lrm {
            // weight_i = ratio * n_i + (1 - ratio) * (longest + 1 - n_i), in thousandths; the list
            // is the one whose cumulative weight first exceeds the draw
            let w1000 = self.b.konst(real, Const::Real(1000.0));
            let wr = self.b.emit(
                real,
                carc_ir::Op::RealBin(carc_ir::RealBinOp::Mul, weight, w1000),
            );
            let half = self.b.konst(real, Const::Real(0.5));
            let wr = self.b.emit(
                real,
                carc_ir::Op::RealBin(carc_ir::RealBinOp::Add, wr, half),
            );
            let wi = self.b.emit(u64t, carc_ir::Op::RealToInt(wr));
            let wi = self.convert(wi, u32t);
            let k1000 = self.b.uint(32, 1000);
            let inv = self.b.bin(BinOp::Sub, k1000, wi);
            let inv = self.convert(inv, u32t);
            let longest = lists.iter().map(Vec::len).max().unwrap_or(0) as u64 + 1;
            let top = self.b.uint(32, longest);
            let mut ws = Vec::new();
            let mut lives = Vec::new();
            for l in &nleft {
                let n = self.b.read(Place::Local(*l), u32t);
                let live = self.b.bin(BinOp::Ne, n, zero);
                let live = self.convert(live, u32t);
                let a = self.b.bin(BinOp::Mul, wi, n);
                let a = self.convert(a, u32t);
                let rem = self.b.bin(BinOp::Sub, top, n);
                let rem = self.convert(rem, u32t);
                let c = self.b.bin(BinOp::Mul, inv, rem);
                let c = self.convert(c, u32t);
                let sum = self.b.bin(BinOp::Add, a, c);
                let sum = self.convert(sum, u32t);
                let wt = self.b.bin(BinOp::Mul, live, sum);
                ws.push(self.convert(wt, u32t));
                lives.push(live);
            }
            let mut total = zero;
            for wt in &ws {
                let t = self.b.bin(BinOp::Add, total, *wt);
                total = self.convert(t, u32t);
            }
            let draw = self.b.bin(BinOp::Mod, r2, total);
            let draw = self.convert(draw, u32t);
            let mut pk = one;
            let mut cum = zero;
            // the pick counts live lists only (as the uniform pick below does)
            for (wt, live) in ws.iter().zip(&lives).take(ws.len().saturating_sub(1)) {
                let c = self.b.bin(BinOp::Add, cum, *wt);
                cum = self.convert(c, u32t);
                let le = self.b.bin(BinOp::Le, cum, draw);
                let le = self.convert(le, u32t);
                let le = self.b.bin(BinOp::Mul, le, *live);
                let le = self.convert(le, u32t);
                let p = self.b.bin(BinOp::Add, pk, le);
                pk = self.convert(p, u32t);
            }
            pk
        } else {
            let m = self.b.bin(BinOp::Mod, r2, e);
            let m = self.convert(m, u32t);
            let pk = self.b.bin(BinOp::Add, one, m);
            self.convert(pk, u32t)
        };
        self.b.write(Place::Local(picked), pk, WriteKind::Blocking);
        self.b.write(Place::Local(repick), f1, WriteKind::Blocking);
        self.b.jump(keep);
        self.b.switch_to(keep);

        let pk = self.b.read(Place::Local(picked), u32t);
        self.b.write(Place::Local(sel), pk, WriteKind::Blocking);
        for (i, steps) in lists.iter().enumerate() {
            let n = self.b.read(Place::Local(nleft[i]), u32t);
            let live = self.b.bin(BinOp::Ne, n, zero);
            let (here, next) = (self.b.new_block(), self.b.new_block());
            self.b.branch(live, here, next);
            self.b.switch_to(here);
            let s = self.b.read(Place::Local(sel), u32t);
            let s = self.b.bin(BinOp::Sub, s, one);
            let s = self.convert(s, u32t);
            self.b.write(Place::Local(sel), s, WriteKind::Blocking);
            let hit = self.b.bin(BinOp::Eq, s, zero);
            let (run, skip) = (self.b.new_block(), self.b.new_block());
            self.b.branch(hit, run, skip);
            self.b.switch_to(run);
            // The step still to run is the `nleft`'th from the end of the list.
            let total = steps.len() as u64;
            let n = self.b.read(Place::Local(nleft[i]), u32t);
            for (j, step) in steps.iter().enumerate() {
                let want = self.b.uint(32, total - j as u64);
                let is = self.b.bin(BinOp::Eq, n, want);
                let (go, onward) = (self.b.new_block(), self.b.new_block());
                self.b.branch(is, go, onward);
                self.b.switch_to(go);
                self.prod_item(*step, sp);
                self.b.jump(onward);
                self.b.switch_to(onward);
            }
            let n = self.b.read(Place::Local(nleft[i]), u32t);
            let n = self.b.bin(BinOp::Sub, n, one);
            let n = self.convert(n, u32t);
            self.b.write(Place::Local(nleft[i]), n, WriteKind::Blocking);
            let empty = self.b.bin(BinOp::Eq, n, zero);
            let (mark, cont) = (self.b.new_block(), self.b.new_block());
            self.b.branch(empty, mark, cont);
            self.b.switch_to(mark);
            self.b.write(Place::Local(repick), t1, WriteKind::Blocking);
            self.b.jump(cont);
            self.b.switch_to(cont);
            self.b.jump(head);
            self.b.switch_to(skip);
            self.b.jump(next);
            self.b.switch_to(next);
        }
        self.b.jump(head);
        self.b.switch_to(done);
    }
}

/// The productions the element `item` names (in syntax order, through `if`, `repeat` and `case`),
/// with how many times each is named.
fn count_named<'d>(item: RandSeqProd<'d>, out: &mut Vec<(Symbol<'d>, u32)>) {
    let mut add = |t: Symbol<'d>| match out.iter_mut().find(|(s, _)| s.id() == t.id()) {
        Some(e) => e.1 += 1,
        None => out.push((t, 1)),
    };
    match item.kind() {
        RandSeqProdKind::Item => {
            if let Some(t) = item.item_target() {
                add(t);
            }
        }
        RandSeqProdKind::CodeBlock => {}
        RandSeqProdKind::IfElse => {
            if let Some(t) = item.if_else_if_item() {
                count_named(t, out);
            }
            if item.if_else_has_else_item()
                && let Some(e) = item.if_else_else_item()
            {
                count_named(e, out);
            }
        }
        RandSeqProdKind::Repeat => {
            if let Some(b) = item.repeat_item() {
                count_named(b, out);
            }
        }
        RandSeqProdKind::Case => {
            for k in 0..item.case_item_count() {
                if let Some(it) = item.case_item_item(k) {
                    count_named(it, out);
                }
            }
            if item.case_has_default_item()
                && let Some(d) = item.case_default_item()
            {
                count_named(d, out);
            }
        }
    }
}
