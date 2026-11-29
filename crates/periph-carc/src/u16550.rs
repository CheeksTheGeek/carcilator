// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `U16550Host`: the host side of a register-level 16550 test. It is the "CPU" of an RTL 16550 UART (`rtl/periph_ref/uart16550.sv`)
//! on a simple synchronous register bus and the serial peer of that UART at the same time:
//!
//! * the bus master runs a fixed script (register tests in 16450 and FIFO mode, trigger levels, time-out, the THRE interrupt delay
//!   rule, line status errors, modem status and loopback, every character format, random traffic) and every bus operation is also applied
//!   to a [`Mirror16550`] (the `periph` 16550 model in lock step with the device, fed with the same serial and modem inputs), which
//!   checks every register read, the INTRPT pin and its timing (rules UART-S4..S7) and the modem output pins;
//! * the serial peer is a second `U16550` model (the "UART model") wired to the device as a null modem: its SOUT is the device's SIN,
//!   the device's SOUT its SIN, its RTS / DTR / OUT1 / OUT2 the device's CTS / DSR / RI / DCD; the host also injects defective
//!   characters and breaks on the device's SIN, and a line [`Checker`] watches the device's SOUT (rules UART-R*).
//!
//! Bus protocol (defined here): `addr` / `wr` / `rd` / `wdata` change on the falling edge of `wake` (the testbench clock) and are held
//! for one cycle; the device registers `rdata` at the following rising edge; the host samples it at the next falling edge.
//!
//! Ports: inputs `wake` (clock), `rdata[7:0]`, `intr`, `sout`, `rts`, `dtr`, `out1`, `out2`; outputs `addr[2:0]`, `wr`, `rd`,
//! `wdata[7:0]`, `sin`, `cts`, `dsr`, `ri`, `dcd`, `done`, `fail`. Parameters: `DIV` (baud divisor), `CLK_PS` (clock period), `N` (random
//! traffic bursts), `SEED`, `START_PS`. Plusargs: `+UART_SEED=n`, `+UART_N=n`.

use crate::common::{Reporter, TimeBase, bit, idx_in, idx_out, param, val};
use carcilator_rt::foreign::{Foreign, Init, Io};
use periph::uart::tx::{CharFault, Item, Tx, TxCfg};
use periph::uart::u16550::{Out16550, Pins16550, U16550};
use periph::uart::{Checker, CheckerCfg, Format, Mirror16550, Parity, Stop};
use periph::{Ps, Rng};
use std::collections::VecDeque;

#[derive(Clone, Debug)]
enum Op {
    /// Device register write.
    Bw(u8, u8),
    /// Device THR write whose byte the peer must receive.
    Tx(u8),
    /// Device THR write that is not expected on the line (loopback).
    TxLoop(u8),
    /// Device register read compared with the mirror only.
    Br(u8),
    /// Device RBR read compared with the next byte the peer sent (and with the mirror).
    BrRbr,
    /// Peer register write.
    Pw(u8, u8),
    /// Peer THR write; the device must receive the byte.
    Send(u8),
    /// A byte the device must receive (from loopback).
    ExpRx(u8),
    /// Keep only this many expected device-received bytes (an overrun dropped the rest).
    ExpTrunc(usize),
    /// Read every byte of the peer's receiver and compare with what the device sent.
    PeerRecv,
    /// Peer LSR read: the bits of the mask must be set.
    PeerLsr(u8),
    /// Read and drop everything in the peer's receiver.
    PeerDrain,
    /// A character on the device's SIN (faulty ones are not expected as data).
    Inject(u8, CharFault),
    InjectBreak(u64),
    InjectGap(u64),
    /// New format and bit time for the checker and the injector.
    LineCfg(Format, Ps),
    AllowBreak(bool),
    Wait(Ps),
}

struct Builder {
    ops: Vec<Op>,
    div: u16,
    clk_ps: Ps,
    fmt: Format,
}

