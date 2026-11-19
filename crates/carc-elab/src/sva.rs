// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Sequence matching for concurrent assertions: an NFA over age vectors.
//!
//! A sequence is compiled to a graph with two kinds of edges: a *link* is taken within the tick
//! it is evaluated in (a boolean term, `##0`), a *tick* edge moves a thread to the next clock tick
//! (`##1`, repetition gaps). One attempt starts at every clock tick. The set of live threads of
//! all attempts is kept per graph node as a bit vector indexed by the *age* of the attempt (the
//! number of ticks since it started), so bit `k` of node `p` is "the attempt that started `k`
//! ticks ago has a thread at `p`". One tick is
//!
//! ```text
//! act[v]   = reg[v] | seed(v == start) | OR over links u->v of (act[u] & cond)
//! reg'[w]  = (OR over ticks u->w of (act[u] & cond)) << 1          (age grows by one)
//! match    = act[accept]                                           (bit k: attempt k matches now)
//! fail     = (OR act) & ~match & ~((OR reg') >> 1)                 (attempt k has no thread left)
//! ```
//!
//! which is exact per attempt for sequences of bounded length `L` (vectors are `L + 1` wide). When
//! the length is unbounded (`[*]`, `##[1:$]`, `[->n]`) the age dimension is dropped (one bit, no
//! shift): attempts are merged, a match still means "some attempt matches", and no attempt can be
//! shown to fail, which is the weak semantics of IEEE 1800-2023 16.12.
//!
//! The design departs from Verilator's `V3AssertNfa.cpp`, which keeps one state bit per NFA
//! vertex plus delay rings (occupancy bits per slot) for ranges; the age vector is that ring
//! generalised, and it makes the "attempt is retained until a match clears it or its last
//! endpoint expires" rule (`t_property_range_ring`) fall out instead of needing a special case.
//!
//! Composite operators (`and`, `intersect`, `within`, `throughout`, `first_match`) run their
//! operand sequences as sub-matchers seeded by the age vector that reaches the operator. This is
//! exact when every attempt reaches the operator at one tick (no prefix, or a fixed-length
//! prefix); behind a variable-length prefix the attempts of one age are merged.

use crate::expr::Lower;
use crate::sva_ast::{Bound, MatchItem, MatchKind, RepKind, Seq};
use carc_ir::{BinOp, Place, TypeId, UnOp, ValueId, VarId, WriteKind};
use std::collections::HashMap;
use sv_lang::SourceSpan;
use sv_lang::{Expression, SymbolId};

/// The longest bounded sequence the age vectors are built for.
pub(crate) const MAX_LATENCY: u32 = 20000;

/// Width of a multiplicity counter of the counting mode (live attempts at a graph node).
pub(crate) const CNT_W: u32 = 32;

/// Longest match of `s` in ticks after its start; `None` when unbounded.
pub(crate) fn latency(s: &Seq<'_>) -> Bound {
    match s {
        Seq::Bool(_) => Some(0),
        Seq::Cat { lhs, max, rhs, .. } => {
            let l = match lhs {
                Some(l) => latency(l)?,
                None => 0,
            };
            Some(l.checked_add((*max)?)?.checked_add(latency(rhs)?)?)
        }
        Seq::Rep { s, kind, max, .. } => match kind {
            RepKind::Consec => {
                let hi = (*max)?;
                let one = latency(s)?;
                if hi == 0 {
                    return Some(0);
                }
                Some(hi.checked_mul(one)?.checked_add(hi - 1)?)
            }
            _ => None,
        },
        Seq::And(a, b) | Seq::Or(a, b) | Seq::Intersect(a, b) => Some(latency(a)?.max(latency(b)?)),
        Seq::Within(_, r) => latency(r),
        Seq::Throughout(_, s) | Seq::FirstMatch(s) | Seq::Match(s, _) | Seq::Clocked(_, s) => {
            latency(s)
        }
    }
}

/// Can the sequence match the empty word (zero ticks)?
fn can_empty(s: &Seq<'_>) -> bool {
    match s {
        Seq::Bool(_) => false,
        Seq::Cat { lhs, min, rhs, .. } => {
            *min == 0 && lhs.as_ref().is_none_or(|l| can_empty(l)) && can_empty(rhs)
        }
        Seq::Rep { s, kind, min, .. } => match kind {
            RepKind::Consec => *min == 0 || can_empty(s),
            _ => *min == 0,
        },
        Seq::And(a, b) | Seq::Intersect(a, b) => can_empty(a) && can_empty(b),
        Seq::Or(a, b) => can_empty(a) || can_empty(b),
        Seq::Within(l, r) => can_empty(l) && can_empty(r),
        Seq::Throughout(_, s) | Seq::FirstMatch(s) | Seq::Match(s, _) | Seq::Clocked(_, s) => {
            can_empty(s)
        }
    }
}

/// What a sub-matcher reports for one tick. All values are `w`-wide age vectors.
#[derive(Clone, Copy)]
pub(crate) struct MOut {
    /// Bit `k`: the attempt that started `k` ticks ago matches at this tick.
    pub m: ValueId,
    /// Bit `k`: that attempt has a thread alive at this tick.
    pub alive: ValueId,
    /// Bit `k`: that attempt still has a thread after this tick.
    pub cont: ValueId,
}

enum BoxKind<'q, 'd> {
    /// The sequence and the age every thread has where it is entered, if fixed (the operands read
    /// local variables at ages counted from there).
    Composite(&'q Seq<'d>, Option<u32>),
    /// `b[->lo:hi]` / `b[=lo:hi]` over many levels: a matrix of `hi` levels of `w` ages, so the
    /// graph does not grow with the count.
    Goto {
        expr: sv_lang::Expression<'d>,
        nonconsec: bool,
        lo: u32,
        hi: u32,
    },
    /// `b[*lo:hi]` (`hi == None`: `b[*lo:$]`) of a boolean in a merged (unbounded) sequence: a
    /// shift register of `lo.max(hi)` bits counts the consecutive ticks of `b`, so the graph does
    /// not grow with the count.
    Run {
        expr: sv_lang::Expression<'d>,
        lo: u32,
        hi: Bound,
    },
    /// `b[*lo:hi]` of a boolean in a bounded sequence, entered at threads of any age: a matrix of
    /// `hi` levels (consecutive ticks of `b` so far) of `w` ages.
    RunMat {
        expr: sv_lang::Expression<'d>,
        lo: u32,
        hi: u32,
    },
}

