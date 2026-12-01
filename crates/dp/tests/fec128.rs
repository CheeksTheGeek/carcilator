// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The RS(198,194) block mapping on the PHY logical frame (DP2 3.5.2.11, 3.5.2.13.2): the specification's own bit sequence examples (Tables 3-31 and 3-32: scrambled zero data after
//! link training), clean frames at four / two and one lane, every defect of the stream generator reported by its own rule, the pre-coding and the exact limits of the block
//! structure (they kill the +1 / -1 mutants of `F128_*`).

use dp::Rule;
use dp::fec128::*;
use dp::sym::Scr128;
use std::collections::BTreeSet;

const SYNC: u32 = 0x5444_4444;

fn is_sync(w: u32) -> bool {
    w == SYNC
}

/// 384 symbols of a frame of lane `lane`: scrambled zero data from the third symbol after the reset (the first RS block follows the POST_LT_SCRAMBLER_RESET and three data
/// symbols), the sync symbol at Symbol[44] of the last block (index 380).
fn frame_syms(lane: u8, sync: bool) -> Vec<u32> {
    let mut s = Scr128::new(lane);
    let masks: Vec<u32> = (0..390).map(|_| s.next_mask()).collect();
    let mut v: Vec<u32> = masks[3..387].to_vec();
    if sync {
        v[380] = SYNC;
    }
    v
}

fn raw_cdi() -> Vec<bool> {
    vec![false; 96]
}

fn rules(cfg: &Cfg, f: Fec128Fault) -> BTreeSet<Rule> {
    let cfg = Cfg { fault: f, ..*cfg };
    let items = encode_frame(&cfg, &raw_cdi(), &frame_syms(0, true));
    check_frame(&cfg, &items, &is_sync).0.into_iter().map(|x| x.0).collect()
}

#[test]
fn table_3_32_one_lane_example_is_reproduced_with_zero_registers() {
    // PE3 PO3 PE2 PO2 / PE1 PO1 PE0 PO0 of the first interleaved block of lane 0 (DP2 3.5.2.17.2.1)
    let cfg = Cfg { one_lane: true, ..Default::default() };
    let items = encode_frame(&cfg, &raw_cdi(), &frame_syms(0, false));
    let par: Vec<u32> = items.iter().filter_map(|i| if let Item::Par(p) = i { Some(*p) } else { None }).take(2).collect();
    assert_eq!(par, [0x85bd_8d7c, 0xd2ab_7d92]);
}

#[test]
fn table_3_31_four_lane_examples_need_the_register_preset() {
    // FEC_ENC_P3..P0 of lanes 0..3 (DP2 3.5.2.17.1.1); with the registers cleared (3.5.2.11) the same data gives other parity: the constant difference is the preset
    let want = [0x9b9b_83e2u32, 0x47ef_b23c, 0xf631_7d69, 0x2a45_4cb7];
    for lane in 0..4u8 {
        let first = |preset| {
            let cfg = Cfg { preset, ..Default::default() };
            let items = encode_frame(&cfg, &raw_cdi(), &frame_syms(lane, false));
            items.iter().find_map(|i| if let Item::Par(p) = i { Some(*p) } else { None }).unwrap()
        };
        assert_eq!(first(TABLE_3_31_PRESET), want[usize::from(lane)], "lane {lane}");
        assert_ne!(first([0; 4]), want[usize::from(lane)], "lane {lane}");
    }
}

#[test]
fn the_block_data_of_the_examples_is_the_scrambler_output_with_cdis_1100_repeated() {
    let items = encode_frame(&Cfg::default(), &raw_cdi(), &frame_syms(1, false));
    // the CDI column of Table 3-31: 1 1 0 0 1 1 0 0 1 1 0 0 for the first block
    let cdis: Vec<bool> = items.iter().take(61).filter_map(|i| if let Item::Cdi(b) = i { Some(*b) } else { None }).collect();
    assert_eq!(cdis, [true, true, false, false, true, true, false, false, true, true, false, false]);
    assert_eq!(items.len(), 8 * (12 * 5 + 2));
}

