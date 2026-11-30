// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controlled clocks (5.2.4, 5.2.5): the schedule of a `SceMiClockPort`, the engine that gates it with `ReadyForCclock`
//! ("just in time" clock control, controlled time), and the monitor that checks what the hardware side actually did.
//!
//! Time is counted in uclock cycles. Edge `e` is the e-th uclock rising edge (edge 0 the first). Defined here:
//!
//! * edges 0 and 1: Creset low, Ureset high; Creset rises at edge 2 (5.2.4.4: "one or more uclock cycles later");
//! * Creset stays high for `reset_len` edges, the smallest length in which every clock has had its `ResetCycles` active edges
//!   forced by its own schedule (so the duration is at least the longest `ResetCycles`, as 5.2.4.4 requires);
//! * the first edge with Creset low is the point of alignment (5.2.4.5): tick 0 of every clock; Ureset is high through it and low
//!   from the next edge (it spans the longest Creset, 5.2.5.2);
//! * a clock with ratio `N/D`, `DutyHi`/`DutyLo`/`Phase` (all in units of `T = DutyHi + DutyLo`) has its n-th rising edge in the tick
//!   `floor((n*T + Phase) * N / (D*T))` and its n-th falling edge in the tick `floor((n*T + Phase + DutyHi) * N / (D*T))`, so every
//!   edge falls on a uclock edge; the clock is low until its first rising edge. A posedge active don't care clock (`DutyHi = 0`)
//!   has only rising edges; a negedge active don't care clock (`DutyLo = 0`) only falling edges, at the ticks of the rising formula;
//! * ticks advance only when no due edge is disabled (controlled time): a due edge of a clock with some `ReadyForCclock` (rising)
//!   or `ReadyForCclockNegEdge` (falling) low at the sampling edge is disabled, and then every edge of every clock is disabled
//!   for that uclock cycle (just in time: faster clocks run until the tick in which the slow edge is due);
//! * `ReadyForCclock` sampled at uclock edge `e - 1` gates the cclock edge at uclock edge `e`, so `CclockEnabled`, which is driven
//!   half a uclock after the edge that sampled the readies, announces the edge of the next uclock edge (5.2.5.2);
//! * the cycle stamp of a message that moves at uclock edge `e` is the number of ticks taken up to and including edge `e`
//!   (0 while Creset is high, 1 at the point of alignment, 5.4.5.2).

use crate::rules::{MacroRule, Violations};

/// Which edges of a clock the user cares about (5.2.4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    Both,
    /// `DutyHi = 0`: posedge active don't care duty cycle.
    PosOnly,
    /// `DutyLo = 0`: negedge active don't care duty cycle.
    NegOnly,
}

/// The parameters of a `SceMiClockPort`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockSpec {
    pub name: String,
    pub num: u32,
    pub ratio_num: u32,
    pub ratio_den: u32,
    pub duty_hi: u32,
    pub duty_lo: u32,
    pub phase: u32,
    pub reset_cycles: u32,
}

