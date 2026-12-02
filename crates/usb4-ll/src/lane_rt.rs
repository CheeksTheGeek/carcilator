// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The lane side of an on-board Re-timer (Re-Timer Specification 2.0, 4.2, 4.6): a Re-timer Channel per direction that forwards what its receiver sees to the corresponding
//! transmitter without adding, discarding or changing a bit or trit (4.2.3.2), within tLatency (Table 4-6), and that shuts its transmitters down when it forwards the Gen 4
//! CL_OFF Ordered Set whose Index is the one the Router gave to this Re-timer (4.2.4.1.2), tRtTxOff after forwarding its first trit. It leaves that state when LFPS arrives
//! on the Lane 0 receiver and forwards it (4.2.4.3.2). Defined here: the exits of CL0s / CL1 / CL2 are forwarded transparently (the Re-timer does not run its own TS1 / TS2
//! handshake per Port, 4.2.4.3.2.1), a Re-timer works on a symmetric Link, and the Index of direction B to A is counted from Router B.
//!
//! `LaneRtChk` observes one Re-timer (what enters and what leaves) and applies the rules U4L-X3 .. U4L-X5.

use crate::gen4::TsKind;
use crate::lane::{LaneRx4, Rx4};
use crate::line::*;
use crate::rt_exit::RtExit;
use crate::rt_exit_chk::ExitObs;
use crate::rt_one::{OneObs, RtOne};
use crate::gen4::Ctl;
use crate::rules::Rule;
use crate::skew::SkewLine;
use crate::t::*;
use std::collections::VecDeque;

/// Faults of the Re-timer model (the defects the rules U4L-X3 .. X5 must catch).
pub mod rtfault {
    pub const NONE: u32 = 0;
    /// The Channel latency is twice the maximum of Table 4-6 (U4L-X3).
    pub const LATENCY_HIGH: u32 = 1;
    /// A Set of Lane 1 leaves with one trit changed (U4L-X4).
    pub const MODIFY: u32 = 2;
    /// The transmitters shut down 300 ns after the first trit of the CL_OFF with the Re-timer's Index (U4L-X5).
    pub const TX_OFF_LATE: u32 = 3;
    /// The transmitters shut down 10 ns after it (U4L-X5).
    pub const TX_OFF_EARLY: u32 = 4;
    // the faults of the CL1 / CL2 exit flow are `crate::rt_exit::xfault` (20 ..)
}

/// tRtTxOff of a Gen 4 Re-timer (Table 4-6): 50 .. 150 ns; the model uses 100 ns.
pub const T_RT_TX_OFF_MIN_G4: u64 = 50 * NS;
pub const T_RT_TX_OFF_MAX_G4: u64 = 150 * NS;
const T_RT_TX_OFF_USED: u64 = 100 * NS;

/// Maximum latency of an on-board Re-timer Channel (tLatency2 / tLatency3 / tLatency4).
pub fn latency_max_ps(g: Gen) -> u64 {
    match g {
        Gen::G2 => 50 * NS,
        _ => 30 * NS,
    }
}

#[derive(Clone, Debug)]
pub struct LaneRt {
    spd: Gen,
    n_rt: usize,
    k: usize,
    dly: [SkewLine; 2],
    rx: [LaneRx4; 2],
    lanes: usize,
    /// Output time at which the transmitters of the direction shut down, and the time they did.
    pend_off: [Option<u64>; 2],
    off: [Option<u64>; 2],
    /// A CL_OFF with a smaller Index than this Re-timer's went by: the Channel closes when the upstream transmitter stops (the stream of a Re-timer further up ends before the run
    /// with this Re-timer's Index can arrive, defined here).
    armed: [bool; 2],
    pub fault: u32,
    rxc_state: u8,
    forwarding: bool,
    modified: bool,
    lat_ps: u64,
    /// The Gen 4 CL1 / CL2 exit flow of this Re-timer (own LFPS and TS1 / TS2 handshake per Port) and the CLx State of the CL_OFF with its Index in each direction.
    xit: RtExit,
    /// The one-direction exit (CL0s exit, new lane of an asymmetric transition).
    one: RtOne,
    cl_state: [u8; 2],
}

