// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A scripted Avalon-MM master, a legal random script generator and the closed loops (flat memory, DDR4 on the DFI-level memory) with the port monitor on the pins of
//! the Agilex 7 F/I-Series EMIF user port. Used by the tests.

use crate::BEAT;
use crate::avl_chk::{Monitor, Snap};
use crate::avl_front::{ADDR_MASK, ALL_LANES, AvlCfg, AvlFront, AvlIn, AvlOut, burst_of};
use crate::avl_rules::AvlMFault;
use crate::back::{Backend, Ddr4Back, MemBack};
use crate::bench::{Rng, mig_cfg, pat};
use ddr4::Uninit;
use ddr4_dfi::PhyCycle;
use ddr4_dfi::tb::FastBench;
use ddr4_mig::Controller;

/// The byteenable of a write beat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Be {
    Full,
    /// Every lane but lane 0.
    Hole,
    /// The lower half.
    Half,
    /// Lanes 4..12.
    Mid,
    /// No lane (a write that changes nothing).
    Zero,
    /// 0x0f0f_0f0f: not contiguous (a master fault).
    Gap,
}

impl Be {
    pub fn mask(self) -> u32 {
        match self {
            Be::Full => ALL_LANES,
            Be::Hole => ALL_LANES & !1,
            Be::Half => 0xffff,
            Be::Mid => 0x0000_0ff0,
            Be::Zero => 0,
            Be::Gap => 0x0f0f_0f0f,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct AWr {
    pub addr: u32,
    /// The burstcount of the command (0 only as a master fault).
    pub len: u8,
    pub seed: u32,
    pub be: Be,
    /// Drive amm_read together with the first beat (a master fault).
    pub both_rw: bool,
    /// Present a one-word read after the first beat, inside the burst (a master fault).
    pub mid_read: Option<u32>,
    /// Keep amm_beginbursttransfer high in the second clock too (a master fault).
    pub bbt_long: bool,
}

impl AWr {
    pub fn new(addr: u32, len: u8, seed: u32) -> AWr {
        AWr { addr, len, seed, be: Be::Full, both_rw: false, mid_read: None, bbt_long: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ARd {
    pub addr: u32,
    pub len: u8,
}

#[derive(Clone, Debug)]
pub enum AOp {
    Wr(AWr),
    /// Read commands, issued back to back.
    Rd(Vec<ARd>),
    Idle(u32),
}

pub struct Master {
    script: Vec<AOp>,
    pc: usize,
    pub avl: AvlIn,
    cur_w: Option<AWr>,
    w_k: usize,
    mid_done: bool,
    mid_now: bool,
    rds: Vec<ARd>,
    r_idx: usize,
    /// Read beats still to come.
    pub exp: usize,
    pub got: u64,
    pub spurious: u64,
    idle: u32,
    fresh: bool,
    rng: Rng,
    /// Gaps inside write bursts (write low between two beats).
    pub stall: bool,
    /// A master fault: the first command is withdrawn for one clock while amm_ready is low.
    pub drop_first: bool,
    blank: bool,
}

/// The address and burstcount a continuing write beat drives: unrelated to the burst's (they are ignored after the first beat, AVL 3.5.5).
fn junk(w: &AWr, k: usize) -> (u32, u8) {
    ((w.addr ^ 0x2aa5 ^ (k as u32 * 7)) & ADDR_MASK, (1 + (w.seed as usize + k * 13) % 127) as u8)
}

impl Master {
    pub fn new(script: Vec<AOp>, seed: u64, stall: bool) -> Master {
        Master { script, pc: 0, avl: AvlIn::default(), cur_w: None, w_k: 0, mid_done: false, mid_now: false, rds: vec![], r_idx: 0, exp: 0, got: 0, spurious: 0, idle: 0, fresh: true, rng: Rng(seed | 1), stall, drop_first: false, blank: false }
    }

    pub fn done(&self) -> bool {
        self.pc >= self.script.len() && self.cur_w.is_none() && self.rds.is_empty() && self.exp == 0 && self.idle == 0
    }

    fn wdata(w: &AWr, k: usize) -> [u8; BEAT] {
        let mut d = [0u8; BEAT];
        for (l, b) in d.iter_mut().enumerate() {
            *b = pat(w.seed, k, l);
        }
        d
    }

    /// The handshake of the cycle that ended (`self.avl` against the outputs `o` seen in it), then the inputs of the next cycle.
    pub fn advance(&mut self, o: &AvlOut) {
        let a = self.avl;
        let presented = a.read || a.write;
        let acc = presented && o.ready;
        if o.readdatavalid {
            if self.exp > 0 {
                self.exp -= 1;
                self.got += 1;
            } else {
                self.spurious += 1;
            }
        }
        if acc {
            self.fresh = true;
            if self.mid_now {
                self.mid_now = false;
                self.mid_done = true;
                self.exp += 1;
            } else if a.write {
                self.w_k += 1;
                if self.cur_w.is_some_and(|w| self.w_k >= burst_of(w.len) as usize) {
                    self.cur_w = None;
                }
            } else {
                self.exp += burst_of(a.burstcount) as usize;
                self.r_idx += 1;
                if self.r_idx >= self.rds.len() {
                    self.rds.clear();
                }
            }
        } else if !presented {
            self.fresh = true;
        }
        if self.drop_first && presented && !o.ready && !self.blank {
            // withdrawn for one clock
            self.blank = true;
            self.drop_first = false;
            self.avl = AvlIn { burstcount: 1, ..AvlIn::default() };
            return;
        }
        self.blank = false;
        if self.idle > 0 {
            self.idle -= 1;
        }
        if self.cur_w.is_none() && self.rds.is_empty() && self.idle == 0 && self.pc < self.script.len() {
            match self.script[self.pc].clone() {
                AOp::Wr(w) => {
                    self.cur_w = Some(w);
                    self.w_k = 0;
                    self.mid_done = false;
                }
                AOp::Rd(v) => {
                    self.rds = v;
                    self.r_idx = 0;
                }
                AOp::Idle(c) => self.idle = c,
            }
            self.pc += 1;
        }
        let mut n = AvlIn::default();
        let was_accepting = acc || !presented;
        if let Some(w) = self.cur_w {
            let k = self.w_k;
            if let (Some(ma), false, 1) = (w.mid_read, self.mid_done, k) {
                n.read = true;
                n.address = ma;
                n.burstcount = 1;
                self.mid_now = true;
            } else if self.stall && k > 0 && was_accepting && self.rng.step().is_multiple_of(3) {
                // a gap between two beats (only right after an accepted beat: a presented beat is held)
            } else {
                n.write = true;
                n.writedata = Self::wdata(&w, k);
                n.byteenable = w.be.mask();
                if k == 0 {
                    n.address = w.addr;
                    n.burstcount = w.len;
                    n.bbt = self.fresh;
                    n.read = w.both_rw;
                } else {
                    let (ja, jb) = junk(&w, k);
                    n.address = ja;
                    n.burstcount = jb;
                    n.bbt = w.bbt_long && k == 1;
                }
            }
        } else if let Some(r) = self.rds.get(self.r_idx) {
            n.read = true;
            n.address = r.addr;
            n.burstcount = r.len;
            n.bbt = self.fresh;
        }
        if n.read || n.write {
            self.fresh = false;
        }
        self.avl = n;
    }
}

pub struct Harness {
    pub front: AvlFront,
    pub mon: Monitor,
    pub m: Master,
    pub last: AvlOut,
    pub n: u64,
    pub period_ps: u64,
}

impl Harness {
    pub fn new(cfg: AvlCfg, script: Vec<AOp>, seed: u64, stall: bool) -> Harness {
        Harness { front: AvlFront::new(cfg), mon: Monitor::new(cfg), m: Master::new(script, seed, stall), last: AvlOut::default(), n: 0, period_ps: 4000 }
    }

    /// One user clock: the monitor samples the pins, the front end takes the inputs, the master reacts to the outputs of this clock.
    pub fn cycle(&mut self, be: &mut dyn Backend) {
        let i = self.m.avl;
        self.mon.step(&Snap { t_ps: self.n * self.period_ps, i, o: self.last });
        let o = self.front.cycle(&i, be);
        self.m.advance(&self.last);
        self.last = o;
        self.n += 1;
    }

    pub fn finished(&self) -> bool {
        self.m.done() && self.front.idle()
    }
}

pub struct Run {
    pub h: Harness,
    pub done: bool,
}

pub fn run_mem(cfg: AvlCfg, script: Vec<AOp>, seed: u64, stall: bool, cal_at: u64, max: u64) -> Run {
    run_mem_h(Harness::new(cfg, script, seed, stall), cal_at, max)
}

/// `run_mem` on a prepared harness (a master fault set up, monitor `allow` filled).
pub fn run_mem_h(mut h: Harness, cal_at: u64, max: u64) -> Run {
    let mut be = MemBack::new(cal_at, 5);
    while h.n < max && !(h.finished() && h.n > cal_at) {
        h.cycle(&mut be);
        be.tick();
    }
    for _ in 0..8 {
        h.cycle(&mut be);
        be.tick();
    }
    let t = h.n * h.period_ps;
    h.mon.finish(t);
    let done = h.finished();
    Run { h, done }
}

/// The front end on the DDR4 controller on the DFI-level memory.
pub fn run_ddr4(cfg: AvlCfg, script: Vec<AOp>, seed: u64, stall: bool, max: u64) -> Run {
    let mc = mig_cfg();
    let dfi = mc.dfi;
    let mut be = Ddr4Back::new(Controller::new(mc));
    let mut h = Harness::new(cfg, script, seed, stall);
    let mut prev = PhyCycle::default();
    let mut fb = FastBench::new(dfi, Uninit::Zero);
    let mut f = |_n: u64, rsp: &PhyCycle| {
        h.cycle(&mut be);
        let ctl = be.tick(&prev);
        prev = *rsp;
        ctl
    };
    fb.run_with(max, &dfi, &mut f);
    let t = h.n * h.period_ps;
    h.mon.finish(t);
    let done = h.finished();
    Run { h, done }
}

/// A legal random script: first the region (`words` words from `base`) is written whole, then random bursts (writes with every byteenable shape, reads of up to 127 words,
/// pauses), then the region is read back. Without data masking every address is even and every write beat has all lanes enabled.
pub fn script(dm: bool, seed: u64, ops: usize, base: u32, words: u32) -> Vec<AOp> {
    let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut v = vec![];
    let mut s = seed as u32 * 1000 + 1;
    let mut a = 0;
    while a < words {
        let n = (words - a).min(16);
        v.push(AOp::Wr(AWr::new(base + a, n as u8, s)));
        s += 1;
        a += n;
    }
    let pick = |r: &mut Rng, n: u64| r.step() % n;
    let place = |r: &mut Rng, len: u32| {
        let mut st = base + pick(r, (words - len) as u64) as u32;
        if !dm {
            st &= !1;
        }
        st
    };
    for _ in 0..ops {
        match pick(&mut r, 12) {
            0..=4 => {
                let len = 1 + pick(&mut r, 16) as u32;
                let mut w = AWr::new(place(&mut r, len), len as u8, s);
                s += 1;
                if dm {
                    w.be = [Be::Full, Be::Hole, Be::Half, Be::Mid, Be::Zero][pick(&mut r, 5) as usize];
                }
                v.push(AOp::Wr(w));
            }
            5..=9 => {
                let n = 1 + pick(&mut r, 3) as usize;
                let mut rs = vec![];
                for _ in 0..n {
                    let len = match pick(&mut r, 10) {
                        0 => 127,
                        1 => 64,
                        _ => 1 + pick(&mut r, 16) as u32,
                    };
                    rs.push(ARd { addr: place(&mut r, len), len: len as u8 });
                }
                v.push(AOp::Rd(rs));
            }
            _ => v.push(AOp::Idle(pick(&mut r, 6) as u32)),
        }
    }
    let mut a = 0;
    while a < words {
        let n = (words - a).min(16);
        v.push(AOp::Rd(vec![ARd { addr: base + a, len: n as u8 }]));
        a += n;
    }
    v
}

/// The directed ops of a master fault, for `base` (a region the script wrote whole): appended to a clean script. `HoldDrop` is a flag of the master (`drop_first`).
pub fn mfault_ops(mf: AvlMFault, base: u32) -> Vec<AOp> {
    let mut w = AWr::new(base + 8, 4, 91);
    match mf {
        AvlMFault::None | AvlMFault::HoldDrop => return vec![],
        AvlMFault::BcntZero => return vec![AOp::Rd(vec![ARd { addr: base, len: 0 }])],
        AvlMFault::BothRw => w.both_rw = true,
        AvlMFault::ReadInWrite => w.mid_read = Some(base + 40),
        AvlMFault::OddAddr => w.addr = base + 9,
        AvlMFault::PartialNoDm => w.be = Be::Half,
        AvlMFault::BeGap => w.be = Be::Gap,
        AvlMFault::BbtLong => w.bbt_long = true,
    }
    vec![AOp::Wr(w)]
}
