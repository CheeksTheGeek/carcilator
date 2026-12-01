// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Rust MAC corrects a lane whose differential pair is swapped (USB3 6.4.2.1, 6.13.7: the D10.2 symbols of the TSEQ arrive as D21.5, the receiver inverts the lane; per lane at
//! Gen 1x2). The line between the two ports (`pol::PolShim`) encodes the symbols, complements the groups of a swapped lane, undoes it when the MAC drives `RxPolarity`
//! (`Mac::rx_pol`) and decodes. Gen 1x1 and Gen 1x2, either port, either lane, both lanes; a port without the correction never trains.

use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;

fn timing(x2: bool) -> Timing {
    Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() }
}

fn run(x2: bool, host_swap: [bool; 2], dev_swap: [bool; 2], dev_fault: Fault) -> (bool, Bench) {
    let mut b = Bench::new(timing(x2), timing(x2));
    b.swapped = [host_swap, dev_swap];
    b.dev.mac.fault = dev_fault;
    b.host.enumerate_and_loopback(&[1, 64, 1024], 5, 7);
    let ok = b.run_to_done(4_000_000);
    (ok, b)
}

#[test]
fn a_swapped_pair_is_corrected_at_gen1x1_and_gen1x2() {
    for x2 in [false, true] {
        let lanes: Vec<[bool; 2]> = if x2 { vec![[true, false], [false, true], [true, true]] } else { vec![[true, false]] };
        for s in lanes {
            for (h, d) in [(s, [false; 2]), ([false; 2], s), (s, s)] {
                let (ok, b) = run(x2, h, d, Fault::None);
                assert!(ok, "x2 {x2} host {h:?} dev {d:?}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
                assert_eq!(b.host.stats.mismatches, 0);
                let want = |s: [bool; 2]| s.iter().filter(|&&x| x).count() as u32;
                assert_eq!(b.host.mac.stats.polarity_fixes, want(h), "x2 {x2} host {h:?}");
                assert_eq!(b.dev.mac.stats.polarity_fixes, want(d), "x2 {x2} dev {d:?}");
                // the checker reads the logical stream the ports transmitted: nothing to report
                let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..if x2 { CheckCfg::gen1x2() } else { CheckCfg::default() } });
                c.feed_taps(&b.down, &b.up, b.t);
                assert_eq!(c.rule_set(), Vec::<&str>::new(), "x2 {x2} host {h:?} dev {d:?}");
            }
        }
    }
}

#[test]
fn a_port_that_does_not_correct_the_swap_never_trains() {
    for x2 in [false, true] {
        let (ok, b) = run(x2, [false; 2], [true, false], Fault::NoPolarity);
        assert!(!ok, "x2 {x2}: the link must not come up");
        assert_eq!(b.dev.mac.stats.u0_entries, 0, "x2 {x2}");
        assert_eq!(b.dev.mac.stats.polarity_fixes, 0);
    }
}

#[test]
fn the_lane_that_is_not_swapped_is_left_alone() {
    let (ok, b) = run(true, [false; 2], [false, true], Fault::None);
    assert!(ok);
    assert_eq!(b.dev.mac.stats.polarity_fixes, 1, "only lane 1");
    assert_eq!(b.host.mac.stats.polarity_fixes, 0);
}

fn timing2(x2: bool) -> Timing {
    Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

fn run2(x2: bool, host_swap: [bool; 2], dev_swap: [bool; 2], dev_fault: Fault) -> (bool, Bench) {
    let mut b = Bench::new(timing2(x2), timing2(x2));
    b.swapped = [host_swap, dev_swap];
    b.dev.mac.fault = dev_fault;
    b.host.enumerate_and_loopback(&[1, 64, 1024], 5, 7);
    let ok = b.run_to_done(8_000_000);
    (ok, b)
}

/// Gen 2 (6.4.2.2): a swapped pair complements the block header and every symbol (the SYNC identifier 00h arrives as FFh); the Mac inverts the lane from the first
/// block of Polling.RxEQ / Polling.Active that arrives as a data block, per lane at Gen 2x2.
#[test]
fn a_swapped_pair_is_corrected_at_gen2x1_and_gen2x2() {
    for x2 in [false, true] {
        let lanes: Vec<[bool; 2]> = if x2 { vec![[true, false], [false, true], [true, true]] } else { vec![[true, false]] };
        for s in lanes {
            for (h, d) in [(s, [false; 2]), ([false; 2], s), (s, s)] {
                let (ok, b) = run2(x2, h, d, Fault::None);
                assert!(ok, "x2 {x2} host {h:?} dev {d:?}: {:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
                assert_eq!(b.host.stats.mismatches, 0);
                let want = |s: [bool; 2]| s.iter().filter(|&&x| x).count() as u32;
                assert_eq!(b.host.mac.stats.polarity_fixes, want(h), "x2 {x2} host {h:?}");
                assert_eq!(b.dev.mac.stats.polarity_fixes, want(d), "x2 {x2} dev {d:?}");
                let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..if x2 { CheckCfg::gen2x2() } else { CheckCfg::gen2() } });
                c.feed_taps(&b.down, &b.up, b.t);
                assert_eq!(c.rule_set(), Vec::<&str>::new(), "x2 {x2} host {h:?} dev {d:?}");
            }
        }
    }
}

#[test]
fn a_gen2_port_that_does_not_correct_the_swap_never_trains() {
    for x2 in [false, true] {
        let (ok, b) = run2(x2, [false; 2], [true, false], Fault::NoPolarity);
        assert!(!ok, "x2 {x2}: the link must not come up");
        assert_eq!(b.dev.mac.stats.u0_entries, 0, "x2 {x2}");
        assert_eq!(b.dev.mac.stats.polarity_fixes, 0);
    }
}
