// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A 16550 UART at register level, following the TI TL16C550D datasheet (SLLS597E, `/mnt/ssd/carc-models-specs/periph/TL16C550D.pdf`;
//! the National PC16550D datasheet could not be downloaded and the TL16C550D is its compatible successor). Section names are that
//! datasheet's: Table 1 (register selection, DLAB), Table 2 (reset), Table 3 (registers), Table 4 (FIFO trigger levels),
//! Table 5 (interrupt control), Table 6 (word length), Table 7 (stop bits), "FIFO interrupt mode operation" (trigger, time-out,
//! THRE interrupt), the LSR, MSR, MCR (loopback) descriptions.
//!
//! Implemented: THR / RBR with 16-deep FIFOs (FCR0) or single holding registers (16450 mode), FCR (FIFO enable, resets, trigger
//! 1/4/8/14), IER, IIR priorities (line status, received data available, character time-out, THRE, modem status), LCR (word length,
//! stop bits, parity incl. stick, break control, DLAB), divisor latches, MCR with loopback, LSR (DR OE PE FE BI THRE TEMT and the
//! FIFO error bit), MSR with delta bits, SCR, the receiver and transmitter of this crate, the time-out of four character times.
//!
//! Not implemented (gaps): auto-RTS / auto-CTS flow control (an extension of the TL16C550D, not of the 16550), the RXRDY / TXRDY
//! DMA pins, the clock-domain details (the baud clock is `divisor * 16 * clk_ps`, ideal), master reset timing (use `new`).
//! THRE interrupt delay (FIFO mode, "FIFO interrupt mode operation" rule 2): the interrupt is delayed one character time minus the
//! last stop bit time when there have not been at least two bytes in the transmit FIFO at the same time since the FIFO was last empty;
//! the first transmitter interrupt after FCR0 changes is immediate. 16450 mode (FCR0 = 0) has no delay.
//!
//! "Defined here": the moment the FIFO "becomes empty" is the transfer of its last byte into the shift register; the "last stop bit
//! time" is one bit time (also for 1.5 and 2 stop bits); the transfer THR -> shift register takes no time except that a second write
//! within one bit time of a write to an idle transmitter counts as "two bytes at the same time" (the datasheet's td15 is 8-24 cycles of
//! the 16x clock); a transmit-FIFO reset (FCR1 = 1) raises the THRE interrupt at once; the receiver resynchronisation after a framing
//! error (rx.rs).

use super::checker::Rule;
use super::rx::{Rx, RxCfg};
use super::tx::{Item, Tx, TxCfg};
use super::{Format, Parity, Stop};
use crate::{Ps, Violation};
use std::collections::VecDeque;

/// The input pins (logical: true = asserted for the modem lines; `sin` is the line level).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pins16550 {
    pub sin: bool,
    pub cts: bool,
    pub dsr: bool,
    pub ri: bool,
    pub dcd: bool,
}

impl Default for Pins16550 {
    fn default() -> Pins16550 {
        Pins16550 { sin: true, cts: false, dsr: false, ri: false, dcd: false }
    }
}

/// The outputs (logical: true = asserted for the modem lines).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Out16550 {
    pub sout: bool,
    pub rts: bool,
    pub dtr: bool,
    pub out1: bool,
    pub out2: bool,
    pub intr: bool,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    data: u8,
    pe: bool,
    fe: bool,
    bi: bool,
}

impl Entry {
    fn err(&self) -> bool {
        self.pe || self.fe || self.bi
    }
}