impl ClockSpec {
    /// The macro's defaults (5.2.4.1): ratio 1/1, don't care duty cycle 0/100, phase 0, 8 reset cycles.
    pub fn default_for(name: &str, num: u32) -> ClockSpec {
        ClockSpec { name: name.into(), num, ratio_num: 1, ratio_den: 1, duty_hi: 0, duty_lo: 100, phase: 0, reset_cycles: 8 }
    }
    pub fn care(&self) -> Care {
        if self.duty_hi == 0 {
            Care::PosOnly
        } else if self.duty_lo == 0 {
            Care::NegOnly
        } else {
            Care::Both
        }
    }
    fn total(&self) -> u128 {
        u128::from(self.duty_hi) + u128::from(self.duty_lo)
    }
    /// The tick of the n-th edge of the formula with `extra` units added to the phase.
    fn edge_tick(&self, n: u64, extra: u32) -> u64 {
        let t = self.total();
        let (rn, rd) = (u128::from(self.ratio_num), u128::from(self.ratio_den));
        (((u128::from(n) * t + u128::from(self.phase) + u128::from(extra)) * rn) / (rd * t)) as u64
    }
    fn is_edge_tick(&self, tick: u64, extra: u32) -> bool {
        let (rn, rd) = (u128::from(self.ratio_num), u128::from(self.ratio_den));
        let n0 = (u128::from(tick) * rd / rn) as u64;
        (n0.saturating_sub(2)..=n0 + 2).any(|n| self.edge_tick(n, extra) == tick)
    }
    /// Is a rising edge due in tick `tick` (a clock with `NegOnly` care has none)?
    pub fn rise_due(&self, tick: u64) -> bool {
        self.care() != Care::NegOnly && self.is_edge_tick(tick, 0)
    }
    /// Is a falling edge due in tick `tick` (a clock with `PosOnly` care has none)?
    pub fn fall_due(&self, tick: u64) -> bool {
        match self.care() {
            Care::PosOnly => false,
            Care::NegOnly => self.is_edge_tick(tick, 0),
            Care::Both => self.is_edge_tick(tick, self.duty_hi),
        }
    }
    /// Active edges (rising for `PosOnly` and `Both`, falling for `NegOnly`) in ticks `0..len`.
    pub fn active_edges_before(&self, len: u64) -> u64 {
        (0..len).filter(|t| if self.care() == Care::NegOnly { self.fall_due(*t) } else { self.rise_due(*t) }).count() as u64
    }
    /// The elaboration checks on the parameters (rules ClkPhase and ClkRatio).
    pub fn validate(&self) -> Vec<(MacroRule, String)> {
        use crate::mutation::off;
        let mut v = Vec::new();
        if off("clk_phase", i64::from(self.phase)) >= i64::from(self.duty_hi) + i64::from(self.duty_lo) {
            crate::rules::note(&mut v, MacroRule::ClkPhase, format!("clock {}: Phase {} >= DutyHi {} + DutyLo {}", self.name, self.phase, self.duty_hi, self.duty_lo));
        }
        if self.ratio_num == 0 || self.ratio_den == 0 {
            crate::rules::note(&mut v, MacroRule::ClkRatio, format!("clock {}: ratio {}/{} has a zero term", self.name, self.ratio_num, self.ratio_den));
        } else if off("clk_ratio_fast", i64::from(self.ratio_num)) < i64::from(self.ratio_den) {
            crate::rules::note(&mut v, MacroRule::ClkRatio, format!("clock {}: ratio {}/{} is faster than the 1/1 clock", self.name, self.ratio_num, self.ratio_den));
        } else if self.care() == Care::Both && off("clk_ratio_half", i64::from(self.ratio_num)) < 2 * i64::from(self.ratio_den) {
            crate::rules::note(
                &mut v,
                MacroRule::ClkRatio,
                format!("clock {}: a clock with both edges specified is at most half the uclock frequency (ratio {}/{} < 2/1)", self.name, self.ratio_num, self.ratio_den),
            );
        }
        v
    }
}

/// The smallest Creset length (uclock edges) in which every clock gets its `ResetCycles` active edges.
pub fn min_reset_len(specs: &[ClockSpec]) -> u64 {
    let mut len = 1;
    // (bounded: a clock with a rejected ratio or phase may never get its edges; the linker error is the diagnosis)
    while len < 1 << 10 && specs.iter().any(|s| s.active_edges_before(len) < u64::from(s.reset_cycles)) {
        len += 1;
    }
    len
}

/// The Creset length used: `min_reset_len`, extended so that the last edge of Creset is no rising edge of a clock with both edges.
pub fn reset_len(specs: &[ClockSpec]) -> u64 {
    let mut len = min_reset_len(specs);
    // the last edge of Creset leaves a clock that specifies both edges low (see `ClockEngine::plan`): it must not be a rising edge
    while len < 1 << 10 && specs.iter().any(|s| s.care() == Care::Both && s.rise_due(len - 1)) {
        len += 1;
    }
    len
}

