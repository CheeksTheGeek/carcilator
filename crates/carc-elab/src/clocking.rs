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
}

/// Classify a skew; `None` after reporting.
fn classify<'d>(
    lw: &mut Lower<'_, '_, 'd, '_>,
    sk: ClockingSkew<'d>,
    sp: SourceSpan,
) -> Option<Skew<'d>> {
    let Some(d) = sk.delay else {
        return Some(Skew::Zero);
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

    /// `##N` (IEEE 1800-2023 14.11): wait `N` events of the default clocking block's event.
    /// `##0` continues at once when the clocking event already occurred in this time step.
    pub(crate) fn cycle_delay(&mut self, tc: sv_lang::TimingControl<'d>, sp: SourceSpan) -> bool {
        let Some(e) = tc.children().first().and_then(|c| c.as_expression()) else {
            self.unsup(sp, "cycle delay without an amount");
            return false;
        };
        let Some(n) = Self::const_i64(e).filter(|&n| n >= 0) else {
            self.unsup(sp, "non-constant cycle delay");
            return false;
        };
        let Some(ci) = self.default_clocking() else {
            self.unsup(sp, "cycle delay without a default clocking");
            return false;
        };
        let Some(ev) = self.clocking_event(ci) else {
            return false;
        };
        let event = self.cx.info().clocking[ci].event;
        self.set_loc(sp);
        if n == 0 {
            let bit = self.b.types().bits(1, false, false);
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
        true
    }

    /// The `global clocking` block of this definition.
    pub(crate) fn global_clocking(&self) -> Option<usize> {
        self.cx.info().clocking.iter().position(|c| c.global)
    }

    /// The default clocking block of this definition.
    pub(crate) fn default_clocking(&self) -> Option<usize> {
        self.cx.info().clocking.iter().position(|c| c.default)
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
    pub(crate) fn clockvar_drive(
        &mut self,
        lhs: sv_lang::Expression<'d>,
        timed: bool,
        val: impl FnOnce(&mut Self, carc_ir::TypeId) -> ValueId,
    ) -> Option<ValueId> {
        let sym = lhs.referenced_symbol()?;
        if sym.kind() == sv_lang_kinds::SymbolKind::ClockVar
            && !self.cx.info().clk_item_of.contains_key(&sym.id())
        {
            return self.hier_clockvar_drive(lhs, sym, timed, val);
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
        if timed {
            self.unsup(sp, "intra-assignment delay in a clocking drive");
        }
        let ty = self.cx.info().var_ty[var.index()];
        let v = val(self, ty);
        self.set_loc(sp);
        self.b.assign(Place::Var(var), v);
        let one = self.b.uint(1, 1);
        self.b.assign(Place::Var(driven), one);
        Some(v)
    }

    /// `inst.cb.x <= v`: the synchronous drive of a clockvar of another instance (14.16): write
    /// its drive variable and flag through the hierarchical path.
    fn hier_clockvar_drive(
        &mut self,
        lhs: sv_lang::Expression<'d>,
        sym: sv_lang::Symbol<'d>,
        timed: bool,
        val: impl FnOnce(&mut Self, carc_ir::TypeId) -> ValueId,
    ) -> Option<ValueId> {
        let sp = lhs.source_range();
        let (t, tdef, name) = self.hier_target(sym, sp, None)?;
        let all = self.cx.all;
        let info = &all[tdef];
        let var = *info.var_by_name.get(&name)?;
        let it = info
            .clocking
            .iter()
            .flat_map(|c| c.items.iter())
            .find(|it| it.var == var)?;
        let (dvar, driven, dir) = (it.out_var.unwrap_or(it.var), it.driven, it.dir);
        let Some(driven) = driven else {
            self.unsup(
                sp,
                &format!("drive of the {dir:?} clockvar '{}'", sym.name()),
            );
            return Some(self.b.uint(1, 0));
        };
        if timed {
            self.unsup(sp, "intra-assignment delay in a clocking drive");
        }
        let from = self.cx.info().rep_inst;
        let path = |lw: &Self| {
            if t == from {
                Some(carc_ir::HierPath::here())
            } else {
                lw.cx.tree.rel_path(from, t)
            }
        };
        let Some(p1) = path(self) else {
            self.unsup(sp, "hierarchical clockvar drive");
            return Some(self.b.uint(1, 0));
        };
        let p2 = p1.clone();
        let ty = info.var_ty[dvar.index()];
        let v = val(self, ty);
        self.set_loc(sp);
        self.b.assign(Place::Hier(p1, dvar), v);
        let one = self.b.uint(1, 1);
        self.b.assign(Place::Hier(p2, driven), one);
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
    let event = lw.cx.info().clocking[ci].event;
    let vt = lw.b.types().void();
    lw.b.emit(vt, Op::Trigger(Place::Var(event)));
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
            Skew::Delay(_) => lw.unsup(sp, "clocking input skew greater than zero"),
        }
    }
    lw.b.ret(None);
    (kind, sens, lw.b.finish())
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
    // if (driven && triggered(cb)) begin driven = 0; target <= clockvar; end
    let (chk, go, done) = (lw.b.new_block(), lw.b.new_block(), lw.b.new_block());
    let d = lw.b.read(Place::Var(driven), bit);
    lw.b.branch(d, chk, done);
    lw.b.switch_to(chk);
    let tr = lw.b.emit(bit, Op::Triggered(Place::Var(event)));
    lw.b.branch(tr, go, done);
    lw.b.switch_to(go);
    let zero = lw.b.uint(1, 0);
    lw.b.assign(Place::Var(driven), zero);
    let cur = lw.b.read(Place::Var(var), ty);
    let cur = lw.fit(cur, tty);
    let kind = match skew {
        Skew::Zero => (ProcKind::Reactive, WriteKind::Blocking),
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
        sens
    };
    (kind.0, sens, lw.b.finish())
}