#[derive(Debug)]
pub struct U16550 {
    clk_ps: Ps,
    ier: u8,
    fcr_fifo: bool,
    trigger: u8,
    lcr: u8,
    mcr: u8,
    scr: u8,
    dll: u8,
    dlm: u8,
    // receiver side
    rx: Rx,
    rxq: VecDeque<Entry>,
    lsr_latch: u8,
    last_rbr: u8,
    last_rx_event: Ps,
    last_read: Ps,
    timeout_int: bool,
    // transmitter side
    tx: Tx,
    txq: VecDeque<u8>,
    thre_int: bool,
    prev_empty: bool,
    /// The delayed THRE interrupt becomes pending at this time.
    thre_due: Option<Ps>,
    /// At least two bytes were in the transmit FIFO at once since it was last empty.
    two_seen: bool,
    /// FCR0 changed and no transmitter interrupt has happened since: the next one is not delayed.
    first_after_fcr: bool,
    /// Time of the last write to an idle transmitter (the byte is still "in the FIFO" for one bit time).
    last_idle_write: Option<Ps>,
    cur_cfg: (Format, Ps),
    // modem
    pins: Pins16550,
    msr_delta: u8,
    out: Out16550,
    now: Ps,
    pub violations: Vec<Violation<Rule>>,
    /// Characters transmitted / received (statistics).
    pub tx_chars: u64,
    pub rx_chars: u64,
}

const LSR_DR: u8 = 0x01;
const LSR_OE: u8 = 0x02;
const LSR_PE: u8 = 0x04;
const LSR_FE: u8 = 0x08;
const LSR_BI: u8 = 0x10;
const LSR_THRE: u8 = 0x20;
const LSR_TEMT: u8 = 0x40;
const LSR_FIFOERR: u8 = 0x80;

impl U16550 {
    /// A reset device; `clk_ps` is the period of the baud-rate input clock (the crystal, divided by `divisor * 16` for the bit rate).
    pub fn new(clk_ps: Ps) -> U16550 {
        let f = Format::N81;
        U16550 {
            clk_ps,
            ier: 0,
            fcr_fifo: false,
            trigger: 1,
            lcr: 0,
            mcr: 0,
            scr: 0,
            dll: 0,
            dlm: 0,
            rx: Rx::new(RxCfg::new(1_000_000, f)),
            rxq: VecDeque::new(),
            lsr_latch: 0,
            last_rbr: 0,
            last_rx_event: 0,
            last_read: 0,
            timeout_int: false,
            tx: Tx::new(TxCfg::new(1_000_000, f)),
            txq: VecDeque::new(),
            thre_int: false,
            prev_empty: true,
            thre_due: None,
            two_seen: false,
            first_after_fcr: false,
            last_idle_write: None,
            cur_cfg: (f, 0),
            pins: Pins16550::default(),
            msr_delta: 0,
            out: Out16550 { sout: true, ..Out16550::default() },
            now: 0,
            violations: Vec::new(),
            tx_chars: 0,
            rx_chars: 0,
        }
    }

    pub fn divisor(&self) -> u16 {
        u16::from(self.dlm) << 8 | u16::from(self.dll)
    }

    pub fn bit_ps(&self) -> Ps {
        u64::from(self.divisor()) * 16 * self.clk_ps
    }

    pub fn format(&self) -> Format {
        let data_bits = 5 + (self.lcr & 3);
        let parity = if self.lcr & 0x08 == 0 {
            Parity::None
        } else {
            match (self.lcr & 0x20 != 0, self.lcr & 0x10 != 0) {
                (false, false) => Parity::Odd,
                (false, true) => Parity::Even,
                (true, false) => Parity::Mark,
                (true, true) => Parity::Space,
            }
        };
        let stop = if self.lcr & 0x04 == 0 {
            Stop::One
        } else if data_bits == 5 {
            Stop::OnePointFive
        } else {
            Stop::Two
        };
        Format { data_bits, parity, stop }
    }

    fn reconfigure(&mut self) {
        let f = self.format();
        let b = self.bit_ps().max(1);
        if self.cur_cfg == (f, b) {
            return;
        }
        self.cur_cfg = (f, b);
        self.rx = Rx::new(RxCfg::new(b, f));
        self.tx.cfg = TxCfg::new(b, f);
    }

    fn loopback(&self) -> bool {
        self.mcr & 0x10 != 0
    }

