// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xSPI controller driver: turns a transaction description (`Xfer`) into pin waveforms with the timing of `CtlCfg`
//! and captures read data from the target's DS edges (1S: from CK). Time driven like the device: `eval(t, &PinsIn)`.

use crate::generated::Grade;
use crate::proto::*;
use crate::timing::Timing;
use crate::{PinsIn, Ps};
use std::collections::VecDeque;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Cmd(u8),
    Ext(u8),
    /// Controller-driven bytes (modifier or write data).
    Out(Vec<u8>),
    /// Idle CK cycles (initial latency / turn-around).
    Dummy(u32),
    /// Read this many bytes.
    In(usize),
}

#[derive(Clone, Debug)]
pub struct Xfer {
    pub mode: Mode,
    pub phases: Vec<Phase>,
    /// Profile 2.0 writes with latency: DS mask per byte of the last Out phase, the write data (true = masked, DS driven HIGH).
    pub ds_mask: Option<Vec<bool>>,
}

impl Xfer {
    pub fn new(mode: Mode) -> Xfer {
        Xfer { mode, phases: vec![], ds_mask: None }
    }
    pub fn push(mut self, p: Phase) -> Xfer {
        self.phases.push(p);
        self
    }
    /// The opcode that selects `op` in `cfg`.
    pub fn code_of(cfg: &ProtoCfg, op: Op) -> u8 {
        (0..=255u8).find(|&c| plan(cfg, c).map(|p| p.op == op).unwrap_or(false)).unwrap_or_else(|| panic!("no opcode for {op:?} in {:?}", cfg.mode))
    }
    /// A Profile 1.0 / 1S transaction of `op` with address `addr`, write data `out` and `nin` bytes to read.
    pub fn op(cfg: &ProtoCfg, op: Op, addr: u64, out: &[u8], nin: usize) -> Xfer {
        let c = Xfer::code_of(cfg, op);
        let pl = plan(cfg, c).unwrap();
        let mut x = Xfer::new(cfg.mode).push(Phase::Cmd(c));
        if pl.ext {
            x = x.push(Phase::Ext(cfg.ext.ext_for(c)));
        }
        if pl.modbytes > 0 {
            let n = pl.modbytes as usize;
            let a: Vec<u8> = (0..n).map(|i| (addr >> (8 * (n - 1 - i))) as u8).collect();
            x = x.push(Phase::Out(a));
        }
        if pl.lat > 0 {
            x = x.push(Phase::Dummy(pl.lat));
        }
        if pl.dir == Dir::Out && !out.is_empty() {
            x = x.push(Phase::Out(out.to_vec()));
        }
        if pl.dir == Dir::In && nin > 0 {
            x = x.push(Phase::In(nin));
        }
        x
    }
    /// A Profile 2.0 transaction: command byte `cmd`, word address, latency cycles, write words or `nin` bytes to read.
    pub fn p2(cmd: u8, word: u64, lat: u32, out: &[u8], nin: usize) -> Xfer {
        let mut x = Xfer::new(Mode::D8).push(Phase::Cmd(cmd)).push(Phase::Out(p2_modifier(word).to_vec()));
        if lat > 0 {
            x = x.push(Phase::Dummy(lat));
        }
        if !out.is_empty() {
            x = x.push(Phase::Out(out.to_vec()));
        }
        if nin > 0 {
            x = x.push(Phase::In(nin));
        }
        x
    }
}

#[derive(Clone, Debug)]
pub struct CtlCfg {
    pub grade: Grade,
    pub period: Ps,
    /// CK HIGH width.
    pub high: Ps,
    /// CS# LOW to the first CK rising edge.
    pub cs_ckh: Ps,
    /// Last CK falling edge to CS# HIGH.
    pub ck_csh: Ps,
    /// Override of `ck_csh` for transactions without a data-in phase (the target drives no DS there, so a short CK-to-CS# gap can only
    /// break tCKLCSH and never also tDSLCSH). Used by the `ckl_csh` fault of the end-to-end testbench.
    pub ck_csh_no_ds: Option<Ps>,
    /// IO transition after a DDR sampling edge (setup = period/2 - hold).
    pub hold: Ps,
    /// IO transition after the rising sampling edge in 1S (default: the falling edge).
    pub sdr_hold: Ps,
}

