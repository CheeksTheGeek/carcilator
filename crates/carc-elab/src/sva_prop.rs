// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Property evaluation on top of the sequence matcher (`sva.rs`).
//!
//! A property is evaluated for the attempts that start at this tick (`start`). Its outcome at a
//! tick is merged over attempts, as Verilator's is: `matched` is "some attempt succeeds now",
//! `bads` are the attempts that fail now (one bit per age while the attempt length is bounded),
//! and `vacuous` is "an implication's single-cycle antecedent did not match".

use crate::sva::{CNT_W, Eng, MAX_LATENCY, latency};
use crate::sva_ast::{Bound, Prop, RepKind, Seq, UntilKind};
use carc_ir::{BinOp, UnOp, ValueId};
use sv_lang::SymbolId;

/// Per-attempt reporting detail (IEEE 1800-2023 16.14: every attempt is evaluated and reported
/// separately, also when several complete at the same tick).
#[derive(Clone, Default)]
pub(crate) struct Extra {
    /// Every entry of `bads` is one distinct attempt (a bit per attempt age), so each one runs the
    /// fail action even for an implication.
    pub attempt_bads: bool,
    /// The number of attempts that fail at this tick (a 32-bit count), when `bads` has one entry
    /// that stands for several attempts at once.
    pub bad_n: Option<ValueId>,
    /// The number of attempt matches at this tick (a count), for an unbounded sequence.
    pub matched_n: Option<ValueId>,
    /// One count (`CNT_W` bits) per entry of `bads`: the number of attempts that entry stands for. A
    /// clock hand-off that carries several attempts (16.13) starts them at the same tick of the next
    /// clock; each is evaluated and reported on its own (16.14).
    pub bad_mult: Option<Vec<ValueId>>,
    /// The number of attempt passes at this tick (`CNT_W` bits), when hand-offs carry several attempts.
    pub pass_n: Option<ValueId>,
}

pub(crate) struct Outcome {
    /// Some attempt completes successfully at this tick (a non-vacuous pass).
    pub matched: ValueId,
    /// Attempts that fail at this tick.
    pub bads: Vec<ValueId>,
    /// Attempts that pass vacuously at this tick.
    pub vacuous: Option<ValueId>,
    /// The property is an implication (Verilator reports its failures once per tick).
    pub implication: bool,
    /// Bit `k`: the attempt `k` ticks old passes now (one pass action per attempt).
    pub matched_vec: Option<(ValueId, u32)>,
    /// Bit `k`: the attempt `k` ticks old fails now, when there are too many to unroll.
    pub fail_vec: Option<(ValueId, u32)>,
    /// A negation replays its fail handler once per failing attempt of its operand (V3AssertNfa
    /// `attachActionHandlers`): the one-bit failure conditions of those attempts.
    pub replay: Option<Vec<ValueId>>,
    pub extra: Extra,
}

/// Does the property change the clock anywhere inside?
fn has_stage(p: &Prop<'_>) -> bool {
    match p {
        Prop::Seq(_) | Prop::Strength(_) | Prop::Strong(_) => false,
        Prop::Clocked(..) | Prop::McSeq { .. } => true,
        Prop::Not(a) => has_stage(a),
        Prop::And(a, b) | Prop::Or(a, b) | Prop::Iff(a, b) | Prop::Implies(a, b) => {
            has_stage(a) || has_stage(b)
        }
        Prop::Impl { cons, .. } => has_stage(cons),
        Prop::If { then, els, .. } => has_stage(then) || els.as_ref().is_some_and(|e| has_stage(e)),
        Prop::Case { items, default, .. } => {
            items.iter().any(|(_, b)| has_stage(b))
                || default.as_ref().is_some_and(|d| has_stage(d))
        }
        Prop::Temporal { p, .. } | Prop::Abort { p, .. } => has_stage(p),
        Prop::Until { l, r, .. } => has_stage(l) || has_stage(r),
    }
}

/// Does the sequence contain a delay or repetition range (a variable-length element)?
fn has_range(s: &Seq<'_>) -> bool {
    match s {
        Seq::Bool(_) => false,
        Seq::Cat { lhs, min, max, rhs } => {
            *max != Some(*min) || lhs.as_ref().is_some_and(|l| has_range(l)) || has_range(rhs)
        }
        Seq::Rep { s, kind, min, max } => {
            *kind != RepKind::Consec || *max != Some(*min) || has_range(s)
        }
        Seq::And(a, b) | Seq::Or(a, b) | Seq::Intersect(a, b) | Seq::Within(a, b) => {
            has_range(a) || has_range(b)
        }
        Seq::Throughout(_, s) | Seq::FirstMatch(s) | Seq::Match(s, _) | Seq::Clocked(_, s) => {
            has_range(s)
        }
    }
}

/// The vector width for a sequence of this latency: `L + 1`, or 1 (merged) when unbounded.
pub(crate) fn width_of(l: Bound) -> Option<u32> {
    match l {
        None => Some(1),
        Some(l) if l <= MAX_LATENCY => Some(l + 1),
        Some(_) => None,
    }
}

impl<'x, 'a, 'b, 'd, 't> Eng<'x, 'a, 'b, 'd, 't> {
    /// One bit per attempt age of `v` (at most 32 of them, else the single `any`).
    fn age_bits(&mut self, v: ValueId, w: u32) -> Vec<ValueId> {
        if w == 1 {
            return vec![v];
        }
        if w > 32 {
            return vec![self.any(v)];
        }
        (0..w)
            .map(|k| {
                let lsb = self.lw.b.uint(32, u64::from(k));
                self.lw.b.extract(v, lsb, 1)
            })
            .collect()
    }

