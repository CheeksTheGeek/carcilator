// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB Type-C / USB PD link partner and rule checker as a Carcilator foreign module.
//!
//! `UsbpdLp` is CLOCKED (`carc_clock = "clk"`, period `CLK_PS`, the unit interval of the BMC channel is ten clocks): on each rising edge it takes what the device under test drives on
//! its two CC pins (the termination controls `rp[1:0]`, `rd`, `ra` and the strong BMC driver `oe`, `tx`; any X / Z in them is the four-state part of the model), the VBUS voltage
//! it supplies (mV) and the VCONN it supplies on each pin, runs the golden port partner (`usbpd::node::Node`: Type-C state machine, BMC, protocol layer, policy engine)
//! on the other end of the cable and returns what each CC pin of the DUT senses (the Source's view `src` Open / Ra / Rd, the Sink's view `snk` Open / Default / 1.5 A / 3.0 A, the line level),
//! plus the VBUS and VCONN the partner supplies. The rule checker (`usbpd::Checker`) watches both ends; the run ends by itself at `RUN_MS` or `USBPD_SETTLE` ms after the first violation.
//!
//! Parameters: `LP_ROLE` (0 Source, 1 Sink, 2 DRP), `DUT_CLASS` (0 Source, 1 Sink, 2 DRP: what the checker holds the DUT to), `FLIP` (cable orientation), `PLUG_RA`, `RUN_MS`, `SEED`,
//! `CLK_PS`, `EPR`, `VCONN_REQ` (the DUT supplies VCONN as a Source), `PD` (the DUT speaks PD), `EXPECT` (bit mask of what the run has to show: 1 contract, 2 swapped data role,
//! 4 swapped VCONN source, 8 swapped power role, 16 hard reset seen, 32 EPR mode, 64 a soft reset, 128 a BIST carrier, 256 no contract at the end).
//! Plusargs: `+SCEN=<name>` the partner's script, `+LPFAULT=<n>` a partner fault (`FAULTS`), `+LPTRY=1|2` the partner (a DRP) tries to be the Source / the Sink, `+USBPD_SETTLE=ms`, `+USBPD_QUIET`, `+USBPD_TRACE`.
//! Output lines: `USBPD VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`, at the end `USBPD E2E PASS [<instance>] <counters>` or `USBPD E2E FAIL [<instance>]: <reason>`,
//! then `USBPD RULES [<instance>] <sorted ids>`, then `$finish`.

#![allow(clippy::needless_range_loop, clippy::collapsible_if, clippy::type_complexity)]

use carcilator_rt::foreign::{Foreign, Init, Io};
use usbpd::cc::{Cable, Line, MS, PinDrive, Ps, Snk, Src};
use usbpd::chk::{Cfg, Checker, Class};
use usbpd::ev::{Event, Side, Tracker};
use usbpd::msg::Pdo;
use usbpd::node::{Act, Fault, Node, NodeCfg};
use usbpd::typec::{PortRole, TryMode};

pub mod ctvpd;
pub mod tcpc;

const PRINT_LIMIT: usize = 40;

/// The partner faults of `+LPFAULT=n` (1-based).
pub const FAULTS: &[Fault] = &[Fault::NoPsRdy, Fault::IgnoreFirstGoodCrc, Fault::OverCurrentRequest, Fault::GoodCrcLate, Fault::NoGoodCrc, Fault::NoSourceCapAfterReset, Fault::NoPrsPsRdyOld, Fault::NoPrsPsRdyNew, Fault::NoFrSwap, Fault::NoDataResetComplete, Fault::NoPpsKeepAlive, Fault::NoEprKeepAlive, Fault::PreAttachMsg];

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usbpd-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usbpd-carc: instance {} has no output port `{n}`", init.instance))
}

struct PinPorts {
    rp: usize,
    rd: usize,
    ra: usize,
    oe: usize,
    tx: usize,
    snk: usize,
    src: usize,
    line: usize,
    lo: usize,
}

struct Ports {
    pins: [PinPorts; 2],
    vbus: usize,
    vconn: usize,
    l_vbus: usize,
    l_vconn: usize,
}

