// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! L0p through a Retimer in Execution mode (PCI Express Base 6.0 4.2.6.7 p.445, 4.3): DSP - Upstream Pseudo Port | Downstream Pseudo Port - USP, every
//! segment a spec-mode training node pair, the two Pseudo Ports sharing the Flit Mode data path of `pcie_flit_phy::retimer`. The Data Link Layers of the end
//! Ports negotiate the width with L0p Request / Ack DLLPs that cross the Retimer, the Retimer sees the Ack and resizes both its segments; TLPs cross all the
//! time, every one arrives once and in order, and the lane checkers of all four nodes are silent.

use pcie_flit::node::{FlitNode, NodeConfig, NodeEvent};
use pcie_flit::tlp::{Base, FmTlp};
use pcie_flit_phy::port::NodePort;
use pcie_flit_phy::retimer::{flit_symbols, forward_latency_worst, l0p_round_trip_ns, retimer, sizing_for, sris_extra_symbols};
use pcievhost::specphy::retfwd::{latency_limit, LATENCY_LIMIT_SRIS};
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::TrainNode;

fn tags(n: &FlitNode) -> Vec<u16> {
    n.rx.iter().filter_map(|r| if let Base::Mem { tag, .. } = r.tlp.base { Some(tag) } else { None }).collect()
}

fn cfg(role: Role, lanes: usize, rate: u8, pseudo: bool) -> Cfg {
    let mut c = Cfg::new(role, lanes, rate);
    c.flit = true;
    c.l0p = true;
    c.pseudo_port = pseudo;
    c.retimer_detect = !pseudo;
    c.two_retimers_detect = !pseudo;
    c
}

