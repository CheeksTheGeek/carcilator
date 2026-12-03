// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Gen 4 CL1 / CL2 exit of an on-board Re-timer (Re-Timer Specification 2.0, 4.2.4.3.2.2, 4.1.3.2, Table 4-6): the Re-timer does not forward the exit between the
//! Routers. It runs the LFPS handshake and the Gen 4 TS1 / TS2 handshake **per Port**: the LFPS of the Router that exits is answered on that Port and forwarded to the
//! other Port; on each Port the transmitters send TS1 (Indication 1h, 2h) and TS2 (3h, 4h) of their own; when the receivers of one Port detect TS3 the corresponding
//! transmitters of the other Port send TS2.clksw (tPreClkSw) and then forward what that receiver sees (the Clock Switch Flow, 4.1.3.2).
//!
//! Defined here (the specification gives a range, a recommendation or nothing): an on-board Re-timer forwards the first LFPS after 1 us (CL1) / 5 us (CL2) (recommended
//! maximum tOBCL1ForwardLFPS 10 us / tOBCL2ForwardLFPS 20 us), answers the Router on its own Port after 500 ns (maximum tWarmUpCL1 21 us / tWarmUpCL2 250 us), starts the
//! Clock Switch 1 us after the last condition holds (tTS3Detect maximum 2 us), sends TS2.clksw for 2.5 us (tPreClkSw 2 .. 3 us), and "finished PAM3 equalization" is the
//! moment every lane of the Port has received a TS2.

use crate::gen4::{self, TsKind};
use crate::lane::{LaneRx4, LaneTx4, Rx4};
use crate::line::*;
use crate::t::*;

pub const T_RT_FWD_CL1: u64 = 1 * US;
pub const T_RT_FWD_CL2: u64 = 5 * US;
pub const T_RT_ANSWER: u64 = 500 * NS;
pub const T_RT_TS3_DETECT: u64 = 1 * US;
pub const T_RT_PRE_CLK_SW: u64 = 2500 * NS;
/// tOBCL1ForwardLFPS / tOBCL2ForwardLFPS (Table 4-6, recommended maximum), tTS3Detect, tPreClkSw, tSwitchNoSSC (Table 4-6).
pub const T_OB_CL1_FWD_MAX: u64 = 10 * US;
pub const T_OB_CL2_FWD_MAX: u64 = 20 * US;
pub const T_TS3_DETECT_MAX: u64 = 2 * US;
pub const T_PRE_CLK_SW_MIN: u64 = 2 * US;
pub const T_PRE_CLK_SW_MAX: u64 = 3 * US;
pub const T_SWITCH_NO_SSC_MAX: u64 = 10 * US;

