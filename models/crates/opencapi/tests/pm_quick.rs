// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Quick retraining after a wake (DL 2.0 7.1 step 12: "only two matching deskew patterns are required, rather than the typical 8"): both the endpoints and the OC-DL-27
//! check take two markers after a wake, eight otherwise.
#![allow(clippy::needless_range_loop, clippy::collapsible_if)]

use opencapi::chk::ChkCfg;
use opencapi::ep::{Cfg, Fault};
use opencapi::flit::*;
use opencapi::link::*;
use opencapi::pm::Width;
use opencapi::rules::Rule;
use opencapi::train::{Beat, Blk, classify};
use periph::Ps;

fn link() -> Link {
    let mut h = Cfg::new(Cat::Dl31, true);
    let mut d = Cfg::new(Cat::Dl31, false);
    h.pm_enabled = true;
    d.pm_enabled = true;
    let mut cc = ChkCfg::new(Cat::Dl31);
    cc.pm_enabled = true;
    let mut l = Link::with(h, d, cc);
    l.keep_log = true;
    l.train(5_000_000);
    l
}

fn run_for(l: &mut Link, slots: u64) {
    let t = l.now();
    l.run_until(t + slots * SLOT_PS);
}

/// The wake retraining: returns the number of deskew markers each side received before it sent its first TS2 after `t_wake`.
fn markers(l: &Link, t_wake: Ps) -> [usize; 2] {
    let blocks = |d: usize| -> Vec<(Ps, Blk)> {
        l.log
            .iter()
            .filter(|(dir, t, b, _)| *dir == d && *t >= t_wake && matches!(b, Beat::Block(_)))
            .map(|(_, t, b, _)| match b {
                Beat::Block(w) => (*t, classify(*w)),
                _ => unreachable!(),
            })
            .collect()
    };
    let mut n = [0; 2];
    for d in 0..2 {
        let mine = blocks(d);
        let first_ts1 = mine.iter().find(|(_, b)| matches!(b, Blk::Ts1)).expect("TS1").0;
        let first_ts2 = mine.iter().find(|(_, b)| matches!(b, Blk::Ts2(_))).expect("TS2").0;
        // markers that reached this side while it was in TS1
        n[d] = blocks(1 - d).iter().filter(|(t, b)| matches!(b, Blk::Deskew(_)) && *t >= first_ts1 && *t + SLOT_PS <= first_ts2).count();
    }
    n
}

fn wake() -> (Link, Ps) {
    let mut l = link();
    run_for(&mut l, 20);
    assert!(l.ep[0].pmf.request(Width::Half));
    run_for(&mut l, 100);
    let t_wake = l.now();
    (l, t_wake)
}

#[test]
fn wake_retraining_needs_two_deskew_markers() {
    let (mut l, t_wake) = wake();
    assert!(l.ep[0].pmf.request(Width::Full));
    run_for(&mut l, 1500);
    assert_eq!((l.ep[0].pmf.width, l.ep[1].pmf.width), (Width::Full, Width::Full));
    assert!(l.chk.violations().is_empty(), "{:?}", l.chk.violations().iter().take(4).collect::<Vec<_>>());
    assert_eq!(markers(&l, t_wake), [2, 2]);
}

#[test]
fn a_wake_retraining_that_leaves_after_one_marker_is_a_ts1_exit_violation() {
    let (mut l, t_wake) = wake();
    assert!(l.ep[0].pmf.request(Width::Full));
    // the host leaves TS1 after one marker instead of two
    l.knob(0, Fault::Ts1Exit, l.now());
    run_for(&mut l, 1500);
    assert_eq!(l.chk.rules(), vec![Rule::Ts1Exit], "{:?}", l.chk.violations().iter().take(4).collect::<Vec<_>>());
    assert_eq!(markers(&l, t_wake)[0], 1);
}

#[test]
fn an_ordinary_retraining_still_needs_eight() {
    // the same early exit after eight markers is fine, after seven it is not: the quick threshold applies to wakes only (the Ts1Exit scenario of faults.rs is the ordinary case)
    let mut l = link();
    run_for(&mut l, 20);
    l.knob(0, Fault::Ts1Exit, l.now());
    l.hit_flits[0] = (300..312).collect();
    run_for(&mut l, 40_000);
    assert!(l.ep[0].n_retrains >= 1);
    assert_eq!(l.chk.rules(), vec![Rule::Ts1Exit], "{:?}", l.chk.violations().iter().take(4).collect::<Vec<_>>());
}
