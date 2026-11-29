// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `usb3` host controller behind the `usb3-pipe` PHY as a Carcilator foreign module.
//!
//! `Usb3PipeHost` is CLOCKED (`carc_clock = "pclk"`): on each rising edge of PCLK it takes the MAC's PIPE signals (the user's device-controller RTL), steps the PHY model,
//! decodes what the PHY puts on the line for the host model, steps the host (enumeration over the default control pipe, bulk loopback, U1 / U2 entry and exit, ITPs) and
//! encodes the host's line output for the PHY. The link checker (`usb3::checker`) watches both directions of the line, the PIPE checker (`usb3_pipe::checker`) the
//! PIPE pins. PCLK is an input the testbench generates ("defined here": a real PHY drives it); one PCLK is one symbol time (2 ns, 500 MHz class, 8-bit PIPE).
//!
//! Parameters: `ADDR` (device address the host assigns), `SEED`, `TSEQ_SETS` (TSEQ ordered sets in Polling.RxEQ, spec 65536), `QUIET` (Rx.Detect.Quiet in cycles, spec 6000000),
//! `UX` (1: run the U1 / U2 phase after the bulk transfers). Plusargs: `+USB3_SIZES=1,64,1024,3000` (bulk loopback sizes), `+USB3_SEED=n`, `+USB3_SETTLE=n` (cycles to run
//! after the first violation before ending a fault run, default 20000), `+USB3_QUIET` (do not print each violation), `+USB3_NOUX`.
//!
//! Output lines: `USB3 VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` and `PIPE VIOLATION [..] ...` per violation (at most 40 printed per checker);
//! at the end `USB3 E2E PASS [<instance>] <counters>` or `USB3 E2E FAIL [<instance>]: <reason>` followed by `USB3 RULES [<instance>] <sorted ids>`, then `$finish`.
//! Every output is set on every evaluation (docs/ref/carcilator-findings.md 6); an `X` on a PIPE input is treated as Reset# asserted.

use carcilator_rt::foreign::{Foreign, Init, Io};
use usb3::checker::{CheckCfg, Checker, Encoder, LineItem};
use usb3::code::{Dec, Rd, SUB, decode};
use usb3::hdr::NOTIF_FUNCTION_WAKE;
use usb3::mac::{Item, L, Timing, Ux};
use usb3::proto::{EP_ISO, EP_STREAM, Host, ISO_MPS, Job};
use usb3::sym::Sym;
use usb3_pipe::checker::PipeChecker;
use usb3_pipe::phy::{Phy, PhyTiming};
use usb3_pipe::pipe::{MacSigs, PhySigs};

const PRINT_LIMIT: usize = 40;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("usb3-pipe-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("usb3-pipe-carc: instance {} has no output port `{n}`", init.instance))
}

struct Ports {
    reset_n: usize,
    power_down: usize,
    tx_data: usize,
    tx_data_k: usize,
    tx_elec_idle: usize,
    tx_detect_rx: usize,
    rx_termination: usize,
    rx_polarity: usize,
    phy_status: usize,
    rx_valid: usize,
    rx_data: usize,
    rx_data_k: usize,
    rx_elec_idle: usize,
    rx_status: usize,
}

/// Decoder of the host's receive side (8b/10b with the free first disparity after idle).
struct LineDec {
    rd: Rd,
    free: bool,
}

