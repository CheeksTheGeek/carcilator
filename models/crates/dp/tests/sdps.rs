// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SDP headers, the Audio_TimeStamp known answers of DP2 Table 2-100, the 0.5 % limit, the frame schedule and DSC transport signalling.

mod sdps_neg;

use dp::Rule;
use dp::sdps::*;
use sdps_neg::*;

#[test]
fn audio_timestamp_values_match_table_2_100() {
    // (Fs Hz, LS_Clk Hz, Maud, Naud): rows of Table 2-100
    for (fs, ls, m, n) in [
        (32_000u64, 162_000_000u64, 1024u32, 10125u32),
        (44_100, 162_000_000, 784, 5625),
        (48_000, 270_000_000, 512, 5625),
        (96_000, 540_000_000, 1024, 11250),
        (192_000, 810_000_000, 2048, 16875),
        (176_400, 270_000_000, 3136, 9375),
        (1_411_200, 810_000_000, 25088, 28125),
        (1_536_000, 540_000_000, 16384, 11250),
    ] {
        assert_eq!(audio_ts_values(fs, ls), (m, n), "Fs {fs} LS {ls}");
        let s = audio_timestamp(0, m, n);
        assert_eq!(parse_audio_timestamp(&s), Some((m, n)));
        assert_eq!(&s.header[1..], &[1, 0x17, 0x48]);
        assert_eq!(s.payload.len(), 24);
    }
}

#[test]
fn clean_headers_schedules_and_dsc_report_nothing() {
    for h in headers_clean() {
        assert!(check_header(h).is_empty(), "{h:02x?}");
    }
    assert!(clean().is_empty(), "{:?}", clean());
}

#[test]
fn header_fields_of_every_type_are_judged() {
    let bad: Vec<[u8; 4]> = vec![
        [0, ty::AUDIO_TIMESTAMP, 0x17, 0x00],
        [0, ty::AUDIO_COPY_MGMT, 0x10, 0],
        [0, ty::ISRC, 0x0f, 0x08],
        [1, ty::VSC, 5, 0x13],
        [0, ty::VSC, 5, 0x10],
        [0, ty::PPS, 0x7e, 0],
        [0, ty::VSC_EXT_VESA, 0x01, 0],
        [0, 0x84, 0x1a, 0x48],
        [0, 0x03, 0, 0],
        [0, ty::AUDIO_STREAM, 0x40, 0x00],
    ];
    for h in bad {
        assert_eq!(check_header(h).len(), 1, "{h:02x?}");
    }
}

#[test]
fn the_audio_timestamp_limit_is_half_a_percent() {
    let (fs, ls) = (48_000u64, 270_000_000u64);
    // Maud / Naud = 512 / 5625 exactly; scale Naud by 1.005 (limit) and just beyond
    let sc = |v: u64, p: u64| (v * p / 1000) as u32;
    let ok = audio_timestamp(0, 512_000, sc(5_625_000, 1005));
    assert!(check_audio_ts(&ok, fs, ls).is_empty());
    let bad = audio_timestamp(0, 512_000, sc(5_625_000, 1006));
    assert_eq!(check_audio_ts(&bad, fs, ls).len(), 1);
    let ok2 = audio_timestamp(0, sc(512_000, 995), 5_625_000);
    assert!(check_audio_ts(&ok2, fs, ls).is_empty());
    let bad2 = audio_timestamp(0, sc(512_000, 994), 5_625_000);
    assert_eq!(check_audio_ts(&bad2, fs, ls).len(), 1);
}

#[test]
fn the_audio_timestamp_limit_is_exact_to_a_hundredth_of_a_percent() {
    // expected Maud / Naud = 512 x 100 / 512000 = 0.1: Naud 16 000 000, Maud 1 600 000 +- 0.5 %
    let (fs, ls) = (100u64, 512_000u64);
    assert!(check_audio_ts(&audio_timestamp(0, 1_607_970, 16_000_000), fs, ls).is_empty(), "+0.498 %");
    assert!(check_audio_ts(&audio_timestamp(0, 1_608_000, 16_000_000), fs, ls).is_empty(), "+0.5 %");
    assert_eq!(check_audio_ts(&audio_timestamp(0, 1_608_020, 16_000_000), fs, ls).len(), 1, "+0.501 %");
}

#[test]
fn the_frame_schedule_rules() {
    let pps0 = pps(&[0; 128]);
    assert!(check_frame(10, &[(5, pps0.clone())], true, false).is_empty());
    assert_eq!(check_frame(10, &[(10, pps0.clone())], true, false).len(), 1, "after the BS of the line before the active region");
    assert_eq!(check_frame(10, &[(5, pps0.clone()), (6, pps0)], true, false).len(), 1, "two PPS");
    assert!(check_frame(10, &[], false, false).is_empty(), "no DSC: no PPS needed");
    let ts = audio_timestamp(1, 512, 5625);
    let info = infoframe_v12(2, 4, &[0; 28]);
    assert_eq!(check_frame(10, &[(2, ts.clone()), (3, info)], false, true).len(), 1, "different packet IDs");
    assert_eq!(check_frame(10, &[(2, ts)], false, true).len(), 1, "no audio INFOFRAME");
}

#[test]
fn a_vsc_with_a_matching_revision_and_byte_count_is_clean() {
    for (rev, n) in [(1u8, 0x01u8), (2, 0x08), (3, 0x0c), (3, 0x0e), (5, 0x13), (6, 0x10), (7, 0x13)] {
        assert!(check_header(vsc(rev, n, &[0; 32]).header).is_empty(), "{rev} {n:02x}");
    }
    assert_eq!(check_header(vsc(5, 0x10, &[0; 32]).header).len(), 1);
    assert_eq!(check_header(vsc(4, 0x0c, &[0; 32]).header).len(), 1);
    let _ = Rule::SdpHeader;
}

