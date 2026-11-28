// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The AXI4 slave front end + controller: a random AXI master (FIXED / INCR / WRAP, 8..64 byte beats, partial strobes) with a
//! byte-accurate scoreboard, on the fast path and on the composed path (device checker: 0 violations).

#![allow(clippy::needless_range_loop, clippy::precedence)]
mod common;
use common::*;
use ddr4::Uninit;
use ddr4_dfi::tb::{FastBench, PinBench, RunLog};
use ddr4_dfi::traffic::Rng;
use ddr4_dfi::{CtlCycle, PhyCycle};
use ddr4_mig::app::{AppIn, WORD};
use ddr4_mig::axi::{AxiAdapter, AxiIn, AxiOut, beat_addrs};
use ddr4_mig::{Controller, MigCfg};
use std::collections::HashMap;

struct Master {
    rng: Rng,
    ops_left: u32,
    model: HashMap<u64, u8>,
    state: u8, // 0 idle, 1 write (aw), 2 write (w), 3 write (b), 4 read (ar), 5 read (r)
    id: u32,
    addrs: Vec<u64>,
    size: u8,
    burst: u8,
    len: u8,
    base: u64,
    beat: usize,
    exp: Vec<([u8; WORD], u64)>,
    last_axi: AxiIn,
    pub errors: u64,
    pub first: Option<String>,
    pub bursts: u64,
    pub beats: u64,
}

fn lanes(addr: u64, size: u8) -> (usize, usize) {
    let sz = 1usize << size;
    let lo = (addr as usize % WORD) / sz * sz;
    let start = (addr as usize % WORD).max(lo);
    (start, lo + sz)
}

impl Master {
    fn new(seed: u64, ops: u32) -> Master {
        Master {
            rng: Rng(seed | 1),
            ops_left: ops,
            model: HashMap::new(),
            state: 0,
            id: 0,
            addrs: vec![],
            size: 6,
            burst: 1,
            len: 0,
            base: 0,
            beat: 0,
            exp: vec![],
            last_axi: AxiIn::default(),
            errors: 0,
            first: None,
            bursts: 0,
            beats: 0,
        }
    }

    fn done(&self) -> bool {
        self.ops_left == 0 && self.state == 0
    }

    fn fail(&mut self, m: String) {
        self.errors += 1;
        self.first.get_or_insert(m);
    }

    fn pick(&mut self) {
        self.size = 3 + self.rng.below(4) as u8;
        self.burst = [0u8, 1, 1, 2][self.rng.below(4) as usize];
        self.len = if self.burst == 2 { [1u8, 3, 7][self.rng.below(3) as usize] } else { self.rng.below(8) as u8 };
        let sz = 1u64 << self.size;
        let region = self.rng.below(8) * 0x2_0000 + self.rng.below(0x800) * 64;
        let off = if self.burst == 1 { self.rng.below(64) } else { self.rng.below(64 / sz) * sz };
        // keep an INCR burst inside its 4 KB page
        let mut a = region + off;
        let span = sz * (self.len as u64 + 1);
        if self.burst == 1 && (a & 0xfff) + span > 0x1000 {
            a &= !0xfff;
        }
        if self.burst != 1 {
            a = a / sz * sz;
        }
        self.base = a;
        self.addrs = beat_addrs(a, self.len, self.size, self.burst);
        self.id = self.rng.below(16) as u32;
        self.beat = 0;
    }