impl LineDec {
    fn dec(&mut self, li: LineItem) -> Item {
        match li {
            LineItem::Idle => {
                self.free = true;
                Item::Idle
            }
            LineItem::Lfps => {
                self.free = true;
                Item::Lfps
            }
            LineItem::Sym2(s) => {
                self.free = true;
                Item::Sym(s)
            }
            LineItem::Code(g) => {
                let (mut d, mut rd) = decode(g, self.rd);
                if self.free && !matches!(d, Dec::Ok { .. }) {
                    let o = if self.rd == Rd::Minus { Rd::Plus } else { Rd::Minus };
                    let (d2, r2) = decode(g, o);
                    if matches!(d2, Dec::Ok { .. }) {
                        d = d2;
                        rd = r2;
                    }
                }
                self.free = false;
                self.rd = rd;
                match d {
                    Dec::Ok { d, k } | Dec::Disp { d, k } => Item::Sym(Sym { d, k }),
                    Dec::Invalid => Item::Sym(Sym { d: SUB, k: true }),
                }
            }
        }
    }
}

pub struct Usb3PipeHost {
    p: Ports,
    name: String,
    host: Host,
    phy: Phy,
    pchk: PipeChecker,
    lchk: Checker,
    enc: Encoder,
    dec: LineDec,
    line_to_phy: LineItem,
    out: PhySigs,
    cyc: u64,
    quiet: bool,
    printed_l: usize,
    printed_p: usize,
    first_violation: Option<u64>,
    settle: u64,
    reported: bool,
    ux_phase: bool,
}

