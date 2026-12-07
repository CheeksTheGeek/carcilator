// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The scheduled traffic gate control list of IEEE Std 802.1Q-2022 8.6.8.4 / 8.6.9: the Cycle Timer, List Execute and List Config state machines (Figures 8-19 to 8-21)
//! evaluated in closed form in picoseconds, the gate state of every traffic class at any time, the gate-close events the guard band is measured against, and the
//! configuration rules (`TSN-G6`..`TSN-G9`).
//!
//! Time is picoseconds on the PTP timescale; TimeInterval parameters are nanoseconds (Table 8-7) and are held here as picoseconds (x 1000). A TimeInterval of 0 executes as one tick, i.e.
//! 1 ns (8.6.9.2.1 a)). `Tick` is the 1 ns system clock function of 8.6.9.4.16; the granularity of an implementation is checked by `TSN-G9` (defined here).

use crate::mutation::lim;
use crate::rules::{GclRule, Log};
use periph::Ps;

pub const NS_PS: Ps = 1000;

/// A gate operation name (Table 8-7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpKind {
    SetGateStates,
    SetAndHoldMac,
    SetAndReleaseMac,
}

/// One entry of a gate control list: operation, GateState (bit n = traffic class n open) and TimeInterval in picoseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GateOp {
    pub kind: OpKind,
    pub states: u8,
    pub interval: Ps,
}

impl GateOp {
    pub fn set(states: u8, interval_ns: u64) -> GateOp {
        GateOp { kind: OpKind::SetGateStates, states, interval: interval_ns * NS_PS }
    }
    /// The ticks the List Execute state machine waits for this operation (a TimeInterval of 0 is taken as 1, 8.6.9.2.1 a)).
    pub fn eff_interval(&self) -> Ps {
        if self.interval == 0 { NS_PS } else { self.interval }
    }
}

/// An administrative or operational gate control list with its cycle parameters (8.6.9.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateList {
    /// AdminBaseTime / OperBaseTime (8.6.9.4.1).
    pub base: Ps,
    /// AdminCycleTime / OperCycleTime (8.6.9.4.3), exact in ps.
    pub cycle: Ps,
    /// AdminCycleTimeExtension (8.6.9.4.4) in ps.
    pub ext: Ps,
    /// AdminGateStates (8.6.9.4.5): the state before the first cycle starts.
    pub admin_states: u8,
    pub ops: Vec<GateOp>,
}

impl GateList {
    pub fn new(base: Ps, cycle: Ps, ops: Vec<GateOp>) -> GateList {
        GateList { base, cycle, ext: 0, admin_states: 0xFF, ops }
    }

    /// The offset from the cycle start at which operation `i` executes (the sum of the intervals before it).
    pub fn offset(&self, i: usize) -> Ps {
        self.ops[..i].iter().map(GateOp::eff_interval).sum()
    }

    /// The gate states `off` after a cycle start, without truncating the list at the cycle time (the last cycle before a configuration change may run on, Figure 8-19 STAGE_WAIT).
    pub fn state_in_cycle(&self, off: Ps) -> u8 {
        let mut st = self.admin_states;
        let mut t: Ps = 0;
        for op in &self.ops {
            if t > off {
                break;
            }
            st = op.states;
            t += op.eff_interval();
        }
        st
    }

    /// The operation executing `off` after a cycle start (None before the list has started or for an empty list).
    pub fn op_in_cycle(&self, off: Ps) -> Option<usize> {
        let mut t: Ps = 0;
        let mut cur = None;
        for (i, op) in self.ops.iter().enumerate() {
            if t > off {
                break;
            }
            cur = Some(i);
            t += op.eff_interval();
        }
        cur
    }

    /// Total time per cycle for which the gate of traffic class `tc` is open (GateOpenTime of 8.6.8.2 d)), the list truncated at the cycle time; the state of the last operation
    /// holds until the cycle ends.
    pub fn open_time(&self, tc: usize) -> Ps {
        let end = self.cycle;
        let mut open: Ps = 0;
        let mut st = self.admin_states;
        let mut t: Ps = 0;
        for op in &self.ops {
            if t >= end {
                break;
            }
            let next = (t + op.eff_interval()).min(end);
            st = op.states;
            if st >> tc & 1 == 1 {
                open += next - t;
            }
            t = next;
        }
        if t < end && st >> tc & 1 == 1 {
            open += end - t;
        }
        open
    }