    /// A stage of a multiclocked assertion: property `q` on clock `c`, started by the hand-off
    /// `h` from the stage being built. See `docs/sva-multiclock.md`.
    pub(crate) fn stage(
        &mut self,
        c: usize,
        q: &Prop<'d>,
        h: ValueId,
        hn: Option<ValueId>,
        carry: Vec<(SymbolId, ValueId, carc_ir::TypeId)>,
        strict: bool,
    ) -> Option<Outcome> {
        let (Some(&t), Some(clk)) = (self.ticks.get(c), self.clocks.get(c).cloned()) else {
            self.fail("clock change outside a plain module-level concurrent assertion");
            return None;
        };
        // The hand-off is a match of the upstream stage at its own tick; `hn` counts the attempts
        // it carries (each is evaluated on its own, 16.14).
        let (h, hn) = match self.cur_tick {
            Some(u) => {
                let m = self.lw.b.replicate(u, CNT_W);
                let hn = hn.map(|n| self.lw.b.bin(BinOp::And, n, m));
                (self.lw.b.bin(BinOp::LogAnd, h, u), hn)
            }
            None => (h, hn),
        };
        let hn = hn.unwrap_or_else(|| self.lw.b.zext(h, CNT_W));
        self.nstages += 1;
        let (pv, pr) = self.state_var("hand", CNT_W);
        let held = self.lw.b.bin(BinOp::Add, pr, hn);
        let zero = self.lw.b.uint(CNT_W, 0);
        let (avail, next) = if strict {
            (pr, self.lw.b.mux(t, hn, held))
        } else {
            (held, self.lw.b.mux(t, zero, held))
        };
        // The synchroniser advances at every activation: it is not gated by the upstream tick.
        self.gated_idx.insert(self.writes.len());
        self.writes.push((pv, next));
        let any_avail = self.lw.b.un(UnOp::RedOr, avail);
        let start = self.lw.b.bin(BinOp::LogAnd, any_avail, t);
        let n_now = self.lw.b.mux(t, avail, zero);
        // Local variables assigned upstream travel with the hand-off (16.13.7): a register holds the
        // value the latest hand-off carried, and the stage starts from it. Attempts that hand off
        // within one window of this clock share it, so differing values are reported at run time.
        let pending = self.lw.b.un(UnOp::RedOr, pr);
        let mut bound = Vec::new();
        for (id, val, ty) in carry {
            let Some((cv, cr)) = self.state_var_ty("lcap", ty) else {
                self.fail("sequence local variable of this type across a clock change");
                return None;
            };
            let nxt = self.lw.b.mux(h, val, cr);
            self.gated_idx.insert(self.writes.len());
            self.writes.push((cv, nxt));
            let start_val = if strict { cr } else { nxt };
            let differs = {
                let e = self.lw.b.bin(BinOp::Eq, val, cr);
                self.lw.b.un(UnOp::LogNot, e)
            };
            let merged = self.lw.b.bin(BinOp::LogAnd, pending, h);
            let mut warn = self.lw.b.bin(BinOp::LogAnd, merged, differs);
            if strict {
                let nt = self.lw.b.un(UnOp::LogNot, t);
                warn = self.lw.b.bin(BinOp::LogAnd, warn, nt);
            }
            self.mc_warn.push(warn);
            bound.push((id, start_val, ty));
        }
        let saved_clock = self.lw.clock.replace(clk);
        let saved_base = self.age_base.replace(0);
        let saved_locals = std::mem::take(&mut self.locals);
        for (id, now, ty) in bound {
            self.bind_carried(id, now, ty);
        }
        let saved_tick = self.cur_tick.replace(t);
        let saved_mult = self.cur_mult.replace(n_now);
        let o = self.gated(t, |e| e.prop_out(q, start));
        self.cur_mult = saved_mult;
        self.locals = saved_locals;
        self.cur_tick = saved_tick;
        self.age_base = saved_base;
        self.lw.clock = saved_clock;
        o
    }

    /// Build a stage under the tick bit `g`: its state advances, and its outcome counts, only at
    /// ticks of its own clock.
    pub(crate) fn gated(
        &mut self,
        g: ValueId,
        f: impl FnOnce(&mut Self) -> Option<Outcome>,
    ) -> Option<Outcome> {
        let w0 = self.writes.len();
        let n0 = self.nstages;
        let mut o = f(self)?;
        for i in w0..self.writes.len() {
            if self.gated_idx.contains(&i) {
                continue;
            }
            let (v, new) = self.writes[i];
            let Some(&(_, w)) = self.state.iter().find(|(sv, _)| *sv == v) else {
                self.fail("state of a multiclocked stage");
                return None;
            };
            let ty = self.vty(w);
            let old = self.lw.b.read(carc_ir::Place::Var(v), ty);
            self.writes[i].1 = self.lw.b.mux(g, new, old);
            self.gated_idx.insert(i);
        }
        // An outcome that composes the outcomes of later stages was gated piece by piece where
        // its parts were made (`seq_out`, the implication's vacuity).
        if self.nstages == n0 {
            self.gate_outcome(&mut o, g);
        }
        Some(o)
    }

    fn gate_outcome(&mut self, o: &mut Outcome, g: ValueId) {
        o.matched = self.lw.b.bin(BinOp::LogAnd, o.matched, g);
        for b in o.bads.iter_mut() {
            *b = self.lw.b.bin(BinOp::LogAnd, *b, g);
        }
        if let Some(v) = o.vacuous {
            o.vacuous = Some(self.lw.b.bin(BinOp::LogAnd, v, g));
        }
        if let Some((v, w)) = o.matched_vec {
            let m = self.mask(g, w);
            o.matched_vec = Some((self.lw.b.bin(BinOp::And, v, m), w));
        }
        if let Some((v, w)) = o.fail_vec {
            let m = self.mask(g, w);
            o.fail_vec = Some((self.lw.b.bin(BinOp::And, v, m), w));
        }
        if let Some(r) = o.replay.take() {
            o.replay = Some(
                r.into_iter()
                    .map(|x| self.lw.b.bin(BinOp::LogAnd, x, g))
                    .collect(),
            );
        }
        for n in [
            &mut o.extra.bad_n,
            &mut o.extra.matched_n,
            &mut o.extra.pass_n,
        ] {
            if let Some(v) = *n {
                let m = self.lw.b.replicate(g, CNT_W);
                *n = Some(self.lw.b.bin(BinOp::And, v, m));
            }
        }
    }

    /// A sequence used as a property: its matches, and the attempts that fail.
    pub(crate) fn seq_out(&mut self, s: &Seq<'d>, start: ValueId) -> Option<Outcome> {
        let mut o = self.seq_out_raw(s, start)?;
        if let Some(n) = self.cur_mult
            && self.lw.cx.lrm_assertions()
        {
            self.scale_mult(s, &mut o, n);
        }
        // In a multiclocked assertion the matches of the threads in flight count only at ticks
        // of the clock of the stage the sequence belongs to.
        if let Some(t) = self.cur_tick {
            self.gate_outcome(&mut o, t);
        }
        Some(o)
    }