impl Foreign for Usb3PipeHost {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let tseq = init.param_int("TSEQ_SETS").unwrap_or(65536) as u32;
        let quiet_cycles = init.param_int("QUIET").unwrap_or(6_000_000) as u64;
        let warm = init.param_int("WARM").unwrap_or(0) as u64;
        let mut timing = Timing { rxdetect_quiet: quiet_cycles, tseq_sets: tseq, ..Timing::default() };
        if warm != 0 {
            // scaled Warm Reset (defined here, README): tReset = WARM cycles instead of 100 ms; the checker limits scale with it
            // +USB3_WARMSHORT: the Warm Reset LFPS is 0.4 x WARM, below the 0.8 x WARM the checker allows (rule U3-P10)
            timing.t_reset = if init.test_plusarg("USB3_WARMSHORT") { warm * 4 / 10 } else { warm };
        }
        let mut host = Host::new(timing);
        let seed = init.plusarg("USB3_SEED=").and_then(|v| v.parse().ok()).unwrap_or(init.param_int("SEED").unwrap_or(1) as u64);
        let mut sizes = vec![1usize, 64, 1023, 1024, 1025, 3000, 0];
        if let Some(s) = init.plusarg("USB3_SIZES=") {
            let v: Vec<usize> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if !v.is_empty() {
                sizes = v;
            }
        }
        host.enumerate_and_loopback(&sizes, init.param_int("ADDR").unwrap_or(5) as u8, seed);
        let ux_phase = init.param_int("UX").unwrap_or(1) != 0 && !init.test_plusarg("USB3_NOUX");
        if ux_phase {
            for (ux, fill) in [(Ux::U1, 0x31u8), (Ux::U2, 0x32)] {
                let data: Vec<u8> = (0..100u32).map(|i| (i as u8).wrapping_add(fill)).collect();
                host.jobs.push_back(Job::GoUx(ux));
                // stay in the low power state long enough for the PHY to reach P1 / P2 (the host would otherwise wake the link at once)
                host.jobs.push_back(Job::Delay(5000));
                host.jobs.push_back(Job::BulkOut(data.clone()));
                host.jobs.push_back(Job::BulkIn { expect: data });
            }
        }
        host.fault_retry_nrdy = init.test_plusarg("USB3_HOSTFAULT");
        host.fault_skip_ping = init.test_plusarg("USB3_ISOFAULT");
        host.fault_prime_nump0 = init.test_plusarg("USB3_STREAMFAULT");
        let iso = init.param_int("ISO").unwrap_or(0) != 0;
        if iso {
            // bulk IN streams (device-started streams, then a rejected proposal followed by a host initiated Move Data) and isochronous IN service intervals (PING first)
            host.streams_program(3, false);
            host.streams_program(2, true);
            host.jobs.push_back(Job::IsoIn { intervals: 6 });
        }
        let pm = init.param_int("PM").unwrap_or(0);
        if pm == 3 {
            // inband reset scenario: a Hot Reset in the middle of a flow-controlled IN, the device enumerated again, a Warm Reset, enumerated again
            let data: Vec<u8> = (0..300u32).map(|i| (i * 3) as u8).collect();
            host.jobs.push_back(Job::BulkOut(data.clone()));
            host.jobs.push_back(Job::BulkInHotReset { expect: data });
            host.enumerate_and_loopback(&[64], init.param_int("ADDR").unwrap_or(5) as u8 + 4, seed ^ 5);
            if let Some(u) = init.plusarg("USB3_WARMUX=").and_then(|v| v.parse::<u8>().ok()) {
                // Warm Reset out of a low power state (Figure 6-34): the upstream port first answers the LFPS as an exit handshake, then declares the Warm Reset
                host.jobs.push_back(Job::GoUx(match u {
                    1 => Ux::U1,
                    2 => Ux::U2,
                    _ => Ux::U3,
                }));
                host.jobs.push_back(Job::Delay(5000));
            }
            host.jobs.push_back(Job::WarmReset);
            host.enumerate_and_loopback(&[64], init.param_int("ADDR").unwrap_or(5) as u8 + 8, seed ^ 9);
            host.job_timeout = 500_000_000;
        } else if pm != 0 {
            // device-initiated power management scenario (the RTL needs DEV_PM_IDLE / ECHO_DELAY / DEV_WAKE / U3_WAKE): enable function remote wake, let the device request U1,
            // leave U1 / U2 by the device's ERDY, suspend to U3 and let the device wake the link and send FUNCTION_WAKE. PM 2 (or +USB3_NOWAKE_ENABLE) does not enable remote wake.
            let nowake = pm == 2 || init.test_plusarg("USB3_NOWAKE_ENABLE");
            let data: Vec<u8> = (0..300u32).map(|i| (i * 3) as u8).collect();
            let idx: u16 = if nowake { 0x0100 } else { 0x0200 };
            let mut s = [0x01u8, 3, 0, 0, 0, 0, 0, 0];
            s[4..6].copy_from_slice(&idx.to_le_bytes());
            // U1_ENABLE (selector 48, device recipient): lets the device initiate U1 entry (9.4.9)
            if !nowake {
                host.jobs.push_back(Job::Control { setup: [0x00, 3, 48, 0, 0, 0, 0, 0], out: Vec::new() });
            }
            host.jobs.push_back(Job::Control { setup: s, out: Vec::new() });
            if !nowake {
                host.jobs.push_back(Job::WaitLink(L::U1));
                host.jobs.push_back(Job::Delay(4000));
                host.jobs.push_back(Job::BulkOut(data.clone()));
                host.jobs.push_back(Job::BulkIn { expect: data.clone() });
                for ux in [Ux::U1, Ux::U2] {
                    host.jobs.push_back(Job::BulkOut(data.clone()));
                    host.jobs.push_back(Job::BulkInUx { expect: data.clone(), ux });
                }
            }
            host.jobs.push_back(Job::GoUx(Ux::U3));
            if !nowake {
                host.jobs.push_back(Job::WaitNotification(NOTIF_FUNCTION_WAKE));
            }
            host.jobs.push_back(Job::WaitU0);
            host.jobs.push_back(Job::BulkOut(data.clone()));
            host.jobs.push_back(Job::BulkIn { expect: data });
            host.job_timeout = 500_000_000;
        }
        Usb3PipeHost {
            p: Ports {
                reset_n: idx_in(init, "reset_n"),
                power_down: idx_in(init, "power_down"),
                tx_data: idx_in(init, "tx_data"),
                tx_data_k: idx_in(init, "tx_data_k"),
                tx_elec_idle: idx_in(init, "tx_elec_idle"),
                tx_detect_rx: idx_in(init, "tx_detect_rx"),
                rx_termination: idx_in(init, "rx_termination"),
                rx_polarity: idx_in(init, "rx_polarity"),
                phy_status: idx_out(init, "phy_status"),
                rx_valid: idx_out(init, "rx_valid"),
                rx_data: idx_out(init, "rx_data"),
                rx_data_k: idx_out(init, "rx_data_k"),
                rx_elec_idle: idx_out(init, "rx_elec_idle"),
                rx_status: idx_out(init, "rx_status"),
            },
            name: init.instance.to_string(),
            host,
            phy: Phy::new(PhyTiming::default()),
            pchk: PipeChecker::default(),
            lchk: Checker::new({
                let mut c = CheckCfg { tseq_sets: tseq, stream_eps: 1 << EP_STREAM, iso_eps: 1 << EP_ISO, iso_mps: ISO_MPS as u16, ..Default::default() };
                if warm != 0 {
                    // scaled Warm Reset limits (defined here): tReset 0.8..1.2 x WARM, the upstream declares the detection within 0.1..0.5 x WARM, bursts of at least WARM / 12 are read as Warm Reset
                    c.warm_class = warm / 12;
                    c.treset = (warm * 8 / 10, warm * 12 / 10);
                    c.treset_delay = (warm / 10, warm / 2);
                }
                c
            }),
            enc: Encoder::default(),
            dec: LineDec { rd: Rd::Minus, free: true },
            line_to_phy: LineItem::Idle,
            out: PhySigs { rx_elec_idle: true, phy_status: true, ..Default::default() },
            cyc: 0,
            quiet: init.test_plusarg("USB3_QUIET"),
            printed_l: 0,
            printed_p: 0,
            first_violation: None,
            settle: init.plusarg("USB3_SETTLE=").and_then(|v| v.parse().ok()).unwrap_or(20_000),
            reported: false,
            ux_phase,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        let x = [p.reset_n, p.power_down, p.tx_data, p.tx_data_k, p.tx_elec_idle, p.tx_detect_rx, p.rx_termination, p.rx_polarity].iter().any(|&i| io.input_has_x(i));
        let reset_n = !io.input_has_x(p.reset_n) && io.input_u64(p.reset_n) & 1 != 0;
        let m = MacSigs {
            reset_n,
            power_down: if io.input_has_x(p.power_down) { 2 } else { (io.input_u64(p.power_down) & 3) as u8 },
            tx_data: (io.input_u64(p.tx_data) & 0xff) as u8,
            tx_data_k: io.input_u64(p.tx_data_k) & 1 != 0,
            tx_elec_idle: io.input_has_x(p.tx_elec_idle) || io.input_u64(p.tx_elec_idle) & 1 != 0,
            tx_detect_rx: !io.input_has_x(p.tx_detect_rx) && io.input_u64(p.tx_detect_rx) & 1 != 0,
            rx_termination: !io.input_has_x(p.rx_termination) && io.input_u64(p.rx_termination) & 1 != 0,
            rx_polarity: !io.input_has_x(p.rx_polarity) && io.input_u64(p.rx_polarity) & 1 != 0,
            rx_eidetect_disable: false,
            ..Default::default()
        };
        let _ = x;
        self.cyc += 1;
        let far = self.host.mac.term_on;
        let (ph, line_out) = self.phy.tick(&m, self.line_to_phy, far);
        self.pchk.cycle(&m, &ph, self.line_to_phy, line_out, far);
        // the host runs once the MAC is out of reset (its link starts when the device terminates)
        let rx_item = self.dec.dec(line_out);
        let tx_item = if reset_n { self.host.tick(rx_item, self.phy.term_out) } else { Item::Idle };
        let host_line = self.enc.enc(tx_item);
        self.lchk.feed(0, self.cyc, host_line);
        self.lchk.feed(1, self.cyc, line_out);
        self.line_to_phy = host_line;
        self.out = ph;
        self.report(io);
        self.drive(io);
    }
}

