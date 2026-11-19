// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Checkers (IEEE 1800-2023 clause 17).
//!
//! slang elaborates each checker instance as a scope whose members are the checker's variables,
//! procedures, assertions and nested instances, with the input formals already rewritten to the
//! actual arguments (the rewriting algorithm of 17.3, `F.4.2`). The instance is therefore
//! flattened into the enclosing definition (`defs::flatten`): one copy of every member per
//! instantiation, named `<instance>.<member>`. What slang does not rewrite is handled here:
//!
//! * an **output formal** is a variable of the instance; the instantiation behaves as a continuous
//!   assignment of it to the actual argument (17.3). `Item::CheckerOut` is that assignment;
//! * the **initial value of an output formal** (`output int ctr = 0`) is its variable's initialiser;
//! * a **procedural instance** (in an always procedure or at the start of a begin-end block) lets its
//!   static assertions start attempts only in the time steps that reach it (`mark_reached`,
//!   `checker_reached`, 17.3);
//! * **context inference** (17.4): `$inferred_clock` (`proc_clocks`, `Lower::inferred_clock`) and
//!   `$inferred_disable` (`Lower::inferred_disable`, `defdis.rs`) are calls slang leaves unresolved;
//! * **free variables** (17.7): random initial values and a Preponed process that re-randomises the
//!   active ones every time step (`free_var_process`).

use crate::defs::{Item, lvalue_of};
use crate::expr::Cx;
use crate::expr::Lower;
use carc_ir::{
    BinOp, Body, BodyBuilder, Idx, Place, ProcKind, Sensitivity, SysFn, TypeTable, ValueId, VarId,
    WriteKind,
};
use sv_lang::{Statement, Symbol as SSym, SyntaxTree};
use sv_lang_kinds::{SymbolKind as YK, SyntaxKind as SK};

/// Is checker instance `inst` instantiated in procedural code (a `CheckerInstanceStatement`)?
pub(crate) fn is_procedural(trees: &[SyntaxTree], inst: SSym<'_>) -> bool {
    // An instantiation at the start of a begin-end block parses as a declaration of the block.
    let mut p = inst.parent();
    while let Some(x) = p {
        if x.kind() == YK::StatementBlock {
            return true;
        }
        p = x.parent();
    }
    trees.iter().any(|t| {
        let mut n = inst.syntax(t);
        while let Some(x) = n {
            if x.kind() == SK::CheckerInstanceStatement {
                return true;
            }
            n = x.parent();
        }
        false
    })
}

/// The checker instance that holds `member` (the innermost one), if any.
pub(crate) fn enclosing_instance<'d>(member: SSym<'d>) -> Option<SSym<'d>> {
    let mut cur = member.parent();
    while let Some(s) = cur {
        match s.kind() {
            YK::CheckerInstanceBody => return s.checker_instance_body_parent_instance(),
            YK::CheckerInstance => return Some(s),
            _ => cur = s.parent(),
        }
    }
    None
}

/// The reach variable of the procedurally instantiated checker that holds `member`, if any.
pub(crate) fn reach_of(
    reach: &std::collections::HashMap<sv_lang::SymbolId, VarId>,
    member: SSym<'_>,
) -> Option<VarId> {
    if reach.is_empty() {
        return None;
    }
    let mut cur = member.parent();
    while let Some(s) = cur {
        let inst = if s.kind() == YK::CheckerInstanceBody {
            s.checker_instance_body_parent_instance()
        } else if s.kind() == YK::CheckerInstance {
            Some(s)
        } else {
            None
        };
        if let Some(v) = inst.and_then(|i| reach.get(&i.id())) {
            return Some(*v);
        }
        cur = s.parent();
    }
    None
}

