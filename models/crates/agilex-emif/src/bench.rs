// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A scripted AXI4 master and the closed loops (flat memory, DDR4 on the DFI-level memory, DDR5 on `Ddr5Phy`) with the port monitor on the pins. Used by the tests.

use crate::back::{Backend, Ddr4Back, Ddr5Back, Lpddr4Back, Lpddr5Back, MemBack};
use crate::chk::{Monitor, Snap};
use crate::front::Front;
use crate::{AxiIn, AxiOut, BEAT, Cfg, Family};
use ddr4::{Density, Uninit, Width};
use ddr4_dfi::tb::FastBench;
use ddr4_dfi::{DfiCfg, DramParams, PhyCycle};
use ddr4_mig::{Controller, MigCfg};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strb {
    /// All lanes of the transfer.
    Full,
    /// All lanes of the transfer except the lowest one (a partial write).
    Hole,
    /// The lower half of the beat only.
    Half,
}

#[derive(Clone, Copy, Debug)]
pub struct WrSpec {
    pub id: u32,
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub lock: u8,
    pub qos: u8,
    pub user: u16,
    pub strb: Strb,
    pub seed: u32,
    /// W beats start this many cycles after the AW (negative: AW after the data).
    pub w_skew: i32,
    /// wlast driven one beat early (a master fault).
    pub wlast_early: bool,
}

