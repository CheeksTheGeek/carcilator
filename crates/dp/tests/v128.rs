// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 128b/132b video mapping: clean frames, every fault, the 1 % limits at their boundaries.

mod v128neg;

use dp::Rule;
use dp::c128::{Enc128, Fault128, Mode128};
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
fn the_frame_data_never_looks_like_a_control_link_symbol() {
    // the receiver types symbols from CDI / vector / sync XY, but the checks of the PHY compare the types with the control symbol format: a data word of the test stream that
    // happened to have it would make a false report
    for c in frame_cycles(&Cfg::default()) {
        if let C::Data(w) = c {
            for x in w {
                assert!(!dp::c128::is_ctl_fmt(x), "{x:08x}");
            }
        }
    }
}

#[test]
fn the_phy_mapping_carries_a_frame_unchanged_on_four_two_and_one_lane() {
    let want = link_frame(&Cfg::default(), false);
    for lanes in [4usize, 2, 1] {
        let (rules, frames) = phy(lanes, Fault128::None, Fault::None, 2);
        assert!(rules.is_empty(), "{lanes} lanes: {rules:?}");
        assert!(frames.len() >= 2, "{lanes} lanes: {} frames", frames.len());
        for f in &frames {
            assert!(*f == want, "{lanes} lanes: a recovered frame differs from the transmitted one");
        }
    }
}

#[test]
fn shifting_puts_the_nearest_control_symbol_first() {
    // DP2 3.5.2.9, Figures 3-39 .. 3-41: D D D C leaves as C D D D with the type vector 1000b, D D C D as C D D D (0100b), D C D D as C D D D (0010b); C first stays
    let mut e = Enc128::new(4);
    e.set_mode(Mode128::Idle);
    e.set_mode(Mode128::Video);
    let d = |v: u32| C::Data([v; 4]);
    e.video.extend([
        d(0x11), d(0x12), d(0x13), // the sync super symbol: sync, three data symbols
        d(0x21), d(0x22), d(0x23), C::Ctl(ctl::BS),
        d(0x31), d(0x32), C::Ctl(ctl::BE), d(0x33),
        d(0x41), C::Ctl(ctl::SS), d(0x42), d(0x43),
        C::Ctl(ctl::SE), d(0x51), d(0x52), d(0x53),
    ]);
    let mut sc = dp::sym::Scr128::new(0);
    let mut rows = vec![];
    for _ in 0..20 {
        rows.push(e.next()[0]);
    }
    // descramble lane 0: the first symbol is the sync symbol (it resets the scrambler: XY111111h at the first sync)
    assert_eq!(rows[0].v & 0xff_ffff, 0x11_1111);
    sc.reset();
    assert_eq!(rows[0].cdi, Some(1));
    let mut got = vec![];
    for r in &rows[1..] {
        got.push(sc.apply(r.v));
    }
    let ctl_w = |v: u8, vec: u8| dp::c128::ctl_sym(v, vec);
    assert_eq!(&got[0..3], &[0x11, 0x12, 0x13]);
    assert_eq!(&got[3..7], &[ctl_w(ctl::BS, 0b1000), 0x21, 0x22, 0x23], "D D D C");
    assert_eq!(&got[7..11], &[ctl_w(ctl::BE, 0b0100), 0x31, 0x32, 0x33], "D D C D");
    assert_eq!(&got[11..15], &[ctl_w(ctl::SS, 0b0010), 0x41, 0x42, 0x43], "D C D D");
    assert_eq!(&got[15..19], &[ctl_w(ctl::SE, 0b0001), 0x51, 0x52, 0x53], "C D D D");
    for k in [3usize, 7, 11, 15] {
        assert_eq!(rows[k + 1].cdi, Some(1), "CDI of the super symbol at {k}");
    }
}

#[test]
fn phy_faults_of_the_video_stream_report_their_own_rule() {
    for (f, r) in [(Fault128::VidVector, Rule::SymbolTypeVector), (Fault128::VidCdiZero, Rule::CdiField), (Fault128::VidLaneMix, Rule::LinkCycleTypes128)] {
        let (rules, frames) = phy(4, f, Fault::None, 1);
        assert_eq!(rules, [r].into_iter().collect(), "{f:?}");
        assert_eq!(frames.len(), 1, "{f:?}: the frame is still recovered");
        assert!(frames[0] == link_frame(&Cfg::default(), false), "{f:?}: and unchanged");
    }
}

