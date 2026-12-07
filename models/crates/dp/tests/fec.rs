// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! FEC known answers and round trips: the RS(254,250) test vectors (DP2 Table 3-12), the RS(198,194) test vectors (Table 3-24), the pre-coding example (Figure 3-46), the parity
//! byte split (Tables 3-14, 3-15), the CD_ADJ code (Tables 3-16, 3-17), the control link symbol sequences (Table 3-18) and the decoder with its error counters (3.5.3.3).

use dp::c8b10b::{self, Rd};
use dp::fec::*;

fn p3210(p: [u16; 4]) -> [u16; 4] {
    [p[3], p[2], p[1], p[0]]
}

#[test]
fn rs254_generator_and_test_vectors() {
    assert_eq!(RS254.g, [64, 120, 54, 15], "G(x) = x^4 + 15 x^3 + 54 x^2 + 120 x + 64 (3.5.1.5.3)");
    let mut tv1 = vec![0u16; 250];
    tv1[249] = 1;
    assert_eq!(p3210(RS254.parity(&tv1)), [15, 54, 120, 64]);
    let mut tv2 = vec![0u16; 250];
    tv2[0] = 1;
    assert_eq!(p3210(RS254.parity(&tv2)), [40, 447, 252, 362]);
    let tv3: Vec<u16> = (1..=250).collect();
    assert_eq!(p3210(RS254.parity(&tv3)), [77, 905, 863, 96]);
    let tv4: Vec<u16> = (251..=500).collect();
    assert_eq!(p3210(RS254.parity(&tv4)), [311, 356, 836, 536]);
}

#[test]
fn rs198_generator_and_test_vectors() {
    assert_eq!(RS198.g, [64, 120, 54, 15], "G(x) of 3.5.2.11");
    let mut tv1 = vec![0u16; 194];
    tv1[193] = 1;
    assert_eq!(p3210(RS198.parity(&tv1)), [15, 54, 120, 64]);
    let mut tv2 = vec![0u16; 194];
    tv2[0] = 1;
    assert_eq!(p3210(RS198.parity(&tv2)), [34, 67, 164, 196]);
    let tv3: Vec<u16> = (1..=194).collect();
    assert_eq!(p3210(RS198.parity(&tv3)), [6, 41, 69, 169]);
    let tv4: Vec<u16> = (1..=194).rev().collect();
    assert_eq!(p3210(RS198.parity(&tv4)), [182, 107, 231, 249]);
}

#[test]
fn precoding_matches_figure_3_46() {
    let a: Vec<bool> = "101101001110101".chars().map(|c| c == '1').collect();
    let btx = precode(&a);
    let want: Vec<bool> = "110110001011001".chars().map(|c| c == '1').collect();
    assert_eq!(btx, want);
    assert_eq!(deprecode(&btx), a);
    // arx of the figure's received row (brx = 1 1 0 0 0 1 1 1 0 1 0 1 0 0 1) with the burst of errors turned into two isolated ones
    let brx: Vec<bool> = "110001110101001".chars().map(|c| c == '1').collect();
    let arx: Vec<bool> = "101001001111101".chars().map(|c| c == '1').collect();
    assert_eq!(deprecode(&brx), arx);
}

fn gen_ll(lanes: usize, blocks: usize, seed: u32) -> Vec<Vec<(u8, bool)>> {
    let n = ll_per_block(lanes) * blocks;
    let mut s = seed;
    (0..lanes)
        .map(|_| {
            (0..n)
                .map(|_| {
                    s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                    let d = (s >> 16) as u8;
                    // a few control symbols (never K28.1, which is the parity marker)
                    if (s >> 8) & 63 == 0 { (K23_7, true) } else { (d, false) }
                })
                .collect()
        })
        .collect()
}

#[test]
fn symbols_are_bit_reversed_code_groups() {
    assert_eq!(sym10(0b1000000000), 1);
    assert_eq!(sym10(0b0000000001), 0b1000000000);
    assert_eq!(sym10(sym10(0x155)), 0x155);
}

