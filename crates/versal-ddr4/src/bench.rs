// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A directed bench: an AXI4 + AXI4-Lite master that runs a script of operations against the shell core on the DFI-level memory (the fast path) or the
//! pin-level devices (the composed path), with the port monitor attached to the pins. Used by the tests, the fault isolation proof and the
//! conformance suite.

use crate::chk::{Monitor, Snap};
use crate::core::{LiteIn, VersalCfg, VersalCore, VersalOut};
use ddr4::{Density, Uninit, Width};
use ddr4_dfi::tb::{FastBench, PinBench};
use ddr4_dfi::{CtlCycle, DfiCfg, DramParams, PhyCycle};
use ddr4_mig::axi::{AxiIn, AxiOut};
use ddr4_mig::MigCfg;

#[derive(Clone, Copy, Debug)]
pub enum Strb {
    /// All 64 strobes of every beat.
    Full,
    /// The lane window of the beat except its lowest byte (a partial write: wr_bytes).
    Hole,
    /// The lane window of the beat.
    Window,
}

#[derive(Clone, Copy, Debug)]
pub enum Op {
    Wr { addr: u64, len: u8, size: u8, burst: u8, strb: Strb, seed: u32 },
    Rd { addr: u64, len: u8, size: u8, burst: u8 },
    /// A control port write; `aw_first`: the address is offered 4 cycles before the data (else together; `false` with the data first is `data_first`).
    Lw { off: u32, v: u32, skew: i8 },
    Lr { off: u32 },
    /// Idle cycles (the settle time before register reads).
    Idle(u32),
}

