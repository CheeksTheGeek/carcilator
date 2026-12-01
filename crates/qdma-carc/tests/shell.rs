// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Rust-level end-to-end tests of the qdma shell (no simulator): host programs drive the queue engines through the real endpoint core
//! (two pcieVhost engines), the user side is the Rust twin of `rtl/qdma_ref` (AXI4 memory with jittered ready/valid and burst-rule
//! assertions, AXI4-Stream loopback with completions, and with `byp` the descriptor-bypass echo).

use pcie4_axis::Width;
use pcie4_carc::cfg::{BarCfg, CoreCfg, MultiCfg};
use pcie4_carc::core::{Core, Path};
use qdma_carc::axi::{Ar, Aw, MmIn};
use qdma_carc::cfg::ShellCfg;
use qdma_carc::env::*;
use qdma_carc::ports::*;
use qdma_carc::shell::QdmaDev;
use pcie4_carc::programs::pattern;
use qdma_carc::programs::{burst_seed, BURST_LENS};
use qdma_carc::QdmaCfg;
use std::collections::VecDeque;

const MEM: usize = 1 << 16;

struct Rng(u64);

impl Rng {
    fn chance(&mut self, num: u64, den: u64) -> bool {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % den < num
    }
}

enum Lb {
    Rx,
    Tx(usize),
    Cmpt,
}

struct UserModel {
    beat: usize,
    jitter: bool,
    rng: Rng,
    byp: bool,
    mem: Vec<u8>,
    aw: VecDeque<Aw>,
    cur_aw: Option<(Aw, usize)>,
    b: VecDeque<(u8, u8)>,
    ar: VecDeque<Ar>,
    cur_ar: Option<(Ar, usize)>,
    lb: Lb,
    pkt: Vec<u8>,
    qid: u16,
    mdata: u32,
    zero: bool,
    plen: usize,
    pkt_id: u16,
    byp_q: [VecDeque<BypInMm>; 2],
    /// Stream bypass echo: H2C descriptors (as `BypInSt` without the SOP / EOP / sdi flags), the position inside the packet of the head
    /// one (pairs form a packet, as `rtl/qdma_ref/qdma_user_byp_st.sv`) and the C2H buffers.
    byp_st_h: VecDeque<BypInSt>,
    byp_st_gi: usize,
    byp_st_c: VecDeque<BypInC2hSt>,
    pub aw_seen: u64,
    burst: Option<Gen>,
}

#[derive(Default)]
struct Gen {
    started: bool,
    pending: VecDeque<(u16, Vec<u8>)>,
    cur: Option<((u16, Vec<u8>), usize)>,
    cmpts: VecDeque<CmptBeat>,
    pkt_id: u16,
}

impl UserModel {
    fn new(beat: usize, jitter: bool, byp: bool) -> UserModel {
        UserModel {
            beat,
            jitter,
            rng: Rng(0x5eed | 1),
            byp,
            mem: vec![0; MEM],
            aw: VecDeque::new(),
            cur_aw: None,
            b: VecDeque::new(),
            ar: VecDeque::new(),
            cur_ar: None,
            lb: Lb::Rx,
            pkt: Vec::new(),
            qid: 0,
            mdata: 0,
            zero: false,
            plen: 0,
            pkt_id: 0,
            byp_q: [VecDeque::new(), VecDeque::new()],
            byp_st_h: VecDeque::new(),
            byp_st_gi: 0,
            byp_st_c: VecDeque::new(),
            aw_seen: 0,
            burst: None,
        }
    }

    fn ok(&mut self) -> bool {
        !self.jitter || self.rng.chance(3, 4)
    }

