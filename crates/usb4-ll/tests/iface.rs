// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::needless_range_loop, clippy::field_reassign_with_default, clippy::type_complexity, clippy::manual_range_contains)]
//! The `LogicalLayer` interface a Transport Layer sits on: bytes pushed on one Port arrive in order on the other, at every generation and width.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::t::*;

fn payload() -> Vec<u8> {
    (0..300u32).map(|i| (i * 7 + 3) as u8 | 0x80).collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

fn run(mut p: Pair, gen4: bool) {
    let n = p.a.n_lanes();
    assert!(p.run_until(|p| (0..n).all(|l| p.a.lane[l].st == AdapterState::Cl0 && p.b.lane[l].st == AdapterState::Cl0), 4 * MS), "{}", p.dump());
    assert_eq!(p.a.link_state(), LinkState::Active);
    let _ = p.b.take_rx();
    let _ = p.a.take_rx();
    let data = payload();
    p.a.push_tx(&data);
    p.b.push_tx(&data);
    p.run_until(|_| false, if gen4 { 150 * US } else { 400 * US });
    for (name, rx) in [("B", p.b.take_rx()), ("A", p.a.take_rx())] {
        assert!(contains(&rx, &data), "{name} did not receive the pushed bytes in order ({} bytes received)", rx.len());
    }
    let ev = p.a.drain_events();
    assert!(ev.iter().all(|e| !matches!(e, LlEvent::ErrLink(_))), "{ev:?}");
    assert!(p.a.drain_events().is_empty());
}

#[test]
fn single_lane_gen3() {
    let (mut a, mut b) = Pair::default_cfgs(20);
    a.lanes = 1;
    b.lanes = 1;
    run(Pair::new(a, b), false);
}

#[test]
fn bonded_gen3_with_rs_fec() {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.rsfec3 = true;
        c.ll.lane_bonding = true;
    }
    run(Pair::new(a, b), false);
}

#[test]
fn gen4_two_lanes() {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.gen4 = true;
        c.cable_gen4 = true;
    }
    run(Pair::new(a, b), true);
}
