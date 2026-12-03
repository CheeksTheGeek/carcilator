// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The one-direction exit of an on-board Re-timer Channel (Re-Timer Specification 2.0): the Gen 4 CL0s exit (4.2.4.3.2.1) and the new lane of an asymmetric transition
//! (4.4.1 steps 6 .. 13). The Port `i` whose receiver sees the LFPS is the initiator; the transmitters of the other Port `o` on the lanes of the exit send LFPS (forwarded), TS1, TS2
//! and TS2.clksw of their own, driven by the CL0s_EXIT Ordered Sets (Phase 00t, 01t) that Port `o` sends in the opposite direction and by the Training Sequences of the initiator,
//! then forward the receiver's stream. Every other lane and the opposite direction are forwarded untouched.
//!
//! Defined here: the Re-timer forwards the first LFPS 1 us after the first LFPS cycle (recommended maximum tOBCL1ForwardLFPS 10 us), starts the Clock Switch 1 us after TS3 was
//! detected on every lane of the exit (tTS3Detect maximum 2 us) and sends TS2.clksw for 2.5 us (tPreClkSw 2 .. 3 us); "finished equalization" is TS2 with Indication 4h on every lane.

use crate::gen4::{self, TsKind};
use crate::lane::{LaneRx4, LaneTx4, Rx4};
use crate::line::*;
use crate::rt_exit::*;
use crate::rules::Rule;
use crate::t::*;

/// Faults of the one-direction exit (U4L-X6 .. X9, X10).
pub mod ofault {
    /// The first LFPS is sent 3 times the recommended maximum after the first cycle (U4L-X6).
    pub const FWD_LATE: u32 = 30;
    /// The LFPS stops after 4 cycles, before the CL0s_EXIT with Phase 00t arrived (U4L-X7).
    pub const LFPS_SHORT: u32 = 31;
    /// The first TS1 follows the last LFPS after 400 ns (U4L-X7).
    pub const PREDATA_LONG: u32 = 32;
    /// TS2 starts before the CL0s_EXIT with Phase 01t arrived (U4L-X8).
    pub const TS2_EARLY: u32 = 33;
    /// The Clock Switch starts 5 us after TS3 was detected (U4L-X9).
    pub const SWITCH_LATE: u32 = 34;
    /// TS2.clksw lasts 1 us (U4L-X9).
    pub const CLKSW_SHORT: u32 = 35;
    /// The new transmitter of an asymmetric transition sends LFPS before tActivateNewTx elapsed since the LT_SwitchAck (U4L-X10).
    pub const LFPS_EARLY: u32 = 36;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Idle,
    Lfps,
    PreData(u64),
    Train,
    ClkSw(u64),
    Fwd,
}

#[derive(Clone, Debug, Default)]
struct LaneSeen {
    /// TS1 with 2h, TS2 with 4h, TS3.
    f: [bool; 3],
    ts3_at: u64,
}

#[derive(Clone, Debug)]
pub struct RtOne {
    lanes: usize,
    tick: u64,
    fault: u32,
    pub active: bool,
    /// The initiator Port (its receiver gets the LFPS), the lanes of the exit and the lane that carries the LFPS.
    pub i: usize,
    mask: u8,
    ll: usize,
    // receiver of the initiator
    rx_first: u64,
    rx_cycles: u32,
    rx_lit: bool,
    rx_seen: bool,
    rx_end: Option<u64>,
    rx_on_at: Option<u64>,
    rx_on: bool,
    dec: Vec<LaneRx4>,
    seen: Vec<LaneSeen>,
    // phases of the other Port
    ph: [bool; 4],
    // transmitter of the other Port
    st: St,
    start_at: u64,
    ticks: u64,
    tx_cycles: u32,
    tx: Vec<LaneTx4>,
    sub: u8,
    ind: u8,
    sent_ind: u32,
    n_sent: u32,
    cond_at: Option<u64>,
}