impl CtlCfg {
    pub fn new(grade: Grade) -> CtlCfg {
        let tm = Timing::new(grade);
        let p = tm.period_nominal();
        CtlCfg { grade, period: p, high: p / 2, cs_ckh: tm.csl_ckh(), ck_csh: tm.ckl_csh() + 1000, ck_csh_no_ds: None, hold: p / 4, sdr_hold: p / 2 }
    }
}

#[derive(Clone, Copy, Debug)]
enum CEv {
    Cs(bool),
    Ck(bool),
    Io(u8),
    IoOe(u8),
    Ds(bool),
    DsOe(bool),
    /// Capture IO for the 1S read (at a CK rising edge).
    Sample1,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CtlOut {
    pub cs_n: bool,
    pub ck: bool,
    pub io: u8,
    pub io_oe: u8,
    pub ds: bool,
    pub ds_oe: bool,
}

pub struct Controller {
    pub cfg: CtlCfg,
    ev: VecDeque<(Ps, CEv)>,
    dyn_ev: Vec<(Ps, bool)>,
    out: CtlOut,
    pub rd: Vec<u8>,
    mode: Mode,
    acc: u16,
    nacc: u32,
    capture_ds: bool,
    cap: (Ps, Ps),
    prev_ds: bool,
    pub done: bool,
}

impl Controller {
    pub fn new(cfg: CtlCfg) -> Controller {
        Controller { cfg, ev: VecDeque::new(), dyn_ev: vec![], out: CtlOut { cs_n: true, ..Default::default() }, rd: vec![], mode: Mode::S1, acc: 0, nacc: 0, capture_ds: false, cap: (0, 0), prev_ds: false, done: true }
    }

    pub fn out(&self) -> CtlOut {
        self.out
    }

    pub fn wake(&self) -> Option<Ps> {
        let a = self.ev.front().map(|e| e.0);
        let b = self.dyn_ev.iter().map(|e| e.0).min();
        match (a, b) {
            (Some(x), Some(y)) => Some(x.min(y)),
            (x, y) => x.or(y),
        }
    }