#[derive(Default)]
struct Graph<'q, 'd> {
    n: u32,
    links: Vec<(u32, u32, Option<ValueId>)>,
    ticks: Vec<(u32, u32, Option<ValueId>)>,
    boxes: Vec<(u32, u32, BoxKind<'q, 'd>)>,
    /// `from -> to` taken after `lo..=d` ticks by threads that are at age `k` at `from` (all of
    /// them, by construction): `(from, to, d, lo, k)`. One bit of state per tick of delay.
    rings: Vec<(u32, u32, u32, u32, u32)>,
    /// `from -> to` taken after `lo..=hi` ticks by threads of any age: `(from, to, lo, hi)`. One
    /// level of `w` age bits per tick of delay, in a single `hi * w`-bit state vector, so the
    /// graph does not grow with the delay.
    ranges: Vec<(u32, u32, u32, u32)>,
    /// Links gated by a constant age mask instead of a boolean: `(from, to, mask)`.
    vlinks: Vec<(u32, u32, ValueId)>,
    /// Tick edges gated by a constant age mask.
    vticks: Vec<(u32, u32, ValueId)>,
    /// Nodes where an attempt enters a variable-length element (a delay or repetition range).
    entries: Vec<u32>,
    /// Subroutine calls of match items, run when a thread reaches the node: `(node, call, age)`.
    calls: Vec<(u32, sv_lang::Expression<'d>, Option<u32>)>,
    /// Frozen at `n` = 0 until used.
    _p: std::marker::PhantomData<&'d ()>,
}

impl<'q, 'd> Graph<'q, 'd> {
    fn node(&mut self) -> u32 {
        self.n += 1;
        self.n - 1
    }
    fn link(&mut self, a: u32, b: u32, c: Option<ValueId>) {
        self.links.push((a, b, c));
    }
    fn tick(&mut self, a: u32, b: u32, c: Option<ValueId>) {
        self.ticks.push((a, b, c));
    }
}

#[derive(Clone, Copy)]
struct Frag {
    entry: u32,
    exit: u32,
}

/// Matcher state shared by the sub-matchers of one assertion.
pub(crate) struct Eng<'x, 'a, 'b, 'd, 't> {
    pub lw: &'x mut Lower<'a, 'b, 'd, 't>,
    pub span: SourceSpan,
    /// Assertion number (variable names).
    pub id: usize,
    pub state: Vec<(VarId, u32)>,
    pub writes: Vec<(VarId, ValueId)>,
    ctr: usize,
    pub failed: bool,
    /// `cover sequence`: every match counts, so a match does not end the attempt.
    pub all_matches: bool,
    /// The next top-level matcher counts the attempt matches (a multiplicity per node instead of a
    /// merged bit) when its graph allows, so `cover sequence` reports every attempt's match.
    pub count_req: bool,
    /// The matcher that just ran counted (its `MOut` vectors are `CNT_W`-bit multiplicities).
    pub cnt: bool,
    /// Unbounded sequence: attempts are merged (no age dimension).
    merged: bool,
    /// Width of the vectors of the matcher being built.
    cur_w: u32,
    /// Age at which the fragment about to be built is entered, when it is the same for every
    /// thread (a fixed-latency prefix); consumed by `build`.
    entry_age: Option<u32>,
    entry_age_next: Option<u32>,
    /// The age of every thread at the exit of the fragment `build` just returned, if fixed.
    exit_age: Option<u32>,
    /// Strong obligations still open after this tick: `(pending, also_for_cover)`. Their OR is
    /// reported when the simulation ends.
    pub eos: Vec<(ValueId, bool)>,
    /// Ages `lo..=hi` of the attempts of the sequence about to be built that are pending at the
    /// end of the simulation (a bounded `s_always`); consumed by `prop_out`.
    pub eos_ages: Option<(u32, u32)>,
    /// An open obligation at the end of the simulation runs the else action (`s_eventually`);
    /// otherwise (`s_always`, `s_until`) the standard failure message is printed.
    pub eos_action: bool,
    /// The attempts still travelling through the delay `delayed` built last (for `s_nexttime`).
    pub dly_pending: Option<ValueId>,
    /// Age vectors of the attempts that entered a delay or repetition range at this tick.
    pub range_entries: Vec<ValueId>,
    /// Ages of the attempts whose threads a `throughout` guard killed at this tick.
    pub guard_kills: Vec<ValueId>,
    /// Assertion local variables bound so far (IEEE 1800-2023 16.10).
    pub(crate) locals: HashMap<SymbolId, LocalBinding>,
    /// Age, counted from the start of the attempt, at which the sequence being built starts (the
    /// consequent of an implication starts after its antecedent).
    pub age_base: Option<u32>,
    /// The age of every thread at the end of the top fragment of the last matcher, if fixed.
    pub top_exit_age: Option<u32>,
    /// The clocks of a multiclocked assertion and their tick bits for this activation
    /// (`docs/sva-multiclock.md`); empty for a singly clocked one.
    pub clocks: Vec<carc_ir::EventExpr>,
    pub ticks: Vec<ValueId>,
    /// Indices into `writes` already gated by the stage that queued them.
    pub(crate) gated_idx: std::collections::HashSet<usize>,
    /// The tick bit of the clock of the stage being built (a multiclocked assertion).
    pub cur_tick: Option<ValueId>,
    /// The number of attempts the `start` of the stage being built stands for (a hand-off count,
    /// `CNT_W` bits, already masked by the stage's tick); `None` outside a stage.
    pub(crate) cur_mult: Option<ValueId>,
    /// Conditions under which attempts with different local-variable values were merged at a clock
    /// hand-off (16.13.7 is carried per hand-off, not per attempt): a run-time warning each.
    pub(crate) mc_warn: Vec<ValueId>,
    /// Stages (clock changes) built so far.
    pub(crate) nstages: u32,
    /// The next sequence built is the operand of `strong(...)`.
    pub(crate) strong_open: bool,
}

/// An assertion local variable. A match item or initializer assigns it at one fixed age of the
/// attempt; a read `K` ticks later sees the right-hand side as it was sampled `K` ticks ago, like
/// Verilator's `$past(rhs, K)` substitution (V3AssertNfa.cpp `substituteMatchItemRef`). The
/// per-tick chain of past values is kept in the assertion's state, so the right-hand side is
/// evaluated once per tick however often the variable is read.
pub(crate) struct LocalBinding {
    /// The right-hand side sampled at this tick, in the variable's type.
    now: ValueId,
    ty: TypeId,
    /// Age of the attempt when it is assigned; `None` when threads reach it at different ages.
    age: Option<u32>,
    /// `chain[k - 1]`: the value `k` ticks ago.
    chain: Vec<ValueId>,
    vars: Vec<VarId>,
}

impl<'x, 'a, 'b, 'd, 't> Eng<'x, 'a, 'b, 'd, 't> {
    pub(crate) fn new(lw: &'x mut Lower<'a, 'b, 'd, 't>, span: SourceSpan, id: usize) -> Self {
        Eng {
            lw,
            span,
            id,
            state: Vec::new(),
            writes: Vec::new(),
            ctr: 0,
            failed: false,
            all_matches: false,
            count_req: false,
            cnt: false,
            merged: false,
            cur_w: 1,
            entry_age: None,
            entry_age_next: None,
            exit_age: None,
            eos: Vec::new(),
            eos_ages: None,
            eos_action: false,
            dly_pending: None,
            range_entries: Vec::new(),
            guard_kills: Vec::new(),
            locals: HashMap::new(),
            age_base: Some(0),
            top_exit_age: None,
            clocks: Vec::new(),
            ticks: Vec::new(),
            gated_idx: Default::default(),
            cur_tick: None,
            cur_mult: None,
            mc_warn: Vec::new(),
            nstages: 0,
            strong_open: false,
        }
    }

    pub(crate) fn fail(&mut self, what: &str) {
        if !self.failed {
            self.failed = true;
            self.lw.unsup(self.span, what);
        }
    }

    // ---- vector helpers -----------------------------------------------------------------

    pub(crate) fn vty(&mut self, w: u32) -> TypeId {
        self.lw.b.types().bits(w, false, false)
    }

    pub(crate) fn zero(&mut self, w: u32) -> ValueId {
        self.lw.b.uint(w, 0)
    }

    /// A 1-bit value widened to a vector with the bit in position 0.
    pub(crate) fn lift(&mut self, bit: ValueId, w: u32) -> ValueId {
        if w == 1 { bit } else { self.lw.b.zext(bit, w) }
    }

    /// A 1-bit value replicated to every position.
    pub(crate) fn mask(&mut self, bit: ValueId, w: u32) -> ValueId {
        if w == 1 {
            bit
        } else if w <= 64 {
            self.lw.b.replicate(bit, w)
        } else {
            // 0 - 1 is all ones at any width; a wide replicate is a bit-by-bit loop.
            let one = self.lw.b.zext(bit, w);
            self.lw.b.un(UnOp::Neg, one)
        }
    }

    fn and(&mut self, a: ValueId, b: ValueId) -> ValueId {
        self.lw.b.bin(BinOp::And, a, b)
    }

    fn or(&mut self, a: ValueId, b: ValueId) -> ValueId {
        self.lw.b.bin(BinOp::Or, a, b)
    }

    fn not(&mut self, a: ValueId) -> ValueId {
        self.lw.b.un(UnOp::Not, a)
    }

    /// Threads arriving at one node: the union of the age vectors, or, when counting, the sum of
    /// the multiplicities.
    fn combine(&mut self, vs: &[ValueId], w: u32) -> ValueId {
        if !self.cnt {
            return self.or_all(vs, w);
        }
        let mut it = vs.iter().copied();
        match it.next() {
            None => self.zero(w),
            Some(f) => it.fold(f, |a, b| self.lw.b.bin(BinOp::Add, a, b)),
        }
    }

    pub(crate) fn or_all(&mut self, vs: &[ValueId], w: u32) -> ValueId {
        let mut it = vs.iter().copied();
        match it.next() {
            None => self.zero(w),
            Some(f) => it.fold(f, |a, b| self.or(a, b)),
        }
    }

    /// The `w`-wide vector with bits `lo..=hi` set (`hi == None`: to the top).
    pub(crate) fn age_mask_pub(&mut self, w: u32, lo: u32, hi: Bound) -> ValueId {
        self.age_mask(w, lo, hi)
    }

    fn age_mask(&mut self, w: u32, lo: u32, hi: Bound) -> ValueId {
        let ones = {
            let z = self.zero(w);
            self.lw.b.un(UnOp::Not, z)
        };
        let lo_s = self.lw.b.uint(32, u64::from(lo));
        let hi_part = self.lw.b.bin(BinOp::Shl, ones, lo_s);
        match hi {
            None => hi_part,
            Some(h) if h + 1 >= w => hi_part,
            Some(h) => {
                let hs = self.lw.b.uint(32, u64::from(h + 1));
                let above = self.lw.b.bin(BinOp::Shl, ones, hs);
                let below = self.lw.b.un(UnOp::Not, above);
                self.and(hi_part, below)
            }
        }
    }

