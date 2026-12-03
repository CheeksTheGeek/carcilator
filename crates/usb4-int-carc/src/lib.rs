// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 integration environment (`usb4-int`: Routers over `usb4-ll` Ports, the Connection Manager, the tunnel traffic, both rule checkers) as a Carcilator foreign module.
//!
//! `Usb4IntEnv` is CLOCKED (`carc_clock = "clk"`). The testbench (`rtl/usb4_int/tb_usb4_int.sv`) gives it a 1 MHz clock and a reset; the first evaluation after reset runs the whole
//! scenario (the Rust environment steps its Domain in 1 us units of simulated time, the Ports in line units), the following evaluation prints the result and ends the simulation.
//! The simulated time of the scenario is reported (`sim_us`); the simulator's own clock only paces the module.
//!
//! Parameters (`longint`): `SCEN` (0: the four Router scenario of `docs/ref/usb4/README.md` section 12 over the Logical Layer, 1: the short chain with PCIe + USB3 tunnels, 2: the
//! same with CLx and idle gaps, 3: the Inter-Domain handshake of two Host Routers over one Link, 4: Host Router Reset (HRR, 500 ms) over a Link, 5: Time Posting of 10 s over a
//! Link), `GEN4`, `RSFEC`, `TSCALE`, `PKTS`, `GAP_US`, `DEVS` (Device Routers of SCEN 1 / 2). Plusargs: `+U4I_SEED=n`, `+U4I_LLFAULT=n` (a `usb4_ll::port::fault` id for the DFP Port
//! of Link 0), `+U4I_TFAULT=n` (a traffic defect of `usb4-carc`), `+U4I_NFAULT=n` (a Host Interface register defect, SCEN 4), `+U4I_RFAULT=n` (1: a Router that never applies a
//! Post Time, SCEN 5), `+U4I_QUIET`.
//!
//! Output: `USB4INT VIOLATION [<instance>] <rule id> ...` (at most 40), then `USB4INT E2E PASS [<instance>] <counters>` or `USB4INT E2E FAIL [<instance>]: <reason>` and
//! `USB4INT RULES [<instance>] <sorted ids>`, then `$finish`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use usb4_int::scen::{self, Outcome};

pub struct Usb4IntEnv {
    inst: String,
    scen: i64,
    opts: usb4_int::env::Opts,
    devs: usize,
    quiet: bool,
    out: Option<Outcome>,
    printed: bool,
    in_rst: usize,
    out_done: usize,
}

impl Foreign for Usb4IntEnv {
    const CLOCKED: bool = true;

    #[allow(clippy::field_reassign_with_default)]
    fn new(init: &Init<'_>) -> Self {
        let pi = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let mut o = usb4_int::env::Opts::default();
        o.gen4 = pi("GEN4", 0) != 0;
        o.rsfec = pi("RSFEC", 1) != 0;
        o.tscale = pi("TSCALE", 20) as u64;
        o.pkts = pi("PKTS", 24) as u32;
        o.gap_us = pi("GAP_US", 0) as u64;
        o.clx = pi("SCEN", 0) == 2;
        o.seed = init.plusarg("U4I_SEED=").and_then(|v| v.parse().ok()).unwrap_or(1);
        o.llfault = init.plusarg("U4I_LLFAULT=").and_then(|v| v.parse().ok()).unwrap_or(0);
        o.tfault = init.plusarg("U4I_TFAULT=").and_then(|v| v.parse().ok()).unwrap_or(0);
        o.nfault = init.plusarg("U4I_NFAULT=").and_then(|v| v.parse().ok()).unwrap_or(0);
        o.rfault = init.plusarg("U4I_RFAULT=").and_then(|v| v.parse().ok()).unwrap_or(0);
        if o.clx {
            o.traffic_ms = 80;
        }
        Usb4IntEnv {
            inst: init.instance.to_string(),
            scen: pi("SCEN", 0),
            opts: o,
            devs: pi("DEVS", 2) as usize,
            quiet: init.test_plusarg("U4I_QUIET"),
            out: None,
            printed: false,
            in_rst: init.input_index("rst_n").expect("usb4-int-carc: no input rst_n"),
            out_done: init.output_index("done").expect("usb4-int-carc: no output done"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.out_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.printed {
            io.set_output(self.out_done, 1);
            return;
        }
        if io.input_has_x(self.in_rst) || io.input_u64(self.in_rst) & 1 == 0 {
            io.set_output(self.out_done, 0);
            return;
        }
        if self.out.is_none() {
            self.out = Some(scen::run(self.scen, &self.opts, self.devs));
            return;
        }
        let o = self.out.take().unwrap();
        if !self.quiet {
            for l in o.violations.iter().take(40) {
                io.print(&format!("USB4INT VIOLATION [{}] {l}\n", self.inst));
            }
        }
        match &o.fail {
            None => io.print(&format!("USB4INT E2E PASS [{}] {}\n", self.inst, o.counters)),
            Some(f) => io.print(&format!("USB4INT E2E FAIL [{}]: {f} ({})\n", self.inst, o.counters)),
        }
        io.print(&format!("USB4INT RULES [{}] {}\n", self.inst, o.rules.join(" ")));
        self.printed = true;
        io.set_output(self.out_done, 1);
        io.finish();
    }
}
