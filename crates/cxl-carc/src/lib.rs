// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The CXL host port (root port / Downstream Port) as a Carcilator foreign module.
//!
//! `CxlHost` is CLOCKED (`carc_clock = "clk"`): on each rising edge it takes the beat the RTL device put on the Flex Bus link interface, steps the host port model
//! (`cxl::port::Port`: Flex Bus training, ARB/MUX, the CXL.cachemem link layer of the negotiated flit mode, CXL.io), feeds every checker of the `cxl` crate (the monitor
//! sees both directions) and drives the next beat. The link interface is defined in `cxl::mon` (one 32-bit beat per clock per direction: `v`, `k`, `s`, `d`).
//!
//! Parameters: `CAPS` (the host's Flex Bus Phase 1 advertisement, 24 bits), `PCIE_FLIT` (PCIe Flit mode was negotiated by the PCIe training), `SPEED` (target link speed in
//! units of 0.1 GT/s), `HOSTKIND` / `DEVKIND` (Table 6-12 component kinds), `WATCH` (watchdog, clocks), `SETTLE` (clocks to run after the first violation), `PROG`
//! (scenario program number, see `scenario.rs`), `SEED`. Plusargs: `+CXL_QUIET` (do not print each violation), `+CXL_CORRUPT_UP=n,m` / `+CXL_CORRUPT_DN=n,m` (corrupt the
//! n-th 68B cachemem frame of a direction).
//!
//! Output lines: `CXL VIOLATION [<instance>] <id> <Name> t=<ps> ps: <message>` (at most 40), then `CXL E2E PASS [<instance>] <counters>` or `CXL E2E FAIL [<instance>]: <reason>`
//! followed by `CXL RULES [<instance>] <sorted ids>`, then `$finish`. Every output is set on every evaluation (docs/ref/carcilator-findings.md 6); an `X` on an input is read as idle.

use carcilator_rt::foreign::{Foreign, Init, Io};
use cxl::flex::*;
use cxl::mon::Beat;
use cxl::port::*;

mod scenario;
mod stack;
mod swtop;
use scenario::Scenario;
pub use swtop::CxlSwitch;

const PRINT_LIMIT: usize = 40;

pub struct CxlHost {
    clk_ps: u64,
    rst: usize,
    rx_v: usize,
    rx_k: usize,
    rx_s: usize,
    rx_d: usize,
    tx_v: usize,
    tx_k: usize,
    tx_s: usize,
    tx_d: usize,
    side: HostSide,
    scen: Scenario,
    cycles: u64,
    watch: u64,
    settle: u64,
    first_violation_at: Option<u64>,
    /// `+CXL_LINGER=n`: the verdict is printed n clocks after the scenario finished (a rule about silence needs time to elapse, CXL-DL9).
    linger: u64,
    fin_at: Option<u64>,
    printed: usize,
    quiet: bool,
    report: bool,
    done: bool,
    instance: String,
    role: Dir,
    /// Viral stimulus (ps) of the host (Downstream) and device (Upstream) agent, and whether it was applied.
    viral: [Option<u64>; 2],
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("cxl_host: no input {n}"))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("cxl_host: no output {n}"))
}

fn list(s: Option<&str>) -> std::collections::HashSet<u64> {
    s.map(|v| v.split(',').filter_map(|x| x.trim().parse::<u64>().ok()).collect()).unwrap_or_default()
}

