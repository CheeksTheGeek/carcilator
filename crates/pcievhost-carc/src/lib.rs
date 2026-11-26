// SPDX-License-Identifier: GPL-3.0-or-later
//! The Rust pcieVhost as a Carcilator foreign module (PLAN.md D3): `carc/pcieVHost_foreign.v` declares
//! `(* carc_foreign = "pcievhost_carc::PcieVhostCore", carc_clock = "Clk" *) module PcieVhostCore`, and Carcilator evaluates
//! one [`PcieVhostCore`] per instance at each rising edge of its `Clk` (the wrapper's `clk_main`).
//!
//! Same behaviour as the DPI path (`carc/dpi.rs`): one `Runner::clock` per edge, the raw pins in, the raw pins out; lane
//! inversion/reversal, electrical idle forcing, the clock count and the reset state live in Rust (`pcievhost::bus`).
//!
//! Four-state boundary (PLAN.md D4): an X/Z bit on a lane input reaches the model as 0, as in the two-state oracle; every such
//! edge is counted and reported once when the instance is dropped.

use carcilator_rt::foreign::{Foreign, Init, Io};
use pcievhost::bus::{Control, Params, PinsIn, PinsOut};
use pcievhost::exec::Runner;
use std::io::Write as _;

/// Port order of `PcieVhostCore` in `carc/pcieVHost_foreign.v` (resolved by name at construction, so the SV may reorder).
struct Ports {
    link_in: [usize; 16],
    elec_idle_in: usize,
    not_reset: usize,
    link_out: [usize; 16],
    elec_idle_out: usize,
    gen2_clk_sel: usize,
}

/// One pcieVhost node.
pub struct PcieVhostCore {
    runner: Runner,
    ports: Ports,
    node: u32,
    /// `PVH_TRACE_DIR=<dir>`: `pvh_trace_<node>.txt`, one `O <edge> <ElecIdleOut> <LinkOut0..15>` line per clock (the G3 trace),
    /// line-buffered so it survives any exit path.
    trace: Option<std::io::LineWriter<std::fs::File>>,
    edges: u64,
    x_edges: u64,
    first_x_edge: Option<u64>,
    done: bool,
}

// SAFETY: `Foreign` requires `Send` because Carcilator's model context may move to another thread. Everything a node's
// `Runner` reaches through `Rc`/`RefCell` (its port, its engine, its program future and the callbacks the program registered) is
// created by and owned by this one value: no clone escapes it, so moving the value moves the whole `Rc` graph at once and no two
// threads can touch it. The Rust pcieVhost also keeps three thread-locals that stand for C process globals (the shared glibc
// `rand()` of the scenarios, the cross-node `ConfigurePcie` queue, the print mute); they are shared by all nodes of a simulation,
// so a simulation must stay on one thread for its whole run (moving it between edges would reset them). Confirmed by the
// Carcilator session (2026-11-26): the generated main() builds the model, its Context and every foreign instance inside one
// simulation thread at time 0 and runs the whole simulation there (carc-codegen-native design.rs, fn main); `Send` is only in
// the bound because the interpreter's launchers move a Context into their thread BEFORE any instance exists. If multithreaded
// evaluation lands, the cross-node state must move into a shared object handed to each instance at construction (e.g. an Arc
// in a OnceLock keyed by the design) instead of thread-locals.
unsafe impl Send for PcieVhostCore {}

fn idx(init: &Init<'_>, out: bool, name: &str) -> usize {
    let r = if out { init.output_index(name) } else { init.input_index(name) };
    r.unwrap_or_else(|| panic!("pcievhost: PcieVhostCore has no {} port `{name}`", if out { "output" } else { "input" }))
}

