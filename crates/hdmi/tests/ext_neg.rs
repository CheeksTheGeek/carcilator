// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDMI 2.1 ALLM / EMP / VRR rules: for every rule (an exhaustive `match`) a stream that violates exactly that rule and is caught by exactly that rule, a clean twin, an
//! at-limit test and a picosecond-exact test for every limit; the numeric oracles are the worked values of HDMI 2.1 section 7.6.

use hdmi::ext::allm::*;
use hdmi::ext::emp::*;
use hdmi::ext::rules::*;
use hdmi::ext::vrr::*;
use hdmi::hf_vsdb::{HfVsdb, OUI};
use hdmi::packet::Packet;
use hdmi::rev::Rev;

fn caps() -> HfVsdb {
    HfVsdb { allm: true, fva: true, vrrmin: 40, ..HfVsdb::scdc() }
}

// ---------------------------------------------------------------- numeric oracles of 7.6

#[test]
fn mmax_mmin_oracles_of_the_text() {
    let b = Base::p1080_60();
    assert_eq!(mmax(&b, 1, 30), 1139);
    assert_eq!(mmax(&b, 2, 30), 2278);
    let b120 = Base::p1080_120();
    assert_eq!(mmax(&b120, 1, 48), 1705);
    assert_eq!(mmax(&b120, 1, 24), 4534);
    assert_eq!(mmin(&b120, 1, 100, false), 225);
    assert_eq!(mmin(&b, 2, 100, true), -900);
    assert_eq!(mmin(&b, 2, 105, true), -964);
    assert_eq!(mmin(&b, 2, 100, false), 0);
    assert_eq!(mmin(&b, 1, 100, true), 0);
    assert_eq!(mmin(&b, 1, 0, true), 0);
    assert_eq!(mmin(&b120, 1, 120, false), 0, "BRR = VRRMAX");
    assert_eq!(mdelta_limit(&b, 1, true, 0, 0), 562);
    assert_eq!(mdelta_limit(&b, 1, false, 100, 40), 60);
    assert_eq!(mdelta_limit(&b120, 1, true, 0, 0), 562);
}

#[test]
fn fva_factor_max_and_rmrr_of_table_7_17() {
    let avail = bps_tmds(0, 75); // Max_TMDS_Character_Rate 375 MHz
    assert_eq!(avail, 9_000_000_000);
    assert_eq!(fva_factor_max(148_500_000, 24, avail), 2);
    assert_eq!(fva_factor_max(74_250_000, 24, avail), 5);
    assert_eq!(fva_factor_max(297_000_000, 24, avail), 1);
    assert_eq!(fva_factor_max(117_500_000, 24, avail), 3);
    assert_eq!(fva_factor_max(1, 24, avail), 16, "clamped to the 4 bit field");
    assert_eq!(bps_tmds(68, 0), 3 * 8 * 5_000_000 * 68, "Max_TMDS_Clock when Max_TMDS_Character_Rate is zero");
    let b = Base::p1080_60();
    assert_eq!(rmrr_mhz(&b, 2) / 10, 11538);
    assert_eq!(rmrr_mhz(&Base::p720_60(), 5) / 10, 25862);
    assert_eq!(Base::p1080_60().vtotal_fva(2), 2250);
}

#[test]
fn table_7_12_vertical_timing() {
    let b = Base::p1080_60();
    assert_eq!(b.vfront_fva(2), 4 * 2 + 1080);
    let f = Frame::of(&b, 2, -1080);
    assert_eq!(f.vfront, 8);
    assert_eq!(Frame::of(&b, 1, 0).period_ps, 16_666_666_666);
    assert_eq!(Base::p1080_60().rate_mhz(), 60_000);
}

// ---------------------------------------------------------------- ALLM / HF-VSIF

fn allm_stream(mut f: impl FnMut(&mut AllmChecker)) -> Vec<AllmRule> {
    let mut c = AllmChecker::new(Rev::V21, &caps());
    f(&mut c);
    c.rules()
}

fn vsif_pkt(mut f: impl FnMut(&mut HfVsif)) -> Packet {
    let mut v = HfVsif::new(true);
    f(&mut v);
    v.to_packet()
}

fn trip_allm(r: AllmRule) -> Vec<AllmRule> {
    match r {
        AllmRule::AllmCapability => {
            let c = HfVsdb { allm: false, ..caps() };
            let mut k = AllmChecker::new(Rev::V21, &c);
            k.packet(0, &HfVsif::new(true).to_packet());
            k.rules()
        }
        AllmRule::HfVsifFormat => allm_stream(|c| c.packet(0, &vsif_pkt(|v| v.version = 2))),
        AllmRule::HfVsifChecksum => allm_stream(|c| {
            let mut p = HfVsif::new(true).to_packet();
            p.sb[0][0] = p.sb[0][0].wrapping_add(1);
            c.packet(0, &p)
        }),
        AllmRule::AllmSinkResponse => allm_stream(|c| {
            c.packet(5, &HfVsif::new(true).to_packet());
            c.sink_state(5 + ONE_SECOND + 1, false);
        }),
    }
}

#[test]
fn every_allm_rule_is_caught_alone() {
    for r in AllmRule::ALL {
        assert_eq!(trip_allm(*r), vec![*r], "{r:?}");
    }
}

#[test]
fn clean_allm_stream_and_transitions() {
    let r = allm_stream(|c| {
        c.packet(0, &HfVsif::new(false).to_packet());
        c.packet(1000, &HfVsif::new(true).to_packet());
        c.sink_state(1000 + ONE_SECOND, true);
        c.packet(2 * ONE_SECOND, &HfVsif::new(false).to_packet());
        c.sink_state(2 * ONE_SECOND + 10, true);
        c.sink_state(2 * ONE_SECOND + ONE_SECOND, false);
        c.sink_state(4 * ONE_SECOND, false);
    });
    assert!(r.is_empty(), "{r:?}");
}

#[test]
fn allm_response_is_ps_exact_at_one_second() {
    let ok = allm_stream(|c| {
        c.packet(7, &HfVsif::new(true).to_packet());
        c.sink_state(7 + ONE_SECOND, false);
    });
    assert!(ok.is_empty(), "exactly 1 s is allowed");
    let bad = allm_stream(|c| {
        c.packet(7, &HfVsif::new(true).to_packet());
        c.sink_state(7 + ONE_SECOND + 1, false);
    });
    assert_eq!(bad, vec![AllmRule::AllmSinkResponse], "one ps later is not");
    // the user's own low-latency selection keeps the sink in low latency when ALLM_Mode clears
    let user = allm_stream(|c| {
        c.set_user(true);
        c.packet(0, &HfVsif::new(true).to_packet());
        c.sink_state(10, true);
        c.packet(100, &HfVsif::new(false).to_packet());
        c.sink_state(100 + 5 * ONE_SECOND, true);
    });
    assert!(user.is_empty(), "{user:?}");
}