/// Faults of the exit flow (U4L-X6 .. X9).
pub mod xfault {
    /// The LFPS is forwarded 3 times the recommended maximum after the first cycle (U4L-X6).
    pub const FWD_LATE: u32 = 20;
    /// The answer to the Router on its own Port comes after 2 times tWarmUpCLx (U4L-X6).
    pub const ANSWER_LATE: u32 = 21;
    /// The LFPS on a Port stops after 4 cycles (U4L-X7).
    pub const LFPS_SHORT: u32 = 22;
    /// The first TS1 follows the last LFPS after 400 ns instead of tPreData (U4L-X7).
    pub const PREDATA_LONG: u32 = 23;
    /// TS2 is sent after only 4 TS1 with Indication 2h (U4L-X8).
    pub const TS1_FEW: u32 = 24;
    /// The Clock Switch starts 5 us after the last condition (U4L-X9).
    pub const SWITCH_LATE: u32 = 26;
    /// TS2.clksw is sent for 1 us (U4L-X9).
    pub const CLKSW_SHORT: u32 = 27;
    /// TS2.clksw is sent for 6 us (U4L-X9).
    pub const CLKSW_LONG: u32 = 28;
    /// The Clock Switch starts as soon as both Ports entered the TS2 stage, before the Router's TS3 and before 16 TS2 with Indication 4h were sent (U4L-X8).
    pub const SWITCH_EARLY: u32 = 29;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum XSt {
    Idle,
    Lfps,
    PreData(u64),
    Train,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ch {
    Train,
    ClkSw(u64),
    Fwd,
}

/// What a lane's receiver has seen: 0 TS1, 1 TS2, 2 TS3, 3 TS4, 4 TS1 with Indication 2h, 5 TS2 with 4h.
#[derive(Clone, Debug, Default)]
struct Seen {
    f: [bool; 6],
    ts3_at: u64,
}

#[derive(Clone, Debug)]
struct XPort {
    // receiver
    rx_cycles: u32,
    rx_lvl: bool,
    rx_seen: bool,
    rx_end: Option<u64>,
    rx_on_at: Option<u64>,
    rx_on: bool,
    first_lfps: Option<u64>,
    dec: Vec<LaneRx4>,
    seen: Vec<Seen>,
    // transmitter
    st: XSt,
    start_at: Option<u64>,
    ticks: u64,
    tx_cycles: u32,
    at_detect: u32,
    tx: Vec<LaneTx4>,
    sub: u8,
    ind: u8,
    sent_ind: u32,
    ts2_4_sent: u32,
    n_sent: u32,
    at_sub1: u64,
    /// Time at which the 16th TS2 with Indication 4h was queued.
    at16: u64,
}

impl XPort {
    fn new(lanes: usize) -> XPort {
        XPort {
            rx_cycles: 0,
            rx_lvl: false,
            rx_seen: false,
            rx_end: None,
            rx_on_at: None,
            rx_on: false,
            first_lfps: None,
            dec: (0..lanes).map(LaneRx4::new).collect(),
            seen: vec![Seen::default(); lanes],
            st: XSt::Idle,
            start_at: None,
            ticks: 0,
            tx_cycles: 0,
            at_detect: 0,
            tx: (0..lanes).map(LaneTx4::new).collect(),
            sub: 0,
            ind: 0,
            sent_ind: 0,
            ts2_4_sent: 0,
            n_sent: 0,
            at_sub1: 0,
            at16: 0,
        }
    }

    fn all_seen(&self, f: impl Fn(&Seen) -> bool) -> bool {
        self.rx_on && self.seen.iter().all(f)
    }
}

#[derive(Clone, Debug)]
pub struct RtExit {
    lanes: usize,
    tick: u64,
    fault: u32,
    pub active: bool,
    /// 1: CL1, 2: CL2.
    pub kind: u8,
    p: [XPort; 2],
    ch: [Ch; 2],
    shut_at: [u64; 2],
    /// Time at which the conditions of the Clock Switch of channel `d` (receiver `d`, transmitter `1 - d`) first held, and the time the switch was due.
    cond_at: [Option<u64>; 2],
}

impl RtExit {
    pub fn new(lanes: usize, tick: u64, fault: u32) -> RtExit {
        RtExit { lanes, tick, fault, active: false, kind: 1, p: [XPort::new(lanes), XPort::new(lanes)], ch: [Ch::Train; 2], shut_at: [0; 2], cond_at: [None; 2] }
    }

    /// The first LFPS cycle of the exit arrived on the Lane 0 receiver of Port `port` (both directions were off; `shut_at[q]` is when the transmitter of Port `q` went off).
    pub fn start(&mut self, t: u64, port: usize, kind: u8, shut_at: [u64; 2]) {
        *self = RtExit::new(self.lanes, self.tick, self.fault);
        self.active = true;
        self.kind = kind;
        self.shut_at = shut_at;
        let q = 1 - port;
        let ans = if self.fault == xfault::ANSWER_LATE { 2 * if kind == 2 { T_WARMUP_CL2_MAX } else { T_WARMUP_CL1_MAX } } else { T_RT_ANSWER };
        let fwd = if kind == 2 { T_RT_FWD_CL2 } else { T_RT_FWD_CL1 };
        let fwd = if self.fault == xfault::FWD_LATE { 3 * if kind == 2 { T_OB_CL2_FWD_MAX } else { T_OB_CL1_FWD_MAX } } else { fwd };
        self.p[port].start_at = Some(t + ans);
        self.p[q].start_at = Some(t + fwd);
    }

    pub fn done(&self) -> bool {
        self.ch == [Ch::Fwd, Ch::Fwd]
    }

    /// Both channels forward again (the Re-timer is in Forwarding): `ch` of the output port `q`.
    pub fn forwarding(&self, q: usize) -> bool {
        self.ch[q] == Ch::Fwd
    }

    /// The input of the receiver of Port `port` at time `t`.
    pub fn rx(&mut self, t: u64, port: usize, inp: &Pins) {
        let lanes = self.lanes;
        let tick = self.tick;
        let w0 = inp.lane[0];
        let p = &mut self.p[port];
        if w0.kind == Kind::Lfps {
            let lvl = w0.d & 1 == 1;
            if lvl && !p.rx_lvl {
                p.rx_cycles += 1;
                if p.rx_cycles == 1 {
                    p.at_detect = p.tx_cycles;
                    p.first_lfps = Some(t);
                }
            }
            p.rx_lvl = lvl;
            p.rx_seen = true;
            p.rx_end = None;
            if p.start_at.is_none() && p.st == XSt::Idle {
                // the Router of this Port started its own LFPS before the forwarded one was due
                p.start_at = Some(t);
            }
        } else if p.rx_seen && p.rx_end.is_none() && !p.rx_on {
            p.rx_end = Some(t);
            p.rx_on_at = Some(t + T_CLX_IDLE_RX_MIN + 20 * NS);
        }
        if let Some(at) = p.rx_on_at {
            if t >= at && !p.rx_on {
                p.rx_on = true;
                p.rx_on_at = None;
                for l in 0..lanes {
                    p.dec[l] = LaneRx4::new(l);
                    p.seen[l] = Seen::default();
                }
            }
        }
        if p.rx_on {
            for l in 0..lanes {
                if let Some(Rx4::Ts { kind, value, body_ok: true }) = p.dec[l].push(&inp.lane[l]) {
                    let s = &mut p.seen[l];
                    match kind {
                        TsKind::Ts1 => {
                            s.f[0] = true;
                            if value == 2 {
                                s.f[4] = true;
                            }
                        }
                        TsKind::Ts2 => {
                            s.f[1] = true;
                            if value == 4 {
                                s.f[5] = true;
                            }
                        }
                        TsKind::Ts3 => {
                            if !s.f[2] {
                                s.ts3_at = t;
                            }
                            s.f[2] = true;
                        }
                        TsKind::Ts4 => s.f[3] = true,
                    }
                }
            }
        }
        let _ = tick;
    }

    fn lfps_word(&mut self, q: usize) -> Word {
        let half = (20 * NS + self.tick / 2) / self.tick;
        let p = &mut self.p[q];
        let t = p.ticks;
        let lvl = (t / half) % 2 == 0;
        p.ticks = t + 1;
        if lvl && t % (2 * half) == 0 {
            p.tx_cycles += 1;
        }
        Word::lfps(lvl)
    }

    /// Conditions of channel `d`'s Clock Switch (receiver `d`, transmitter `1 - d`): every lane of Port `d` detected TS3 (and TS2 with 4h or TS3), every transmitter of both Ports
    /// sent at least 16 TS2 with 4h (4.2.4.3.2.2 step 4).
    fn switch_ready(&self, d: usize) -> Option<u64> {
        let (a, b) = (&self.p[d], &self.p[1 - d]);
        let early = self.fault == xfault::SWITCH_EARLY;
        let ts3 = a.all_seen(|s| s.f[2]);
        let rx4 = a.all_seen(|s| s.f[5] || s.f[2]);
        let sent = a.ts2_4_sent >= 16 && b.ts2_4_sent >= 16;
        if early {
            // the defect: the Clock Switch starts as soon as 16 TS2 with 4h were sent on both Ports, whatever the receiver saw
            return if a.sub == 1 && b.sub == 1 { Some(a.at_sub1.max(b.at_sub1)) } else { None };
        }
        if !(ts3 && rx4 && sent) {
            return None;
        }
        let t3 = a.seen.iter().map(|s| s.ts3_at).max().unwrap_or(0);
        Some(t3.max(a.at16).max(b.at16))
    }

    fn refill(&mut self, q: usize, t: u64) {
        let lanes = self.lanes;
        let ts1_few = self.fault == xfault::TS1_FEW;
        let p = &mut self.p[q];
        if p.sub == 0 {
            // the first Training Sequence of a Port is a TS1 with Indication 1h (4.2.4.3.2.2 step 3)
            let ind = if p.n_sent > 0 && p.all_seen(|s| s.f[0] || s.f[1]) { 2 } else { 1 };
            if ind != p.ind {
                p.ind = ind;
                p.sent_ind = 0;
            }
            let need = if ts1_few { 4 } else { 16 };
            if p.ind == 2 && p.sent_ind >= need && p.all_seen(|s| s.f[4] || s.f[1]) {
                p.sub = 1;
                p.at_sub1 = t;
                p.ind = 0;
                p.sent_ind = 0;
                for l in 0..lanes {
                    p.tx[l].ts.load_prts(l);
                }
            }
        }
        p.n_sent += 1;
        if p.sub == 0 {
            for l in 0..lanes {
                p.tx[l].ts(TsKind::Ts1, p.ind);
            }
            p.sent_ind += 1;
        } else {
            let ind = if p.all_seen(|s| s.f[1] || s.f[2] || s.f[3]) { 4 } else { 3 };
            if ind != p.ind {
                p.ind = ind;
                p.sent_ind = 0;
            }
            for l in 0..lanes {
                p.tx[l].ts(TsKind::Ts2, ind);
            }
            p.sent_ind += 1;
            if ind == 4 {
                p.ts2_4_sent += 1;
                if p.ts2_4_sent == 16 {
                    p.at16 = t;
                }
            }
        }
    }

    /// The output of the transmitters of Port `q` at time `t`; `fwd` is what the delay line of the channel delivers. `None`: the channel forwards (use `fwd`).
    pub fn tx(&mut self, t: u64, q: usize, fwd: &Pins) -> Option<Pins> {
        let lanes = self.lanes;
        // the Clock Switch of the channel that ends in this transmitter
        if self.ch[q] == Ch::Train {
            let d = 1 - q;
            if let Some(ready) = self.switch_ready(d) {
                let cond_at = *self.cond_at[d].get_or_insert(ready);
                let delay = match self.fault {
                    xfault::SWITCH_LATE => 5 * US,
                    xfault::SWITCH_EARLY => 0,
                    _ => T_RT_TS3_DETECT,
                };
                if t >= cond_at + delay && self.p[q].tx[0].q.is_empty() && self.p[q].st == XSt::Train {
                    self.ch[q] = Ch::ClkSw(t);
                }
            }
        }
        if let Ch::ClkSw(since) = self.ch[q] {
            let dur = match self.fault {
                xfault::CLKSW_SHORT => 1 * US,
                xfault::CLKSW_LONG => 6 * US,
                _ => T_RT_PRE_CLK_SW,
            };
            if t >= since + dur && fwd.lane[0].first {
                self.ch[q] = Ch::Fwd;
            } else {
                let mut o = Pins { lane: [Word::EI; 3], sb: fwd.sb, ssc: false };
                for l in 0..lanes {
                    o.lane[l] = Word::set(&gen4::TS2_CLKSW, false);
                }
                return Some(o);
            }
        }
        if self.ch[q] == Ch::Fwd {
            if self.done() {
                self.active = false;
            }
            return None;
        }
        let kind = self.kind;
        let tick = self.tick;
        let mut o = Pins { lane: [Word::EI; 3], sb: fwd.sb, ssc: false };
        match self.p[q].st {
            XSt::Idle => {
                if let Some(at) = self.p[q].start_at {
                    if t >= at {
                        self.p[q].st = XSt::Lfps;
                        self.p[q].ticks = 0;
                        o.lane[0] = self.lfps_word(q);
                    }
                }
            }
            XSt::Lfps => {
                let half = (20 * NS + tick / 2) / tick;
                let need = if self.fault == xfault::LFPS_SHORT { 4 } else { 16 };
                let p = &self.p[q];
                let ready = p.rx_cycles >= 1 && p.tx_cycles >= p.at_detect + need && t >= self.shut_at[q] + T_ENTER_LFPS3_MIN;
                let _ = kind;
                if ready && p.ticks % (2 * half) == 0 {
                    let wait = if self.fault == xfault::PREDATA_LONG { 400 * NS } else { 100 * NS };
                    self.p[q].st = XSt::PreData(t + wait);
                } else {
                    o.lane[0] = self.lfps_word(q);
                }
            }
            XSt::PreData(until) => {
                if t >= until {
                    self.p[q].st = XSt::Train;
                    self.p[q].tx = (0..lanes).map(LaneTx4::new).collect();
                    self.p[q].sub = 0;
                    self.p[q].ind = 0;
                    self.p[q].sent_ind = 0;
                    self.refill(q, t);
                    for l in 0..lanes {
                        o.lane[l] = self.p[q].tx[l].q.pop_front().unwrap_or(Word::EI);
                    }
                }
            }
            XSt::Train => {
                if self.p[q].tx[0].q.is_empty() {
                    self.refill(q, t);
                }
                for l in 0..lanes {
                    o.lane[l] = self.p[q].tx[l].q.pop_front().unwrap_or(Word::EI);
                }
            }
        }
        Some(o)
    }
}
