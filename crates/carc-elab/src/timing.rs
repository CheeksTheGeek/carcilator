// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Delays and event controls.

use crate::expr::Lower;
use carc_ir::{Edge, EventExpr, EventTerm, Sensitivity, ValueId};
use sv_lang::{EdgeKind, Expression, SourceSpan, Statement, TimingControl};
use sv_lang_kinds::{StatementKind as SK, TimingControlKind as TK};

impl<'x, 'a, 'd, 't> Lower<'x, 'a, 'd, 't> {
    /// A delay amount in the definition's time unit: a 64-bit unsigned value, or the real itself
    /// (a time literal such as `#1.5` or `#3ns` under `timeunit 1s`, a `realtime` variable). A
    /// real is scaled to ticks by the consumer before it rounds: rounding it to whole time
    /// units here would turn `#1.5` into 2 and `#3ns` in a 1 s unit into 0 (LRM 3.14.3).
    pub(crate) fn delay_value(&mut self, e: Expression<'d>) -> ValueId {
        let v = self.expr(e);
        let t = self.b.ty(v);
        let u64t = self.b.types().bits(64, false, false);
        if let carc_ir::Type::Real(_) = self.b.types().get(t).clone() {
            // 3.14.3: a delay is rounded to the time precision of the module it is written in
            // (`#1.5` under `timescale 1ns/1ns` waits 2 ns even when another module has a finer
            // precision, which makes the global tick finer). The engine rounds to global ticks.
            let (du, dp) = (self.cx.info().time_exp, self.cx.info().time_prec);
            if du >= dp {
                let k = self
                    .b
                    .konst(t, carc_ir::Const::Real(10f64.powi(i32::from(du - dp))));
                let half = self.b.konst(t, carc_ir::Const::Real(0.5));
                let scaled = self
                    .b
                    .emit(t, carc_ir::Op::RealBin(carc_ir::RealBinOp::Mul, v, k));
                let up = self.b.emit(
                    t,
                    carc_ir::Op::RealBin(carc_ir::RealBinOp::Add, scaled, half),
                );
                let fl = self
                    .b
                    .emit(t, carc_ir::Op::RealUn(carc_ir::RealUnOp::Floor, up));
                return self
                    .b
                    .emit(t, carc_ir::Op::RealBin(carc_ir::RealBinOp::Div, fl, k));
            }
            return v;
        }
        if self.b.types().bits_info(t).is_some() {
            let i = self.b.info(v);
            let two = self.b.types().bits(i.width, i.signed, false);
            let v = self.convert(v, two);
            return self.convert(v, u64t);
        }
        self.unsup(e.source_range(), "delay amount of this type");
        self.b.uint(64, 0)
    }

    /// The amount of an intra-assignment delay control, as a value.
    pub(crate) fn delay_amount_of(
        &mut self,
        tc: sv_lang::SemNode<'d>,
        span: SourceSpan,
    ) -> Option<ValueId> {
        let Some(t) = tc.as_timing_control() else {
            self.unsup(span, "assignment timing control");
            return None;
        };
        // `Delay3` is a gate/continuous-assignment delay list; the first (rise) amount is used.
        if !matches!(t.kind(), TK::Delay | TK::Delay3) {
            self.unsup(span, "event control in an assignment");
            return None;
        }
        let ch = t.children();
        let Some(e) = ch.first().and_then(|c| c.as_expression()) else {
            self.unsup(span, "delay without an amount");
            return None;
        };
        Some(self.delay_value(e))
    }

