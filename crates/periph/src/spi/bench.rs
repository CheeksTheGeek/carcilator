// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A small event-driven bench for one SPI controller, one target and a checker: the lanes are resolved (`resolve`) and every device
//! is evaluated to a fixed point at each event time.

use super::checker::Checker;
use super::controller::Controller;
use super::target::{Slave, Target};
use super::{Lanes, Pins, resolve};
use crate::Ps;

pub struct Rig<S: Slave> {
    pub ctrl: Controller,
    pub tgt: Target<S>,
    pub chk: Checker,
    pub t: Ps,
    pub pins: Pins,
    /// Evaluate only at multiples of this many ps (0 = exact).
    pub quantum: Ps,
    c_lanes: Lanes,
    t_lanes: Lanes,
}

impl<S: Slave> Rig<S> {
    pub fn new(ctrl: Controller, tgt: Target<S>, chk: Checker) -> Rig<S> {
        let pins = Pins { sclk: ctrl.cfg.mode.cpol, cs_n: true, io: 0 };
        Rig { ctrl, tgt, chk, t: 0, pins, quantum: 0, c_lanes: Lanes::default(), t_lanes: Lanes::default() }
    }

    fn settle(&mut self) {
        for _ in 0..64 {
            let (sclk, cs_n, cl) = self.ctrl.eval(self.t, &self.pins);
            let tl = self.tgt.eval(self.t, &self.pins);
            let np = Pins { sclk, cs_n, io: resolve(cl, tl) };
            self.chk.eval(self.t, &np, cl.oe, tl.oe);
            if np == self.pins && cl == self.c_lanes && tl == self.t_lanes {
                return;
            }
            self.pins = np;
            self.c_lanes = cl;
            self.t_lanes = tl;
        }
        panic!("spi bench: the pins do not settle at t={}", self.t);
    }

    /// Run until `t_end` or until the controller is idle with nothing queued.
    pub fn run(&mut self, t_end: Ps) {
        self.settle();
        loop {
            if self.ctrl.idle() {
                return;
            }
            let w = match (self.ctrl.wake(), self.tgt.wake()) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => return,
            };
            let mut n = w.max(self.t + 1);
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

    /// Advance idle time (a flash busy period, say) by `d`.
    pub fn advance(&mut self, d: Ps) {
        self.t += d;
        self.settle();
    }
}
