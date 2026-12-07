// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Serial ATA host and device partners as Carcilator foreign modules (clocked by `clk`, one OOB unit interval = 667 ps).
//!
//! `SataHost` is a host (OOB, Link, transport, a command program) and `SataDevice` a device model at the pins; both can carry the rule checker, which
//! watches both directions of the cable at their pins. The pins of one direction: `burst`, `dwv`, `sym[39:0]`, `mode[1:0]`, `spd[1:0]` (`sata::endpoint`).
//!
//! Parameters: `CHECK` (the checker is on), `MAXGEN`, `SEED`, `RUN_US` (end of the run), `PROG` (0 basic, 1 full). Plusargs: `+SATA_FAULT=<name>` (a defect of
//! `sata::faults::FAULTS`: its host half is applied to `SataHost`, its device half to `SataDevice`), `+SATA_SEED=n`, `+SATA_RUN_US=n`, `+SATA_QUIET`, `+SATA_TRACE`.
//! Output lines: `SATA VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`, at the end `SATA E2E PASS [<instance>] <counters>` or
//! `SATA E2E FAIL [<instance>]: <reason>`, then `SATA RULES [<instance>] <sorted ids>`, then `$finish`.

#![allow(clippy::type_complexity)]

use carcilator_rt::foreign::{Foreign, Init, Io};
use sata::checker::CheckCfg;
use sata::device::Device;
use sata::endpoint::{Endpoint, Pins, Tap, CLK_PS};
use sata::faults::{mix_seed, scenario_with, Scn};
use sata::host::{Cmd, Host};
use sata::oob::Speed;
use sata::Ps;

fn idx_in(init: &Init<'_>, n: &str) -> usize {
    init.input_index(n).unwrap_or_else(|| panic!("sata-carc: instance {} has no input port `{n}`", init.instance))
}

fn idx_out(init: &Init<'_>, n: &str) -> usize {
    init.output_index(n).unwrap_or_else(|| panic!("sata-carc: instance {} has no output port `{n}`", init.instance))
}

struct PinIdx {
    burst: usize,
    dwv: usize,
    sym: usize,
    mode: usize,
    spd: usize,
}

fn speed_of(n: i64) -> Speed {
    match n {
        1 => Speed::G1,
        2 => Speed::G2,
        _ => Speed::G3,
    }
}

/// What both partners share: the endpoint, the tap and the reporting.
struct Common {
    name: String,
    rx: PinIdx,
    tx: PinIdx,
    ep: Endpoint,
    tap: Tap,
    host_side: bool,
    check: bool,
    wire: Option<sata::faults::Wire>,
    run_ps: Ps,
    quiet: bool,
    printed: usize,
    done: bool,
    fault: Option<String>,
    prog: i64,
    /// The host runs the program of the SV reference device (`basic_program`): the counters `ncq_ok` and `pio_ok` apply.
    ref_prog: bool,
    /// Ask the device for Partial at this time (the fault of the power state runs).
    pm_at: Option<Ps>,
    wake_at: Option<Ps>,
    pm_slumber: bool,
    /// The DEVSLP sideband (8.5): the host partner drives `devslp` from this schedule `(assert, negate)`, the device partner reads it from its pin.
    devslp_at: Option<(Ps, Ps)>,
    devslp_pin: usize,
    devslp_level: bool,
}

fn read_pins(io: &Io<'_>, p: &PinIdx) -> Pins {
    let b = |i: usize| !io.input_has_x(i) && io.input_u64(i) & 1 != 0;
    let u = |i: usize| if io.input_has_x(i) { 0 } else { io.input_u64(i) };
    Pins { burst: b(p.burst), dwv: b(p.dwv), sym: Pins::from_sym40(u(p.sym)), mode: (u(p.mode) & 3) as u8, spd: (u(p.spd) & 3) as u8 }
}

fn write_pins(io: &mut Io<'_>, p: &PinIdx, v: &Pins) {
    io.set_output(p.burst, u64::from(v.burst));
    io.set_output(p.dwv, u64::from(v.dwv));
    io.set_output(p.sym, v.sym40());
    io.set_output(p.mode, u64::from(v.mode));
    io.set_output(p.spd, u64::from(v.spd));
}

