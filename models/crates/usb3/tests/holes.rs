// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The two known holes of the first USB 3 work: the exit state of `U3-P13` after an eSS.Inactive retrain (line level), and the Mac's scrambling decision across Hot Reset
//! (`tests/reset.rs` style, Gen 2).

mod common;

use common::*;
use usb3::bench::Bench;
use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::proto::Job;

/// Gen 2 Hot Reset with scrambling disabled by the host: the Hot Reset.Exit SDS takes its scrambling decision from the last TS2 (as the checker's `U3-G10` and the RTL do), so
/// both Macs count a second decision (`scr_off`) and the line is clean. `flip`: the host stops asserting the bit before the reset (the Hot Reset TS2s then carry no bit), so
/// the data blocks after the reset are scrambled again on the line and in both Macs.
fn hot_reset_scr(flip: bool) -> (Vec<&'static str>, Bench) {
    let t = || Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() };
    let mut b = Bench::new(t(), t());
    let us2 = |n: u64| n * 1_000_000 / 825;
    b.host.job_timeout = us2(20_000);
    b.dev.echo_delay = us2(150);
    b.host.mac.disable_scrambling = true;
    let data: Vec<u8> = (0..300u32).map(|i| (i * 7) as u8).collect();
    b.host.enumerate_and_loopback(&[], 5, 1);
    if flip {
        assert!(b.run_to_done(8_000_000));
        b.host.mac.disable_scrambling = false;
        b.host.stats.done = false;
    }
    b.host.jobs.push_back(Job::BulkOut(data.clone()));
    b.host.jobs.push_back(Job::BulkInHotReset { expect: data.clone() });
    b.host.enumerate_and_loopback(&[100], 9, 2);
    assert!(b.run_to_done(60_000_000), "{:?} host {:?} dev {:?}", b.host.stats.failed, b.host.mac.st, b.dev.mac.st);
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() });
    c.feed_taps(&b.down, &b.up, b.t);
    for v in c.v.iter().take(5) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    (c.rule_set(), b)
}

#[test]
fn the_hot_reset_exit_sds_decides_scrambling_again_from_the_last_ts2() {
    let (ids, b) = hot_reset_scr(false);
    assert_eq!(ids, Vec::<&str>::new());
    assert_eq!((b.host.mac.stats.hot_resets, b.dev.mac.stats.hot_resets), (1, 1));
    assert!(b.host.mac.stats.scr_off >= 2 && b.dev.mac.stats.scr_off >= 2, "host {} dev {}: Polling.Idle and Hot Reset.Exit", b.host.mac.stats.scr_off, b.dev.mac.stats.scr_off);
    let (ids, b) = hot_reset_scr(true);
    assert_eq!(ids, Vec::<&str>::new(), "the line follows the last TS2 across the reset");
    assert_eq!((b.host.mac.stats.hot_resets, b.dev.mac.stats.hot_resets), (1, 1));
    assert_eq!((b.host.mac.stats.scr_off, b.dev.mac.stats.scr_off), (1, 1), "only the first SDS disabled scrambling");
}

/// A U1 exit whose initiator sends training symbols, then goes silent for 320 us (eSS.Inactive, Rx.Detect) and trains again 400 us after the exit LFPS: the second attempt is a
/// new training, not the exit still going on, so `U3-P13` stays quiet. The line without the silence (the port keeps sending) is still `U3-P13`.
fn exit_run(silence: bool) -> Vec<&'static str> {
    let mut w = W::new();
    w.c.cfg.ux_exit_ps = 200_000_000; // 200 us scaled (defined here); the port may send for 300 us
    w.to_u0();
    w.enter_u1();
    w.t += 2000;
    w.burst(0, 600);
    w.t += 100;
    w.burst(1, 600);
    // the initiator trains for a while ...
    w.tx[0].ts(false, 0);
    w.run(40);
    if silence {
        // ... goes to eSS.Inactive (silent 320 us) and starts a new attempt
        w.t += 160_000;
    } else {
        w.t += 10;
        for _ in 0..170_000 / 40 {
            w.tx[0].ts(false, 0);
            w.run(40);
        }
    }
    w.tx[0].ts(false, 0);
    w.run(40);
    w.end()
}

#[test]
fn a_retrain_after_inactive_is_not_the_exit_going_on_but_a_port_that_keeps_sending_is_u3_p13() {
    assert_eq!(exit_run(true), Vec::<&str>::new(), "silence of 320 us, then TS1: a new attempt");
    assert_eq!(exit_run(false), vec!["U3-P13"], "contiguous symbols beyond 1.5 x Ux_EXIT_TIMER");
}
