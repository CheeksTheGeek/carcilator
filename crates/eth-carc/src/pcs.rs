// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! `EthPcsMon` and `EthPcsSrc`: the 10GBASE-R PCS (Clause 49) at the block interface (one 66-bit block per clock: `hdr[1:0]` with bit 0 transmitted first, `data[63:0]`).
//!
//! * `EthPcsMon`: CLOCKED. Monitors a transmitting PCS: descrambles, judges every block with the rules ETH-P1..P7, decodes the blocks back to XGMII columns, assembles the
//!   frames and compares them bit for bit with the schedule of station A (`tools/eth/sched.txt`); ends the run after `FRAMES` frames and `COOL` further blocks.
//! * `EthPcsSrc`: CLOCKED. Plays the PMA side towards a receiving PCS: the frames of the schedule (or the pseudo-random test pattern, `TP`) through the Rust PCS transmitter as
//!   a serial bit stream cut into blocks at an offset of `MISALIGN` bits that follows the receiver's `bitslip` like a gearbox; `INJECT_*` disturb blocks (an invalid sync header,
//!   or one payload bit). It holds a cycle exact model of the lock and BER state diagrams (the receiver waits `SLIP_WAIT` clocks after a slip) and compares `block_lock`, `bitslip`,
//!   `hi_ber` (ETH-P8, P9), the decoded columns and the test-pattern error counter (ETH-P10); ends the run after `BLOCKS` blocks.

use crate::common::{Reporter, finish, idx_in, idx_out, param, report_new};
use carcilator_rt::foreign::{Foreign, Init, Io};
use eth::pcs::*;
use eth::rules::{Log, PcsRule, PinRule};
use eth::sched::{Sched, Who};
use eth::xgmii::{self, Col, XgmiiCfg, XgmiiChecker};
use std::collections::VecDeque;

pub struct EthPcsMon {
    rep: Reporter,
    sched: Sched,
    chk: PcsChecker,
    xg: XgmiiChecker,
    pins: Log<PinRule>,
    printed: [usize; 2],
    i_hdr: usize,
    i_data: usize,
    o_viol: usize,
    o_done: usize,
    want: usize,
    seen: usize,
    cool: u64,
    cool_left: Option<u64>,
    why: Vec<String>,
    started: bool,
    done: bool,
}