impl LaneRt {
    /// Re-timer number `k` (1 .. `n_rt`, counted from Router A) of a Link with `n_rt` on-board Re-timers, `lanes` lanes per direction.
    pub fn new(spd: Gen, k: usize, n_rt: usize, lanes: usize, fault: u32) -> LaneRt {
        let tick = spd.tick_ps();
        let max = latency_max_ps(spd);
        let lat = if fault == rtfault::LATENCY_HIGH { 2 * max } else { max - tick.min(max / 2) };
        let ticks = (lat / tick) as usize;
        let lat_ps = ticks as u64 * tick;
        LaneRt { spd, n_rt, k, dly: [SkewLine::new([ticks; 3]), SkewLine::new([ticks; 3])], rx: [LaneRx4::new(0), LaneRx4::new(0)], lanes, pend_off: [None; 2], off: [None; 2], armed: [false; 2], fault, rxc_state: 0, forwarding: false, modified: false, lat_ps, xit: RtExit::new(lanes.min(3), tick, fault), one: RtOne::new(lanes.min(3), tick, fault), cl_state: [0; 2] }
    }

    /// The Index the Routers gave to this Re-timer for the direction `d` (0: A to B).
    pub fn index(&self, d: usize) -> u8 {
        (if d == 0 { self.k } else { self.n_rt + 1 - self.k }) as u8
    }

    /// SET_RX_COMPLIANCE at the Re-timer (Re-Timer Specification 2.0 5.x, USB4 Tables 8-67 / 8-68 with the ECN "SET_RX_COMPLIANCE Operation Data for Re-timer"): the Completion Data is the
    /// Receiver State, 000b not ready for PAM3, 001b ready for PAM3 (the Channel's receiver is synchronized), 010b ready for Clock Switch (the operation with Transmitter State 010b / 011b
    /// arrived), and a Clock Switch field of 1 lets the Channel go to Forwarding in the Router-facing direction (`compliance_forwarding`). `None`: a reserved value.
    pub fn set_rx_compliance(&mut self, meta: u32, rx_synchronized: bool) -> Option<u32> {
        let m = crate::port::rxc::RxcMeta::from_dw(meta);
        if m.tx_state > 3 || m.adapter > 2 {
            return None;
        }
        self.rxc_state = self.rxc_state.max(m.tx_state);
        if m.clock_switch && self.rxc_state >= 2 && rx_synchronized {
            self.forwarding = true;
        }
        Some(if !rx_synchronized {
            0
        } else if self.rxc_state >= 2 {
            2
        } else {
            1
        })
    }

    /// The Channel is in Forwarding in the Router-facing direction after SET_RX_COMPLIANCE with Clock Switch = 1.
    pub fn compliance_forwarding(&self) -> bool {
        self.forwarding
    }

    pub fn latency_ps(&self) -> u64 {
        self.lat_ps
    }

    pub fn is_off(&self, d: usize) -> bool {
        self.off[d].is_some() || self.pend_off[d].is_some()
    }

