// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SD memory card foreign modules: [`SdHost`] (the scripted host driver: initialisation, then a read / write / erase scoreboard or a
//! file read from a generated FAT image), [`SdCard`] (the card model, SD bus mode and SPI mode on the same pins) and [`SdMonitor`] (the
//! protocol checker).
//!
//! Pins. `clk`, `cmd`, `dat[3:0]` are the bus after the pull-ups and the wired AND of the testbench (`cmd = (h_o | ~h_oe) & (c_o | ~c_oe)`,
//! the same for every DAT line). The host drives `clk` and, with `cmd_o` / `cmd_oe` / `dat_o` / `dat_oe`, the CMD and DAT lines; the card
//! drives the lines with its own `cmd_o` / `cmd_oe` / `dat_o` / `dat_oe`. SPI mode uses the same pins: CMD = DI, DAT0 = DO, DAT3 = CS.
//! The monitor takes the bus and both sides' output enables.
//!
//! The scenario (the same for the three modules, so it is read from the same places): parameters `SPI`, `BUS4`, `HC`, `CRC`, `FAT`
//! and the plusargs `+SD_SPI=1 +SD_BUS4=1 +SD_HC=1 +SD_CRC=1 +SD_FAT=16|32`; `+SD_FAULT=<name>` selects one of the one-step faults of
//! `periph::sd::Fault` (the host module injects the `host` ones, the card module the `card` ones) together with the scenario that
//! fault is defined in (`periph::sd::scenario::scenario`: the unit-test negatives and the end-to-end runs are the same runs).
//!
//! Every module is combinational; the testbench connects a `wake` clock of 2 ns (an evaluation at least every 1 ns, on both edges): the
//! models are exact at multiples of 1 ps that are multiples of 1 ns (the `cadence_independence_and_scenarios` test of `periph` runs the
//! scenarios on a 1 ns bench with identical results).

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::Ps;
use periph::sd::fault::Fault;
use periph::sd::scenario::{Sc, parts, scenario};
use periph::sd::{Bus, Card, Checker, Drive, Host, Rule};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn flag(init: &Init<'_>, name: &str) -> bool {
    match init.plusarg(&format!("SD_{name}=")) {
        Some(v) => v != "0",
        None => param(init, name, 0) != 0,
    }
}