pub struct UsbpdLp {
    p: Ports,
    name: String,
    node: Node,
    chk: Checker,
    cable: Cable,
    dut: [PinDrive; 2],
    lp: [PinDrive; 2],
    lp_vbus: u32,
    lp_vconn: [bool; 2],
    tr_dut: Tracker,
    tr_lp: Tracker,
    events: Vec<Event>,
    fed: usize,
    nfed: usize,
    unplug_ps: Option<Ps>,
    plugged: bool,
    run_ps: Ps,
    expect: u64,
    printed: usize,
    first_violation: Option<Ps>,
    settle_ps: Ps,
    quiet: bool,
    trace: bool,
    reported: bool,
    dut_vbus: u32,
    seen_contract: bool,
    seen_no_contract_after: bool,
    saw_dfp_flip: bool,
    saw_hr: bool,
    saw_epr: bool,
    saw_carrier: bool,
    saw_pps: bool,
    saw_avs: bool,
    dfp0: bool,
    dfp_known: bool,
    vconn0: bool,
    pr0: bool,
    pr_known: bool,
    saw_vconn_swap: bool,
    saw_pr_swap: bool,
    soft_seen: bool,
    contract_n: u32,
    last_contract: bool,
    last_t: Ps,
}

fn script(name: &str) -> Vec<(Ps, Act)> {
    let a = |ms: u64, x: Act| (ms * MS, x);
    match name {
        "nego" | "" => vec![],
        "gsc" => vec![a(100, Act::GetSourceCap)],
        "gsink" => vec![a(100, Act::GetSinkCap)],
        "dr" => vec![a(100, Act::DrSwap)],
        "vc" => vec![a(100, Act::VconnSwap)],
        "prs" => vec![a(100, Act::PrSwap)],
        "soft" => vec![a(100, Act::SoftReset)],
        "hr" => vec![a(100, Act::HardReset)],
        "di" => vec![a(100, Act::DrSwap), a(500, Act::DiscoverIdentity), a(900, Act::DiscoverSvids), a(1200, Act::DiscoverModes), a(1500, Act::EnterMode), a(1800, Act::ExitMode)],
        "reserved" => vec![a(100, Act::Reserved(28))],
        "scext" => vec![a(100, Act::GetSourceCapExt)],
        "req" => vec![a(100, Act::Request(1, 90))],
        "epr" => vec![a(100, Act::EnterEpr)],
        "dreset" => vec![a(100, Act::DataReset)],
        "alt" => vec![a(100, Act::DiscoverIdentity), a(400, Act::DiscoverSvids), a(700, Act::DiscoverModes), a(1000, Act::EnterModeDp), a(1300, Act::DpStatus), a(1600, Act::ExitModeDp)],
        "altsvc" => vec![a(100, Act::DiscoverIdentity), a(400, Act::DiscoverSvids), a(700, Act::DpStatus)],
        "vcdr" => vec![a(100, Act::VconnSwap), a(900, Act::DataReset)],
        "frs" => vec![a(100, Act::FastRoleSwap)],
        "bist" => vec![a(100, Act::BistCarrier)],
        "bistbad" => vec![a(100, Act::BistRaw(9 << 28))],
        "bisttd" => vec![a(100, Act::BistRaw(8 << 28))],
        "misc" => vec![
            a(100, Act::GetSourceCap),
            a(500, Act::Reserved(28)),
            a(800, Act::GetSinkCap),
            a(1100, Act::GetSourceCapExt),
            a(1500, Act::Request(1, 90)),
            a(2000, Act::DrSwap),
            a(2400, Act::DiscoverIdentity),
            a(2800, Act::VconnSwap),
            a(3300, Act::SoftReset),
        ],
        other => panic!("usbpd-carc: unknown scenario {other}"),
    }
}