fn fmt_of_lcr(lcr: u8) -> Format {
    let data_bits = 5 + (lcr & 3);
    let parity = if lcr & 0x08 == 0 {
        Parity::None
    } else {
        match (lcr & 0x20 != 0, lcr & 0x10 != 0) {
            (false, false) => Parity::Odd,
            (false, true) => Parity::Even,
            (true, false) => Parity::Mark,
            (true, true) => Parity::Space,
        }
    };
    let stop = if lcr & 0x04 == 0 {
        Stop::One
    } else if data_bits == 5 {
        Stop::OnePointFive
    } else {
        Stop::Two
    };
    Format { data_bits, parity, stop }
}

impl Builder {
    fn bit(&self) -> Ps {
        u64::from(self.div) * 16 * self.clk_ps
    }
    fn ch(&self) -> Ps {
        self.fmt.char_ps(self.bit())
    }
    fn op(&mut self, o: Op) {
        self.ops.push(o);
    }
    /// Wait `n` quarter character times.
    fn wait_q(&mut self, n: u64) {
        let w = self.ch() * n / 4;
        self.op(Op::Wait(w));
    }
    fn wait_ch(&mut self, n: u64) {
        self.wait_q(4 * n);
    }
    fn wait_bits(&mut self, n: u64) {
        let w = self.bit() * n;
        self.op(Op::Wait(w));
    }
    /// Program both UARTs: format, divisor, FCR.
    fn setup(&mut self, lcr: u8, div: u16, fcr_dut: u8, fcr_peer: u8) {
        self.div = div;
        self.fmt = fmt_of_lcr(lcr);
        for dut in [true, false] {
            let w = |b: &mut Builder, a: u8, v: u8| b.op(if dut { Op::Bw(a, v) } else { Op::Pw(a, v) });
            w(self, 3, 0x80 | lcr);
            w(self, 0, div as u8);
            w(self, 1, (div >> 8) as u8);
            w(self, 3, lcr);
        }
        let (f, b) = (self.fmt, self.bit());
        self.op(Op::LineCfg(f, b));
        self.op(Op::Bw(2, fcr_dut));
        self.op(Op::Pw(2, fcr_peer));
        self.wait_bits(4);
    }
}

