// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Property evaluation on top of the sequence matcher (`sva.rs`).
//!
//! A property is evaluated for the attempts that start at this tick (`start`). Its outcome at a
//! tick is merged over attempts, as Verilator's is: `matched` is "some attempt succeeds now",
//! `bads` are the attempts that fail now (one bit per age while the attempt length is bounded),
//! and `vacuous` is "an implication's single-cycle antecedent did not match".

use crate::sva::{latency, Eng, MAX_LATENCY};
use crate::sva_ast::{Bound, Prop};
use carc_ir::{BinOp, UnOp, ValueId};

pub(crate) struct Outcome {
    /// Some attempt completes successfully at this tick (a non-vacuous pass).
    pub matched: ValueId,
    /// Attempts that fail at this tick.
    pub bads: Vec<ValueId>,
    /// Attempts that pass vacuously at this tick.
    pub vacuous: Option<ValueId>,
    /// The property is an implication (Verilator reports its failures once per tick).
    pub implication: bool,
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

    pub(crate) fn prop_out(&mut self, p: &Prop<'d>, start: ValueId) -> Option<Outcome> {
        match p {
            Prop::Seq(s) | Prop::Strength { s, .. } => {
                let Some(w) = width_of(latency(s)) else {
                    self.fail("sequence longer than the supported attempt window");
                    return None;
                };
                let seed = self.lift(start, w);
                let o = self.matcher(s, w, seed, true, None)?;
                let matched = self.any(o.m);
                let bads = if w == 1 && latency(s).is_none() {
                    Vec::new()
                } else {
                    let nm = self.lw.b.un(UnOp::Not, o.m);
                    let nc = self.lw.b.un(UnOp::Not, o.cont);
                    let t = self.lw.b.bin(BinOp::And, o.alive, nm);
                    let fail = self.lw.b.bin(BinOp::And, t, nc);
                    self.age_bits(fail, w)
                };
                Some(Outcome {
                    matched,
                    bads,
                    vacuous: None,
                    implication: false,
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
                let oa = self.matcher(ante, wa, seed, false, None)?;
                let any_a = self.any(oa.m);
                let cstart = if *overlap {
                    any_a
                } else {
                    let (v, r) = self.state_var("nov", 1);
                    self.writes.push((v, any_a));
                    r
                };
                let inner = self.prop_out(cons, cstart)?;
                let vacuous = (wa == 1).then(|| self.lw.b.un(UnOp::LogNot, any_a));
                Some(Outcome {
                    matched: inner.matched,
                    bads: inner.bads,
                    vacuous,
                    implication: true,
                })
            }
            Prop::Not(q) => {
                let inner = self.prop_out(q, start)?;
                let mut fails = inner.bads.iter().copied();
                let first = fails.next();
                let any_fail = first.map(|f| fails.fold(f, |a, b| self.lw.b.bin(BinOp::LogOr, a, b)));
                let pass = match (any_fail, inner.vacuous) {
                    (Some(f), Some(v)) => Some(self.lw.b.bin(BinOp::LogOr, f, v)),
                    (Some(f), None) => Some(f),
                    (None, Some(v)) => Some(v),
                    (None, None) => None,
                };
                let matched = match pass {
                    Some(p) => p,
                    None => self.lw.b.uint(1, 0),
                };
                Some(Outcome {
                    matched,
                    bads: vec![inner.matched],
                    vacuous: None,
                    implication: false,
                })
            }
            _ => {
                self.fail("property operator");
                None
            }
        }
    }
}