impl Usb3PipeHost {
    fn drive(&self, io: &mut Io<'_>) {
        let o = &self.out;
        io.set_output(self.p.phy_status, u64::from(o.phy_status));
        io.set_output(self.p.rx_valid, u64::from(o.rx_valid));
        io.set_output(self.p.rx_data, u64::from(o.rx_data));
        io.set_output(self.p.rx_data_k, u64::from(o.rx_data_k));
        io.set_output(self.p.rx_elec_idle, u64::from(o.rx_elec_idle));
        io.set_output(self.p.rx_status, u64::from(o.rx_status));
    }

    fn report(&mut self, io: &mut Io<'_>) {
        let lv = &self.lchk.v;
        while self.printed_l < lv.len() {
            if !self.quiet && self.printed_l < PRINT_LIMIT {
                io.print(&format!("USB3 VIOLATION [{}] {}\n", self.name, lv[self.printed_l]));
            }
            self.printed_l += 1;
            self.first_violation.get_or_insert(self.cyc);
        }
        let pv = &self.pchk.v;
        while self.printed_p < pv.len() {
            if !self.quiet && self.printed_p < PRINT_LIMIT {
                io.print(&format!("PIPE VIOLATION [{}] {}\n", self.name, pv[self.printed_p]));
            }
            self.printed_p += 1;
            self.first_violation.get_or_insert(self.cyc);
        }
        if self.reported {
            return;
        }
        let violated = self.first_violation.is_some();
        let ended = self.host.stats.done;
        let settled = self.first_violation.is_some_and(|c| self.cyc > c + self.settle);
        if !(ended || settled) {
            return;
        }
        self.reported = true;
        self.lchk.finish(self.cyc);
        let (nl, np) = (self.lchk.v.len(), self.pchk.v.len());
        for v in &self.lchk.v[self.printed_l.min(nl)..] {
            io.print(&format!("USB3 VIOLATION [{}] {v}\n", self.name));
        }
        let mut ids: Vec<&str> = self.lchk.v.iter().map(|v| v.rule.id()).chain(self.pchk.v.iter().map(|v| v.rule.id())).collect();
        ids.sort_unstable();
        ids.dedup();
        let s = &self.host.stats;
        let m = &self.host.mac.stats;
        if violated || s.failed.is_some() {
            let why = match (&s.failed, violated) {
                (Some(f), true) => format!("{f}; link violations {nl}, PIPE violations {np}"),
                (Some(f), false) => f.clone(),
                (None, _) => format!("link violations {nl}, PIPE violations {np}"),
            };
            io.print(&format!("USB3 E2E FAIL [{}]: {why}\n", self.name));
        } else {
            io.print(&format!(
                "USB3 E2E PASS [{}] controls={} bulk_out={} bulk_in={} u1_entries={} u2_entries={} ux_exits={} recoveries={} itps={} hp_tx={} hp_rx={} ux_phase={} u3_entries={} dev_ux_entries={} dev_exits={} notifs={} hot_resets={} warm_resets={} streams={} iso_intervals={} cycles={} link_violations=0 pipe_violations=0\n",
                self.name, s.controls, s.bulk_out_bytes, s.bulk_in_bytes, m.u1_entries, m.u2_entries, m.ux_exits, m.recoveries, s.itps, m.hp_tx, m.hp_rx, self.ux_phase as u8,
                m.u3_entries, (m.u1_entries + m.u2_entries + m.u3_entries).saturating_sub(m.lgo_tx), m.ux_exits.saturating_sub(m.exits_initiated), s.notifications.len(), s.hot_resets, s.warm_resets, s.streams, s.iso_intervals, self.cyc
            ));
        }
        io.print(&format!("USB3 RULES [{}] {}\n", self.name, ids.join(" ")));
        io.finish();
    }
}