fn script(div: u16, clk_ps: Ps, n: u32, seed: u64) -> Vec<Op> {
    let mut b = Builder { ops: Vec::new(), div, clk_ps, fmt: Format::N81 };
    // ---- 1. 16450 mode: registers, receive, overrun, transmit
    b.setup(0x03, div, 0x00, 0x00);
    for r in [3u8, 1, 4, 5, 2, 6] {
        b.op(Op::Br(r));
    }
    b.op(Op::Bw(7, 0xA5));
    b.op(Op::Br(7));
    b.op(Op::Bw(7, 0x5A));
    b.op(Op::Br(7));
    b.op(Op::Bw(1, 0x0F));
    b.op(Op::Br(1));
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    b.op(Op::Bw(1, 0x01));
    b.op(Op::Send(0x55));
    b.wait_ch(2);
    b.op(Op::Br(2));
    b.op(Op::Br(5));
    b.op(Op::BrRbr);
    b.op(Op::Br(2));
    // overrun: the second character finds the single receive register full
    b.op(Op::Send(0x11));
    b.wait_ch(2);
    b.op(Op::Send(0x22));
    b.wait_ch(2);
    b.op(Op::ExpTrunc(1));
    b.op(Op::Br(5));
    b.op(Op::Br(2));
    b.op(Op::BrRbr);
    b.op(Op::Br(5));
    b.op(Op::Bw(1, 0x02));
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    b.op(Op::Tx(0x3C));
    b.wait_ch(2);
    b.op(Op::Br(2));
    b.op(Op::PeerRecv);
    b.op(Op::Bw(1, 0));
    // ---- 2. FIFO mode: trigger levels and the character time-out
    for (fcr, lvl) in [(0x07u8, 1u32), (0x47, 4), (0x87, 8), (0xC7, 14)] {
        b.op(Op::Bw(2, fcr));
        b.op(Op::Pw(2, 0x07));
        b.op(Op::Bw(1, 0x01));
        for _ in 0..lvl - 1 {
            b.op(Op::Send(0x30 + lvl as u8));
            b.wait_q(5);
        }
        b.op(Op::Br(2));
        b.op(Op::Send(0xE0 + lvl as u8));
        b.wait_q(5);
        b.op(Op::Br(2));
        b.op(Op::Br(5));
        for _ in 0..lvl {
            b.op(Op::BrRbr);
        }
        b.op(Op::Br(2));
    }
    b.op(Op::Bw(2, 0x87));
    for i in 0..3 {
        b.op(Op::Send(0x60 + i));
    }
    b.wait_ch(5);
    b.op(Op::Br(2));
    b.wait_ch(3);
    b.op(Op::Br(2));
    b.op(Op::BrRbr);
    b.op(Op::Br(2));
    b.wait_ch(6);
    b.op(Op::Br(2));
    b.op(Op::BrRbr);
    b.op(Op::BrRbr);
    b.op(Op::Br(2));
    // ---- 3. THRE interrupt delay (FIFO mode)
    b.op(Op::Bw(1, 0x00));
    b.op(Op::Bw(2, 0x07));
    b.op(Op::Bw(1, 0x02));
    b.op(Op::Br(2)); // the interrupt that enabling THRE raises with an empty FIFO
    b.op(Op::Br(2));
    b.op(Op::Tx(0xA1)); // one byte alone in the FIFO: delayed
    b.wait_ch(2);
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    b.op(Op::Tx(0xB1)); // two bytes at once: not delayed
    b.op(Op::Tx(0xB2));
    b.wait_ch(3);
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    for i in 0..5 {
        b.op(Op::Tx(0xC0 + i));
    }
    b.wait_ch(7);
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    b.op(Op::Tx(0xD1)); // a write during the delay cancels it, the next emptying is delayed again
    b.wait_q(2);
    b.op(Op::Tx(0xD2));
    b.wait_ch(4);
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    b.op(Op::Bw(2, 0x00)); // FCR0 changes twice: the first interrupt after it is not delayed
    b.op(Op::Bw(2, 0x01));
    b.op(Op::Tx(0x77));
    b.wait_ch(2);
    b.op(Op::Br(2));
    b.op(Op::Br(2));
    b.op(Op::Tx(0x78)); // and the one after is
    b.wait_ch(2);
    b.op(Op::Br(2));
    b.op(Op::PeerRecv);
    b.op(Op::Bw(1, 0));
    // ---- 4. line status: parity, framing, break, overrun, FIFO error bit
    b.setup(0x1B, div, 0x07, 0x07);
    b.op(Op::Bw(1, 0x05));
    b.op(Op::Inject(0x31, CharFault::None));
    b.op(Op::Inject(0x32, CharFault::BadParity));
    b.op(Op::Inject(0x33, CharFault::BadStop));
    b.op(Op::InjectGap(2 * b.bit()));
    b.op(Op::Inject(0x34, CharFault::None));
    b.wait_ch(8);
    b.op(Op::Br(2));
    b.op(Op::Br(5));
    b.op(Op::BrRbr);
    b.op(Op::Br(2));
    b.op(Op::Br(5));
    b.op(Op::Br(0));
    b.op(Op::Br(2));
    b.op(Op::Br(5));
    b.op(Op::Br(0));
    b.op(Op::BrRbr);
    b.op(Op::Br(2));
    let brk = 2 * b.fmt.frame_sixteenths().div_ceil(16);
    b.op(Op::InjectBreak(brk));
    b.op(Op::InjectGap(3 * b.bit()));
    b.wait_ch(5);
    b.op(Op::Br(2));
    b.op(Op::Br(5));
    b.op(Op::Br(0));
    b.op(Op::Br(2));
    for i in 0..17 {
        b.op(Op::Send(0x80 + i));
    }
    b.wait_ch(20);
    b.op(Op::ExpTrunc(16));
    b.op(Op::Br(2));
    b.op(Op::Br(5));
    for _ in 0..16 {
        b.op(Op::BrRbr);
    }
    b.op(Op::Br(5));
    b.op(Op::Br(2));
    b.op(Op::Bw(1, 0));
    // ---- 5. modem status, break control, loopback
    b.setup(0x03, div, 0x07, 0x07);
    b.op(Op::Bw(1, 0x08));
    for m in [0x02u8, 0x03, 0x07, 0x03, 0x0F, 0x00] {
        b.op(Op::Pw(4, m));
        b.wait_bits(8);
        b.op(Op::Br(2));
        b.op(Op::Br(6));
        b.op(Op::Br(2));
    }
    b.op(Op::Bw(4, 0x0F)); // the device's own modem outputs
    b.wait_bits(8);
    b.op(Op::Bw(4, 0x05));
    b.wait_bits(8);
    b.op(Op::Bw(4, 0x00));
    b.wait_bits(8);
    b.op(Op::Bw(1, 0x00));
    b.op(Op::AllowBreak(true));
    b.op(Op::Bw(3, 0x43)); // break control
    b.wait_ch(3);
    b.op(Op::Bw(3, 0x03));
    b.wait_ch(2);
    b.op(Op::PeerLsr(0x10));
    b.op(Op::PeerDrain);
    b.op(Op::AllowBreak(false));
    b.op(Op::Bw(1, 0x09)); // loopback: MSR from MCR, the character returns
    b.op(Op::Bw(4, 0x1F));
    b.wait_bits(8);
    b.op(Op::Br(6));
    b.op(Op::Br(2));
    b.op(Op::Br(6));
    b.op(Op::Bw(4, 0x14));
    b.wait_bits(8);
    b.op(Op::Br(6));
    b.op(Op::Br(2));
    b.op(Op::Bw(1, 0x01));
    b.op(Op::TxLoop(0x66));
    b.op(Op::ExpRx(0x66));
    b.wait_ch(2);
    b.op(Op::Br(2));
    b.op(Op::BrRbr);
    b.op(Op::Bw(4, 0x00));
    b.op(Op::Bw(1, 0x00));
    b.wait_bits(8);
    b.op(Op::Br(6));
    // ---- 6. every character format
    for (lcr, d) in [(0x1Au8, div), (0x0D, div), (0x04, div), (0x2B, div), (0x3B, div), (0x03, div + 1), (0x1F, div)] {
        b.setup(lcr, d, 0x07, 0x07);
        for i in 0..4u8 {
            b.op(Op::Tx(0xA5u8.wrapping_add(i * 37)));
            b.op(Op::Send(0x5Au8.wrapping_add(i * 11)));
        }
        b.wait_ch(5);
        b.op(Op::PeerRecv);
        b.op(Op::Br(5));
        for _ in 0..4 {
            b.op(Op::BrRbr);
        }
        b.op(Op::Br(5));
    }
    // ---- 7. random traffic in both directions, N81, FIFO mode, trigger 4
    b.setup(0x03, div, 0x47, 0x07);
    b.op(Op::Bw(1, 0x01));
    let mut rng = Rng::new(seed);
    for _ in 0..n {
        let k = 1 + rng.below(10) as usize;
        let kd = 1 + rng.below(10) as usize;
        for _ in 0..k {
            b.op(Op::Tx(rng.byte()));
        }
        for _ in 0..kd {
            b.op(Op::Send(rng.byte()));
        }
        b.wait_ch(k.max(kd) as u64 + 6);
        b.op(Op::PeerRecv);
        for _ in 0..kd {
            b.op(Op::BrRbr);
        }
        b.op(Op::Br(5));
        b.op(Op::Br(2));
    }
    b.wait_ch(2);
    b.ops
}