    /// The attempts of a bounded sequence that start at one tick of a stage all carry the hand-off
    /// count `n`: a shift register of counts follows the age vectors, so every failing or passing
    /// age reports once per attempt it stands for (16.14). Merged (unbounded) sequences keep one
    /// report per tick.
    fn scale_mult(&mut self, s: &Seq<'d>, o: &mut Outcome, n: ValueId) {
        let s = crate::sva_ast::unwrap_first(s);
        let Some(w) = width_of(latency(s)) else {
            return;
        };
        if latency(s).is_none() || w > 16 || o.bads.len() != w as usize {
            return;
        }
        let lanes: Vec<ValueId> = if w == 1 {
            vec![n]
        } else {
            let tw = w * CNT_W;
            let (cv, cr) = self.state_var("mult", tw);
            let sh = self.lw.b.uint(32, u64::from(CNT_W));
            let shifted = self.lw.b.bin(BinOp::Shl, cr, sh);
            let nz = self.lw.b.zext(n, tw);
            let cur = self.lw.b.bin(BinOp::Or, shifted, nz);
            self.writes.push((cv, cur));
            (0..w)
                .map(|k| {
                    let lsb = self.lw.b.uint(32, u64::from(k * CNT_W));
                    self.lw.b.extract(cur, lsb, CNT_W)
                })
                .collect()
        };
        let zero = self.lw.b.uint(CNT_W, 0);
        let mut total = zero;
        match o.matched_vec {
            Some((v, vw)) if vw == w => {
                for (k, &lane) in lanes.iter().enumerate() {
                    let lsb = self.lw.b.uint(32, k as u64);
                    let bit = self.lw.b.extract(v, lsb, 1);
                    let c = self.lw.b.mux(bit, lane, zero);
                    total = self.lw.b.bin(BinOp::Add, total, c);
                }
            }
            None if w == 1 => total = self.lw.b.mux(o.matched, lanes[0], zero),
            _ => return,
        }
        o.extra.bad_mult = Some(lanes);
        o.extra.pass_n = Some(total);
    }

    /// The number of attempt matches in the age vector `v` of width `w`.
    fn popcount(&mut self, v: ValueId, w: u32) -> ValueId {
        if w == 1 {
            return self.lw.b.zext(v, CNT_W);
        }
        if w > 32 {
            let a = self.any(v);
            return self.lw.b.zext(a, CNT_W);
        }
        let mut total = self.lw.b.uint(CNT_W, 0);
        for k in 0..w {
            let lsb = self.lw.b.uint(32, u64::from(k));
            let bit = self.lw.b.extract(v, lsb, 1);
            let bz = self.lw.b.zext(bit, CNT_W);
            total = self.lw.b.bin(BinOp::Add, total, bz);
        }
        total
    }

    fn seq_out_raw(&mut self, s: &Seq<'d>, start: ValueId) -> Option<Outcome> {
        let s = crate::sva_ast::unwrap_first(s);
        let eos_ages = self.eos_ages.take();
        let Some(w) = width_of(latency(s)) else {
            self.fail("sequence longer than the supported attempt window");
            return None;
        };
        let seed = self.lift(start, w);
        let kill = !self.all_matches;
        self.count_req = self.all_matches && latency(s).is_none() && self.lw.cx.lrm_assertions();
        self.cnt = false;
        self.range_entries.clear();
        self.guard_kills.clear();
        let o = self.matcher_top(s, w, seed, kill)?;
        let cnt = std::mem::take(&mut self.cnt);
        let entries = std::mem::take(&mut self.range_entries);
        let kills = std::mem::take(&mut self.guard_kills);
        let matched = self.any(o.m);
        if std::mem::take(&mut self.strong_open) {
            // `strong(s)`: an attempt that still has a thread after the last tick never
            // matches, so it fails when the simulation ends.
            let open = self.any(o.cont);
            self.eos.push((open, false));
            self.eos_action = true;
        }
        if let Some((lo, hi)) = eos_ages
            && w > 1
        {
            // Attempts inside the window that have not finished.
            let mk = self.age_mask_pub(w, lo, Some(hi));
            let open = self.lw.b.bin(BinOp::And, o.cont, mk);
            let pending = self.any(open);
            self.eos.push((pending, true));
            self.eos_action = true;
        }
        let mut fail_vec = None;
        let bads = if latency(s).is_none() {
            // The attempts are merged: the sequence fails when no thread is left (the
            // first element of `b[+]` is false, a guard killed the last thread).
            let nm = self.lw.b.un(UnOp::Not, o.m);
            let nc = self.lw.b.un(UnOp::Not, o.cont);
            let t = self.lw.b.bin(BinOp::And, o.alive, nm);
            let fail = self.lw.b.bin(BinOp::And, t, nc);
            self.age_bits(fail, w)
        } else if w > 1 && has_range(s) {
            // Verilator rejects an attempt over a delay or repetition range only when its
            // last endpoint has passed (V3AssertNfa keeps it in a ring until then), so an
            // attempt stays pending until a match clears it or it reaches its last age.
            // An attempt that has entered a range stays pending until a match clears
            // it or it reaches its last age; one whose threads all died before any range
            // fails at once, like a sequence without ranges.
            let (pv, pr) = self.state_var("pend", w);
            let (ev, er) = self.state_var("ent", w);
            let ent_now = {
                let zero = self.zero(w);
                entries
                    .iter()
                    .fold(zero, |a, &b| self.lw.b.bin(BinOp::Or, a, b))
            };
            let entered = self.lw.b.bin(BinOp::Or, er, ent_now);
            let one32 = self.lw.b.uint(32, 1);
            let next_ent = self.lw.b.bin(BinOp::Shl, entered, one32);
            self.writes.push((ev, next_ent));
            let now = self.lw.b.bin(BinOp::Or, pr, ent_now);
            let nm = self.lw.b.un(UnOp::Not, o.m);
            let unmatched = self.lw.b.bin(BinOp::And, now, nm);
            // A `throughout` guard that fails kills the threads of an attempt in flight:
            // it fails then, not at its last endpoint.
            let guard_killed = {
                let zero = self.zero(w);
                let k = kills
                    .iter()
                    .fold(zero, |a, &b| self.lw.b.bin(BinOp::Or, a, b));
                self.lw.b.bin(BinOp::And, unmatched, k)
            };
            let survivors = {
                let nk = self.lw.b.un(UnOp::Not, guard_killed);
                self.lw.b.bin(BinOp::And, unmatched, nk)
            };
            let top = self.lw.b.uint(32, u64::from(w - 1));
            let one = self.lw.b.uint(w, 1);
            let last = self.lw.b.bin(BinOp::Shl, one, top);
            let at_last = self.lw.b.bin(BinOp::And, unmatched, last);
            let pend_fail = self.lw.b.bin(BinOp::Or, at_last, guard_killed);
            let nc = self.lw.b.un(UnOp::Not, o.cont);
            let ne = self.lw.b.un(UnOp::Not, entered);
            let dead = self.lw.b.bin(BinOp::And, o.alive, nm);
            let dead = self.lw.b.bin(BinOp::And, dead, nc);
            let early = self.lw.b.bin(BinOp::And, dead, ne);
            let fail = self.lw.b.bin(BinOp::Or, pend_fail, early);
            let one32 = self.lw.b.uint(32, 1);
            let nxt = self.lw.b.bin(BinOp::Shl, survivors, one32);
            self.writes.push((pv, nxt));
            if w > 32 {
                fail_vec = Some((fail, w));
            }
            self.age_bits(fail, w)
        } else {
            let nm = self.lw.b.un(UnOp::Not, o.m);
            let nc = self.lw.b.un(UnOp::Not, o.cont);
            let t = self.lw.b.bin(BinOp::And, o.alive, nm);
            let fail = self.lw.b.bin(BinOp::And, t, nc);
            if w > 32 {
                fail_vec = Some((fail, w));
            }
            self.age_bits(fail, w)
        };
        Some(Outcome {
            matched,
            bads,
            vacuous: None,
            implication: false,
            matched_vec: (w > 1 && !cnt).then_some((o.m, w)),
            fail_vec,
            extra: Extra {
                attempt_bads: true,
                bad_n: None,
                matched_n: cnt.then_some(o.m),
                bad_mult: None,
                pass_n: None,
            },
            replay: None,
        })
    }

