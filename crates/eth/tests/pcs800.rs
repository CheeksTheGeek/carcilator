// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 800GBASE-R PCS as the two flows of IEEE Std 802.3df-2024 Clause 172 (172.2.4.3 block distribution, 172.2.4.5 scramblers, 172.2.4.6 marker groups at the same point, Tables 172-2 and
//! 172-3, 172.2.5.8 block collection): the golden transmitter fed with one 66-bit block stream, the joint judge `Pcs800Checker` (ETH-N1 .. N7), and the status field tx_am_sf of the marker
//! group (172.2.4.6: {FEC degrade, 0, 0} for an RS client, {TXRD, TXLD, 0} for a PHY 800GXS client).
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_is_multiple_of)]
use eth::am119::{AM800_F0, AM800_F1};
use eth::pcs119::*;
use eth::rules::Pcs119Rule;

fn drive(g: &mut Pcs800Golden, c: &mut Pcs800Checker, pairs: usize, mutate: impl Fn(u64, usize, &mut Vec<u16>)) {
    for p in 0..pairs {
        let mut out = g.pair();
        for f in 0..2 {
            mutate(p as u64, f, &mut out[f]);
        }
        for clock in 0..1088 / 16 {
            let mut lanes = Vec::with_capacity(32);
            for f in 0..2 {
                lanes.extend_from_slice(&out[f][clock * 16..clock * 16 + 16]);
            }
            c.symbols(0, &lanes, clock == 0);
        }
    }
}

fn run(setup: impl FnOnce(&mut Pcs800Golden), xs: bool, pairs: usize, mutate: impl Fn(u64, usize, &mut Vec<u16>)) -> Pcs800Checker {
    let mut g = Pcs800Golden::new();
    setup(&mut g);
    let mut c = Pcs800Checker::new(xs);
    drive(&mut g, &mut c, pairs, mutate);
    c
}

const PAIRS: usize = 2 * 4096 + 40;

#[test]
fn a_clean_800g_stream_passes_every_rule_over_two_marker_periods() {
    let c = run(|_| {}, false, PAIRS, |_, _, _| {});
    assert!(c.ids().is_empty(), "{:?} {:?}", c.ids(), c.log.v);
    assert_eq!((c.flow[0].am_groups, c.flow[1].am_groups), (3, 3));
    assert!(c.blocks > 20_000, "{} collected blocks were judged", c.blocks);
}

#[test]
fn n6_the_two_flows_insert_their_marker_group_at_the_same_pair() {
    // flow 1 one pair late: a group opens pair 1, 4097, ... instead of 0, 4096, ...
    let c = run(|g| g.flow[1].am_offset = g.flow[1].period - 1, false, 40, |_, _, _| {});
    assert_eq!(c.ids(), vec![Pcs119Rule::AmAlign.id()], "{:?} {:?}", c.log.v, c.flow[1].log.v);
    // the collection is not judged after the loss of the alignment of the flows (a consequence of N6, not a second finding)
    let c = run(|g| g.flow[0].am_offset = g.flow[0].period - 1, false, 40, |_, _, _| {});
    assert_eq!(c.ids(), vec![Pcs119Rule::AmAlign.id()]);
}

#[test]
fn n7_block_distribution_and_collection() {
    // the first block goes to flow 1
    let c = run(|g| g.swap = true, false, 60, |_, _, _| {});
    assert_eq!(c.ids(), vec![Pcs119Rule::Collection.id()], "{:?}", c.log.v);
    // a stream without the scrambler of a flow (flow 1 sends the scrambled blocks of flow 0's scrambler state): the descrambler synchronises itself and the stream stays valid
    let c = run(|g| g.flow[1] = Pcs119Tx::new(G800_F1, 0x155_5555_5555_5555), false, 60, |_, _, _| {});
    assert!(c.ids().is_empty(), "the scrambler state is no requirement (172.2.4.5 'should'): {:?}", c.ids());
}

#[test]
fn the_per_flow_rules_n1_to_n5_apply_with_the_tables_of_172() {
    // a marker bit of flow 1 (lane 16 + 2) changed in the second group; the same fault in flow 0
    let c = run(|_| {}, false, 4096 + 5, |p, f, o| {
        if p == 4096 && f == 1 {
            o[0] ^= 0x1;
            o[1] ^= 0x1;
        }
    });
    assert!(c.ids().contains(&Pcs119Rule::Parity.id()) || c.ids().contains(&Pcs119Rule::AmGroup.id()), "{:?}", c.ids());
    // the pad of the flows is identical in PCS lane j and j + 16 (172.2.4.6): UP0, UP1, UP2 are octets 3, 7 and 11 of the markers
    for j in 0..16 {
        for k in [3, 7, 11] {
            assert_eq!(AM800_F0[j][k], AM800_F1[j][k], "lane {j} octet {k}");
        }
        // the common markers are the same; the unique markers of flow 1 are those of flow 0 with UM0..UM2 and UM3..UM5 exchanged
        assert_eq!(AM800_F0[j][..3], AM800_F1[j][..3]);
        assert_eq!(AM800_F0[j][8..11], AM800_F1[j][12..15]);
        assert_eq!(AM800_F0[j][12..15], AM800_F1[j][8..11]);
    }
}

#[test]
fn the_status_field_of_the_marker_group() {
    // am_mapped<1027:1025> = tx_am_sf<2:0>; the stored order is sf<0>, sf<1>, sf<2>
    for (sf, xs, ok) in [([0, 0, 1], false, true), ([0, 0, 1], true, true), ([0, 1, 0], false, false), ([0, 1, 0], true, true), ([0, 1, 1], true, true), ([1, 0, 0], false, false), ([1, 0, 0], true, false)] {
        let c = run(|g| g.flow[0].sf = sf, xs, 3, |_, _, _| {});
        let n3 = c.flow[0].log.ids().contains(&Pcs119Rule::AmPad.id());
        assert_eq!(!n3, ok, "sf {sf:?} xs {xs}: {:?}", c.flow[0].log.v);
    }
}

#[test]
fn a_single_flow_golden_stream_is_clean_too() {
    for cfg in [G200, G400] {
        let mut g = Pcs119Golden::new(cfg);
        let mut c = Pcs119Checker::new(cfg);
        for _ in 0..(2 * cfg.period_pairs() + 5) {
            let out = g.pair();
            for clock in 0..1088 / cfg.lanes {
                c.symbols(0, &out[clock * cfg.lanes..(clock + 1) * cfg.lanes], clock == 0);
            }
        }
        assert!(c.log.is_empty(), "{cfg:?}: {:?}", c.log.v);
    }
}

#[test]
fn the_block_generator_makes_valid_64b66b_streams() {
    let mut g = BlockGen::new();
    let mut open = false;
    let (mut frames, mut idles) = (0, 0);
    for _ in 0..2000 {
        let b = g.next_block();
        let (t, _) = eth::pcs::decode(&b);
        use eth::pcs::BType::*;
        match t {
            C => {
                assert!(!open, "idle inside a frame");
                idles += 1;
            }
            S => {
                assert!(!open);
                open = true;
            }
            D => assert!(open),
            T => {
                assert!(open);
                open = false;
                frames += 1;
            }
            E => panic!("an error block"),
        }
    }
    assert!(frames > 50 && idles > 50);
}