    /// Queue the waveform of `x` starting with CS# falling at `t0`.
    pub fn start(&mut self, x: &Xfer, t0: Ps) {
        assert!(self.done, "controller busy");
        self.done = false;
        self.rd.clear();
        self.mode = x.mode;
        self.capture_ds = false;
        self.acc = 0;
        self.nacc = 0;
        let c = self.cfg.clone();
        let (t, h) = (c.period, c.high);
        let l = x.mode.lanes();
        let lane_mask: u8 = match x.mode {
            Mode::S1 => 0x01,
            Mode::D8 => 0xFF,
            Mode::Q4 => 0x0F,
        };
        let mut ev: Vec<(Ps, CEv)> = vec![(t0, CEv::Cs(false))];
        let first_rise = t0 + c.cs_ckh;
        // per-cycle bookkeeping: cycle k rises at r(k) and falls at r(k) + h
        let r = |k: u64| first_rise + k * t;
        let mut cycle: u64 = 0; // next free cycle
        // sampling units of controller-driven data: (edge time, lane value)
        let mut units: Vec<(Ps, u8)> = vec![];
        let mut in_ranges: Vec<(u64, usize)> = vec![]; // (first cycle, bytes)
        let mut half = 0u64; // DDR: edges used in the current cycle (0 or 1)
        let mut mask_idx = 0usize;
        let mut masks: Vec<(Ps, bool)> = vec![];
        // the DS write mask (Profile 2.0, JESD251D 6.10.3.5.3) covers the write data only: the last Out phase
        let last_out = x.phases.iter().rposition(|p| matches!(p, Phase::Out(_)));
        for (pi, ph) in x.phases.iter().enumerate() {
            // a phase change inside a cycle (odd byte count in a DDR phase) pads to the cycle boundary
            let finish_cycle = |cycle: &mut u64, half: &mut u64| {
                if *half != 0 {
                    *cycle += 1;
                    *half = 0;
                }
            };
            match ph {
                Phase::Cmd(b) | Phase::Ext(b) => self.push_bytes(&[*b], x.mode, &mut cycle, &mut half, &mut units, &r, h),
                Phase::Out(bs) => {
                    let first = units.len();
                    let _ = first;
                    for &b in bs {
                        let n0 = units.len();
                        self.push_bytes(&[b], x.mode, &mut cycle, &mut half, &mut units, &r, h);
                        if let (Some(m), true) = (&x.ds_mask, Some(pi) == last_out) {
                            let e = units.get(n0).map(|u| u.0).unwrap_or(0);
                            masks.push((e, m.get(mask_idx).copied().unwrap_or(false)));
                            mask_idx += 1;
                        }
                    }
                }
                Phase::Dummy(n) => {
                    finish_cycle(&mut cycle, &mut half);
                    cycle += *n as u64;
                }
                Phase::In(n) => {
                    finish_cycle(&mut cycle, &mut half);
                    let cycles = match x.mode {
                        Mode::S1 => 8 * *n as u64,
                        Mode::D8 => (*n as u64).div_ceil(2),
                        Mode::Q4 => (*n as u64 * 2).div_ceil(2),
                    };
                    in_ranges.push((cycle, *n));
                    cycle += cycles;
                }
            }
        }
        if half != 0 {
            cycle += 1;
        }
        let last_fall = r(cycle.saturating_sub(1)) + h;
        // CK edges
        for k in 0..cycle {
            ev.push((r(k), CEv::Ck(true)));
            ev.push((r(k) + h, CEv::Ck(false)));
        }
        // IO data: unit i valid around its sampling edge e_i: it changes at e_{i-1} + hold (DDR) / e_{i-1} + sdr_hold (1S)
        let mut prev_edge: Option<Ps> = None;
        for (i, &(e, v)) in units.iter().enumerate() {
            // contiguous with the previous unit? otherwise the lanes were released in between (a latency separates write data from the modifier)
            let contiguous = i > 0 && {
                let pe = units[i - 1].0;
                e - pe <= t
            };
            let tc = match (x.mode, prev_edge) {
                (Mode::S1, Some(p)) if contiguous => p + c.sdr_hold,
                (Mode::S1, _) => e - (t - h).max(1),
                (_, Some(p)) if contiguous => p + c.hold,
                (_, _) => e - (t / 2 - c.hold),
            };
            if !contiguous || i == 0 {
                ev.push((tc, CEv::IoOe(lane_mask)));
            }
            ev.push((tc, CEv::Io(v)));
            let last_of_run = units.get(i + 1).map(|n| n.0 - e > t).unwrap_or(true);
            if last_of_run {
                let rel = e + if x.mode == Mode::S1 { c.sdr_hold } else { c.hold };
                ev.push((rel, CEv::IoOe(0)));
            }
            prev_edge = Some(e);
        }
        let _ = l;
        // Profile 2.0 DS mask: the controller drives DS during the data bytes
        if !masks.is_empty() {
            let first_e = masks[0].0;
            ev.push((first_e - (t / 2 - c.hold), CEv::DsOe(true)));
            for (i, &(e, m)) in masks.iter().enumerate() {
                let tc = if i == 0 { e - (t / 2 - c.hold) } else { masks[i - 1].0 + c.hold };
                ev.push((tc, CEv::Ds(m)));
            }
            ev.push((masks.last().unwrap().0 + c.hold, CEv::DsOe(false)));
        }
        // 1S capture
        if x.mode == Mode::S1 {
            for &(cy, n) in &in_ranges {
                for bit in 0..(8 * n as u64) {
                    ev.push((r(cy + bit), CEv::Sample1));
                }
            }
        } else if let (Some(&(cy, n)), Some(&(cy2, n2))) = (in_ranges.first(), in_ranges.last()) {
            self.capture_ds = true;
            let cyc = |n: usize| match x.mode { Mode::Q4 => n as u64, _ => (n as u64).div_ceil(2) };
            self.cap = (r(cy), r(cy2 + cyc(n2)));
            let _ = n;
        }
        let target_drives_ds = x.phases.iter().any(|p| matches!(p, Phase::In(_)));
        let end = last_fall + if target_drives_ds { c.ck_csh } else { c.ck_csh_no_ds.unwrap_or(c.ck_csh) };
        ev.push((end, CEv::Cs(true)));
        ev.push((end, CEv::End));
        ev.sort_by_key(|e| e.0);
        // keep the relative order of same-time events as generated (stable sort)
        self.ev = ev.into();
    }