pub struct U16550Host {
    rep: Reporter,
    tb: TimeBase,
    ops: VecDeque<Op>,
    wait_until: Ps,
    peer: U16550,
    mirror: Mirror16550,
    inj: Tx,
    inj_cfg: (Format, Ps),
    ck: Checker,
    allow_break: bool,
    exp_dut: VecDeque<u8>,
    exp_peer: VecDeque<u8>,
    dut_lcr: u8,
    peer_lcr: u8,
    pend: Option<(periph::uart::mirror::Expected, Option<u8>)>,
    prev_wake: bool,
    fails: Vec<String>,
    finished: bool,
    start_ps: Ps,
    ports: Ports,
    bus: Bus,
    reported: bool,
}

#[derive(Clone, Copy, Default)]
struct Bus {
    addr: u8,
    wr: bool,
    rd: bool,
    wdata: u8,
}

struct Ports {
    wake: usize,
    rdata: usize,
    intr: usize,
    sout: usize,
    rts: usize,
    dtr: usize,
    out1: usize,
    out2: usize,
    o_addr: usize,
    o_wr: usize,
    o_rd: usize,
    o_wdata: usize,
    o_sin: usize,
    o_cts: usize,
    o_dsr: usize,
    o_ri: usize,
    o_dcd: usize,
    o_done: usize,
    o_fail: usize,
}