    /// The configuration rules (`TSN-G6`..`TSN-G9`) against the capabilities of the port.
    pub fn check(&self, caps: &GclCaps, log: &mut Log<GclRule>) {
        if self.cycle == 0 {
            log.report(GclRule::CfgCycle, 0, "AdminCycleTime is zero".into());
        }
        if self.cycle > 0 && self.cycle < lim("G6.min_cycle_ps", caps.tick as i64) as u64 {
            log.report(GclRule::CfgCycle, 0, format!("AdminCycleTime {} ps is shorter than one tick", self.cycle));
        }
        if self.ops.len() as i64 > lim("G7.list_max", caps.list_max as i64) {
            log.report(GclRule::CfgList, 0, format!("{} gate operations exceed SupportedListMax {}", self.ops.len(), caps.list_max));
        }
        for (i, op) in self.ops.iter().enumerate() {
            if op.interval as i64 > lim("G8.interval_max_ps", caps.interval_max as i64) {
                log.report(GclRule::CfgInterval, 0, format!("operation {i}: TimeInterval {} ps exceeds the supported maximum {}", op.interval, caps.interval_max));
            }
            if caps.tick > 0 && op.interval % caps.tick != 0 {
                log.report(GclRule::CfgTick, 0, format!("operation {i}: TimeInterval {} ps is not a multiple of the tick granularity {} ps", op.interval, caps.tick));
            }
        }
    }
}

/// Capabilities of a port that bound a gate control list (12.29.1.5 SupportedListMax, YANG supported-interval-max, tick-granularity).
#[derive(Clone, Copy, Debug)]
pub struct GclCaps {
    pub list_max: usize,
    pub interval_max: Ps,
    /// Granularity of the cycle timer clock in ps (YANG tick-granularity is in tenths of ns).
    pub tick: Ps,
}

impl Default for GclCaps {
    fn default() -> Self {
        GclCaps { list_max: 1024, interval_max: 1_000_000_000_000, tick: NS_PS }
    }
}

/// One configuration epoch of the three state machines: the operational list from `from` (the CONFIG state at ConfigChangeTime, 8.6.9.1) until the next epoch.
#[derive(Clone, Debug)]
struct Epoch {
    from: Ps,
    list: GateList,
    /// the next configuration change: (ConfigChangeTime, the instant from which the Cycle Timer is in STAGE_WAIT and starts no further cycle)
    next: Option<(Ps, Ps)>,
}

/// The gate scheduler of a Port: GateEnabled, the operational list, and the history of configuration changes.
#[derive(Clone, Debug)]
pub struct GateMachine {
    epochs: Vec<Epoch>,
    /// the gate states while GateEnabled is FALSE or before the first configuration takes effect (AdminGateStates, default all open)
    pub idle_states: u8,
    /// ConfigChangeError (8.6.9.3.1 c)): a re-configuration with the schedule running and AdminBaseTime in the past
    pub config_change_errors: u64,
}

impl GateMachine {
    /// A port with GateEnabled FALSE: every gate is open.
    pub fn disabled() -> GateMachine {
        GateMachine { epochs: Vec::new(), idle_states: 0xFF, config_change_errors: 0 }
    }

    /// GateEnabled set TRUE at `now` with `admin` (ConfigChange): the schedule starts at ConfigChangeTime (SetConfigChangeTime(), 8.6.9.3.1).
    pub fn enable(now: Ps, admin: GateList) -> GateMachine {
        let mut m = GateMachine::disabled();
        m.idle_states = admin.admin_states;
        m.config_change(now, admin);
        m
    }

    /// ConfigChange at time `now` (management wrote the admin list): SetConfigChangeTime() and ConfigPending = TRUE (8.6.9.3).
    /// Returns ConfigChangeTime.
    pub fn config_change(&mut self, now: Ps, admin: GateList) -> Ps {
        let running = !self.epochs.is_empty();
        let tc = if admin.base >= now {
            admin.base // a)
        } else {
            // b) / c): AdminBaseTime + N * AdminCycleTime, N the smallest integer with ConfigChangeTime >= CurrentTime
            if running {
                self.config_change_errors += 1;
            }
            let n = (now - admin.base).div_ceil(admin.cycle.max(1));
            admin.base + n * admin.cycle
        };
        // a configuration that has not taken effect yet is overwritten by the new ConfigChange (the List Config state machine has one ConfigChangeTime)
        if self.epochs.last().is_some_and(|l| l.from > now) {
            self.epochs.pop();
        }
        if let Some(prev) = self.epochs.last_mut() {
            // STAGE_WAIT (Figure 8-19) is entered as soon as ConfigPending && ConfigChangeTime <= CurrentTime + OperCycleTime + OperCycleTimeExtension, and is only left by CONFIG
            let tau_new = now.max(tc.saturating_sub(prev.list.cycle + prev.list.ext));
            let tau = match prev.next {
                Some((_, old)) if now >= old.max(prev.from) => old,
                _ => tau_new,
            };
            prev.next = Some((tc, tau));
        }
        self.epochs.push(Epoch { from: tc, list: admin, next: None });
        tc
    }

