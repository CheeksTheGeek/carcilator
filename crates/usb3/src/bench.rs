// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host controller + device joined by the line (protocol-level bench), both directions recorded for the checker.

use crate::mac::*;
use crate::proto::{Device, Host};
use crate::sim::Tap;

pub struct Bench {
    pub host: Host,
    pub dev: Device,
    pub down: Tap,
    pub up: Tap,
    h2d: Item,
    d2h: Item,
    pub t: u64,
}

impl Bench {
    pub fn new(host_cfg: Timing, dev_cfg: Timing) -> Bench {
        Bench { host: Host::new(host_cfg), dev: Device::new(dev_cfg), down: Tap::default(), up: Tap::default(), h2d: Item::Idle, d2h: Item::Idle, t: 0 }
    }

    pub fn tick(&mut self) {
        self.t += 1;
        let (dterm, hterm) = (self.dev.mac.term_on, self.host.mac.term_on);
        let to_dev = self.host.tick(self.d2h, dterm);
        let to_host = self.dev.tick(self.h2d, hterm);
        self.h2d = to_dev;
        self.d2h = to_host;
        if to_dev != Item::Idle {
            self.down.items.push((self.t, to_dev));
        }
        if to_host != Item::Idle {
            self.up.items.push((self.t, to_host));
        }
    }

    /// Run until the host program is done (or `max` ticks).
    pub fn run_to_done(&mut self, max: u64) -> bool {
        for _ in 0..max {
            if self.host.stats.done {
                return true;
            }
            self.tick();
        }
        self.host.stats.done
    }
}
