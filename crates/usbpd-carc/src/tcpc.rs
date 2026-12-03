// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The TCPCI model as a Carcilator foreign module: `UsbpdTcpc` is a USB Type-C Port Controller (`usbpd::tcpci::Tcpc`) behind an I2C target, with the golden port partner
//! (`usbpd::node::Node`) on the other end of its CC wire and the rule checker watching both. The device under test is an RTL TCPM (an I2C controller) that drives the port through
//! the register interface; the checker judges the port the TCPM + TCPC make (class Sink) at its CC pins, VBUS and VCONN, and the TCPC reports the TCPM's misuse of the interface
//! (rules `UPD-T*`).
//!
//! Ports: inputs `clk`, `scl`, `sda` (the resolved I2C bus, an undriven line reads high); outputs `scl_lo`, `sda_lo` (the target pulls the line low: the testbench wire-ANDs them with
//! the TCPM's), `alert_n`. Parameters: `LP_ROLE`, `FLIP`, `PLUG_RA`, `RUN_MS`, `SEED`, `CLK_PS`, `ADDR` (7-bit I2C address, 0x50), `EXPECT` (1: a contract at the end).
//! Plusargs: `+LPFAULT=n`, `+USBPD_SETTLE=ms`, `+USBPD_QUIET`. Output lines are those of `UsbpdLp`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::i2c::controller::Bus;
use periph::i2c::target::{Target, TargetCfg};
use usbpd::cc::{Cable, MS, PinDrive, Ps};
use usbpd::chk::{Cfg, Checker, Class};
use usbpd::ev::{Event, Side, Tracker};
use usbpd::node::{Fault, Node, NodeCfg};
use usbpd::tcpci::Tcpc;
use usbpd::typec::PortRole;

const PRINT_LIMIT: usize = 40;

struct Ports {
    scl: usize,
    sda: usize,
    o_scl: usize,
    o_sda: usize,
    o_alert: usize,
}

pub struct UsbpdTcpc {
    p: Ports,
    name: String,
    tgt: Target<Tcpc>,
    node: Node,
    chk: Checker,
    cable: Cable,
    dut: [PinDrive; 2],
    lp: [PinDrive; 2],
    lp_vbus: u32,
    tr_dut: Tracker,
    tr_lp: Tracker,
    events: Vec<Event>,
    printed: usize,
    printed_t: usize,
    first_violation: Option<Ps>,
    run_ps: Ps,
    settle_ps: Ps,
    expect: u64,
    quiet: bool,
    reported: bool,
    seen_contract: bool,
}

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usbpd-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usbpd-carc: instance {} has no output port `{n}`", init.instance))
}

fn bit(io: &Io<'_>, i: usize) -> bool {
    io.input_has_x(i) || io.input_u64(i) & 1 != 0
}

