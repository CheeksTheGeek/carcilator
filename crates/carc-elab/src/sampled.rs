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
    pub pasts: Vec<PastReq<'d>>,
    /// Clocked covergroups of the definition: type, runtime type name, clocking event
    /// (`crate::covergroup`).
    pub cov_clocks: Vec<(sv_lang::Symbol<'d>, String, sv_lang::TimingControl<'d>)>,
    /// The helper variable holding the instance's covergroup owner token.
    pub cov_owner: Option<VarId>,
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
        let old = std::mem::replace(&mut self.sampled, true);
        let v = self.expr(x);
        self.sampled = old;
        v
    }

    /// The value `x` had `ticks` clock ticks ago.
    fn past_value(&mut self, x: Expression<'d>, ticks: u32) -> Option<ValueId> {
        let sp = x.source_range();
        if !self.cx.samp.enabled {
            self.unsup(sp, "sampled-value function outside a module");
            return None;
        }
        // IEEE 1800-2023 16.16: the clock of a sampled-value function outside an assertion is
        // the inferred clock of the procedure, or else the default clocking.
        let inferred = match self.clock.clone() {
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
                    .alloc(format!("_Vpast_{n}_{}", k + 1), ty, Some(x))
            })
            .collect();
        let last = *vars.last()?;
        self.cx.samp.pasts.push(PastReq {
            expr: x,
            clock,
            vars,
            ty,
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
        if args
            .iter()
            .skip(2)
            .any(|a| a.kind() != sv_lang_kinds::ExpressionKind::EmptyArgument)
        {
            self.unsup(
                sp,
                &format!("{name} with a gating expression or clocking event"),
            );
            return self.poison(ty);
        }
        if name == "$past" {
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
            if args
                .get(2)
                .is_some_and(|a| a.kind() != sv_lang_kinds::ExpressionKind::EmptyArgument)
            {
                self.unsup(sp, "$past with a gating expression");
                return self.poison(ty);
            }
            return match self.past_value(x, ticks) {
                Some(v) => self.fit(v, ty),
                None => self.poison(ty),
            };
        }
        let Some(past) = self.past_value(x, 1) else {
            return self.poison(ty);
        };
        let cur = self.expr(x);
        let r = match name {
            "$rose" | "$fell" => {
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
                let (p, c) = (bit(self, past), bit(self, cur));
                if name == "$rose" {
                    let np = self.b.un(UnOp::LogNot, p);
                    self.b.bin(BinOp::LogAnd, np, c)
                } else {
                    let nc = self.b.un(UnOp::LogNot, c);
                    self.b.bin(BinOp::LogAnd, p, nc)
                }
            }
            "$stable" => self.b.bin(BinOp::Eq, past, cur),
            _ => self.b.bin(BinOp::Ne, past, cur),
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
        let (expr, clock, vars, ty) = {
            let r = &cx.samp.pasts[done];
            (r.expr, r.clock.clone(), r.vars.clone(), r.ty)
        };
        done += 1;
        let b = BodyBuilder::new(types);
        let mut lw = Lower::new(cx, b);
        let mut prev = lw.sampled_expr(expr);
        prev = lw.fit(prev, ty);
        for &v in &vars {
            lw.b.nba(Place::Var(v), prev);
            prev = lw.b.read(Place::Var(v), ty);
        }
        lw.b.ret(None);
        let body = lw.b.finish();
        push_proc(out, ProcKind::Always, Sensitivity::Explicit(clock), body);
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
    // The preponed refresh of the shadows (created last: the chains above may add shadows).
    let shadows: Vec<(VarId, VarId)> = {
        let mut s: Vec<_> = cx.samp.shadows.iter().map(|(&a, &b)| (a, b)).collect();
        s.sort_by_key(|&(a, _)| a.index());
        s
    };
    if !shadows.is_empty() {
        let mut b = BodyBuilder::new(types);
        for (src, sh) in shadows {
            let ty = cx.info().var_ty[src.index()];
            let v = b.read(Place::Var(src), ty);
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
