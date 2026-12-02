// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A small event-driven bench for one host, one card and a checker on a shared bus: the lines are resolved (`resolve`) and every device
//! is evaluated to a fixed point at each event time.

use super::card::Card;
use super::checker::Checker;
use super::host::Host;
use super::{Bus, Drive, resolve};
use crate::{Ps, Violation};

pub struct Rig {
    pub host: Host,
    pub card: Card,
    pub chk: Checker,
    pub t: Ps,
    pub bus: Bus,
    pub violations: Vec<Violation<super::Rule>>,
    /// Evaluate only at multiples of this many ps (0 = exact).
    pub quantum: Ps,
    /// When `Some`, DAT3..DAT0 at every rising edge of the clock are appended (tests that look at the spacing of data blocks).
    pub dat_trace: Option<Vec<u8>>,
    h_drive: Drive,
    c_drive: Drive,
}

impl Rig {
    pub fn new(host: Host, card: Card, chk: Checker) -> Rig {
        Rig { host, card, chk, t: 0, bus: Bus::default(), violations: Vec::new(), quantum: 0, dat_trace: None, h_drive: Drive::default(), c_drive: Drive::default() }
    }

    fn settle(&mut self) {
        for _ in 0..64 {
            let (clk, hd) = self.host.eval(self.t, &self.bus);
            let mut b = self.bus;
            b.clk = clk;
            let cd = self.card.eval(self.t, &b);
            let (cmd, dat) = resolve(&hd, &cd);
            let nb = Bus { clk, cmd, dat };
            if nb.clk && !self.bus.clk && let Some(tr) = &mut self.dat_trace {
                tr.push(nb.dat);
            }
            self.chk.eval(self.t, &nb, &hd, &cd);
            self.violations.extend(self.chk.take_violations());
            if nb == self.bus && hd == self.h_drive && cd == self.c_drive {
                return;
            }
            self.bus = nb;
            self.h_drive = hd;
            self.c_drive = cd;
        }
        panic!("sd bench: the pins do not settle at t={}", self.t);
    }

    /// Run until `t_end` or until the host has finished its script.
    pub fn run(&mut self, t_end: Ps) {
        self.settle();
        while self.t < t_end {
            if self.host.finished && self.host.wake().is_none() {
                return;
            }
            let w = [self.host.wake(), self.card.wake()].into_iter().flatten().min();
            let Some(w) = w else { return };
            let mut n = w.max(self.t + 1);
            if self.quantum > 0 {
                n = n.div_ceil(self.quantum) * self.quantum;
            }
            self.t = n;
            self.settle();
        }
    }

    /// Run the script to its end and a little more, and report whether it ended.
    pub fn run_to_end(&mut self, t_end: Ps) -> bool {
        self.run(t_end);
        if self.host.finished {
            let extra = self.t + 2_000_000;
            // let the card's last busy period and the checker's trailing-clock rules play out
            while self.t < extra {
                let w = [self.host.wake(), self.card.wake()].into_iter().flatten().min();
                let Some(w) = w else { break };
                self.t = w.max(self.t + 1);
                self.settle();
            }
        }
        self.host.finished
    }
}
