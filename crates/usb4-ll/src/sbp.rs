// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The sideband pin engine of one USB4 Port: Symbol serializer / de-serializer (10-bit Start/Stop encoding, 1 Mb/s, USB4 4.1.1.1), the Transaction queue with
//! the priority of LT over AT / RT (4.1.1.2.5), the receive state machine and connect / disconnect / wake detection on SBRX (4.1.2.2, 4.4.5, 4.5.4.2).
//! Time-driven: `step(t, sbrx)` returns the SBTX level; the result depends on `t`, not on how often `step` is called (a coarse caller makes the engine late).

use crate::sb::{RxEvent, SbRx, Txn};
use crate::t;
use std::collections::VecDeque;

/// What happened on SBRX / the receive side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SbEv {
    Txn(Txn),
    /// A received Symbol sequence the receive state machine dropped (bad CRC, bad complement, overlong).
    Dropped(RxEvent),
    /// SBRX has been low for tDisconnectRx (a disconnect, 4.4.5).
    Disconnect,
    /// SBRX has been high for tConnectRx after a disconnect / at power-on.
    Connect,
    /// A low pulse of 1 .. 9 bit times while idle (Wake on USB4, 4.5.4.2).
    WakePulse,
    /// Framing error: a Symbol whose stop bit was 0.
    Framing,
}

#[derive(Clone, Debug)]
pub struct SbPort {
    /// UI used for transmission (ps), within 970 .. 1030 ns.
    pub ui: u64,
    /// Drive idle level when no Symbol is being sent: `Some(true)` pulled up (Phase 2 onwards), `Some(false)` driven low (Phase 1, disconnect).
    pub idle_level: bool,
    txq_hi: VecDeque<Vec<u8>>, // LT / ELT
    txq: VecDeque<Vec<u8>>,    // AT / RT
    cur: Vec<u8>,
    cur_pos: usize,
    bit_idx: usize, // 0 start .. 8 stop for the current symbol
    sym_start: u64,
    /// SBTX level at this moment.
    pub out: bool,
    /// the time the line last went idle after a symbol / start of idle (for statistics)
    pub sym_gap: u64,
    // receive
    rx: SbRx,
    rx_level: bool,
    rx_edge_t: u64,
    rx_active: bool,
    rx_sym_t0: u64,
    rx_bits: u16,
    rx_nbits: usize,
    rx_low_since: Option<u64>,
    rx_high_since: Option<u64>,
    connected_ok: bool,
    disc_reported: bool,
    pub disconnect_rx_time: u64,
    pub connect_rx_time: u64,
    /// Drive SBTX low until this time (disconnect / wake pulse).
    pub force_low_until: u64,
    /// Number of Transactions fully sent / the last one's end time.
    pub sent: u64,
    pub last_tx_end: u64,
    ev: VecDeque<SbEv>,
}

impl SbPort {
    pub fn new() -> SbPort {
        SbPort {
            ui: t::SB_UI_NOM,
            idle_level: false,
            txq_hi: VecDeque::new(),
            txq: VecDeque::new(),
            cur: Vec::new(),
            cur_pos: 0,
            bit_idx: 0,
            sym_start: 0,
            out: false,
            sym_gap: 0,
            rx: SbRx::new(),
            rx_level: true,
            rx_edge_t: 0,
            rx_active: false,
            rx_sym_t0: 0,
            rx_bits: 0,
            rx_nbits: 0,
            rx_low_since: None,
            rx_high_since: None,
            connected_ok: false,
            disc_reported: false,
            disconnect_rx_time: 100 * t::US,
            connect_rx_time: 30 * t::US,
            force_low_until: 0,
            sent: 0,
            last_tx_end: 0,
            ev: VecDeque::new(),
        }
    }

    pub fn send(&mut self, tx: &Txn) {
        match tx {
            Txn::Lt { .. } | Txn::Elt { .. } => self.txq_hi.push_back(tx.encode()),
            _ => self.txq.push_back(tx.encode()),
        }
    }

    pub fn busy(&self) -> bool {
        !self.cur.is_empty() || !self.txq.is_empty() || !self.txq_hi.is_empty()
    }

    /// Drop everything queued and abandon the Symbol in flight at its next Symbol boundary (disconnect).
    pub fn flush(&mut self) {
        self.txq.clear();
        self.txq_hi.clear();
        self.cur.clear();
        self.cur_pos = 0;
        self.bit_idx = 0;
    }

    pub fn pop_event(&mut self) -> Option<SbEv> {
        self.ev.pop_front()
    }

