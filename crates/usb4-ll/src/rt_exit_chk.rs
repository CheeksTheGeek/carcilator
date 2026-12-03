// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The observer of the Gen 4 CL1 / CL2 exit of one Re-timer (rules U4L-X6 .. X9, `rt_exit.rs` generates the behaviour). It sees only what enters and what leaves the
//! Re-timer, never the Re-timer's state: per Port the LFPS on Lane 0 (answer and forward, stop, tPreData), the Training Sequences the transmitters send against the Training
//! Sequences the receivers saw, and the Clock Switch (TS2.clksw, tTS3Detect, tPreClkSw, tSwitchNoSSC).

use crate::gen4::{self, TsKind};
use crate::lane::{LaneRx4, Rx4};
use crate::line::*;
use crate::rt_exit::*;
use crate::rules::Rule;
use crate::t::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObsCh {
    Own,
    ClkSw(u64),
    Fwd,
}

#[derive(Clone, Debug)]
struct ObsPort {
    // receiver (what enters)
    rx_first: u64,
    rx_cycles: u32,
    rx_lit: bool,
    idec: Vec<LaneRx4>,
    /// Per lane: a TS of any kind completed; TS1 with 2h; TS2; TS2 with 4h; TS3 (and when).
    any: Vec<bool>,
    ts1_2: Vec<bool>,
    ts2: Vec<bool>,
    ts2_4: Vec<bool>,
    ts3: Vec<u64>,
    // transmitter (what leaves)
    tx_first: u64,
    tx_cycles: u32,
    tx_lit: bool,
    tx_last_lfps: u64,
    tx_rises: Vec<u64>,
    at_detect: Option<u32>,
    n_ts: u32,
    lfps_done: bool,
    first_ts_seen: bool,
    odec: Vec<LaneRx4>,
    n_ts1_2: u32,
    n_ts2_4: u32,
    at16: u64,
    sent_ts2: bool,
    x6: bool,
}