#[test]
fn hf_vsif_length_limit_27() {
    let mk = |len: usize| {
        let mut p = HfVsif::new(false).to_packet();
        p.hb[2] = len as u8;
        let mut b = p.body();
        b[0] = 0;
        let sum = p.hb.iter().chain(b[..=len.min(27)].iter()).fold(0u8, |a, x| a.wrapping_add(*x));
        b[0] = 0u8.wrapping_sub(sum);
        Packet::from_body(p.hb, &b)
    };
    let ok = allm_stream(|c| c.packet(0, &mk(27)));
    assert!(ok.is_empty(), "{ok:?}");
    let bad = allm_stream(|c| c.packet(0, &mk(28)));
    assert_eq!(bad, vec![AllmRule::HfVsifFormat]);
}

#[test]
fn hf_vsif_other_format_faults_are_the_format_rule() {
    for f in [
        (|v: &mut HfVsif| v.reserved = 1) as fn(&mut HfVsif),
        |v| v.rest = vec![0, 0, 1],
    ] {
        assert_eq!(allm_stream(|c| c.packet(0, &vsif_pkt(f))), vec![AllmRule::HfVsifFormat]);
    }
    // 3D payload is allowed with 3D_Valid set
    assert!(allm_stream(|c| c.packet(0, &vsif_pkt(|v| {
        v.three_d_valid = true;
        v.rest = vec![0x80, 1, 2]
    })))
    .is_empty());
    // another vendor's InfoFrame (a 1.4 VSIF, or the Forum OUI with one bit wrong) is not an HF-VSIF and is not judged
    assert!(allm_stream(|c| c.packet(0, &vsif_pkt(|v| v.oui = [0xD8, 0x5D, 0xC5]))).is_empty());
    let v14 = Packet::infoframe(0x81, 1, &[0x03, 0x0C, 0x00, 0x00, 0x00]);
    assert!(allm_stream(|c| c.packet(0, &v14)).is_empty());
    assert!(is_hf_vsif(&HfVsif::new(true).to_packet()) && !is_hf_vsif(&v14));
}

#[test]
fn hf_vsif_round_trips_and_sink_state_machine() {
    let v = HfVsif { ccbpc: 3, ..HfVsif::new(true) };
    assert_eq!(HfVsif::from_packet(&v.to_packet()), Some(v));
    assert_eq!(OUI, [0xD8, 0x5D, 0xC4]);
    let mut s = AllmSink::new(true);
    s.hf_vsif(0, &HfVsif::new(true));
    assert!(!s.low_latency(99_999_999_999) && s.low_latency(100_000_000_000));
    s.hf_vsif(ONE_SECOND, &HfVsif::new(false));
    assert!(s.low_latency(ONE_SECOND) && !s.low_latency(2 * ONE_SECOND));
    s.set_user(3 * ONE_SECOND, true);
    s.hf_vsif(4 * ONE_SECOND, &HfVsif::new(true));
    s.hf_vsif_lost(5 * ONE_SECOND);
    assert!(s.low_latency(9 * ONE_SECOND), "the user's selection stays");
    let mut n = AllmSink::new(false);
    n.hf_vsif(0, &HfVsif::new(true));
    assert!(!n.low_latency(10 * ONE_SECOND), "a sink without ALLM ignores it");
}

#[test]
fn the_hf_vsif_rules_are_2_0_rules_with_a_changed_pb5() {
    // 2.0 reserves PB5 bits 7:1: ALLM_Mode and CCBPC are format errors there, legal in 2.1; the capability rule is 2.1 only
    let c = HfVsdb { allm: false, ..caps() };
    let mut k = AllmChecker::new(Rev::V20, &c);
    k.packet(0, &HfVsif::new(true).to_packet());
    assert_eq!(k.rules(), vec![AllmRule::HfVsifFormat]);
    let mut k = AllmChecker::new(Rev::V20, &c);
    k.packet(0, &HfVsif::new(false).to_packet());
    assert!(k.rules().is_empty());
    let mut bad = HfVsif::new(false).to_packet();
    bad.sb[0][0] = bad.sb[0][0].wrapping_add(1);
    let mut k = AllmChecker::new(Rev::V20, &c);
    k.packet(0, &bad);
    assert_eq!(k.rules(), vec![AllmRule::HfVsifChecksum]);
    assert_eq!(hdmi::rev::since(AllmRule::HfVsifFormat.id()), Rev::V20);
    assert_eq!(hdmi::rev::since(AllmRule::AllmCapability.id()), Rev::V21);
    let mut k = AllmChecker::new(Rev::V14, &c);
    k.packet(0, &bad);
    assert!(k.rules().is_empty(), "1.4 has no HF-VSIF");
}

#[test]
fn a_21_checker_is_silent_for_older_revisions() {
    for rev in [Rev::V14, Rev::V20] {
        let c = HfVsdb { allm: false, ..caps() };
        let mut k = AllmChecker::new(rev, &c);
        k.packet(0, &HfVsif::new(true).to_packet());
        assert!(!k.rules().contains(&AllmRule::AllmCapability) && (rev > Rev::V14 || k.rules().is_empty()));
        let mut e = EmpChecker::new(rev, &c);
        e.packet(0, blank(), &single(1, 1, 0, |_| {}));
        assert!(e.rules().is_empty());
        let mut v = VrrChecker::new(rev, &c, Base::p1080_60());
        v.frame(0, &VtemSeen::Absent, &Frame::of(&Base::p1080_60(), 1, 100), 16);
        assert!(v.rules().is_empty());
        assert!(check_edid(&HfVsdb { vrrmin: 60, ..c }, rev).is_empty());
    }
}

// ---------------------------------------------------------------- EMP transport

fn blank() -> Pos {
    Pos { in_active: false, lines_to_next_active: 100 }
}

fn emp_checker() -> EmpChecker {
    let mut c = EmpChecker::new(Rev::V21, &caps());
    c.vendor_ouis = vec![[1, 2, 3]];
    c.supported = vec![(2, 5)];
    c.set_fapa(45, 1);
    c
}

fn single(org: u8, tag: u16, ds_type: u8, f: impl FnOnce(&mut DataSet)) -> Packet {
    let mut ds = DataSet::new(org, tag, ds_type, &[9, 8, 7, 6]);
    f(&mut ds);
    ds.to_packets().remove(0)
}

fn set_pkts(org: u8, tag: u16, ds_type: u8, n: usize, f: impl FnOnce(&mut DataSet)) -> Vec<Packet> {
    let mut ds = DataSet::new(org, tag, ds_type, &vec![0x5A; n]);
    f(&mut ds);
    ds.to_packets()
}