impl Foreign for CxlHost {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let caps = init.param_int("CAPS").unwrap_or(0) as u32;
        let pcie_flit = init.param_int("PCIE_FLIT").unwrap_or(0) != 0;
        let speed = init.param_int("SPEED").unwrap_or(320) as u16;
        let hk = match init.param_int("HOSTKIND").unwrap_or(0) {
            1 => DpKind::HostErch,
            2 => DpKind::SwitchDp,
            _ => DpKind::HostVh,
        };
        let dk = match init.param_int("DEVKIND").unwrap_or(0) {
            1 => UpKind::EndpointErcd,
            2 => UpKind::SwitchUp,
            _ => UpKind::EndpointVh,
        };
        let ctx = Ctx { dp: hk, up: dk, pcie_flit, speed_x10: speed, ..Ctx::default() };
        let role = if init.param_int("ROLE").unwrap_or(0) != 0 { Dir::Up } else { Dir::Dn };
        let mut cfg = PortCfg::new(role, caps, ctx);
        // `+CXL_IDE=contain|skid`: link IDE for CXL.cachemem in 68B Flit mode on both ends (`+CXL_IDE_REFRESH=n`: a key refresh after n cachemem frames)
        cfg.ide = match init.plusarg("CXL_IDE=") {
            Some("contain") => Some(cxl::ide::IdeMode::Containment),
            Some("skid") => Some(cxl::ide::IdeMode::Skid),
            _ => None,
        };
        let fault = init.plusarg(if role == Dir::Dn { "CXL_FAULT_DN=" } else { "CXL_FAULT_UP=" });
        let prog = init.plusarg("CXL_PROG=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(init.param_int("PROG").unwrap_or(0) as u32);
        let seed = init.plusarg("SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(init.param_int("SEED").unwrap_or(1) as u64);
        let mut scen = Scenario::new(prog, seed);
        scen.set_devtype(init.plusarg("CXL_DEVTYPE=").and_then(|v| v.parse::<u8>().ok()).unwrap_or(2));
        if let Some(f) = fault {
            for n in f.split(',') {
                let known = cxl::faults::apply_cfg(n, &mut cfg) | cxl::faults::NAMES.contains(&n) | scen.arm(n);
                assert!(known, "unknown CXL fault {n}");
            }
        }
        let mut side = HostSide::new(cfg);
        side.port.pf.ide_refresh_after = init.plusarg("CXL_IDE_REFRESH=").and_then(|v| v.parse().ok());
        if let Some(f) = fault {
            for n in f.split(',') {
                cxl::faults::apply_port(n, &mut side.port);
            }
        }
        // frame corruption is applied by the host side only (the monitor of that side is told which frames are corrupt)
        if let (Dir::Dn, Some(h)) = (role, init.plusarg("CXL_HOLD=").and_then(|v| v.parse::<u64>().ok())) {
            side.port.pf.hold_ps = h;
        }
        if role == Dir::Dn {
            side.corrupt_up = list(init.plusarg("CXL_CORRUPT_UP="));
            side.corrupt_dn = list(init.plusarg("CXL_CORRUPT_DN="));
            side.corrupt_hard_up = list(init.plusarg("CXL_HARD_UP="));
            side.corrupt_hard_dn = list(init.plusarg("CXL_HARD_DN="));
        }
        CxlHost {
            clk_ps: init.param_int("CLK_PS").unwrap_or(1000) as u64,
            rst: idx_in(init, "rst_n"),
            rx_v: idx_in(init, "rx_v"),
            rx_k: idx_in(init, "rx_k"),
            rx_s: idx_in(init, "rx_s"),
            rx_d: idx_in(init, "rx_d"),
            tx_v: idx_out(init, "tx_v"),
            tx_k: idx_out(init, "tx_k"),
            tx_s: idx_out(init, "tx_s"),
            tx_d: idx_out(init, "tx_d"),
            side,
            scen,
            cycles: 0,
            watch: init.param_int("WATCH").unwrap_or(200_000) as u64,
            settle: init.param_int("SETTLE").unwrap_or(4000) as u64,
            first_violation_at: None,
            linger: init.plusarg("CXL_LINGER=").and_then(|v| v.parse().ok()).unwrap_or(0),
            fin_at: None,
            printed: 0,
            quiet: init.test_plusarg("CXL_QUIET") || init.param_int("REPORT").unwrap_or(1) == 0,
            report: init.param_int("REPORT").unwrap_or(1) != 0,
            done: false,
            instance: init.instance.to_string(),
            role,
            viral: [init.plusarg("CXL_VIRAL_DN=").and_then(|v| v.parse().ok()), init.plusarg("CXL_VIRAL_UP=").and_then(|v| v.parse().ok())],
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io, Beat::IDLE);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if self.done {
            self.drive(io, Beat::IDLE);
            return;
        }
        let x = io.input_has_x(self.rx_v) || io.input_has_x(self.rx_k) || io.input_has_x(self.rx_s) || io.input_has_x(self.rx_d);
        let rst_ok = !io.input_has_x(self.rst) && io.input_u64(self.rst) & 1 != 0;
        let rx = if x || !rst_ok { Beat::IDLE } else { Beat { v: io.input_u64(self.rx_v) & 1 != 0, k: (io.input_u64(self.rx_k) & 3) as u8, s: io.input_u64(self.rx_s) & 1 != 0, d: io.input_u64(self.rx_d) as u32 } };
        if !rst_ok {
            self.drive(io, Beat::IDLE);
            return;
        }
        self.cycles += 1;
        let now = io.time();
        for (i, d) in [Dir::Dn, Dir::Up].into_iter().enumerate() {
            if self.viral[i].is_some_and(|t| now >= t) {
                self.viral[i] = None;
                // the agent of this direction detects viral: its link layer raises it; the monitor of the host instance is told about both agents
                if self.role == d {
                    self.side.port.ll68.raise_viral();
                }
                if self.role == Dir::Dn {
                    self.side.mon.ll.feed(cxl::llchk::LlEv::Viral(d));
                }
            }
        }
        let tx = self.side.step(rx, now);
        self.scen.step(&mut self.side, now);
        self.drive(io, tx);
        let nv = self.side.mon.violations().len();
        if self.first_violation_at.is_none() && nv > 0 {
            self.first_violation_at = Some(self.cycles);
        }
        if !self.quiet {
            let v = self.side.mon.violations();
            while self.printed < v.len().min(PRINT_LIMIT) {
                let (r, t, m) = &v[self.printed];
                io.print(&format!("CXL VIOLATION [{}] {} {:?} t={} ps: {}\n", self.instance, r.id(), r, t, m));
                self.printed += 1;
            }
        }
        let end_violation = self.first_violation_at.is_some_and(|c| self.cycles >= c + self.settle);
        if self.scen.finished() && self.fin_at.is_none() {
            self.fin_at = Some(self.cycles);
        }
        let end_fin = self.fin_at.is_some_and(|c| self.cycles >= c + self.linger);
        if self.report && (end_fin || end_violation || self.cycles >= self.watch) {
            self.finish(io, end_violation);
        }
    }
}

impl CxlHost {
    fn drive(&self, io: &mut Io<'_>, b: Beat) {
        io.set_output(self.tx_v, u64::from(b.v));
        io.set_output(self.tx_k, u64::from(b.k));
        io.set_output(self.tx_s, u64::from(b.s));
        io.set_output(self.tx_d, u64::from(b.d));
    }

    fn finish(&mut self, io: &mut Io<'_>, violated: bool) {
        self.done = true;
        let ids = self.side.mon.ids();
        let inst = self.instance.clone();
        let ok = ids.is_empty() && self.scen.finished() && self.scen.ok();
        if ok {
            io.print(&format!("CXL E2E PASS [{inst}] {}\n", self.scen.counters(&self.side)));
        } else {
            let why = if !ids.is_empty() {
                "rule violations".to_string()
            } else if !self.scen.finished() {
                format!("watchdog after {} clocks: {}", self.cycles, self.scen.status(&self.side))
            } else {
                format!("scenario failed: {}", self.scen.status(&self.side))
            };
            let _ = violated;
            io.print(&format!("CXL E2E FAIL [{inst}]: {why} || {} || {}\n", self.scen.status(&self.side), self.scen.counters(&self.side)));
        }
        io.print(&format!("CXL RULES [{inst}] {}\n", ids.join(" ")));
        let _ = self.clk_ps;
        io.finish();
    }
}

#[cfg(test)]
mod tests;
