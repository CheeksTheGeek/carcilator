// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Loopback and the Gen 1 BERT (USB 3.2 7.5.11, 6.8.4.1), model to model: the master's Loopback bit in its Polling.Configuration TS2 takes both ports to Loopback.Active, the slave
//! retransmits and counts, the BERC / BCNT exchange reports the error count, the Loopback LFPS exit handshake ends in Rx.Detect, and the checker is silent; one defect per rule.

mod loopneg;

use loopneg::*;
use usb3::mac::*;
use usb3::Rule;

#[test]
fn loopback_runs_the_bert_and_reports_the_error_count() {
    // the channel flips two BDAT symbols of the first burst (the 100th and the 300th) and none of the second
    let r = run(&[100, 300], Fault::None, Fault::None, 2, None);
    let (h, d) = (&r.link.host, &r.link.dev);
    assert_eq!(h.bert_reports(), &[2, 2], "the slave counted both errors and BERC does not clear EC");
    assert_eq!(d.loopback().bcnt_tx, 2);
    assert_eq!(h.loopback().berc_tx, 2);
    assert_eq!(h.loopback().brst_tx, 1);
    assert!(d.loopback().bdat_rx >= 900);
    assert_eq!((h.loopback().exits, d.loopback().exits), (1, 1));
    assert_eq!((h.stats.lb_exits, d.stats.lb_exits), (1, 1));
    // both ports left Loopback for Rx.Detect
    assert!(matches!(h.st, L::RxDetectQuiet | L::RxDetectActive | L::PollLfps), "{:?}", h.st);
    assert!(matches!(d.st, L::RxDetectQuiet | L::RxDetectActive | L::PollLfps), "{:?}", d.st);
    for v in r.chk.v.iter().take(5) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(r.chk.v.is_empty(), "{} violations", r.chk.v.len());
    assert_eq!((r.chk.berc_seen, r.chk.bcnt_seen), (2, 2));
}

#[test]
fn a_clean_loopback_counts_no_errors() {
    let r = run(&[], Fault::None, Fault::None, 0, None);
    assert_eq!(r.link.host.bert_reports(), &[0, 0]);
    assert!(r.chk.v.is_empty());
}

#[test]
fn a_brst_restarts_the_count() {
    // program: BRST, 200 BDAT (one flipped), BERC, BRST, 200 BDAT, BERC: EC is 1 and then 0 again
    let mut l = usb3::sim::Link::new(usb3::sim::Link::fast_timing(), usb3::sim::Link::fast_timing());
    l.host.set_loopback_master(&[LbCmd::Brst, LbCmd::Bdat(200), LbCmd::Berc, LbCmd::Brst, LbCmd::Bdat(200), LbCmd::Berc, LbCmd::Exit]);
    let (mut n, mut seen) = (0u32, false);
    l.chan = Some(Box::new(move |_, it| match it {
        Item::Sym(s) if s.k && s.d == K28_7 => {
            seen = true;
            it
        }
        Item::Sym(s) if !s.k && seen => {
            n += 1;
            if n == 50 { Item::Sym(usb3::sym::Sym::d(s.d ^ 0x10)) } else { it }
        }
        other => other,
    }));
    assert!(l.run_until(2_000_000, |l| l.host.loopback().exits > 0));
    assert_eq!(l.host.bert_reports(), &[1, 0]);
}

#[test]
fn each_loopback_rule_has_a_defect_that_ends_with_its_own_id() {
    for (rule, id) in [(Rule::BertFormat, "U3-B1"), (Rule::BertData, "U3-B2"), (Rule::BertCount, "U3-B3"), (Rule::BertLoop, "U3-B4"), (Rule::LoopExit, "U3-B5")] {
        assert_eq!(neg_rule(rule), vec![id], "{rule:?}");
    }
}