fn feed(c: &mut EmpChecker, p: &[Packet]) {
    for x in p {
        c.packet(0, blank(), x);
    }
}

fn vendor_set(f: impl FnOnce(&mut DataSet)) -> Vec<Packet> {
    let mut d = vec![1, 2, 3];
    d.extend_from_slice(&[7; 10]);
    let mut ds = DataSet::new(0, 4, 1, &d);
    f(&mut ds);
    ds.to_packets()
}

fn trip_emp(r: EmpRule) -> Vec<EmpRule> {
    let mut c = emp_checker();
    match r {
        EmpRule::Header => {
            let mut p = single(2, 5, 1, |_| {});
            p.hb[1] |= 1;
            feed(&mut c, &[p]);
            c.end_mtw(1);
        }
        EmpRule::Sequence => {
            let mut p = set_pkts(2, 5, 1, 60, |_| {});
            p[1].hb[2] = 2;
            feed(&mut c, &p[..2]);
            let mut third = p[2];
            third.hb[2] = 3;
            feed(&mut c, &[third]);
            c.end_mtw(1);
        }
        EmpRule::LastFlag => {
            let mut p = single(2, 5, 1, |_| {});
            p.hb[1] &= !0x40;
            feed(&mut c, &[p]);
            c.end_mtw(1);
        }
        EmpRule::Fields => {
            let mut p = single(2, 5, 1, |_| {});
            let mut b = p.body();
            b[1] = 1;
            p = Packet::from_body(p.hb, &b);
            feed(&mut c, &[p]);
            c.end_mtw(1);
        }
        EmpRule::UniqueSet => {
            feed(&mut c, &[single(2, 5, 2, |d| d.new = false)]);
            c.end_mtw(1);
        }
        EmpRule::Mlds => {
            let mut ds = DataSet::new(2, 5, 1, &[]);
            ds.end = true;
            ds.new = true;
            feed(&mut c, &ds.to_packets());
            c.end_mtw(1);
        }
        EmpRule::New => {
            feed(&mut c, &[single(2, 5, 0, |_| {})]);
            c.end_mtw(1);
            feed(&mut c, &[single(2, 5, 0, |_| {})]);
            c.end_mtw(2);
        }
        EmpRule::DsTypeStable => {
            feed(&mut c, &[single(2, 5, 0, |_| {})]);
            c.end_mtw(1);
            feed(&mut c, &[single(2, 5, 1, |d| d.new = false)]);
            c.end_mtw(2);
        }
        EmpRule::OncePerMtw => {
            feed(&mut c, &[single(2, 5, 1, |_| {}), single(2, 5, 1, |d| d.new = false)]);
            c.end_mtw(1);
        }
        EmpRule::WholeMtw => {
            let p = set_pkts(2, 5, 1, 60, |_| {});
            feed(&mut c, &p[..1]);
            c.end_mtw(1);
        }
        EmpRule::NoInterleave => {
            let p = set_pkts(2, 5, 1, 60, |_| {});
            feed(&mut c, &p[..1]);
            c.supported.push((3, 9));
            feed(&mut c, &[single(3, 9, 1, |_| {})]);
            c.end_mtw(1);
        }
        EmpRule::Period => {
            feed(&mut c, &[single(2, 5, 0, |_| {})]);
            for i in 0..10 {
                c.end_mtw(i);
            }
        }
        EmpRule::Fapa => {
            c.packet(0, Pos { in_active: false, lines_to_next_active: 21 }, &single(2, 5, 1, |d| d.sync = true));
            c.end_mtw(1);
        }
        EmpRule::Support => {
            feed(&mut c, &[single(3, 9, 1, |_| {})]);
            c.end_mtw(1);
        }
        EmpRule::VtemParams => {
            let mut ds = Vtem::default().data_set();
            ds.sync = true;
            feed(&mut c, &ds.to_packets());
            c.end_mtw(1);
        }
    }
    c.rules()
}

#[test]
fn every_emp_rule_is_caught_alone() {
    for r in EmpRule::ALL {
        assert_eq!(trip_emp(*r), vec![*r], "{r:?}");
    }
}

#[test]
fn clean_emp_streams() {
    let mut c = emp_checker();
    // a multi-EMP vendor set, a CTA set, a periodic VTEM and a unique set, over several MTWs
    for mtw in 0..12u64 {
        feed(&mut c, &vendor_set(|d| d.new = mtw == 0 || mtw == 5));
        let mut ds = Vtem { vrr_en: true, base_rate: 60, ..Default::default() }.data_set();
        ds.new = mtw == 0;
        feed(&mut c, &ds.to_packets());
        if mtw % 3 == 0 {
            feed(&mut c, &[single(2, 5, 2, |_| {})]);
        }
        c.end_mtw(mtw);
    }
    assert!(c.rules().is_empty(), "DS_Type 1 may set New at will: {:?}", c.violations);
    let mut c = emp_checker();
    for mtw in 0..12u64 {
        feed(&mut c, &vendor_set(|d| d.new = mtw == 0));
        c.end_mtw(mtw);
    }
    assert!(c.rules().is_empty(), "{:?}", c.violations);
}

#[test]
fn emp_header_limits_and_wrap_of_the_sequence_index() {
    // Organization_ID 3 is the last defined one, 4 is reserved
    let mut c = emp_checker();
    c.supported.push((3, 1));
    c.packet(0, blank(), &single(3, 1, 1, |_| {}));
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    let mut c = emp_checker();
    c.supported.push((4, 1));
    c.packet(0, blank(), &single(4, 1, 1, |_| {}));
    assert_eq!(c.rules(), vec![EmpRule::Fields]);
    // a set of 7133 + 1 bytes crosses Sequence_Index 255 -> 0
    let mut c = emp_checker();
    let p = set_pkts(2, 5, 1, 21 + 28 * 300, |_| {});
    assert_eq!(p.len(), 301);
    assert_eq!((p[255].hb[2], p[256].hb[2]), (255, 0));
    feed(&mut c, &p);
    c.end_mtw(0);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    assert_eq!(DataSet::emps(21), 1);
    assert_eq!(DataSet::emps(22), 2);
    assert_eq!(DataSet::emps(49), 2);
    assert_eq!(DataSet::emps(50), 3);
    assert_eq!(DataSet::emps(0), 1);
}

