// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Tests written to kill the survivors of the source mutation of `descr.rs`, `scramble.rs`, `ycc420.rs` and `hf_vsdb.rs` (tools/hdmi2/mutate_src.sh, docs/ref/hdmi/mutation2.md):
//! the scrambler tables of 6.1.2 (Tables 6-11 .. 6-17), data island periods through the scrambler and back, the SSCP counting of 6.1.2.3 and the HF-VSDB rules of 10.3.
mod t20;
use hdmi::descr::{DFault, Descr, Out};
use hdmi::edid::{CeaExt, EdidBuilder, Vsdb};
use hdmi::hf_vsdb::{self, HfVsdb};
use hdmi::scramble::*;
use hdmi::stream::Triple;
use hdmi::tmds::{self, VideoEnc};
use hdmi::rev::Rev;
use hdmi::{Ps, ycc420};

// ---- Tables 6-11 / 6-12 / 6-15 / 6-13 / 6-14 ------------------------------------------------------------------------------------------------------------------------------

#[test]
fn xor_masks_are_the_lfsr_bits_of_tables_6_11_6_12_and_6_16() {
    for s in 0..=u16::MAX {
        // 6-11: bit k of the 8-bit mask is LQ[15 - k]
        let m8: u8 = (0..8).fold(0, |a, k| a | ((((s >> (15 - k)) & 1) as u8) << k));
        assert_eq!(mask8(s), m8, "state {s:#06x}");
        // 6-12: the 4-bit mask is the low half of that
        assert_eq!(mask4(s), m8 & 0xF, "state {s:#06x}");
        // 6-16: bit k of the control vector mask is LQ[14 - k]
        let mcv: u8 = (0..4).fold(0, |a, k| a | ((((s >> (14 - k)) & 1) as u8) << k));
        assert_eq!(mask_cv(s), mcv, "state {s:#06x}");
    }
}

#[test]
fn guard_band_values_and_itoggle_are_tables_6_13_6_14_6_15() {
    assert_eq!(VIDEO_GUARD8, [0xAB, 0x55, 0xAB]);
    assert_eq!(ISLAND_GUARD8, 0x55);
    // Table 6-15: at +2 the toggle is 0 and the count returns to 0; at -2 the toggle is 1 and the count returns to 0; otherwise the toggle is LQ[15] and the count goes to +-2
    for q in [false, true] {
        assert_eq!(itoggle(2, q), (false, 0));
        assert_eq!(itoggle(-2, q), (true, 0));
        for cnt in [-3i8, -1, 0, 1, 3] {
            assert_eq!(itoggle(cnt, q), (q, if q { 2 } else { -2 }), "count {cnt}");
        }
    }
}

#[test]
fn classify_labels_every_character_of_a_canonical_stream() {
    let ctl = tmds::control_triple(false, false, 0);
    let vg = tmds::VIDEO_GUARD;
    let vg3: Triple = vg;
    let mut e = [VideoEnc::new(); 3];
    let px = |e: &mut [VideoEnc; 3], i: u8| -> Triple { [e[0].encode(i), e[1].encode(i ^ 0x33), e[2].encode(i.wrapping_mul(3))] };
    let v1 = px(&mut e, 10);
    let v2 = px(&mut e, 20);
    let v3 = px(&mut e, 30);
    // a stream that starts with a guard band, then control, guard, video, control
    let c = classify(&[vg3, vg3, v1, ctl, vg3, vg3, v1, v2, v3, ctl]);
    use Kind::*;
    assert_eq!(c, vec![VideoGuard, VideoGuard, Video, Control, VideoGuard, VideoGuard, Video, Video, Video, Control]);
    // control, guard, video of 3, control (the period ends at the control triple, however its index parities fall)
    for lead in 0..3usize {
        let mut s = vec![ctl; lead];
        s.extend([vg3, vg3, v1, v2, v3, ctl, ctl]);
        let c = classify(&s);
        let mut want = vec![Control; lead];
        want.extend([VideoGuard, VideoGuard, Video, Video, Video, Control, Control]);
        assert_eq!(c, want, "{lead} control characters first");
    }
}

