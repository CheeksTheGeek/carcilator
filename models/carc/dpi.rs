// SPDX-License-Identifier: GPL-3.0-or-later
//! Carcilator DPI glue of the Rust pcieVhost (`carc/pcieVHost.v` calls these). Carcilator copies this file into the generated
//! model crate; `--rust-dep pcievhost=...` and `--rust-dep pcievhost_scenarios=...` make the model crates visible to it.
//!
//! One registry of nodes (the only global of the model side): `pvh_init` creates node `n` with the program of the
//! `+PVH_SCENARIO=<name>` scenario, `pvh_clock` steps it one `clk_main` edge.
//!
//! Four-state boundary: an unknown (X/Z) bit on a lane input reaches the model as 0, as in the two-state oracle; every such
//! edge is counted and reported once at exit per node (`PLAN.md` D4: an X at the pins is a protocol error of the partner).

use carcilator_rt::native::bitvec::BitVec;
use pcievhost::bus::{Control, Params, PinsIn};
use pcievhost::exec::Runner;
use std::cell::RefCell;

struct Node {
    runner: Runner,
    /// `PVH_TRACE_DIR=<dir>`: `pvh_trace_<node>.txt` with one `O <edge> <ElecIdleOut> <LinkOut0..15>` line per clock (the
    /// oracle's falling-edge record: the outputs this edge drove), line-buffered so it survives any exit path.
    trace: Option<std::io::LineWriter<std::fs::File>>,
    x_edges: u64,
    first_x_edge: Option<u64>,
    edges: u64,
}

impl Drop for Node {
    fn drop(&mut self) {
        if self.x_edges > 0 {
            eprintln!(
                "pcievhost: node {}: {} clock edge(s) with an unknown (X/Z) lane input, the first at edge {} (read as 0)",
                self.runner.node(),
                self.x_edges,
                self.first_x_edge.unwrap_or(0)
            );
        }
    }
}

thread_local! {
    static NODES: RefCell<Vec<Option<Node>>> = const { RefCell::new(Vec::new()) };
}

fn known_bits(v: &BitVec, width: u32) -> (u64, bool) {
    let val = v.val_plane().first().copied().unwrap_or(0);
    let unk = v.unk_plane().first().copied().unwrap_or(0);
    let mask = if width >= 64 { u64::MAX } else { (1u64 << width) - 1 };
    (val & !unk & mask, unk & mask != 0)
}

/// `initial`: create node `node` running scenario `scenario`.
pub fn pvh_init(node: i32, lanes: i32, ep: i32, disable_scrambling: i32, disable_8b10b: i32, scenario: &str) {
    let params = Params {
        node: node as u32,
        link_width: lanes as u32,
        endpoint: ep as u32,
        disable_scrambling: disable_scrambling as u32,
        disable_8b10b: disable_8b10b as u32,
    };
    let Some(make) = pcievhost_scenarios::program(scenario, node as u32) else {
        panic!("pcievhost: no scenario '{scenario}' for node {node} (see pcievhost_scenarios::names())");
    };
    let runner = Runner::new(params, make);
    NODES.with(|n| {
        let mut n = n.borrow_mut();
        let i = node as usize;
        if n.len() <= i {
            n.resize_with(i + 1, || None);
        }
        let trace = std::env::var_os("PVH_TRACE_DIR").map(|d| {
            let p = std::path::Path::new(&d).join(format!("pvh_trace_{node}.txt"));
            std::io::LineWriter::new(std::fs::File::create(&p).expect("pvh trace file"))
        });
        n[i] = Some(Node { runner, trace, x_edges: 0, first_x_edge: None, edges: 0 });
    });
}

/// One `clk_main` rising edge of node `node`. Returns 0 run, 1 `$stop`, 2 `$finish`, 3 fatal.
#[allow(clippy::too_many_arguments)]
pub fn pvh_clock(
    node: i32,
    link_in: &BitVec,
    elec_idle_in: &BitVec,
    rx_detect: &BitVec,
    not_reset: bool,
    link_out: &mut BitVec,
    elec_idle_out: &mut BitVec,
    gen2_sel: &mut bool,
) -> i32 {
    NODES.with(|n| {
        let mut n = n.borrow_mut();
        let nd = n.get_mut(node as usize).and_then(Option::as_mut).expect("pvh_clock before pvh_init");
        let mut pins = PinsIn { not_reset, ..Default::default() };
        let mut any_x = false;
        for (k, lane) in pins.link_in.iter_mut().enumerate() {
            let (v, x) = known_bits(&link_in.sel(10 * k as i64, 10), 10);
            *lane = v as u16;
            any_x |= x;
        }
        pins.elec_idle_in = known_bits(elec_idle_in, 16).0 as u16;
        pins.rx_detect = known_bits(rx_detect, 16).0 as u16;
        if any_x && not_reset {
            nd.x_edges += 1;
            nd.first_x_edge.get_or_insert(nd.edges);
        }
        nd.edges += 1;
        let out = nd.runner.clock(pins);
        if let Some(w) = nd.trace.as_mut() {
            use std::io::Write as _;
            let mut line = format!("O {} {:04x}", nd.edges, out.elec_idle_out);
            for l in out.link_out {
                line.push_str(&format!(" {l:03x}"));
            }
            let _ = writeln!(w, "{line}");
        }
        let mut v = BitVec::zero(160);
        for (k, o) in out.link_out.iter().enumerate() {
            v.set_slice(10 * k as i64, &BitVec::from_u64(10, u64::from(*o)));
        }
        *link_out = v;
        *elec_idle_out = BitVec::from_u64(16, u64::from(out.elec_idle_out));
        *gen2_sel = out.gen2_clk_sel;
        match out.control {
            Control::Run => 0,
            Control::Stop => 1,
            Control::Finish => 2,
            Control::Fatal => 3,
        }
    })
}
