// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UC-LN3 judged in every lane test and in ACTIVE, not only in the Per Lane ID windows (UCIe 4.0 4.3.7: "Transmitters of the disabled Lanes are tri-stated"; 4.5.3.3.6, Table 4-9):
//! a Transmitter that took a width degrade (in MBINIT.REPAIRMB or in MBTRAIN.REPAIR) and keeps a lane outside the functional set driven in an LFSR pattern test or in ACTIVE is
//! reported by UC-LN3 and by nothing else; the lane right below the functional set (driven: a defect) and its first lane (driven: legal) are the limits.

mod common;
use common::*;
use ucie::chk::Checker;
use ucie::d2d::Adapter;
use ucie::link::Link;
use ucie::pins::{Geometry, Level};

struct Out {
    ids: Vec<&'static str>,
    text: String,
    first_t: Option<u64>,
    first_drive: Option<u64>,
    degraded: bool,
}

/// Standard Package x16, lane 3 of A's Transmitter stuck (`late`: sticks once A is in an MBTRAIN state, the degrade is MBTRAIN.REPAIR's); `tune` sets defects on A's Transmitter;
/// `window`: the LTSM states in which the first drive of lane 0 is recorded.
fn run(late: bool, tune: impl FnOnce(&mut Link), window: std::ops::RangeInclusive<u8>) -> Out {
    let (ca, cb) = cfgs(Geometry::STD16);
    let mut l = Link::new(ca, cb, false);
    if late {
        l.a_to_b.stuck_late.push((3, Level::Hi));
    } else {
        l.a_to_b.stuck.push((3, Level::Hi));
    }
    l.ada = Some(Adapter::new(60));
    l.adb = Some(Adapter::new(60));
    tune(&mut l);
    l.a.rdi_req = ucie::phy::RDI_ACTIVE;
    l.b.rdi_req = ucie::phy::RDI_ACTIVE;
    let mut chk = Checker::new(l.g, l.a.cfg.ms);
    let mut first_drive = None;
    for _ in 0..8_000_000u64 {
        if late && (0x30..=0x3c).contains(&l.a.st) {
            l.a_to_b.late_on = true;
        }
        l.step();
        if first_drive.is_none() && window.contains(&l.a.st) && l.a.mbtx.map.functional.first() == Some(&8) && l.ta.data.bit(0) != Level::Z && l.ta.vld == Level::Hi {
            first_drive = Some(l.t);
        }
        chk.tick(&l.ta, &l.tb, l.a.st, l.b.st);
        if l.ada.as_ref().is_some_and(|a| a.done()) && l.adb.as_ref().is_some_and(|a| a.done()) {
            break;
        }
    }
    let ids = chk.rule_ids();
    let first_t = chk.v.iter().find(|v| v.rule.id() == "UC-LN3").map(|v| v.t);
    Out { ids, text: chk.v.iter().map(|v| v.to_string()).collect::<Vec<_>>().join("\n"), first_t, first_drive, degraded: chk.degrades > 0 }
}

#[test]
fn a_clean_degraded_link_is_quiet_early_and_late() {
    for late in [false, true] {
        let o = run(late, |_| {}, 0..=0xff);
        assert!(o.degraded && o.ids.is_empty(), "late {late}: {:?}\n{}", o.ids, o.text);
    }
}

#[test]
fn a_lane_outside_the_functional_set_driven_in_an_lfsr_test_is_ln3_alone() {
    for late in [false, true] {
        let o = run(late, |l| l.a.mbtx.flt.stray_lfsr = vec![0], 0x30..=0x3c);
        assert_eq!(o.ids, vec!["UC-LN3"], "late {late}\n{}", o.text);
        assert!(o.text.contains("LFSR pattern test"), "{}", o.text);
        assert!(!o.text.contains("Per Lane ID"), "{}", o.text);
        let (t, d) = (o.first_t.unwrap(), o.first_drive.unwrap());
        // picosecond exact: the violation carries the time of the very tick at which lane 0 was first seen driven in a frame of the test
        assert_eq!(t, d * ucie::pins::TICK_PS, "late {late}: reported at {t} ps, first drive at tick {d}");
    }
}

#[test]
fn a_lane_outside_the_functional_set_driven_in_active_is_ln3_alone() {
    let o = run(false, |l| l.a.mbtx.flt.stray_active = vec![0], 0x40..=0xff);
    assert_eq!(o.ids, vec!["UC-LN3"], "{}", o.text);
    assert!(o.text.contains("ACTIVE"), "{}", o.text);
}

#[test]
fn lane_7_is_outside_lane_8_is_inside_the_functional_set() {
    assert_eq!(run(false, |l| l.a.mbtx.flt.stray_lfsr = vec![7], 0..=0).ids, vec!["UC-LN3"]);
    let o = run(false, |l| l.a.mbtx.flt.stray_lfsr = vec![8], 0..=0);
    assert!(o.ids.is_empty(), "lane 8 is functional, driving it is not a defect: {:?}\n{}", o.ids, o.text);
}