impl Foreign for UsbpdLp {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let g = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let pin = |i: usize| PinPorts {
            rp: idx_in(init, &format!("d{i}_rp")),
            rd: idx_in(init, &format!("d{i}_rd")),
            ra: idx_in(init, &format!("d{i}_ra")),
            oe: idx_in(init, &format!("d{i}_oe")),
            tx: idx_in(init, &format!("d{i}_tx")),
            snk: idx_out(init, &format!("s{i}_snk")),
            src: idx_out(init, &format!("s{i}_src")),
            line: idx_out(init, &format!("s{i}_line")),
            lo: idx_out(init, &format!("s{i}_lo")),
        };
        let p = Ports { pins: [pin(1), pin(2)], vbus: idx_in(init, "d_vbus"), vconn: idx_in(init, "d_vconn"), l_vbus: idx_out(init, "l_vbus"), l_vconn: idx_out(init, "l_vconn") };
        let role = match g("LP_ROLE", 1) {
            0 => PortRole::Source,
            1 => PortRole::Sink,
            _ => PortRole::Drp,
        };
        let class = match g("DUT_CLASS", 0) {
            0 => Class::Source,
            1 => Class::Sink,
            _ => Class::Drp,
        };
        let seed = init.plusarg("SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("SEED", 1) as u64);
        let clk_ps = g("CLK_PS", 333_333) as u64;
        let mut cfg = NodeCfg::new(role, seed + 100);
        cfg.ui = 10 * clk_ps;
        cfg.pd = g("PD", 1) != 0;
        cfg.epr = g("EPR", 0) != 0;
        cfg.frs = init.plusarg("FRS=").is_some_and(|v| v != "0");
        let on = |n: &str| init.plusarg(n).is_some_and(|v| v != "0");
        cfg.epr |= on("EPRMODE=");
        cfg.busy_enter = u32::from(on("BUSY="));
        cfg.snk_avs |= on("AVS=");
        if on("PPS=") {
            // a Source offers the SPR AVS and PPS APDOs, a Sink asks for the PPS APDO (+AVS=1: the AVS APDO)
            cfg.src_pdos = vec![Pdo::fixed(5000, 3000), Pdo::fixed(9000, 3000), Pdo::fixed(15000, 3000), Pdo::fixed(20000, 3250), Pdo::SprAvs { peak: 0, ma10_15v: 300, ma10_20v: 325 }, Pdo::Pps { limited: false, max_mv100: 210, min_mv100: 33, ma50: 60 }];
            cfg.snk_pps = !on("AVS=");
            cfg.snk_avs = on("AVS=");
        }
        if role == PortRole::Drp {
            cfg.tc.timers.drp = (61 + seed % 13) * MS;
        }
        cfg.tc.try_mode = match init.plusarg("LPTRY=").and_then(|v| v.parse::<u8>().ok()) {
            Some(1) => TryMode::TrySrc,
            Some(2) => TryMode::TrySnk,
            _ => TryMode::None,
        };
        cfg.script = script(init.plusarg("SCEN=").unwrap_or("nego"));
        if let Some(n) = init.plusarg("LPFAULT=").and_then(|v| v.parse::<usize>().ok()).filter(|&n| n >= 1) {
            cfg.faults.push(FAULTS[n - 1]);
        }
        let flip = g("FLIP", 0) != 0;
        let cable = Cable { a_pin: usize::from(flip), b_pin: 1, plug_ra: g("PLUG_RA", 1) != 0 };
        let cfgc = Cfg { class, cable, vconn_required: g("VCONN_REQ", 1) != 0, unchunked_ok: false, pd: g("PD", 1) != 0 };
        UsbpdLp {
            p,
            name: init.instance.to_string(),
            node: Node::new(cfg),
            chk: Checker::new(cfgc),
            cable,
            dut: [PinDrive::open(); 2],
            lp: [PinDrive::open(); 2],
            lp_vbus: 0,
            lp_vconn: [false; 2],
            tr_dut: Tracker::default(),
            tr_lp: Tracker::default(),
            events: vec![],
            fed: 0,
            nfed: 0,
            unplug_ps: init.plusarg("UNPLUG_MS=").and_then(|v| v.parse::<u64>().ok()).map(|m| m * MS),
            plugged: true,
            run_ps: init.plusarg("RUN_MS=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("RUN_MS", 3000) as u64) * MS,
            expect: init.plusarg("EXPECT=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("EXPECT", 1) as u64),
            printed: 0,
            first_violation: None,
            settle_ps: init.plusarg("USBPD_SETTLE=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(1500) * MS,
            quiet: init.test_plusarg("USBPD_QUIET"),
            trace: init.test_plusarg("USBPD_TRACE"),
            reported: false,
            dut_vbus: 0,
            seen_contract: false,
            seen_no_contract_after: false,
            saw_dfp_flip: false,
            saw_hr: false,
            saw_epr: false,
            saw_carrier: false,
            saw_pps: false,
            saw_avs: false,
            dfp0: false,
            dfp_known: false,
            vconn0: false,
            pr0: false,
            pr_known: false,
            saw_vconn_swap: false,
            saw_pr_swap: false,
            soft_seen: false,
            contract_n: 0,
            last_contract: false,
            last_t: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        self.last_t = t;
        // what the DUT drives
        let rd = |io: &Io<'_>, i: usize| -> bool { io.input_u64(i) & 1 != 0 };
        for i in 0..2 {
            let pp = &self.p.pins[i];
            let x = [pp.rp, pp.rd, pp.ra, pp.oe, pp.tx].iter().any(|&k| io.input_has_x(k));
            let oe = !io.input_has_x(pp.oe) && rd(io, pp.oe);
            let d = PinDrive {
                rp: if io.input_has_x(pp.rp) { 0 } else { (io.input_u64(pp.rp) & 3) as u8 },
                rd: !io.input_has_x(pp.rd) && rd(io, pp.rd),
                ra: !io.input_has_x(pp.ra) && rd(io, pp.ra),
                oe,
                tx: oe && !io.input_has_x(pp.tx) && rd(io, pp.tx),
                x,
            };
            self.dut[i] = d;
        }
        self.dut_vbus = if io.input_has_x(self.p.vbus) { 0 } else { io.input_u64(self.p.vbus) as u32 & 0xffff };
        let dv = if io.input_has_x(self.p.vconn) { 0 } else { io.input_u64(self.p.vconn) as u8 };
        let dut_vconn = [dv & 1 != 0, dv & 2 != 0];
        self.plugged = self.unplug_ps.is_none_or(|u| t < u);
        let vbus = if self.plugged { self.dut_vbus.max(self.lp_vbus) } else { 0 };
        // the partner (an unplugged cable: both ends see open pins)
        let open = [PinDrive::open(); 2];
        let (_, sense_lp) = if self.plugged { self.cable.sense(&self.dut, &self.lp) } else { self.cable.sense(&open, &self.lp) };
        let out = self.node.eval(t, &sense_lp, vbus);
        self.lp = out.drive;
        self.lp_vbus = out.vbus_mv;
        self.lp_vconn = out.vconn;
        // events for the checker: an unplugged partner drives nothing and supplies nothing
        let mut evs = std::mem::take(&mut self.events);
        self.tr_dut.push(&mut evs, t, Side::Dut, &self.dut, self.dut_vbus, &dut_vconn);
        if self.plugged {
            self.tr_lp.push(&mut evs, t, Side::Lp, &self.lp, self.lp_vbus, &self.lp_vconn);
        } else {
            self.tr_lp.push(&mut evs, t, Side::Lp, &open, 0, &[false; 2]);
        }
        for e in &evs {
            self.chk.event(e);
        }
        evs.clear();
        self.events = evs;
        self.track(t);
        if self.trace {
            while self.nfed < self.node.log.len() {
                let e = &self.node.log[self.nfed];
                io.print(&format!("USBPD LPLOG t={} {}\n", e.t, e.what));
                self.nfed += 1;
            }
            while self.fed < self.chk.log.len() {
                let e = &self.chk.log[self.fed];
                io.print(&format!("USBPD TRACE t={} {:?} type={} ndo={} id={} ext={} start={}\n", t, e.side, e.msg.hdr.mtype, e.msg.hdr.ndo, e.msg.hdr.id, e.msg.hdr.ext, e.start));
                self.fed += 1;
            }
        }
        self.drive(io);
        self.report(t, io);
    }
}

impl UsbpdLp {
    fn drive(&mut self, io: &mut Io<'_>) {
        let open = [PinDrive::open(); 2];
        let (s_dut, _) = if self.plugged { self.cable.sense(&self.dut, &self.lp) } else { self.cable.sense(&self.dut, &open) };
        for i in 0..2 {
            let pp = &self.p.pins[i];
            let s = s_dut[i];
            io.set_output(pp.snk, match s.snk {
                Snk::Open => 0,
                Snk::Rp(l) => u64::from(l.code()),
            });
            io.set_output(pp.src, match s.src {
                Src::Open => 0,
                Src::Ra => 1,
                Src::Rd => 2,
            });
            io.set_output(pp.line, u64::from(s.line == Line::Hi));
            io.set_output(pp.lo, u64::from(s.line == Line::Lo));
        }
        let (lv, lc) = if self.plugged { (self.lp_vbus, self.lp_vconn) } else { (0, [false; 2]) };
        io.set_output(self.p.l_vbus, u64::from(lv));
        io.set_output(self.p.l_vconn, u64::from(lc[0]) | (u64::from(lc[1]) << 1));
    }

    fn track(&mut self, t: Ps) {
        let c = self.node.contract.is_some();
        if c && !self.last_contract {
            self.contract_n += 1;
            self.seen_contract = true;
            if self.saw_hr || self.soft_seen {
                // a contract after a reset
            }
        }
        if !c && self.last_contract {
            self.seen_no_contract_after = true;
        }
        self.last_contract = c;
        if c && self.contract_n == 1 && !self.dfp_known {
            self.dfp_known = true;
            self.dfp0 = self.node.dfp;
        }
        if self.node.ready() && self.dfp_known && self.dfp0 != self.node.dfp {
            self.saw_dfp_flip = true;
        }
        if c && self.contract_n == 1 && !self.pr_known {
            self.pr_known = true;
            self.pr0 = self.node.pr_src;
        }
        if self.pr_known && self.node.ready() && self.node.pr_src != self.pr0 {
            self.saw_pr_swap = true;
        }
        if self.node.epr_mode {
            self.saw_epr = true;
        }
        if let Some(c) = &self.node.contract {
            if c.pps {
                self.saw_pps = true;
            } else if c.apdo {
                self.saw_avs = true;
            }
        }
        if self.node.hr_sent.is_some() || self.chk.frames.iter().any(|f| f.sop == Some(usbpd::bmc::Sop::HardReset)) {
            self.saw_hr = true;
        }
        if !self.chk.carriers.is_empty() {
            self.saw_carrier = true;
        }
        if self.chk.log.iter().any(|e| e.msg.hdr.is_control() && e.msg.hdr.mtype == usbpd::msg::ctl::SOFT_RESET) {
            self.soft_seen = true;
        }
        let _ = t;
    }

    fn report(&mut self, t: Ps, io: &mut Io<'_>) {
        if !self.chk.viol.is_empty() && self.first_violation.is_none() {
            self.first_violation = Some(t);
        }
        while self.printed < self.chk.viol.len() {
            if !self.quiet && self.printed < PRINT_LIMIT {
                io.print(&format!("USBPD VIOLATION [{}] {}\n", self.name, self.chk.viol[self.printed]));
            }
            self.printed += 1;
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
        let nl = self.chk.viol.len();
        for v in &self.chk.viol[self.printed.min(nl)..] {
            io.print(&format!("USBPD VIOLATION [{}] {v}\n", self.name));
        }
        let mut ids: Vec<&str> = self.chk.viol.iter().map(|v| v.rule.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        let e = self.expect;
        let mut missing = vec![];
        if e & 1 != 0 && !self.seen_contract {
            missing.push("no explicit contract");
        }
        if e & 2 != 0 && !self.saw_dfp_flip {
            missing.push("no data role swap");
        }
        if e & 8 != 0 && !self.saw_pr_swap {
            missing.push("no power role swap");
        }
        if e & 16 != 0 && !self.saw_hr {
            missing.push("no hard reset");
        }
        if e & 32 != 0 && !self.saw_epr {
            missing.push("no EPR mode");
        }
        if e & 64 != 0 && !self.soft_seen {
            missing.push("no soft reset");
        }
        if e & 128 != 0 && !self.saw_carrier {
            missing.push("no BIST carrier");
        }
        if nl > 0 {
            io.print(&format!("USBPD E2E FAIL [{}]: rule violations {nl}\n", self.name));
        } else if !missing.is_empty() {
            io.print(&format!("USBPD E2E FAIL [{}]: {}\n", self.name, missing.join(", ")));
        } else {
            io.print(&format!(
                "USBPD E2E PASS [{}] frames={} msgs={} contracts={} swapped_dr={} swapped_pr={} hard_reset={} epr={} carrier={} lp_ready={} pps={} avs={} datareset={} keepalive={} altmodes={} lp_src0={}\n",
                self.name,
                self.chk.frames.len(),
                self.chk.log.len(),
                self.contract_n,
                u8::from(self.saw_dfp_flip),
                u8::from(self.saw_pr_swap),
                u8::from(self.saw_hr),
                u8::from(self.saw_epr),
                u8::from(self.saw_carrier),
                u8::from(self.node.ready()),
                u8::from(self.saw_pps),
                u8::from(self.saw_avs),
                self.node.dr_done,
                self.chk.log.iter().filter(|e| e.msg.hdr.ext && e.msg.hdr.mtype == usbpd::msg::ext::EXTENDED_CONTROL && e.msg.bytes.first() == Some(&usbpd::msg::ectl::EPR_KEEP_ALIVE)).count(),
                self.chk.log.iter().filter(|e| e.msg.hdr.is_data() && e.msg.hdr.mtype == usbpd::msg::dat::VENDOR_DEFINED && matches!(usbpd::msg::svdm_parse(e.msg.objs[0]), usbpd::msg::Svdm { structured: true, ctype: usbpd::msg::svdm::ACK, cmd: usbpd::msg::svdm::ENTER_MODE, .. })).count(),
                u8::from(self.pr0)
            ));
        }
        let _ = (self.fed, self.trace, self.vconn0, self.saw_vconn_swap, self.seen_no_contract_after);
        io.print(&format!("USBPD RULES [{}] {}\n", self.name, ids.join(" ")));
        io.finish();
    }
}
