// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Loopback entered from Recovery (USB3 7.5.10.5.2: "The port shall transition to Loopback when directed as a loopback master", "as a loopback slave if the Loopback bit is asserted in
//! TS2 ordered sets" of Recovery.Configuration), model to model at Gen 1x1, Gen 2x1 and Gen 2x2: the ports train to U0 first, the master is then directed, both go through Recovery
//! and leave Recovery.Idle for Loopback.Active, run the same BERT / block loopback as from Polling, and the checker is silent.

use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::sim::Link;

fn run(gen2: bool, x2: bool) -> (Link, Checker) {
    let t = || {
        let base = if gen2 { Timing::gen2() } else { Timing::default() };
        Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..base }
    };
    let mut host_t = t();
    host_t.lb_rec_delay = 400;
    let mut l = Link::new(host_t, t());
    let prog: Vec<LbCmd> = if gen2 { vec![LbCmd::Bdat(400), LbCmd::Exit] } else { vec![LbCmd::Brst, LbCmd::Bdat(500), LbCmd::Berc, LbCmd::Exit] };
    l.host.set_loopback_master_from_recovery(&prog);
    assert!(l.run_until(4_000_000, |l| l.host.loopback().exits > 0 && l.dev.loopback().exits > 0), "gen2 {gen2} x2 {x2}: host {:?} dev {:?}", l.host.st, l.dev.st);
    l.run(3_000);
    let cfg = if gen2 { if x2 { CheckCfg::gen2x2() } else { CheckCfg::gen2() } } else if x2 { CheckCfg::gen1x2() } else { CheckCfg::default() };
    let mut c = Checker::new(CheckCfg { tseq_sets: 40, ..cfg });
    c.feed_taps(&l.down, &l.up, l.t);
    for v in c.v.iter().take(5) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    (l, c)
}

#[test]
fn loopback_is_entered_from_recovery_at_gen1_gen2_and_gen2x2() {
    for (gen2, x2) in [(false, false), (true, false), (true, true)] {
        let (l, c) = run(gen2, x2);
        assert!(l.host.stats.recoveries >= 1 && l.dev.stats.recoveries >= 1, "gen2 {gen2} x2 {x2}: both ports went through Recovery");
        assert!(l.host.stats.u0_entries >= 1, "trained to U0 first");
        assert_eq!((l.host.stats.lb_exits, l.dev.stats.lb_exits), (1, 1), "gen2 {gen2} x2 {x2}");
        if gen2 {
            assert!(l.host.loopback().g2_rx_ok >= 300, "gen2 {gen2} x2 {x2}: {} blocks came back", l.host.loopback().g2_rx_ok);
            assert_eq!(l.host.loopback().g2_rx_err, 0);
        } else {
            assert_eq!(l.host.bert_reports(), &[0], "no errors counted");
        }
        assert_eq!(c.rule_set(), Vec::<&str>::new(), "gen2 {gen2} x2 {x2}");
    }
}