#[test]
fn clean_frames_on_four_two_and_one_lane_report_nothing() {
    for ol in [false, true] {
        for preset in [[0u8; 4], TABLE_3_31_PRESET] {
            let cfg = Cfg { one_lane: ol, preset, ..Default::default() };
            for lane in 0..4u8 {
                let items = encode_frame(&cfg, &raw_cdi(), &frame_syms(lane, true));
                let (v, st) = check_frame(&cfg, &items, &is_sync);
                assert!(v.is_empty(), "one lane {ol} lane {lane}: {v:?}");
                assert_eq!(st.blocks, if ol { 4 } else { 8 });
            }
        }
    }
    // random CDIs (control symbols) and data
    let mut s = 0x1234_5678u32;
    let mut next = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s
    };
    let cdi: Vec<bool> = (0..96).map(|_| next() & 0x100 != 0).collect();
    let mut syms: Vec<u32> = (0..384).map(|_| next()).collect();
    syms[380] = SYNC;
    for ol in [false, true] {
        let cfg = Cfg { one_lane: ol, ..Default::default() };
        let items = encode_frame(&cfg, &cdi, &syms);
        assert!(check_frame(&cfg, &items, &is_sync).0.is_empty(), "one lane {ol}");
    }
}

#[test]
fn every_generator_defect_is_reported_by_its_own_rule() {
    for ol in [false, true] {
        let cfg = Cfg { one_lane: ol, ..Default::default() };
        for (f, r) in [(Fec128Fault::BadParity, Rule::RsParity128), (Fec128Fault::CdiNotXored, Rule::RsParity128), (Fec128Fault::BadPad, Rule::RsBlockLayout), (Fec128Fault::ShortBlock, Rule::RsBlockLayout)] {
            assert_eq!(rules(&cfg, f), [r].into_iter().collect(), "one lane {ol}: {f:?}");
        }
    }
    // the sync symbol in the wrong place (four / two lanes: Symbol[40] of the last block)
    assert_eq!(rules(&Cfg::default(), Fec128Fault::SyncMisplaced), [Rule::RsBlockLayout].into_iter().collect());
}

#[test]
fn a_frame_without_the_sync_symbol_or_with_junk_after_it_is_a_layout_error() {
    let cfg = Cfg::default();
    let no_sync = encode_frame(&cfg, &raw_cdi(), &frame_syms(0, false));
    assert_eq!(check_frame(&cfg, &no_sync, &is_sync).0.iter().map(|x| x.0).collect::<BTreeSet<_>>(), [Rule::RsBlockLayout].into_iter().collect());
    let mut junk = encode_frame(&cfg, &raw_cdi(), &frame_syms(0, true));
    junk.push(Item::Sym(1));
    assert_eq!(check_frame(&cfg, &junk, &is_sync).0.iter().map(|x| x.0).collect::<BTreeSet<_>>(), [Rule::RsBlockLayout].into_iter().collect());
    // truncated streams are reported, never a panic
    let full = encode_frame(&cfg, &raw_cdi(), &frame_syms(0, true));
    for n in [0usize, 1, 5, 61, 62, 123, full.len() - 1] {
        let (v, _) = check_frame(&cfg, &full[..n], &is_sync);
        assert!(!v.is_empty(), "{n} items");
    }
}

#[test]
fn the_pre_coding_round_trips_the_serialised_frame() {
    let cfg = Cfg::default();
    let items = encode_frame(&cfg, &raw_cdi(), &frame_syms(2, true));
    let bits = serialize(&items);
    // 8 blocks x (12 x 129 + 4 + 32) bits
    assert_eq!(bits.len(), 8 * (12 * 129 + 4 + 32));
    let tx = precode(&bits);
    assert_ne!(tx, bits);
    assert_eq!(dp::fec::deprecode(&tx), bits);
}

#[test]
fn the_block_structure_limits_are_exact() {
    assert_eq!((SS_PER_BLOCK, BLOCKS, SYNC_POS), (12, 8, 44));
    assert_eq!((ss_per_block(false), ss_per_block(true), blocks_per_frame(false), blocks_per_frame(true)), (12, 24, 8, 4));
    assert_eq!((symbols_per_block(false), symbols_per_block(true)), (48, 96));
    // a frame of seven blocks and a frame of nine blocks are not a frame
    let cfg = Cfg::default();
    let full = encode_frame(&cfg, &raw_cdi(), &frame_syms(0, true));
    let one_block = 12 * 5 + 2;
    assert!(!check_frame(&cfg, &full[..7 * one_block], &is_sync).0.is_empty());
    let mut more = full.clone();
    more.extend_from_slice(&full[..one_block]);
    assert!(!check_frame(&cfg, &more, &is_sync).0.is_empty());
}