    /// Age + 1 (a no-op when the vectors are merged; nothing survives past the last age of a
    /// one-wide bounded vector).
    fn age(&mut self, v: ValueId, w: u32) -> ValueId {
        if self.merged {
            return v;
        }
        if w == 1 {
            return self.zero(1);
        }
        let one = self.lw.b.uint(32, 1);
        self.lw.b.bin(BinOp::Shl, v, one)
    }

    /// Age - 1: bit `k + 1` moves to `k`.
    fn unage(&mut self, v: ValueId, w: u32) -> ValueId {
        if self.merged {
            return v;
        }
        if w == 1 {
            return self.zero(1);
        }
        let one = self.lw.b.uint(32, 1);
        self.lw.b.bin(BinOp::Shr, v, one)
    }

    pub(crate) fn any(&mut self, v: ValueId) -> ValueId {
        self.lw.b.un(UnOp::RedOr, v)
    }

    /// A new state variable of `w` bits, zero at start.
    pub(crate) fn state_var(&mut self, tag: &str, w: u32) -> (VarId, ValueId) {
        let ty = self.vty(w);
        self.ctr += 1;
        let v = self
            .lw
            .cx
            .samp
            .alloc(format!("__Vassert{}_{tag}{}", self.id, self.ctr), ty, None);
        self.state.push((v, w));
        let r = self.lw.b.read(Place::Var(v), ty);
        (v, r)
    }

    /// A new state variable of type `ty` (a `bits` type), zero at start.
    pub(crate) fn state_var_ty(&mut self, tag: &str, ty: TypeId) -> Option<(VarId, ValueId)> {
        let w = self.lw.b.types().bits_info(ty)?.width;
        self.ctr += 1;
        let v = self
            .lw
            .cx
            .samp
            .alloc(format!("__Vassert{}_{tag}{}", self.id, self.ctr), ty, None);
        self.state.push((v, w));
        let r = self.lw.b.read(Place::Var(v), ty);
        Some((v, r))
    }

    /// The assertion local variables `e` reads.
    fn local_refs(e: Expression<'d>, out: &mut Vec<sv_lang::Symbol<'d>>) {
        if e.kind() == sv_lang_kinds::ExpressionKind::NamedValue
            && let Some(s) = e.referenced_symbol()
            && s.kind() == sv_lang_kinds::SymbolKind::LocalAssertionVar
        {
            out.push(s);
        }
        for c in e.children() {
            if let Some(x) = c.as_expression() {
                Self::local_refs(x, out);
            }
        }
    }

    /// The age every thread has when the boolean being built is evaluated, counted from the
    /// start of the attempt, if it is the same for all of them.
    fn abs_age(&self, ea: Option<u32>) -> Option<u32> {
        let a = if self.merged {
            None
        } else if self.cur_w == 1 {
            Some(0)
        } else {
            ea
        };
        Some(a? + self.age_base?)
    }

    /// The value of local variable `id` as read at attempt age `at`.
    fn local_value(&mut self, id: SymbolId, at: Option<u32>, sp: SourceSpan) -> Option<ValueId> {
        let Some(b) = self.locals.get(&id) else {
            // Declared without an initializer and not assigned yet: its default value.
            self.lw
                .unsup(sp, "read of an unassigned sequence local variable");
            return None;
        };
        let (Some(at), Some(set)) = (at, b.age) else {
            self.lw.unsup(
                sp,
                "sequence local variable used across a variable-length delay or repetition",
            );
            return None;
        };
        let Some(k) = at.checked_sub(set) else {
            self.lw
                .unsup(sp, "sequence local variable read before it is assigned");
            return None;
        };
        let (now, ty) = (b.now, b.ty);
        if k == 0 {
            return Some(now);
        }
        while self.locals.get(&id)?.chain.len() < k as usize {
            let (var, rd) = self.state_var_ty("lv", ty)?;
            let b = self.locals.get_mut(&id)?;
            let prev = b.chain.last().copied().unwrap_or(b.now);
            b.chain.push(rd);
            b.vars.push(var);
            self.writes.push((var, prev));
        }
        Some(self.locals.get(&id)?.chain[k as usize - 1])
    }

    /// Lower `e` (a sampled value) with the local variables it reads bound for attempt age `at`.
    pub(crate) fn sampled_with_locals(
        &mut self,
        e: Expression<'d>,
        at: Option<u32>,
        bit: bool,
    ) -> ValueId {
        let mut refs = Vec::new();
        Self::local_refs(e, &mut refs);
        let mut bound = Vec::new();
        for r in refs {
            let sp = e.source_range();
            match self.local_value(r.id(), at, sp) {
                Some(v) => {
                    self.lw.assert_locals.insert(r.id(), v);
                    bound.push(r.id());
                }
                None => self.failed = true,
            }
        }
        let v = if bit {
            self.lw.sampled_bit(e)
        } else {
            self.lw.sampled_expr(e)
        };
        for id in bound {
            self.lw.assert_locals.remove(&id);
        }
        v
    }

    /// A match item that changes a local variable (`v = e`, `v op= e`, `v++`, `v--`).
    fn bind_local_op(
        &mut self,
        var: sv_lang::Symbol<'d>,
        left: Option<Expression<'d>>,
        rhs: Expression<'d>,
        at: Option<u32>,
        kind: &MatchKind,
    ) {
        if *kind == MatchKind::Assign {
            self.bind_local(var, left, rhs, at);
            return;
        }
        if let MatchKind::Copy(from) = kind {
            // The instance matched: the caller's variable takes the local formal's value.
            let Some(ty) = self.locals.get(from).map(|b| b.ty) else {
                self.lw.unsup(
                    rhs.source_range(),
                    "an output local formal argument that is not assigned in the sequence",
                );
                self.failed = true;
                return;
            };
            let Some(v) = self.local_value(from.clone(), at, rhs.source_range()) else {
                self.failed = true;
                return;
            };
            self.locals.insert(
                var.id(),
                LocalBinding {
                    now: v,
                    ty,
                    age: at,
                    chain: Vec::new(),
                    vars: Vec::new(),
                },
            );
            return;
        }
        let Some(ty) = left.and_then(|l| self.lw.expr_ty(l)) else {
            self.fail("sequence local variable of this type");
            return;
        };
        let Some(info) = self.lw.b.types().bits_info(ty) else {
            self.fail("sequence local variable of this type");
            return;
        };
        let Some(cur) = self.local_value(var.id(), at, rhs.source_range()) else {
            self.failed = true;
            return;
        };
        let v = match kind {
            MatchKind::Inc | MatchKind::Dec => {
                let one = self.lw.b.konst(ty, carc_ir::Const::uint(info.width, 1));
                let op = if *kind == MatchKind::Inc {
                    BinOp::Add
                } else {
                    BinOp::Sub
                };
                self.lw.b.bin(op, cur, one)
            }
            _ => {
                // `rhs` is `v op e` with `v` an lvalue reference to the current value.
                self.lw
                    .lv_stack
                    .push((Place::Var(carc_ir::id::<VarId>(0)), ty, cur));
                let v = self.sampled_with_locals(rhs, at, false);
                self.lw.lv_stack.pop();
                v
            }
        };
        let v = self.lw.fit(v, ty);
        self.locals.insert(
            var.id(),
            LocalBinding {
                now: v,
                ty,
                age: at,
                chain: Vec::new(),
                vars: Vec::new(),
            },
        );
    }

    /// Bind local variable `var` to `rhs`, assigned when the attempt is `at` ticks old.
    pub(crate) fn bind_local(
        &mut self,
        var: sv_lang::Symbol<'d>,
        left: Option<Expression<'d>>,
        rhs: Expression<'d>,
        at: Option<u32>,
    ) {
        let ty = left
            .and_then(|l| self.lw.expr_ty(l))
            .or_else(|| self.lw.expr_ty(rhs));
        let Some(ty) = ty else {
            self.fail("sequence local variable of this type");
            return;
        };
        if self.lw.b.types().bits_info(ty).is_none() {
            self.fail("sequence local variable of this type");
            return;
        }
        let v = self.sampled_with_locals(rhs, at, false);
        let v = self.lw.fit(v, ty);
        self.locals.insert(
            var.id(),
            LocalBinding {
                now: v,
                ty,
                age: at,
                chain: Vec::new(),
                vars: Vec::new(),
            },
        );
    }

