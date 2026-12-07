// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Two modules over the channel (one tick of wire delay, board lane wiring straight or reversed, failed lanes, defects of the channel): the testbench of the unit tests and the
//! harness of the model-only runs.

use crate::d2d::Adapter;
use crate::phy::{Phy, PhyCfg};
use crate::pindef::PinDefects;
use crate::pins::{Dir, Geometry, Level, Lv};

/// What the channel does to the pins of one direction.
#[derive(Clone, Debug, Default)]
pub struct Channel {
    /// Board wiring reversed: TD_P[p] arrives on RD_P[n-1-p] (4.2; redundant lanes reversed too).
    pub reversed: bool,
    /// Physical lanes (of the transmitter) that are stuck at a level (open / short): lane, level.
    pub stuck: Vec<(usize, Level)>,
    /// Lanes that become stuck once `late_on` is set (a lane that works at the MBINIT test and fails in MBTRAIN: the width degrade of MBTRAIN.REPAIR).
    pub stuck_late: Vec<(usize, Level)>,
    pub late_on: bool,
    /// Lanes that become stuck once `retest_on` is set (a lane that works at the first MBINIT.REPAIRMB test and fails in the test repeated after the repair, 4.5.3.3.6 step 6).
    pub stuck_retest: Vec<(usize, Level)>,
    pub retest_on: bool,
    /// The lanes of `stuck` heal once `heal_on` is set (a defect that is gone after the first TRAINERROR).
    pub heal_on: bool,
    /// `heal_on` is set at the first TRAINERROR (the harness does it).
    pub heal_arm: bool,
    /// Bit errors of the channel: (tick, physical transmitter lane) whose data bit is inverted once.
    pub flips: Vec<(u64, usize)>,
    /// Defects of the clock, track and Valid pins (Advanced Package repair, 4.5.3.3.3 / 4.5.3.3.4).
    pub pins: PinDefects,
}

/// Move the pins of `tx` over the channel to the receiver's pins.
pub fn wire(g: Geometry, tx: &Dir, ch: &Channel) -> Dir {
    let mut o = *tx;
    if ch.reversed {
        let mut d = Lv::default();
        for p in 0..g.lanes() {
            let q = if p < g.n { g.n - 1 - p } else { g.n + (g.r - 1 - (p - g.n)) };
            d.set(q, tx.data.bit(p));
        }
        o.data = d;
    }
    let late: &[(usize, Level)] = if ch.late_on { &ch.stuck_late } else { &[] };
    let retest: &[(usize, Level)] = if ch.retest_on { &ch.stuck_retest } else { &[] };
    let hard: &[(usize, Level)] = if ch.heal_on { &[] } else { &ch.stuck };
    for &(p, l) in hard.iter().chain(late).chain(retest) {
        let q = if ch.reversed && p < g.n { g.n - 1 - p } else { p };
        o.data.set(q, l);
    }
    ch.pins.apply(&mut o);
    o
}

/// Two modules and the channel between them (A drives `a_to_b`, B drives `b_to_a`).
pub struct Link {
    pub g: Geometry,
    pub a: Phy,
    pub b: Phy,
    pub a_to_b: Channel,
    pub b_to_a: Channel,
    pub ta: Dir,
    pub tb: Dir,
    pub t: u64,
    /// The Die-to-Die Adapters (flit data path) of the two modules, when the run has them.
    pub ada: Option<Adapter>,
    pub adb: Option<Adapter>,
    /// Both directions of every tick, when recording (tests of the checker use them).
    pub rec: Option<Vec<(Dir, Dir)>>,
}

impl Link {
    pub fn new(ca: PhyCfg, cb: PhyCfg, reversed: bool) -> Link {
        let g = ca.g;
        let ch = Channel { reversed, ..Channel::default() };
        Link { g, ta: Dir::reset(g), tb: Dir::reset(g), a: Phy::new(ca), b: Phy::new(cb), a_to_b: ch.clone(), b_to_a: ch, t: 0, ada: None, adb: None, rec: None }
    }

    pub fn record(&mut self) {
        self.rec = Some(Vec::new());
    }

    pub fn step(&mut self) {
        let mut rb = wire(self.g, &self.ta, &self.a_to_b);
        let mut ra = wire(self.g, &self.tb, &self.b_to_a);
        for &(ft, lane) in &self.a_to_b.flips {
            if ft == self.t {
                rb.data.v ^= 1 << lane;
            }
        }
        for &(ft, lane) in &self.b_to_a.flips {
            if ft == self.t {
                ra.data.v ^= 1 << lane;
            }
        }
        self.a.stall_auto = self.ada.is_none();
        self.b.stall_auto = self.adb.is_none();
        self.ta = self.a.step(&ra);
        self.tb = self.b.step(&rb);
        self.t += 1;
        if let Some(ad) = self.ada.as_mut() {
            ad.msgs(&mut self.a);
            ad.data(&mut self.a);
        }
        if let Some(ad) = self.adb.as_mut() {
            ad.msgs(&mut self.b);
            ad.data(&mut self.b);
        }
        if let Some(r) = self.rec.as_mut() {
            r.push((self.ta, self.tb));
        }
    }

    pub fn run_until(&mut self, max: u64, mut f: impl FnMut(&Link) -> bool) -> bool {
        for _ in 0..max {
            if f(self) {
                return true;
            }
            self.step();
        }
        f(self)
    }
}
