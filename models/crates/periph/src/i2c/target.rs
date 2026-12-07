// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The I2C target engine (UM10204 section 3.1): START / STOP detection, byte framing, 7-bit and 10-bit address match (Figures 14
//! and 15), general call (3.1.13), acknowledge, clock stretching after a byte (3.1.9), transmit with the controller's
//! acknowledge. What the target *does* with bytes is a [`Behavior`] (register block, EEPROM, ...).
//!
//! Samples on the SCL rise, changes SDA on the SCL fall (after an optional `sda_delay`), so the data it drives is valid before the
//! next rise and held through the fall.

use super::controller::{Bus, Drive};
use crate::Ps;

/// What a target does with the bytes of a transfer.
pub trait Behavior {
    /// The address byte matched (own 7-bit address, or the 10-bit header + second byte): acknowledge it? Return false to NACK
    /// (device busy). `addr7` is the 7-bit address as received (the low `addr_ignore` bits are the device's block bits; for a
    /// 10-bit address it is the header's 7 bits), `read` is the R/W bit.
    fn select(&mut self, _t: Ps, _addr7: u8, _read: bool) -> bool {
        true
    }
    /// A byte written by the controller; true = ACK.
    fn write(&mut self, t: Ps, byte: u8) -> bool;
    /// The next byte for a controller read.
    fn read(&mut self, t: Ps) -> u8;
    /// A byte of a general call (`index` 0 is the second byte of the sequence); true = ACK.
    fn general_call(&mut self, _t: Ps, _index: usize, _byte: u8) -> bool {
        false
    }
    /// A START or repeated START was seen while this target is (still) addressed or not.
    fn start(&mut self, _t: Ps) {}
    /// A STOP was seen.
    fn stop(&mut self, _t: Ps) {}
    /// The clock-stretch time after the acknowledge of a byte (0 = none).
    fn stretch(&mut self, _t: Ps) -> Ps {
        0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TargetCfg {
    pub addr7: Option<u8>,
    pub addr10: Option<u16>,
    /// Low bits of the 7-bit address that are not compared (24C04/08/16 carry memory address bits there).
    pub addr_ignore: u8,
    pub general_call: bool,
    /// Delay of SDA changes after the SCL fall (tVD;DAT of this device).
    pub sda_delay: Ps,
}

impl TargetCfg {
    pub fn seven(addr7: u8) -> TargetCfg {
        TargetCfg { addr7: Some(addr7), addr10: None, addr_ignore: 0, general_call: false, sda_delay: 0 }
    }
    pub fn ten(addr10: u16) -> TargetCfg {
        TargetCfg { addr7: None, addr10: Some(addr10 & 0x3ff), addr_ignore: 0, general_call: false, sda_delay: 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    /// Not addressed (waiting for a START).
    Idle,
    /// Receiving the first byte after a START.
    Addr,
    /// Receiving the second byte of a 10-bit address.
    Addr2,
    /// Receiving write data.
    Rx,
    /// Receiving the bytes after a general call address.
    Gc,
    /// Transmitting.
    Tx,
}

pub struct Target<B: Behavior> {
    pub cfg: TargetCfg,
    pub beh: B,
    st: St,
    /// Clock rises seen in the current byte (1..9).
    n: u8,
    shift: u8,
    ack_next: bool,
    tx: u8,
    ten_hdr: Option<u8>,
    ten_addressed: Option<u8>,
    gc_idx: usize,
    drive: Drive,
    stretch_until: Option<Ps>,
    sda_at: Option<(Ps, bool)>,
    last: Bus,
    /// After the address phase the first transmit bit is presented at the next fall (the ack fall); this flags that.
    go_tx: bool,
    /// Bytes this target has acknowledged / transferred (statistics for tests).
    pub bytes_in: u64,
    pub bytes_out: u64,
}

impl<B: Behavior> Target<B> {
    pub fn new(cfg: TargetCfg, beh: B) -> Target<B> {
        Target {
            cfg,
            beh,
            st: St::Idle,
            n: 0,
            shift: 0,
            ack_next: false,
            tx: 0,
            ten_hdr: None,
            ten_addressed: None,
            gc_idx: 0,
            drive: Drive::default(),
            stretch_until: None,
            sda_at: None,
            last: Bus::default(),
            go_tx: false,
            bytes_in: 0,
            bytes_out: 0,
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        match (self.stretch_until, self.sda_at) {
            (Some(a), Some((b, _))) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some((b, _))) => Some(b),
            _ => None,
        }
    }

    fn set_sda(&mut self, t: Ps, lo: bool) {
        if self.cfg.sda_delay == 0 {
            self.drive.sda_lo = lo;
            self.sda_at = None;
        } else {
            self.sda_at = Some((t + self.cfg.sda_delay, lo));
        }
    }

    fn present_tx_bit(&mut self, t: Ps, k: u8) {
        let bit = (self.tx >> (7 - k)) & 1 == 1;
        self.set_sda(t, !bit);
    }

    pub fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        if let Some(u) = self.stretch_until
            && t >= u
        {
            self.stretch_until = None;
            self.drive.scl_lo = false;
        }
        if let Some((at, lo)) = self.sda_at
            && t >= at
        {
            self.sda_at = None;
            self.drive.sda_lo = lo;
        }
        let prev = self.last;
        self.last = bus;
        // The SCL edge is processed first, then SDA against the new SCL level (as in the checker).
        if bus.scl != prev.scl {
            if bus.scl {
                self.rise(t, bus.sda);
            } else {
                self.fall(t);
            }
        }
        if bus.sda != prev.sda && bus.scl {
            if bus.sda { self.stop(t) } else { self.start(t) }
        }
        self.drive
    }

    fn start(&mut self, t: Ps) {
        self.beh.start(t);
        self.st = St::Addr;
        self.n = 0;
        self.shift = 0;
        self.go_tx = false;
        self.drive = Drive { scl_lo: self.drive.scl_lo, sda_lo: false };
        self.sda_at = None;
    }

    fn stop(&mut self, t: Ps) {
        if self.st != St::Idle {
            self.beh.stop(t);
        }
        self.st = St::Idle;
        self.ten_addressed = None;
        self.n = 0;
        self.drive.sda_lo = false;
        self.sda_at = None;
    }

    fn rise(&mut self, t: Ps, sda: bool) {
        if self.st == St::Idle {
            return;
        }
        self.n += 1;
        match self.st {
            St::Tx => {
                if self.n == 9 && sda {
                    // the controller NACKed: the transfer is over, stay off the bus until a STOP or repeated START
                    self.st = St::Idle;
                }
            }
            _ => {
                if self.n <= 8 {
                    self.shift = (self.shift << 1) | u8::from(sda);
                }
                if self.n == 8 {
                    self.byte_complete(t);
                }
            }
        }
    }

    fn byte_complete(&mut self, t: Ps) {
        let b = self.shift;
        match self.st {
            St::Addr => self.address(t, b),
            St::Addr2 => {
                let hit = self.cfg.addr10.is_some_and(|a| a as u8 == b) && self.ten_hdr.is_some();
                if hit {
                    self.ack_next = self.beh.select(t, 0b1111000 | (self.ten_hdr.unwrap_or(0) << 1), false);
                    if self.ack_next {
                        self.ten_addressed = self.ten_hdr;
                        self.st = St::Rx;
                    } else {
                        self.st = St::Idle;
                    }
                } else {
                    self.ack_next = false;
                    self.st = St::Idle;
                }
            }
            St::Rx => {
                self.ack_next = self.beh.write(t, b);
                self.bytes_in += 1;
                if !self.ack_next {
                    // a NACKed byte ends the transfer for this target
                    self.st = St::Idle;
                }
            }
            St::Gc => {
                self.ack_next = self.beh.general_call(t, self.gc_idx, b);
                self.gc_idx += 1;
            }
            _ => {}
        }
    }

    fn address(&mut self, t: Ps, b: u8) {
        let read = b & 1 == 1;
        self.ack_next = false;
        if b == 0 && self.cfg.general_call {
            self.gc_idx = 0;
            self.st = St::Gc;
            self.ack_next = true;
            return;
        }
        if let Some(a) = self.cfg.addr7
            && a != 0
            && (b >> 1) | ((1 << self.cfg.addr_ignore) - 1) == a | ((1 << self.cfg.addr_ignore) - 1)
        {
            self.ack_next = self.beh.select(t, b >> 1, read);
            self.st = if !self.ack_next {
                St::Idle
            } else if read {
                self.go_tx = true;
                St::Tx
            } else {
                St::Rx
            };
            return;
        }
        if let Some(a) = self.cfg.addr10
            && b >> 3 == 0b11110
        {
            let xx = (b >> 1) & 3;
            if xx == (a >> 8) as u8 {
                if !read {
                    self.ten_hdr = Some(xx);
                    self.ack_next = true;
                    self.st = St::Addr2;
                    return;
                }
                if self.ten_addressed == Some(xx) {
                    self.ack_next = self.beh.select(t, b >> 1, true);
                    if self.ack_next {
                        self.go_tx = true;
                        self.st = St::Tx;
                        return;
                    }
                }
            }
        }
        self.ten_addressed = None;
        self.st = St::Idle;
    }

    fn fall(&mut self, t: Ps) {
        match self.st {
            St::Idle => {
                // after a NACKed byte / a non-matching address: release (a NACK is an unpulled SDA)
                self.set_sda(t, false);
            }
            St::Tx if !self.go_tx => {
                match self.n {
                    1..=7 => self.present_tx_bit(t, self.n),
                    8 => self.set_sda(t, false),
                    9 => {
                        // the controller acknowledged: the next byte
                        self.tx = self.beh.read(t);
                        self.bytes_out += 1;
                        self.n = 0;
                        self.present_tx_bit(t, 0);
                        self.stretch(t);
                    }
                    _ => {}
                }
            }
            _ => {
                if self.n == 8 {
                    // the acknowledge bit
                    self.set_sda(t, self.ack_next);
                } else if self.n == 9 {
                    self.set_sda(t, false);
                    self.n = 0;
                    self.shift = 0;
                    if self.go_tx {
                        self.go_tx = false;
                        // the address byte of a read was acknowledged: the first data byte follows
                        self.tx = self.beh.read(t);
                        self.bytes_out += 1;
                        self.present_tx_bit(t, 0);
                    }
                    self.stretch(t);
                }
            }
        }
    }

    fn stretch(&mut self, t: Ps) {
        let d = self.beh.stretch(t);
        if d > 0 {
            self.drive.scl_lo = true;
            self.stretch_until = Some(t + d);
        }
    }
}
