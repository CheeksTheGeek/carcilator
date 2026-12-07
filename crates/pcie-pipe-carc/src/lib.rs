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
use pcie_pipe::phyeq::MbEqCfg;
use pcie_pipe::regrules::{RegCfg, RegChecker};
use pcie_pipe::phy::{Phy, PhyCfg, PhyFaults};
use pcie_pipe::pipe::{MacSigs, PhySigs};
use pcie_pipe::rules::{CheckCfg, Checker, LinkChecker};
use pcievhost::specphy::train::{Cfg as TrainCfg, Role};
use pcievhost::specphy::trainnode::TrainNode;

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
    async_power_change_ack: usize,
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
    /// 128b/130b block mode ports (present when the shell was generated with `--blocks`).
    tx_start_block: Option<usize>,
    tx_sync_header: Option<usize>,
    rx_start_block: Option<usize>,
    rx_sync_header: Option<usize>,
}

pub struct PipePhyCore {
    phy: Phy,
    chk: Vec<Checker>,
    /// The PIPE 7.1 mode checker (`pipe71`, rules `P71-*`) per lane and the time of its PCLK edges in ps.
    p71: Vec<pipe71::checker::Checker>,
    p71_t: u64,
    /// Register-level rules of the message bus (PHY with dynamic preset coefficients, `+PIPE_MBEQ=1|alt`).
    reg: Vec<RegChecker>,
    mbeq: bool,
    link: LinkChecker,
    check: bool,
    stop_on_violation: bool,
    /// `+PIPE_SPEC_REV=`: the Base Specification revision whose limits and rules apply (default 6.0: as before the setting existed).
    rev: pcievhost::specrev::RevFilter,
    last: Vec<PhySigs>,
    reset_n: usize,
    out_violations: usize,
    out_edges: usize,
    lanes: Vec<LanePorts>,
    edges: u64,
    reported: usize,
    /// Violations already printed, per lane checker and (last) the link checker.
    cursor: Vec<usize>,
    x_reports: u64,
    stop_at: Option<u64>,
    pub violations: Vec<String>,
    /// A spec-mode training node is the partner (`+PIPE_SPEC=1`): its transmit checker and the checkers on the MAC's block-mode words.
    spec: bool,
    spec_cursor: (usize, usize),
}

// SAFETY: see crates/pcievhost-carc/src/lib.rs: the model owns its whole Rc graph (the partner's Runner) and a simulation runs on
// one thread for its whole life.
unsafe impl Send for PipePhyCore {}

fn parse_num(v: &str) -> u64 {
    v.strip_prefix("0x").map_or_else(|| v.parse().expect("number"), |h| u64::from_str_radix(h, 16).expect("hex number"))
}