#[test]
fn l0p_resizes_both_segments_of_an_execution_mode_retimer() {
    for target in [3u8, 5] {
        let lanes = 8usize;
        // the data path of a Retimer that fits Table 4-66 at this rate and width
        sizing_for(target, lanes, None).expect("a data path that fits Table 4-66");
        let (ppu_port, ppd_port, core) = retimer();
        let mut nodes = vec![
            TrainNode::new(cfg(Role::Dsp, lanes, target, false)),
            TrainNode::new(cfg(Role::Usp, lanes, target, true)),
            TrainNode::new(cfg(Role::Dsp, lanes, target, true)),
            TrainNode::new(cfg(Role::Usp, lanes, target, false)),
        ];
        let (pa, a) = NodePort::new(FlitNode::new("A", NodeConfig::default()));
        let (pb, b) = NodePort::new(FlitNode::new("B", NodeConfig::default()));
        for n in [&a, &b] {
            n.borrow_mut().l0p.max_width = lanes as u8;
            n.borrow_mut().l0p.width = lanes as u8;
        }
        a.borrow_mut().l0p.downstream = true;
        nodes[0].set_flit_port(Box::new(pa));
        nodes[1].set_flit_port(Box::new(ppu_port));
        nodes[2].set_flit_port(Box::new(ppd_port));
        nodes[3].set_flit_port(Box::new(pb));
        for n in &mut nodes {
            n.enable_check();
            if n.core.cfg.role == Role::Dsp {
                n.request_speed(target);
            }
        }
        let mut out: Vec<PinsOut> = vec![PinsOut { elec_idle_out: 0xffff, ..Default::default() }; 4];
        let mut step = |nodes: &mut Vec<TrainNode>| {
            let prev = out.clone();
            for i in 0..4 {
                let peer = if i % 2 == 0 { i + 1 } else { i - 1 };
                out[i] = nodes[i].clock(PinsIn { link_in: prev[peer].link_out, elec_idle_in: prev[peer].elec_idle_out, rx_detect: 0, not_reset: true });
            }
            let (ra, rb) = (nodes[1].core.rt_received().0, nodes[2].core.rt_received().0);
            nodes[1].core.rt_other_side(rb);
            nodes[2].core.rt_other_side(ra);
        };
        let mut up_ok = false;
        for _ in 0..60_000_000u64 {
            step(&mut nodes);
            if nodes.iter().all(|n| n.core.is_l0() && n.rate() == target) && a.borrow().active() && b.borrow().active() {
                up_ok = true;
                break;
            }
        }
        assert!(up_ok, "target {target}: {:?} held {:?} starved {:?}", nodes.iter().map(|n| (n.core.state(), n.rate())).collect::<Vec<_>>(), core.borrow().held, core.borrow().starved);
        assert!(nodes.iter().all(|n| n.core.l0p_capable), "target {target}: L0p negotiated on every segment");
        let mut next_tag = 0u16;
        let submit = |n: u16, next: &mut u16| {
            for _ in 0..n {
                let i = *next;
                *next += 1;
                let dw = 2 + (i as usize % 12);
                a.borrow_mut().submit(0, FmTlp::mem_write(0x0100, i, 0x1000 + 64 * u64::from(i), &vec![i as u8; 4 * dw], 0xf, 0xf));
                b.borrow_mut().submit(0, FmTlp::mem_write(0x0200, 1000 + i, 0x8000 + 64 * u64::from(i), &vec![!(i as u8); 4 * dw], 0xf, 0xf));
            }
        };
        submit(20, &mut next_tag);
        for (to, by_a) in [(4u8, true), (8, false), (2, true), (8, false)] {
            for _ in 0..400_000 {
                step(&mut nodes);
            }
            let req = if by_a { &a } else { &b };
            req.borrow_mut().l0p.request(to, false).unwrap_or_else(|e| panic!("target {target}: request x{to}: {e:?}"));
            let mut done = false;
            for _ in 0..3_000_000u64 {
                step(&mut nodes);
                if nodes.iter().all(|n| n.l0p_width() == (usize::from(to), usize::from(to))) {
                    done = true;
                    break;
                }
            }
            assert!(done, "target {target} x{to}: {:?} logs {:?}", nodes.iter().map(|n| n.l0p_width()).collect::<Vec<_>>(), nodes.iter().map(|n| n.l0p_log.clone()).collect::<Vec<_>>());
            assert_eq!((a.borrow().l0p.width, b.borrow().l0p.width), (to, to), "target {target}");
            submit(10, &mut next_tag);
        }
        for _ in 0..600_000 {
            step(&mut nodes);
        }
        assert_eq!(tags(&b.borrow()), (0..next_tag).collect::<Vec<u16>>(), "target {target}: A -> B");
        assert_eq!(tags(&a.borrow()), (1000..1000 + next_tag).collect::<Vec<u16>>(), "target {target}: B -> A");
        let c = core.borrow();
        assert_eq!(c.widths_seen, vec![4, 8, 2, 8], "target {target}");
        // while the two segments run at different widths the elastic store can run dry: the Pseudo Port sends a NOP flit (counted); the Data Link Layers
        // see no protocol error, no replay and no invalid flit
        for (n, nm) in [(&a, "A"), (&b, "B")] {
            let n = n.borrow();
            let bad: Vec<_> = n.events.iter().filter(|e| matches!(e, NodeEvent::Dll(_) | NodeEvent::Malformed(_))).collect();
            assert!(bad.is_empty(), "target {target}: {nm}: {:?}", bad.iter().take(3).collect::<Vec<_>>());
            // the 2 us request timer: no request was abandoned for want of an answer through the Retimer, no response came later than 1 us (L0pEngine::advance)
            let l0p_bad: Vec<_> = n.l0p.log.iter().filter(|e| !matches!(e, pcie_flit::l0p::L0pEvent::WidthChange { .. })).collect();
            assert!(l0p_bad.is_empty(), "target {target}: {nm}: {l0p_bad:?}");
        }
        for (i, n) in nodes.iter().enumerate() {
            let v = n.violations();
            assert!(v.is_empty(), "target {target}: node {i}: {} violations, first {:?}", v.len(), v.iter().take(3).collect::<Vec<_>>());
            assert_eq!((n.core.stats.timeouts, n.core.stats.fallbacks), (0, 0), "target {target}: node {i} {:?}", n.core.stats);
        }
    }
}

