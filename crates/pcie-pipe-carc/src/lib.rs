// SPDX-License-Identifier: GPL-3.0-or-later
//! The PIPE PHY model as a Carcilator foreign module (`tools/pipe/gen_shell.py` writes the SystemVerilog shell that declares it).
//!
//! `PipePhyCore` is evaluated at each rising edge of `pclk`: the MAC's PIPE outputs of the previous edge are its inputs, the PHY's
//! registered outputs the model returns go to its outputs (applied like non-blocking assignments), and the PIPE checker watches
//! every lane (`+PIPE_CHECK=0` turns it off). Ports are named `<signal>_<lane>`; the per-lane port set is the MAC side of
//! Rev 7.1 Tables 6-1..6-22 (PCIe mode, original architecture); see `tools/pipe/gen_shell.py`.
//!
//! Plusargs: `+PIPE_PHY_FAULT=<name>` (a PHY misbehaviour for the checker's fault runs, see [`phy_fault`]), `+PIPE_SKP_ADJUST=<-1|1>`
//! (elastic buffer removes/adds one SKP per SKP ordered set), `+PIPE_STOP_ON_VIOLATION=0` (keep running after the first violation).
//! Four-state boundary (PLAN.md D4): an X/Z on a control input (reset, power, rate, idle, detect, valid, standby) is reported as
//! `PIPE X-CHECK` and counted as a violation, never read as 0 silently.

use carcilator_rt::foreign::{Foreign, Init, Io};
use pcie_pipe::partner;
use pcie_pipe::phy::{Phy, PhyCfg, PhyFaults};
use pcie_pipe::pipe::{MacSigs, PhySigs};
use pcie_pipe::rules::{CheckCfg, Checker};

struct LanePorts {
    tx_data: usize,
    tx_data_k: usize,
    tx_data_valid: usize,
    tx_elec_idle: usize,
    tx_detect_rx: usize,
    tx_compliance: usize,
    power_down: usize,
    rate: usize,
    width: usize,
    pclk_rate: usize,
    rx_standby: usize,
    rx_termination: usize,
    m2p: usize,
    pclk_change_ack: usize,
    // outputs
    rx_data: usize,
    rx_data_k: usize,
    rx_valid: usize,
    rx_data_valid: usize,
    rx_status: usize,
    rx_elec_idle: usize,
    phy_status: usize,
    rx_standby_status: usize,
    p2m: usize,
    pclk_change_ok: usize,
}

pub struct PipePhyCore {
    phy: Phy,
    chk: Vec<Checker>,
    check: bool,
    stop_on_violation: bool,
    last: Vec<PhySigs>,
    reset_n: usize,
    out_violations: usize,
    out_edges: usize,
    lanes: Vec<LanePorts>,
    edges: u64,
    reported: usize,
    x_reports: u64,
    stop_at: Option<u64>,
    pub violations: Vec<String>,
}

// SAFETY: see crates/pcievhost-carc/src/lib.rs: the model owns its whole Rc graph (the partner's Runner) and a simulation runs on
// one thread for its whole life.
unsafe impl Send for PipePhyCore {}

fn idx(init: &Init<'_>, out: bool, name: &str) -> usize {
    let r = if out { init.output_index(name) } else { init.input_index(name) };
    r.unwrap_or_else(|| panic!("pcie-pipe-carc: PipePhyCore has no {} port `{name}`", if out { "output" } else { "input" }))
}

/// The PHY faults of the fault matrix by name (`+PIPE_PHY_FAULT=<name>`).
pub fn phy_fault(name: &str, f: &mut PhyFaults) -> bool {
    match name {
        "no_phystatus_rate" => f.no_phystatus_rate = true,
        "phystatus_two_cycles" => f.phystatus_two_cycles = true,
        "spurious_phystatus" => f.spurious_phystatus_at = Some(1000),
        "rxdv_without_rxvalid" => f.rxdv_without_rxvalid = true,
        "detect_bad_rxstatus" => f.detect_bad_rxstatus = true,
        "rxvalid_in_idle" => f.rxvalid_in_idle = true,
        "no_write_ack" => f.no_write_ack = true,
        "skp_status_two_cycles" => f.skp_status_two_cycles = true,
        "standby_status_stuck" => f.standby_status_stuck = true,
        "spurious_write_ack" => f.spurious_write_ack_at = Some(1000),
        "rxdv_wrong_rate" => f.rxdv_wrong_rate = true,
        _ => return false,
    }
    true
}

