// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Sampled-value functions: `$sampled`, `$past`, `$rose`, `$fell`, `$stable`, `$changed`.
//!
//! Follows Verilator's split (V3Sampled.cpp, V3Assert.cpp): a `$sampled(v)` reads a shadow copy
//! of `v` that a `ProcKind::Preponed` process refreshes before the first event of every time
//! step, and `$past(e, n)` is a chain of `n` variables updated by non-blocking assignment from
//! `@(clock)`, where the clock is the event control of the enclosing `always`. The initial value
//! of the chain is `e` with every variable replaced by its declaration initializer (zero when it
//! has none), V3Assert's `DefaultSampledValueVisitor`.

use crate::expr::{Cx, Lower};
use carc_ir::{
    BinOp, Body, BodyBuilder, EventExpr, Idx, Lifetime, Place, ProcKind, Process, Sensitivity,
    SrcLoc, Symbol, TypeId, TypeTable, UnOp, ValueId, Var, VarAttrs, VarId, VarKind, WriteKind,
};
use std::collections::HashMap;
use sv_lang::Expression;

/// One `$past` chain to synthesise.
pub(crate) struct PastReq<'d> {
    pub expr: Expression<'d>,
    pub clock: EventExpr,
    pub vars: Vec<VarId>,
    pub ty: TypeId,
    /// The gating expression of `$past(e, n, gate)`: the chain advances only at ticks where it is
    /// true (IEEE 1800-2023 16.9.3).
    pub gate: Option<Expression<'d>>,
    /// The chain belongs to a static concurrent assertion (`Lower::live_sampled`): it reads `expr`
    /// itself and advances in the clocked group of its clock, with the pre-edge values.
    pub live: bool,
    /// The module item that requested the chain (the static assertion it belongs to).
    pub owner: usize,
}

/// Per-definition state of the sampled-value lowering.
#[derive(Default)]
pub(crate) struct Sampling<'d> {
    /// Set while lowering a definition (class and package code has nowhere to put the helpers).
    pub enabled: bool,
    /// Number of variables the definition had before any helper was added.
    pub base: usize,
    /// Helper variables: name, type, initial-value expression.
    pub vars: Vec<(String, TypeId, Option<Expression<'d>>)>,
    /// Source variable to its sampled shadow.
    pub shadows: HashMap<VarId, VarId>,
    /// Variables of other instances (read through a hierarchical name): path, variable, type and
    /// the shadow this definition keeps of it.
    pub hier_shadows: Vec<(carc_ir::HierPath, VarId, TypeId, VarId)>,
    pub pasts: Vec<PastReq<'d>>,
    /// Clocked covergroups of the definition: type, runtime type name, clocking event
    /// (`crate::covergroup`).
    pub cov_clocks: Vec<(sv_lang::Symbol<'d>, String, sv_lang::TimingControl<'d>)>,
    /// The helper variable holding the instance's covergroup owner token.
    pub cov_owner: Option<VarId>,
    /// `__Vxrand___N` variables handed out so far (`--x-assign unique`).
    pub xrands: u32,
    /// Reactive-region hops of `expect` statements: toggling `.0` wakes a Reactive process that
    /// toggles `.1`, on which the expecting process waits.
    pub expect_hops: Vec<(VarId, VarId)>,
}

impl<'d> Sampling<'d> {
    pub(crate) fn alloc(
        &mut self,
        name: String,
        ty: TypeId,
        init: Option<Expression<'d>>,
    ) -> VarId {
        self.vars.push((name, ty, init));
        carc_ir::id::<VarId>(self.base + self.vars.len() - 1)
    }
}

