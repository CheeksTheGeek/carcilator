// SPDX-License-Identifier: GPL-3.0-or-later
//! Back-to-back harness without a simulator: the two nodes of a scenario clocked directly with the wiring of the fork's
//! `verilog/test/test.v` (Verilator build): each direction's lanes registered on the falling edge (a node reads the
//! partner's output of the previous edge), electrical idle wired straight through (node 1 sees node 0's write of the same
//! edge, node 0 sees node 1's of the previous edge: the oracle's order). For fast debugging; the shipped path is Carcilator.
//!
//! Usage: b2b <scenario> [--edges N] [--reset-edge K] [--trace DIR] [--spec]   (exits when a node finishes the simulation)

use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::exec::Runner;
use pcievhost::specphy::shell::SpecNode;

enum N {
    R(Runner),
    S(Box<SpecNode>),
}

impl N {
    fn clock(&mut self, p: PinsIn) -> PinsOut {
        match self {
            N::R(r) => r.clock(p),
            N::S(s) => s.clock(p),
        }
    }
}

use std::io::Write as _;

fn main() {
    let mut args = std::env::args().skip(1);
    let scenario = args.next().unwrap_or_else(|| "usercode".into());
    let (mut edges, mut reset_edge, mut trace): (u64, u64, Option<String>) = (5_000_000, 3, None);
    let mut spec = false;
    let mut skp: Option<u32> = None;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--edges" => edges = args.next().unwrap().parse().unwrap(),
            "--reset-edge" => reset_edge = args.next().unwrap().parse().unwrap(),
            "--trace" => trace = args.next(),
            "--spec" => spec = true,
            "--skp" => skp = args.next().and_then(|v| v.parse().ok()),
            _ => panic!("unknown argument {a}"),
        }
    }
    let mk = |node: u32| {
        let make = pcievhost_scenarios::program(&scenario, node).unwrap_or_else(|| panic!("no scenario {scenario}"));
        let params = Params { node, link_width: 16, endpoint: node, disable_scrambling: 0, disable_8b10b: 0 };
        let r = Runner::new(params, make);
        if spec {
            let mut sn = SpecNode::new(r, 16);
            if let Some(k) = skp {
                sn.link.skp_interval = k;
                sn.link.f6.skp_interval = k;
            }
            N::S(Box::new(sn))
        } else { N::R(r) }
    };
    let mut n = [mk(0), mk(1)];
    let mut tr: Vec<Option<std::io::LineWriter<std::fs::File>>> = (0..2)
        .map(|k| trace.as_ref().map(|d| std::io::LineWriter::new(std::fs::File::create(format!("{d}/pvh_trace_{k}.txt")).unwrap())))
        .collect();
    let mut last = [PinsOut::default(), PinsOut::default()];
    // (before the first edge the wrappers drive idle: ElecIdleOut = ffff)
    last[0].elec_idle_out = 0xffff;
    last[1].elec_idle_out = 0xffff;
    for e in 1..=edges {
        let not_reset = e > reset_edge;
        let out0 = n[0].clock(PinsIn {
            link_in: last[1].link_out,
            elec_idle_in: last[1].elec_idle_out & 1,
            rx_detect: 0,
            not_reset,
        });
        let out1 = n[1].clock(PinsIn { link_in: last[0].link_out, elec_idle_in: out0.elec_idle_out & 1, rx_detect: 0, not_reset });
        for (k, o) in [out0, out1].iter().enumerate() {
            if let Some(w) = tr[k].as_mut() {
                let mut line = format!("O {e} {:04x}", o.elec_idle_out);
                for l in o.link_out {
                    line.push_str(&format!(" {l:03x}"));
                }
                writeln!(w, "{line}").unwrap();
            }
        }
        last = [out0, out1];
        for o in &last {
            if o.control != Control::Run {
                println!("b2b: {:?} at edge {e}", o.control);
                for (k, nn) in n.iter().enumerate() {
                    if let N::S(sn) = nn {
                        println!("spec node {k}: mode {:?} {:?} errors {:?} f6 {:?} {:?}", sn.link.mode(), sn.link.stats, sn.link.errors, sn.link.f6.stats, sn.link.f6.errors);
                    }
                }
                return;
            }
        }
    }
    println!("b2b: {edges} edges, no finish");
}
