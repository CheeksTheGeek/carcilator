// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! `PHY-RTF-15` / `PHY-RTF-16` on the Flit Mode data path of a Retimer (PCI Express Base 6.0 4.3.8 pp.592-593): "the time from when the last bit of a Symbol is received at the input pins of
//! one Pseudo Port to when the equivalent bit is transmitted on the output pins of the other" (4.3.8.1), "less than" 64, 128, 256, 512 Symbol Times at 8.0 .. 64.0 GT/s (Table 4-66) and
//! the Table 4-67 limits with SRIS. The Retimer of `pcie_flit_phy::retimer` forwards a flit a Block of 16 Symbols a Lane at a time as it arrives, so the limits are met at every width, which a
//! store of whole flits is not (x1 at 32.0 GT/s: one flit is 256 Symbol Times). Every Block is timed from its first Symbol on the pins of the Pseudo Port that received it to its first Symbol on
//! the pins of the Pseudo Port that sends it (what a Symbol is waited for is the same), and the first Symbol of a Block that is sent is looked for on the pins.

use pcie_flit::node::FlitNode;
use pcie_flit::node::NodeConfig;
use pcie_flit::tlp::FmTlp;
use pcie_flit_phy::port::NodePort;
use pcie_flit_phy::retimer::{forward_latency_worst, retimer, sizing_for};
use pcievhost::bus::{PinsIn, PinsOut};
use pcievhost::specphy::retfwd::{check_latency, latency_limit, LATENCY_LIMIT_SRIS};
use pcievhost::specphy::train::{Cfg, Role};
use pcievhost::specphy::trainnode::TrainNode;

fn cfg(role: Role, lanes: usize, rate: u8, pseudo: bool) -> Cfg {
    let mut c = Cfg::new(role, lanes, rate);
    c.flit = true;
    c.l0p = true;
    c.pseudo_port = pseudo;
    c.retimer_detect = !pseudo;
    c.two_retimers_detect = !pseudo;
    c
}

/// What one run of a Link through the Retimer measured, per transmitting Pseudo Port.
struct Run {
    lags: [Vec<usize>; 2],
    starved: [u64; 2],
    underruns: [u64; 2],
    dropped: [u64; 2],
    held: [u64; 2],
    /// Blocks sent whose first Symbol was not where the model says on the pins (a Data Block's sync header, 128b/130b; the Lane out of electrical idle, 1b/1b).
    off_pins: u64,
    delivered: (usize, usize),
    sent: usize,
}

