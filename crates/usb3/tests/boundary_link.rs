// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Link-layer limit pairs of the USB 3 line checker: the TS link function byte, the SYNC interval, the Polling.Active timer, the Ping.LFPS / exit burst windows and
//! the U1 minimum residency. Written after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests left them free.

mod common;
mod gen2neg;

use common::W;
use gen2neg::W2;
use usb3::Rule;
use usb3::checker::LineItem;
use usb3::hdr::*;
use usb3::mac::{ms, us};

fn first(lo: u64, hi: u64, f: impl Fn(u64) -> bool) -> Option<u64> {
    (lo..hi).find(|&v| f(v))
}

/// The TS link function byte: bits 1, 6 and 7 are reserved, bit 0 (reset) and bit 2 (loopback) are exclusive.
#[test]
fn ts_link_function_byte_is_judged_bit_by_bit() {
    for two in [false, true] {
        for lf in 0..=255u8 {
            let mut w = W::new();
            w.tx[0].ts(two, lf);
            w.flush();
            let bad = lf & 0b1100_0010 != 0 || lf & 0b101 == 0b101;
            assert_eq!(w.c.rule_set().contains(&Rule::TsFormat.id()), bad, "TS{} link function {lf:#04x}", if two { 2 } else { 1 });
        }
    }
}

/// Gen 2: a SYNC ordered set at least every 32 TS1 / TS2 ordered sets.
#[test]
fn gen2_sync_interval_is_32_training_sets() {
    for (n, bad) in [(32u32, false), (33, true)] {
        let mut w = W2::new();
        w.tx[0].sync();
        for _ in 0..n {
            w.tx[0].ts(false, 0);
        }
        w.flush();
        assert_eq!(w.c.rule_set().contains(&Rule::SyncInterval.id()), bad, "{n} TS1 after a SYNC");
    }
}

/// A train of TS1 ordered sets without a TS2 for more than 1.5 x tPollingActiveTimeout + 20 us.
#[test]
fn polling_active_timeout_limit() {
    // 11500 ticks = 1.5 x 1000 + 20 us (10000 ticks of 2 ns)
    let lim = 1000 * 3 / 2 + us(20);
    let run = |pad: u64| {
        let mut w = W::new();
        w.c.cfg.act_timeout = 1000;
        w.tx[0].ts(false, 0);
        for _ in 0..pad {
            w.tx[0].idle();
        }
        w.tx[0].ts(false, 0);
        w.flush();
        w.c.rule_set().contains(&Rule::ActiveTimeout.id())
    };
    // the second TS1 starts 16 + pad ticks after the first
    assert!(!run(lim - 16) && run(lim - 16 + 1), "limit {lim} ticks");
}

/// After the LPMA of a U1 entry the downstream-bound port may not start an exit LFPS within 3 us (tU1MinResidency, defined here from the handshake),
/// and the exit burst lengths are 450 ticks (900 ns) .. 2 ms for U1.
#[test]
fn u1_exit_burst_and_residency_limits() {
    let u1 = || {
        let mut w = W::new();
        w.to_u0();
        w.enter_u1();
        w
    };
    let resid = |off: u64| {
        let mut w = u1();
        let t = w.t + off;
        w.c.feed(1, t, LineItem::Lfps);
        w.c.feed(1, t + 1000, LineItem::Idle);
        w.c.rule_set().contains(&Rule::U1MinResidency.id())
    };
    let edge = first(0, 5000, |o| !resid(o)).expect("an exit later is fine");
    assert_eq!(edge, us(3) - 1, "an exit LFPS within 3 us (1500 ticks) of the last LPMA symbol");
    let len = |l: u64| {
        let mut w = u1();
        w.run(2000);
        let t = w.t;
        w.c.feed(1, t, LineItem::Lfps);
        w.c.feed(1, t + l, LineItem::Idle);
        w.c.rule_set().contains(&Rule::LfpsExit.id())
    };
    assert!(len(449) && !len(450) && !len(ms(2)) && len(ms(2) + 1));
}

/// Ping.LFPS in U1: 20..100 ticks (40..200 ns) long, repeating every 160..240 ms; a burst of 150 ticks or more is an exit burst.
#[test]
fn ping_lfps_limits() {
    let u1 = || {
        let mut w = W::new();
        w.to_u0();
        w.enter_u1();
        w.run(2000);
        w
    };
    let len = |l: u64| {
        let mut w = u1();
        let t = w.t;
        w.c.feed(1, t, LineItem::Lfps);
        w.c.feed(1, t + l, LineItem::Idle);
        w.c.rule_set().contains(&Rule::LfpsPing.id())
    };
    assert!(len(19) && !len(20) && !len(100) && len(101));
    assert!(len(149) && !len(150), "150 ticks and more are exit bursts, not pings");
    let rep = |r: u64| {
        let mut w = u1();
        let t = w.t;
        w.c.feed(1, t, LineItem::Lfps);
        w.c.feed(1, t + 50, LineItem::Idle);
        w.c.feed(1, t + r, LineItem::Lfps);
        w.c.feed(1, t + r + 50, LineItem::Idle);
        w.c.rule_set().contains(&Rule::LfpsPing.id())
    };
    assert!(rep(ms(160) - 1) && !rep(ms(160)) && !rep(ms(240)) && rep(ms(240) + 1));
}