pub struct Rng(pub u64);
impl Rng {
    pub fn step(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

pub fn pattern(seed: u32, beat: usize, i: usize) -> u8 {
    let mut x = (seed as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ ((beat as u64) << 20) ^ (i as u64).wrapping_mul(0x2545_f491_4f6c_dd1d);
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (x >> 32) as u8
}

/// The result of a run.
pub struct Run {
    pub mon: Monitor,
    pub lite_reads: Vec<(u32, u32)>,
    pub read_beats: Vec<Vec<u8>>,
    pub done: bool,
    pub cycles: u64,
    pub irq_seen: bool,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum St {
    Idle,
    Aw,
    W,
    B,
    Ar,
    R,
    LAw,
    LB,
    LAr,
    LR,
    Wait(u32),
}

struct Driver {
    script: Vec<Op>,
    pc: usize,
    st: St,
    beat: usize,
    delay: i32,
    rng: Rng,
    lite_reads: Vec<(u32, u32)>,
    read_beats: Vec<Vec<u8>>,
    // the inputs being driven
    axi: AxiIn,
    lite: LiteIn,
    cur: Option<Op>,
    lw_aw_done: bool,
    lw_w_done: bool,
}

impl Driver {
    fn new(script: Vec<Op>, seed: u64) -> Driver {
        Driver { script, pc: 0, st: St::Idle, beat: 0, delay: 0, rng: Rng(seed | 1), lite_reads: vec![], read_beats: vec![], axi: AxiIn::default(), lite: LiteIn::default(), cur: None, lw_aw_done: false, lw_w_done: false }
    }

    fn done(&self) -> bool {
        self.pc >= self.script.len() && self.st == St::Idle
    }

    /// The handshakes of the cycle that just ended (inputs against the previous outputs), then the inputs of the next cycle.
    fn advance(&mut self, last: &VersalOut, calib: bool) {
        let (a, o) = (self.axi, last.axi);
        let (l, lo) = (self.lite, last.lite);
        match self.st {
            St::Aw if a.awvalid && o.awready => {
                self.st = St::W;
                self.beat = 0;
            }
            St::W if a.wvalid && o.wready => {
                self.beat += 1;
                if let Some(Op::Wr { len, .. }) = self.cur
                    && self.beat == len as usize + 1
                {
                    self.st = St::B;
                }
            }
            St::B if o.bvalid && a.bready => self.st = St::Wait(1),
            St::Ar if a.arvalid && o.arready => {
                self.st = St::R;
                self.beat = 0;
            }
            St::R if o.rvalid && a.rready => {
                self.read_beats.push(o.rdata.to_vec());
                self.beat += 1;
                if let Some(Op::Rd { len, .. }) = self.cur
                    && self.beat == len as usize + 1
                {
                    self.st = St::Wait(1);
                }
            }
            St::LAw => {
                if l.awvalid && lo.awready {
                    self.lw_aw_done = true;
                }
                if l.wvalid && lo.wready {
                    self.lw_w_done = true;
                }
                if self.lw_aw_done && self.lw_w_done {
                    self.st = St::LB;
                    self.delay = (self.rng.step() % 4) as i32;
                }
            }
            St::LB if lo.bvalid && l.bready => self.st = St::Wait(1),
            St::LB if self.delay < -40 => self.st = St::Wait(1),
            St::LAr if l.arvalid && lo.arready => {
                self.st = St::LR;
                self.delay = (self.rng.step() % 4) as i32;
            }
            St::LR if lo.rvalid && l.rready => {
                if let Some(Op::Lr { off }) = self.cur {
                    self.lite_reads.push((off, lo.rdata));
                }
                self.st = St::Wait(1);
            }
            St::Wait(n) => {
                self.st = if n <= 1 { St::Idle } else { St::Wait(n - 1) };
            }
            _ => {}
        }
        if self.st == St::Idle && self.pc < self.script.len() && calib {
            let op = self.script[self.pc];
            self.pc += 1;
            self.cur = Some(op);
            self.beat = 0;
            self.st = match op {
                Op::Wr { .. } => St::Aw,
                Op::Rd { .. } => St::Ar,
                Op::Lw { .. } => {
                    self.lw_aw_done = false;
                    self.lw_w_done = false;
                    self.delay = 0;
                    St::LAw
                }
                Op::Lr { .. } => St::LAr,
                Op::Idle(n) => St::Wait(n.max(1)),
            };
        }
        // the inputs of the next cycle
        let mut a = AxiIn::default();
        let mut l = LiteIn::default();
        match (self.st, self.cur) {
            (St::Aw, Some(Op::Wr { addr, len, size, burst, .. })) => {
                a.awvalid = true;
                a.awaddr = addr;
                a.awlen = len;
                a.awsize = size;
                a.awburst = burst;
                a.awid = 1;
            }
            (St::W, Some(Op::Wr { addr, len, size, burst, strb, seed })) => {
                let ba = ddr4_mig::axi::beat_addrs(addr, len, size, if burst == 0 || burst == 3 { 1 } else { burst });
                let ad = ba[self.beat];
                let sz = 1usize << size;
                let lo = (ad as usize % 64) / sz * sz;
                let st = (ad as usize % 64).max(lo);
                let hi = lo + sz;
                let mut s = 0u64;
                for i in 0..64 {
                    a.wdata[i] = pattern(seed, self.beat, i);
                    let inwin = i >= st && i < hi;
                    let on = match strb {
                        Strb::Full => inwin,
                        Strb::Window => inwin,
                        Strb::Hole => inwin && i != st,
                    };
                    if on {
                        s |= 1 << i;
                    }
                }
                a.wstrb = s;
                a.wvalid = true;
                a.wlast = self.beat == len as usize;
            }
            (St::B, _) => a.bready = true,
            (St::Ar, Some(Op::Rd { addr, len, size, burst })) => {
                a.arvalid = true;
                a.araddr = addr;
                a.arlen = len;
                a.arsize = size;
                a.arburst = burst;
                a.arid = 2;
            }
            (St::R, _) => a.rready = !self.rng.step().is_multiple_of(4),
            (St::LAw, Some(Op::Lw { off, v, skew })) => {
                let t = self.delay;
                self.delay += 1;
                let (aw_at, w_at) = if skew >= 0 { (0, skew as i32) } else { (-(skew as i32), 0) };
                if !self.lw_aw_done && t >= aw_at {
                    l.awvalid = true;
                    l.awaddr = off;
                }
                if !self.lw_w_done && t >= w_at {
                    l.wvalid = true;
                    l.wdata = v;
                }
            }
            (St::LB, _) => {
                self.delay -= 1;
                // bready after a delay of 0..3 cycles: a response must be held
                l.bready = self.delay <= 0;
            }
            (St::LAr, Some(Op::Lr { off })) => {
                l.arvalid = true;
                l.araddr = off;
            }
            (St::LR, _) => {
                self.delay -= 1;
                l.rready = self.delay <= 0;
            }
            _ => {}
        }
        self.axi = a;
        self.lite = l;
    }
}

pub fn mig_cfg(grade: (&'static str, u32)) -> MigCfg {
    let p = DramParams::new(Width::X8, Density::Gb4, grade.0, grade.1, false).unwrap();
    let dfi = DfiCfg::new(4, 9, p.wl(), p.rl());
    MigCfg { p, dfi, ecc: true, reset_clks: 2700, cke_clks: 2700, neg: 0, zq_every: 3 }
}

/// Run `script` on the shell core. `composed`: the pin-level path with the DDR4 device models, else the DFI-level memory.
pub fn run(script: Vec<Op>, vcfg: VersalCfg, composed: bool, cycles: u64, seed: u64, settle: u64) -> Run {
    let cfg = mig_cfg(("DDR4-2666U", 750));
    let mut core = VersalCore::new(cfg.clone(), vcfg);
    let mut mon = Monitor::new(vcfg.onoff_reset, vcfg.ecc_test, settle);
    let mut drv = Driver::new(script, seed);
    let mut last = VersalOut { axi: AxiOut::default(), lite: Default::default(), irq: false, ctl: CtlCycle::idle(false, false), app: Default::default() };
    let mut prev_rsp = PhyCycle::default();
    let mut done_at = None;
    let mut irq_seen = false;
    let mut f = |n: u64, rsp: &PhyCycle| -> CtlCycle {
        if done_at.is_none() && drv.done() {
            done_at = Some(n);
        }
        let (axi, lite) = (drv.axi, drv.lite);
        mon.step(&Snap { axi, axo: last.axi, lite, lout: last.lite, irq: last.irq });
        let out = core.cycle(&axi, &lite, &prev_rsp);
        prev_rsp = *rsp;
        irq_seen |= out.irq;
        drv.advance(&last, last.app.calib_complete);
        let ctl = out.ctl;
        last = out;
        ctl
    };
    if composed {
        let mut pb = PinBench::new(cfg.dfi, &cfg.p, 2_000_000, 2_000_000);
        pb.run_with(cycles, &mut f);
    } else {
        let mut fb = FastBench::new(cfg.dfi, Uninit::Zero);
        fb.run_with(cycles, &cfg.dfi, &mut f);
    }
    let _ = done_at;
    Run { mon, lite_reads: std::mem::take(&mut drv.lite_reads), read_beats: std::mem::take(&mut drv.read_beats), done: done_at.is_some(), cycles: done_at.unwrap_or(cycles), irq_seen }
}
