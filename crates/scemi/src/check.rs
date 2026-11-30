// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pipe protocol checker: it watches the [`Step`] records of one pipe and reports the rules of [`PipeRule`].
//!
//! The checker keeps its own shadow of what the producer sent (so data order, eom handling, data shaping and visibility are checked
//! against what was *asked* of the pipe, not against what the engine stored) and recomputes the Figure 5.11 action of every step from
//! the counts before comparing the outcome with the literal table in [`crate::fig511`].

use crate::fig511;
use crate::pipe::{Action, Op, Pipe, State, Step, Vis};
use crate::rules::{PipeRule, Violations};
use std::collections::VecDeque;

/// Per pipe checker state.
#[derive(Debug)]
pub struct PipeChecker {
    who: String,
    vis: Vis,
    cap: usize,
    thr: usize,
    bpe: usize,
    shadow: VecDeque<(Vec<u8>, bool)>,
    expect_auto: bool,
}

impl PipeChecker {
    pub fn new(who: &str, pipe: &Pipe) -> PipeChecker {
        PipeChecker {
            who: who.to_string(),
            vis: pipe.vis(),
            cap: pipe.capacity(),
            thr: pipe.threshold(),
            bpe: pipe.bytes_per_element(),
            shadow: VecDeque::new(),
            expect_auto: false,
        }
    }

    /// Elements the checker believes are in the pipe.
    pub fn shadow_len(&self) -> usize {
        self.shadow.len()
    }

    /// Check one step at simulation time `t` (ps).
    pub fn observe(&mut self, s: &Step, t: u64, out: &mut Violations) {
        if self.expect_auto {
            self.expect_auto = false;
            if !(s.op == Op::TryFlush && s.auto) {
                out.push(PipeRule::AutoFlush, t, &self.who, "a send with eom on an autoflush pipe was not followed by a flush".into());
            }
        }
        match s.op {
            Op::TrySend => self.send(s, t, out),
            Op::TryReceive => self.receive(s, t, out),
            Op::TryFlush => self.flush(s, t, out),
            Op::CanSend => {}
            Op::CanReceive => self.can_receive(s, t, out),
        }
    }

    /// At the end of a run: an autoflush that never came.
    pub fn finish(&mut self, t: u64, out: &mut Violations) {
        if self.expect_auto {
            self.expect_auto = false;
            out.push(PipeRule::AutoFlush, t, &self.who, "a send with eom on an autoflush pipe was never followed by a flush".into());
        }
    }

    fn fig(&self, s: &Step, derived: Action, t: u64, out: &mut Violations) {
        if s.action != Some(derived) {
            out.push(
                PipeRule::Fig511,
                t,
                &self.who,
                format!("{:?} took action {:?} but the counts (req {}, done {}, before {}, after {}) are {:?}", s.op, s.action, s.req, s.done, s.count_before, s.count_after, derived),
            );
            return;
        }
        match fig511::expect(self.vis, s.from, derived) {
            None => out.push(PipeRule::Fig511, t, &self.who, format!("action {:?} cannot occur in state {:?} ({:?} visibility)", derived, s.from, self.vis)),
            Some((to, n)) => {
                if to != s.to || n != s.notify {
                    out.push(
                        PipeRule::Fig511,
                        t,
                        &self.who,
                        format!("{:?} in {:?}: figure gives {:?} notify {:?}, pipe went to {:?} notify {:?}", derived, s.from, to, n, s.to, s.notify),
                    );
                }
            }
        }
    }

    fn send(&mut self, s: &Step, t: u64, out: &mut Violations) {
        // what the producer asked for, element by element
        for (i, el) in s.payload.chunks(self.bpe).enumerate() {
            self.shadow.push_back((el.to_vec(), s.eoms.get(i).copied().unwrap_or(false)));
        }
        if crate::mutation::off("capacity", s.count_after as i64) > self.cap as i64 {
            out.push(PipeRule::Capacity, t, &self.who, format!("{} elements in a pipe of capacity {}", s.count_after, self.cap));
        }
        if crate::mutation::off("full_zero", s.count_before as i64) >= self.cap as i64 && s.done > 0 {
            out.push(PipeRule::FullZero, t, &self.who, format!("try_send on a full pipe ({} elements) accepted {}", s.count_before, s.done));
        }
        let derived = if s.done < s.req {
            Action::SendFails
        } else if s.count_after >= self.cap {
            Action::Fills
        } else if s.count_after >= self.thr {
            Action::AddsGe
        } else {
            Action::Adds
        };
        self.fig(s, derived, t, out);
        if s.autoflush && s.eom && s.done == s.req && s.count_after > 0 {
            self.expect_auto = true;
        }
    }

