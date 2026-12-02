// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `spec_rev`: a source or sink is checked against the DisplayPort revision it claims. Every feature newer than the revision is DP-Y1, the rules of such features are not applied,
//! and the rules whose limit or applicability differ between revisions (`rev::differences`) follow it: each of those with a negative on both sides of the change.

mod sb_neg;

use dp::Rule;
use dp::aux::{Burst, Rep, Req, Side, UI_PS};
use dp::chk::Checker;
use dp::link::Link;
use dp::lt::{LtFault, SrcCfg};
use dp::ml::SstCfg;
use dp::rev::{self, Rev};
use dp::sbdev::SbFault;
use dp::sink::SinkCfg;
use std::collections::BTreeSet;

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;

fn plugged(rev: Rev) -> Link {
    let mut l = Link::new(SinkCfg::default(), SstCfg::default());
    l.chk.set_spec_rev(rev);
    l.plug(100 * MS);
    l
}

fn fin(mut l: Link) -> BTreeSet<Rule> {
    l.finish();
    l.chk.rules()
}

fn set(r: &[Rule]) -> BTreeSet<Rule> {
    r.iter().copied().collect()
}

// ---- the default leaves everything as it was ----------------------------------------------------------------------------------------------

#[test]
fn the_default_is_the_latest_revision() {
    assert_eq!(Checker::new(4).spec_rev, Rev::V20);
    assert_eq!(Rev::ALL.last().copied(), Some(Rev::V20));
    assert_eq!(Rev::parse("1.1a"), Some(Rev::V11a));
    assert_eq!(Rev::parse("1.3"), None, "DP 1.3 is not in hand");
}

// ---- DP-Y1: a feature the revision does not have -------------------------------------------------------------------------------------------

/// One action of a DUT on the link and the feature it uses with the revision that introduced it.
type Action = Box<dyn Fn(&mut Link)>;

fn actions() -> Vec<(&'static str, Rev, Action)> {
    let w = |a: u32, d: &'static [u8]| -> Box<dyn Fn(&mut Link)> {
        Box::new(move |l: &mut Link| {
            l.aux(&Req::native_write(a, d));
        })
    };
    vec![
        ("HBR2 LINK_BW_SET 14h", Rev::V12, w(0x100, &[0x14])),
        ("HBR3 LINK_BW_SET 1Eh", Rev::V14, w(0x100, &[0x1e])),
        ("TPS3", Rev::V12, w(0x102, &[0x23])),
        ("TPS4", Rev::V14, w(0x102, &[0x07])),
        ("128b/132b coding", Rev::V20, w(0x108, &[0x02])),
        ("MST_EN", Rev::V12, w(0x111, &[0x07])),
        ("FEC_READY", Rev::V14, w(0x120, &[0x01])),
        ("DSC_ENABLE", Rev::V14, w(0x160, &[0x01])),
        ("extended wake timeout grant", Rev::V14, w(0x119, &[0x01])),
        ("Panel Replay enable", Rev::V20, w(0x1b0, &[0x01])),
        ("LTTPR capability field read", Rev::V14, Box::new(|l: &mut Link| {
            l.aux(&Req::native_read(0xf0000, 16));
        })),
        ("extended receiver capability read", Rev::V14, Box::new(|l: &mut Link| {
            l.aux(&Req::native_read(0x2200, 16));
        })),
    ]
}

#[test]
fn a_feature_newer_than_the_revision_is_y1_and_nothing_else() {
    for (what, since, act) in actions() {
        for rev in Rev::ALL {
            let mut l = plugged(rev);
            l.aux(&Req::native_read(0, 16));
            act(&mut l);
            let r = fin(l);
            if rev < since {
                assert!(r.contains(&Rule::FeatureNotInRevision), "{what} under DP {} (introduced in {})", rev.name(), since.name());
            } else {
                assert!(!r.contains(&Rule::FeatureNotInRevision), "{what} under DP {}: {r:?}", rev.name());
            }
        }
    }
}

