// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UART transmitter: characters (start bit, data LSB first, parity, stop bits), break, idle gaps, with a baud error (ppm) and
//! per-character fault injection. Time-driven (crate documentation); the output is the line level `txd` (idle HIGH).

use super::Format;
use crate::Ps;
use std::collections::VecDeque;

/// A deliberate defect of one character (for tests that must see the receiver or the checker object).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharFault {
    None,
    /// The parity bit is inverted.
    BadParity,
    /// The stop bit is LOW (a framing error).
    BadStop,
    /// The stop bit lasts only this many 16ths of a bit time (the next start may follow early).
    ShortStop(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Char(u8, CharFault),
    /// Line LOW for this many bit times (a break is longer than one character time), then HIGH.
    Break(u64),
    /// Line HIGH for at least this long before the next item.
    Gap(Ps),
}

#[derive(Clone, Copy, Debug)]
pub struct TxCfg {
    pub bit_ps: Ps,
    /// Baud error of this transmitter in parts per million (positive: slower).
    pub ppm: i64,
    pub format: Format,
}

impl TxCfg {
    pub fn new(bit_ps: Ps, format: Format) -> TxCfg {
        TxCfg { bit_ps, ppm: 0, format }
    }
}

#[derive(Debug)]
pub struct Tx {
    pub cfg: TxCfg,
    queue: VecDeque<Item>,
    /// Pending line changes of the item in progress: (absolute time, level).
    edges: VecDeque<(Ps, bool)>,
    /// End of the item in progress.
    end: Ps,
    level: bool,
    chain: bool,
    pub sent: u64,
}

impl Tx {
    pub fn new(cfg: TxCfg) -> Tx {
        Tx { cfg, queue: VecDeque::new(), edges: VecDeque::new(), end: 0, level: true, chain: false, sent: 0 }
    }

    pub fn push(&mut self, i: Item) {
        self.queue.push_back(i);
    }

    pub fn send(&mut self, b: u8) {
        self.push(Item::Char(b, CharFault::None));
    }

    pub fn idle(&self) -> bool {
        self.queue.is_empty() && self.edges.is_empty()
    }

    /// Line level (HIGH = mark).
    pub fn txd(&self) -> bool {
        self.level
    }

    /// A character or break is on the line at `t` (the shift register is not empty).
    pub fn busy(&self, t: Ps) -> bool {
        !self.edges.is_empty() || t < self.end
    }

    /// When the item in progress ends (the character that is on the line, or the last one sent).
    pub fn end(&self) -> Ps {
        self.end
    }

    pub fn wake(&self) -> Option<Ps> {
        if let Some((t, _)) = self.edges.front() {
            Some(*t)
        } else if !self.queue.is_empty() {
            Some(self.end)
        } else {
            None
        }
    }

    fn bit_len(&self) -> f64 {
        self.cfg.bit_ps as f64 * (1.0 + self.cfg.ppm as f64 / 1e6)
    }

    fn at(&self, start: Ps, bits: f64) -> Ps {
        start + (bits * self.bit_len()).round() as Ps
    }

    fn expand(&mut self, start: Ps, item: Item) {
        let f = self.cfg.format;
        let mut lv: Vec<(f64, bool)> = Vec::new(); // (start in bit times, level)
        let end_bits;
        match item {
            Item::Char(d, fault) => {
                let mut k = 0.0;
                lv.push((k, false));
                k += 1.0;
                for i in 0..f.data_bits {
                    lv.push((k, (d >> i) & 1 == 1));
                    k += 1.0;
                }
                if let Some(mut p) = f.parity_bit(d) {
                    if fault == CharFault::BadParity {
                        p = !p;
                    }
                    lv.push((k, p));
                    k += 1.0;
                }
                lv.push((k, fault != CharFault::BadStop));
                let stop = match fault {
                    CharFault::ShortStop(s) => s,
                    _ => f.stop.sixteenths(),
                };
                end_bits = k + stop as f64 / 16.0;
                if fault == CharFault::BadStop {
                    // LOW stop bit, then back to the idle level at the end of the stop time
                    lv.push((end_bits, true));
                }
                self.sent += 1;
            }
            Item::Break(n) => {
                lv.push((0.0, false));
                end_bits = n as f64;
                lv.push((end_bits, true));
            }
            Item::Gap(ps) => {
                self.end = start + ps;
                return;
            }
        }
        let mut cur = self.level;
        for (k, l) in lv {
            if l != cur {
                self.edges.push_back((self.at(start, k), l));
                cur = l;
            }
        }
        self.end = self.at(start, end_bits);
    }

    pub fn eval(&mut self, t: Ps) -> bool {
        loop {
            while let Some(&(at, l)) = self.edges.front() {
                if at <= t {
                    self.level = l;
                    self.edges.pop_front();
                } else {
                    break;
                }
            }
            if self.edges.is_empty()
                && t >= self.end
                && let Some(item) = self.queue.pop_front()
            {
                // an item that was already queued when its predecessor started follows it back to back (exactly at its end, even
                // when this call is late); an item queued later starts now
                let start = if self.chain { self.end } else { t };
                self.chain = !self.queue.is_empty();
                self.expand(start, item);
                continue;
            }
            break;
        }
        self.level
    }
}
