// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A small event-driven bench: devices on a wired-AND SDA / SCL bus, evaluated to a fixed point at every event time.

use super::checker::Checker;
use super::controller::{Bus, Controller, Drive};
use super::target::{Behavior, Target};
use crate::Ps;
use std::any::Any;

/// A device on the bus.
pub trait Dev: Any {
    fn eval(&mut self, t: Ps, bus: Bus) -> Drive;
    fn wake(&self) -> Option<Ps>;
    fn as_any(&mut self) -> &mut dyn Any;
}

impl Dev for Controller {
    fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        Controller::eval(self, t, bus)
    }
    fn wake(&self) -> Option<Ps> {
        Controller::wake(self)
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

impl<B: Behavior + 'static> Dev for Target<B> {
    fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        Target::eval(self, t, bus)
    }
    fn wake(&self) -> Option<Ps> {
        Target::wake(self)
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

impl Dev for Checker {
    fn eval(&mut self, t: Ps, bus: Bus) -> Drive {
        Checker::eval(self, t, bus.scl, bus.sda);
        Drive::default()
    }
    fn wake(&self) -> Option<Ps> {
        None
    }
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }
}

pub struct Bench {
    pub devs: Vec<Box<dyn Dev>>,
    pub t: Ps,
    pub bus: Bus,
    /// Evaluate only at multiples of this many ps (models the sampling granularity of a wake clock); 0 = exact.
    pub quantum: Ps,
    /// Every bus change as (t, scl, sda).
    pub trace: Vec<(Ps, bool, bool)>,
}

impl Bench {
    pub fn new() -> Bench {
        Bench { devs: Vec::new(), t: 0, bus: Bus::default(), quantum: 0, trace: Vec::new() }
    }

    pub fn add<D: Dev>(&mut self, d: D) -> usize {
        self.devs.push(Box::new(d));
        self.devs.len() - 1
    }

    pub fn get<D: Dev>(&mut self, i: usize) -> &mut D {
        self.devs[i].as_any().downcast_mut::<D>().expect("device type")
    }

    /// Evaluate every device at the current time until the bus is stable.
    fn settle(&mut self) {
        for _ in 0..256 {
            let mut scl_lo = false;
            let mut sda_lo = false;
            for d in &mut self.devs {
                let dr = d.eval(self.t, self.bus);
                scl_lo |= dr.scl_lo;
                sda_lo |= dr.sda_lo;
            }
            let nb = Bus { scl: !scl_lo, sda: !sda_lo };
            if nb == self.bus {
                return;
            }
            self.bus = nb;
            self.trace.push((self.t, nb.scl, nb.sda));
        }
        panic!("i2c bench: the bus does not settle at t={}", self.t);
    }

    /// Run until `t_end`, stopping early when `stop` returns true (checked after each event time).
    pub fn run(&mut self, t_end: Ps, mut stop: impl FnMut(&mut Bench) -> bool) {
        self.settle();
        loop {
            if stop(self) {
                return;
            }
            let next = self.devs.iter().filter_map(|d| d.wake()).map(|w| w.max(self.t + 1)).min();
            let Some(mut n) = next else {
                self.t = t_end;
                return;
            };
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

impl Default for Bench {
    fn default() -> Bench {
        Bench::new()
    }
}