impl Foreign for UsbpdTcpc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let g = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let role = match g("LP_ROLE", 0) {
            0 => PortRole::Source,
            1 => PortRole::Sink,
            _ => PortRole::Drp,
        };
        let seed = init.plusarg("SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("SEED", 1) as u64);
        let clk_ps = g("CLK_PS", 333_333) as u64;
        let mut cfg = NodeCfg::new(role, seed + 100);
        cfg.ui = 10 * clk_ps;
        if let Some(n) = init.plusarg("LPFAULT=").and_then(|v| v.parse::<usize>().ok()).filter(|&n| n >= 1) {
            cfg.faults.push(crate::FAULTS[n - 1]);
        }
        let flip = g("FLIP", 0) != 0;
        let cable = Cable { a_pin: usize::from(flip), b_pin: 1, plug_ra: g("PLUG_RA", 1) != 0 };
        let mut cc = Cfg::new(Class::Sink);
        cc.cable = cable;
        cc.vconn_required = false;
        let _ = Fault::None;
        UsbpdTcpc {
            p: Ports { scl: idx_in(init, "scl"), sda: idx_in(init, "sda"), o_scl: idx_out(init, "scl_lo"), o_sda: idx_out(init, "sda_lo"), o_alert: idx_out(init, "alert_n") },
            name: init.instance.to_string(),
            tgt: Target::new(TargetCfg::seven(g("ADDR", 0x50) as u8), Tcpc::new(10 * clk_ps)),
            node: Node::new(cfg),
            chk: Checker::new(cc),
            cable,
            dut: [PinDrive::open(); 2],
            lp: [PinDrive::open(); 2],
            lp_vbus: 0,
            tr_dut: Tracker::default(),
            tr_lp: Tracker::default(),
            events: vec![],
            printed: 0,
            printed_t: 0,
            first_violation: None,
            run_ps: init.plusarg("RUN_MS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("RUN_MS", 3000) as u64) * MS,
            settle_ps: init.plusarg("USBPD_SETTLE=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(1500) * MS,
            expect: init.plusarg("EXPECT=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("EXPECT", 1) as u64),
            quiet: init.test_plusarg("USBPD_QUIET"),
            reported: false,
            seen_contract: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.p.o_scl, 0);
        io.set_output(self.p.o_sda, 0);
        io.set_output(self.p.o_alert, 1);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        // the I2C target
        let d = self.tgt.eval(t, Bus { scl: bit(io, self.p.scl), sda: bit(io, self.p.sda) });
        io.set_output(self.p.o_scl, u64::from(d.scl_lo));
        io.set_output(self.p.o_sda, u64::from(d.sda_lo));
        // the CC wire: the TCPC and the partner
        let (s_dut, s_lp) = self.cable.sense(&self.dut, &self.lp);
        let vbus = self.tgt.beh.vbus_out.max(self.lp_vbus);
        self.dut = self.tgt.beh.eval(t, &s_dut, vbus);
        let out = self.node.eval(t, &s_lp, vbus);
        self.lp = out.drive;
        self.lp_vbus = out.vbus_mv;
        let mut evs = std::mem::take(&mut self.events);
        self.tr_dut.push(&mut evs, t, Side::Dut, &self.dut, self.tgt.beh.vbus_out, &[false; 2]);
        self.tr_lp.push(&mut evs, t, Side::Lp, &self.lp, self.lp_vbus, &out.vconn);
        for e in &evs {
            self.chk.event(e);
        }
        evs.clear();
        self.events = evs;
        io.set_output(self.p.o_alert, u64::from(!self.tgt.beh.alert_asserted()));
        self.seen_contract |= self.node.contract.is_some();
        self.report(t, io);
    }
}

impl UsbpdTcpc {
    fn nviol(&self) -> usize {
        self.chk.viol.len() + self.tgt.beh.viol.len()
    }

    fn report(&mut self, t: Ps, io: &mut Io<'_>) {
        if self.nviol() > 0 && self.first_violation.is_none() {
            self.first_violation = Some(t);
        }
        while self.printed < self.chk.viol.len() {
            if !self.quiet && self.printed < PRINT_LIMIT {
                io.print(&format!("USBPD VIOLATION [{}] {}\n", self.name, self.chk.viol[self.printed]));
            }
            self.printed += 1;
        }
        while self.printed_t < self.tgt.beh.viol.len() {
            if !self.quiet && self.printed_t < PRINT_LIMIT {
                io.print(&format!("USBPD VIOLATION [{}] {}\n", self.name, self.tgt.beh.viol[self.printed_t]));
            }
            self.printed_t += 1;
        }
        if self.reported {
            return;
        }
        let end = t >= self.run_ps;
        let settled = self.first_violation.is_some_and(|f| t > f + self.settle_ps);
        if !(end || settled) {
            return;
        }
        self.reported = true;
        self.chk.finish(t);
        let nl = self.nviol();
        let mut ids: Vec<&str> = self.chk.viol.iter().map(|v| v.rule.id()).chain(self.tgt.beh.viol.iter().map(|v| v.rule.id())).collect();
        ids.sort_unstable();
        ids.dedup();
        if nl > 0 {
            io.print(&format!("USBPD E2E FAIL [{}]: rule violations {nl}\n", self.name));
        } else if self.expect & 1 != 0 && !self.seen_contract {
            io.print(&format!("USBPD E2E FAIL [{}]: no explicit contract\n", self.name));
        } else {
            io.print(&format!("USBPD E2E PASS [{}] frames={} msgs={} contracts={} tcpm_ready={}\n", self.name, self.chk.frames.len(), self.chk.log.len(), u8::from(self.seen_contract), u8::from(self.node.ready())));
        }
        io.print(&format!("USBPD RULES [{}] {}\n", self.name, ids.join(" ")));
        io.finish();
    }
}