impl Foreign for PipePhyCore {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let p = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let lanes = p("Lanes", 1) as usize;
        let pclk_mhz = p("PclkMHz", 500) as u32;
        let max_rate = p("MaxRate", 1) as u8;
        let pclk_input = p("PclkInput", 1) != 0;
        let mut cfg = PhyCfg::new(lanes, pclk_mhz);
        cfg.max_rate = max_rate;
        cfg.pclk_input = pclk_input;
        if let Some(a) = init.plusarg("PIPE_SKP_ADJUST=") {
            cfg.skp_adjust = a.parse().unwrap_or(0);
        }
        if let Some(f) = init.plusarg("PIPE_PHY_FAULT=") {
            assert!(phy_fault(f, &mut cfg.faults), "pcie-pipe-carc: unknown +PIPE_PHY_FAULT={f}");
        }
        let lp: Vec<LanePorts> = (0..lanes)
            .map(|l| {
                let i = |n: &str| idx(init, false, &format!("{n}_{l}"));
                let o = |n: &str| idx(init, true, &format!("{n}_{l}"));
                LanePorts {
                    tx_data: i("tx_data"),
                    tx_data_k: i("tx_data_k"),
                    tx_data_valid: i("tx_data_valid"),
                    tx_elec_idle: i("tx_elec_idle"),
                    tx_detect_rx: i("tx_detect_rx"),
                    tx_compliance: i("tx_compliance"),
                    power_down: i("power_down"),
                    rate: i("rate"),
                    width: i("width"),
                    pclk_rate: i("pclk_rate"),
                    rx_standby: i("rx_standby"),
                    rx_termination: i("rx_termination"),
                    m2p: i("m2p_message_bus"),
                    pclk_change_ack: i("pclk_change_ack"),
                    rx_data: o("rx_data"),
                    rx_data_k: o("rx_data_k"),
                    rx_valid: o("rx_valid"),
                    rx_data_valid: o("rx_data_valid"),
                    rx_status: o("rx_status"),
                    rx_elec_idle: o("rx_elec_idle"),
                    phy_status: o("phy_status"),
                    rx_standby_status: o("rx_standby_status"),
                    p2m: o("p2m_message_bus"),
                    pclk_change_ok: o("pclk_change_ok"),
                }
            })
            .collect();
        let partner = partner::endpoint(1, lanes as u32, max_rate >= 1);
        PipePhyCore {
            phy: Phy::new(cfg, partner),
            chk: (0..lanes).map(|l| Checker::new(CheckCfg::new(pclk_mhz, max_rate, l))).collect(),
            check: init.plusarg("PIPE_CHECK=") != Some("0"),
            stop_on_violation: init.plusarg("PIPE_STOP_ON_VIOLATION=") != Some("0"),
            last: vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; lanes],
            reset_n: idx(init, false, "reset_n"),
            out_violations: idx(init, true, "chk_violations"),
            out_edges: idx(init, true, "chk_edges"),
            lanes: lp,
            edges: 0,
            reported: 0,
            x_reports: 0,
            stop_at: None,
            violations: Vec::new(),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        for (l, ports) in self.lanes.iter().enumerate() {
            Self::drive(io, ports, &self.last[l]);
        }
        io.set_output(self.out_violations, 0);
        io.set_output(self.out_edges, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.edges += 1;
        let reset_n = io.input_u64(self.reset_n) & 1 != 0;
        let mut x_here: Vec<String> = Vec::new();
        let mut mac: Vec<MacSigs> = Vec::with_capacity(self.lanes.len());
        for (l, p) in self.lanes.iter().enumerate() {
            let b = |i: usize| io.input_u64(i) & 1 != 0;
            let valid = b(p.tx_data_valid);
            if reset_n {
                for (name, i) in [
                    ("power_down", p.power_down),
                    ("rate", p.rate),
                    ("tx_elec_idle", p.tx_elec_idle),
                    ("tx_detect_rx", p.tx_detect_rx),
                    ("tx_data_valid", p.tx_data_valid),
                    ("rx_standby", p.rx_standby),
                ] {
                    if io.input_has_x(i) {
                        x_here.push(format!("{name}_{l}"));
                    }
                }
                if valid && io.input_has_x(p.tx_data) {
                    x_here.push(format!("tx_data_{l}"));
                }
            }
            mac.push(MacSigs {
                reset_n,
                power_down: (io.input_u64(p.power_down) & 0xf) as u8,
                rate: (io.input_u64(p.rate) & 0xf) as u8,
                width: (io.input_u64(p.width) & 7) as u8,
                pclk_rate: (io.input_u64(p.pclk_rate) & 0x1f) as u8,
                tx_data: io.input_u64(p.tx_data) as u32,
                tx_data_k: (io.input_u64(p.tx_data_k) & 0xf) as u8,
                tx_data_valid: valid,
                tx_elec_idle: b(p.tx_elec_idle),
                tx_detect_rx: b(p.tx_detect_rx),
                tx_compliance: b(p.tx_compliance),
                rx_standby: b(p.rx_standby),
                rx_termination: b(p.rx_termination),
                tx_start_block: false,
                tx_sync_header: 0,
                m2p: (io.input_u64(p.m2p) & 0xff) as u8,
                pclk_change_ack: b(p.pclk_change_ack),
            });
        }
        if !x_here.is_empty() && self.check {
            for n in &x_here {
                if self.x_reports < 20 {
                    io.print(&format!("PIPE X-CHECK: X/Z on MAC output {n} at PCLK edge {}\n", self.edges));
                }
                self.x_reports += 1;
            }
        }
        // the wires of this cycle: the MAC's registered outputs and the PHY's registered outputs (both from the previous edge)
        if self.check {
            for (l, c) in self.chk.iter_mut().enumerate() {
                c.step(&mac[l], &self.last[l]);
            }
            let total: usize = self.chk.iter().map(|c| c.violations.len()).sum();
            if total > self.reported {
                let all: Vec<_> = self.chk.iter().flat_map(|c| c.violations.iter()).collect();
                for v in all.iter().skip(self.reported) {
                    io.print(&format!("{v}\n"));
                }
                self.reported = total;
                if self.stop_on_violation && self.stop_at.is_none() {
                    self.stop_at = Some(self.edges + 200);
                }
            }
        }
        self.last = self.phy.tick(&mac);
        for (l, p) in self.lanes.iter().enumerate() {
            Self::drive(io, p, &self.last[l]);
        }
        io.set_output(self.out_violations, self.reported as u64 + self.x_reports);
        io.set_output(self.out_edges, self.edges);
        if self.stop_at.is_some_and(|t| self.edges >= t) {
            io.finish();
        }
    }
}

