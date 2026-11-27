// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! SPI foreign modules: [`SpiController`] (scripted traffic with a scoreboard), [`SpiFlash`] (the W25Q128JV model as a target) and
//! [`SpiMonitor`] (the checker).
//!
//! Ports: `wake`; controller outputs `sclk` `cs_n` `io_o[3:0]` `io_oe[3:0]` `done` `fail`, input `io[3:0]` (the resolved lanes);
//! flash input `sclk` `cs_n` `io[3:0]`, outputs `io_o[3:0]` `io_oe[3:0]`; monitor inputs `sclk` `cs_n` `io[3:0]` `c_oe[3:0]` `t_oe[3:0]`,
//! output `viol[31:0]`.
//!
//! Controller parameters: `MODE` (0-3), `LSB`, `HALF_PS` (half SCLK period), `SCRIPT` 0 (the RTL memory target of
//! `rtl/periph_ref/spi_target.sv`: ID 9Fh, write 02h, read 03h, dual read 3Bh, quad read 6Bh), 1 (the W25Q flash: ID, QE, page
//! program, sector erase with busy polling, reads 03h 0Bh 3Bh 6Bh BBh EBh), `N`, `SEED`. Plusargs: `+SPI_FAULT=<tslch|tchsh|tshsl|cpol>`
//! (controller side faults the monitor must catch), `+SPI_SEED=n`, `+SPI_N=n`.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::spi::controller::{Controller, ControllerCfg, Phase, Xfer, XferResult};
use periph::spi::flash::{Flash, FlashTiming};
use periph::spi::target::{Target, TargetCfg};
use periph::spi::{Checker, CheckerCfg, Lanes, Mode, Pins, Width};
use periph::{NS, Ps, Rng};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

enum Step {
    X(Xfer, Option<Vec<u8>>),
    /// Poll status register 1 until BUSY clears.
    Poll,
}

pub struct SpiController {
    ctrl: Controller,
    tb: TimeBase,
    rep: Reporter,
    steps: VecDeque<Step>,
    expect: VecDeque<Option<Vec<u8>>>,
    polling: bool,
    processed: usize,
    fails: Vec<String>,
    reported: bool,
    started: bool,
    start_ps: Ps,
    polls: u64,
    wake: usize,
    io: usize,
    o_sclk: usize,
    o_cs: usize,
    o_io: usize,
    o_oe: usize,
    o_done: usize,
    o_fail: usize,
    last: (bool, bool, Lanes),
    total: usize,
}

fn with_addr(op: u8, a: u32) -> Vec<u8> {
    vec![op, (a >> 16) as u8, (a >> 8) as u8, a as u8]
}

impl SpiController {
    /// The RTL memory target script (8-bit addresses, 256 bytes).
    fn mem_script(rng: &mut Rng, n: u32) -> VecDeque<Step> {
        let mut steps = VecDeque::new();
        let mut mem = [0u8; 256];
        steps.push_back(Step::X(Xfer::out_in(&[0x9F], 3), Some(vec![0xA5, 0x5A, 0x01])));
        for _ in 0..n {
            let a = rng.below(256) as usize;
            if rng.below(3) == 0 {
                let k = 1 + rng.below(8) as usize;
                let data: Vec<u8> = (0..k).map(|_| rng.byte()).collect();
                let mut v = vec![0x02, a as u8];
                v.extend(&data);
                for (i, d) in data.iter().enumerate() {
                    mem[(a + i) & 255] = *d;
                }
                steps.push_back(Step::X(Xfer::out(&v), None));
            } else {
                let k = 1 + rng.below(8) as usize;
                let want: Vec<u8> = (0..k).map(|i| mem[(a + i) & 255]).collect();
                let (op, w) = match rng.below(3) {
                    0 => (0x03u8, Width::Single),
                    1 => (0x3B, Width::Dual),
                    _ => (0x6B, Width::Quad),
                };
                let x = if op == 0x03 {
                    Xfer { phases: vec![Phase::Out(vec![op, a as u8], Width::Single), Phase::In(k, w)] }
                } else {
                    Xfer { phases: vec![Phase::Out(vec![op, a as u8], Width::Single), Phase::Dummy(8, Width::Single), Phase::In(k, w)] }
                };
                steps.push_back(Step::X(x, Some(want)));
            }
        }
        steps
    }

