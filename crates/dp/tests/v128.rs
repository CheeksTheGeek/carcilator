// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 128b/132b video mapping: clean frames, every fault, the 1 % limits at their boundaries.

mod v128neg;

use dp::Rule;
use dp::v128::*;
use std::collections::BTreeSet;
use v128neg::*;

fn none() -> BTreeSet<Rule> {
    BTreeSet::new()
}

#[test]
fn a_clean_frame_reports_nothing_for_several_slot_counts() {
    for slots in [8usize, 30, 32, 63, 64] {
        let cfg = Cfg { slots, ..Default::default() };
        assert_eq!(run(Fault::None, cfg), none(), "{slots} slots");
    }
}

#[test]
fn the_frame_has_an_llcp_and_1024_mtps() {
    let f = link_frame(&Cfg::default(), true);
    assert_eq!(f.len(), 4 + 1024 * 64);
    assert_eq!(f[0], C::Ctl(ctl::LLCP_MARKER));
    assert_eq!(f[1], C::Data([1; 4]), "ACT in bit 0");
    // the stream starts right after the LLCP with BE
    assert_eq!(f[4], C::Ctl(ctl::BE));
}

#[test]
fn pixel_symbols_are_packed_as_figure_2_107() {
    let c = frame_cycles(&Cfg::default());
    // line 0: BE, then lane 0 byte stream of pixels 0, 4, 8, ..: R0 G0 B0 R4 | G4 B4 R8 G8 ...
    let C::Data(w) = c[1] else { panic!() };
    let p0 = pixel(0, 0);
    let p4 = pixel(4, 0);
    assert_eq!(w[0].to_le_bytes(), [p0[0], p0[1], p0[2], p4[0]]);
    let C::Data(w2) = c[2] else { panic!() };
    assert_eq!(w2[0].to_le_bytes(), [p4[1], p4[2], pixel(8, 0)[0], pixel(8, 0)[1]]);
}

#[test]
fn the_one_percent_limits_are_exact() {
    // the stream carries 100 MHz; the deviation is judged relative to the expected value: 1.0 % exactly is accepted, one Hz more is not
    let cfg = Cfg { pixel_rate_hz: 100_000_000, ..Default::default() };
    let c = link_frame(&cfg, false);
    assert!(check_frame(&c, cfg.slots, 101_010_101, cfg.audio_fs_hz).is_empty());
    assert!(!check_frame(&c, cfg.slots, 101_010_102, cfg.audio_fs_hz).is_empty());
    assert!(check_frame(&c, cfg.slots, 99_009_901, cfg.audio_fs_hz).is_empty());
    assert!(!check_frame(&c, cfg.slots, 99_009_900, cfg.audio_fs_hz).is_empty());
}

#[test]
fn faults_report_their_own_rule() {
    for (f, r) in [(Fault::NoBs, Rule::PixelPacking128), (Fault::VfreqOff, Rule::FreqAccuracy128)] {
        assert_eq!(run(f, Cfg::default()), [r].into_iter().collect(), "{f:?}");
    }
}