fn idx_opt(init: &Init<'_>, out: bool, name: &str) -> Option<usize> {
    if out { init.output_index(name) } else { init.input_index(name) }
}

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
        "skp_status_off_com" => f.skp_status_off_com = true,
        "decode_err_no_edb" => f.decode_err_no_edb = true,
        "error_status_without_rxvalid" => f.error_status_without_rxvalid = true,
        "loopback_drops_rxvalid" => f.loopback_drops_rxvalid = true,
        "rxvalid_in_p2" => f.rxvalid_in_p2 = true,
        "async_ack_ignored" => f.async_ack_ignored = true,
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
        // the lane a PHY fault hits (every lane when absent)
        if let Some(l) = init.plusarg("PIPE_FAULT_LANE=") {
            cfg.faults.lane = Some(l.parse().expect("+PIPE_FAULT_LANE=<lane>"));
        }
        // line-side stimuli: lane-to-lane skew in symbol times (`1,2,3` per lane), swapped lanes (bit mask), clock offset of the
        // elastic buffer, a bad code group in the n-th SKP of a lane, a beacon window, the asynchronous power handshake
        if let Some(v) = init.plusarg("PIPE_LANE_SKEW=") {
            cfg.lane_skew = v.split(',').map(|x| x.trim().parse().expect("+PIPE_LANE_SKEW=a,b,c")).collect();
        }
        if let Some(v) = init.plusarg("PIPE_RX_INVERT=") {
            cfg.rx_invert = parse_num(v) as u32;
        }
        if let Some(v) = init.plusarg("PIPE_EB_PPM=") {
            cfg.eb.ppm = v.parse().expect("+PIPE_EB_PPM=<ppm>");
        }
        if let Some(v) = init.plusarg("PIPE_EB_THRESH=") {
            cfg.eb.thresh = v.parse().expect("+PIPE_EB_THRESH=<n>");
        }
        if let Some(v) = init.plusarg("PIPE_LINE_ERR_SKP=") {
            let (l, n) = v.split_once(':').expect("+PIPE_LINE_ERR_SKP=<lane>:<n>");
            cfg.line_error_skp = Some((l.parse().expect("lane"), n.parse().expect("n")));
        }
        if let Some(v) = init.plusarg("PIPE_BEACON=") {
            let (a, b) = v.split_once(':').expect("+PIPE_BEACON=<from>:<to> (PCLK cycles)");
            cfg.beacon_rx = Some((a.parse().expect("from"), b.parse().expect("to")));
        }
        cfg.async_power = init.plusarg("PIPE_ASYNC_POWER=") == Some("1");
        // a PHY that "requires dynamic preset coefficient updates" (7.1.16): `1` the model's presets, FS 24 / LF 8; `alt` a PHY with FS 20 / LF 6 and
        // other preset rows (what a MAC that took its coefficients from `train.rs` would get wrong)
        let mbeq = match init.plusarg("PIPE_MBEQ=") {
            Some("1") => {
                cfg.mb_eq = Some(MbEqCfg::default());
                true
            }
            Some("alt") => {
                cfg.mb_eq = Some(MbEqCfg::alt());
                true
            }
            _ => false,
        };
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
                    async_power_change_ack: i("async_power_change_ack"),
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
                    tx_start_block: idx_opt(init, false, &format!("tx_start_block_{l}")),
                    tx_sync_header: idx_opt(init, false, &format!("tx_sync_header_{l}")),
                    rx_start_block: idx_opt(init, true, &format!("rx_start_block_{l}")),
                    rx_sync_header: idx_opt(init, true, &format!("rx_sync_header_{l}")),
                }
            })
            .collect();
        let cfg_async = cfg.async_power;
        let rev = match init.plusarg("PIPE_SPEC_REV=") {
            None => pcievhost::specrev::RevFilter::default(),
            Some(v) => {
                let r = pcievhost::specrev::SpecRev::parse(v).unwrap_or_else(|| panic!("pcie-pipe: +PIPE_SPEC_REV={v}: want 1.0, 2.0, 3.0, 4.0, 5.0 or 6.0"));
                pcievhost::specrev::RevFilter { rev: r, applies: pcie_rev::applies_index }
            }
        };
        let spec = init.plusarg("PIPE_SPEC=") == Some("1");
        let phy = if spec {
            let mut node = TrainNode::new(TrainCfg::new(Role::Usp, lanes, max_rate));
            node.enable_check();
            let mut p = Phy::with_node(cfg, node);
            p.enable_mac_check();
            p
        } else {
            Phy::new(cfg, partner::endpoint(1, lanes as u32, max_rate >= 1))
        };
        PipePhyCore {
            phy,
            spec,
            spec_cursor: (0, 0),
            p71: (0..lanes).map(|_| p71_checker(max_rate, pclk_input)).collect(),
            p71_t: 0,
            chk: (0..lanes).map(|l| Checker::new(CheckCfg { async_power: cfg_async, dynamic_presets: mbeq, rev: rev.rev, ..CheckCfg::new(pclk_mhz, max_rate, l) })).collect(),
            reg: if mbeq { (0..lanes).map(|l| RegChecker::new(RegCfg::new(pclk_mhz, l, true))).collect() } else { Vec::new() },
            mbeq,
            link: LinkChecker::new(),
            check: init.plusarg("PIPE_CHECK=") != Some("0"),
            stop_on_violation: init.plusarg("PIPE_STOP_ON_VIOLATION=") != Some("0"),
            rev,
            last: vec![PhySigs { phy_status: true, rx_elec_idle: true, rx_standby_status: true, ..Default::default() }; lanes],
            reset_n: idx(init, false, "reset_n"),
            out_violations: idx(init, true, "chk_violations"),
            out_edges: idx(init, true, "chk_edges"),
            lanes: lp,
            edges: 0,
            reported: 0,
            cursor: vec![0; 2 * lanes + 1],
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
                tx_start_block: p.tx_start_block.is_some_and(|i| io.input_u64(i) & 1 != 0),
                tx_sync_header: p.tx_sync_header.map_or(0, |i| (io.input_u64(i) & 3) as u8),
                m2p: (io.input_u64(p.m2p) & 0xff) as u8,
                pclk_change_ack: b(p.pclk_change_ack),
                async_power_change_ack: b(p.async_power_change_ack),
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
            let hz = pipe71::tables::pclk_hz(pipe71::Mode::Pcie, mac[0].pclk_rate).unwrap_or(500_000_000);
            for (l, c) in self.p71.iter_mut().enumerate() {
                p71_step(c, self.p71_t, &mac[l], &self.last[l], hz);
            }
            self.p71_t += 1_000_000_000_000 / hz;
            self.link.step(&mac);
            for (l, r) in self.reg.iter_mut().enumerate() {
                r.step(&mac[l], &self.last[l]);
            }
            // print what is new, per source (lane checkers, then the link checker), so that a violation on a low lane found after
            // one on a high lane is not lost
            let mut printed = 0usize;
            for (i, c) in self.chk.iter().enumerate() {
                for v in c.violations.iter().skip(self.cursor[i]) {
                    io.print(&format!("{v}\n"));
                    printed += 1;
                }
                self.cursor[i] = c.violations.len();
            }
            for (i, r) in self.reg.iter().enumerate() {
                let c = self.chk.len() + 1 + i;
                for v in r.violations.iter().skip(self.cursor[c]) {
                    io.print(&format!("{v}\n"));
                    printed += 1;
                }
                self.cursor[c] = r.violations.len();
            }
            let lc = self.chk.len();
            for v in self.link.violations.iter().skip(self.cursor[lc]) {
                io.print(&format!("{v}\n"));
                printed += 1;
            }
            self.cursor[lc] = self.link.violations.len();
            if printed > 0 {
                self.reported += printed;
                if self.stop_on_violation && self.stop_at.is_none() {
                    self.stop_at = Some(self.edges + 200);
                }
            }
        }
        self.last = self.phy.tick(&mac);
        if self.spec && self.edges % 20000 == 0 {
            if let Some(n) = self.phy.node() {
                io.print(&format!("pcie-pipe: spec partner at PCLK {}: {:?} rate {} stats {:?} node {:?}\n", self.edges, n.core.state(), n.core.rate(), n.core.stats, n.stats));
            }
        }
        if self.spec && self.check {
            // the lane checker on the partner's transmit pins and the checkers on the MAC's block-mode words / line pins
            let mut fresh: Vec<String> = vec![];
            if let Some(n) = self.phy.node() {
                let v = n.violations();
                for x in v.iter().skip(self.spec_cursor.0).filter(|x| self.rev.keeps(x.id)) {
                    fresh.push(format!("PIPE VIOLATION: lane checker (PHY transmit) {} at row {}: {}", x.id, x.clock, x.detail));
                }
                self.spec_cursor.0 = v.len();
            }
            let (ids, v) = self.phy.mac_check_ids();
            for x in v.iter().skip(self.spec_cursor.1).filter(|x| self.rev.keeps(x.id)) {
                fresh.push(format!("PIPE VIOLATION: lane checker (MAC transmit) {} at row {}: {}", x.id, x.clock, x.detail));
            }
            self.spec_cursor.1 = v.len();
            for id in ids.iter().filter(|i| i.starts_with("PIPE-")) {
                let m = format!("PIPE VIOLATION: {id} (block-mode words of the MAC)");
                if !self.violations.contains(&m) {
                    self.violations.push(m.clone());
                    fresh.push(m);
                }
            }
            for m in &fresh {
                io.print(&format!("{m}\n"));
            }
            if !fresh.is_empty() {
                self.reported += fresh.len();
                if self.stop_on_violation && self.stop_at.is_none() {
                    self.stop_at = Some(self.edges + 200);
                }
            }
        }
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
        if let Some(i) = p.rx_start_block {
            io.set_output(i, u64::from(s.rx_start_block));
        }
        if let Some(i) = p.rx_sync_header {
            io.set_output(i, u64::from(s.rx_sync_header));
        }
    }
}