impl PipePhyCore {
    fn drive(io: &mut Io<'_>, p: &LanePorts, s: &PhySigs) {
        io.set_output(p.rx_data, u64::from(s.rx_data));
        io.set_output(p.rx_data_k, u64::from(s.rx_data_k));
        io.set_output(p.rx_valid, u64::from(s.rx_valid));
        io.set_output(p.rx_data_valid, u64::from(s.rx_data_valid));
        io.set_output(p.rx_status, u64::from(s.rx_status));
        io.set_output(p.rx_elec_idle, u64::from(s.rx_elec_idle));
        io.set_output(p.phy_status, u64::from(s.phy_status));
        io.set_output(p.rx_standby_status, u64::from(s.rx_standby_status));
        io.set_output(p.p2m, u64::from(s.p2m));
        io.set_output(p.pclk_change_ok, u64::from(s.pclk_change_ok));
    }
}

impl Drop for PipePhyCore {
    fn drop(&mut self) {
        if self.check {
            let n: usize = self.chk.iter().map(|c| c.violations.len()).sum();
            let compl: u64 = self.chk.iter().map(|c| c.completions).sum();
            eprintln!("pcie-pipe: checker: {n} violation(s), {} X report(s), {compl} PhyStatus completions over {} PCLK edges", self.x_reports, self.edges);
            // symbols carried per byte position of the data-path word (all lanes): a byte position above 0 that stays 0 never carried one
            let (p, _) = (&self.phy, ());
            eprintln!("pcie-pipe: bytes tx_sym={:?} tx_k={:?} rx_sym={:?} rx_k={:?}", p.tx_sym, p.tx_k, p.rx_sym, p.rx_k);
        }
    }
}
