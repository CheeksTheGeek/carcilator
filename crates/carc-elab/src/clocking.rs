// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Clocking blocks (IEEE 1800-2023 clause 14).
//!
//! The structure follows Verilator's `V3AssertPre.cpp` (`AstClockingItem` visitor), not its text:
//!
//! * the block has an event variable `cb`, fired by an Observed-region process on the clocking
//!   event (`AstClocking::ensureEventp`), so `@(cb)` resumes after the `#0` samples are taken;
//! * an input clockvar with skew `#1step` is refreshed on the clocking event from the sampled
//!   (Preponed) value of its signal; with `#0` it is refreshed in the Observed region;
//! * an output clockvar is written by a synchronous drive `cb.x <= v` as a blocking write of the
//!   clockvar plus a "driven" flag; a Reactive process on (clocking event or flag change) copies
//!   the clockvar to the signal once the flag is set and the clocking event has occurred in the
//!   time step. A positive output skew moves the copy to the Postponed region and delays it.

use crate::expr::{Cx, Lower};
use carc_ir::{
    Body, BodyBuilder, Edge, EventExpr, EventTerm, Idx, Op, Place, ProcKind, Sensitivity,
    TypeTable, ValueId, WriteKind,
};
use sv_lang::{ClockingSkew, SourceSpan};
use sv_lang_kinds::TimingControlKind as TK;

/// How a skew was written.
#[derive(Clone, Copy)]
enum Skew<'d> {
    OneStep,
    Zero,
    /// A positive delay.
    Delay(sv_lang::Expression<'d>),
    /// An edge of the clock signal (`output negedge x`, 14.3).
    Edge(Edge),
}