#[test]
fn cd_adj_restores_the_running_disparity_and_follows_table_3_16() {
    // Table 3-16 spot checks
    assert_eq!(cd_adj(0b0000, Rd::Plus, Rd::Plus), c8b10b::encode(1 << 5 | 3, false, Rd::Plus).unwrap().0); // D3.1
    assert_eq!(cd_adj(0b0100, Rd::Minus, Rd::Plus), c8b10b::encode(3 << 5 | 2, false, Rd::Plus).unwrap().0); // D2.3+
    assert_eq!(cd_adj(0b1011, Rd::Plus, Rd::Minus), c8b10b::encode(4 << 5 | 12, false, Rd::Minus).unwrap().0); // D12.4-
    assert_eq!(cd_adj(0b1111, Rd::Minus, Rd::Plus), c8b10b::encode(7 << 5 | 12, false, Rd::Plus).unwrap().0); // D12.7+
    assert_eq!(cd_adj(0b0111, Rd::Plus, Rd::Plus), c8b10b::encode(2 << 5 | 12, false, Rd::Plus).unwrap().0); // D12.2
    for e in 0..16u8 {
        for (l, p) in [(Rd::Plus, Rd::Plus), (Rd::Minus, Rd::Plus), (Rd::Minus, Rd::Minus), (Rd::Plus, Rd::Minus)] {
            let g = cd_adj(e, l, p);
            // starting at the disparity after the parity codes, the CD_ADJ ends at the disparity after the LL codes
            let (d, k) = match c8b10b::decode(g, p) {
                (c8b10b::Dec::Ok { d, k }, nr) => {
                    assert_eq!(nr, l, "extra {e:04b} case {l:?}/{p:?}: the disparity after CD_ADJ");
                    (d, k)
                }
                other => panic!("{other:?}"),
            };
            assert!(!k && d != 0);
            assert_eq!(cd_adj_extra(g, l, p), Some(e));
        }
    }
}

#[test]
fn parity_split_round_trips_every_bit() {
    // every parity bit of the E and O encoders is carried exactly once (Tables 3-14, 3-15); decode_block recovers them from the codes
    for lanes in [1usize, 2] {
        let ll = gen_ll(lanes, 1, 7 + lanes as u32);
        let codes: Vec<Vec<u16>> = encode_lane_codes(lanes, &ll);
        let refs: Vec<&[u16]> = codes.iter().map(|c| &c[..]).collect();
        let rds = rd_after_codes(&codes);
        let par = encode_block(&refs, &rds);
        let pr: Vec<&[u16]> = par.iter().map(|p| &p[..]).collect();
        let d = decode_block(&refs, &pr, &rds);
        assert!(d.ok);
        assert!(d.counters.iter().all(|c| *c == Counters::default()), "clean block, counters {:?}", d.counters);
        assert_eq!(par[0].len(), par_per_block(lanes));
    }
}

fn encode_lane_codes(lanes: usize, ll: &[Vec<(u8, bool)>]) -> Vec<Vec<u16>> {
    (0..lanes)
        .map(|l| {
            let mut rd = Rd::Minus;
            ll[l]
                .iter()
                .map(|&(d, k)| {
                    let (g, nr) = c8b10b::encode(d, k, rd).unwrap();
                    rd = nr;
                    g
                })
                .collect()
        })
        .collect()
}

fn rd_after_codes(codes: &[Vec<u16>]) -> Vec<Rd> {
    codes
        .iter()
        .map(|c| {
            let mut rd = Rd::Minus;
            for &g in c {
                rd = c8b10b::decode(g, rd).1;
            }
            rd
        })
        .collect()
}

#[test]
fn decoder_corrects_up_to_two_symbols_and_counts_them() {
    for lanes in [2usize, 1] {
        let ll = gen_ll(lanes, 1, 99);
        let codes = encode_lane_codes(lanes, &ll);
        let refs: Vec<&[u16]> = codes.iter().map(|c| &c[..]).collect();
        let rds = rd_after_codes(&codes);
        let par = encode_block(&refs, &rds);
        let pr: Vec<&[u16]> = par.iter().map(|p| &p[..]).collect();

        // two errors in the same RS block (positions 10 and 20 of lane 0: both even, encoder E on lane 0; on one lane the codes 20 and 40)
        let mut bad = codes.clone();
        let (p1, p2) = if lanes == 2 { (10, 20) } else { (20, 40) };
        bad[0][p1] ^= 0b0000000101;
        bad[0][p2] ^= 0b1000000000;
        let br: Vec<&[u16]> = bad.iter().map(|c| &c[..]).collect();
        let d = decode_block(&br, &pr, &rds);
        assert!(d.ok, "{lanes} lanes");
        assert_eq!(d.ll, codes, "{lanes} lanes: corrected");
        assert_eq!(d.counters[0].corrected_bit, 3);
        assert_eq!(d.counters[0].corrected_block, 1);
        assert_eq!(d.counters[0].uncorrected_block, 0);

        // three errors in one RS block: uncorrectable (or, rarely, miscorrected: pick a pattern known to fail)
        let mut bad3 = codes.clone();
        for p in [p1, p2, p2 + 2 * 7] {
            bad3[0][p] ^= 0b0000100001;
        }
        let b3: Vec<&[u16]> = bad3.iter().map(|c| &c[..]).collect();
        let d3 = decode_block(&b3, &pr, &rds);
        assert!(!d3.ok, "{lanes} lanes: three symbol errors are not correctable");
        assert_eq!(d3.counters[0].uncorrected_block, 1);

        // an error in a parity code: counted as a parity block error, the data stay
        let mut parbad: Vec<Vec<u16>> = par.clone();
        parbad[0][1] = c8b10b::encode(0x5a, false, Rd::Minus).unwrap().0; // a valid code with another value, possibly in the wrong column
        let pb: Vec<&[u16]> = parbad.iter().map(|p| &p[..]).collect();
        let dp_ = decode_block(&refs, &pb, &rds);
        assert_eq!(dp_.ll, codes);
        assert!(dp_.counters.iter().map(|c| c.parity_block).sum::<u16>() >= 1 || !dp_.ok);
    }
}