impl<'d> Cx<'_, 'd> {
    /// The shadow holding the sampled value of the variable `v` of another instance, named by
    /// `path` (a hierarchical reference read by an assertion samples like a local one).
    pub(crate) fn hier_shadow_of(
        &mut self,
        path: &carc_ir::HierPath,
        v: VarId,
        ty: TypeId,
    ) -> VarId {
        if let Some((_, _, _, s)) = self
            .samp
            .hier_shadows
            .iter()
            .find(|(p, x, _, _)| p == path && *x == v)
        {
            return *s;
        }
        let n = self.samp.hier_shadows.len();
        let s = self.samp.alloc(format!("__Vhsampled{n}"), ty, None);
        self.samp.hier_shadows.push((path.clone(), v, ty, s));
        s
    }

    /// The shadow variable holding the sampled value of `v`.
    pub(crate) fn shadow_of(&mut self, v: VarId) -> VarId {
        if let Some(&s) = self.samp.shadows.get(&v) {
            return s;
        }
        let ty = self.info().var_ty[v.index()];
        let s = self
            .samp
            .alloc(format!("__Vsampled{}", v.index()), ty, None);
        self.samp.shadows.insert(v, s);
        s
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    pub(crate) fn sampled_expr(&mut self, x: Expression<'d>) -> ValueId {
        // An expression with a future value function is read one global tick late.
        let defuture = self.cx.samp.enabled && self.defuture.is_none() && Self::has_future(x);
        if defuture {
            self.defuture = self.global_event(x.source_range());
        }
        if self.cx.samp.enabled {
            self.check_clockvar_skews(x);
        }
        let old = std::mem::replace(&mut self.sampled, true);
        let v = self.expr(x);
        self.sampled = old;
        if defuture {
            self.defuture = None;
        }
        v
    }

    /// A variable read outside a future function in a de-futured expression: its value one
    /// global clock tick ago.
    pub(crate) fn defuture_ref(&mut self, e: Expression<'d>, ty: TypeId) -> Option<ValueId> {
        let clk = self.defuture.clone()?;
        if self.in_future {
            return None;
        }
        let v = self.past_value_init(e, 1, Some(clk), false, None)?;
        Some(self.fit(v, ty))
    }

    /// The event of the `global clocking` declaration (`$global_clock`).
    fn global_event(&mut self, sp: sv_lang::SourceSpan) -> Option<EventExpr> {
        // The event reads the clock itself, not its sampled shadow.
        let old = std::mem::replace(&mut self.sampled, false);
        let ev = self.global_clock_event();
        self.sampled = old;
        if ev.is_none() {
            self.unsup(sp, "$global_clock without a global clocking declaration");
        }
        ev
    }

    /// The value `x` had `ticks` clock ticks ago (`clk`: counted on this clock, else the inferred
    /// one).
    fn past_value(
        &mut self,
        x: Expression<'d>,
        ticks: u32,
        clk: Option<EventExpr>,
    ) -> Option<ValueId> {
        self.past_value_init(x, ticks, clk, true, None)
    }

    /// `past_value`; `init`: the chain starts at the declaration initializers' value of `x`
    /// (`false`: at zero, like Verilator's `__Vnotfuture` variables).
    fn past_value_init(
        &mut self,
        x: Expression<'d>,
        ticks: u32,
        clk: Option<EventExpr>,
        init: bool,
        gate: Option<Expression<'d>>,
    ) -> Option<ValueId> {
        let sp = x.source_range();
        if !self.cx.samp.enabled {
            self.unsup(sp, "sampled-value function outside a module");
            return None;
        }
        // IEEE 1800-2023 16.16: the clock of a sampled-value function outside an assertion is
        // the inferred clock of the procedure, or else the default clocking.
        let inferred = match clk.or_else(|| self.clock.clone()) {
            Some(c) => Some(c),
            None => self
                .default_clocking()
                .and_then(|ci| self.clocking_event(ci)),
        };
        let Some(clock) = inferred else {
            self.unsup(
                sp,
                "concurrent assertion has no clock (IEEE 1800-2023 16.16)",
            );
            return None;
        };
        if clock
            .terms
            .iter()
            .any(|t| t.iff.is_some() || !matches!(t.place, Place::Var(_) | Place::Hier(..)))
        {
            self.unsup(sp, "sampled-value function under this clocking event");
            return None;
        }
        let ty = self.expr_ty(x)?;
        let n = self.cx.samp.pasts.len();
        let vars: Vec<VarId> = (0..ticks)
            .map(|k| {
                self.cx
                    .samp
                    .alloc(format!("_Vpast_{n}_{}", k + 1), ty, init.then_some(x))
            })
            .collect();
        let last = *vars.last()?;
        self.cx.samp.pasts.push(PastReq {
            expr: x,
            clock,
            vars,
            ty,
            gate,
            live: self.live_sampled,
            owner: self.cx.item_idx,
        });
        Some(self.b.read(Place::Var(last), ty))
    }

    /// Lower a call of one of the sampled-value functions.
    pub(crate) fn sampled_call(&mut self, name: &str, e: Expression<'d>, ty: TypeId) -> ValueId {
        let sp = e.source_range();
        let args = e.operands();
        let Some(&x) = args.first() else {
            return self.poison(ty);
        };
        if name == "$sampled" {
            if !self.cx.samp.enabled {
                self.unsup(sp, "$sampled outside a module");
                return self.poison(ty);
            }
            let v = self.sampled_expr(x);
            return self.fit(v, ty);
        }
        if let Some(kind) = Self::future_kind(name) {
            return self.future_call(kind, x, ty, sp);
        }
        // `$f_gclk(x)` is `$f(x, $global_clock)` (IEEE 1800-2023 16.9.3).
        let (base, mut clk) = match name.strip_suffix("_gclk") {
            Some(b) => (b, self.global_event(sp)),
            None => (name, None),
        };
        if name.ends_with("_gclk") && clk.is_none() {
            return self.poison(ty);
        }
        // The clocking event is the second argument of `$rose`-like functions and the fourth of
        // `$past`; a `$global_clock` there selects the global clock.
        let clk_pos = if base == "$past" { 3 } else { 1 };
        let is_gc = |a: &Expression<'d>| {
            a.kind() == sv_lang_kinds::ExpressionKind::Call
                && a.call_subroutine_name().as_deref() == Some("$global_clock")
        };
        if let Some(a) = args.get(clk_pos).filter(|a| is_gc(a)) {
            let _ = a;
            clk = self.global_event(sp);
            if clk.is_none() {
                return self.poison(ty);
            }
        } else if let Some(a) = args
            .get(clk_pos)
            .filter(|a| a.kind() == sv_lang_kinds::ExpressionKind::ClockingEvent)
        {
            // An explicit clocking event argument: `$rose(x, @(posedge clk))`.
            let tc = a.children().first().and_then(|c| c.as_timing_control());
            clk = tc.and_then(|tc| self.event_expr(tc, sp));
            if clk.is_none() {
                self.unsup(sp, &format!("{name} with this clocking event argument"));
                return self.poison(ty);
            }
        }
        let empty = |a: &Expression<'d>| a.kind() == sv_lang_kinds::ExpressionKind::EmptyArgument;
        // `$past(e, n, gate, @clk)`: the gate is the third argument.
        let gate = (base == "$past")
            .then(|| args.get(2).filter(|a| !empty(a)).copied())
            .flatten();
        let extra_from = if base == "$past" { 3 } else { 1 };
        if args.iter().enumerate().skip(extra_from).any(|(i, a)| {
            !empty(a)
                && !(i == clk_pos
                    && (is_gc(a) || a.kind() == sv_lang_kinds::ExpressionKind::ClockingEvent))
        }) {
            self.unsup(
                sp,
                &format!("{name} with a gating expression or clocking event"),
            );
            return self.poison(ty);
        }
        if base == "$past" {
            let ticks = match args.get(1) {
                None => 1,
                Some(n) if n.kind() == sv_lang_kinds::ExpressionKind::EmptyArgument => 1,
                Some(n) => match Self::const_i64(*n).and_then(|t| u32::try_from(t).ok()) {
                    Some(t) if t >= 1 => t,
                    _ => {
                        self.unsup(sp, "$past with a non-constant or non-positive tick count");
                        return self.poison(ty);
                    }
                },
            };
            return match self.past_value_init(x, ticks, clk, true, gate) {
                // `$past_gclk(x)` has the type of `x` (16.9.3), but slang types every `*_gclk`
                // function as one bit; the value keeps its own type and the conversion slang
                // wraps around the call (bit to the context type) is applied to it.
                Some(v) if name == "$past_gclk" => v,
                Some(v) => self.fit(v, ty),
                None => self.poison(ty),
            };
        }
        let Some(past) = self.past_value(x, 1, clk) else {
            return self.poison(ty);
        };
        let cur = self.expr(x);
        let r = self.compare_past(base, past, cur);
        self.fit(r, ty)
    }

    /// `$rose`, `$fell`, `$stable` or `$changed` of a value `past` ticks ago against `cur`.
    fn compare_past(&mut self, base: &str, past: ValueId, cur: ValueId) -> ValueId {
        let bit = |lw: &mut Self, v: ValueId| {
            let bt = lw.b.ty(v);
            let w = lw.b.types().bits_info(bt).map_or(1, |i| i.width);
            if w == 1 {
                v
            } else {
                let z = lw.b.uint(32, 0);
                lw.b.extract(v, z, 1)
            }
        };
        match base {
            "$rose" | "$fell" => {
                let (p, c) = (bit(self, past), bit(self, cur));
                if base == "$rose" {
                    let np = self.b.un(UnOp::LogNot, p);
                    self.b.bin(BinOp::LogAnd, np, c)
                } else {
                    let nc = self.b.un(UnOp::LogNot, c);
                    self.b.bin(BinOp::LogAnd, p, nc)
                }
            }
            "$stable" => self.b.bin(BinOp::Eq, past, cur),
            _ => self.b.bin(BinOp::Ne, past, cur),
        }
    }

    /// The `*_gclk` functions that look at the next tick of the global clock.
    fn future_kind(name: &str) -> Option<&'static str> {
        Some(match name {
            "$future_gclk" => "$future",
            "$rising_gclk" => "$rose",
            "$falling_gclk" => "$fell",
            "$steady_gclk" => "$stable",
            "$changing_gclk" => "$changed",
            _ => return None,
        })
    }

    /// IEEE 1800-2023 16.5.1: an input of a clocking block read by an assertion shall be sampled
    /// with `#1step`; any other input skew is an error.
    fn check_clockvar_skews(&mut self, e: Expression<'d>) {
        if let Some(sym) = e.referenced_symbol()
            && sym.kind() == sv_lang_kinds::SymbolKind::ClockVar
            && let Some(&(ci, k)) = self.cx.info().clk_item_of.get(&sym.id())
            && !matches!(
                self.cx.info().clocking[ci].items[k].dir,
                sv_lang::ArgumentDirection::Out
            )
            && !self.clockvar_input_is_1step(ci, k)
        {
            self.unsup(
                e.source_range(),
                "a clocking-block input with a sampling skew other than #1step in an assertion (IEEE 1800-2023 16.5.1)",
            );
        }
        for c in e.children().iter().filter_map(|c| c.as_expression()) {
            self.check_clockvar_skews(c);
        }
    }

    /// Does `e` call a function that needs the value at the next global clock tick?
    pub(crate) fn has_future(e: Expression<'d>) -> bool {
        if e.kind() == sv_lang_kinds::ExpressionKind::Call
            && e.call_subroutine_name()
                .is_some_and(|n| Self::future_kind(&n).is_some())
        {
            return true;
        }
        e.children()
            .iter()
            .filter_map(|c| c.as_expression())
            .any(Self::has_future)
    }

    /// `$future_gclk(x)` and the functions defined with it (IEEE 1800-2023 16.9.4): an
    /// expression with a future value is evaluated one global clock tick late, so `x` outside
    /// the future function is the value of the previous tick (V3Assert.cpp `AssertDeFutureVisitor`)
    /// and `x` inside it is the current one.
    fn future_call(
        &mut self,
        kind: &str,
        x: Expression<'d>,
        ty: TypeId,
        sp: sv_lang::SourceSpan,
    ) -> ValueId {
        if self.defuture.is_none() {
            self.unsup(
                sp,
                "future sampled value function outside a property or sequence expression",
            );
            return self.poison(ty);
        }
        let old = std::mem::replace(&mut self.in_future, true);
        let fut = self.sampled_expr(x);
        self.in_future = old;
        let r = if kind == "$future" {
            fut
        } else {
            let prev = self.sampled_expr(x);
            // `$rising_gclk(x)` is `!x & future(x)`, `$falling_gclk(x)` is `x & !future(x)`.
            match kind {
                "$rose" => self.compare_past("$rose", prev, fut),
                "$fell" => self.compare_past("$fell", prev, fut),
                other => self.compare_past(other, prev, fut),
            }
        };
        self.fit(r, ty)
    }
}