/// Classify a skew; `None` after reporting.
fn classify<'d>(
    lw: &mut Lower<'_, '_, 'd, '_>,
    sk: ClockingSkew<'d>,
    sp: SourceSpan,
) -> Option<Skew<'d>> {
    let Some(d) = sk.delay else {
        return Some(match sk.edge {
            sv_lang::EdgeKind::None => Skew::Zero,
            sv_lang::EdgeKind::PosEdge => Skew::Edge(Edge::Pos),
            sv_lang::EdgeKind::NegEdge => Skew::Edge(Edge::Neg),
            sv_lang::EdgeKind::BothEdges => Skew::Edge(Edge::Change),
        });
    };
    let Some(tc) = d.as_timing_control() else {
        lw.unsup(sp, "clocking skew");
        return None;
    };
    match tc.kind() {
        TK::OneStepDelay => Some(Skew::OneStep),
        TK::Delay => {
            let e = tc.children().first().and_then(|c| c.as_expression())?;
            if Lower::const_i64(e) == Some(0) {
                Some(Skew::Zero)
            } else {
                Some(Skew::Delay(e))
            }
        }
        _ => {
            lw.unsup(sp, "this clocking skew");
            None
        }
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The event expression of clocking block `ci` of this definition.
    pub(crate) fn clocking_event(&mut self, ci: usize) -> Option<EventExpr> {
        let cb = self.cx.info().clocking[ci].sym;
        let sp = SourceSpan::default();
        let Some(tc) = cb
            .clocking_block_event()
            .and_then(|n| n.as_timing_control())
        else {
            self.unsup(sp, "clocking block without an event");
            return None;
        };
        self.event_expr(tc, sp)
    }

    /// `##N` (IEEE 1800-2023 14.11): wait `N` events of the default clocking block. The wait is
    /// on the block's event variable, which fires in the Observed region, so `##0` right after
    /// a `##1` finds the clocking event already triggered in this time step and continues at once;
    /// otherwise it waits for the next one.
    pub(crate) fn cycle_delay(&mut self, tc: sv_lang::TimingControl<'d>, sp: SourceSpan) -> bool {
        let Some(e) = tc.children().first().and_then(|c| c.as_expression()) else {
            self.unsup(sp, "cycle delay without an amount");
            return false;
        };
        let Some(ci) = self.default_clocking() else {
            self.unsup(sp, "cycle delay without a default clocking");
            return false;
        };
        let event = self.cx.info().clocking[ci].event;
        let ev = EventExpr {
            terms: vec![EventTerm {
                edge: Edge::Event,
                place: Place::Var(event),
                iff: None,
            }],
        };
        self.set_loc(sp);
        let bit = self.b.types().bits(1, false, false);
        if let Some(n) = Self::const_i64(e) {
            if n < 0 {
                self.unsup(sp, "negative cycle delay");
                return false;
            }
            if n == 0 {
                let tr = self.b.emit(bit, Op::Triggered(Place::Var(event)));
                let (w, join) = (self.b.new_block(), self.b.new_block());
                self.b.branch(tr, join, w);
                self.b.switch_to(w);
                self.b.wait(ev, join);
                self.b.switch_to(join);
                return true;
            }
            for _ in 0..n {
                let resume = self.b.new_block();
                self.b.wait(ev.clone(), resume);
                self.b.switch_to(resume);
            }
            return true;
        }
        // A run-time amount: wait that many events (`##0` waits for the next one unless the event
        // already occurred in this time step).
        let u32t = self.b.types().bits(32, false, false);
        let amount = self.expr(e);
        let amount = self.fit(amount, u32t);
        let cnt = self.b.local("__Vcyc", u32t);
        self.b.write(Place::Local(cnt), amount, WriteKind::Blocking);
        let zero = self.b.uint(32, 0);
        let is0 = self.b.bin(carc_ir::BinOp::Eq, amount, zero);
        let tr = self.b.emit(bit, Op::Triggered(Place::Var(event)));
        let ntr = self.b.un(carc_ir::UnOp::LogNot, tr);
        let need = self.b.bin(carc_ir::BinOp::LogAnd, is0, ntr);
        self.when(need, |lw| {
            let one = lw.b.uint(32, 1);
            lw.b.write(Place::Local(cnt), one, WriteKind::Blocking);
        });
        let (head, body, exit) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        self.b.jump(head);
        self.b.switch_to(head);
        let c = self.b.read(Place::Local(cnt), u32t);
        let zero = self.b.uint(32, 0);
        let more = self.b.bin(carc_ir::BinOp::Gt, c, zero);
        self.b.branch(more, body, exit);
        self.b.switch_to(body);
        let resume = self.b.new_block();
        self.b.wait(ev, resume);
        self.b.switch_to(resume);
        let c = self.b.read(Place::Local(cnt), u32t);
        let one = self.b.uint(32, 1);
        let nx = self.b.bin(carc_ir::BinOp::Sub, c, one);
        self.b.write(Place::Local(cnt), nx, WriteKind::Blocking);
        self.b.jump(head);
        self.b.switch_to(exit);
        true
    }

    /// The `global clocking` block of this definition.
    pub(crate) fn global_clocking(&self) -> Option<usize> {
        self.pick_clocking(|c| c.global)
    }

    /// The event of the `global clocking` that `$global_clock` names here: the one of this
    /// definition, else the nearest enclosing instance's (IEEE 1800-2023 14.14), reached through a
    /// hierarchical path.
    pub(crate) fn global_clock_event(&mut self) -> Option<EventExpr> {
        if let Some(ci) = self.global_clocking() {
            return self.clocking_event(ci);
        }
        let from = self.cx.info().rep_inst;
        let mut at = self.cx.tree.parent.get(from).copied().flatten();
        while let Some(a) = at {
            let d = self.cx.tree.def[a];
            if let Some(c) = self.cx.all[d].clocking.iter().find(|c| c.global) {
                let var = c.event;
                let path = self.cx.tree.rel_path(from, a)?;
                return Some(EventExpr {
                    terms: vec![EventTerm {
                        edge: Edge::Event,
                        place: Place::Hier(path, var),
                        iff: None,
                    }],
                });
            }
            at = self.cx.tree.parent[a];
        }
        None
    }

    /// The default clocking block that applies where the process being lowered is: the one of the
    /// innermost checker that declares one, else the definition's (17.2: a checker inherits the
    /// clocking of its declaration scope and may redefine it).
    pub(crate) fn default_clocking(&self) -> Option<usize> {
        self.pick_clocking(|c| c.default)
    }

    /// The default clocking in force at the instantiation point of checker instance `inst`.
    pub(crate) fn default_clocking_outside(&self, inst: sv_lang::Symbol<'d>) -> Option<usize> {
        self.pick_clocking_from(crate::checker::enclosing_instance(inst), |c| {
            c.default
                && crate::checker::enclosing_instance(c.sym).map(|x| x.id()) != Some(inst.id())
        })
    }

    fn pick_clocking(&self, want: impl Fn(&crate::defs::ClockInfo<'d>) -> bool) -> Option<usize> {
        self.pick_clocking_from(self.cx.checker_inst, want)
    }

    fn pick_clocking_from(
        &self,
        from: Option<sv_lang::Symbol<'d>>,
        want: impl Fn(&crate::defs::ClockInfo<'d>) -> bool,
    ) -> Option<usize> {
        use crate::checker::enclosing_instance;
        let info = self.cx.info();
        let cands: Vec<usize> = (0..info.clocking.len())
            .filter(|&i| want(&info.clocking[i]))
            .collect();
        if cands.len() <= 1 {
            return cands.first().copied();
        }
        let mut level = from;
        loop {
            let at = level.map(|l| l.id());
            if let Some(&c) = cands
                .iter()
                .find(|&&c| enclosing_instance(info.clocking[c].sym).map(|x| x.id()) == at)
            {
                return Some(c);
            }
            match level {
                Some(l) => level = enclosing_instance(l),
                None => return cands.first().copied(),
            }
        }
    }

    /// Is the input clockvar `k` of clocking block `ci` sampled with the default `#1step`?
    pub(crate) fn clockvar_input_is_1step(&mut self, ci: usize, k: usize) -> bool {
        let info = self.cx.info();
        let it = info.clocking[ci].items[k].sym;
        let cb = info.clocking[ci].sym;
        let mut sk = it.clock_var_input_skew();
        if !sk.has_value() {
            sk = cb.clocking_block_default_input_skew();
        }
        if !sk.has_value() {
            return true;
        }
        // A skew written as `#1step` has a one-step delay timing control.
        sk.delay
            .and_then(|d| d.as_timing_control())
            .is_some_and(|tc| tc.kind() == TK::OneStepDelay)
    }

    fn effective_input_skew(&mut self, ci: usize, k: usize) -> Option<Skew<'d>> {
        let info = self.cx.info();
        let it = info.clocking[ci].items[k].sym;
        let cb = info.clocking[ci].sym;
        let mut sk = it.clock_var_input_skew();
        if !sk.has_value() {
            sk = cb.clocking_block_default_input_skew();
        }
        if !sk.has_value() {
            return Some(Skew::OneStep);
        }
        classify(self, sk, SourceSpan::default())
    }

    fn effective_output_skew(&mut self, ci: usize, k: usize) -> Option<Skew<'d>> {
        let info = self.cx.info();
        let it = info.clocking[ci].items[k].sym;
        let cb = info.clocking[ci].sym;
        let mut sk = it.clock_var_output_skew();
        if !sk.has_value() {
            sk = cb.clocking_block_default_output_skew();
        }
        if !sk.has_value() {
            return Some(Skew::Zero);
        }
        classify(self, sk, SourceSpan::default())
    }

    /// The signal a clockvar samples or drives.
    fn clockvar_target(&mut self, ci: usize, k: usize) -> Option<sv_lang::Expression<'d>> {
        let sym = self.cx.info().clocking[ci].items[k].sym;
        let t = sym.initializer();
        if t.is_none() {
            self.unsup(SourceSpan::default(), "clockvar without a target signal");
        }
        t
    }

    /// `cb.x <= v` / `cb.x = v` on a clockvar: write the clockvar and mark it driven. Returns
    /// whether the lvalue was a clockvar of this definition.
    /// Record a drive of value `v` of clockvar `k` that matures `n` clocking events from now.
    fn issue_cycle_drive(&mut self, ci: usize, k: usize, n: u32, v: ValueId, ty: carc_ir::TypeId) {
        let u32t = self.b.types().bits(32, false, false);
        let bit = self.b.types().bits(1, false, false);
        let id = self.cx.cyc_drives.len();
        let seq = match self.cx.cyc_seq {
            Some(s) => s,
            None => {
                let s = self.cx.samp.alloc("__Vcyc_seq".to_string(), u32t, None);
                self.cx.cyc_seq = Some(s);
                s
            }
        };
        let slots: Vec<_> = (0..n)
            .map(|i| {
                let nm = |t: &str| format!("__Vcyc{id}_{i}_{t}");
                (
                    self.cx.samp.alloc(nm("v"), bit, None),
                    self.cx.samp.alloc(nm("due"), u32t, None),
                    self.cx.samp.alloc(nm("seq"), u32t, None),
                    self.cx.samp.alloc(nm("val"), ty, None),
                )
            })
            .collect();
        let evno = self.cx.info().clocking[ci].evno;
        let now = self.b.read(Place::Var(evno), u32t);
        let nn = self.b.uint(32, u64::from(n));
        let due = self.b.bin(carc_ir::BinOp::Add, now, nn);
        let sq = self.b.read(Place::Var(seq), u32t);
        let one = self.b.uint(32, 1);
        let sq = self.b.bin(carc_ir::BinOp::Add, sq, one);
        self.b.assign(Place::Var(seq), sq);
        let slot = self.b.bin(carc_ir::BinOp::Mod, due, nn);
        for (i, &(vl, du, sqv, vv)) in slots.iter().enumerate() {
            let ik = self.b.uint(32, i as u64);
            let hit = self.b.bin(carc_ir::BinOp::Eq, slot, ik);
            self.when(hit, |lw| {
                let t = lw.b.uint(1, 1);
                lw.b.assign(Place::Var(vl), t);
                lw.b.assign(Place::Var(du), due);
                lw.b.assign(Place::Var(sqv), sq);
                lw.b.assign(Place::Var(vv), v);
            });
        }
        self.cx
            .cyc_drives
            .push(crate::expr::CycDrive { ci, k, slots });
    }

    /// The process of a cycle-delayed drive site: at each clocking event, apply the slots that
    /// mature now (the later-issued one wins when several do), by driving the clockvar. Returns
    /// the clocking event.
    pub(crate) fn lower_cycle_drive(&mut self, cd: crate::expr::CycDrive) -> Option<EventExpr> {
        let crate::expr::CycDrive { ci, k, slots } = cd;
        let u32t = self.b.types().bits(32, false, false);
        let bit = self.b.types().bits(1, false, false);
        let (event, evno) = {
            let c = &self.cx.info().clocking[ci];
            (c.event, c.evno)
        };
        let it = &self.cx.info().clocking[ci].items[k];
        let (var, driven) = (it.out_var.unwrap_or(it.var), it.driven);
        let ty = self.cx.info().var_ty[var.index()];
        let (applied_ev, applied_sq) = match self.cx.cyc_applied.get(&(ci, k)) {
            Some(&p) => p,
            None => {
                let a = self.cx.samp.alloc(format!("__Vcyc_ev{ci}_{k}"), u32t, None);
                let b = self.cx.samp.alloc(format!("__Vcyc_sq{ci}_{k}"), u32t, None);
                self.cx.cyc_applied.insert((ci, k), (a, b));
                (a, b)
            }
        };
        let now = self.b.read(Place::Var(evno), u32t);
        // A new clocking event: nothing has been applied for it yet. Every site's process
        // normalises the same way, so the order they run in does not matter.
        let aev = self.b.read(Place::Var(applied_ev), u32t);
        let fresh = self.b.bin(carc_ir::BinOp::Ne, aev, now);
        self.when(fresh, |lw| {
            lw.b.assign(Place::Var(applied_ev), now);
            let z = lw.b.uint(32, 0);
            lw.b.assign(Place::Var(applied_sq), z);
        });
        for (vl, du, sqv, vv) in slots {
            let v = self.b.read(Place::Var(vl), bit);
            let d = self.b.read(Place::Var(du), u32t);
            let due_now = self.b.bin(carc_ir::BinOp::Eq, d, now);
            let go = self.b.bin(carc_ir::BinOp::LogAnd, v, due_now);
            let sq = self.b.read(Place::Var(sqv), u32t);
            let last = self.b.read(Place::Var(applied_sq), u32t);
            let newer = self.b.bin(carc_ir::BinOp::Gt, sq, last);
            self.when(go, |lw| {
                lw.when(newer, |lw| {
                    let val = lw.b.read(Place::Var(vv), ty);
                    lw.b.assign(Place::Var(var), val);
                    if let Some(dr) = driven {
                        let one = lw.b.uint(1, 1);
                        lw.b.assign(Place::Var(dr), one);
                    }
                    lw.b.assign(Place::Var(applied_sq), sq);
                });
                let zero = lw.b.uint(1, 0);
                lw.b.assign(Place::Var(vl), zero);
            });
        }
        self.b.ret(None);
        Some(EventExpr {
            terms: vec![EventTerm {
                edge: Edge::Event,
                place: Place::Var(event),
                iff: None,
            }],
        })
    }

    pub(crate) fn clockvar_drive(
        &mut self,
        lhs: sv_lang::Expression<'d>,
        timing: Option<sv_lang::SemNode<'d>>,
        val: impl FnOnce(&mut Self, carc_ir::TypeId) -> ValueId,
    ) -> Option<ValueId> {
        // `cb.bits[3:0] <= v`: a select of a clockvar drives only those bits.
        let (base, select) = {
            let mut b = lhs;
            let mut sel = false;
            while matches!(
                b.kind(),
                sv_lang_kinds::ExpressionKind::ElementSelect
                    | sv_lang_kinds::ExpressionKind::RangeSelect
            ) {
                b = b.select_value()?;
                sel = true;
            }
            (b, sel)
        };
        let sym = base.referenced_symbol()?;
        // A clockvar of a clocking block in another instance (`b.cb.cmd <= x`).
        if !select
            && sym.kind() == sv_lang_kinds::SymbolKind::ClockVar
            && !self.cx.info().clk_item_of.contains_key(&sym.id())
        {
            return self.hier_clockvar_drive(lhs, sym, timing.is_some(), val);
        }
        let &(ci, k) = self.cx.info().clk_item_of.get(&sym.id())?;
        let it = &self.cx.info().clocking[ci].items[k];
        let (var, driven, dir) = (it.out_var.unwrap_or(it.var), it.driven, it.dir);
        let sp = lhs.source_range();
        let Some(driven) = driven else {
            self.unsup(
                sp,
                &format!("drive of the {dir:?} clockvar '{}'", sym.name()),
            );
            return Some(self.b.uint(1, 0));
        };
        // `cb.v <= ##N x`: the drive matures N clocking events from now (`##0`: at once).
        let mut cycles = 0u32;
        if let Some(t) = timing {
            let n = t
                .as_timing_control()
                .filter(|tc| tc.kind() == TK::CycleDelay)
                .and_then(|tc| tc.children().first().and_then(|c| c.as_expression()))
                .and_then(Self::const_i64)
                .and_then(|n| u32::try_from(n).ok());
            match n {
                Some(n) => cycles = n,
                None => {
                    self.unsup(sp, "intra-assignment delay in a clocking drive");
                    return Some(self.b.uint(1, 0));
                }
            }
        }
        if cycles > 0 {
            if select {
                self.unsup(sp, "cycle-delayed drive of a select of a clockvar");
                return Some(self.b.uint(1, 0));
            }
            let ty = self.cx.info().var_ty[var.index()];
            let v = val(self, ty);
            self.set_loc(sp);
            self.issue_cycle_drive(ci, k, cycles, v, ty);
            return Some(v);
        }
        let ty = self.cx.info().var_ty[var.index()];
        let (place, ty) = if select {
            // The bits not written keep the signal's value: start the drive from it.
            let bit = self.b.types().bits(1, false, false);
            if let Some(t) = self.clockvar_target(ci, k) {
                let cur = self.expr(t);
                let cur = self.fit(cur, ty);
                let d = self.b.read(Place::Var(driven), bit);
                let nd = self.b.un(carc_ir::UnOp::LogNot, d);
                self.when(nd, |lw| {
                    lw.b.assign(Place::Var(var), cur);
                });
            }
            match self.place(lhs) {
                Some(pt) => pt,
                None => return Some(self.b.uint(1, 0)),
            }
        } else {
            (Place::Var(var), ty)
        };
        let v = val(self, ty);
        self.set_loc(sp);
        self.b.assign(place, v);
        let one = self.b.uint(1, 1);
        self.b.assign(Place::Var(driven), one);
        Some(v)
    }

    /// `inst.cb.x <= v` or `vif.cb.x <= v`: the synchronous drive of a clockvar of another
    /// instance (14.16): write its drive variable and flag through the hierarchical path. A
    /// virtual interface handle that can designate several instances selects the instance at
    /// run time.
    fn hier_clockvar_drive(
        &mut self,
        lhs: sv_lang::Expression<'d>,
        sym: sv_lang::Symbol<'d>,
        timed: bool,
        val: impl FnOnce(&mut Self, carc_ir::TypeId) -> ValueId,
    ) -> Option<ValueId> {
        let sp = lhs.source_range();
        // The instances the clockvar can belong to; `handle` selects among them (entry `k` for
        // handle `k + 1`).
        let mut handle = None;
        let owners: Vec<Option<usize>> = match self.vif_clockvar_owners(lhs, sym) {
            Some((h, o)) => {
                handle = h;
                o.into_iter().map(Some).collect()
            }
            None => vec![None],
        };
        let mut targets = Vec::new();
        for o in owners {
            targets.push(self.hier_target(sym, sp, o)?);
        }
        let all = self.cx.all;
        let (_, tdef0, name0) = targets[0].clone();
        let var0 = *all[tdef0].var_by_name.get(&name0)?;
        let it0 = all[tdef0]
            .clocking
            .iter()
            .flat_map(|c| c.items.iter())
            .find(|it| it.var == var0)?;
        let (dvar0, dir) = (it0.out_var.unwrap_or(it0.var), it0.dir);
        if it0.driven.is_none() {
            self.unsup(
                sp,
                &format!("drive of the {dir:?} clockvar '{}'", sym.name()),
            );
            return Some(self.b.uint(1, 0));
        }
        if timed {
            self.unsup(sp, "intra-assignment delay in a clocking drive");
        }
        let ty = all[tdef0].var_ty[dvar0.index()];
        let v = val(self, ty);
        self.set_loc(sp);
        let from = self.cx.info().rep_inst;
        let one = self.b.uint(1, 1);
        let dispatch = handle.filter(|_| targets.len() > 1);
        for (k, (t, tdef, name)) in targets.iter().enumerate() {
            let info = &all[*tdef];
            let var = *info.var_by_name.get(name)?;
            let it = info
                .clocking
                .iter()
                .flat_map(|c| c.items.iter())
                .find(|it| it.var == var)?;
            let (dvar, driven) = (it.out_var.unwrap_or(it.var), it.driven?);
            let path = if *t == from {
                Some(carc_ir::HierPath::here())
            } else {
                self.cx.tree.rel_path(from, *t)
            };
            let Some(p1) = path else {
                self.unsup(sp, "hierarchical clockvar drive");
                return Some(self.b.uint(1, 0));
            };
            let skip = dispatch.map(|h| {
                let (go, next) = (self.b.new_block(), self.b.new_block());
                let id = self.b.uint(32, k as u64 + 1);
                let eq = self.b.bin(carc_ir::BinOp::Eq, h, id);
                self.b.branch(eq, go, next);
                self.b.switch_to(go);
                next
            });
            self.b.assign(Place::Hier(p1.clone(), dvar), v);
            self.b.assign(Place::Hier(p1, driven), one);
            if let Some(next) = skip {
                self.b.jump(next);
                self.b.switch_to(next);
            }
        }
        Some(v)
    }
}