/// Record the clocking event of always procedure `proc_` for every checker instance it reaches
/// (`$inferred_clock`, 16.14.7): instances instantiated by a statement or declared in a block.
pub(crate) fn proc_clocks<'d>(
    proc_: SSym<'d>,
    out: &mut std::collections::HashMap<sv_lang::SymbolId, sv_lang::TimingControl<'d>>,
) {
    use sv_lang::ProceduralBlockKind as P;
    use sv_lang_kinds::StatementKind as K;
    if !matches!(
        proc_.procedural_block_procedure_kind(),
        P::Always | P::AlwaysFF
    ) {
        return;
    }
    let Some(body) = proc_.body() else { return };
    let (Some(tc), K::Timed) = (body.timing_control(), body.kind()) else {
        return;
    };
    let mut stack = vec![body.as_sem_node()];
    while let Some(n) = stack.pop() {
        if let Some(st) = n.as_statement() {
            if st.kind() == K::ProceduralChecker {
                for i in st.procedural_checker_instances() {
                    out.insert(i.id(), tc);
                }
            }
            if st.kind() == K::Block
                && let Some(b) = st.block_symbol()
            {
                for m in b.members() {
                    if m.kind() == YK::CheckerInstance {
                        out.insert(m.id(), tc);
                    }
                }
            }
        }
        stack.extend(n.children());
    }
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The events of `$inferred_clock` (16.14.7) for the checker instance being lowered: the
    /// clocking event of the always procedure that instantiates it, else the default clocking.
    pub(crate) fn inferred_clock(
        &mut self,
        span: sv_lang::SourceSpan,
        out: &mut Vec<carc_ir::EventTerm>,
    ) -> bool {
        let mut inst = self.cx.checker_inst;
        while let Some(i) = inst {
            if let Some(tc) = self.cx.info().checker_clock.get(&i.id()).copied() {
                return self.event_terms_of(tc, span, out);
            }
            inst = enclosing_instance(i);
        }
        let ev = self
            .cx
            .checker_inst
            .and_then(|i| self.default_clocking_outside(i))
            .or_else(|| self.default_clocking())
            .and_then(|ci| self.clocking_event(ci));
        match ev {
            Some(ev) => {
                out.extend(ev.terms);
                true
            }
            None => {
                self.unsup(
                    span,
                    "$inferred_clock without a clocking in the instantiation context",
                );
                false
            }
        }
    }

    /// `$inferred_disable` (16.14.7): the default disable condition of the instantiation scope,
    /// else 1'b0.
    pub(crate) fn inferred_disable(&mut self) -> ValueId {
        let trees = self.cx.design.syntax_trees();
        // Inside the default actual of a checker formal the condition is the one of the scope the
        // checker is instantiated in: climb one instance per nesting level.
        let depth = self.dis_depth;
        let mut inst = self.cx.checker_inst;
        for _ in 1..depth {
            inst = inst.and_then(enclosing_instance);
        }
        let anchor = if depth == 0 { self.cur_assert } else { None };
        if depth > 0 && inst.is_none() {
            return self.b.uint(1, 0);
        }
        let text = crate::defdis::text_for(
            &trees,
            &mut self.cx.defdis_cache,
            |t| anchor.and_then(|s| s.syntax(t)),
            inst,
        );
        let names = crate::defdis::name_lookup(self);
        let d = text.and_then(|t| crate::defdis::parse(&t, &names));
        match d {
            Some(d) => {
                self.dis_depth += 1;
                let v = self.dis_value(&d);
                self.dis_depth -= 1;
                v
            }
            None => self.b.uint(1, 0),
        }
    }

    /// A procedural checker instantiation is reached: remember the time step, so the static
    /// assertions of the instance start their attempts in it (17.3).
    pub(crate) fn procedural_checker(&mut self, s: Statement<'d>) {
        for inst in s.procedural_checker_instances() {
            self.mark_reached(inst);
        }
    }

    /// Instances declared in block `blk` are reached when the block is entered.
    pub(crate) fn block_checkers(&mut self, blk: SSym<'d>) {
        for m in blk.members() {
            if m.kind() == YK::CheckerInstance {
                self.mark_reached(m);
            }
        }
    }

    fn mark_reached(&mut self, inst: SSym<'d>) {
        let Some(&v) = self.cx.info().checker_reach.get(&inst.id()) else {
            return;
        };
        let t64 = self.b.types().bits(64, false, false);
        let now = self.sys_emit(t64, SysFn::Time, vec![]);
        let one = self.b.uint(64, 1);
        let now = self.b.bin(BinOp::Add, now, one);
        self.b.write(Place::Var(v), now, WriteKind::Blocking);
    }

    /// 1 while the procedural instantiation behind the process being lowered was reached in this
    /// time step.
    pub(crate) fn checker_reached(&mut self, v: VarId) -> ValueId {
        let t64 = self.b.types().bits(64, false, false);
        let now = self.sys_emit(t64, SysFn::Time, vec![]);
        let one = self.b.uint(64, 1);
        let now = self.b.bin(BinOp::Add, now, one);
        let at = self.b.read(Place::Var(v), t64);
        self.b.bin(BinOp::Eq, at, now)
    }
}

