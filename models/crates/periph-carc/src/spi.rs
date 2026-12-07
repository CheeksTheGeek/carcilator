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
//! program, sector erase with busy polling, reads 03h 0Bh 3Bh 6Bh BBh EBh), 2 (the flash features: non-volatile and volatile status
//! bits, security registers, individual block locks, erase suspend / resume; `+SPI_PHASE=1` writes the persistence image
//! state, `+SPI_PHASE=2` (a later simulation, with the same `+SPI_IMAGE=<file>` given to the flash) checks it), `N`, `SEED`. Plusargs: `+SPI_FAULT=<tslch|tchsh|tshsl|cpol>`
//! (controller side faults the monitor must catch: `wp_hold` SPI-T14, `wp_setup` SPI-T13; `nohold` the /HOLD script's scoreboard), `+SPI_SEED=n`, `+SPI_N=n`.
//! `SCRIPT` 3: /WP with SRP = 1 (`Step::Wp` moves /WP straight after a Write Status Register instruction and between the Write Enable and it; the monitor's `SRP`
//! parameter enables SPI-T13 / T14), 4: /HOLD periods with junk pulses inside a page program and a read.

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
    /// Change the /WP level (the controller drives /WP between transfers too), with the datasheet's guard times (or the fault's).
    Wp(bool),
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
    now: Ps,
    /// /WP change timing: after the chip-select rise, and before the next chip-select fall
    wp_after: Ps,
    wp_setup: Ps,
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

    /// The /WP script (W25Q128JV 4.3, 7.1.1, 9.6 tWHSL / tSHWL, 9.9): SRP = 1 with /WP moved straight after a Write Status Register instruction (SPI-T14's
    /// case) and between the Write Enable and the Write Status Register instruction (SPI-T13's case); a write with /WP LOW is refused, with /WP HIGH it goes through.
    fn wp_script(n: u32) -> VecDeque<Step> {
        let mut st = VecDeque::new();
        let x = |v: Vec<u8>| Step::X(Xfer::out(&v), None);
        let rd = |op: u8, want: u8| Step::X(Xfer::out_in(&[op], 1), Some(vec![want]));
        st.push_back(Step::X(Xfer::out_in(&[0x9F], 3), Some(vec![0xEF, 0x40, 0x18])));
        for _ in 0..n {
            // SRP = 1 with BP = 7, then /WP LOW straight after the write
            st.push_back(x(vec![0x06]));
            st.push_back(x(vec![0x01, 0x9C]));
            st.push_back(Step::Wp(false));
            st.push_back(Step::Poll);
            st.push_back(rd(0x05, 0x9C));
            // /WP LOW and SRP = 1: the write is refused; /WP HIGH again straight after it
            st.push_back(x(vec![0x06]));
            st.push_back(x(vec![0x01, 0x00]));
            st.push_back(Step::Wp(true));
            st.push_back(Step::Poll);
            st.push_back(x(vec![0x04]));
            st.push_back(rd(0x05, 0x9C));
            // /WP LOW between the Write Enable and the (refused) write
            st.push_back(x(vec![0x06]));
            st.push_back(Step::Wp(false));
            st.push_back(x(vec![0x01, 0x00]));
            st.push_back(Step::Poll);
            st.push_back(x(vec![0x04]));
            st.push_back(rd(0x05, 0x9C));
            // /WP HIGH between the Write Enable and the write: it goes through (SRP is cleared)
            st.push_back(x(vec![0x06]));
            st.push_back(Step::Wp(true));
            st.push_back(x(vec![0x01, 0x00]));
            st.push_back(Step::Poll);
            st.push_back(rd(0x05, 0x00));
        }
        st
    }

    /// The /HOLD script (W25Q128JV 4.4): a page program whose data is interrupted by /HOLD periods with junk pulses, read back with the same, and compared.
    fn hold_script(rng: &mut Rng, n: u32, size: usize) -> VecDeque<Step> {
        let mut st = VecDeque::new();
        let x = |v: Vec<u8>| Step::X(Xfer::out(&v), None);
        st.push_back(Step::X(Xfer::out_in(&[0x9F], 3), Some(vec![0xEF, 0x40, 0x18])));
        for i in 0..n {
            let sector = (rng.below((size / 4096) as u64) as usize) * 4096;
            st.push_back(x(vec![0x06]));
            st.push_back(x(with_addr(0x20, sector as u32)));
            st.push_back(Step::Poll);
            let a = sector + 0x100 * (i as usize % 8);
            let data: Vec<u8> = (0..24).map(|_| rng.byte()).collect();
            let (k1, k2) = (1 + rng.below(8) as usize, 9 + rng.below(8) as usize);
            st.push_back(x(vec![0x06]));
            st.push_back(Step::X(
                Xfer {
                    phases: vec![
                        Phase::Out(with_addr(0x02, a as u32), Width::Single),
                        Phase::Out(data[..k1].to_vec(), Width::Single),
                        Phase::Hold(1 + rng.below(9) as u32),
                        Phase::Out(data[k1..k2].to_vec(), Width::Single),
                        Phase::Hold(1 + rng.below(9) as u32),
                        Phase::Out(data[k2..].to_vec(), Width::Single),
                    ],
                },
                None,
            ));
            st.push_back(Step::Poll);
            let (r1, r2) = (1 + rng.below(8) as usize, 9 + rng.below(8) as usize);
            st.push_back(Step::X(
                Xfer {
                    phases: vec![
                        Phase::Out(with_addr(0x03, a as u32), Width::Single),
                        Phase::In(r1, Width::Single),
                        Phase::Hold(1 + rng.below(9) as u32),
                        Phase::In(r2 - r1, Width::Single),
                        Phase::Hold(1 + rng.below(9) as u32),
                        Phase::In(data.len() - r2, Width::Single),
                    ],
                },
                Some(data),
            ));
        }
        st
    }

    /// The flash feature script (W25Q128JV 7.1, 8.2.2, 8.2.5, 8.2.19 - 8.2.20, 8.2.29 - 8.2.36) with hand-computed answers.
    /// Phase 0: everything that needs no image; phase 1 leaves non-volatile state; phase 2 (a later simulation) checks it.
    fn features_script(phase: u32) -> VecDeque<Step> {
        let mut st = VecDeque::new();
        let x = |v: Vec<u8>| Step::X(Xfer::out(&v), None);
        let rd = |op: u8, n: usize, want: Vec<u8>| Step::X(Xfer::out_in(&[op], n), Some(want));
        let read = |a: u32, n: usize, want: Vec<u8>| Step::X(Xfer::out_in(&with_addr(0x03, a), n), Some(want));
        let sec = |a: u32, n: usize, want: Vec<u8>| {
            Step::X(Xfer { phases: vec![Phase::Out(with_addr(0x48, a), Width::Single), Phase::Dummy(8, Width::Single), Phase::In(n, Width::Single)] }, Some(want))
        };
        let lock = |a: u32, want: u8| Step::X(Xfer::out_in(&with_addr(0x3D, a), 1), Some(vec![want]));
        let prog = |st: &mut VecDeque<Step>, op: u8, a: u32, d: &[u8]| {
            st.push_back(Step::X(Xfer::out(&[0x06]), None));
            let mut v = with_addr(op, a);
            v.extend(d);
            st.push_back(Step::X(Xfer::out(&v), None));
            st.push_back(Step::Poll);
        };
        let wsr = |st: &mut VecDeque<Step>, op: u8, v: u8| {
            st.push_back(Step::X(Xfer::out(&[0x06]), None));
            st.push_back(Step::X(Xfer::out(&[op, v]), None));
            st.push_back(Step::Poll);
        };
        st.push_back(Step::X(Xfer::out_in(&[0x9F], 3), Some(vec![0xEF, 0x40, 0x18])));
        match phase {
            1 => {
                prog(&mut st, 0x02, 0x1234, &[0xDE, 0xAD]);
                prog(&mut st, 0x42, 0x2000, &[0x3C]);
                wsr(&mut st, 0x01, 0x28); // BP bits, non-volatile
                wsr(&mut st, 0x31, 0x09); // LB1 (OTP) and SRL (lost at the next power-up)
                st.push_back(rd(0x05, 1, vec![0x28]));
                st.push_back(rd(0x35, 1, vec![0x09]));
            }
            2 => {
                st.push_back(rd(0x05, 1, vec![0x28]));
                st.push_back(rd(0x35, 1, vec![0x08]));
                st.push_back(read(0x1234, 2, vec![0xDE, 0xAD]));
                st.push_back(sec(0x2000, 2, vec![0x3C, 0xFF]));
                // register 1 is locked by LB1: the program is ignored
                prog(&mut st, 0x42, 0x1000, &[0x00]);
                st.push_back(sec(0x1000, 1, vec![0xFF]));
                // the block protection restored from the image is in force: a program of the protected bottom range is ignored
                prog(&mut st, 0x02, 0x1300, &[0x00]);
                st.push_back(read(0x1300, 1, vec![0xFF]));
            }
            _ => {
                // volatile and non-volatile status bits
                wsr(&mut st, 0x01, 0x14);
                st.push_back(rd(0x05, 1, vec![0x14]));
                st.push_back(x(vec![0x50]));
                st.push_back(x(vec![0x01, 0x00]));
                st.push_back(rd(0x05, 1, vec![0x00]));
                st.push_back(x(vec![0x66]));
                st.push_back(x(vec![0x99]));
                st.push_back(rd(0x05, 1, vec![0x14]));
                wsr(&mut st, 0x01, 0x00);
                st.push_back(rd(0x05, 1, vec![0x00]));
                // security registers: program, read with the wrap, erase
                prog(&mut st, 0x42, 0x3000, &[0xA5, 0x5A]);
                st.push_back(sec(0x30FF, 3, vec![0xFF, 0xA5, 0x5A]));
                st.push_back(sec(0x3000, 2, vec![0xA5, 0x5A]));
                st.push_back(x(vec![0x06]));
                st.push_back(x(with_addr(0x44, 0x3000)));
                st.push_back(Step::Poll);
                st.push_back(sec(0x3000, 2, vec![0xFF, 0xFF]));
                // individual locks (WPS = 1): everything locked, unlock one 64 KB block, program in it, not in the next
                wsr(&mut st, 0x11, 0x04);
                st.push_back(lock(0x20000, 1));
                st.push_back(x(vec![0x06]));
                st.push_back(x(with_addr(0x39, 0x2ABCD)));
                st.push_back(lock(0x20000, 0));
                st.push_back(lock(0x30000, 1));
                prog(&mut st, 0x02, 0x20010, &[0x12]);
                st.push_back(read(0x20010, 1, vec![0x12]));
                prog(&mut st, 0x02, 0x30010, &[0x34]);
                st.push_back(read(0x30010, 1, vec![0xFF]));
                wsr(&mut st, 0x11, 0x00);
                // erase suspend: program elsewhere while suspended, resume
                prog(&mut st, 0x02, 0x1000, &[0x11]);
                st.push_back(x(vec![0x06]));
                st.push_back(x(with_addr(0x20, 0x1000)));
                st.push_back(x(vec![0x75]));
                st.push_back(Step::Poll);
                st.push_back(rd(0x35, 1, vec![0x80]));
                st.push_back(read(0x1000, 1, vec![0x11]));
                prog(&mut st, 0x02, 0x3000, &[0x77]);
                st.push_back(read(0x3000, 1, vec![0x77]));
                st.push_back(x(vec![0x7A]));
                st.push_back(rd(0x05, 1, vec![0x01]));
                st.push_back(Step::Poll);
                st.push_back(rd(0x35, 1, vec![0x00]));
                st.push_back(read(0x1000, 1, vec![0xFF]));
                st.push_back(read(0x3000, 1, vec![0x77]));
            }
        }
        st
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
            Some(Step::Wp(level)) => {
                let (now, a, su) = (self.now, self.wp_after, self.wp_setup);
                self.ctrl.set_wp(now, level, a, su);
                self.next_step();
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
        let script = param(init, "SCRIPT", 0);
        cfg.wp_idle = script == 3;
        // /WP guard times of a well-behaved board: tSHWL = 100 ns and tWHSL = 20 ns, each with 20 ns margin
        let (mut wp_after, mut wp_setup) = (120 * NS, 40 * NS);
        let mut nohold = false;
        if let Some(f) = init.plusarg("SPI_FAULT=") {
            match f {
                "tslch" => cfg.cs_setup = 0,
                "tchsh" => cfg.cs_hold = 0,
                "tshsl" => cfg.cs_idle = 5 * NS,
                "cpol" => {
                    mode.cpol = !mode.cpol;
                    cfg.mode = mode;
                }
                // faults of the flash model (tclqx) and of the testbench (tshch): nothing for the controller
                "tclqx" | "tshch" => {}
                // /WP moved 20 ns after a Write Status Register instruction (SPI-T14) or 5 ns before the next one starts (SPI-T13)
                "wp_hold" => wp_after = 20 * NS,
                "wp_setup" => wp_setup = 5 * NS,
                // the /HOLD periods are clocked with /HOLD HIGH: the junk pulses reach the flash and corrupt the transfer
                "nohold" => nohold = true,
                other => panic!("spi: unknown +SPI_FAULT={other}"),
            }
        }
        let seed = init.plusarg("SPI_SEED=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let n = init.plusarg("SPI_N=").and_then(|v| v.parse().ok()).unwrap_or(param(init, "N", 40) as u32);
        let mut rng = Rng::new(seed);
        let steps = match param(init, "SCRIPT", 0) {
            0 => SpiController::mem_script(&mut rng, n),
            1 => SpiController::flash_script(&mut rng, n, 1usize << param(init, "SIZE_LOG2", 20)),
            2 => SpiController::features_script(init.plusarg("SPI_PHASE=").and_then(|v| v.parse().ok()).unwrap_or(0)),
            3 => SpiController::wp_script(n),
            4 => SpiController::hold_script(&mut rng, n, 1usize << param(init, "SIZE_LOG2", 20)),
            s => panic!("spi: SCRIPT {s}"),
        };
        let total = steps.len();
        cfg.hold_low = !nohold;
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
            now: 0,
            wp_after,
            wp_setup,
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
            self.now = t;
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
    image: Option<String>,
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
        let image = init.plusarg("SPI_IMAGE=").map(str::to_string);
        // a device powered up from its persistence image when there is one (a previous simulation's `Drop` wrote it)
        let loaded = image.as_ref().and_then(|p| std::fs::read(p).ok()).and_then(|b| Flash::from_image(&b).ok());
        let mut f = loaded.unwrap_or_else(|| Flash::with_size(1usize << param(init, "SIZE_LOG2", 20)));
        f.timing = FlashTiming::scaled(param(init, "DIV", 200).max(1) as u64);
        // clock-to-output delay: between tCLQX (1.5 ns) and tCLQV (6 ns); +SPI_FAULT=tclqx removes it (the output changes with the edge)
        let mut tc = TargetCfg::new(mode, false);
        tc.tco = if init.plusarg("SPI_FAULT=") == Some("tclqx") { 0 } else { param(init, "TCO_PS", 3000) as Ps };
        SpiFlash {
            image,
            t: Target::new(tc, f),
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

impl Drop for SpiFlash {
    fn drop(&mut self) {
        if let Some(p) = &self.image
            && let Err(e) = std::fs::write(p, self.t.slave.image())
        {
            eprintln!("SPI flash: cannot write the persistence image {p}: {e}");
        }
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
        // tCLQX needs a target with a clock-to-output delay: only the flash model has one (the RTL memory target is zero-delay)
        if !cfg.flash_aware {
            cfg.tclqx = 0;
        }
        cfg.whole_bytes = false;
        // tWHSL / tSHWL apply only with SRP = 1 (the /WP script sets it in the flash from its first write on)
        cfg.srp = param(init, "SRP", 0) != 0;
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