impl ObsPort {
    fn new(lanes: usize) -> ObsPort {
        ObsPort {
            rx_first: 0,
            rx_cycles: 0,
            rx_lit: false,
            idec: (0..lanes).map(LaneRx4::new).collect(),
            any: vec![false; lanes],
            ts1_2: vec![false; lanes],
            ts2: vec![false; lanes],
            ts2_4: vec![false; lanes],
            ts3: vec![0; lanes],
            tx_first: 0,
            tx_cycles: 0,
            tx_lit: false,
            tx_last_lfps: 0,
            tx_rises: Vec::new(),
            at_detect: None,
            n_ts: 0,
            lfps_done: false,
            first_ts_seen: false,
            odec: (0..lanes).map(LaneRx4::new).collect(),
            n_ts1_2: 0,
            n_ts2_4: 0,
            at16: 0,
            sent_ts2: false,
            x6: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExitObs {
    lanes: usize,
    tick: u64,
    tol: u64,
    pub active: bool,
    kind: u8,
    p: [ObsPort; 2],
    ch: [ObsCh; 2],
    shut_at: [u64; 2],
    pub hits: Vec<(Rule, u64, String)>,
    /// A transmitter that sent TS2.clksw this unit and the unit where forwarding resumed (for the caller's fifo alignment).
    pub just_fwd: [bool; 2],
    /// When the conditions of the Clock Switch of the channel that ends in transmitter `q` held and TS3 was received (the reference of tSwitchNoSSC).
    cond: [u64; 2],
}

impl ExitObs {
    pub fn new(lanes: usize, tick: u64) -> ExitObs {
        ExitObs { lanes, tick, tol: tick, active: false, kind: 1, p: [ObsPort::new(lanes), ObsPort::new(lanes)], ch: [ObsCh::Own; 2], shut_at: [0; 2], hits: Vec::new(), just_fwd: [false; 2], cond: [0; 2] }
    }

    fn flag(&mut self, r: Rule, t: u64, m: String) {
        if self.hits.iter().filter(|h| h.0 == r).count() < 8 {
            self.hits.push((r, t, m));
        }
    }

    /// Both directions are shut and LFPS arrived on the Lane 0 receiver of Port `port`.
    pub fn start(&mut self, kind: u8, shut_at: [u64; 2]) {
        let hits = std::mem::take(&mut self.hits);
        *self = ExitObs::new(self.lanes, self.tick);
        self.hits = hits;
        self.active = true;
        self.kind = kind;
        self.shut_at = shut_at;
    }

    pub fn channel(&self, q: usize) -> ObsCh {
        self.ch[q]
    }

    /// One unit of direction `d`: `inp` entered the receiver of Port `d`, `out` left the transmitter of Port `1 - d`. Returns true while that transmitter does not forward (the
    /// caller skips the forwarding rules for the unit).
    pub fn feed(&mut self, t: u64, d: usize, inp: &Pins, out: &Pins) -> bool {
        let (p, q) = (d, 1 - d);
        let lanes = self.lanes;
        self.just_fwd[q] = false;
        // ---- receiver of Port p
        {
            let w = inp.lane[0];
            let r = &mut self.p[p];
            if w.kind == Kind::Lfps {
                let lvl = w.d & 1 == 1;
                if r.rx_first == 0 {
                    r.rx_first = t;
                }
                if lvl && !r.rx_lit {
                    r.rx_cycles += 1;
                }
                r.rx_lit = lvl;
            } else {
                r.rx_lit = false;
            }
            for l in 0..lanes {
                if let Some(Rx4::Ts { kind, value, body_ok: true }) = r.idec[l].push(&inp.lane[l]) {
                    r.any[l] = true;
                    match kind {
                        TsKind::Ts1 if value == 2 => r.ts1_2[l] = true,
                        TsKind::Ts2 => {
                            r.ts2[l] = true;
                            if value == 4 {
                                r.ts2_4[l] = true;
                            }
                        }
                        TsKind::Ts3 if r.ts3[l] == 0 => r.ts3[l] = t,
                        _ => {}
                    }
                }
            }
        }
        // the cycles Port p's transmitter had sent when LFPS first arrived at its receiver
        if self.p[p].rx_cycles >= 1 && self.p[p].at_detect.is_none() {
            self.p[p].at_detect = Some(self.p[p].tx_cycles);
        }
        // ---- transmitter of Port q
        self.tx_unit(t, q, out);
        self.deadlines(t, q);
        if self.ch == [ObsCh::Fwd, ObsCh::Fwd] {
            self.active = false;
        }
        self.ch[q] != ObsCh::Fwd
    }

    fn lim_warm(&self) -> u64 {
        if self.kind == 2 { T_WARMUP_CL2_MAX } else { T_WARMUP_CL1_MAX }
    }

    fn lim_fwd(&self) -> u64 {
        if self.kind == 2 { T_OB_CL2_FWD_MAX } else { T_OB_CL1_FWD_MAX }
    }

    /// U4L-X6: the transmitter of Port `q` owes LFPS within tWarmUpCLx of the first LFPS on its own receiver (answer) or tOBCLxForwardLFPS of the first LFPS on the other receiver (forward).
    fn deadlines(&mut self, t: u64, q: usize) {
        if self.p[q].tx_first != 0 || self.p[q].x6 {
            return;
        }
        let (a, f) = (self.p[q].rx_first, self.p[1 - q].rx_first);
        let mut dl = u64::MAX;
        if a != 0 {
            dl = dl.min(a + self.lim_warm());
        }
        if f != 0 {
            dl = dl.min(f + self.lim_fwd());
        }
        if dl != u64::MAX && t > dl + self.tol {
            self.p[q].x6 = true;
            self.flag(Rule::RtExitLfps, t, format!("Port {q}: no LFPS on the transmitter {} ps after the deadline (answer {} ps after its own receiver's first LFPS, forward {} ps after the other Port's)", t - dl, self.lim_warm(), self.lim_fwd()));
        }
    }

    fn lfps_end(&mut self, t: u64, q: usize) {
        let tol = self.tol;
        let (cycles, at_detect, rx_cycles, last) = {
            let x = &self.p[q];
            (x.tx_cycles, x.at_detect, x.rx_cycles, x.tx_last_lfps)
        };
        self.p[q].lfps_done = true;
        let at_detect = at_detect.unwrap_or(0);
        let after = cycles.saturating_sub(at_detect);
        if rx_cycles == 0 || after + 1 < 16 {
            self.flag(Rule::RtExitLfpsStop, t, format!("Port {q}: LFPS stopped after {after} cycles since LFPS arrived at its receiver ({rx_cycles} cycles received; 16 required)"));
        }
        let shut = self.shut_at[q];
        let end = last + self.tick;
        if end + tol < shut + T_ENTER_LFPS3_MIN {
            self.flag(Rule::RtExitLfpsStop, t, format!("Port {q}: LFPS stopped {} ps after the transmitter went off (tEnterLFPS3 min {} ps)", end - shut, T_ENTER_LFPS3_MIN));
        }
        // the conditions to stop held at tc: 16 cycles after detection (end of that cycle), tEnterLFPS3 after the transmitter went off
        let rises = self.p[q].tx_rises.clone();
        let k = at_detect as usize + 15;
        let cyc_end = |j: usize| rises.get(j + 1).copied().unwrap_or(end);
        let tc = cyc_end(k.min(rises.len().saturating_sub(1))).max(shut + T_ENTER_LFPS3_MIN);
        if end > tc + T_STOP_LFPS2_MAX + tol {
            self.flag(Rule::RtExitLfpsStop, t, format!("Port {q}: LFPS stopped at {end} ps, the conditions to stop held at {tc} ps (tStopLFPS2 {} ps)", T_STOP_LFPS2_MAX));
        }
    }

    fn tx_unit(&mut self, t: u64, q: usize, out: &Pins) {
        let tol = self.tol;
        let lanes = self.lanes;
        let w0 = out.lane[0];
        // LFPS on the transmitter
        if w0.kind == Kind::Lfps {
            let lvl = w0.d & 1 == 1;
            let x = &mut self.p[q];
            if x.tx_first == 0 {
                x.tx_first = t;
            }
            if lvl && !x.tx_lit {
                x.tx_cycles += 1;
                x.tx_rises.push(t);
            }
            x.tx_lit = lvl;
            x.tx_last_lfps = t;
        } else {
            self.p[q].tx_lit = false;
            if self.p[q].tx_first != 0 && !self.p[q].lfps_done && self.ch[q] == ObsCh::Own {
                self.lfps_end(t, q);
            }
        }
        if self.ch[q] == ObsCh::Fwd {
            return;
        }
        // tPreData: the idle between the last LFPS and the first Set
        if w0.kind == Kind::Set && !self.p[q].first_ts_seen && self.p[q].tx_first != 0 {
            self.p[q].first_ts_seen = true;
            let idle = t.saturating_sub(self.p[q].tx_last_lfps).saturating_sub(self.tick);
            if idle + tol < T_PRE_DATA_MIN || idle > T_PRE_DATA_MAX + tol {
                self.flag(Rule::RtExitLfpsStop, t, format!("Port {q}: {idle} ps of idle between the last LFPS cycle and TS1 (tPreData {} .. {} ps)", T_PRE_DATA_MIN, T_PRE_DATA_MAX));
            }
        }
        // TS2.clksw
        let clksw = w0.kind == Kind::Set && w0.d == gen4::pack_set(&gen4::TS2_CLKSW) as u128;
        match self.ch[q] {
            ObsCh::Own if clksw => self.clksw_start(t, q),
            ObsCh::ClkSw(since) if !clksw => {
                self.ch[q] = ObsCh::Fwd;
                self.just_fwd[q] = true;
                let dur = t - since;
                if dur + tol < T_PRE_CLK_SW_MIN || dur > T_PRE_CLK_SW_MAX + tol {
                    self.flag(Rule::RtExitClockSwitch, t, format!("Port {q}: TS2.clksw for {dur} ps (tPreClkSw {} .. {} ps)", T_PRE_CLK_SW_MIN, T_PRE_CLK_SW_MAX));
                }
                let c = self.cond[q];
                if c != 0 && t > c + T_SWITCH_NO_SSC_MAX + tol {
                    self.flag(Rule::RtExitClockSwitch, t, format!("Port {q}: forwarding resumed {} ps after TS3 was received and the conditions of the Clock Switch held (tSwitchNoSSC {} ps)", t - c, T_SWITCH_NO_SSC_MAX));
                }
                return;
            }
            _ => {}
        }
        // Training Sequences
        if self.ch[q] == ObsCh::Own {
            for l in 0..lanes {
                if let Some(Rx4::Ts { kind, value, body_ok: true }) = self.p[q].odec[l].push(&out.lane[l]) {
                    if l == 0 {
                        self.ts_sent(t, q, kind, value);
                    }
                }
            }
        }
    }

    fn all(&self, p: usize, f: impl Fn(&ObsPort, usize) -> bool) -> bool {
        (0..self.lanes).all(|l| f(&self.p[p], l))
    }

    /// A TS completed on Lane 0 of the transmitter of Port `q` (order and conditions, U4L-X8).
    fn ts_sent(&mut self, t: u64, q: usize, kind: TsKind, value: u8) {
        let p = q; // the receiver of the same Port
        let first = self.p[q].n_ts == 0;
        self.p[q].n_ts += 1;
        let mut bad: Option<String> = None;
        match kind {
            TsKind::Ts1 => {
                if first && value != 1 {
                    bad = Some(format!("the first Training Sequence is TS1 with Indication {value} (1h required)"));
                } else if value == 2 {
                    if !self.all(p, |r, l| r.any[l]) {
                        bad = Some("TS1 with Indication 2h before the receivers saw a Training Sequence on every lane".into());
                    }
                    self.p[q].n_ts1_2 += 1;
                } else if value != 1 && value != 2 {
                    bad = Some(format!("TS1 with Indication {value}"));
                }
                if self.p[q].sent_ts2 {
                    bad = Some("TS1 after TS2".into());
                }
            }
            TsKind::Ts2 => {
                if !self.p[q].sent_ts2 {
                    self.p[q].sent_ts2 = true;
                    if self.p[q].n_ts1_2 < 16 || !self.all(p, |r, l| r.ts1_2[l] || r.ts2[l]) {
                        bad = Some(format!("first TS2 after {} TS1 with Indication 2h (16 and TS1 (2h) or TS2 on every lane of the receiver required)", self.p[q].n_ts1_2));
                    }
                }
                if value == 4 {
                    if !self.all(p, |r, l| r.ts2[l] || r.ts3[l] != 0) {
                        bad = Some("TS2 with Indication 4h before the receivers finished equalization (a TS2 on every lane)".into());
                    }
                    self.p[q].n_ts2_4 += 1;
                    if self.p[q].n_ts2_4 == 16 {
                        self.p[q].at16 = t;
                    }
                } else if value != 3 {
                    bad = Some(format!("TS2 with Indication {value}"));
                }
            }
            TsKind::Ts3 | TsKind::Ts4 => bad = Some(format!("{kind:?} generated by the Re-timer (it forwards the Router's TS3 / TS4)")),
        }
        if let Some(m) = bad {
            self.flag(Rule::RtExitTrain, t, format!("Port {q}: {m}"));
        }
    }

    fn clksw_start(&mut self, t: u64, q: usize) {
        let tol = self.tol;
        let p = 1 - q; // the receiver of the channel that ends in this transmitter
        self.ch[q] = ObsCh::ClkSw(t);
        let ts3 = self.all(p, |r, l| r.ts3[l] != 0);
        let eq = self.all(p, |r, l| r.ts2_4[l] || r.ts3[l] != 0);
        let sent = self.p[q].n_ts2_4 >= 16 && self.p[p].n_ts2_4 >= 16;
        if !(ts3 && eq && sent) {
            self.flag(Rule::RtExitTrain, t, format!("Port {q}: TS2.clksw before the Clock Switch conditions held (TS3 on every lane of the receiver {ts3}, TS2 (4h) or TS3 {eq}, 16 TS2 with 4h on every transmitter {sent})"));
            return;
        }
        let t3 = self.p[p].ts3.iter().copied().max().unwrap_or(0);
        let cond = t3.max(self.p[q].at16).max(self.p[p].at16);
        self.cond[q] = cond;
        if t > cond + T_TS3_DETECT_MAX + tol {
            self.flag(Rule::RtExitClockSwitch, t, format!("Port {q}: TS2.clksw {} ps after the conditions of the Clock Switch held (tTS3Detect {} ps)", t - cond, T_TS3_DETECT_MAX));
        }
    }
}
