// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Audio_Stream SDP payloads (IEC 60958-like coding) and CTA InfoFrame bodies in INFOFRAME SDPs: layouts, a clean stream across audio blocks, every defect, the exact block length.
#![allow(clippy::unusual_byte_groupings)] // the binary literals are grouped by bit field of the packed word, not by nibble

mod audio_neg;

use audio_neg::*;
use dp::Rule;
use dp::audio::*;
use dp::sdp::Sdp;

fn ids(s: std::collections::BTreeSet<Rule>) -> Vec<&'static str> {
    s.into_iter().map(|r| r.id()).collect()
}

#[test]
fn a_subframe_is_the_sample_word_and_byte_3() {
    // Table 2-108: the sample in bytes 0 .. 2 (most significant bit in byte 2 bit 7), V U C P in bits 0 .. 3, PR in 5:4, R in 6, SP in 7
    let s = Sub { sample: 0x12_3456, v: true, u: false, c: true, p: true, pr: 2, r: false, sp: true };
    assert_eq!(s.bytes(), [0x56, 0x34, 0x12, 0b1010_1101]);
    assert_eq!(Sub::from_bytes(s.bytes()), s);
    for pr in 0..4u8 {
        for bits in 0..16u8 {
            let b3 = bits | pr << 4 | 0x80;
            let s = Sub::from_bytes([1, 2, 3, b3]);
            assert_eq!(s.bytes()[3], b3);
        }
    }
}

#[test]
fn stereo_frames_and_the_audio_block() {
    let pr = |k: usize| frame(k).map(|s| s.pr);
    assert_eq!(pr(0), [0, 2], "the first frame starts an audio block");
    assert_eq!(pr(1), [1, 2]);
    assert_eq!(pr(191), [1, 2]);
    assert_eq!(pr(192), [0, 2]);
    assert_eq!(pr(384), [0, 2]);
    for k in 0..400 {
        for s in frame(k) {
            assert_eq!(s.p, Sub::parity(s.sample, s.v, s.u, s.c));
            assert!(s.sp && !s.r && !s.v && !s.u);
        }
    }
}

#[test]
fn the_audio_stream_sdp_layout() {
    // Figure 2-23: four samples of two channels, each channel one 4-byte sub-frame: payload byte 8 s + 4 c + b
    let p = stream_sdp(3);
    assert_eq!(p.header, [0, 0x02, 0, 0x01]);
    assert_eq!(p.payload.len(), 32);
    for s in 0..4 {
        for c in 0..2 {
            let want = frame(12 + s)[c].bytes();
            assert_eq!(&p.payload[8 * s + 4 * c..8 * s + 4 * c + 4], &want);
        }
    }
}

#[test]
fn a_clean_stream_across_three_audio_blocks() {
    // 4 frames per packet: 150 packets = 600 frames > 3 x 192
    let packets: Vec<Sdp> = (0..150).map(stream_sdp).collect();
    assert!(run(&packets).is_empty());
}

#[test]
fn each_defect_is_its_own_rule() {
    for r in [Rule::AudioSubframe, Rule::AudioPreamble, Rule::AudioParity, Rule::InfoFrameBody, Rule::InfoFrameReserved, Rule::AudioInfoRef] {
        assert_eq!(ids(neg(r)), [r.id()], "{}", r.id());
    }
}

#[test]
fn every_single_bit_of_the_parity_domain_is_covered() {
    // flipping any of the 24 audio bits, V, U or C without changing P is a parity error, flipping P itself too
    for bit in 0..24 {
        let p = stream_sdp_with(0, |s, c, x| if s == 1 && c == 1 { Sub { sample: x.sample ^ (1 << bit), ..x } } else { x });
        assert_eq!(ids(run(&[p])), ["DP-Q8"], "audio bit {bit}");
    }
    for f in 0..4 {
        let p = stream_sdp_with(0, |s, c, x| {
            if s != 2 || c != 0 {
                return x;
            }
            match f {
                0 => Sub { v: !x.v, ..x },
                1 => Sub { u: !x.u, ..x },
                2 => Sub { c: !x.c, ..x },
                _ => Sub { p: !x.p, ..x },
            }
        });
        assert_eq!(ids(run(&[p])), ["DP-Q8"], "flag {f}");
    }
}

#[test]
fn sample_present_must_match_across_the_channels() {
    let p = stream_sdp_with(0, |s, c, x| if s == 3 && c == 1 { Sub { sp: false, ..x } } else { x });
    assert_eq!(ids(run(&[p])), ["DP-Q6"]);
    // both channels without a sample is legal (no sample present)
    let p = stream_sdp_with(0, |s, _, x| if s == 3 { Sub { sp: false, ..x } } else { x });
    assert!(run(&[p]).is_empty());
    // preamble 11b is reserved
    let p = stream_sdp_with(0, |s, c, x| if s == 0 && c == 0 { Sub { pr: 3, ..x } } else { x });
    assert_eq!(ids(run(&[p])), ["DP-Q6", "DP-Q7"]);
}

#[test]
fn the_audio_block_is_192_frames_exactly() {
    // 47 packets of 4 frames and the 48th starts frame 188 + ...: block start at frame 192 is packet 48 sample 0; a start one frame early or late is a preamble error
    let run_with = |start: usize| {
        let mut pk: Vec<Sdp> = (0..48).map(stream_sdp).collect();
        // packet 48: frames 192 .. 195, with the first channel-1 preamble of the block start moved by `start - 192` frames
        pk.push(stream_sdp_with(48, move |s, c, x| {
            if c == 0 {
                Sub { pr: if 192 + s == start { 0 } else { 1 }, ..x }
            } else {
                x
            }
        }));
        run(&pk)
    };
    assert!(run_with(192).is_empty());
    for bad in [191usize, 193, 194, 195] {
        assert_eq!(ids(run_with(bad)), ["DP-Q7"], "block start at frame {bad}");
    }
}