impl Foreign for PcieVhostCore {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let p = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let node = p("NodeNum", 8) as u32;
        let params = Params {
            node,
            link_width: p("LinkWidth", 16) as u32,
            endpoint: p("EndPoint", 0) as u32,
            disable_scrambling: p("DisableScrambling", 0) as u32,
            disable_8b10b: p("Disable8b10b", 0) as u32,
        };
        let scenario = init.plusarg("PVH_SCENARIO=").unwrap_or("usercode");
        let Some(make) = pcievhost_scenarios::program(scenario, node) else {
            panic!("pcievhost: no scenario '{scenario}' for node {node} (see pcievhost_scenarios::names())");
        };
        let ports = Ports {
            link_in: std::array::from_fn(|k| idx(init, false, &format!("LinkIn{k}"))),
            elec_idle_in: idx(init, false, "ElecIdleIn"),
            not_reset: idx(init, false, "notReset"),
            link_out: std::array::from_fn(|k| idx(init, true, &format!("LinkOut{k}"))),
            elec_idle_out: idx(init, true, "ElecIdleOut"),
            gen2_clk_sel: idx(init, true, "Gen2ClkSel"),
        };
        let trace = std::env::var_os("PVH_TRACE_DIR").map(|d| {
            let p = std::path::Path::new(&d).join(format!("pvh_trace_{node}.txt"));
            std::io::LineWriter::new(std::fs::File::create(&p).expect("pvh trace file"))
        });
        PcieVhostCore {
            runner: Runner::new(params, make),
            ports,
            node,
            trace,
            edges: 0,
            x_edges: 0,
            first_x_edge: None,
            done: false,
        }
    }

    /// Time-0 outputs: the original wrapper's `initial` values (OutBus = 0, ElecIdleOut = 16'hffff, Gen2ClkSel = 0).
    fn reset(&mut self, io: &mut Io<'_>) {
        for &o in &self.ports.link_out {
            io.set_output(o, 0);
        }
        io.set_output(self.ports.elec_idle_out, 0xffff);
        io.set_output(self.ports.gen2_clk_sel, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            return;
        }
        let ps = &self.ports;
        let mut pins = PinsIn { not_reset: io.input_u64(ps.not_reset) & 1 != 0, ..Default::default() };
        let mut any_x = false;
        for (k, lane) in pins.link_in.iter_mut().enumerate() {
            *lane = (io.input_u64(ps.link_in[k]) & 0x3ff) as u16;
            any_x |= io.input_has_x(ps.link_in[k]);
        }
        // (the Verilator wrapper's ElecIdleIn is one bit: LINK_STATE reads it zero-extended)
        pins.elec_idle_in = (io.input_u64(ps.elec_idle_in) & 0xffff) as u16;
        if any_x && pins.not_reset {
            self.x_edges += 1;
            self.first_x_edge.get_or_insert(self.edges);
        }
        self.edges += 1;

        let out: PinsOut = self.runner.clock(pins);

        if let Some(w) = self.trace.as_mut() {
            let mut line = format!("O {} {:04x}", self.edges, out.elec_idle_out);
            for l in out.link_out {
                line.push_str(&format!(" {l:03x}"));
            }
            let _ = writeln!(w, "{line}");
        }
        for (k, &o) in ps.link_out.iter().enumerate() {
            io.set_output(o, u64::from(out.link_out[k]));
        }
        io.set_output(ps.elec_idle_out, u64::from(out.elec_idle_out));
        io.set_output(ps.gen2_clk_sel, u64::from(out.gen2_clk_sel));
        match out.control {
            Control::Run => {}
            Control::Stop => io.stop(),
            Control::Finish => {
                self.done = true;
                io.finish()
            }
            Control::Fatal => {
                self.done = true;
                io.fatal(&format!("pcievhost: node {} PVH_FATAL", self.node))
            }
        }
    }
}

impl Drop for PcieVhostCore {
    fn drop(&mut self) {
        if self.x_edges > 0 {
            eprintln!(
                "pcievhost: node {}: {} clock edge(s) with an unknown (X/Z) lane input, the first at edge {} (read as 0)",
                self.node,
                self.x_edges,
                self.first_x_edge.unwrap_or(0)
            );
        }
    }
}
