// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Concurrent assertions (`assert property`) over fixed-length sequences.
//!
//! A property `[disable iff (d)] ante |-> cons` (or `|=>`, or a bare sequence) whose sequences
//! are conjunctions of boolean terms joined by constant `##N` delays is checked by attempts: one
//! attempt starts at every clock tick, and an attempt that started `k` ticks ago evaluates, at
//! this tick, the terms at offset `k`. The set of live attempts is one flag per age (`p_k`);
//! every flag is updated in the one `always @(clock)` process that holds the assertion, with
//! the terms read through the preponed shadows (`$sampled`, IEEE 1800-2023 16.5.1).
//!
//! The action blocks run once per attempt that completes at a tick, in that process, reading
//! live values (the action block is not sampled). A failed attempt runs the fail action, a
//! matched one the pass action, and an attempt whose single-cycle antecedent does not match
//! passes vacuously, which is what Verilator's V3AssertNfa does too (`vacuous` pass in
//! `splitImplicationPassActions`). Ranges `##[m:n]`, repetition, `and`/`or`/`intersect`,
//! `until`, `first_match` and the other property operators are reported as unsupported.

use crate::expr::Lower;
use carc_ir::{BinOp, EventExpr, Place, TypeId, UnOp, ValueId, WriteKind};
use sv_lang::{Expression, SemNode, Statement, TimingControl};
use sv_lang_kinds::{AssertionExprKind as AK, SyntaxKind as SynK};

/// A fixed-length sequence: boolean terms at offsets from its start.
struct Seq<'d> {
    terms: Vec<(u32, Expression<'d>)>,
    /// Offset of the last tick of the sequence.
    len: u32,
}

/// The shape of a supported property.
struct Plan<'d> {
    clock: Option<TimingControl<'d>>,
    disable: Option<Expression<'d>>,
    ante: Option<Seq<'d>>,
    cons: Seq<'d>,
    /// `|->` (the consequent starts on the last tick of the antecedent).
    overlap: bool,
}

/// `BinaryAssertionOperator::OverlappedImplication` / `NonOverlappedImplication`.
const OP_OVERLAPPED: i32 = 11;
const OP_NON_OVERLAPPED: i32 = 12;