/// Faults of the engine (the checker self test of a real run, `+SCEMI_MI_FAULT=<name>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockFault {
    None,
    /// Creset one edge shorter than the forced edges need.
    ShortReset,
    /// Creset asserted again after the point of alignment.
    ResetAgain,
    /// ReadyForCclock is honoured while Creset is asserted (edges are not forced).
    ReadyInReset,
    /// Edges are enabled although a ReadyForCclock is low.
    IgnoreReady,
    /// The stall comes one tick before the due edge instead of just in time.
    StallEarly,
    /// Only the clocks whose ready is low stop; the others keep running.
    PartialStop,
    /// CclockNegEdgeEnabled of a posedge active don't care clock (and the dual) is reported.
    CareFlags,
    /// The cycle stamp of a message is one too high.
    StampPlusOne,
}

/// What the infrastructure drives for one uclock edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClockPlan {
    pub creset: bool,
    pub ureset: bool,
    /// Per clock: `CclockEnabled` / `CclockNegEdgeEnabled` of this edge.
    pub en_pos: Vec<bool>,
    pub en_neg: Vec<bool>,
    /// Per clock: the cclock level after this edge (for clocks that specify both edges).
    pub lvl: Vec<bool>,
    pub stalled: bool,
    /// Ticks taken up to and including this edge.
    pub stamp: u64,
    /// Is this edge the point of alignment?
    pub alignment: bool,
}

/// The clock engine of the infrastructure.
pub struct ClockEngine {
    specs: Vec<ClockSpec>,
    len: u64,
    ticks: u64,
    lvl: Vec<bool>,
    pub fault: ClockFault,
}

impl ClockEngine {
    pub fn new(specs: Vec<ClockSpec>, fault: ClockFault) -> ClockEngine {
        let len = reset_len(&specs);
        let n = specs.len();
        ClockEngine { specs, len, ticks: 0, lvl: vec![false; n], fault }
    }
    pub fn specs(&self) -> &[ClockSpec] {
        &self.specs
    }
    /// The Creset length the engine uses.
    pub fn creset_len(&self) -> u64 {
        if self.fault == ClockFault::ShortReset { min_reset_len(&self.specs).saturating_sub(1).max(1) } else { self.len }
    }
    /// The edge of the point of alignment.
    pub fn alignment_edge(&self) -> u64 {
        2 + self.creset_len()
    }
    /// Plan edge `e` (called once per edge, in order). `gate(i)` gives the AND of the `ReadyForCclock` and the
    /// `ReadyForCclockNegEdge` samples of the controls of clock `i` (true when it has none).
    pub fn plan(&mut self, e: u64, gate: &dyn Fn(usize) -> (bool, bool)) -> ClockPlan {
        let n = self.specs.len();
        let mut p = ClockPlan {
            creset: false,
            ureset: e <= self.alignment_edge(),
            en_pos: vec![false; n],
            en_neg: vec![false; n],
            lvl: self.lvl.clone(),
            stalled: false,
            stamp: 0,
            alignment: e == self.alignment_edge(),
        };
        if e < 2 {
            return p;
        }
        let align = self.alignment_edge();
        if e < align {
            // Creset: the edges are forced by the schedule
            p.creset = true;
            let tau = e - 2;
            for i in 0..n {
                let (gp, gn) = gate(i);
                let s = &self.specs[i];
                let (dp, dn) = (s.rise_due(tau), s.fall_due(tau));
                let hold = self.fault == ClockFault::ReadyInReset && ((dp && !gp) || (dn && !gn));
                p.en_pos[i] = dp && !hold;
                p.en_neg[i] = dn && !hold;
            }
            self.apply_levels(&mut p);
            if e + 1 == self.alignment_edge() {
                // the last edge of Creset leaves every clock low, so the point of alignment is a rising edge (defined here)
                for l in self.lvl.iter_mut() {
                    *l = false;
                }
                p.lvl = self.lvl.clone();
            }
            return p;
        }
        if self.fault == ClockFault::ResetAgain && e == align + 20 {
            p.creset = true;
            return p;
        }
        let tau = self.ticks;
        let mut stall = false;
        let mut gated = vec![false; n];
        for (i, g) in gated.iter_mut().enumerate() {
            // the readies sampled while Creset was asserted do not gate the point of alignment (5.2.4.4)
            let (gp, gn) = if p.alignment { (true, true) } else { gate(i) };
            let s = &self.specs[i];
            let early = self.fault == ClockFault::StallEarly && ((s.rise_due(tau + 1) && !gp) || (s.fall_due(tau + 1) && !gn));
            if (s.rise_due(tau) && !gp) || (s.fall_due(tau) && !gn) || early {
                *g = true;
                stall = true;
            }
        }
        if self.fault == ClockFault::IgnoreReady {
            stall = false;
        }
        p.stalled = stall;
        for (i, g) in gated.iter().enumerate() {
            let s = &self.specs[i];
            let blocked = if self.fault == ClockFault::PartialStop { *g } else { stall };
            p.en_pos[i] = s.rise_due(tau) && !blocked;
            p.en_neg[i] = s.fall_due(tau) && !blocked;
        }
        if !stall || self.fault == ClockFault::PartialStop {
            self.ticks += 1;
        }
        self.apply_levels(&mut p);
        p.stamp = self.ticks;
        if self.fault == ClockFault::CareFlags {
            for i in 0..n {
                match self.specs[i].care() {
                    Care::PosOnly => p.en_neg[i] = true,
                    Care::NegOnly => p.en_pos[i] = true,
                    Care::Both => {}
                }
            }
        }
        p
    }
    fn apply_levels(&mut self, p: &mut ClockPlan) {
        for i in 0..self.specs.len() {
            if p.en_pos[i] {
                self.lvl[i] = true;
            }
            if p.en_neg[i] {
                self.lvl[i] = false;
            }
        }
        p.lvl = self.lvl.clone();
    }
}

