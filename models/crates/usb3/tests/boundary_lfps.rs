// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! LFPS limit pairs of the USB 3 line checker (Gen 1 ticks of 2 ns): Polling.LFPS bursts, the Warm Reset burst and the upstream port's answer. Written
//! after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests left every one of these limits free.

use usb3::Rule;
use usb3::checker::{CheckCfg, Checker, LineItem};

const MS1: u64 = 500_000; // 1 ms in Gen 1 ticks (2 ns)
const US1: u64 = 500;

fn flagged(c: &Checker, r: Rule) -> bool {
    c.rule_set().contains(&r.id())
}

/// Polling.LFPS bursts are 0.6..1.4 us long (300..700 ticks) and repeat every 6..14 us (judged while the repeat is within 20 us).
#[test]
fn polling_lfps_burst_length_and_repeat_limits() {
    let len = |l: u64| {
        let mut c = Checker::new(CheckCfg::default());
        c.feed_burst(0, 1000, 1000 + l);
        flagged(&c, Rule::LfpsPolling)
    };
    assert!(len(299) && !len(300) && !len(700) && len(701));
    let rep = |r: u64| {
        let mut c = Checker::new(CheckCfg::default());
        c.feed_burst(0, 1000, 1500);
        c.feed_burst(0, 1000 + r, 1500 + r);
        flagged(&c, Rule::LfpsPolling)
    };
    assert!(rep(2999) && !rep(3000) && !rep(7000) && rep(7001), "repeat 6..14 us");
    assert!(rep(10_000) && !rep(10_001), "a repeat of more than 20 us is not judged");
}

/// The Warm Reset burst: 80..120 ms from the downstream port; a burst of at least 10 ms is a Warm Reset (shorter ones are Polling LFPS bursts).
#[test]
fn warm_reset_burst_class_and_length() {
    let warm = |l: u64| {
        let mut c = Checker::new(CheckCfg::default());
        c.feed_burst(0, 1000, 1000 + l);
        (flagged(&c, Rule::WarmResetLfps), flagged(&c, Rule::LfpsPolling))
    };
    assert_eq!(warm(10 * MS1 - 1), (false, false), "just below 10 ms: not a Warm Reset");
    assert_eq!(warm(10 * MS1), (true, false), "10 ms: a Warm Reset, too short");
    assert_eq!(warm(80 * MS1 - 1), (true, false));
    assert_eq!(warm(80 * MS1), (false, false));
    assert_eq!(warm(120 * MS1), (false, false));
    assert_eq!(warm(120 * MS1 + 1), (true, false));
}

/// The upstream port declares the detection of a Warm Reset 18..50 ms after its start, and stops within 2 us of the end of the downstream LFPS.
#[test]
fn warm_reset_detection_window_and_end() {
    // downstream LFPS 100 ms from t = 1000; the upstream port's burst starts `echo` after it and lasts `echo_len`
    let run = |echo: u64, shorter: u64| {
        let echo_len = 100 * MS1 - echo - shorter;
        let mut c = Checker::new(CheckCfg::default());
        let s = 1000;
        c.feed(0, s, LineItem::Lfps);
        c.feed(1, s + echo, LineItem::Lfps);
        c.feed(1, s + echo + echo_len, LineItem::Idle);
        c.feed(0, s + 100 * MS1, LineItem::Idle);
        flagged(&c, Rule::WarmResetDetect)
    };
    // the echo ends `slack` ticks after the downstream burst
    let end = |slack: u64| {
        let mut c = Checker::new(CheckCfg::default());
        let s = 1000;
        c.feed(0, s, LineItem::Lfps);
        c.feed(1, s + 20 * MS1, LineItem::Lfps);
        c.feed(0, s + 100 * MS1, LineItem::Idle);
        c.feed(1, s + 100 * MS1 + slack, LineItem::Idle);
        flagged(&c, Rule::WarmResetDetect)
    };
    assert!(run(18 * MS1 - 1, 0), "declared too early");
    assert!(!run(18 * MS1, 0));
    assert!(!run(50 * MS1, 0));
    assert!(run(50 * MS1 + 1, 0), "declared too late");
    // stops before the downstream LFPS ended (more than the slack before)
    assert!(!run(20 * MS1, 2 * US1), "ends 2 us before the downstream burst");
    assert!(run(20 * MS1, 2 * US1 + 1), "ends more than 2 us early");
    // ends after the downstream burst by up to 2 us
    assert!(!end(2 * US1) && end(2 * US1 + 1));
    assert!(!end(0));
}
