// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Statement lowering.
//!
//! Each statement appends to the builder's current block; control flow creates blocks. After a
//! terminating statement (`return`, `break`, `continue`) lowering continues in a fresh block that
//! nothing jumps to, so later statements never overwrite a terminator.

use crate::codecov::SiteKind;
use crate::expr::Lower;
use carc_ir::BodyBuilder;
use carc_ir::{
    Arg, BinOp, CaseItem, CaseLabel, CaseMode, Const, Place, Severity, SysFn, Terminator, UniqPrio,
    ValueId, WriteKind,
};
use std::collections::HashSet;
use sv_lang::{CaseStatementCondition, Expression, Statement, SymbolId, UniquePriorityCheck};
use sv_lang_kinds::{
    ExpressionKind as EK, StatementKind as SK, SymbolKind as YK, TimingControlKind as TK,
};

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// `assign lhs = rhs;`
    pub(crate) fn cont_assign(&mut self, a: Expression<'d>, delay: Option<sv_lang::SemNode<'d>>) {
        // Only plain and rise/fall delays are modelled; other forms are left undelayed.
        if let Some(n) = delay
            && n.as_timing_control()
                .is_some_and(|t| matches!(t.kind(), TK::Delay | TK::Delay3))
        {
            self.cont_delay = self.delay_amount_of(n, a.source_range());
            self.cont_delays = self.delay_list_of(n);
        }
        // A variable index in the target is an error to slang and accepted by Verilator
        // (t_tri_select `assign W[A1] = ...`): the assignment is wrapped in an `Invalid` node.
        let a = if a.kind() == EK::Invalid {
            a.invalid_child().unwrap_or(a)
        } else {
            a
        };
        self.reset_net_driver_for_dyn_select(a);
        if let Some(ty) = self.expr_ty(a) {
            self.expr4 = self.cx.expr4_item();
            self.assign_expr(a, ty);
            self.expr4 = false;
        }
    }

    /// `assign W[i] = ...` with a variable index: the process drives one bit of `W`, a different
    /// one each time `i` changes. Its driver value starts from all-Z on every evaluation, or the
    /// bit it drove for the previous index would stay driven (t_tri_select).
    fn reset_net_driver_for_dyn_select(&mut self, a: Expression<'d>) {
        let Some(&lhs) = a.operands().first() else {
            return;
        };
        let dynamic = match lhs.kind() {
            EK::ElementSelect => lhs.selector().is_some_and(|i| Self::const_i64(i).is_none()),
            EK::RangeSelect => {
                lhs.range_selection_kind().unwrap_or(0) != 0
                    && lhs
                        .range_left()
                        .is_some_and(|i| Self::const_i64(i).is_none())
            }
            _ => false,
        };
        if !dynamic || !self.cx.mode.nets4 {
            return;
        }
        let Some(base) = lhs.select_value() else {
            return;
        };
        let Some((p, pty)) = self.place(base) else {
            return;
        };
        let Some(info) = self.b.types().bits_info(pty).filter(|i| i.four_state) else {
            return;
        };
        let z = self.b.lit(&format!(
            "{}'b{}",
            info.width,
            "z".repeat(info.width as usize)
        ));
        self.b.write(p, z, WriteKind::Blocking);
    }

    fn dead_block(&mut self) {
        let b = self.b.new_block();
        self.b.switch_to(b);
    }

    fn cond_of(&mut self, e: Expression<'d>) -> ValueId {
        let v = self.expr(e);
        self.cond_bit(v)
    }

    /// Initialise the variables declared directly in a block.
    pub(crate) fn block_inits(&mut self, blk: sv_lang::Symbol<'d>) {
        self.block_checkers(blk);
        for m in blk.members() {
            if m.kind() != YK::Variable {
                continue;
            }
            self.alloc_box(m);
            let Some(init) = m.initializer() else {
                continue;
            };
            if !self.inited.insert(m.id()) {
                continue;
            }
            // A static local of a subroutine lives in the definition and took its initialiser
            // once, at time 0.
            if self.cx.info().var_of.contains_key(&m.id())
                || self.cx.pkgs.vars.contains_key(&m.id())
                || self.cx.classes.stat.contains_key(&m.id())
            {
                continue;
            }
            let Some((p, ty)) = self.sym_place(m, init.source_range()) else {
                continue;
            };
            let v = self.expr(init);
            let v = self.fit(v, ty);
            self.b.write(p, v, WriteKind::Blocking);
        }
    }

    /// An automatic local passed to a `ref` formal lives in a box object created each time its
    /// declaration is reached (LRM 13.5.2: the callee holds a reference to the variable).
    fn alloc_box(&mut self, m: sv_lang::Symbol<'d>) {
        let Some(&(cty, vty)) = self.cx.classes.boxed.get(&m.id()) else {
            return;
        };
        let ty = m
            .declared_type()
            .or_else(|| m.value_type())
            .and_then(|t| self.lty(&t).ok());
        if ty != Some(vty) {
            return;
        }
        let fresh = match self.boxes.get(&m.id()) {
            Some(&(h, _, _)) => h,
            None => self.b.local(&format!("$box_{}", m.name()), cty),
        };
        let o = self.b.emit(
            cty,
            carc_ir::Op::New {
                ty: cty,
                args: vec![],
            },
        );
        self.b.assign(carc_ir::Place::Local(fresh), o);
        self.boxes.insert(m.id(), (fresh, cty, vty));
    }

    /// The scope number of the named block `blk` (statement `s`) if `disable` needs the
    /// interpreter's help to leave it: a disable that runs in a fork branch, or a block that
    /// forks threads which the disable must end (LRM 9.6.2).
    fn scope_of(&mut self, blk: SymbolId, s: Statement<'d>) -> Option<u32> {
        let (all, in_fork) = self.disable_scan.as_ref()?;
        if !(in_fork.contains(&blk)
            || (all.contains(&blk) && has_fork(s))
            || self.ext_disabled().contains(&blk))
        {
            return None;
        }
        Some(self.scope_id(blk))
    }

    /// Named blocks of this definition that a `disable` outside them names (LRM 9.6.2: the
    /// block may be running in another process).
    fn ext_disabled(&mut self) -> &HashSet<SymbolId> {
        if self.cx.ext_disabled.is_none() {
            let mut out = HashSet::new();
            let mut members = Vec::new();
            crate::defs::flatten(self.cx.info().body, "", &mut members);
            for (m, _) in members {
                if matches!(m.kind(), YK::ProceduralBlock | YK::Subroutine)
                    && let Some(b) = m.body()
                {
                    scan_outside_disables(b, &mut Vec::new(), &mut out);
                }
            }
            self.cx.ext_disabled = Some(out);
        }
        self.cx.ext_disabled.as_ref().expect("set above")
    }

    fn scope_id(&mut self, blk: SymbolId) -> u32 {
        let n = self.cx.scope_ids.len() as u32;
        *self.cx.scope_ids.entry(blk).or_insert(n)
    }

    pub(crate) fn stmt(&mut self, s: Statement<'d>) {
        if self.disable_scan.is_none() {
            let (mut all, mut in_fork, mut fork_blocks) =
                (HashSet::new(), HashSet::new(), HashSet::new());
            scan_disables(s, false, &mut all, &mut in_fork, &mut fork_blocks);
            // a block inside a fork branch that is disabled from outside the branch
            in_fork.extend(all.intersection(&fork_blocks).cloned());
            // a block disabled by another process or subroutine (LRM 9.6.2)
            if !self.cx.in_class {
                let ext = self.cx.external_disables().clone();
                all.extend(ext.iter().cloned());
                in_fork.extend(ext.iter().cloned());
            }
            self.disable_scan = Some((all, in_fork));
        }
        self.set_loc(s.source_range());
        match s.kind() {
            SK::Empty | SK::VariableDeclaration => {}
            SK::List => {
                for c in statements_all(s) {
                    self.stmt(c);
                }
            }
            SK::Block => {
                let named = s.block_symbol().filter(|b| !b.name().is_empty());
                let scope = named.and_then(|b| self.scope_of(b.id(), s));
                let is_fork = s
                    .block_kind()
                    .is_some_and(|k| k != sv_lang::StatementBlockKind::Sequential);
                // A block the interpreter must be able to leave: enter it as a scope.
                let scoped = scope.map(|id| {
                    let (body, x) = (self.b.new_block(), self.b.new_block());
                    self.b.terminate(Terminator::ScopeEnter {
                        scope: id,
                        body,
                        exit: x,
                    });
                    self.b.switch_to(body);
                    x
                });
                if is_fork {
                    let k = s.block_kind().expect("fork kind");
                    self.fork(s, k);
                    if let Some(x) = scoped {
                        self.b.jump(x);
                        self.b.switch_to(x);
                        let vt = self.b.types().void();
                        self.b
                            .emit(vt, carc_ir::Op::ScopeLeave(scope.expect("scope")));
                    }
                    return;
                }
                if let Some(blk) = s.block_symbol() {
                    self.block_inits(blk);
                }
                let exit = match (named, scoped) {
                    (_, Some(x)) => Some(x),
                    (Some(_), None) => Some(self.b.new_block()),
                    _ => None,
                };
                if let (Some(b), Some(x)) = (named, exit) {
                    self.named_blocks.push((b.id(), x, scope.is_some()));
                }
                if let Some(b) = named {
                    self.m_path.push(b.name().to_string());
                }
                // `label: cover ...` arrives as a named block holding only the directive.
                let kids = statements_all(s);
                let lone = kids
                    .iter()
                    .filter(|c| !matches!(c.kind(), SK::Empty | SK::VariableDeclaration))
                    .count()
                    == 1;
                for c in kids {
                    if let (Some(b), true) = (named, lone)
                        && matches!(c.kind(), SK::ImmediateAssertion | SK::ConcurrentAssertion)
                    {
                        self.cover_label = Some(b.name().to_string());
                        self.assert_label = Some(b.name().to_string());
                    }
                    self.stmt(c);
                    self.cover_label = None;
                    self.assert_label = None;
                }
                if named.is_some() {
                    self.m_path.pop();
                }
                if let Some(x) = exit {
                    self.named_blocks.pop();
                    self.b.jump(x);
                    self.b.switch_to(x);
                    if let Some(id) = scope {
                        let vt = self.b.types().void();
                        self.b.emit(vt, carc_ir::Op::ScopeLeave(id));
                    }
                }
            }
            SK::DisableFork => {
                self.set_loc(s.source_range());
                let vt = self.b.types().void();
                self.b
                    .emit(vt, carc_ir::Op::Disable(carc_ir::Target::ForkChildren));
            }
            SK::WaitFork => {
                let resume = self.b.new_block();
                self.b.terminate(Terminator::WaitFork { resume });
                self.b.switch_to(resume);
            }
            SK::Disable => self.disable(s),
            SK::ExpressionStatement => {
                if let Some(e) = s.expr() {
                    self.expr(e);
                }
            }
            SK::Conditional => self.conditional(s),
            SK::Case => self.case(s),
            SK::PatternCase => self.pattern_case(s),
            SK::ForLoop => self.for_loop(s),
            SK::WhileLoop => {
                let (Some(c), Some(body)) = (s.condition(), s.body()) else {
                    return;
                };
                self.loop_shape(Some(c), None, body, false, None);
            }
            SK::DoWhileLoop => {
                let (Some(c), Some(body)) = (s.condition(), s.body()) else {
                    return;
                };
                self.loop_shape(Some(c), None, body, true, None);
            }
            SK::ForeverLoop => {
                let Some(body) = s.body() else { return };
                self.loop_shape(None, None, body, false, None);
            }
            SK::RepeatLoop => self.repeat(s),
            SK::ForeachLoop => self.foreach(s),
            SK::Wait => self.wait_cond(s),
            SK::Return => {
                if let (Some(e), Some((l, t))) = (s.expr(), self.ret) {
                    let v = self.expr(e);
                    let v = self.fit(v, t);
                    self.b.write(Place::Local(l), v, WriteKind::Blocking);
                } else if let Some(e) = s.expr() {
                    self.expr(e);
                }
                if let Some(x) = self.exit_blk {
                    self.b.jump(x);
                } else {
                    self.b.ret(None);
                }
                self.dead_block();
            }
            SK::Break => {
                if let Some(&(brk, _)) = self.loops.last() {
                    self.b.jump(brk);
                } else {
                    self.unsup(s.source_range(), "break outside a loop");
                }
                self.dead_block();
            }
            SK::Continue => {
                if let Some(&(_, cont)) = self.loops.last() {
                    self.b.jump(cont);
                } else {
                    self.unsup(s.source_range(), "continue outside a loop");
                }
                self.dead_block();
            }
            SK::RandCase => self.randcase(s),
            SK::RandSequence => self.randsequence(s),
            SK::Timed => self.timed(s),
            SK::EventTrigger => self.event_trigger(s),
            SK::WaitOrder => self.wait_order(s),
            SK::ProceduralAssign => self.proc_assign(s),
            SK::ProceduralDeassign => self.proc_deassign(s),
            SK::ImmediateAssertion => self.immediate_assert(s),
            SK::ConcurrentAssertion => self.concurrent_assert(s),
            SK::ProceduralChecker => self.procedural_checker(s),
            // slang demotes a statement it binds with only a warning to an invalid one, and every
            // enclosing block with it: `force a.b[g].c = 1` of a variable select (Caliptra tb
            // services, BadProceduralForce) is accepted by Verilator. Elaboration runs only when
            // slang reported no error, so the original statement is lowered.
            SK::Invalid if s.invalid_child().is_some() => {
                if let Some(c) = s.invalid_child() {
                    self.stmt(c);
                }
            }
            k => self.unsup(s.source_range(), &format!("{k:?} statement")),
        }
    }

    /// `disable name`: leaving an enclosing named block or the current subroutine is a jump.
    fn disable(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let Some(sym) = s.disable_target().and_then(|t| t.referenced_symbol()) else {
            self.unsup(sp, "disable target");
            return;
        };
        let id = sym.id();
        // The scope numbers belong to one definition: a block of another instance (a hierarchical
        // `disable`) cannot be named by this body's numbering.
        if !self.cx.in_class
            && sym.kind() == YK::StatementBlock
            && let Some(owner) = std::iter::successors(sym.parent(), |p| p.parent())
                .find(|p| p.kind() == YK::InstanceBody)
            && owner.id() != self.cx.info().body.id()
        {
            self.unsup(sp, "disable of a block of another instance");
            return;
        }
        // `disable a1;` of a block holding deferred assertions: their pending reports are flushed
        // (16.4.4), whether or not the block is also entered as a scope.
        if let Some(pends) = self.cx.deferred_labels.get(&id).cloned() {
            for p in pends {
                let z = self.b.uint(32, 0);
                self.b.assign(Place::Var(p), z);
            }
        }
        let vt = self.b.types().void();
        let enclosing = self
            .named_blocks
            .iter()
            .rev()
            .find(|(b, ..)| *b == id)
            .map(|&(_, x, scoped)| (x, scoped));
        let scoped_in_fork = self
            .disable_scan
            .as_ref()
            .is_some_and(|(_, in_fork)| in_fork.contains(&id));
        if let Some((x, true)) = enclosing {
            // A scoped block: the interpreter ends the threads it forked and moves this thread
            // to the exit.
            let sid = self.scope_id(id);
            self.b
                .emit(vt, carc_ir::Op::Disable(carc_ir::Target::Scope(sid)));
            self.b.jump(x);
            self.dead_block();
        } else if let Some((x, false)) = enclosing {
            self.b.jump(x);
            self.dead_block();
        } else if self.func_sym.as_ref() == Some(&id)
            && self.fork_depth == 0
            && let Some(x) = self.exit_blk
        {
            self.b.jump(x);
            self.dead_block();
        } else if let Some(&fid) = self.cx.info().funcs.get(&id) {
            // A task or function activation, possibly running in another thread; from inside
            // a fork branch of that very task the branch ends too.
            self.b
                .emit(vt, carc_ir::Op::Disable(carc_ir::Target::Func(fid)));
        } else if scoped_in_fork
            || self.cx.scope_ids.contains_key(&id)
            || self.ext_disabled().contains(&id)
        {
            // A block of this or another fork branch, or one that was left (its forked
            // threads may still run), entered as a scope.
            let sid = self.scope_id(id);
            self.b
                .emit(vt, carc_ir::Op::Disable(carc_ir::Target::Scope(sid)));
        } else if self.cx.deferred_labels.contains_key(&id) {
            // `disable a1;` of a block holding deferred assertions: nothing else to do (above).
        } else if sym.kind() == sv_lang_kinds::SymbolKind::StatementBlock {
            // A block this thread already left (and nobody else runs in): no effect (LRM 9.6.2).
        } else {
            self.unsup(sp, "disable of a block outside the current thread");
        }
    }

    /// `-> ev` / `->> ev`. `Statement::expr()` is empty for these (BR-elab-4); the target is the
    /// expression child of the statement's semantic node.
    /// `assign v = e;` / `force v = e;` (the child expression is the assignment).
    fn proc_assign(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let Some(a) = s
            .as_sem_node()
            .children()
            .into_iter()
            .find_map(|n| n.as_expression())
        else {
            self.unsup(sp, "procedural assign without an assignment");
            return;
        };
        let ops = a.operands();
        let (Some(&lhs), Some(&rhs)) = (ops.first(), ops.get(1)) else {
            self.unsup(sp, "procedural assign operands");
            return;
        };
        let Some((p, pty)) = self.place(lhs) else {
            return;
        };
        let v = self.expr(rhs);
        let v = self.fit(v, pty);
        self.set_loc(sp);
        let is_force = s.procedural_assign_is_force();
        if self
            .follow_force(lhs, rhs, p.clone(), v, !is_force)
            .is_some()
        {
            return;
        }
        let kind = if is_force || self.cx.mode.lrm_strict {
            WriteKind::Force
        } else {
            WriteKind::ProcAssign
        };
        self.b.write(p, v, kind);
    }

    /// `deassign v;` / `release v;`
    fn proc_deassign(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let Some(t) = s
            .as_sem_node()
            .children()
            .into_iter()
            .find_map(|n| n.as_expression())
        else {
            self.unsup(sp, "deassign without a target");
            return;
        };
        let Some((p, pty)) = self.place(t) else {
            return;
        };
        self.set_loc(sp);
        // The written value is ignored; the current value has the right type.
        let z = if matches!(p, carc_ir::Place::Concat(_)) {
            let v = self.expr(t);
            self.fit(v, pty)
        } else {
            self.b.read(p.clone(), pty)
        };
        let is_release = s.procedural_deassign_is_release();
        self.follow_release(t, !is_release);
        // `deassign` ends the force-write of the `assign`, unless a `force` is still in effect.
        let lrm = self.cx.mode.lrm_strict;
        let fon = if is_release || !lrm {
            None
        } else {
            self.force_fon_of(t)
        };
        if let Some(fon) = fon {
            let i32t = self.b.types().bits(32, true, false);
            let f = self.b.read(carc_ir::Place::Var(fon), i32t);
            let zero = self.b.sint(32, 0);
            let off = self.b.bin(carc_ir::BinOp::Eq, f, zero);
            self.when(off, |lw| {
                lw.b.write(p, z, WriteKind::Release);
            });
        } else if is_release || lrm {
            self.b.write(p, z, WriteKind::Release);
        } else {
            self.b.write(p, z, WriteKind::ProcDeassign);
        }
    }

    /// `wait_order (e0, e1, ...) [then] [else fail]` (LRM 15.5.4): wait for the events to trigger
    /// in the order written. Each wake-up looks at which events are `.triggered` and not yet
    /// counted: the expected one advances the position (the last one succeeds), a later one fails
    /// at once, an earlier one (a repeat) is ignored. Only the first event can rely on the
    /// persistent `triggered` state: one already triggered in the time step the statement
    /// starts in counts as occurred, the others do not.
    fn wait_order(&mut self, s: Statement<'d>) {
        use carc_ir::{BinOp, Edge, EventExpr, EventTerm, Op, Place, SysFn, UnOp};
        let sp = s.source_range();
        let evs = s.wait_order_events();
        let mut places = Vec::new();
        for e in &evs {
            match self.ev_object(*e) {
                Some((p, _, _)) => places.push(p),
                None => {
                    self.unsup(sp, "wait_order event");
                    return;
                }
            }
        }
        let n = places.len();
        if n == 0 {
            return;
        }
        let bit = self.b.types().bits(1, false, false);
        let int = self.b.types().bits(32, true, false);
        let t64 = self.b.types().bits(64, false, false);
        self.set_loc(sp);
        let exp = self.b.local("$wo_exp", int);
        let z = self.b.sint(32, 0);
        self.b.assign(Place::Local(exp), z);
        let tstart = self.b.local("$wo_t", t64);
        let now = self.sys_emit(t64, SysFn::Time, vec![]);
        self.b.assign(Place::Local(tstart), now);
        let seen: Vec<_> = (0..n)
            .map(|k| self.b.local(&format!("$wo_seen{k}"), bit))
            .collect();
        for (k, p) in places.iter().enumerate() {
            let t = self.b.emit(bit, Op::Triggered(p.clone()));
            self.b.assign(Place::Local(seen[k]), t);
        }
        let (lp, woke, success, fail, end) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        // Only the first event may use the persistent `triggered` state (15.5.4): triggered
        // earlier in this time step, it counts as the first occurrence.
        let first = self.b.read(Place::Local(seen[0]), bit);
        let (adv0, rest) = (self.b.new_block(), self.b.new_block());
        self.b.branch(first, adv0, rest);
        self.b.switch_to(adv0);
        let one = self.b.sint(32, 1);
        self.b.assign(Place::Local(exp), one);
        self.b.jump(if n == 1 { success } else { lp });
        self.b.switch_to(rest);
        self.b.jump(lp);
        self.b.switch_to(lp);
        let terms = places
            .iter()
            .map(|p| EventTerm {
                edge: Edge::Event,
                place: p.clone(),
                iff: None,
            })
            .collect();
        self.b.wait(EventExpr { terms }, woke);
        self.b.switch_to(woke);
        // a new time step: what was triggered in the earlier one no longer counts as seen
        let now = self.sys_emit(t64, SysFn::Time, vec![]);
        let t0 = self.b.read(Place::Local(tstart), t64);
        let same = self.b.bin(BinOp::Eq, now, t0);
        for &sk in &seen {
            let cur = self.b.read(Place::Local(sk), bit);
            let keep = self.b.bin(BinOp::And, cur, same);
            let keep = self.fit(keep, bit);
            self.b.assign(Place::Local(sk), keep);
        }
        self.b.assign(Place::Local(tstart), now);
        for (k, p) in places.iter().enumerate() {
            let tk = self.b.emit(bit, Op::Triggered(p.clone()));
            let sk = self.b.read(Place::Local(seen[k]), bit);
            let nsk = self.b.un(UnOp::LogNot, sk);
            let fresh = self.b.bin(BinOp::LogAnd, tk, nsk);
            let (hit, next) = (self.b.new_block(), self.b.new_block());
            self.b.branch(fresh, hit, next);
            self.b.switch_to(hit);
            let one = self.b.uint(1, 1);
            self.b.assign(Place::Local(seen[k]), one);
            let e = self.b.read(Place::Local(exp), int);
            let kv = self.b.sint(32, k as i64);
            let is_exp = self.b.bin(BinOp::Eq, e, kv);
            let (adv, other) = (self.b.new_block(), self.b.new_block());
            self.b.branch(is_exp, adv, other);
            self.b.switch_to(adv);
            let nx = self.b.sint(32, k as i64 + 1);
            self.b.assign(Place::Local(exp), nx);
            if k + 1 == n {
                self.b.jump(success);
            } else {
                self.b.jump(next);
            }
            self.b.switch_to(other);
            let e = self.b.read(Place::Local(exp), int);
            let kv = self.b.sint(32, k as i64);
            let later = self.b.bin(BinOp::Lt, e, kv);
            self.b.branch(later, fail, next);
            self.b.switch_to(next);
        }
        self.b.jump(lp);
        self.b.switch_to(success);
        if let Some(t) = s.wait_order_if_true() {
            self.stmt(t);
        }
        if !self.terminated {
            self.b.jump(end);
        }
        self.b.switch_to(fail);
        self.terminated = false;
        match s.wait_order_if_false() {
            Some(f) => self.stmt(f),
            None => {
                let void = self.b.types().void();
                self.sys_emit(
                    void,
                    SysFn::Severity {
                        sev: carc_ir::Severity::Error,
                        fmt: "wait_order failed: the events did not trigger in the specified order"
                            .into(),
                    },
                    vec![],
                );
            }
        }
        if !self.terminated {
            self.b.jump(end);
        }
        self.terminated = false;
        self.b.switch_to(end);
    }

    fn event_trigger(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let delayed = s.timing_control();
        let Some(target) = s
            .as_sem_node()
            .children()
            .into_iter()
            .find_map(|n| n.as_expression())
        else {
            self.unsup(sp, "event trigger without a target");
            return;
        };
        let Some((pl, _, obj)) = self.ev_object(target) else {
            self.unsup(sp, "event trigger target");
            return;
        };
        let vt = self.b.types().void();
        self.set_loc(sp);
        let op = if s.is_nonblocking_trigger() == Some(true) {
            carc_ir::Op::NbTrigger(pl)
        } else {
            carc_ir::Op::Trigger(pl)
        };
        // triggering `null` does nothing (LRM 15.5.5.2)
        let emit = |this: &mut Self, op: carc_ir::Op| match obj {
            None => {
                this.b.emit(vt, op);
            }
            Some(o) => {
                let ht = this.b.types().bits(32, false, false);
                let z = this.b.konst(ht, carc_ir::Const::uint(32, 0));
                let live = this.b.bin(carc_ir::BinOp::Ne, o, z);
                let (go, done) = (this.b.new_block(), this.b.new_block());
                this.b.branch(live, go, done);
                this.b.switch_to(go);
                this.b.emit(vt, op);
                this.b.jump(done);
                this.b.switch_to(done);
            }
        };
        let Some(tc) = delayed else {
            emit(self, op);
            return;
        };
        // `->> #d e` / `->> @(ev) e` (LRM 15.5.1): the trigger is scheduled after the delay or
        // the event and this process goes on at once, so a child thread waits for it.
        let (resume, branch) = (self.b.new_block(), self.b.new_block());
        self.b.terminate(Terminator::Fork {
            branches: vec![branch],
            join: carc_ir::JoinKind::JoinNone,
            resume,
        });
        let outer = std::mem::take(&mut self.named_blocks);
        self.fork_depth += 1;
        self.b.switch_to(branch);
        let after = self.b.new_block();
        match tc.kind() {
            TK::Delay => {
                let ch = tc.children();
                if let Some(e) = ch.first().and_then(|c| c.as_expression()) {
                    let amt = self.delay_value(e);
                    self.set_loc(sp);
                    self.b.delay(amt, after);
                    self.b.switch_to(after);
                }
            }
            TK::SignalEvent | TK::EventList => {
                if let Some(ev) = self.event_expr(tc, sp) {
                    self.set_loc(sp);
                    self.wait_event(ev, after);
                    self.b.switch_to(after);
                }
            }
            _ => self.unsup(sp, "this timing control on an event trigger"),
        }
        emit(self, op);
        self.b.jump(resume);
        self.fork_depth -= 1;
        self.named_blocks = outer;
        self.b.switch_to(resume);
    }

    /// `fork ... join*`: each statement of the block is a child thread starting in its own block
    /// and ending by jumping to the resume block (the interpreter treats reaching it as the end
    /// of the child). Variables declared in the block are initialised by the parent first.
    fn fork(&mut self, s: Statement<'d>, kind: sv_lang::StatementBlockKind) {
        use sv_lang::StatementBlockKind as K;
        let join = match kind {
            K::JoinAny => carc_ir::JoinKind::JoinAny,
            K::JoinNone => carc_ir::JoinKind::JoinNone,
            _ => carc_ir::JoinKind::Join,
        };
        if let Some(blk) = s.block_symbol() {
            self.block_inits(blk);
        }
        let mut kids: Vec<Statement<'d>> = Vec::new();
        for c in statements_all(s) {
            if c.kind() == SK::List {
                kids.extend(c.statements());
            } else {
                kids.push(c);
            }
        }
        kids.retain(|c| !matches!(c.kind(), SK::Empty | SK::VariableDeclaration));
        if kids.is_empty() {
            return;
        }
        let resume = self.b.new_block();
        let branches: Vec<_> = kids.iter().map(|_| self.b.new_block()).collect();
        self.b.terminate(Terminator::Fork {
            branches: branches.clone(),
            join,
            resume,
        });
        // A child thread cannot jump out to a block of its parent.
        let outer = std::mem::take(&mut self.named_blocks);
        self.fork_depth += 1;
        for (c, bb) in kids.into_iter().zip(branches) {
            self.b.switch_to(bb);
            self.stmt(c);
            self.b.jump(resume);
        }
        self.fork_depth -= 1;
        self.named_blocks = outer;
        self.b.switch_to(resume);
    }

    fn timed(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let (Some(tc), Some(inner)) = (s.timing_control(), s.body()) else {
            self.unsup(sp, "timing control");
            return;
        };
        match tc.kind() {
            TK::Delay => {
                let ch = tc.children();
                let Some(e) = ch.first().and_then(|c| c.as_expression()) else {
                    self.unsup(sp, "delay without an amount");
                    return;
                };
                if !self.cx.mode.no_timing {
                    let amt = self.delay_value(e);
                    let resume = self.b.new_block();
                    self.set_loc(sp);
                    self.b.delay(amt, resume);
                    self.b.switch_to(resume);
                    self.bump_epoch();
                }
            }
            TK::SignalEvent | TK::EventList => {
                self.vif_dispatch = None;
                let Some(ev) = self.event_expr(tc, sp) else {
                    return;
                };
                let resume = self.b.new_block();
                self.set_loc(sp);
                match self.vif_dispatch.take() {
                    // `@vif.sig` through a handle of several possible instances: wait on the
                    // member of the instance the handle designates now (not on every candidate).
                    Some((h, n))
                        if tc.kind() == TK::SignalEvent && n >= 2 && ev.terms.len() % n == 0 =>
                    {
                        let g = ev.terms.len() / n;
                        for k in 0..n {
                            let (go, next) = (self.b.new_block(), self.b.new_block());
                            let id = self.b.uint(32, k as u64 + 1);
                            let eq = self.b.bin(BinOp::Eq, h, id);
                            self.b.branch(eq, go, next);
                            self.b.switch_to(go);
                            let terms = ev.terms[k * g..(k + 1) * g].to_vec();
                            self.b.wait(carc_ir::EventExpr { terms }, resume);
                            self.b.switch_to(next);
                        }
                        self.b.jump(resume);
                    }
                    _ => self.wait_event(ev, resume),
                }
                self.b.switch_to(resume);
                self.bump_epoch();
            }
            TK::CycleDelay => {
                if !self.cycle_delay(tc, sp) {
                    return;
                }
            }
            _ => {
                self.unsup(sp, "this timing control");
                return;
            }
        }
        self.stmt(inner);
    }

    /// `unique if`/`unique0 if`/`priority if` (LRM 12.4.2): the conditions of the whole `else if`
    /// chain are evaluated first, a hidden `unique`/`priority` case on `1'b1` over them records the
    /// violations (no condition true without a final `else`, more than one true for unique), then
    /// the chain runs on the evaluated conditions. A chain whose conditions call subroutines
    /// keeps the plain lowering (the conditions must stay lazy and in order).
    fn qualified_if(&mut self, s: Statement<'d>, chk: UniqPrio) -> bool {
        let mut chain: Vec<Statement<'d>> = vec![s];
        let mut last = s;
        let final_else = loop {
            let c = last.conditions();
            if c.len() != 1 || has_call(c[0].expr()) {
                return false;
            }
            match last.else_branch() {
                Some(e)
                    if e.kind() == SK::Conditional
                        && matches!(e.check(), None | Some(UniquePriorityCheck::None)) =>
                {
                    chain.push(e);
                    last = e;
                }
                other => break other,
            }
        };
        let has_else = final_else.is_some();
        let check = match (chk, has_else) {
            (UniqPrio::Unique, false) => UniqPrio::IfUnique,
            (UniqPrio::Unique, true) | (UniqPrio::Unique0, _) => UniqPrio::IfUnique0,
            (UniqPrio::Priority, false) => UniqPrio::IfPriority,
            _ => UniqPrio::None,
        };
        let sp = s.source_range();
        let cvs: Vec<ValueId> = chain
            .iter()
            .map(|c| self.cond_of(c.conditions()[0].expr()))
            .collect();
        let join = self.b.new_block();
        if check != UniqPrio::None {
            let t = self.b.ty(cvs[0]);
            let one = self.b.uint(1, 1);
            let one = if self.b.ty(one) == t {
                one
            } else {
                self.convert_as(one, t)
            };
            let chk = self.b.new_block();
            let cases = cvs
                .iter()
                .map(|v| {
                    (
                        CaseLabel {
                            items: vec![CaseItem::Value(*v)],
                        },
                        chk,
                    )
                })
                .collect();
            self.set_loc(sp);
            self.b.terminate(Terminator::Switch {
                value: one,
                cases,
                default: chk,
                mode: CaseMode::Case,
                check,
            });
            self.b.switch_to(chk);
        }
        for (i, c) in chain.iter().enumerate() {
            let csp = c.source_range();
            let tb = self.b.new_block();
            let eb = if i + 1 < chain.len() || has_else {
                self.b.new_block()
            } else {
                join
            };
            self.set_loc(csp);
            self.b.branch(cvs[i], tb, eb);
            self.b.switch_to(tb);
            if let Some(t) = c.then_branch() {
                self.stmt(t);
            }
            self.cov_site(SiteKind::IfThen, csp, 0);
            self.b.jump(join);
            if eb != join {
                self.b.switch_to(eb);
            }
        }
        if let Some(e) = final_else {
            self.stmt(e);
            self.cov_site(SiteKind::IfElse, chain[chain.len() - 1].source_range(), 0);
            self.b.jump(join);
        }
        self.b.switch_to(join);
        true
    }

    fn conditional(&mut self, s: Statement<'d>) {
        let chk = match s.check() {
            Some(UniquePriorityCheck::Unique) => UniqPrio::Unique,
            Some(UniquePriorityCheck::Unique0) => UniqPrio::Unique0,
            Some(UniquePriorityCheck::Priority) => UniqPrio::Priority,
            _ => UniqPrio::None,
        };
        if chk != UniqPrio::None && self.qualified_if(s, chk) {
            return;
        }
        let conds = s.conditions();
        if conds.len() != 1 || conds[0].pattern().is_some() {
            self.pattern_if(s, &conds);
            return;
        }
        let c = self.cond_of(conds[0].expr());
        let (tb, join) = (self.b.new_block(), self.b.new_block());
        let sp = s.source_range();
        let eb = if s.else_branch().is_some() || self.cov_has_site(SiteKind::IfElse, sp, 0) {
            self.b.new_block()
        } else {
            join
        };
        self.set_loc(sp);
        self.b.branch(c, tb, eb);
        self.b.switch_to(tb);
        if let Some(t) = s.then_branch() {
            self.stmt(t);
        }
        self.cov_site(SiteKind::IfThen, sp, 0);
        self.b.jump(join);
        if eb != join {
            self.b.switch_to(eb);
            if let Some(e) = s.else_branch() {
                self.stmt(e);
            }
            self.cov_site(SiteKind::IfElse, sp, 0);
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// `assert`/`assume`/`cover` statements (`V3Assert.cpp:760-880`): the pass action runs when
    /// the condition is true, the fail action otherwise; with neither, a failure prints
    /// `'assert' failed.` and stops. `cover` has no effect without coverage. Deferred (`#0`,
    /// `final`) assertions run in place instead of in the Observed/Reactive regions.
    fn immediate_assert(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let kind = s.immediate_assertion_kind();
        let is_cover = kind == Some(sv_lang::AssertionKind::CoverProperty)
            || kind == Some(sv_lang::AssertionKind::CoverSequence);
        if is_cover && !self.cx.mode.cover_actions {
            return;
        }
        let Some(cond) = s
            .as_sem_node()
            .children()
            .first()
            .and_then(|n| n.as_expression())
        else {
            self.unsup(sp, "immediate assertion condition");
            return;
        };
        // An absent action block reads as an empty statement.
        let action = |a: Option<Statement<'d>>| a.filter(|a| a.kind() != SK::Empty);
        let (pass, fail) = (
            action(s.immediate_assertion_if_true()),
            action(s.immediate_assertion_if_false()),
        );
        use crate::assertctl::{
            ASSERT, ASSUME, FINAL_DEFERRED, OBSERVED_DEFERRED, SIMPLE_IMMEDIATE,
        };
        use carc_ir::AssertQuery;
        // Assertion control (V3Assert `newIfAssertOn` around the whole check, the actions behind
        // `newIfAssertPassOn`/`newIfAssertFailOn`).
        let ty = if s.is_final_assertion() == Some(true) {
            FINAL_DEFERRED
        } else if s.is_deferred_assertion() == Some(true) {
            OBSERVED_DEFERRED
        } else {
            SIMPLE_IMMEDIATE
        };
        let dir = if kind == Some(sv_lang::AssertionKind::Assume) {
            ASSUME
        } else if is_cover {
            // `VAssertDirectiveType::COVER`: `$assertcontrol(.., COVER)` gates it.
            2
        } else {
            ASSERT
        };
        self.set_loc(sp);
        let user = if is_cover {
            self.cov_user_point(sp)
        } else {
            None
        };
        let on = self.assert_ctl_get(AssertQuery::On, ty, dir);
        if ty != SIMPLE_IMMEDIATE {
            let is_final = ty == FINAL_DEFERRED;
            self.when(on, |me| {
                me.queue_deferred(cond, pass, fail, ty, dir, is_cover, is_final, user, sp);
            });
            return;
        }
        self.when(on, |me| {
            let c = me.cond_of(cond);
            let (tb, fb, join) = (me.b.new_block(), me.b.new_block(), me.b.new_block());
            me.set_loc(sp);
            me.b.branch(c, tb, fb);
            me.b.switch_to(tb);
            if let Some(id) = user {
                me.cov_hit_id(id);
            }
            if let Some(p) = pass {
                let g = me.assert_ctl_get(AssertQuery::PassOnNonvacuous, ty, dir);
                me.when(g, |me| me.stmt(p));
            }
            me.b.jump(join);
            me.b.switch_to(fb);
            if !is_cover && (fail.is_some() || pass.is_none()) {
                let g = me.assert_ctl_get(AssertQuery::FailOn, ty, dir);
                me.when(g, |me| match fail {
                    Some(f) => me.stmt(f),
                    None => {
                        me.fire_assert_message(sp, "'assert' failed.");
                    }
                });
            }
            me.b.jump(join);
            me.b.switch_to(join);
        });
    }

    /// Does the design have a deferred assertion (`assert #0`, `assert final`)? Then every
    /// process counts its resumptions, which flush its pending reports (16.4.2).
    fn design_has_deferred(&self) -> bool {
        static HAS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *HAS.get_or_init(|| {
            self.cx.design.syntax_trees().iter().any(|t| {
                t.root()
                    .descendants()
                    .any(|d| d.kind() == sv_lang_kinds::SyntaxKind::DeferredAssertion)
            })
        })
    }

    /// Does the statement contain a deferred assertion itself? Only such a process queues
    /// reports that its resumptions flush; counting them in every process of a design that has
    /// one would make each `always_comb` keep state (BlackParrot: 4900 units left the static
    /// schedule).
    fn has_deferred_stmt(s: Statement<'d>) -> bool {
        if s.kind() == SK::ImmediateAssertion
            && (s.is_deferred_assertion() == Some(true) || s.is_final_assertion() == Some(true))
        {
            return true;
        }
        s.as_sem_node()
            .children()
            .iter()
            .filter_map(|c| c.as_statement())
            .any(Self::has_deferred_stmt)
    }

    fn has_conc_stmt(s: Statement<'d>) -> bool {
        s.kind() == SK::ConcurrentAssertion
            || s.as_sem_node()
                .children()
                .iter()
                .filter_map(|c| c.as_statement())
                .any(Self::has_conc_stmt)
    }

    /// The start of a process body: a new activation of it (a flush point).
    pub(crate) fn start_epoch(&mut self, body: Statement<'d>) {
        // A clockless process with a procedural concurrent assertion counts its resumptions too:
        // an instance queued in a time step is flushed when the process resumes in it (16.14.6.2).
        let conc = self.clock.is_none()
            && self.cx.lrm_assertions()
            && self.cx.samp.enabled
            && Self::has_conc_stmt(body);
        if self.cx.in_class
            || !(conc || (self.design_has_deferred() && Self::has_deferred_stmt(body)))
        {
            return;
        }
        let u32t = self.b.types().bits(32, false, false);
        let v = self.cx.samp.alloc("__Vproc_epoch".to_string(), u32t, None);
        self.proc_epoch = Some(v);
        self.bump_epoch();
    }

    /// The process resumed: reports it queued so far are flushed.
    pub(crate) fn bump_epoch(&mut self) {
        let Some(v) = self.proc_epoch else { return };
        let u32t = self.b.types().bits(32, false, false);
        let c = self.b.read(Place::Var(v), u32t);
        let one = self.b.uint(32, 1);
        let n = self.b.bin(BinOp::Add, c, one);
        self.b.assign(Place::Var(v), n);
    }

    /// A deferred assertion (16.4): the condition is evaluated now, the report is queued, and it
    /// runs in the Reactive region (`final`: Postponed) unless the process flushes it first. The
    /// by-value actuals of the action call are evaluated now (16.4).
    #[allow(clippy::too_many_arguments)]
    fn queue_deferred(
        &mut self,
        cond: Expression<'d>,
        pass: Option<Statement<'d>>,
        fail: Option<Statement<'d>>,
        ty: u8,
        dir: u8,
        is_cover: bool,
        is_final: bool,
        user: Option<u64>,
        sp: sv_lang::SourceSpan,
    ) {
        let u32t = self.b.types().bits(32, false, false);
        let n = self.cx.deferred.len();
        let pend = self.cx.samp.alloc(format!("__Vdef{n}_pend"), u32t, None);
        let queued_in = self.cx.samp.alloc(format!("__Vdef{n}_epoch"), u32t, None);
        let gen_var = self.cx.samp.alloc(format!("__Vdef{n}_gen"), u32t, None);
        if let Some((blk, ..)) = self.named_blocks.last().cloned() {
            self.cx.deferred_labels.entry(blk).or_default().push(pend);
        }
        let counting = self.proc_epoch.is_none();
        let c = self.cond_of(cond);
        let (tb, fb, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.set_loc(sp);
        self.b.branch(c, tb, fb);
        let mut captured = Vec::new();
        for (blk, act, state) in [(tb, pass, 1u64), (fb, fail, 2u64)] {
            self.b.switch_to(blk);
            if state == 2 && is_cover {
                self.b.jump(join);
                continue;
            }
            if let Some(a) = act {
                self.capture_action_args(a, &mut captured);
            }
            if counting {
                // One more pending report: failures in `pend`, passes in `queued_in`.
                let cv = if state == 2 { pend } else { queued_in };
                let c0 = self.b.read(Place::Var(cv), u32t);
                let one = self.b.uint(32, 1);
                let c1 = self.b.bin(BinOp::Add, c0, one);
                self.b.assign(Place::Var(cv), c1);
            } else {
                let v = self.b.uint(32, state);
                self.b.assign(Place::Var(pend), v);
            }
            self.b.jump(join);
        }
        self.b.switch_to(join);
        if let Some(ep) = self.proc_epoch {
            let e = self.b.read(Place::Var(ep), u32t);
            self.b.assign(Place::Var(queued_in), e);
        }
        let epoch = self.proc_epoch;
        let g = self.b.read(Place::Var(gen_var), u32t);
        let one = self.b.uint(32, 1);
        let g1 = self.b.bin(BinOp::Add, g, one);
        self.b.assign(Place::Var(gen_var), g1);
        self.cx.deferred.push(crate::expr::DeferredSite {
            pend,
            queued_in,
            epoch,
            counting,
            gen_var,
            pass,
            fail,
            ty,
            dir,
            is_cover,
            is_final,
            user,
            span: sp,
            captured,
        });
    }

    /// Evaluate the by-value actuals of the call that is action `a` and keep them for the report.
    fn capture_action_args(
        &mut self,
        a: Statement<'d>,
        out: &mut Vec<(sv_lang::SourceSpan, carc_ir::VarId, carc_ir::TypeId)>,
    ) {
        let Some(call) = (a.kind() == SK::ExpressionStatement)
            .then(|| a.expr())
            .flatten()
            .filter(|e| e.kind() == EK::Call)
        else {
            return;
        };
        let system = call.is_system_call() == Some(true);
        let formals: Vec<sv_lang::Symbol<'d>> = if system {
            Vec::new()
        } else {
            match call.call_subroutine() {
                Some(sub) => sub.subroutine_arguments().collect(),
                None => return,
            }
        };
        for (i, arg) in call.operands().into_iter().enumerate() {
            let by_ref = !system
                && formals.get(i).is_none_or(|f| {
                    matches!(
                        f.formal_argument_direction(),
                        sv_lang::ArgumentDirection::Ref | sv_lang::ArgumentDirection::Out
                    )
                });
            if by_ref {
                continue;
            }
            let Some(ty) = self.expr_ty(arg) else {
                continue;
            };
            if self.b.types().bits_info(ty).is_none() {
                continue;
            }
            let n = self.cx.samp.vars.len();
            let var = self.cx.samp.alloc(format!("__Vdefarg{n}"), ty, None);
            let v = self.expr(arg);
            let v = self.fit(v, ty);
            self.b.assign(Place::Var(var), v);
            out.push((arg.source_range(), var, ty));
        }
    }

    /// The body of the process that runs the report of a deferred assertion when it matures.
    pub(crate) fn lower_deferred_report(&mut self, d: crate::expr::DeferredSite<'d>) {
        use carc_ir::AssertQuery;
        let u32t = self.b.types().bits(32, false, false);
        for (sp, v, ty) in &d.captured {
            self.captured.insert(*sp, (*v, *ty));
        }
        let pv = self.b.read(Place::Var(d.pend), u32t);
        let zero = self.b.uint(32, 0);
        if d.counting {
            // Each pending failure and pass runs its action (no process to flush them).
            let nf = pv;
            let np = self.b.read(Place::Var(d.queued_in), u32t);
            self.b.assign(Place::Var(d.pend), zero);
            self.b.assign(Place::Var(d.queued_in), zero);
            let (ty, dir, sp, user) = (d.ty, d.dir, d.span, d.user);
            if !d.is_cover && (d.fail.is_some() || d.pass.is_none()) {
                let g = self.assert_ctl_get(AssertQuery::FailOn, ty, dir);
                let m = self.b.replicate(g, 32);
                let n = self.b.bin(BinOp::And, nf, m);
                self.repeat_n(n, &mut |me| match d.fail {
                    Some(f) => me.stmt(f),
                    None => {
                        me.fire_assert_message(sp, "'assert' failed.");
                    }
                });
            }
            if d.pass.is_some() || user.is_some() {
                let g = self.assert_ctl_get(AssertQuery::PassOnNonvacuous, ty, dir);
                let m = self.b.replicate(g, 32);
                let n = self.b.bin(BinOp::And, np, m);
                self.repeat_n(n, &mut |me| {
                    if let Some(id) = user {
                        me.cov_hit_id(id);
                    }
                    if let Some(p) = d.pass {
                        me.stmt(p);
                    }
                });
            }
            self.b.ret(None);
            return;
        }
        let pending = self.b.bin(BinOp::Ne, pv, zero);
        // A report queued in an earlier activation of its process was flushed.
        let live = match d.epoch {
            Some(ep) => {
                let q = self.b.read(Place::Var(d.queued_in), u32t);
                let e = self.b.read(Place::Var(ep), u32t);
                let same = self.b.bin(BinOp::Eq, q, e);
                self.b.bin(BinOp::LogAnd, pending, same)
            }
            None => pending,
        };
        let (go, done) = (self.b.new_block(), self.b.new_block());
        self.b.branch(live, go, done);
        self.b.switch_to(go);
        let (ty, dir, sp, user) = (d.ty, d.dir, d.span, d.user);
        let failed = {
            let two = self.b.uint(32, 2);
            self.b.bin(BinOp::Eq, pv, two)
        };
        let (fb, tb, after) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.branch(failed, fb, tb);
        self.b.switch_to(fb);
        if !d.is_cover && (d.fail.is_some() || d.pass.is_none()) {
            let g = self.assert_ctl_get(AssertQuery::FailOn, ty, dir);
            self.when(g, |me| match d.fail {
                Some(f) => me.stmt(f),
                None => {
                    me.fire_assert_message(sp, "'assert' failed.");
                }
            });
        }
        self.b.jump(after);
        self.b.switch_to(tb);
        if let Some(id) = user {
            self.cov_hit_id(id);
        }
        if let Some(p) = d.pass {
            let g = self.assert_ctl_get(AssertQuery::PassOnNonvacuous, ty, dir);
            self.when(g, |me| me.stmt(p));
        }
        self.b.jump(after);
        self.b.switch_to(after);
        // The report has run: it is no longer pending.
        self.b.assign(Place::Var(d.pend), zero);
        self.b.jump(done);
        self.b.switch_to(done);
        self.b.ret(None);
    }

    fn case(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let Some(subj) = s.expr() else { return };
        let mode = match s.case_condition() {
            Some(CaseStatementCondition::WildcardXOrZ) => CaseMode::CaseX,
            Some(CaseStatementCondition::WildcardJustZ) => CaseMode::CaseZ,
            Some(CaseStatementCondition::Inside) => CaseMode::Inside,
            _ => CaseMode::Case,
        };
        let check = match s.check() {
            Some(UniquePriorityCheck::Unique) => UniqPrio::Unique,
            Some(UniquePriorityCheck::Unique0) => UniqPrio::Unique0,
            Some(UniquePriorityCheck::Priority) => UniqPrio::Priority,
            _ => UniqPrio::None,
        };
        // LRM 12.5.3: a `default` item makes "no item matched" legal, so nothing is reported.
        // (`unique`/`unique0` keep the overlap check; with no match legal they are `unique0`)
        let check = match (s.default_case().is_some(), check) {
            (true, UniqPrio::Unique | UniqPrio::Unique0) => UniqPrio::Unique0,
            (true, _) => UniqPrio::None,
            (false, c) => c,
        };
        let subj = self.peel_widening(subj);
        let sv = self.expr(subj);
        let svt = self.b.ty(sv);
        if matches!(self.b.types().get(svt), carc_ir::Type::String) {
            self.case_string(s, sv);
            return;
        }
        if self.bi(sv).is_none() {
            self.unsup(sp, "case on a non-integral value");
            return;
        }
        // 12.5.4: an item of a `case ... inside` that is an unpacked array, queue or associative
        // array stands for its elements. Items match in order, so each one is tested in turn.
        if mode == CaseMode::Inside
            && s.case_items().iter().any(|it| {
                it.expressions().iter().any(|e| {
                    e.kind() != EK::ValueRange
                        && e.expr_type().is_some_and(|t| {
                            let t = t.canonical();
                            t.is_unpacked_array() || t.is_queue() || t.is_associative_array()
                        })
                })
            })
        {
            self.case_inside_arrays(s, sv, subj);
            return;
        }
        let join = self.b.new_block();
        let mut cases = Vec::new();
        let mut arms = Vec::new();
        // Subject and items are compared at their common width, signed only if all are signed.
        let mut sv = sv;
        let mut common = None;
        if mode != CaseMode::Inside {
            let mut w = self.b.info(sv).width;
            let mut sg = self.b.info(sv).signed;
            let mut fs = self.b.info(sv).four_state;
            let mut any = false;
            for it in s.case_items() {
                for e in it.expressions() {
                    let e = self.peel_widening(e);
                    if let Some(t) = self.expr_ty(e)
                        && let Some(i) = self.b.types().bits_info(t)
                    {
                        w = w.max(i.width);
                        sg &= i.signed;
                        fs |= i.four_state;
                        any = true;
                    }
                }
            }
            if any {
                let t = self.b.types().bits(w, sg, fs);
                sv = self.convert_as(sv, t);
                common = Some(t);
            }
        }
        // Items that call subroutines must be evaluated in order, each at most once, until one
        // matches (a `Switch` evaluates every item first).
        if mode == CaseMode::Case
            && check == UniqPrio::None
            && s.case_items()
                .iter()
                .any(|it| it.expressions().iter().any(|e| has_call(*e)))
        {
            self.case_lazy(s, sv, common);
            return;
        }
        for it in s.case_items() {
            let mut items = Vec::new();
            for e in it.expressions() {
                if e.kind() == EK::ValueRange {
                    let ops = e.operands();
                    if ops.len() == 2 {
                        let (a, b) = (self.expr(ops[0]), self.expr(ops[1]));
                        items.push(CaseItem::Range(a, b));
                        continue;
                    }
                    self.unsup(e.source_range(), "case range form");
                    return;
                }
                let mut v = if common.is_some() {
                    let e = self.peel_widening(e);
                    self.expr_wild(e)
                } else {
                    self.expr_wild(e)
                };
                if let Some(t) = common
                    && self.is_bits(self.b.ty(v))
                {
                    // Keep the item's own four-state-ness: wildcard bits must survive.
                    let (vf, ti) = (self.b.info(v).four_state, self.b.types().bits_info(t));
                    let t = match ti {
                        Some(ti) => self.b.types().bits(ti.width, ti.signed, vf),
                        None => t,
                    };
                    v = self.convert_as(v, t);
                }
                items.push(CaseItem::Value(v));
            }
            let blk = self.b.new_block();
            cases.push((CaseLabel { items }, blk));
            arms.push((blk, it.stmt(), arms.len() as u32));
        }
        let default = match s.default_case() {
            Some(_) => self.b.new_block(),
            None => join,
        };
        self.set_loc(sp);
        self.b.terminate(Terminator::Switch {
            value: sv,
            cases,
            default,
            mode,
            check,
        });
        for (blk, st, idx) in arms {
            self.b.switch_to(blk);
            self.stmt(st);
            self.cov_site(SiteKind::CaseItem, sp, idx);
            self.b.jump(join);
        }
        if let Some(d) = s.default_case() {
            self.b.switch_to(default);
            self.stmt(d);
            self.cov_site(SiteKind::CaseItem, sp, u32::MAX);
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// `case (x) inside` with an array among the items: an if-chain of `x inside {item}` tests.
    fn case_inside_arrays(&mut self, s: Statement<'d>, sv: ValueId, subj: Expression<'d>) {
        let sp = s.source_range();
        let join = self.b.new_block();
        let bit = self.b.types().bits(1, false, self.cx.mode.four_state);
        let mut arms = Vec::new();
        for it in s.case_items() {
            let arm = self.b.new_block();
            for e in it.expressions() {
                let c = self.inside_set(sp, sv, Some(subj), &[e], bit);
                let next = self.b.new_block();
                self.b.branch(c, arm, next);
                self.b.switch_to(next);
            }
            arms.push((arm, it.stmt()));
        }
        if let Some(d) = s.default_case() {
            self.stmt(d);
        }
        self.b.jump(join);
        for (blk, st) in arms {
            self.b.switch_to(blk);
            self.stmt(st);
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// `case` on a string: byte-wise equality against each item in order (LRM 12.5.1).
    fn case_string(&mut self, s: Statement<'d>, sv: ValueId) {
        let sp = s.source_range();
        let join = self.b.new_block();
        let bit = self.b.types().bits(1, false, false);
        for it in s.case_items() {
            let arm = self.b.new_block();
            for e in it.expressions() {
                let v = self.expr(e);
                let v = self.as_string_value(v);
                self.set_loc(sp);
                let eq = self
                    .b
                    .emit(bit, carc_ir::Op::Str(carc_ir::StrOp::Eq, vec![sv, v]));
                let next = self.b.new_block();
                self.b.branch(eq, arm, next);
                self.b.switch_to(next);
            }
            let after = self.b.new_block();
            // Control that matched no item of this group continues here; `arm` runs its body.
            self.b.jump(after);
            self.b.switch_to(arm);
            self.stmt(it.stmt());
            self.b.jump(join);
            self.b.switch_to(after);
        }
        if let Some(d) = s.default_case() {
            self.stmt(d);
        }
        self.b.jump(join);
        self.b.switch_to(join);
    }

    /// slang widens case subjects and items to a common type, sign-extending signed operands even
    /// when that type is unsigned; the LRM extends by the propagated type's signedness. Look
    /// through such a widening so the case can be sized by its own rule.
    pub(crate) fn peel_widening(&mut self, e: Expression<'d>) -> Expression<'d> {
        if e.kind() != EK::Conversion {
            return e;
        }
        let ops = e.operands();
        let [inner] = ops.as_slice() else { return e };
        let (Some(to), Some(from)) = (self.expr_ty(e), self.expr_ty(*inner)) else {
            return e;
        };
        match (self.b.types().bits_info(to), self.b.types().bits_info(from)) {
            (Some(t), Some(f)) if f.signed && !t.signed && f.width < t.width => *inner,
            _ => e,
        }
    }

    /// Extend `v` to `t` using the signedness of `t` (not of `v`) to pick sign/zero extension.
    pub(crate) fn convert_as(&mut self, v: ValueId, t: carc_ir::TypeId) -> ValueId {
        let (vi, ti) = (self.b.info(v), self.b.types().bits_info(t));
        let v = match ti {
            Some(ti) if vi.signed != ti.signed && ti.width > vi.width => {
                self.b.cast(v, ti.signed, vi.four_state)
            }
            _ => v,
        };
        self.convert(v, t)
    }

    /// A plain `case` whose items have side effects: a chain of equality tests.
    fn case_lazy(&mut self, s: Statement<'d>, sv: ValueId, common: Option<carc_ir::TypeId>) {
        let join = self.b.new_block();
        let mut arms = Vec::new();
        for it in s.case_items() {
            let arm = self.b.new_block();
            for e in it.expressions() {
                if e.kind() == EK::ValueRange {
                    self.unsup(e.source_range(), "case range form");
                    return;
                }
                let e = self.peel_widening(e);
                let mut v = self.expr_wild(e);
                if let Some(t) = common
                    && self.is_bits(self.b.ty(v))
                {
                    let vf = self.b.info(v).four_state;
                    if let Some(ti) = self.b.types().bits_info(t) {
                        let t = self.b.types().bits(ti.width, ti.signed, vf);
                        v = self.convert_as(v, t);
                    }
                }
                let (si, vi) = (self.b.info(sv), self.b.info(v));
                let t = self.b.types().bits(
                    si.width.max(vi.width),
                    si.signed && vi.signed,
                    si.four_state || vi.four_state,
                );
                let (a, b) = (self.convert_as(sv, t), self.convert_as(v, t));
                let eq = self.b.bin(BinOp::CaseEq, a, b);
                let next = self.b.new_block();
                self.b.branch(eq, arm, next);
                self.b.switch_to(next);
            }
            arms.push((arm, it.stmt()));
        }
        if let Some(d) = s.default_case() {
            self.stmt(d);
        }
        self.b.jump(join);
        for (blk, st) in arms {
            self.b.switch_to(blk);
            self.stmt(st);
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// Shared while/do-while/for/forever shape.
    fn loop_shape(
        &mut self,
        cond: Option<Expression<'d>>,
        steps: Option<Vec<Expression<'d>>>,
        body: Statement<'d>,
        do_while: bool,
        counter: Option<(carc_ir::LocalId, carc_ir::TypeId)>,
    ) {
        let cond_blk = self.b.new_block();
        let body_blk = self.b.new_block();
        let step_blk = self.b.new_block();
        let exit = self.b.new_block();
        self.b.jump(if do_while { body_blk } else { cond_blk });
        self.b.switch_to(cond_blk);
        if let Some((l, t)) = counter {
            let cur = self.b.read(Place::Local(l), t);
            let zero = self.b.konst(t, Const::sint(64, 0));
            let c = self.b.bin(BinOp::Gt, cur, zero);
            self.b.branch(c, body_blk, exit);
        } else if let Some(c) = cond {
            let cv = self.cond_of(c);
            self.b.branch(cv, body_blk, exit);
        } else {
            self.b.jump(body_blk);
        }
        self.b.switch_to(body_blk);
        self.loops.push((exit, step_blk));
        self.stmt(body);
        self.cov_site(SiteKind::LoopEnd, body.source_range(), 0);
        self.loops.pop();
        self.b.jump(step_blk);
        self.b.switch_to(step_blk);
        if let Some(steps) = steps {
            for e in steps {
                self.expr(e);
            }
        }
        if let Some((l, t)) = counter {
            let cur = self.b.read(Place::Local(l), t);
            let one = self.b.konst(t, Const::sint(64, 1));
            let n = self.b.bin(BinOp::Sub, cur, one);
            self.b.write(Place::Local(l), n, WriteKind::Blocking);
        }
        if do_while {
            // do-while tests after the body.
            if let Some(c) = cond {
                let cv = self.cond_of(c);
                self.b.branch(cv, body_blk, exit);
            } else {
                self.b.jump(exit);
            }
        } else {
            self.b.jump(cond_blk);
        }
        self.b.switch_to(exit);
    }

    /// `wait (cond) stmt`: suspend until the condition (evaluated in its own body) is true.
    fn wait_cond(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let Some(cond) = s.condition() else {
            self.unsup(sp, "wait without a condition");
            return;
        };
        if self.cond_uses_local(cond) {
            self.wait_cond_inline(s, cond);
            return;
        }
        let k = self.cx.waits.len();
        self.cx.waits.push(cond);
        let resume = self.b.new_block();
        self.set_loc(sp);
        self.b.terminate(Terminator::WaitCond {
            cond_body: carc_ir::id(crate::expr::WAIT_BODY_BASE + k),
            resume,
        });
        self.b.switch_to(resume);
        if let Some(body) = s.body() {
            self.stmt(body);
        }
    }

    /// Does the expression name a variable local to the running subroutine or block (a task
    /// argument, a variable declared in the task)? A separate condition body cannot see those.
    pub(crate) fn cond_uses_local(&self, cond: Expression<'d>) -> bool {
        let mut stack = vec![cond.as_sem_node()];
        while let Some(n) = stack.pop() {
            if let Some(e) = n.as_expression()
                && e.kind() == sv_lang_kinds::ExpressionKind::NamedValue
                && let Some(sym) = e.referenced_symbol()
            {
                use sv_lang_kinds::SymbolKind as YK;
                let id = sym.id();
                if self.locals.contains_key(&id) {
                    return true;
                }
                // An instance property needs `this`, which a separate condition body lacks.
                if self.this.is_some()
                    && std::env::var_os("CARC_NO_WAIT_THIS").is_none()
                    && sym.kind() == YK::ClassProperty
                    && self.cx.classes.field.contains_key(&id)
                {
                    return true;
                }
                // A static class property has no home in a separate condition body either.
                if self.cx.in_class
                    && std::env::var_os("CARC_NO_WAIT_STATIC").is_none()
                    && self.cx.classes.stat.contains_key(&id)
                {
                    return true;
                }
                let global = self.cx.info().var_of.contains_key(&id)
                    || self.cx.pkgs.vars.contains_key(&id)
                    || self.cx.pkgs.bad.contains(&id)
                    || self.cx.classes.stat.contains_key(&id)
                    || (self.cx.in_class && self.cx.all.iter().any(|i| i.var_of.contains_key(&id)));
                if !global && matches!(sym.kind(), YK::FormalArgument | YK::Iterator | YK::Variable)
                {
                    return true;
                }
            }
            stack.extend(n.children());
        }
        false
    }

    /// `wait (cond)` over a local variable: evaluated in this body, in a loop that waits for a
    /// change of anything the condition read (a task argument or local that nothing writes is
    /// not waited on).
    fn wait_cond_inline(&mut self, s: Statement<'d>, cond: Expression<'d>) {
        let sp = s.source_range();
        let (head, wait_blk, resume) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        self.set_loc(sp);
        let first = self.b.body().values.len();
        let v = self.expr(cond);
        let c = self.cond_bit(v);
        let mut places: Vec<Place> = Vec::new();
        // `ev.triggered` (15.5.3): the condition changes when the event is triggered.
        let mut events: Vec<Place> = Vec::new();
        for vd in self.b.body().values.iter().skip(first) {
            if let carc_ir::Op::Triggered(p) = &vd.op {
                if !events.contains(p) {
                    events.push(p.clone());
                }
                continue;
            }
            // `q.size()` reads the container through a method, not a plain read.
            let (carc_ir::Op::Read(p) | carc_ir::Op::Agg { target: p, .. }) = &vd.op else {
                continue;
            };
            if !places.contains(p) {
                places.push(p.clone());
            }
        }
        self.b.branch(c, resume, wait_blk);
        // A local the whole body never writes cannot change under the waiting thread.
        let written: Vec<Place> = {
            let body = self.b.body();
            let mut w = Vec::new();
            for vd in body.values.iter() {
                match &vd.op {
                    carc_ir::Op::Write { place, .. } => w.push(place.clone()),
                    carc_ir::Op::Call { args, .. } => {
                        w.extend(args.iter().filter_map(|a| match a {
                            carc_ir::Arg::Place(p) => Some(p.clone()),
                            carc_ir::Arg::Val(_) => None,
                        }))
                    }
                    _ => {}
                }
            }
            w
        };
        let ev_terms = events.into_iter().map(|place| carc_ir::EventTerm {
            edge: carc_ir::Edge::Event,
            place,
            iff: None,
        });
        let terms: Vec<carc_ir::EventTerm> = places
            .into_iter()
            .filter(|p| match p.root() {
                Some(Place::Local(l)) => {
                    // `this`: the object's properties can change under the waiting thread.
                    self.this.is_some_and(|(t, _)| t == *l)
                        || written.iter().any(|w| w.root() == p.root())
                }
                _ => true,
            })
            .map(|place| carc_ir::EventTerm {
                edge: carc_ir::Edge::Change,
                place,
                iff: None,
            })
            .chain(ev_terms)
            .collect();
        self.b.switch_to(wait_blk);
        self.b.wait(carc_ir::EventExpr { terms }, head);
        self.b.switch_to(resume);
        self.bump_epoch();
        if let Some(body) = s.body() {
            self.stmt(body);
        }
    }

    /// `foreach (a[i, j])`: one loop per dimension, outermost first. Fixed dimensions run from
    /// the left bound to the right bound; dynamic arrays and queues from 0 to `size() - 1`
    /// (re-read every iteration); associative arrays visit the keys in order with
    /// `first`/`next`.
    fn foreach(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let (Some(arr), Some(body)) = (s.expr(), s.body()) else {
            self.unsup(sp, "foreach without an array");
            return;
        };
        let Some((place, ty)) = self.place(arr) else {
            return;
        };
        let dims = s.foreach_loop_dims();
        // `break` leaves the whole nest, `continue` steps the innermost loop.
        let brk = self.b.new_block();
        self.foreach_dim(&dims, place, ty, body, sp, brk, brk);
        self.b.jump(brk);
        self.b.switch_to(brk);
    }

    #[allow(clippy::too_many_arguments)]
    fn foreach_dim(
        &mut self,
        dims: &[sv_lang::LoopDim<'d>],
        base: Place,
        bty: carc_ir::TypeId,
        body: Statement<'d>,
        sp: sv_lang::SourceSpan,
        brk: carc_ir::BlockId,
        step: carc_ir::BlockId,
    ) {
        use carc_ir::{AggOp, Op, Type};
        let Some((dim, rest)) = dims.split_first() else {
            self.loops.push((brk, step));
            self.stmt(body);
            self.loops.pop();
            return;
        };
        let cty = self.b.types().get(bty).clone();
        // A packed dimension (`foreach (s.data_out[i])` over a packed array of packed structs,
        // Caliptra aes.sv): the loop only counts over slang's range; the body selects by index.
        let packed = self.b.types().bits_info(bty).is_some();
        let (elem, kind) = match &cty {
            Type::Unpacked { elem, range } => (*elem, Ok(*range)),
            Type::Dynamic { elem } | Type::Queue { elem, .. } => (*elem, Err(None)),
            Type::Assoc { elem, key } => (*elem, Err(Some(*key))),
            // A string's indices run over its characters (LRM 12.7.3).
            Type::String => (self.b.types().bits(8, true, false), Err(None)),
            _ if packed && dim.range().is_some() => {
                let r = dim.range().unwrap_or_else(|| unreachable!());
                (
                    bty,
                    Ok(carc_ir::Range {
                        left: r.left,
                        right: r.right,
                    }),
                )
            }
            _ => {
                self.unsup(sp, "foreach over this type");
                return;
            }
        };
        // The loop variable (a hidden counter when the dimension is skipped).
        let int = self.b.types().bits(32, true, false);
        let (var, vty) = match dim.loop_var() {
            Some(v) => match self.sym_place(v, sp) {
                Some(x) => x,
                None => return,
            },
            None => {
                let l = self.b.local("$i", int);
                (Place::Local(l), int)
            }
        };
        let (cond_blk, body_blk, step_blk, exit) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        let bit = self.b.types().bits(1, false, false);
        // Initial value of the variable and the entry test.
        match kind {
            Ok(range) => {
                let l = self.b.sint(32, range.left as i64);
                let l = self.fit(l, vty);
                self.b.write(var.clone(), l, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            Err(None) => {
                let z = self.b.sint(32, 0);
                let z = self.fit(z, vty);
                self.b.write(var.clone(), z, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            Err(Some(_)) => {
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
                self.b.jump(cond_blk);
            }
        }
        self.b.switch_to(cond_blk);
        let cur = self.b.read(var.clone(), vty);
        let c = match kind {
            Ok(range) => {
                let r = self.b.sint(32, range.right as i64);
                let op = if range.left >= range.right {
                    BinOp::Ge
                } else {
                    BinOp::Le
                };
                self.b.bin(op, cur, r)
            }
            Err(None) => {
                let size = if matches!(cty, Type::String) {
                    let sv = self.b.read(base.clone(), bty);
                    self.b.emit(int, Op::Str(carc_ir::StrOp::Len, vec![sv]))
                } else {
                    self.b.emit(
                        int,
                        Op::Agg {
                            op: AggOp::Size,
                            target: base.clone(),
                            args: vec![],
                            with: None,
                        },
                    )
                };
                self.b.bin(BinOp::Lt, cur, size)
            }
            Err(Some(_)) => {
                // Keep going while the array is non-empty and the key still exists (after
                // `next` runs off the end the key is unchanged, which the step block detects).
                self.b.emit(
                    bit,
                    Op::Agg {
                        op: AggOp::Exists,
                        target: base.clone(),
                        args: vec![cur],
                        with: None,
                    },
                )
            }
        };
        self.set_loc(sp);
        self.b.branch(c, body_blk, exit);
        self.b.switch_to(body_blk);
        let ep = if packed {
            base.clone()
        } else {
            BodyBuilder::index(base.clone(), self.b.read(var.clone(), vty))
        };
        self.foreach_dim(rest, ep, elem, body, sp, brk, step_blk);
        self.b.jump(step_blk);
        self.b.switch_to(step_blk);
        let cur = self.b.read(var.clone(), vty);
        match kind {
            Ok(range) => {
                let d = if range.left >= range.right { -1 } else { 1 };
                let one = self.b.sint(32, d);
                let n = self.b.bin(BinOp::Add, cur, one);
                let n = self.fit(n, vty);
                self.b.write(var, n, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            Err(None) => {
                let one = self.b.sint(32, 1);
                let n = self.b.bin(BinOp::Add, cur, one);
                let n = self.fit(n, vty);
                self.b.write(var, n, WriteKind::Blocking);
                self.b.jump(cond_blk);
            }
            Err(Some(_)) => {
                let next = self.b.emit(
                    vty,
                    Op::Agg {
                        op: AggOp::NextKey,
                        target: base,
                        args: vec![cur],
                        with: None,
                    },
                );
                // `next` returns the key unchanged when there is none: stop then.
                let moved = if self.is_bits(vty) {
                    self.b.bin(BinOp::Ne, next, cur)
                } else {
                    if matches!(self.b.types().get(vty), carc_ir::Type::Class(_)) {
                        self.handle_compare(next, cur, true, bit)
                    } else {
                        self.b
                            .emit(bit, Op::Str(carc_ir::StrOp::Ne, vec![next, cur]))
                    }
                };
                self.b.write(var, next, WriteKind::Blocking);
                self.b.branch(moved, cond_blk, exit);
            }
        }
        self.b.switch_to(exit);
    }

    fn for_loop(&mut self, s: Statement<'d>) {
        let vars = s.for_loop_vars();
        if !vars.is_empty() {
            for v in vars {
                if let Some(init) = v.initializer()
                    && let Some((p, ty)) = self.sym_place(v, init.source_range())
                {
                    self.inited.insert(v.id());
                    let val = self.expr(init);
                    let val = self.fit(val, ty);
                    self.b.write(p, val, WriteKind::Blocking);
                } else {
                    let _ = self.sym_place(v, s.source_range());
                }
            }
        } else {
            for e in s.for_loop_initializers() {
                self.expr(e);
            }
        }
        let Some(body) = s.body() else { return };
        self.loop_shape(s.condition(), Some(s.for_loop_steps()), body, false, None);
    }

    /// `randcase` (18.16): `r = $urandom_range(sum - 1)` picks the item whose cumulative weight
    /// first exceeds `r`, so a zero weight is never chosen; all-zero weights are an error
    /// (`V3Randomize.cpp` `visit(AstRandCase*)`, which counts from 1 with `<=`; same distribution).
    fn randcase(&mut self, s: Statement<'d>) {
        let items = s.randcase_items();
        let sp = s.source_range();
        // The weights are summed with the precision of the widest weight, each summand unsigned
        // (18.16): a 64-bit weight counts in full, a 4-bit one wraps with the sum.
        let mut vals = Vec::new();
        let mut w = 1u32;
        for it in &items {
            let v = self.expr(it.expr());
            if let Some(i) = self.bi(v) {
                w = w.max(i.width);
            }
            vals.push(v);
        }
        if w > 64 {
            self.unsup(sp, "randcase weight wider than 64 bits");
            return;
        }
        let u = self.b.types().bits(w, false, false);
        let mut ws = Vec::new();
        for v in vals {
            let v = match self.bi(v) {
                // a signed weight is reinterpreted as unsigned (18.16: "each summand is unsigned")
                Some(i) if i.signed => {
                    let same = self.b.types().bits(i.width, false, false);
                    self.convert(v, same)
                }
                _ => v,
            };
            ws.push(self.convert(v, u));
        }
        self.weighted_pick_w(sp, &ws, w, &mut |l, i| l.stmt(items[i].stmt()));
    }

    /// Runs `body(i)` for one index `i` drawn with probability `weights[i] / sum` (`u32` values;
    /// shared by `randcase` and multi-rule `randsequence` productions). An all-zero sum is the
    /// `randcase` error and runs nothing.
    pub(crate) fn weighted_pick(
        &mut self,
        sp: sv_lang::SourceSpan,
        weights: &[ValueId],
        body: &mut dyn FnMut(&mut Self, usize),
    ) {
        self.weighted_pick_w(sp, weights, 32, body)
    }

    /// `weighted_pick` over unsigned `w`-bit weights (1 to 64), the sum wrapping at `w` bits.
    /// Up to 32 bits the draw is one `$urandom_range(sum - 1, 0)`; a wider sum takes the
    /// remainder of a 64-bit random number (two `$urandom` calls, 18.16: "multiple calls").
    fn weighted_pick_w(
        &mut self,
        sp: sv_lang::SourceSpan,
        weights: &[ValueId],
        w: u32,
        body: &mut dyn FnMut(&mut Self, usize),
    ) {
        let wide = w > 32;
        let tw = self.b.types().bits(w, false, false);
        // the type the draw and the comparisons use
        let u = self
            .b
            .types()
            .bits(if wide { 64 } else { 32 }, false, false);
        let mut cum = Vec::new();
        let mut sum = self.b.uint(w, 0);
        for &x in weights {
            sum = self.b.bin(BinOp::Add, sum, x);
            sum = self.convert(sum, tw);
            cum.push(self.convert(sum, u));
        }
        let sum = self.convert(sum, u);
        let join = self.b.new_block();
        let (pick, none) = (self.b.new_block(), self.b.new_block());
        let zero = self.b.uint(if wide { 64 } else { 32 }, 0);
        let nz = self.b.bin(BinOp::Ne, sum, zero);
        self.b.branch(nz, pick, none);
        self.b.switch_to(none);
        // A bare error display, no `$stop` after it (`V3Randomize.cpp` builds a `DT_ERROR`).
        self.fire_message_stop(
            sp,
            Severity::Error,
            "All randcase items had 0 weights (IEEE 1800-2023 18.16)",
            Vec::new(),
            false,
        );
        self.b.jump(join);
        self.b.switch_to(pick);
        let r = if wide {
            let u32t = self.b.types().bits(32, false, false);
            let hi = self.sys_emit(u32t, SysFn::Urandom, vec![]);
            let lo = self.sys_emit(u32t, SysFn::Urandom, vec![]);
            let hi = self.b.zext(hi, 64);
            let lo = self.b.zext(lo, 64);
            let k32 = self.b.uint(64, 32);
            let hi = self.b.bin(BinOp::Shl, hi, k32);
            let any = self.b.bin(BinOp::Or, hi, lo);
            self.b.bin(BinOp::Mod, any, sum)
        } else {
            let one = self.b.uint(32, 1);
            let hi = self.b.bin(BinOp::Sub, sum, one);
            let hi = self.convert(hi, u);
            self.sys_emit(u, SysFn::UrandomRange, vec![Arg::Val(hi), Arg::Val(zero)])
        };
        for (i, &c) in cum.iter().enumerate() {
            let lt = self.b.bin(BinOp::Lt, r, c);
            let (hit, next) = (self.b.new_block(), self.b.new_block());
            self.b.branch(lt, hit, next);
            self.b.switch_to(hit);
            body(self, i);
            self.b.jump(join);
            self.b.switch_to(next);
        }
        self.b.jump(join);
        self.b.switch_to(join);
    }

    fn repeat(&mut self, s: Statement<'d>) {
        let (Some(e), Some(body)) = (s.expr().or_else(|| s.condition()), s.body()) else {
            return;
        };
        let t = self.b.types().bits(64, true, false);
        let v = self.expr(e);
        let Some(i) = self.bi(v) else {
            self.unsup(s.source_range(), "repeat count of this type");
            return;
        };
        // LRM 12.7.2: an unknown count is treated as zero (a count with any x/z bit is unknown).
        let unk = i.four_state.then(|| {
            let bt = self.b.types().bits(1, false, false);
            self.sys_emit(bt, SysFn::IsUnknown, vec![Arg::Val(v)])
        });
        let v = if i.four_state {
            let two = self.b.types().bits(i.width, i.signed, false);
            self.convert(v, two)
        } else {
            v
        };
        let mut v = self.convert(v, t);
        if let Some(u) = unk {
            let zero = self.b.sint(64, 0);
            v = self.b.mux(u, zero, v);
        }
        let l = self.b.local("repeat", t);
        self.b.write(Place::Local(l), v, WriteKind::Blocking);
        self.loop_shape(None, None, body, false, Some((l, t)));
    }
}

/// True if evaluating `e` calls a subroutine (so it may have side effects).
pub(crate) fn has_call(e: Expression<'_>) -> bool {
    match e.kind() {
        EK::Call => true,
        // Visit each part once: walking `operands` as well doubles the work per nesting level.
        EK::ConditionalOp => {
            e.conditions().iter().any(|c| has_call(c.expr()))
                || e.true_value().is_some_and(has_call)
                || e.false_value().is_some_and(has_call)
        }
        _ => e.operands().iter().any(|o| has_call(*o)),
    }
}

/// True if evaluating `e` can have an effect or fault that must not happen when the operator
/// skips it (LRM 11.3.5, 11.4.7, 11.4.11): a call, an assignment or `++`/`--` operator, or a
/// member select through a class handle (a null handle is a fatal error).
pub(crate) fn needs_lazy(e: Expression<'_>) -> bool {
    match e.kind() {
        EK::Call | EK::Assignment => true,
        EK::UnaryOp
            if matches!(
                e.unary_op(),
                Some(
                    sv_lang::UnaryOp::Preincrement
                        | sv_lang::UnaryOp::Predecrement
                        | sv_lang::UnaryOp::Postincrement
                        | sv_lang::UnaryOp::Postdecrement
                )
            ) =>
        {
            true
        }
        EK::MemberAccess
            if e.operands()
                .first()
                .copied()
                .or_else(|| e.operand())
                .and_then(|b| b.expr_type())
                .is_some_and(|t| t.canonical().is_class()) =>
        {
            true
        }
        EK::ConditionalOp => {
            e.conditions().iter().any(|c| needs_lazy(c.expr()))
                || e.true_value().is_some_and(needs_lazy)
                || e.false_value().is_some_and(needs_lazy)
        }
        _ => e.operands().iter().any(|o| needs_lazy(*o)),
    }
}

/// True if `s` contains a `fork`.
fn has_fork(s: Statement<'_>) -> bool {
    if s.kind() == SK::Block && s.block_kind() != Some(sv_lang::StatementBlockKind::Sequential) {
        return true;
    }
    s.as_sem_node()
        .children()
        .into_iter()
        .any(|n| n.as_statement().is_some_and(has_fork))
}

/// Collect the symbols named by `disable` statements below `s`: all of them, and those that sit
/// inside a fork branch.
fn scan_disables(
    s: Statement<'_>,
    in_fork: bool,
    all: &mut HashSet<SymbolId>,
    forked: &mut HashSet<SymbolId>,
    fork_blocks: &mut HashSet<SymbolId>,
) {
    if in_fork
        && s.kind() == SK::Block
        && let Some(b) = s.block_symbol().filter(|b| !b.name().is_empty())
    {
        fork_blocks.insert(b.id());
    }
    if s.kind() == SK::Disable
        && let Some(sym) = s.disable_target().and_then(|t| t.referenced_symbol())
    {
        all.insert(sym.id());
        if in_fork {
            forked.insert(sym.id());
        }
    }
    let in_fork = in_fork
        || (s.kind() == SK::Block
            && s.block_kind() != Some(sv_lang::StatementBlockKind::Sequential));
    for n in s.as_sem_node().children() {
        if let Some(c) = n.as_statement() {
            scan_disables(c, in_fork, all, forked, fork_blocks);
        }
    }
}

/// Collect the targets of `disable` statements that are not lexically inside the block they name.
fn scan_outside_disables(
    s: Statement<'_>,
    within: &mut Vec<SymbolId>,
    out: &mut HashSet<SymbolId>,
) {
    if s.kind() == SK::Disable
        && let Some(sym) = s.disable_target().and_then(|t| t.referenced_symbol())
        && !within.contains(&sym.id())
    {
        out.insert(sym.id());
    }
    let blk = (s.kind() == SK::Block)
        .then(|| s.block_symbol().filter(|b| !b.name().is_empty()))
        .flatten();
    if let Some(b) = &blk {
        within.push(b.id());
    }
    for n in s.as_sem_node().children() {
        if let Some(c) = n.as_statement() {
            scan_outside_disables(c, within, out);
        }
    }
    if blk.is_some() {
        within.pop();
    }
}

/// The statements of a list or block, including the `Invalid` ones (`statements()` skips them):
/// see the `SK::Invalid` arm of `Lower::stmt`.
fn statements_all(s: Statement<'_>) -> Vec<Statement<'_>> {
    s.as_sem_node()
        .children_with_invalid()
        .into_iter()
        .filter_map(|n| n.as_statement())
        .collect()
}

impl<'a, 'd> crate::expr::Cx<'a, 'd> {
    /// The named blocks of this definition that a `disable` in another process or subroutine
    /// names (computed once). Such a block must be entered as a scope so that the other thread
    /// can end it.
    pub(crate) fn external_disables(&mut self) -> &HashSet<SymbolId> {
        if self.ext_disables.is_none() {
            let mut blocks = std::collections::HashMap::new();
            let mut dis: std::collections::HashMap<SymbolId, HashSet<usize>> =
                std::collections::HashMap::new();
            let mut p = 0;
            walk_disable_members(self.info().body, &mut p, &mut blocks, &mut dis);
            let ext = dis
                .into_iter()
                .filter(|(b, ps)| blocks.get(b).is_some_and(|own| ps.iter().any(|q| q != own)))
                .map(|(b, _)| b)
                .collect();
            self.ext_disables = Some(ext);
        }
        self.ext_disables.as_ref().expect("computed")
    }
}

/// Number the processes and subroutines below `body` and record, per named block, the one that
/// declares it and, per `disable` target, the ones that name it.
fn walk_disable_members<'d>(
    body: sv_lang::Symbol<'d>,
    p: &mut usize,
    blocks: &mut std::collections::HashMap<SymbolId, usize>,
    dis: &mut std::collections::HashMap<SymbolId, HashSet<usize>>,
) {
    for m in body.members() {
        match m.kind() {
            sv_lang_kinds::SymbolKind::ProceduralBlock | sv_lang_kinds::SymbolKind::Subroutine => {
                if let Some(st) = m.body() {
                    collect_disables(st, *p, blocks, dis);
                }
                *p += 1;
            }
            sv_lang_kinds::SymbolKind::GenerateBlock
            | sv_lang_kinds::SymbolKind::GenerateBlockArray => {
                walk_disable_members(m, p, blocks, dis);
            }
            _ => {}
        }
    }
}

fn collect_disables(
    s: Statement<'_>,
    p: usize,
    blocks: &mut std::collections::HashMap<SymbolId, usize>,
    dis: &mut std::collections::HashMap<SymbolId, HashSet<usize>>,
) {
    if s.kind() == SK::Block
        && let Some(b) = s.block_symbol().filter(|b| !b.name().is_empty())
    {
        blocks.entry(b.id()).or_insert(p);
    }
    if s.kind() == SK::Disable
        && let Some(sym) = s.disable_target().and_then(|t| t.referenced_symbol())
    {
        dis.entry(sym.id()).or_default().insert(p);
    }
    for n in s.as_sem_node().children() {
        if let Some(c) = n.as_statement() {
            collect_disables(c, p, blocks, dis);
        }
    }
}