impl U16550Host {
    fn mask(&self, lcr: u8) -> u8 {
        fmt_of_lcr(lcr).mask()
    }

    fn fail(&mut self, t: Ps, s: String) {
        self.fails.push(format!("t={t} ps: {s}"));
    }

    /// Run the script until it needs the next clock edge. Called at every falling edge of the clock.
    fn step(&mut self, t: Ps, rdata: u8) {
        if let Some((e, want)) = self.pend.take() {
            self.mirror.read_end(t, e, rdata);
            if let Some(w) = want
                && rdata != w
            {
                self.fail(t, format!("RBR read {rdata:#04x}, the peer sent {w:#04x}"));
            }
        }
        self.bus = Bus::default();
        if t < self.wait_until {
            return;
        }
        while let Some(op) = self.ops.pop_front() {
            match op {
                Op::Bw(a, v) => {
                    if a == 3 {
                        self.dut_lcr = v;
                    }
                    self.mirror.write(t, a, v);
                    self.bus = Bus { addr: a, wr: true, rd: false, wdata: v };
                    return;
                }
                Op::Tx(v) | Op::TxLoop(v) => {
                    if matches!(op, Op::Tx(_)) {
                        let m = self.mask(self.dut_lcr);
                        self.exp_peer.push_back(v & m);
                    }
                    self.mirror.write(t, 0, v);
                    self.bus = Bus { addr: 0, wr: true, rd: false, wdata: v };
                    return;
                }
                Op::Br(a) => {
                    let e = self.mirror.read_begin(t, a);
                    self.pend = Some((e, None));
                    self.bus = Bus { addr: a, wr: false, rd: true, wdata: 0 };
                    return;
                }
                Op::BrRbr => {
                    let want = self.exp_dut.pop_front();
                    if want.is_none() {
                        self.fail(t, "BrRbr with no expected byte".to_string());
                    }
                    let e = self.mirror.read_begin(t, 0);
                    self.pend = Some((e, want));
                    self.bus = Bus { addr: 0, wr: false, rd: true, wdata: 0 };
                    return;
                }
                Op::Pw(a, v) => {
                    if a == 3 {
                        self.peer_lcr = v;
                    }
                    self.peer.write(t, a, v);
                }
                Op::Send(v) => {
                    let m = self.mask(self.peer_lcr);
                    self.exp_dut.push_back(v & m);
                    self.peer.write(t, 0, v);
                }
                Op::ExpRx(v) => self.exp_dut.push_back(v),
                Op::ExpTrunc(n) => self.exp_dut.truncate(n),
                Op::PeerRecv => {
                    while self.peer.rx_level() > 0 {
                        let d = self.peer.read(t, 0);
                        match self.exp_peer.pop_front() {
                            Some(w) if w == d => {}
                            Some(w) => self.fail(t, format!("the peer received {d:#04x}, the device was told to send {w:#04x}")),
                            None => self.fail(t, format!("the peer received an unexpected {d:#04x}")),
                        }
                    }
                    if !self.exp_peer.is_empty() {
                        let n = self.exp_peer.len();
                        self.fail(t, format!("{n} byte(s) the device was told to send did not arrive at the peer"));
                        self.exp_peer.clear();
                    }
                }
                Op::PeerLsr(mask) => {
                    let l = self.peer.read(t, 5);
                    if l & mask != mask {
                        self.fail(t, format!("peer LSR {l:#04x} lacks {mask:#04x}"));
                    }
                }
                Op::PeerDrain => {
                    while self.peer.rx_level() > 0 {
                        let _ = self.peer.read(t, 0);
                    }
                }
                Op::Inject(d, f) => {
                    if f == CharFault::None {
                        let m = self.mask(self.dut_lcr);
                        self.exp_dut.push_back(d & m);
                    }
                    self.inj.push(Item::Char(d, f));
                }
                Op::InjectBreak(n) => self.inj.push(Item::Break(n)),
                Op::InjectGap(ps) => self.inj.push(Item::Gap(ps)),
                Op::LineCfg(f, b) => {
                    self.inj_cfg = (f, b);
                    self.inj.cfg = TxCfg::new(b, f);
                    self.rebuild_checker();
                }
                Op::AllowBreak(a) => {
                    self.allow_break = a;
                    self.rebuild_checker();
                }
                Op::Wait(w) => {
                    self.wait_until = t + w;
                    return;
                }
            }
        }
        // script finished
        self.finished = true;
    }

