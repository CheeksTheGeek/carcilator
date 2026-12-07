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

pub mod bridge;

/// AXI Bridge reference memory: the last 4 KB of BAR 0's 128 KB answer DECERR, the 4 KB below them SLVERR (the PCIe -> AXI abnormal-condition tests, PG194 Table 56).
pub fn err_window(bridge: bool, addr: u64) -> u8 {
    match addr {
        0x1f000..=0x1ffff if bridge => 3,
        0x1e000..=0x1efff if bridge => 2,
        _ => 0,
    }
}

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

/// The descriptor injector of the reference user design (rtl/xdma_ref `xdma_user_dsc`), register map at the AXI4-Lite user BAR:
/// H2C channel i at 0x20 + 0x20 i, C2H channel i at 0xA0 + 0x20 i: +0 SRC_LO, +4 SRC_HI, +8 DST_LO, +C DST_HI, +0x10 LEN, +0x14 CTL,
/// +0x18 PUSH (any write queues the descriptor), +0x1C COUNT (descriptors presented on the bypass port, read-only).
#[derive(Default)]
pub struct Inj {
    regs: [u32; 6],
    q: VecDeque<BypDesc>,
    cur: Option<BypDesc>,
    pub count: u32,
}

impl Inj {
    fn write(&mut self, rel: u32, v: u32) {
        match rel {
            0..=0x14 => self.regs[(rel / 4) as usize] = v,
            0x18 => {
                let r = &self.regs;
                self.q.push_back(BypDesc { src: u64::from(r[0]) | u64::from(r[1]) << 32, dst: u64::from(r[2]) | u64::from(r[3]) << 32, len: r[4], ctl: r[5] as u16 });
            }
            _ => {}
        }
    }
    fn read(&self, rel: u32) -> u32 {
        match rel {
            0..=0x14 => self.regs[(rel / 4) as usize],
            0x1c => self.count,
            _ => 0,
        }
    }
    /// One cycle: the load registered last cycle goes out now; a new one is decided from the ready seen now.
    fn step(&mut self, ready: bool) -> Option<BypDesc> {
        let out = self.cur.take();
        if out.is_some() {
            self.count += 1;
        }
        if ready {
            self.cur = self.q.pop_front();
        }
        out
    }
}

pub struct UserModel {
    /// AXI Bridge mode: the BAR-side memory is on the bridge's `m_axib_*` master (`UserOut::bypass`) and `br` is the user's AXI master.
    pub bridge: bool,
    pub br: bridge::BrUser,
    /// cfg_mgmt driver (the Rust twin of `xdma_user_mgmt`): ADDR, WDATA, CTL, RDATA registers at lite 0x10..0x1F.
    mg: [u32; 4],
    mg_busy: bool,
    mg_fin: bool,
    taps: Vec<(u64, u32)>,
    pub inj_h2c: [Inj; 4],
    pub inj_c2h: [Inj; 4],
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
    /// One loopback FIFO per channel pair: H2C channel k's stream comes back on C2H channel k.
    pub st: Vec<VecDeque<(Vec<u8>, bool)>>,
    st_hold: Vec<Option<StBeat>>,
    pub bresp_err: Option<u64>,
    pub stats_w: u64,
    pub stats_r: u64,
}

pub const MEM: usize = 1 << 20;