impl RtOne {
    pub fn new(lanes: usize, tick: u64, fault: u32) -> RtOne {
        RtOne {
            lanes,
            tick,
            fault,
            active: false,
            i: 0,
            mask: 0,
            ll: 0,
            rx_first: 0,
            rx_cycles: 0,
            rx_lit: false,
            rx_seen: false,
            rx_end: None,
            rx_on_at: None,
            rx_on: false,
            dec: (0..lanes).map(LaneRx4::new).collect(),
            seen: vec![LaneSeen::default(); lanes],
            ph: [false; 4],
            st: St::Idle,
            start_at: 0,
            ticks: 0,
            tx_cycles: 0,
            tx: (0..lanes).map(LaneTx4::new).collect(),
            sub: 0,
            ind: 0,
            sent_ind: 0,
            n_sent: 0,
            cond_at: None,
        }
    }

    /// The first LFPS cycle arrived on lane `ll` of the receiver of Port `i` at `t`; `earliest` is the first time the transmitter may send LFPS (an asymmetric transition: tActivateNewTx
    /// after the LT_SwitchAck; 0 otherwise).
    pub fn start(&mut self, t: u64, i: usize, mask: u8, ll: usize, earliest: u64) {
        *self = RtOne::new(self.lanes, self.tick, self.fault);
        self.active = true;
        self.i = i;
        self.mask = mask;
        self.ll = ll;
        let fwd = if self.fault == ofault::FWD_LATE { 3 * T_OB_CL1_FWD_MAX } else { T_RT_FWD_CL1 };
        let early = if self.fault == ofault::LFPS_EARLY { earliest.saturating_sub(5 * US) } else { earliest };
        self.start_at = (t + fwd).max(early);
    }

    pub fn in_mask(&self, l: usize) -> bool {
        self.mask & (1 << l) != 0
    }

    /// CL0s_EXIT with Phase `p` arrived on Lane 0 of the other Port's transmitter stream (the opposite direction).
    pub fn phase(&mut self, p: u8) {
        if p < 4 {
            self.ph[p as usize] = true;
        }
    }

