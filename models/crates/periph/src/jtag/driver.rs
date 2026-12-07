// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The JTAG scan driver: queues IR / DR scans, resets, idle clocks and arbitrary TMS paths, generates TCK, TMS, TDI and samples TDO.
//!
//! TMS and TDI change on the falling TCK edge (half a period before the rising edge that samples them); TDO is sampled in the
//! evaluation that raises TCK, which sees the value the target drove after the previous falling edge (TI primer p. 3-5). Scans of
//! a chain: devices are listed from the one next to TDI to the one next to TDO; the first bit shifted travels furthest, so the
//! stream starts with the last device's bits (LSB first).

use super::{Pins, State};
use crate::Ps;
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug)]
pub struct DriverCfg {
    /// Half of the TCK period.
    pub half: Ps,
}

#[derive(Clone, Copy, Debug)]
struct Cycle {
    tms: bool,
    tdi: bool,
    sample: bool,
}

/// What a scan returned: the TDO bits in the order they were sampled (the first is the register's least significant bit).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scan {
    pub bits: Vec<bool>,
    pub done_at: Ps,
}

impl Scan {
    /// The bits `lo..lo+len` as a little-endian number.
    pub fn value(&self, lo: usize, len: usize) -> u64 {
        (0..len.min(64)).fold(0u64, |a, i| a | (u64::from(self.bits.get(lo + i).copied().unwrap_or(false)) << i))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ph {
    Idle,
    Rise { at: Ps },
    Fall { at: Ps },
}

#[derive(Debug)]
pub struct Driver {
    pub cfg: DriverCfg,
    /// The state the TAP will be in once everything queued has run.
    pub state: State,
    jobs: VecDeque<(Vec<Cycle>, bool)>,
    cur: Vec<Cycle>,
    cur_scan: bool,
    idx: usize,
    ph: Ph,
    pins: Pins,
    sampled: Vec<bool>,
    /// The result of every scan (IR and DR), in order.
    pub scans: Vec<Scan>,
    pub cycles: u64,
}

impl Driver {
    pub fn new(cfg: DriverCfg) -> Driver {
        Driver {
            cfg,
            state: State::TestLogicReset,
            jobs: VecDeque::new(),
            cur: Vec::new(),
            cur_scan: false,
            idx: 0,
            ph: Ph::Idle,
            pins: Pins { tck: false, tms: true, tdi: false, trst_n: true },
            sampled: Vec::new(),
            scans: Vec::new(),
            cycles: 0,
        }
    }

    pub fn idle(&self) -> bool {
        self.jobs.is_empty() && self.ph == Ph::Idle
    }

    pub fn wake(&self) -> Option<Ps> {
        match self.ph {
            Ph::Idle => (!self.jobs.is_empty()).then_some(0),
            Ph::Rise { at } | Ph::Fall { at } => Some(at),
        }
    }

    fn walk(&mut self, cycles: &mut Vec<Cycle>, tms: &[bool]) {
        for &b in tms {
            cycles.push(Cycle { tms: b, tdi: false, sample: false });
            self.state = self.state.next(b);
        }
    }

    /// The shortest TMS path from `from` to `to`.
    pub fn path(from: State, to: State) -> Vec<bool> {
        if from == to {
            return Vec::new();
        }
        let mut seen = vec![from];
        let mut q = VecDeque::from([(from, Vec::new())]);
        while let Some((s, p)) = q.pop_front() {
            for tms in [false, true] {
                let n = s.next(tms);
                if seen.contains(&n) {
                    continue;
                }
                let mut np = p.clone();
                np.push(tms);
                if n == to {
                    return np;
                }
                seen.push(n);
                q.push_back((n, np));
            }
        }
        unreachable!("every state reaches every other");
    }

    /// Five TCKs with TMS high reach Test-Logic-Reset from any state (p. 3-6), then one TCK to Run-Test/Idle.
    pub fn reset(&mut self) {
        let mut c = Vec::new();
        self.walk(&mut c, &[true, true, true, true, true, false]);
        self.jobs.push_back((c, false));
    }

    /// Move to `to` along the shortest path (the intermediate clocks do not sample).
    pub fn goto(&mut self, to: State) {
        let mut c = Vec::new();
        let p = Driver::path(self.state, to);
        self.walk(&mut c, &p);
        self.jobs.push_back((c, false));
    }

    pub fn idle_clocks(&mut self, n: usize) {
        self.goto(State::RunTestIdle);
        let mut c = Vec::new();
        self.walk(&mut c, &vec![false; n]);
        self.jobs.push_back((c, false));
    }

    fn scan(&mut self, shift: State, bits: &[bool]) {
        let mut c = Vec::new();
        let p = Driver::path(self.state, shift);
        self.walk(&mut c, &p);
        let n = bits.len();
        for (i, &b) in bits.iter().enumerate() {
            let last = i + 1 == n;
            c.push(Cycle { tms: last, tdi: b, sample: true });
            self.state = self.state.next(last);
        }
        // Exit1 -> Update -> Run-Test/Idle
        self.walk(&mut c, &[true, false]);
        self.jobs.push_back((c, true));
    }

    /// Queue raw TCK clocks, one per `(tms, tdi)` pair, as one job: the TAP state the driver believes in follows TMS and the TDO level at
    /// every rising edge is recorded in the next entry of [`Driver::scans`] (`bits[i]` belongs to clock `i`). A Jam STAPL player drives
    /// the TAP with this (it tracks the TAP state itself).
    pub fn clocks(&mut self, seq: &[(bool, bool)]) {
        let mut c = Vec::with_capacity(seq.len());
        for &(tms, tdi) in seq {
            c.push(Cycle { tms, tdi, sample: true });
            self.state = self.state.next(tms);
        }
        self.jobs.push_back((c, true));
    }

    /// Shift `bits` (first = least significant of the last device) through the instruction registers.
    pub fn ir_scan(&mut self, bits: &[bool]) {
        self.scan(State::ShiftIr, bits);
    }

    pub fn dr_scan(&mut self, bits: &[bool]) {
        self.scan(State::ShiftDr, bits);
    }

    pub fn ir_scan_value(&mut self, v: u64, len: usize) {
        self.ir_scan(&Driver::bits(v, len));
    }

    pub fn dr_scan_value(&mut self, v: u64, len: usize) {
        self.dr_scan(&Driver::bits(v, len));
    }

    /// The little-endian bits of `v`.
    pub fn bits(v: u64, len: usize) -> Vec<bool> {
        (0..len).map(|i| i < 64 && (v >> i) & 1 == 1).collect()
    }

    /// The stream for a chain: `parts` are (value, length) of each device, device 0 next to TDI.
    pub fn chain_bits(parts: &[(u64, usize)]) -> Vec<bool> {
        parts.iter().rev().flat_map(|&(v, l)| Driver::bits(v, l)).collect()
    }

    /// Split a chain scan result back into its devices (device 0 is the last part of the stream).
    pub fn split_chain(scan: &Scan, lens: &[usize]) -> Vec<u64> {
        let mut out = vec![0; lens.len()];
        let mut lo = 0;
        for (i, &l) in lens.iter().enumerate().rev() {
            out[i] = scan.value(lo, l);
            lo += l;
        }
        out
    }

    /// The pins at `t`; `tdo` is the level on the TDO line.
    pub fn eval(&mut self, t: Ps, tdo: bool) -> Pins {
        for _ in 0..4 {
            match self.ph {
                Ph::Idle => {
                    if let Some((c, scan)) = self.jobs.pop_front() {
                        if c.is_empty() {
                            if scan {
                                self.scans.push(Scan::default());
                            }
                            continue;
                        }
                        self.cur = c;
                        self.cur_scan = scan;
                        self.idx = 0;
                        self.sampled.clear();
                        self.present();
                        self.ph = Ph::Rise { at: t + self.cfg.half };
                    }
                    break;
                }
                Ph::Rise { at } => {
                    if t >= at {
                        self.pins.tck = true;
                        if self.cur[self.idx].sample {
                            self.sampled.push(tdo);
                        }
                        self.cycles += 1;
                        self.ph = Ph::Fall { at: t + self.cfg.half };
                    }
                    break;
                }
                Ph::Fall { at } => {
                    if t >= at {
                        self.pins.tck = false;
                        self.idx += 1;
                        if self.idx < self.cur.len() {
                            self.present();
                            self.ph = Ph::Rise { at: t + self.cfg.half };
                            break;
                        }
                        if self.cur_scan {
                            self.scans.push(Scan { bits: std::mem::take(&mut self.sampled), done_at: t });
                        }
                        self.ph = Ph::Idle;
                        continue;
                    }
                    break;
                }
            }
        }
        self.pins
    }

    fn present(&mut self) {
        let c = self.cur[self.idx];
        self.pins.tms = c.tms;
        self.pins.tdi = c.tdi;
    }
}