#[test]
fn link_layer_faults_are_reported_through_the_phy_as_well() {
    for (vf, r) in [
        (Fault::LlcpReserved, Rule::LinkFrame128),
        (Fault::UnallocNonZero, Rule::UnallocatedZero128),
        (Fault::PadNonZero, Rule::PixelPacking128),
        (Fault::VbidHigh, Rule::VbidMapping128),
        (Fault::SdpParity, Rule::SdpMapping128),
        (Fault::VfreqOff, Rule::FreqAccuracy128),
    ] {
        let (rules, _) = phy(4, Fault128::None, vf, 1);
        assert_eq!(rules, [r].into_iter().collect(), "{vf:?}");
    }
}

/// The link layer receiver fed with hand-made cycles: four lanes, one cycle per link symbol, four cycles per super symbol (no sync symbols).
fn feed(rx: &mut dp::link128::Link128Rx, cycles: &[C]) {
    for ch in cycles.chunks(4) {
        let mut so = dp::c128::SuperOut { sync: false, w: [[0; 4]; 4], ctl: [[false; 4]; 4] };
        for (i, c) in ch.iter().enumerate() {
            for l in 0..4 {
                match c {
                    C::Ctl(v) => {
                        so.ctl[l][i] = true;
                        so.w[l][i] = u32::from(*v);
                    }
                    C::Data(w) => so.w[l][i] = w[l],
                }
            }
        }
        rx.push(&so);
    }
}

#[test]
fn an_llcp_marker_in_the_middle_of_a_frame_and_a_missing_one_are_reported() {
    let mut rx = dp::link128::Link128Rx::new(4);
    // symbols before the first marker are ignored; a frame cut short by the next marker is a DP-V1 report
    let mut c = vec![C::Data([1; 4]); 8];
    c.extend([C::Ctl(ctl::LLCP_MARKER), C::Data([0; 4]), C::Data([0; 4]), C::Data([0; 4])]);
    c.extend(vec![C::Ctl(ctl::AVF); 8]);
    c.extend([C::Ctl(ctl::LLCP_MARKER), C::Data([0; 4]), C::Data([0; 4]), C::Data([0; 4])]);
    feed(&mut rx, &c);
    let v: Vec<Rule> = rx.viol.iter().map(|x| x.0).collect();
    assert_eq!(v, vec![Rule::LinkFrame128], "{:?}", rx.viol);
    assert!(rx.frames.is_empty());
    // a complete frame is delivered, and what follows it must be a marker
    let mut rx = dp::link128::Link128Rx::new(4);
    let mut f = link_frame(&Cfg::default(), false);
    f.push(C::Data([0; 4]));
    f.push(C::Data([0; 4]));
    f.push(C::Data([0; 4]));
    f.push(C::Data([0; 4]));
    feed(&mut rx, &f);
    assert_eq!(rx.frames.len(), 1);
    assert_eq!(rx.viol.iter().map(|x| x.0).collect::<Vec<_>>(), vec![Rule::LinkFrame128; rx.viol.len()]);
    assert!(!rx.viol.is_empty());
}

#[test]
fn a_truncated_stream_is_reported_and_never_panics() {
    // BE and then the filler where pixel data is due, a line cut in the pixel data, a packet without SE, an SS at the very end
    let mut base = link_frame(&Cfg::default(), false);
    let slots = Cfg::default().slots;
    let body_at = |k: usize| 4 + (k / slots) * MTP_LEN + k % slots;
    for cut in [1usize, 3, 9, 12, 54, 55, 56, 57, 58, 60, 61, 65, 70, 77] {
        for i in cut..78 {
            base[body_at(i)] = C::Ctl(ctl::AVF);
        }
        let r = check_frame(&base, slots, 148_500_000, 48_000);
        assert!(!r.is_empty(), "cut at {cut}");
        base = link_frame(&Cfg::default(), false);
    }
    // an SS as the last cycle of the stream and a one-cycle packet
    let mut b2 = base.clone();
    for i in 77..78 {
        b2[body_at(i)] = C::Ctl(ctl::SS);
    }
    assert!(!check_frame(&b2, slots, 148_500_000, 48_000).is_empty());
}

#[test]
fn faults_report_their_own_rule() {
    for (f, r) in [(Fault::NoBs, Rule::PixelPacking128), (Fault::VfreqOff, Rule::FreqAccuracy128)] {
        assert_eq!(run(f, Cfg::default()), [r].into_iter().collect(), "{f:?}");
    }
}
