// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MST over 128b/132b (DP-T16 .. DP-T19): the VC payload ID table with time slot 0, ACT in the LLCP at the Link Layer frame boundary, VCPF fill, the per-slot PBN values of Table 2-150,
//! and the two-stream frame of `mst128::link_frame`.

use dp::Rule;
use dp::mst128::*;
use dp::v128::{self, C, Cfg, ctl};
use std::collections::BTreeSet;

fn rules(m: &Mst128) -> BTreeSet<Rule> {
    m.viol.iter().map(|v| v.0).collect()
}

fn two() -> ([u8; 64], Vec<Cfg>) {
    (table_of(&[(1, 0, 5), (2, 5, 3)]), vec![Cfg::default(); 2])
}

/// A checker whose table was written and ACTed: the frames it judges.
fn acted() -> Mst128 {
    let mut m = Mst128::new();
    m.table_write(1, 0, 5);
    m.table_write(2, 5, 3);
    m
}

#[test]
fn per_slot_pbn_values_of_table_2_150() {
    // x 100: 179.09 89.55 44.77 / 120.89 60.44 30.22 / 89.55 44.77 22.39
    for (rate, lanes, v) in [(2u8, 4u32, 17909u64), (2, 2, 8955), (2, 1, 4477), (4, 4, 12089), (4, 2, 6044), (4, 1, 3022), (1, 4, 8955), (1, 2, 4477), (1, 1, 2239)] {
        assert_eq!(pbn_per_slot_x100(rate, lanes), Some(v), "{rate} x{lanes}");
    }
    assert_eq!(pbn_per_slot_x100(3, 4), None);
    // CEIL(PBN / per-slot PBN): 400 PBN at UHBR10 x4 (89.55) is 5 slots (4.47), 200 is 3 (2.23); exact multiples round exactly
    assert_eq!(pbn_slots(400, 1, 4), Some(5));
    assert_eq!(pbn_slots(200, 1, 4), Some(3));
    assert_eq!(pbn_slots(8955, 1, 4), Some(100));
    assert_eq!(pbn_slots(8956, 1, 4), Some(101));
    assert_eq!(pbn_slots(1, 2, 4), Some(1));
}

#[test]
fn the_slot_count_of_a_payload_is_exact() {
    for (pbn, slots, ok) in [(400u32, 5u32, true), (400, 4, false), (400, 6, false), (8955, 100, true), (8956, 100, false), (8956, 101, true)] {
        let mut m = Mst128::new();
        m.rate = 1;
        m.lanes = 4;
        m.alloc_pbn(pbn, slots);
        assert_eq!(m.viol.is_empty(), ok, "PBN {pbn} {slots} slots");
        assert!(ok || rules(&m) == [Rule::PbnSlots128].into_iter().collect());
    }
}

#[test]
fn the_table_has_time_slot_0_and_ends_at_63() {
    let go = |id: u8, start: u8, count: u8| {
        let mut m = Mst128::new();
        m.table_write(id, start, count);
        m.viol.len()
    };
    assert_eq!(go(1, 0, 64), 0, "slot 0 .. 63");
    assert_eq!(go(1, 0, 1), 0);
    assert_eq!(go(1, 63, 1), 0);
    assert_eq!(go(1, 63, 2), 1, "slot 64");
    assert_eq!(go(1, 1, 64), 1);
    assert_eq!(go(63, 0, 4), 0, "VC payload ID 63");
    assert_eq!(go(64, 0, 4), 1, "VC payload ID 64");
    // overlap of two payloads
    let mut m = Mst128::new();
    m.table_write(1, 0, 5);
    m.table_write(2, 4, 3);
    assert_eq!(rules(&m), [Rule::AllocTable128].into_iter().collect());
    let mut m = Mst128::new();
    m.table_write(1, 0, 5);
    m.table_write(2, 5, 3);
    assert!(m.viol.is_empty(), "adjacent payloads");
    // rewriting a payload replaces it, deleting (count 0) frees its slots
    m.table_write(1, 0, 4);
    m.table_write(2, 4, 4);
    assert!(m.viol.is_empty());
    m.table_write(1, 0, 0);
    m.table_write(3, 0, 4);
    assert!(m.viol.is_empty());
    // 00h 00h 3Fh clears the table
    m.table_write(0, 0, 0x3f);
    m.table_write(5, 10, 4);
    assert!(m.viol.is_empty());
}

