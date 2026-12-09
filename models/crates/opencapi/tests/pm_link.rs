// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The procedures of DL 2.0 section 7 run by the two endpoint models (`pm.rs`) against the checker: width changes in both directions (7.1, 7.2) with their messages, dead
//! cycles and quick retraining, recalibration lane by lane (7.3), the exclusion of the two, requests that are ignored, an unexpected retrain, traffic across all of it.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

use opencapi::chk::ChkCfg;
use opencapi::ep::{Cfg, TlFrame};
use opencapi::flit::*;
use opencapi::link::*;
use opencapi::pm::{DEAD_PS, Width};
use opencapi::train::Beat;
use periph::Ps;

fn link(recal: Option<Ps>, x4ol: bool) -> Link {
    let mut h = Cfg::new(Cat::Dl31, true);
    let mut d = Cfg::new(Cat::Dl31, false);
    for c in [&mut h, &mut d] {
        c.pm_enabled = true;
        c.recal_period = recal;
        c.x4ol = x4ol;
    }
    let mut cc = ChkCfg::new(Cat::Dl31);
    cc.pm_enabled = true;
    cc.recal = recal.is_some();
    cc.x4ol = x4ol;
    let mut l = Link::with(h, d, cc);
    if recal.is_some() {
        l.ep[0].pmf.next_cal = u64::MAX / 2;
    }
    l.train(5_000_000);
    l
}

fn dump(l: &Link) -> String {
    l.chk.violations().iter().take(6).map(|v| v.to_string()).collect::<Vec<_>>().join("\n")
}

fn run_for(l: &mut Link, slots: u64) {
    let t = l.now();
    l.run_until(t + slots * SLOT_PS);
}

fn widths(l: &Link) -> (Width, Width) {
    (l.ep[0].pmf.width, l.ep[1].pmf.width)
}

fn delivered(l: &mut Link, side: usize) -> Vec<TlFrame> {
    let mut v = vec![];
    while let Some(f) = l.poll(side) {
        if f.ctl.iter().any(|&b| b != 0) || !f.data.is_empty() {
            v.push(f);
        }
    }
    v
}

#[test]
fn width_changes_follow_the_examples_of_section_7() {
    let mut l = link(None, false);
    assert_eq!(widths(&l), (Width::Full, Width::Full));
    let mut sent = [vec![], vec![]];
    let mut got = [vec![], vec![]];
    let mut k = 0u8;
    // full -> half (1000, dead cycles, 0010), half -> quarter (1001, dead cycles, 0001), quarter -> half (0100, 0110, retraining, 0010), half -> full (0101, 0111, 0011)
    for (to, slots) in [(Width::Half, 200), (Width::Quarter, 200), (Width::Half, 1500), (Width::Full, 1500)] {
        for _ in 0..4 {
            k += 1;
            let f = test_frame(k, (k % 5) as usize);
            sent[0].push(f.clone());
            l.submit(0, f);
            let g = test_frame(k + 100, ((k + 2) % 4) as usize);
            sent[1].push(g.clone());
            l.submit(1, g);
        }
        run_for(&mut l, 20);
        assert!(l.ep[0].pmf.request(to), "request {to:?}");
        run_for(&mut l, slots);
        assert_eq!(widths(&l), (to, to), "after the request for {to:?}");
        assert!(l.chk.violations().is_empty(), "{to:?}\n{}", dump(&l));
        for side in 0..2 {
            got[side].extend(delivered(&mut l, 1 - side));
        }
    }
    assert_eq!(got[0], sent[0]);
    assert_eq!(got[1], sent[1]);
    assert_eq!(l.ep[0].pmf.n_width, 4);
    assert_eq!(l.ep[1].pmf.n_width, 4);
    // the two wakes retrained the link, the two switches did not
    assert_eq!(l.ep[0].n_retrains, 2, "retrains");
}

#[test]
fn dead_cycles_last_exactly_5120_ps() {
    let mut l = link(None, false);
    l.keep_log = true;
    run_for(&mut l, 20);
    assert!(l.ep[0].pmf.request(Width::Half));
    run_for(&mut l, 100);
    for d in 0..2 {
        let pm: Vec<(Ps, u8)> = l
            .log
            .iter()
            .filter(|(dir, ..)| *dir == d)
            .filter_map(|(_, t, b, _)| match b {
                Beat::Flit(f) if f.crc_ok(&[]) && matches!(f.kind(), Kind::Idle) => Some((*t, f.fields(Cat::Dl31).pm)),
                _ => None,
            })
            .collect();
        let sw = pm.iter().find(|(_, c)| *c == 8).unwrap().0;
        let run = pm.iter().find(|(t, c)| *t > sw && *c == 2).unwrap().0;
        assert_eq!(run - sw, SLOT_PS + DEAD_PS, "direction {d}: switch flit, then dead cycles of one x4 flit time");
    }
    assert!(l.chk.violations().is_empty(), "{}", dump(&l));
    assert_eq!(widths(&l), (Width::Half, Width::Half));
}

