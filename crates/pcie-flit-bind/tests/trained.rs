// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! Native flit carriage on a link the spec LTSSM trained: two `pcie-flit` Ports on two spec-mode training nodes, Detect, Polling,
//! Configuration, Recovery with equalization at every rate up to the target, the SDS / Control SKP order of Flit Mode, then the Ports'
//! own flits (real TLP / DLLP placement, CRC, FEC) in L0: 1b/1b with PAM4 at 64.0 GT/s and Flit Mode inside 128b/130b Data Blocks at
//! 8.0 / 16.0 / 32.0 GT/s. The lane checker sees every block / flit of both directions.

use pcie_flit::node::{FlitNode, NodeConfig};
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit_bind::port::NodePort;
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::TrainNode;
use std::cell::RefCell;
use std::rc::Rc;

fn tags(n: &FlitNode) -> Vec<u16> {
    n.rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
}

fn run(target: u8, lanes: usize) -> (TrainNode, TrainNode, Rc<RefCell<FlitNode>>, Rc<RefCell<FlitNode>>, bool) {
    let (mut cd, mut cu) = (Cfg::new(Role::Dsp, lanes, target.max(2)), Cfg::new(Role::Usp, lanes, target.max(2)));
    cd.flit = true;
    cu.flit = true;
    let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
    let (pa, a) = NodePort::new(FlitNode::new("A", NodeConfig::default()));
    let (pb, b) = NodePort::new(FlitNode::new("B", NodeConfig::default()));
    d.set_flit_port(Box::new(pa));
    u.set_flit_port(Box::new(pb));
    d.request_speed(target);
    d.enable_check();
    u.enable_check();
    let (mut dp, mut up) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
    let mut sent = false;
    for _ in 0..40_000_000u64 {
        let x = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out & 1, rx_detect: 0, not_reset: true });
        let y = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out & 1, rx_detect: 0, not_reset: true });
        dp = x;
        up = y;
        if d.rate() == target && a.borrow().active() && b.borrow().active() {
            if !sent {
                sent = true;
                for i in 0..24u16 {
                    let dw = 2 + (i as usize % 20);
                    a.borrow_mut().submit(0, FmTlp::mem_write(0x0100, i, 0x1000 + 64 * i as u64, &vec![i as u8; 4 * dw], 0xf, 0xf));
                    b.borrow_mut().submit(0, FmTlp::mem_write(0x0200, 100 + i, 0x8000 + 64 * i as u64, &vec![!(i as u8); 4 * dw], 0xf, 0xf));
                }
            }
            if tags(&a.borrow()).len() >= 24 && tags(&b.borrow()).len() >= 24 {
                return (d, u, a, b, true);
            }
        }
    }
    (d, u, a, b, false)
}

#[test]
fn tlps_cross_a_trained_link_in_flit_mode_at_every_rate() {
    for (target, lanes) in [(2u8, 4usize), (3, 8), (4, 2), (5, 4), (5, 16)] {
        let (d, u, a, b, ok) = run(target, lanes);
        assert!(ok, "target {target} x{lanes}: {:?} {:?} A {:?} B {:?} stats {:?}", d.core.state(), u.core.state(), a.borrow().phase(), b.borrow().phase(), d.stats);
        let want: Vec<u16> = (0..24).collect();
        assert_eq!(tags(&b.borrow()), want, "target {target}");
        assert_eq!(tags(&a.borrow()), (100..124).collect::<Vec<u16>>(), "target {target}");
        for n in [&d, &u] {
            assert_eq!((n.core.stats.timeouts, n.core.stats.fallbacks), (0, 0), "{:?}", n.core.stats);
            let v = n.violations();
            if !v.is_empty() {
                eprintln!("role {:?} first {:?} flits {:?} skp {} stats {:?} d {:?} u {:?}", n.core.cfg.role, v.first(), n.checked().2, n.stats.tx_skp, n.stats, d.stats, u.stats);
            }
            assert!(v.is_empty(), "target {target} x{lanes}: {:?}", v.iter().take(6).collect::<Vec<_>>());
            let (s, blocks, flits) = n.checked();
            assert!(flits > 20 || blocks > 100, "target {target}: {blocks} blocks {flits} flits {s:?}");
            assert!(s.sds >= 1 && s.skp_ctl >= 1, "{s:?}");
        }
    }
}