    pub(crate) fn prop_out(&mut self, p: &Prop<'d>, start: ValueId) -> Option<Outcome> {
        // The operators below combine the outcomes of their operands at one tick; operands on
        // different clocks complete at different ticks (16.13.2), which needs per-attempt
        // synchronisation that is not built: reported, never silently wrong.
        if !self.ticks.is_empty()
            && !matches!(
                p,
                Prop::Seq(_)
                    | Prop::Strength(_)
                    | Prop::Strong(_)
                    | Prop::Clocked(..)
                    | Prop::McSeq { .. }
                    | Prop::Impl { .. }
                    | Prop::If { .. }
                    | Prop::Case { .. }
            )
            && has_stage(p)
        {
            self.fail(
                "a property operator over operands on different clocks (IEEE 1800-2023 16.13.2)",
            );
            return None;
        }
        match p {
            Prop::Seq(s) | Prop::Strength(s) => self.seq_out(s, start),
            Prop::Strong(s) => {
                self.strong_open = true;
                self.seq_out(s, start)
            }
            Prop::Clocked(c, q) => {
                let n = self.cur_mult;
                let carry = self.carry_locals();
                self.stage(*c, q, start, n, carry, false)
            }
            Prop::McSeq {
                head,
                overlap,
                clock,
                tail,
            } => {
                // Multiclocked sequence as a property (16.13.1): the head runs on the current
                // clock; each match of it is handed to the next stage.
                let oh = self.seq_out(head, start)?;
                let hn = if self.lw.cx.lrm_assertions() {
                    match (oh.extra.pass_n, oh.matched_vec) {
                        (Some(n), _) => Some(n),
                        (None, Some((v, w))) => Some(self.popcount(v, w)),
                        (None, None) => None,
                    }
                } else {
                    None
                };
                let carry = self.carry_locals();
                let ot = self.stage(*clock, tail, oh.matched, hn, carry, !*overlap)?;
                let bad_mult = if oh.extra.bad_mult.is_some() || ot.extra.bad_mult.is_some() {
                    let one = self.lw.b.uint(CNT_W, 1);
                    let mut v = oh
                        .extra
                        .bad_mult
                        .clone()
                        .unwrap_or_else(|| vec![one; oh.bads.len()]);
                    v.extend(
                        ot.extra
                            .bad_mult
                            .clone()
                            .unwrap_or_else(|| vec![one; ot.bads.len()]),
                    );
                    Some(v)
                } else {
                    None
                };
                let mut bads = oh.bads;
                bads.extend(ot.bads);
                Some(Outcome {
                    matched: ot.matched,
                    bads,
                    vacuous: None,
                    implication: false,
                    matched_vec: None,
                    fail_vec: None,
                    replay: None,
                    extra: Extra {
                        attempt_bads: true,
                        bad_n: None,
                        matched_n: ot.extra.pass_n.or(ot.extra.matched_n),
                        bad_mult,
                        pass_n: ot.extra.pass_n,
                    },
                })
            }
            Prop::Impl {
                ante,
                cons,
                overlap,
                followed: false,
            } if matches!(**cons, Prop::Clocked(..)) => {
                // `ante |-> @(c) q` / `ante |=> @(c) q`: the consequent starts at the nearest
                // tick of `c` at (`|->`) or strictly after (`|=>`) the end of the antecedent.
                let Prop::Clocked(c, q) = &**cons else {
                    return None;
                };
                let Some(wa) = width_of(latency(ante)) else {
                    self.fail("antecedent longer than the supported attempt window");
                    return None;
                };
                let seed = self.lift(start, wa);
                let oa = self.matcher_top(ante, wa, seed, false)?;
                let any_a = self.any(oa.m);
                let hn = self.lw.cx.lrm_assertions().then(|| self.popcount(oa.m, wa));
                let carry = self.carry_locals();
                let inner = self.stage(*c, q, any_a, hn, carry, !*overlap)?;
                let vacuous = (wa == 1).then(|| {
                    let nv = self.lw.b.un(UnOp::LogNot, any_a);
                    // no attempt started at this tick (an armed procedural assertion between
                    // its attempts, a disabled assertion): nothing passes vacuously (16.14.6)
                    let nv = self.lw.b.bin(BinOp::LogAnd, nv, start);
                    match self.cur_tick {
                        Some(t) => self.lw.b.bin(BinOp::LogAnd, nv, t),
                        None => nv,
                    }
                });
                Some(Outcome {
                    matched: inner.matched,
                    bads: inner.bads,
                    vacuous,
                    implication: true,
                    matched_vec: inner.matched_vec,
                    fail_vec: inner.fail_vec,
                    extra: inner.extra,
                    replay: None,
                })
            }
            Prop::Impl {
                ante,
                cons,
                overlap,
                followed: false,
            } => {
                let Some(wa) = width_of(latency(ante)) else {
                    self.fail("antecedent longer than the supported attempt window");
                    return None;
                };
                let seed = self.lift(start, wa);
                let oa = self.matcher_top(ante, wa, seed, false)?;
                // The consequent starts when the antecedent matches (a fixed age, or unknown).
                let ante_end = self.top_exit_age;
                let any_a = self.any(oa.m);
                let cstart = if *overlap {
                    any_a
                } else {
                    let (v, r) = self.state_var("nov", 1);
                    self.writes.push((v, any_a));
                    r
                };
                let saved_base = self.age_base;
                self.age_base = self
                    .age_base
                    .zip(ante_end)
                    .map(|(b, a)| b + a + u32::from(!*overlap));
                let inner = self.prop_out(cons, cstart);
                self.age_base = saved_base;
                let inner = inner?;
                let vacuous = (wa == 1).then(|| {
                    let nv = self.lw.b.un(UnOp::LogNot, any_a);
                    self.lw.b.bin(BinOp::LogAnd, nv, start)
                });
                Some(Outcome {
                    matched: inner.matched,
                    bads: inner.bads,
                    vacuous,
                    implication: true,
                    matched_vec: inner.matched_vec,
                    fail_vec: inner.fail_vec,
                    extra: inner.extra,
                    replay: None,
                })
            }
            Prop::Not(q) => {
                let inner = self.prop_out(q, start)?;
                // An unbounded sequence under `not` cannot be shown to fail (its attempts are
                // merged), so the negation passes wherever the sequence does not match.
                let unbounded_seq = matches!(&**q, Prop::Seq(s) | Prop::Strength(s) | Prop::Strong(s) if latency(s).is_none());
                let mut fails = inner.bads.iter().copied().filter(|_| !unbounded_seq);
                let first = fails.next();
                let any_fail =
                    first.map(|f| fails.fold(f, |a, b| self.lw.b.bin(BinOp::LogOr, a, b)));
                // IEEE 1800-2023 16.12.3: `not p` fails when `p` holds, and a vacuous success of `p`
                // is a success: `not (a |-> b)` fails at every tick where `a` is false.
                let lrm = self.lw.cx.lrm_assertions();
                let vac = if lrm { None } else { inner.vacuous };
                let pass = match (any_fail, vac) {
                    (Some(f), Some(v)) => Some(self.lw.b.bin(BinOp::LogOr, f, v)),
                    (Some(f), None) => Some(f),
                    (None, Some(v)) => Some(v),
                    (None, None) => None,
                };
                let matched = match pass {
                    Some(p) => p,
                    None => {
                        // The inner sequence is unbounded, so none of its attempts can be shown
                        // to fail. Verilator then passes at every enabled tick that has no
                        // failing match (`t_property_nfa_edge_shapes`: 19 passes in 21 ticks).
                        let nm = self.lw.b.un(UnOp::LogNot, inner.matched);
                        self.lw.b.bin(BinOp::LogAnd, start, nm)
                    }
                };
                let mut bads = vec![inner.matched];
                if lrm && let Some(v) = inner.vacuous {
                    bads.push(v);
                }
                Some(Outcome {
                    matched,
                    bads,
                    vacuous: None,
                    implication: false,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra::default(),
                    replay: (inner.bads.len() > 1 && inner.bads.len() <= 8)
                        .then(|| inner.bads.clone()),
                })
            }
            Prop::If { cond, then, els } => {
                let c = self.lw.sampled_bit(*cond);
                let nc = self.lw.b.un(UnOp::LogNot, c);
                let st = self.lw.b.bin(BinOp::LogAnd, start, c);
                let se = self.lw.b.bin(BinOp::LogAnd, start, nc);
                let ot = self.prop_out(then, st)?;
                let oe = match els {
                    Some(e) => Some(self.prop_out(e, se)?),
                    None => None,
                };
                let mut out = ot;
                match oe {
                    Some(e) => out = self.join(out, e),
                    None => {
                        // No `else`: a false condition passes vacuously.
                        out.vacuous = Some(self.or_opt(out.vacuous, Some(se)));
                        out.implication = true;
                    }
                }
                Some(out)
            }
            Prop::Case {
                subject,
                items,
                default,
            } => {
                let sv = self.lw.sampled_expr(*subject);
                let mut taken: Option<ValueId> = None;
                let mut acc: Option<Outcome> = None;
                for (es, body) in items {
                    let mut cs: Vec<ValueId> = Vec::new();
                    for e in es {
                        let ev = self.lw.sampled_expr(*e);
                        cs.push(self.eq_vals(sv, ev));
                    }
                    let mut c = cs[0];
                    for x in &cs[1..] {
                        c = self.lw.b.bin(BinOp::LogOr, c, *x);
                    }
                    let free = match taken {
                        Some(t) => {
                            let nt = self.lw.b.un(UnOp::LogNot, t);
                            self.lw.b.bin(BinOp::LogAnd, c, nt)
                        }
                        None => c,
                    };
                    let sel = self.lw.b.bin(BinOp::LogAnd, start, free);
                    taken = Some(match taken {
                        Some(t) => self.lw.b.bin(BinOp::LogOr, t, c),
                        None => c,
                    });
                    let o = self.prop_out(body, sel)?;
                    acc = Some(match acc {
                        Some(a) => self.join(a, o),
                        None => o,
                    });
                }
                let none = match taken {
                    Some(t) => {
                        let nt = self.lw.b.un(UnOp::LogNot, t);
                        self.lw.b.bin(BinOp::LogAnd, start, nt)
                    }
                    None => start,
                };
                match (default, acc) {
                    (Some(d), acc) => {
                        let o = self.prop_out(d, none)?;
                        Some(match acc {
                            Some(a) => self.join(a, o),
                            None => o,
                        })
                    }
                    (None, Some(mut a)) => {
                        a.vacuous = Some(self.or_opt(a.vacuous, Some(none)));
                        a.implication = true;
                        Some(a)
                    }
                    (None, None) => None,
                }
            }
            Prop::And(l, r) => {
                let a = self.prop_out(l, start)?;
                let b = self.prop_out(r, start)?;
                let matched = self.lw.b.bin(BinOp::LogAnd, a.matched, b.matched);
                let mut bads = a.bads;
                bads.extend(b.bads);
                Some(Outcome {
                    matched,
                    bads,
                    vacuous: None,
                    implication: a.implication || b.implication,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra::default(),
                    replay: None,
                })
            }
            Prop::Or(l, r) => {
                let a = self.prop_out(l, start)?;
                let b = self.prop_out(r, start)?;
                let matched = self.lw.b.bin(BinOp::LogOr, a.matched, b.matched);
                let fa = self.any_bad(&a.bads);
                let fb = self.any_bad(&b.bads);
                let bads = match (fa, fb) {
                    (Some(x), Some(y)) => vec![self.lw.b.bin(BinOp::LogAnd, x, y)],
                    _ => Vec::new(),
                };
                Some(Outcome {
                    matched,
                    bads,
                    vacuous: self.vac_or(a.vacuous, b.vacuous),
                    implication: a.implication || b.implication,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra::default(),
                    replay: None,
                })
            }
            Prop::Implies(l, r) => {
                // `p implies q` is `not p or q`.
                let a = self.prop_out(l, start)?;
                let b = self.prop_out(r, start)?;
                let fa = self.any_bad(&a.bads);
                let fb = self.any_bad(&b.bads);
                let pa = self.or_opt(fa, a.vacuous);
                let matched = self.lw.b.bin(BinOp::LogOr, pa, b.matched);
                let bads = match fb {
                    Some(f) => vec![self.lw.b.bin(BinOp::LogAnd, a.matched, f)],
                    None => Vec::new(),
                };
                Some(Outcome {
                    matched,
                    bads,
                    vacuous: None,
                    implication: true,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra::default(),
                    replay: None,
                })
            }
            Prop::Iff(l, r) => {
                let a = self.prop_out(l, start)?;
                let b = self.prop_out(r, start)?;
                let fa = self.any_bad(&a.bads);
                let fb = self.any_bad(&b.bads);
                let z = self.lw.b.uint(1, 0);
                let (fa, fb) = (fa.unwrap_or(z), fb.unwrap_or(z));
                let both_ok = self.lw.b.bin(BinOp::LogAnd, a.matched, b.matched);
                let both_bad = self.lw.b.bin(BinOp::LogAnd, fa, fb);
                let matched = self.lw.b.bin(BinOp::LogOr, both_ok, both_bad);
                let x = self.lw.b.bin(BinOp::LogAnd, a.matched, fb);
                let y = self.lw.b.bin(BinOp::LogAnd, fa, b.matched);
                let bad = self.lw.b.bin(BinOp::LogOr, x, y);
                Some(Outcome {
                    matched,
                    bads: vec![bad],
                    vacuous: None,
                    implication: false,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra::default(),
                    replay: None,
                })
            }
            Prop::Impl {
                ante,
                cons,
                overlap,
                followed: true,
            } => {
                // `s #-# p`: some match of `s` must exist, and `p` must hold from it.
                let Some(wa) = width_of(latency(ante)) else {
                    self.fail("antecedent longer than the supported attempt window");
                    return None;
                };
                let seed = self.lift(start, wa);
                let oa = self.matcher_top(ante, wa, seed, true)?;
                let any_a = self.any(oa.m);
                let cstart = if *overlap {
                    any_a
                } else {
                    let (v, r) = self.state_var("nov", 1);
                    self.writes.push((v, any_a));
                    r
                };
                let mut inner = self.prop_out(cons, cstart)?;
                if wa > 1 || latency(ante).is_some() {
                    let nm = self.lw.b.un(UnOp::Not, oa.m);
                    let nc = self.lw.b.un(UnOp::Not, oa.cont);
                    let t = self.lw.b.bin(BinOp::And, oa.alive, nm);
                    let dead = self.lw.b.bin(BinOp::And, t, nc);
                    let bits = self.age_bits(dead, wa);
                    inner.bads.extend(bits);
                }
                inner.implication = false;
                Some(inner)
            }
            Prop::Temporal { op, min, max, p } => self.temporal(*op, *min, *max, p, start),
            Prop::Until { kind, l, r } => {
                // 16.12.12: an operand that is a sequence is evaluated from every tick (a thread
                // per tick); the verdict for the evaluation that started at tick `u` is known at
                // `u + latency`, so the booleans, the sequence matches and the attempt starts are
                // all brought to the latest of those ticks and decided there.
                let (pb, lp) = self.until_operand(l)?;
                let (qb, lq) = self.until_operand(r)?;
                let lm = lp.max(lq);
                let pb = self.delayed(pb, lm - lp);
                let qb = self.delayed(qb, lm - lq);
                let start = self.delayed(start, lm);
                // The live attempts are counted (one starts at every enabled tick): they all
                // resolve at the same tick, and each is reported separately (16.14.1).
                let (av, ar) = self.state_var("until", CNT_W);
                let st = self.lw.b.zext(start, CNT_W);
                let live_n = self.lw.b.bin(BinOp::Add, ar, st);
                let live = self.lw.b.un(UnOp::RedOr, live_n);
                let with = matches!(kind, UntilKind::UntilWith | UntilKind::SUntilWith);
                let npb = self.lw.b.un(UnOp::LogNot, pb);
                let nqb = self.lw.b.un(UnOp::LogNot, qb);
                let (pass, fail) = if with {
                    (self.lw.b.bin(BinOp::LogAnd, qb, pb), npb)
                } else {
                    (qb, self.lw.b.bin(BinOp::LogAnd, nqb, npb))
                };
                let pass = self.lw.b.bin(BinOp::LogAnd, live, pass);
                let fail = self.lw.b.bin(BinOp::LogAnd, live, fail);
                let fail_mask = self.lw.b.replicate(fail, CNT_W);
                let bad_n = self.lw.b.bin(BinOp::And, live_n, fail_mask);
                // An attempt that fails or passes ends all the live ones: the verdict depends
                // on this tick alone.
                let nf = self.lw.b.un(UnOp::LogNot, fail);
                let np = self.lw.b.un(UnOp::LogNot, pass);
                let keep = self.lw.b.bin(BinOp::LogAnd, nf, np);
                let keep_all = self.lw.b.bin(BinOp::LogAnd, live, keep);
                let keep_mask = self.lw.b.replicate(keep_all, CNT_W);
                let nxt_n = self.lw.b.bin(BinOp::And, live_n, keep_mask);
                self.writes.push((av, nxt_n));
                if matches!(kind, UntilKind::SUntil | UntilKind::SUntilWith) {
                    let nxt = self.lw.b.un(UnOp::RedOr, nxt_n);
                    self.eos.push((nxt, false));
                    self.eos_action = true;
                }
                Some(Outcome {
                    matched: pass,
                    bads: vec![fail],
                    vacuous: None,
                    implication: false,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra {
                        bad_n: Some(bad_n),
                        ..Extra::default()
                    },
                    replay: None,
                })
            }
            Prop::Abort {
                cond,
                accept,
                sync,
                p,
            } => {
                let c = self.lw.sampled_bit(*cond);
                // 16.12.14: `accept_on` / `reject_on` look at the condition in every time step, not
                // only at ticks. A process of its own watches it (`lower_async_abort`); a reject
                // leaves a pending failure for the next tick to report.
                let fp =
                    (!*sync && self.lw.cx.lrm_assertions()).then(|| self.state_var("afail", 1));
                let first = self.state.len();
                let wfirst = self.writes.len();
                let efirst = self.eos.len();
                let mut inner = self.prop_out(p, start)?;
                // Attempts in flight (or starting now) are cancelled by the abort condition.
                let live_terms: Vec<ValueId> = self.state[first..]
                    .iter()
                    .map(|&(v, w)| {
                        let ty = self.lw.b.types().bits(w, false, false);
                        let r = self.lw.b.read(carc_ir::Place::Var(v), ty);
                        self.lw.b.un(UnOp::RedOr, r)
                    })
                    .collect();
                let mut live = start;
                for t in live_terms {
                    live = self.lw.b.bin(BinOp::LogOr, live, t);
                }
                let nc = self.lw.b.un(UnOp::LogNot, c);
                for k in wfirst..self.writes.len() {
                    let (v, val) = self.writes[k];
                    let w = self.lw.b.info(val).width;
                    let m = if w == 1 {
                        nc
                    } else {
                        self.lw.b.replicate(nc, w)
                    };
                    let g = self.lw.b.bin(BinOp::And, val, m);
                    self.writes[k] = (v, g);
                }
                for k in efirst..self.eos.len() {
                    let (v, cover) = self.eos[k];
                    self.eos[k] = (self.lw.b.bin(BinOp::LogAnd, v, nc), cover);
                }
                let cl = self.lw.b.bin(BinOp::LogAnd, c, live);
                inner.bads = inner
                    .bads
                    .iter()
                    .map(|&b| self.lw.b.bin(BinOp::LogAnd, b, nc))
                    .collect();
                inner.matched = self.lw.b.bin(BinOp::LogAnd, inner.matched, nc);
                if *accept {
                    inner.matched = self.lw.b.bin(BinOp::LogOr, inner.matched, cl);
                } else {
                    inner.bads.push(cl);
                    inner.extra.attempt_bads = false;
                }
                if let Some(v) = inner.vacuous {
                    inner.vacuous = Some(self.lw.b.bin(BinOp::LogAnd, v, nc));
                }
                if let Some((fv, fr)) = fp {
                    let state: Vec<(carc_ir::VarId, u32)> = self.state[first..].to_vec();
                    let fail_var = (!*accept).then_some(fv);
                    if !state.is_empty() {
                        self.lw.cx.async_aborts.push(crate::expr::AsyncAbort {
                            cond: *cond,
                            state,
                            fail: fail_var,
                        });
                    }
                    if !*accept {
                        inner.bads.push(fr);
                        inner.extra.attempt_bads = false;
                        let z = self.lw.b.uint(1, 0);
                        self.writes.push((fv, z));
                    }
                }
                Some(inner)
            }
        }
    }