/// The formals of checker instance `inst` in declaration order, paired with the index of their
/// connection (`checker_instance_connections`).
pub(crate) fn formals<'d>(inst: SSym<'d>) -> Vec<(usize, SSym<'d>)> {
    inst.members()
        .filter(|m| matches!(m.kind(), YK::AssertionPort | YK::FormalArgument))
        .enumerate()
        .collect()
}

/// The items one checker instance adds to its definition: the output assignments.
pub(crate) fn out_items<'d>(inst: SSym<'d>) -> Vec<Item<'d>> {
    let conns: Vec<_> = inst.checker_instance_connections().collect();
    formals(inst)
        .into_iter()
        .filter(|(i, f)| {
            f.kind() == YK::FormalArgument && conns.get(*i).is_some_and(|c| c.actual().is_some())
        })
        .map(|(i, f)| Item::CheckerOut(inst, i, f))
        .collect()
}

/// `actual = formal`, re-evaluated whenever the formal changes.
pub(crate) fn lower_checker_out<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    inst: SSym<'d>,
    conn: usize,
    formal: SSym<'d>,
) -> (ProcKind, Sensitivity, Body) {
    let mut lw = Lower::new(cx, BodyBuilder::new(types));
    let actual = inst
        .checker_instance_connections()
        .nth(conn)
        .and_then(|c| c.actual())
        .and_then(|n| n.as_expression());
    if let (Some(actual), Some(&fv)) = (actual, lw.cx.info().var_of.get(&formal.id())) {
        let lhs = lvalue_of(actual);
        let ty = lw.cx.info().var_ty[fv.index()];
        lw.expr4 = lw.cx.expr4_item();
        if let Some((p, pty)) = lw.place(lhs) {
            let v = lw.b.read(Place::Var(fv), ty);
            let v = lw.fit(v, pty);
            lw.b.write(p, v, WriteKind::Blocking);
        }
        lw.expr4 = false;
    }
    lw.b.ret(None);
    (ProcKind::ContAssign, Sensitivity::Implicit, lw.b.finish())
}

/// A checker free variable (`rand`, 17.7): `const` ones keep their initial value, the others are
/// re-randomised at every time step unless a checker procedure assigns them (17.7.2).
#[derive(Clone, Copy)]
pub(crate) struct FreeVar<'d> {
    pub konst: bool,
    pub sym: SSym<'d>,
}

impl<'d> Lower<'_, '_, 'd, '_> {
    /// An unconstrained random value of type `ty` (17.7.2: free variables start with one unless
    /// initialised in their declaration).
    pub(crate) fn random_bits(&mut self, ty: carc_ir::TypeId) -> Option<ValueId> {
        let w = self.b.types().bits_info(ty)?.width;
        let u32t = self.b.types().bits(32, false, false);
        let parts: Vec<ValueId> = (0..w.div_ceil(32))
            .map(|_| self.sys_emit(u32t, SysFn::Urandom, vec![]))
            .collect();
        let v = if parts.len() == 1 {
            parts[0]
        } else {
            self.b.concat(&parts)
        };
        Some(self.fit(v, ty))
    }
}

/// The body that initialises free variable `v` of type `ty` with a random value.
pub(crate) fn random_init<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    ty: carc_ir::TypeId,
) -> Option<Body> {
    let mut lw = Lower::new(cx, BodyBuilder::new(types));
    let v = lw.random_bits(ty)?;
    lw.b.ret(Some(v));
    Some(lw.b.finish())
}