/// Process of `Item::ClockEvent`: fire the block's event variable in the Observed region.
pub(crate) fn lower_clock_event<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: usize,
) -> (ProcKind, Sensitivity, Body) {
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let ev = lw.clocking_event(ci);
    // Blocks with the same clocking event share one synchronization event (14.6): the first
    // block of a group fires the events of all of them in one step, the others have no process.
    let mut group = vec![ci];
    if let Some(e) = ev
        .as_ref()
        .filter(|e| e.terms.iter().all(|t| t.iff.is_none()))
    {
        let n = lw.cx.info().clocking.len();
        let mut leader = true;
        for j in (0..n).filter(|&j| j != ci) {
            if lw.clocking_event(j).as_ref() == Some(e) {
                if j < ci {
                    leader = false;
                    break;
                }
                group.push(j);
            }
        }
        if !leader {
            lw.b.ret(None);
            return (ProcKind::Observed, Sensitivity::None, lw.b.finish());
        }
    }
    for &g in &group {
        let event = lw.cx.info().clocking[g].event;
        // Count the event before it fires, so processes it wakes see the new number.
        let evno = lw.cx.info().clocking[g].evno;
        let u32t = lw.b.types().bits(32, false, false);
        let n = lw.b.read(Place::Var(evno), u32t);
        let one = lw.b.uint(32, 1);
        let n1 = lw.b.bin(carc_ir::BinOp::Add, n, one);
        lw.b.assign(Place::Var(evno), n1);
        let vt = lw.b.types().void();
        lw.b.emit(vt, Op::Trigger(Place::Var(event)));
    }
    lw.b.ret(None);
    let sens = ev.map_or(Sensitivity::None, Sensitivity::Explicit);
    (ProcKind::Observed, sens, lw.b.finish())
}

