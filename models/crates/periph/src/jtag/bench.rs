// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A small event-driven bench: the scan driver, a chain of TAPs (device 0 next to TDI) and a checker on the chain's pins.

use super::checker::Checker;
use super::driver::Driver;
use super::tap::Tap;
use super::{Pins, Tdo};
use crate::Ps;

pub struct Rig {
    pub drv: Driver,
    pub taps: Vec<Tap>,
    pub chk: Checker,
    pub t: Ps,
    /// Evaluate only at multiples of this many ps (0 = exact).
    pub quantum: Ps,
    pub tdo: Tdo,
    pub pins: Pins,
    /// Optional observer of the settled pins (additive hook): called at every settle step with the time, the driver's pins and the
    /// chain's TDO / enable. Used by protocol monitors layered on JTAG (e.g. the RISC-V debug transport checker).
    pub on_pins: Option<PinObserver>,
}

/// See [`Rig::on_pins`].
pub type PinObserver = Box<dyn FnMut(Ps, Pins, Tdo) + Send>;

impl Rig {
    pub fn new(drv: Driver, taps: Vec<Tap>, chk: Checker) -> Rig {
        Rig { drv, taps, chk, t: 0, quantum: 0, tdo: Tdo::default(), pins: Pins::default(), on_pins: None }
    }

    fn settle(&mut self) {
        for _ in 0..16 {
            let pins = self.drv.eval(self.t, self.tdo.tdo);
            let mut tdi = pins.tdi;
            let mut last = Tdo::default();
            for tap in &mut self.taps {
                last = tap.eval(self.t, Pins { tdi, ..pins });
                tdi = last.tdo;
            }
            self.chk.eval(self.t, pins.tck, pins.tms, pins.tdi, last.tdo, last.oe);
            if let Some(o) = self.on_pins.as_mut() {
                o(self.t, pins, last);
            }
            if last == self.tdo && pins == self.pins {
                return;
            }
            self.tdo = last;
            self.pins = pins;
        }
        panic!("jtag bench: the pins do not settle at t={}", self.t);
    }

    /// Run until the driver has nothing queued, or `t_end`.
    pub fn run(&mut self, t_end: Ps) {
        self.settle();
        loop {
            if self.drv.idle() && self.taps.iter().all(|t| t.wake().is_none()) {
                return;
            }
            let next = std::iter::once(self.drv.wake()).chain(self.taps.iter().map(Tap::wake)).flatten().map(|w| w.max(self.t + 1)).min();
            let Some(mut n) = next else { return };
            if self.quantum > 0 {
                n = n.div_ceil(self.quantum) * self.quantum;
            }
            if n > t_end {
                self.t = t_end;
                return;
            }
            self.t = n;
            self.settle();
        }
    }
}
