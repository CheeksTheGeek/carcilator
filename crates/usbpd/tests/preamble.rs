// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A preamble of the wrong length is reported by UPD-P3 only: the bit rate rule (UPD-P2, PD 5.3.4) measures against the last 32 bits of a 64-bit preamble, a frame without
//! one has no reference and the rule is not applied to it.
use usbpd::bmc::{self, Defect, Sop, UI_NOM};
use usbpd::cc::{PinDrive, Ps, RpLevel, Term, US};
use usbpd::chk::{Cfg, Checker, Class, Frame};
use usbpd::ev::{Event, Side};
use usbpd::msg::{Hdr, Msg, ctl};
use usbpd::rules::Rule;

/// The frame of a control message with `pre` preamble bits and a bit rate that drifts by `drift_pct` after the first 64 bits.
fn frame(pre: usize, drift_pct: u64) -> Frame {
    let m = Msg::control(Sop::Sop, Hdr { mtype: ctl::GET_SOURCE_CAP, rev: 2, ..Default::default() });
    let mut data = bmc::bits(Sop::Sop, &m.payload());
    data.drain(..64 - pre);
    let t0: Ps = 300_000 * US;
    let (mut edges, end) = bmc::edges(&data, t0, UI_NOM);
    let pre_end = t0 + 64 * UI_NOM;
    for e in edges.iter_mut() {
        if e.0 >= pre_end {
            e.0 += (e.0 - pre_end) * drift_pct / 100;
        }
    }
    let rx = bmc::decode(&edges, end + 5 * US);
    Frame { side: Side::Dut, start: edges[0].0, end: rx.end, release: rx.end + 5 * US, sop: rx.sop, payload: rx.payload.clone(), defects: rx.defects.clone(), nbits: rx.nbits, last_level: rx.last_level, last_edge: edges.last().unwrap().0, carrier: false, frs: false }
}

fn rules(f: Frame) -> Vec<Rule> {
    let mut c = Checker::new(Cfg::new(Class::Source));
    // a Source attached for 300 ms: the frame is sent while the port can be attached (UPD-C15)
    for (side, pin, term) in [(Side::Dut, 0, Term::Rp(RpLevel::A30)), (Side::Dut, 1, Term::Rp(RpLevel::A30)), (Side::Lp, 1, Term::Rd)] {
        c.event(&Event::Pin { t: 0, side, pin, d: PinDrive::of(term) });
    }
    c.push_frame(f);
    let mut r: Vec<Rule> = c.viol.iter().map(|v| v.rule).collect();
    r.dedup();
    r
}

#[test]
fn a_short_preamble_is_reported_by_p3_only() {
    let f = frame(62, 0);
    assert!(f.defects.contains(&Defect::Preamble), "{:?}", f.defects);
    assert!(!f.defects.contains(&Defect::BitRate));
    assert_eq!(rules(f), vec![Rule::Preamble]);
}

#[test]
fn a_short_preamble_with_a_drifting_bit_rate_is_reported_by_p3_only() {
    let f = frame(62, 1);
    assert!(f.defects.contains(&Defect::Preamble));
    assert!(!f.defects.contains(&Defect::BitRate), "the bit rate rule needs a 64-bit preamble as its reference");
    assert_eq!(rules(f), vec![Rule::Preamble]);
}

#[test]
fn a_good_preamble_and_a_drifting_bit_rate_is_reported_by_p2() {
    let f = frame(64, 1);
    assert!(f.defects.contains(&Defect::BitRate));
    assert!(!f.defects.contains(&Defect::Preamble));
    assert!(rules(f).contains(&Rule::BitRateDrift));
}