    fn step(&mut self, o: &UserOut, sys_reset_n: bool) -> UserIn {
        let mut u = UserIn { sys_reset_n, tm_rdy: true, qsts_rdy: true, byp_out_rdy: [true; 2], ..Default::default() };
        let mut um = MmIn::default();
        // ---- AXI4 slave: AW / W / B
        let aw_ready = self.aw.len() < 4 && self.ok();
        let w_ready = self.cur_aw.is_some() && self.ok();
        um.aw_ready = aw_ready;
        um.w_ready = w_ready;
        if let (Some(a), true) = (&o.mm.aw, aw_ready) {
            assert!(a.burst == 1 && 1usize << a.size == self.beat, "AW size/burst {a:?}");
            let base = a.addr & !(self.beat as u64 - 1);
            let end = base + (u64::from(a.len) + 1) * self.beat as u64;
            assert!(base / 4096 == (end - 1) / 4096, "AW burst crosses 4 KB: {a:?}");
            self.aw.push_back(a.clone());
            self.aw_seen += 1;
        }
        if self.cur_aw.is_none()
            && let Some(a) = self.aw.pop_front()
        {
            self.cur_aw = Some((a, 0));
        }
        if let (Some(w), true, Some((a, k))) = (&o.mm.w, w_ready, self.cur_aw.as_mut()) {
            let base = (a.addr & !(self.beat as u64 - 1)) + *k as u64 * self.beat as u64;
            for j in 0..self.beat {
                if w.strb >> j & 1 != 0 {
                    self.mem[(base as usize + j) % MEM] = w.data[j];
                }
            }
            *k += 1;
            assert!(w.last == (*k == usize::from(a.len) + 1), "wlast wrong at beat {k} of {a:?}");
            if w.last {
                self.b.push_back((a.id, 0));
                self.cur_aw = None;
            }
        }
        if let Some(&(id, resp)) = self.b.front() {
            um.b_valid = true;
            um.b_id = id;
            um.b_resp = resp;
            if o.mm.b_ready && self.ok() {
                // taken at the edge after this one: keep valid until then, pop now (the shell samples valid && ready_prev)
                self.b.pop_front();
            }
        }
        // ---- AXI4 slave: AR / R
        let ar_ready = self.ar.len() < 4 && self.ok();
        um.ar_ready = ar_ready;
        if let (Some(a), true) = (&o.mm.ar, ar_ready) {
            assert!(a.burst == 1 && 1usize << a.size == self.beat, "AR size/burst {a:?}");
            self.ar.push_back(a.clone());
        }
        if self.cur_ar.is_none()
            && let Some(a) = self.ar.pop_front()
        {
            self.cur_ar = Some((a, 0));
        }
        if let Some((a, k)) = self.cur_ar.clone()
            && self.ok()
            && o.mm.r_ready
        {
            let base = (a.addr & !(self.beat as u64 - 1)) + k as u64 * self.beat as u64;
            um.r_valid = true;
            um.r_id = a.id;
            um.r_data = (0..self.beat).map(|j| self.mem[(base as usize + j) % MEM]).collect();
            um.r_last = k == usize::from(a.len);
            self.cur_ar = if um.r_last { None } else { Some((a, k + 1)) };
        }
        u.mm = um;
        // ---- C2H burst generator (the `qdma_c2h_burst` program): the first H2C packet is the go signal
        if let Some(g) = self.burst.as_mut() {
            u.h2c_tready = true;
            if let Some(b) = &o.h2c
                && b.last
                && !g.started
            {
                g.started = true;
                for (k, len) in BURST_LENS.iter().enumerate() {
                    for qid in 4..8u16 {
                        g.pending.push_back((qid, pattern(burst_seed(qid, k), *len)));
                    }
                }
            }
            if g.cur.is_none()
                && let Some(p) = g.pending.pop_front()
            {
                g.cur = Some((p, 0));
            }
            if let Some(((qid, data), i)) = g.cur.clone() {
                let n = data.len().div_ceil(self.beat).max(1);
                let last = i + 1 == n;
                let lo = i * self.beat;
                let mut d: Vec<u8> = data.get(lo..(lo + self.beat).min(data.len())).unwrap_or(&[]).to_vec();
                let mty = if last { (self.beat - d.len()) as u8 } else { 0 };
                d.resize(self.beat, 0);
                u.c2h = Some(C2hBeat { data: d, last, mty, len: data.len() as u16, qid, has_cmpt: true, marker: false, port_id: 0 });
                if o.c2h_ready {
                    if last {
                        g.pkt_id = g.pkt_id.wrapping_add(1);
                        let mut cd = vec![0u8; 8];
                        cd.copy_from_slice(&((data.len() as u64) << 4 | 8).to_le_bytes());
                        g.cmpts.push_back(CmptBeat { data: cd, size: 0, qid, cmpt_type: 3, wait_pld_pkt_id: g.pkt_id, user_trig: true, col_idx: 0, err_idx: 7, ..Default::default() });
                        g.cur = None;
                    } else {
                        g.cur = Some(((qid, data), i + 1));
                    }
                }
            }
            if let Some(c) = g.cmpts.front() {
                u.cmpt = Some(c.clone());
                if o.cmpt_ready {
                    g.cmpts.pop_front();
                }
            }
        } else {
        // ---- stream loopback (the Rust twin of rtl/qdma_ref)
        u.h2c_tready = matches!(self.lb, Lb::Rx);
        if let (Some(b), Lb::Rx) = (&o.h2c, &self.lb) {
            self.qid = b.qid;
            self.mdata = b.mdata;
            if b.last {
                self.zero = b.zero_byte;
                self.pkt.extend_from_slice(&b.data[..self.beat - usize::from(b.mty)]);
                if self.zero {
                    self.pkt.clear();
                }
                self.plen = self.pkt.len();
                self.lb = Lb::Tx(0);
            } else {
                self.pkt.extend_from_slice(&b.data);
            }
        }
        if let Lb::Tx(i) = self.lb {
            let n = self.pkt.len().div_ceil(self.beat).max(1);
            let last = i + 1 == n;
            let lo = i * self.beat;
            let mut data: Vec<u8> = self.pkt.get(lo..(lo + self.beat).min(self.pkt.len())).unwrap_or(&[]).to_vec();
            let mty = if last { (self.beat - data.len()) as u8 } else { 0 };
            data.resize(self.beat, 0);
            u.c2h = Some(C2hBeat { data, last, mty, len: self.plen as u16, qid: self.qid, has_cmpt: true, marker: false, port_id: 0 });
            if o.c2h_ready {
                self.lb = if last { Lb::Cmpt } else { Lb::Tx(i + 1) };
                if last {
                    self.pkt_id = self.pkt_id.wrapping_add(1);
                }
            }
        }
        if let Lb::Cmpt = self.lb {
            let mut cd = vec![0u8; 8];
            cd.copy_from_slice(&((self.plen as u64) << 4 | 8).to_le_bytes()); // the driver's entry format: desc_used, length [19:4]
            u.cmpt = Some(CmptBeat { data: cd, size: 0, qid: self.qid, cmpt_type: 3, wait_pld_pkt_id: self.pkt_id, user_trig: true, col_idx: 0, err_idx: 7, ..Default::default() });
            if o.cmpt_ready {
                self.pkt.clear();
                self.lb = Lb::Rx;
            }
        }
        }
        // ---- descriptor bypass echo
        if self.byp {
            for (i, bo) in o.byp_out.iter().enumerate() {
                if let Some(b) = bo {
                    let d = &b.dsc;
                    let le64 = |o: usize| u64::from_le_bytes(d[o..o + 8].try_into().unwrap());
                    if !b.mm {
                        if i == 0 {
                            let len = u32::from(u16::from_le_bytes(d[4..6].try_into().unwrap()));
                            self.byp_st_h.push_back(BypInSt { addr: le64(8), len, qid: b.qid, func: b.func, cidx: b.cidx, port_id: b.port_id, ..Default::default() });
                        } else {
                            self.byp_st_c.push_back(BypInC2hSt { addr: le64(0), qid: b.qid, func: b.func, port_id: b.port_id, pfch_tag: b.pfch_tag, error: false });
                        }
                        continue;
                    }
                    self.byp_q[i].push_back(BypInMm {
                        radr: le64(0),
                        wadr: le64(16),
                        len: u32::from_le_bytes(d[8..12].try_into().unwrap()) & 0xffff,
                        sdi: true,
                        qid: b.qid,
                        func: b.func,
                        cidx: b.cidx,
                        port_id: b.port_id,
                        ..Default::default()
                    });
                }
            }
            if let Some(x) = self.byp_q[0].front() {
                u.byp.h2c_mm = Some(x.clone());
                if o.byp_in_rdy[0] {
                    self.byp_q[0].pop_front();
                }
            }
            if let Some(x) = self.byp_q[1].front() {
                u.byp.c2h_mm = Some(x.clone());
                if o.byp_in_rdy[1] {
                    self.byp_q[1].pop_front();
                }
            }
            if let Some(x) = self.byp_st_h.front() {
                let (sop, eop) = (self.byp_st_gi == 0, self.byp_st_gi == 1);
                u.byp.h2c_st = Some(BypInSt { sop, eop, sdi: eop, ..x.clone() });
                if o.byp_in_rdy[2] {
                    self.byp_st_h.pop_front();
                    self.byp_st_gi = (self.byp_st_gi + 1) % 2;
                }
            }
            if let Some(x) = self.byp_st_c.front() {
                u.byp.c2h_st = Some(x.clone());
                if o.byp_in_rdy[3] {
                    self.byp_st_c.pop_front();
                }
            }
        }
        u
    }
}