    /// The amounts of a delay list `#(rise, fall[, turn-off])` (a `Delay3` control with two or
    /// three amounts); `None` for a single delay, which `delay_amount_of` gives.
    pub(crate) fn delay_list_of(&mut self, tc: sv_lang::SemNode<'d>) -> Option<Vec<ValueId>> {
        let t = tc.as_timing_control()?;
        if t.kind() != TK::Delay3 {
            return None;
        }
        let es: Vec<Expression<'d>> = t
            .children()
            .iter()
            .filter_map(|c| c.as_expression())
            .collect();
        if es.len() < 2 {
            return None;
        }
        let vs: Vec<ValueId> = es.into_iter().map(|e| self.delay_value(e)).collect();
        // one type throughout: a real amount makes the others real
        let rt = self.b.types().real();
        let mut real = Vec::new();
        for &v in &vs {
            let t = self.b.ty(v);
            real.push(matches!(self.b.types().get(t), carc_ir::Type::Real(_)));
        }
        Some(if real.iter().any(|&r| r) {
            let mut out = Vec::new();
            for (v, r) in vs.into_iter().zip(real) {
                out.push(if r {
                    v
                } else {
                    self.b.emit(rt, carc_ir::Op::IntToReal(v))
                });
            }
            out
        } else {
            vs
        })
    }

    /// The delay of the update of `p` (type `pty`) to `new` under a rise/fall/turn-off list
    /// (IEEE 1800-2023 10.3.3, 28.16.1): a scalar takes the rise delay for a change to 1, the
    /// fall delay for 0, the turn-off delay for z and the smallest of the three for x; a vector
    /// takes the fall delay when the value goes from nonzero to zero, the turn-off delay when it
    /// goes to all z, and the rise delay otherwise. A missing turn-off delay is the smaller of
    /// rise and fall.
    pub(crate) fn select_delay(
        &mut self,
        list: &[ValueId],
        p: &carc_ir::Place,
        pty: carc_ir::TypeId,
        new: ValueId,
    ) -> ValueId {
        use carc_ir::{BinOp, Op, Place, RealBinOp, WriteKind};
        let dt = self.b.ty(list[0]);
        let is_real = matches!(self.b.types().get(dt), carc_ir::Type::Real(_));
        let lt = |me: &mut Self, a: ValueId, b: ValueId| {
            if is_real {
                let bit = me.b.types().bits(1, false, false);
                me.b.emit(bit, Op::RealBin(RealBinOp::Lt, a, b))
            } else {
                me.b.bin(BinOp::Lt, a, b)
            }
        };
        // `if c0 then v0 else if c1 then v1 ... else dflt`, as a run-time choice
        let choose = |me: &mut Self, arms: &[(ValueId, ValueId)], dflt: ValueId| -> ValueId {
            let res = me.b.local("$dly", dt);
            let join = me.b.new_block();
            for &(c, v) in arms {
                let (then, next) = (me.b.new_block(), me.b.new_block());
                me.b.branch(c, then, next);
                me.b.switch_to(then);
                me.b.write(Place::Local(res), v, WriteKind::Blocking);
                me.b.jump(join);
                me.b.switch_to(next);
            }
            me.b.write(Place::Local(res), dflt, WriteKind::Blocking);
            me.b.jump(join);
            me.b.switch_to(join);
            me.b.read(Place::Local(res), dt)
        };
        let (rise, fall) = (list[0], list[1]);
        let c = lt(self, rise, fall);
        let rf = choose(self, &[(c, rise)], fall);
        let off = list.get(2).copied().unwrap_or(rf);
        let w = self.b.info(new).width;
        let ty = self.b.ty(new);
        let _ = pty;
        let zero = self.b.lit(&format!("{w}'b{}", "0".repeat(w as usize)));
        let allz = self.b.lit(&format!("{w}'b{}", "z".repeat(w as usize)));
        let new_zero = self.b.bin(BinOp::CaseEq, new, zero);
        let new_z = self.b.bin(BinOp::CaseEq, new, allz);
        let _ = ty;
        if w == 1 {
            let one = self.b.lit("1'b1");
            let new_one = self.b.bin(BinOp::CaseEq, new, one);
            let c = lt(self, off, rf);
            let m3 = choose(self, &[(c, off)], rf);
            return choose(self, &[(new_one, rise), (new_zero, fall), (new_z, off)], m3);
        }
        let old = self.b.read(p.clone(), pty);
        let old_zero = self.b.bin(BinOp::CaseEq, old, zero);
        let old_nz = self.b.un(carc_ir::UnOp::LogNot, old_zero);
        let falling = self.b.bin(BinOp::LogAnd, new_zero, old_nz);
        choose(self, &[(falling, fall), (new_z, off)], rise)
    }