impl WrSpec {
    pub fn new(id: u32, addr: u64, len: u8, seed: u32) -> WrSpec {
        WrSpec { id, addr, len, size: 5, burst: 1, lock: 0, qos: 0, user: 0, strb: Strb::Full, seed, w_skew: 0, wlast_early: false }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RdSpec {
    pub id: u32,
    pub addr: u64,
    pub len: u8,
    pub size: u8,
    pub burst: u8,
    pub lock: u8,
    pub qos: u8,
    pub user: u16,
}

impl RdSpec {
    pub fn new(id: u32, addr: u64, len: u8) -> RdSpec {
        RdSpec { id, addr, len, size: 5, burst: 1, lock: 0, qos: 0, user: 0 }
    }
}

#[derive(Clone, Debug)]
pub enum Op {
    Wr(WrSpec),
    /// Read bursts: all addresses are issued back to back, then every response is collected.
    Rd(Vec<RdSpec>),
    Idle(u32),
}

pub fn pat(seed: u32, beat: usize, i: usize) -> u8 {
    let mut x = (seed as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ ((beat as u64) << 20) ^ (i as u64).wrapping_mul(0x2545_f491_4f6c_dd1d);
    x ^= x >> 29;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (x >> 32) as u8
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

pub struct Master {
    script: Vec<Op>,
    pc: usize,
    pub axi: AxiIn,
    wr: Option<WrSpec>,
    aw_done: bool,
    w_k: usize,
    w_t: i32,
    b_done: bool,
    rds: Vec<RdSpec>,
    ar_k: usize,
    r_left: usize,
    idle: u32,
    rng: Rng,
    /// Stall the response channels at random.
    pub stall: bool,
    /// A master fault: drop awvalid one cycle after raising it while not ready (only the first AW of the script).
    pub drop_aw: bool,
    pub got: Vec<Vec<[u8; BEAT]>>,
    cur: Vec<[u8; BEAT]>,
    exp_lens: Vec<usize>,
    pub resps: Vec<(u32, u8)>,
}

impl Master {
    pub fn new(script: Vec<Op>, seed: u64, stall: bool) -> Master {
        Master { script, pc: 0, axi: AxiIn::default(), wr: None, aw_done: false, w_k: 0, w_t: 0, b_done: false, rds: vec![], ar_k: 0, r_left: 0, idle: 0, rng: Rng(seed | 1), stall, drop_aw: false, got: vec![], cur: vec![], exp_lens: vec![], resps: vec![] }
    }

    pub fn done(&self) -> bool {
        self.pc >= self.script.len() && self.wr.is_none() && self.r_left == 0 && self.rds.is_empty() && self.idle == 0
    }

    fn wbeat(&self, w: &WrSpec, k: usize) -> ([u8; BEAT], u32) {
        let mut d = [0u8; BEAT];
        for (l, b) in d.iter_mut().enumerate() {
            *b = pat(w.seed, k, l);
        }
        let a = crate::beat_addrs(w.addr, w.len, w.size, w.burst)[k];
        let (lo, hi) = crate::lanes(a, w.size, k);
        let win = if hi - lo >= 32 { u32::MAX } else { ((1u32 << (hi - lo)) - 1) << lo };
        let s = match w.strb {
            Strb::Full => win,
            Strb::Hole => win & !(1u32 << lo),
            Strb::Half => win & 0xffff,
        };
        (d, s)
    }

    /// The handshakes of the cycle that ended (`self.axi` against the outputs `o` seen in it), then the inputs of the next cycle.
    pub fn advance(&mut self, o: &AxiOut) {
        let a = self.axi;
        if a.awvalid && o.awready {
            self.aw_done = true;
        }
        if a.wvalid && o.wready {
            self.w_k += 1;
        }
        if o.bvalid && a.bready {
            self.b_done = true;
            self.resps.push((o.bid, o.bresp));
        }
        if a.arvalid && o.arready {
            self.ar_k += 1;
        }
        if o.rvalid && a.rready {
            self.cur.push(o.rdata);
            // the end of a burst is counted from arlen (the master does not trust rlast: a shell fault may move it)
            if self.cur.len() == self.exp_lens[self.got.len()] {
                self.got.push(std::mem::take(&mut self.cur));
                self.resps.push((o.rid, o.rresp));
                self.r_left -= 1;
            }
        }
        let mut n = AxiIn::default();
        // the write in progress
        if let Some(w) = self.wr {
            let beats = w.len as usize + 1;
            if self.aw_done && self.w_k >= beats && self.b_done {
                self.wr = None;
            } else {
                self.w_t += 1;
                let aw_at = if w.w_skew < 0 { -w.w_skew } else { 0 };
                let w_at = w.w_skew.max(0);
                n.awvalid = !self.aw_done && self.w_t > aw_at;
                if self.drop_aw && a.awvalid && !o.awready {
                    // a master fault: the request is withdrawn before it was accepted
                    n.awvalid = false;
                    self.drop_aw = false;
                }
                n.awid = w.id;
                n.awaddr = w.addr;
                n.awlen = w.len;
                n.awsize = w.size;
                n.awburst = w.burst;
                n.awlock = w.lock;
                n.awqos = w.qos;
                n.awuser = w.user;
                if self.w_k < beats && self.w_t > w_at {
                    let (d, s) = self.wbeat(&w, self.w_k);
                    n.wvalid = true;
                    n.wdata = d;
                    n.wstrb = s;
                    n.wlast = if w.wlast_early { self.w_k + 2 == beats } else { self.w_k + 1 == beats };
                }
                n.bready = if self.stall { self.rng.step().is_multiple_of(3) } else { true };
            }
        }
        if self.wr.is_none() && self.r_left == 0 && self.rds.is_empty() && self.idle == 0 {
            // the next op
            if self.pc < self.script.len() {
                let op = self.script[self.pc].clone();
                self.pc += 1;
                match op {
                    Op::Wr(w) => {
                        self.wr = Some(w);
                        self.aw_done = false;
                        self.w_k = 0;
                        self.w_t = 0;
                        self.b_done = false;
                    }
                    Op::Rd(v) => {
                        self.r_left = v.len();
                        self.exp_lens.extend(v.iter().map(|r| r.len as usize + 1));
                        self.rds = v;
                        self.ar_k = 0;
                    }
                    Op::Idle(c) => self.idle = c,
                }
            }
        }
        if self.idle > 0 {
            self.idle -= 1;
        }
        if !self.rds.is_empty() {
            if self.ar_k >= self.rds.len() {
                self.rds.clear();
            } else {
                let r = self.rds[self.ar_k];
                n.arvalid = true;
                n.arid = r.id;
                n.araddr = r.addr;
                n.arlen = r.len;
                n.arsize = r.size;
                n.arburst = r.burst;
                n.arlock = r.lock;
                n.arqos = r.qos;
                n.aruser = r.user;
            }
        }
        if self.r_left > 0 || !self.rds.is_empty() {
            n.rready = if self.stall { self.rng.step().is_multiple_of(4) } else { true };
        }
        self.axi = n;
    }
}

pub struct Harness {
    pub front: Front,
    pub mon: Monitor,
    pub m: Master,
    pub last: AxiOut,
    pub n: u64,
    pub period_ps: u64,
}

impl Harness {
    pub fn new(cfg: Cfg, script: Vec<Op>, seed: u64, stall: bool) -> Harness {
        Harness { front: Front::new(cfg), mon: Monitor::new(cfg), m: Master::new(script, seed, stall), last: AxiOut::default(), n: 0, period_ps: 4000 }
    }

    /// One user clock: the monitor samples the pins, the front end takes the inputs, the master reacts to the outputs of this clock.
    pub fn cycle(&mut self, be: &mut dyn Backend) {
        let i = self.m.axi;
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

pub fn run_mem(cfg: Cfg, script: Vec<Op>, seed: u64, stall: bool, cal_at: u64, max: u64) -> Run {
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

pub fn mig_cfg() -> MigCfg {
    let p = DramParams::new(Width::X8, Density::Gb4, "DDR4-2666U", 750, true).unwrap();
    let dfi = DfiCfg::new(4, 8, p.wl(), p.rl());
    MigCfg { p, dfi, ecc: false, reset_clks: 2700, cke_clks: 2700, neg: 0, zq_every: 3 }
}

/// The DDR4 controller on the DFI-level memory.
pub fn run_ddr4(cfg: Cfg, script: Vec<Op>, seed: u64, stall: bool, max: u64) -> Run {
    let mc = mig_cfg();
    let dfi = mc.dfi;
    let mut be = Ddr4Back::new(Controller::new(mc));
    let mut h = Harness::new(cfg, script, seed, stall);
    let mut prev = PhyCycle::default();
    let mut fb = FastBench::new(dfi, Uninit::Zero);
    let mut quiet = 0u32;
    let mut f = |_n: u64, rsp: &PhyCycle| {
        h.cycle(&mut be);
        let ctl = be.tick(&prev);
        prev = *rsp;
        if h.finished() { quiet += 1 } else { quiet = 0 }
        ctl
    };
    fb.run_with(max, &dfi, &mut f);
    let _ = quiet;
    let t = h.n * h.period_ps;
    h.mon.finish(t);
    let done = h.finished();
    Run { h, done }
}

/// The DDR5 controller on the DDR5 PHY / device model.
pub fn run_ddr5(cfg: Cfg, script: Vec<Op>, seed: u64, stall: bool, max: u64) -> (Run, Vec<String>) {
    use dfi_phy::DfiOut;
    use dfi_phy::ddr5::Ddr5Phy;
    let dcfg = ddr5::Config::new(ddr5::Width::X16, 16, 4800, 'B').unwrap();
    let mut phy = Ddr5Phy::new(dcfg);
    let link = phy.link();
    let mc = ddr5_mc::Ddr5Mc::new(ddr5_mc::McConfig::new(dcfg), &link);
    let mut be = Ddr5Back::new(mc);
    let mut h = Harness::new(cfg, script, seed, stall);
    let mut last = DfiOut::default();
    let mut idle = 0u32;
    for _ in 0..max {
        h.cycle(&mut be);
        let d = be.tick(&last);
        last = phy.step(&d);
        if h.finished() { idle += 1 } else { idle = 0 }
        if idle > 400 {
            break;
        }
    }
    let t = h.n * h.period_ps;
    h.mon.finish(t);
    let done = h.finished();
    let dev: Vec<String> = phy.device_violations().iter().map(|v| v.rule.name().to_string()).collect();
    (Run { h, done }, dev)
}

/// The LPDDR5 controller (`lpddr5-mc`, bank group architecture, 6400 Mbps, DFI 1:1 / 1:4) on the LPDDR5 PHY / device model, on a prepared harness (master
/// faults set up, monitor `allow` filled). Returns the run and the device checker's violations.
pub fn run_lpddr5_h(mut h: Harness, max: u64) -> (Run, Vec<String>) {
    use dfi_phy::DfiOut;
    use dfi_phy::lpddr5::Lpddr5Phy;
    let mut phy = Lpddr5Phy::new(1, 4);
    let link = phy.link();
    let lcfg = lpddr5::Config::new(lpddr5::Kind::L5, lpddr5::Width::X16, 16, 1250, 6400).unwrap();
    let mc = lpddr5_mc::Lpddr5Mc::new(lpddr5_mc::McConfig::new(lcfg, phy.org()), &link);
    let mut be = Lpddr5Back::new(mc);
    let mut last = DfiOut::default();
    let mut idle = 0u32;
    for _ in 0..max {
        h.cycle(&mut be);
        let d = be.tick(&last);
        last = phy.step(&d);
        if h.finished() { idle += 1 } else { idle = 0 }
        if idle > 400 {
            break;
        }
    }
    let t = h.n * h.period_ps;
    h.mon.finish(t);
    let done = h.finished();
    let dev: Vec<String> = phy.device_violations().iter().map(|v| v.rule.name().to_string()).collect();
    (Run { h, done }, dev)
}

/// The LPDDR4 controller (`lpddr4-mc`, x16, LPDDR4-3200 8 Gb, 625 ps) on the DFI LPDDR4 PHY (1:1) and its device model, on a prepared harness. The device model's
/// power-up delays are shortened for simulation (`t_init1` / `t_init3`, defined by the integrator, as in the device crate's own tests). Returns the run and the device
/// checker's violations plus the DFI checker's (as `DFI:<rule>`).
pub fn run_lpddr4_h(mut h: Harness, max: u64) -> (Run, Vec<String>) {
    let mut dcfg = lpddr4::Config::new(3200, 8, 1, 625).unwrap();
    dcfg.opts = lpddr4::Options { t_init1_ps: 50_000, t_init3_ps: 100_000, ..lpddr4::Options::default() };
    let mut be = Lpddr4Back::new(lpddr4_mc::Link::with_ratio(lpddr4_mc::McConfig::new(dcfg), 1));
    let mut idle = 0u32;
    for _ in 0..max {
        h.cycle(&mut be);
        be.tick();
        if h.finished() { idle += 1 } else { idle = 0 }
        if idle > 400 {
            break;
        }
    }
    let t = h.n * h.period_ps;
    h.mon.finish(t);
    let done = h.finished();
    let mut dev: Vec<String> = be.link.violations().iter().map(|v| v.rule.name().to_string()).collect();
    dev.extend(be.link.dfi_rules().iter().map(|r| format!("DFI:{r}")));
    (Run { h, done }, dev)
}

/// The LPDDR4 controller on the LPDDR4 device model.
pub fn run_lpddr4(cfg: Cfg, script: Vec<Op>, seed: u64, stall: bool, max: u64) -> (Run, Vec<String>) {
    run_lpddr4_h(Harness::new(cfg, script, seed, stall), max)
}

/// The LPDDR5 controller on the LPDDR5 PHY / device model.
pub fn run_lpddr5(cfg: Cfg, script: Vec<Op>, seed: u64, stall: bool, max: u64) -> (Run, Vec<String>) {
    run_lpddr5_h(Harness::new(cfg, script, seed, stall), max)
}

/// Family helper for tests.
pub fn cfg(f: Family) -> Cfg {
    Cfg::new(f)
}