fn mk_cfg(bits: usize, byp: bool) -> ShellCfg {
    let width = match bits {
        128 => Width::W128,
        256 => Width::W256,
        _ => Width::W512,
    };
    let mut core = CoreCfg { width, link_width: 4, link_gen: 3, device_id: 0x903f, class_code: 0x058000, msix_enabled: true, msi_enabled: false, ..Default::default() };
    core.bars[0] = BarCfg { size: 0x4_0000, is64: true, ..Default::default() };
    core.bars[2] = BarCfg { size: 0x1000, ..Default::default() };
    let mut c = ShellCfg { core, q: QdmaCfg::new(bits / 8), dsc_byp: byp, sriov: false, dma_bar: 0, lite_bar: Some(2) };
    c.normalise();
    c
}

fn path_under_test() -> Path {
    match std::env::var("PCIE4_TEST_PATH").as_deref() {
        Ok("fast") => Path::Fast(pcie4_carc::fast::FastCfg::default()),
        _ => Path::Composed,
    }
}

/// Two PFs, two VFs of PF0 (ARI function numbers 2 and 3), VF BAR0 32 KB (64-bit), BAR2 4 KB.
fn mk_cfg_multi(bits: usize) -> ShellCfg {
    let mut c = mk_cfg(bits, false);
    let mut vf_bars = [BarCfg::default(); 6];
    vf_bars[0] = BarCfg { size: 0x8000, is64: true, ..Default::default() };
    vf_bars[2] = BarCfg { size: 0x1000, ..Default::default() };
    c.core.multi = Some(MultiCfg { pfs: 2, vfs: [2, 0, 0, 0], vfs_hi: [0; 4], vf_device_id: 0xa03f, vf_bars, vf_msix_table_size: 32, vf_msix_table_off: 0x4000, vf_msix_pba_off: 0x4800 });
    c.q.pfs = 2;
    c.q.vfs = [2, 0, 0, 0];
    c.sriov = true;
    c.normalise();
    c
}