    /// One master clock: `out` = what the slave drove before this edge.
    fn step(&mut self, out: &AxiOut) -> AxiIn {
        let prev = self.last_axi;
        let mut a = AxiIn::default();
        // handshakes of the previous cycle (prev values against the slave's outputs that were visible with them)
        match self.state {
            1 if prev.awvalid && out.awready => self.state = 2,
            2 if prev.wvalid && out.wready => {
                let word = self.addrs[self.beat] & !63;
                for i in 0..WORD {
                    if (prev.wstrb >> i) & 1 == 1 {
                        self.model.insert(word + i as u64, prev.wdata[i]);
                    }
                }
                self.beat += 1;
                if self.beat == self.addrs.len() {
                    self.state = 3;
                }
            }
            3 if out.bvalid => {
                if out.bid != self.id {
                    self.fail(format!("bid {} want {}", out.bid, self.id));
                }
                self.state = 0;
            }
            4 if prev.arvalid && out.arready => {
                self.state = 5;
                self.beat = 0;
            }
            5 if prev.rready && out.rvalid => {
                let (data, mask) = self.exp[self.beat];
                for i in 0..WORD {
                    if (mask >> i) & 1 == 1 && out.rdata[i] != data[i] {
                        let m = format!("read beat {} byte {i}: got {:#04x} want {:#04x}", self.beat, out.rdata[i], data[i]);
                        self.fail(m);
                        break;
                    }
                }
                if out.rid != self.id {
                    self.fail(format!("rid {} want {}", out.rid, self.id));
                }
                if out.rlast != (self.beat + 1 == self.addrs.len()) {
                    self.fail("rlast wrong".into());
                }
                self.beat += 1;
                self.beats += 1;
                if self.beat == self.addrs.len() {
                    self.state = 0;
                }
            }
            _ => {}
        }
        if self.state == 0 && self.ops_left > 0 {
            self.ops_left -= 1;
            self.bursts += 1;
            self.pick();
            if self.rng.below(2) == 0 {
                self.state = 1;
            } else {
                self.state = 4;
                // expected data: the model's bytes of the beat's lanes
                self.exp = self
                    .addrs
                    .iter()
                    .map(|&ad| {
                        let word = ad & !63;
                        let (lo, hi) = lanes(ad, self.size);
                        let mut d = [0u8; WORD];
                        let mut m = 0u64;
                        for i in lo..hi {
                            d[i] = *self.model.get(&(word + i as u64)).unwrap_or(&0);
                            m |= 1 << i;
                        }
                        (d, m)
                    })
                    .collect();
            }
        }
        match self.state {
            1 => {
                a.awvalid = true;
                a.awid = self.id;
                a.awaddr = self.base;
                a.awlen = self.len;
                a.awsize = self.size;
                a.awburst = self.burst;
            }
            2 => {
                // data beat: random bytes, random strobe inside the beat's lanes (at least one byte)
                let ad = self.addrs[self.beat];
                let (lo, hi) = lanes(ad, self.size);
                a.wvalid = true;
                a.wlast = self.beat + 1 == self.addrs.len();
                // keep the same beat data while waiting for wready: derive from the beat index and a per-burst key
                let mut r = Rng((self.base ^ (self.beat as u64 * 0x9e37) ^ self.bursts * 0x1357) | 1);
                for i in lo..hi {
                    a.wdata[i] = r.next() as u8;
                    if r.below(4) != 0 {
                        a.wstrb |= 1 << i;
                    }
                }
                if a.wstrb == 0 {
                    a.wstrb = 1 << lo;
                }
            }
            3 => a.bready = true,
            4 => {
                a.arvalid = true;
                a.arid = self.id;
                a.araddr = self.base;
                a.arlen = self.len;
                a.arsize = self.size;
                a.arburst = self.burst;
            }
            5 => a.rready = self.rng.below(4) != 0,
            _ => {}
        }
        self.last_axi = a;
        a
    }
}

struct Res {
    log: RunLog,
    m: Master,
    done: Option<u64>,
}

fn run_axi(composed_path: bool, ecc: bool, ops: u32, seed: u64, cycles: u64) -> Res {
    let (cfg, _map) = setup(&Opts { ecc, ..Opts::new(0, 0, 0) });
    let cfg: MigCfg = cfg;
    let mut mc = Controller::new(cfg.clone());
    let mut ad = AxiAdapter::new(ecc);
    let mut m = Master::new(seed, ops);
    let mut prev_rsp = PhyCycle::default();
    let mut app_prev = AppIn::default();
    let mut axi_prev = AxiIn::default();
    let mut ad_out = AxiOut::default();
    let mut done = None;
    let mut ctl_fn = |n: u64, rsp: &PhyCycle| -> CtlCycle {
        if done.is_none() && m.done() {
            done = Some(n);
        }
        let before = *mc.out();
        let axi = m.step(&ad_out);
        let (o, app) = ad.step(&axi_prev, &before);
        ad_out = o;
        axi_prev = axi;
        let (_, ctl) = mc.cycle(&app_prev, &prev_rsp);
        app_prev = app;
        prev_rsp = *rsp;
        ctl
    };
    let log = if composed_path {
        let mut pb = PinBench::new(cfg.dfi, &cfg.p, 2_000_000, 2_000_000);
        pb.run_with(cycles, &mut ctl_fn);
        pb.log
    } else {
        let mut fb = FastBench::new(cfg.dfi, Uninit::Zero);
        fb.run_with(cycles, &cfg.dfi, &mut ctl_fn);
        fb.log
    };
    Res { log, m, done }
}

