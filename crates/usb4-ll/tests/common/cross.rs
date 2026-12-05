// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code, clippy::needless_range_loop, clippy::field_reassign_with_default)]
//! Two Ports that request a low power state at the same moment (crossing requests, USB4 4.2.1.6.1.2): both enter CL0 together and have the same CLx delay, so both
//! requests are on the wire before either Port has decoded the other's.
use super::Pair;
use usb4_ll::line::AdapterState;
use usb4_ll::port::Cfg;
use usb4_ll::t::*;

/// A Gen 2 / Gen 3 Link configuration of the matrix.
#[derive(Clone, Copy, Debug)]
pub struct Variant {
    pub name: &'static str,
    pub lanes: usize,
    pub rsfec: bool,
    pub gen3: bool,
}

pub const VARIANTS: [Variant; 5] = [
    Variant { name: "g2x1", lanes: 1, rsfec: false, gen3: false },
    Variant { name: "g3x1", lanes: 1, rsfec: false, gen3: true },
    Variant { name: "g3x1fec", lanes: 1, rsfec: true, gen3: true },
    Variant { name: "g3x2", lanes: 2, rsfec: false, gen3: true },
    Variant { name: "g3x2fec", lanes: 2, rsfec: true, gen3: true },
];

/// `a` is the PM primary (PM Secondary bit 0b), `b` the secondary; both enable CL2 and CL1 unless `b_objects_cl2`, and both request after `delay`.
pub fn cross_cfgs(v: Variant, b_objects_cl2: bool, delay: u64) -> (Cfg, Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = v.lanes;
        c.rsfec2 = v.rsfec;
        c.rsfec3 = v.rsfec;
        c.gen3 = v.gen3;
        c.ll.cl1_enable = true;
        c.ll.cl2_enable = true;
        c.clx_delay = Some(delay);
    }
    b.ll.cl2_enable = !b_objects_cl2;
    a.ll.lane_bonding = v.lanes == 2;
    a.ll.pm_secondary = false;
    b.ll.pm_secondary = true;
    // the exit is started by A once, long after the entry
    a.clx_exit_delay = Some(80 * US);
    (a, b)
}

/// Bring the Link up (bonded when the variant has two Lanes) and return the Pair.
pub fn up(a: Cfg, b: Cfg, v: Variant, skew: u64) -> Pair {
    let mut p = Pair::new(a, b);
    p.chk.cfg.tl_idle_only = false;
    // run until both Ports are in CL0 (bonded) and have settled, then move Port B's request to `skew` after Port A's: both requests are on the wire before either was decoded
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (v.lanes == 1 || (p.a.bonded && p.b.bonded)), 150 * MS), "{}: no CL0\n{}", v.name, p.dump());
    p.run_until(|_| false, 2 * US);
    let (ea, eb) = (p.a.lane[0].t_enter, p.b.lane[0].t_enter);
    let da = p.a.cfg.clx_delay.unwrap();
    p.b.cfg.clx_delay = Some((da + ea + skew).saturating_sub(eb));
    p
}

pub fn logged(p: &Pair, needle: &str) -> bool {
    p.a.log.iter().chain(p.b.log.iter()).any(|(_, m)| m.contains(needle))
}