impl UserModel {
    pub fn new(beat: usize, jitter: bool, seed: u64) -> UserModel {
        UserModel {
            bridge: false,
            br: Default::default(),
            mg: [0; 4],
            mg_busy: false,
            mg_fin: false,
            taps: Vec::new(),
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
            inj_h2c: Default::default(),
            inj_c2h: Default::default(),
            st: vec![VecDeque::new(); 4],
            st_hold: vec![None; 4],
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
        let mo = if self.bridge { &o.bypass } else { &o.mm };
        let mut um = MmIn::default();
        // ---- AXI4 slave: AW, W
        let aw_ready = self.aw.len() < 4 && self.ok();
        let w_ready = self.cur_aw.is_some() && self.ok();
        um.aw_ready = aw_ready;
        um.w_ready = w_ready;
        if let (Some(a), true) = (&mo.aw, aw_ready) {
            assert!(a.burst == 1 && (1usize << a.size == self.beat || (self.bridge && a.len == 0 && a.size == 2)), "AW size/burst {a:?}");
            let base = a.addr & !(self.beat as u64 - 1);
            let end = base + (u64::from(a.len) + 1) * self.beat as u64;
            assert!(base / 4096 == (end - 1) / 4096, "AW burst crosses 4 KB: {a:?}");
            self.aw.push_back(a.clone());
        }
        if self.cur_aw.is_none()
            && let Some(a) = self.aw.pop_front() {
                self.cur_aw = Some((a, 0));
            }
        if let (Some(w), true, Some((a, k))) = (&mo.w, w_ready, self.cur_aw.as_mut()) {
            let base = (a.addr & !(self.beat as u64 - 1)) + *k as u64 * self.beat as u64;
            if self.bridge {
                for j in (0..self.beat).step_by(4) {
                    if w.strb >> j & 0xf == 0xf {
                        self.taps.push((base + j as u64, u32::from_le_bytes([w.data[j], w.data[j + 1], w.data[j + 2], w.data[j + 3]])));
                    }
                }
            }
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
                let resp = if self.bresp_err.is_some_and(|x| a.addr == x) { 2 } else { err_window(self.bridge, a.addr) };
                self.b.push_back((a.id, resp));
                self.cur_aw = None;
            }
        }
        // B
        if let Some(&(id, resp)) = self.b.front() {
            um.b_valid = true;
            um.b_id = id;
            um.b_resp = resp;
            if mo.b_ready {
                self.b.pop_front();
            }
        }
        // ---- AXI4 slave: AR, R
        let ar_ready = self.ar.len() < 4 && self.ok();
        um.ar_ready = ar_ready;
        if let (Some(a), true) = (&mo.ar, ar_ready) {
            assert!(a.burst <= 1 && (1usize << a.size == self.beat || (self.bridge && a.len == 0 && a.size == 2)), "AR size/burst {a:?}");
            assert!(a.burst == 1 || a.len < 16, "FIXED burst of more than 16 beats: {a:?}");
            self.ar.push_back(a.clone());
        }
        if self.r.is_empty()
            && let Some(a) = self.ar.pop_front() {
                let base = a.addr & !(self.beat as u64 - 1);
                for k in 0..=usize::from(a.len) {
                    let at = base as usize + if a.burst == 0 { 0 } else { k * self.beat };
                    let data: Vec<u8> = (0..self.beat).map(|j| self.mem[(at + j) % MEM]).collect();
                    self.r.push_back((data, err_window(self.bridge, a.addr), k == usize::from(a.len), a.id));
                }
            }
        let rv = !self.r.is_empty() && self.ok();
        if let (true, Some((d, resp, last, id))) = (rv, self.r.front()) {
            um.r_valid = true;
            um.r_data = d.clone();
            um.r_resp = *resp;
            um.r_last = *last;
            um.r_id = *id;
            if mo.r_ready {
                self.stats_r += self.beat as u64;
                self.r.pop_front();
            }
        } else {
            um.r_data = vec![0; self.beat];
        }
        if self.bridge {
            u.bypass = um;
        } else {
            u.mm = um;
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
            let a = a & 0x1ff;
            if (0x10..0x20).contains(&a) && s == 0xf {
                match (a - 0x10) / 4 {
                    0 => self.mg[0] = d & 0x7_ffff,
                    1 => self.mg[1] = d,
                    2 if !self.mg_busy => {
                        self.mg[2] = d;
                        self.mg_busy = true;
                        self.mg_fin = false;
                    }
                    _ => {}
                }
            }
            if a >= 0x20 && s == 0xf {
                let (blk, rel) = ((a - 0x20) / 0x20, a & 0x1f);
                if blk < 4 {
                    self.inj_h2c[blk as usize].write(rel, d);
                } else if blk < 8 {
                    self.inj_c2h[blk as usize - 4].write(rel, d);
                }
            }
            let reg = if a < 0x10 { (a >> 2) & 3 } else { 3 };
            let mut v = self.lite_regs[reg as usize];
            for b in 0..4 {
                if s >> b & 1 != 0 {
                    v = v & !(0xff << (8 * b)) | (d & (0xff << (8 * b)));
                }
            }
            if a < 0x10 {
                self.lite_regs[reg as usize] = v;
            }
            if reg == 1 && a < 0x10 {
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
            let a = a & 0x1ff;
            let reg = ((a >> 2) & 3) as usize;
            self.lite_r = Some(if a >= 0x20 {
                let (blk, rel) = ((a - 0x20) / 0x20, a & 0x1f);
                match blk {
                    0..=3 => self.inj_h2c[blk as usize].read(rel),
                    4..=7 => self.inj_c2h[blk as usize - 4].read(rel),
                    _ => 0,
                }
            } else if a >= 0x10 {
                match (a - 0x10) / 4 {
                    0 | 1 => self.mg[((a - 0x10) / 4) as usize],
                    2 => u32::from(self.mg_busy) | u32::from(self.mg_fin) << 1,
                    _ => self.mg[3],
                }
            } else if reg == 2 {
                0x5d0a_0001
            } else {
                self.lite_regs[reg]
            });
        }
        if let Some(d) = self.lite_r {
            u.lite_m.r_valid = true;
            u.lite_m.r_data = d;
            if l.r_ready {
                self.lite_r = None;
            }
        }
        u.usr_irq_req = self.irq_req;
        if self.mg_busy {
            if o.mgmt_done {
                self.mg[3] = o.mgmt_rdata;
                self.mg_busy = false;
                self.mg_fin = true;
            } else {
                u.mgmt = MgmtIn { addr: self.mg[0], read: self.mg[2] & 1 != 0, write: self.mg[2] & 2 != 0, wdata: self.mg[1], be: (self.mg[2] >> 4 & 0xf) as u8 };
            }
        }
        for (k, rdy) in o.h2c_byp_ready.iter().enumerate() {
            u.h2c_byp.push(self.inj_h2c[k].step(*rdy));
        }
        for (k, rdy) in o.c2h_byp_ready.iter().enumerate() {
            u.c2h_byp.push(self.inj_c2h[k].step(*rdy));
        }
        // ---- AXI4-Stream loopback: H2C beats into a FIFO, C2H beats out of it
        for (k, b) in o.h2c.iter().enumerate() {
            let rdy = self.st[k].len() < 64 && self.ok();
            u.h2c_ready.push(rdy);
            if let (Some(b), true) = (b, rdy) {
                let n = b.keep.count_ones() as usize;
                assert!(b.keep == if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }, "H2C tkeep not contiguous: {:#x}", b.keep);
                self.st[k].push_back((b.data[..n].to_vec(), b.last));
            }
        }
        for (k, rdy) in o.c2h_ready.iter().enumerate() {
            if self.st_hold[k].is_none() && self.ok()
                && let Some((d, last)) = self.st[k].pop_front() {
                    let n = d.len();
                    let mut data = d;
                    data.resize(self.beat, 0);
                    self.st_hold[k] = Some(StBeat { data, keep: if n >= 64 { u64::MAX } else { (1u64 << n) - 1 }, last });
                }
            u.c2h.push(self.st_hold[k].clone());
            if *rdy && self.st_hold[k].is_some() {
                self.st_hold[k] = None;
            }
        }
        if self.bridge {
            for (a, v) in std::mem::take(&mut self.taps) {
                self.br.tap(a, v);
            }
            let beat = self.beat;
            self.br.step(o, &mut u, &mut self.mem, beat);
            u.usr_irq_req = u32::from(self.br.irq);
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
    let mut c = XdmaCfg { core, st, h2c, c2h, usr_irq, lite_bar: Some(0), dma_bar: 1, byp_bar: None, dsc_byp_h2c: 0, dsc_byp_c2h: 0, bridge: None };
    c.normalise();
    c
}

/// AXI Bridge configuration of `tools/xdma/samples/xdma_bridge128.json` at the given AXI width: BAR0 128 KB -> AXI 0x0, BAR1 64 KB ->
/// AXI 0x1000_0000; AXI BAR 0 = 0x4000_0000..=0x4000_FFFF (translation 0 until programmed), AXI BAR 1 = 0x5000_0000..=0x5000_0FFF ->
/// PCIe 0x1_2000_0000.
pub fn mk_bridge_cfg(bits: usize) -> XdmaCfg {
    let mut c = mk_cfg(bits, false, 0, 0, 1);
    c.core.bars[0] = BarCfg { size: 1 << 17, ..Default::default() };
    c.core.bars[1] = BarCfg { size: 1 << 16, ..Default::default() };
    c.lite_bar = None;
    c.dma_bar = 255;
    let mut b = xdma_carc::cfg::BridgeCfg::default();
    b.pcie2axi[1] = 0x1000_0000;
    b.axibars.push(xdma_carc::cfg::AxiBar { base: 0x4000_0000, high: 0x4000_ffff, to_pcie: 0 });
    b.axibars.push(xdma_carc::cfg::AxiBar { base: 0x5000_0000, high: 0x5000_0fff, to_pcie: 0x1_2000_0000 });
    c.bridge = Some(b);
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
    user.bridge = dev.cfg.bridge.is_some();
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