    /// Append the sampling units of one byte; DDR modes use one edge per byte (Q4: two nibbles).
    #[allow(clippy::too_many_arguments)]
    fn push_bytes(&self, bs: &[u8], mode: Mode, cycle: &mut u64, half: &mut u64, units: &mut Vec<(Ps, u8)>, r: &dyn Fn(u64) -> Ps, h: Ps) {
        for &b in bs {
            match mode {
                Mode::S1 => {
                    for i in (0..8).rev() {
                        units.push((r(*cycle), (b >> i) & 1));
                        *cycle += 1;
                    }
                }
                Mode::D8 => {
                    let e = if *half == 0 { r(*cycle) } else { r(*cycle) + h };
                    units.push((e, b));
                    self.next_half(cycle, half);
                }
                Mode::Q4 => {
                    for nib in [b >> 4, b & 0xF] {
                        let e = if *half == 0 { r(*cycle) } else { r(*cycle) + h };
                        units.push((e, nib));
                        self.next_half(cycle, half);
                    }
                }
            }
        }
    }

    fn next_half(&self, cycle: &mut u64, half: &mut u64) {
        if *half == 0 {
            *half = 1;
        } else {
            *half = 0;
            *cycle += 1;
        }
    }

    /// Evaluate at `t` with the resolved bus `p`; returns what the controller drives.
    pub fn eval(&mut self, t: Ps, p: &PinsIn) -> CtlOut {
        // capture from DS edges
        if self.capture_ds && p.ds != self.prev_ds && !self.out.cs_n && t >= self.cap.0 && t < self.cap.1 {
            // DS toggles only when the target drives it in the data phase; a toggle starts a capture a quarter period later
            self.dyn_ev.push((t + self.cfg.period / 4, true));
        }
        self.prev_ds = p.ds;
        // dynamic captures
        let mut due: Vec<Ps> = self.dyn_ev.iter().filter(|e| e.0 <= t).map(|e| e.0).collect();
        due.sort();
        self.dyn_ev.retain(|e| e.0 > t);
        for _ in due {
            self.capture(p);
        }
        while let Some(&(te, e)) = self.ev.front() {
            if te > t {
                break;
            }
            self.ev.pop_front();
            match e {
                CEv::Cs(v) => self.out.cs_n = v,
                CEv::Ck(v) => self.out.ck = v,
                CEv::Io(v) => self.out.io = v,
                CEv::IoOe(m) => self.out.io_oe = m,
                CEv::Ds(v) => self.out.ds = v,
                CEv::DsOe(v) => self.out.ds_oe = v,
                CEv::Sample1 => {
                    let bit = (p.io >> 1) & 1;
                    self.acc = (self.acc << 1) | bit as u16;
                    self.nacc += 1;
                    if self.nacc == 8 {
                        self.rd.push(self.acc as u8);
                        self.acc = 0;
                        self.nacc = 0;
                    }
                }
                CEv::End => self.done = true,
            }
        }
        self.out
    }

    fn capture(&mut self, p: &PinsIn) {
        match self.mode {
            Mode::D8 => self.rd.push(p.io),
            Mode::Q4 => {
                self.acc = (self.acc << 4) | (p.io & 0xF) as u16;
                self.nacc += 1;
                if self.nacc == 2 {
                    self.rd.push(self.acc as u8);
                    self.acc = 0;
                    self.nacc = 0;
                }
            }
            Mode::S1 => {}
        }
    }
}
