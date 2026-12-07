// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
#![allow(dead_code)]
//! Loopback / BERT scenarios for the rules `U3-B1`..`U3-B5` (`usb3::mac` loopback master and slave over a `Link`): a clean run and the one defect of each rule.

use usb3::checker::{CheckCfg, Checker};
use usb3::mac::*;
use usb3::sim::Link;
use usb3::sym::Sym;
use usb3::Rule;

pub const K28_7: u8 = 0xfc;

/// The default master program: BRST, 500 BDAT, BERC, 400 BDAT, BERC, exit.
pub fn program() -> Vec<LbCmd> {
    vec![LbCmd::Brst, LbCmd::Bdat(500), LbCmd::Berc, LbCmd::Bdat(400), LbCmd::Berc, LbCmd::Exit]
}

pub struct Run {
    pub link: Link,
    pub chk: Checker,
}

/// Run a loopback: host = master, device = slave. `channel`: the data symbols (counted from the first one after a BRST) the channel flips; `host_fault` / `dev_fault` / `declared`:
/// the defect and the number of channel errors the checker is told about; `exit_burst`: the master's exit burst in ticks (default the U2 one).
pub fn run(channel: &[u32], host_fault: Fault, dev_fault: Fault, declared: u32, exit_burst: Option<u64>) -> Run {
    run_rev(channel, &[], host_fault, dev_fault, declared, exit_burst, usb3::rev::Rev::LATEST)
}

/// As `run`, with the data symbols counted from the first one after a BRST that the channel turns into an invalid group (the slave sees K28.4 in their place: `subs`) and the revision
/// the checker holds the link to.
pub fn run_rev(channel: &[u32], subs: &[u32], host_fault: Fault, dev_fault: Fault, declared: u32, exit_burst: Option<u64>, rev: usb3::rev::Rev) -> Run {
    let mut host_t = Link::fast_timing();
    if let Some(b) = exit_burst {
        host_t.u2_exit_burst = b;
    }
    let mut l = Link::new(host_t, Link::fast_timing());
    l.host.fault = host_fault;
    l.dev.fault = dev_fault;
    l.host.set_loopback_master(&program());
    let flips: Vec<u32> = channel.to_vec();
    let subs: Vec<u32> = subs.to_vec();
    let mut n = 0u32;
    let mut after_brst = false;
    l.chan = Some(Box::new(move |_, it| match it {
        Item::Sym(s) => {
            if s.k && s.d == K28_7 {
                after_brst = true;
                n = 0;
            }
            if after_brst && !s.k {
                n += 1;
                if flips.contains(&n) {
                    return Item::Sym(Sym::d(s.d ^ 0x04));
                }
                if subs.contains(&n) {
                    return Item::Sym(Sym::k(0x9c));
                }
            }
            it
        }
        other => other,
    }));
    let ok = l.run_until(2_000_000, |l| l.host.loopback().exits > 0 && l.dev.loopback().exits > 0);
    assert!(ok || host_fault != Fault::None || dev_fault != Fault::None || exit_burst.is_some(), "loopback did not finish: host {:?} dev {:?}", l.host.st, l.dev.st);
    // let the ports go back to Rx.Detect
    l.run(2_000);
    let mut chk = Checker::new(CheckCfg { tseq_sets: 40, bert_channel_errors: declared, rev, ..CheckCfg::default() });
    chk.feed_taps(&l.down, &l.up, l.t);
    Run { link: l, chk }
}

/// Gen 2 loopback (host = master with 400 blocks, device = slave with `dev_fault`): the checker's violations.
pub fn run_g2(dev_fault: Fault) -> Checker {
    let t = || Timing { rxdetect_quiet: 50, tseq_sets: 40, ..Timing::gen2() };
    let mut l = Link::new(t(), t());
    l.dev.fault = dev_fault;
    l.host.set_loopback_master(&[LbCmd::Bdat(400), LbCmd::Exit]);
    assert!(l.run_until(3_000_000, |l| l.host.loopback().exits > 0 && l.dev.loopback().exits > 0));
    l.run(3_000);
    let mut chk = Checker::new(CheckCfg { tseq_sets: 40, ..CheckCfg::gen2() });
    chk.feed_taps(&l.down, &l.up, l.t);
    chk
}

pub fn neg_rule(rule: Rule) -> Vec<&'static str> {
    if rule == Rule::LoopSkp {
        // the slave sends a SKP ordered set of 40 SKP symbols (the master's has 20; the limit is 36)
        return run_g2(Fault::LoopSkp).rule_set();
    }
    if rule == Rule::LoopBlocks {
        // the slave alters one data symbol of the blocks it sends back (3000th received)
        return run_g2(Fault::LoopCorrupt(3000)).rule_set();
    }
    let r = match rule {
        // the channel turns the master's 100th BDAT symbol into an invalid group; the slave returns it as K28.4, which R1.0 (no 8b domain) does not allow; the checker is told of the one error
        Rule::LoopbackDomain => run_rev(&[], &[100], Fault::None, Fault::None, 1, None, usb3::rev::Rev::BASE),
        // the master's 100th BDAT symbol has a bit flipped at the source; the slave loops it back and counts it, so the channel is told to have corrupted one (B4 and B3 hold)
        Rule::BertData => run(&[], Fault::LoopBdat(100), Fault::None, 1, None),
        Rule::BertFormat => run(&[], Fault::None, Fault::LoopBerc, 0, None),
        Rule::BertCount => run(&[], Fault::None, Fault::LoopEc, 0, None),
        // the slave sends one BDAT symbol back corrupted (and counts it)
        Rule::BertLoop => run(&[], Fault::None, Fault::LoopCorrupt(200), 0, None),
        // the master's exit burst is 10 us (the minimum is 80 us)
        Rule::LoopExit => run(&[], Fault::None, Fault::None, 0, Some(5_000)),
        _ => unreachable!(),
    };
    for v in r.chk.v.iter().take(4) {
        eprintln!("  {} {} t={}", v.rule.id(), v.msg, v.t);
    }
    r.chk.rule_set()
}
