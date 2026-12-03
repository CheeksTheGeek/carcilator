// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Time Sync Notification Ordered Sets (USB4 4.3.1.3.1, 4.3.2.6.5, 7.2): every Port sends them on request, the partner reports them with the Time Stamp Point of 7.2.1 / 7.2.2,
//! Transport Layer data around them is untouched and the Link checker is quiet.
mod common;
use common::traffic::Traffic;
use common::Pair;
use usb4_ll::line::{AdapterState, Gen};
use usb4_ll::port::{Cfg, TsnEv, SYMBOL_PS_G4};
use usb4_ll::t::*;

/// (name, gen4, lanes, rsfec, gen3)
const LINKS: [(&str, bool, usize, bool, bool); 6] = [
    ("g2x1", false, 1, false, false),
    ("g2x2fec", false, 2, true, false),
    ("g3x1", false, 1, false, true),
    ("g3x1fec", false, 1, true, true),
    ("g3x2fec", false, 2, true, true),
    ("g4", true, 2, true, true),
];

pub fn cfgs(gen4: bool, lanes: usize, fec: bool, gen3: bool) -> (Cfg, Cfg) {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = lanes;
        c.gen4 = gen4;
        c.cable_gen4 = gen4;
        c.rsfec2 = fec;
        c.rsfec3 = fec;
        c.gen3 = gen3;
    }
    a.ll.lane_bonding = lanes == 2;
    (a, b)
}

pub fn up(p: &mut Pair, gen4: bool, lanes: usize) {
    assert!(p.run_until(|p| p.a.lane[0].st == AdapterState::Cl0 && p.b.lane[0].st == AdapterState::Cl0 && (lanes == 1 || gen4 || (p.a.bonded && p.b.bonded)), 150 * MS), "no CL0\n{}", p.dump());
    p.run_until(|_| false, 2 * US);
}

fn tx(p: &usb4_ll::port::Port) -> Vec<TsnEv> {
    p.tsn_ev.iter().filter(|e| e.tx).copied().collect()
}

fn rx(p: &usb4_ll::port::Port) -> Vec<TsnEv> {
    p.tsn_ev.iter().filter(|e| !e.tx).copied().collect()
}

#[test]
fn every_port_sends_time_sync_notifications_and_the_partner_stamps_them() {
    for (name, gen4, lanes, fec, gen3) in LINKS {
        let (mut a, mut b) = cfgs(gen4, lanes, fec, gen3);
        a.tsnos_every = Some(7 * US);
        b.tsnos_every = Some(11 * US + 300 * NS);
        let mut p = Pair::new(a, b);
        p.chk.cfg.tl_idle_only = false;
        up(&mut p, gen4, lanes);
        let mut t = Traffic::new();
        t.run(&mut p, 2, 3 * US, 300 * US);
        let tick = if gen4 { TICK_G4_PS } else { TICK_G23_PS };
        for (from, to, d) in [("A", (&p.a, &p.b), 0), ("B", (&p.b, &p.a), 1)] {
            let (sent, got) = (tx(to.0), rx(to.1));
            assert!(sent.len() >= 20 && got.len() + 1 >= sent.len(), "{name} {from}: sent {} received {}", sent.len(), got.len());
            for (s, r) in sent.iter().zip(got.iter()) {
                // one line unit of propagation (defined here, README section 1); a Gen 4 receiver recovers the Time Stamp Point to within one Symbol Time, truncating
                let want = s.stamp_ps + tick;
                let err = r.stamp_ps as i64 - want as i64;
                if gen4 {
                    assert!(s.delay <= 1000 && r.delay == s.delay, "{name} {from}: delay {} / {}", s.delay, r.delay);
                    assert!(err >= -(SYMBOL_PS_G4 as i64 + 1) && err <= 0, "{name} {from}: Time Stamp Point error {err} ps");
                } else {
                    assert_eq!(err, 0, "{name} {from}: first bit {} -> {} ({d})", s.first_bit_ps, r.first_bit_ps);
                }
            }
        }
        assert!(p.chk.violations().is_empty(), "{name}: {}", p.violations().lines().take(5).collect::<Vec<_>>().join("\n"));
        if let Err(e) = t.verdict(64) {
            panic!("{name}: {}", e.chars().take(300).collect::<String>());
        }
        assert!(p.a.gn == if gen4 { Gen::G4 } else { p.a.gn });
    }
}
