// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Octet-level frame assembly shared by the byte-wide interfaces and the clock / setup / hold tracking of the pin monitors, and the GMII (Clause 35, full duplex)
//! monitor [`GmiiMon`].

use crate::frame::{PREAMBLE_LEN, SFD};
use crate::mac::WireFrame;
use crate::mutation::lim;
use crate::rules::{GmiiRule, Log, PinRule};
use periph::Ps;

/// What a clock input did at an evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClkEvent {
    None,
    /// Rising edge: the period since the previous rising edge, the low time (previous fall to this rise) and the high time of the cycle that ended.
    Rise { period: Option<Ps>, low: Option<Ps>, high: Option<Ps> },
    Fall,
}

/// Tracks the edges of one clock.
#[derive(Default)]
pub struct ClkTrack {
    prev: Option<bool>,
    pub last_rise: Option<Ps>,
    pub last_fall: Option<Ps>,
}

impl ClkTrack {
    pub fn update(&mut self, t: Ps, v: bool) -> ClkEvent {
        let p = self.prev.replace(v);
        match (p, v) {
            (Some(false), true) => {
                let period = self.last_rise.map(|r| t - r);
                let low = self.last_fall.map(|f| t - f);
                let high = match (self.last_rise, self.last_fall) {
                    (Some(r), Some(f)) if f >= r => Some(f - r),
                    _ => None,
                };
                self.last_rise = Some(t);
                ClkEvent::Rise { period, low, high }
            }
            (Some(true), false) => {
                self.last_fall = Some(t);
                ClkEvent::Fall
            }
            _ => ClkEvent::None,
        }
    }
}

/// Collects the octets of one frame and cuts them into preamble, SFD and body.
#[derive(Default)]
pub struct OctAsm {
    times: Vec<Ps>,
    bytes: Vec<u8>,
    err: bool,
    pub frames: Vec<WireFrame>,
}

impl OctAsm {
    pub fn active(&self) -> bool {
        !self.bytes.is_empty()
    }

    pub fn octet(&mut self, t: Ps, b: u8) {
        self.times.push(t);
        self.bytes.push(b);
    }

    pub fn flag_err(&mut self) {
        self.err = true;
    }

    /// The frame ended at `t_end` (the time the first non-valid sample was taken).
    pub fn finish(&mut self, t_end: Ps) {
        if self.bytes.is_empty() {
            return;
        }
        // the SFD is the first 0xD5 among the first 8 octets (a shortened preamble puts it earlier), else the 8th octet (a corrupt SFD is still where the SFD is)
        let idx = self.bytes.iter().take(PREAMBLE_LEN + 1).position(|&b| b == SFD).unwrap_or((PREAMBLE_LEN).min(self.bytes.len().saturating_sub(1)));
        let at = |i: usize| self.times.get(i).copied().unwrap_or(t_end);
        let f = WireFrame {
            t_first: self.times[0],
            t_sfd: at(idx),
            t_ts: at(idx + 1),
            t_end,
            pre: self.bytes[..idx].to_vec(),
            sfd: self.bytes[idx],
            body: self.bytes.get(idx + 1..).map(<[u8]>::to_vec).unwrap_or_default(),
            err: self.err,
        };
        self.frames.push(f);
        self.times.clear();
        self.bytes.clear();
        self.err = false;
    }
}

/// GMII transmit-side monitor (GTX_CLK, TX_EN, TX_ER, TXD): clock and setup / hold rules (Table 35-8), the TX_ER encodings (Table 35-1) and the frames.
pub struct GmiiMon {
    pub log: Log<GmiiRule>,
    pub pins: Log<PinRule>,
    pub frames_log: Vec<WireFrame>,
    clk: ClkTrack,
    asm: OctAsm,
    in_frame: bool,
    last_change: Option<Ps>,
    prev: Option<(bool, bool, u8)>,
    win: (u64, u64),
    pub cycles: u64,
}

const NOMINAL: Ps = 8000;

impl Default for GmiiMon {
    fn default() -> Self {
        GmiiMon::new()
    }
}

impl GmiiMon {
    pub fn new() -> GmiiMon {
        GmiiMon { log: Log::default(), pins: Log::default(), frames_log: Vec::new(), clk: ClkTrack::default(), asm: OctAsm::default(), in_frame: false, last_change: None, prev: None, win: (0, 0), cycles: 0 }
    }

    /// New frames since the last call.
    pub fn take_frames(&mut self) -> Vec<WireFrame> {
        std::mem::take(&mut self.asm.frames)
    }

    /// One evaluation at time `t`: the clock and the pins (`known` false: an X / Z was seen on a monitored pin; the values are then not used).
    pub fn eval(&mut self, t: Ps, clk: bool, en: bool, er: bool, d: u8, known: bool) {
        if !known {
            self.pins.report(PinRule::Unknown, t, "X / Z on a GMII pin".into());
            self.clk.update(t, clk);
            return;
        }
        match self.clk.update(t, clk) {
            ClkEvent::Rise { period, low, high } => {
                self.cycles += 1;
                if let Some(p) = period {
                    if p < lim("G1.min", 7500) as u64 || p > lim("G1.max", 8500) as u64 {
                        self.log.report(GmiiRule::Period, t, format!("GTX_CLK period {p} ps"));
                    }
                    // 125 MHz +- 100 ppm over a window of 256 periods
                    self.win.0 += p;
                    self.win.1 += 1;
                    if self.win.1 == 256 {
                        let (sum, n) = self.win;
                        let tol = n * NOMINAL * lim("G2.ppm", 100) as u64 / 1_000_000;
                        if sum.abs_diff(n * NOMINAL) > tol {
                            self.log.report(GmiiRule::Frequency, t, format!("{n} GTX_CLK periods took {sum} ps, nominal {} ps +- {tol} ps", n * NOMINAL));
                        }
                        self.win = (0, 0);
                    }
                }
                if let Some(l) = low
                    && l < lim("G3.low", 2500) as u64
                {
                    self.log.report(GmiiRule::HighLow, t, format!("GTX_CLK low for {l} ps"));
                }
                if let Some(h) = high
                    && h < lim("G3.high", 2500) as u64
                {
                    self.log.report(GmiiRule::HighLow, t, format!("GTX_CLK high for {h} ps"));
                }
                if let Some(c) = self.last_change {
                    let s = t - c;
                    if s < lim("G4.setup", 2500) as u64 {
                        self.log.report(GmiiRule::Setup, t, format!("TXD / TX_EN / TX_ER changed {s} ps before the edge"));
                    }
                }
                self.sample(t, en, er, d);
            }
            ClkEvent::Fall | ClkEvent::None => {}
        }
        let cur = (en, er, d);
        if self.prev.is_some_and(|p| p != cur) {
            if let Some(r) = self.clk.last_rise {
                let h = t - r;
                if h < lim("G5.hold", 500) as u64 {
                    self.log.report(GmiiRule::Hold, t, format!("TXD / TX_EN / TX_ER changed {h} ps after the edge"));
                }
            }
            self.last_change = Some(t);
        }
        self.prev = Some(cur);
    }

    fn sample(&mut self, t: Ps, en: bool, er: bool, d: u8) {
        if en {
            self.asm.octet(t, d);
            if er {
                self.asm.flag_err();
            }
            self.in_frame = true;
        } else {
            if self.in_frame {
                self.asm.finish(t);
                self.in_frame = false;
            }
            if er {
                self.log.report(GmiiRule::Encoding, t, format!("TX_ER asserted with TX_EN low, TXD {d:02x}"));
            }
        }
    }
}
