// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Back-to-back benches: `PhyPair` (the two Phy state machines and the OOB detectors on a wire, polled at a fixed step) and, in `link`, the
//! Dword-level benches built on it.

use crate::oob::*;
use crate::phy::*;
use crate::Ps;

/// One end of the wire: the Phy, its OOB detectors and what it sees of the other end.
pub struct End<P> {
    pub phy: P,
    pub det_reset: Detector,
    pub det_wake: Detector,
    pub out: PhyOut,
    pub inp: PhyIn,
    /// When `out.tx` last changed to a Link / Align stream (for the primitive counts).
    since: Ps,
    prev_burst: bool,
    pub max: Speed,
}

/// A host and a device Phy on one cable, polled every `step` ps.
pub struct PhyPair {
    pub now: Ps,
    pub step: Ps,
    pub host: End<HostPhy>,
    pub dev: End<DevPhy>,
    /// Every OOB burst on each direction (host to device, device to host) as `(start, end)`.
    pub h2d_bursts: Vec<(Ps, Ps)>,
    pub d2h_bursts: Vec<(Ps, Ps)>,
    /// The first time each Phy reached PHYRDY.
    pub host_ready: Option<Ps>,
    pub dev_ready: Option<Ps>,
    open_h: Option<Ps>,
    open_d: Option<Ps>,
    /// Hold the host reset (explicit reset request) until this time.
    pub host_reset_until: Ps,
    /// Hold the device power-on reset until this time.
    pub dev_reset_until: Ps,
}

impl<P> End<P> {
    fn new(phy: P, out: PhyOut, max: Speed) -> End<P> {
        End {
            phy,
            det_reset: Detector::new(Oob::ResetInit, false),
            det_wake: Detector::new(Oob::ComWake, false),
            out,
            inp: PhyIn::default(),
            since: 0,
            prev_burst: false,
            max,
        }
    }
}

fn feed(e_det_reset: &mut Detector, e_det_wake: &mut Detector, prev: &mut bool, burst: bool, now: Ps) {
    if burst && !*prev {
        e_det_reset.rise(now);
        e_det_wake.rise(now);
    } else if !burst && *prev {
        e_det_reset.fall(now);
        e_det_wake.fall(now);
    }
    if !burst {
        e_det_reset.idle(now);
        e_det_wake.idle(now);
    }
    *prev = burst;
}

impl PhyPair {
    pub fn new(host: PhyCfg, dev: PhyCfg, step: Ps) -> PhyPair {
        let idle = PhyOut { tx: Tx::Idle, phyrdy: false, speed: Speed::G1 };
        PhyPair {
            now: 0,
            step,
            host: End::new(HostPhy::new(host), idle, host.max),
            dev: End::new(DevPhy::new(dev), idle, dev.max),
            h2d_bursts: vec![],
            d2h_bursts: vec![],
            host_ready: None,
            dev_ready: None,
            open_h: None,
            open_d: None,
            host_reset_until: 0,
            dev_reset_until: 0,
        }
    }

    /// Advance one step: both ends see what the other transmitted in the previous step.
    pub fn tick(&mut self) {
        let now = self.now;
        let (hb, db) = (self.host.out.tx == Tx::Burst, self.dev.out.tx == Tx::Burst);
        feed(&mut self.dev.det_reset, &mut self.dev.det_wake, &mut self.dev.prev_burst, hb, now);
        feed(&mut self.host.det_reset, &mut self.host.det_wake, &mut self.host.prev_burst, db, now);
        for (b, open, v) in [(hb, &mut self.open_h, &mut self.h2d_bursts), (db, &mut self.open_d, &mut self.d2h_bursts)] {
            match (b, *open) {
                (true, None) => *open = Some(now),
                (false, Some(s)) => {
                    v.push((s, now));
                    *open = None;
                }
                _ => {}
            }
        }
        let (h, d) = (self.host.out, self.dev.out);
        let align = |tx: Tx, max: Speed| match tx {
            Tx::Align(s) if s <= max => Some(s),
            _ => None,
        };
        let prims = |tx: Tx, since: Ps, max: Speed| match tx {
            Tx::Link(s) if s <= max => ((now - since) / s.dword_ps()) as u32,
            _ => 0,
        };
        let mut hi = self.host.inp;
        hi.reset = now < self.host_reset_until;
        hi.rx_reset_init = self.host.det_reset.asserted;
        hi.rx_wake = self.host.det_wake.asserted;
        hi.rx_align = align(d.tx, self.host.max);
        hi.rx_prims = prims(d.tx, self.dev.since, self.host.max);
        let mut di = self.dev.inp;
        di.reset = now < self.dev_reset_until;
        di.rx_reset_init = self.dev.det_reset.asserted;
        di.rx_wake = self.dev.det_wake.asserted;
        di.rx_align = align(h.tx, self.dev.max);
        di.rx_prims = prims(h.tx, self.host.since, self.dev.max);
        self.host.inp = hi;
        self.dev.inp = di;
        let ho = self.host.phy.poll(now, &hi);
        let dout = self.dev.phy.poll(now, &di);
        if ho.tx != self.host.out.tx {
            self.host.since = now;
        }
        if dout.tx != self.dev.out.tx {
            self.dev.since = now;
        }
        self.host.out = ho;
        self.dev.out = dout;
        if ho.phyrdy && self.host_ready.is_none() {
            self.host_ready = Some(now);
        }
        if dout.phyrdy && self.dev_ready.is_none() {
            self.dev_ready = Some(now);
        }
        self.now += self.step;
    }

    /// Run until `t` (exclusive).
    pub fn run_until(&mut self, t: Ps) {
        while self.now < t {
            self.tick();
        }
    }
}