impl Drop for PipePhyCore {
    fn drop(&mut self) {
        if self.check {
            let n: usize = self.chk.iter().map(|c| c.violations.len()).sum::<usize>() + self.link.violations.len() + self.reg.iter().map(|c| c.violations.len()).sum::<usize>();
            let compl: u64 = self.chk.iter().map(|c| c.completions).sum();
            for (l, c) in self.p71.iter().enumerate() {
                eprintln!("P71 RULES lane {l} [{}]", c.rule_set().join(" "));
                for v in c.v.iter().take(5) {
                    eprintln!("P71 VIOLATION lane {l} {} t={} ps: {}", v.rule.id(), v.t, v.msg);
                }
            }
            eprintln!("pcie-pipe: checker: {n} violation(s), {} X report(s), {compl} PhyStatus completions over {} PCLK edges", self.x_reports, self.edges);
            // symbols carried per byte position of the data-path word (all lanes): a byte position above 0 that stays 0 never carried one
            let (p, _) = (&self.phy, ());
            eprintln!(
                "pcie-pipe: eb added={} removed={} overflow={} underflow={} drift_more={} drift_less={} loop_sent={} loop_tail={} beacon_tx={:?} beacon_rx={:?} com_pos={:?}",
                self.phy.eb_added,
                self.phy.eb_removed,
                self.phy.eb_overflow,
                self.phy.eb_underflow,
                self.phy.drift_more,
                self.phy.drift_less,
                self.phy.loop_sent,
                self.phy.loop_tail_sent,
                self.phy.beacon_tx_cycles,
                self.phy.beacon_rx_cycles,
                self.phy.eb_com_pos
            );
            if self.mbeq {
                let e = self.phy.eq_lane(0);
                let last = e.applied.last().map(|a| a.2);
                eprintln!(
                    "pcie-pipe: mbeq get={} eval={} applied={} margin_status={} acked={} final_txdeemph={:?} reg_groups mac={} phy={} invalid={} second_eval={}",
                    e.n_get,
                    e.n_eval,
                    e.applied.len(),
                    e.n_margin_status,
                    e.n_acked,
                    last,
                    self.reg[0].groups_mac,
                    self.reg[0].groups_phy,
                    self.reg[0].n_invalid,
                    self.reg[0].n_second_eval
                );
            }
            if let Some(nd) = self.phy.node() {
                eprintln!("pcie-pipe: partner final: {:?} rate {} speed_changes {}", nd.core.state(), nd.core.rate(), nd.core.stats.speed_changes);
            }
            eprintln!("pcie-pipe: bytes tx_sym={:?} tx_k={:?} rx_sym={:?} rx_k={:?}", p.tx_sym, p.tx_k, p.rx_sym, p.rx_k);
        }
    }
}