    /// An operand of `until`: its truth for the evaluation that starts at this tick, as a bit that
    /// is valid `latency` ticks later, with that latency (a boolean has none).
    fn until_operand(&mut self, p: &Prop<'d>) -> Option<(ValueId, u32)> {
        if let Some(e) = bool_of(p) {
            return Some((self.lw.sampled_bit(e), 0));
        }
        let (Prop::Seq(s) | Prop::Strength(s)) = p else {
            self.fail("until over a property operand that is not a sequence (16.12.12)");
            return None;
        };
        let s = crate::sva_ast::unwrap_first(s);
        let l = match latency(s) {
            Some(l) if l <= 64 && !has_range(s) => l,
            _ => {
                self.fail("until over a sequence operand of variable length (16.12.12)");
                return None;
            }
        };
        let one = self.lw.b.uint(1, 1);
        let o = self.seq_out_raw(s, one)?;
        let bit = match o.matched_vec {
            Some((v, _)) => {
                let lsb = self.lw.b.uint(32, u64::from(l));
                self.lw.b.extract(v, lsb, 1)
            }
            None => o.matched,
        };
        Some((bit, l))
    }

    fn any_bad(&mut self, bads: &[ValueId]) -> Option<ValueId> {
        let mut it = bads.iter().copied();
        let f = it.next()?;
        Some(it.fold(f, |a, b| self.lw.b.bin(BinOp::LogOr, a, b)))
    }