/// The scenario and the fault of this run.
fn scn(init: &Init<'_>) -> (Sc, Fault) {
    let fault = match init.plusarg("SD_FAULT=") {
        Some(n) => Fault::parse(n).unwrap_or_else(|| panic!("sd: unknown +SD_FAULT={n}")),
        None => Fault::None,
    };
    let mut sc = if fault == Fault::None { Sc::new() } else { scenario(fault) };
    sc.spi |= flag(init, "SPI");
    sc.bus4 |= flag(init, "BUS4") && !sc.spi;
    sc.hc |= flag(init, "HC");
    sc.crc_on |= flag(init, "CRC") && sc.spi;
    sc.scaled |= flag(init, "SCALED");
    sc.fat = init.plusarg("SD_FAT=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "FAT", 0) as u32);
    (sc, fault)
}

fn bus_in(io: &Io<'_>, clk: bool, cmd: usize, dat: usize) -> Bus {
    let d = if io.input_has_x(dat) { 0xf } else { (val(io, dat) & 0xf) as u8 };
    Bus { clk, cmd: bit(io, cmd, true), dat: d }
}

// ---------------------------------------------------------------------------------------------------------------- host driver

pub struct SdHost {
    host: Host,
    rep: Reporter,
    tb: TimeBase,
    clk: bool,
    reported: bool,
    wake: usize,
    cmd: usize,
    dat: usize,
    o_clk: usize,
    o_cmd: usize,
    o_cmd_oe: usize,
    o_dat: usize,
    o_dat_oe: usize,
    o_done: usize,
    o_fail: usize,
}

impl Foreign for SdHost {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (sc, fault) = scn(init);
        let (host, _, _) = parts(&sc, fault);
        SdHost {
            host,
            rep: Reporter::new("SD", init),
            tb: TimeBase::new(init),
            clk: false,
            reported: false,
            wake: idx_in(init, "wake"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            o_clk: idx_out(init, "clk"),
            o_cmd: idx_out(init, "cmd_o"),
            o_cmd_oe: idx_out(init, "cmd_oe"),
            o_dat: idx_out(init, "dat_o"),
            o_dat_oe: idx_out(init, "dat_oe"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_clk, 0);
        io.set_output(self.o_cmd, 1);
        io.set_output(self.o_cmd_oe, 0);
        io.set_output(self.o_dat, 0xf);
        io.set_output(self.o_dat_oe, 0);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SD host", w);
        let t: Ps = self.tb.ps(io);
        let bus = bus_in(io, self.clk, self.cmd, self.dat);
        let (clk, d) = self.host.eval(t, &bus);
        self.clk = clk;
        let finished = self.host.finished;
        let problems = self.host.problems();
        if finished && !self.reported {
            self.reported = true;
            if problems.is_empty() {
                io.print(&format!("SD E2E PASS [{}] outcomes={} t={} ps\n", self.rep.name, self.host.outcomes.len(), t));
            } else {
                io.print(&format!("SD E2E FAIL [{}]: {} problems, first: {}\n", self.rep.name, problems.len(), problems[0]));
            }
        }
        io.set_output(self.o_clk, u64::from(clk));
        io.set_output(self.o_cmd, u64::from(d.cmd || !d.cmd_oe));
        io.set_output(self.o_cmd_oe, u64::from(d.cmd_oe));
        io.set_output(self.o_dat, u64::from(d.dat));
        io.set_output(self.o_dat_oe, u64::from(d.dat_oe));
        io.set_output(self.o_done, u64::from(finished));
        io.set_output(self.o_fail, u64::from(!problems.is_empty()));
    }
}

// ---------------------------------------------------------------------------------------------------------------- card

pub struct SdCard {
    card: Card,
    tb: TimeBase,
    wake: usize,
    clk: usize,
    cmd: usize,
    dat: usize,
    o_cmd: usize,
    o_cmd_oe: usize,
    o_dat: usize,
    o_dat_oe: usize,
}

impl Foreign for SdCard {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (sc, fault) = scn(init);
        let (_, card, _) = parts(&sc, fault);
        SdCard {
            card,
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            clk: idx_in(init, "clk"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            o_cmd: idx_out(init, "cmd_o"),
            o_cmd_oe: idx_out(init, "cmd_oe"),
            o_dat: idx_out(init, "dat_o"),
            o_dat_oe: idx_out(init, "dat_oe"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_cmd, 1);
        io.set_output(self.o_cmd_oe, 0);
        io.set_output(self.o_dat, 0xf);
        io.set_output(self.o_dat_oe, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SD card", w);
        let t: Ps = self.tb.ps(io);
        let bus = bus_in(io, bit(io, self.clk, false), self.cmd, self.dat);
        let d = self.card.eval(t, &bus);
        io.set_output(self.o_cmd, u64::from(d.cmd || !d.cmd_oe));
        io.set_output(self.o_cmd_oe, u64::from(d.cmd_oe));
        io.set_output(self.o_dat, u64::from(d.dat));
        io.set_output(self.o_dat_oe, u64::from(d.dat_oe));
    }
}

// ---------------------------------------------------------------------------------------------------------------- monitor

pub struct SdMonitor {
    ck: Checker,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    clk: usize,
    cmd: usize,
    dat: usize,
    h_cmd_oe: usize,
    h_dat_oe: usize,
    c_cmd_oe: usize,
    c_dat_oe: usize,
    o_viol: usize,
    done: bool,
}

impl Foreign for SdMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let (sc, fault) = scn(init);
        let (_, _, ccfg) = parts(&sc, fault);
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        SdMonitor {
            ck: Checker::new(ccfg),
            rep: Reporter::new("SD", init),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            clk: idx_in(init, "clk"),
            cmd: idx_in(init, "cmd"),
            dat: idx_in(init, "dat"),
            h_cmd_oe: idx_in(init, "h_cmd_oe"),
            h_dat_oe: idx_in(init, "h_dat_oe"),
            c_cmd_oe: idx_in(init, "c_cmd_oe"),
            c_dat_oe: idx_in(init, "c_dat_oe"),
            o_viol: idx_out(init, "viol"),
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SD monitor", w);
        if io.input_has_x(self.clk) {
            // before the drivers' time-0 outputs are applied the lines are unknown: not an observation
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let t: Ps = self.tb.ps(io);
        let bus = bus_in(io, bit(io, self.clk, false), self.cmd, self.dat);
        let oe = |io: &Io<'_>, i: usize| if io.input_has_x(i) { 0 } else { (val(io, i) & 0xf) as u8 };
        let h = Drive { cmd: bus.cmd, cmd_oe: oe(io, self.h_cmd_oe) & 1 != 0, dat: bus.dat, dat_oe: oe(io, self.h_dat_oe) };
        let c = Drive { cmd: bus.cmd, cmd_oe: oe(io, self.c_cmd_oe) & 1 != 0, dat: bus.dat, dat_oe: oe(io, self.c_dat_oe) };
        self.ck.eval(t, &bus, &h, &c);
        for v in self.ck.take_violations() {
            let v: periph::Violation<Rule> = v;
            self.rep.violation(io, &v);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for SdMonitor {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("SD VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