#[test]
fn vendor_set_length_limit_3_and_the_oui() {
    // Data_Set_Length 3 (an MLDS for Organization_ID 0) with End = 1, New = 0 is clean
    let mut c = emp_checker();
    let mut ds = DataSet::new(0, 4, 1, &[1, 2, 3]);
    ds.end = true;
    ds.new = false;
    feed(&mut c, &ds.to_packets());
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    // 2 bytes: below the minimum
    let mut c = emp_checker();
    feed(&mut c, &DataSet::new(0, 4, 1, &[1, 2]).to_packets());
    assert_eq!(c.rules(), vec![EmpRule::Mlds, EmpRule::Support]);
    // OUI 0
    let mut c = emp_checker();
    c.vendor_ouis.push([0, 0, 0]);
    feed(&mut c, &DataSet::new(0, 4, 1, &[0, 0, 0, 5]).to_packets());
    assert_eq!(c.rules(), vec![EmpRule::Fields]);
}

#[test]
fn emp_period_is_9_mtws_at_the_limit() {
    // sent in MTW 0 and 9: eight empty MTWs in between pass
    let mut c = emp_checker();
    feed(&mut c, &[single(2, 5, 1, |_| {})]);
    for i in 0..9 {
        c.end_mtw(i);
    }
    feed(&mut c, &[single(2, 5, 1, |d| d.new = false)]);
    c.end_mtw(9);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    // nine empty MTWs fail (and a DS_Type 2 set is exempt)
    let mut c = emp_checker();
    feed(&mut c, &[single(2, 5, 1, |_| {})]);
    for i in 0..10 {
        c.end_mtw(i);
    }
    assert_eq!(c.rules(), vec![EmpRule::Period]);
    let mut c = emp_checker();
    feed(&mut c, &[single(2, 5, 2, |_| {})]);
    for i in 0..30 {
        c.end_mtw(i);
    }
    assert!(c.rules().is_empty());
}

#[test]
fn fapa_end_is_fva_factor_times_half_the_vblank() {
    assert_eq!(fapa_end(45, 1), 22);
    assert_eq!(fapa_end(45, 3), 66);
    assert_eq!(fapa_end(46, 1), 23);
    for (lines, ok) in [(22u32, true), (21, false), (1000, true)] {
        let mut c = emp_checker();
        c.packet(0, Pos { in_active: false, lines_to_next_active: lines }, &single(2, 5, 1, |d| d.sync = true));
        assert_eq!(c.rules().is_empty(), ok, "{lines}");
    }
    // with FVA_Factor 3 the end moves to 66 lines
    let mut c = emp_checker();
    c.set_fapa(45, 3);
    c.packet(0, Pos { in_active: false, lines_to_next_active: 65 }, &single(2, 5, 1, |d| d.sync = true));
    assert_eq!(c.rules(), vec![EmpRule::Fapa]);
    // horizontal blanking of the active region: only with FAPA_start_location = 1
    for (start, ok) in [(false, false), (true, true)] {
        let cp = HfVsdb { fapa_start_location: start, ..caps() };
        let mut c = EmpChecker::new(Rev::V21, &cp);
        c.supported = vec![(2, 5)];
        c.packet(0, Pos { in_active: true, lines_to_next_active: 0 }, &single(2, 5, 1, |d| d.sync = true));
        assert_eq!(c.rules().is_empty(), ok);
    }
    // Sync = 0 data sets may go anywhere
    let mut c = emp_checker();
    c.packet(0, Pos { in_active: true, lines_to_next_active: 0 }, &single(2, 5, 1, |_| {}));
    assert!(c.rules().is_empty());
}

#[test]
fn new_flag_rules_by_ds_type() {
    // DS_Type 1: New may be set at will, cleared only for duplicates
    let mut c = emp_checker();
    feed(&mut c, &[single(2, 5, 1, |_| {})]);
    c.end_mtw(0);
    feed(&mut c, &[single(2, 5, 1, |d| d.new = true)]);
    c.end_mtw(1);
    feed(&mut c, &[single(2, 5, 1, |d| d.new = false)]);
    c.end_mtw(2);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    feed(&mut c, &[single(2, 5, 1, |d| {
        d.new = false;
        d.data = vec![1, 1, 1, 1];
        d.length = 4;
    })]);
    assert_eq!(c.rules(), vec![EmpRule::New]);
    // DS_Type 0: a changed payload must set New
    let mut c = emp_checker();
    feed(&mut c, &[single(2, 5, 0, |_| {})]);
    c.end_mtw(0);
    feed(&mut c, &[single(2, 5, 0, |d| {
        d.new = true;
        d.data = vec![1, 1, 1, 1];
    })]);
    c.end_mtw(1);
    assert!(c.rules().is_empty());
    // after End the next transmission is a restart
    let mut c = emp_checker();
    feed(&mut c, &[single(2, 5, 1, |_| {})]);
    c.end_mtw(0);
    feed(&mut c, &[single(2, 5, 1, |d| d.end = true)]);
    c.end_mtw(1);
    feed(&mut c, &[single(2, 5, 1, |d| d.new = false)]);
    assert_eq!(c.rules(), vec![EmpRule::New]);
}

#[test]
fn em_sink_times_out_after_10_sequential_mtws() {
    let mut s = EmSink::new();
    s.receive(&single_set(1));
    assert!(s.applies(2, 5));
    for i in 0..9 {
        s.end_mtw();
        assert!(s.applies(2, 5), "after {} MTWs", i + 1);
    }
    s.end_mtw();
    assert!(!s.applies(2, 5), "10 sequential MTWs without it: timed out");
    // DS_Type 2 sets apply once and never time out / persist
    let mut s = EmSink::new();
    let mut u = single_set(2);
    u.end = true;
    s.receive(&u);
    assert!(!s.applies(2, 5));
    // End = 1 discontinues
    let mut s = EmSink::new();
    s.receive(&single_set(1));
    let mut e = single_set(1);
    e.end = true;
    s.receive(&e);
    assert!(!s.applies(2, 5));
}

fn single_set(ds_type: u8) -> DataSet {
    DataSet::new(2, 5, ds_type, &[1, 2, 3, 4])
}

// ---------------------------------------------------------------- VRR / FVA

fn vcaps() -> HfVsdb {
    HfVsdb { allm: true, fva: true, vrrmin: 40, ..HfVsdb::scdc() }
}

fn vrr_frames(caps: &HfVsdb, base: Base, vic: u8, frames: &[(Vtem, u32, i64)], f: impl FnOnce(&mut VrrChecker)) -> Vec<VrrRule> {
    let mut c = VrrChecker::new(Rev::V21, caps, base);
    f(&mut c);
    for (i, (v, ff, m)) in frames.iter().enumerate() {
        c.frame(i as u64 * 1_000, &VtemSeen::Vtem(*v), &Frame::of(&base, *ff, *m), vic);
    }
    c.rules()
}

fn on(mut f: impl FnMut(&mut Vtem)) -> Vtem {
    let mut v = Vtem { vrr_en: true, ..Default::default() };
    f(&mut v);
    v
}

