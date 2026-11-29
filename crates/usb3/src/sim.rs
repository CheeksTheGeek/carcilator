// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Model-to-model harness: two MACs joined by a line with one tick of latency; both directions are recorded for the checker.

use crate::mac::*;

/// Both directions of the line, as seen by the checker: `(tick, item)` for every non-idle tick, plus the end time.
#[derive(Default, Clone)]
pub struct Tap {
    pub items: Vec<(u64, Item)>,
}

pub struct Link {
    pub host: Mac,
    pub dev: Mac,
    pub down: Tap,
    pub up: Tap,
    pub record: bool,
    h2d: Item,
    d2h: Item,
    pub t: u64,
}

impl Link {
    pub fn new(host_cfg: Timing, dev_cfg: Timing) -> Link {
        Link { host: Mac::new(Role::Down, host_cfg), dev: Mac::new(Role::Up, dev_cfg), down: Tap::default(), up: Tap::default(), record: true, h2d: Item::Idle, d2h: Item::Idle, t: 0 }
    }

    /// A configuration with the long timers shortened so that unit tests finish quickly (the checker still uses the specification values).
    pub fn fast_timing() -> Timing {
        Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
    }

    pub fn tick(&mut self) {
        self.t += 1;
        let (dterm, hterm) = (self.dev.term_on, self.host.term_on);
        let to_dev = self.host.tick(self.d2h, dterm);
        let to_host = self.dev.tick(self.h2d, hterm);
        self.h2d = to_dev;
        self.d2h = to_host;
        if self.record {
            if to_dev != Item::Idle {
                self.down.items.push((self.t, to_dev));
            }
            if to_host != Item::Idle {
                self.up.items.push((self.t, to_host));
            }
        }
    }

    pub fn run(&mut self, n: u64) {
        for _ in 0..n {
            self.tick();
        }
    }

    /// Run until `f` is true or `max` ticks passed; returns whether it became true.
    pub fn run_until(&mut self, max: u64, mut f: impl FnMut(&Link) -> bool) -> bool {
        for _ in 0..max {
            if f(self) {
                return true;
            }
            self.tick();
        }
        f(self)
    }
}