fn run(program: &str, bits: usize, jitter: bool, byp: bool, max_cycles: u64) -> Vec<String> {
    run_cfg(mk_cfg(bits, byp), program, jitter, max_cycles)
}

fn run_cfg(cfg: ShellCfg, program: &str, jitter: bool, max_cycles: u64) -> Vec<String> {
    run_cfg_peak(cfg, program, jitter, max_cycles).0
}

fn run_cfg_peak(cfg: ShellCfg, program: &str, jitter: bool, max_cycles: u64) -> (Vec<String>, qdma_carc::shell::Peak) {
    let (bits, byp) = (cfg.beat_bytes() * 8, cfg.dsc_byp);
    qdma_carc::programs::register_all();
    let core = Core::new_path(cfg.core.clone(), program, path_under_test()).expect("core");
    let beat = cfg.beat_bytes();
    let mut dev = QdmaDev::new(cfg, core).expect("qdma");
    let mut user = UserModel::new(beat, jitter, byp);
    if program == "qdma_c2h_burst" {
        user.burst = Some(Gen::default());
    }
    let (mut o, mut lines, mut done) = (UserOut::default(), Vec::new(), None);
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
    let errs: Vec<&String> = lines.iter().filter(|l| l.contains("***Error") || l.contains("ERROR")).collect();
    assert!(errs.is_empty(), "{program} @{bits}: {errs:#?}");
    assert_eq!(done, Some(true), "{program} @{bits}: the host program did not finish");
    assert!(lines.iter().any(|l| l.contains("PCIE4: PASS")), "{program} @{bits}: no PASS line: {lines:#?}");
    assert!(user.aw_seen > 0 || program != "qdma_mm", "the user memory saw no write");
    (lines, dev.peak)
}