// ---- islands through the scrambler and back -----------------------------------------------------------------------------------------------------------------------------

fn island(hs_vs: (bool, bool), n: usize, seed: u8) -> Vec<Triple> {
    let g = tmds::island_guard_ch0(hs_vs.0, hs_vs.1);
    let mut v = vec![[g, tmds::ISLAND_GUARD, tmds::ISLAND_GUARD]; 2];
    for i in 0..n {
        let k = seed.wrapping_add(i as u8);
        v.push([tmds::terc4(k & 0xF), tmds::terc4((k >> 2) & 0xF), tmds::terc4((k >> 4) & 0xF) ]);
    }
    v.extend([[g, tmds::ISLAND_GUARD, tmds::ISLAND_GUARD]; 2]);
    v
}

fn island_stream() -> Vec<Triple> {
    let ctl = tmds::control_triple(false, false, 0);
    let pre = tmds::control_triple(false, false, tmds::CTL_ISLAND);
    let mut s = vec![ctl; 20];
    for (i, hv) in [(false, false), (true, false), (false, true), (true, true)].into_iter().enumerate() {
        s.extend([pre; 8]);
        s.extend(island(hv, 12 + i, (i * 7) as u8));
        s.extend([ctl; 6]);
    }
    s.extend([ctl; 4]);
    s
}

fn run(d: &mut Descr, raw: &[Triple]) -> Vec<Out> {
    let mut got = Vec::new();
    for (i, t) in raw.iter().enumerate() {
        got.extend(d.step(i as Ps, *t));
    }
    got
}

#[test]
fn data_islands_roundtrip_with_every_guard_band_sync_combination() {
    let canon = island_stream();
    let mut tx = ScrTx::new();
    let scr = scramble_stream(&mut tx, &canon, |i| i < 8);
    // the scrambled stream really differs from the canonical one inside the islands
    assert!(scr.iter().zip(&canon).filter(|(a, b)| a != b).count() > 50);
    let mut d = Descr::new();
    d.set_enabled(true);
    let got = run(&mut d, &scr);
    assert!(d.faults.is_empty(), "{:?}", d.faults);
    assert_eq!(got.len(), canon.len() - 2, "the output lags by two clocks");
    for (i, o) in got.iter().enumerate() {
        assert!(o.valid, "clock {i}");
        assert_eq!(o.tri, canon[i], "clock {i}");
    }
}

fn not_terc4() -> tmds::Ch {
    (0..1024u16).find(|&c| tmds::decode_terc4(c).is_none() && !is_plain_control(c) && scv_of(c).is_none() && !tmds::is_video_char(c)).expect("a character that is nothing")
}

#[test]
fn a_damaged_leading_island_guard_band_is_desync_and_gates_the_item() {
    let junk = not_terc4();
    let canon = island_stream();
    let g0 = canon.iter().position(|t| t[1] == tmds::ISLAND_GUARD).unwrap();
    for (what, at, ch) in [("ch0 of the first guard", g0, 0usize), ("ch1 of the first guard", g0, 1), ("ch2 of the first guard", g0, 2)] {
        let mut tx = ScrTx::new();
        let mut scr = scramble_stream(&mut tx, &canon, |i| i < 8);
        scr[at][ch] = if ch == 0 { junk } else { tmds::terc4(3) };
        let mut d = Descr::new();
        d.set_enabled(true);
        let got = run(&mut d, &scr);
        assert_eq!(d.faults.len(), 1, "{what}: {:?}", d.faults);
        assert!(matches!(d.faults[0].1, DFault::Desync), "{what}: {:?}", d.faults);
        assert_eq!(d.faults[0].0, at as Ps, "{what}");
        assert!(!got[at].valid, "{what}: the item is gated");
        if ch == 0 {
            // a ch0 that is no TERC4 character is taken as the guard nibble 0xC (hs = vs = 0)
            assert_eq!(got[at].tri[0], tmds::island_guard_ch0(false, false));
        }
    }
    // the same for the second leading guard band character
    let mut tx = ScrTx::new();
    let mut scr = scramble_stream(&mut tx, &canon, |i| i < 8);
    scr[g0 + 1][0] = junk;
    let mut d = Descr::new();
    d.set_enabled(true);
    let got = run(&mut d, &scr);
    assert_eq!(got[g0 + 1].tri[0], tmds::island_guard_ch0(false, false), "second guard: ch0 that is no TERC4 character reads as nibble 0xC");
    assert!(got[g0 + 1].tri[1] == tmds::ISLAND_GUARD && got[g0 + 1].tri[2] == tmds::ISLAND_GUARD);
}

