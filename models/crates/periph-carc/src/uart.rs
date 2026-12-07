// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UART foreign modules: [`UartLink`] (the stimulus transmitter and the scoreboard receiver of one UART loopback DUT) and
//! [`UartMonitor`] (the line checker).
//!
//! `UartLink` ports: inputs `wake`, `rx` (the DUT's TXD), `errs[7:0]` (the DUT's error counter); outputs `tx` (to the DUT's RXD), `done`,
//! `fail`. Parameters: `BIT_PS`, `DATA_BITS`, `PARITY` (0 none 1 odd 2 even 3 mark 4 space), `STOP` (1, 2; 3 = 1.5), `N`, `SEED`,
//! `GAP_MAX` (idle bit times between characters, random), `PPM` (the stimulus baud error), `RX_PPM`, `START_PS`. Plusargs:
//! `+UART_FAULT=<none|parity|stop|break>` (every fifth character is sent with a bad parity bit / a LOW stop bit, or a break is
//! inserted in the middle; the DUT must drop them and count them in `errs`), `+UART_PPM=n`, `+UART_N=n`, `+UART_SEED=n`.
//!
//! `UartMonitor` ports: `wake`, `line`; output `viol[31:0]`; parameters `BIT_PS`, `DATA_BITS`, `PARITY`, `STOP`, `ALLOW_BREAK`.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::uart::tx::{CharFault, Item};
use periph::uart::{Checker, CheckerCfg, Format, Parity, Rx, RxCfg, Stop, Tx, TxCfg};
use periph::{Ps, Rng};
use std::sync::atomic::{AtomicU64, Ordering};

static LIVE_MON: AtomicU64 = AtomicU64::new(0);
static TOTAL_VIOLATIONS: AtomicU64 = AtomicU64::new(0);

fn format_of(init: &Init<'_>) -> Format {
    let parity = match param(init, "PARITY", 0) {
        0 => Parity::None,
        1 => Parity::Odd,
        2 => Parity::Even,
        3 => Parity::Mark,
        _ => Parity::Space,
    };
    let stop = match param(init, "STOP", 1) {
        2 => Stop::Two,
        3 => Stop::OnePointFive,
        _ => Stop::One,
    };
    Format { data_bits: param(init, "DATA_BITS", 8) as u8, parity, stop }
}

pub struct UartLink {
    tx: Tx,
    rx: Rx,
    tb: TimeBase,
    rep: Reporter,
    fmt: Format,
    exp: Vec<u8>,
    got: Vec<u8>,
    errs_exp: u64,
    fails: Vec<String>,
    start_ps: Ps,
    reported: bool,
    idle_since: Option<Ps>,
    wake: usize,
    rxd: usize,
    errs: usize,
    o_tx: usize,
    o_done: usize,
    o_fail: usize,
    bit_ps: Ps,
    seen_rx: usize,
}

