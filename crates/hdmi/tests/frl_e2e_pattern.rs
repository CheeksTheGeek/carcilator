// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The error patterns the end-to-end testbench (`rtl/hdmi2_ref/frl_src.sv`, +FAULT=11 and +FAULT=40) injects, checked against the Rust Reed-Solomon corrector: RS(255,251) miscorrects
//! about half of the random 3 error patterns, so the uncorrectable pattern of the testbench is a FIXED one that is proved uncorrectable here (the SV XORs 1, 2, 3 into the low bytes of
//! the characters 0, 2, 8 (4 lanes) / 0, 2, 4 (3 lanes) of Super Block 3: three symbols of RS block 0 of Character Block 0).

use hdmi::frl::lanes::{Lanes, SB_PAYLOAD};
use hdmi::frl::packet::{map, ty};
use hdmi::frl::superblock;

#[test]
fn the_fixed_uncorrectable_pattern_of_the_testbench_is_uncorrectable_and_the_single_character_error_is_corrected() {
    let payload = vec![map(ty::GAP, 1); SB_PAYLOAD];
    for (lanes, ks) in [(Lanes::L4, [0usize, 2, 8]), (Lanes::L3, [0, 2, 4])] {
        let good = superblock::build(lanes, &payload);
        // the three bytes are in one RS block
        for &k in &ks {
            assert_eq!(superblock::rs_block(lanes, k, false), 0);
        }
        let mut bad = good.clone();
        for (i, &k) in ks.iter().enumerate() {
            bad[k] ^= (i as u16) + 1;
        }
        let d = superblock::extract(lanes, &bad);
        assert!(d.uncorrectable, "{lanes:?}: XOR 1, 2, 3 into three symbols of one RS block must be uncorrectable");
        // one wrong character (+FAULT=40): two symbols in two RS blocks
        let mut one = good.clone();
        one[300] ^= 0xA5C3;
        let d = superblock::extract(lanes, &one);
        assert!(!d.uncorrectable && d.corrected == 2 && d.payload == payload);
    }
}