/// Sampling process of an input or inout clockvar (`Item::ClockItem`).
pub(crate) fn lower_clock_input<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: usize,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let ev = lw.clocking_event(ci);
    let skew = lw.effective_input_skew(ci, k);
    let target = lw.clockvar_target(ci, k);
    let var = lw.cx.info().clocking[ci].items[k].var;
    let ty = lw.cx.info().var_ty[var.index()];
    let sp = SourceSpan::default();
    let (mut kind, mut sens) = (ProcKind::Always, Sensitivity::None);
    if let (Some(ev), Some(skew), Some(t)) = (ev, skew, target) {
        sens = Sensitivity::Explicit(ev);
        match skew {
            Skew::OneStep => {
                let v = lw.sampled_expr(t);
                let v = lw.fit(v, ty);
                lw.b.assign(Place::Var(var), v);
            }
            Skew::Zero => {
                kind = ProcKind::Observed;
                let v = lw.expr(t);
                let v = lw.fit(v, ty);
                lw.b.assign(Place::Var(var), v);
            }
            Skew::Edge(_) => lw.unsup(sp, "clocking input skew given as an edge"),
            Skew::Delay(_) => {
                // The delay line holds the signal as it was `skew` time units ago; it has
                // settled in the NBA region, before the Observed one.
                kind = ProcKind::Observed;
                let dly = lw.cx.info().clocking[ci].items[k].delayed;
                match dly {
                    Some(d) => {
                        let v = lw.b.read(Place::Var(d), ty);
                        lw.b.assign(Place::Var(var), v);
                    }
                    None => lw.unsup(sp, "clocking input skew greater than zero"),
                }
            }
        }
    }
    lw.b.ret(None);
    (kind, sens, lw.b.finish())
}