    fn rebuild_checker(&mut self) {
        let mut cfg = CheckerCfg::new(self.inj_cfg.1, self.inj_cfg.0);
        cfg.allow_break = self.allow_break;
        self.ck = Checker::new(cfg);
    }
}

impl Foreign for U16550Host {
    const CLOCKED: bool = false;

    fn new(init: &Init<'_>) -> Self {
        let div = param(init, "DIV", 2) as u16;
        let clk_ps = param(init, "CLK_PS", 10_000) as Ps;
        let n = init.plusarg("UART_N=").and_then(|v| v.parse::<u32>().ok()).unwrap_or(param(init, "N", 12) as u32);
        let seed = init.plusarg("UART_SEED=").and_then(|v| v.parse::<u64>().ok()).unwrap_or(param(init, "SEED", 1) as u64);
        let bit_ps = u64::from(div) * 16 * clk_ps;
        U16550Host {
            rep: Reporter::new("UART", init),
            tb: TimeBase::new(init),
            ops: script(div, clk_ps, n, seed).into(),
            wait_until: 0,
            peer: U16550::new(clk_ps),
            mirror: Mirror16550::new(clk_ps, bit_ps / 2),
            inj: Tx::new(TxCfg::new(bit_ps, Format::N81)),
            inj_cfg: (Format::N81, bit_ps),
            ck: Checker::new(CheckerCfg::new(bit_ps, Format::N81)),
            allow_break: false,
            exp_dut: VecDeque::new(),
            exp_peer: VecDeque::new(),
            dut_lcr: 0,
            peer_lcr: 0,
            pend: None,
            prev_wake: false,
            fails: Vec::new(),
            finished: false,
            start_ps: param(init, "START_PS", 2_000_000) as Ps,
            ports: Ports {
                wake: idx_in(init, "wake"),
                rdata: idx_in(init, "rdata"),
                intr: idx_in(init, "intr"),
                sout: idx_in(init, "sout"),
                rts: idx_in(init, "rts"),
                dtr: idx_in(init, "dtr"),
                out1: idx_in(init, "out1"),
                out2: idx_in(init, "out2"),
                o_addr: idx_out(init, "addr"),
                o_wr: idx_out(init, "wr"),
                o_rd: idx_out(init, "rd"),
                o_wdata: idx_out(init, "wdata"),
                o_sin: idx_out(init, "sin"),
                o_cts: idx_out(init, "cts"),
                o_dsr: idx_out(init, "dsr"),
                o_ri: idx_out(init, "ri"),
                o_dcd: idx_out(init, "dcd"),
                o_done: idx_out(init, "done"),
                o_fail: idx_out(init, "fail"),
            },
            bus: Bus::default(),
            reported: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        let p = &self.ports;
        for o in [p.o_addr, p.o_wr, p.o_rd, p.o_wdata, p.o_done, p.o_fail] {
            io.set_output(o, 0);
        }
        io.set_output(p.o_sin, 1);
        for o in [p.o_cts, p.o_dsr, p.o_ri, p.o_dcd] {
            io.set_output(o, 0);
        }
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let w = bit(io, self.ports.wake, false);
        self.tb.guard(io, "UART16550 host", w);
        let t = self.tb.ps(io);
        let falling = self.prev_wake && !w;
        self.prev_wake = w;
        let dut_sout = bit(io, self.ports.sout, true);
        let have_x = io.input_has_x(self.ports.sout);
        let rdata = val(io, self.ports.rdata) as u8;
        let mut line = true;
        let mut pins = Pins16550::default();
        let mut report = Vec::new();
        if t >= self.start_ps {
            // the serial peer (a model) with the device's SOUT as its SIN; the injector shares the device's SIN line
            let po = self.peer.eval(t, Pins16550 { sin: dut_sout, ..Pins16550::default() });
            let inj_level = self.inj.eval(t);
            line = po.sout && inj_level;
            pins = Pins16550 { sin: line, cts: po.rts, dsr: po.dtr, ri: po.out1, dcd: po.out2 };
            if !have_x {
                self.ck.eval(t, dut_sout);
                report.extend(self.ck.take_violations());
            }
            if falling && !self.finished {
                self.step(t, rdata);
            }
            {
                let dut_out = Out16550 {
                    sout: dut_sout,
                    rts: bit(io, self.ports.rts, false),
                    dtr: bit(io, self.ports.dtr, false),
                    out1: bit(io, self.ports.out1, false),
                    out2: bit(io, self.ports.out2, false),
                    intr: bit(io, self.ports.intr, false),
                };
                let intr = dut_out.intr;
                self.mirror.observe(t, pins, intr, dut_out);
            }
            let (mv, mm) = self.mirror.take();
            for v in mv {
                self.rep.violation(io, &v);
            }
            for m in mm {
                self.fails.push(m);
            }
            for v in self.peer.take_violations() {
                self.fails.push(format!("the peer model: {v}"));
            }
        }
        for v in report {
            self.rep.violation(io, &v);
        }
        if self.finished && !self.reported {
            self.finish(io, t);
        }
        let b = self.bus;
        let p = &self.ports;
        io.set_output(p.o_addr, u64::from(b.addr));
        io.set_output(p.o_wr, u64::from(b.wr));
        io.set_output(p.o_rd, u64::from(b.rd));
        io.set_output(p.o_wdata, u64::from(b.wdata));
        io.set_output(p.o_sin, u64::from(line));
        io.set_output(p.o_cts, u64::from(pins.cts));
        io.set_output(p.o_dsr, u64::from(pins.dsr));
        io.set_output(p.o_ri, u64::from(pins.ri));
        io.set_output(p.o_dcd, u64::from(pins.dcd));
        io.set_output(p.o_done, u64::from(self.reported));
        io.set_output(p.o_fail, u64::from(!self.fails.is_empty() || self.rep.total > 0));
    }
}

impl U16550Host {
    fn finish(&mut self, io: &mut Io<'_>, t: Ps) {
        self.reported = true;
        if !self.exp_dut.is_empty() {
            let n = self.exp_dut.len();
            self.fails.push(format!("{n} byte(s) sent by the peer were never read from the device"));
        }
        if self.fails.is_empty() && self.rep.total == 0 {
            io.print(&format!("UART E2E PASS [{}] 16550 script complete t={t} ps\n", self.rep.name));
        } else {
            let first = self.fails.first().cloned().unwrap_or_else(|| "rule violations".to_string());
            io.print(&format!("UART E2E FAIL [{}]: {} mismatches, {} violations, first: {first}\n", self.rep.name, self.fails.len(), self.rep.total));
        }
    }
}