impl Foreign for UartLink {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let fmt = format_of(init);
        let bit_ps = param(init, "BIT_PS", 1_000_000) as Ps;
        let ppm = init.plusarg("UART_PPM=").and_then(|v| v.parse::<i64>().ok()).unwrap_or(param(init, "PPM", 0));
        let n = init.plusarg("UART_N=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N", 40) as u32);
        let seed = init.plusarg("UART_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let gap_max = param(init, "GAP_MAX", 3) as u64;
        let fault = init.plusarg("UART_FAULT=").unwrap_or("none");
        let mut rng = Rng::new(seed);
        let mut tx = Tx::new(TxCfg { bit_ps, ppm, format: fmt });
        let mut exp = Vec::new();
        let mut errs_exp = 0u64;
        for i in 0..n {
            if gap_max > 0 && rng.below(3) == 0 {
                tx.push(Item::Gap(rng.below(gap_max + 1) * bit_ps));
            }
            let mut d = rng.byte() & fmt.mask();
            let faulty = i % 5 == 2;
            let f = match fault {
                "parity" if faulty && fmt.parity != Parity::None => CharFault::BadParity,
                "stop" if faulty => {
                    d |= 1;
                    CharFault::BadStop
                }
                _ => CharFault::None,
            };
            tx.push(Item::Char(d, f));
            if f == CharFault::BadStop {
                // a LOW stop bit directly followed by a start bit is one long LOW: give the line a mark before the next character
                tx.push(Item::Gap(2 * bit_ps));
            }
            if f == CharFault::None {
                exp.push(d);
            } else {
                errs_exp += 1;
            }
            if fault == "break" && i == n / 2 {
                tx.push(Item::Break(2 * fmt.frame_sixteenths().div_ceil(16)));
                tx.push(Item::Gap(3 * bit_ps));
                errs_exp += 1;
            }
        }
        UartLink {
            tx,
            rx: Rx::new(RxCfg { bit_ps, ppm: param(init, "RX_PPM", 0), format: fmt }),
            tb: TimeBase::new(init),
            rep: Reporter::new("UART", init),
            fmt,
            exp,
            got: Vec::new(),
            errs_exp,
            fails: Vec::new(),
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
            reported: false,
            idle_since: None,
            wake: idx_in(init, "wake"),
            rxd: idx_in(init, "rx"),
            errs: idx_in(init, "errs"),
            o_tx: idx_out(init, "tx"),
            o_done: idx_out(init, "done"),
            o_fail: idx_out(init, "fail"),
            bit_ps,
            seen_rx: 0,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_tx, 1);
        io.set_output(self.o_done, 0);
        io.set_output(self.o_fail, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "UART link", w);
        let t = self.tb.ps(io);
        let mut level = true;
        if t >= self.start_ps {
            // the stimulus starts at START_PS: shift the transmitter's clock by feeding it time relative to the start
            level = self.tx.eval(t - self.start_ps);
            let line = bit(io, self.rxd, true);
            self.rx.eval(t, line);
            while self.seen_rx < self.rx.chars.len() {
                let c = self.rx.chars[self.seen_rx];
                self.seen_rx += 1;
                if c.parity_error || c.framing_error || c.brk {
                    self.fails.push(format!("the DUT sent a character with an error flag: {c:?}"));
                }
                self.got.push(c.data);
            }
            if self.tx.idle() && self.idle_since.is_none() {
                self.idle_since = Some(t);
            }
        }
        let wait = 4 * self.fmt.char_ps(self.bit_ps) + 2_000_000; // the DUT's latency: receive, FIFO, transmit
        let finished = self.idle_since.is_some_and(|s| t > s + wait);
        let errs = val(io, self.errs);
        if finished && !self.reported {
            self.reported = true;
            if self.got != self.exp {
                self.fails.push(format!("received {} characters {:02x?}, expected {} {:02x?}", self.got.len(), self.got, self.exp.len(), self.exp));
            }
            if errs != self.errs_exp {
                self.fails.push(format!("the DUT counted {errs} errors, expected {}", self.errs_exp));
            }
            if self.fails.is_empty() {
                io.print(&format!("UART E2E PASS [{}] chars={} errors_dropped={} t={} ps\n", self.rep.name, self.exp.len(), self.errs_exp, t));
            } else {
                io.print(&format!("UART E2E FAIL [{}]: {} mismatches, first: {}\n", self.rep.name, self.fails.len(), self.fails[0]));
            }
        }
        io.set_output(self.o_tx, u64::from(level));
        io.set_output(self.o_done, u64::from(self.reported));
        io.set_output(self.o_fail, u64::from(!self.fails.is_empty()));
    }
}

pub struct UartMonitor {
    ck: Checker,
    rep: Reporter,
    tb: TimeBase,
    wake: usize,
    line: usize,
    o_viol: usize,
    done: bool,
}

impl Foreign for UartMonitor {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let mut cfg = CheckerCfg::new(param(init, "BIT_PS", 1_000_000) as Ps, format_of(init));
        cfg.allow_break = param(init, "ALLOW_BREAK", 0) != 0;
        LIVE_MON.fetch_add(1, Ordering::SeqCst);
        UartMonitor { ck: Checker::new(cfg), rep: Reporter::new("UART", init), tb: TimeBase::new(init), wake: idx_in(init, "wake"), line: idx_in(init, "line"), o_viol: idx_out(init, "viol"), done: false }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.wake, false);
        self.tb.guard(io, "UART monitor", w);
        if !io.input_has_x(self.line) {
            let t = self.tb.ps(io);
            self.ck.eval(t, bit(io, self.line, true));
            for v in self.ck.take_violations() {
                self.rep.violation(io, &v);
            }
        }
        io.set_output(self.o_viol, self.rep.total);
    }
}

impl Drop for UartMonitor {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        self.done = true;
        TOTAL_VIOLATIONS.fetch_add(self.rep.total, Ordering::SeqCst);
        if LIVE_MON.fetch_sub(1, Ordering::SeqCst) == 1 {
            println!("UART VIOLATIONS: {}", TOTAL_VIOLATIONS.load(Ordering::SeqCst));
        }
    }
}