#[test]
fn axi_fast_path() {
    let r = run_axi(false, false, 400, 3, 400_000);
    eprintln!("axi fast: bursts {} read beats {} errors {} first {:?} done {:?}", r.m.bursts, r.m.beats, r.m.errors, r.m.first, r.done);
    assert!(r.done.is_some(), "master did not finish");
    assert_eq!(r.m.errors, 0, "{:?}", r.m.first);
    assert!(r.log.dfi_violations.is_empty());
    assert!(r.m.beats > 200);
}

#[test]
fn axi_composed_path() {
    let r = run_axi(true, false, 150, 8, 300_000);
    eprintln!("axi composed: bursts {} read beats {} errors {} first {:?} done {:?}", r.m.bursts, r.m.beats, r.m.errors, r.m.first, r.done);
    assert!(r.done.is_some(), "master did not finish");
    assert_eq!(r.m.errors, 0, "{:?}", r.m.first);
    assert!(r.log.dfi_violations.is_empty());
    assert!(r.log.device_violations.is_empty());
}

/// x72 channel: partial write strobes must not overwrite the unstrobed bytes (wr_bytes: read-modify-write).
#[test]
fn axi_ecc_partial_strobes_fast_and_composed() {
    for composed in [false, true] {
        let r = run_axi(composed, true, if composed { 120 } else { 300 }, 12, 400_000);
        eprintln!("axi ecc composed={composed}: bursts {} read beats {} errors {} first {:?} done {:?}", r.m.bursts, r.m.beats, r.m.errors, r.m.first, r.done);
        assert!(r.done.is_some(), "master did not finish");
        assert_eq!(r.m.errors, 0, "{:?}", r.m.first);
        assert!(r.log.dfi_violations.is_empty());
        assert!(r.log.device_violations.is_empty());
    }
}

/// D4 on the AXI4 slave: unknown write-data bits are carried to the native interface; an unknown control input is flagged for
/// `MIG-X-2` and the adapter must not see the channel as valid.
#[test]
fn axi_unknown_data_is_carried_and_control_x_is_flagged() {
    let mut ad = AxiAdapter::new(false);
    let nat = ddr4_mig::app::AppOut { calib_complete: true, rdy: true, wdf_rdy: true, ..ddr4_mig::app::AppOut::default() };
    let mut dx = [0u8; WORD];
    dx[3] = 0x0f;
    let aw = AxiIn { awvalid: true, awlen: 0, awsize: 6, awburst: 1, ..AxiIn::default() };
    let mut seen = None;
    let mut flagged = 0;
    for i in 0..40 {
        // the adapter samples a handshake against the ready it drove the cycle before: one valid cycle at i == 1 (ready at i == 0)
        let a = if i == 1 { AxiIn { awvalid: true, wvalid: true, wdata_x: dx, ..AxiIn { awlen: 0, awsize: 6, awburst: 1, wlast: true, wstrb: u64::MAX, ..aw } } } else { AxiIn::default() };
        let (_, app) = ad.step(&a, &nat);
        if app.wdf_wren {
            seen = Some(app.wdf_x);
        }
        flagged += app.x_axi as u32;
    }
    assert_eq!(seen.expect("write data reached the native interface")[3], 0x0f, "X bits of s_axi_wdata are carried");
    assert_eq!(flagged, 0, "no control X, no MIG-X-2");
    let (_, app) = ad.step(&AxiIn { x_ctrl: true, ..AxiIn::default() }, &nat);
    assert!(app.x_axi, "x_ctrl is flagged to the checker");
    let mut chk = ddr4_mig::app::AppChecker::new(false);
    let r = chk.check(&app, &nat);
    assert_eq!(r.iter().map(|v| v.rule).collect::<Vec<_>>(), vec!["MIG-X-2"]);
}