#[test]
fn regs() {
    run("qdma_regs", 512, false, false, 3_000_000);
}

#[test]
fn mm_512() {
    run("qdma_mm", 512, false, false, 40_000_000);
}

#[test]
fn mm_128_jitter() {
    run("qdma_mm", 128, true, false, 40_000_000);
}

#[test]
fn st_512() {
    run("qdma_st", 512, false, false, 40_000_000);
}

#[test]
fn st_256_jitter() {
    run("qdma_st", 256, true, false, 40_000_000);
}

#[test]
fn st_aggregated_interrupts() {
    run("qdma_st_aggr", 512, false, false, 40_000_000);
}

#[test]
fn descriptor_bypass() {
    run("qdma_byp", 512, true, true, 40_000_000);
}

/// An AXI-Stream-only IP with descriptor bypass (the configuration of Xilinx/open-nic-shell): stream descriptors are returned on
/// `h2c_byp_in_st` / `c2h_byp_in_st_csh` by the Rust twin of `qdma_user_byp_st`.
#[test]
fn descriptor_bypass_stream() {
    let mut c = mk_cfg(512, true);
    c.q.mm = false;
    c.lite_bar = Some(2);
    c.normalise();
    run_cfg(c, "qdma_byp_st", true, 60_000_000);
}

#[test]
fn sriov_two_pfs_and_vfs() {
    run_cfg(mk_cfg_multi(512), "qdma_sriov", false, 80_000_000);
}

#[test]
fn sriov_jitter_128() {
    run_cfg(mk_cfg_multi(128), "qdma_sriov", true, 80_000_000);
}

/// Eight queues of both directions, MM and stream, started together: the engines overlap (peak jobs / requests) and every byte is right.
fn multi(bits: usize, jitter: bool) {
    let (_, peak) = run_cfg_peak(mk_cfg(bits, false), "qdma_multi", jitter, 120_000_000);
    println!("peak {peak:?}");
    assert!(peak.jobs >= 6, "queues were served one at a time: {peak:?}");
    assert!(peak.requests >= 4, "requests were serialised: {peak:?}");
}

#[test]
fn multi_512() {
    multi(512, false);
}

#[test]
fn multi_128_jitter() {
    multi(128, true);
}

/// 4 C2H stream queues, 24 packets generated back to back: the engines carry several packets at once and the host sees every byte
/// in the right buffer with its completion entry, in order per queue.
#[test]
fn c2h_burst_512() {
    let (_, peak) = run_cfg_peak(mk_cfg(512, false), "qdma_c2h_burst", false, 120_000_000);
    println!("peak {peak:?}");
    assert!(peak.c2h_packets >= 2, "one C2H packet at a time: {peak:?}");
}

/// The MM-only and stream-only variants run their half of the program.
#[test]
fn multi_mm_only_256_jitter() {
    let mut c = mk_cfg(256, false);
    c.q.st = false;
    let (_, peak) = run_cfg_peak(c, "qdma_multi_mm", true, 120_000_000);
    assert!(peak.jobs >= 4, "{peak:?}");
}

#[test]
fn multi_st_only_128() {
    let mut c = mk_cfg(128, false);
    c.q.mm = false;
    let (_, peak) = run_cfg_peak(c, "qdma_multi_st", false, 120_000_000);
    assert!(peak.jobs >= 2, "{peak:?}");
}

#[test]
fn c2h_burst_128_jitter() {
    let (_, peak) = run_cfg_peak(mk_cfg(128, true), "qdma_c2h_burst", true, 120_000_000);
    println!("peak {peak:?}");
    assert!(peak.c2h_packets >= 2, "one C2H packet at a time: {peak:?}");
}