    /// One line unit of direction `d` at time `t`: `inp` is what the receiver sees, the result is what the transmitter sends.
    pub fn push(&mut self, t: u64, d: usize, inp: &Pins) -> Pins {
        if self.spd == Gen::G4 {
            let w0 = inp.lane[0];
            if self.off[d].is_none() && self.pend_off[d].is_none() {
                if let Some(ev) = self.rx[d].push(&w0) {
                    match ev {
                        Rx4::Ts { kind: TsKind::Ts4, value: 15, .. } => self.rx[d].activate(self.lanes),
                        Rx4::ClOff { state, index } if index == self.index(d) => {
                            self.cl_state[d] = state;
                            let tx_off = match self.fault {
                                rtfault::TX_OFF_LATE => 300 * NS,
                                rtfault::TX_OFF_EARLY => 10 * NS,
                                _ => T_RT_TX_OFF_USED,
                            };
                            self.pend_off[d] = Some(t + self.lat_ps + tx_off);
                        }
                        Rx4::ClOff { index, .. } if index < self.index(d) => self.armed[d] = true,
                        Rx4::FirstOs(Ctl::Cl0sExit(p)) if self.one.active && d == 1 - self.one.i => self.one.phase(p),
                        _ => {}
                    }
                }
                if self.armed[d] && w0.kind == Kind::Ei {
                    self.armed[d] = false;
                    self.pend_off[d] = Some(t + self.lat_ps);
                }
            }
        }
        let mut out = self.dly[d].push(inp);
        if let Some(at) = self.pend_off[d] {
            if t >= at {
                self.off[d] = Some(t);
                self.pend_off[d] = None;
            }
        }
        if self.spd == Gen::G4 {
            // CL1 / CL2 exit: both directions are off and LFPS arrives on a Lane 0 receiver: the Re-timer runs its own handshake per Port (rt_exit.rs)
            if !self.xit.active && inp.lane[0].kind == Kind::Lfps && self.off[0].is_some() && self.off[1].is_some() {
                let kind = if self.cl_state == [2, 2] { 2 } else { 1 };
                let shut = [self.off[1].unwrap_or(t), self.off[0].unwrap_or(t)];
                self.xit.start(t, d, kind, shut);
                for e in 0..2 {
                    self.off[e] = None;
                    self.pend_off[e] = None;
                    self.armed[e] = false;
                    self.rx[e].deactivate();
                }
            }
            // CL0s exit: one direction is off and LFPS arrives on its Lane 0 receiver: the Re-timer runs its own handshake on that Port's transmitters (rt_one.rs)
            if !self.xit.active && !self.one.active && inp.lane[0].kind == Kind::Lfps && self.off[d].is_some() && self.off[1 - d].is_none() && self.pend_off[1 - d].is_none() {
                self.one.start(t, d, (1u8 << self.lanes) - 1, 0, 0);
                self.off[d] = None;
                self.pend_off[d] = None;
                self.armed[d] = false;
                self.rx[d].deactivate();
            }
            if self.one.active && d == self.one.i {
                self.one.rx(t, inp);
                if let Some(o) = self.one.tx(t, &out) {
                    return o;
                }
            }
            if self.xit.active {
                self.xit.rx(t, d, inp);
                if let Some(o) = self.xit.tx(t, 1 - d, &out) {
                    return o;
                }
            }
        }
        if self.off[d].is_some() {
            if out.lane[0].kind == Kind::Lfps {
                self.off[d] = None;
                self.armed[d] = false;
                self.rx[d].deactivate();
            } else {
                for l in 0..3 {
                    out.lane[l] = Word::EI;
                }
            }
        } else if self.fault == rtfault::MODIFY && !self.modified && out.lane[1].kind == Kind::Set && t > 200_000_000 {
            self.modified = true;
            out.lane[1].d ^= 1;
        }
        out
    }
}

/// Observer of one Re-timer: the rules of the Channel (forwarding, latency, shutdown time).
#[derive(Clone, Debug)]
pub struct LaneRtChk {
    spd: Gen,
    idx: [u8; 2],
    lanes: usize,
    fifo: [[VecDeque<(u64, Word)>; 3]; 2],
    rx_out: [LaneRx4; 2],
    t_fwd: [Option<u64>; 2],
    shut: [bool; 2],
    prev_out_active: [bool; 2],
    hits: Vec<(Rule, u64, String)>,
    tol: u64,
    /// The observer of the CL1 / CL2 exit flow, the time each direction shut down and the CLx State of its CL_OFF.
    xo: ExitObs,
    xo1: OneObs,
    lat_ps: u64,
    pdec: [LaneRx4; 2],
    shut_t: [u64; 2],
    cl_state: [u8; 2],
    armed: [bool; 2],
}

impl LaneRtChk {
    pub fn new(spd: Gen, rt: &LaneRt, lanes: usize) -> LaneRtChk {
        LaneRtChk { spd, idx: [rt.index(0), rt.index(1)], lanes, fifo: Default::default(), rx_out: [LaneRx4::new(0), LaneRx4::new(0)], t_fwd: [None; 2], shut: [false; 2], prev_out_active: [false; 2], hits: Vec::new(), tol: spd.tick_ps(), xo: ExitObs::new(lanes.min(3), spd.tick_ps()), xo1: OneObs::new(lanes.min(3), spd.tick_ps()), lat_ps: rt.latency_ps(), pdec: [LaneRx4::new(0), LaneRx4::new(0)], shut_t: [0; 2], cl_state: [0; 2], armed: [false; 2] }
    }