impl Common {
    fn build(init: &Init<'_>, host_side: bool) -> Common {
        let g = |n: &str, d: i64| init.param_int(n).unwrap_or(d);
        let mut scn = Scn::new();
        let fault = init.plusarg("SATA_FAULT=").map(str::to_string);
        if let Some(f) = &fault {
            scn = scenario_with(f).unwrap_or_else(|| panic!("sata-carc: unknown fault {f}"));
        }
        scn.seed = init.plusarg("SATA_SEED=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(g("SEED", 1) as u32);
        let maxgen = speed_of(g("MAXGEN", 3));
        let prog = g("PROG", 0);
        let ep = if host_side {
            let mut cfg = scn.hphy;
            if !(fault.is_some() && scn.hphy.max != Speed::G3) {
                cfg.max = maxgen;
            }
            let mut hl = scn.hlink;
            hl.seed = mix_seed(scn.seed);
            let mut host = Host::new(hl);
            host.faults = scn.hf;
            host.depth = scn.dev.depth;
            for (i, b) in host.mem.iter_mut().take(1 << 16).enumerate() {
                *b = (i as u32).wrapping_mul(97).wrapping_add(i as u32 >> 8) as u8;
            }
            let basic = init.test_plusarg("SATA_BASIC") || (fault.is_none() && prog != 1);
            let program = if scn.cmds.is_none() && basic { basic_program(!init.test_plusarg("SATA_NOAUTO")) } else { scn.program() };
            if init.test_plusarg("SATA_STALL") {
                // random HOLD / FIFO pressure on the host link (the seed varies the pattern)
                host.link.cfg.tx_stall = 24;
                host.link.cfg.rx_stall = 24;
                host.link.cfg.fifo_busy = 32;
            }
            if init.test_plusarg("SATA_CONT") {
                host.link.cfg.cont = true;
            }
            for c in program {
                host.issue(c);
            }
            let mut e = Endpoint::host(cfg, host);
            e.reset_until = 0;
            e
        } else {
            let mut cfg = scn.dphy;
            if !(fault.is_some() && scn.dphy.max != Speed::G3) {
                cfg.max = maxgen;
            }
            let mut dc = scn.dev;
            dc.max_speed = cfg.max;
            dc.link.seed = mix_seed(scn.seed.wrapping_add(1000));
            dc.seed = mix_seed(scn.seed.wrapping_add(2000));
            dc.link.host = false;
            let mut dev = Device::new(dc);
            dev.faults = scn.df;
            let mut e = Endpoint::device(cfg, dev);
            e.reset_until = scn.dev_reset_until;
            e
        };
        let check = g("CHECK", 1) != 0;
        let mut cc: CheckCfg = scn.check;
        cc.device_present = true;
        let run_us = init.plusarg("SATA_RUN_US=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(g("RUN_US", 2500) as u64);
        let pm_at = if scn.pm_early && host_side {
            Some(0)
        } else if scn.pm && host_side {
            Some(scn.run_ps)
        } else {
            None
        };
        // the wake request of the end that asks for it (the host side partner or the device partner), 200 us after the power management request
        let wake_at = if scn.pm && ((scn.wake == 1 && host_side) || (scn.wake == 2 && !host_side)) { Some(scn.run_ps + sata::faults::PM_SETTLE) } else { None };
        let pm_slumber = scn.pm_slumber;
        // asserted at the end of the program, or PM_SETTLE after the power management request when the pair idles in Partial / Slumber (8.5.1.2 b)
        let devslp_start = scn.run_ps + if scn.pm { sata::faults::PM_SETTLE } else { 0 };
        let devslp_at = scn.devslp.map(|hold| (devslp_start, devslp_start + hold));
        let devslp_extra = scn.devslp.map_or(0, |hold| hold + scn.devslp_tail);
        let run_ps = if fault.is_some() { run_us.max(scn.run_ps / 1_000_000) * 1_000_000 } else { run_us * 1_000_000 } + if scn.pm { sata::faults::PM_SETTLE + scn.wake_tail } else { 0 } + devslp_extra;
        let scn_cmds_none = scn.cmds.is_none();
        let fault_is_none = fault.is_none();
        let pin = |p: &str, out: bool| {
            let f = |n: &str| format!("{p}_{n}");
            if out {
                PinIdx { burst: idx_out(init, &f("burst")), dwv: idx_out(init, &f("dwv")), sym: idx_out(init, &f("sym")), mode: idx_out(init, &f("mode")), spd: idx_out(init, &f("spd")) }
            } else {
                PinIdx { burst: idx_in(init, &f("burst")), dwv: idx_in(init, &f("dwv")), sym: idx_in(init, &f("sym")), mode: idx_in(init, &f("mode")), spd: idx_in(init, &f("spd")) }
            }
        };
        Common {
            name: init.instance.to_string(),
            rx: pin("rx", false),
            tx: pin("tx", true),
            ep,
            tap: Tap::new(cc),
            host_side,
            check,
            wire: scn.wire,
            run_ps,
            quiet: init.test_plusarg("SATA_QUIET"),
            printed: 0,
            done: false,
            fault,
            prog,
            ref_prog: host_side && scn_cmds_none && (init.test_plusarg("SATA_BASIC") || (fault_is_none && prog != 1)),
            pm_at,
            wake_at,
            pm_slumber,
            devslp_at: if host_side { devslp_at } else { None },
            devslp_pin: if host_side { idx_out(init, "devslp") } else { idx_in(init, "devslp") },
            devslp_level: false,
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let now = io.time();
        if self.pm_at.is_some_and(|t| now >= t) {
            self.pm_at = None;
            if let Some(h) = self.ep.host_mut() {
                h.request_pm(self.pm_slumber);
            }
        }
        if self.wake_at.is_some_and(|t| now >= t) {
            self.wake_at = None;
            self.ep.wake();
        }
        // the DEVSLP sideband: the host drives it, both ends of the cable (and the checker, which sits at the host) see its edges
        let level = if self.host_side {
            self.devslp_at.is_some_and(|(on, off)| now >= on && now < off)
        } else {
            !io.input_has_x(self.devslp_pin) && io.input_u64(self.devslp_pin) & 1 != 0
        };
        if level != self.devslp_level {
            self.devslp_level = level;
            self.ep.devslp = level;
            if self.host_side {
                self.tap.chk.devslp(now, level);
            }
        }
        if self.host_side {
            io.set_output(self.devslp_pin, u64::from(level));
        }
        let mut rx = read_pins(io, &self.rx);
        if let Some(w) = self.wire {
            // the wire defect acts on the device direction before anybody sees it
            w(now, 1, &mut rx);
        }
        let tx = self.ep.step(now, &rx);
        if self.check && !self.done {
            if self.host_side {
                self.tap.clock(now, &tx, &rx);
            } else {
                self.tap.clock(now, &rx, &tx);
            }
            while self.printed < self.tap.chk.violations.len() {
                let v = &self.tap.chk.violations[self.printed];
                if !self.quiet && self.printed < 40 {
                    io.print(&format!("SATA VIOLATION [{}] {}\n", self.name, v));
                }
                self.printed += 1;
            }
        }
        write_pins(io, &self.tx, &tx);
        if now >= self.run_ps && !self.done {
            self.done = true;
            self.report(now, io);
        }
    }

    fn report(&mut self, now: Ps, io: &mut Io<'_>) {
        let mut why: Vec<String> = vec![];
        let mut counters = String::new();
        if self.check {
            self.tap.chk.finish(now);
        }
        let ids = self.tap.chk.ids();
        let gen_ = self.ep.negotiated().map(|s| s as u8).unwrap_or(0);
        if let Some(h) = self.ep.host_mut() {
            let data_ok = h.mem[0x1000..0x1000 + 2048] == h.mem[0x4000..0x4000 + 2048];
            counters = format!("frames={} completed={} ncq={} gen={} data_ok={}", self.tap.chk.frames, h.stats.completed, h.stats.ncq_completed, gen_, u8::from(data_ok));
            // the program of the SV reference device: the queued reads return what the queued writes stored (also a transfer of two Data FISes), the PIO block
            // written is read back by a DMA read, and several queued commands were outstanding at once
            let mut ncq_ok = (0..3usize).all(|t| h.mem[0x1000..0x1400] == h.mem[0x10000 + 0x1000 * t..0x10000 + 0x1000 * t + 0x400]);
            ncq_ok &= h.mem[0x2000..0x2000 + 17 * 512] == h.mem[0x22000..0x22000 + 17 * 512];
            let pio_ok = (0..1024usize).all(|i| h.mem[0x6000 + i] == (i as u32 * 5) as u8);
            if self.ref_prog {
                counters += &format!(" ncq_ok={} pio_ok={} maxq={}", u8::from(ncq_ok), u8::from(pio_ok), h.stats.ncq_max);
            }
            if self.fault.is_none() {
                let want = if self.prog == 1 { 8 } else if self.ref_prog { 6 } else { 5 };
                if h.stats.completed < want {
                    why.push(format!("only {} commands completed (want {})", h.stats.completed, want));
                }
                if self.ref_prog && !(ncq_ok && pio_ok) {
                    why.push("the queued or PIO data read back differs from the data written".into());
                }
                let want_ncq = if self.ref_prog { 8 } else if self.prog == 1 { 6 } else { 0 };
                if h.stats.ncq_completed < want_ncq {
                    why.push(format!("only {} queued commands completed", h.stats.ncq_completed));
                }
                if !data_ok {
                    why.push("the DMA read-back differs from the data written".into());
                }
                if gen_ == 0 {
                    why.push("the link never came up".into());
                }
            }
        }
        if self.check && !ids.is_empty() {
            why.push(format!("rules {}", ids.join(",")));
        }
        if self.check && self.fault.is_some() && ids.is_empty() {
            why.push("the defect was not caught".into());
        }
        if why.is_empty() {
            io.print(&format!("SATA E2E PASS [{}] {}\n", self.name, counters));
        } else {
            io.print(&format!("SATA E2E FAIL [{}]: {}\n", self.name, why.join("; ")));
        }
        if self.check {
            io.print(&format!("SATA RULES [{}] {}\n", self.name, ids.join(",")));
        }
        io.finish();
    }
}

/// The program of the runs against the SV reference device (which implements the non-queued commands): IDENTIFY, SET FEATURES, DMA write and read, FLUSH.
fn basic_program(auto: bool) -> Vec<Cmd> {
    let mut v = vec![Cmd::Identify];
    if auto {
        v.push(Cmd::SetFeatures { feat: 0x10, code: 2 });
    }
    v.push(Cmd::WriteDma { lba: 64, n: 4, addr: 0x1000 });
    v.push(Cmd::ReadDma { lba: 64, n: 4, addr: 0x4000 });
    // NCQ: six commands outstanding, a write of 17 sectors (two Data FISes) and its read back
    for t in 0..3u8 {
        v.push(Cmd::WriteNcq { tag: t, lba: 200 + 8 * u64::from(t), n: 2, addr: 0x1000 });
    }
    v.push(Cmd::WriteNcq { tag: 3, lba: 400, n: 17, addr: 0x2000 });
    for t in 0..3u8 {
        v.push(Cmd::ReadNcq { tag: t + 8, lba: 200 + 8 * u64::from(t), n: 2, addr: 0x10000 + 0x1000 * u64::from(t) });
    }
    v.push(Cmd::ReadNcq { tag: 12, lba: 400, n: 17, addr: 0x22000 });
    v.push(Cmd::Flush);
    // PIO data-out of two blocks, read back with a DMA read
    v.push(Cmd::WritePio { lba: 300, data: (0..1024u32).map(|i| (i * 5) as u8).collect() });
    v.push(Cmd::ReadDma { lba: 300, n: 2, addr: 0x6000 });
    v
}

/// The host partner.
pub struct SataHost {
    c: Common,
}

impl Foreign for SataHost {
    const CLOCKED: bool = true;
    fn new(init: &Init<'_>) -> Self {
        SataHost { c: Common::build(init, true) }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        write_pins(io, &self.c.tx, &Pins::default());
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        self.c.eval(io);
    }
}

/// The device partner.
pub struct SataDevice {
    c: Common,
}

impl Foreign for SataDevice {
    const CLOCKED: bool = true;
    fn new(init: &Init<'_>) -> Self {
        SataDevice { c: Common::build(init, false) }
    }
    fn reset(&mut self, io: &mut Io<'_>) {
        write_pins(io, &self.c.tx, &Pins::default());
    }
    fn eval(&mut self, io: &mut Io<'_>) {
        self.c.eval(io);
    }
}

/// One clock of the testbench in ps (for the generated shell).
pub const CLOCK_PS: u64 = CLK_PS;
