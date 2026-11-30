// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! [`RigJtag`]: the Jam hardware interface over the pin-level `periph::jtag::Rig` (driver + TAPs + pin checker).

use crate::JamJtag;
use periph::jtag::Rig;

pub struct RigJtag {
    pub rig: Rig,
    scans_seen: usize,
    /// Microseconds of delay requested so far.
    pub delayed_us: u64,
}

impl RigJtag {
    pub fn new(rig: Rig) -> RigJtag {
        RigJtag { rig, scans_seen: 0, delayed_us: 0 }
    }
}

impl JamJtag for RigJtag {
    fn clocks(&mut self, seq: &[(bool, bool)]) -> Vec<bool> {
        self.rig.drv.clocks(seq);
        self.rig.run(u64::MAX);
        let n = self.rig.drv.scans.len();
        let bits = if n > self.scans_seen { self.rig.drv.scans[n - 1].bits.clone() } else { Vec::new() };
        self.scans_seen = n;
        bits
    }

    fn delay_us(&mut self, us: u64) {
        self.delayed_us += us;
        // simulated time advances with the request
        self.rig.t += us * 1_000_000;
    }
}