    pub fn rule_ids(&self) -> std::collections::BTreeSet<&'static str> {
        self.hits.iter().map(|h| h.0.id()).collect()
    }

    pub fn hits(&self) -> &[(Rule, u64, String)] {
        &self.hits
    }

    fn flag(&mut self, r: Rule, t: u64, m: String) {
        if self.hits.iter().filter(|h| h.0 == r).count() < 8 {
            self.hits.push((r, t, m));
        }
    }

    /// Forwarding resumes with this unit of direction `d`: the units that entered before the one it forwards were consumed. The unit that was forwarded is the one with the same content whose
    /// age is closest to the Channel's latency (a Training Sequence repeats its first Set every 16 units, so the content alone is ambiguous).
    fn align(&mut self, t: u64, d: usize, out: &Pins) {
        for l in 0..3 {
            let w = out.lane[l];
            if w.kind == Kind::Ei {
                continue;
            }
            let lat = self.lat_ps;
            let best = self.fifo[d][l].iter().enumerate().filter(|(_, (_, wi))| wi.kind == w.kind && wi.d == w.d && wi.s == w.s && wi.first == w.first).min_by_key(|(_, (ti, _))| (t.saturating_sub(*ti)).abs_diff(lat)).map(|(n, _)| n);
            if let Some(n) = best {
                self.fifo[d][l].drain(..n);
            }
        }
    }

    /// One line unit of direction `d`: `inp` entered the Re-timer, `out` left it.
    pub fn feed(&mut self, t: u64, d: usize, inp: &Pins, out: &Pins) {
        let max = latency_max_ps(self.spd);
        if self.spd == Gen::G4 {
            if !self.xo.active && self.shut[0] && self.shut[1] && inp.lane[0].kind == Kind::Lfps {
                // CL1 / CL2 exit: both directions are off and LFPS arrives: the Re-timer's own handshake per Port starts (rt_exit.rs)
                self.xo.start(if self.cl_state == [2, 2] { 2 } else { 1 }, [self.shut_t[1], self.shut_t[0]]);
                self.shut = [false; 2];
                self.armed = [false; 2];
                self.t_fwd = [None; 2];
                for e in 0..2 {
                    for l in 0..3 {
                        self.fifo[e][l].clear();
                    }
                }
            }
            // the CL0s_EXIT Ordered Sets that enter in this direction (rule observer of the one-direction exit)
            if inp.lane[0].kind == Kind::Lfps {
                self.pdec[d].deactivate();
            }
            if let Some(ev) = self.pdec[d].push(&inp.lane[0]) {
                match ev {
                    Rx4::Ts { kind: TsKind::Ts4, value: 15, .. } => self.pdec[d].activate(self.lanes),
                    Rx4::FirstOs(Ctl::Cl0sExit(p)) if self.xo1.active && d == 1 - self.xo1.initiator() => self.xo1.phase(p),
                    _ => {}
                }
            }
            if !self.xo.active && !self.xo1.active && inp.lane[0].kind == Kind::Lfps && self.shut[d] && !self.shut[1 - d] {
                self.xo1.start(d, (1u8 << self.lanes) - 1, 0, 0);
                self.shut[d] = false;
                self.armed[d] = false;
                self.t_fwd[d] = None;
                for l in 0..3 {
                    self.fifo[d][l].clear();
                }
            }
            if self.xo1.active && d == self.xo1.initiator() {
                self.xo1.rx(t, inp);
                let own = self.xo1.tx(t, out);
                let hits: Vec<(Rule, u64, String)> = self.xo1.hits.drain(..).collect();
                for h in hits {
                    self.flag(h.0, h.1, h.2);
                }
                if own {
                    for l in 0..3 {
                        if inp.lane[l].kind != Kind::Ei {
                            self.fifo[d][l].push_back((t, inp.lane[l]));
                        }
                        while self.fifo[d][l].front().is_some_and(|&(ti, _)| t > ti + 2 * max + self.tol) {
                            self.fifo[d][l].pop_front();
                        }
                    }
                    return;
                }
                if self.xo1.just_fwd {
                    self.align(t, d, out);
                }
            }
            if self.xo.active {
                let own = self.xo.feed(t, d, inp, out);
                let hits: Vec<(Rule, u64, String)> = self.xo.hits.drain(..).collect();
                for h in hits {
                    self.flag(h.0, h.1, h.2);
                }
                if own {
                    // the units that enter meanwhile wait for the Channel to forward again
                    for l in 0..3 {
                        if inp.lane[l].kind != Kind::Ei {
                            self.fifo[d][l].push_back((t, inp.lane[l]));
                        }
                        while self.fifo[d][l].front().is_some_and(|&(ti, _)| t > ti + 2 * max + self.tol) {
                            self.fifo[d][l].pop_front();
                        }
                    }
                    return;
                }
                if self.xo.just_fwd[1 - d] {
                    // forwarding resumes with this unit: the units that entered before it are not forwarded
                    self.align(t, d, out);
                }
            }
        }
        for l in 0..3 {
            // a shut Re-timer drops everything but LFPS on Lane 0 (the Index whose CL_OFF it forwarded closed the Channel)
            let keep = !self.shut[d] || (l == 0 && inp.lane[0].kind == Kind::Lfps);
            if inp.lane[l].kind != Kind::Ei && keep {
                self.fifo[d][l].push_back((t, inp.lane[l]));
            }
            let w = out.lane[l];
            if w.kind != Kind::Ei {
                match self.fifo[d][l].pop_front() {
                    None => self.flag(Rule::RtLaneForward, t, format!("dir {d} lane {l}: a unit leaves that did not enter (a Re-timer adds no bits or trits)")),
                    Some((ti, wi)) => {
                        if wi.kind != w.kind || wi.d != w.d || wi.s != w.s {
                            self.flag(Rule::RtLaneForward, t, format!("dir {d} lane {l}: the unit that left differs from the unit that entered (a Re-timer changes no bit or trit)"));
                        }
                        let lat = t - ti;
                        if lat > max + self.tol {
                            self.flag(Rule::RtLaneLatency, t, format!("dir {d} lane {l}: {lat} ps from receive to transmit (tLatency max {max} ps)"));
                        }
                    }
                }
            } else if !self.shut[d] {
                // electrical idle out while units wait: they were discarded unless the Channel shut down (checked below)
            }
            if let Some(&(ti, _)) = self.fifo[d][l].front() {
                if !self.shut[d] && t > ti + 2 * max + self.tol && out.lane[l].kind == Kind::Ei && self.t_fwd[d].is_none() {
                    self.flag(Rule::RtLaneForward, t, format!("dir {d} lane {l}: a unit that entered {} ps ago was discarded", t - ti));
                    self.fifo[d][l].clear();
                }
            }
        }
        if self.spd != Gen::G4 {
            return;
        }
        // shutdown: first trit of the first CL_OFF with this Re-timer's Index on the transmitter, then electrical idle within tRtTxOff
        if !self.shut[d] && self.t_fwd[d].is_none() {
            if let Some(ev) = self.rx_out[d].push(&out.lane[0]) {
                match ev {
                    Rx4::Ts { kind: TsKind::Ts4, value: 15, .. } => self.rx_out[d].activate(self.lanes),
                    Rx4::ClOff { index, state } if index == self.idx[d] => {
                        self.t_fwd[d] = Some(t);
                        self.cl_state[d] = state;
                    }
                    // a CL_OFF with a smaller Index went by: the Channel closes when the upstream transmitter stops (the model's choice, `LaneRt::armed`)
                    Rx4::ClOff { index, state } if index < self.idx[d] => {
                        self.armed[d] = true;
                        self.cl_state[d] = state;
                    }
                    _ => {}
                }
            }
            if self.armed[d] && out.lane[0].kind == Kind::Ei && !self.shut[d] && self.t_fwd[d].is_none() {
                self.armed[d] = false;
                self.shut[d] = true;
                self.shut_t[d] = t;
                for l in 0..3 {
                    self.fifo[d][l].clear();
                }
                self.rx_out[d].deactivate();
            }
        }
        let active = out.lane.iter().take(self.lanes).any(|w| w.kind != Kind::Ei);
        if let Some(tf) = self.t_fwd[d] {
            if !active && self.prev_out_active[d] {
                let dt = t - tf;
                if dt + self.tol < T_RT_TX_OFF_MIN_G4 || dt > T_RT_TX_OFF_MAX_G4 + self.tol {
                    self.flag(Rule::RtLaneTxOff, t, format!("dir {d}: transmitters off {dt} ps after the first trit of the CL_OFF with Index {} (tRtTxOff {} .. {} ps)", self.idx[d], T_RT_TX_OFF_MIN_G4, T_RT_TX_OFF_MAX_G4));
                }
                self.shut[d] = true;
                self.shut_t[d] = t;
                self.t_fwd[d] = None;
                for l in 0..3 {
                    self.fifo[d][l].clear();
                }
                self.rx_out[d].deactivate();
            }
        }
        if self.shut[d] && out.lane[0].kind == Kind::Lfps {
            self.shut[d] = false;
            self.armed[d] = false;
        }
        self.prev_out_active[d] = active;
    }
}
