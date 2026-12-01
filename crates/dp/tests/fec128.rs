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

// ---- the receiver of the serial lane bits (pre-coding removal, block aligner, block parser) -------------------------------------------------------------------------------------

use dp::c128::W;
use dp::fec128::{CODEWORD_BITS, Rx, block_bits, find_alignment, parse_block};

/// `frames` PHY logical frames of `lanes` lanes as the 32-bit chunks that leave the lanes (serialised, pre-coded over the whole stream), and the data every lane's words must give
/// back. The generator defect `fault` acts on the frames after the first (the aligner needs clean blocks to lock on).
type LaneWords = Vec<Vec<(u32, Option<u8>)>>;

fn stream(lanes: usize, frames: usize, fault: Fec128Fault) -> (Vec<[u32; 4]>, LaneWords) {
    let mut s = 0x9e37_79b9u32;
    let mut next = || {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        s
    };
    let mut lane_bits: Vec<Vec<bool>> = vec![vec![]; lanes];
    let mut words: Vec<Vec<(u32, Option<u8>)>> = vec![vec![]; lanes];
    for f in 0..frames {
        let cfg = Cfg { one_lane: lanes == 1, fault: if f == 0 { Fec128Fault::None } else { fault }, ..Default::default() };
        let cdi: Vec<bool> = (0..96).map(|_| next() & 0x100 != 0).collect();
        for l in 0..lanes {
            let mut syms: Vec<u32> = (0..384).map(|_| next()).collect();
            syms[380] = SYNC;
            let items = encode_frame(&cfg, &cdi, &syms);
            lane_bits[l].extend(serialize(&items));
            for (k, w) in syms.iter().enumerate() {
                words[l].push((*w, (k % 4 == 0).then(|| u8::from(cdi[k / 4]))));
            }
        }
    }
    let n = lane_bits[0].len() / 32;
    let tx: Vec<Vec<bool>> = lane_bits.iter().map(|b| precode(b)).collect();
    let chunks = (0..n)
        .map(|c| {
            let mut w = [0u32; 4];
            for l in 0..lanes {
                w[l] = (0..32).fold(0u32, |v, i| v | u32::from(tx[l][32 * c + i]) << i);
            }
            w
        })
        .collect();
    (chunks, words)
}

fn run_rx(lanes: usize, chunks: &[[u32; 4]]) -> (Rx, Vec<[W; 4]>) {
    let mut rx = Rx::new(lanes);
    let mut out = vec![];
    for c in chunks {
        rx.push(*c);
        out.extend(rx.words.drain(..));
    }
    (rx, out)
}

#[test]
fn the_receiver_returns_the_link_symbols_and_the_raw_cdis_of_every_lane_and_finds_no_fault_in_a_clean_stream() {
    for lanes in [4usize, 2, 1] {
        let (chunks, want) = stream(lanes, 4, Fec128Fault::None);
        let (rx, got) = run_rx(lanes, &chunks);
        assert!(rx.viol.is_empty(), "{lanes} lanes: {:?}", rx.viol);
        assert_eq!(rx.frames, 4, "{lanes} lanes");
        assert_eq!(rx.blocks, if lanes == 1 { 16 } else { 32 });
        assert_eq!(got.len(), 4 * 384);
        for l in 0..lanes {
            for (k, w) in got.iter().enumerate() {
                assert_eq!((w[l].v, w[l].cdi), want[l][k], "{lanes} lanes: lane {l} cycle {k}");
            }
        }
    }
}

#[test]
fn the_receiver_reports_every_generator_defect_by_its_own_rule_and_by_nothing_else() {
    for lanes in [4usize, 2, 1] {
        for (f, r) in [(Fec128Fault::BadParity, Rule::RsParity128), (Fec128Fault::CdiNotXored, Rule::RsParity128), (Fec128Fault::BadPad, Rule::RsBlockLayout), (Fec128Fault::SyncMisplaced, Rule::RsBlockLayout)] {
            let (chunks, _) = stream(lanes, 4, f);
            let (rx, _) = run_rx(lanes, &chunks);
            let got: BTreeSet<Rule> = rx.viol.iter().map(|v| v.0).collect();
            assert_eq!(got, [r].into_iter().collect(), "{lanes} lanes: {f:?}: {:?}", rx.viol);
        }
    }
}

/// The plain (pre-coding removed) bits of lane 0 of a clean stream.
fn plain_bits(lanes: usize, frames: usize) -> Vec<bool> {
    let (chunks, _) = stream(lanes, frames, Fec128Fault::None);
    let tx: Vec<bool> = chunks.iter().flat_map(|c| (0..32).map(move |i| (c[0] >> i) & 1 != 0)).collect();
    dp::fec::deprecode(&tx)
}

#[test]
fn the_block_aligner_finds_the_offset_of_a_stream_it_joins_in_the_middle() {
    assert_eq!((block_bits(false), block_bits(true), CODEWORD_BITS), (1584, 3168, 1584));
    for ol in [false, true] {
        let bits = plain_bits(if ol { 1 } else { 4 }, 3);
        let bb = block_bits(ol);
        assert_eq!(find_alignment(ol, &bits, 3, [0; 4]), Some(0));
        for off in [1usize, 7, 8, 129, 130, 1000, bb - 1] {
            assert_eq!(find_alignment(ol, &bits[off..], 2, [0; 4]), Some(bb - off), "one lane {ol}: joined {off} bits into a block");
        }
        // too few bits, and a stream that is not RS blocks
        assert_eq!(find_alignment(ol, &bits[..3 * bb - 1], 3, [0; 4]), None);
        let junk: Vec<bool> = (0..5 * bb).map(|i| (i * 7919 + i / 13) % 3 == 0).collect();
        assert_eq!(find_alignment(ol, &junk, 3, [0; 4]), None);
        // parse_block rejects a wrong length and gives the items back otherwise
        assert!(parse_block(ol, &bits[..bb - 1]).is_none());
        let items = parse_block(ol, &bits[..bb]).unwrap();
        assert_eq!(items.len(), if ol { 24 * 5 + 3 } else { 12 * 5 + 2 });
    }
}

