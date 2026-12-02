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
}

impl LaneRt {
    /// Re-timer number `k` (1 .. `n_rt`, counted from Router A) of a Link with `n_rt` on-board Re-timers, `lanes` lanes per direction.
    pub fn new(spd: Gen, k: usize, n_rt: usize, lanes: usize, fault: u32) -> LaneRt {
        let tick = spd.tick_ps();
        let max = latency_max_ps(spd);
        let lat = if fault == rtfault::LATENCY_HIGH { 2 * max } else { max - tick.min(max / 2) };
        let ticks = (lat / tick) as usize;
        let lat_ps = ticks as u64 * tick;
        LaneRt { spd, n_rt, k, dly: [SkewLine::new([ticks; 3]), SkewLine::new([ticks; 3])], rx: [LaneRx4::new(0), LaneRx4::new(0)], lanes, pend_off: [None; 2], off: [None; 2], armed: [false; 2], fault, rxc_state: 0, forwarding: false, modified: false, lat_ps }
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
                        Rx4::ClOff { index, .. } if index == self.index(d) => {
                            let tx_off = match self.fault {
                                rtfault::TX_OFF_LATE => 300 * NS,
                                rtfault::TX_OFF_EARLY => 10 * NS,
                                _ => T_RT_TX_OFF_USED,
                            };
                            self.pend_off[d] = Some(t + self.lat_ps + tx_off);
                        }
                        Rx4::ClOff { index, .. } if index < self.index(d) => self.armed[d] = true,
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
}

impl LaneRtChk {
    pub fn new(spd: Gen, rt: &LaneRt, lanes: usize) -> LaneRtChk {
        LaneRtChk { spd, idx: [rt.index(0), rt.index(1)], lanes, fifo: Default::default(), rx_out: [LaneRx4::new(0), LaneRx4::new(0)], t_fwd: [None; 2], shut: [false; 2], prev_out_active: [false; 2], hits: Vec::new(), tol: spd.tick_ps() }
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

    /// One line unit of direction `d`: `inp` entered the Re-timer, `out` left it.
    pub fn feed(&mut self, t: u64, d: usize, inp: &Pins, out: &Pins) {
        let max = latency_max_ps(self.spd);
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
                    Rx4::ClOff { index, .. } if index == self.idx[d] => self.t_fwd[d] = Some(t),
                    _ => {}
                }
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
                self.t_fwd[d] = None;
                for l in 0..3 {
                    self.fifo[d][l].clear();
                }
                self.rx_out[d].deactivate();
            }
        }
        if self.shut[d] && out.lane[0].kind == Kind::Lfps {
            self.shut[d] = false;
        }
        self.prev_out_active[d] = active;
    }
}