#[test]
fn the_two_way_interleave_spreads_a_lane_burst_over_both_decoders() {
    // four consecutive errors on lane 0 hit two even and two odd symbols of each of the two RS blocks: both decoders correct two symbols
    let ll = gen_ll(2, 1, 5);
    let codes = encode_lane_codes(2, &ll);
    let refs: Vec<&[u16]> = codes.iter().map(|c| &c[..]).collect();
    let rds = rd_after_codes(&codes);
    let par = encode_block(&refs, &rds);
    let pr: Vec<&[u16]> = par.iter().map(|p| &p[..]).collect();
    let mut bad = codes.clone();
    for g in &mut bad[0][100..104] {
        *g ^= 0x2a5;
    }
    let br: Vec<&[u16]> = bad.iter().map(|c| &c[..]).collect();
    let d = decode_block(&br, &pr, &rds);
    assert!(d.ok);
    assert_eq!(d.ll, codes);
    assert_eq!(d.counters[0].corrected_block, 1, "one lane-0 block error however many symbols");
    assert_eq!(d.counters[1].corrected_block, 0);
    assert_eq!(d.counters[0].corrected_bit, 4 * 0x2a5u32.count_ones() as u16);
}

#[test]
fn counters_saturate_at_15_bits() {
    let mut c = Counters { uncorrected_block: 0x7ffe, ..Default::default() };
    sat15(&mut c.uncorrected_block, 1);
    assert_eq!(c.uncorrected_block, 0x7fff);
    sat15(&mut c.uncorrected_block, 5);
    assert_eq!(c.uncorrected_block, 0x7fff, "the maximum count is retained (DP2 Table 2-185, 00281h)");
}

#[test]
fn control_symbol_sequences_of_table_3_18() {
    assert_eq!(sequence(true, 4), [K28_1, K30_7, K30_7, K30_7, K23_7, K23_7, K28_1]);
    assert_eq!(sequence(false, 2), [K28_1, K23_7, K23_7, K23_7, K30_7, K30_7, K28_1]);
    assert_eq!(sequence(true, 1), [K28_1, K30_7, K30_7, K30_7, K23_7, K23_7, K28_1, K30_7, K30_7, K28_1, K23_7, K23_7, K28_1]);
    assert_eq!(sequence(false, 1), [K28_1, K23_7, K23_7, K23_7, K30_7, K30_7, K28_1, K23_7, K23_7, K28_1, K30_7, K30_7, K28_1]);
    for l in [1usize, 2, 4] {
        assert_eq!(sequence(true, l).len(), par_per_block(l) + 1, "6 FEC_PARITY_PH + FEC_PM (12 + 1 on one lane)");
    }
}

#[test]
fn a_full_pm_interval_is_65537_codes_per_lane() {
    for lanes in [4usize, 1] {
        let per = blocks_per_pm(lanes);
        let ll = gen_ll(lanes, per, 3);
        let mut rd = vec![Rd::Minus; lanes];
        let s = build_stream(lanes, &ll, true, false, &mut rd, FecFault::None);
        // EN sequence (7 / 13 symbols, the last K28.1 is the FEC_PM) + the blocks + the PM that ends the interval
        let blk = ll_per_block(lanes) + par_per_block(lanes);
        assert_eq!(s[0].len(), sequence(true, lanes).len() + per * blk + 1);
        assert_eq!(per * blk + 1, 65537, "every 65537th 8b/10b code (Table 3-13)");
    }
}
