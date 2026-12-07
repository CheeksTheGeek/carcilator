// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host controller + device joined by the line (protocol-level bench), both directions recorded for the checker.

use crate::mac::*;
use crate::proto::{Device, Host};
use crate::sim::{Tap, Wire};

pub struct Bench {
    pub host: Host,
    pub dev: Device,
    pub down: Tap,
    pub up: Tap,
    h2d: Wire,
    d2h: Wire,
    /// Gen 1 lane polarity: the pair of lane `l` at the receiver of port `p` (0 host, 1 device) is swapped on the board (`pol::PolShim`; the port corrects it with `Mac::rx_pol`).
    pub swapped: [[bool; 2]; 2],
    shim: [crate::pol::PolShim; 2],
    /// Time of the latest step (ps).
    pub t: u64,
    next: [u64; 2],
}

impl Bench {
    pub fn new(host_cfg: Timing, dev_cfg: Timing) -> Bench {
        let next = [host_cfg.tick_ps, dev_cfg.tick_ps];
        Bench { host: Host::new(host_cfg), dev: Device::new(dev_cfg), down: Tap::default(), up: Tap::default(), h2d: Wire::default(), d2h: Wire::default(), swapped: [[false; 2]; 2], shim: Default::default(), t: 0, next }
    }

    /// Advance to the next tick instant of either port (both when they coincide); each port samples the wire at its own instant.
    pub fn tick(&mut self) {
        let t = self.next[0].min(self.next[1]);
        self.t = t;
        let (dterm, hterm) = (self.dev.mac.term_on, self.host.mac.term_on);
        let hin = if self.next[0] == t { Some(self.d2h.sample(t)) } else { None };
        let din = if self.next[1] == t { Some(self.h2d.sample(t)) } else { None };
        let hin = hin.map(|rx| self.shim[0].pass(rx, self.swapped[0], self.host.mac.rx_pol, self.host.mac.cfg.gen2));
        let din = din.map(|rx| self.shim[1].pass(rx, self.swapped[1], self.dev.mac.rx_pol, self.dev.mac.cfg.gen2));
        if let Some(rx) = hin {
            let to_dev = self.host.tick(rx, dterm);
            let hp = self.host.mac.cfg.tick_ps;
            self.h2d.put(to_dev, t, hp);
            self.next[0] = t + self.host.mac.cfg.tick_ps;
            if to_dev != Item::Idle {
                self.down.push(t, to_dev, hp);
            }
        }
        if let Some(rx) = din {
            let to_host = self.dev.tick(rx, hterm);
            let dp = self.dev.mac.cfg.tick_ps;
            self.d2h.put(to_host, t, dp);
            self.next[1] = t + self.dev.mac.cfg.tick_ps;
            if to_host != Item::Idle {
                self.up.push(t, to_host, dp);
            }
        }
    }

    /// Run until the host program is done (or `max` host tick periods).
    pub fn run_to_done(&mut self, max: u64) -> bool {
        let end = self.t + max * self.host.mac.cfg.tick_ps;
        while self.next[0].min(self.next[1]) <= end {
            if self.host.stats.done {
                return true;
            }
            self.tick();
        }
        self.host.stats.done
    }
}