impl Foreign for EthPcsMon {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        EthPcsMon {
            rep: Reporter::new(init),
            sched: Sched::load().with_seed(crate::common::seed(init)),
            chk: PcsChecker::new(),
            xg: XgmiiChecker::new(XgmiiCfg::default()),
            pins: Log::default(),
            printed: [0; 2],
            i_hdr: idx_in(init, "hdr"),
            i_data: idx_in(init, "data"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            want: param(init, "FRAMES", 1) as usize,
            seen: 0,
            cool: param(init, "COOL", 300) as u64,
            cool_left: None,
            why: Vec::new(),
            started: false,
            done: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let x = io.input_has_x(self.i_hdr) || io.input_has_x(self.i_data);
            if !x {
                self.started = true;
            }
            if self.started {
                let t = io.time();
                if x {
                    self.pins.report(PinRule::Unknown, t, "X / Z on the PCS block interface".into());
                } else {
                    let b = Block { hdr: io.input_u64(self.i_hdr) as u8 & 3, payload: io.input_u64(self.i_data) };
                    self.chk.block(t, &b);
                    for (tc, col) in std::mem::take(&mut self.chk.cols) {
                        self.xg.step(tc, col);
                    }
                    let frames: Vec<_> = self.xg.frames.drain(..).collect();
                    for f in frames {
                        let i = self.seen;
                        self.seen += 1;
                        match self.sched.frame(Who::A, i) {
                            Some(w) if w.octets() == f.body => {}
                            Some(_) => self.why.push(format!("frame {i} differs from the schedule ({} octets seen)", f.body.len())),
                            None => self.why.push(format!("frame {i} decoded, the schedule has {}", self.sched.rows(Who::A).len())),
                        }
                    }
                }
                report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
                report_new(io, &mut self.rep, &self.pins, &mut self.printed[1]);
                match self.cool_left {
                    None if self.seen >= self.want => self.cool_left = Some(self.cool),
                    Some(0) => {
                        self.done = true;
                        self.conclude(io);
                    }
                    Some(n) => self.cool_left = Some(n - 1),
                    None => {}
                }
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl EthPcsMon {
    fn conclude(&mut self, io: &mut Io<'_>) {
        self.chk.finish();
        report_new(io, &mut self.rep, &self.chk.log, &mut self.printed[0]);
        let mut why = std::mem::take(&mut self.why);
        if self.seen != self.want {
            why.push(format!("{} frames decoded, {} expected", self.seen, self.want));
        }
        if !self.pins.is_empty() {
            why.push("X / Z on the block interface".into());
        }
        let counters = format!("frames={} blocks={} rules=[{}]", self.seen, self.chk.blocks, self.rep.counts());
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "ETH", &name, res);
    }
}

/// What the model says the receiver shows after one block.
#[derive(Clone, Copy, Debug)]
struct Snap {
    lock: bool,
    hi_ber: bool,
    slip: bool,
    col: (u64, u8),
    tp_errors: u64,
}

pub struct EthPcsSrc {
    rep: Reporter,
    sched: Sched,
    log: Log<PcsRule>,
    printed: usize,
    // ports
    i_rst: usize,
    i_slip: usize,
    i_lock: usize,
    i_ber: usize,
    i_d: usize,
    i_c: usize,
    i_tp: usize,
    o_hdr: usize,
    o_data: usize,
    o_viol: usize,
    o_done: usize,
    // parameters
    blocks: u64,
    inj: (u64, u64, u64, u64),
    /// Start the disturbance at the first block that opens a lock window (the limit tests of the lock state diagram need all invalid headers in ONE window).
    inj_align: bool,
    inj_start: Option<u64>,
    tp: bool,
    slip_wait: u64,
    // the stream
    bits: VecDeque<bool>,
    cols: VecDeque<Col>,
    frame_i: usize,
    tx: PcsTx,
    pat: TestPattern,
    sent: u64,
    // the model of the receiver
    status: RxStatus,
    mwait: u64,
    rxm: PcsRx,
    tc: TestChecker,
    pending: Option<Block>,
    prev: Option<Snap>,
    // counters
    locks: u64,
    slips: u64,
    hi_bers: u64,
    col_cmp: u64,
    prev_lock: bool,
    prev_hi: bool,
    why: Vec<String>,
    done: bool,
    started: bool,
}

impl Foreign for EthPcsSrc {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let tp = param(init, "TP", 0) != 0;
        let mut rng = periph::Rng::new(0x5EED);
        let mut bits = VecDeque::new();
        // a seed moves the block boundary of the runs that disturb nothing (the disturbed runs inject at a fixed block of a fixed alignment)
        let seed = crate::common::seed(init) as i64;
        let mis = if seed == 0 || param(init, "INJECT_AT", 0) != 0 { param(init, "MISALIGN", 0) } else { (param(init, "MISALIGN", 0) + seed * 5) % 66 };
        for _ in 0..mis {
            bits.push_back(rng.next_u64() & 1 == 1);
        }
        EthPcsSrc {
            rep: Reporter::new(init),
            sched: Sched::load().with_seed(crate::common::seed(init)),
            log: Log::default(),
            printed: 0,
            i_rst: idx_in(init, "rst_n"),
            i_slip: idx_in(init, "bitslip"),
            i_lock: idx_in(init, "block_lock"),
            i_ber: idx_in(init, "hi_ber"),
            i_d: idx_in(init, "rx_d"),
            i_c: idx_in(init, "rx_c"),
            i_tp: idx_in(init, "tp_err"),
            o_hdr: idx_out(init, "hdr"),
            o_data: idx_out(init, "data"),
            o_viol: idx_out(init, "viol"),
            o_done: idx_out(init, "done"),
            blocks: param(init, "BLOCKS", 4000) as u64,
            inj: (param(init, "INJECT_AT", 0) as u64, param(init, "INJECT_N", 0) as u64, param(init, "INJECT_STEP", 1).max(1) as u64, param(init, "INJECT_KIND", 0) as u64),
            inj_align: param(init, "INJECT_ALIGN", 0) != 0,
            inj_start: None,
            tp,
            slip_wait: param(init, "SLIP_WAIT", 4) as u64,
            bits,
            cols: VecDeque::new(),
            frame_i: 0,
            tx: PcsTx::new(0x2AA_AAAA_AAAA_AAAA),
            pat: TestPattern::new(0x2AA_AAAA_AAAA_AAAA, 0x155_5555_5555_5555, param(init, "TPZ", 1) != 0),
            sent: 0,
            status: RxStatus::new(param(init, "WINDOW", WINDOW_BLOCKS as i64) as u64),
            mwait: 0,
            rxm: PcsRx::default(),
            tc: TestChecker::new(param(init, "TPZ", 1) != 0),
            pending: None,
            prev: None,
            locks: 0,
            slips: 0,
            hi_bers: 0,
            col_cmp: 0,
            prev_lock: false,
            prev_hi: false,
            why: Vec::new(),
            done: false,
            started: false,
        }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        io.set_output(self.o_hdr, u64::from(HDR_CTRL));
        io.set_output(self.o_data, 0);
        io.set_output(self.o_viol, 0);
        io.set_output(self.o_done, 0);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        if !self.done {
            let rst = !io.input_has_x(self.i_rst) && io.input_u64(self.i_rst) & 1 != 0;
            if rst && !self.started {
                self.started = true;
                // the receiver takes the idle values of the outputs as its first block
                self.pending = Some(Block { hdr: HDR_CTRL, payload: 0 });
            }
            if self.started {
                self.step(io);
            }
        }
        io.set_output(self.o_viol, self.rep.total.min(0xFFFF_FFFF));
        io.set_output(self.o_done, u64::from(self.done));
    }
}

impl EthPcsSrc {
    fn next_col(&mut self) -> Col {
        if self.cols.is_empty() {
            if self.sent < 8 || self.tp {
                self.cols.push_back(Col::IDLE);
            } else {
                let n = self.sched.rows(Who::A).len();
                let f = self.sched.frame(Who::A, self.frame_i % n).unwrap();
                self.frame_i += 1;
                self.cols.extend(xgmii::encode(&f.wire(), 0));
                self.cols.extend([Col::IDLE, Col::IDLE]);
            }
        }
        self.cols.pop_front().unwrap()
    }