    /// The flash script: ID, QE, then page program / sector erase / reads of every kind against a mirror.
    fn flash_script(rng: &mut Rng, n: u32, size: usize) -> VecDeque<Step> {
        let mut steps = VecDeque::new();
        let mut mem = vec![0xFFu8; size];
        let x = |v: Vec<u8>| Step::X(Xfer::out(&v), None);
        steps.push_back(Step::X(Xfer::out_in(&[0x9F], 3), Some(vec![0xEF, 0x40, 0x18])));
        steps.push_back(x(vec![0x06]));
        steps.push_back(x(vec![0x31, 0x02]));
        steps.push_back(Step::Poll);
        for _ in 0..n {
            let sector = (rng.below((size / 4096) as u64) as usize) * 4096;
            steps.push_back(x(vec![0x06]));
            steps.push_back(x(with_addr(0x20, sector as u32)));
            steps.push_back(Step::Poll);
            mem[sector..sector + 4096].fill(0xFF);
            for _ in 0..2 {
                let off = rng.below(4096 - 16) as usize;
                let a = sector + off;
                let k = 1 + rng.below(16) as usize;
                let data: Vec<u8> = (0..k).map(|_| rng.byte()).collect();
                steps.push_back(x(vec![0x06]));
                let mut v = with_addr(0x02, a as u32);
                v.extend(&data);
                steps.push_back(x(v));
                steps.push_back(Step::Poll);
                // page wrap: the program stays inside the 256-byte page
                let page = a & !0xFF;
                for (i, d) in data.iter().enumerate() {
                    mem[page + ((a + i) & 0xFF)] &= *d;
                }
            }
            let a = sector + rng.below(4096 - 32) as usize;
            let k = 1 + rng.below(24) as usize;
            let want = mem[a..a + k].to_vec();
            let ad = with_addr(0x03, a as u32);
            steps.push_back(Step::X(Xfer { phases: vec![Phase::Out(ad, Width::Single), Phase::In(k, Width::Single)] }, Some(want.clone())));
            let ad = with_addr(0x0B, a as u32);
            steps.push_back(Step::X(Xfer { phases: vec![Phase::Out(ad, Width::Single), Phase::Dummy(8, Width::Single), Phase::In(k, Width::Single)] }, Some(want.clone())));
            let ad = with_addr(0x3B, a as u32);
            steps.push_back(Step::X(Xfer { phases: vec![Phase::Out(ad, Width::Single), Phase::Dummy(8, Width::Single), Phase::In(k, Width::Dual)] }, Some(want.clone())));
            let ad = with_addr(0x6B, a as u32);
            steps.push_back(Step::X(Xfer { phases: vec![Phase::Out(ad, Width::Single), Phase::Dummy(8, Width::Single), Phase::In(k, Width::Quad)] }, Some(want.clone())));
            let ad = vec![(a >> 16) as u8, (a >> 8) as u8, a as u8, 0xFF];
            steps.push_back(Step::X(Xfer { phases: vec![Phase::Out(vec![0xBB], Width::Single), Phase::Out(ad.clone(), Width::Dual), Phase::In(k, Width::Dual)] }, Some(want.clone())));
            steps.push_back(Step::X(
                Xfer { phases: vec![Phase::Out(vec![0xEB], Width::Single), Phase::Out(ad, Width::Quad), Phase::Dummy(4, Width::Quad), Phase::In(k, Width::Quad)] },
                Some(want),
            ));
        }
        steps
    }

