// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The SPI target engine: chip-select framing, clock-mode edge classification, single / dual / quad lane shifting. What the bytes
//! mean is a [`Slave`] (the flash model, a register file, ...), which says per byte what comes next.

use super::{Lanes, Mode, Pins, Width, chunk, unchunk};
use crate::Ps;

/// What the engine does for the next clocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlavePhase {
    /// Shift bytes in on `Width` lanes.
    In(Width),
    /// Shift bytes out on `Width` lanes (until chip select rises).
    Out(Width),
    /// Ignore this many clocks (the lanes stay released).
    Dummy(u32),
}

pub trait Slave {
    /// The pins as the engine sees them at every evaluation (before any select / byte / deselect of that evaluation): `io` is IO3..IO0,
    /// so bit 2 is /WP and bit 3 is /HOLD of a part in standard or dual mode.
    fn pins(&mut self, _t: Ps, _io: u8) {}
    /// Is IO3 the /HOLD pin (a flash with QE = 0)? While /HOLD is LOW and chip select is LOW the engine ignores SCLK and releases the
    /// lanes (W25Q128JV 4.4); an SCLK edge at the instant /HOLD changes is ignored too (defined here: the datasheet revision F gives
    /// no /HOLD timing).
    fn hold_enabled(&self) -> bool {
        false
    }
    /// Chip select fell.
    fn select(&mut self, t: Ps);
    /// Chip select rose after `bits` data bits (the lanes of every sample edge added up; a dummy clock counts one) since it fell.
    fn deselect(&mut self, t: Ps, bits: u64);
    /// The phase at chip-select fall.
    fn initial(&self) -> SlavePhase;
    /// A byte was shifted in; the phase for the next clocks.
    fn byte_in(&mut self, t: Ps, b: u8) -> SlavePhase;
    /// The dummy clocks are over; the next phase.
    fn dummy_done(&mut self, t: Ps) -> SlavePhase;
    /// The next byte to shift out.
    fn byte_out(&mut self, t: Ps) -> u8;
}

#[derive(Clone, Copy, Debug)]
pub struct TargetCfg {
    pub mode: Mode,
    pub lsb_first: bool,
    /// Clock-to-output delay: the lanes change this long after the shift edge (0: at the edge). The W25Q128JV allows 1.5 ns (tCLQX
    /// hold) to 6 ns (tCLQV); a target with `tco > 0` needs evaluations at `wake()`.
    pub tco: Ps,
}

impl TargetCfg {
    pub fn new(mode: Mode, lsb_first: bool) -> TargetCfg {
        TargetCfg { mode, lsb_first, tco: 0 }
    }
}

pub struct Target<S: Slave> {
    pub cfg: TargetCfg,
    pub slave: S,
    prev: Pins,
    selected: bool,
    phase: SlavePhase,
    c: u32,
    acc: u8,
    dummy_left: u32,
    out_byte: u8,
    out_c: u32,
    bits: u64,
    lanes: Lanes,
    /// A lane change that takes effect at the given time (`tco`).
    pending: Option<(Ps, Lanes)>,
    held: bool,
}

impl<S: Slave> Target<S> {
    pub fn new(cfg: TargetCfg, slave: S) -> Target<S> {
        Target {
            cfg,
            slave,
            prev: Pins { sclk: cfg.mode.cpol, cs_n: true, io: 0 },
            selected: false,
            phase: SlavePhase::In(Width::Single),
            c: 0,
            acc: 0,
            dummy_left: 0,
            out_byte: 0,
            out_c: 0,
            bits: 0,
            lanes: Lanes::default(),
            pending: None,
            held: false,
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        self.pending.map(|p| p.0)
    }

    pub fn eval(&mut self, t: Ps, pins: &Pins) -> Lanes {
        let p = self.prev;
        self.prev = *pins;
        if let Some((at, l)) = self.pending
            && t >= at
        {
            self.pending = None;
            self.lanes = l;
        }
        if !p.cs_n && !pins.cs_n {
            // only during a transfer: at the chip-select edges the lanes of a controller move at the same instant
            self.slave.pins(t, pins.io);
        }
        if p.cs_n && !pins.cs_n {
            self.select(t);
        }
        let was_held = self.held;
        self.held = self.selected && !pins.cs_n && self.slave.hold_enabled() && pins.io & 8 == 0;
        if pins.sclk != p.sclk && self.selected && !was_held && !self.held {
            let rising = pins.sclk;
            if rising == self.cfg.mode.sample_on_rising() {
                self.sample(t, pins);
            } else {
                self.shift(t);
            }
        }
        if !p.cs_n && pins.cs_n {
            self.selected = false;
            self.held = false;
            self.pending = None;
            self.slave.deselect(t, self.bits);
            self.lanes = Lanes::default();
        }
        if self.held { Lanes::default() } else { self.lanes }
    }

    fn select(&mut self, t: Ps) {
        self.selected = true;
        self.bits = 0;
        self.c = 0;
        self.acc = 0;
        self.out_c = 0;
        self.lanes = Lanes::default();
        self.slave.select(t);
        self.set_phase(self.slave.initial());
    }

    fn set_phase(&mut self, p: SlavePhase) {
        self.phase = p;
        self.c = 0;
        self.acc = 0;
        self.out_c = 0;
        if let SlavePhase::Dummy(n) = p {
            self.dummy_left = n;
        }
        if !matches!(p, SlavePhase::Out(_)) {
            self.lanes = Lanes::default();
        }
    }

    fn sample(&mut self, t: Ps, pins: &Pins) {
        self.bits += match self.phase {
            SlavePhase::In(w) => u64::from(w.lanes()),
            _ => 1,
        };
        match self.phase {
            SlavePhase::In(w) => {
                let v = match w {
                    Width::Single => pins.io & 1,
                    Width::Dual => pins.io & 3,
                    Width::Quad => pins.io & 15,
                };
                self.acc = unchunk(self.acc, v, w, self.c, self.cfg.lsb_first);
                self.c += 1;
                if self.c == w.clocks_per_byte() {
                    let b = self.acc;
                    let next = self.slave.byte_in(t, b);
                    self.set_phase(next);
                }
            }
            SlavePhase::Dummy(_) => {
                self.dummy_left = self.dummy_left.saturating_sub(1);
                if self.dummy_left == 0 {
                    let next = self.slave.dummy_done(t);
                    self.set_phase(next);
                }
            }
            SlavePhase::Out(_) => {}
        }
    }

    fn shift(&mut self, t: Ps) {
        if let SlavePhase::Out(w) = self.phase {
            if self.out_c == 0 {
                self.out_byte = self.slave.byte_out(t);
            }
            let v = chunk(self.out_byte, w, self.out_c, self.cfg.lsb_first);
            let l = match w {
                Width::Single => Lanes { val: (v & 1) << 1, oe: 0b0010 },
                Width::Dual => Lanes { val: v & 3, oe: 0b0011 },
                Width::Quad => Lanes { val: v & 15, oe: 0b1111 },
            };
            if self.cfg.tco == 0 {
                self.lanes = l;
            } else {
                self.pending = Some((t + self.cfg.tco, l));
            }
            self.out_c += 1;
            if self.out_c == w.clocks_per_byte() {
                self.out_c = 0;
            }
        }
    }
}