/// What the monitor saw of one uclock edge (all as the hardware showed it, see `Infra`).
#[derive(Clone, Debug, Default)]
pub struct CycleObs {
    pub creset: bool,
    pub ureset: bool,
    /// Per clock, the AND over its controls of (ReadyForCclock, ReadyForCclockNegEdge) sampled at this edge.
    pub ready: Vec<(bool, bool)>,
    /// Per clock, the OR over its controls of (CclockEnabled, CclockNegEdgeEnabled) sampled at this edge.
    pub en: Vec<(bool, bool)>,
    /// Per clock, the physical cclock edges that coincided with this uclock edge: (rising, falling).
    pub edge: Vec<(bool, bool)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResetState {
    Pre,
    In,
    Post,
}

/// The clock monitor: an independent reference of 5.2.4 and 5.2.5, compared with the observations.
pub struct ClockMon {
    specs: Vec<ClockSpec>,
    state: ResetState,
    reset_start: u64,
    reset_edges: Vec<u64>,
    forced_missed: Vec<bool>,
    ticks: u64,
    prev_ready: Option<Vec<(bool, bool)>>,
    fired_stamp: u64,
    /// Ticks after each observed edge (for the stamp check).
    stamps: Vec<u64>,
    /// Clocks the monitor does not check (a duplicate ClockNum is a linker error, its behaviour is not defined).
    ignored: Vec<bool>,
}

impl ClockMon {
    pub fn new(specs: Vec<ClockSpec>) -> ClockMon {
        ClockMon {
            specs,
            state: ResetState::Pre,
            reset_start: 0,
            reset_edges: Vec::new(),
            forced_missed: Vec::new(),
            ticks: 0,
            prev_ready: None,
            fired_stamp: 0,
            stamps: Vec::new(),
            ignored: Vec::new(),
        }
    }
    /// Leave clock `i` out of the checks.
    pub fn ignore(&mut self, i: usize) {
        if self.ignored.len() <= i {
            self.ignored.resize(i + 1, false);
        }
        self.ignored[i] = true;
    }
    fn skip(&self, i: usize) -> bool {
        self.ignored.get(i).copied().unwrap_or(false)
    }
    /// The stamp a message that moved at edge `e` must carry.
    pub fn expected_stamp(&self, e: u64) -> u64 {
        self.stamps.get(e as usize).copied().unwrap_or(self.fired_stamp)
    }
    /// Check edge `e`.
    pub fn observe(&mut self, e: u64, t_ps: u64, o: &CycleObs, v: &mut Violations) {
        let n = self.specs.len();
        let skip: Vec<bool> = (0..n).map(|i| self.skip(i)).collect();
        self.stamps.push(if o.creset { 0 } else { self.ticks });
        if self.reset_edges.is_empty() {
            self.reset_edges = vec![0; n];
            self.forced_missed = vec![false; n];
        }
        // --- reset pattern
        match self.state {
            ResetState::Pre => {
                if o.creset {
                    if e == 0 {
                        v.push(MacroRule::ClkReset, t_ps, "creset", "Creset is high at the first uclock edge; it starts low (5.2.4.4)".into());
                    }
                    self.state = ResetState::In;
                    self.reset_start = e;
                }
            }
            ResetState::In => {}
            ResetState::Post => {
                if o.creset {
                    v.push(MacroRule::ClkReset, t_ps, "creset", "Creset asserted again after its falling edge (5.2.4.4: low for the rest of the run)".into());
                }
            }
        }
        if self.state == ResetState::In {
            if !o.ureset {
                v.push(MacroRule::ClkReset, t_ps, "ureset", "Ureset fell while Creset was still high (5.2.5.2: Ureset spans the longest Creset)".into());
            }
            if o.creset {
                let tau = e - self.reset_start;
                for i in (0..n).filter(|i| !skip[*i]) {
                    let s = &self.specs[i];
                    let (dp, dn) = (s.rise_due(tau), s.fall_due(tau));
                    let (rise, fall) = o.edge.get(i).copied().unwrap_or((false, false));
                    let active = if s.care() == Care::NegOnly { fall } else { rise };
                    let due = if s.care() == Care::NegOnly { dn } else { dp };
                    if due && !active {
                        self.forced_missed[i] = true;
                        v.push(MacroRule::ClkForced, t_ps, &s.name, format!("edge due at reset tick {tau} did not occur while Creset was asserted (5.2.4.4: forced regardless of ReadyForCclock)"));
                    }
                    if active {
                        self.reset_edges[i] += 1;
                    }
                }
            } else {
                // first edge with Creset low: the point of alignment
                for i in (0..n).filter(|i| !skip[*i]) {
                    if (self.reset_edges[i] as i64) < crate::mutation::off("reset_cycles", i64::from(self.specs[i].reset_cycles)) && !self.forced_missed[i] {
                        v.push(
                            MacroRule::ClkReset,
                            t_ps,
                            &self.specs[i].name,
                            format!("Creset lasted {} active edges of this clock, ResetCycles is {} (5.2.4.4)", self.reset_edges[i], self.specs[i].reset_cycles),
                        );
                    }
                }
                self.state = ResetState::Post;
            }
        }
        // --- aligned operation
        if self.state == ResetState::Post && !o.creset {
            let first = self.ticks == 0 && self.prev_ready.is_none();
            let gate = self.prev_ready.clone().unwrap_or_else(|| vec![(true, true); n]);
            let tau = self.ticks;
            let mut stall = false;
            let mut gated = vec![false; n];
            let mut due = vec![(false, false); n];
            for i in (0..n).filter(|i| !skip[*i]) {
                let s = &self.specs[i];
                due[i] = (s.rise_due(tau), s.fall_due(tau));
                let g = gate.get(i).copied().unwrap_or((true, true));
                if (due[i].0 && !g.0) || (due[i].1 && !g.1) {
                    gated[i] = true;
                    stall = true;
                }
            }
            // observed activity per clock: the flags and the physical edges
            let seen = |i: usize| -> ((bool, bool), (bool, bool)) {
                let care = self.specs[i].care();
                let (rise, fall) = o.edge.get(i).copied().unwrap_or((false, false));
                let en = o.en.get(i).copied().unwrap_or((false, false));
                (
                    (en.0 && care != Care::NegOnly, en.1 && care != Care::PosOnly),
                    (rise && care != Care::NegOnly, fall && care != Care::PosOnly),
                )
            };
            // some gated clock was stopped while another went on: the clocks did not stop in unison (4.4.4)
            let stopped_one = stall
                && (0..n).any(|i| {
                    let (f, p) = seen(i);
                    gated[i] && !(f.0 || f.1 || p.0 || p.1)
                });
            for i in (0..n).filter(|i| !skip[*i]) {
                let s = &self.specs[i];
                let care = s.care();
                let en_raw = o.en.get(i).copied().unwrap_or((false, false));
                // don't care duty cycles: the flag of the edge nobody cares about is always 0
                if (care == Care::PosOnly && en_raw.1) || (care == Care::NegOnly && en_raw.0) {
                    v.push(MacroRule::ClkDontCare, t_ps, &s.name, "the enabled flag of an edge the don't care duty cycle excludes was asserted (5.2.5.2)".into());
                }
                let (flags, phys) = seen(i);
                let exp = (due[i].0 && !stall && care != Care::NegOnly, due[i].1 && !stall && care != Care::PosOnly);
                for (src, got_pair) in [("CclockEnabled flag", flags), ("cclock edge", phys)] {
                    for (what, want, got) in [("rising", exp.0, got_pair.0), ("falling", exp.1, got_pair.1)] {
                        if want == got {
                            continue;
                        }
                        if want {
                            // an edge was due and every ready was up
                            if first && what == "rising" && src == "cclock edge" {
                                v.push(MacroRule::ClkAlign, t_ps, &s.name, "the rising edge of the point of alignment did not occur on the first uclock edge after Creset (5.2.4.5)".into());
                            } else {
                                v.push(MacroRule::ClkEnable, t_ps, &s.name, format!("{src} ({what}) missing although every ready was asserted (just in time, 5.2.5.2)"));
                            }
                        } else if stall && !gated[i] && stopped_one {
                            v.push(MacroRule::ClkStop, t_ps, &s.name, format!("{src} ({what}) went on while another clock's ready stopped controlled time (4.4.4)"));
                        } else {
                            v.push(MacroRule::ClkEnable, t_ps, &s.name, format!("{src} ({what}) enabled although a ReadyForCclock was low or no edge was due (5.2.5.2)"));
                        }
                    }
                }
            }
            self.prev_ready = Some(o.ready.clone());
            // controlled time advanced when it should, or when the hardware went on although it should have stopped
            let observed_any = (0..n).any(|i| {
                let (f, p) = seen(i);
                f.0 || f.1 || p.0 || p.1
            });
            // an edge was due and nothing happened: the hardware stopped controlled time, whatever the readies said
            let due_any = (0..n).any(|i| !skip[i] && {
                let care = self.specs[i].care();
                (due[i].0 && care != Care::NegOnly) || (due[i].1 && care != Care::PosOnly)
            });
            if if stall || due_any { observed_any } else { true } {
                self.ticks += 1;
            }
            self.fired_stamp = self.ticks;
            if let Some(last) = self.stamps.last_mut() {
                *last = self.ticks;
            }
        } else if self.state == ResetState::Post {
            // Creset reasserted: keep the readies up to date
            self.prev_ready = Some(o.ready.clone());
        } else {
            self.prev_ready = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_of_the_ratio_and_phase() {
        let mut s = ClockSpec::default_for("c", 1);
        s.ratio_num = 4;
        s.duty_hi = 25;
        s.duty_lo = 75;
        assert!(s.validate().is_empty());
        let rises: Vec<u64> = (0..9).filter(|t| s.rise_due(*t)).collect();
        let falls: Vec<u64> = (0..9).filter(|t| s.fall_due(*t)).collect();
        assert_eq!(rises, [0, 4, 8]);
        assert_eq!(falls, [1, 5]);
        s.phase = 50;
        assert_eq!((0..9).filter(|t| s.rise_due(*t)).collect::<Vec<_>>(), [2, 6]);
    }
}
