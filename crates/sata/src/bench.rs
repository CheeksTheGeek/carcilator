// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Dword level bench: a host and a device model joined by two delay lines (one Dword time per step).

use crate::code::{Dword, Prim};
use crate::device::{DevCfg, Device};
use crate::fis::Dir;
use crate::host::Host;
use crate::checker::{CheckCfg, Checker};
use crate::link::{LinkCfg, L};
use crate::oob::Speed;
use crate::phy::Tx;
use std::collections::VecDeque;

/// A host and a device on a wire of `lat` Dwords each way.
pub struct LinkBench {
    pub host: Host,
    pub dev: Device,
    h2d: VecDeque<Dword>,
    d2h: VecDeque<Dword>,
    pub n: u64,
    /// Every Dword that crossed the wire: `(slot, direction, Dword)`.
    pub tap: Vec<(u64, Dir, Dword)>,
    pub record: bool,
}

impl LinkBench {
    pub fn new(host: LinkCfg, dev: DevCfg, lat: usize) -> LinkBench {
        let idle = Prim::Sync.dword();
        LinkBench { host: Host::new(host), dev: Device::new(dev), h2d: vec![idle; lat].into(), d2h: vec![idle; lat].into(), n: 0, tap: vec![], record: false }
    }

    /// One Dword slot.
    pub fn step(&mut self) {
        let sync = Prim::Sync.dword();
        let rx_h = self.d2h.pop_front().unwrap_or(sync);
        let rx_d = self.h2d.pop_front().unwrap_or(sync);
        let th = self.host.step(rx_h, true);
        let td = self.dev.step(rx_d, true);
        if self.record {
            self.tap.push((self.n, Dir::H2D, th));
            self.tap.push((self.n, Dir::D2H, td));
        }
        self.h2d.push_back(th);
        self.d2h.push_back(td);
        self.n += 1;
    }

    /// Step until the host is idle or `max` slots have passed; true when it went idle.
    pub fn run_idle(&mut self, max: u64) -> bool {
        let end = self.n + max;
        while self.n < end {
            self.step();
            if self.host.idle() && self.host.link.st == L::Idle && self.dev.link.st == L::Idle && self.n > 64 && self.host.sig_seen() {
                return true;
            }
        }
        false
    }

    /// Replay the recorded Dwords through a checker at `speed` (one Dword time per slot).
    pub fn replay(&self, cfg: CheckCfg, speed: Speed) -> Checker {
        let mut c = Checker::new(cfg);
        let dw = speed.dword_ps();
        c.tx(Dir::H2D, 0, Tx::Link(speed));
        c.tx(Dir::D2H, 0, Tx::Link(speed));
        for (n, dir, w) in &self.tap {
            c.dword(*dir, (n + 1) * dw, *w);
        }
        c.finish((self.n + 2) * dw);
        c
    }
}
