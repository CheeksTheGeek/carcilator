// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Media Independent Interface of IEEE 802.3-2022 Clause 22 (nibble data path, 100 Mb/s and 10 Mb/s, full duplex): [`MiiMon`] judges the transmit side
//! (TX_CLK, TX_EN, TX_ER, TXD: clock frequency and duty cycle, the 25 ns clock-to-output window, the encodings of Table 22-1, whole octets) or the receive side
//! (RX_CLK, RX_DV, RX_ER, RXD: 10 ns setup and hold) and assembles the frames.

use crate::gmii::{ClkEvent, ClkTrack, OctAsm};
use crate::mac::WireFrame;
use crate::mutation::lim;
use crate::rules::{Log, MiiRule, PinRule};
use periph::Ps;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Tx,
    Rx,
}

pub struct MiiMon {
    pub side: Side,
    /// Nominal clock period: 40 000 ps (100 Mb/s) or 400 000 ps (10 Mb/s).
    pub period: Ps,
    pub log: Log<MiiRule>,
    pub pins: Log<PinRule>,
    clk: ClkTrack,
    asm: OctAsm,
    in_frame: bool,
    half: Option<(Ps, u8)>,
    last_change: Option<Ps>,
    prev: Option<(bool, bool, u8)>,
    win: (u64, u64),
    pub cycles: u64,
}

impl MiiMon {
    /// `rate_mbps` 100 or 10.
    pub fn new(side: Side, rate_mbps: u64) -> MiiMon {
        MiiMon {
            side,
            period: if rate_mbps == 100 { 40_000 } else { 400_000 },
            log: Log::default(),
            pins: Log::default(),
            clk: ClkTrack::default(),
            asm: OctAsm::default(),
            in_frame: false,
            half: None,
            last_change: None,
            prev: None,
            win: (0, 0),
            cycles: 0,
        }
    }

    pub fn take_frames(&mut self) -> Vec<WireFrame> {
        std::mem::take(&mut self.asm.frames)
    }

    /// One evaluation at time `t` (`known` false: an X / Z on a monitored pin).
    pub fn eval(&mut self, t: Ps, clk: bool, en: bool, er: bool, d: u8, known: bool) {
        if !known {
            self.pins.report(PinRule::Unknown, t, "X / Z on an MII pin".into());
            self.clk.update(t, clk);
            return;
        }
        if let ClkEvent::Rise { period, high, .. } = self.clk.update(t, clk) {
            self.cycles += 1;
            if let Some(p) = period {
                if let Some(h) = high {
                    // 35% .. 65% inclusive
                    let (lo, hi) = (lim("I2.min_pct", 35) as u64, lim("I2.max_pct", 65) as u64);
                    if h * 100 < lo * p || h * 100 > hi * p {
                        self.log.report(MiiRule::Duty, t, format!("clock high {h} ps of a {p} ps period"));
                    }
                }
                if self.side == Side::Tx {
                    // 25% of the data rate +- 100 ppm over a window of 64 periods
                    self.win.0 += p;
                    self.win.1 += 1;
                    if self.win.1 == 64 {
                        let (sum, n) = self.win;
                        let tol = n * self.period * lim("I1.ppm", 100) as u64 / 1_000_000;
                        if sum.abs_diff(n * self.period) > tol {
                            self.log.report(MiiRule::Frequency, t, format!("{n} TX_CLK periods took {sum} ps, nominal {} ps +- {tol} ps", n * self.period));
                        }
                        self.win = (0, 0);
                    }
                }
            }
            if self.side == Side::Rx
                && let Some(c) = self.last_change
                && t - c < lim("I6.setup_ps", 10_000) as u64
            {
                self.log.report(MiiRule::RxSetup, t, format!("RXD / RX_DV / RX_ER changed {} ps before the edge", t - c));
            }
            self.sample(t, en, er, d);
        }
        let cur = (en, er, d);
        if self.prev.is_some_and(|p| p != cur) {
            if let Some(r) = self.clk.last_rise {
                let delay = t - r;
                match self.side {
                    Side::Tx if delay > lim("I3.max_ps", 25_000) as u64 => {
                        self.log.report(MiiRule::ClockToOutput, t, format!("TXD / TX_EN / TX_ER changed {delay} ps after the edge"));
                    }
                    Side::Rx if delay < lim("I7.hold_ps", 10_000) as u64 => {
                        self.log.report(MiiRule::RxHold, t, format!("RXD / RX_DV / RX_ER changed {delay} ps after the edge"));
                    }
                    _ => {}
                }
            }
            self.last_change = Some(t);
        }
        self.prev = Some(cur);
    }

    fn sample(&mut self, t: Ps, en: bool, er: bool, d: u8) {
        if en {
            let d = d & 0xF;
            match self.half.take() {
                None => self.half = Some((t, d)),
                Some((t0, lo)) => self.asm.octet(t0, lo | d << 4),
            }
            if er {
                self.asm.flag_err();
            }
            self.in_frame = true;
        } else {
            if self.in_frame {
                if self.half.take().is_some() {
                    self.log.report(MiiRule::OddNibble, t, "frame ended after an odd number of nibbles".into());
                }
                self.asm.finish(t);
                self.in_frame = false;
            }
            if er && self.side == Side::Tx {
                self.log.report(MiiRule::TxErIdle, t, format!("TX_ER asserted with TX_EN low, TXD {:x}", d & 0xF));
            }
        }
    }
}