    /// Reset the receive-side connect / disconnect tracking (a new Lane Initialization).
    pub fn reset_rx(&mut self) {
        self.rx = SbRx::new();
        self.rx_active = false;
        self.rx_low_since = None;
        self.rx_high_since = None;
        self.disc_reported = false;
        self.connected_ok = false;
    }

    /// Drive SBTX low for `dur` from `now` (tDisconnectTx).
    pub fn drive_low(&mut self, now: u64, dur: u64) {
        self.force_low_until = now + dur;
        self.flush();
    }

    fn next_tx(&mut self) {
        if let Some(p) = self.txq_hi.pop_front().or_else(|| self.txq.pop_front()) {
            self.cur = p;
            self.cur_pos = 0;
            self.bit_idx = 0;
        }
    }

    fn step_tx(&mut self, now: u64) {
        if now < self.force_low_until {
            self.out = false;
            return;
        }
        // an LT may abort an AT / RT after its first DLE only; this engine starts an LT at a Symbol boundary when the AT / RT has only sent its DLE
        if self.cur.is_empty() {
            self.next_tx();
            if self.cur.is_empty() {
                self.out = self.idle_level;
                return;
            }
            self.sym_start = now;
        }
        loop {
            let rel = now.saturating_sub(self.sym_start);
            let bi = (rel / self.ui) as usize;
            if bi < 10 {
                let b = self.cur[self.cur_pos];
                self.out = match bi {
                    0 => false,
                    9 => true,
                    k => (b >> (k - 1)) & 1 == 1,
                };
                return;
            }
            // symbol done: next symbol continues back to back
            self.cur_pos += 1;
            self.sym_start += 10 * self.ui;
            if self.cur_pos == 1 && !self.txq_hi.is_empty() && self.cur.len() > 3 && self.cur[0] == crate::sb::DLE {
                // after the first DLE of an AT / RT a pending LT goes first (4.1.1.2.5): the AT / RT is dropped after its DLE (the sender retries)
                self.cur.clear();
                self.cur_pos = 0;
                self.next_tx();
                continue;
            }
            if self.cur_pos >= self.cur.len() {
                self.cur.clear();
                self.sent += 1;
                self.last_tx_end = self.sym_start;
                self.next_tx();
                if self.cur.is_empty() {
                    self.out = self.idle_level;
                    return;
                }
            }
        }
    }

    fn push_sym(&mut self, b: u8) {
        if let Some(e) = self.rx.push(b) {
            match e {
                RxEvent::Txn(x) => self.ev.push_back(SbEv::Txn(x)),
                RxEvent::Discard => {}
                other => self.ev.push_back(SbEv::Dropped(other)),
            }
        }
    }

    fn step_rx(&mut self, now: u64, lvl: bool) {
        // connect / disconnect / wake detection on the level
        if lvl {
            self.rx_low_since = None;
            let h = *self.rx_high_since.get_or_insert(now);
            if !self.connected_ok && now - h >= self.connect_rx_time {
                self.connected_ok = true;
                self.disc_reported = false;
                self.ev.push_back(SbEv::Connect);
            }
        } else {
            self.rx_high_since = None;
            let l = *self.rx_low_since.get_or_insert(now);
            if !self.disc_reported && now - l >= self.disconnect_rx_time {
                self.disc_reported = true;
                self.connected_ok = false;
                self.rx_active = false;
                self.rx = SbRx::new();
                self.ev.push_back(SbEv::Disconnect);
            }
        }
        // Symbol sampling
        if lvl != self.rx_level {
            self.rx_level = lvl;
            if !lvl && !self.rx_active && self.connected_ok {
                self.rx_active = true;
                self.rx_sym_t0 = now;
                self.rx_nbits = 0;
                self.rx_bits = 0;
            }
        }
        if self.rx_active && now >= self.rx_sym_t0 + (self.rx_nbits as u64) * self.ui + self.ui / 2 {
            // sample each bit at the middle of its bit time
            self.rx_bits |= (lvl as u16) << self.rx_nbits;
            self.rx_nbits += 1;
            if self.rx_nbits == 10 {
                let b = ((self.rx_bits >> 1) & 0xFF) as u8;
                let stop = (self.rx_bits >> 9) & 1;
                self.rx_active = false;
                if stop == 0 {
                    self.ev.push_back(SbEv::Framing);
                } else {
                    self.push_sym(b);
                }
            }
        }
    }

    /// One evaluation at time `now` with SBRX at `sbrx`; returns the SBTX level.
    pub fn step(&mut self, now: u64, sbrx: bool) -> bool {
        self.step_rx(now, sbrx);
        self.step_tx(now);
        self.out
    }
}