/// Symbols assigned by a checker procedure (their free variables are inactive, 17.7.2).
fn assigned_symbols(items: &[Item<'_>]) -> std::collections::HashSet<sv_lang::SymbolId> {
    use sv_lang_kinds::ExpressionKind as EK;
    let mut out = std::collections::HashSet::new();
    for it in items {
        let Item::Proc(p) = it else { continue };
        let Some(body) = p.body() else { continue };
        let mut stack = vec![body.as_sem_node()];
        while let Some(n) = stack.pop() {
            if let Some(e) = n.as_expression()
                && e.kind() == EK::Assignment
                && let Some(&lhs) = e.operands().first()
            {
                let mut l = lhs;
                while let Some(b) = l.select_value() {
                    l = b;
                }
                if let Some(s) = l.referenced_symbol() {
                    out.insert(s.id());
                }
            }
            stack.extend(n.children());
        }
    }
    out
}

/// The boolean of every `assume property (@clk expr)` of the definition whose property is a plain
/// expression, with the checker procedure it sits in: the constraints on the free variables
/// (17.7.2, rejection-sampled by `free_var_process`).
fn assume_constraints<'d>(items: &[Item<'d>]) -> Vec<(SSym<'d>, sv_lang::Expression<'d>)> {
    use sv_lang_kinds::StatementKind as SK;
    let mut out = Vec::new();
    for it in items {
        let Item::Proc(p) = it else { continue };
        let Some(body) = p.body() else { continue };
        let mut stack = vec![body];
        while let Some(s) = stack.pop() {
            if s.kind() == SK::ConcurrentAssertion
                && s.assertion_kind() == Some(sv_lang::AssertionKind::Assume)
            {
                let mut node = s.as_sem_node().children().first().copied();
                while let Some(n) = node {
                    let Some(a) = n.as_assertion_expr() else {
                        break;
                    };
                    let kids = a.children();
                    match a.kind() {
                        sv_lang_kinds::AssertionExprKind::Clocking
                        | sv_lang_kinds::AssertionExprKind::DisableIff
                            if kids.len() == 2 =>
                        {
                            node = Some(kids[1]);
                        }
                        sv_lang_kinds::AssertionExprKind::Simple => {
                            if let Some(e) = kids.first().and_then(|k| k.as_expression())
                                && e.kind() != sv_lang_kinds::ExpressionKind::AssertionInstance
                            {
                                out.push((*p, e));
                            }
                            break;
                        }
                        _ => break,
                    }
                }
                continue;
            }
            stack.extend(
                s.as_sem_node()
                    .children()
                    .into_iter()
                    .filter_map(|c| c.as_statement()),
            );
        }
    }
    out
}