    fn or_opt(&mut self, a: Option<ValueId>, b: Option<ValueId>) -> ValueId {
        self.vac_or(a, b).unwrap_or_else(|| self.lw.b.uint(1, 0))
    }

    fn vac_or(&mut self, a: Option<ValueId>, b: Option<ValueId>) -> Option<ValueId> {
        match (a, b) {
            (Some(x), Some(y)) => Some(self.lw.b.bin(BinOp::LogOr, x, y)),
            (x, None) => x,
            (None, y) => y,
        }
    }

    /// The outcomes of two properties that started on disjoint attempts, merged.
    fn join(&mut self, a: Outcome, b: Outcome) -> Outcome {
        let matched = self.lw.b.bin(BinOp::LogOr, a.matched, b.matched);
        let mut bads = a.bads;
        bads.extend(b.bads);
        Outcome {
            matched,
            bads,
            vacuous: self.vac_or(a.vacuous, b.vacuous),
            implication: a.implication || b.implication,
            matched_vec: None,
            fail_vec: None,
            extra: Extra {
                attempt_bads: a.extra.attempt_bads && b.extra.attempt_bads,
                ..Extra::default()
            },
            replay: None,
        }
    }

    fn eq_vals(&mut self, a: ValueId, b: ValueId) -> ValueId {
        let (wa, wb) = (self.lw.b.info(a).width, self.lw.b.info(b).width);
        let w = wa.max(wb);
        let a = if wa < w { self.lw.b.zext(a, w) } else { a };
        let b = if wb < w { self.lw.b.zext(b, w) } else { b };
        self.lw.b.bin(BinOp::Eq, a, b)
    }