    /// Does cycle `j` of epoch `e` start (the Cycle Timer is not in STAGE_WAIT at its start time)? Cycle 0 always starts: it is entered from CONFIG at the base grid.
    fn cycle_runs(e: &Epoch, j: u64) -> bool {
        if j == 0 {
            return true;
        }
        let cj = e.from + j * e.list.cycle;
        e.next.is_none_or(|(_, tau)| cj < tau)
    }

    /// The last cycle index that starts in epoch `e` before the epoch ends.
    fn last_cycle(e: &Epoch, upto: Ps) -> u64 {
        if e.list.cycle == 0 {
            return 0;
        }
        let want = upto.saturating_sub(e.from) / e.list.cycle;
        match e.next {
            None => want,
            Some(_) => {
                let mut j = 0;
                while j < want && Self::cycle_runs(e, j + 1) {
                    j += 1;
                }
                j
            }
        }
    }

    /// OperGateStates at time `t`.
    pub fn state_at(&self, t: Ps) -> u8 {
        let Some(k) = self.epochs.iter().rposition(|e| e.from <= t) else {
            return self.idle_states;
        };
        let e = &self.epochs[k];
        let j = Self::last_cycle(e, t);
        let off = t - (e.from + j * e.list.cycle);
        e.list.state_in_cycle(off)
    }

    /// The change points (instants at which a gate operation executes or an epoch starts) in `(from, to]`, ascending.
    fn change_points(&self, from: Ps, to: Ps) -> Vec<Ps> {
        let mut v = Vec::new();
        for (k, e) in self.epochs.iter().enumerate() {
            let end = self.epochs.get(k + 1).map_or(Ps::MAX, |n| n.from);
            if e.from > to || end <= from {
                continue;
            }
            if e.from > from {
                v.push(e.from);
            }
            if e.list.cycle == 0 {
                continue;
            }
            let j0 = from.saturating_sub(e.from) / e.list.cycle;
            let mut j = j0.saturating_sub(1);
            loop {
                let cs = e.from + j * e.list.cycle;
                if cs > to || cs >= end {
                    break;
                }
                if Self::cycle_runs(e, j) {
                    let mut off = 0;
                    for op in &e.list.ops {
                        let at = cs + off;
                        if at > from && at <= to && at < end {
                            v.push(at);
                        }
                        off += op.eff_interval();
                    }
                    if j > 0 && cs > from && cs <= to {
                        v.push(cs);
                    }
                }
                j += 1;
            }
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    /// The first change point strictly after `t` within `horizon`.
    pub fn next_change(&self, t: Ps, horizon: Ps) -> Option<Ps> {
        self.change_points(t, t.saturating_add(horizon)).into_iter().next()
    }

    /// The first gate-close event of traffic class `tc` strictly after `t` (3.99): an instant at which the gate goes from open to closed. None when there is none within `horizon`.
    pub fn next_close(&self, t: Ps, tc: usize, horizon: Ps) -> Option<Ps> {
        let mut prev = self.state_at(t);
        for p in self.change_points(t, t.saturating_add(horizon)) {
            let st = self.state_at(p);
            if prev >> tc & 1 == 1 && st >> tc & 1 == 0 {
                return Some(p);
            }
            prev = st;
        }
        None
    }

    /// The first instant at or after `t` at which the gate of `tc` is open (the gate-open event or `t` itself).
    pub fn next_open(&self, t: Ps, tc: usize, horizon: Ps) -> Option<Ps> {
        if self.state_at(t) >> tc & 1 == 1 {
            return Some(t);
        }
        for p in self.change_points(t, t.saturating_add(horizon)) {
            if self.state_at(p) >> tc & 1 == 1 {
                return Some(p);
            }
        }
        None
    }

    /// The segments `(start, end, states)` covering `[from, to)`.
    pub fn segments(&self, from: Ps, to: Ps) -> Vec<(Ps, Ps, u8)> {
        let mut v = Vec::new();
        let mut s = from;
        let mut st = self.state_at(from);
        for p in self.change_points(from, to) {
            if p >= to {
                break;
            }
            let ns = self.state_at(p);
            if ns != st {
                v.push((s, p, st));
                s = p;
                st = ns;
            }
        }
        if s < to {
            v.push((s, to, st));
        }
        v
    }

    /// The operational list at time `t` (None while GateEnabled is FALSE).
    pub fn oper_list_at(&self, t: Ps) -> Option<&GateList> {
        self.epochs.iter().rposition(|e| e.from <= t).map(|k| &self.epochs[k].list)
    }

    /// The instants of the first `n` gate operations that execute at or after `t` (for scenario construction).
    pub fn events_after(&self, t: Ps, n: usize, horizon: Ps) -> Vec<(Ps, u8)> {
        self.change_points(t.saturating_sub(1), t.saturating_add(horizon)).into_iter().filter(|&p| p >= t).take(n).map(|p| (p, self.state_at(p))).collect()
    }
}