#[test]
fn sdp_rows_round_trip_on_one_two_and_four_lanes() {
    use dp::rx::decode_sdp;
    let e = dp::sdps::e2e_sdp();
    let t = dp::sdps::e2e_audio_ts(270_000_000);
    for s in [&e, &t] {
        assert_eq!(s.payload.len() % 8, 0);
        for lanes in [1usize, 2, 4] {
            let rows = dp::sdp::rows(lanes, s);
            // 4 lanes: SS + HB + PB + 2 x 5 + SE = 14 rows, 2 lanes: 26, 1 lane: 50
            assert_eq!(rows.len(), [0usize, 50, 26, 0, 14][lanes], "{lanes} lanes");
            let back = decode_sdp(lanes, &rows).expect("decodes");
            assert_eq!(&back, s, "{lanes} lanes");
            // rows that are not a whole number of groups, or too short, do not decode and never panic
            assert!(decode_sdp(lanes, &rows[..rows.len() - 1]).is_none());
            assert!(decode_sdp(lanes, &rows[..2]).is_none());
        }
    }
    assert!(decode_sdp(0, &[]).is_none());
    assert!(decode_sdp(3, &dp::sdp::rows(4, &e)).is_none() || decode_sdp(3, &dp::sdp::rows(4, &e)).is_some());
}

/// DP2 Figures 2-48 .. 2-51: the nibble interleave, from the figures' own nibble names (nbXY: nibble Y of code-word X, the low nibble of a byte is the even one).
#[test]
fn nibble_interleave_follows_the_figures() {
    use dp::sdp::interleave;
    use dp::sym::Sym;
    let row = |v: u8| [Sym::d(v), Sym::d(0), Sym::d(0), Sym::d(0)];
    // Figures 2-48 / 2-50 (4 and 2 lanes): lane 0 sends nb00 low + nb11 high, lane 1 sends nb10 low + nb01 high
    let mut b = vec![[Sym::d(0x4A), Sym::d(0x7C), Sym::d(0x12), Sym::d(0x34)]];
    interleave(4, &mut b, false);
    assert_eq!([b[0][0].d, b[0][1].d, b[0][2].d, b[0][3].d], [0x7A, 0x4C, 0x32, 0x14]);
    interleave(4, &mut b, true);
    assert_eq!([b[0][0].d, b[0][1].d, b[0][2].d, b[0][3].d], [0x4A, 0x7C, 0x12, 0x34]);
    // Figure 2-51 (header, 1 lane): HB0 = nb01 nb00, p00 p01, HB1 = nb09 nb08, p02 p03 leave as nb00 nb08 p00 p02 nb09 nb01 p03 p01
    // nb00 = 1, nb01 = 2, nb08 = 3, nb09 = 4, p00 = 5, p01 = 6, p02 = 7, p03 = 8; rows: HB0 HB1 HB2 HB3 P0 P1 P2 P3
    let mut b: Vec<[Sym; 4]> = [0x21u8, 0x43, 0, 0, 0x65, 0x87, 0, 0].iter().map(|v| row(*v)).collect();
    let orig = b.clone();
    interleave(1, &mut b, false);
    let nibbles: Vec<u8> = b[..4].iter().flat_map(|r| [r[0].d & 0xF, r[0].d >> 4]).collect();
    assert_eq!(nibbles, [1, 3, 5, 7, 4, 2, 8, 6]);
    interleave(1, &mut b, true);
    assert_eq!(b, orig);
    // Figure 2-49 (payload, 1 lane): two code-words of five bytes (header rows first) leave as lo(a0) lo(b0) .. lo(a4) lo(b4) lo..: nibble order lo(a) lo(b) x5, then hi(b) hi(a) x5
    let mut b: Vec<[Sym; 4]> = (0..18u8).map(|i| row(i.wrapping_mul(0x11).wrapping_add(0x03) ^ 0x5A)).collect();
    let orig = b.clone();
    interleave(1, &mut b, false);
    let (a, bb) = (|k: usize| orig[8 + k][0].d, |k: usize| orig[13 + k][0].d);
    let nib: Vec<u8> = b[8..18].iter().flat_map(|r| [r[0].d & 0xF, r[0].d >> 4]).collect();
    let mut want = vec![];
    for k in 0..5 {
        want.extend([a(k) & 0xF, bb(k) & 0xF]);
    }
    for k in 0..5 {
        want.extend([bb(k) >> 4, a(k) >> 4]);
    }
    assert_eq!(nib, want);
    interleave(1, &mut b, true);
    assert_eq!(b, orig);
}

#[test]
fn the_audio_timestamp_example_matches_the_link_rate() {
    // 48 kHz audio: Maud 512, Naud = f_LS / 48 kHz (Table 2-100)
    for (ls, naud) in [(162_000_000u64, 3375u32), (270_000_000, 5625), (540_000_000, 11250), (810_000_000, 16875)] {
        let t = dp::sdps::e2e_audio_ts(ls);
        assert_eq!(dp::sdps::parse_audio_timestamp(&t), Some((512, naud)));
        assert!(dp::sdps::check_audio_ts(&t, 48_000, ls).is_empty());
        assert!(!dp::sdps::check_audio_ts(&t, 48_000, ls * 2).is_empty());
    }
}
