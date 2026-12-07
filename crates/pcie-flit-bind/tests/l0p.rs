// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! L0p end to end (PCI Express Base 6.0 4.2.6.7): two `pcie-flit` Ports whose Data Link Layers negotiate a Link width with the L0p Request / Ack
//! Link Management DLLPs (`pcie_flit::l0p::L0pEngine`), on two spec-mode training nodes that train a Flit Mode Link (L0p capability negotiated in
//! Configuration.Complete) and carry the agreed width change out on the lanes at the next SKP Ordered Set: the lanes being turned off send an EIOS in
//! its place and go idle, the lanes being activated train (EIEOS, TS1, TS2, SDS) and join in a SKP OS. TLPs cross the Link all the time; the lane
//! checker (which finds the active width from the pins) is silent.

use pcie_flit::node::{FlitNode, NodeConfig};
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit_bind::port::NodePort;
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::TrainNode;

fn tags(n: &FlitNode) -> Vec<u16> {
    n.rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
}

#[test]
fn the_data_link_layers_negotiate_l0p_and_the_lanes_follow() {
    for target in [2u8, 3, 4, 5] {
        let (mut cd, mut cu) = (Cfg::new(Role::Dsp, 8, target), Cfg::new(Role::Usp, 8, target));
        for c in [&mut cd, &mut cu] {
            c.flit = true;
            c.l0p = true;
        }
        let (mut d, mut u) = (TrainNode::new(cd), TrainNode::new(cu));
        let (pa, a) = NodePort::new(FlitNode::new("A", NodeConfig::default()));
        let (pb, b) = NodePort::new(FlitNode::new("B", NodeConfig::default()));
        for n in [&a, &b] {
            n.borrow_mut().l0p.max_width = 8;
            n.borrow_mut().l0p.width = 8;
        }
        a.borrow_mut().l0p.downstream = true;
        d.set_flit_port(Box::new(pa));
        u.set_flit_port(Box::new(pb));
        d.request_speed(target);
        d.enable_check();
        u.enable_check();
        let (mut dp, mut up) = (PinsOut { elec_idle_out: 0xffff, ..Default::default() }, PinsOut { elec_idle_out: 0xffff, ..Default::default() });
        let mut step = |d: &mut TrainNode, u: &mut TrainNode| {
            let x = d.clock(PinsIn { link_in: up.link_out, elec_idle_in: up.elec_idle_out, rx_detect: 0, not_reset: true });
            let y = u.clock(PinsIn { link_in: dp.link_out, elec_idle_in: dp.elec_idle_out, rx_detect: 0, not_reset: true });
            dp = x;
            up = y;
        };
        let mut up_ok = false;
        for _ in 0..40_000_000u64 {
            step(&mut d, &mut u);
            if d.rate() == target && u.rate() == target && a.borrow().active() && b.borrow().active() {
                up_ok = true;
                break;
            }
        }
        assert!(up_ok, "target {target}: {:?} {:?}", d.core.state(), u.core.state());
        assert!(d.core.l0p_capable && u.core.l0p_capable, "target {target}: L0p was not negotiated");
        let mut next_tag = 0u16;
        let submit = |n: u16, a: &std::rc::Rc<std::cell::RefCell<FlitNode>>, b: &std::rc::Rc<std::cell::RefCell<FlitNode>>, next: &mut u16| {
            for _ in 0..n {
                let i = *next;
                *next += 1;
                let dw = 2 + (i as usize % 12);
                a.borrow_mut().submit(0, FmTlp::mem_write(0x0100, i, 0x1000 + 64 * u64::from(i), &vec![i as u8; 4 * dw], 0xf, 0xf));
                b.borrow_mut().submit(0, FmTlp::mem_write(0x0200, 1000 + i, 0x8000 + 64 * u64::from(i), &vec![!(i as u8); 4 * dw], 0xf, 0xf));
            }
        };
        submit(20, &a, &b, &mut next_tag);
        // the plan: DSP asks for x4, USP asks for x8 again, DSP for x2, USP for x8
        for (to, by_a) in [(4u8, true), (8, false), (2, true), (8, false)] {
            // let the Link settle (the engine spaces requests)
            for _ in 0..400_000 {
                step(&mut d, &mut u);
            }
            let req = if by_a { &a } else { &b };
            req.borrow_mut().l0p.request(to, false).unwrap_or_else(|e| panic!("target {target}: request x{to}: {e:?}"));
            let mut done = false;
            for _ in 0..2_000_000u64 {
                step(&mut d, &mut u);
                if d.l0p_width() == (usize::from(to), usize::from(to)) && u.l0p_width() == (usize::from(to), usize::from(to)) {
                    done = true;
                    break;
                }
            }
            assert!(done, "target {target} x{to}: phy {:?} {:?} engine {} {} log {:?} {:?}", d.l0p_width(), u.l0p_width(), a.borrow().l0p.width, b.borrow().l0p.width, d.l0p_log, u.l0p_log);
            assert_eq!((a.borrow().l0p.width, b.borrow().l0p.width), (to, to), "target {target}");
            submit(10, &a, &b, &mut next_tag);
        }
        // everything that was sent arrived, once and in order
        for _ in 0..400_000 {
            step(&mut d, &mut u);
        }
        assert_eq!(tags(&b.borrow()), (0..next_tag).collect::<Vec<u16>>(), "target {target}: A -> B");
        assert_eq!(tags(&a.borrow()), (1000..1000 + next_tag).collect::<Vec<u16>>(), "target {target}: B -> A");
        for n in [&d, &u] {
            assert_eq!((n.core.stats.timeouts, n.core.stats.fallbacks), (0, 0), "{:?}", n.core.stats);
            let v = n.violations();
            assert!(v.is_empty(), "target {target}: {} violations, first {:?} {:?}", v.len(), v.iter().take(3).collect::<Vec<_>>(), n.l0p_log);
        }
    }
}
