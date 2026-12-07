// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default)]
//! Time synchronization accuracy (USB4 7.5, Table 7-13) measured on the time stamps of real Logical Layer Ports: the Time Sync Notification Ordered Sets of two Ports on a Link give the
//! four time stamps of an Inversed Bi-Directional handshake (7.3.1.3), the equations of 7.4.1 give the time offset, and the offset is compared with the clocks' true offset.
//!
//! The Local Clock is the reference of the time stamps: its period is the resolution of a time stamp. At Gen 4 a Port stamps on the 1.094 ns line unit grid and the Symbols Delay
//! carries the Time Stamp Point to a Symbol (273.5 ps); the quantization noise of one handshake is below one clock period plus one Symbol Time, under tHiAccuracy (2 ns). At Gen 2 /
//! Gen 3 the specification asks for a resolution of 8 ns only (7.2.1): one handshake is not accurate to 2 ns (nor to the 4 ns of LowRes Mode, which exists for Gen 2 / Gen 3 Links
//! only, 7.3.1); a Router reaches the accuracy by filtering many handshakes (7.4), which this model does not do.
use usb4::tmu::{offset_from_dfp, tpd_inversed, Clock};
use usb4_ll::line::{AdapterState, Pins};
use usb4_ll::port::{Cfg, Port, TsnEv};
use usb4_ll::t::*;

struct Link {
    a: Port,
    b: Port,
    t: u64,
    pa: Pins,
    pb: Pins,
}

impl Link {
    fn new(gen4: bool) -> Link {
        let mk = |dfp: bool| {
            let mut c = Cfg::default();
            c.dfp = dfp;
            c.tscale = 20;
            c.lanes = 2;
            c.gen4 = gen4;
            c.cable_gen4 = gen4;
            c.ll.lane_bonding = dfp;
            c
        };
        let (mut a, mut b) = (Port::new(mk(true)), Port::new(mk(false)));
        a.start(0);
        b.start(0);
        let mut l = Link { a, b, t: 0, pa: Pins::IDLE, pb: Pins::IDLE };
        let end = 200 * MS;
        while l.t < end && !(l.a.lane[0].st == AdapterState::Cl0 && l.b.lane[0].st == AdapterState::Cl0 && (gen4 || (l.a.bonded && l.b.bonded))) {
            l.step();
        }
        assert!(l.t < end, "the Link did not reach CL0");
        l.run(5 * US);
        l
    }

    fn step(&mut self) {
        let (pa, pb) = (self.pa, self.pb);
        self.pa = self.a.step(self.t, &pb);
        self.pb = self.b.step(self.t, &pa);
        self.t += self.a.tick_ps().min(self.b.tick_ps());
    }

    fn run(&mut self, ps: u64) {
        let end = self.t + ps;
        while self.t < end {
            self.step();
        }
    }
}

struct Lcg(u64);

impl Lcg {
    fn next(&mut self, m: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % m
    }
}

/// Inversed Bi-Directional handshakes with the Time Stamp Points at `n` different phases of the line grid; returns the error of the offset estimate (ns) of each.
fn errors(gen4: bool, res_ns: f64, n: usize) -> Vec<f64> {
    let mut l = Link::new(gen4);
    let (dfp, ufp) = (Clock { ppm: 0.0, phase_ns: 0.0, res_ns }, Clock { ppm: 0.0, phase_ns: 123_456.789, res_ns });
    let mut rng = Lcg(7);
    let mut out = vec![];
    for _ in 0..n {
        // td1: the DFP asks at an arbitrary instant, td2 the UFP answers after an arbitrary time
        l.run(1_000_000 + rng.next(400_000));
        l.a.tsn_ev.clear();
        l.b.tsn_ev.clear();
        let tsp = l.t - l.a.tick_ps() - rng.next(l.a.tick_ps());
        l.a.request_tsnos_at(tsp);
        l.run(200_000 + rng.next(900_000));
        let tsp = l.t - l.b.tick_ps() - rng.next(l.b.tick_ps());
        l.b.request_tsnos_at(tsp);
        l.run(1_500_000);
        let pick = |v: &[TsnEv], tx: bool| v.iter().rev().find(|e| e.tx == tx).copied();
        let (Some(td1), Some(tu1), Some(tu2), Some(td2)) = (pick(&l.a.tsn_ev, true), pick(&l.b.tsn_ev, false), pick(&l.b.tsn_ev, true), pick(&l.a.tsn_ev, false)) else { panic!("a time sync notification was lost") };
        // the stamps in ps (a Local Clock period is not a whole number of ns at Gen 4): the equations of 7.4.1, the offset of the DFP's clock from the UFP's
        let ps = |x: f64| (x * 1000.0).round() as i128;
        let (td1, tu1, tu2, td2) = (ps(dfp.local_ns(td1.stamp_ps)), ps(ufp.local_ns(tu1.stamp_ps)), ps(ufp.local_ns(tu2.stamp_ps)), ps(dfp.local_ns(td2.stamp_ps)));
        let tpd = tpd_inversed(td1, tu1, tu2, td2);
        let off = offset_from_dfp(td1, tu1, tpd) as f64 / 1000.0;
        out.push(off - (dfp.phase_ns - ufp.phase_ns));
    }
    out
}

fn worst(v: &[f64]) -> f64 {
    v.iter().fold(0.0f64, |m, &e| m.max(e.abs()))
}

#[test]
fn gen4_time_synchronization_meets_the_hifi_accuracy_of_2_ns() {
    // the Local Clock period at Gen 4 is the line unit, 1.094 ns
    let e = errors(true, 1.094, 120);
    let w = worst(&e);
    eprintln!("gen4 worst error {w:.3} ns over {} handshakes", e.len());
    assert!(w < 2.0, "tHiAccuracy 2 ns: worst error {w} ns");
}

#[test]
fn gen3_time_synchronization_of_one_handshake_is_limited_by_the_8_ns_time_stamp_resolution() {
    let e = errors(false, 8.0, 120);
    let w = worst(&e);
    eprintln!("gen3 worst error {w:.3} ns");
    // under one clock period, over tHiAccuracy: the 2 ns of HiFi Mode and the 4 ns of LowRes Mode need the filtering of many handshakes (7.4), not modelled
    assert!(w < 8.0 && w > 2.0, "worst error {w} ns");
}