    fn modem_status(&self) -> u8 {
        let (cts, dsr, ri, dcd) = if self.loopback() {
            (self.mcr & 0x02 != 0, self.mcr & 0x01 != 0, self.mcr & 0x04 != 0, self.mcr & 0x08 != 0)
        } else {
            (self.pins.cts, self.pins.dsr, self.pins.ri, self.pins.dcd)
        };
        u8::from(cts) << 4 | u8::from(dsr) << 5 | u8::from(ri) << 6 | u8::from(dcd) << 7
    }

    fn v(&mut self, rule: Rule, msg: &str) {
        self.violations.push(Violation { rule, t: self.now, msg: msg.to_string() });
    }

    pub fn take_violations(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.violations)
    }

    fn rx_depth(&self) -> usize {
        if self.fcr_fifo { 16 } else { 1 }
    }

    fn thr_empty(&self) -> bool {
        self.txq.is_empty()
    }

    fn lsr_now(&self, t: Ps) -> u8 {
        let mut v = self.lsr_latch & (LSR_OE | LSR_PE | LSR_FE | LSR_BI);
        if !self.rxq.is_empty() {
            v |= LSR_DR;
        }
        if self.thr_empty() {
            v |= LSR_THRE;
            if !self.tx.busy(t) {
                v |= LSR_TEMT;
            }
        }
        if self.fcr_fifo && self.rxq.iter().any(Entry::err) {
            v |= LSR_FIFOERR;
        }
        v
    }

    /// The IIR value without side effects (observation by checkers).
    pub fn iir_peek(&self, t: Ps) -> u8 {
        self.iir_now(t)
    }

    /// The LSR value without side effects.
    pub fn lsr_peek(&self, t: Ps) -> u8 {
        self.lsr_now(t)
    }

    /// When the delayed THRE interrupt becomes pending, if one is waiting (TL16C550D, FIFO interrupt mode operation rule 2).
    pub fn thre_due(&self) -> Option<Ps> {
        self.thre_due
    }

    /// One character time (ps) at the current format and divisor.
    pub fn char_ps(&self) -> Ps {
        self.format().char_ps(self.bit_ps())
    }

    fn iir_now(&self, t: Ps) -> u8 {
        let fifo = if self.fcr_fifo { 0xC0 } else { 0 };
        let lsr = self.lsr_now(t);
        let rda = if self.fcr_fifo { self.rxq.len() >= self.trigger as usize } else { !self.rxq.is_empty() };
        let id = if self.ier & 0x04 != 0 && lsr & (LSR_OE | LSR_PE | LSR_FE | LSR_BI) != 0 {
            0x06
        } else if self.ier & 0x01 != 0 && rda {
            0x04
        } else if self.ier & 0x01 != 0 && self.fcr_fifo && self.timeout_int {
            0x0C
        } else if self.ier & 0x02 != 0 && self.thre_int {
            0x02
        } else if self.ier & 0x08 != 0 && self.msr_delta != 0 {
            0x00
        } else {
            return 0x01 | fifo;
        };
        id | fifo
    }

    /// Register read at address `a` (0-7) at time `t`.
    pub fn read(&mut self, t: Ps, a: u8) -> u8 {
        self.now = t;
        self.eval(t, self.pins);
        let dlab = self.lcr & 0x80 != 0;
        match (a & 7, dlab) {
            (0, true) => self.dll,
            (1, true) => self.dlm,
            (0, false) => {
                if self.rxq.is_empty() {
                    self.v(Rule::RbrUnderrun, "RBR read with no data");
                    return self.last_rbr;
                }
                let e = self.rxq.pop_front().expect("non-empty");
                self.last_rbr = e.data;
                self.last_read = t;
                self.timeout_int = false;
                if let Some(n) = self.rxq.front() {
                    self.lsr_latch |= (u8::from(n.pe) * LSR_PE) | (u8::from(n.fe) * LSR_FE) | (u8::from(n.bi) * LSR_BI);
                }
                e.data
            }
            (1, false) => self.ier,
            (2, _) => {
                let v = self.iir_now(t);
                if v & 0x0F == 0x02 {
                    self.thre_int = false;
                }
                v
            }
            (3, _) => self.lcr,
            (4, _) => self.mcr,
            (5, _) => {
                let v = self.lsr_now(t);
                self.lsr_latch = 0;
                v
            }
            (6, _) => {
                let v = self.modem_status() | self.msr_delta;
                self.msr_delta = 0;
                v
            }
            _ => self.scr,
        }
    }

    /// Register write.
    pub fn write(&mut self, t: Ps, a: u8, v: u8) {
        self.now = t;
        self.eval(t, self.pins);
        let dlab = self.lcr & 0x80 != 0;
        match (a & 7, dlab) {
            (0, true) => {
                self.dll = v;
                self.reconfigure();
            }
            (1, true) => {
                self.dlm = v;
                self.reconfigure();
            }
            (0, false) => {
                let cap = if self.fcr_fifo { 16 } else { 1 };
                if self.fcr_fifo {
                    let near = self.last_idle_write.is_some_and(|w| t < w + self.bit_ps());
                    if !self.txq.is_empty() || near {
                        self.two_seen = true;
                    } else if !self.tx.busy(t) {
                        self.last_idle_write = Some(t);
                    }
                }
                if self.txq.len() >= cap {
                    self.v(Rule::ThrOverflow, "THR written while the holding register / transmit FIFO is full");
                    if !self.fcr_fifo {
                        // the single holding register is overwritten
                        self.txq.clear();
                        self.txq.push_back(v);
                    }
                } else {
                    self.txq.push_back(v);
                }
                self.thre_int = false;
                self.thre_due = None;
                self.prev_empty = false;
            }
            (1, false) => {
                let was = self.ier & 0x02;
                self.ier = v & 0x0F;
                if was == 0 && self.ier & 0x02 != 0 && self.thr_empty() {
                    // enabling the interrupt with an empty THR / FIFO is itself the first transmitter interrupt
                    self.thre_int = true;
                    self.first_after_fcr = false;
                }
            }
            (2, _) => {
                let en = v & 1 != 0;
                if en != self.fcr_fifo {
                    self.fcr_fifo = en;
                    self.rxq.clear();
                    self.txq.clear();
                    self.timeout_int = false;
                    self.first_after_fcr = true;
                    self.two_seen = false;
                    self.thre_due = None;
                    self.last_idle_write = None;
                }
                if en {
                    if v & 0x02 != 0 {
                        self.rxq.clear();
                        self.timeout_int = false;
                    }
                    if v & 0x04 != 0 && !self.txq.is_empty() {
                        self.txq.clear();
                        self.thre_due = Some(t);
                        self.two_seen = false;
                        self.prev_empty = true;
                    }
                    self.trigger = [1, 4, 8, 14][usize::from(v >> 6)];
                }
            }
            (3, _) => {
                self.lcr = v;
                self.reconfigure();
            }
            (4, _) => {
                let old = self.modem_status();
                self.mcr = v & 0x1F;
                let new = self.modem_status();
                self.modem_delta(old, new);
            }
            (7, _) => self.scr = v,
            _ => {}
        }
        self.eval(t, self.pins);
    }

    fn modem_delta(&mut self, old: u8, new: u8) {
        let d = old ^ new;
        if d & 0x10 != 0 {
            self.msr_delta |= 0x01;
        }
        if d & 0x20 != 0 {
            self.msr_delta |= 0x02;
        }
        // trailing edge of the ring indicator: RI went from asserted to deasserted
        if old & 0x40 != 0 && new & 0x40 == 0 {
            self.msr_delta |= 0x04;
        }
        if d & 0x80 != 0 {
            self.msr_delta |= 0x08;
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        let mut w = [self.rx.wake(), self.tx.wake()].into_iter().flatten().min();
        if !self.txq.is_empty() {
            // the next character leaves the FIFO when the shift register empties
            let e = self.tx.end();
            w = Some(w.map_or(e, |x| x.min(e)));
        }
        if self.fcr_fifo && !self.rxq.is_empty() && !self.timeout_int && self.divisor() != 0 {
            let d = self.last_rx_event.max(self.last_read) + 4 * self.format().char_ps(self.bit_ps());
            w = Some(w.map_or(d, |x| x.min(d)));
        }
        if let Some(d) = self.thre_due {
            w = Some(w.map_or(d, |x| x.min(d)));
        }
        w
    }

    pub fn eval(&mut self, t: Ps, pins: Pins16550) -> Out16550 {
        self.now = t;
        // modem inputs
        let old = self.modem_status();
        self.pins = pins;
        let new = self.modem_status();
        self.modem_delta(old, new);
        // transmitter: load the shift register
        if !self.tx.busy(t) && !self.txq.is_empty() {
            if self.divisor() == 0 {
                self.v(Rule::DivisorZero, "a character is transmitted with divisor 0");
                self.txq.clear();
            } else {
                let b = self.txq.pop_front().expect("non-empty");
                self.tx.push(Item::Char(b, super::tx::CharFault::None));
                self.tx_chars += 1;
            }
        }
        let tx_level = self.tx.eval(t);
        let empty = self.txq.is_empty();
        if empty && !self.prev_empty {
            // the holding register / FIFO has just emptied: the THRE interrupt condition (cleared by an IIR read or a THR write);
            // in FIFO mode it is delayed by one character time minus the last stop bit time unless two bytes were in the FIFO at once
            let delay = if self.fcr_fifo && !self.two_seen && !self.first_after_fcr {
                self.format().char_ps(self.bit_ps()).saturating_sub(self.bit_ps())
            } else {
                0
            };
            self.first_after_fcr = false;
            self.two_seen = false;
            self.thre_due = Some(t + delay);
        }
        self.prev_empty = empty;
        if let Some(d) = self.thre_due
            && t >= d
        {
            self.thre_due = None;
            self.thre_int = true;
        }
        // receiver
        let line = if self.loopback() { tx_level } else { self.pins.sin };
        if self.divisor() != 0 {
            self.rx.eval(t, line);
        }
        let chars: Vec<_> = self.rx.chars.drain(..).collect();
        for c in chars {
            self.rx_chars += 1;
            if self.rxq.len() >= self.rx_depth() {
                self.lsr_latch |= LSR_OE;
                continue;
            }
            let e = Entry { data: c.data, pe: c.parity_error, fe: c.framing_error && !c.brk, bi: c.brk };
            if self.rxq.is_empty() {
                self.lsr_latch |= (u8::from(e.pe) * LSR_PE) | (u8::from(e.fe) * LSR_FE) | (u8::from(e.bi) * LSR_BI);
            }
            self.rxq.push_back(e);
            self.last_rx_event = t;
            self.timeout_int = false;
        }
        if self.fcr_fifo
            && !self.rxq.is_empty()
            && !self.timeout_int
            && self.divisor() != 0
            && t >= self.last_rx_event.max(self.last_read) + 4 * self.format().char_ps(self.bit_ps())
        {
            self.timeout_int = true;
        }
        let lb = self.loopback();
        let brk = self.lcr & 0x40 != 0;
        self.out = Out16550 {
            sout: if lb { true } else { tx_level && !brk },
            rts: !lb && self.mcr & 0x02 != 0,
            dtr: !lb && self.mcr & 0x01 != 0,
            out1: !lb && self.mcr & 0x04 != 0,
            out2: !lb && self.mcr & 0x08 != 0,
            intr: self.iir_now(t) & 1 == 0,
        };
        self.out
    }

    pub fn out(&self) -> Out16550 {
        self.out
    }

    /// Bytes waiting in the receiver FIFO.
    pub fn rx_level(&self) -> usize {
        self.rxq.len()
    }
}