    /// The next 66 bits of the stream as a block (a gearbox: the stream is one long bit sequence).
    fn next_block(&mut self, slip: bool) -> Block {
        while self.bits.len() < 66 + 1 {
            let b = if self.tp {
                self.pat.block()
            } else {
                let c = self.next_col();
                self.tx.block(&c)
            };
            self.bits.extend([b.hdr & 1 == 1, b.hdr & 2 != 0]);
            self.bits.extend((0..64).map(|i| b.payload >> i & 1 == 1));
        }
        if slip {
            self.bits.pop_front();
        }
        let h0 = u8::from(self.bits.pop_front().unwrap());
        let h1 = u8::from(self.bits.pop_front().unwrap());
        let mut payload = 0u64;
        for i in 0..64 {
            payload |= u64::from(self.bits.pop_front().unwrap()) << i;
        }
        Block { hdr: h0 | h1 << 1, payload }
    }

    fn disturbed(&mut self, n: u64) -> Option<u64> {
        let (at, cnt, step, _) = self.inj;
        if at == 0 || n < at {
            return None;
        }
        if self.inj_start.is_none() && (!self.inj_align || (self.status.block_lock() && self.status.lock.sh_cnt() == 0 && self.mwait == 0)) {
            self.inj_start = Some(n);
        }
        let start = self.inj_start?;
        let d = n - start;
        (d.is_multiple_of(step) && d / step < cnt).then_some(d / step)
    }

