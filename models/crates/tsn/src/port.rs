// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The transmitting side of a TSN Bridge Port (IEEE Std 802.1Q-2022 8.6.6 .. 8.6.9): queues per traffic class, the Traffic Class Table, transmission selection with strict priority and
//! the credit-based shaper, the transmission gates of the gate control list with the guard band, `queueMaxSDU`. [`PortChecker`] is the independent judge: it recomputes the gate
//! states, the credit and the set of available frames from the configuration and the frames queued, and judges every frame transmission it is told about (`TSN-G*`, `TSN-S*`, `TSN-C*`).
//!
//! The checker never reads a gate or credit value of the design under test; the optional gate-state and counter observations (`TSN-G4`, `TSN-G5`, `TSN-G10`) are compared with the
//! values it computes itself.
//!
//! Time is picoseconds. A frame is "started" at the first octet of its preamble; its `len` is the octet count DA .. FCS. The line is occupied by `overhead + len` octets
//! (12.4.2.2: 8 octets preamble and SFD, 12 octets minimal gap for 802.3).

use crate::cbs::{Cbs, CbsPortCfg};
use crate::gcl::GateMachine;
use crate::mutation::lim;
use crate::rules::{CbsRule, GclRule, Log, SelRule};
use periph::Ps;
use std::collections::VecDeque;

#[derive(Clone, Debug)]
pub struct PortCfg {
    /// time of one octet on the medium (800 ps at 10 Gb/s)
    pub oct_ps: Ps,
    /// preamble + SFD octets before the DA
    pub preamble: u64,
    /// media-dependent overhead (12.4.2.2): preamble, SFD and the minimal inter-frame gap
    pub overhead: u64,
    pub prio_to_tc: [u8; 8],
    pub cbs: CbsPortCfg,
    /// queueMaxSDU per traffic class (0: the maximum of the MAC)
    pub max_sdu: [u32; 8],
    pub gates: GateMachine,
    /// selection latency allowed between availability and the start of a frame (defined here)
    pub lat: Ps,
    /// how far ahead gate events are searched
    pub horizon: Ps,
    /// octets of header and trailer that are not mac_service_data_unit: DA, SA, EtherType, FCS and one VLAN tag (defined here)
    pub non_sdu: u32,
    /// the grid, in ps, on which the Port under test starts a frame (0: any instant). A frame may start only on lane 0 of the transmit interface (802.3-2022 46.3.1.4: the
    /// Start control character is aligned, by inserting idle characters or with the deficit idle count); a Port whose interface is a column of 8 octets starts frames on column
    /// boundaries only. The earliest start a frame can have is then the first grid point at or after the instant it is otherwise allowed (defined here: the grid is the Port's)
    pub start_align: Ps,
}

impl PortCfg {
    /// A 10 Gb/s port with every class strict priority, the identity-like map of 8 classes, no gates.
    pub fn xgmii() -> PortCfg {
        PortCfg {
            oct_ps: 800,
            preamble: 8,
            overhead: 20,
            prio_to_tc: [0, 1, 2, 3, 4, 5, 6, 7],
            cbs: CbsPortCfg { rate_bps: 10_000_000_000, idle: [None; 8], max_frame_bits: [0; 8], max_interf_bits: [0; 8], delta_pct: [0; 8], lock: [false; 8], send_slope: [None; 8] },
            max_sdu: [0; 8],
            gates: GateMachine::disabled(),
            lat: 12_800,
            horizon: 400_000_000,
            non_sdu: 22,
            start_align: 0,
        }
    }
    /// The first start instant on the Port's grid at or after `t`.
    pub fn align_up(&self, t: Ps) -> Ps {
        if self.start_align > 1 { t.div_ceil(self.start_align) * self.start_align } else { t }
    }
    fn full(&self, len: u32) -> Ps {
        (self.overhead + u64::from(len)) * self.oct_ps
    }
    fn on_wire(&self, len: u32) -> Ps {
        (self.preamble + u64::from(len)) * self.oct_ps
    }
}

#[derive(Clone, Debug)]
struct Item {
    id: u32,
    len: u32,
    t: Ps,
    discard: bool,
    tc: usize,
}

/// The per-rule-family logs of a port checker.
#[derive(Clone, Debug, Default)]
pub struct PortLogs {
    pub gcl: Log<GclRule>,
    pub sel: Log<SelRule>,
    pub cbs: Log<CbsRule>,
}

impl PortLogs {
    /// Every rule id reported, sorted, de-duplicated.
    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = Vec::new();
        v.extend(self.gcl.ids());
        v.extend(self.sel.ids());
        v.extend(self.cbs.ids());
        v.sort_unstable();
        v.dedup();
        v
    }
    pub fn count(&self) -> usize {
        self.gcl.v.len() + self.sel.v.len() + self.cbs.v.len()
    }
}