/// Delay line of an input clockvar with a positive skew (`Item::ClockDelay`): the signal, as it
/// was `skew` time units before now, is what the clocking event samples (IEEE 1800-2023 14.4).
pub(crate) fn lower_clock_delay<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: usize,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let skew = lw.effective_input_skew(ci, k);
    let target = lw.clockvar_target(ci, k);
    let dly = lw.cx.info().clocking[ci].items[k].delayed;
    if let (Some(Skew::Delay(e)), Some(t), Some(d)) = (skew, target, dly) {
        let ty = lw.cx.info().var_ty[d.index()];
        let v = lw.expr(t);
        let v = lw.fit(v, ty);
        let amt = lw.delay_value(e);
        lw.b.write(
            Place::Var(d),
            v,
            WriteKind::NonBlocking { delay: Some(amt) },
        );
    }
    lw.b.ret(None);
    (ProcKind::AlwaysComb, Sensitivity::Implicit, lw.b.finish())
}

/// Drive process of an output or inout clockvar (`Item::ClockDrive`).
pub(crate) fn lower_clock_drive<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ci: usize,
    k: usize,
) -> (ProcKind, Sensitivity, Body) {
    let b = BodyBuilder::new(types);
    let mut lw = Lower::new(cx, b);
    let skew = lw.effective_output_skew(ci, k);
    let target = lw.clockvar_target(ci, k);
    let cbi = &lw.cx.info().clocking[ci];
    let it = &cbi.items[k];
    let (event, var, driven) = (cbi.event, it.out_var.unwrap_or(it.var), it.driven);
    let ty = lw.cx.info().var_ty[var.index()];
    // An edge skew equal to the clocking event's own edge is a zero skew.
    let skew = match skew {
        Some(Skew::Edge(e))
            if lw
                .clocking_event(ci)
                .is_some_and(|ev| ev.terms.iter().all(|t| t.edge == e)) =>
        {
            Some(Skew::Zero)
        }
        other => other,
    };
    let (Some(skew), Some(t), Some(driven)) = (skew, target, driven) else {
        lw.b.ret(None);
        return (ProcKind::Reactive, Sensitivity::None, lw.b.finish());
    };
    let Some((tp, tty)) = lw.place(t) else {
        lw.b.ret(None);
        return (ProcKind::Reactive, Sensitivity::None, lw.b.finish());
    };
    let bit = lw.b.types().bits(1, false, false);
    let sens = Sensitivity::Explicit(EventExpr {
        terms: vec![
            EventTerm {
                edge: Edge::Event,
                place: Place::Var(event),
                iff: None,
            },
            EventTerm {
                edge: Edge::Change,
                place: Place::Var(driven),
                iff: None,
            },
        ],
    });
    // `output negedge x`: the drive takes effect at that edge of the clock signal, after the
    // clocking event (the drive flag is not waited on).
    let edge_sens = match skew {
        Skew::Edge(e) => lw.clocking_event(ci).map(|ev| {
            Sensitivity::Explicit(EventExpr {
                terms: ev
                    .terms
                    .into_iter()
                    .map(|t| EventTerm { edge: e, ..t })
                    .collect(),
            })
        }),
        _ => None,
    };
    // if (driven && triggered(cb)) begin driven = 0; target <= clockvar; end
    let (chk, go, done) = (lw.b.new_block(), lw.b.new_block(), lw.b.new_block());
    let d = lw.b.read(Place::Var(driven), bit);
    lw.b.branch(d, chk, done);
    lw.b.switch_to(chk);
    if edge_sens.is_some() {
        lw.b.jump(go);
    } else {
        let tr = lw.b.emit(bit, Op::Triggered(Place::Var(event)));
        lw.b.branch(tr, go, done);
    }
    lw.b.switch_to(go);
    let zero = lw.b.uint(1, 0);
    lw.b.assign(Place::Var(driven), zero);
    let cur = lw.b.read(Place::Var(var), ty);
    let cur = lw.fit(cur, tty);
    let kind = match skew {
        Skew::Zero | Skew::Edge(_) => (ProcKind::Reactive, WriteKind::Blocking),
        Skew::OneStep => {
            lw.unsup(t.source_range(), "clocking output skew #1step");
            (ProcKind::Reactive, WriteKind::Blocking)
        }
        Skew::Delay(e) => {
            let amt = lw.delay_value(e);
            (
                ProcKind::Postponed,
                WriteKind::NonBlocking { delay: Some(amt) },
            )
        }
    };
    lw.b.write(tp, cur, kind.1);
    lw.b.jump(done);
    lw.b.switch_to(done);
    lw.b.ret(None);
    let sens = if kind.0 == ProcKind::Postponed {
        Sensitivity::None
    } else {
        edge_sens.unwrap_or(sens)
    };
    (kind.0, sens, lw.b.finish())
}
