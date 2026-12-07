// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Default and enhanced framing (DP 1.1 2.2.1.1, 2.2.1.2, Table 2-1): ENHANCED_FRAME_EN (DPCD 00101h bit 7) selects between the single-symbol BS / SR and the four-symbol BS BF BF BS /
//! SR BF BF SR. A source that never enables enhanced framing (a DPCD 1.1 link) is legal; the sink and the checker recognise the end of the training pattern and the idle pattern in
//! both modes.

use dp::Rule;
use dp::link::Link;
use dp::lt::SrcCfg;
use dp::ml::{Framing, Mode, SstCfg};
use dp::rev::Rev;
use dp::sink::SinkCfg;
use std::collections::BTreeSet;

const MS: u64 = 1_000_000_000;

fn sink11() -> SinkCfg {
    SinkCfg { dpcd_rev: 0x11, max_rate: 0x0a, enh_frame: false, tps3: false, tps4: false, ..Default::default() }
}

fn show(l: &Link) -> String {
    l.chk.viol.iter().map(|v| format!("{} t={} {}", v.rule.id(), v.t, v.msg)).collect::<Vec<_>>().join("\n")
}

/// Train, then the idle pattern for `idle` ms and video for `video` ms.
fn run(scfg: SinkCfg, sst: SstCfg, rev: Rev, idle: u64, video: u64) -> Link {
    let lanes = sst.lanes;
    let mut l = Link::new(scfg, sst);
    l.chk.set_spec_rev(rev);
    l.plug(100 * MS);
    let r = l.train(SrcCfg { max_lanes: lanes, ..Default::default() });
    assert!(r.ok, "training failed: {:?}", r.log);
    l.run_to(l.now + idle * MS);
    if video > 0 {
        l.enc.set_mode(Mode::Video);
        l.run_to(l.now + video * MS);
    }
    l.finish();
    l
}

fn rules(l: &Link) -> BTreeSet<Rule> {
    l.chk.rules()
}

#[test]
fn a_dpcd_1_1_link_without_enhanced_framing_trains_idles_and_carries_video() {
    for lanes in [1usize, 2, 4] {
        let l = run(SinkCfg { max_lanes: lanes as u8, ..sink11() }, SstCfg { lanes, ..Default::default() }, Rev::V11, 20, 30);
        assert!(l.chk.viol.is_empty(), "{lanes} lanes:\n{}", show(&l));
        assert!(!l.chk.rx.enhanced, "the link configuration says default framing");
        assert!(l.chk.rx.idle_seqs >= 3, "idle sequences {}", l.chk.rx.idle_seqs);
        assert!(l.chk.rx.frames.len() >= 2, "frames {}", l.chk.rx.frames.len());
        assert_eq!(l.chk.trainings_ok, 1);
        // the sink's own receiver left the training pattern for the idle pattern
        assert_eq!(l.sink_rx.pattern(0), dp::sink::Pat::Normal);
    }
}

#[test]
fn the_same_stream_with_enhanced_framing_is_still_clean() {
    let l = run(SinkCfg::default(), SstCfg { lanes: 4, ..Default::default() }, Rev::V14, 20, 30);
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
    assert!(l.chk.rx.enhanced);
    assert!(l.chk.rx.idle_seqs >= 3 && l.chk.rx.frames.len() >= 2);
}

#[test]
fn default_framing_keeps_the_sr_cadence_and_the_idle_period() {
    // DP-M3 (every 512th sequence is SR) and DP-M12 (8192 symbols between sequences) judge the single-symbol sequences too
    let l = run(sink11(), SstCfg { sr_period: 100, ..Default::default() }, Rev::V11, 4, 30);
    assert_eq!(rules(&l), [Rule::ScramblerReset].into_iter().collect());
    let l = run(sink11(), SstCfg { idle_period: 4096, ..Default::default() }, Rev::V11, 30, 0);
    assert_eq!(rules(&l), [Rule::IdlePattern].into_iter().collect());
}

#[test]
fn an_enhanced_stream_on_a_default_link_is_a_framing_error() {
    // ENHANCED_FRAME_EN clear, the source frames BS BF BF BS anyway: BF has no place in the default mode
    let l = run(sink11(), SstCfg { framing: Framing::Enhanced, ..Default::default() }, Rev::V11, 4, 0);
    assert_eq!(rules(&l), [Rule::BsSequence].into_iter().collect(), "\n{}", show(&l));
}

#[test]
fn a_default_stream_on_an_enhanced_link_is_a_framing_error() {
    // ENHANCED_FRAME_EN set, the source frames a lone BS: BS BF BF BS was required, and the lone BS does not end the training pattern
    // (the sink's receiver never sees the BF that ends the training pattern: DP-L13)
    let l = run(SinkCfg::default(), SstCfg { framing: Framing::Default, ..Default::default() }, Rev::V14, 4, 0);
    assert_eq!(rules(&l), [Rule::EndOfTraining].into_iter().collect(), "\n{}", show(&l));
}

#[test]
fn a_checker_that_judges_a_sink_does_not_miss_the_first_idle_sequence() {
    // the DUT is a DPRX (`dut_is_sink`); a source may start the idle pattern while its TRAINING_PATTERN_SET write is still on the AUX line, so the end of the training pattern is found in the
    // symbols, not in the DPCD
    let mut l = Link::new(sink11(), SstCfg { lanes: 4, ..Default::default() });
    l.chk.set_spec_rev(Rev::V11);
    l.chk.dut_is_sink = true;
    l.plug(100 * MS);
    let r = l.train(SrcCfg { max_lanes: 4, ..Default::default() });
    assert!(r.ok, "{:?}", r.log);
    l.run_to(l.now + 20 * MS);
    l.finish();
    assert!(l.chk.viol.is_empty(), "\n{}", show(&l));
    assert!(l.chk.rx.idle_seqs >= 2, "idle sequences {}", l.chk.rx.idle_seqs);
}

#[test]
fn a_comma_of_tps2_is_not_a_bs() {
    // K28.5 D11.6 is TPS2, not framing, however long the pattern runs (the lone BS of the default framing is followed by the VB-ID, never by D11.6 / D30.3)
    use dp::rx::LinkRx;
    use dp::sym::{BS, Sym};
    let mut rx = LinkRx::new(1);
    rx.enhanced = false;
    for _ in 0..4096 {
        rx.push([Sym::d(0x4a), Sym::default(), Sym::default(), Sym::default()]);
    }
    for _ in 0..8 {
        rx.push([Sym::k(BS), Sym::default(), Sym::default(), Sym::default()]);
        rx.push([Sym::d(0xcb), Sym::default(), Sym::default(), Sym::default()]);
    }
    for _ in 0..8 {
        rx.push([Sym::k(BS), Sym::default(), Sym::default(), Sym::default()]);
        rx.push([Sym::d(0xcb), Sym::default(), Sym::default(), Sym::default()]);
    }
    assert!(rx.take_viol().is_empty());
    assert_eq!(rx.idle_seqs, 0);
}