fn trip_vrr(r: VrrRule) -> Vec<VrrRule> {
    let b = Base::p1080_60();
    let b120 = Base::p1080_120();
    let cc = vcaps();
    match r {
        VrrRule::VtemReserved => vrr_frames(&cc, b, 16, &[(Vtem { res0: 1, ..Default::default() }, 1, 0)], |_| {}),
        VrrRule::VtemDisabled => vrr_frames(&cc, b, 16, &[(Vtem { m_const: true, ..Default::default() }, 1, 0)], |_| {}),
        VrrRule::VtemVic => vrr_frames(&cc, b, 16, &[(on(|v| v.base_rate = 60), 1, 100)], |_| {}),
        VrrRule::VtemBaseRate => vrr_frames(&cc, b, 0, &[(on(|v| { v.base_rate = 49; v.base_vfront = 4 }), 1, 100)], |_| {}),
        VrrRule::VtemAccurate => vrr_frames(&cc, b, 0, &[(on(|v| { v.base_rate = 61; v.base_vfront = 4 }), 1, 100)], |_| {}),
        VrrRule::FvaFactorMax => vrr_frames(&cc, b, 16, &[(Vtem { fva_m1: 2, ..Default::default() }, 3, 0)], |c| c.bps_available = Some(bps_tmds(0, 75))),
        VrrRule::FvaConstant => vrr_frames(&cc, b, 16, &[(Vtem { fva_m1: 1, ..Default::default() }, 2, 0), (Vtem { fva_m1: 2, ..Default::default() }, 3, 0)], |_| {}),
        VrrRule::FvaAccurate => vrr_frames(&cc, b, 16, &[(Vtem::default(), 2, 0)], |_| {}),
        VrrRule::VrrCapability => vrr_frames(&HfVsdb { vrrmin: 0, ..cc.clone() }, b, 16, &[(on(|_| {}), 1, 100)], |_| {}),
        VrrRule::MvrrMax => vrr_frames(&cc, b, 16, &[(on(|_| {}), 1, mmax(&b, 1, 40) + 1)], |_| {}),
        VrrRule::MvrrMin => vrr_frames(&HfVsdb { vrrmin: 24, vrrmax: 100, ..cc.clone() }, b120, 63, &[(on(|_| {}), 1, 224)], |_| {}),
        VrrRule::MvrrNegative => vrr_frames(&cc, b, 16, &[(on(|_| {}), 1, -1)], |_| {}),
        VrrRule::MDelta => vrr_frames(&HfVsdb { mdelta: true, ..cc.clone() }, b, 16, &[(on(|_| {}), 1, 0), (on(|_| {}), 1, 563)], |_| {}),
        VrrRule::MConstPair => vrr_frames(&cc, b, 16, &[(on(|v| v.m_const = true), 1, 100), (on(|v| v.m_const = true), 1, 102)], |_| {}),
        VrrRule::MConstError => {
            let tt = 40_000_000_000u64;
            let mut c = VrrChecker::new(Rev::V21, &cc, b);
            c.target_ps = Some(tt);
            for i in 0..3 {
                let mut f = Frame::of(&b, 1, 100);
                f.period_ps = tt + tt / 1500;
                c.frame(i, &VtemSeen::Vtem(on(|v| v.m_const = true)), &f, 16);
            }
            c.rules()
        }
        VrrRule::CinemaVrr => {
            let mut c = VrrChecker::new(Rev::V21, &HfVsdb { cinema_vrr: true, ..cc.clone() }, b);
            c.target_ps = Some(41_708_333_334);
            let mut f = Frame::of(&b, 1, 100);
            f.period_ps = 41_708_333_334;
            c.frame(0, &VtemSeen::Vtem(on(|v| v.m_const = true)), &f, 16);
            c.rules()
        }
        VrrRule::VrrBaseRate => {
            let slow = Base { pclk_hz: 99_000_000, ..b };
            vrr_frames(&cc, slow, 16, &[(on(|_| {}), 1, 0)], |_| {})
        }
        VrrRule::VtemMissing => {
            let mut c = VrrChecker::new(Rev::V21, &cc, b);
            c.frame(0, &VtemSeen::Absent, &Frame::of(&b, 1, 100), 16);
            c.rules()
        }
        VrrRule::VrrEdid => check_edid(&HfVsdb { vrrmin: 49, ..cc.clone() }, Rev::V21).iter().map(|v| v.rule).collect(),
    }
}

#[test]
fn every_vrr_rule_is_caught_alone() {
    for r in VrrRule::ALL {
        assert_eq!(trip_vrr(*r), vec![*r], "{r:?}");
    }
}

#[test]
fn clean_vrr_streams() {
    let b = Base::p1080_60();
    let cc = HfVsdb { cnmvrr: true, vrrmax: 100, cinema_vrr: true, mdelta: true, ..vcaps() };
    // VRR with FVA 2 and negative MVRR (CNMVRR), VIC 0 timing description, constant factor
    let v = Vtem { vrr_en: true, fva_m1: 1, base_vfront: 4, base_rate: 60, ..Default::default() };
    let r = vrr_frames(&cc, b, 0, &[(v, 2, -900), (v, 2, -800), (v, 2, 0), (v, 2, 500)], |c| c.bps_available = Some(bps_tmds(0, 75)));
    assert!(r.is_empty(), "{r:?}");
    // FVA alone, VRR off
    let r = vrr_frames(&cc, b, 16, &[(Vtem { fva_m1: 1, ..Default::default() }, 2, 0)], |_| {});
    assert!(r.is_empty(), "{r:?}");
    assert!(check_edid(&cc, Rev::V21).is_empty());
    // 60 Hz -> 23.976 Hz: MVRR 1690 / 1691 with M_CONST and the running error check of Table 7-20 (target 1001/24 s)
    let cc = HfVsdb { cinema_vrr: true, ..vcaps() };
    let mut c = VrrChecker::new(Rev::V21, &cc, b);
    c.target_ps = Some(41_708_333_333);
    let v = on(|v| v.m_const = true);
    let tt = 41_708_333_333i128;
    let mut cum = 0i128;
    let mut m = 1690;
    for i in 0..400u64 {
        let mut f = Frame::of(&b, 1, m);
        f.period_ps = (((m as i128 + 1125) * 2200 * 1_000_000_000_000 / 148_500_000) as u64).max(1);
        c.frame(i, &VtemSeen::Vtem(v), &f, 16);
        cum += f.period_ps as i128 - tt;
        m = if cum > 0 { 1690 } else { 1691 };
    }
    assert!(c.rules().is_empty(), "{:?}", c.violations);
}

