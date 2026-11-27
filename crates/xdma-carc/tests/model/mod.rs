// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Rust model of the user logic around the xdma subsystem (the Rust twin of rtl/xdma_ref): an AXI4 slave memory with
//! jittered ready/valid, an AXI4-Lite slave with scratch / interrupt / id registers, and an AXI4-Stream loopback.

#![allow(dead_code)]

use std::collections::VecDeque;
use xdma_carc::cfg::XdmaCfg;
use xdma_carc::dev::Xdma;
use xdma_carc::io::*;
use pcie4_carc::cfg::{BarCfg, CoreCfg};
use pcie4_carc::core::{Core, Path};
use pcie4_axis::Width;

pub struct Rng(u64);

impl Rng {
    pub fn new(s: u64) -> Rng {
        Rng(s | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn chance(&mut self, num: u64, den: u64) -> bool {
        self.next() % den < num
    }
}

pub struct UserModel {
    pub beat: usize,
    pub mem: Vec<u8>,
    pub jitter: bool,
    pub rng: Rng,
    aw: VecDeque<Aw>,
    w_beats: Vec<(Vec<u8>, u64)>,
    cur_aw: Option<(Aw, usize)>,
    b: VecDeque<(u8, u8)>,
    ar: VecDeque<Ar>,
    r: VecDeque<(Vec<u8>, u8, bool, u8)>,
    pub lite_scratch: u32,
    pub irq_req: u32,
    lite_aw: Option<u32>,
    lite_w: Option<(u32, u8)>,
    lite_b: bool,
    lite_r: Option<u32>,
    pub lite_regs: [u32; 4],
    pub st: VecDeque<(Vec<u8>, bool)>,
    st_hold: Option<StBeat>,
    pub bresp_err: Option<u64>,
    pub stats_w: u64,
    pub stats_r: u64,
}

pub const MEM: usize = 1 << 20;

impl UserModel {
    pub fn new(beat: usize, jitter: bool, seed: u64) -> UserModel {
        UserModel {
            beat,
            mem: vec![0; MEM],
            jitter,
            rng: Rng::new(seed),
            aw: VecDeque::new(),
            w_beats: Vec::new(),
            cur_aw: None,
            b: VecDeque::new(),
            ar: VecDeque::new(),
            r: VecDeque::new(),
            lite_scratch: 0,
            irq_req: 0,
            lite_aw: None,
            lite_w: None,
            lite_b: false,
            lite_r: None,
            lite_regs: [0; 4],
            st: VecDeque::new(),
            st_hold: None,
            bresp_err: None,
            stats_w: 0,
            stats_r: 0,
        }
    }

    fn ok(&mut self) -> bool {
        !self.jitter || !self.rng.chance(1, 4)
    }

    /// One cycle: what the user drives now, given what the subsystem drives now (`o`, set at the previous edge).
    pub fn step(&mut self, o: &UserOut, sys_reset_n: bool) -> UserIn {
        let mut u = UserIn { sys_reset_n, ..Default::default() };
        // ---- AXI4 slave: AW, W
        let aw_ready = self.aw.len() < 4 && self.ok();
        let w_ready = self.cur_aw.is_some() && self.ok();
        u.mm.aw_ready = aw_ready;
        u.mm.w_ready = w_ready;
        if let (Some(a), true) = (&o.mm.aw, aw_ready) {
            assert!(a.burst == 1 && 1usize << a.size == self.beat, "AW size/burst {a:?}");
            let base = a.addr & !(self.beat as u64 - 1);
            let end = base + (u64::from(a.len) + 1) * self.beat as u64;
            assert!(base / 4096 == (end - 1) / 4096, "AW burst crosses 4 KB: {a:?}");
            self.aw.push_back(a.clone());
        }
        if self.cur_aw.is_none() {
            if let Some(a) = self.aw.pop_front() {
                self.cur_aw = Some((a, 0));
            }
        }
        if let (Some(w), true, Some((a, k))) = (&o.mm.w, w_ready, self.cur_aw.as_mut()) {
            let base = (a.addr & !(self.beat as u64 - 1)) + *k as u64 * self.beat as u64;
            for j in 0..self.beat {
                if w.strb >> j & 1 != 0 {
                    let at = (base as usize + j) % MEM;
                    self.mem[at] = w.data[j];
                    self.stats_w += 1;
                }
            }
            *k += 1;
            assert!(w.last == (*k == usize::from(a.len) + 1), "wlast wrong at beat {k} of {a:?}");
            if w.last {
                let resp = if self.bresp_err.is_some_and(|x| a.addr == x) { 2 } else { 0 };
                self.b.push_back((a.id, resp));
                self.cur_aw = None;
            }
        }
        // B
        if let Some(&(id, resp)) = self.b.front() {
            u.mm.b_valid = true;
            u.mm.b_id = id;
            u.mm.b_resp = resp;
            if o.mm.b_ready {
                self.b.pop_front();
            }
        }
        // ---- AXI4 slave: AR, R
        let ar_ready = self.ar.len() < 4 && self.ok();
        u.mm.ar_ready = ar_ready;
        if let (Some(a), true) = (&o.mm.ar, ar_ready) {
            assert!(a.burst == 1 && 1usize << a.size == self.beat, "AR size/burst {a:?}");
            self.ar.push_back(a.clone());
        }
        if self.r.is_empty() {
            if let Some(a) = self.ar.pop_front() {
                let base = a.addr & !(self.beat as u64 - 1);
                for k in 0..=usize::from(a.len) {
                    let at = base as usize + k * self.beat;
                    let data: Vec<u8> = (0..self.beat).map(|j| self.mem[(at + j) % MEM]).collect();
                    self.r.push_back((data, 0, k == usize::from(a.len), a.id));
                }
            }
        }
        let rv = !self.r.is_empty() && self.ok();
        if let (true, Some((d, resp, last, id))) = (rv, self.r.front()) {
            u.mm.r_valid = true;
            u.mm.r_data = d.clone();
            u.mm.r_resp = *resp;
            u.mm.r_last = *last;
            u.mm.r_id = *id;
            if o.mm.r_ready {
                self.stats_r += self.beat as u64;
                self.r.pop_front();
            }
        } else {
            u.mm.r_data = vec![0; self.beat];
        }
        // ---- AXI4-Lite slave: regs at 0 scratch, 4 irq control, 8 id, 12 counter of writes
        let l = &o.lite_m;
        u.lite_m.aw_ready = self.lite_aw.is_none() && !self.lite_b && self.ok();
        u.lite_m.w_ready = self.lite_w.is_none() && !self.lite_b && self.ok();
        if let (Some(a), true) = (l.aw, u.lite_m.aw_ready) {
            self.lite_aw = Some(a);
        }
        if let (Some(w), true) = (l.w, u.lite_m.w_ready) {
            self.lite_w = Some(w);
        }
        if let (Some(a), Some((d, s))) = (self.lite_aw, self.lite_w) {
            let reg = (a >> 2) & 3;
            let mut v = self.lite_regs[reg as usize];
            for b in 0..4 {
                if s >> b & 1 != 0 {
                    v = v & !(0xff << (8 * b)) | (d & (0xff << (8 * b)));
                }
            }
            self.lite_regs[reg as usize] = v;
            if reg == 1 {
                self.irq_req = v & 1;
            }
            self.lite_aw = None;
            self.lite_w = None;
            self.lite_b = true;
        }
        if self.lite_b {
            u.lite_m.b_valid = true;
            if l.b_ready {
                self.lite_b = false;
            }
        }
        u.lite_m.ar_ready = self.lite_r.is_none() && self.ok();
        if let (Some(a), true) = (l.ar, u.lite_m.ar_ready) {
            let reg = ((a >> 2) & 3) as usize;
            self.lite_r = Some(if reg == 2 { 0x5d0a_0001 } else { self.lite_regs[reg] });
        }
        if let Some(d) = self.lite_r {
            u.lite_m.r_valid = true;
            u.lite_m.r_data = d;
            if l.r_ready {
                self.lite_r = None;
            }
        }
        u.usr_irq_req = self.irq_req;
        // ---- AXI4-Stream loopback: H2C beats into a FIFO, C2H beats out of it
        for (k, b) in o.h2c.iter().enumerate() {
            let _ = k;
            let rdy = self.st.len() < 64 && self.ok();
            u.h2c_ready.push(rdy);
            if let (Some(b), true) = (b, rdy) {
                let n = b.keep.count_ones() as usize;
                assert!(b.keep == if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }, "H2C tkeep not contiguous: {:#x}", b.keep);
                self.st.push_back((b.data[..n].to_vec(), b.last));
            }
        }
        for (k, rdy) in o.c2h_ready.iter().enumerate() {
            let _ = k;
            if self.st_hold.is_none() && self.ok() {
                if let Some((d, last)) = self.st.pop_front() {
                    let n = d.len();
                    let mut data = d;
                    data.resize(self.beat, 0);
                    self.st_hold = Some(StBeat { data, keep: if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }, last });
                }
            }
            u.c2h.push(self.st_hold.clone());
            if *rdy && self.st_hold.is_some() {
                self.st_hold = None;
            }
        }
        u
    }
}