/// Build the helper variables and processes the lowering of `def` asked for.
pub(crate) fn finish_samples<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    out: &mut carc_ir::Definition,
) {
    let mut done = 0;
    // Lowering a chain can ask for more helpers (a nested `$past`), so loop until stable.
    while done < cx.samp.pasts.len() {
        let (expr, clock, vars, ty, gate, live, owner) = {
            let r = &cx.samp.pasts[done];
            (
                r.expr,
                r.clock.clone(),
                r.vars.clone(),
                r.ty,
                r.gate,
                r.live,
                r.owner,
            )
        };
        done += 1;
        let b = BodyBuilder::new(types);
        let mut lw = Lower::new(cx, b);
        lw.live_sampled = live;
        let mut prev = lw.sampled_expr(expr);
        prev = lw.fit(prev, ty);
        // With a gating expression the chain advances only at the ticks where the gate (sampled)
        // holds.
        let skip = gate.map(|g| {
            let c = lw.sampled_bit(g);
            let (run, skip) = (lw.b.new_block(), lw.b.new_block());
            lw.b.branch(c, run, skip);
            lw.b.switch_to(run);
            skip
        });
        for &v in &vars {
            lw.b.nba(Place::Var(v), prev);
            prev = lw.b.read(Place::Var(v), ty);
        }
        if let Some(skip) = skip {
            lw.b.jump(skip);
            lw.b.switch_to(skip);
        }
        lw.b.ret(None);
        let body = lw.b.finish();
        // Assertions evaluate in the Reactive region (after Active and NBA), so the chain advances
        // there too: its non-blocking writes land after the assertions of this tick have read it.
        let kind = if cx.lrm_assertions() && !live {
            ProcKind::Reactive
        } else {
            ProcKind::Always
        };
        if live {
            cx.sva_chains.push((owner, carc_ir::id(out.procs.len())));
        }
        push_proc(out, kind, Sensitivity::Explicit(clock), body);
    }
    // Clocked covergroups: one process per type samples the instances this module instance built.
    let clocks = std::mem::take(&mut cx.samp.cov_clocks);
    for (cg, tyname, tc) in clocks {
        let b = BodyBuilder::new(types);
        let mut lw = Lower::new(cx, b);
        let Some(ev) = lw.cov_clock_process(cg, &tyname, tc) else {
            continue;
        };
        let body = lw.b.finish();
        push_proc(out, ProcKind::Always, Sensitivity::Explicit(ev), body);
    }
    // Free checker variables get new random values before the shadows are refreshed.
    crate::checker::free_var_process(cx, types, out);
    // The preponed refresh of the shadows (created last: the chains above may add shadows).
    let shadows: Vec<(VarId, VarId)> = {
        let mut s: Vec<_> = cx.samp.shadows.iter().map(|(&a, &b)| (a, b)).collect();
        s.sort_by_key(|&(a, _)| a.index());
        s
    };
    let hier = std::mem::take(&mut cx.samp.hier_shadows);
    if !shadows.is_empty() || !hier.is_empty() {
        let mut b = BodyBuilder::new(types);
        for (src, sh) in shadows {
            let ty = cx.info().var_ty[src.index()];
            let v = b.read(Place::Var(src), ty);
            b.write(Place::Var(sh), v, WriteKind::Blocking);
        }
        for (path, src, ty, sh) in hier {
            let v = b.read(Place::Hier(path, src), ty);
            b.write(Place::Var(sh), v, WriteKind::Blocking);
        }
        b.ret(None);
        let body = b.finish();
        push_proc(out, ProcKind::Preponed, Sensitivity::None, body);
    }
    // Materialise the helper variables (ids were handed out in this order).
    assert_eq!(out.vars.len(), cx.samp.base);
    let reqs = std::mem::take(&mut cx.samp.vars);
    for (name, ty, init) in reqs {
        let init = init.map(|x| {
            let b = BodyBuilder::new(types);
            let mut lw = Lower::new(cx, b);
            lw.default_mode = true;
            let v = lw.expr(x);
            let v = lw.fit(v, ty);
            lw.b.ret(Some(v));
            let body = lw.b.finish();
            out.bodies.push(body)
        });
        out.vars.push(Var {
            name: Symbol::new(&name),
            ty,
            kind: VarKind::Variable {
                lifetime: Lifetime::Static,
            },
            init,
            attrs: VarAttrs::default(),
            loc: SrcLoc::NONE,
        });
    }
}

fn push_proc(out: &mut carc_ir::Definition, kind: ProcKind, sens: Sensitivity, body: Body) {
    let body = out.bodies.push(body);
    out.procs.push(Process {
        kind,
        sens,
        body,
        loc: SrcLoc::NONE,
    });
}
