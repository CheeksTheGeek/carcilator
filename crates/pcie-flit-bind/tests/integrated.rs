// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! Integrated test: two `pcie-flit` Ports over the spec PHY (CRC, FEC, striping, scrambler, Gray, precoding, PAM4 levels) with
//! real wire errors: a few symbol errors are corrected by the FEC, a burst is uncorrectable and recovered by replay, and the rule
//! checker sees zero violations.

use pcie_flit::check::{Checker, CheckerConfig};
use pcie_flit::dlp::Flit;
use pcie_flit::node::{FlitNode, NodeConfig};
use pcie_flit::phy::FlitPhy;
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit_bind::{SpecPhy as SpecPhyEnd, spec_pair};

struct Rig {
    a: FlitNode,
    b: FlitNode,
    pa: SpecPhyEnd,
    pb: SpecPhyEnd,
    c: Checker,
    t: u64,
}

impl Rig {
    fn new(width: usize, precode: bool) -> Rig {
        let (pa, pb) = spec_pair(width, precode, 2);
        let mut r = Rig { a: FlitNode::new("A", NodeConfig::default()), b: FlitNode::new("B", NodeConfig::default()), pa, pb, c: Checker::new(CheckerConfig { link_latency_ns: 4, ..Default::default() }), t: 0 };
        r.a.dll.enter_idle_handshake();
        r.b.dll.enter_idle_handshake();
        r.run(4);
        r.a.ltssm_l0();
        r.b.ltssm_l0();
        for _ in 0..3000 {
            if r.a.active() && r.b.active() {
                return r;
            }
            r.tick();
        }
        panic!("bring-up over the spec PHY did not finish");
    }

    fn tick(&mut self) {
        let (fa, fb) = (self.a.tx_flit(), self.b.tx_flit());
        self.c.flit(0, self.t * 2, &Flit::from_body(&fa));
        self.c.flit(1, self.t * 2, &Flit::from_body(&fb));
        self.pa.send(&fa);
        self.pb.send(&fb);
        if let Some(r) = self.pa.recv() {
            self.a.rx_flit(&r);
        }
        if let Some(r) = self.pb.recv() {
            self.b.rx_flit(&r);
        }
        self.t += 1;
    }

    fn run(&mut self, n: usize) {
        for _ in 0..n {
            self.tick();
        }
    }

    fn traffic(&mut self, n: u16, tag0: u16) {
        for i in 0..n {
            let dw = 2 + (i as usize % 30);
            self.a.submit(0, FmTlp::mem_write(0x0100, tag0 + i, 0x1000 + 64 * i as u64, &vec![i as u8; 4 * dw], 0xf, 0xf));
            self.b.submit(0, FmTlp::mem_write(0x0200, tag0 + i, 0x8000 + 64 * i as u64, &vec![!(i as u8); 4 * dw], 0xf, 0xf));
        }
    }

    fn tags(node: &FlitNode) -> Vec<u16> {
        node.rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
    }
}

fn clean(r: &Rig, what: &str) {
    assert!(r.c.violations.is_empty(), "{what}: {:?}", r.c.violations.iter().map(|v| (v.rule.id(), v.at_ns, v.detail.clone())).collect::<Vec<_>>());
}

#[test]
fn traffic_over_the_spec_phy_x16_and_x4() {
    for (w, pre) in [(16, true), (4, true), (8, false)] {
        let mut r = Rig::new(w, pre);
        r.traffic(120, 1);
        r.run(2500);
        assert_eq!(Rig::tags(&r.b), (1..=120).collect::<Vec<u16>>(), "x{w}");
        assert_eq!(Rig::tags(&r.a), (1..=120).collect::<Vec<u16>>());
        assert_eq!(r.pa.invalid() + r.pb.invalid(), 0);
        clean(&r, &format!("x{w}"));
    }
}

#[test]
fn a_symbol_error_is_corrected_by_the_fec_and_costs_no_replay() {
    let mut r = Rig::new(16, true);
    let n = r.pa.sent();
    // flip one byte on lane 3 of flit n+5 and one on lane 9 of flit n+20: precoding turns a level error into a short burst, still
    // inside the correction capability of the three interleaved ECC groups
    r.pa.set_tx_fault(Box::new(move |i, lanes| {
        if i == n + 5 {
            lanes[3][2] ^= 0x01;
        }
        if i == n + 20 {
            lanes[9][7] ^= 0x10;
        }
    }));
    r.traffic(60, 1);
    r.run(1500);
    assert_eq!(Rig::tags(&r.b), (1..=60).collect::<Vec<u16>>());
    assert!(r.pb.corrected() >= 1, "the FEC corrected a flit (corrected {})", r.pb.corrected());
    assert_eq!(r.pb.invalid(), 0);
    assert_eq!(r.a.dll.stats.replays_standard + r.a.dll.stats.replays_selective, 0);
    clean(&r, "fec");
}

#[test]
fn an_uncorrectable_burst_is_recovered_by_replay() {
    for sel in [false, true] {
        let mut cfg = NodeConfig::default();
        cfg.dll.selective_nak = sel;
        let (pa, pb) = spec_pair(16, true, 2);
        let mut r = Rig { a: FlitNode::new("A", cfg.clone()), b: FlitNode::new("B", cfg), pa, pb, c: Checker::new(CheckerConfig { link_latency_ns: 4, ..Default::default() }), t: 0 };
        r.a.dll.enter_idle_handshake();
        r.b.dll.enter_idle_handshake();
        r.run(4);
        r.a.ltssm_l0();
        r.b.ltssm_l0();
        r.run(300);
        assert!(r.a.active() && r.b.active());
        let n = r.pa.sent();
        r.pa.set_tx_fault(Box::new(move |i, lanes| {
            if [n + 4, n + 5, n + 33].contains(&i) {
                for l in lanes.iter_mut() {
                    for s in l.iter_mut().take(6) {
                        *s = !*s;
                    }
                }
            }
        }));
        r.traffic(100, 1);
        r.run(3000);
        assert_eq!(Rig::tags(&r.b), (1..=100).collect::<Vec<u16>>(), "selective={sel}");
        assert!(r.pb.invalid() >= 2, "uncorrectable flits were detected ({})", r.pb.invalid());
        assert!(r.a.dll.stats.replays_standard + r.a.dll.stats.replays_selective >= 1);
        clean(&r, &format!("replay selective={sel}"));
    }
}