#[test]
fn illegal_and_overlapping_requests_are_ignored() {
    let mut l = link(None, false);
    run_for(&mut l, 20);
    assert!(!l.ep[0].pmf.request(Width::Quarter), "full to quarter is illegal (Figure 7-1)");
    assert!(!l.ep[0].pmf.request(Width::Full), "full to full");
    assert!(!l.ep[1].pmf.request(Width::Half), "power management is always initiated by the host");
    assert!(l.ep[0].pmf.request(Width::Half));
    assert!(!l.ep[0].pmf.request(Width::Quarter), "one request at a time");
    while !l.ep[0].pmf.in_proc() {
        l.step();
    }
    assert!(!l.ep[0].pmf.request(Width::Quarter), "the width change is in progress");
    run_for(&mut l, 100);
    assert_eq!(widths(&l), (Width::Half, Width::Half));
    assert!(!l.ep[0].pmf.request(Width::Half));
    assert!(l.chk.violations().is_empty(), "{}", dump(&l));
}

#[test]
fn an_unexpected_retrain_returns_to_full_width() {
    let mut l = link(None, false);
    run_for(&mut l, 20);
    assert!(l.ep[0].pmf.request(Width::Half));
    run_for(&mut l, 100);
    assert_eq!(widths(&l), (Width::Half, Width::Half));
    // eleven consecutive bad flits keep the receiver in replay pending until the forward progress time retrains the link: all lanes come up at full width (7)
    let t0 = l.now();
    l.hit_flits[0] = (300..312).collect();
    for i in 0..10u8 {
        l.submit(0, test_frame(i + 1, 2));
    }
    l.run_until(t0 + 120_000_000);
    assert!(l.ep[0].n_retrains >= 1);
    assert_eq!(widths(&l), (Width::Full, Width::Full));
    assert!(l.chk.violations().is_empty(), "{}", dump(&l));
}

#[test]
fn recalibration_runs_lane_by_lane() {
    for (x4ol, lanes) in [(false, 8u32), (true, 4)] {
        let mut l = link(Some(300 * SLOT_PS), x4ol);
        let t0 = l.now();
        l.ep[0].pmf.next_cal = t0 + 50 * SLOT_PS;
        let mut k = 0u8;
        let mut sent = vec![];
        let mut got = vec![];
        for _ in 0..(2 * lanes + 2) {
            k += 1;
            let f = test_frame(k, (k % 4) as usize);
            sent.push(f.clone());
            l.submit(0, f);
            run_for(&mut l, 450);
            got.extend(delivered(&mut l, 1));
        }
        assert!(l.chk.violations().is_empty(), "x4ol {x4ol}\n{}", dump(&l));
        assert!(l.ep[0].pmf.done > 2 * lanes, "x4ol {x4ol}: {} recalibrations", l.ep[0].pmf.done);
        assert!(l.ep[1].pmf.n_recal >= l.ep[0].pmf.n_recal.saturating_sub(1), "the device calibrated as often as the host");
        assert_eq!(got, sent, "traffic across recalibrations");
    }
}

#[test]
fn no_width_change_during_a_recalibration_and_no_recalibration_during_a_width_change() {
    let mut l = link(Some(300 * SLOT_PS), false);
    let t0 = l.now();
    l.ep[0].pmf.next_cal = t0 + 50 * SLOT_PS;
    // run until the recalibration is in progress, then ask for a width
    let mut n = 0;
    while !l.ep[0].pmf.in_recal() {
        run_for(&mut l, 1);
        n += 1;
        assert!(n < 2000, "no recalibration started");
    }
    assert!(!l.ep[0].pmf.request(Width::Half), "a width change waits for the recalibration (7.3)");
    while l.ep[0].pmf.in_recal() {
        run_for(&mut l, 1);
        n += 1;
        assert!(n < 4000, "the recalibration did not end");
    }
    // the request made now is carried out, and the next recalibration waits for it
    run_for(&mut l, 20);
    l.ep[0].pmf.next_cal = l.now();
    assert!(l.ep[0].pmf.request(Width::Half));
    run_for(&mut l, 700);
    assert_eq!(widths(&l), (Width::Half, Width::Half));
    assert!(l.ep[0].pmf.n_recal >= 2);
    assert!(l.chk.violations().is_empty(), "{}", dump(&l));
}