#[test]
fn vtem_payload_layout_table_10_31() {
    let v = Vtem { vrr_en: true, m_const: true, fva_m1: 0xA, base_vfront: 0x5C, rb: true, base_rate: 0x3FF, res0: 0, res2: 0 };
    assert_eq!(v.data(), [0xA3, 0x5C, 0x07, 0xFF]);
    assert_eq!(Vtem::parse(&v.data()), v);
    let ds = v.data_set();
    assert_eq!((ds.org, ds.tag, ds.ds_type, ds.sync, ds.vfr, ds.afr, ds.length), (1, 1, 0, false, true, false, 4));
    assert_eq!(v.fva_factor(), 11);
}

#[test]
fn limits_at_the_edge() {
    let b = Base::p1080_60();
    let cc = vcaps();
    let mvrr = |m: i64| vrr_frames(&cc, b, 16, &[(on(|_| {}), 1, m)], |_| {});
    assert!(mvrr(mmax(&b, 1, 40)).is_empty());
    assert_eq!(mvrr(mmax(&b, 1, 40) + 1), vec![VrrRule::MvrrMax]);
    assert!(mvrr(0).is_empty());
    assert_eq!(mvrr(-1), vec![VrrRule::MvrrNegative]);
    // Base_Refresh_Rate 50 / 49 and 1023
    let brr = |r: u16| vrr_frames(&cc, Base { pclk_hz: 148_500_000 * 50 / 60, ..b }, 0, &[(on(|v| { v.base_rate = r; v.base_vfront = 4 }), 1, 100)], |_| {});
    assert_eq!(brr(49), vec![VrrRule::VtemBaseRate]);
    assert!(brr(50).is_empty());
    // VRR base rate: exactly 50 Hz passes, 1 Hz of pclk less is below 50 Hz
    let at50 = Base { pclk_hz: 50 * 2200 * 1125, ..b };
    assert!(vrr_frames(&cc, at50, 16, &[(on(|_| {}), 1, 0)], |_| {}).is_empty());
    let below = Base { pclk_hz: 50 * 2200 * 1125 - 1, ..b };
    assert_eq!(vrr_frames(&cc, below, 16, &[(on(|_| {}), 1, 0)], |_| {}), vec![VrrRule::VrrBaseRate]);
    // FVA_FactorMAX: 2 for 1080p60 at 375 MHz
    let fv = |f: u32| vrr_frames(&cc, b, 16, &[(Vtem { fva_m1: (f - 1) as u8, ..Default::default() }, f, 0)], |c| c.bps_available = Some(bps_tmds(0, 75)));
    assert!(fv(2).is_empty());
    assert_eq!(fv(3), vec![VrrRule::FvaFactorMax]);
    // VRRMIN 48 / 49 and VRRMAX 99 / 100 in the EDID
    let e = |c: HfVsdb| check_edid(&c, Rev::V21).len();
    assert_eq!(e(HfVsdb { vrrmin: 48, ..vcaps() }), 0);
    assert_eq!(e(HfVsdb { vrrmin: 49, ..vcaps() }), 1);
    assert_eq!(e(HfVsdb { vrrmax: 100, ..vcaps() }), 0);
    assert_eq!(e(HfVsdb { vrrmax: 99, ..vcaps() }), 1);
    assert_eq!(e(HfVsdb { vrrmin: 0, vrrmax: 100, ..vcaps() }), 1);
    assert_eq!(e(HfVsdb { cnmvrr: true, ..vcaps() }), 0);
    assert_eq!(e(HfVsdb { cnmvrr: true, fva: false, ..vcaps() }), 1);
    assert_eq!(e(HfVsdb { cnmvrr: true, vrrmin: 0, ..vcaps() }), 1);
}

#[test]
fn mdelta_and_mconst_limits() {
    let b = Base::p1080_60();
    let cc = HfVsdb { mdelta: true, ..vcaps() };
    let md = |m2: i64| vrr_frames(&cc, b, 16, &[(on(|_| {}), 1, 0), (on(|_| {}), 1, m2)], |_| {});
    assert!(md(562).is_empty());
    assert_eq!(md(563), vec![VrrRule::MDelta]);
    assert!(md(-0).is_empty());
    // M_CONST pair: values 100 / 101 pass, 100 / 102 fail; clearing M_CONST restarts the run
    let mc = |a: i64, c2: i64| {
        let v = on(|v| v.m_const = true);
        vrr_frames(&vcaps(), b, 16, &[(v, 1, a), (v, 1, c2)], |_| {})
    };
    assert!(mc(100, 101).is_empty() && mc(101, 100).is_empty() && mc(100, 100).is_empty());
    assert_eq!(mc(100, 102), vec![VrrRule::MConstPair]);
    // error: exactly 0.1 % accumulated for two frames passes, one ps more fails on the second frame in a row
    let tt = 40_000_000_000u64;
    let run = |extra: i128, frames: usize| {
        let mut c = VrrChecker::new(Rev::V21, &vcaps(), b);
        c.target_ps = Some(tt);
        for i in 0..frames {
            let mut f = Frame::of(&b, 1, 100);
            f.period_ps = if i == 0 { (tt as i128 + (tt as i128 / 1000) + extra) as u64 } else { tt };
            c.frame(i as u64, &VtemSeen::Vtem(on(|v| v.m_const = true)), &f, 16);
        }
        c.rules()
    };
    assert!(run(0, 4).is_empty(), "exactly 0.1 %");
    assert!(run(1, 1).is_empty(), "one frame over the limit is allowed");
    assert_eq!(run(1, 2), vec![VrrRule::MConstError], "the second frame in a row over the limit");
    // CinemaVRR floor 24/1.001 Hz in ps: 41 708 333 333 passes, one ps more fails
    for (tp, ok) in [(41_708_333_333u64, true), (41_708_333_334, false)] {
        let mut c = VrrChecker::new(Rev::V21, &HfVsdb { cinema_vrr: true, ..vcaps() }, b);
        c.target_ps = Some(tp);
        let mut f = Frame::of(&b, 1, 100);
        f.period_ps = tp;
        c.frame(0, &VtemSeen::Vtem(on(|v| v.m_const = true)), &f, 16);
        assert_eq!(c.rules().is_empty(), ok, "{tp}");
    }
    // with CinemaVRR the VRRMIN bound does not apply while M_CONST is set
    let mut c = VrrChecker::new(Rev::V21, &HfVsdb { cinema_vrr: true, ..vcaps() }, b);
    let v = on(|v| v.m_const = true);
    c.frame(0, &VtemSeen::Vtem(v), &Frame::of(&b, 1, mmax(&b, 1, 40) + 500), 16);
    assert!(c.rules().is_empty());
    let mut c = VrrChecker::new(Rev::V21, &vcaps(), b);
    c.frame(0, &VtemSeen::Vtem(v), &Frame::of(&b, 1, mmax(&b, 1, 40) + 500), 16);
    assert_eq!(c.rules(), vec![VrrRule::MvrrMax]);
}

