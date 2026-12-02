// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The tick bench of the eUSB2 V2.0 compliance mode behaviour (mode 13, tick = one HS1 bit time: 2083.33 ps) and the Rust twin [`TpDev`] of
//! `rtl/usb2x_ref/eusb2_tp.sv`: a PHY with the Operational Mode (5) and Error Count (6) registers that transmits the test patterns of Table 3-19
//! after the TP Trigger.
//!
//! Word `a` (bench to RTL): `[7:0]` value, `[8]` write strobe, `[17:16]` 0 = write the Operational Mode register, 1 = write the Error Count
//! register, 2 = the receiver sees `value` bit errors. Word `b`: `[1:0]` phase (0 idle, 1 SYNC, 2 body, 3 EOP), `[2]` the body bit, `[3]` the
//! trigger bit d7, `[15:8]` the Error Count register. Plusargs of mode 13: `+V2_TP=n` (the test pattern, default 5).

use crate::Ps;
use crate::bench::{Args, TickBench, Viol, viol};
use crate::eusb2_v2::*;

pub const V2_TICK_PS: Ps = 2083;

/// The twin: one clock edge per call.
///
/// Faults (the RTL's `fault` has the same numbers): 1 the pattern starts 31 bit times after the write (EUSB-50), 2 d7 is cleared when the
/// pattern starts (EUSB-50), 3 the Error Count register is not reset by the Operational Mode write (EUSB-51), 4 it wraps instead of
/// saturating (EUSB-51), 5 TP(5) has a wrong bit (EUSB-52), 6 the gap between bursts is 31 bit times (EUSB-53), 7 d7 is never cleared (EUSB-50).
pub struct TpDev {
    pub fault: u8,
    opmode: u8,
    count: u32,
    d7: bool,
    stage: u8,
    cnt: u64,
    tp: u8,
    burst: u64,
    pg: Gen,
    body_i: u64,
    out: u32,
}

impl TpDev {
    pub fn new(fault: u8) -> TpDev {
        TpDev { fault, opmode: 0, count: 0, d7: false, stage: 0, cnt: 0, tp: 0, burst: 0, pg: Gen::new(0), body_i: 0, out: 0 }
    }

    pub fn tick(&mut self, a: u32) -> u32 {
        let f = self.fault;
        let wr = a & 0x100 != 0;
        let val = (a & 0xFF) as u8;
        let sel = (a >> 16) & 3;
        // ---- the registers
        if wr {
            match sel {
                0 => {
                    self.opmode = val;
                    let mode = val & 3;
                    if (mode == 1 || mode == 2) && f != 3 {
                        self.count = 0;
                    }
                    if val & 0x80 != 0 && (mode == 1 || mode == 2) {
                        self.d7 = true;
                        self.tp = (val >> 3) & 7;
                        self.stage = 1;
                        // the write is consumed one edge after the bench drives it: the first SYNC bit is `cnt` bit times after the bench's write
                        self.cnt = if f == 1 { 31 } else { 32 };
                        self.burst = 0;
                    }
                }
                1 => self.count = u32::from(val),
                _ => {
                    self.count = if f == 4 { (self.count + u32::from(val)) & 0xFF } else { (self.count + u32::from(val)).min(255) };
                }
            }
        }
        // ---- the transmitter
        let mut phase = 0u32;
        let mut bit = false;
        match self.stage {
            1 => {
                self.cnt -= 1;
                if self.cnt == 0 {
                    self.stage = 2;
                    self.cnt = 0;
                    self.pg = Gen::new(self.tp);
                    self.body_i = 0;
                    if f == 2 {
                        self.d7 = false;
                    }
                }
            }
            _ => {}
        }
        match self.stage {
            2 => {
                phase = 1;
                self.cnt += 1;
                if self.cnt == SYNC_BITS {
                    self.stage = 3;
                    self.cnt = 0;
                }
            }
            3 => {
                phase = 2;
                let mut b = self.pg.next();
                if f == 5 && self.tp == 5 && self.body_i == 5_000 {
                    b = !b;
                }
                bit = b;
                self.body_i += 1;
                let len = tp_plan(self.tp).map_or(0, |x| x.1);
                if self.body_i == len {
                    self.stage = 4;
                    self.cnt = 0;
                }
            }
            4 => {
                phase = 3;
                self.cnt += 1;
                if self.cnt == EOP_BITS {
                    self.burst += 1;
                    let n = tp_plan(self.tp).map_or(1, |x| x.0);
                    if self.burst >= n {
                        self.stage = 0;
                        if f != 7 {
                            self.d7 = false;
                        }
                    } else {
                        self.stage = 5;
                        self.cnt = 0;
                    }
                }
            }
            5 => {
                self.cnt += 1;
                let gap = if f == 6 { 31 } else { 32 };
                if self.cnt >= gap {
                    self.stage = 2;
                    self.cnt = 0;
                    self.pg = Gen::new(self.tp);
                    self.body_i = 0;
                }
            }
            _ => {}
        }
        self.out = phase | (u32::from(bit) << 2) | (u32::from(self.d7) << 3) | (self.count.min(255) << 8);
        self.out
    }
}