#[test]
fn a_trailing_island_guard_band_with_a_damaged_channel_0_is_relabelled_as_nibble_0xc() {
    // the trailing guard band is only known when the control period after the island starts: both of its items are rewritten then, a ch0 that is no TERC4 character reads as 0xC
    let junk = not_terc4();
    let canon = island_stream();
    let g0 = canon.iter().position(|t| t[1] == tmds::ISLAND_GUARD).unwrap();
    let trail = g0 + 2 + 12; // the first island has 12 data triples
    assert_eq!(canon[trail][1], tmds::ISLAND_GUARD);
    for hit in [trail, trail + 1] {
        let mut tx = ScrTx::new();
        let mut scr = scramble_stream(&mut tx, &canon, |i| i < 8);
        scr[hit][0] = junk;
        let mut d = Descr::new();
        d.set_enabled(true);
        let got = run(&mut d, &scr);
        assert_eq!(got[hit].tri[0], tmds::island_guard_ch0(false, false), "item {hit}");
        // and the data triple just before the trailing guard band is not touched
        assert_eq!(got[trail - 1].tri, canon[trail - 1]);
    }
}

// ---- SSCP counting ------------------------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn an_sscp_is_completed_by_exactly_the_8th_unscrambled_control_character() {
    let ctl = tmds::control_triple(false, false, 0);
    let mut d = Descr::new();
    d.set_enabled(true);
    run(&mut d, &[ctl; 7]);
    assert!(d.sscps.is_empty(), "7 characters: not yet an SSCP");
    let o = d.step(7, ctl);
    let _ = o;
    assert_eq!(d.sscps, vec![7], "the 8th character completes it");
    // 7 unscrambled characters, then a non-control triple, are no SSCP
    let mut d = Descr::new();
    d.set_enabled(true);
    let mut s = vec![ctl; 7];
    s.push(tmds::VIDEO_GUARD);
    run(&mut d, &s);
    assert!(d.sscps.is_empty());
}

#[test]
fn output_lags_two_clocks() {
    let ctl = tmds::control_triple(false, false, 0);
    let mut d = Descr::new();
    let n: Vec<usize> = (0..6).map(|i| d.step(i, ctl).len()).collect();
    assert_eq!(n, vec![0, 0, 1, 1, 1, 1]);
}

#[test]
fn a_9_character_unscrambled_run_in_a_scrambled_stream_is_one_fault_of_length_9() {
    let ctl = tmds::control_triple(false, false, 0);
    let canon: Vec<Triple> = vec![ctl; 70];
    for (runlen, want) in [(9usize, Some(9u32)), (8, None), (7, Some(7)), (10, Some(9))] {
        let mut tx = ScrTx::new();
        let scr = scramble_stream(&mut tx, &canon, |i| i < 8 || (30..30 + runlen).contains(&i));
        let mut d = Descr::new();
        d.set_enabled(true);
        run(&mut d, &scr);
        match want {
            None => assert!(d.faults.is_empty(), "{:?}", d.faults),
            Some(len) => {
                assert_eq!(d.faults.len(), 1, "run of {runlen}: {:?}", d.faults);
                assert!(matches!(d.faults[0].1, DFault::SscpLength { len: l } if l == len), "run of {runlen}: {:?}", d.faults);
            }
        }
    }
}

