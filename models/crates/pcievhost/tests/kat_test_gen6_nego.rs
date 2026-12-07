// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_gen6_nego.c`: Movement V Phases V + Y KAT (rate negotiation, lane reversal, width/rate degradation,
//! CXL alternate-protocol intersection). Same vectors, same expected values.

use pcievhost::gen6_nego::*;
use pcievhost::ltssm_rate::{gen_to_ts_rate, ts_rate_to_gen, TS_DATA_RATE_GEN5, TS_DATA_RATE_GEN6, TS_DATA_RATE_GEN7};

#[test]
fn test1_rate_negotiation_picks_slower_end_roundtrips_and_flit_iff_gen6_plus() {
    let n65 = gen6_negotiate_rate(TS_DATA_RATE_GEN6, TS_DATA_RATE_GEN5);
    let n67 = gen6_negotiate_rate(TS_DATA_RATE_GEN6, TS_DATA_RATE_GEN7);
    let n77 = gen6_negotiate_rate(TS_DATA_RATE_GEN7, TS_DATA_RATE_GEN7);
    let rt6 = gen_to_ts_rate(ts_rate_to_gen(TS_DATA_RATE_GEN6)) == TS_DATA_RATE_GEN6;
    let rt7 = gen_to_ts_rate(ts_rate_to_gen(TS_DATA_RATE_GEN7)) == TS_DATA_RATE_GEN7;
    assert_eq!(n65, TS_DATA_RATE_GEN5);
    assert_eq!(n67, TS_DATA_RATE_GEN6);
    assert_eq!(n77, TS_DATA_RATE_GEN7);
    assert!(rt6 && rt7);
    assert_eq!(gen6_is_flit_mode(TS_DATA_RATE_GEN5), 0);
    assert_ne!(gen6_is_flit_mode(TS_DATA_RATE_GEN6), 0);
    assert_ne!(gen6_is_flit_mode(TS_DATA_RATE_GEN7), 0);
}

#[test]
fn test2_lane_reversal_involutive_and_deskews_byte_exact() {
    let width = 16;
    for l in 0..width {
        assert_eq!(gen6_lane_reverse_map(gen6_lane_reverse_map(l, width), width), l);
    }
    let mut inp = [0u8; 16];
    for (i, b) in inp.iter_mut().enumerate() {
        *b = (i * 7 + 1) as u8;
    }
    let mut rev = [0u8; 16];
    let mut id = [0u8; 16];
    gen6_lane_deskew(&inp, &mut rev, 16, 1);
    gen6_lane_deskew(&inp, &mut id, 16, 0);
    for i in 0..16 {
        assert_eq!(rev[i], inp[15 - i]);
        assert_eq!(id[i], inp[i]);
    }
}

#[test]
fn test3_width_drops_to_best_valid_and_rate_downshifts_one_gen() {
    let want = Gen6LinkConfig { width: 16, ts_rate: TS_DATA_RATE_GEN6 };
    let full = gen6_degrade(want, 0xFFFF, 1); // all 16 ok, sustainable
    let half = gen6_degrade(want, 0x00FF, 1); // only low 8 ok
    let slow = gen6_degrade(want, 0xFFFF, 0); // rate not sustainable
    let one = gen6_degrade(want, 0x0001, 1); // only lane 0
    assert!(full.width == 16 && full.ts_rate == TS_DATA_RATE_GEN6);
    assert!(half.width == 8 && half.ts_rate == TS_DATA_RATE_GEN6);
    assert!(slow.width == 16 && slow.ts_rate == TS_DATA_RATE_GEN5);
    assert_eq!(one.width, 1);
}

#[test]
fn test4_cxl_enabled_iff_both_offer_it_else_pcie_fallback() {
    let both = gen6_alt_proto_negotiate(ALTP_PCIE | ALTP_CXL_ALL, ALTP_PCIE | ALTP_CXL_ALL);
    let pcie = gen6_alt_proto_negotiate(ALTP_PCIE | ALTP_CXL_ALL, ALTP_PCIE);
    let part = gen6_alt_proto_negotiate(ALTP_CXL_IO | ALTP_CXL_CACHE, ALTP_CXL_IO | ALTP_CXL_MEM);
    assert_ne!(gen6_cxl_enabled(both), 0);
    assert_ne!(both & ALTP_CXL_MEM, 0);
    assert_ne!(both & ALTP_CXL_IO, 0);
    assert_eq!(gen6_cxl_enabled(pcie), 0);
    assert_eq!(pcie, ALTP_PCIE);
    assert_ne!(gen6_cxl_enabled(part), 0);
    assert_ne!(part & ALTP_CXL_IO, 0);
    assert_eq!(part & ALTP_CXL_MEM, 0);
}