impl<'d> Lower<'_, '_, 'd, '_> {
    /// The leading clocking event of the concurrent assertion `s`, if it has one.
    pub(crate) fn assertion_clock(&mut self, s: Statement<'d>) -> Option<EventExpr> {
        let root = s.as_sem_node().children().first().copied()?;
        let a = root.as_assertion_expr()?;
        if a.kind() != AK::Clocking {
            return None;
        }
        let tc = a.children().first()?.as_timing_control()?;
        self.event_expr(tc, s.source_range())
    }

    fn syntax_children(&self, n: SemNode<'d>) -> Option<Vec<(SynK, Option<u32>)>> {
        let a = n.as_assertion_expr()?;
        for t in self.cx.design.syntax_trees() {
            let Some(node) = a.syntax(&t) else { continue };
            return Some(
                node.children()
                    .map(|c| {
                        let delay = (c.kind() == SynK::DelayedSequenceElement)
                            .then(|| {
                                let first = c.children().next()?;
                                (first.kind() == SynK::IntegerLiteralExpression)
                                    .then(|| first.text().trim().parse::<u32>().ok())
                                    .flatten()
                            })
                            .flatten();
                        (c.kind(), delay)
                    })
                    .collect(),
            );
        }
        None
    }

    fn seq(&mut self, n: SemNode<'d>, sp: sv_lang::SourceSpan) -> Option<Seq<'d>> {
        let a = n.as_assertion_expr()?;
        match a.kind() {
            AK::Simple => {
                let e = a.children().first()?.as_expression()?;
                Some(Seq {
                    terms: vec![(0, e)],
                    len: 0,
                })
            }
            AK::SequenceConcat => {
                let kids = a.children();
                let syn = self.syntax_children(n)?;
                if syn.len() != kids.len() {
                    self.unsup(sp, "sequence with a repetition or a nested delay form");
                    return None;
                }
                let mut terms = Vec::new();
                let mut end = 0;
                for (i, (kid, (kind, delay))) in kids.iter().zip(syn).enumerate() {
                    let sub = self.seq(*kid, sp)?;
                    let start = match (i, kind == SynK::DelayedSequenceElement, delay) {
                        (0, false, _) => 0,
                        (0, true, Some(d)) => d,
                        (_, true, Some(d)) => end + d,
                        _ => {
                            self.unsup(sp, "sequence delay that is not a constant `##N`");
                            return None;
                        }
                    };
                    terms.extend(sub.terms.iter().map(|&(o, e)| (o + start, e)));
                    end = start + sub.len;
                }
                Some(Seq { terms, len: end })
            }
            k => {
                self.unsup(sp, &format!("{k:?} sequence expression"));
                None
            }
        }
    }

    fn plan(&mut self, s: Statement<'d>) -> Option<Plan<'d>> {
        let sp = s.source_range();
        let mut node = *s.as_sem_node().children().first()?;
        let mut plan = Plan {
            clock: None,
            disable: None,
            ante: None,
            cons: Seq {
                terms: Vec::new(),
                len: 0,
            },
            overlap: true,
        };
        loop {
            let a = node.as_assertion_expr()?;
            let kids = a.children();
            match a.kind() {
                AK::Clocking if plan.clock.is_none() && kids.len() == 2 => {
                    plan.clock = kids[0].as_timing_control();
                    node = kids[1];
                }
                AK::DisableIff if plan.disable.is_none() && kids.len() == 2 => {
                    plan.disable = kids[0].as_expression();
                    node = kids[1];
                }
                AK::Binary
                    if matches!(a.op(), Some(OP_OVERLAPPED | OP_NON_OVERLAPPED))
                        && kids.len() == 2 =>
                {
                    plan.overlap = a.op() == Some(OP_OVERLAPPED);
                    plan.ante = Some(self.seq(kids[0], sp)?);
                    plan.cons = self.seq(kids[1], sp)?;
                    return Some(plan);
                }
                AK::Simple | AK::SequenceConcat => {
                    plan.cons = self.seq(node, sp)?;
                    return Some(plan);
                }
                k => {
                    self.unsup(sp, &format!("{k:?} property expression"));
                    return None;
                }
            }
        }
    }

    fn sampled_bit(&mut self, e: Expression<'d>) -> ValueId {
        let old = std::mem::replace(&mut self.sampled, true);
        let v = self.expr(e);
        self.sampled = old;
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

    /// The conjunction of `terms` (already lowered bits), or `None` when there are none.
    fn all_of(&mut self, terms: &[ValueId]) -> Option<ValueId> {
        let mut it = terms.iter().copied();
        let first = it.next()?;
        Some(it.fold(first, |acc, t| self.b.bin(BinOp::LogAnd, acc, t)))
    }

    /// Lower one `assert property` at a clock tick (the enclosing process is `always @(clock)`).
    pub(crate) fn concurrent_assert(&mut self, s: Statement<'d>) {
        use carc_ir::Severity;
        let sp = s.source_range();
        let kind = s.assertion_kind();
        if kind != Some(sv_lang::AssertionKind::Assert) {
            if matches!(
                kind,
                Some(sv_lang::AssertionKind::CoverProperty | sv_lang::AssertionKind::CoverSequence)
            ) {
                // Like the immediate `cover`: nothing without a coverage database.
                return;
            }
            self.unsup(sp, &format!("concurrent {kind:?}"));
            return;
        }
        if !self.cx.samp.enabled || self.clock.is_none() {
            self.unsup(
                sp,
                "concurrent assertion outside a module-level `assert property`",
            );
            return;
        }
        let Some(plan) = self.plan(s) else { return };
        let action = |a: Option<Statement<'d>>| {
            a.filter(|a| a.kind() != sv_lang_kinds::StatementKind::Empty)
        };
        let (pass, fail) = (
            action(s.assertion_if_true()),
            action(s.assertion_if_false()),
        );
        let bt: TypeId = self.b.types().bits(1, false, false);

        // Ages: the antecedent ends at `a_end`, the consequent starts at `start` and ends at `end`.
        let a_end = plan.ante.as_ref().map(|a| a.len);
        let start = match (&a_end, plan.overlap) {
            (Some(a), true) => *a,
            (Some(a), false) => *a + 1,
            (None, _) => 0,
        };
        let end = start + plan.cons.len;
        let n = self.cx.samp.pasts.len() + self.cx.samp.vars.len();
        let pend: Vec<carc_ir::VarId> = (1..=end)
            .map(|k| self.cx.samp.alloc(format!("__Vassert{n}_{k}"), bt, None))
            .collect();
        let zero = self.b.uint(1, 0);

        // Every term, once, as a sampled bit.
        let ante_terms: Vec<(u32, ValueId)> = plan
            .ante
            .iter()
            .flat_map(|a| a.terms.iter().copied())
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(o, e)| (o, self.sampled_bit(e)))
            .collect();
        let cons_terms: Vec<(u32, ValueId)> = plan
            .cons
            .terms
            .iter()
            .copied()
            .map(|(o, e)| (o + start, self.sampled_bit(e)))
            .collect();
        let dis = plan.disable.map(|d| self.sampled_bit(d));
        // Assertion control (V3AssertNfa): `$assertkill` drops every live attempt at the next
        // tick (the kill counter moved since this assertion last acknowledged it), new attempts
        // start only while the assertion is on, and the actions run only while it is on.
        use crate::assertctl::{ASSERT, CONCURRENT};
        use carc_ir::AssertQuery;
        let u32t: TypeId = self.b.types().bits(32, false, false);
        let kill_ack = self.cx.samp.alloc(format!("__Vassert{n}_kill"), u32t, None);
        let kill_now = self.assert_ctl_get(AssertQuery::Kill, CONCURRENT, ASSERT);
        let kill_seen = self.b.read(Place::Var(kill_ack), u32t);
        let killed = self.b.bin(BinOp::Ne, kill_now, kill_seen);
        self.b
            .write(Place::Var(kill_ack), kill_now, WriteKind::Blocking);
        let dis = Some(match dis {
            Some(d) => self.b.bin(BinOp::LogOr, d, killed),
            None => killed,
        });
        let start_on = self.assert_ctl_get(AssertQuery::On, CONCURRENT, ASSERT);

        let (off, on, join) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        match dis {
            Some(d) => self.b.branch(d, off, on),
            None => self.b.jump(on),
        }
        // Disabled: every live attempt is dropped without an action.
        self.b.switch_to(off);
        for &p in &pend {
            self.b.write(Place::Var(p), zero, WriteKind::Blocking);
        }
        self.b.jump(join);
        self.b.switch_to(on);
        // Per tick: `bads` are the attempts that fail, `matched` the attempt that completes.
        let mut bads: Vec<ValueId> = Vec::new();
        let mut matched = None;
        let mut vacuous = None;
        for k in (0..=end).rev() {
            let alive = if k == 0 {
                start_on
            } else {
                self.b.read(Place::Var(pend[k as usize - 1]), bt)
            };
            let at = |ts: &[(u32, ValueId)]| -> Vec<ValueId> {
                ts.iter().filter(|t| t.0 == k).map(|t| t.1).collect()
            };
            let ta = self.all_of(&at(&ante_terms));
            // `c`: the attempt is alive and its antecedent terms at this age hold.
            let c = match ta {
                Some(t) if a_end.is_some_and(|e| k <= e) => self.b.bin(BinOp::LogAnd, alive, t),
                _ => alive,
            };
            if a_end == Some(0)
                && k == 0
                && let Some(t) = ta
            {
                vacuous = Some(self.b.un(UnOp::LogNot, t));
            }
            let mut cont = c;
            if k >= start {
                let tc = self.all_of(&at(&cons_terms));
                cont = match tc {
                    Some(t) => self.b.bin(BinOp::LogAnd, c, t),
                    None => c,
                };
                if let Some(t) = tc {
                    let nt = self.b.un(UnOp::LogNot, t);
                    bads.push(self.b.bin(BinOp::LogAnd, c, nt));
                }
                if k == end {
                    matched = Some(cont);
                }
            }
            if k < end {
                self.b
                    .write(Place::Var(pend[k as usize]), cont, WriteKind::Blocking);
            }
        }
        // The actions, as V3AssertNfa places them: the assertion is `if (!reject) pass else
        // fail`, once per tick. A tick with a failed attempt runs no pass action (not even a
        // vacuous one); a pass action runs gated on the match, except behind a multi-cycle
        // antecedent where it runs on every tick without a failure.
        let implication = plan.ante.is_some();
        let reject = bads
            .iter()
            .copied()
            .reduce(|a, b| self.b.bin(BinOp::LogOr, a, b));
        let matched = matched.unwrap_or(zero);
        let (rj, ok, done) = (self.b.new_block(), self.b.new_block(), self.b.new_block());
        let act = self.b.new_block();
        let on_now = self.assert_ctl_get(AssertQuery::On, CONCURRENT, ASSERT);
        self.b.branch(on_now, act, done);
        self.b.switch_to(act);
        let pass_on = self.assert_ctl_get(AssertQuery::PassOnNonvacuous, CONCURRENT, ASSERT);
        let vac_on = self.assert_ctl_get(AssertQuery::PassOnVacuous, CONCURRENT, ASSERT);
        let fail_on = self.assert_ctl_get(AssertQuery::FailOn, CONCURRENT, ASSERT);
        let matched_ok = self.b.bin(BinOp::LogAnd, matched, pass_on);
        let matched = matched_ok;
        match reject {
            Some(r) => self.b.branch(r, rj, ok),
            None => self.b.jump(ok),
        }
        self.b.switch_to(rj);
        if !implication && let Some(p) = pass {
            // The fail handler is prefixed with the pass action when both happen at once.
            self.when(matched, |lw| lw.stmt(p));
        }
        let fail_action = |lw: &mut Self| match (pass, fail) {
            (_, Some(f)) => lw.stmt(f),
            (None, None) => {
                lw.fire_message(sp, Severity::Error, "'assert' failed.", Vec::new());
            }
            _ => {}
        };
        if implication || fail.is_none() {
            self.when(fail_on, |lw| fail_action(lw));
        } else {
            // One fail action per failed attempt (IEEE 1800-2023 16.12).
            for &bad in &bads {
                let b = self.b.bin(BinOp::LogAnd, bad, fail_on);
                self.when(b, |lw| fail_action(lw));
            }
        }
        self.b.jump(done);
        self.b.switch_to(ok);
        if let Some(p) = pass {
            match (implication, vacuous) {
                (true, Some(v)) => {
                    let v = self.b.bin(BinOp::LogAnd, v, vac_on);
                    self.when(v, |lw| lw.stmt(p));
                    self.when(matched, |lw| lw.stmt(p));
                }
                (true, None) => self.when(pass_on, |lw| lw.stmt(p)),
                (false, _) => self.when(matched, |lw| lw.stmt(p)),
            }
        }
        self.b.jump(done);
        self.b.switch_to(done);
        self.b.jump(join);
        self.b.switch_to(join);
    }
}
