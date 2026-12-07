// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Phase 5: two Flit Mode nodes exchange TLP traffic while the wire corrupts flits at random; replay recovers every time, nothing is
//! lost, duplicated or reordered, sequence numbers roll over 1023 -> 1, and the rule checker reports 0 violations.

use pcie_flit::check::{Checker, CheckerConfig};
use pcie_flit::link::Link;
use pcie_flit::node::NodeConfig;
use pcie_flit::phy::FaultFn;
use pcie_flit::tlp::{Base, FmTlp};

fn random_faults(seed: u64, per_mille: u64) -> FaultFn {
    let mut s = seed | 1;
    Box::new(move |_, f| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        if s % 1000 < per_mille {
            f.valid = false;
            f.body[(s >> 20) as usize % 242] ^= 0xff;
        }
    })
}

fn tags(rx: &[pcie_flit::node::RxTlp]) -> Vec<u16> {
    rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
}

fn soak(sel: bool, seed: u64, per_mille: u64, n: u16) {
    let mut cfg = NodeConfig::default();
    cfg.dll.selective_nak = sel;
    let mut l = Link::new(cfg.clone(), cfg, 3);
    l.attach_checker(CheckerConfig { link_latency_ns: 6, ..Default::default() });
    l.a.dll.enter_idle_handshake();
    l.b.dll.enter_idle_handshake();
    l.run(4);
    l.bring_up(4).expect("bring up");
    l.pa.set_tx_fault(random_faults(seed, per_mille));
    l.pb.set_tx_fault(random_faults(seed ^ 0xdead_beef, per_mille));
    for i in 0..n {
        let dw = 2 + (i as usize % 40);
        l.a.submit(0, FmTlp::mem_write(0x0100, i, 0x1000 + 64 * i as u64, &vec![i as u8; 4 * dw], 0xf, 0xf));
        l.b.submit(0, FmTlp::mem_write(0x0200, i, 0x8000 + 64 * i as u64, &vec![!(i as u8); 4 * dw], 0xf, 0xf));
    }
    assert!(l.run_until(60_000, |l| l.a.rx.len() == n as usize && l.b.rx.len() == n as usize), "sel={sel} seed={seed} p={per_mille}: {} / {} of {n}", l.a.rx.len(), l.b.rx.len());
    assert_eq!(tags(&l.b.rx), (0..n).collect::<Vec<u16>>(), "in order, no loss, no duplicates (sel={sel} seed={seed})");
    assert_eq!(tags(&l.a.rx), (0..n).collect::<Vec<u16>>());
    for (i, r) in l.b.rx.iter().enumerate() {
        let dw = 2 + (i % 40);
        assert_eq!(r.tlp.payload, vec![i as u8; 4 * dw], "payload intact");
    }
    let c = l.checker.as_ref().expect("checker");
    assert!(c.violations.is_empty(), "sel={sel} seed={seed}: {:?}", c.violations.iter().map(|v| (v.rule.id(), v.dir, v.at_ns, v.detail.clone())).collect::<Vec<_>>());
    let replays = l.a.dll.stats.replays_standard + l.a.dll.stats.replays_selective + l.b.dll.stats.replays_standard + l.b.dll.stats.replays_selective;
    assert!(replays >= 1 || per_mille == 0, "errors were injected so replays must have happened");
    // a 0 violation run with the flit sequence numbers wrapped at least once
    assert!(l.a.dll.stats.tx_payload > 1100 || n < 500, "payload flits {}", l.a.dll.stats.tx_payload);
}

#[test]
fn random_errors_standard_nak() {
    for seed in [1u64, 2, 3, 4] {
        soak(false, seed, 15, 300);
    }
}

#[test]
fn random_errors_selective_nak() {
    for seed in [11u64, 12, 13, 14] {
        soak(true, seed, 15, 300);
    }
}

#[test]
fn heavy_errors_still_converge() {
    for sel in [false, true] {
        soak(sel, 99, 80, 120);
    }
}

#[test]
fn sequence_numbers_wrap_under_errors() {
    // 4000 TLPs per side across more than 1023 payload flits
    soak(true, 7, 8, 4000);
    soak(false, 8, 8, 4000);
}

#[test]
fn clean_checker_catches_a_bad_node() {
    // sanity: the same rig with a deliberately wrong TLP stream does produce violations (the checker is wired in)
    let mut l = Link::new(NodeConfig::default(), NodeConfig::default(), 2);
    l.attach_checker(CheckerConfig::default());
    l.bring_up(4).expect("bring up");
    l.a.submit(0, FmTlp::mem_read(1, 1, 0x100, 1, 0xf, 0x3)); // Length 1 with Last DW BE set: TL-09
    l.run(100);
    let c: &Checker = l.checker.as_ref().unwrap();
    assert_eq!(c.rules_hit().iter().map(|r| r.id()).collect::<Vec<_>>(), ["TL-09"]);
}
