// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The link power management timers at Gen 2x1 and Gen 2x2 (USB 3.2 7.2.4.2.1, Table 7-8): PM_LC_TIMER is 4 us in x1 operation and 8 us in x2 operation, so a LAU that comes 5 us after
//! LGO_U1 is late on a Gen 2x1 link and in time on a Gen 2x2 link, and one that comes 9 us after is late on both (rule `U3-P1`). Live runs: the device MAC answers the host's
//! LGO_U1 with `Mac::lau_delay` ticks of delay.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

const T: u64 = 825;

/// The host requests U1; the device answers `delay_ps` late. Returns (checker's rule IDs, host recoveries, host U1 entries).
fn run(x2: bool, delay_ps: u64, host_fault: Fault) -> (Vec<&'static str>, u32, u32) {
    let t = || Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() };
    let mut b = Bench::new(t(), t());
    b.dev.mac.lau_delay = delay_ps / T;
    b.host.mac.fault = host_fault;
    b.host.enumerate_and_loopback(&[1, 64], 5, 7);
    b.host.jobs.push_back(Job::GoUx(Ux::U1));
    b.host.jobs.push_back(Job::BulkOut(vec![7; 30]));
    b.host.jobs.push_back(Job::BulkIn { expect: vec![7; 30] });
    // the run may end with a failed program after a defect: the checker's verdict is the point
    let _ = b.run_to_done(8_000_000);
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..if x2 { CheckCfg::gen2x2() } else { CheckCfg::gen2() } });
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(6) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    let mut ids = c.rule_set();
    ids.dedup();
    (ids, b.host.mac.stats.recoveries, b.host.mac.stats.u1_entries)
}

#[test]
fn the_requester_times_out_after_4_us_at_gen2x1_and_after_8_us_at_gen2x2() {
    // a LAU 3 us late is in time everywhere; 5 us late is past the 4 us of x1 operation and inside the 8 us of x2 operation; 9 us late is past both
    for x2 in [false, true] {
        let (ids, rec, u1) = run(x2, 3_000_000, Fault::None);
        assert_eq!((ids, rec, u1), (Vec::<&str>::new(), 0, 1), "x2 {x2}, 3 us");
    }
    let (ids, rec, u1) = run(false, 5_000_000, Fault::None);
    assert_eq!((ids, rec >= 1, u1), (Vec::<&str>::new(), true, 0), "x1, 5 us: the requester goes to Recovery");
    let (ids, rec, u1) = run(true, 5_000_000, Fault::None);
    assert_eq!((ids, rec, u1), (Vec::<&str>::new(), 0, 1), "x2, 5 us: still in time");
    let (ids, rec, _) = run(true, 9_000_000, Fault::None);
    assert_eq!((ids, rec >= 1), (Vec::<&str>::new(), true), "x2, 9 us: the requester goes to Recovery");
}

#[test]
fn a_requester_that_ignores_its_pm_lc_timer_ends_with_u3_p1_at_the_timer_of_its_width() {
    // x1: the LAU 5 us late is past the 4 us: the requester that waits on is the defect; x2: 5 us is in time and nothing is reported, 9 us is not
    assert_eq!(run(false, 5_000_000, Fault::NoPmTimeout).0, vec!["U3-P1"]);
    assert_eq!(run(true, 5_000_000, Fault::NoPmTimeout).0, Vec::<&str>::new());
    assert_eq!(run(true, 9_000_000, Fault::NoPmTimeout).0, vec!["U3-P1"]);
}