#[test]
fn a_receiver_that_does_not_find_the_block_start_at_the_first_bit_reports_it() {
    for lanes in [4usize, 1] {
        let (chunks, _) = stream(lanes, 4, Fec128Fault::None);
        // the first 32 bits of every lane are missing: the first CDI of RS Block[0] is not the first bit
        let (rx, got) = run_rx(lanes, &chunks[1..]);
        let rules: BTreeSet<Rule> = rx.viol.iter().map(|v| v.0).collect();
        assert_eq!(rules, [Rule::RsBlockLayout].into_iter().collect(), "{lanes} lanes: {:?}", rx.viol);
        assert!(got.is_empty());
        // junk bits: no alignment at all, reported once
        let junk: Vec<[u32; 4]> = (0..400u32).map(|i| [i.wrapping_mul(2_654_435_761); 4]).collect();
        let (rx, _) = run_rx(lanes, &junk);
        assert_eq!(rx.viol.len(), 1, "{lanes} lanes: {:?}", rx.viol);
    }
}

/// Flip two adjacent bits in the middle of the parity symbol of block `k` of lane 0, in the pre-coded stream (two isolated errors after the pre-coding is removed).
fn damage_parity(chunks: &mut [[u32; 4]], k: usize) {
    let p = (k + 1) * 1584 - 16;
    chunks[p / 32][0] ^= 3 << (p % 32);
}

#[test]
fn the_aligner_needs_three_valid_blocks_not_two_and_not_four() {
    // block 2 has a wrong parity: two valid blocks are not an alignment, the stream is not accepted (a threshold of two would lock and report a parity error instead)
    let (mut chunks, _) = stream(4, 4, Fec128Fault::None);
    damage_parity(&mut chunks, 2);
    let (rx, _) = run_rx(4, &chunks);
    let rules: BTreeSet<Rule> = rx.viol.iter().map(|v| v.0).collect();
    assert_eq!(rules, [Rule::RsBlockLayout].into_iter().collect(), "{:?}", rx.viol);
    // block 3 has a wrong parity: blocks 0..2 are an alignment, block 3 is a parity error (a threshold of four would not lock)
    let (mut chunks, _) = stream(4, 4, Fec128Fault::None);
    damage_parity(&mut chunks, 3);
    let (rx, _) = run_rx(4, &chunks);
    let rules: BTreeSet<Rule> = rx.viol.iter().map(|v| v.0).collect();
    assert_eq!(rules, [Rule::RsParity128].into_iter().collect(), "{:?}", rx.viol);
}

#[test]
fn table_3_31_differs_from_the_zero_register_parity_by_one_constant_that_no_cdi_pad_or_few_bit_change_explains() {
    // The four lanes of Table 3-31 give parity = parity(zero registers) xor E with the same E on every lane (E = parity of 194 zero bytes with the registers preset to
    // TABLE_3_31_PRESET). The data of the table is the scrambler output (lane dependent), so the difference is not carried state of the previous bytes of the lane. By linearity
    // E is the parity of a bit pattern added to the data: no change of the 12 CDI bits and the 4 padded bits, and no change of one or two bits of the block, gives E.
    let want = [0x9b9b_83e2u32, 0x47ef_b23c, 0xf631_7d69, 0x2a45_4cb7];
    let e_of = |lane: u8| {
        let z = encode_frame(&Cfg::default(), &raw_cdi(), &frame_syms(lane, false));
        let z = z.iter().find_map(|i| if let Item::Par(p) = i { Some(*p) } else { None }).unwrap();
        z ^ want[usize::from(lane)]
    };
    let e = e_of(0);
    assert_ne!(e, 0);
    for lane in 1..4 {
        assert_eq!(e_of(lane), e, "lane {lane}");
    }
    // the parity (P3 P2 P1 P0) of a block with all data zero and one bit set at bit position p of the 1552 bits
    let col = |p: usize| {
        let mut bytes = vec![0u16; 194];
        bytes[p / 8] = 1 << (p % 8);
        u32::from_be_bytes(dp::fec128::parity(&bytes, [0; 4]))
    };
    let cols: Vec<u32> = (0..1552).map(col).collect();
    assert!(!cols.contains(&e));
    for (a, ca) in cols.iter().enumerate() {
        for cb in &cols[a + 1..] {
            assert_ne!(ca ^ cb, e);
        }
    }
    // CDI and padded bit positions: no combination of the 16 columns is E
    let pos: Vec<usize> = (0..12).map(|s| 129 * s).chain(1548..1552).collect();
    for m in 1u32..1 << 16 {
        let v = (0..16).filter(|i| m >> i & 1 != 0).fold(0u32, |v, i| v ^ cols[pos[i]]);
        assert_ne!(v, e, "mask {m:#x}");
    }
}