    fn receive(&mut self, s: &Step, t: u64, out: &mut Violations) {
        let k = s.done;
        // visibility
        if self.vis == Vis::Deferred && s.from.producer_side() && k > 0 {
            out.push(PipeRule::DeferVis, t, &self.who, format!("{k} element(s) received in {:?} before a notification", s.from));
        }
        let mut exp_k = 0;
        let mut ended = false;
        while exp_k < s.req.min(self.shadow.len()) {
            exp_k += 1;
            if self.shadow[exp_k - 1].1 {
                ended = true;
                break;
            }
        }
        if self.vis == Vis::Immediate && k < exp_k {
            out.push(PipeRule::ImmVis, t, &self.who, format!("{} element(s) are in the pipe but only {k} were delivered", exp_k));
        }
        // data, eom and shaping against the shadow
        let mut order_bad = false;
        let mut eom_bad = false;
        for i in 0..k {
            let Some((d, e)) = self.shadow.get(i) else {
                order_bad = true;
                break;
            };
            if s.payload.chunks(self.bpe).nth(i) != Some(d.as_slice()) {
                order_bad = true;
            }
            if s.eoms.get(i).copied().unwrap_or(false) != *e {
                eom_bad = true;
            }
            if i + 1 < k && *e {
                out.push(PipeRule::Shape, t, &self.who, format!("element {i} carries an eom but the receive went on to element {}", i + 1));
            }
        }
        let last_shadow_eom = k > 0 && self.shadow.get(k - 1).is_some_and(|x| x.1);
        if s.eom != last_shadow_eom {
            eom_bad = true;
        }
        if order_bad {
            out.push(PipeRule::Order, t, &self.who, "received data differ from the data sent".into());
        }
        if eom_bad {
            out.push(PipeRule::Eom, t, &self.who, format!("eom output {} but the last delivered element was sent with eom {}", s.eom, last_shadow_eom));
        }
        let satisfied = k == s.req || (k > 0 && last_shadow_eom);
        let _ = (ended, exp_k);
        for _ in 0..k.min(self.shadow.len()) {
            self.shadow.pop_front();
        }
        let after = s.count_before.saturating_sub(k);
        let derived = if !satisfied {
            Action::RecvFails
        } else if after == 0 {
            Action::Empties
        } else if self.cap - after >= self.thr {
            Action::RemovesGe
        } else {
            Action::Removes
        };
        self.fig(s, derived, t, out);
    }

    fn flush(&mut self, s: &Step, t: u64, out: &mut Violations) {
        let empty = s.count_before == 0;
        if s.flushed != empty {
            out.push(PipeRule::FlushDone, t, &self.who, format!("try_flush returned {} with {} element(s) in the pipe", s.flushed, s.count_before));
        }
        if empty {
            return;
        }
        self.fig(s, Action::Flush, t, out);
    }

    fn can_receive(&mut self, s: &Step, t: u64, out: &mut Violations) {
        if self.vis == Vis::Deferred && s.from.producer_side() && s.done > 0 {
            out.push(PipeRule::DeferVis, t, &self.who, format!("can_receive shows {} element(s) in {:?}", s.done, s.from));
        }
        if self.vis == Vis::Immediate && s.done != self.shadow.len() {
            out.push(PipeRule::ImmVis, t, &self.who, format!("can_receive shows {} of {} element(s)", s.done, self.shadow.len()));
        }
    }
}

/// State name for messages.
pub fn state_name(s: State) -> &'static str {
    match s {
        State::EmptyBuffering => "Empty/Buffering",
        State::FullBuffering => "Full/Buffering",
        State::EmptyPendingReceive => "Empty/Pending Receive",
        State::FullPendingSend => "Full/Pending Send",
        State::Flush => "Flush",
    }
}