/// The PIPE 7.1 mode checker for a PCIe lane: original architecture; `max_rate` is the pcie-pipe rate code (0: 2.5 GT/s only, 1: 5.0, up to 4: 32 GT/s).
fn p71_checker(max_rate: u8, pclk_input: bool) -> pipe71::checker::Checker {
    let mut cfg = pipe71::checker::Cfg::new(pipe71::Mode::Pcie, pipe71::Arch::Original);
    cfg.pclk_input = pclk_input;
    cfg.pcie_gen = max_rate + 1;
    cfg.deep_pm = false;
    // the PHY model's own completion bound (`PIPE-STA-03`: 1024 PCLK at 500 MHz = 2.048 us, rounded up; the specification leaves it to the datasheet)
    cfg.phy_wait_max = 4_000_000;
    pipe71::checker::Checker::new(cfg)
}

/// Map the pcie-pipe pins of one lane onto the PIPE 7.1 pins and run one PCLK of the mode checker.
fn p71_step(chk: &mut pipe71::checker::Checker, t: u64, m: &MacSigs, p: &PhySigs, hz: u64) {
    use pipe71::pins::{Env, MacPins, PhyPins};
    let mp = MacPins {
        reset_n: m.reset_n,
        phy_mode: 0,
        serdes_arch: false,
        power_down: m.power_down,
        rate: m.rate,
        width: m.width,
        rx_width: m.width,
        pclk_rate: m.pclk_rate,
        tx_elec_idle: m.tx_elec_idle as u8,
        tx_detect_rx: m.tx_detect_rx,
        rx_standby: m.rx_standby,
        rx_termination: m.rx_termination,
        tx_data_valid: m.tx_data_valid,
        tx_start_block: m.tx_start_block,
        pclk_change_ack: m.pclk_change_ack,
        async_power_change_ack: m.async_power_change_ack,
        deep_pm_req_n: true,
        m2p: m.m2p,
        ..MacPins::default()
    };
    let pp = PhyPins {
        phy_status: p.phy_status,
        rx_valid: p.rx_valid,
        rx_elec_idle: p.rx_elec_idle,
        rx_status: p.rx_status,
        rx_standby_status: p.rx_standby_status,
        rx_data_valid: p.rx_data_valid,
        rx_start_block: p.rx_start_block,
        pclk_change_ok: p.pclk_change_ok,
        p2m: p.p2m,
        power_present: true,
        ..PhyPins::default()
    };
    let env = Env { pclk_hz: hz, far_end: true, line_rx_idle: p.rx_elec_idle, ..Env::default() };
    chk.cycle(t, &mp, &pp, &env);
}
