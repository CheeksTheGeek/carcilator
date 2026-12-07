// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 2 Loopback (USB 3.2 6.8.4, 7.5.11.3.1; no BERT at Gen 2), model to model: the master's Loopback bit in its Polling.Configuration TS2 takes both ports to Loopback.Active, the
//! slave sends every block back exactly as it received it, the master checks them against its pattern, the Loopback LFPS exit handshake ends in Rx.Detect, and the checker is
//! silent; one defect for the rule `U3-B6`.

use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::sim::Link;
use usb3::sym::Sym;
use usb3::Rule;

fn fast(x2: bool) -> Timing {
    Timing { x2, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

/// host = master with `blocks` test blocks, device = slave; `dev_fault`: the slave's defect; `channel`: the master's nth data symbol (1-based) that the channel flips.
fn run(blocks: u32, dev_fault: Fault, channel: Option<u32>, declared: u32) -> (Link, Checker) {
    run_x(false, blocks, dev_fault, channel, declared)
}

/// `x2`: a Gen 2x2 line (the loopback is per lane, USB3 7.5.11.2).
fn run_x(x2: bool, blocks: u32, dev_fault: Fault, channel: Option<u32>, declared: u32) -> (Link, Checker) {
    let mut l = Link::new(fast(x2), fast(x2));
    l.dev.fault = dev_fault;
    l.host.set_loopback_master(&[LbCmd::Bdat(blocks), LbCmd::Exit]);
    let mut n = 0u32;
    let mut on = false;
    l.chan = Some(Box::new(move |_, it| match it {
        // lane 0 of a Gen 2x2 line carries the flipped symbol
        Item::Sym2(a, b) if !a.k && channel.is_some() => {
            if !on && a.d == 0 {
                on = true;
            }
            if on {
                n += 1;
                if Some(n) == channel {
                    return Item::Sym2(Sym::d(a.d ^ 0x08), b);
                }
            }
            it
        }
        Item::Sym(s) if !s.k && channel.is_some() => {
            // the channel only corrupts the test blocks (the first block of the pattern has the number 0, 1: symbols 0 and 1 are the number; skip until block 0 is on the line)
            if !on && s.d == 0 {
                on = true;
            }
            if on {
                n += 1;
                if Some(n) == channel {
                    return Item::Sym(Sym::d(s.d ^ 0x08));
                }
            }
            it
        }
        other => other,
    }));
    let ok = l.run_until(3_000_000, |l| l.host.loopback().exits > 0 && l.dev.loopback().exits > 0);
    assert!(ok, "Gen 2 loopback did not finish: host {:?} dev {:?}", l.host.st, l.dev.st);
    l.run(3_000);
    let mut cfg = if x2 { CheckCfg::gen2x2() } else { CheckCfg::gen2() };
    cfg.tseq_sets = 40;
    cfg.bert_channel_errors = declared;
    let mut chk = Checker::new(cfg);
    chk.feed_taps(&l.down, &l.up, l.t);
    (l, chk)
}

#[test]
fn a_gen2_loopback_sends_every_block_back_exactly() {
    let (l, chk) = run(400, Fault::None, None, 0);
    let (h, d) = (&l.host, &l.dev);
    assert_eq!(h.loopback().g2_rx_err, 0);
    assert!(h.loopback().g2_rx_ok >= 300, "{} blocks came back", h.loopback().g2_rx_ok);
    assert_eq!((h.loopback().exits, d.loopback().exits), (1, 1));
    assert_eq!((h.stats.lb_exits, d.stats.lb_exits), (1, 1));
    for v in chk.v.iter().take(5) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(chk.v.is_empty(), "{:?}", chk.rule_set());
}

#[test]
fn the_channel_error_comes_back_and_is_the_masters_to_count() {
    // one flipped symbol on the way to the slave: the slave sends it back as received (no correction), the master counts one wrong block, the checker accepts it when declared
    let (l, chk) = run(400, Fault::None, Some(3500), 1);
    assert_eq!(l.host.loopback().g2_rx_err, 1);
    assert!(chk.v.is_empty(), "{:?}", chk.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}

#[test]
fn a_slave_that_alters_a_block_ends_with_u3_b6() {
    let (l, chk) = run(400, Fault::LoopCorrupt(3000), None, 0);
    assert_eq!(l.host.loopback().g2_rx_err, 1);
    assert_eq!(chk.rule_set(), vec!["U3-B6"], "{:?}", chk.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
    assert_eq!(Rule::LoopBlocks.id(), "U3-B6");
}

#[test]
fn a_gen2x2_loopback_sends_every_block_back_on_its_own_lane() {
    let (l, chk) = run_x(true, 400, Fault::None, None, 0);
    let (h, d) = (&l.host, &l.dev);
    assert_eq!(h.loopback().g2_rx_err, 0);
    assert!(h.loopback().g2_rx_ok >= 600, "{} blocks came back over both lanes", h.loopback().g2_rx_ok);
    assert_eq!((h.loopback().exits, d.loopback().exits), (1, 1));
    for v in chk.v.iter().take(5) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
    assert!(chk.v.is_empty(), "{:?}", chk.rule_set());
}

#[test]
fn a_gen2x2_slave_that_alters_a_block_ends_with_u3_b6() {
    let (l, chk) = run_x(true, 400, Fault::LoopCorrupt(3000), None, 0);
    assert_eq!(l.host.loopback().g2_rx_err, 1);
    assert_eq!(chk.rule_set(), vec!["U3-B6"], "{:?}", chk.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}

#[test]
fn a_channel_error_on_one_lane_comes_back_and_is_the_masters_to_count() {
    let (l, chk) = run_x(true, 400, Fault::None, Some(3500), 1);
    assert_eq!(l.host.loopback().g2_rx_err, 1);
    assert!(chk.v.is_empty(), "{:?}", chk.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}

#[test]
fn a_slave_that_never_retransmits_ends_with_u3_b6() {
    // none of the blocks the slave sends is a block of the master's: after the 64 blocks its own idle may take the checker reports it (the master's wait for the echo runs out
    // instead of the program ending, so the run is not asked to finish)
    let mut l = Link::new(fast(false), fast(false));
    l.dev.fault = Fault::LoopMute;
    l.host.set_loopback_master(&[LbCmd::Bdat(400), LbCmd::Exit]);
    let _ = l.run_until(3_000_000, |l| l.host.loopback().exits > 0 && l.dev.loopback().exits > 0);
    l.run(3_000);
    let mut chk = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() });
    chk.feed_taps(&l.down, &l.up, l.t);
    assert_eq!(chk.rule_set(), vec!["U3-B6"], "{:?}", chk.v.iter().map(|v| v.msg.clone()).collect::<Vec<_>>());
}
