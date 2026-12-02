// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Interlaced video (DP2 2.2.4.2, Table 2-6 bits 2:1, Table 2-94 MISC1 bit 0): clean odd and even frames, the field reconstruction, and the exact line-count limits.

mod ilace_neg;

use dp::Rule;
use dp::ml::{MlFault, Video, pixel};
use ilace_neg::{rules, run, video};

#[test]
fn the_msa_timing_of_the_specification_examples() {
    // Figure 2-20 / the text: 25 lines per frame, 18 active -> Vertical Total 12, VHeight 9, MISC1 bit 0 clear; Figure 2-21: 26 lines -> Vertical Total 13, MISC1 bit 0 set
    let odd = video(25, 9);
    assert_eq!((odd.vtotal, odd.vh, odd.misc1 & 1), (12, 9, 0));
    let even = video(26, 9);
    assert_eq!((even.vtotal, even.vh, even.misc1 & 1), (13, 9, 1));
}

fn clean(interlace: u8, frame_lines: u16) {
    let l = run(interlace, video(frame_lines, 9), MlFault::None, 20);
    assert!(l.chk.viol.is_empty(), "{:?}", l.chk.viol.iter().map(|v| format!("{} {}", v.rule.id(), v.msg)).collect::<Vec<_>>());
    let f = &l.chk.rx.frames;
    assert!(f.len() >= 8, "{} fields", f.len());
    // the fields alternate top, bottom, ... and field f carries the frame lines 2 k + f
    for (i, fr) in f.iter().enumerate() {
        assert_eq!(fr.field, Some((i % 2) as u8), "field {i}");
        assert_eq!(fr.rows.len(), 9);
        for (k, row) in fr.rows.iter().enumerate() {
            for (x, px) in row.iter().enumerate() {
                assert_eq!(*px, pixel(x, 2 * k + i % 2), "field {i} row {k} x {x}");
            }
        }
    }
}

#[test]
fn an_odd_frame_is_top_12_plus_bottom_13() {
    clean(1, 25);
}

#[test]
fn an_even_frame_is_13_plus_13() {
    clean(2, 26);
}

#[test]
fn progressive_video_is_unchanged() {
    let l = run(0, Video::default(), MlFault::None, 8);
    assert!(l.chk.viol.is_empty());
    assert!(l.chk.rx.frames.iter().all(|f| f.field.is_none()));
}

#[test]
fn each_interlace_defect_is_its_own_rule() {
    let r = |v: Video, i: u8, f: MlFault| rules(i, v, f).into_iter().map(|x| x.id()).collect::<Vec<_>>();
    assert_eq!(r(video(25, 9), 1, MlFault::IlaceFlagDrop), ["DP-I1"]);
    assert_eq!(r(video(25, 9), 1, MlFault::FieldIdStuck), ["DP-I2"]);
    assert_eq!(r(Video::default(), 0, MlFault::ProgFieldId), ["DP-I2"]);
    assert_eq!(r(video(25, 9), 1, MlFault::FieldLinesLong), ["DP-I3"]);
    assert_eq!(r(video(26, 9), 2, MlFault::FieldLinesLong), ["DP-I3"]);
}

#[test]
fn misc1_bit_0_must_match_the_parity_of_the_frame() {
    // an odd frame (bottom field 13 lines) announced as even in MISC1 bit 0, and the reverse
    let mut v = video(25, 9);
    v.misc1 |= 1;
    assert_eq!(rules(1, v, MlFault::None).into_iter().map(|x| x.id()).collect::<Vec<_>>(), ["DP-I3"]);
    let mut v = video(26, 9);
    v.misc1 &= !1;
    assert_eq!(rules(2, v, MlFault::None).into_iter().map(|x| x.id()).collect::<Vec<_>>(), ["DP-I3"]);
}

#[test]
fn stereo_attribute_and_misc1_bit_0_in_progressive_video() {
    // interlaced: stereo bits 2:1 of MISC1 (01b, 10b, 11b) are all reported, bit 0 and the other bits are not
    for m in [2u8, 4, 6] {
        let mut v = video(25, 9);
        v.misc1 |= m;
        assert_eq!(rules(1, v, MlFault::None), [Rule::InterlaceMsa].into_iter().collect(), "MISC1 {m:02x}");
    }
    // progressive: MISC1 bit 0 set (defined here)
    let v = Video { misc1: 1, ..Default::default() };
    assert_eq!(rules(0, v, MlFault::None), [Rule::InterlaceMsa].into_iter().collect());
    // progressive with the stereo bits is legal (frame sequential 3D, Table 2-94)
    let v = Video { misc1: 2, ..Default::default() };
    assert!(rules(0, v, MlFault::None).is_empty());
}

#[test]
fn the_field_blanking_limits_are_exact() {
    // VHeight 9, Vertical Total 12: the top field has 3 blanking lines and the bottom field 4 (odd frame): one line more or fewer in either field is a violation, none is not
    for (i, f, v) in [(1u8, 25u16, 9u16), (2, 26, 9)] {
        let go = |e: [i32; 2]| ilace_neg::run_x(i, video(f, v), MlFault::None, e, 20).chk.rules();
        assert!(go([0, 0]).is_empty(), "{f} lines");
        for e in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
            assert!(go(e).contains(&Rule::FieldLines), "{f} lines per frame, {e:?}");
        }
    }
    // the smallest legal timing: one blanking line in the top field (the MSA needs VStart + VHeight <= Vertical Total)
    let v = Video { vh: 4, vtotal: 5, vstart: 1, misc1: 1, ..Default::default() };
    let r = ilace_neg::run_x(2, v, MlFault::None, [0, 0], 20).chk.rules();
    assert!(r.is_empty(), "{r:?}");
}