    /// Initializers of the local variables of the assertion: set when the attempt starts.
    pub(crate) fn bind_inits(&mut self, inits: &[(sv_lang::Symbol<'d>, Expression<'d>)]) {
        for (sym, init) in inits {
            self.bind_local(*sym, None, *init, Some(0));
        }
    }

    /// The local variables assigned so far, with their value at the end of the sequence that just
    /// matched (a clock hand-off carries them to the next stage, 16.13.7): `(variable, value, type)`.
    pub(crate) fn carry_locals(&mut self) -> Vec<(SymbolId, ValueId, TypeId)> {
        let at = if self.merged {
            None
        } else if self.cur_w == 1 {
            Some(0)
        } else {
            self.top_exit_age
        }
        .zip(self.age_base)
        .map(|(a, b)| a + b);
        let ids: Vec<SymbolId> = self.locals.keys().cloned().collect();
        let mut out = Vec::new();
        for id in ids {
            let ty = self.locals[&id].ty;
            if self.locals[&id].age.is_none() {
                continue;
            }
            if let Some(v) = self.local_value(id.clone(), at, self.span) {
                out.push((id, v, ty));
            }
        }
        out
    }

    /// A local variable a clock hand-off carried into this stage: bound at the start of the stage.
    pub(crate) fn bind_carried(&mut self, id: SymbolId, now: ValueId, ty: TypeId) {
        self.locals.insert(
            id,
            LocalBinding {
                now,
                ty,
                age: Some(0),
                chain: Vec::new(),
                vars: Vec::new(),
            },
        );
    }

    pub(crate) fn flush(&mut self) {
        for (v, val) in std::mem::take(&mut self.writes) {
            self.lw.b.write(Place::Var(v), val, WriteKind::Blocking);
        }
    }

    // ---- graph construction -------------------------------------------------------------

    /// A delay of `min..=max` ticks from `from` to `to`. `age` is the age every thread has at
    /// `from`, when that is the same for all of them. Delays of two ticks or more are a ring (fixed
    /// age) or a level matrix (any age): their state is a vector, not a node per tick.
    fn chain(
        &mut self,
        g: &mut Graph<'_, 'd>,
        from: u32,
        min: u32,
        max: Bound,
        to: u32,
        age: Option<u32>,
    ) {
        if max != Some(min) {
            g.entries.push(from);
        }
        if let Some(hi) = max.filter(|&h| h >= 2 && h >= min) {
            if min == 0 {
                g.link(from, to, None);
            }
            let lo = min.max(1);
            match self.fixed(age) {
                Some(k) => g.rings.push((from, to, hi, lo, k)),
                None => g.ranges.push((from, to, lo, hi)),
            }
            return;
        }
        let d0 = g.node();
        g.link(from, d0, None);
        if min == 0 {
            g.link(d0, to, None);
        }
        let hi = max.unwrap_or(min);
        let mut prev = d0;
        for i in 1..=hi {
            let n = g.node();
            g.tick(prev, n, None);
            prev = n;
            if i >= min {
                g.link(n, to, None);
            }
        }
        if max.is_none() {
            g.tick(prev, prev, None);
        }
    }

    /// `##[min:max] r` from a fresh start node.
    fn leading(
        &mut self,
        g: &mut Graph<'_, 'd>,
        min: u32,
        max: Bound,
        r: Frag,
        age: Option<u32>,
    ) -> Frag {
        let start = g.node();
        self.chain(g, start, min, max, r.entry, age);
        Frag {
            entry: start,
            exit: r.exit,
        }
    }

    fn alt(&mut self, g: &mut Graph<'_, 'd>, parts: Vec<Frag>) -> Option<Frag> {
        match parts.len() {
            0 => None,
            1 => Some(parts[0]),
            _ => {
                let (e, x) = (g.node(), g.node());
                for p in parts {
                    g.link(e, p.entry, None);
                    g.link(p.exit, x, None);
                }
                Some(Frag { entry: e, exit: x })
            }
        }
    }

    fn truth(&mut self, g: &mut Graph<'_, 'd>) -> Frag {
        let (e, x) = (g.node(), g.node());
        g.link(e, x, None);
        Frag { entry: e, exit: x }
    }

    /// The fragment for the non-empty matches of `s`; `None` when `s` has none.
    /// Fixed-age fast paths apply to bounded sequences with a known entry age.
    fn fixed(&self, age: Option<u32>) -> Option<u32> {
        if self.merged || self.cur_w == 1 {
            None
        } else {
            age
        }
    }