#[test]
fn infoframe_bodies_follow_the_hdmi_tables() {
    // AVI: PB1 Y1 Y0 A0 B1 B0 S1 S0 (bit 7 reserved), PB2 C M R, PB3 ITC EC Q SC, PB4 VIC (bit 7 reserved), PB5 YQ CN PR
    let d = Avi { y: 2, a0: true, b: 1, s: 2, c: 3, m: 2, r: 8, itc: true, ec: 5, q: 2, sc: 1, vic: 0x7f, yq: 1, cn: 2, pr: 9, bars: [1, 2, 3, 4] }.data();
    assert_eq!(&d[..5], &[0b0_10_1_01_10, 0b11_10_1000, 0b1_101_10_01, 0x7f, 0b01_10_1001]);
    assert_eq!(&d[5..], &[1, 0, 2, 0, 3, 0, 4, 0]);
    // Audio: PB1 CT3..0 | CC2..0, PB2 SF2..0 SS1..0, PB4 CA, PB5 DM_INH LSV3..0 LFEPBL1..0
    let a = AudioIf { ct: 1, cc: 7, ss: 3, sf: 5, ca: 0x13, dm_inh: true, lsv: 15, lfepbl: 3 }.data();
    assert_eq!(&a[..5], &[0x17, 0x17, 0x00, 0x13, 0xfb]);
    let sp = spd("ab", "cd", 7);
    assert_eq!(&sp[..2], b"ab");
    assert_eq!(&sp[8..10], b"cd");
    assert_eq!(sp[24], 7);
}

#[test]
fn infoframe_sdp_headers_are_v1_2_for_audio_and_v1_3_for_the_rest() {
    let a = audio_if();
    assert_eq!(a.header, [0, 0x84, 0x1b, 0x48]);
    assert_eq!(a.payload.len(), 32);
    for s in [avi(), spd_sdp()] {
        assert_eq!(&s.header[2..], &[0x1d, 0x4c]);
        assert_eq!(s.header[0], 0);
    }
    assert!(run(&[avi(), audio_if(), spd_sdp()]).is_empty());
    // an AVI InfoFrame with the v1.2 header is the SDP header rule's (Q1)
    let bad = Sdp::new([0, 0x82, 0x1b, 0x48], &avi().payload);
    assert_eq!(ids(run(&[bad])), ["DP-Q1"]);
}

#[test]
fn padding_behind_the_cta_payload_to_the_last_data_byte() {
    // AVI (13 bytes, 30 data bytes): DB13 .. DB29 must be zero; DB30 / DB31 are padding of the SDP payload (zero as well)
    for i in 13..32 {
        let mut p = avi().payload;
        p[i] = 1;
        assert_eq!(ids(run(&[Sdp::new(avi().header, &p)])), ["DP-Q9"], "AVI DB{i}");
    }
    for i in 10..32 {
        let mut p = audio_if().payload;
        p[i] = 1;
        assert_eq!(ids(run(&[Sdp::new(audio_if().header, &p)])), ["DP-Q9"], "Audio DB{i}");
    }
    // the last CTA payload byte is data
    let mut p = avi().payload;
    p[12] = 0xff;
    assert!(run(&[Sdp::new(avi().header, &p)]).is_empty());
}

#[test]
fn reserved_bits_of_the_bodies() {
    let run_avi = |i: usize, m: u8| {
        let mut p = avi().payload;
        p[i] |= m;
        ids(run(&[Sdp::new(avi().header, &p)]))
    };
    assert_eq!(run_avi(0, 0x80), ["DP-Q10"]);
    assert_eq!(run_avi(3, 0x80), ["DP-Q10"]);
    assert!(run_avi(1, 0xff).is_empty() && run_avi(2, 0xff).is_empty(), "every bit of PB2 and PB3 is defined");
    let run_aud = |i: usize, m: u8| {
        let mut p = audio_if().payload;
        p[i] |= m;
        ids(run(&[Sdp::new(audio_if().header, &p)]))
    };
    for (i, m) in [(0usize, 0x08u8), (1, 0x80), (1, 0x40), (1, 0x20), (2, 0xff), (4, 0x04)] {
        assert_eq!(run_aud(i, m), ["DP-Q10"], "Audio DB{i} mask {m:02x}");
    }
    assert!(run_aud(3, 0xff).is_empty(), "the channel allocation byte is all defined");
    let mut p = spd_sdp().payload;
    p[3] = 0x80;
    assert_eq!(ids(run(&[Sdp::new(spd_sdp().header, &p)])), ["DP-Q10"]);
}

#[test]
fn one_bit_and_dst_audio_clear_the_infoframe_channel_count_and_coding() {
    let go = |cod: u8, cc: u8, ct: u8| {
        let st = if cod == coding::LPCM { stream_sdp(0) } else { Sdp::new(stream_header(0, cod, 1), &[0u8; 32]) };
        let inf = infoframe_sdp(0, iftype::AUDIO, &AudioIf { cc, ct, sf: 2, ..Default::default() }.data());
        ids(run(&[st, inf]))
    };
    for cod in [coding::ONE_BIT, coding::DST] {
        assert!(go(cod, 0, 0).is_empty(), "coding {cod}");
        assert_eq!(go(cod, 1, 0), ["DP-Q11"]);
        assert_eq!(go(cod, 0, 1), ["DP-Q11"]);
    }
    assert!(go(coding::LPCM, 2, 1).is_empty(), "IEC 60958-like coding may set them");
}