#[test]
fn control_characters_on_only_some_channels_are_a_fault_as_soon_as_scrambling_is_enabled() {
    // 6.1.2.3: the SSCP is on all three channels. Enabled but not yet scrambled is already judged.
    let ctl = tmds::control_triple(false, false, 0);
    let c = tmds::CONTROL[0];
    let data = not_terc4();
    for mixed in [[c, c, data], [c, data, c], [data, c, c], [c, data, data]] {
        let mut d = Descr::new();
        d.set_enabled(true);
        run(&mut d, &[ctl, ctl, mixed, ctl, ctl]);
        assert_eq!(d.faults.len(), 1, "{mixed:?}: {:?}", d.faults);
        assert!(matches!(d.faults[0].1, DFault::SscpChannels), "{:?}", d.faults);
        // not enabled: a 1.4 stream, nothing to report here
        let mut d = Descr::new();
        run(&mut d, &[ctl, ctl, mixed, ctl, ctl]);
        assert!(d.faults.is_empty(), "{mixed:?}: {:?}", d.faults);
    }
    // a scrambled control code on one channel and an unscrambled one on another
    let scv = SCV_CODE[0];
    let mut d = Descr::new();
    d.set_enabled(true);
    run(&mut d, &[ctl, ctl, [scv, c, c], ctl]);
    assert!(d.faults.iter().any(|f| matches!(f.1, DFault::SscpChannels)), "{:?}", d.faults);
    let mut d = Descr::new();
    d.set_enabled(true);
    run(&mut d, &[ctl, ctl, [scv, data, data], ctl]);
    assert!(d.faults.iter().any(|f| matches!(f.1, DFault::SscpChannels)), "{:?}", d.faults);
}

#[test]
fn a_scrambled_control_code_after_an_sscp_that_was_followed_by_a_plain_period_is_out_of_step() {
    // SSCP, then an unscrambled video period (the Source did not start scrambling), then a scrambled control code: the scramblers are not in step
    let ctl = tmds::control_triple(false, false, 0);
    let mut e = [VideoEnc::new(); 3];
    let mut s = vec![ctl; 8];
    s.extend([tmds::VIDEO_GUARD; 2]);
    for i in 0..5u8 {
        s.push([e[0].encode(i), e[1].encode(i + 9), e[2].encode(i + 20)]);
    }
    s.push([SCV_CODE[0], SCV_CODE[2], SCV_CODE[4]]);
    s.extend([ctl; 3]);
    let mut d = Descr::new();
    d.set_enabled(true);
    run(&mut d, &s);
    assert_eq!(d.faults.len(), 1, "{:?}", d.faults);
    assert!(matches!(d.faults[0].1, DFault::Desync), "{:?}", d.faults);
    // and without Scrambling_Enable a scrambled control code is its own fault
    let mut d = Descr::new();
    run(&mut d, &[ctl, [SCV_CODE[0], SCV_CODE[2], SCV_CODE[4]], ctl, ctl]);
    assert!(matches!(d.faults[0].1, DFault::ScrambledWhileOff), "{:?}", d.faults);
}

// ---- 4:2:0 test picture --------------------------------------------------------------------------------------------------------------------------------------------------------