#[test]
fn fva_constant_may_change_after_a_reconfiguration() {
    let b = Base::p1080_60();
    let mut c = VrrChecker::new(Rev::V21, &vcaps(), b);
    c.frame(0, &VtemSeen::Vtem(Vtem { fva_m1: 1, ..Default::default() }), &Frame::of(&b, 2, 0), 16);
    c.reconfigure();
    c.frame(1, &VtemSeen::Vtem(Vtem { fva_m1: 2, ..Default::default() }), &Frame::of(&b, 3, 0), 16);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
}

#[test]
fn vtem_missing_and_absent_equals_disabled() {
    let b = Base::p1080_60();
    let mut c = VrrChecker::new(Rev::V21, &vcaps(), b);
    c.frame(0, &VtemSeen::Absent, &Frame::of(&b, 1, 0), 16);
    c.frame(1, &VtemSeen::Disabled, &Frame::of(&b, 1, 0), 16);
    assert!(c.rules().is_empty());
    c.frame(2, &VtemSeen::Disabled, &Frame::of(&b, 2, 0), 16);
    assert_eq!(c.rules(), vec![VrrRule::VtemMissing]);
}

#[test]
fn combined_checker_end_to_end_at_packet_level() {
    use hdmi::ext::checker::ExtChecker;
    let b = Base::p1080_60();
    let cc = HfVsdb { allm: true, fva: true, vrrmin: 40, ..HfVsdb::scdc() };
    let mut x = ExtChecker::new(Rev::V21, &cc, b);
    x.vic = 16;
    let v = Vtem { vrr_en: true, base_rate: 0, ..Default::default() };
    for (i, m) in [0i64, 50, 120].into_iter().enumerate() {
        let mut ds = v.data_set();
        ds.new = i == 0;
        for p in ds.to_packets() {
            x.packet(i as u64 * 100, blank(), &p);
        }
        x.packet(i as u64 * 100 + 1, blank(), &HfVsif::new(i == 1).to_packet());
        x.end_mtw(i as u64 * 100 + 50, &Frame::of(&b, 1, m));
    }
    assert!(x.ids().is_empty(), "{:?}", x.drain());
    assert_eq!((x.emps, x.vsifs, x.mtws), (3, 3, 3));
    x.packet(1000, blank(), &HfVsif::new(true).to_packet());
    let mut ds = v.data_set();
    ds.new = false;
    for p in ds.to_packets() {
        x.packet(1001, blank(), &p);
    }
    assert!(x.ids().is_empty());
    x.end_mtw(2000, &Frame::of(&b, 1, 100_000));
    assert_eq!(x.ids(), vec!["HDMI21-V10"]);
    assert_eq!(x.drain().len(), 1);
    assert!(x.drain().is_empty());
}

// ---------------------------------------------------------------- source mutation survivors (docs/ref/hdmi/mutation2.md)

#[test]
fn a_hf_vsif_shorter_than_pb5_is_a_format_fault_alone() {
    // Table 10-3: PB4 is the version and PB5 carries CCBPC / ALLM_Mode / 3D_Valid, so an HF-VSIF has Length 5 at least; the OUI alone (Length 3) already makes it an HF-VSIF
    for len in [3usize, 4] {
        let mut data = vec![OUI[0], OUI[1], OUI[2], 1];
        data.truncate(len);
        let p = Packet::infoframe(0x81, 1, &data);
        assert!(is_hf_vsif(&p), "Length {len}");
        assert_eq!(allm_stream(|c| c.packet(0, &p)), vec![AllmRule::HfVsifFormat], "Length {len}");
    }
    let p = Packet::infoframe(0x81, 1, &[OUI[0], OUI[1], OUI[2], 1, 0]);
    assert!(allm_stream(|c| c.packet(0, &p)).is_empty());
}

#[test]
fn emp_first_packet_sequence_reserved_bits_and_ds_type_3() {
    // Table 8-17: Sequence_Index 0 in the first EMP of a data set; PB0 bit 0 and PB1 are reserved (0); DS_Type 3 is reserved
    let mut c = emp_checker();
    let mut p = single(2, 5, 1, |_| {});
    p.hb[2] = 1;
    feed(&mut c, &[p]);
    c.end_mtw(1);
    assert_eq!(c.rules(), vec![EmpRule::Sequence]);
    let mut c = emp_checker();
    let p = single(2, 5, 1, |_| {});
    let mut b = p.body();
    b[0] |= 1;
    feed(&mut c, &[Packet::from_body(p.hb, &b)]);
    c.end_mtw(1);
    assert_eq!(c.rules(), vec![EmpRule::Fields], "PB0 bit 0");
    let mut c = emp_checker();
    c.supported.push((2, 6));
    feed(&mut c, &[single(2, 6, 3, |_| {})]);
    c.end_mtw(1);
    assert!(c.rules().contains(&EmpRule::Fields), "DS_Type 3: {:?}", c.rules());
    let mut c = emp_checker();
    c.supported.push((2, 6));
    feed(&mut c, &[single(2, 6, 0, |_| {})]);
    c.end_mtw(1);
    assert!(!c.rules().contains(&EmpRule::Fields));
}

#[test]
fn emp_continuation_packets_are_judged_on_their_own() {
    // Table 8-17 / 10.10.1: a packet that is not the first of a data set needs an open set, the Last flag marks the packet that completes it, and Sync = 1 data sets stay in the
    // FAPA in every packet (Sync = 0 sets may go anywhere)
    let p = set_pkts(2, 5, 1, 60, |_| {});
    assert_eq!(p.len(), 3);
    let mut c = emp_checker();
    c.packet(0, blank(), &p[1]);
    c.end_mtw(1);
    assert_eq!(c.rules(), vec![EmpRule::Sequence], "a continuation with no first packet");
    let mut q = p.clone();
    q[2].hb[1] &= !0x40;
    let mut c = emp_checker();
    feed(&mut c, &q);
    c.end_mtw(1);
    assert_eq!(c.rules(), vec![EmpRule::LastFlag], "the final packet without Last");
    let mut c = emp_checker();
    feed(&mut c, &p);
    c.end_mtw(1);
    assert!(c.rules().is_empty(), "a Sync = 0 data set outside the FAPA: {:?}", c.violations);
    let mut c = emp_checker();
    c.packet(0, blank(), &p[0]);
    c.packet(0, Pos { in_active: false, lines_to_next_active: 21 }, &p[1]);
    c.packet(0, blank(), &p[2]);
    c.end_mtw(1);
    assert!(c.rules().is_empty(), "a Sync = 0 continuation outside the FAPA: {:?}", c.violations);
    let p = set_pkts(2, 5, 1, 60, |d| d.sync = true);
    let mut c = emp_checker();
    c.packet(0, blank(), &p[0]);
    c.packet(0, Pos { in_active: false, lines_to_next_active: 21 }, &p[1]);
    c.packet(0, blank(), &p[2]);
    c.end_mtw(1);
    assert_eq!(c.rules(), vec![EmpRule::Fapa], "only the continuation is outside the FAPA");
    // a DS_Type 2 (unique) data set of the shortest length is no minimum length data set violation
    let mut c = emp_checker();
    feed(&mut c, &DataSet::new(2, 5, 2, &[]).to_packets());
    c.end_mtw(1);
    assert!(!c.rules().contains(&EmpRule::Mlds), "{:?}", c.violations);
}

