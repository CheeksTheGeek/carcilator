// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Avalon interrupts (Avalon chapter 4): an interrupt sender asserts `irq` and holds it until it is acknowledged on its associated
//! Avalon-MM agent; the receiver sees one bit per sender. The checker needs the acknowledge events (the accepted clearing accesses).

use std::fmt;

use amba::types::Rng;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    IrqDropped,
    XIrq,
}

const TABLE: &[(Rule, &str, &str)] = &[(Rule::IrqDropped, "IRQ-1", "AV 4.1 (irq must be asserted until acknowledged on the associated agent)"), (Rule::XIrq, "IRQ-2", "AV 4.1 (derived)")];

impl Rule {
    pub fn all() -> impl Iterator<Item = Rule> {
        TABLE.iter().map(|t| t.0)
    }
    pub fn id(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.1).unwrap_or("?")
    }
    pub fn cite(self) -> &'static str {
        TABLE.iter().find(|t| t.0 == self).map(|t| t.2).unwrap_or("?")
    }
}

#[derive(Clone, Debug)]
pub struct Violation {
    pub cycle: u64,
    pub rule: Rule,
    pub msg: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AVIRQ {} {:?} ({}) at cycle {}: {}", self.rule.id(), self.rule, self.rule.cite(), self.cycle, self.msg)
    }
}

/// Checker for an `n`-bit interrupt vector.
pub struct Checker {
    pub violations: Vec<Violation>,
    n: u32,
    cycle: u64,
    prev: u64,
    /// acknowledge seen since the bit rose
    acked: u64,
    pub raised: u64,
    pub cleared: u64,
}

impl Checker {
    pub fn new(n: u32) -> Self {
        Checker { violations: Vec::new(), n, cycle: 0, prev: 0, acked: 0, raised: 0, cleared: 0 }
    }

    pub fn fired(&self, r: Rule) -> bool {
        self.violations.iter().any(|v| v.rule == r)
    }

    #[cfg_attr(feature = "mutation", track_caller)]
    fn v(&mut self, rule: Rule, msg: String) {
        #[cfg(feature = "mutation")]
        if busmut::off(file!(), &rule, std::panic::Location::caller()) {
            return;
        }
        self.violations.push(Violation { cycle: self.cycle, rule, msg });
    }

    /// `irq` as sampled, `ack` = bits acknowledged by an access accepted at this edge, `x` = `irq` has X/Z bits.
    pub fn sample(&mut self, reset_n: bool, irq: u64, ack: u64, x: bool) {
        self.cycle += 1;
        let mask = if self.n >= 64 { u64::MAX } else { (1u64 << self.n) - 1 };
        if !reset_n {
            self.prev = 0;
            self.acked = 0;
            return;
        }
        if x {
            self.v(Rule::XIrq, "irq is X/Z".into());
        }
        let (irq, ack) = (irq & mask, ack & mask);
        let fell = self.prev & !irq;
        let rose = irq & !self.prev;
        self.raised += u64::from(rose.count_ones());
        if fell & !self.acked != 0 {
            self.v(Rule::IrqDropped, format!("irq bits {:#x} deasserted without an acknowledge", fell & !self.acked));
        }
        self.cleared += u64::from(fell.count_ones());
        self.acked = (self.acked | ack) & irq;
        self.prev = irq;
    }
}

/// An interrupt sender: raises bits at random, holds them until acknowledged (`ack` mask given to `clock`).
pub struct Sender {
    pub irq: u64,
    n: u32,
    rng: Rng,
    pct: u32,
    pub events: u64,
}

impl Sender {
    pub fn new(n: u32, seed: u64, event_pct: u32) -> Self {
        Sender { irq: 0, n, rng: Rng::new(seed), pct: event_pct, events: 0 }
    }

    pub fn clock(&mut self, reset_n: bool, ack: u64) {
        if !reset_n {
            self.irq = 0;
            return;
        }
        self.irq &= !ack;
        for b in 0..self.n.min(64) {
            if self.irq >> b & 1 == 0 && self.rng.pct(self.pct) {
                self.irq |= 1 << b;
                self.events += 1;
            }
        }
    }
}

/// An interrupt receiver: services each asserted bit after a random delay by acknowledging it (priority: lowest bit first).
pub struct Receiver {
    rng: Rng,
    delay: Vec<u32>,
    pub serviced: u64,
}

impl Receiver {
    pub fn new(n: u32, seed: u64) -> Self {
        Receiver { rng: Rng::new(seed), delay: vec![0; n.min(64) as usize], serviced: 0 }
    }

    /// Returns the bits acknowledged at this edge (at most one).
    pub fn clock(&mut self, reset_n: bool, irq: u64) -> u64 {
        if !reset_n {
            self.delay.iter_mut().for_each(|d| *d = 0);
            return 0;
        }
        for b in 0..self.delay.len() {
            if irq >> b & 1 == 0 {
                self.delay[b] = 0;
            } else if self.delay[b] == 0 {
                self.delay[b] = 1 + self.rng.below(6) as u32;
            }
        }
        for b in 0..self.delay.len() {
            if irq >> b & 1 != 0 && self.delay[b] > 0 && self.delay[b] != u32::MAX {
                self.delay[b] -= 1;
                if self.delay[b] == 0 {
                    self.delay[b] = u32::MAX; // waiting for the sender to drop the bit
                    self.serviced += 1;
                    return 1 << b;
                }
            }
        }
        0
    }
}