/// The process that gives every active, non-constant free variable a new random value before the
/// events of each time step (17.7.2: an implicit assume set clock event in every time step).
/// The first time step keeps the initial value of a variable that has one.
pub(crate) fn free_var_process<'d>(
    cx: &mut Cx<'_, 'd>,
    types: &mut TypeTable,
    out: &mut carc_ir::Definition,
) {
    if cx.info().free_vars.is_empty() {
        return;
    }
    let assigned = assigned_symbols(&cx.info().items);
    let mut vars: Vec<(VarId, carc_ir::TypeId, bool)> = cx
        .info()
        .free_vars
        .iter()
        .filter(|(_, f)| !f.konst && !assigned.contains(&f.sym.id()))
        .map(|(v, f)| {
            (
                *v,
                cx.info().var_ty[v.index()],
                f.sym.initializer().is_some(),
            )
        })
        .collect();
    if vars.is_empty() {
        return;
    }
    vars.sort_by_key(|(v, _, _)| v.index());
    let bit = types.bits(1, false, false);
    let u32t = types.bits(32, false, false);
    let started = cx.samp.alloc("__Vfree_started".to_string(), bit, None);
    let tries = cx.samp.alloc("__Vfree_tries".to_string(), u32t, None);
    let constraints = assume_constraints(&cx.info().items);
    let mut lw = Lower::new(cx, BodyBuilder::new(types));
    let st = lw.b.read(Place::Var(started), bit);
    let (run, done) = (lw.b.new_block(), lw.b.new_block());
    // Variables with an initial value keep it in the first time step only.
    lw.b.branch(st, run, done);
    lw.b.switch_to(run);
    // `v == constant` assumptions fix the variable; every other assumption is met by drawing again
    // (rejection sampling, 64 draws).
    let mut fixed: Vec<VarId> = Vec::new();
    let mut checks: Vec<(SSym<'d>, sv_lang::Expression<'d>)> = Vec::new();
    for (p, e) in &constraints {
        let sides = (e.kind() == sv_lang_kinds::ExpressionKind::BinaryOp
            && matches!(
                e.binary_op(),
                Some(sv_lang::BinaryOp::Equality | sv_lang::BinaryOp::CaseEquality)
            ))
        .then(|| (e.left(), e.right()))
        .and_then(|(l, r)| Some((l?, r?)));
        let hit = sides.and_then(|(l, r)| {
            let (var, k) = if r.constant_value().is_some() {
                (l, r)
            } else {
                (r, l)
            };
            let sym = var.referenced_symbol()?;
            let v = *lw.cx.info().var_of.get(&sym.id())?;
            (k.constant_value().is_some() && vars.iter().any(|(x, _, _)| *x == v)).then_some((v, k))
        });
        match hit {
            Some((v, k)) => {
                lw.cx.checker_inst = enclosing_instance(*p);
                let ty = lw.cx.info().var_ty[v.index()];
                let kv = lw.expr(k);
                let kv = lw.fit(kv, ty);
                lw.b.write(Place::Var(v), kv, WriteKind::Blocking);
                fixed.push(v);
            }
            None => checks.push((*p, *e)),
        }
    }
    let draw = |lw: &mut Lower<'_, '_, 'd, '_>| {
        for (v, ty, _) in &vars {
            if !fixed.contains(v)
                && let Some(r) = lw.random_bits(*ty)
            {
                lw.b.write(Place::Var(*v), r, WriteKind::Blocking);
            }
        }
    };
    draw(&mut lw);
    if !checks.is_empty() {
        let zero = lw.b.uint(32, 0);
        lw.b.write(Place::Var(tries), zero, WriteKind::Blocking);
        let (head, again, fin) = (lw.b.new_block(), lw.b.new_block(), lw.b.new_block());
        lw.b.jump(head);
        lw.b.switch_to(head);
        let mut ok = lw.b.uint(1, 1);
        for (p, e) in &checks {
            lw.cx.checker_inst = enclosing_instance(*p);
            let v = lw.expr(*e);
            let c = lw.cond_bit(v);
            ok = lw.b.bin(BinOp::LogAnd, ok, c);
        }
        lw.b.branch(ok, fin, again);
        lw.b.switch_to(again);
        let t = lw.b.read(Place::Var(tries), u32t);
        let one = lw.b.uint(32, 1);
        let t1 = lw.b.bin(BinOp::Add, t, one);
        lw.b.write(Place::Var(tries), t1, WriteKind::Blocking);
        let lim = lw.b.uint(32, 64);
        let more = lw.b.bin(BinOp::Lt, t1, lim);
        let redraw = lw.b.new_block();
        lw.b.branch(more, redraw, fin);
        lw.b.switch_to(redraw);
        draw(&mut lw);
        lw.b.jump(head);
        lw.b.switch_to(fin);
    }
    lw.b.jump(done);
    lw.b.switch_to(done);
    let one = lw.b.uint(1, 1);
    lw.b.write(Place::Var(started), one, WriteKind::Blocking);
    lw.b.ret(None);
    let body = out.bodies.push(lw.b.finish());
    out.procs.push(carc_ir::Process {
        kind: ProcKind::Preponed,
        sens: Sensitivity::None,
        body,
        loc: carc_ir::SrcLoc::NONE,
    });
}