#[derive(Clone, Debug)]
pub struct PortChecker {
    pub cfg: PortCfg,
    pub logs: PortLogs,
    q: [VecDeque<Item>; 8],
    pending: VecDeque<Item>,
    cbs: [Option<Cbs>; 8],
    cur: Ps,
    tx_end: Option<(Ps, usize)>,
    line_free: Ps,
    last_start: Option<Ps>,
    /// frames of each class still being transmitted at a gate-close event (the model's TransmissionOverrun)
    pub overruns: u64,
    g4_bad: bool,
    pub frames: u64,
    pub gate_obs: u64,
}

impl PortChecker {
    pub fn new(cfg: PortCfg) -> PortChecker {
        let mut cbs: [Option<Cbs>; 8] = Default::default();
        for tc in 0..8 {
            if let Some(idle) = cfg.cbs.idle[tc] {
                let (cycle, open) = match cfg.gates.oper_list_at(Ps::MAX / 2) {
                    Some(l) if l.open_time(tc) > 0 => (l.cycle, l.open_time(tc)),
                    _ => (1, 1),
                };
                let mut c = Cbs::new(cfg.cbs.rate_bps, idle, cycle, open);
                c.gate_open = cfg.gates.state_at(0) >> tc & 1 == 1;
                cbs[tc] = Some(c);
            }
        }
        let mut logs = PortLogs::default();
        cfg.cbs.check(&mut logs.cbs);
        PortChecker { cfg, logs, q: Default::default(), pending: VecDeque::new(), cbs, cur: 0, tx_end: None, line_free: 0, last_start: None, overruns: 0, g4_bad: false, frames: 0, gate_obs: 0 }
    }

    fn tc_of(&self, prio: u8) -> usize {
        self.cfg.prio_to_tc[usize::from(prio & 7)] as usize
    }

    /// A frame of priority `prio` and `len` octets (DA .. FCS) is queued at `t` (must not decrease between calls).
    pub fn enq(&mut self, t: Ps, id: u32, prio: u8, len: u32) {
        let tc = self.tc_of(prio);
        let max = self.cfg.max_sdu[tc];
        let discard = max > 0 && len.saturating_sub(self.cfg.non_sdu) as i64 > lim("G3.max_sdu", i64::from(max));
        self.pending.push_back(Item { id, len, t, discard, tc });
    }

    /// Integrate the model to `t`: queue arrivals, gate events, end of the transmission in progress, credit.
    fn advance(&mut self, t: Ps) {
        while self.cur < t {
            let mut next = t;
            if let Some(p) = self.pending.front() {
                if p.t > self.cur && p.t < next {
                    next = p.t;
                }
            }
            if let Some(c) = self.cfg.gates.next_change(self.cur, self.cfg.horizon) {
                if c < next {
                    next = c;
                }
            }
            if let Some((e, _)) = self.tx_end {
                if e > self.cur && e < next {
                    next = e;
                }
            }
            for c in self.cbs.iter_mut().flatten() {
                c.advance(next);
            }
            self.cur = next;
            self.apply_at(next);
        }
        // arrivals exactly at the starting time of the model
        self.apply_at(self.cur);
    }

    fn apply_at(&mut self, t: Ps) {
        let st = self.cfg.gates.state_at(t);
        if let Some((e, tc)) = self.tx_end {
            if e <= t {
                self.tx_end = None;
                if let Some(c) = self.cbs[tc].as_mut() {
                    c.set(t, Some(false), None, None);
                }
            }
        }
        for tc in 0..8 {
            if let Some(c) = self.cbs[tc].as_mut() {
                c.set(t, None, Some(st >> tc & 1 == 1), None);
            }
        }
        while self.pending.front().is_some_and(|p| p.t <= t) {
            let it = self.pending.pop_front().unwrap();
            let tc = it.tc;
            if !it.discard {
                if let Some(c) = self.cbs[tc].as_mut() {
                    c.set(t, None, None, Some(true));
                }
            }
            self.q[tc].push_back(it);
        }
    }

    /// Is the head frame of class `tc` available for transmission at `t` (the model must already be advanced to `t`): queued, gate open, fits before the next gate-close event,
    /// transmitAllowed.
    fn available(&self, tc: usize, t: Ps) -> bool {
        let Some(h) = self.q[tc].iter().find(|i| !i.discard) else { return false };
        if h.t > t || self.cfg.gates.state_at(t) >> tc & 1 == 0 {
            return false;
        }
        if let Some(close) = self.cfg.gates.next_close(t, tc, self.cfg.horizon) {
            if t + self.cfg.full(h.len) > close {
                return false;
            }
        }
        self.cbs[tc].as_ref().is_none_or(Cbs::allowed)
    }