#[test]
fn y1_is_reported_once_per_feature() {
    let mut l = plugged(Rev::V11a);
    l.aux(&Req::native_read(0, 16));
    for _ in 0..3 {
        l.aux(&Req::native_write(0x100, &[0x14]));
    }
    l.finish();
    assert_eq!(l.chk.viol.iter().filter(|v| v.rule == Rule::FeatureNotInRevision).count(), 1);
}

#[test]
fn sdp_types_belong_to_their_revisions() {
    use dp::audio::{Avi, infoframe_sdp, iftype};
    use dp::sdp::Sdp;
    let types: [(&str, Rev, Sdp); 4] = [
        ("Audio_CopyManagement SDP", Rev::V12, Sdp::new([0, 5, 0x0f, 0], &[0; 16])),
        ("VSC SDP", Rev::V12, Sdp::new([0, 7, 6, 0x10], &[0; 16])),
        ("PPS SDP", Rev::V14, Sdp::new([0, 0x10, 0x7f, 0], &[0; 32])),
        ("INFOFRAME SDP", Rev::V14, infoframe_sdp(0, iftype::AVI, &Avi::default().data())),
    ];
    for (what, since, sdp) in types {
        for rev in Rev::ALL {
            let mut c = Checker::new(4);
            c.set_spec_rev(rev);
            c.sdp(0, &sdp);
            assert_eq!(c.viol.iter().any(|v| v.rule == Rule::FeatureNotInRevision), rev < since, "{what} under DP {}", rev.name());
        }
    }
}

// ---- the rules of a feature the revision lacks are not applied ----------------------------------------------------------------------------------

#[test]
fn sideband_rules_do_not_apply_before_dp_1_2() {
    // the reserved bit of ENUM_PATH_RESOURCES is DP-B2 from DP 1.2 on (MST is new in 1.2) and nothing before
    for (rev, want) in [(Rev::V11a, false), (Rev::V12, true), (Rev::V20, true)] {
        let mut l = sb_neg::link(SbFault::None);
        l.chk.set_spec_rev(rev);
        sb_neg::exchange(&mut l, &dp::mst::packets(&dp::mst::SbHeader { lct: 1, lcr: 1, rad: vec![], broadcast: false, path: false, smt: true, emt: true, msn: false }, &[0x10, 0x11]));
        let r = fin(l);
        assert_eq!(r.contains(&Rule::SbReserved), want, "DP {}", rev.name());
    }
}

// ---- the rules whose limit or applicability differ ---------------------------------------------------------------------------------------------

#[test]
fn enhanced_framing_is_mandatory_from_dp_1_2() {
    // LANE_COUNT_SET written without ENHANCED_FRAME_EN to a DPRX that has ENHANCED_FRAME_CAP
    for (rev, want) in [(Rev::V10, false), (Rev::V11, false), (Rev::V11a, false), (Rev::V12, true), (Rev::V14, true), (Rev::V20, true)] {
        let mut l = plugged(rev);
        l.aux(&Req::native_read(0, 16));
        l.aux(&Req::native_write(0x100, &[0x0a, 0x04]));
        assert_eq!(fin(l).contains(&Rule::EnhancedFraming), want, "DP {}", rev.name());
    }
}

#[test]
fn the_equalization_wait_exists_from_dp_1_2() {
    for (rev, want) in [(Rev::V11a, false), (Rev::V12, true), (Rev::V20, true)] {
        let mut l = plugged(rev);
        let _ = l.train(SrcCfg { fault: LtFault::SkipEqWait, max_lanes: 4, ..Default::default() });
        l.run_to(l.now + 3 * MS);
        let r = fin(l);
        assert_eq!(r.contains(&Rule::EqWait), want, "DP {}", rev.name());
    }
}