    /// `wait` on `ev` and continue at `resume`. When the control `event_expr` just read has `iff`
    /// guards the caller cannot apply, or an expression instead of a signal, the wait is a loop:
    /// each wake-up checks whether a signal of the control really had its event (value change or
    /// edge, compared with the value before the wait) with its guard true, and waits again if not.
    pub(crate) fn wait_event(&mut self, ev: EventExpr, resume: carc_ir::BlockId) {
        use carc_ir::{BinOp, Op, Place};
        let Some(plan) = self.pending_plan.take() else {
            self.b.wait(ev, resume);
            return;
        };
        // An `iff` guard is evaluated when its signal has the event (LRM 9.4.2.3), not when the
        // process resumes or when the guard's own variables change: with plain signals only, the
        // terms carry guard bodies that the scheduler runs at the update, and no loop is needed.
        // An event expression (`@(a & b iff en)`) or a guard naming a local of this process
        // (a separate body cannot see locals) keeps the loop below, which checks guards at wake-up.
        if std::env::var_os("CARC_NO_IFF_AT_EVENT").is_none()
            && plan
                .iter()
                .all(|lt| !lt.in_loop && lt.guard.is_none_or(|g| !self.cond_uses_local(g)))
        {
            let mut ev = ev;
            for lt in &plan {
                if let Some(g) = lt.guard {
                    let k = self.cx.waits.len();
                    self.cx.waits.push(g);
                    let id = carc_ir::id(crate::expr::WAIT_BODY_BASE + k);
                    for t in &mut ev.terms[lt.range.0..lt.range.1] {
                        t.iff = Some(id);
                    }
                }
            }
            self.b.wait(ev, resume);
            return;
        }
        let (lp, woke) = (self.b.new_block(), self.b.new_block());
        self.b.jump(lp);
        self.b.switch_to(lp);
        let mut snaps = Vec::new();
        let mut loop_terms = Vec::new();
        for lt in &plan {
            let first = self.b.body().values.len();
            let v = self.lterm_value(lt.expr);
            let ty = self.b.ty(v);
            let l = self.b.local("$ev_snap", ty);
            self.b.assign(Place::Local(l), v);
            snaps.push((l, ty));
            if lt.in_loop {
                // the signals the expression reads, with the addresses (indices, handles) it has
                // now: a change of any of them wakes the loop, which re-arms with the new ones
                let mut leaves: Vec<Place> = Vec::new();
                for vd in self.b.body().values.iter().skip(first) {
                    if let Op::Read(p) = &vd.op
                        && !matches!(p.root(), Some(Place::Local(_)))
                        && !leaves.contains(p)
                    {
                        leaves.push(p.clone());
                    }
                }
                if leaves.is_empty() {
                    self.unsup(lt.expr.source_range(), "event expression without a signal");
                }
                for place in leaves {
                    loop_terms.push(EventTerm {
                        edge: Edge::Change,
                        place,
                        iff: None,
                    });
                }
            }
        }
        // Every change wakes the loop, so the value it keeps is the one just before the change
        // and the edges are found by comparing.
        let ev = EventExpr {
            terms: ev
                .terms
                .into_iter()
                .chain(loop_terms)
                .map(|mut t| {
                    if t.edge != Edge::Event {
                        t.edge = Edge::Change;
                    }
                    t
                })
                .collect(),
        };
        self.b.wait(ev, woke);
        self.b.switch_to(woke);
        let bit = self.b.types().bits(1, false, false);
        let mut any = self.b.uint(1, 0);
        for (lt, (l, ty)) in plan.iter().zip(snaps) {
            let cur = self.lterm_value(lt.expr);
            let old = self.b.read(Place::Local(l), ty);
            let is_bits = self.b.types().bits_info(ty).is_some();
            let fired = match lt.edge {
                sv_lang::EdgeKind::None if is_bits => self.b.bin(BinOp::CaseNe, cur, old),
                sv_lang::EdgeKind::None => self.b.bin(BinOp::Ne, cur, old),
                _ if !is_bits => {
                    self.unsup(lt.expr.source_range(), "edge of a non-integral expression");
                    self.b.uint(1, 0)
                }
                edge => {
                    let z = self.b.uint(32, 0);
                    let c0 = self.b.extract(cur, z, 1);
                    let o0 = self.b.extract(old, z, 1);
                    let (zero, one) = (self.b.uint(1, 0), self.b.uint(1, 1));
                    let edge_of =
                        |this: &mut Self, from: ValueId, to: ValueId, f: ValueId, t: ValueId| {
                            // from === f && to !== f, or from is x/z and to === t
                            let a = this.b.bin(BinOp::CaseEq, from, f);
                            let b = this.b.bin(BinOp::CaseNe, to, f);
                            let ab = this.b.bin(BinOp::LogAnd, a, b);
                            let c = this.b.bin(BinOp::CaseNe, from, f);
                            let d = this.b.bin(BinOp::CaseNe, from, t);
                            let e = this.b.bin(BinOp::CaseEq, to, t);
                            let cd = this.b.bin(BinOp::LogAnd, c, d);
                            let cde = this.b.bin(BinOp::LogAnd, cd, e);
                            this.b.bin(BinOp::LogOr, ab, cde)
                        };
                    match edge {
                        sv_lang::EdgeKind::PosEdge => edge_of(self, o0, c0, zero, one),
                        sv_lang::EdgeKind::NegEdge => edge_of(self, o0, c0, one, zero),
                        _ => {
                            let p = edge_of(self, o0, c0, zero, one);
                            let n = edge_of(self, o0, c0, one, zero);
                            self.b.bin(BinOp::LogOr, p, n)
                        }
                    }
                }
            };
            let fired = self.fit(fired, bit);
            let ok = match lt.guard {
                Some(g) => {
                    let gv = self.expr(g);
                    let gv = self.cond_bit(gv);
                    self.b.bin(BinOp::LogAnd, fired, gv)
                }
                None => fired,
            };
            let ok = self.fit(ok, bit);
            any = self.b.bin(BinOp::LogOr, any, ok);
        }
        let _ = Op::Read;
        self.b.branch(any, resume, lp);
    }