#[test]
fn a_two_stream_frame_with_act_is_clean() {
    let mut m = acted();
    let (t, cfgs) = two();
    let f = link_frame(&t, true, &cfgs);
    assert_eq!(f.len(), v128::frame_len());
    m.frame(&f, 148_500_000, 48_000);
    assert!(m.viol.is_empty(), "{:?}", m.viol);
    assert_eq!((m.acts, m.stream_frames.get(&1).copied(), m.stream_frames.get(&2).copied()), (1, Some(1), Some(1)));
    // the second frame has no ACT and the same table
    m.frame(&link_frame(&t, false, &cfgs), 148_500_000, 48_000);
    assert!(m.viol.is_empty(), "{:?}", m.viol);
    assert_eq!(m.acts, 1);
    assert_eq!(m.active_allocs(), vec![(1, 0, 5), (2, 5, 3)]);
}

#[test]
fn the_allocation_applies_from_mtp0_of_the_act_frame() {
    // stream 2 is added in frame 1: the frame before the ACT has the slots of stream 2 unallocated (zero), the frame with the ACT carries stream 2 from MTP 0
    let mut m = Mst128::new();
    m.table_write(1, 0, 5);
    let t1 = table_of(&[(1, 0, 5)]);
    let cfgs = vec![Cfg::default(); 2];
    m.frame(&link_frame(&t1, true, &cfgs), 148_500_000, 48_000);
    m.table_write(2, 5, 3);
    // a frame that already carries stream 2 but has no ACT: its slots are not allocated yet
    let t2 = table_of(&[(1, 0, 5), (2, 5, 3)]);
    m.frame(&link_frame(&t2, false, &cfgs), 148_500_000, 48_000);
    assert!(rules(&m).contains(&Rule::UnallocatedZero128), "{:?}", m.viol);
    // the frame with ACT carries it
    let mut m = Mst128::new();
    m.table_write(1, 0, 5);
    m.frame(&link_frame(&t1, true, &cfgs), 148_500_000, 48_000);
    m.table_write(2, 5, 3);
    m.frame(&link_frame(&t1, false, &cfgs), 148_500_000, 48_000);
    m.frame(&link_frame(&t2, true, &cfgs), 148_500_000, 48_000);
    assert!(m.viol.is_empty(), "{:?}", m.viol);
    assert_eq!(m.acts, 2);
    // an ACT frame that still shows the old allocation: stream 2's slots carry zeros, the new allocation applies from MTP 0 and wants stream data there
    let mut m = Mst128::new();
    m.table_write(1, 0, 5);
    m.frame(&link_frame(&t1, true, &cfgs), 148_500_000, 48_000);
    m.table_write(2, 5, 3);
    m.frame(&link_frame(&t1, true, &cfgs), 148_500_000, 48_000);
    assert!(!m.viol.is_empty());
}

#[test]
fn act_needs_a_pending_table_update() {
    let mut m = acted();
    let (t, cfgs) = two();
    m.frame(&link_frame(&t, true, &cfgs), 148_500_000, 48_000);
    assert!(m.viol.is_empty());
    // a second ACT without a table write in between
    m.frame(&link_frame(&t, true, &cfgs), 148_500_000, 48_000);
    assert_eq!(rules(&m), [Rule::ActLlcp128].into_iter().collect());
}

#[test]
fn idle_allocated_slots_carry_vcpf() {
    let mut m = acted();
    let (t, cfgs) = two();
    // the stream data of stream 2 ends and the fill is Active Video Fill instead of VCPF
    let mut f = link_frame(&t, true, &cfgs);
    let n = v128::frame_cycles(&Cfg { shift: 8, ..Default::default() }).len();
    let mut k = 0;
    for (i, c) in f.iter_mut().enumerate().skip(4) {
        if t[(i - 4) % 64] == 2 {
            if k >= n {
                *c = C::Ctl(ctl::AVF);
            }
            k += 1;
        }
    }
    m.frame(&f, 148_500_000, 48_000);
    assert_eq!(rules(&m), [Rule::VcpfFill128].into_iter().collect(), "{:?}", m.viol);
}

#[test]
fn streams_show_their_own_pattern() {
    // swapping the two streams' symbols in the frame is a pixel packing error of both
    let mut m = acted();
    let t = table_of(&[(1, 0, 5), (2, 5, 3)]);
    let cfgs = vec![Cfg::default(); 2];
    let mut f = link_frame(&t, true, &cfgs);
    let (a, b) = (4 + 5, 4 + 6);
    f.swap(a, b);
    m.frame(&f, 148_500_000, 48_000);
    assert!(rules(&m).contains(&Rule::PixelPacking128), "{:?}", m.viol);
}
