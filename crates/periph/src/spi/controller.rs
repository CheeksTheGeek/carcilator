// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPI controller model: transfers made of phases (bytes out, bytes in, dummy clocks) each on one, two or four lanes, clock
//! modes 0-3, MSB- or LSB-first, chip-select setup, hold and deselect times. Time-driven (crate documentation).
//!
//! Defined here (README): during single- and dual-lane phases the controller drives IO2 (/WP) and IO3 (/HOLD) HIGH
//! (`drive_wp_hold`); in a single-lane input phase it keeps driving IO0 LOW; in dual- and quad-lane input and dummy phases it
//! releases the data lanes.

use super::{Lanes, Mode, Pins, Width, chunk, unchunk};
use crate::Ps;
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// Send these bytes.
    Out(Vec<u8>, Width),
    /// Receive this many bytes.
    In(usize, Width),
    /// Clock this many cycles with nothing driven or sampled.
    Dummy(u32, Width),
}

/// One chip-select assertion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Xfer {
    pub phases: Vec<Phase>,
}

impl Xfer {
    /// Command byte (and address, data) out on one lane, then `n` bytes in on one lane.
    pub fn out_in(out: &[u8], n: usize) -> Xfer {
        let mut p = vec![Phase::Out(out.to_vec(), Width::Single)];
        if n > 0 {
            p.push(Phase::In(n, Width::Single));
        }
        Xfer { phases: p }
    }
    pub fn out(out: &[u8]) -> Xfer {
        Xfer::out_in(out, 0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct XferResult {
    pub rx: Vec<u8>,
    pub done_at: Ps,
    /// SCLK cycles generated.
    pub clocks: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct ControllerCfg {
    pub mode: Mode,
    pub lsb_first: bool,
    /// Half of the SCLK period (50 % duty).
    pub half: Ps,
    /// CS fall to the first SCLK leading edge.
    pub cs_setup: Ps,
    /// Last SCLK trailing edge to CS rise.
    pub cs_hold: Ps,
    /// CS high time between transfers.
    pub cs_idle: Ps,
    pub drive_wp_hold: bool,
    /// The level the controller drives on /WP (IO2) in single and dual phases when `drive_wp_hold` (HIGH = writes to the status
    /// registers allowed; /HOLD, IO3, is always driven HIGH).
    pub wp_n: bool,
}

impl ControllerCfg {
    pub fn new(mode: Mode, half: Ps) -> ControllerCfg {
        ControllerCfg { mode, lsb_first: false, half, cs_setup: 2 * half, cs_hold: 2 * half, cs_idle: 4 * half, drive_wp_hold: true, wp_n: true }
    }
}

#[derive(Clone, Copy, Debug)]
enum Slot {
    Out(u8, Width),
    /// Lane chunk index within the byte, last chunk of the byte.
    In(u32, Width),
    Dummy(Width),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    CsSetup { at: Ps },
    Lead { at: Ps },
    Trail { at: Ps },
    CsHold { at: Ps },
}

#[derive(Debug)]
pub struct Controller {
    pub cfg: ControllerCfg,
    queue: VecDeque<Xfer>,
    pub results: Vec<XferResult>,
    slots: Vec<Slot>,
    k: usize,
    ph: Ph,
    sclk: bool,
    cs_n: bool,
    lanes: Lanes,
    rx: Vec<u8>,
    acc: u8,
    free_at: Ps,
    active: bool,
    pub transfers: u64,
}

impl Controller {
    pub fn new(cfg: ControllerCfg) -> Controller {
        Controller {
            cfg,
            queue: VecDeque::new(),
            results: Vec::new(),
            slots: Vec::new(),
            k: 0,
            ph: Ph::Idle,
            sclk: cfg.mode.cpol,
            cs_n: true,
            lanes: Lanes::default(),
            rx: Vec::new(),
            acc: 0,
            free_at: 0,
            active: false,
            transfers: 0,
        }
    }

    pub fn push(&mut self, x: Xfer) {
        self.queue.push_back(x);
    }

    pub fn idle(&self) -> bool {
        self.queue.is_empty() && self.ph == Ph::Idle
    }

    pub fn wake(&self) -> Option<Ps> {
        match self.ph {
            Ph::Idle if !self.queue.is_empty() => Some(self.free_at),
            Ph::Idle => None,
            Ph::CsSetup { at } | Ph::Lead { at } | Ph::Trail { at } | Ph::CsHold { at } => Some(at),
        }
    }

    fn expand(&mut self, x: &Xfer) {
        self.slots.clear();
        for p in &x.phases {
            match p {
                Phase::Out(bytes, w) => {
                    for b in bytes {
                        for c in 0..w.clocks_per_byte() {
                            self.slots.push(Slot::Out(chunk(*b, *w, c, self.cfg.lsb_first), *w));
                        }
                    }
                }
                Phase::In(n, w) => {
                    for _ in 0..*n {
                        for c in 0..w.clocks_per_byte() {
                            self.slots.push(Slot::In(c, *w));
                        }
                    }
                }
                Phase::Dummy(n, w) => {
                    for _ in 0..*n {
                        self.slots.push(Slot::Dummy(*w));
                    }
                }
            }
        }
    }

    /// IO2 / IO3 value bits driven in single- and dual-lane phases (their output enables are `0b1100`).
    fn hi(&self) -> u8 {
        if self.cfg.drive_wp_hold { 0b1000 | if self.cfg.wp_n { 0b0100 } else { 0 } } else { 0 }
    }

    /// Drive for slot `k` (the data the target samples or the lanes released for it to drive).
    fn present(&mut self, k: usize) {
        let hi = self.hi();
        let ehi = if self.cfg.drive_wp_hold { 0b1100 } else { 0 };
        self.lanes = match self.slots.get(k) {
            Some(Slot::Out(v, w)) => {
                let m = w.mask(false);
                let (val, oe) = match w {
                    Width::Quad => (*v, 0b1111),
                    _ => (*v | hi, m | ehi),
                };
                Lanes { val, oe }
            }
            Some(Slot::In(_, Width::Single)) | Some(Slot::Dummy(Width::Single)) => Lanes { val: hi, oe: 0b0001 | ehi },
            Some(Slot::In(_, Width::Dual)) | Some(Slot::Dummy(Width::Dual)) => Lanes { val: hi, oe: ehi },
            Some(Slot::In(_, Width::Quad)) | Some(Slot::Dummy(Width::Quad)) => Lanes { val: 0, oe: 0 },
            None => self.lanes,
        };
    }

    fn sample(&mut self, pins: &Pins) {
        if let Some(Slot::In(c, w)) = self.slots.get(self.k).copied() {
            let v = match w {
                Width::Single => (pins.io >> 1) & 1,
                Width::Dual => pins.io & 3,
                Width::Quad => pins.io & 15,
            };
            self.acc = unchunk(self.acc, v, w, c, self.cfg.lsb_first);
            if c + 1 == w.clocks_per_byte() {
                self.rx.push(self.acc);
                self.acc = 0;
            }
        }
    }

    /// The pins the controller drives at `t`.
    pub fn eval(&mut self, t: Ps, pins: &Pins) -> (bool, bool, Lanes) {
        for _ in 0..8 {
            let before = self.ph;
            self.step(t, pins);
            if self.ph == before {
                break;
            }
        }
        (self.sclk, self.cs_n, self.lanes)
    }

    fn step(&mut self, t: Ps, pins: &Pins) {
        let c = self.cfg;
        match self.ph {
            Ph::Idle => {
                if t >= self.free_at
                    && let Some(x) = self.queue.pop_front()
                {
                    self.expand(&x);
                    self.k = 0;
                    self.rx.clear();
                    self.acc = 0;
                    self.cs_n = false;
                    self.sclk = c.mode.cpol;
                    self.active = true;
                    if !c.mode.cpha {
                        self.present(0);
                    } else {
                        let hi = self.hi();
                        self.lanes = Lanes { val: hi, oe: if c.drive_wp_hold { 0b1100 } else { 0 } };
                    }
                    self.ph = if self.slots.is_empty() { Ph::CsHold { at: t + c.cs_hold } } else { Ph::CsSetup { at: t + c.cs_setup } };
                }
            }
            Ph::CsSetup { at } => {
                if t >= at {
                    self.ph = Ph::Lead { at: t };
                }
            }
            Ph::Lead { at } => {
                if t >= at {
                    self.sclk = !c.mode.cpol;
                    if c.mode.cpha {
                        self.present(self.k);
                    } else {
                        self.sample(pins);
                    }
                    self.ph = Ph::Trail { at: t + c.half };
                }
            }
            Ph::Trail { at } => {
                if t >= at {
                    self.sclk = c.mode.cpol;
                    if c.mode.cpha {
                        self.sample(pins);
                    } else {
                        self.present(self.k + 1);
                    }
                    self.k += 1;
                    self.ph = if self.k >= self.slots.len() { Ph::CsHold { at: t + c.cs_hold } } else { Ph::Lead { at: t + c.half } };
                }
            }
            Ph::CsHold { at } => {
                if t >= at {
                    self.cs_n = true;
                    self.lanes = Lanes::default();
                    self.results.push(XferResult { rx: std::mem::take(&mut self.rx), done_at: t, clocks: self.slots.len() as u64 });
                    self.transfers += 1;
                    self.free_at = t + c.cs_idle;
                    self.active = false;
                    self.ph = Ph::Idle;
                }
            }
        }
    }
}
