// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Block header errors on a Gen 2 line (USB 3.2 7.3.12, 7.3.13): a channel corrupts the header(s) of one data block (`Item::Sym2Bh`), the receiver reacts (Soft Error Count or
//! Recovery), the checker judges the reaction (`U3-W6`).

use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::sim::Link;
use usb3::Rule;

pub struct Run {
    pub link: Link,
    pub chk: Checker,
}

fn timing(x2: bool, assoc: bool) -> Timing {
    Timing { x2, bh_assoc: assoc, rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() }
}

/// Host and device train to Gen 2 U0; the channel then corrupts the headers of the first data block that starts after `skip` more data blocks on the host's line (`mask`, `Item::Sym2Bh`);
/// the device has `dev_fault` and associates BH0 / BH1 when `assoc`.
pub fn run(x2: bool, mask: u8, assoc: bool, dev_fault: Fault) -> Run {
    let mut dt = timing(x2, assoc);
    dt.bh_assoc = assoc;
    let mut l = Link::new(timing(x2, false), dt);
    l.dev.fault = dev_fault;
    let armed = std::rc::Rc::new(std::cell::Cell::new(false));
    let hit = std::rc::Rc::new(std::cell::Cell::new(None::<u64>));
    let (a2, h2) = (armed.clone(), hit.clone());
    let mut run_d = 0u32;
    l.chan = Some(Box::new(move |t, it| {
        let (first, k) = match it {
            Item::Sym2(a, _) => (Some(a), a.k),
            Item::Sym(s) => (Some(s), s.k),
            _ => (None, true),
        };
        if first.is_none() {
            return it;
        }
        if k {
            run_d = 0;
            return it;
        }
        let start = run_d.is_multiple_of(16);
        run_d += 1;
        if a2.get() && h2.get().is_none() && start {
            h2.set(Some(t));
            return match it {
                Item::Sym2(a, b) => Item::Sym2Bh(a, b, mask),
                Item::Sym(s) => Item::Sym2Bh(s, usb3::sym::Sym::d(0), mask),
                other => other,
            };
        }
        it
    }));
    assert!(l.run_until(2_000_000, |l| l.host.st == L::U0 && l.dev.st == L::U0), "no U0: {:?} {:?}", l.host.st, l.dev.st);
    // the first data block counter restarts at the first control block after arming
    l.run(500);
    armed.set(true);
    l.run(6_000);
    let mut cfg = if x2 { CheckCfg::gen2x2() } else { CheckCfg::gen2() };
    cfg.tseq_sets = 40;
    let mut chk = Checker::new(cfg);
    // the channel replaced the tick: the tap holds the sender's item at the same instant
    let t = hit.get().expect("the channel never reached a data block");
    chk.declare_bh_error(0, t, mask, assoc);
    chk.feed_taps(&l.down, &l.up, l.t);
    Run { link: l, chk }
}

pub fn neg_rule(rule: Rule) -> Vec<&'static str> {
    assert_eq!(rule, Rule::BhRecovery);
    // the device ignores a two-bit block header error (7.3.12: Recovery)
    let r = run(false, 2, false, Fault::BhIgnore);
    for v in r.chk.v.iter().take(4) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    r.chk.rule_set()
}