    /// The earliest instant at or after `from` at which the head frame of class `tc` is available, assuming nothing else is transmitted.
    fn earliest_start(&self, tc: usize, from: Ps) -> Option<Ps> {
        let h = self.q[tc].iter().find(|i| !i.discard).or_else(|| self.pending.iter().find(|i| i.tc == tc && !i.discard))?;
        let t0 = from.max(h.t);
        let mut m = self.clone();
        m.advance(t0);
        let end = t0 + self.cfg.horizon;
        for (a, b, st) in self.cfg.gates.segments(t0, end) {
            if st >> tc & 1 == 0 {
                continue;
            }
            m.advance(a);
            let mut s = a;
            if let Some(c) = m.cbs[tc].as_ref() {
                match c.wait_for_allowed() {
                    Some(w) => s = a + w,
                    None => continue,
                }
            }
            // a frame starts on the Port's grid (46.3.1.4)
            let s = self.cfg.align_up(s);
            let full = self.cfg.full(h.len);
            let latest = if b < end { b.saturating_sub(full) } else { Ps::MAX };
            if s < b && s <= latest {
                return Some(s);
            }
        }
        None
    }

    /// A frame (`id`, priority `prio`, `len` octets DA .. FCS) starts at `t`.
    pub fn tx(&mut self, t: Ps, id: u32, prio: u8, len: u32) {
        let obs_tc = self.tc_of(prio);
        self.tx_in_class(t, id, prio, obs_tc, len);
    }

    /// A frame of wire priority `prio` starts at `t` and must come from the queue of class `obs_tc`: the class its priority maps to, or (a frame whose stream gate gave it an IPV,
    /// 8.6.6) the class the ingress stage queued it in.
    pub fn tx_in_class(&mut self, t: Ps, id: u32, prio: u8, obs_tc: usize, len: u32) {
        self.frames += 1;
        let mut found: Option<(usize, usize)> = None;
        // S2: the earliest start the model allows, from the state when the line became free (the model is still at the previous start)
        let e0 = (0..8).filter_map(|tc| self.earliest_start(tc, self.line_free)).min();
        // S1 is judged at d0: the later of the line becoming free and one selection latency before the start
        let d0 = self.cfg.align_up(self.line_free).max(t.saturating_sub(self.cfg.lat)).min(t);
        self.advance(d0);
        // the frame may have been queued after d0 (within the latency): apply those arrivals later
        for tc in 0..8 {
            if let Some(pos) = self.q[tc].iter().position(|i| i.id == id) {
                found = Some((tc, pos));
            }
        }
        // S1 and S2 are judged on the state at d0
        let mut higher: Vec<usize> = Vec::new();
        let tc_guess = found.map_or(obs_tc, |f| f.0);
        for h in tc_guess + 1..8 {
            if self.available(h, d0) {
                higher.push(h);
            }
        }
        self.advance(t);
        if found.is_none() {
            for tc in 0..8 {
                if let Some(pos) = self.q[tc].iter().position(|i| i.id == id) {
                    found = Some((tc, pos));
                }
            }
        }
        let Some((tc, pos)) = found else {
            self.logs.sel.report(SelRule::Order, t, format!("frame {id} is transmitted but was never queued (or was transmitted twice)"));
            return;
        };
        if tc != obs_tc {
            self.logs.sel.report(SelRule::ClassMap, t, format!("frame {id} of priority {prio} was queued in class {tc} but the Traffic Class Table maps its priority to class {obs_tc}"));
        }
        for h in higher {
            self.logs.sel.report(SelRule::Priority, t, format!("frame {id} of class {tc} started while class {h} had a frame available"));
        }
        let head_pos = self.q[tc].iter().position(|i| !i.discard).unwrap_or(0);
        if pos != head_pos && !self.q[tc][pos].discard {
            self.logs.sel.report(SelRule::Order, t, format!("frame {id} of class {tc} overtakes the frames queued before it"));
        }
        let it = self.q[tc].remove(pos).unwrap();
        if it.len != len {
            self.logs.sel.report(SelRule::Order, t, format!("frame {id} was queued with {} octets and transmitted with {len}", it.len));
        }
        if it.discard {
            self.logs.gcl.report(GclRule::MaxSdu, t, format!("frame {id} of {} octets exceeds queueMaxSDU {} of class {tc}", it.len, self.cfg.max_sdu[tc]));
        }
        // the frame itself
        let open = self.cfg.gates.state_at(t) >> tc & 1 == 1;
        if !open {
            self.logs.gcl.report(GclRule::GateClosed, t, format!("frame {id} of class {tc} started with its gate closed"));
        } else if let Some(close) = self.cfg.gates.next_close(t, tc, self.cfg.horizon) {
            let need = self.cfg.full(len);
            if (t + need) as i64 > lim("G2.close", close as i64) {
                self.logs.gcl.report(GclRule::GuardBand, t, format!("frame {id} of class {tc} needs {need} ps with overhead but the gate closes at {close} ({} ps away)", close - t));
            }
        }
        if let Some(c) = self.cbs[tc].as_ref() {
            // C7: credit never above hiCredit (L-3) and the frame no longer than maxFrameSize (L-2: credit never below loCredit)
            let (mi, mf) = (self.cfg.cbs.max_interf_bits[tc], self.cfg.cbs.max_frame_bits[tc]);
            if let Some(idle) = self.cfg.cbs.idle[tc] {
                if mi > 0 {
                    let (n, d) = crate::cbs::hi_credit(mi, idle, self.cfg.cbs.rate_bps);
                    if c.credit_cmp(n, d) == std::cmp::Ordering::Greater {
                        self.logs.cbs.report(CbsRule::CreditBound, t, format!("frame {id} of class {tc} started with credit above hiCredit {n}/{d} bits"));
                    }
                }
                if mf > 0 && (self.cfg.preamble + u64::from(len)) * 8 > mf {
                    self.logs.cbs.report(CbsRule::CreditBound, t, format!("frame {id} of class {tc} is longer than maxFrameSize {mf} bits: credit would fall below loCredit"));
                }
            }
            if !c.allowed() {
                let (n, d) = c.credit_bits();
                self.logs.cbs.report(CbsRule::Credit, t, format!("frame {id} of class {tc} started with credit {n}/{d} bits below zero"));
            }
        }
        // overrun accounting: a gate-close event of this class inside the frame (excluding the media overhead after it)
        let wire_end = t + self.cfg.on_wire(len);
        if let Some(close) = self.cfg.gates.next_close(t, tc, self.cfg.horizon) {
            if close < wire_end {
                self.overruns += 1;
            }
        }
        // apply the transmission
        if let Some(c) = self.cbs[tc].as_mut() {
            c.set(t, Some(true), None, Some(!self.q[tc].iter().all(|i| i.discard)));
        }
        self.tx_end = Some((wire_end, tc));
        if self.line_free < t + self.cfg.full(len) {
            self.line_free = t + self.cfg.full(len);
        }
        // S2: the start must follow the earliest availability within the latency
        if let Some(e) = e0 {
            if t as i64 > lim("S2.lat", (e + self.cfg.lat) as i64) {
                self.logs.sel.report(SelRule::WorkConserving, t, format!("the line was idle with a frame available from {e} ps but frame {id} started only at {t} ps"));
            }
        }
        self.last_start = Some(t);
    }