    fn next_step(&mut self) {
        match self.steps.pop_front() {
            Some(Step::X(x, e)) => {
                self.ctrl.push(x);
                self.expect.push_back(e);
            }
            Some(Step::Poll) => {
                self.polling = true;
                self.ctrl.push(Xfer::out_in(&[0x05], 1));
                self.expect.push_back(None);
            }
            None => {}
        }
    }

    fn consume(&mut self) {
        while self.processed < self.ctrl.results.len() {
            let r: XferResult = self.ctrl.results[self.processed].clone();
            let idx = self.processed;
            self.processed += 1;
            let e = self.expect.pop_front().flatten();
            if self.polling {
                self.polls += 1;
                if r.rx.first().is_some_and(|s| s & 1 != 0) {
                    self.ctrl.push(Xfer::out_in(&[0x05], 1));
                    self.expect.push_back(None);
                    continue;
                }
                self.polling = false;
            } else if let Some(want) = e
                && r.rx != want
            {
                self.fails.push(format!("transfer {idx}: read {:02x?}, expected {want:02x?}", r.rx));
            }
            self.next_step();
        }
    }
}

impl Foreign for SpiController {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut mode = Mode::from_index(param(init, "MODE", 0) as u8);
        let half = param(init, "HALF_PS", 50_000) as Ps;
        let mut cfg = ControllerCfg::new(mode, half);
        cfg.lsb_first = param(init, "LSB", 0) != 0;
        if let Some(f) = init.plusarg("SPI_FAULT=") {
            match f {
                "tslch" => cfg.cs_setup = 0,
                "tchsh" => cfg.cs_hold = 0,
                "tshsl" => cfg.cs_idle = 5 * NS,
                "cpol" => {
                    mode.cpol = !mode.cpol;
                    cfg.mode = mode;
                }
                other => panic!("spi: unknown +SPI_FAULT={other}"),
            }
        }
        let seed = init.plusarg("SPI_SEED=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let n = init.plusarg("SPI_N=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "N", 40) as u32);
        let mut rng = Rng::new(seed);
        let steps = match param(init, "SCRIPT", 0) {
            0 => SpiController::mem_script(&mut rng, n),
            1 => SpiController::flash_script(&mut rng, n, 1usize << param(init, "SIZE_LOG2", 20)),
            s => panic!("spi: SCRIPT {s}"),
        };
        let total = steps.len();
        SpiController {
            ctrl: Controller::new(cfg),
            tb: TimeBase::new(init),
            rep: Reporter::new("SPI", init),
            steps,
            expect: VecDeque::new(),
            polling: false,
            processed: 0,
            fails: Vec::new(),
            reported: false,
            started: false,
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
            polls: 0,
            wake: idx_in(init, "wake"),
            io: idx_in(init, "io"),
            o_sclk: idx_out(init, "sclk"),
            o_cs: idx_out(init, "cs_n"),
            o_io: idx_out(init, "io_o"),
            o_oe: idx_out(init, "io_oe"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
            last: (cfg.mode.cpol, true, Lanes::default()),
            total,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_sclk, u64::from(self.ctrl.cfg.mode.cpol));
        io.set_output(self.o_cs, 1);
        io.set_output(self.o_io, 0);
        io.set_output(self.o_oe, 0);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SPI controller", w);
        let t = self.tb.ps(io);
        if t >= self.start_ps {
            if !self.started {
                self.started = true;
                self.next_step();
            }
            let pins = Pins { sclk: self.last.0, cs_n: self.last.1, io: (val(io, self.io) & 0xf) as u8 };
            self.last = self.ctrl.eval(t, &pins);
            self.consume();
        }
        let finished = self.started && self.ctrl.idle() && self.steps.is_empty() && !self.polling;
        if finished && !self.reported {
            self.reported = true;
            if self.fails.is_empty() {
                io.print(&format!("SPI E2E PASS [{}] steps={} transfers={} polls={} t={} ps\n", self.rep.name, self.total, self.ctrl.transfers, self.polls, t));
            } else {
                io.print(&format!("SPI E2E FAIL [{}]: {} mismatches, first: {}\n", self.rep.name, self.fails.len(), self.fails[0]));
            }
        }
        io.set_output(self.o_sclk, u64::from(self.last.0));
        io.set_output(self.o_cs, u64::from(self.last.1));
        io.set_output(self.o_io, u64::from(self.last.2.val));
        io.set_output(self.o_oe, u64::from(self.last.2.oe));
        io.set_output(self.o_done, u64::from(finished));
        io.set_output(self.o_fail, u64::from(!self.fails.is_empty()));
    }
}