/// The data path of the Retimer against Tables 4-66 / 4-67 and the 2 us L0p request timer it must not break (4.2.6.7 p.446: a Port answers within 1 us of the flit with the request,
/// the requester waits 2 us for the answer). The first version stored whole flits and could not fit x1 at 32.0 GT/s (256 Symbol Times for a flit, "less than 256"): a cut-through data
/// path forwards a Block of 16 Symbols a Lane at a time, so what it costs does not depend on the width, and every width at every rate of Flit Mode fits every limit of both tables.
#[test]
fn the_data_path_fits_tables_4_66_and_4_67_at_every_width_and_the_l0p_timer_holds() {
    // Equation 4-3 at x1 is what Table 4-67 adds to Table 4-66 (rounded to the nearest); the 32.0 GT/s column is 256 + that
    for (mps, add) in [(128u32, 2usize), (256, 4), (512, 7), (1024, 14), (2048, 27), (4096, 54)] {
        assert_eq!(sris_extra_symbols(mps, 1), add, "{mps}");
        assert_eq!(latency_limit(4, Some(mps)), Some(256 + add), "{mps}");
    }
    assert_eq!((forward_latency_worst(2, 1), forward_latency_worst(3, 16), forward_latency_worst(4, 4)), (63, 63, 63), "128b/130b: cut through, the width does not matter");
    assert_eq!((forward_latency_worst(5, 1), forward_latency_worst(5, 2), forward_latency_worst(5, 8)), (510, 254, 62), "1b/1b: 2 x flit - 2");
    let (mut sized, mut refused) = (0, vec![]);
    for rate in 2u8..=5 {
        for lanes in [1usize, 2, 4, 8, 16] {
            for mps in std::iter::once(None).chain(LATENCY_LIMIT_SRIS.iter().map(|(m, _)| Some(*m))) {
                let limit = latency_limit(rate, mps).unwrap();
                match sizing_for(rate, lanes, mps) {
                    Ok(w) => {
                        sized += 1;
                        assert!(w < limit && w == forward_latency_worst(rate, lanes), "rate {rate} x{lanes} {mps:?}: {w} against {limit}");
                        // the L0p handshake through two Retimers in both directions leaves the 2 us timer (1 us for the responder) untouched
                        let rt = l0p_round_trip_ns(rate, lanes, w, 2);
                        assert!(rt < 1000.0, "rate {rate} x{lanes} {mps:?}: round trip {rt} ns");
                    }
                    Err(_) => refused.push((rate, lanes, mps)),
                }
            }
        }
    }
    // every width at 8.0 .. 32.0 GT/s fits (cut through: the width does not matter); at 64.0 GT/s, where a flit is stored whole, what does not fit is x1 with SRIS, 510 against 258 .. 310
    assert!(refused.iter().all(|&(r, l, m)| r == 5 && m.is_some() && l <= 2), "{refused:?}");
    assert!(refused.contains(&(5, 1, Some(128))) && refused.contains(&(5, 1, Some(4096))));
    assert_eq!(sized + refused.len(), 4 * 5 * 7);
    // the narrowest, slowest-to-fill case at 32.0 GT/s: x1, where one flit alone is 256 Symbol Times (Table 4-66: "less than 256"), and the tightest limit, 8.0 GT/s: "less than 64"
    assert_eq!(flit_symbols(1), 256);
    assert!(sizing_for(4, 1, None).is_ok() && sizing_for(2, 1, None).is_ok() && sizing_for(5, 1, None).is_ok());
    // and the sizing says no to a limit it does not meet (the rates below Flit Mode: 2.5 and 5.0 GT/s, "less than 32")
    assert!(sizing_for(0, 8, None).is_err() && sizing_for(1, 8, None).is_err());
}