    /// `start` delayed by `n` ticks.
    fn delayed(&mut self, start: ValueId, n: u32) -> ValueId {
        if n == 0 {
            return start;
        }
        let (v, r) = self.state_var("dly", n);
        let one = self.lw.b.uint(32, 1);
        let sh = self.lw.b.bin(BinOp::Shl, r, one);
        let sb = if n == 1 {
            start
        } else {
            self.lw.b.zext(start, n)
        };
        let nxt = self.lw.b.bin(BinOp::Or, sh, sb);
        self.writes.push((v, nxt));
        self.dly_pending = Some(self.lw.b.un(UnOp::RedOr, nxt));
        let top = self.lw.b.uint(32, u64::from(n - 1));
        self.lw.b.extract(r, top, 1)
    }

    fn temporal(
        &mut self,
        op: i32,
        min: u32,
        max: Bound,
        p: &Prop<'d>,
        start: ValueId,
    ) -> Option<Outcome> {
        match op {
            // nexttime / s_nexttime [n] p
            1 | 2 => {
                self.dly_pending = None;
                let d = self.delayed(start, min);
                if op == 2
                    && let Some(pend) = self.dly_pending.take()
                {
                    // `s_nexttime[n]`: attempts that have not reached their tick when the
                    // simulation ends fail (16.12.10).
                    self.eos.push((pend, false));
                    self.eos_action = true;
                }
                self.prop_out(p, d)
            }
            // always / s_always [m:n] p, p boolean
            3 | 4 => {
                let Some(e) = bool_of(p) else {
                    self.fail("always over a non-boolean property");
                    return None;
                };
                match max {
                    Some(n) => {
                        let rep = Seq::Rep {
                            s: Box::new(Seq::Bool(e)),
                            kind: RepKind::Consec,
                            min: n - min + 1,
                            max: Some(n - min + 1),
                        };
                        // V3AssertNfa marks the registered states of a strong window: the delay
                        // is one such state when it is a single tick, a plain ring otherwise.
                        if op == 4 && n >= min {
                            let first = if min == 1 { 0 } else { min };
                            if first < n {
                                self.eos_ages = Some((first, n - 1));
                            }
                        }
                        let s = if min == 0 {
                            rep
                        } else {
                            Seq::Cat {
                                lhs: None,
                                min,
                                max: Some(min),
                                rhs: Box::new(rep),
                            }
                        };
                        self.prop_out(&Prop::Seq(s), start)
                    }
                    None => {
                        let d = self.delayed(start, min);
                        let pb = self.lw.sampled_bit(e);
                        // The live attempts are counted (one starts at every enabled tick): they all
                        // fail at the first tick `p` is false, and each is reported (16.14.1).
                        let (av, ar) = self.state_var("always", CNT_W);
                        let dn = self.lw.b.zext(d, CNT_W);
                        let live_n = self.lw.b.bin(BinOp::Add, ar, dn);
                        let live = self.lw.b.un(UnOp::RedOr, live_n);
                        let npb = self.lw.b.un(UnOp::LogNot, pb);
                        let fail = self.lw.b.bin(BinOp::LogAnd, live, npb);
                        let fail_mask = self.lw.b.replicate(fail, CNT_W);
                        let bad_n = self.lw.b.bin(BinOp::And, live_n, fail_mask);
                        let keep = self.lw.b.replicate(pb, CNT_W);
                        let nxt = self.lw.b.bin(BinOp::And, live_n, keep);
                        self.writes.push((av, nxt));
                        let z = self.lw.b.uint(1, 0);
                        Some(Outcome {
                            matched: z,
                            bads: vec![fail],
                            vacuous: None,
                            implication: false,
                            matched_vec: None,
                            fail_vec: None,
                            extra: Extra {
                                bad_n: self.lw.cx.lrm_assertions().then_some(bad_n),
                                ..Extra::default()
                            },
                            replay: None,
                        })
                    }
                }
            }
            // s_eventually p, p boolean: every attempt waits for the first tick `p` holds; the
            // ones still waiting when the simulation ends have failed (V3AssertNfa.cpp:2865).
            6 if min == 0 && max.is_none() && bool_of(p).is_some() => {
                let e = bool_of(p)?;
                let pb = self.lw.sampled_bit(e);
                let (pv, pr) = self.state_var("evpend", 1);
                let live = self.lw.b.bin(BinOp::LogOr, pr, start);
                let matched = self.lw.b.bin(BinOp::LogAnd, live, pb);
                let npb = self.lw.b.un(UnOp::LogNot, pb);
                let nxt = self.lw.b.bin(BinOp::LogAnd, live, npb);
                self.writes.push((pv, nxt));
                self.eos.push((nxt, false));
                self.eos_action = true;
                Some(Outcome {
                    matched,
                    bads: Vec::new(),
                    vacuous: None,
                    implication: false,
                    matched_vec: None,
                    fail_vec: None,
                    extra: Extra::default(),
                    replay: None,
                })
            }
            // eventually / s_eventually [m:n] p, p boolean: `##[m:n] p`
            _ => {
                let Some(e) = bool_of(p) else {
                    self.fail("eventually over a non-boolean property");
                    return None;
                };
                let s = Seq::Cat {
                    lhs: None,
                    min,
                    max,
                    rhs: Box::new(Seq::Bool(e)),
                };
                self.prop_out(&Prop::Seq(s), start)
            }
        }
    }
}

/// The expression of a property that is a single boolean.
fn bool_of<'d>(p: &Prop<'d>) -> Option<sv_lang::Expression<'d>> {
    match p {
        Prop::Seq(Seq::Bool(e)) | Prop::Strength(Seq::Bool(e)) | Prop::Strong(Seq::Bool(e)) => {
            Some(*e)
        }
        _ => None,
    }
}
