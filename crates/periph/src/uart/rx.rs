// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UART receiver: a 16x oversampling receiver. A falling edge of the line is noticed at the next tick of the receiver's own
//! free-running 16x clock (so the sampling phase depends on where the edge falls in the tick grid, as in hardware); the start bit is
//! re-sampled 8 ticks later (a high level is a glitch and is rejected), then every bit is sampled 16 ticks apart, in the middle of
//! the bit. Detects parity error, framing error (stop bit LOW) and break (start, data, parity and stop all LOW).
//!
//! Defined here: after a framing error that is not a break the receiver waits for the line to go HIGH before hunting for the next
//! start bit; after a break it does the same (TL16C550D, "break": the receiver is ready after the line returns to the marking state).
//! Only the first stop bit is checked, as in the 16550.

use super::Format;
use crate::Ps;

#[derive(Clone, Copy, Debug)]
pub struct RxCfg {
    /// The receiver's own bit time (its 16x clock is bit_ps / 16).
    pub bit_ps: Ps,
    /// The receiver's baud error in ppm (positive: slower).
    pub ppm: i64,
    pub format: Format,
}

impl RxCfg {
    pub fn new(bit_ps: Ps, format: Format) -> RxCfg {
        RxCfg { bit_ps, ppm: 0, format }
    }
}

/// One received character with its error flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxChar {
    /// Time of the stop-bit sample.
    pub t: Ps,
    pub data: u8,
    pub parity_error: bool,
    pub framing_error: bool,
    pub brk: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Idle,
    /// Sampling: the time of the next sample and which one (0 = start re-check, 1.. = data bits, parity, stop).
    Sampling,
    WaitMark,
}

#[derive(Debug)]
pub struct Rx {
    pub cfg: RxCfg,
    st: St,
    t0: Ps,
    idx: u32,
    data: u8,
    par: bool,
    last: bool,
    pub chars: Vec<RxChar>,
}

impl Rx {
    pub fn new(cfg: RxCfg) -> Rx {
        Rx { cfg, st: St::Idle, t0: 0, idx: 0, data: 0, par: false, last: true, chars: Vec::new() }
    }

    fn tick(&self) -> f64 {
        self.cfg.bit_ps as f64 * (1.0 + self.cfg.ppm as f64 / 1e6) / 16.0
    }

    fn sample_time(&self, idx: u32) -> Ps {
        self.t0 + ((8.0 + 16.0 * f64::from(idx)) * self.tick()).round() as Ps
    }

    pub fn wake(&self) -> Option<Ps> {
        (self.st == St::Sampling).then(|| self.sample_time(self.idx))
    }

    /// Run the receiver at `t` with the line level `rxd`.
    pub fn eval(&mut self, t: Ps, rxd: bool) {
        let f = self.cfg.format;
        loop {
            match self.st {
                St::Idle => {
                    if !rxd {
                        // the falling edge is seen at the next tick of the 16x clock
                        let tick = self.tick();
                        let n = (t as f64 / tick).ceil();
                        self.t0 = (n * tick).round() as Ps;
                        self.idx = 0;
                        self.data = 0;
                        self.par = false;
                        self.st = St::Sampling;
                        continue;
                    }
                }
                St::WaitMark => {
                    if rxd {
                        self.st = St::Idle;
                    }
                }
                St::Sampling => {
                    if t >= self.sample_time(self.idx) {
                        let bit = rxd;
                        let n = u32::from(f.data_bits);
                        let has_par = f.parity != super::Parity::None;
                        let stop_idx = 1 + n + u32::from(has_par);
                        if self.idx == 0 {
                            if bit {
                                // a glitch, not a start bit
                                self.st = St::Idle;
                                self.last = rxd;
                                return;
                            }
                            self.idx = 1;
                        } else if self.idx <= n {
                            self.data |= u8::from(bit) << (self.idx - 1);
                            self.idx += 1;
                        } else if has_par && self.idx == n + 1 {
                            self.par = bit;
                            self.idx += 1;
                        } else {
                            // the stop bit
                            debug_assert_eq!(self.idx, stop_idx);
                            let parity_error = f.parity_bit(self.data).is_some_and(|p| p != self.par);
                            let framing_error = !bit;
                            let brk = framing_error && self.data == 0 && (!has_par || !self.par);
                            self.chars.push(RxChar { t, data: self.data & f.mask(), parity_error: parity_error && !brk, framing_error, brk });
                            self.st = if framing_error { St::WaitMark } else { St::Idle };
                            if framing_error && rxd {
                                self.st = St::Idle;
                            }
                            continue;
                        }
                        // one sample per call: a late caller does not re-read the same level for the following bits
                        if self.st != St::Sampling {
                            continue;
                        }
                    }
                }
            }
            break;
        }
        self.last = rxd;
    }
}
