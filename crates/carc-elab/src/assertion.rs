// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Concurrent assertions (`assert`/`assume`/`cover property`): clock, `disable iff`, assertion
//! control and the action blocks around the sequence and property engine (`sva.rs`,
//! `sva_prop.rs`, `sva_ast.rs`).
//!
//! The assertion is one `always @(clock)` process. Per tick it reads the preponed shadows
//! (`$sampled`, IEEE 1800-2023 16.5.1), advances the engine's state vectors, and runs the action
//! blocks, in that process, reading live values (the action block is not sampled). The actions
//! are placed as V3AssertNfa places them: the assertion is `if (!reject) pass else fail` once
//! per tick; a tick with a failed attempt runs no pass action (not even a vacuous one).

use crate::expr::Lower;
use crate::sva::{CNT_W, Eng};
use crate::sva_ast::Parser;
use carc_ir::{BinOp, EventExpr, Idx, Place, TypeId, UnOp, ValueId, WriteKind};
use sv_lang::{Expression, Statement};
use sv_lang_kinds::AssertionExprKind as AK;

/// Events and queries of the VPI assertion layer (`carcilator-vpi/src/assertion.rs`).
const VEV_START: u32 = 0;
const VEV_SUCCESS: u32 = 1;
const VEV_VACUOUS: u32 = 2;
const VEV_FAIL: u32 = 3;
const VQ_START_ON: u32 = 0;
const VQ_PASS_ACT: u32 = 1;
const VQ_VAC_ACT: u32 = 2;
const VQ_FAIL_ACT: u32 = 3;
const VQ_KILL: u32 = 4;

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The leading clocking event of the concurrent assertion `s`, if it has one.
    pub(crate) fn assertion_clock(&mut self, s: Statement<'d>) -> Option<EventExpr> {
        let mut node = s.as_sem_node().children().first().copied()?;
        // The clocking event and `disable iff` may wrap the property in either order.
        loop {
            let a = node.as_assertion_expr()?;
            let kids = a.children();
            match a.kind() {
                AK::Clocking => {
                    let tc = kids.first()?.as_timing_control()?;
                    return self.event_expr(tc, s.source_range());
                }
                AK::DisableIff if kids.len() == 2 => node = kids[1],
                // A named property whose body carries the clocking event.
                AK::Simple => {
                    let e = kids.first()?.as_expression()?;
                    if e.kind() != sv_lang_kinds::ExpressionKind::AssertionInstance {
                        return None;
                    }
                    node = *e.children().first()?;
                }
                _ => return None,
            }
        }
    }

    /// The sensitivity of a multiclocked assertion (`docs/sva-multiclock.md`): every change of every
    /// clock signal. `None` when the assertion has one clock.
    pub(crate) fn assertion_union_clock(
        &mut self,
        s: Statement<'d>,
        lead: &EventExpr,
        lead_in_tree: bool,
    ) -> Option<EventExpr> {
        let mut clocks = vec![lead.clone()];
        let root = s.as_sem_node().children().first().copied()?;
        // A singly clocked assertion (the common case) has one clocking event, the leading one:
        // nothing else to read.
        if Self::count_clockings(root, 0) <= usize::from(lead_in_tree) {
            return None;
        }
        // Reading the nested clocking events must leave the leading event's `iff` guard alone.
        let (guard, sigs) = (self.event_guard, self.signal_events);
        self.collect_clocks(root, s.source_range(), &mut clocks, 0);
        self.event_guard = guard;
        self.signal_events = sigs;
        if clocks.len() < 2 {
            return None;
        }
        let mut terms: Vec<carc_ir::EventTerm> = Vec::new();
        for c in &clocks {
            for t in &c.terms {
                let ct = carc_ir::EventTerm {
                    edge: carc_ir::Edge::Change,
                    place: t.place.clone(),
                    iff: None,
                };
                if !terms.contains(&ct) {
                    terms.push(ct);
                }
            }
        }
        Some(EventExpr { terms })
    }

    fn count_clockings(n: sv_lang::SemNode<'d>, depth: u32) -> usize {
        if depth > 48 {
            return 0;
        }
        if let Some(a) = n.as_assertion_expr() {
            let own = usize::from(a.kind() == AK::Clocking);
            return own
                + a.children()
                    .into_iter()
                    .map(|k| Self::count_clockings(k, depth + 1))
                    .sum::<usize>();
        }
        match n.as_expression() {
            Some(e)
                if e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance
                    && e.is_recursive_property() != Some(true) =>
            {
                e.children()
                    .into_iter()
                    .map(|k| Self::count_clockings(k, depth + 1))
                    .sum()
            }
            _ => 0,
        }
    }

    fn collect_clocks(
        &mut self,
        n: sv_lang::SemNode<'d>,
        sp: sv_lang::SourceSpan,
        out: &mut Vec<EventExpr>,
        depth: u32,
    ) {
        if depth > 48 {
            return;
        }
        if let Some(a) = n.as_assertion_expr() {
            let kids = a.children();
            if a.kind() == AK::Clocking
                && let Some(tc) = kids.first().and_then(|k| k.as_timing_control())
                && let Some(ev) = self.event_expr(tc, sp)
                && !out.contains(&ev)
            {
                out.push(ev);
            }
            for k in kids {
                self.collect_clocks(k, sp, out, depth + 1);
            }
        } else if let Some(e) = n.as_expression()
            && e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance
            && e.is_recursive_property() != Some(true)
        {
            for k in e.children() {
                self.collect_clocks(k, sp, out, depth + 1);
            }
        }
    }

    /// The tick bit of each clock of a multiclocked assertion at this activation: the clock
    /// signal changed in the way its event expression names, comparing the value now with the
    /// value at the previous activation (the preponed shadow at the first one).
    fn clock_ticks(
        &mut self,
        clocks: &[EventExpr],
        n: usize,
        sp: sv_lang::SourceSpan,
    ) -> Option<Vec<ValueId>> {
        use carc_ir::Edge;
        let bt: TypeId = self.b.types().bits(1, false, false);
        let primed = self.cx.samp.alloc(format!("__Vmc{n}_primed"), bt, None);
        let pr = self.b.read(Place::Var(primed), bt);
        let mut out = Vec::new();
        let mut stores: Vec<(carc_ir::VarId, ValueId)> = Vec::new();
        for (k, ev) in clocks.iter().enumerate() {
            let mut fired: Option<ValueId> = None;
            for (ti, term) in ev.terms.iter().enumerate() {
                let Place::Var(v) = term.place else {
                    self.unsup(
                        sp,
                        "multiclocked assertion over a clock that is not a plain variable",
                    );
                    return None;
                };
                if term.iff.is_some() || !matches!(term.edge, Edge::Pos | Edge::Neg | Edge::Change)
                {
                    self.unsup(
                        sp,
                        "multiclocked assertion over a clock with `iff` or a named event",
                    );
                    return None;
                }
                let vty = self.cx.info().var_ty[v.index()];
                let cur = self.b.read(Place::Var(v), vty);
                let sh = self.cx.shadow_of(v);
                let shv = self.b.read(Place::Var(sh), vty);
                let pv = self
                    .cx
                    .samp
                    .alloc(format!("__Vmc{n}_prev{k}_{ti}"), vty, None);
                let pvv = self.b.read(Place::Var(pv), vty);
                let prev = self.b.mux(pr, pvv, shv);
                stores.push((pv, cur));
                let f = if term.edge == Edge::Change {
                    self.b.bin(BinOp::CaseNe, prev, cur)
                } else {
                    let zero = self.b.uint(32, 0);
                    let (c, p) = (self.b.extract(cur, zero, 1), self.b.extract(prev, zero, 1));
                    let (c0, c1) = (self.b.uint(1, 0), self.b.uint(1, 1));
                    let is = |lw: &mut Self, x: ValueId, k: ValueId| lw.b.bin(BinOp::CaseEq, x, k);
                    let (cz, co) = (is(self, c, c0), is(self, c, c1));
                    let (pz, po) = (is(self, p, c0), is(self, p, c1));
                    let (ncz, nco) = (self.b.un(UnOp::LogNot, cz), self.b.un(UnOp::LogNot, co));
                    let (npz, npo) = (self.b.un(UnOp::LogNot, pz), self.b.un(UnOp::LogNot, po));
                    // posedge: 0 -> {1,x,z} or {x,z} -> 1; negedge: 1 -> {0,x,z} or {x,z} -> 0.
                    let (from, to_other, mid, to) = if term.edge == Edge::Pos {
                        (pz, ncz, npz, (npo, co))
                    } else {
                        (po, nco, npo, (npz, cz))
                    };
                    let a = self.b.bin(BinOp::LogAnd, from, to_other);
                    let b = self.b.bin(BinOp::LogAnd, mid, to.0);
                    let b = self.b.bin(BinOp::LogAnd, b, to.1);
                    self.b.bin(BinOp::LogOr, a, b)
                };
                fired = Some(match fired {
                    Some(x) => self.b.bin(BinOp::LogOr, x, f),
                    None => f,
                });
            }
            out.push(fired?);
        }
        for (v, cur) in stores {
            self.b.write(Place::Var(v), cur, WriteKind::Blocking);
        }
        let one = self.b.uint(1, 1);
        self.b.write(Place::Var(primed), one, WriteKind::Blocking);
        Some(out)
    }

    pub(crate) fn sampled_bit(&mut self, e: Expression<'d>) -> ValueId {
        let v = self.sampled_expr(e);
        self.cond_bit(v)
    }

    /// `if (cond) { body }` where `body` emits code.
    pub(crate) fn when(&mut self, cond: ValueId, body: impl FnOnce(&mut Self)) {
        let (t, j) = (self.b.new_block(), self.b.new_block());
        self.b.branch(cond, t, j);
        self.b.switch_to(t);
        body(self);
        self.b.jump(j);
        self.b.switch_to(j);
    }

    /// The VPI assertion object of the statement at `sp` (`--vpi` only, 39.4).
    fn vpi_assert_obj(&self, sp: sv_lang::SourceSpan) -> Option<u32> {
        if !self.cx.mode.vpi {
            return None;
        }
        let l = self.cx.design.session().resolve_location(sp.start)?;
        self.cx
            .info()
            .vpi_assert
            .get(&(l.line as u32, l.column as u32))
            .copied()
    }

    /// An event of assertion `obj` for the VPI layer (`cbAssertionStart` ... `cbAssertionFailure`).
    fn vpi_event(&mut self, obj: u32, ev: u32) {
        let void = self.b.types().void();
        self.b.emit(
            void,
            carc_ir::Op::SysCall(
                carc_ir::SysFn::Ignored(format!("vpiassert\u{1}{obj}\u{1}e{ev}")),
                Vec::new(),
            ),
        );
    }

    /// A control query of the VPI layer for assertion `obj` (`w` bits).
    fn vpi_query(&mut self, obj: u32, q: u32, w: u32) -> ValueId {
        let t = self.b.types().bits(w, false, false);
        self.b.emit(
            t,
            carc_ir::Op::SysCall(
                carc_ir::SysFn::Ignored(format!("vpiassert\u{1}{obj}\u{1}q{q}")),
                Vec::new(),
            ),
        )
    }

    /// The pass action of an attempt: the VPI success event, then the user statement, which
    /// `vpi_control(vpiAssertionDisablePassAction ...)` can switch off.
    fn pass_run(&mut self, vobj: Option<u32>, p: Option<Statement<'d>>, vacuous: bool) {
        if let Some(o) = vobj {
            self.vpi_event(o, if vacuous { VEV_VACUOUS } else { VEV_SUCCESS });
        }
        let Some(p) = p else { return };
        match vobj {
            Some(o) => {
                let en = self.vpi_query(o, if vacuous { VQ_VAC_ACT } else { VQ_PASS_ACT }, 1);
                self.when(en, |lw| lw.stmt(p));
            }
            None => self.stmt(p),
        }
    }

    /// The pass action: once per tick in which an attempt passes (V3AssertNfa gates the action
    /// on one match expression), or, for `cover sequence`, once per match (`per_match`).
    #[allow(clippy::too_many_arguments)]
    fn pass_each(
        &mut self,
        vec: Option<(ValueId, u32)>,
        matched: ValueId,
        pass_on: ValueId,
        p: Option<Statement<'d>>,
        user: Option<u64>,
        per_match: bool,
        count: Option<ValueId>,
        vobj: Option<u32>,
    ) {
        // The user coverage point counts with each run of the pass action.
        let run = |lw: &mut Self| {
            if let Some(id) = user {
                lw.cov_hit_id(id);
            }
            lw.pass_run(vobj, p, false);
        };
        match vec {
            _ if count.is_some() => {
                // An unbounded sequence counts the matches of all its attempts at this tick; a
                // clock hand-off that carried several attempts passes once for each (16.14).
                let n = count.unwrap_or(matched);
                let m = self.b.replicate(pass_on, CNT_W);
                let n = self.b.bin(BinOp::And, n, m);
                self.repeat_n(n, &mut |lw| run(lw));
            }
            Some((v, w)) if w > 1 && per_match => {
                let m = self.b.replicate(pass_on, w);
                let v = self.b.bin(BinOp::And, v, m);
                self.per_set_bit(v, w, &mut |lw| run(lw));
            }
            _ => {
                let _ = pass_on;
                self.when(matched, |lw| run(lw));
            }
        }
    }

    /// Run `f` `n` times (`n` is a 32-bit count).
    pub(crate) fn repeat_n(&mut self, n: ValueId, f: &mut dyn FnMut(&mut Self)) {
        let i32t: TypeId = self.b.types().bits(32, false, false);
        let i = self.b.local("__Vsva_n", i32t);
        let zero = self.b.uint(32, 0);
        self.b.write(Place::Local(i), zero, WriteKind::Blocking);
        let (head, body, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let iv = self.b.read(Place::Local(i), i32t);
        let more = self.b.bin(BinOp::Lt, iv, n);
        self.b.branch(more, body, exit);
        self.b.switch_to(body);
        f(self);
        let iv = self.b.read(Place::Local(i), i32t);
        let one = self.b.uint(32, 1);
        let nx = self.b.bin(BinOp::Add, iv, one);
        self.b.write(Place::Local(i), nx, WriteKind::Blocking);
        self.b.jump(head);
        self.b.switch_to(exit);
    }

    /// Run `f` once for every set bit of the `w`-bit vector `v` (a loop for wide vectors).
    pub(crate) fn per_set_bit(&mut self, v: ValueId, w: u32, f: &mut dyn FnMut(&mut Self)) {
        if w <= 4 {
            for k in 0..w {
                let lsb = self.b.uint(32, u64::from(k));
                let bit = self.b.extract(v, lsb, 1);
                self.when(bit, |lw| f(lw));
            }
            return;
        }
        let i32t: TypeId = self.b.types().bits(32, false, false);
        let i = self.b.local("__Vsva_i", i32t);
        let zero = self.b.uint(32, 0);
        self.b.write(Place::Local(i), zero, WriteKind::Blocking);
        let (head, body, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let iv = self.b.read(Place::Local(i), i32t);
        let lim = self.b.uint(32, u64::from(w));
        let more = self.b.bin(BinOp::Lt, iv, lim);
        self.b.branch(more, body, exit);
        self.b.switch_to(body);
        let iv = self.b.read(Place::Local(i), i32t);
        let bit = self.b.extract(v, iv, 1);
        self.when(bit, |lw| f(lw));
        let iv = self.b.read(Place::Local(i), i32t);
        let one = self.b.uint(32, 1);
        let nx = self.b.bin(BinOp::Add, iv, one);
        self.b.write(Place::Local(i), nx, WriteKind::Blocking);
        self.b.jump(head);
        self.b.switch_to(exit);
    }

    /// The clocking event of a sequence body: its own `@(...)`, else the default clocking.
    fn sequence_clock(
        &mut self,
        body: sv_lang::SemNode<'d>,
        sp: sv_lang::SourceSpan,
    ) -> Option<EventExpr> {
        let mut node = body;
        loop {
            let a = node.as_assertion_expr()?;
            let kids = a.children();
            match a.kind() {
                AK::Clocking => {
                    let tc = kids.first()?.as_timing_control()?;
                    return self.event_expr(tc, sp);
                }
                AK::DisableIff if kids.len() == 2 => node = kids[1],
                AK::Simple => {
                    let e = kids.first()?.as_expression()?;
                    if e.kind() != sv_lang_kinds::ExpressionKind::AssertionInstance {
                        break;
                    }
                    node = *e.children().first()?;
                }
                _ => break,
            }
        }
        let ci = self.default_clocking()?;
        self.clocking_event(ci)
    }

    /// The `default disable iff` condition that applies to assertion `s` (16.15), when the
    /// assertion has no `disable iff` of its own.
    fn default_disable(&mut self, s: Statement<'d>) -> Option<crate::defdis::DisExpr<'d>> {
        let trees = self.cx.design.syntax_trees();
        let inst = self.cx.checker_inst;
        let text =
            crate::defdis::text_for(&trees, &mut self.cx.defdis_cache, |t| s.syntax(t), inst)?;
        let names = crate::defdis::name_lookup(self);
        let d = crate::defdis::parse(&text, &names);
        if d.is_none() {
            // Not silently ignored: the assertion would fire while the design is in reset.
            self.unsup(
                s.source_range(),
                &format!("default disable iff ({text}): this condition form"),
            );
        }
        d
    }

    /// The value of a default disable condition.
    fn default_disable_value(&mut self, d: &crate::defdis::DisExpr<'d>) -> ValueId {
        self.dis_value(d)
    }

    /// The body of the process that aborts the attempts of an assertion whenever its `disable iff`
    /// condition becomes true, between clock ticks too (IEEE 1800-2023 16.12.14).
    pub(crate) fn lower_disable_clear(&mut self, dc: crate::expr::DisClear<'d>) {
        let mut dis: Option<ValueId> = None;
        for &d in &dc.disable {
            let v = self.expr(d);
            let c = self.cond_bit(v);
            dis = Some(match dis {
                Some(x) => self.b.bin(BinOp::LogOr, x, c),
                None => c,
            });
        }
        if let Some(d) = &dc.default {
            let c = self.default_disable_value(d);
            dis = Some(match dis {
                Some(x) => self.b.bin(BinOp::LogOr, x, c),
                None => c,
            });
        }
        if let (Some(d), Some(dv)) = (dis, dc.dis_var) {
            // a static assertion: the reporting process clears the attempts
            self.b.write(Place::Var(dv), d, WriteKind::Blocking);
        } else if let Some(d) = dis {
            let state = dc.state;
            self.when(d, |lw| {
                for (p, w) in state {
                    let z = lw.b.uint(w, 0);
                    lw.b.write(Place::Var(p), z, WriteKind::Blocking);
                }
            });
        }
        self.b.ret(None);
    }

    /// The body of the process behind an asynchronous `accept_on` / `reject_on`: when the
    /// condition holds (current value, in any time step) the live attempts are dropped, and for a
    /// reject they are reported failed at the next tick.
    pub(crate) fn lower_async_abort(&mut self, ab: crate::expr::AsyncAbort<'d>) {
        let v = self.expr(ab.cond);
        let c = self.cond_bit(v);
        self.when(c, |lw| {
            let mut live: Option<ValueId> = None;
            if let Some(fail) = ab.fail {
                for &(p, w) in &ab.state {
                    let ty = lw.b.types().bits(w, false, false);
                    let r = lw.b.read(Place::Var(p), ty);
                    let nz = lw.b.un(UnOp::RedOr, r);
                    live = Some(match live {
                        Some(l) => lw.b.bin(BinOp::LogOr, l, nz),
                        None => nz,
                    });
                }
                let one = lw.b.uint(1, 1);
                let bt = lw.b.types().bits(1, false, false);
                let cur = lw.b.read(Place::Var(fail), bt);
                let any = live.unwrap_or(one);
                let nf = lw.b.bin(BinOp::LogOr, cur, any);
                lw.b.write(Place::Var(fail), nf, WriteKind::Blocking);
            }
            for &(p, w) in &ab.state {
                let z = lw.b.uint(w, 0);
                lw.b.write(Place::Var(p), z, WriteKind::Blocking);
            }
        });
        self.b.ret(None);
    }

    /// The body of the process that triggers the hidden event `ev` of the sequence event `@seq`
    /// whenever the sequence `e` has a match at its clock. Returns the clocking event.
    pub(crate) fn lower_seq_event(
        &mut self,
        ev: carc_ir::VarId,
        e: Expression<'d>,
    ) -> Option<EventExpr> {
        let sp = e.source_range();
        let Some(body) = e.children().first().copied() else {
            self.unsup(sp, "sequence event");
            self.b.ret(None);
            return None;
        };
        let Some(clock) = self.sequence_clock(body, sp) else {
            self.unsup(sp, "sequence event without a clock");
            self.b.ret(None);
            return None;
        };
        self.clock = Some(clock.clone());
        let n = self.cx.samp.pasts.len() + self.cx.samp.vars.len();
        let trees = self.cx.design.syntax_trees();
        let root = {
            let mut p = Parser::new(self, &trees, sp);
            let r = p.root(body);
            if p.failed {
                self.b.ret(None);
                return Some(clock);
            }
            r
        };
        let Some(root) = root else {
            self.unsup(sp, "sequence event");
            self.b.ret(None);
            return Some(clock);
        };
        if root.clocks.len() > 1 {
            self.unsup(sp, "sequence event over a multiclocked sequence");
            self.b.ret(None);
            return Some(clock);
        }
        let one = self.b.uint(1, 1);
        let matched = {
            let mut eng = Eng::new(self, sp, n);
            // Every match of every attempt ends the sequence (IEEE 1800-2023 16.14.3).
            eng.all_matches = true;
            eng.bind_inits(&root.local_inits);
            let o = eng.prop_out(&root.prop, one);
            if o.is_some() && !eng.failed {
                eng.flush();
                for c in std::mem::take(&mut eng.mc_warn) {
                    eng.lw.when(c, |lw| {
                        lw.fire_message_stop(
                            sp,
                            carc_ir::Severity::Warning,
                            "attempts with different local-variable values reached one clock hand-off; they are evaluated with the latest (IEEE 1800-2023 16.13.7 is carried per hand-off, not per attempt)",
                            Vec::new(),
                            false,
                        );
                    });
                }
            }
            if eng.failed {
                None
            } else {
                o.map(|o| o.matched)
            }
        };
        if let Some(m) = matched {
            let flag = self
                .cx
                .seq_flags
                .iter()
                .find(|(e, _)| *e == ev)
                .map(|x| x.1);
            self.when(m, |lw| {
                let vt = lw.b.types().void();
                lw.b.emit(vt, carc_ir::Op::Trigger(Place::Var(ev)));
                if let Some(f) = flag {
                    let one = lw.b.uint(1, 1);
                    lw.b.write(Place::Var(f), one, WriteKind::Blocking);
                }
            });
        }
        self.b.ret(None);
        Some(clock)
    }

    /// The `final` process of a strong property: when attempts are still open at the end of the
    /// simulation (`flag`), report the assertion as failed once (V3AssertNfa.cpp:2865-2898).
    pub(crate) fn lower_eos_final(&mut self, eos: crate::expr::Eos<'d>) {
        let crate::expr::Eos {
            flag,
            span: sp,
            dir,
            fail,
            clock,
        } = eos;
        self.clock = clock;
        use crate::assertctl::CONCURRENT;
        use carc_ir::AssertQuery;
        let bt: TypeId = self.b.types().bits(1, false, false);
        let pending = self.b.read(Place::Var(flag), bt);
        let on = self.assert_ctl_get(AssertQuery::On, CONCURRENT, dir);
        let both = self.b.bin(BinOp::LogAnd, on, pending);
        // The else action runs for an obligation still open at the end of the simulation, as it
        // does for a failure during it; without one the standard message is printed.
        self.when(both, |lw| match fail {
            Some(f) => lw.stmt(f),
            None => {
                lw.fire_assert_message(sp, "");
            }
        });
        self.b.ret(None);
    }

    /// Is `e` a `!==` against a constant with unknown bits of an operand that is two-state here?
    /// Then it is true at every tick.
    fn never_x_check(&mut self, e: Expression<'d>) -> bool {
        if e.kind() != sv_lang_kinds::ExpressionKind::BinaryOp
            || e.binary_op() != Some(sv_lang::BinaryOp::CaseInequality)
        {
            return false;
        }
        let mut v = self.expr(e);
        let body = self.b.body();
        while let carc_ir::Op::Cast(x) | carc_ir::Op::ZExt(x) = body.values[v].op {
            v = x;
        }
        if std::env::var_os("CARC_SVA_DEBUG").is_some() {
            eprintln!("never_x_check: {:?}", body.values[v].op);
        }
        let carc_ir::Op::Bin(carc_ir::BinOp::CaseNe, a, b) = body.values[v].op else {
            return false;
        };
        let unknown_const = matches!(
            &body.values[b].op,
            carc_ir::Op::Const(carc_ir::Const::Bits(c)) if c.unknown.iter().any(|u| *u != 0)
        );
        unknown_const && !self.b.info(a).four_state
    }

    /// `expect (@(clk) prop) pass else fail` (IEEE 1800-2023 16.17): the executing process blocks;
    /// one attempt of `prop` starts at the next clocking event and the process goes on at the first
    /// tick at which that attempt succeeds or fails, running the pass or the fail statement. The
    /// attempt is evaluated inline (a loop over clocking events with the assertion engine advanced
    /// once per tick), so the property may read automatic variables of the process.
    fn expect_stmt(&mut self, s: Statement<'d>) {
        let sp = s.source_range();
        let ev = match self.assertion_clock(s) {
            Some(ev) => Some(ev),
            None => self
                .default_clocking()
                .and_then(|ci| self.clocking_event(ci)),
        };
        let Some(ev) = ev else {
            self.unsup(sp, "expect without a clocking event");
            return;
        };
        let Some(top) = s.as_sem_node().children().first().copied() else {
            return;
        };
        let trees = self.cx.design.syntax_trees();
        let root = {
            let mut p = Parser::new(self, &trees, sp);
            let r = p.root(top);
            if p.failed {
                return;
            }
            r
        };
        let Some(root) = root else {
            self.unsup(sp, "expect property");
            return;
        };
        if root.clocks.len() > 1 {
            self.unsup(sp, "expect over a multiclocked property");
            return;
        }
        if !root.disable.is_empty() {
            self.unsup(sp, "disable iff in an expect property");
            return;
        }
        let action = |a: Option<Statement<'d>>| {
            a.filter(|a| a.kind() != sv_lang_kinds::StatementKind::Empty)
        };
        let (pass, fail) = (
            action(s.assertion_if_true()),
            action(s.assertion_if_false()),
        );
        if !self.cx.samp.enabled {
            self.unsup(sp, "expect outside a module, interface or program");
            return;
        }
        let bt: TypeId = self.b.types().bits(1, false, false);
        let n = self.cx.samp.pasts.len() + self.cx.samp.vars.len();
        let first = self.cx.samp.alloc(format!("__Vexpect{n}_first"), bt, None);
        let req = self.cx.samp.alloc(format!("__Vexpect{n}_req"), bt, None);
        let ack = self.cx.samp.alloc(format!("__Vexpect{n}_ack"), bt, None);
        self.cx.samp.expect_hops.push((req, ack));
        let one = self.b.uint(1, 1);
        self.b.write(Place::Var(first), one, WriteKind::Blocking);
        let (lp, body, ok, bad, join) = (
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
            self.b.new_block(),
        );
        self.b.jump(lp);
        self.b.switch_to(lp);
        self.b.wait(ev.clone(), body);
        self.b.switch_to(body);
        let saved_clock = self.clock.replace(ev);
        let (outcome, state) = {
            let start = self.b.read(Place::Var(first), bt);
            let mut eng = Eng::new(self, sp, n);
            eng.bind_inits(&root.local_inits);
            let o = eng.prop_out(&root.prop, start);
            if o.is_some() && !eng.failed {
                eng.flush();
            }
            (if eng.failed { None } else { o }, eng.state.clone())
        };
        self.live_sampled = false;
        self.clock = saved_clock;
        let Some(out) = outcome else {
            self.b.ret(None);
            self.b.switch_to(join);
            return;
        };
        if out.implication && out.vacuous.is_none() {
            self.unsup(
                sp,
                "expect over an implication whose antecedent spans several ticks",
            );
            self.b.ret(None);
            self.b.switch_to(join);
            return;
        }
        let zero1 = self.b.uint(1, 0);
        self.b.write(Place::Var(first), zero1, WriteKind::Blocking);
        let reject = out
            .bads
            .iter()
            .copied()
            .reduce(|a, b| self.b.bin(BinOp::LogOr, a, b));
        let success = match out.vacuous {
            Some(v) => self.b.bin(BinOp::LogOr, out.matched, v),
            None => out.matched,
        };
        let chk = self.b.new_block();
        match reject {
            Some(r) => self.b.branch(r, bad, chk),
            None => self.b.jump(chk),
        }
        self.b.switch_to(chk);
        self.b.branch(success, ok, lp);
        // Both exits leave the engine's state clear for the next execution of the statement.
        for (blk, passed) in [(ok, true), (bad, false)] {
            self.b.switch_to(blk);
            for &(p, w) in &state {
                let z = self.b.uint(w, 0);
                self.b.write(Place::Var(p), z, WriteKind::Blocking);
            }
            // The statement after the expect runs after the Observed region of this time step.
            let r = self.b.read(Place::Var(req), bt);
            let nr = self.b.un(UnOp::Not, r);
            self.b.write(Place::Var(req), nr, WriteKind::Blocking);
            let resume = self.b.new_block();
            let hop = carc_ir::EventExpr {
                terms: vec![carc_ir::EventTerm {
                    edge: carc_ir::Edge::Change,
                    place: Place::Var(ack),
                    iff: None,
                }],
            };
            self.b.wait(hop, resume);
            self.b.switch_to(resume);
            match (passed, pass, fail) {
                (true, Some(p), _) => self.stmt(p),
                (false, _, Some(f)) => self.stmt(f),
                (false, _, None) => {
                    use crate::assertctl::CONCURRENT;
                    use carc_ir::AssertQuery;
                    let on = self.assert_ctl_get(
                        AssertQuery::FailOn,
                        CONCURRENT,
                        crate::assertctl::ASSERT,
                    );
                    self.when(on, |lw| {
                        lw.fire_assert_message(sp, "'expect' failed.");
                    });
                }
                _ => {}
            }
            self.b.jump(join);
        }
        self.b.switch_to(join);
    }

    /// May the concurrent assertion `s` run as a static clocked unit that reads the variables
    /// themselves instead of Preponed shadows (`docs/spikes/v9-svast.md`)? The unit sees the values
    /// the static schedule has at the edge, which are the Preponed values unless a process writes a
    /// variable of the property with a blocking assignment in the same time step: those assertions,
    /// `.triggered` / `.matched`, the global clock and clocked sampled-value functions on another clock
    /// keep the event-kernel lowering.
    fn static_no(&self, which: u32) -> bool {
        if std::env::var_os("CARC_SVA_DEBUG").is_some() {
            eprintln!("sva-dbg: not static, reason #{which} (see static_sva_ok)");
        }
        false
    }

    fn static_sva_ok(
        &mut self,
        s: Statement<'d>,
        top: sv_lang::SemNode<'d>,
        has_dis: bool,
    ) -> bool {
        use sv_lang_kinds::{ExpressionKind as EK, SymbolKind as YK};
        if std::env::var_os("CARC_NO_SVA_STATIC").is_some()
            || self.cx.mode.no_static_sva
            || !self.cx.lrm_assertions()
            || self.no_static_sva
            || !self.sva_site
            || self.cx.arm.is_some()
            || self.cx.checker_reach.is_some()
            || self.cx.checker_inst.is_some()
            || self.cx.in_class
        {
            return self.static_no(1);
        }
        if self.cx.mode.sva_off || self.cx.info().sva_deny.contains(&self.cx.item_idx) {
            return self.static_no(2);
        }
        if self.cx.blk_written.is_none() {
            let set = blocking_written(self.cx.info());
            self.cx.blk_written = Some(set);
        }
        let blk = self.cx.blk_written.as_ref().unwrap();
        let mut stack = vec![top];
        while let Some(n) = stack.pop() {
            if let Some(e) = n.as_expression() {
                match e.kind() {
                    EK::Call => {
                        let name = e.call_subroutine_name().unwrap_or_default();
                        // The sampled-value functions keep a chain that advances on the clock of
                        // the assertion (`PastReq::live`): another clocking event, the global
                        // clock and the future functions keep the event-kernel lowering.
                        let sampled = matches!(
                            name.as_str(),
                            "$sampled" | "$past" | "$rose" | "$fell" | "$stable" | "$changed"
                        );
                        if sampled
                            && e.operands().iter().any(|a| {
                                a.kind() == EK::ClockingEvent
                                    || (a.kind() == EK::Call
                                        && a.call_subroutine_name().as_deref()
                                            == Some("$global_clock"))
                            })
                        {
                            return self.static_no(3);
                        }
                        if (name.starts_with('$')
                            && !sampled
                            && (matches!(name.as_str(), "$global_clock" | "$inferred_clock")
                                || name.ends_with("_gclk")
                                || name.starts_with("$future")))
                            || matches!(name.as_str(), "triggered" | "matched")
                        {
                            return self.static_no(4);
                        }
                    }
                    EK::NamedValue | EK::HierarchicalValue => {
                        if let Some(sym) = e.referenced_symbol()
                            && (sym.kind() == YK::ClockVar || blk.contains(&sym.id()))
                        {
                            if std::env::var_os("CARC_SVA_DEBUG").is_some() {
                                eprintln!(
                                    "sva-dbg: blocking-written or clocking variable {}",
                                    sym.name()
                                );
                            }
                            return self.static_no(5);
                        }
                    }
                    _ => {}
                }
            }
            // The signal of a clocking event is the clock, not data the property samples: a clock
            // that a process of this definition writes with a blocking assignment (`always #5 clk =
            // ~clk`) is the common case. A guard (`iff`) and a clock expression that is not a plain
            // signal are scanned.
            if n.as_timing_control().is_some() {
                let mut ch = n.children().into_iter();
                if let Some(first) = ch.next() {
                    let plain = first.as_expression().is_some_and(|e| {
                        matches!(e.kind(), EK::NamedValue | EK::HierarchicalValue)
                    });
                    if !plain {
                        stack.push(first);
                    }
                }
                stack.extend(ch);
                continue;
            }
            stack.extend(n.children());
        }
        // The order in which the reporting processes of different assertions run in one time step is
        // open (4.4.2.5); an action that ends the simulation makes it observable. With `disable iff`
        // (static since v9-svast3) such an assertion kept the event-kernel lowering, whose order is
        // the interpreter's (`tests/assertbatch.rs`). The order is open, as it already is for the
        // assertions without `disable iff` that end the simulation from a static reporting process;
        // the whole-design check (`svastatic.rs`) decides now. `CARC_NO_SVA_DIS_STATELESS=1` restores
        // the refusal (and the round rule below).
        if has_dis && no_dis_stateless() {
            let mut stack: Vec<sv_lang::SemNode<'d>> =
                [s.assertion_if_true(), s.assertion_if_false()]
                    .into_iter()
                    .flatten()
                    .map(|a| a.as_sem_node())
                    .collect();
            while let Some(n) = stack.pop() {
                if let Some(e) = n.as_expression()
                    && e.kind() == EK::Call
                    && matches!(
                        e.call_subroutine_name().unwrap_or_default().as_str(),
                        "$finish" | "$stop" | "$fatal"
                    )
                {
                    return self.static_no(6);
                }
                stack.extend(n.children());
            }
        }
        true
    }

    /// The clocked unit of a static assertion hands the outcome of this tick to the Reactive
    /// reporting process: the pending values are stored non-blocking (the process reads them after
    /// the NBA region) and `wake` counts the ticks that need a report: a failing attempt, and with a
    /// pass action (or a cover directive) a passing one.
    fn sva_handoff(
        &mut self,
        a: &Actions<'d>,
        live: Option<ValueId>,
        dis: Option<(carc_ir::VarId, Vec<(carc_ir::VarId, u32)>)>,
    ) {
        let passes =
            a.pass.is_some() || (a.is_cover && self.cx.mode.cover_actions && a.user.is_some());
        let mut trig = a.reject;
        if passes {
            for v in std::iter::once(a.matched).chain(a.vacuous) {
                trig = Some(match trig {
                    Some(t) => self.b.bin(BinOp::LogOr, t, v),
                    None => v,
                });
            }
            // An implication whose antecedent spans several ticks has no single-tick vacuity
            // value (`vacuous` is None): every tick without a failure is a success of the
            // attempts in flight or a vacuous one (16.14.1: a vacuous success executes the pass
            // action), and `emit_actions` runs the pass action on all of them. The reporting
            // process must therefore run at every such tick.
            if a.implication && a.vacuous.is_none() && !a.is_cover && a.pass.is_some() {
                trig = Some(self.b.uint(1, 1));
            }
        }
        // with `disable iff` the reporting process also runs while attempts are live, to clear them
        // when the condition holds at the tick
        if dis.is_some()
            && let Some(l) = live
        {
            trig = Some(match trig {
                Some(t) => self.b.bin(BinOp::LogOr, t, l),
                None => l,
            });
        }
        let Some(r) = trig else { return };
        let n = self.cx.samp.vars.len();
        let mut stores: Vec<(carc_ir::VarId, ValueId)> = Vec::new();
        let mut pv = |lw: &mut Self, tag: &str, v: ValueId| -> crate::expr::PendVar {
            let ty = lw.b.ty(v);
            let var = lw.cx.samp.alloc(format!("__Vsva{n}_{tag}"), ty, None);
            stores.push((var, v));
            (var, ty)
        };
        let p_bads: Vec<_> = a.bads.iter().map(|&b| pv(self, "bad", b)).collect();
        let p_fv = a.fail_vec.map(|(v, w)| (pv(self, "fv", v), w));
        let p_bn = a.extra.bad_n.map(|v| pv(self, "bn", v));
        let p_bm = a
            .extra
            .bad_mult
            .as_ref()
            .map(|vs| vs.iter().map(|&v| pv(self, "bm", v)).collect::<Vec<_>>());
        let p_rp = a
            .replay
            .as_ref()
            .map(|vs| vs.iter().map(|&v| pv(self, "rp", v)).collect::<Vec<_>>());
        let (p_m, p_v, p_mv, p_mn, p_pn) = if passes {
            (
                Some(pv(self, "m", a.matched)),
                a.vacuous.map(|v| pv(self, "vac", v)),
                a.matched_vec.map(|(v, w)| (pv(self, "mv", v), w)),
                a.extra.matched_n.map(|v| pv(self, "mn", v)),
                a.extra.pass_n.map(|v| pv(self, "pn", v)),
            )
        } else {
            (None, None, None, None, None)
        };
        let u32t: TypeId = self.b.types().bits(32, false, false);
        let wake = self.cx.samp.alloc(format!("__Vsva{n}_wake"), u32t, None);
        let (wr, done) = (self.b.new_block(), self.b.new_block());
        self.b.branch(r, wr, done);
        self.b.switch_to(wr);
        for (var, v) in stores {
            self.b.nba(Place::Var(var), v);
        }
        let w0 = self.b.read(Place::Var(wake), u32t);
        let one = self.b.uint(32, 1);
        let w1 = self.b.bin(BinOp::Add, w0, one);
        self.b.nba(Place::Var(wake), w1);
        self.b.jump(done);
        self.b.switch_to(done);
        self.cx.sva_pend = Some(crate::expr::SvaPend {
            wake,
            implication: a.implication,
            attempt_bads: a.extra.attempt_bads,
            bads: p_bads,
            fail_vec: p_fv,
            bad_n: p_bn,
            bad_mult: p_bm,
            replay: p_rp,
            fail: a.fail,
            sp: a.sp,
            dir: a.dir,
            pass: a.pass,
            kind: a.kind,
            is_cover: a.is_cover,
            user: a.user,
            matched: p_m,
            vacuous: p_v,
            matched_vec: p_mv,
            matched_n: p_mn,
            pass_n: p_pn,
            dis: dis.map(|(var, state)| {
                let seen = self.cx.samp.alloc(format!("__Vsva{n}_seen"), u32t, None);
                crate::expr::SvaDis { var, state, seen }
            }),
        });
    }

    /// The Reactive reporting process of a static assertion: the actions of the tick that woke it
    /// (16.14.1), with the values of the Reactive region and the outcome the clocked unit handed over.
    fn sva_report(&mut self, p: &crate::expr::SvaPend<'d>) {
        let rd = |lw: &mut Self, v: &crate::expr::PendVar| lw.b.read(Place::Var(v.0), v.1);
        // `disable iff`: the condition's current value decides, in the Reactive region (16.12). A
        // wake that is not a new tick (the condition rising) must not report the last tick again.
        let fin = self.b.new_block();
        if let Some(d) = &p.dis {
            let bt: TypeId = self.b.types().bits(1, false, false);
            let u32t: TypeId = self.b.types().bits(32, false, false);
            let wake = self.b.read(Place::Var(p.wake), u32t);
            let seen = self.b.read(Place::Var(d.seen), u32t);
            let fresh = self.b.bin(BinOp::Ne, wake, seen);
            self.b.write(Place::Var(d.seen), wake, WriteKind::Blocking);
            let dv = self.b.read(Place::Var(d.var), bt);
            let (clr, chk, rep) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
            self.b.branch(dv, clr, chk);
            self.b.switch_to(clr);
            for &(sv, w) in &d.state {
                let z = self.b.uint(w, 0);
                self.b.write(Place::Var(sv), z, WriteKind::Blocking);
            }
            self.b.jump(fin);
            self.b.switch_to(chk);
            self.b.branch(fresh, rep, fin);
            self.b.switch_to(rep);
        }
        let bads: Vec<ValueId> = p.bads.iter().map(|v| rd(self, v)).collect();
        let reject = bads
            .iter()
            .copied()
            .reduce(|a, b| self.b.bin(BinOp::LogOr, a, b));
        let fail_vec = p.fail_vec.as_ref().map(|(v, w)| (rd(self, v), *w));
        let extra = crate::sva_prop::Extra {
            attempt_bads: p.attempt_bads,
            bad_n: p.bad_n.as_ref().map(|v| rd(self, v)),
            bad_mult: p
                .bad_mult
                .as_ref()
                .map(|vs| vs.iter().map(|v| rd(self, v)).collect()),
            matched_n: p.matched_n.as_ref().map(|v| rd(self, v)),
            pass_n: p.pass_n.as_ref().map(|v| rd(self, v)),
        };
        let replay: Option<Vec<ValueId>> = p
            .replay
            .as_ref()
            .map(|vs| vs.iter().map(|v| rd(self, v)).collect());
        let zero = self.b.uint(1, 0);
        let matched = match &p.matched {
            Some(v) => rd(self, v),
            None => zero,
        };
        let vacuous = p.vacuous.as_ref().map(|v| rd(self, v));
        let matched_vec = p.matched_vec.as_ref().map(|(v, w)| (rd(self, v), *w));
        let acts = Actions {
            sp: p.sp,
            dir: p.dir,
            kind: p.kind,
            is_cover: p.is_cover,
            user: p.user,
            pass: p.pass,
            fail: p.fail,
            implication: p.implication,
            reject,
            matched,
            matched_vec,
            fail_vec,
            extra,
            replay,
            vacuous,
            bads,
            // the static lowering is refused under `--vpi` (`sva_off`)
            vobj: None,
            start_on: zero,
        };
        let join = self.b.new_block();
        self.emit_actions(acts, join);
        self.b.switch_to(join);
        if p.dis.is_some() {
            self.b.jump(fin);
            self.b.switch_to(fin);
        }
    }

    /// The fail action of an assertion (16.14.1): one run per failing attempt, or one per tick
    /// for an implication. Emitted into the current block (`rj` of the inline lowering, the
    /// reporting process of a static assertion).
    #[allow(clippy::too_many_arguments)]
    fn report_failures(
        &mut self,
        sp: sv_lang::SourceSpan,
        pass: Option<Statement<'d>>,
        fail: Option<Statement<'d>>,
        paired: bool,
        matched: ValueId,
        implication: bool,
        fail_on: ValueId,
        fail_vec: Option<(ValueId, u32)>,
        bads: &[ValueId],
        extra: &crate::sva_prop::Extra,
        replay: &Option<Vec<ValueId>>,
        vobj: Option<u32>,
    ) {
        let fail_action = |lw: &mut Self| {
            let gate = vobj.map(|o| {
                lw.vpi_event(o, VEV_FAIL);
                lw.vpi_query(o, VQ_FAIL_ACT, 1)
            });
            let act = |lw: &mut Self| match (pass, fail) {
                (_, Some(f)) => {
                    if paired && let Some(p) = pass {
                        lw.when(matched, |lw| lw.pass_run(vobj, Some(p), false));
                    }
                    lw.stmt(f)
                }
                (None, None) => {
                    lw.fire_assert_message(sp, "'assert' failed.");
                }
                _ => {}
            };
            match gate {
                Some(g) => lw.when(g, act),
                None => act(lw),
            }
        };
        // Each failing attempt is reported (16.14.1), also when several fail at one tick.
        let per_attempt = (extra.attempt_bads || extra.bad_n.is_some() || extra.bad_mult.is_some())
            && self.cx.lrm_assertions();
        if (implication || fail.is_none()) && !per_attempt {
            self.when(fail_on, |lw| fail_action(lw));
        } else {
            // One fail action per failed attempt (IEEE 1800-2023 16.12).
            if let Some((fv, fw)) = fail_vec {
                let m = self.b.replicate(fail_on, fw);
                let fv = self.b.bin(BinOp::And, fv, m);
                self.per_set_bit(fv, fw, &mut |lw| fail_action(lw));
            }
            for (bi, &bad) in bads
                .iter()
                .take(if fail_vec.is_some() { 0 } else { bads.len() })
                .enumerate()
            {
                let b = self.b.bin(BinOp::LogAnd, bad, fail_on);
                let mult = extra
                    .bad_mult
                    .as_ref()
                    .filter(|v| v.len() == bads.len())
                    .map(|v| v[bi]);
                if let (Some(n), 1) = (extra.bad_n, bads.len()) {
                    let m = self.b.replicate(fail_on, CNT_W);
                    let n = self.b.bin(BinOp::And, n, m);
                    self.repeat_n(n, &mut |lw| fail_action(lw));
                } else if let Some(n) = mult {
                    let m = self.b.replicate(b, CNT_W);
                    let n = self.b.bin(BinOp::And, n, m);
                    self.repeat_n(n, &mut |lw| fail_action(lw));
                } else {
                    self.when(b, |lw| fail_action(lw));
                }
                // A negation runs the handler once per failing attempt of its operand: one run
                // for the first, a replay for each further one.
                if let (Some(bits), 1) = (replay, bads.len()) {
                    let mut seen: Option<ValueId> = None;
                    for &r in bits {
                        if let Some(sn) = seen {
                            let c = self.b.bin(BinOp::LogAnd, b, r);
                            let c = self.b.bin(BinOp::LogAnd, c, sn);
                            self.when(c, |lw| fail_action(lw));
                        }
                        seen = Some(match seen {
                            Some(sn) => self.b.bin(BinOp::LogOr, sn, r),
                            None => r,
                        });
                    }
                }
            }
        }
    }

    /// Lower one concurrent assertion at a clock tick (the enclosing process is `always @(clock)`).
    pub(crate) fn concurrent_assert(&mut self, s: Statement<'d>) {
        self.cur_assert = Some(s);
        if let Some(p) = self.cx.sva_phase2.take() {
            self.sva_report(&p);
            return;
        }
        let sp = s.source_range();
        let kind = s.assertion_kind();
        if kind == Some(sv_lang::AssertionKind::Expect) {
            self.expect_stmt(s);
            return;
        }
        if kind == Some(sv_lang::AssertionKind::Restrict) {
            // `restrict property` constrains formal tools only.
            self.sva_dropped = true;
            return;
        }
        let dir = match kind {
            Some(sv_lang::AssertionKind::Assume) => crate::assertctl::ASSUME,
            Some(sv_lang::AssertionKind::CoverProperty | sv_lang::AssertionKind::CoverSequence) => {
                2
            }
            _ => crate::assertctl::ASSERT,
        };
        let is_cover = matches!(
            kind,
            Some(sv_lang::AssertionKind::CoverProperty | sv_lang::AssertionKind::CoverSequence)
        );
        if !matches!(
            kind,
            Some(sv_lang::AssertionKind::Assert | sv_lang::AssertionKind::Assume)
        ) && !is_cover
        {
            self.unsup(sp, &format!("concurrent {kind:?}"));
            return;
        }
        if self.cx.samp.enabled
            && self.clock.is_none()
            && self.cx.arm.is_none()
            && self.cx.lrm_assertions()
            && self.cx.proc_item
        {
            // 16.14.6: reached in clockless procedural code, the statement starts one attempt at
            // the next tick of its own clock (or the default clocking).
            let ev = self.assertion_clock(s).or_else(|| {
                let ci = self.default_clocking()?;
                self.clocking_event(ci)
            });
            if let Some(ev) = ev {
                let u32t = self.b.types().bits(32, false, false);
                let u64t = self.b.types().bits(64, false, false);
                let arm = self.cx.samp.alloc("__Vassert_arm".to_string(), u32t, None);
                let one = self.b.uint(32, 1);
                self.b.write(Place::Var(arm), one, WriteKind::Blocking);
                // 16.14.6.2: remember when (and in which run of the process) the instance was
                // queued; a later run in the same time step flushes it.
                let flush = if let Some(ep) = self.proc_epoch {
                    let at = self
                        .cx
                        .samp
                        .alloc("__Vassert_arm_t".to_string(), u64t, None);
                    let run = self
                        .cx
                        .samp
                        .alloc("__Vassert_arm_run".to_string(), u32t, None);
                    let now = self.sys_emit(u64t, carc_ir::SysFn::Time, vec![]);
                    self.b.write(Place::Var(at), now, WriteKind::Blocking);
                    let e = self.b.read(Place::Var(ep), u32t);
                    self.b.write(Place::Var(run), e, WriteKind::Blocking);
                    // `disable <label or outermost block>` clears the pending instance (16.14.6.4).
                    let blocks: Vec<_> = self.named_blocks.iter().map(|b| b.0.clone()).collect();
                    let mut targets = Vec::new();
                    if let Some(f) = blocks.first() {
                        targets.push(f.clone());
                    }
                    if blocks.len() > 1
                        && let Some(l) = blocks.last()
                    {
                        targets.push(l.clone());
                    }
                    for blk in targets {
                        self.cx.deferred_labels.entry(blk).or_default().push(arm);
                    }
                    Some((at, run, ep))
                } else {
                    None
                };
                self.cx.hoisted.push(crate::expr::Hoisted {
                    stmt: s,
                    arm,
                    flush,
                    clock: ev,
                });
                return;
            }
        }
        if !self.cx.samp.enabled || self.clock.is_none() {
            self.unsup(
                sp,
                "concurrent assertion outside a module-level `assert property`",
            );
            return;
        }
        // The `--coverage-user` point of a `cover` directive (named by its label).
        let user = if is_cover {
            self.cov_user_point(sp)
        } else {
            None
        };
        let vobj = self.vpi_assert_obj(sp);
        let Some(top) = s.as_sem_node().children().first().copied() else {
            return;
        };
        let trees = self.cx.design.syntax_trees();
        let root = {
            let mut p = Parser::new(self, &trees, sp);
            let r = p.root(top);
            if p.failed {
                return;
            }
            r
        };
        let Some(root) = root else {
            self.unsup(sp, "concurrent assertion property");
            return;
        };
        if let Some(vo) = vobj {
            let body = self.cx.all[self.cx.me].body;
            self.cx
                .vpi_trees
                .push((vo, crate::vpiassert::build(body, &root, s)));
        }
        let action = |a: Option<Statement<'d>>| {
            a.filter(|a| a.kind() != sv_lang_kinds::StatementKind::Empty)
        };
        let (pass, fail) = (
            action(s.assertion_if_true()),
            action(s.assertion_if_false()),
        );
        // `assert property (@(posedge clk) x !== 1'bx)` on a value that has no X in this
        // simulator (two-state storage) cannot fail: Verilator folds it to a constant and drops
        // it. Without a pass action nothing of it is observable, so it is not built (a design with
        // one X checker per flop would otherwise carry thousands of idle threads).
        if !is_cover
            && pass.is_none()
            && let crate::sva_ast::Prop::Seq(crate::sva_ast::Seq::Bool(e)) = &root.prop
            && self.never_x_check(*e)
        {
            self.sva_dropped = true;
            return;
        }
        let bt: TypeId = self.b.types().bits(1, false, false);
        let n = self.cx.samp.pasts.len() + self.cx.samp.vars.len();
        // A multiclocked assertion: one tick bit per clock (docs/sva-multiclock.md).
        let mc = root.clocks.len() > 1;
        // Static clocked unit (docs/spikes/v9-svast.md): the attempts advance in the clocked group
        // of the clock with the pre-edge values; only a failure wakes the Reactive reporting process.
        // `disable iff` (16.12) reads current values: the clocked unit runs the engine without it
        // and the Reactive reporting process, which sees the condition after the NBA region of the
        // edge, clears the attempts and drops the report while it holds (`SvaDis`).
        let has_dis = !root.disable.is_empty() || self.default_disable(s).is_some();
        let use_static = !mc && self.static_sva_ok(s, top, has_dis);
        // CARC_SVA_UNSAFE_DIS_PRE: the clocked unit reads the condition itself (its pre-edge value),
        // the design the reducers of `tests/svastatic.rs` prove wrong.
        let static_dis =
            use_static && has_dis && std::env::var_os("CARC_SVA_UNSAFE_DIS_PRE").is_none();
        if std::env::var_os("CARC_SVA_DEBUG").is_some() {
            eprintln!(
                "sva-dbg: assertion at {sp:?}: static={use_static} mc={mc} disable={} default_disable={}",
                !root.disable.is_empty(),
                self.default_disable(s).is_some()
            );
        }
        if use_static {
            self.live_sampled = true;
            self.cx.sva_cur_static = true;
        }
        let ticks = if mc {
            match self.clock_ticks(&root.clocks, n, sp) {
                Some(t) => t,
                None => return,
            }
        } else {
            Vec::new()
        };
        // Assertion control (V3AssertNfa): `$assertkill` drops every live attempt at the next
        // tick (the kill counter moved since this assertion last acknowledged it), new attempts
        // start only while the assertion is on, and the actions run only while it is on.
        use crate::assertctl::CONCURRENT;
        use carc_ir::AssertQuery;
        let u32t: TypeId = self.b.types().bits(32, false, false);
        let kill_ack = self.cx.samp.alloc(format!("__Vassert{n}_kill"), u32t, None);
        let mut kill_now = self.assert_ctl_get(AssertQuery::Kill, CONCURRENT, dir);
        if let Some(o) = vobj {
            // `vpi_control(vpiAssertionReset/Kill)` moves a per-assertion counter the same way.
            let k = self.vpi_query(o, VQ_KILL, 32);
            kill_now = self.b.bin(BinOp::Add, kill_now, k);
        }
        let kill_seen = self.b.read(Place::Var(kill_ack), u32t);
        let mut killed = self.b.bin(BinOp::Ne, kill_now, kill_seen);
        // While no control has ever run (`Pristine`: every assertion on, every kill counter 0) the acknowledgement stays 0 = the
        // counter, so a static unit skips the comparison and the store, and `on` is true. The first control makes every later
        // tick take the full path, which finds the counter and the acknowledgement as they were (lane v9-sva2;
        // `CARC_NO_ASSERT_PRISTINE=1` keeps the full path always). VPI-controlled assertions keep it too: their counter moves
        // without a control.
        let pristine =
            (use_static && vobj.is_none() && std::env::var_os("CARC_NO_ASSERT_PRISTINE").is_none())
                .then(|| self.assert_ctl_get(AssertQuery::Pristine, CONCURRENT, dir));
        match pristine {
            Some(p) => {
                let np = self.b.un(UnOp::LogNot, p);
                killed = self.b.bin(BinOp::LogAnd, np, killed);
                self.when(np, |lw| {
                    lw.b.write(Place::Var(kill_ack), kill_now, WriteKind::Blocking);
                });
            }
            None => {
                self.b
                    .write(Place::Var(kill_ack), kill_now, WriteKind::Blocking);
            }
        }
        // IEEE 1800-2023 16.12: the `disable iff` condition reads current (unsampled) values.
        let mut dis: Option<ValueId> = None;
        if !static_dis {
            for &d in &root.disable {
                let v = self.expr(d);
                let c = self.cond_bit(v);
                dis = Some(match dis {
                    Some(x) => self.b.bin(BinOp::LogOr, x, c),
                    None => c,
                });
            }
        }
        let default_dis = if root.disable.is_empty() {
            self.default_disable(s)
        } else {
            None
        };
        if !static_dis && let Some(d) = &default_dis {
            let c = self.default_disable_value(d);
            dis = Some(match dis {
                Some(x) => self.b.bin(BinOp::LogOr, x, c),
                None => c,
            });
        }
        let dis_var = if static_dis {
            let nv = self.cx.samp.vars.len();
            let v = self.cx.samp.alloc(format!("__Vsvadis{nv}"), bt, None);
            self.cx.sva_cur_dis = Some(v);
            Some(v)
        } else {
            None
        };
        let dis = Some(match dis {
            Some(d) => self.b.bin(BinOp::LogOr, d, killed),
            None => killed,
        });
        let mut start_on = self.assert_ctl_get(AssertQuery::On, CONCURRENT, dir);
        if let Some(p) = pristine {
            start_on = self.b.bin(BinOp::LogOr, p, start_on);
        }
        if let Some(o) = vobj {
            // An assertion disabled through VPI starts no new attempts (39.5.2).
            let en = self.vpi_query(o, VQ_START_ON, 1);
            start_on = self.b.bin(BinOp::LogAnd, start_on, en);
        }
        // A static assertion of a procedural checker instance starts attempts only in the time
        // steps that reach the instantiation (17.3).
        if let Some(r) = self.cx.checker_reach {
            let reached = self.checker_reached(r);
            start_on = self.b.bin(BinOp::LogAnd, start_on, reached);
        }
        // A hoisted procedural assertion starts its attempt at the first tick after the statement
        // was reached.
        if let Some(a) = self.cx.arm {
            let u32t = self.b.types().bits(32, false, false);
            let av = self.b.read(Place::Var(a), u32t);
            let zero = self.b.uint(32, 0);
            let mut armed = self.b.bin(BinOp::Ne, av, zero);
            if let Some((at, run, ep)) = self.cx.arm_flush {
                // Flushed: queued in this time step by an earlier run of the process.
                let u64t = self.b.types().bits(64, false, false);
                let t0 = self.b.read(Place::Var(at), u64t);
                let now = self.sys_emit(u64t, carc_ir::SysFn::Time, vec![]);
                let same = self.b.bin(BinOp::Eq, t0, now);
                let r0 = self.b.read(Place::Var(run), u32t);
                let r1 = self.b.read(Place::Var(ep), u32t);
                let older = self.b.bin(BinOp::Ne, r0, r1);
                let flushed = self.b.bin(BinOp::LogAnd, same, older);
                let keep = self.b.un(UnOp::LogNot, flushed);
                armed = self.b.bin(BinOp::LogAnd, armed, keep);
            }
            start_on = self.b.bin(BinOp::LogAnd, start_on, armed);
            self.b.write(Place::Var(a), zero, WriteKind::Blocking);
        }

        let (off, on, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        match dis {
            Some(d) => self.b.branch(d, off, on),
            None => self.b.jump(on),
        }
        // The engine emits into the `on` block; its state variables are cleared in `off`.
        self.b.switch_to(on);
        if let Some(o) = vobj {
            // One attempt starts at every clock tick while the assertion is on (39.4.2).
            self.when(start_on, |lw| lw.vpi_event(o, VEV_START));
        }
        let (outcome, state) = {
            let mut eng = Eng::new(self, sp, n);
            eng.all_matches = kind == Some(sv_lang::AssertionKind::CoverSequence);
            eng.bind_inits(&root.local_inits);
            let o = if mc {
                eng.clocks = root.clocks.clone();
                eng.ticks = ticks.clone();
                eng.cur_tick = Some(ticks[0]);
                let t0 = ticks[0];
                let s0 = eng.lw.b.bin(BinOp::LogAnd, start_on, t0);
                eng.gated(t0, |e| e.prop_out(&root.prop, s0))
            } else {
                eng.prop_out(&root.prop, start_on)
            };
            // Strong obligations still open are reported by a `final` process.
            let terms: Vec<ValueId> = eng
                .eos
                .iter()
                .filter(|(_, cover)| *cover || !is_cover)
                .map(|(v, _)| *v)
                .collect();
            if o.is_some() && !eng.failed && !terms.is_empty() {
                let any = eng.or_all(&terms, 1);
                let (flag, _) = eng.state_var("eos", 1);
                eng.writes.push((flag, any));
                let clock = eng.lw.clock.clone();
                let fail = fail.filter(|_| eng.eos_action);
                eng.lw.cx.eos.push(crate::expr::Eos {
                    flag,
                    span: sp,
                    dir,
                    fail,
                    clock,
                });
            }
            if o.is_some() && !eng.failed {
                eng.flush();
                // `seq.matched` flags read by this assertion are consumed at the tick of the
                // clock they were read at (16.13.6).
                let reads = std::mem::take(&mut eng.lw.matched_reads);
                for (flag, clk) in reads {
                    let tick = match (&clk, mc) {
                        (Some(c), true) => {
                            root.clocks.iter().position(|x| x == c).map(|i| ticks[i])
                        }
                        _ => None,
                    };
                    let z = eng.lw.b.uint(1, 0);
                    match tick {
                        Some(t) => eng.lw.when(t, |lw| {
                            lw.b.write(Place::Var(flag), z, WriteKind::Blocking);
                        }),
                        None => {
                            eng.lw.b.write(Place::Var(flag), z, WriteKind::Blocking);
                        }
                    }
                }
            }
            (if eng.failed { None } else { o }, eng.state.clone())
        };
        let Some(out) = outcome else {
            // Unsupported: the error is recorded; keep the CFG well formed.
            self.b.jump(join);
            self.b.switch_to(off);
            self.b.jump(join);
            self.b.switch_to(join);
            return;
        };
        // Between ticks the condition also aborts the attempts (a process of its own).
        if static_dis || ((!root.disable.is_empty() || default_dis.is_some()) && !state.is_empty())
        {
            self.cx.dis_clears.push(crate::expr::DisClear {
                disable: root.disable.clone(),
                default: default_dis.clone(),
                state: state.clone(),
                dis_var,
            });
        }
        // Disabled: every live attempt is dropped without an action.
        let cur = self.b.cur();
        self.b.switch_to(off);
        for &(p, w) in &state {
            let z = self.b.uint(w, 0);
            self.b.write(Place::Var(p), z, WriteKind::Blocking);
        }
        self.b.jump(join);
        self.b.switch_to(cur);

        // The actions.
        let reject = out
            .bads
            .iter()
            .copied()
            .reduce(|a, b| self.b.bin(BinOp::LogOr, a, b));
        let acts = Actions {
            sp,
            dir,
            kind,
            is_cover,
            user,
            pass,
            fail,
            implication: out.implication,
            reject,
            matched: out.matched,
            matched_vec: out.matched_vec,
            fail_vec: out.fail_vec,
            extra: out.extra,
            replay: out.replay,
            vacuous: out.vacuous,
            bads: out.bads,
            vobj,
            start_on,
        };
        let _ = bt;
        if use_static {
            // `disable iff`: the attempts live after this tick (`live`) are what the reporting
            // process may have to clear
            let dis = dis_var.map(|v| (v, state.clone()));
            // An assertion that keeps no attempt across ticks (a boolean property, `a |-> b` with
            // zero delays: `state` is empty) has nothing for the condition to abort between ticks:
            // the reporting process reads the condition once, in the Reactive region at the end of
            // the step, which is exactly where the event-kernel lowering evaluates it. The
            // whole-design rule on the rounds in which the condition changes (a pulse that rises and
            // falls within one step, or a change after the tick, aborts live attempts or moves the
            // report) is then moot (`StaticSite::dis` is `None`).
            if static_dis && state.is_empty() && !no_dis_stateless() {
                self.cx.sva_cur_dis = None;
            }
            let live = if static_dis {
                let mut live: Option<ValueId> = None;
                for &(p, w) in &state {
                    let ty = self.b.types().bits(w, false, false);
                    let r = self.b.read(Place::Var(p), ty);
                    let nz = self.b.un(UnOp::RedOr, r);
                    live = Some(match live {
                        Some(l) => self.b.bin(BinOp::LogOr, l, nz),
                        None => nz,
                    });
                }
                live
            } else {
                None
            };
            self.sva_handoff(&acts, live, dis);
            self.b.jump(join);
            self.b.switch_to(join);
            return;
        }
        self.emit_actions(acts, join);
    }

    /// The pass and fail actions of an assertion or cover directive at one tick, from the outcome
    /// of the attempt engine: inline in the assertion's process (the Reactive lowering) or in the
    /// reporting process of a static assertion, which reads the outcome back from the hand-off
    /// variables. Continues in `join`.
    fn emit_actions(&mut self, a: Actions<'d>, join: carc_ir::BlockId) {
        let Actions {
            sp,
            dir,
            kind,
            is_cover,
            user,
            pass,
            fail,
            implication,
            reject,
            matched,
            matched_vec,
            fail_vec,
            extra,
            replay,
            vacuous,
            bads,
            vobj,
            start_on,
        } = a;
        use crate::assertctl::CONCURRENT;
        use carc_ir::AssertQuery;
        let zero = self.b.uint(1, 0);
        let (rj, ok, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        let act = self.b.new_block();
        let on_now = self.assert_ctl_get(AssertQuery::On, CONCURRENT, dir);
        self.b.branch(on_now, act, done);
        self.b.switch_to(act);
        let pass_on = self.assert_ctl_get(AssertQuery::PassOnNonvacuous, CONCURRENT, dir);
        let vac_on = self.assert_ctl_get(AssertQuery::PassOnVacuous, CONCURRENT, dir);
        let fail_on = self.assert_ctl_get(AssertQuery::FailOn, CONCURRENT, dir);
        let matched_ok = self.b.bin(BinOp::LogAnd, matched, pass_on);
        let matched = matched_ok;
        if is_cover {
            // Cover directives run the pass statement per match; failures are not reported.
            if self.cx.mode.cover_actions && (pass.is_some() || user.is_some()) || vobj.is_some() {
                if kind == Some(sv_lang::AssertionKind::CoverProperty)
                    && (matched_vec.is_none() || !self.cx.lrm_assertions())
                {
                    // `cover property` counts a tick once however many attempts succeed in it
                    // (`t_property_nfa_counts`: two attempts matching together count 1).
                    self.when(matched, |lw| {
                        if let Some(id) = user {
                            lw.cov_hit_id(id);
                        }
                        lw.pass_run(vobj, pass, false);
                    });
                } else {
                    self.pass_each(
                        matched_vec,
                        matched,
                        pass_on,
                        pass,
                        user,
                        true,
                        extra.matched_n,
                        vobj,
                    );
                }
            }
            self.b.jump(done);
            self.b.switch_to(done);
            self.b.jump(join);
            self.b.switch_to(join);
            let _ = (
                rj,
                ok,
                zero,
                vacuous,
                fail_on,
                reject,
                bads,
                implication,
                vac_on,
            );
            return;
        }
        match reject {
            Some(r) => self.b.branch(r, rj, ok),
            None => self.b.jump(ok),
        }
        self.b.switch_to(rj);
        // Without an else action the pass action runs per matching attempt, once; with one,
        // V3AssertNfa prefixes the fail handler with `if (match) pass` and replays the handler
        // once per failing thread (attachActionHandlers), so a match that coincides with n
        // failing attempts runs the pass action n times (`t_property_nfa_counts`).
        let paired = !implication && pass.is_some() && fail.is_some();
        if !implication && !paired && (pass.is_some() || vobj.is_some()) {
            self.pass_each(
                matched_vec,
                matched,
                pass_on,
                pass,
                None,
                false,
                extra.pass_n,
                vobj,
            );
        }
        self.report_failures(
            sp,
            pass,
            fail,
            paired,
            matched,
            implication,
            fail_on,
            fail_vec,
            &bads,
            &extra,
            &replay,
            vobj,
        );
        self.b.jump(done);
        self.b.switch_to(ok);
        if pass.is_some() || vobj.is_some() {
            match (implication, vacuous) {
                (true, Some(v)) => {
                    let mut v = self.b.bin(BinOp::LogAnd, v, vac_on);
                    if vobj.is_some() {
                        // No attempt started (disabled through VPI): nothing succeeded vacuously.
                        v = self.b.bin(BinOp::LogAnd, v, start_on);
                    }
                    self.when(v, |lw| lw.pass_run(vobj, pass, true));
                    self.pass_each(
                        matched_vec,
                        matched,
                        pass_on,
                        pass,
                        None,
                        false,
                        extra.pass_n,
                        vobj,
                    );
                }
                (true, None) => self.when(pass_on, |lw| lw.pass_run(vobj, pass, false)),
                (false, _) => self.pass_each(
                    matched_vec,
                    matched,
                    pass_on,
                    pass,
                    None,
                    false,
                    extra.pass_n,
                    vobj,
                ),
            }
        }
        self.b.jump(done);
        self.b.switch_to(done);
        self.b.jump(join);
        self.b.switch_to(join);
        let _ = UnOp::Not;
    }
}

/// What the engine decided at one tick, for the actions (`emit_actions`).
pub(crate) struct Actions<'d> {
    sp: sv_lang::SourceSpan,
    dir: u8,
    kind: Option<sv_lang::AssertionKind>,
    is_cover: bool,
    user: Option<u64>,
    pass: Option<Statement<'d>>,
    fail: Option<Statement<'d>>,
    implication: bool,
    reject: Option<ValueId>,
    matched: ValueId,
    matched_vec: Option<(ValueId, u32)>,
    fail_vec: Option<(ValueId, u32)>,
    extra: crate::sva_prop::Extra,
    replay: Option<Vec<ValueId>>,
    vacuous: Option<ValueId>,
    bads: Vec<ValueId>,
    /// `--vpi`: the assertion object the actions report to (39.4).
    vobj: Option<u32>,
    /// An attempt started at this tick (for the VPI vacuous-success report).
    start_on: ValueId,
}

/// Every symbol named below `n` (the base names and the index expressions of an lvalue, the
/// operands of an expression: an over-approximation of what it reads or writes).
fn named_symbols(n: sv_lang::SemNode<'_>, out: &mut Vec<sv_lang::SymbolId>) {
    let mut st = vec![n];
    while let Some(x) = st.pop() {
        if let Some(xe) = x.as_expression()
            && let Some(sym) = xe.referenced_symbol()
        {
            out.push(sym.id());
        }
        st.extend(x.children());
    }
}

/// The symbols that a procedural block of the definition assigns with a blocking assignment (or an
/// increment/decrement), and, transitively, the symbols that continuous assignments and
/// `always_comb` blocks of the definition compute from them: such a value can change in the Active
/// region of a time step, ahead of an assertion that samples it at the clock edge (16.5.1).
fn blocking_written(
    info: &crate::defs::DefInfo<'_>,
) -> std::collections::HashSet<sv_lang::SymbolId> {
    use crate::defs::Item;
    use sv_lang_kinds::ExpressionKind as EK;
    let mut out = std::collections::HashSet::new();
    // (symbols written, symbols read) of the continuous parts
    let mut deps: Vec<(Vec<sv_lang::SymbolId>, Vec<sv_lang::SymbolId>)> = Vec::new();
    for it in &info.items {
        match it {
            Item::Cont(c) => {
                if let Some(a) = c.continuous_assign_assignment() {
                    let ops = a.operands();
                    let (mut w, mut r) = (Vec::new(), Vec::new());
                    if let Some(l) = ops.first() {
                        named_symbols(l.as_sem_node(), &mut w);
                    }
                    if let Some(x) = ops.get(1) {
                        named_symbols(x.as_sem_node(), &mut r);
                    }
                    deps.push((w, r));
                }
            }
            Item::NetInit(net, _) => {
                if let Some(x) = net.initializer() {
                    let mut r = Vec::new();
                    named_symbols(x.as_sem_node(), &mut r);
                    deps.push((vec![net.id()], r));
                }
            }
            Item::Proc(p) => {
                let Some(body) = p.body() else { continue };
                let comb = matches!(
                    p.procedural_block_procedure_kind(),
                    sv_lang::ProceduralBlockKind::AlwaysComb
                );
                let mut assigned = Vec::new();
                let mut stack = vec![body.as_sem_node()];
                while let Some(n) = stack.pop() {
                    if let Some(e) = n.as_expression() {
                        let lhs = match e.kind() {
                            EK::Assignment if e.is_nonblocking() != Some(true) || comb => {
                                e.operands().first().copied()
                            }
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
                                e.operands().first().copied()
                            }
                            _ => None,
                        };
                        if let Some(l) = lhs {
                            named_symbols(l.as_sem_node(), &mut assigned);
                        }
                    }
                    stack.extend(n.children());
                }
                if comb {
                    let mut read = Vec::new();
                    named_symbols(body.as_sem_node(), &mut read);
                    deps.push((assigned, read));
                } else {
                    out.extend(assigned);
                }
            }
            _ => {}
        }
    }
    loop {
        let mut changed = false;
        for (w, r) in &deps {
            if r.iter().any(|s| out.contains(s)) {
                for s in w {
                    changed |= out.insert(s.clone());
                }
            }
        }
        if !changed {
            break;
        }
    }
    out
}

/// `CARC_NO_SVA_DIS_STATELESS=1`: a `disable iff` assertion without attempt state keeps the
/// whole-design round rule on its condition, and one whose action ends the simulation keeps the
/// event-kernel lowering (v9-svast3 behaviour).
fn no_dis_stateless() -> bool {
    std::env::var_os("CARC_NO_SVA_DIS_STATELESS").is_some()
}
