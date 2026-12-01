// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 1x2 Loopback (USB 3.2 7.5.11.2: "In x2 operation, the loopback operation is performed on a per lane basis"; BERT is Gen 1x1 only, 7.5.11.3.1) and the optional SKP
//! ordered set add / remove of the loopback slave (6.8.4, 7.5.11.3.1), model to model, checker silent; one defect per rule (`U3-B6` on lane 1, `U3-B7`).

use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::sim::Link;
use usb3::sym::Sym;
use usb3::Rule;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    G1x1,
    G1x2,
    G2x1,
    G2x2,
}

fn timing(k: Kind) -> Timing {
    match k {
        Kind::G1x1 => Link::fast_timing(),
        Kind::G1x2 => Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::default() },
        Kind::G2x1 => Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() },
        Kind::G2x2 => Timing { x2: true, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() },
    }
}

fn check_cfg(k: Kind) -> CheckCfg {
    let c = match k {
        Kind::G1x1 => CheckCfg::default(),
        Kind::G1x2 => CheckCfg::gen1x2(),
        Kind::G2x1 => CheckCfg::gen2(),
        Kind::G2x2 => CheckCfg::gen2x2(),
    };
    CheckCfg { tseq_sets: 40, ..c }
}

/// host = master (`blocks` test blocks per lane; a BERT program at Gen 1x1), device = slave with `skp` (`Timing::lb_skp`) and `dev_fault`; `flip`: the nth data symbol of lane 1 (or the only
/// lane) after the first COM that the channel flips.
fn run(k: Kind, blocks: u32, skp: u8, dev_fault: Fault, flip: Option<u32>, declared: u32) -> (Link, Checker) {
    let mut dt = timing(k);
    dt.lb_skp = skp;
    let mut l = Link::new(timing(k), dt);
    l.dev.fault = dev_fault;
    if k == Kind::G1x1 {
        l.host.set_loopback_master(&[LbCmd::Brst, LbCmd::Bdat(blocks * 16), LbCmd::Berc, LbCmd::Bdat(400), LbCmd::Berc, LbCmd::Exit]);
    } else {
        l.host.set_loopback_master(&[LbCmd::Bdat(blocks), LbCmd::Exit]);
    }
    let mut n = 0u32;
    let mut on = false;
    let armed = std::rc::Rc::new(std::cell::Cell::new(false));
    let armed2 = armed.clone();
    l.chan = Some(Box::new(move |_, it| match it {
        Item::Sym2(a, b) if flip.is_some() && armed2.get() => {
            if !on && a.k && a.d == 0xbc {
                on = true;
            }
            if on && !b.k {
                n += 1;
                if Some(n) == flip {
                    return Item::Sym2(a, Sym::d(b.d ^ 0x08));
                }
            }
            it
        }
        other => other,
    }));
    if flip.is_some() {
        assert!(l.run_until(4_000_000, |l| l.host.st == L::LoopActive));
        armed.set(true);
    }
    let ok = l.run_until(4_000_000, |l| l.host.loopback().exits > 0 && l.dev.loopback().exits > 0);
    assert!(ok, "{k:?} loopback did not finish: host {:?} dev {:?}", l.host.st, l.dev.st);
    l.run(3_000);
    let mut chk = Checker::new(CheckCfg { bert_channel_errors: declared, ..check_cfg(k) });
    chk.feed_taps(&l.down, &l.up, l.t);
    (l, chk)
}

fn show(chk: &Checker) {
    for v in chk.v.iter().take(5) {
        eprintln!("{} {} t={}", v.rule.id(), v.msg, v.t);
    }
}

#[test]
fn a_gen1x2_loopback_sends_both_lanes_back_exactly() {
    let (l, chk) = run(Kind::G1x2, 300, 0, Fault::None, None, 0);
    let (h, d) = (&l.host, &l.dev);
    assert_eq!(h.loopback().g2_rx_err, 0);
    // two lanes of 300 blocks each (the first few blocks go out before the slave retransmits)
    assert!(h.loopback().g2_rx_ok >= 500, "{} blocks came back", h.loopback().g2_rx_ok);
    assert_eq!((h.loopback().exits, d.loopback().exits), (1, 1));
    show(&chk);
    assert!(chk.v.is_empty(), "{:?}", chk.rule_set());
}

#[test]
fn a_gen1x2_loopback_channel_error_on_lane_1_comes_back_and_is_declared() {
    let (l, chk) = run(Kind::G1x2, 300, 0, Fault::None, Some(1000), 1);
    assert_eq!(l.host.loopback().g2_rx_err, 1);
    show(&chk);
    assert!(chk.v.is_empty(), "{:?}", chk.rule_set());
}

#[test]
fn a_gen1x2_slave_that_alters_a_symbol_ends_with_u3_b6_alone() {
    // the 3000th data symbol the slave receives on lane 0 comes back altered
    let (_, chk) = run(Kind::G1x2, 300, 0, Fault::LoopCorrupt(3000), None, 0);
    show(&chk);
    assert_eq!(chk.rule_set(), vec![Rule::LoopBlocks.id()]);
}

#[test]
fn a_slave_may_add_or_remove_skp_ordered_sets_at_every_width() {
    for k in [Kind::G1x1, Kind::G1x2, Kind::G2x1, Kind::G2x2] {
        for skp in [1u8, 2, 3] {
            let (l, chk) = run(k, 400, skp, Fault::None, None, 0);
            let lb = l.dev.loopback();
            show(&chk);
            assert!(chk.v.is_empty(), "{k:?} skp mode {skp}: {:?}", chk.rule_set());
            match skp {
                1 => assert!(lb.skp_added > 0 && lb.skp_removed == 0, "{k:?} {} {}", lb.skp_added, lb.skp_removed),
                2 => assert!(lb.skp_removed > 0 && lb.skp_added == 0, "{k:?} {} {}", lb.skp_added, lb.skp_removed),
                _ => assert!(lb.skp_added > 0 && lb.skp_removed > 0, "{k:?} {} {}", lb.skp_added, lb.skp_removed),
            }
            if k != Kind::G1x1 {
                assert_eq!(l.host.loopback().g2_rx_err, 0, "{k:?} skp mode {skp}");
            }
        }
    }
}

#[test]
fn a_slave_that_sends_an_invalid_skp_ordered_set_ends_with_u3_b7_alone() {
    for k in [Kind::G1x1, Kind::G1x2, Kind::G2x1, Kind::G2x2] {
        let (_, chk) = run(k, 400, 0, Fault::LoopSkp, None, 0);
        show(&chk);
        assert_eq!(chk.rule_set(), vec![Rule::LoopSkp.id()], "{k:?}");
    }
}
