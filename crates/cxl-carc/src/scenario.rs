// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host-side scenario programs of the Carcilator runs. Program 0: bring the link up (training, SDS, ARB/MUX Active) and hold it for a while.

use cxl::port::*;
use periph::Ps;

pub struct Scenario {
    pub prog: u32,
    pub seed: u64,
    active_since: Option<Ps>,
    started: Option<Ps>,
    done: bool,
    ok: bool,
}

impl Scenario {
    pub fn new(prog: u32, seed: u64) -> Scenario {
        Scenario { prog, seed, active_since: None, started: None, done: false, ok: false }
    }

    pub fn finished(&self) -> bool {
        self.done
    }

    pub fn ok(&self) -> bool {
        self.ok
    }

    pub fn status(&self, h: &HostSide) -> String {
        format!("state {:?} vLSM {:?}", h.port.st, h.port.am.v)
    }

    pub fn counters(&self, h: &HostSide) -> String {
        format!("flits_dn={} flits_up={} almps_dn={} almps_up={}", h.mon.flits[0], h.mon.flits[1], h.mon.almps[0], h.mon.almps[1])
    }

    pub fn step(&mut self, h: &mut HostSide, now: Ps) {
        if self.started.is_none() {
            self.started = Some(now);
        }
        match self.prog {
            _ => {
                let active = h.port.st == St::Data && h.port.am.v == [cxl::armux::Vlsm::Active; 2];
                if active && self.active_since.is_none() {
                    self.active_since = Some(now);
                }
                if self.active_since.is_some_and(|t| now >= t + 2_000_000) {
                    self.done = true;
                    self.ok = true;
                }
            }
        }
    }
}