#[test]
fn vtem_fields_with_vrr_off_are_each_a_vtem_disabled_fault() {
    // 10.10.2.4 Table 10-31: with VRR_EN = 0, M_CONST, Base_Vfront, Base_Refresh_Rate and RB are 0
    let b = Base::p1080_60();
    for f in [(|v: &mut Vtem| v.m_const = true) as fn(&mut Vtem), |v| v.base_vfront = 4, |v| v.base_rate = 60, |v| v.rb = true] {
        let mut v = Vtem::default();
        f(&mut v);
        assert_eq!(vrr_frames(&vcaps(), b, 16, &[(v, 1, 0)], |_| {}), vec![VrrRule::VtemDisabled], "{v:?}");
    }
}

#[test]
fn vtem_base_timing_fields_are_each_judged_and_the_rate_is_rounded_to_the_nearest_hz() {
    let b = Base::p1080_60();
    let ok = Vtem { vrr_en: true, base_vfront: 4, base_rate: 60, ..Default::default() };
    assert!(vrr_frames(&vcaps(), b, 0, &[(ok, 1, 0)], |_| {}).is_empty());
    for bad in [Vtem { base_vfront: 5, ..ok }, Vtem { rb: true, ..ok }, Vtem { base_rate: 61, ..ok }] {
        assert_eq!(vrr_frames(&vcaps(), b, 0, &[(bad, 1, 0)], |_| {}), vec![VrrRule::VtemAccurate], "{bad:?}");
    }
    // 59.500 Hz is 60 and 59.499 Hz is 59: rounding to the nearest Hz, half up
    for (pclk, hz, other) in [(147_262_500u64, 60u16, 59u16), (147_260_025, 59, 60)] {
        let bb = Base { pclk_hz: pclk, ..b };
        assert_eq!(bb.rate_mhz(), if hz == 60 { 59_500 } else { 59_499 });
        let v = |r: u16| Vtem { base_rate: r, ..ok };
        assert!(vrr_frames(&vcaps(), bb, 0, &[(v(hz), 1, 0)], |_| {}).is_empty(), "{pclk}");
        assert_eq!(vrr_frames(&vcaps(), bb, 0, &[(v(other), 1, 0)], |_| {}), vec![VrrRule::VtemAccurate], "{pclk}");
    }
}

#[test]
fn fva_capability_irregular_timing_mmax_for_every_vrrmin_and_negative_mvrr() {
    let b = Base::p1080_60();
    // FVA_Factor 2 needs the sink's FVA bit; factor 1 is no FVA
    let nofva = HfVsdb { fva: false, ..vcaps() };
    assert_eq!(vrr_frames(&nofva, b, 16, &[(Vtem { fva_m1: 1, ..Default::default() }, 2, 0)], |_| {}), vec![VrrRule::VrrCapability]);
    assert!(vrr_frames(&nofva, b, 16, &[(Vtem::default(), 1, 0)], |_| {}).is_empty());
    // a frame whose Vsync / Vback are no common multiple of the base timing has no observed factor: FVA_Factor_M1 = 0 is accurate
    let mut f = Frame::of(&b, 1, 0);
    f.vsync += 1;
    let mut c = VrrChecker::new(Rev::V21, &vcaps(), b);
    c.frame(0, &VtemSeen::Vtem(Vtem::default()), &f, 16);
    assert!(c.rules().is_empty(), "{:?}", c.violations);
    // MMAX is judged for VRRMIN = 1 as for any other non-zero VRRMIN
    let c1 = HfVsdb { vrrmin: 1, ..vcaps() };
    let m = mmax(&b, 1, 1);
    assert!(vrr_frames(&c1, b, 16, &[(on(|_| {}), 1, m)], |_| {}).is_empty());
    assert_eq!(vrr_frames(&c1, b, 16, &[(on(|_| {}), 1, m + 1)], |_| {}), vec![VrrRule::MvrrMax]);
    // a negative MVRR needs CNMVRR and an FVA factor above 1 together
    let cn = HfVsdb { cnmvrr: true, vrrmax: 100, ..vcaps() };
    assert_eq!(vrr_frames(&cn, b, 16, &[(on(|_| {}), 1, -1)], |_| {}), vec![VrrRule::MvrrNegative], "CNMVRR alone");
    assert_eq!(vrr_frames(&vcaps(), b, 16, &[(on(|v| v.fva_m1 = 1), 2, -1)], |_| {}), vec![VrrRule::MvrrNegative], "FVA alone");
    let r = vrr_frames(&cn, b, 16, &[(on(|v| v.fva_m1 = 1), 2, -900)], |_| {});
    assert!(r.is_empty(), "both: {r:?}");
}

#[test]
fn vendor_data_sets_with_oui_0_are_flagged_from_exactly_3_bytes() {
    // 10.10.1.2: Organization_ID 0 data sets start with the OUI; 0 is not an OUI. Exactly 3 bytes (the minimum), 4 bytes and more are judged, 2 bytes are too short for an OUI
    for n in [3usize, 4, 25] {
        let mut c = emp_checker();
        c.vendor_ouis.push([0, 0, 0]);
        let mut d = vec![0u8; n];
        if n > 3 {
            d[3] = 7;
        }
        let mut ds = DataSet::new(0, 4, 1, &d);
        if n == 3 {
            // the shape that is a clean minimum length data set
            ds.end = true;
            ds.new = false;
        }
        feed(&mut c, &ds.to_packets());
        c.end_mtw(1);
        assert_eq!(c.rules(), vec![EmpRule::Fields], "{n} bytes");
    }
    // two bytes are below the minimum even with End = 1, New = 0 (the shape that is clean for exactly 3 bytes)
    let mut c = emp_checker();
    let mut ds = DataSet::new(0, 4, 1, &[1, 2]);
    ds.end = true;
    ds.new = false;
    feed(&mut c, &ds.to_packets());
    assert!(c.rules().contains(&EmpRule::Mlds), "{:?}", c.rules());
    let mut c = emp_checker();
    let mut ds = DataSet::new(0, 4, 1, &[1, 2, 3]);
    ds.end = true;
    ds.new = false;
    feed(&mut c, &ds.to_packets());
    assert!(!c.rules().contains(&EmpRule::Mlds), "{:?}", c.rules());
}
