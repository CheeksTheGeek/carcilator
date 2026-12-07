// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Timer limit pairs of the USB 3 line checker (Gen 1 ticks of 2 ns): the LFPS exit answer, the Polling.LFPS timeout, the compliance entry and the Loopback exit
//! burst. Written after a mutation run (tools/mutate, docs/ref/usb3/mutation-report.md) showed the model-driven tests left them free.

mod common;
mod loopneg;

use common::W;
use loopneg::run;
use usb3::Rule;
use usb3::checker::{CheckCfg, Checker, LineItem};
use usb3::hdr::*;
use usb3::mac::{Fault, ms, us};

fn has(c: &Checker, r: Rule) -> bool {
    c.rule_set().contains(&r.id())
}

/// The answer to an LFPS exit burst of a low power state must start within 2 ms (U3: 10 ms) of the exit burst; the answer comes from the other port.
#[test]
fn lfps_exit_answer_window() {
    let go = |go: Lc, third_party: bool, d: u64| {
        let mut w = W::new();
        w.to_u0();
        w.lc(0, go);
        w.flush();
        w.lc(1, Lc::Lau);
        w.flush();
        w.fill = [false; 2];
        w.lc(0, Lc::Lpma);
        w.flush();
        w.run(200);
        let t0 = w.t;
        w.c.feed(0, t0, LineItem::Lfps);
        w.c.feed(0, t0 + 100, LineItem::Idle);
        let other = if third_party { 0 } else { 1 };
        // a feed a few ticks before the answer keeps the checker's periodic timeout scan (every 64 ticks) from running at the answer: the answer's own check is judged
        w.c.feed(other, t0 + d - 3, LineItem::Idle);
        w.c.feed(other, t0 + d, LineItem::Lfps);
        has(&w.c, Rule::ExitResponse)
    };
    // U1 / U2: 2 ms
    assert!(!go(Lc::GoU1, false, ms(2)) && go(Lc::GoU1, false, ms(2) + 1));
    assert!(!go(Lc::GoU2, false, ms(2)) && go(Lc::GoU2, false, ms(2) + 1));
    // U3: 10 ms
    assert!(!go(Lc::GoU3, false, ms(10)) && go(Lc::GoU3, false, ms(10) + 1));
    assert!(!go(Lc::GoU3, false, ms(2) + 1), "U3 allows more than 2 ms");
}

/// Polling.LFPS that goes on longer than 1.5 x tPollingLFPSTimeout plus 20 us.
#[test]
fn polling_lfps_timeout_limit() {
    let lim = |timeout: u64| timeout * 3 / 2 + us(20);
    for timeout in [2_000u64, 10_000] {
        let run = |d: u64| {
            let mut c = Checker::new(CheckCfg { poll_timeout: timeout, ..CheckCfg::default() });
            c.feed(0, 1_000, LineItem::Lfps);
            c.feed(0, 1_300, LineItem::Idle);
            // intermediate bursts keep the attempt alive (a gap of more than 64 us restarts it)
            let mut t = 1_000;
            while d > t - 1_000 + us(60) {
                t += us(60);
                c.feed(0, t, LineItem::Lfps);
                c.feed(0, t + 300, LineItem::Idle);
            }
            c.feed(0, 1_000 + d, LineItem::Lfps);
            has(&c, Rule::PollTimeout)
        };
        assert!(!run(lim(timeout)) && run(lim(timeout) + 1), "poll_timeout {timeout}");
    }
}

/// Compliance Mode entry: the upstream port's first compliance pattern comes after the 360 ms Polling.LFPS timer (2 us of slack).
#[test]
fn compliance_entry_follows_the_polling_timer() {
    let run = |d: u64| {
        let mut c = Checker::new(CheckCfg { compliance: true, poll_timeout: 20_000, ..CheckCfg::default() });
        c.feed(1, 1_000, LineItem::Lfps);
        c.feed(1, 1_300, LineItem::Idle);
        // a K28.5 code group (RD-) as the first compliance symbol, `d` ticks after the attempt began
        c.feed(1, 1_000 + d, LineItem::Code(0b0011111010));
        has(&c, Rule::CompEntry)
    };
    let edge = 20_000 - us(2);
    assert!(run(edge - 1) && !run(edge), "pattern at the start of the timer minus 2 us");
}

/// The Loopback exit burst of the master is 80 us .. 2 ms.
#[test]
fn loopback_exit_burst_limits() {
    let exit = |ticks: u64| {
        let mut r = run(&[], Fault::None, Fault::None, 0, Some(ticks));
        // let a long burst end before the checker looks at the taps
        r.link.run(ms(3));
        let mut chk = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::default() });
        chk.feed_taps(&r.link.down, &r.link.up, r.link.t);
        chk.rule_set().contains(&Rule::LoopExit.id())
    };
    assert!(exit(us(80) - 1) && !exit(us(80)) && !exit(ms(1)));
}

/// The same burst-length window fed straight to the checker of a link in Loopback (the master's models never hold the exit burst longer than the slave's answer).
#[test]
fn loopback_exit_burst_window_at_the_checker() {
    let exit = |ticks: u64| {
        let mut w = common::W::new();
        w.tx[0].ts(true, 0b100);
        w.flush();
        w.raw(0, &[(usb3::sym::Sym { d: usb3::code::COM, k: true }, false), (usb3::sym::Sym { d: 0xfc, k: true }, false)]);
        w.flush();
        let t = w.t + 10;
        w.c.feed(0, t, LineItem::Lfps);
        w.c.feed(0, t + ticks, LineItem::Idle);
        has(&w.c, Rule::LoopExit)
    };
    assert!(exit(us(80) - 1) && !exit(us(80)) && !exit(ms(2)) && exit(ms(2) + 1));
}