#[test]
fn the_4_2_0_test_picture_is_the_defined_pattern() {
    // "defined here": the same expressions are in rtl/hdmi2_ref (hdmi_src, CSP=3); this test pins them against any drift
    for bpc in [8u32, 10, 12, 16] {
        let mask = (1u32 << bpc) - 1;
        for frame in 0..4u32 {
            for y in 0..40u32 {
                for x in 0..70u32 {
                    let l = ((x * 11) ^ (y * 29) ^ (frame * 5)) & mask;
                    assert_eq!(u32::from(ycc420::luma(x, y, frame, bpc)), l, "luma {x},{y},{frame},{bpc}");
                }
                for pair in 0..40u32 {
                    let c = ((pair * 3 + y * 17) ^ (frame << 2) ^ if y % 2 == 0 { 0 } else { 0x55 }) & mask;
                    assert_eq!(u32::from(ycc420::chroma(pair, y, frame, bpc)), c, "chroma {pair},{y},{frame},{bpc}");
                }
            }
        }
    }
    // spot values: line 0 / 1 differ by 0x55 in the chroma (CB / CR), frame 1 shifts by 4
    assert_eq!(ycc420::luma(1, 0, 0, 8), 11);
    assert_eq!(ycc420::luma(0, 1, 0, 8), 29);
    assert_eq!(ycc420::luma(0, 0, 1, 8), 5);
    assert_eq!(ycc420::chroma(1, 0, 0, 8), 3);
    assert_eq!(ycc420::chroma(0, 1, 0, 8), 17 ^ 0x55);
    assert_eq!(ycc420::chroma(0, 0, 1, 8), 4);
}

// ---- HF-VSDB rules -------------------------------------------------------------------------------------------------------------------------------------------------------------

fn hf_ids(h: HfVsdb) -> Vec<&'static str> {
    let mut e = EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], ..Default::default() });
    let mut c: CeaExt = e.cea.take().unwrap();
    c.extra_blocks.push(h.block());
    e.cea = Some(c);
    hf_vsdb::check(&e.build(), Rev::V20).iter().map(|v| v.rule.id()).collect()
}

#[test]
fn rr_capable_or_lte_340_scramble_each_need_scdc_present() {
    // 10.3.2: RR_Capable and LTE_340Mcsc_scramble are defined only with SCDC_Present
    let base = HfVsdb { version: 1, ..Default::default() };
    let rr = hf_ids(HfVsdb { rr_capable: true, ..base.clone() });
    let lte = hf_ids(HfVsdb { lte_340_scramble: true, ..base.clone() });
    let both = hf_ids(HfVsdb { rr_capable: true, lte_340_scramble: true, ..base.clone() });
    assert_eq!(rr.len(), 1, "{rr:?}");
    assert_eq!(rr, lte);
    assert_eq!(rr, both);
    assert!(hf_ids(HfVsdb { rr_capable: true, lte_340_scramble: true, ..HfVsdb::scdc() }).is_empty());
    assert!(hf_ids(base).is_empty());
}

#[test]
fn deep_colour_4_2_0_needs_a_rate_above_340_mcsc_for_each_depth() {
    // Table 10-5 (defined here as a rule): any of DC_30bit_420 / DC_36bit_420 / DC_48bit_420 without Max_TMDS_Character_Rate or Max_FRL_Rate
    let one = |f: &dyn Fn(&mut HfVsdb)| {
        let mut h = HfVsdb::scdc();
        f(&mut h);
        hf_ids(h)
    };
    let a = one(&|h| h.dc_30_420 = true);
    assert_eq!(a.len(), 1, "{a:?}");
    assert_eq!(one(&|h| h.dc_36_420 = true), a);
    assert_eq!(one(&|h| h.dc_48_420 = true), a);
    assert_eq!(one(&|h| { h.dc_30_420 = true; h.dc_36_420 = true; h.dc_48_420 = true }), a);
    assert!(one(&|h| { h.dc_30_420 = true; h.max_tmds_char_rate = 60 }).is_empty());
    assert!(one(&|h| { h.dc_36_420 = true; h.max_frl_rate = 1; h.max_tmds_char_rate = 60 }).is_empty());
    assert!(one(&|_h| {}).is_empty());
}
