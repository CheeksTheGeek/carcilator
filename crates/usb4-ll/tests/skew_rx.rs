// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(non_snake_case, clippy::collapsible_if, clippy::single_element_loop, clippy::identity_op, clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! Receiver de-skew (USB4 4.4.4, Table 4-67 De-skew Buffer Error, CTS TD 4.043): the Port runs a Symmetric Link with lane-to-lane skew up to 44 ns at Gen 2 / Gen 3 /
//! Gen 4 (the line applies the skew, `Pair::skew`), and reports a De-skew Buffer Error for more.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::skew::max_ticks;
use usb4_ll::t::*;

fn pair(g4: Gen, fec: bool) -> Pair {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = 2;
        c.gen3 = g4 != Gen::G2;
        c.gen4 = g4 == Gen::G4;
        c.cable_gen4 = g4 == Gen::G4;
        c.rsfec2 = fec;
        c.rsfec3 = fec;
    }
    a.ll.lane_bonding = true;
    Pair::new(a, b)
}

fn up(p: &Pair) -> bool {
    p.a.n_lanes() == 2 && (0..2).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0) && (p.a.gn == Gen::G4 || (p.a.bonded && p.b.bonded))
}

#[test]
fn skew_of_44_ns_is_tolerated_either_way_at_every_generation() {
    for (g4, fec) in [(Gen::G2, false), (Gen::G2, true), (Gen::G3, false), (Gen::G3, true), (Gen::G4, true)] {
        let ticks = max_ticks(LANE_TO_LANE_SKEW_RX_MAX, g4.tick_ps());
        for lane0_ahead in [true, false] {
            let mut p = pair(g4, fec);
            let d = if lane0_ahead { [0, ticks, 0] } else { [ticks, 0, 0] };
            // the skew is applied to both directions of the line
            p.skew[0].set(d);
            p.skew[1].set(d);
            let name = format!("{g4:?} fec={fec} lane0_ahead={lane0_ahead} skew {ticks} ticks");
            assert!(p.run_until(up, 100 * MS), "{name}: no link\n{}", p.dump());
            p.run_until(|_| false, 200 * US);
            assert!(p.a.dbe_count == 0 && p.b.dbe_count == 0, "{name}: De-skew Buffer Error\n{}", p.dump());
            assert!(p.a.err_log.is_empty() && p.b.err_log.is_empty(), "{name}: {:?} {:?}", p.a.err_log, p.b.err_log);
            assert!(up(&p), "{name}: link lost\n{}", p.dump());
            let rx = p.a.tl_rx.clone();
            assert!(rx.len() >= 64, "{name}: only {} bytes", rx.len());
            assert!(p.chk.violations().is_empty(), "{name}: {}", p.violations());
        }
    }
}

#[test]
fn skew_beyond_the_de_skew_buffer_is_a_de_skew_buffer_error() {
    for g4 in [Gen::G3, Gen::G4] {
        let ticks = max_ticks(LANE_TO_LANE_SKEW_RX_MAX, g4.tick_ps()) + 1;
        let mut p = pair(g4, true);
        p.skew[0].set([0, ticks, 0]);
        p.skew[1].set([0, ticks, 0]);
        p.run_until(|p| p.a.dbe_count + p.b.dbe_count > 0, 100 * MS);
        assert!(p.a.dbe_count + p.b.dbe_count > 0, "{g4:?}: no De-skew Buffer Error for {ticks} ticks\n{}", p.dump());
        assert!(p.a.err_log.contains(&LlErr::Dbe) || p.b.err_log.contains(&LlErr::Dbe));
    }
}

#[test]
fn inherent_skew_probe() {
    for (g4, fec) in [(Gen::G2, false), (Gen::G2, true), (Gen::G3, false), (Gen::G3, true), (Gen::G4, true)] {
        let mut p = pair(g4, fec);
        assert!(p.run_until(up, 100 * MS));
        p.run_until(|_| false, 100 * US);
        eprintln!("PROBE {g4:?} fec={fec} A {} B {}", p.a.max_skew_ps, p.b.max_skew_ps);
    }
}