#[derive(Clone, Copy, Debug)]
enum Op {
    WriteOp(u8),
    WriteCount(u8),
    Rx(u8),
    ReadOp,
    ReadCount,
}

pub struct V2Bench {
    chk: V2Checker,
    tp: u8,
    ops: Vec<(u64, Op)>,
    pc: usize,
    n: u64,
    written: u8,
    next_poll: u64,
    trig_at: u64,
    started: bool,
    done_at: Option<u64>,
    last_phase: u32,
    end_read: Option<u64>,
    bursts_seen: u64,
}

impl V2Bench {
    pub fn new(a: &dyn Args) -> V2Bench {
        let tp = a.num("V2_TP").unwrap_or(5) as u8 & 7;
        let ops = vec![
            (10, Op::WriteOp(0x01)),
            (30, Op::ReadCount),
            (40, Op::Rx(100)),
            (50, Op::Rx(100)),
            (70, Op::ReadCount),
            (80, Op::Rx(100)),
            (100, Op::ReadCount),
            (110, Op::WriteCount(0)),
            (130, Op::ReadCount),
            (140, Op::Rx(5)),
            (160, Op::ReadCount),
            (170, Op::WriteOp(0x02)),
            (190, Op::ReadCount),
            (300, Op::WriteOp(0x80 | (tp << 3) | 0x01)),
            (320, Op::ReadOp),
        ];
        V2Bench { chk: V2Checker::new(), tp, ops, pc: 0, n: 0, written: 0, next_poll: 50_000, trig_at: 300, started: false, done_at: None, last_phase: 0, end_read: None, bursts_seen: 0 }
    }
}

impl TickBench for V2Bench {
    fn tick(&mut self, _now: Ps, b: u32) -> u32 {
        let n = self.n;
        self.n += 1;
        let mut a = 0u32;
        if n >= 2 {
            // the output of the edge that consumed the word of tick n - 2, effective at tick n - 1
            let t = n - 1;
            let phase = b & 3;
            let bit = b >> 2 & 1 == 1;
            let p = match phase {
                0 => Phase::Idle,
                1 => Phase::Sync,
                2 => Phase::Body(bit),
                _ => Phase::Eop,
            };
            self.chk.bit(t, p);
            if phase != 0 {
                self.started = true;
            }
            if self.started && phase == 0 && self.last_phase == 3 {
                self.bursts_seen += 1;
                if self.bursts_seen >= tp_plan(self.tp).map_or(1, |x| x.0) && self.done_at.is_none() {
                    self.done_at = Some(n);
                }
            }
            self.last_phase = phase;
            // scheduled reads that came due, and the polling of the trigger bit
            let d7 = b >> 3 & 1 == 1;
            if self.end_read == Some(n) {
                self.chk.ev(&V2Ev::OpRead { t, val: (self.written & 0x7F) | (u8::from(d7) << 7) });
            }
            if n >= self.next_poll && n > self.trig_at && self.done_at.is_none() {
                self.next_poll += 50_000;
                self.chk.ev(&V2Ev::OpRead { t, val: (self.written & 0x7F) | (u8::from(d7) << 7) });
            }
            if self.done_at == Some(n) {
                self.end_read = Some(n + 12);
            }
            let ops_pending = self.pc < self.ops.len() && self.ops[self.pc].0 == n;
            if ops_pending {
                let op = self.ops[self.pc].1;
                self.pc += 1;
                let tn = n;
                match op {
                    Op::WriteOp(v) => {
                        self.written = v;
                        a = 0x100 | u32::from(v);
                        self.chk.ev(&V2Ev::OpWrite { t: tn, val: v });
                    }
                    Op::WriteCount(v) => {
                        a = 0x100 | (1 << 16) | u32::from(v);
                        self.chk.ev(&V2Ev::CountWrite { t: tn, val: v });
                    }
                    Op::Rx(k) => {
                        a = 0x100 | (2 << 16) | u32::from(k);
                        self.chk.ev(&V2Ev::RxErrors { t: tn, n: u32::from(k) });
                    }
                    Op::ReadOp => self.chk.ev(&V2Ev::OpRead { t, val: (self.written & 0x7F) | (u8::from(d7) << 7) }),
                    Op::ReadCount => self.chk.ev(&V2Ev::CountRead { t, val: (b >> 8 & 0xFF) as u8 }),
                }
            }
        }
        a
    }
    fn done(&self) -> bool {
        self.end_read.is_some_and(|e| self.n > e + 20) || self.n > 12_500_000
    }
    fn finish(&mut self) -> Vec<Viol> {
        self.chk.finish();
        self.chk.violations().iter().map(viol).collect()
    }
    fn outcome(&self) -> Result<String, String> {
        if self.done_at.is_none() {
            return Err(format!("the pattern TP({}) never completed", self.tp));
        }
        Ok(format!("mode=eusb2tp tp={} bursts={} reads={}", self.tp, tp_plan(self.tp).map_or(0, |x| x.0), self.chk.reads))
    }
}