fn run(target: u8, lanes: usize, tlps: u16, steps: u64, align: bool) -> Run {
    let (ppu_port, ppd_port, core) = retimer();
    core.borrow_mut().align = align && std::env::var("ALIGN0").is_err();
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
        out.clone()
    };
    let mut up = false;
    let mut last_st = (pcievhost::specphy::train::St::DetectQuiet, 255u8);
    for it in 0..40_000_000u64 {
        let pn = step(&mut nodes);
        if std::env::var("DBGROW").is_ok() && (50700..50900).contains(&it) {
            eprintln!("ROW {it} sync {} byte {:02x} ei {:x} st {:?}", (pn[2].link_out[0] >> 8) & 3, pn[2].link_out[0] as u8, pn[2].elec_idle_out, nodes[2].core.state());
        }
        if std::env::var("DBGST").is_ok() {
            let st = (nodes[2].core.state(), nodes[2].rate());
            if st != last_st {
                eprintln!("ST {it} node2 {:?}", st);
                last_st = st;
            }
        }
        if it % 50_000 == 0 && it < 600_000 && std::env::var("DBGRUN").is_ok() {
            let c = core.borrow();
            eprintln!("up {it} {:?} depth {:?} fwd {:?} starved {:?} under {:?} dropped {:?} held {:?} act {} {}", nodes.iter().map(|n| (n.core.state(), n.rate())).collect::<Vec<_>>(), c.max_depth, c.forwarded, c.starved, c.underruns, c.dropped, c.held, a.borrow().active(), b.borrow().active());
        }
        if nodes.iter().all(|n| n.core.is_l0() && n.rate() == target) && a.borrow().active() && b.borrow().active() {
            up = true;
            break;
        }
    }
    assert!(up, "target {target} x{lanes}: {:?}", nodes.iter().map(|n| (n.core.state(), n.rate())).collect::<Vec<_>>());
    // TLPs both ways, a few at a time over the run, so that flits with payload are forwarded as well as IDLE ones
    let mut next = 0u16;
    // "the Link is in L0" (4.3.8.1): the Blocks that went through from here on, once both Data Link Layers are up
    let base = [core.borrow().lags[0].len(), core.borrow().lags[1].len()];
    let cnt = (core.borrow().starved, core.borrow().underruns);
    let mut off_pins = 0u64;
    let mut seen = [core.borrow().lags[0].len(), core.borrow().lags[1].len()];
    for t in 0..steps {
        if t % 4_000 == 0 && next < tlps {
            let dw = 2 + (next as usize % 12);
            a.borrow_mut().submit(0, FmTlp::mem_write(0x0100, next, 0x1000 + 64 * u64::from(next), &vec![next as u8; 4 * dw], 0xf, 0xf));
            b.borrow_mut().submit(0, FmTlp::mem_write(0x0200, 1000 + next, 0x8000 + 64 * u64::from(next), &vec![!(next as u8); 4 * dw], 0xf, 0xf));
            next += 1;
        }
        let pins = step(&mut nodes);
        if t % 100_000 == 0 && std::env::var("DBGRUN").is_ok() {
            let c = core.borrow();
            { let mut m = std::collections::BTreeMap::new(); for &l in &c.lags[0] { *m.entry(l).or_insert(0) += 1; } let first_big = c.lags[1].iter().position(|&x| x > 47); eprintln!("first {:?}", c.lags[0].iter().take(24).collect::<Vec<_>>()); eprintln!("nodes tx_skp {} {} {} {} skp rx {:?} tx {:?} side0 hist {:?} first_big {:?} n {}", nodes[0].stats.tx_skp, nodes[1].stats.tx_skp, nodes[2].stats.tx_skp, nodes[3].stats.tx_skp, c.skp_rx, c.skp_tx, m, first_big, c.lags[1].len()); } eprintln!("t {t} depth {:?} fwd {:?} starved {:?} under {:?} dropped {:?} lags {} {:?} first {:?}", c.max_depth, c.forwarded, c.starved, c.underruns, c.dropped, c.lags[0].len(), c.lags[0].iter().rev().take(3).collect::<Vec<_>>(), { let p = c.lags[0].iter().position(|&x| x != 32).unwrap_or(0); c.lags[0].iter().skip(p.saturating_sub(5)).take(40).collect::<Vec<_>>() });
        }
        // a Block that left a Pseudo Port in this clock is on the pins of that node now
        let c = core.borrow();
        for s in 0..2 {
            if c.lags[s].len() != seen[s] {
                seen[s] = c.lags[s].len();
                let row = pins[1 + s];
                let at_pins = if target == 5 { row.elec_idle_out & 1 == 0 } else { (row.link_out[0] >> 8) & 3 == 2 };
                if !at_pins {
                    if std::env::var("DBGRUN").is_ok() { eprintln!("OFF t {t} side {s} row {:03x} idle {:x}", row.link_out[0], row.elec_idle_out); }
                    off_pins += 1;
                }
            }
        }
    }
    let c = core.borrow();
    let tags = |n: &FlitNode| -> usize { n.rx.len() };
    let r = Run {
        lags: [c.lags[0][base[0]..].to_vec(), c.lags[1][base[1]..].to_vec()],
        starved: [c.starved[0] - cnt.0[0], c.starved[1] - cnt.0[1]],
        underruns: [c.underruns[0] - cnt.1[0], c.underruns[1] - cnt.1[1]],
        dropped: c.dropped,
        held: c.held,
        off_pins,
        delivered: (tags(&a.borrow()), tags(&b.borrow())),
        sent: usize::from(next),
    };
    for (i, n) in nodes.iter().enumerate() {
        let v = n.violations();
        assert!(v.is_empty(), "target {target} x{lanes}: node {i}: {} violations, first {:?} stats starved {:?} under {:?} dropped {:?} fwd {:?} nodes {:?}", v.len(), v.iter().take(3).collect::<Vec<_>>(), r.starved, r.underruns, r.dropped, core.borrow().forwarded, nodes.iter().map(|n| (n.core.state(), n.core.stats.timeouts)).collect::<Vec<_>>());
    }
    r
}