/// An unanswered request and the next one `gap` later; `hot` right after the hot plug.
fn spacing(rev: Rev, gap: u64, hot: bool) -> bool {
    let mut c = Checker::new(4);
    c.set_spec_rev(rev);
    c.hpd(0, false);
    c.hpd(100 * MS, true);
    let mut t = 100 * MS;
    if !hot {
        // a completed read of the capabilities takes the hot-plug state away
        let rb = Burst::new(Side::Source, t + 20 * US, &Req::native_read(0, 16).to_bytes(), 28, UI_PS);
        c.burst(&rb);
        let pb = Burst::new(Side::Sink, rb.end + 60 * US, &Rep::ack(&[0x14, 0x1e, 0x84, 0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).to_bytes(), 28, UI_PS);
        c.burst(&pb);
        t = pb.end;
    }
    let a = Burst::new(Side::Source, t + 20 * US, &Req::native_read(0, 1).to_bytes(), 28, UI_PS);
    c.burst(&a);
    c.burst(&Burst::new(Side::Source, a.end + gap, &Req::native_read(0, 1).to_bytes(), 28, UI_PS));
    c.viol.iter().any(|v| v.rule == Rule::RequestSpacing)
}

#[test]
fn the_3_2_ms_after_a_hot_plug_is_dp_1_4() {
    // 3.2 ms from DP 1.4 (LTTPRs, the extended AUX reply timeout), 400 us before: a request 400 us after an unanswered one is legal in DP 1.2 and a violation in DP 1.4 / 2.0
    for (rev, want) in [(Rev::V10, false), (Rev::V11a, false), (Rev::V12, false), (Rev::V14, true), (Rev::V20, true)] {
        assert_eq!(spacing(rev, 400 * US, true), want, "DP {} hot plug, 400 us", rev.name());
        assert_eq!(spacing(rev, 3200 * US - 1, true), want, "DP {} hot plug, 3.2 ms - 1 ps", rev.name());
        assert!(!spacing(rev, 3200 * US, true), "DP {} hot plug, 3.2 ms", rev.name());
        // the 400 us itself holds in every revision
        assert!(spacing(rev, 400 * US - 1, false), "DP {} 400 us - 1 ps", rev.name());
        assert!(!spacing(rev, 400 * US, false), "DP {} 400 us", rev.name());
    }
}

#[test]
fn the_transaction_version_number_follows_the_revision() {
    // the message first appears in the DP 1.4 text, so the rule does not apply before; from there 01h is the version of DP v1.2a and 02h from DP v1.3 (Table 2-203)
    for (rev, ver, want) in [(Rev::V12, 1u8, false), (Rev::V12, 2, false), (Rev::V12, 0, false), (Rev::V14, 1, true), (Rev::V14, 2, false), (Rev::V20, 1, true), (Rev::V20, 0, true)] {
        let mut l = sb_neg::link(SbFault::None);
        l.chk.set_spec_rev(rev);
        l.sink.sb.version = ver;
        sb_neg::ask(&mut l, &dp::sbmsg::Req::GetVersion { port: 0 }, false);
        let r = fin(l);
        assert_eq!(r.contains(&Rule::SbVersion), want, "DP {} version {ver:02x}", rev.name());
    }
}

#[test]
fn the_lttpr_reply_latency_belongs_to_dp_1_4() {
    // with LTTPRs in the chain each adds 350 us to the reply latency: 2 repeaters 300 + 700 us: DP 1.4 allows it, a DP 1.2 DPRX behind no repeater has 300 us
    let go = |rev: Rev| {
        let mut l = Link::new(SinkCfg::default(), SstCfg::default());
        l.chk.set_spec_rev(rev);
        l.plug(100 * MS);
        l.reply_delay = 600 * US;
        l.aux(&Req::native_read(0, 16));
        fin(l).contains(&Rule::ReplyLatency)
    };
    assert!(go(Rev::V12), "a reply 600 us late without an LTTPR (300 us)");
    assert!(go(Rev::V20));
}

#[test]
fn every_difference_is_tested_above() {
    // the list of rev::differences is the list of tests in this file: a new entry needs a new test
    let mut ids: Vec<&str> = rev::differences().iter().map(|d| d.0.id()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["DP-A7", "DP-A8", "DP-B8", "DP-D5", "DP-L5"]);
}

#[test]
fn rules_of_newer_features_do_not_fire_under_an_older_revision() {
    // a FEC defect under DP 1.2: FEC does not exist there, so only DP-Y1 (FEC_READY) is left
    let mut l = plugged(Rev::V12);
    l.aux(&Req::native_read(0, 16));
    l.aux(&Req::native_write(0x120, &[0x01]));
    l.sink.init_caps();
    let r = fin(l);
    assert_eq!(r, set(&[Rule::FeatureNotInRevision]));
}