// ---------------------------------------------------------------------------------------------------------------- flash target

pub struct SpiFlash {
    t: Target<Flash>,
    tb: TimeBase,
    wake: usize,
    sclk: usize,
    cs: usize,
    io: usize,
    o_io: usize,
    o_oe: usize,
}

impl Foreign for SpiFlash {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mode = Mode::from_index(param(init, "MODE", 0) as u8);
        let mut f = Flash::with_size(1usize << param(init, "SIZE_LOG2", 20));
        f.timing = FlashTiming::scaled(param(init, "DIV", 200).max(1) as u64);
        SpiFlash {
            t: Target::new(TargetCfg { mode, lsb_first: false }, f),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            sclk: idx_in(init, "sclk"),
            cs: idx_in(init, "cs_n"),
            io: idx_in(init, "io"),
            o_io: idx_out(init, "io_o"),
            o_oe: idx_out(init, "io_oe"),
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_io, 0);
        io.set_output(self.o_oe, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SPI flash", w);
        let t = self.tb.ps(io);
        let pins = Pins { sclk: bit(io, self.sclk, false), cs_n: bit(io, self.cs, true), io: (val(io, self.io) & 0xf) as u8 };
        let l = self.t.eval(t, &pins);
        io.set_output(self.o_io, u64::from(l.val));
        io.set_output(self.o_oe, u64::from(l.oe));
    }
}

// ---------------------------------------------------------------------------------------------------------------- monitor

pub struct SpiMonitor {
    ck: Checker,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    sclk: usize,
    cs: usize,
    io: usize,
    c_oe: usize,
    t_oe: usize,
    o_viol: usize,
    done: bool,
}

impl Foreign for SpiMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mode = Mode::from_index(param(init, "MODE", 0) as u8);
        let mut cfg = CheckerCfg::w25q(mode);
        cfg.flash_aware = param(init, "FLASH", 0) != 0;
        cfg.min_period = param(init, "MIN_PERIOD_PS", 7519) as Ps;
        cfg.whole_bytes = false;
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        SpiMonitor {
            ck: Checker::new(cfg),
            rep: Reporter::new("SPI", init),
            tb: TimeBase::new(init),
            wake: idx_in(init, "wake"),
            sclk: idx_in(init, "sclk"),
            cs: idx_in(init, "cs_n"),
            io: idx_in(init, "io"),
            c_oe: idx_in(init, "c_oe"),
            t_oe: idx_in(init, "t_oe"),
            o_viol: idx_out(init, "viol"),
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "SPI monitor", w);
        if io.input_has_x(self.sclk) || io.input_has_x(self.cs) {
            // before the drivers' time-0 outputs are applied the lines are unknown: not an observation
            io.set_output(self.o_viol, self.rep.total);
            return;
        }
        let t = self.tb.ps(io);
        let pins = Pins { sclk: bit(io, self.sclk, false), cs_n: bit(io, self.cs, true), io: (val(io, self.io) & 0xf) as u8 };
        self.ck.eval(t, &pins, (val(io, self.c_oe) & 0xf) as u8, (val(io, self.t_oe) & 0xf) as u8);
        for v in self.ck.take_violations() {
            self.rep.violation(io, &v);
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for SpiMonitor {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("SPI VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