/// Every rate of Flit Mode and every width: the latency of every Block that went through, in both directions, is at least the Block's own 16 Symbol Times, at most what
/// `forward_latency_worst` derives (framing lined up 2 .. 3 Blocks behind, a SKP Ordered Set one Block more), and below the limit of Table 4-66 (`check_latency`); no Block was asked for
/// before it arrived, no flit was replaced by a NOP flit, the Data Link Layers got every TLP in order and the lane checkers stayed silent.
#[test]
fn the_flit_retimer_is_inside_tables_4_66_and_4_67_at_every_width_and_rate() {
    let mut measured = 0;
    for target in [2u8, 3, 4, 5] {
        for lanes in [1usize, 2, 4, 8, 16] {
            if std::env::var("ONLY").is_ok_and(|o| o != format!("{target}:{lanes}")) {
                continue;
            }
            let r = run(target, lanes, 24, 1_200_000, true);
            let tag = format!("rate {target} x{lanes}");
            let limit = latency_limit(target, None).unwrap();
            for s in 0..2 {
                assert!(r.lags[s].len() > 100, "{tag}: side {s}: {} Blocks", r.lags[s].len());
                let (lo, hi) = (*r.lags[s].iter().min().unwrap(), *r.lags[s].iter().max().unwrap());
                assert!(lo >= 16, "{tag}: side {s}: a Block went out {lo} Symbol Times after it came in");
                assert!(hi <= forward_latency_worst(), "{tag}: side {s}: {hi} against {}", forward_latency_worst());
                assert!(check_latency(&[Some(hi)], target, None).is_empty(), "{tag}: side {s}: {hi} against {limit}");
                for (mps, _) in LATENCY_LIMIT_SRIS {
                    assert!(check_latency(&[Some(hi)], target, Some(mps)).is_empty(), "{tag}: side {s}: {hi} with SRIS {mps}");
                    assert!(sizing_for(target, lanes, Some(mps)).is_ok(), "{tag}: SRIS {mps}");
                }
                measured += 1;
            }
            assert_eq!(r.underruns, [0, 0], "{tag}");
            // a flit that is one Block (x16) meets the first SKP Ordered Set of a run in the clock its own first Block is asked for: a NOP flit takes its place, once or twice
            assert!(r.starved.iter().all(|&n| n <= if lanes == 16 { 2 } else { 0 }), "{tag}: {:?} flits replaced by NOP flits", r.starved);
            assert!(r.dropped.iter().all(|&d| d <= 2), "{tag}: {:?} idle flits dropped (the ones in front of the first flit that is forwarded)", r.dropped);
            assert_eq!(r.off_pins, 0,"{tag}: Blocks that were not where the model said on the pins");
            assert_eq!(r.delivered, (r.sent, r.sent), "{tag}: TLPs delivered");
            assert!(r.held[0] + r.held[1] > 0 || lanes == 16, "{tag}: the framing of the transmit side was lined up with the receive side ({:?} slots held)", r.held);
        }
    }
    assert_eq!(measured, 4 * 5 * 2);
}

/// A transmit framing that is not lined up with the receive framing is what the first version's whole flits paid for: with the hold off (a flit of the Data Stream starts wherever the
/// SDS put it) a flit waits for its first Block and then for its own start, up to a flit time more, which at narrow widths is over the limit: the check on the measured lag finds it.
#[test]
fn a_forwarding_latency_over_the_limit_is_phy_rtf_15() {
    for (rate, lanes, lag) in [(2u8, 4usize, 64usize), (3, 2, 128), (4, 1, 256), (5, 1, 512)] {
        let f = check_latency(&[Some(lag)], rate, None);
        assert_eq!(f.iter().map(|x| x.0).collect::<Vec<_>>(), vec!["PHY-RTF-15"], "rate {rate} x{lanes}: {lag}");
        assert!(check_latency(&[Some(lag - 1)], rate, None).is_empty(), "rate {rate} x{lanes}: {}", lag - 1);
    }
}
