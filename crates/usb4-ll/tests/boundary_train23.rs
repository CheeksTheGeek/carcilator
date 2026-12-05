// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop, clippy::type_complexity)]
//! The Gen 2 / Gen 3 Training exit counts of the Port (`port.rs` `eval23`): written for the survivors of `tools/usb4-ll/mutate_port.py` on `port.rs`.
mod common;
use common::Pair;
use usb4_ll::line::*;
use usb4_ll::port::fault;
use usb4_ll::t::*;

/// The number of TS2 a lane had sent when it entered CL0 (the first time), per lane of Port A, and the same for the lanes that entered CL0 from Bonding.
fn sent_at_cl0(gen3: bool, lanes: usize, bond: bool, fa: u32) -> Vec<(String, u32)> {
    let (mut a, mut b) = Pair::default_cfgs(20);
    for c in [&mut a, &mut b] {
        c.lanes = lanes;
        c.gen3 = gen3;
        c.rsfec2 = false;
        c.rsfec3 = false;
    }
    a.ll.lane_bonding = lanes == 2 && bond;
    a.fault = fa;
    let mut p = Pair::new(a, b);
    let mut seen: Vec<Option<(String, u32)>> = vec![None; lanes];
    let mut prev = vec![AdapterState::Cld; lanes];
    let end = 150 * MS;
    while p.t < end && seen.iter().any(|s| s.is_none()) {
        p.step();
        for l in 0..lanes {
            let st = p.a.lane[l].st;
            if st == AdapterState::Cl0 && prev[l] != AdapterState::Cl0 && seen[l].is_none() {
                seen[l] = Some((format!("{:?}", prev[l]), p.a.lane[l].sent));
            }
            prev[l] = st;
        }
    }
    seen.into_iter().map(|s| s.expect("lane reached CL0")).collect()
}

#[test]
fn a_gen_2_lane_sends_16_ts2_and_a_gen_3_lane_8_before_it_enters_cl0() {
    // USB4 4.2.1.3 (Training, transition to CL0): "Sent at least 16 TS2 Ordered Sets" at Gen 2, "at least 8" at Gen 3, after 2 TS2 were received; both Ports start together, so the count
    // is what limits: a Lane enters CL0 at the first TS2 it sends after the count was reached (exactly 16 / 8; 2 with the FEW_TS2 defect), also a Lane that comes from Bonding
    for (gen3, n) in [(false, 16u32), (true, 8)] {
        for (lanes, bond) in [(1, false), (2, true), (2, false)] {
            for (l, (from, sent)) in sent_at_cl0(gen3, lanes, bond, 0).into_iter().enumerate() {
                assert_eq!(sent, n, "gen3 {gen3} lanes {lanes} bond {bond} lane {l} (from {from})");
            }
            if !bond {
                for (l, (_, sent)) in sent_at_cl0(gen3, lanes, bond, fault::FEW_TS2).into_iter().enumerate() {
                    assert_eq!(sent, 2, "FEW_TS2 gen3 {gen3} lanes {lanes} lane {l}");
                }
            }
        }
    }
}