    fn step(&mut self, io: &mut Io<'_>) {
        let t = io.time();
        let any_x = [self.i_slip, self.i_lock, self.i_ber, self.i_d, self.i_c, self.i_tp].iter().any(|&p| io.input_has_x(p));
        let b = |i: usize| io.input_u64(i) & 1 != 0;
        // 1. the receiver's outputs (they show the state after the block before the previous one: the pipeline of its registers)
        let (slip, lock, hi, d, c, tpe) = (b(self.i_slip), b(self.i_lock), b(self.i_ber), io.input_u64(self.i_d), io.input_u64(self.i_c) as u8, io.input_u64(self.i_tp));
        if any_x && self.sent > 4 {
            self.why.push("X / Z on the receiver's outputs".into());
        }
        if !any_x {
            if lock && !self.prev_lock {
                self.locks += 1;
            }
            if hi && !self.prev_hi {
                self.hi_bers += 1;
            }
            if slip {
                self.slips += 1;
            }
            self.prev_lock = lock;
            self.prev_hi = hi;
            // 2. compare with the model
            if let Some(s) = self.prev {
                if s.lock != lock || s.slip != slip {
                    self.log.report(PcsRule::BlockLock, t, format!("receiver shows block_lock={lock} bitslip={slip}, the lock state diagram gives block_lock={} slip={}", s.lock, s.slip));
                }
                if s.hi_ber != hi {
                    self.log.report(PcsRule::HiBer, t, format!("receiver shows hi_ber={hi}, the BER monitor gives {}", s.hi_ber));
                }
                if self.tp && s.tp_errors & 0xFFFF != tpe {
                    self.log.report(PcsRule::TestPattern, t, format!("test-pattern error counter {tpe}, expected {}", s.tp_errors & 0xFFFF));
                }
                if !self.tp && s.lock == lock && s.hi_ber == hi {
                    self.col_cmp += 1;
                    if s.col != (d, c) {
                        self.why.push(format!("decoded column {d:016x}/{c:02x}, expected {:016x}/{:02x} at {t} ps", s.col.0, s.col.1));
                    }
                }
            }
        }
        // 4. the model processes the block the receiver took at this edge
        if let Some(blk) = self.pending.take() {
            let valid = blk.hdr == HDR_DATA || blk.hdr == HDR_CTRL;
            let mut mslip = false;
            if self.mwait > 0 {
                self.mwait -= 1;
            } else {
                mslip = self.status.header(blk.hdr);
                if mslip {
                    self.mwait = self.slip_wait;
                }
            }
            let _ = valid;
            let (_, col) = self.rxm.block(&blk);
            if self.tp {
                self.tc.block(&blk);
            }
            let hi_ber = self.status.hi_ber() && !self.tp;
            let lock = self.status.block_lock();
            let shown = if !lock || hi_ber {
                // RX_INIT: two Local Fault ordered sets (Figure 49-17)
                let lf = Col::fault(1);
                (lf.d, lf.c)
            } else {
                (col.d, col.c)
            };
            self.prev = Some(Snap { lock, hi_ber, slip: mslip, col: shown, tp_errors: self.tc.errors });
        }
        // 3 and 5. apply the receiver's slip request, then put the next block on the pins
        let mut blk = self.next_block(slip && !any_x);
        if let Some(k) = self.disturbed(self.sent) {
            match self.inj.3 {
                0 => blk.hdr = if k.is_multiple_of(2) { 0b00 } else { 0b11 },
                _ => blk.payload ^= 1 << 10,
            }
        }
        self.pending = Some(blk);
        io.set_output(self.o_hdr, u64::from(blk.hdr));
        io.set_output(self.o_data, blk.payload);
        self.sent += 1;
        report_new(io, &mut self.rep, &self.log, &mut self.printed);
        if self.sent >= self.blocks {
            self.done = true;
            self.conclude(io);
        }
    }

    fn conclude(&mut self, io: &mut Io<'_>) {
        let mut why = std::mem::take(&mut self.why);
        why.truncate(3);
        let counters = format!("blocks={} locks={} slips={} hi_ber={} col_cmp={} rules=[{}]", self.sent, self.locks, self.slips, self.hi_bers, self.col_cmp, self.rep.counts());
        let name = self.rep.name.clone();
        let res = if why.is_empty() { Ok(counters) } else { Err(format!("{} ({counters})", why.join("; "))) };
        finish(io, "ETH", &name, res);
    }
}