    fn build<'q>(&mut self, g: &mut Graph<'q, 'd>, s: &'q Seq<'d>) -> Option<Frag> {
        let ea = self.entry_age.take();
        self.exit_age = None;
        match s {
            Seq::Bool(e) => {
                let at = self.abs_age(ea);
                let c = self.sampled_with_locals(*e, at, true);
                let (en, ex) = (g.node(), g.node());
                g.link(en, ex, Some(c));
                self.exit_age = ea;
                Some(Frag {
                    entry: en,
                    exit: ex,
                })
            }
            Seq::Cat { lhs, min, max, rhs } => {
                let mut parts = Vec::new();
                let mut main_age = None;
                let alts = lhs.as_ref().is_some_and(|l| can_empty(l)) || can_empty(rhs);
                match lhs {
                    None => {
                        let ring = self.fixed(ea).filter(|_| *max == Some(*min) && *min >= 2);
                        // A delay of one tick, or none, keeps the age fixed too.
                        let next_age = self
                            .fixed(ea)
                            .filter(|_| *max == Some(*min))
                            .map(|a| a + *min);
                        self.entry_age = next_age;
                        let r = self.build(g, rhs);
                        let ra = self.exit_age;
                        if let Some(r) = r {
                            match ring {
                                Some(k) => {
                                    let start = g.node();
                                    g.rings.push((start, r.entry, *min, *min, k));
                                    parts.push(Frag {
                                        entry: start,
                                        exit: r.exit,
                                    });
                                }
                                None => parts.push(self.leading(g, *min, *max, r, ea)),
                            }
                            if next_age.is_some() {
                                self.exit_age = ra;
                                main_age = ra;
                            }
                        }
                    }
                    Some(l) => {
                        self.entry_age = ea;
                        let lf = self.build(g, l);
                        let la = self.exit_age;
                        let ring = self.fixed(la).filter(|_| *max == Some(*min) && *min >= 2);
                        self.entry_age = ring.map(|a| a + *min).or_else(|| {
                            // Delays of one tick, or none, keep the age fixed too.
                            self.fixed(la)
                                .filter(|_| *max == Some(*min))
                                .map(|a| a + *min)
                        });
                        let rf = self.build(g, rhs);
                        let ra = self.exit_age;
                        if let (Some(lf), Some(rf)) = (lf, rf) {
                            match ring {
                                Some(k) => g.rings.push((lf.exit, rf.entry, *min, *min, k)),
                                None => self.chain(g, lf.exit, *min, *max, rf.entry, la),
                            }
                            parts.push(Frag {
                                entry: lf.entry,
                                exit: rf.exit,
                            });
                            main_age = ra;
                        }
                        self.exit_age = ra;
                        // IEEE 1800-2023 16.9.2.1: `empty ##n s` is `##(n-1) s`, `s ##n empty` is
                        // `s ##(n-1) 1`, and `empty ##0 s` and `s ##0 empty` do not match (the
                        // `--verilator-compat` switch keeps the older `empty ##0 s` is `s`).
                        let zero_empty_matches = !self.lw.cx.lrm_assertions();
                        if can_empty(l) {
                            for d in *min..=max.unwrap_or(*min) {
                                if d == 0 && !zero_empty_matches {
                                    // `empty ##[0:$] s` is `##[0:$] s` without the length-0 case.
                                    if max.is_none()
                                        && let Some(r) = self.build(g, rhs)
                                    {
                                        parts.push(self.leading(g, 0, None, r, None));
                                    }
                                    if max.is_none() {
                                        break;
                                    }
                                    continue;
                                }
                                if let Some(r) = self.build(g, rhs) {
                                    parts.push(if d == 0 {
                                        r
                                    } else {
                                        let lo = d - 1;
                                        self.leading(g, lo, Some(lo), r, None)
                                    });
                                }
                                if max.is_none() {
                                    break;
                                }
                            }
                        }
                        if can_empty(rhs) {
                            for d in *min..=max.unwrap_or(*min) {
                                if d == 0 && !zero_empty_matches {
                                    if max.is_none()
                                        && let Some(lf) = self.build(g, l)
                                    {
                                        let t = self.truth(g);
                                        self.chain(g, lf.exit, 0, None, t.entry, None);
                                        parts.push(Frag {
                                            entry: lf.entry,
                                            exit: t.exit,
                                        });
                                    }
                                    if max.is_none() {
                                        break;
                                    }
                                    continue;
                                }
                                if let Some(lf) = self.build(g, l) {
                                    if d == 0 {
                                        parts.push(lf);
                                    } else {
                                        let t = self.truth(g);
                                        self.chain(g, lf.exit, d - 1, Some(d - 1), t.entry, None);
                                        parts.push(Frag {
                                            entry: lf.entry,
                                            exit: t.exit,
                                        });
                                    }
                                }
                                if max.is_none() {
                                    break;
                                }
                            }
                        }
                    }
                }
                let keep = if parts.len() == 1 && !alts {
                    main_age
                } else {
                    None
                };
                let r = self.alt(g, parts);
                self.exit_age = keep;
                r
            }
            Seq::Rep {
                s: inner,
                kind,
                min,
                max,
            } => match kind {
                RepKind::Consec => {
                    let lo = (*min).max(1);
                    if let Some(h) = max
                        && *h == 0
                    {
                        return None;
                    }
                    if let (Some(k), Seq::Bool(e)) = (self.fixed(ea), &**inner)
                        && max.is_none_or(|h| h >= lo)
                    {
                        // A run of a boolean entered at a fixed age is one loop node: the age of
                        // a thread there is the number of ticks it has been looping.
                        let b = self.lw.sampled_bit(*e);
                        let (en, c, d, exit) = (g.node(), g.node(), g.node(), g.node());
                        if *max != Some(*min) {
                            g.entries.push(en);
                        }
                        g.link(en, c, Some(b));
                        g.link(d, c, Some(b));
                        let w = self.cur_w;
                        let out = self.age_mask(w, k + lo - 1, max.map(|h| k + h - 1));
                        g.vlinks.push((c, exit, out));
                        match max {
                            Some(h) => {
                                // Threads past the last count may not continue.
                                let cont = self.age_mask(w, 0, Some((k + h).saturating_sub(2)));
                                g.vticks.push((c, d, cont));
                            }
                            None => g.tick(c, d, None),
                        }
                        self.exit_age = (*max == Some(lo)).then_some(k + lo - 1);
                        return Some(Frag { entry: en, exit });
                    }
                    if max.is_some_and(|h| h < lo) {
                        return None;
                    }
                    if self.merged
                        && let Seq::Bool(e) = &**inner
                        && max.unwrap_or(lo) >= 3
                    {
                        let (en, ex) = (g.node(), g.node());
                        if *max != Some(*min) {
                            g.entries.push(en);
                        }
                        g.boxes.push((
                            en,
                            ex,
                            BoxKind::Run {
                                expr: *e,
                                lo,
                                hi: *max,
                            },
                        ));
                        return Some(Frag {
                            entry: en,
                            exit: ex,
                        });
                    }
                    if !self.merged
                        && let Seq::Bool(e) = &**inner
                        && let Some(h) = *max
                        && h >= 8
                    {
                        let (en, ex) = (g.node(), g.node());
                        if h != lo {
                            g.entries.push(en);
                        }
                        g.boxes.push((
                            en,
                            ex,
                            BoxKind::RunMat {
                                expr: *e,
                                lo,
                                hi: h,
                            },
                        ));
                        return Some(Frag {
                            entry: en,
                            exit: ex,
                        });
                    }
                    let exit = g.node();
                    let hi = max.unwrap_or(lo);
                    let mut first = None;
                    let mut prev: Option<Frag> = None;
                    // A repeated body that assigns local variables needs the age its threads
                    // have at each repetition (the next one starts a tick after the last ends).
                    let track = crate::sva_ast::has_local_assign(inner) && max.is_some();
                    let mut next_ea = ea;
                    let mut last_exit_age = None;
                    for i in 1..=hi {
                        if track {
                            self.entry_age = next_ea;
                        }
                        let c = self.build(g, inner)?;
                        if track {
                            last_exit_age = self.exit_age;
                            next_ea = self.fixed(self.exit_age).map(|a| a + 1);
                        }
                        if first.is_none() {
                            first = Some(c.entry);
                            if *max != Some(*min) {
                                g.entries.push(c.entry);
                            }
                        }
                        if let Some(p) = prev {
                            g.tick(p.exit, c.entry, None);
                        }
                        if i >= lo {
                            g.link(c.exit, exit, None);
                        }
                        prev = Some(c);
                    }
                    if max.is_none() {
                        let p = prev?;
                        g.tick(p.exit, p.entry, None);
                    }
                    if track {
                        self.exit_age = if *max == Some(lo) {
                            last_exit_age
                        } else {
                            None
                        };
                    }
                    Some(Frag {
                        entry: first?,
                        exit,
                    })
                }
                RepKind::Goto | RepKind::NonConsec => {
                    let Seq::Bool(e) = &**inner else {
                        self.fail("goto/non-consecutive repetition of a non-boolean");
                        return None;
                    };
                    let Some(hi) = *max else {
                        self.fail("unbounded goto/non-consecutive repetition");
                        return None;
                    };
                    let lo = (*min).max(1);
                    if hi > 16 {
                        let (en, ex) = (g.node(), g.node());
                        g.entries.push(en);
                        g.boxes.push((
                            en,
                            ex,
                            BoxKind::Goto {
                                expr: *e,
                                nonconsec: *kind == RepKind::NonConsec,
                                lo,
                                hi,
                            },
                        ));
                        return Some(Frag {
                            entry: en,
                            exit: ex,
                        });
                    }
                    let b = self.lw.sampled_bit(*e);
                    let nb = self.lw.b.un(UnOp::LogNot, b);
                    let exit = g.node();
                    let mut entry = None;
                    let mut prev_x: Option<u32> = None;
                    let mut last_x = None;
                    for i in 1..=hi {
                        let w = g.node();
                        let x = g.node();
                        if entry.is_none() {
                            entry = Some(w);
                            g.entries.push(w);
                        }
                        if let Some(p) = prev_x {
                            g.tick(p, w, None);
                        }
                        g.tick(w, w, Some(nb));
                        g.link(w, x, Some(b));
                        if i >= lo {
                            if *kind == RepKind::Goto {
                                g.link(x, exit, None);
                            } else {
                                // `b[=n]`: any number of non-`b` ticks may follow the last one.
                                g.link(x, exit, None);
                                let y = g.node();
                                g.tick(x, y, None);
                                g.link(y, exit, Some(nb));
                                g.tick(y, y, Some(nb));
                            }
                        }
                        prev_x = Some(x);
                        last_x = Some(x);
                    }
                    let _ = last_x;
                    Some(Frag {
                        entry: entry?,
                        exit,
                    })
                }
            },
            Seq::Clocked(..) => {
                self.fail(
                    "a clocking event inside this sequence operator (IEEE 1800-2023 16.13.1)",
                );
                None
            }
            Seq::Or(a, b) => {
                // Both branches are entered at the age the `or` is entered at.
                let mut parts = Vec::new();
                self.entry_age = ea;
                let fa = self.build(g, a);
                let xa = self.exit_age;
                if let Some(f) = fa {
                    parts.push(f);
                }
                self.entry_age = ea;
                let fb = self.build(g, b);
                let xb = self.exit_age;
                if let Some(f) = fb {
                    parts.push(f);
                }
                let f = self.alt(g, parts);
                self.exit_age = if xa == xb { xa } else { None };
                f
            }
            Seq::Match(inner, items) => {
                // An `inout` local formal is initialised where its instance is entered.
                let at0 = self.abs_age(ea);
                for it in items.iter().filter(|i| i.kind == MatchKind::Pre) {
                    if let Some(v) = it.var {
                        self.bind_local(v, it.left, it.rhs, at0);
                    }
                }
                self.entry_age = ea;
                let f = self.build(g, inner)?;
                let at = {
                    let ex = self.exit_age;
                    self.abs_age(ex)
                };
                for MatchItem {
                    var,
                    rhs,
                    left,
                    kind,
                } in items
                {
                    if *kind == MatchKind::Pre {
                        continue;
                    }
                    match var {
                        Some(var) => self.bind_local_op(*var, *left, *rhs, at, kind),
                        // 16.11: a subroutine call runs at each match, after the end point.
                        None => g.calls.push((f.exit, *rhs, at)),
                    }
                }
                Some(f)
            }
            Seq::And(..)
            | Seq::Intersect(..)
            | Seq::Throughout(..)
            | Seq::FirstMatch(..)
            | Seq::Within(..) => {
                let (e, x) = (g.node(), g.node());
                g.boxes.push((e, x, BoxKind::Composite(s, ea)));
                Some(Frag { entry: e, exit: x })
            }
        }
    }

    // ---- matcher ------------------------------------------------------------------------

    /// Run the sequence `s` for one tick.
    ///
    /// `seed` is the `w`-wide vector of attempts that enter `s` at this tick. `kill` drops all
    /// threads of an attempt once it matches (`first_match`, and a sequence used as a property,
    /// which is satisfied by its first match). `guard` must hold at every tick of every thread
    /// (`throughout`).
    pub(crate) fn matcher_top(
        &mut self,
        s: &Seq<'d>,
        w: u32,
        seed: ValueId,
        kill: bool,
    ) -> Option<MOut> {
        self.merged = latency(s).is_none();
        self.cur_w = w;
        self.entry_age_next = Some(0);
        self.matcher(s, w, seed, kill, None)
    }

    fn matcher(
        &mut self,
        s: &Seq<'d>,
        w: u32,
        seed: ValueId,
        kill: bool,
        guard: Option<ValueId>,
    ) -> Option<MOut> {
        let mut g = Graph::default();
        self.entry_age = self.entry_age_next.take();
        let f = self.build(&mut g, s);
        self.top_exit_age = self.exit_age;
        let (mut w, mut seed) = (w, seed);
        // Counting mode: a merged graph of plain nodes carries the number of attempts at each node
        // (IEEE 1800-2023 16.14: each attempt's match is its own).
        let counting = std::mem::take(&mut self.count_req)
            && self.merged
            && guard.is_none()
            && g.boxes.is_empty()
            && g.rings.is_empty()
            && g.ranges.is_empty()
            && g.vlinks.is_empty()
            && g.vticks.is_empty();
        if counting {
            w = CNT_W;
            seed = self.lw.b.zext(seed, w);
            self.cnt = true;
        }
        let Some(f) = f else {
            // No non-empty match: nothing ever matches.
            let z = self.zero(w);
            return Some(MOut {
                m: z,
                alive: z,
                cont: z,
            });
        };
        self.run(g, f, w, seed, kill, guard)
    }

    fn run<'q>(
        &mut self,
        g: Graph<'q, 'd>,
        f: Frag,
        w: u32,
        seed: ValueId,
        kill: bool,
        guard: Option<ValueId>,
    ) -> Option<MOut> {
        let n = g.n as usize;
        let gmask = guard.map(|c| self.mask(c, w));
        // Registered state of nodes that have an incoming tick edge.
        let mut reg: Vec<Option<(VarId, ValueId)>> = vec![None; n];
        let tick_targets: Vec<u32> = g
            .ticks
            .iter()
            .map(|t| t.1)
            .chain(g.vticks.iter().map(|t| t.1))
            .collect();
        for to in tick_targets {
            if reg[to as usize].is_none() {
                let tag = format!("n{to}_");
                reg[to as usize] = Some(self.state_var(&tag, w));
            }
        }
        // Rings: threads that entered `lo..=d` ticks ago and are at a fixed age leave now. Bit
        // `p` of a ring entered `p + 1` ticks ago, so its age is `k + p + 1`.
        let mut ring_state: Vec<(VarId, ValueId)> = Vec::new();
        let mut ring_out: Vec<(u32, ValueId)> = Vec::new();
        for &(_, to, d, lo, k) in &g.rings {
            let (var, rd) = self.state_var("ring", d);
            let sel = if lo == 1 {
                rd
            } else {
                let m = self.age_mask(d, lo - 1, Some(d - 1));
                self.and(rd, m)
            };
            let wide = if d == w { sel } else { self.lw.b.zext(sel, w) };
            let sh = self.lw.b.uint(32, u64::from(k + 1));
            let out = self.lw.b.bin(BinOp::Shl, wide, sh);
            ring_state.push((var, rd));
            ring_out.push((to, out));
        }
        // Level matrices: level `j - 1` holds the threads that entered `j` ticks ago.
        let mut range_state: Vec<(VarId, ValueId)> = Vec::new();
        for &(_, to, lo, hi) in &g.ranges {
            let tw = hi * w;
            let (var, rd) = self.state_var("rng", tw);
            let sel = self.age_mask(tw, (lo - 1) * w, Some(hi * w - 1));
            let held = self.and(rd, sel);
            let out = self.fold_levels(held, tw, w, hi);
            range_state.push((var, rd));
            ring_out.push((to, out));
        }
        // Link order (Kahn) with the box dependency entry -> exit.
        let mut indeg = vec![0u32; n];
        let mut succ: Vec<Vec<u32>> = vec![Vec::new(); n];
        for &(a, b, _) in &g.links {
            indeg[b as usize] += 1;
            succ[a as usize].push(b);
        }
        for &(a, b, _) in &g.vlinks {
            indeg[b as usize] += 1;
            succ[a as usize].push(b);
        }
        for &(a, b, _) in &g.boxes {
            indeg[b as usize] += 1;
            succ[a as usize].push(b);
        }
        let mut order = Vec::with_capacity(n);
        let mut stack: Vec<u32> = (0..n as u32).filter(|&v| indeg[v as usize] == 0).collect();
        while let Some(v) = stack.pop() {
            order.push(v);
            for &b in &succ[v as usize] {
                indeg[b as usize] -= 1;
                if indeg[b as usize] == 0 {
                    stack.push(b);
                }
            }
        }
        if order.len() != n {
            self.fail("cyclic zero-delay sequence");
            return None;
        }
        let mut inl: Vec<Vec<(u32, Option<ValueId>)>> = vec![Vec::new(); n];
        for &(a, b, c) in &g.links {
            inl[b as usize].push((a, c));
        }
        let mut box_at: Vec<Option<usize>> = vec![None; n];
        let mut box_of_exit: Vec<Option<usize>> = vec![None; n];
        for (i, (e, x, _)) in g.boxes.iter().enumerate() {
            box_at[*e as usize] = Some(i);
            box_of_exit[*x as usize] = Some(i);
        }
        let mut box_out: Vec<Option<ValueId>> = vec![None; g.boxes.len()];
        let mut extra_alive: Vec<ValueId> = Vec::new();
        let mut extra_cont: Vec<ValueId> = Vec::new();
        let mut act: Vec<Option<ValueId>> = vec![None; n];
        let mut raw: Vec<Option<ValueId>> = vec![None; n];
        for &v in &order {
            let mut terms: Vec<ValueId> = Vec::new();
            if let Some((_, r)) = reg[v as usize] {
                terms.push(r);
            }
            if v == f.entry {
                terms.push(seed);
            }
            for &(rt, ro) in &ring_out {
                if rt == v {
                    terms.push(ro);
                }
            }
            for &(a, b, mk) in &g.vlinks {
                if b == v
                    && let Some(au) = act[a as usize]
                {
                    terms.push(self.and(au, mk));
                }
            }
            for &(u, c) in &inl[v as usize] {
                let Some(au) = act[u as usize] else { continue };
                terms.push(match c {
                    Some(c) => {
                        let m = self.mask(c, w);
                        self.and(au, m)
                    }
                    None => au,
                });
            }
            if let Some(bi) = box_of_exit[v as usize]
                && let Some(o) = box_out[bi]
            {
                terms.push(o);
            }
            if terms.is_empty() {
                continue;
            }
            let mut a = self.combine(&terms, w);
            // A thread the guard kills is still alive at this tick: its attempt fails now.
            raw[v as usize] = Some(a);
            if let Some(gm) = gmask {
                a = self.and(a, gm);
            }
            act[v as usize] = Some(a);
            if let Some(bi) = box_at[v as usize] {
                let out = match &g.boxes[bi].2 {
                    BoxKind::Composite(sq, ea) => self.composite(sq, *ea, w, a, guard)?,
                    BoxKind::Goto {
                        expr,
                        nonconsec,
                        lo,
                        hi,
                    } => self.goto_box(*expr, *nonconsec, *lo, *hi, w, a)?,
                    BoxKind::Run { expr, lo, hi } => self.run_box(*expr, *lo, *hi, w, a, guard)?,
                    BoxKind::RunMat { expr, lo, hi } => {
                        self.run_mat_box(*expr, *lo, *hi, w, a, guard)?
                    }
                };
                box_out[bi] = Some(out.m);
                extra_alive.push(out.alive);
                extra_cont.push(out.cont);
            }
        }
        for &e in &g.entries {
            if let Some(a) = act[e as usize] {
                self.range_entries.push(a);
            }
        }
        for &(node, call, at) in &g.calls {
            if let Some(a) = act[node as usize] {
                let hit = self.any(a);
                // The call's arguments may read assertion local variables.
                let mut refs = Vec::new();
                Self::local_refs(call, &mut refs);
                let mut bound = Vec::new();
                for r in refs {
                    match self.local_value(r.id(), at, call.source_range()) {
                        Some(v) => {
                            self.lw.assert_locals.insert(r.id(), v);
                            bound.push(r.id());
                        }
                        None => self.failed = true,
                    }
                }
                self.lw.when(hit, |lw| {
                    lw.expr(call);
                });
                for id in bound {
                    self.lw.assert_locals.remove(&id);
                }
            }
        }
        let accept = act[f.exit as usize];
        let m = match accept {
            Some(a) => a,
            None => self.zero(w),
        };
        // Next registered state.
        let mut next: Vec<(usize, ValueId)> = Vec::new();
        let mut tin: Vec<Vec<ValueId>> = vec![Vec::new(); n];
        for &(a, b, c) in &g.ticks {
            let Some(au) = act[a as usize] else { continue };
            tin[b as usize].push(match c {
                Some(c) => {
                    let mk = self.mask(c, w);
                    self.and(au, mk)
                }
                None => au,
            });
        }
        for &(a, b, mk) in &g.vticks {
            let Some(au) = act[a as usize] else { continue };
            tin[b as usize].push(self.and(au, mk));
        }
        // Ring inputs: the bit of age `k` entering this tick.
        let mut ring_next: Vec<(usize, ValueId, u32, u32, u32)> = Vec::new();
        for (i, &(from, _, d, lo, k)) in g.rings.iter().enumerate() {
            let Some(af) = act[from as usize] else {
                continue;
            };
            let at = self.lw.b.uint(32, u64::from(k));
            let bit = self.lw.b.extract(af, at, 1);
            let (_, rd) = ring_state[i];
            let one = self.lw.b.uint(32, 1);
            let sh = self.lw.b.bin(BinOp::Shl, rd, one);
            let nb = if d == 1 { bit } else { self.lw.b.zext(bit, d) };
            let mut nxt = self.or(sh, nb);
            // `throughout`: a thread in flight dies at the first tick the guard does not hold.
            if let Some(g) = guard {
                let gm = self.mask(g, d);
                nxt = self.and(nxt, gm);
            }
            ring_next.push((i, nxt, d, lo, k));
        }
        // Level matrix inputs: every level moves up one, the entering threads fill level 0, and
        // every thread gets one tick older.
        let mut range_next: Vec<(usize, ValueId, u32)> = Vec::new();
        for (i, &(from, _, _, hi)) in g.ranges.iter().enumerate() {
            let Some(af) = act[from as usize] else {
                continue;
            };
            let tw = hi * w;
            let (_, rd) = range_state[i];
            let wsh = self.lw.b.uint(32, u64::from(w));
            let up = self.lw.b.bin(BinOp::Shl, rd, wsh);
            let inj = self.lw.b.zext(af, tw);
            let raw = self.or(up, inj);
            let mut nxt = if self.merged {
                raw
            } else {
                let one = self.lw.b.uint(32, 1);
                let sh = self.lw.b.bin(BinOp::Shl, raw, one);
                let a0 = self.age0_levels(tw, w, hi);
                let na0 = self.not(a0);
                self.and(sh, na0)
            };
            if let Some(g) = guard {
                let gm = self.mask(g, tw);
                nxt = self.and(nxt, gm);
            }
            range_next.push((i, nxt, hi));
        }
        let keep = if kill && !self.merged {
            let ma = self.age(m, w);
            Some(self.not(ma))
        } else {
            None
        };
        // A matched attempt loses its threads still in flight over a delay range (the ring bit
        // `p` is the attempt that is `k + p + 1` ticks old at the next tick).
        for (i, mut nxt, d, lo, k) in ring_next {
            if lo < d
                && let Some(kp) = keep
            {
                let sh = self.lw.b.uint(32, u64::from(k + 1));
                let moved = self.lw.b.bin(BinOp::Shr, kp, sh);
                let km = if d == w {
                    moved
                } else {
                    self.lw.b.trunc(moved, d)
                };
                nxt = self.and(nxt, km);
            }
            self.writes.push((ring_state[i].0, nxt));
            // Threads in flight count as alive; their age is `k + position`.
            let kk = self.lw.b.uint(32, u64::from(k));
            let k1 = self.lw.b.uint(32, u64::from(k + 1));
            let rd = ring_state[i].1;
            let wide_old = if d == w { rd } else { self.lw.b.zext(rd, w) };
            let wide_new = if d == w { nxt } else { self.lw.b.zext(nxt, w) };
            let al = self.lw.b.bin(BinOp::Shl, wide_old, k1);
            let ct = self.lw.b.bin(BinOp::Shl, wide_new, kk);
            extra_alive.push(al);
            extra_cont.push(ct);
        }
        for (i, mut nxt, hi) in range_next {
            let tw = hi * w;
            if let Some(kp) = keep {
                let rep = self.rep_levels(kp, tw, w, hi);
                nxt = self.and(nxt, rep);
            }
            self.writes.push((range_state[i].0, nxt));
            let al = self.fold_levels(range_state[i].1, tw, w, hi);
            let folded = self.fold_levels(nxt, tw, w, hi);
            let ct = self.unage(folded, w);
            extra_alive.push(al);
            extra_cont.push(ct);
        }
        let mut regs_next: Vec<ValueId> = Vec::new();
        for v in 0..n {
            if reg[v].is_some() {
                let t = self.combine(&tin[v], w);
                let mut r = self.age(t, w);
                if let Some(k) = keep {
                    r = self.and(r, k);
                }
                next.push((v, r));
                regs_next.push(r);
            }
        }
        for (v, r) in next {
            if let Some((var, _)) = reg[v] {
                self.writes.push((var, r));
            }
        }
        let mut alive_terms: Vec<ValueId> = raw.iter().flatten().copied().collect();
        alive_terms.extend(extra_alive);
        let alive = self.or_all(&alive_terms, w);
        if let Some(gm) = gmask {
            let ngm = self.not(gm);
            let killed = self.and(alive, ngm);
            self.guard_kills.push(killed);
        }
        let ru = self.or_all(&regs_next, w);
        let mut cont = self.unage(ru, w);
        for c in extra_cont {
            cont = self.or(cont, c);
        }
        Some(MOut { m, alive, cont })
    }

    fn composite(
        &mut self,
        s: &Seq<'d>,
        ea: Option<u32>,
        w: u32,
        seed: ValueId,
        outer_guard: Option<ValueId>,
    ) -> Option<MOut> {
        match s {
            Seq::FirstMatch(inner) => {
                self.entry_age_next = ea;
                self.matcher(inner, w, seed, true, outer_guard)
            }
            Seq::Throughout(g, inner) => {
                let gb = self.lw.sampled_bit(*g);
                let gg = match outer_guard {
                    Some(o) => self.lw.b.bin(BinOp::LogAnd, o, gb),
                    None => gb,
                };
                // The guard also holds at the first tick, before any thread exists: the matcher
                // masks the seed, and an attempt it kills there fails at once.
                self.entry_age_next = ea;
                self.matcher(inner, w, seed, false, Some(gg))
            }
            Seq::Intersect(a, b) => {
                self.entry_age_next = ea;
                let oa = self.matcher(a, w, seed, false, outer_guard)?;
                self.entry_age_next = ea;
                let ob = self.matcher(b, w, seed, false, outer_guard)?;
                let m = self.and(oa.m, ob.m);
                let alive = self.or(oa.alive, ob.alive);
                let cont = self.or(oa.cont, ob.cont);
                Some(MOut { m, alive, cont })
            }
            Seq::And(a, b) => {
                self.entry_age_next = ea;
                let oa = self.matcher(a, w, seed, false, outer_guard)?;
                self.entry_age_next = ea;
                let ob = self.matcher(b, w, seed, false, outer_guard)?;
                let (ma, mb) = (oa.m, ob.m);
                let (lv, lr) = self.state_var("andL", w);
                let (rv, rr) = self.state_var("andR", w);
                let t1 = self.or(mb, rr);
                let x1 = self.and(ma, t1);
                let x2 = self.and(mb, lr);
                let m = self.or(x1, x2);
                let nl = self.or(lr, ma);
                let nl = self.age(nl, w);
                let nr = self.or(rr, mb);
                let nr = self.age(nr, w);
                self.writes.push((lv, nl));
                self.writes.push((rv, nr));
                let alive = self.or(oa.alive, ob.alive);
                let c0 = self.or(oa.cont, ob.cont);
                let cont = {
                    let ln = self.age(nl, w);
                    let rn = self.age(nr, w);
                    let l = self.unage(ln, w);
                    let r = self.unage(rn, w);
                    let lr2 = self.or(l, r);
                    self.or(c0, lr2)
                };
                Some(MOut { m, alive, cont })
            }
            Seq::Within(l, r) => {
                // `l within r` is `(1[*0:$] ##1 l ##1 1[*0:$]) intersect r`.
                let or_ = self.matcher(r, w, seed, false, outer_guard)?;
                let ol = self.within(l, r, w, seed)?;
                let m = self.and(ol.m, or_.m);
                let alive = self.or(ol.alive, or_.alive);
                let cont = self.or(ol.cont, or_.cont);
                Some(MOut { m, alive, cont })
            }
            _ => {
                self.fail("sequence operator");
                None
            }
        }
    }

    /// OR of the `n` levels (`w` bits each) of the matrix `v` into one `w`-bit vector.
    fn fold_levels(&mut self, v: ValueId, tw: u32, w: u32, n: u32) -> ValueId {
        let mut f = v;
        let mut step = 1u32;
        while step < n {
            let sh = self.lw.b.uint(32, u64::from(step * w));
            let moved = self.lw.b.bin(BinOp::Shr, f, sh);
            f = self.or(f, moved);
            step *= 2;
        }
        {
            let _ = tw;
            self.lw.b.trunc(f, w)
        }
    }

    /// The `w`-bit vector `v` repeated at every one of the `n` levels of a `tw`-bit matrix.
    fn rep_levels(&mut self, v: ValueId, tw: u32, w: u32, n: u32) -> ValueId {
        let mut p = self.lw.b.zext(v, tw);
        let mut len = 1u32;
        while len < n {
            let sh = self.lw.b.uint(32, u64::from(len * w));
            let up = self.lw.b.bin(BinOp::Shl, p, sh);
            p = self.or(p, up);
            len *= 2;
        }
        p
    }

    /// The matrix mask with a one at age 0 of every level.
    fn age0_levels(&mut self, tw: u32, w: u32, n: u32) -> ValueId {
        let mut p = self.lw.b.uint(tw, 1);
        let mut len = 1u32;
        while len < n {
            let sh = self.lw.b.uint(32, u64::from(len * w));
            let up = self.lw.b.bin(BinOp::Shl, p, sh);
            p = self.or(p, up);
            len *= 2;
        }
        p
    }

    /// `b[*lo:hi]` entered by the threads in `seed` (any ages). Level `j` of the state holds the
    /// threads that have seen `j + 1` consecutive ticks of `b`; the last count cannot continue.
    fn run_mat_box(
        &mut self,
        expr: sv_lang::Expression<'d>,
        lo: u32,
        hi: u32,
        w: u32,
        seed: ValueId,
        guard: Option<ValueId>,
    ) -> Option<MOut> {
        let b = self.lw.sampled_bit(expr);
        let (tw, sw) = (hi * w, (hi - 1) * w);
        let (rv, rr) = self.state_var("runm", sw);
        let wide = self.lw.b.zext(rr, tw);
        let wsh = self.lw.b.uint(32, u64::from(w));
        let up = self.lw.b.bin(BinOp::Shl, wide, wsh);
        let inj = self.lw.b.zext(seed, tw);
        let mut cand = self.or(up, inj);
        // `throughout`: a thread in flight dies at the first tick the guard does not hold.
        if let Some(g) = guard {
            let gm = self.mask(g, tw);
            cand = self.and(cand, gm);
        }
        let bm = self.mask(b, tw);
        let done = self.and(cand, bm);
        let low = self.lw.b.trunc(done, sw);
        let one = self.lw.b.uint(32, 1);
        let aged = self.lw.b.bin(BinOp::Shl, low, one);
        let a0 = self.age0_levels(sw, w, hi - 1);
        let na0 = self.not(a0);
        let nxt = self.and(aged, na0);
        self.writes.push((rv, nxt));
        let sel = self.age_mask(tw, (lo - 1) * w, Some(tw - 1));
        let hit = self.and(done, sel);
        let m = self.fold_levels(hit, tw, w, hi);
        let alive = self.fold_levels(cand, tw, w, hi);
        let nxt_wide = self.lw.b.zext(nxt, tw);
        let folded = self.fold_levels(nxt_wide, tw, w, hi);
        let cont = self.unage(folded, w);
        Some(MOut { m, alive, cont })
    }

    /// `b[*lo:hi]` entered by the (merged, one-bit) attempts in `seed`. Bit `j` of the state is
    /// "a thread has completed `j + 1` consecutive ticks of `b`"; for an unbounded count the top
    /// bit also keeps itself.
    fn run_box(
        &mut self,
        expr: sv_lang::Expression<'d>,
        lo: u32,
        hi: Bound,
        w: u32,
        seed: ValueId,
        guard: Option<ValueId>,
    ) -> Option<MOut> {
        let b = self.lw.sampled_bit(expr);
        let l = hi.unwrap_or(lo);
        let (rv, rr) = self.state_var("run", l);
        let one = self.lw.b.uint(32, 1);
        let up = self.lw.b.bin(BinOp::Shl, rr, one);
        let inj = self.lw.b.zext(seed, l);
        let mut cand = self.or(up, inj);
        if hi.is_none() {
            let top = self.age_mask(l, l - 1, Some(l - 1));
            let stay = self.and(rr, top);
            cand = self.or(cand, stay);
        }
        // `throughout`: a thread in flight dies at the first tick the guard does not hold.
        if let Some(g) = guard {
            let gm = self.mask(g, l);
            cand = self.and(cand, gm);
        }
        let bm = self.mask(b, l);
        let nxt = self.and(cand, bm);
        self.writes.push((rv, nxt));
        let sel = self.age_mask(l, lo - 1, Some(l - 1));
        let done = self.and(nxt, sel);
        let m1 = self.any(done);
        let alive1 = self.any(cand);
        let cont1 = self.any(nxt);
        Some(MOut {
            m: self.lift(m1, w),
            alive: self.lift(alive1, w),
            cont: self.lift(cont1, w),
        })
    }

    /// `b[->lo:hi]` (`nonconsec == false`) or `b[=lo:hi]` entered by the attempts in `seed`.
    fn goto_box(
        &mut self,
        expr: sv_lang::Expression<'d>,
        nonconsec: bool,
        lo: u32,
        hi: u32,
        w: u32,
        seed: ValueId,
    ) -> Option<MOut> {
        let b = self.lw.sampled_bit(expr);
        let nb = self.lw.b.un(UnOp::LogNot, b);
        let tw = hi * w;
        let (rv, rr) = self.state_var("goto", tw);
        let inj = self.lw.b.zext(seed, tw);
        let actw = self.or(rr, inj);
        let bm = self.mask(b, tw);
        let x = self.and(actw, bm);
        let nbm = self.not(bm);
        let wait = self.and(actw, nbm);
        let wsh = self.lw.b.uint(32, u64::from(w));
        let adv = self.lw.b.bin(BinOp::Shl, x, wsh);
        let raw = self.or(wait, adv);
        let nxt = if self.merged {
            raw
        } else {
            let one = self.lw.b.uint(32, 1);
            let sh = self.lw.b.bin(BinOp::Shl, raw, one);
            let a0 = self.age0_levels(tw, w, hi);
            let na0 = self.not(a0);
            self.and(sh, na0)
        };
        self.writes.push((rv, nxt));
        let sel = self.age_mask(tw, (lo - 1) * w, Some(hi * w - 1));
        let done = self.and(x, sel);
        let mut m = self.fold_levels(done, tw, w, hi);
        let mut alive = self.fold_levels(actw, tw, w, hi);
        let mut cont_raw = self.fold_levels(nxt, tw, w, hi);
        if nonconsec {
            let (yv, yr) = self.state_var("gotoy", w);
            let nbw = self.mask(nb, w);
            let tail = self.and(yr, nbw);
            let both = self.or(m, tail);
            let ny = self.age(both, w);
            self.writes.push((yv, ny));
            m = both;
            alive = self.or(alive, yr);
            cont_raw = self.or(cont_raw, ny);
        }
        let cont = self.unage(cont_raw, w);
        Some(MOut { m, alive, cont })
    }

    /// The matches of `1[*0:$] ##1 l ##1 1[*0:$]` for attempts seeded by `seed`.
    fn within(&mut self, l: &Seq<'d>, _r: &Seq<'d>, w: u32, seed: ValueId) -> Option<MOut> {
        let mut g = Graph::default();
        self.entry_age = None;
        let lf = self.build(&mut g, l)?;
        let (e, x) = (g.node(), g.node());
        let p = g.node();
        g.link(e, lf.entry, None);
        g.tick(e, p, None);
        g.tick(p, p, None);
        g.link(p, lf.entry, None);
        g.link(lf.exit, x, None);
        let q = g.node();
        g.tick(lf.exit, q, None);
        g.tick(q, q, None);
        g.link(q, x, None);
        let f = Frag { entry: e, exit: x };
        self.run(g, f, w, seed, false, None)
    }
}