    /// The wait of an intra-assignment event control (LRM 9.4.5): `@(ev)`, or `repeat (n) @(ev)`,
    /// which waits for `n` occurrences (none when `n` is not positive). False after reporting.
    pub(crate) fn intra_event_wait(&mut self, tc: TimingControl<'d>, sp: SourceSpan) -> bool {
        if tc.kind() != TK::RepeatedEvent {
            let Some(ev) = self.event_expr(tc, sp) else {
                return false;
            };
            let resume = self.b.new_block();
            self.wait_event(ev, resume);
            self.b.switch_to(resume);
            return true;
        }
        let ch = tc.children();
        let (Some(count), Some(inner)) = (
            ch.first().and_then(|c| c.as_expression()),
            ch.get(1).and_then(|c| c.as_timing_control()),
        ) else {
            self.unsup(sp, "repeated event control");
            return false;
        };
        // the count keeps its own signedness: -3 waits when the variable is unsigned
        let n = self.expr(count);
        let int = self.b.ty(n);
        let left = self.b.local("$repeat", int);
        self.b.assign(carc_ir::Place::Local(left), n);
        let (check, body, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(check);
        self.b.switch_to(check);
        let cur = self.b.read(carc_ir::Place::Local(left), int);
        let z = self.b.sint(self.b.info(cur).width, 0);
        let more = self.b.bin(carc_ir::BinOp::Gt, cur, z);
        self.b.branch(more, body, done);
        self.b.switch_to(body);
        let Some(ev) = self.event_expr(inner, sp) else {
            return false;
        };
        let resume = self.b.new_block();
        self.wait_event(ev, resume);
        self.b.switch_to(resume);
        let cur = self.b.read(carc_ir::Place::Local(left), int);
        let one = self.b.sint(self.b.info(cur).width, 1);
        let dec = self.b.bin(carc_ir::BinOp::Sub, cur, one);
        let dec = self.fit(dec, int);
        self.b.assign(carc_ir::Place::Local(left), dec);
        self.b.jump(check);
        self.b.switch_to(done);
        true
    }

    /// Event terms of a `SignalEvent` / `EventList`; `None` after reporting.
    pub(crate) fn event_expr(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
    ) -> Option<EventExpr> {
        let mut terms = Vec::new();
        self.event_guard = None;
        self.signal_events = 0;
        self.lterms.clear();
        self.need_plan = false;
        self.pending_plan = None;
        if !self.event_terms(tc, span, &mut terms) {
            return None;
        }
        if self.need_plan {
            // the loop of `wait_event` applies the guards
            self.event_guard = None;
            self.pending_plan = Some(std::mem::take(&mut self.lterms));
        } else if self.event_guard.is_some() && self.signal_events != 1 {
            // several signals with one `iff`: the guard belongs to one of them
            self.need_plan = true;
            self.event_guard = None;
            self.pending_plan = Some(std::mem::take(&mut self.lterms));
        }
        Some(EventExpr { terms })
    }

    /// The hidden event a process triggers at every match of sequence `e`.
    pub(crate) fn seq_event_var(&mut self, e: Expression<'d>) -> Option<carc_ir::VarId> {
        if !self.cx.samp.enabled {
            self.unsup(e.source_range(), "sequence event here");
            return None;
        }
        let ety = self.b.types().event();
        let name = format!("__Vseqev{}", self.cx.seq_events.len());
        let v = self.cx.samp.alloc(name, ety, None);
        self.cx.seq_events.push((v, e));
        Some(v)
    }

    pub(crate) fn event_terms_of(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
        out: &mut Vec<EventTerm>,
    ) -> bool {
        self.event_terms(tc, span, out)
    }

    fn event_terms(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
        out: &mut Vec<EventTerm>,
    ) -> bool {
        match tc.kind() {
            TK::EventList => {
                for c in tc.children() {
                    let Some(t) = c.as_timing_control() else {
                        self.unsup(span, "event list item");
                        return false;
                    };
                    if !self.event_terms(t, span, out) {
                        return false;
                    }
                }
                true
            }
            TK::SignalEvent => {
                let (start, li) = (out.len(), self.lterms.len());
                let ok = self.signal_event(tc, span, out);
                if ok && let Some(l) = self.lterms.get_mut(li) {
                    l.range = (start, out.len());
                }
                ok
            }
            _ => {
                self.unsup(span, "this event control");
                false
            }
        }
    }

    /// The hidden variable that follows the value of `e`, for an event control on an expression
    /// that is not a place (`@(a + b)`, `@(posedge (x ^ y))`): the event is its change.
    fn expr_event_var(&mut self, e: Expression<'d>) -> Option<(carc_ir::Place, carc_ir::TypeId)> {
        let sp = e.source_range();
        if !self.cx.samp.enabled || self.cx.in_class {
            self.unsup(sp, "event control on an expression here");
            return None;
        }
        let ty = match e.expr_type().map(|t| self.lty(&t)) {
            Some(Ok(t)) => t,
            _ => {
                self.unsup(sp, "event control on an expression of this type");
                return None;
            }
        };
        let name = format!("__Vexprev{}", self.cx.expr_events.len());
        let v = self.cx.samp.alloc(name, ty, None);
        self.cx.expr_events.push((v, e));
        Some((carc_ir::Place::Var(v), ty))
    }

    /// The process body of a hidden expression-event variable: `v = e`.
    pub(crate) fn lower_expr_event(&mut self, v: carc_ir::VarId, e: Expression<'d>) {
        let ty = self.cx.samp.vars[carc_ir::Idx::index(v) - self.cx.samp.base].1;
        let x = self.expr(e);
        let x = self.fit(x, ty);
        self.b
            .write(carc_ir::Place::Var(v), x, carc_ir::WriteKind::Blocking);
        self.b.ret(None);
    }

    /// The terms of one `SignalEvent` (`edge expr [iff guard]`), appended to `out`.
    fn signal_event(
        &mut self,
        tc: TimingControl<'d>,
        span: SourceSpan,
        out: &mut Vec<EventTerm>,
    ) -> bool {
        self.signal_events += 1;
        let ch = tc.children();
        let Some(e) = ch.first().and_then(|c| c.as_expression()) else {
            self.unsup(span, "event without a signal");
            return false;
        };
        let guard = ch.get(1).and_then(|c| c.as_expression());
        if ch.len() > 1 {
            // `@(edge sig iff en)`: the caller guards the process body with `en`; where
            // it cannot, `wait_event` checks the guard in a loop.
            match guard {
                Some(g) if self.allow_event_guard && self.event_guard.is_none() => {
                    self.event_guard = Some(g);
                }
                Some(_) => self.need_plan = true,
                None => {
                    self.unsup(span, "event 'iff' guard");
                    return false;
                }
            }
        }
        self.lterms.push(crate::expr::LTerm {
            expr: e,
            edge: tc.edge(),
            guard,
            in_loop: false,
            range: (0, 0),
        });
        // A virtual interface handle that can designate several instances: wait on
        // the member of every candidate (a change of another one wakes spuriously).
        // `@($global_clock)`: the event of the `global clocking` block.
        if e.kind() == sv_lang_kinds::ExpressionKind::Call
            && e.call_subroutine_name().as_deref() == Some("$global_clock")
        {
            let ev = self.global_clock_event();
            let Some(ev) = ev else {
                self.unsup(span, "$global_clock without a global clocking declaration");
                return false;
            };
            out.extend(ev.terms);
            return true;
        }
        // `@clock` with the default `event clock = $inferred_clock` of a checker (17.4).
        if e.kind() == sv_lang_kinds::ExpressionKind::Call
            && e.call_subroutine_name().as_deref() == Some("$inferred_clock")
        {
            return self.inferred_clock(span, out);
        }
        // `@seq`: a hidden event, triggered by a process that matches the sequence.
        if e.kind() == sv_lang_kinds::ExpressionKind::AssertionInstance {
            let Some(v) = self.seq_event_var(e) else {
                return false;
            };
            out.push(EventTerm {
                edge: Edge::Event,
                place: carc_ir::Place::Var(v),
                iff: None,
            });
            return true;
        }
        // A constant never changes: it adds nothing to the event (LRM 9.4.2).
        if e.constant_value().is_some() {
            return true;
        }
        // `@(a & b)`, `@(a[i])`, `@(h.f)`: an expression, not a signal, or a signal whose
        // address depends on a value that can change while waiting. The event occurs when
        // the expression's value changes (or has the edge); `wait_event` waits on the
        // signals it reads, recomputed on every round, and compares.
        if matches!(
            e.kind(),
            sv_lang_kinds::ExpressionKind::BinaryOp
                | sv_lang_kinds::ExpressionKind::UnaryOp
                | sv_lang_kinds::ExpressionKind::ConditionalOp
                | sv_lang_kinds::ExpressionKind::Concatenation
        ) || self.dynamic_select(e)
        {
            self.need_plan = true;
            if let Some(l) = self.lterms.last_mut() {
                l.in_loop = true;
            }
            return true;
        }
        let multi = self.vif_multi(e);
        if let Some(m) = &multi {
            self.vif_dispatch = Some((m.handle, m.places.len()));
        }
        let places = match multi {
            Some(m) => m.places,
            None if e.expr_type().is_some_and(|t| t.canonical().is_event()) => {
                match self.ev_object(e) {
                    Some((p, ty, _)) => vec![(p, ty)],
                    None => return false,
                }
            }
            // an expression that is not a place (a call, ...): a hidden variable follows its value
            None if is_value_expr(e) && self.cx.samp.enabled && !self.cx.in_class => {
                match self.expr_event_var(e) {
                    Some(p) => vec![p],
                    None => return false,
                }
            }
            None => match self.place(e) {
                Some(p) => vec![p],
                None => return false,
            },
        };
        let ty = places[0].1;
        let is_event = matches!(self.b.types().get(ty), carc_ir::Type::Event);
        let edges: &[Edge] = if is_event {
            &[Edge::Event]
        } else {
            match tc.edge() {
                EdgeKind::None => &[Edge::Change],
                EdgeKind::PosEdge => &[Edge::Pos],
                EdgeKind::NegEdge => &[Edge::Neg],
                EdgeKind::BothEdges => &[Edge::Pos, Edge::Neg],
            }
        };
        for (place, _) in &places {
            for &edge in edges {
                out.push(EventTerm {
                    edge,
                    place: place.clone(),
                    iff: None,
                });
            }
        }
        true
    }

    /// The value an event control's signal has now; an event is read through its object
    /// (`events.rs`), not by its number.
    fn lterm_value(&mut self, e: Expression<'d>) -> carc_ir::ValueId {
        if e.expr_type().is_some_and(|t| t.canonical().is_event())
            && let Some((p, ty, _)) = self.ev_object(e)
        {
            return self.b.read(p, ty);
        }
        self.expr(e)
    }

    /// Does the address of the signal `e` depend on a value that can change while a process
    /// waits on it: a variable index or bit/part select, or a class handle (`a[i]`, `v[i +: 2]`,
    /// `h.f`)? The event expression then changes with the selector too (LRM 9.4.2).
    fn dynamic_select(&self, e: Expression<'d>) -> bool {
        use sv_lang_kinds::ExpressionKind as K;
        if e.expr_type().is_none_or(|t| t.canonical().is_event()) {
            return false;
        }
        match e.kind() {
            K::ElementSelect => {
                e.selector().is_some_and(|s| s.constant_value().is_none())
                    || e.select_value().is_some_and(|b| self.dynamic_select(b))
            }
            K::RangeSelect => {
                let var =
                    |x: Option<Expression<'d>>| x.is_some_and(|x| x.constant_value().is_none());
                var(e.range_left())
                    || var(e.range_right())
                    || e.select_value().is_some_and(|b| self.dynamic_select(b))
            }
            K::MemberAccess => {
                let Some(base) = e.operands().first().copied().or_else(|| e.operand()) else {
                    return false;
                };
                base.expr_type().is_some_and(|t| t.canonical().is_class())
                    && e.member_symbol()
                        .is_some_and(|f| !self.cx.classes.stat.contains_key(&f.id()))
                    || self.dynamic_select(base)
            }
            _ => false,
        }
    }

    /// `always @(...) stmt` / `always @* stmt`: the event control and the statement under it.
    pub(crate) fn leading_event(
        &mut self,
        st: Statement<'d>,
    ) -> Option<(Sensitivity, Statement<'d>)> {
        if st.kind() != SK::Timed {
            return None;
        }
        let tc = st.timing_control()?;
        let inner = st.body()?;
        match tc.kind() {
            TK::ImplicitEvent => Some((Sensitivity::Implicit, inner)),
            TK::SignalEvent | TK::EventList => {
                let ev = self.event_expr(tc, st.source_range())?;
                if self.pending_plan.take().is_some() {
                    // guards on several signals, or an event expression: the process waits in a
                    // loop (`wait_event`) instead of having a sensitivity list
                    return None;
                }
                Some((Sensitivity::Explicit(ev), inner))
            }
            _ => None,
        }
    }
}

/// Whether an event-control expression is a computed value rather than something with a fixed
/// place (a variable, a constant select of one, a member): its operands are part of the event.
fn is_value_expr(e: Expression<'_>) -> bool {
    use sv_lang_kinds::ExpressionKind as EK;
    let konst = |x: Option<Expression<'_>>| x.is_some_and(|x| x.constant_value().is_some());
    match e.kind() {
        EK::NamedValue | EK::HierarchicalValue | EK::LValueReference | EK::ArbitrarySymbol => false,
        EK::ElementSelect => !konst(e.selector()) || e.select_value().is_none_or(is_value_expr),
        EK::RangeSelect => {
            !(konst(e.range_left()) && konst(e.range_right()))
                || e.select_value().is_none_or(is_value_expr)
        }
        EK::MemberAccess => e
            .operands()
            .first()
            .copied()
            .or_else(|| e.operand())
            .is_none_or(is_value_expr),
        EK::Conversion => e.operands().first().is_none_or(|o| is_value_expr(*o)),
        _ => true,
    }
}