    /// The Port reports OperGateStates `states` at `t` (TSN-G4).
    pub fn gate_obs(&mut self, t: Ps, states: u8) {
        self.gate_obs += 1;
        let want = self.cfg.gates.state_at(t);
        let bad = states != want;
        if bad && !self.g4_bad {
            self.logs.gcl.report(GclRule::GateState, t, format!("the Port reports gate states {states:#04x} but the gate control list gives {want:#04x}"));
        }
        self.g4_bad = bad;
    }

    /// The end of the run at `t_end`: frames still queued that were available long before are starved (TSN-S2); the counters reported by the Port are compared (TSN-G5, TSN-G10).
    pub fn finish(&mut self, t_end: Ps, overrun_count: Option<u64>, cfg_change_errors: Option<u64>) {
        self.advance(t_end.max(self.cur));
        for tc in 0..8 {
            if let Some(e) = self.earliest_start(tc, self.line_free) {
                if e + self.cfg.lat < t_end {
                    self.logs.sel.report(SelRule::WorkConserving, t_end, format!("class {tc} has a frame available from {e} ps that was never transmitted by {t_end} ps"));
                }
            }
        }
        if let Some(n) = overrun_count {
            if n != self.overruns {
                self.logs.gcl.report(GclRule::OverrunCount, t_end, format!("the Port counts {n} transmission overruns, {} frames were still being transmitted at a gate-close event", self.overruns));
            }
        }
        if let Some(n) = cfg_change_errors {
            if n != self.cfg.gates.config_change_errors {
                self.logs.gcl.report(GclRule::ConfigChangeError, t_end, format!("the Port counts {n} ConfigChangeErrors, the schedule gives {}", self.cfg.gates.config_change_errors));
            }
        }
    }

    pub fn queued(&self) -> usize {
        self.q.iter().map(VecDeque::len).sum::<usize>() + self.pending.len()
    }
}
