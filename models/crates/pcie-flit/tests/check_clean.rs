// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The checker must stay silent on correct traffic: two Rust ports exchanging TLPs, with and without injected flit errors, L0p
//! exchanges and Flit_Status. (The negative side is `negatives.rs`.)

use pcie_flit::check::*;
use pcie_flit::dlp::FlitStatus;
use pcie_flit::link::Link;
use pcie_flit::node::NodeConfig;
use pcie_flit::phy::corrupt_indices;
use pcie_flit::tlp::FmTlp;

fn link(sel: bool) -> Link {
    let mut cfg = NodeConfig::default();
    cfg.dll.selective_nak = sel;
    let mut l = Link::new(cfg.clone(), cfg, 2);
    l.attach_checker(CheckerConfig { link_latency_ns: 4, ..CheckerConfig::default() });
    l.a.dll.enter_idle_handshake();
    l.b.dll.enter_idle_handshake();
    l.run(4);
    l.bring_up(4).expect("bring up");
    l
}

fn writes(l: &mut Link, n: u16, tag0: u16) {
    for i in 0..n {
        let dw = 2 + (i as usize % 24);
        l.a.submit(0, FmTlp::mem_write(0x0100, tag0 + i, 0x1000 + 64 * i as u64, &vec![i as u8; 4 * dw], 0xf, 0xf));
        let r = 1 + (i as usize % 6);
        l.b.submit(0, FmTlp::mem_read(0x0200, tag0 + i, 0x2000, r, 0xf, if r >= 2 { 0xf } else { 0 }));
    }
}

fn assert_clean(l: &Link, what: &str) {
    let c = l.checker.as_ref().expect("attached");
    assert!(c.violations.is_empty(), "{what}: {:?}", c.violations.iter().map(|v| (v.rule.id(), v.dir, v.at_ns, v.detail.clone())).collect::<Vec<_>>());
    assert!(c.flits[0] > 100 && c.flits[1] > 100, "{what}: the checker saw the traffic");
}

#[test]
fn clean_traffic_has_no_violations() {
    let mut l = link(true);
    writes(&mut l, 150, 1);
    l.run(2500);
    assert_clean(&l, "lossless");
    assert_eq!(l.b.rx.len(), 150);
    assert_eq!(l.a.rx.len(), 150);
}

#[test]
fn errors_on_the_wire_are_not_violations_of_the_transmitter() {
    for sel in [false, true] {
        let mut l = link(sel);
        writes(&mut l, 150, 1);
        let n = l.pa.sent();
        let m = l.pb.sent();
        l.pa.set_tx_fault(corrupt_indices(vec![n + 3, n + 4, n + 5, n + 31, n + 90]));
        l.pb.set_tx_fault(corrupt_indices(vec![m + 7, m + 8, m + 60]));
        l.run(4000);
        assert_clean(&l, &format!("errors selective={sel}"));
        assert_eq!(l.b.rx.len(), 150, "selective={sel}");
        assert_eq!(l.a.rx.len(), 150);
    }
}

#[test]
fn l0p_and_status_flits_are_clean() {
    let mut l = link(true);
    l.run(3000);
    l.a.l0p.request(8, false).unwrap();
    l.run(100);
    l.run(2000);
    l.b.l0p.request(16, false).unwrap();
    l.run(100);
    l.a.next_status = FlitStatus::Nullified;
    l.a.submit(0, FmTlp::mem_write(1, 1, 0x100, &[0; 16], 0xf, 0xf));
    l.run(200);
    l.a.next_status = FlitStatus::Poisoned;
    l.a.submit(0, FmTlp::mem_write(1, 2, 0x100, &[0; 16], 0xf, 0xf));
    l.run(200);
    let c = l.checker.as_mut().unwrap();
    c.finish(l.time * 2);
    assert_clean(&l, "l0p + status");
    assert_eq!(l.a.l0p.width, 16);
}