    /// The input of the receiver of the initiator.
    pub fn rx(&mut self, t: u64, inp: &Pins) {
        let w = inp.lane[self.ll];
        if w.kind == Kind::Lfps {
            let lvl = w.d & 1 == 1;
            if self.rx_first == 0 {
                self.rx_first = t;
            }
            if lvl && !self.rx_lit {
                self.rx_cycles += 1;
            }
            self.rx_lit = lvl;
            self.rx_seen = true;
            self.rx_end = None;
        } else if self.rx_seen && self.rx_end.is_none() && !self.rx_on {
            self.rx_end = Some(t);
            self.rx_on_at = Some(t + T_CLX_IDLE_RX_MIN + 20 * NS);
        }
        if let Some(at) = self.rx_on_at {
            if t >= at && !self.rx_on {
                self.rx_on = true;
                for l in 0..self.lanes {
                    self.dec[l] = LaneRx4::new(l);
                    self.seen[l] = LaneSeen::default();
                }
            }
        }
        if self.rx_on {
            for l in 0..self.lanes {
                if !self.in_mask(l) {
                    continue;
                }
                if let Some(Rx4::Ts { kind, value, body_ok: true }) = self.dec[l].push(&inp.lane[l]) {
                    let s = &mut self.seen[l];
                    match (kind, value) {
                        (TsKind::Ts1, 2) => s.f[0] = true,
                        (TsKind::Ts2, 4) => s.f[1] = true,
                        (TsKind::Ts3, _) => {
                            if !s.f[2] {
                                s.ts3_at = t;
                            }
                            s.f[2] = true;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    fn all(&self, f: impl Fn(&LaneSeen) -> bool) -> bool {
        self.rx_on && (0..self.lanes).filter(|&l| self.in_mask(l)).all(|l| f(&self.seen[l]))
    }

    fn refill(&mut self) {
        self.n_sent += 1;
        if self.sub == 0 && (self.ph[1] || self.fault == ofault::TS2_EARLY && self.n_sent > 2) {
            self.sub = 1;
            self.ind = 0;
            self.sent_ind = 0;
            for l in 0..self.lanes {
                self.tx[l].ts.load_prts(l);
            }
        }
        if self.sub == 0 {
            let ind = if self.n_sent > 1 && self.all(|s| s.f[0]) { 2 } else { 1 };
            if ind != self.ind {
                self.ind = ind;
                self.sent_ind = 0;
            }
            let mk = self.mask;
            for l in (0..self.lanes).filter(|&l| mk & (1 << l) != 0) {
                self.tx[l].ts(TsKind::Ts1, ind);
            }
        } else {
            let ind = if self.all(|s| s.f[1]) { 4 } else { 3 };
            if ind != self.ind {
                self.ind = ind;
                self.sent_ind = 0;
            }
            let mk = self.mask;
            for l in (0..self.lanes).filter(|&l| mk & (1 << l) != 0) {
                self.tx[l].ts(TsKind::Ts2, ind);
            }
        }
        self.sent_ind += 1;
    }

    /// The output of the other Port's transmitters; `fwd` is what the delay line delivers. `None`: the channel forwards.
    pub fn tx(&mut self, t: u64, fwd: &Pins) -> Option<Pins> {
        let mut o = *fwd;
        o.ssc = false;
        let own = |o: &mut Pins, f: &dyn Fn(usize) -> Word, mask: u8, lanes: usize| {
            for l in 0..lanes {
                if mask & (1 << l) != 0 {
                    o.lane[l] = f(l);
                }
            }
        };
        let (mask, lanes, ll) = (self.mask, self.lanes, self.ll);
        match self.st {
            St::Idle => {
                if t >= self.start_at {
                    self.st = St::Lfps;
                    self.ticks = 0;
                    let w = self.lfps_word();
                    own(&mut o, &|l| if l == ll { w } else { Word::EI }, mask, lanes);
                } else {
                    own(&mut o, &|_| Word::EI, mask, lanes);
                }
            }
            St::Lfps => {
                let half = (20 * NS + self.tick / 2) / self.tick;
                let short = self.fault == ofault::LFPS_SHORT;
                let ready = if short { self.tx_cycles >= 4 } else { self.tx_cycles >= 16 && self.ph[0] };
                if ready && self.ticks % (2 * half) == 0 {
                    let wait = if self.fault == ofault::PREDATA_LONG { 400 * NS } else { 100 * NS };
                    self.st = St::PreData(t + wait);
                    own(&mut o, &|_| Word::EI, mask, lanes);
                } else {
                    let w = self.lfps_word();
                    own(&mut o, &|l| if l == ll { w } else { Word::EI }, mask, lanes);
                }
            }
            St::PreData(until) => {
                if t >= until {
                    self.st = St::Train;
                    self.tx = (0..lanes).map(LaneTx4::new).collect();
                    self.sub = 0;
                    self.ind = 0;
                    self.refill();
                    let ws: Vec<Word> = (0..lanes).map(|l| self.tx[l].q.pop_front().unwrap_or(Word::EI)).collect();
                    own(&mut o, &|l| ws[l], mask, lanes);
                } else {
                    own(&mut o, &|_| Word::EI, mask, lanes);
                }
            }
            St::Train => {
                if self.tx[ll].q.is_empty() {
                    self.refill();
                }
                let ws: Vec<Word> = (0..lanes).map(|l| self.tx[l].q.pop_front().unwrap_or(Word::EI)).collect();
                own(&mut o, &|l| ws[l], mask, lanes);
                if self.sub == 1 && self.cond_at.is_none() && self.all(|s| s.f[2]) {
                    self.cond_at = Some((0..lanes).filter(|&l| self.in_mask(l)).map(|l| self.seen[l].ts3_at).max().unwrap_or(t));
                }
                if let Some(c) = self.cond_at {
                    let delay = if self.fault == ofault::SWITCH_LATE { 5 * US } else { T_RT_TS3_DETECT };
                    if t >= c + delay && self.tx[ll].q.is_empty() {
                        self.st = St::ClkSw(t);
                    }
                }
            }
            St::ClkSw(since) => {
                let dur = if self.fault == ofault::CLKSW_SHORT { 1 * US } else { T_RT_PRE_CLK_SW };
                if t >= since + dur && fwd.lane[ll].first {
                    self.st = St::Fwd;
                    self.active = false;
                    return None;
                }
                own(&mut o, &|_| Word::set(&gen4::TS2_CLKSW, false), mask, lanes);
            }
            St::Fwd => return None,
        }
        Some(o)
    }

    fn lfps_word(&mut self) -> Word {
        let half = (20 * NS + self.tick / 2) / self.tick;
        let t = self.ticks;
        let lvl = (t / half) % 2 == 0;
        self.ticks = t + 1;
        if lvl && t % (2 * half) == 0 {
            self.tx_cycles += 1;
        }
        Word::lfps(lvl)
    }
}

// =====================================================================================================================================================
// the observer
// =====================================================================================================================================================

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OneCh {
    Own,
    ClkSw(u64),
    Fwd,
}

#[derive(Clone, Debug)]
pub struct OneObs {
    lanes: usize,
    tick: u64,
    tol: u64,
    pub active: bool,
    i: usize,
    mask: u8,
    ll: usize,
    /// First time the LFPS may appear on the transmitter (an asymmetric transition: tActivateNewTx after the LT_SwitchAck), 0: none.
    earliest: u64,
    rx_first: u64,
    rx_lit: bool,
    rx_cycles: u32,
    idec: Vec<LaneRx4>,
    seen: Vec<LaneSeen>,
    ph: [bool; 4],
    tx_first: u64,
    tx_cycles: u32,
    tx_lit: bool,
    tx_last: u64,
    lfps_done: bool,
    first_ts: bool,
    n_ts: u32,
    sent_ts2: bool,
    odec: Vec<LaneRx4>,
    ch: OneCh,
    cond: u64,
    pub just_fwd: bool,
    pub hits: Vec<(Rule, u64, String)>,
    x6: bool,
}

impl OneObs {
    pub fn new(lanes: usize, tick: u64) -> OneObs {
        OneObs {
            lanes,
            tick,
            tol: tick,
            active: false,
            i: 0,
            mask: 0,
            ll: 0,
            earliest: 0,
            rx_first: 0,
            rx_lit: false,
            rx_cycles: 0,
            idec: (0..lanes).map(LaneRx4::new).collect(),
            seen: vec![LaneSeen::default(); lanes],
            ph: [false; 4],
            tx_first: 0,
            tx_cycles: 0,
            tx_lit: false,
            tx_last: 0,
            lfps_done: false,
            first_ts: false,
            n_ts: 0,
            sent_ts2: false,
            odec: (0..lanes).map(LaneRx4::new).collect(),
            ch: OneCh::Own,
            cond: 0,
            just_fwd: false,
            hits: Vec::new(),
            x6: false,
        }
    }

    pub fn start(&mut self, i: usize, mask: u8, ll: usize, earliest: u64) {
        let hits = std::mem::take(&mut self.hits);
        *self = OneObs::new(self.lanes, self.tick);
        self.hits = hits;
        self.active = true;
        self.i = i;
        self.mask = mask;
        self.ll = ll;
        self.earliest = earliest;
    }

    pub fn initiator(&self) -> usize {
        self.i
    }

    fn flag(&mut self, r: Rule, t: u64, m: String) {
        if self.hits.iter().filter(|h| h.0 == r).count() < 8 {
            self.hits.push((r, t, m));
        }
    }

    pub fn phase(&mut self, p: u8) {
        if p < 4 {
            self.ph[p as usize] = true;
        }
    }

    fn in_mask(&self, l: usize) -> bool {
        self.mask & (1 << l) != 0
    }

    fn all(&self, f: impl Fn(&LaneSeen) -> bool) -> bool {
        (0..self.lanes).filter(|&l| self.in_mask(l)).all(|l| f(&self.seen[l]))
    }

    /// The input of the initiator's receiver at `t`.
    pub fn rx(&mut self, t: u64, inp: &Pins) {
        let w = inp.lane[self.ll];
        if w.kind == Kind::Lfps {
            let lvl = w.d & 1 == 1;
            if self.rx_first == 0 {
                self.rx_first = t;
            }
            if lvl && !self.rx_lit {
                self.rx_cycles += 1;
            }
            self.rx_lit = lvl;
        } else {
            self.rx_lit = false;
        }
        let mk = self.mask;
        for l in (0..self.lanes).filter(|&l| mk & (1 << l) != 0) {
            if let Some(Rx4::Ts { kind, value, body_ok: true }) = self.idec[l].push(&inp.lane[l]) {
                let s = &mut self.seen[l];
                match (kind, value) {
                    (TsKind::Ts1, 2) => s.f[0] = true,
                    (TsKind::Ts2, 4) => s.f[1] = true,
                    (TsKind::Ts3, _) => {
                        if !s.f[2] {
                            s.ts3_at = t;
                        }
                        s.f[2] = true;
                    }
                    _ => {}
                }
            }
        }
    }

    /// The output of the other Port's transmitters at `t`. Returns true while the channel does not forward.
    pub fn tx(&mut self, t: u64, out: &Pins) -> bool {
        let tol = self.tol;
        self.just_fwd = false;
        let w = out.lane[self.ll];
        // X6 / X10: the forwarded LFPS
        if w.kind == Kind::Lfps {
            let lvl = w.d & 1 == 1;
            if self.tx_first == 0 {
                self.tx_first = t;
                if self.earliest != 0 && t + tol < self.earliest {
                    self.flag(Rule::RtAsymLfps, t, format!("LFPS on the new transmitter {} ps before tActivateNewTx after the LT_SwitchAck elapsed", self.earliest - t));
                } else if self.earliest != 0 && self.rx_first == 0 {
                    self.flag(Rule::RtAsymLfps, t, "LFPS on the new transmitter before the new receiver detected LFPS".into());
                }
            }
            if lvl && !self.tx_lit {
                self.tx_cycles += 1;
            }
            self.tx_lit = lvl;
            self.tx_last = t;
        } else {
            self.tx_lit = false;
            if self.tx_first != 0 && !self.lfps_done && self.ch == OneCh::Own {
                self.lfps_done = true;
                let after = self.tx_cycles;
                if after + 1 < 16 || !self.ph[0] {
                    self.flag(Rule::RtExitLfpsStop, t, format!("LFPS stopped after {after} cycles with the CL0s_EXIT of Phase 00t {}seen (16 cycles and the Phase 00t required)", if self.ph[0] { "" } else { "not " }));
                }
            }
        }
        if self.tx_first == 0 && !self.x6 && self.rx_first != 0 {
            let lim = self.rx_first + T_OB_CL1_FWD_MAX;
            let lim = if self.earliest != 0 { lim.max(self.earliest + T_OB_CL1_FWD_MAX) } else { lim };
            if t > lim + tol {
                self.x6 = true;
                self.flag(Rule::RtExitLfps, t, format!("no LFPS on the transmitter {} ps after the first LFPS cycle arrived (tOBCL1ForwardLFPS {} ps)", t - self.rx_first, T_OB_CL1_FWD_MAX));
            }
        }
        if self.ch == OneCh::Fwd {
            return false;
        }
        // tPreData
        if w.kind == Kind::Set && !self.first_ts && self.tx_first != 0 {
            self.first_ts = true;
            let idle = t.saturating_sub(self.tx_last).saturating_sub(self.tick);
            if idle + tol < T_PRE_DATA_MIN || idle > T_PRE_DATA_MAX + tol {
                self.flag(Rule::RtExitLfpsStop, t, format!("{idle} ps of idle between the last LFPS cycle and TS1 (tPreData {} .. {} ps)", T_PRE_DATA_MIN, T_PRE_DATA_MAX));
            }
        }
        let clksw = w.kind == Kind::Set && w.d == gen4::pack_set(&gen4::TS2_CLKSW) as u128;
        match self.ch {
            OneCh::Own if clksw => {
                self.ch = OneCh::ClkSw(t);
                let ts3 = self.all(|s| s.f[2]);
                if !ts3 {
                    self.flag(Rule::RtExitTrain, t, "TS2.clksw before TS3 was detected on every lane of the exit".into());
                } else {
                    let t3 = (0..self.lanes).filter(|&l| self.in_mask(l)).map(|l| self.seen[l].ts3_at).max().unwrap_or(0);
                    self.cond = t3;
                    if t > t3 + T_TS3_DETECT_MAX + tol {
                        self.flag(Rule::RtExitClockSwitch, t, format!("TS2.clksw {} ps after TS3 was detected (tTS3Detect {} ps)", t - t3, T_TS3_DETECT_MAX));
                    }
                }
            }
            OneCh::ClkSw(since) if !clksw => {
                self.ch = OneCh::Fwd;
                self.active = false;
                self.just_fwd = true;
                let dur = t - since;
                if dur + tol < T_PRE_CLK_SW_MIN || dur > T_PRE_CLK_SW_MAX + tol {
                    self.flag(Rule::RtExitClockSwitch, t, format!("TS2.clksw for {dur} ps (tPreClkSw {} .. {} ps)", T_PRE_CLK_SW_MIN, T_PRE_CLK_SW_MAX));
                }
                if self.cond != 0 && t > self.cond + T_SWITCH_NO_SSC_MAX + tol {
                    self.flag(Rule::RtExitClockSwitch, t, format!("forwarding resumed {} ps after TS3 was received (tSwitchNoSSC {} ps)", t - self.cond, T_SWITCH_NO_SSC_MAX));
                }
                return false;
            }
            _ => {}
        }
        if self.ch == OneCh::Own {
            let mk = self.mask;
            for l in (0..self.lanes).filter(|&l| mk & (1 << l) != 0) {
                if let Some(Rx4::Ts { kind, value, body_ok: true }) = self.odec[l].push(&out.lane[l]) {
                    if l == self.ll {
                        self.ts_sent(t, kind, value);
                    }
                }
            }
        }
        true
    }

    fn ts_sent(&mut self, t: u64, kind: TsKind, value: u8) {
        let first = self.n_ts == 0;
        self.n_ts += 1;
        let mut bad: Option<String> = None;
        match kind {
            TsKind::Ts1 => {
                if first && value != 1 {
                    bad = Some(format!("the first Training Sequence is TS1 with Indication {value} (1h required)"));
                } else if value == 2 && !self.all(|s| s.f[0]) {
                    bad = Some("TS1 with Indication 2h before TS1 with 2h was detected on every lane of the exit".into());
                } else if value != 1 && value != 2 {
                    bad = Some(format!("TS1 with Indication {value}"));
                }
                if self.sent_ts2 {
                    bad = Some("TS1 after TS2".into());
                }
            }
            TsKind::Ts2 => {
                if !self.sent_ts2 {
                    self.sent_ts2 = true;
                    if !self.ph[1] {
                        bad = Some("TS2 before the CL0s_EXIT with Phase 01t arrived".into());
                    }
                }
                if value == 4 && !self.all(|s| s.f[1]) {
                    bad = Some("TS2 with Indication 4h before TS2 with 4h was detected on every lane of the exit".into());
                } else if value != 3 && value != 4 {
                    bad = Some(format!("TS2 with Indication {value}"));
                }
            }
            TsKind::Ts3 | TsKind::Ts4 => bad = Some(format!("{kind:?} generated by the Re-timer (it forwards the Router's TS3 / TS4)")),
        }
        if let Some(m) = bad {
            self.flag(Rule::RtExitTrain, t, m);
        }
    }
}