pub fn mk_cfg(bits: usize, st: bool, h2c: usize, c2h: usize, usr_irq: usize) -> XdmaCfg {
    let width = match bits {
        64 => Width::W64,
        128 => Width::W128,
        256 => Width::W256,
        _ => Width::W512,
    };
    let mut core = CoreCfg { width, link_width: 4, link_gen: 3, device_id: 0x9038, class_code: 0x070001, msi_enabled: true, ..Default::default() };
    core.bars[0] = BarCfg { size: 1 << 20, ..Default::default() };
    core.bars[1] = BarCfg { size: 1 << 16, ..Default::default() };
    let mut c = XdmaCfg { core, st, h2c, c2h, usr_irq, lite_bar: Some(0), dma_bar: 1, byp_bar: None };
    c.normalise();
    c
}

pub fn path_under_test() -> Path {
    match std::env::var("PCIE4_TEST_PATH").as_deref() {
        Ok("fast") => Path::Fast(pcie4_carc::fast::FastCfg::default()),
        _ => Path::Composed,
    }
}

pub struct Run {
    pub dev: Xdma,
    pub user: UserModel,
    pub lines: Vec<String>,
    pub done: Option<bool>,
}

pub fn run_program(cfg: XdmaCfg, program: &str, jitter: bool, max_cycles: u64) -> Run {
    xdma_carc::programs::register_all();
    let core = Core::new_path(cfg.core.clone(), program, path_under_test()).expect("core");
    let beat = cfg.beat_bytes();
    let mut dev = Xdma::new(cfg, core).expect("xdma");
    let mut user = UserModel::new(beat, jitter, 0x5eed);
    let mut o = UserOut::default();
    let mut lines = Vec::new();
    let mut done = None;
    for cyc in 0..max_cycles {
        let u = user.step(&o, cyc > 2);
        o = dev.tick(&u);
        for l in o.log.drain(..) {
            println!("{l}");
            lines.push(l);
        }
        if let Some(f) = &o.fatal {
            panic!("fatal at cycle {cyc}: {f}");
        }
        if let Some(p) = o.done {
            done = Some(p);
            break;
        }
    }
    Run { dev, user, lines, done }
}
