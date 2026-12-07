// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xdma device: the DMA application on the endpoint core's CQ/CC/RQ/RC interfaces plus the user-side AXI ports.
//! `Xdma::tick(&UserIn) -> UserOut` is called once per `axi_aclk` rising edge and has no simulator dependency.

use crate::bridge::{Bridge, LinkInfo};
use axipcie3::resp as a3resp;
use crate::cfg::{XdmaCfg, MSIX_PBA_OFF, MSIX_TABLE_OFF, MSIX_VECTORS};
use crate::engine::*;
use crate::io::*;
use crate::mm::{LiteMaster, LiteOp, MmMaster};
use crate::req::Requester;
use pcie4_axis::{
    tuser_width, Beat, CcDesc, CcItem, CcPacker, CqItem, CqUnpacker, Interface, RcUnpacker, RqPacker,
};
use pcie4_carc::core::{Core, Inputs, Outputs, StreamIn};
use std::collections::VecDeque;

const VERSION: u32 = 6;

fn stream(b: Option<&Beat>, words: usize, uw: usize) -> StreamIn {
    match b {
        Some(b) => StreamIn { tvalid: true, tdata: b.tdata.clone(), tkeep: b.tkeep, tlast: b.tlast, tuser: b.tuser.clone() },
        None => StreamIn { tvalid: false, tdata: vec![0; words], tkeep: 0, tlast: false, tuser: vec![0; uw] },
    }
}

/// A BAR access taken from CQ that waits on the user's AXI4-Lite or bypass slave.
struct Job {
    lite: bool,
    write: bool,
    dc: usize,
    fbe: u8,
    lbe: u8,
    rid: u16,
    tag: u8,
    tc: u8,
    attr: u8,
    addr: u64,
    expect: usize,
    results: Vec<(u32, u8)>,
    err: bool,
    /// Completion Status of an errored read (1 UR for a DECERR, 4 CA for a SLVERR; PG194 Table 56).
    cpl: u8,
    /// AXI Bridge: the read bursts still to come back and what has.
    br: Option<BrJob>,
}

/// The state of a PCIe -> AXI request in AXI Bridge mode (`bridge.rs`).
struct BrJob {
    chunks: VecDeque<(usize, usize)>,
    cur: Vec<u8>,
    rbytes: Vec<u8>,
}

#[derive(Default)]
struct G3Int {
    prev_req: bool,
    prev_msix: bool,
    gap: bool,
    msi_q: VecDeque<u32>,
    msix_q: VecDeque<(u64, u32)>,
}

#[derive(Default)]
struct IrqBlock {
    user_en: u32,
    chan_en: u32,
    user_vec: [u32; 8],
    chan_vec: [u32; 8],
    prev_c: u32,
    prev_u: u32,
    /// MSI-X pending bits (vector numbers) and MSI vectors waiting to go out.
    pba: u32,
    msi_q: VecDeque<u32>,
    /// The one-cycle pulse in progress / the cycle gap after it.
    pulse_gap: bool,
    ack: u32,
}

pub struct Xdma {
    pub cfg: XdmaCfg,
    pub core: Core,
    core_out: Outputs,
    next_in: Inputs,
    cqu: CqUnpacker,
    ccp: CcPacker,
    rcu: RcUnpacker,
    req: Requester,
    cq_q: VecDeque<CqItem>,
    cc_q: VecDeque<Beat>,
    cq_rdy: bool,
    words: usize,
    uwords: [usize; 2],
    pub chans: Vec<Chan>,
    mm: MmMaster,
    byp: MmMaster,
    lite: LiteMaster,
    job: Option<Job>,
    next_user_req: u32,
    g3: G3Int,
    /// Gen3 core: `axi_aclk` edges since `sys_rst_n` was released (A3-RST-1).
    rst_edges: u32,
    irq: IrqBlock,
    msix_tbl: Vec<u32>,
    flr_done: bool,
    out: UserOut,
    s_state: SState,
    pub br: Option<Bridge>,
    mgmt_rdata: u32,
    pub violations: Vec<String>,
    pub cycle: u64,
    /// Count of bytes the DMA moved to/from the host (statistics for the run's end line).
    pub stats: (u64, u64),
}

#[derive(Default)]
struct SState {
    aw: Option<u32>,
    w: Option<(u32, u8)>,
    b: bool,
    r: Option<u32>,
    out: LiteSOut,
}

impl Xdma {
    pub fn new(cfg: XdmaCfg, core: Core) -> Result<Xdma, String> {
        cfg.validate()?;
        let c = &cfg.core;
        let e = |x: pcie4_axis::Error| x.to_string();
        let (cqa, cca, rqa, rca) = (c.axi(Interface::Cq), c.axi(Interface::Cc), c.axi(Interface::Rq), c.axi(Interface::Rc));
        let words = c.width.bits() / 64;
        let uw = |i| tuser_width(i, c.width).div_ceil(64);
        let mut chans = Vec::new();
        for i in 0..cfg.h2c {
            chans.push(Chan::new(false, i, cfg.st, cfg.dsc_byp_h2c >> i & 1 != 0));
        }
        for i in 0..cfg.c2h {
            chans.push(Chan::new(true, i, cfg.st, cfg.dsc_byp_c2h >> i & 1 != 0));
        }
        let mut x = Xdma {
            core,
            core_out: Outputs::default(),
            next_in: Inputs::default(),
            cqu: CqUnpacker::new(cqa).map_err(e)?,
            ccp: CcPacker::new(cca).map_err(e)?,
            rcu: RcUnpacker::new(rca).map_err(e)?,
            req: Requester::new(RqPacker::new(rqa).map_err(e)?),
            cq_q: VecDeque::new(),
            cc_q: VecDeque::new(),
            cq_rdy: true,
            words,
            uwords: [uw(Interface::Cc), uw(Interface::Rq)],
            chans,
            mm: MmMaster::new(),
            byp: MmMaster::new(),
            lite: LiteMaster::default(),
            job: None,
            next_user_req: 0,
            g3: G3Int::default(),
            rst_edges: 0,
            irq: IrqBlock::default(),
            msix_tbl: vec![0; MSIX_VECTORS as usize * 4],
            flr_done: false,
            out: UserOut::default(),
            s_state: SState::default(),
            br: None,
            mgmt_rdata: 0,
            violations: Vec::new(),
            cycle: 0,
            stats: (0, 0),
            cfg,
        };
        // masked vectors at reset (PG: vector control bit 0 = 1)
        for v in 0..MSIX_VECTORS as usize {
            x.msix_tbl[v * 4 + 3] = 1;
        }
        if let Some(b) = x.cfg.bridge.clone() {
            x.br = Some(Bridge::new(b, x.cfg.beat_bytes()));
            x.req.tolerate_unexpected = true;
            // the bridge has no IRQ block: the one user interrupt is always enabled and goes to vector 0
            x.irq.user_en = !0;
        }
        let n = x.cfg.engines();
        x.out.h2c = vec![None; x.cfg.h2c];
        x.out.c2h_ready = vec![false; x.cfg.c2h];
        x.out.h2c_sts = vec![0; x.cfg.h2c];
        x.out.c2h_sts = vec![0; x.cfg.c2h];
        x.out.h2c_byp_ready = vec![false; x.cfg.h2c];
        x.out.c2h_byp_ready = vec![false; x.cfg.c2h];
        let _ = n;
        x.next_in = x.idle_inputs();
        Ok(x)
    }

    fn idle_inputs(&self) -> Inputs {
        Inputs {
            cq_tready: true,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(None, self.words, self.uwords[0]),
            rq: stream(None, self.words, self.uwords[1]),
            ..Default::default()
        }
    }

    // ------------------------------------------------------------------ register file (DMA BAR offsets)

    fn eng_id(&self, k: usize) -> u32 {
        let c = &self.chans[k];
        0x1fc0_0000 | u32::from(c.c2h) << 16 | u32::from(c.st) << 15 | (c.idx as u32) << 8 | VERSION
    }

    /// (channel index in `chans`, offset within its register block) for a channel/SGDMA register offset.
    fn chan_of(&self, off: u32) -> Option<(usize, u32, bool)> {
        let blk = off >> 12;
        let ch = ((off >> 8) & 0xf) as usize;
        let rel = off & 0xff;
        match blk {
            0 if ch < self.cfg.h2c => Some((ch, rel, false)),
            1 if ch < self.cfg.c2h => Some((self.cfg.h2c + ch, rel, false)),
            4 if ch < self.cfg.h2c => Some((ch, rel, true)),
            5 if ch < self.cfg.c2h => Some((self.cfg.h2c + ch, rel, true)),
            _ => None,
        }
    }

    /// Bridge-mode register read (the AXI4-Lite control port): the bridge registers of PG194 Table 19.
    fn br_read(&self, off: u32) -> u32 {
        let c = &self.cfg.core;
        let link = LinkInfo { up: self.core_out.lnk_up, speed: c.link_gen, width: c.link_width, bus: self.core_out.bus_number, device: 0, ltssm: if self.core_out.lnk_up { 0x10 } else { 0 } };
        let ids = (u32::from(c.device_id) << 16 | u32::from(c.vendor_id), c.class_code << 8 | u32::from(c.revision_id));
        self.br.as_ref().map_or(0, |b| b.reg_read(off, link, ids))
    }

    pub fn reg_read(&mut self, off: u32) -> u32 {
        let off = off & !3;
        if self.br.is_some() {
            return self.br_read(off);
        }
        if (MSIX_TABLE_OFF..MSIX_TABLE_OFF + MSIX_VECTORS * 16).contains(&off) {
            return self.msix_tbl[((off - MSIX_TABLE_OFF) / 4) as usize];
        }
        if off == MSIX_PBA_OFF {
            return self.irq.pba;
        }
        if let Some((k, rel, sg)) = self.chan_of(off) {
            let id = self.eng_id(k);
            let c = &mut self.chans[k];
            if sg {
                return match rel {
                    0 => (id & !0x000f_0000) | (4 + u32::from(c.c2h)) << 16,
                    0x80 => c.r.desc_lo,
                    0x84 => c.r.desc_hi,
                    0x88 => c.r.adj,
                    0x8c => c.r.credits,
                    _ => 0,
                };
            }
            return match rel {
                0x00 => id,
                0x04..=0x0c => c.r.ctrl,
                0x40 => c.status(),
                0x44 => {
                    let v = c.status();
                    c.r.status &= !ST_W1C;
                    v
                }
                0x48 => c.r.cdc,
                0x4c => 0, // alignments: 0 = no restriction (driver: 1 byte, 1 byte, 64 address bits)
                0x88 => c.r.wb_lo,
                0x8c => c.r.wb_hi,
                0x90..=0x98 => c.r.ie_mask,
                0xc0 => c.r.pmon & 5,
                0xc4 => c.cyc as u32,
                0xc8 => (c.cyc >> 32) as u32 & 0x3ff | u32::from(c.cyc >> 42 != 0) << 16,
                0xcc => c.dat as u32,
                0xd0 => (c.dat >> 32) as u32 & 0x3ff | u32::from(c.dat >> 42 != 0) << 16,
                _ => 0,
            };
        }
        match off >> 12 {
            2 => self.irq_read(off & 0xfff),
            3 => self.cfg_read(off & 0xfff),
            6 => match off & 0xfff {
                0 => 0x1fc6_0000 | VERSION,
                0x10..=0x18 => self.common_bits(|c| c.halt),
                0x20..=0x28 => self.common_bits(|c| c.credit_en),
                _ => 0,
            },
            _ => 0,
        }
    }

    /// A per-channel flag of the SGDMA common block as its register: bits 3:0 H2C channels, 19:16 C2H channels.
    fn common_bits(&self, f: impl Fn(&Chan) -> bool) -> u32 {
        let mut v = 0;
        for (k, c) in self.chans.iter().enumerate() {
            let bit = if c.c2h { 16 + c.idx } else { c.idx };
            let _ = k;
            v |= u32::from(f(c)) << bit;
        }
        v
    }

    /// Write one of the SGDMA common block's flag registers: `base` = the RW register, +4 the W1S, +8 the W1C.
    fn common_write(&mut self, rel: u32, v: u32, halt: bool) {
        let base = if halt { 0x10 } else { 0x20 };
        let cur = self.common_bits(|c| if halt { c.halt } else { c.credit_en });
        let new = match rel - base {
            0 => v,
            4 => cur | v,
            _ => cur & !v,
        };
        for c in self.chans.iter_mut() {
            let bit = if c.c2h { 16 + c.idx } else { c.idx };
            let on = new >> bit & 1 != 0;
            if halt {
                c.halt = on;
            } else {
                if !on {
                    // credits clear when credit mode is disabled for the channel
                    c.r.credits = 0;
                }
                c.credit_en = on;
            }
        }
    }

    fn irq_read(&self, rel: u32) -> u32 {
        let (cr, ur) = self.requests();
        match rel {
            0x00 => 0x1fc2_0000 | VERSION,
            0x04..=0x0c => self.irq.user_en,
            0x10..=0x18 => self.irq.chan_en,
            0x40 | 0x48 => ur,
            0x44 | 0x4c => cr,
            0x80..=0x9c => self.irq.user_vec[((rel - 0x80) / 4) as usize],
            0xa0..=0xbc => self.irq.chan_vec[((rel - 0xa0) / 4) as usize],
            _ => 0,
        }
    }

    fn cfg_read(&self, rel: u32) -> u32 {
        let o = &self.core_out;
        match rel {
            0x00 => 0x1fc3_0000 | VERSION,
            0x04 => u32::from(o.bus_number) << 8,
            0x08 => u32::from(o.max_payload),
            0x0c => u32::from(o.max_read_req),
            0x10 => 0,
            0x14 => u32::from(o.msi_enable) | u32::from(o.msix_enable) << 1,
            0x18 => (self.cfg.core.width.bits() / 128) as u32 & 3 | if self.cfg.core.width.bits() == 512 { 3 } else { 0 },
            0x40 => 3,
            0x44 => 3,
            _ => 0,
        }
    }

    pub fn reg_write(&mut self, off: u32, v: u32) {
        let off = off & !3;
        if let Some(b) = self.br.as_mut() {
            b.reg_write(off, v);
            return;
        }
        if (MSIX_TABLE_OFF..MSIX_TABLE_OFF + MSIX_VECTORS * 16).contains(&off) {
            self.msix_tbl[((off - MSIX_TABLE_OFF) / 4) as usize] = v;
            return;
        }
        if off == MSIX_PBA_OFF {
            return;
        }
        if let Some((k, rel, sg)) = self.chan_of(off) {
            let c = &mut self.chans[k];
            if sg {
                match rel {
                    0x80 => c.r.desc_lo = v,
                    0x84 => c.r.desc_hi = v,
                    0x88 => c.r.adj = v,
                    // PG195 Descriptor Credits (0x8C): writes add credits; they clear when Run falls or credit mode is disabled. libxdma
                    // writes them before it enables credit mode, so they accumulate in either state ([I])
                    0x8c => c.r.credits = (c.r.credits + (v & 0x3ff)).min(0x3ff),
                    _ => {}
                }
                return;
            }
            match rel {
                0x04 => c.write_ctrl(v),
                0x08 => c.write_ctrl(c.r.ctrl | v),
                0x0c => c.write_ctrl(c.r.ctrl & !v),
                0x40 | 0x44 => c.r.status &= !(v & ST_W1C),
                0x88 => c.r.wb_lo = v,
                0x8c => c.r.wb_hi = v,
                0x90 => c.r.ie_mask = v,
                0x94 => c.r.ie_mask |= v,
                0x98 => c.r.ie_mask &= !v,
                0xc0 => {
                    // PG195 H2C/C2H Performance Monitor Control (0xC0): bit 2 run, bit 1 clear (write-only), bit 0 auto
                    c.r.pmon = v & 5;
                    if v & 2 != 0 {
                        c.cyc = 0;
                        c.dat = 0;
                    }
                }
                _ => {}
            }
            return;
        }
        if off >> 12 == 6 {
            let rel = off & 0xfff;
            match rel {
                0x10..=0x18 => self.common_write(rel, v, true),
                0x20..=0x28 => self.common_write(rel, v, false),
                _ => {}
            }
            return;
        }
        if off >> 12 == 2 {
            let rel = off & 0xfff;
            let i = &mut self.irq;
            match rel {
                0x04 => i.user_en = v,
                0x08 => i.user_en |= v,
                0x0c => i.user_en &= !v,
                0x10 => i.chan_en = v,
                0x14 => i.chan_en |= v,
                0x18 => i.chan_en &= !v,
                0x80..=0x9c => i.user_vec[((rel - 0x80) / 4) as usize] = v,
                0xa0..=0xbc => i.chan_vec[((rel - 0xa0) / 4) as usize] = v,
                _ => {}
            }
        }
    }

    /// Channel and user interrupt requests: source ANDed with the IRQ block's enables (PG195 IRQ Block 0x40 / 0x44).
    fn requests(&self) -> (u32, u32) {
        let mut c = 0u32;
        for (k, ch) in self.chans.iter().enumerate() {
            c |= u32::from(ch.irq_line()) << k;
        }
        let umask = if self.cfg.usr_irq >= 32 { !0 } else { (1u32 << self.cfg.usr_irq) - 1 };
        (c & self.irq.chan_en, self.next_user_req & self.irq.user_en & umask)
    }

    // ------------------------------------------------------------------ CQ requests

    fn bar_role(&self, bar: usize) -> Option<&'static str> {
        if self.br.is_some() {
            return (self.cfg.core.bars.get(bar).is_some_and(|b| b.size != 0)).then_some("bridge");
        }
        if bar == self.cfg.dma_bar {
            Some("dma")
        } else if Some(bar) == self.cfg.lite_bar {
            Some("lite")
        } else if Some(bar) == self.cfg.byp_bar {
            Some("byp")
        } else {
            None
        }
    }

    fn be_of(it: &CqItem, k: usize, dc: usize) -> u8 {
        if k == 0 { it.first_be } else if k + 1 == dc { it.last_be } else { 0xf }
    }

    /// Process the head of the CQ queue if it can run now.
    fn run_cq(&mut self) {
        if self.job.is_some() {
            return;
        }
        let Some(it) = self.cq_q.front() else { return };
        let d = it.desc;
        let (dc, rt, rid) = ((d[2] & 0x7ff) as usize, (d[2] >> 11) & 0xf, (d[2] >> 16) as u16);
        let (tag, bar, ap) = ((d[3] & 0xff) as u8, ((d[3] >> 16) & 7) as usize, (d[3] >> 19) & 0x3f);
        let tc = ((d[3] >> 25) & 7) as u8;
        let attr = ((d[3] >> 28) & 7) as u8;
        let addr = u64::from(d[1]) << 32 | u64::from(d[0] & !3);
        let dc = if dc == 0 { 1024 } else { dc };
        let off = addr & if ap >= 63 { u64::MAX } else { (1u64 << ap) - 1 };
        let role = self.bar_role(bar);
        let is_write = rt == 1;
        let is_read = rt == 0;
        if !is_write && !is_read {
            self.violations.push(format!("xdma: CQ request type {rt} is not served"));
            self.cq_q.pop_front();
            return;
        }
        match role {
            Some("dma") => {
                let it = self.cq_q.pop_front().expect("cq item");
                if is_write {
                    for k in 0..dc {
                        let be = Self::be_of(&it, k, dc);
                        if be == 0 {
                            continue;
                        }
                        let a = (off as u32) + 4 * k as u32;
                        let old = if be == 0xf { 0 } else { self.reg_peek(a) };
                        let mut v = old;
                        for b in 0..4 {
                            if be >> b & 1 != 0 {
                                v = v & !(0xff << (8 * b)) | (it.payload[k] & (0xff << (8 * b)));
                            }
                        }
                        self.reg_write(a, v);
                    }
                } else {
                    let mut data = Vec::with_capacity(dc);
                    for k in 0..dc {
                        data.push(self.reg_read((off as u32) + 4 * k as u32));
                    }
                    self.complete(rid, tag, tc, attr, off, dc, it.first_be, it.last_be, data);
                }
            }
            Some("bridge") => {
                let it = self.cq_q.pop_front().expect("cq item");
                // A3-MST-7: a memory write with EP set is discarded (MEP strobes: no Interrupt Decode bit exists for it)
                if is_write && it.desc[2] >> 15 & 1 != 0 && a3resp::master_discards_poisoned() {
                    return;
                }
                // A3-MST-8: Length 1, FirstBE 0, LastBE 0: a read completes Successful without an AXI read, a write has no effect
                if a3resp::zero_length(dc, it.first_be, it.last_be) {
                    if !is_write {
                        self.complete(rid, tag, tc, attr, off, dc, it.first_be, it.last_be, vec![0]);
                    }
                    return;
                }
                let br = self.br.as_ref().expect("bridge");
                let mr = br.master_request(bar, off, is_write, dc, it.first_be, it.last_be, &it.payload);
                let mut job = Job { lite: false, write: is_write, dc, fbe: it.first_be, lbe: it.last_be, rid, tag, tc, attr, addr: off, expect: 0, results: Vec::new(), err: false, cpl: 4, br: None };
                job.br = Some(BrJob { chunks: mr.chunks, cur: Vec::new(), rbytes: Vec::new() });
                if is_write {
                    job.expect = mr.writes.len();
                    for (aw, beats) in mr.writes {
                        self.byp.write_burst(aw, beats);
                    }
                } else {
                    job.expect = dc;
                    for ar in mr.reads {
                        self.byp.read_burst(ar);
                    }
                }
                self.job = Some(job);
            }
            Some(r) => {
                let it = self.cq_q.pop_front().expect("cq item");
                let lite = r == "lite";
                let beat = self.cfg.beat_bytes();
                let mut job = Job { lite, write: is_write, dc, fbe: it.first_be, lbe: it.last_be, rid, tag, tc, attr, addr: off, expect: 0, results: Vec::new(), err: false, cpl: 4, br: None };
                for k in 0..dc {
                    let be = Self::be_of(&it, k, dc);
                    let a = off + 4 * k as u64;
                    if is_write && be == 0 {
                        continue;
                    }
                    job.expect += 1;
                    if lite {
                        self.lite.push(if is_write { LiteOp::Write(a as u32, it.payload[k], be) } else { LiteOp::Read(a as u32) });
                    } else {
                        // the bypass master: one narrow (4-byte) single-beat burst per DW, on the lane of its address
                        let lane = (a % beat as u64) as usize;
                        if is_write {
                            let mut data = vec![0u8; beat];
                            data[lane..lane + 4].copy_from_slice(&it.payload[k].to_le_bytes());
                            let strb = u64::from(be) << lane;
                            self.byp.write_burst(Aw { addr: a, len: 0, size: 2, burst: 1, id: 0 }, vec![W { data, strb, last: true }]);
                        } else {
                            self.byp.read_burst(Ar { addr: a, len: 0, size: 2, burst: 1, id: 0 });
                        }
                    }
                }
                self.job = Some(job);
            }
            None => {
                self.cq_q.pop_front();
                self.violations.push(format!("xdma: request to BAR {bar} which has no role"));
            }
        }
    }

    fn reg_peek(&mut self, a: u32) -> u32 {
        // read without the read-clear side effect of status 0x44
        if a & 0xff == 0x44 && matches!(a >> 12, 0 | 1) { self.reg_read(a & !0xff | 0x40) } else { self.reg_read(a) }
    }

    fn finish_job(&mut self) {
        let j = self.job.take().expect("job");
        if !j.write {
            let data: Vec<u32> = (0..j.dc).map(|k| if j.err { 0xffff_ffff } else { j.results.get(k).map_or(0, |r| r.0) }).collect();
            let be = |k: usize| if k == 0 { j.fbe } else if k + 1 == j.dc { j.lbe } else { 0xf };
            let _ = be;
            self.complete_status(j.rid, j.tag, j.tc, j.attr, j.addr, j.dc, j.fbe, j.lbe, data, if j.err { j.cpl } else { 0 });
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn complete(&mut self, rid: u16, tag: u8, tc: u8, attr: u8, addr: u64, dc: usize, fbe: u8, lbe: u8, data: Vec<u32>) {
        self.complete_status(rid, tag, tc, attr, addr, dc, fbe, lbe, data, 0);
    }

    /// Completions for a read: chunks of at most 64 bytes on 64-byte boundaries (RCB), each with its byte count and lower address.
    #[allow(clippy::too_many_arguments)]
    fn complete_status(&mut self, rid: u16, tag: u8, tc: u8, attr: u8, addr: u64, dc: usize, fbe: u8, lbe: u8, data: Vec<u32>, status: u8) {
        let lead = if fbe == 0 { 0 } else { fbe.trailing_zeros() as usize };
        let pad = if dc == 1 || lbe == 0 { 0 } else { (lbe.leading_zeros() - 4) as usize };
        let total = if dc == 1 {
            if fbe == 0 { 1 } else { (8 - fbe.leading_zeros() - fbe.trailing_zeros()) as usize }
        } else {
            4 * dc - lead - pad
        };
        let mut k = 0;
        let mut remaining = total;
        while k < dc {
            let a = (addr & !3) + 4 * k as u64;
            let room = (16 - ((a >> 2) & 15) as usize).min(dc - k);
            let last = k + room == dc;
            let mut nbytes = 4 * room;
            if k == 0 {
                nbytes -= lead;
            }
            if last {
                nbytes -= pad;
            }
            let la = if k == 0 { (a & 0x7c) as u8 | lead as u8 } else { (a & 0x7c) as u8 };
            let desc = CcDesc {
                lower_addr: la,
                byte_count: remaining as u16,
                dword_count: room as u16,
                status,
                requester_id: rid,
                tag,
                tc,
                attr,
                ..Default::default()
            };
            let payload = if status == 0 { data[k..k + room].to_vec() } else { vec![] };
            let desc = if status != 0 { CcDesc { dword_count: 0, ..desc } } else { desc };
            let beats = self.ccp.pack(&CcItem { desc: desc.pack(), payload, discontinue: false }).expect("CC beats");
            self.cc_q.extend(beats);
            remaining = remaining.saturating_sub(nbytes);
            k += room;
            if status != 0 {
                break;
            }
        }
    }

    // ------------------------------------------------------------------ the AXI4-Lite slave (s_axil): the DMA's own registers

    fn s_axil(&mut self, i: &LiteSIn) {
        let s = &mut self.s_state;
        // handshakes of last cycle
        if s.out.aw_ready && i.aw_valid {
            s.aw = Some(i.aw_addr);
        }
        if s.out.w_ready && i.w_valid {
            s.w = Some((i.w_data, i.w_strb));
        }
        if s.out.b_valid && i.b_ready {
            s.b = false;
        }
        if s.out.ar_ready && i.ar_valid {
            s.r = Some(i.ar_addr);
        }
        if s.out.r_valid && i.r_ready {
            s.out.r_valid = false;
        }
        if let (Some(a), Some((d, st))) = (s.aw, s.w) {
            s.aw = None;
            s.w = None;
            s.b = true;
            let mut v = if st == 0xf { 0 } else { self.reg_peek(a) };
            for b in 0..4 {
                if st >> b & 1 != 0 {
                    v = v & !(0xff << (8 * b)) | (d & (0xff << (8 * b)));
                }
            }
            self.reg_write(a, v);
        }
        let mut read_data = None;
        if let Some(a) = self.s_state.r.take() {
            read_data = Some(self.reg_read(a));
        }
        let s = &mut self.s_state;
        if let Some(d) = read_data {
            s.out.r_valid = true;
            s.out.r_data = d;
        }
        s.out.b_valid = s.b;
        s.out.aw_ready = s.aw.is_none() && !s.b;
        s.out.w_ready = s.w.is_none() && !s.b;
        s.out.ar_ready = s.r.is_none() && !s.out.r_valid;
    }

    // ------------------------------------------------------------------ interrupts

    fn interrupts(&mut self) -> (u32, bool, u64, u32, u8) {
        let (cr, ur) = self.requests();
        let (rise_c, rise_u) = (cr & !self.irq.prev_c, ur & !self.irq.prev_u);
        self.irq.prev_c = cr;
        self.irq.prev_u = ur;
        let msix = self.core_out.msix_enable;
        let msi = self.core_out.msi_enable;
        let nv = 1u32 << self.core_out.msi_mmenable.min(5);
        let vec_of = |regs: &[u32; 8], k: usize| (regs[k / 4] >> (8 * (k % 4))) & 0x1f;
        let mut events: Vec<u32> = Vec::new();
        for k in 0..self.chans.len() {
            if rise_c >> k & 1 != 0 {
                events.push(vec_of(&self.irq.chan_vec, k));
            }
        }
        let mut ack = 0;
        for k in 0..self.cfg.usr_irq {
            if rise_u >> k & 1 != 0 {
                events.push(vec_of(&self.irq.user_vec, k));
                ack |= 1 << k;
            }
        }
        self.irq.ack |= ack;
        for v in events {
            if msix {
                self.irq.pba |= 1 << (v % MSIX_VECTORS);
            } else if msi {
                self.irq.msi_q.push_back(v % nv);
            }
        }
        // INTx: a level while any enabled request is up
        let intx = if !msix && !msi && (cr | ur) != 0 { 1u8 << (self.cfg.core.intx_pin.max(1) - 1) } else { 0 };
        // the one message at a time, after every posted write queued before it has been handed to the core
        let (mut msi_int, mut msix_int, mut addr, mut data) = (0u32, false, 0u64, 0u32);
        let drained = self.req.tx.is_empty();
        if self.irq.pulse_gap {
            self.irq.pulse_gap = false;
        } else if drained {
            if msix {
                let fmask = self.core_out.msix_mask;
                for v in 0..MSIX_VECTORS {
                    if self.irq.pba >> v & 1 == 0 {
                        continue;
                    }
                    let t = &self.msix_tbl[v as usize * 4..v as usize * 4 + 4];
                    if t[3] & 1 != 0 || fmask || (t[0] == 0 && t[1] == 0) {
                        continue;
                    }
                    msix_int = true;
                    addr = u64::from(t[1]) << 32 | u64::from(t[0]);
                    data = t[2];
                    self.irq.pba &= !(1 << v);
                    self.irq.pulse_gap = true;
                    break;
                }
            } else if let Some(v) = self.irq.msi_q.pop_front() {
                msi_int = 1 << v;
                self.irq.pulse_gap = true;
            }
        }
        (msi_int, msix_int, addr, data, intx)
    }

    /// The AXI Bridge for PCIe Gen3 interrupt interface (PG194 Tables 7, 8): `intx_msi_request` / `msi_vector_num` and the external MSI-X
    /// interface. An MSI request is edge detected and goes out after the posted writes queued before it; legacy is a level (Assert_INTx on the
    /// rise, Deassert_INTx on the fall, one grant each); MSI-X sends the user's address / data.
    fn gen3_interrupts(&mut self, u: &UserIn) -> (u32, bool, u64, u32, u8) {
        let (msix, msi) = (self.core_out.msix_enable, self.core_out.msi_enable);
        let nv = 1u32 << self.core_out.msi_mmenable.min(5);
        let rise = u.intx_msi_req && !self.g3.prev_req;
        self.g3.prev_req = u.intx_msi_req;
        let msix_rise = u.msix_int && !self.g3.prev_msix;
        self.g3.prev_msix = u.msix_int;
        if msi && !msix && rise {
            self.g3.msi_q.push_back(u32::from(u.msi_vector) % nv);
        }
        if msix_rise && msix {
            self.g3.msix_q.push_back((u.msix_addr, u.msix_data));
        }
        let (mut msi_int, mut msix_int, mut addr, mut data) = (0u32, false, 0u64, 0u32);
        if self.g3.gap {
            self.g3.gap = false;
        } else if self.req.tx.is_empty() {
            if let Some((a, d)) = self.g3.msix_q.pop_front() {
                (msix_int, addr, data) = (true, a, d);
                self.g3.gap = true;
            } else if let Some(v) = self.g3.msi_q.pop_front() {
                msi_int = 1 << v;
                self.g3.gap = true;
            }
        }
        let intx = if !msix && !msi && u.intx_msi_req { 1u8 << (self.cfg.core.intx_pin.max(1) - 1) } else { 0 };
        (msi_int, msix_int, addr, data, intx)
    }

    // ------------------------------------------------------------------ the clock edge

    pub fn tick(&mut self, u: &UserIn) -> UserOut {
        self.cycle += 1;
        let words = self.words;
        // ---- handshakes with the core's outputs of this cycle
        let out = self.core_out.clone();
        if let (Some(b), true) = (out.cq.as_ref(), self.next_in.cq_tready) {
            match self.cqu.push_all(b) {
                Ok(items) => self.cq_q.extend(items),
                Err(e) => self.violations.push(format!("xdma: CQ beat: {e}")),
            }
        }
        if let (Some(b), true) = (out.rc.as_ref(), self.next_in.rc_tready) {
            match self.rcu.push_all(b) {
                Ok(items) => {
                    for it in items {
                        if let Err(e) = self.req.completion(&it) {
                            self.violations.push(e);
                        }
                    }
                }
                Err(e) => self.violations.push(format!("xdma: RC beat: {e}")),
            }
        }
        if self.next_in.rq.tvalid && out.rq_tready {
            self.req.tx.pop_front();
        }
        if self.next_in.cc.tvalid && out.cc_tready {
            self.cc_q.pop_front();
        }
        // ---- the user's channels
        self.mm.sample(&u.mm);
        self.byp.sample(&u.bypass);
        self.lite.sample(&u.lite_m);
        self.next_user_req = u.usr_irq_req;
        self.s_axil(&u.lite_s);
        self.req.set_limits(out.max_payload, out.max_read_req);
        // lite / bypass jobs
        let mut finished = false;
        let mut flags = 0u32;
        if let Some(j) = self.job.as_mut() {
            if let (Some(brj), true) = (j.br.as_mut(), j.write) {
                // AXI Bridge write: one B per burst
                while let Some(resp) = self.byp.b[0].pop_front() {
                    j.err |= resp != 0;
                    if let (Some(c), _) = a3resp::master_response(resp, false) {
                        flags |= c.bit();
                    }
                    j.results.push((0, resp));
                }
                let _ = brj;
            } else if let Some(brj) = j.br.as_mut() {
                // AXI Bridge read: R beats of each burst, whole bus width, cut to the wanted bytes
                while let Some((data, resp, last)) = self.byp.r[0].pop_front() {
                    if let (Some(c), Some(st)) = a3resp::master_response(resp, true) {
                        if !j.err {
                            j.cpl = st.code();
                        }
                        j.err = true;
                        flags |= c.bit();
                    }
                    brj.cur.extend_from_slice(&data);
                    if last {
                        if let Some((off, n)) = brj.chunks.pop_front() {
                            let end = (off + n).min(brj.cur.len());
                            brj.rbytes.extend_from_slice(&brj.cur[off.min(end)..end]);
                        }
                        brj.cur.clear();
                    }
                }
                if brj.chunks.is_empty() && j.results.is_empty() {
                    brj.rbytes.resize(j.dc * 4, 0);
                    for k in 0..j.dc {
                        let b = &brj.rbytes[4 * k..4 * k + 4];
                        j.results.push((u32::from_le_bytes([b[0], b[1], b[2], b[3]]), 0));
                    }
                }
            } else if j.lite {
                while let Some(r) = self.lite.done.pop_front() {
                    j.err |= r.1 != 0;
                    j.results.push(r);
                }
            } else {
                let beat = self.cfg.core.width.bits() / 8;
                while let Some(resp) = if j.write { self.byp.b[0].pop_front() } else { None } {
                    j.err |= resp != 0;
                    j.results.push((0, resp));
                }
                while let Some((data, resp, _)) = if j.write { None } else { self.byp.r[0].pop_front() } {
                    let a = j.addr + 4 * j.results.len() as u64;
                    let lane = (a % beat as u64) as usize;
                    let w = u32::from_le_bytes([data[lane], data[lane + 1], data[lane + 2], data[lane + 3]]);
                    j.err |= resp != 0;
                    j.results.push((w, resp));
                }
            }
            finished = j.results.len() >= j.expect;
        }
        if flags != 0
            && let Some(b) = self.br.as_mut() {
                b.regs.decode |= flags;
            }
        if finished {
            self.finish_job();
        }
        // ---- link / reset
        let lnk = out.lnk_up;
        let mut axi_s = AxiSOut::default();
        if let Some(b) = self.br.as_mut() {
            b.note_link(lnk);
        }
        let mut run = lnk;
        if out.flr_in_process {
            // function-level reset: the application resets its state, then reports done
            if !self.flr_done {
                self.reset_state();
            }
            self.flr_done = true;
            run = false;
        } else {
            self.flr_done = false;
        }
        if run {
            self.run_cq();
            let beat = self.cfg.beat_bytes();
            let mut env = Env { req: &mut self.req, mm: &mut self.mm, beat };
            let ncfg = (self.cfg.h2c, self.cfg.c2h);
            for k in 0..self.chans.len() {
                let (c2h, idx) = (self.chans[k].c2h, self.chans[k].idx);
                let ready = if c2h { false } else { u.h2c_ready.get(idx).copied().unwrap_or(false) };
                let beat_in = if c2h { u.c2h.get(idx).and_then(|b| b.as_ref()) } else { None };
                let byp_in = if c2h { u.c2h_byp.get(idx) } else { u.h2c_byp.get(idx) }.and_then(|b| b.as_ref());
                self.chans[k].step(&mut env, ready, beat_in, byp_in);
                if let Some(v) = self.chans[k].violation.take() {
                    self.violations.push(v);
                }
            }
            let _ = ncfg;
            self.req.pump();
        }
        if let Some(b) = self.br.as_mut() {
            b.regs.tick();
            // AXI writes of the PCIe -> AXI direction still waiting for their bresp (A3-ORD-3)
            let unacked = self.job.as_ref().filter(|j| j.write && j.br.is_some()).map_or(0, |j| j.expect.saturating_sub(j.results.len()));
            axi_s = b.tick_slave(&u.axi_s, &mut self.req, lnk, unacked);
            if run {
                self.req.pump();
            }
        }
        // ---- interrupts
        let gen3 = self.cfg.bridge.as_ref().is_some_and(|b| b.gen3);
        let (msi_int, msix_int, msix_addr, msix_data, intx) = if !run { (0, false, 0, 0, 0) } else if gen3 { self.gen3_interrupts(u) } else { self.interrupts() };
        let ack = std::mem::take(&mut self.irq.ack);
        // ---- inputs for the next core edge
        let rq_beat = self.req.tx.front();
        let cc_beat = self.cc_q.front();
        let cq_rdy = self.cq_q.len() < 16;
        let inp = Inputs {
            sys_reset_n: u.sys_reset_n,
            cq_tready: cq_rdy,
            rc_tready: true,
            cq_np_req: 3,
            cc: stream(cc_beat, words, self.uwords[0]),
            rq: stream(rq_beat, words, self.uwords[1]),
            msi_int,
            msix_int,
            msix_addr,
            msix_data,
            intx_int: intx,
            flr_done: u8::from(self.flr_done),
            mgmt_addr: (u.mgmt.addr & 0x3ff) as u16,
            mgmt_debug: u.mgmt.addr >> 18 & 1 != 0,
            mgmt_read: u.mgmt.read,
            mgmt_write: u.mgmt.write,
            mgmt_wdata: u.mgmt.wdata,
            mgmt_be: u.mgmt.be,
            ..Default::default()
        };
        let _ = self.cq_rdy;
        self.cq_rdy = cq_rdy;
        // the core runs this edge with what is on its wires now (the inputs decided last edge)
        let prev = std::mem::replace(&mut self.next_in, inp);
        self.core_out = self.core.tick(&prev);
        // ---- drive
        let mut o = UserOut {
            lnk_up: self.core_out.lnk_up,
            aresetn: self.core_out.lnk_up,
            usr_irq_ack: ack,
            msi_enable: self.core_out.msi_enable,
            msix_enable: self.core_out.msix_enable,
            msi_vector_width: self.core_out.msi_mmenable,
            ..Default::default()
        };
        if let Some(v) = self.core_out.mgmt_done {
            self.mgmt_rdata = v;
        }
        o.mgmt_done = self.core_out.mgmt_done.is_some();
        o.mgmt_rdata = self.mgmt_rdata;
        o.axi_s = axi_s;
        o.interrupt_out = self.br.as_ref().is_some_and(|b| b.interrupt_out());
        if gen3 {
            o.intx_msi_grant = (self.core_out.msi_sent && !self.core_out.msix_enable) || self.core_out.intx_sent;
            o.msix_sent = self.core_out.msi_sent && self.core_out.msix_enable;
            o.msix_fail = self.core_out.msi_fail && self.core_out.msix_enable;
            o.msix_mask = self.core_out.msix_mask;
            // A3-RST-1: axi_ctl_aresetn follows sys_rst_n by two axi_aclk cycles, independent of the link; A3-RST-2: axi_aresetn waits for it
            self.rst_edges = if u.sys_reset_n { self.rst_edges.saturating_add(1) } else { 0 };
            o.ctl_aresetn = self.rst_edges >= axipcie3::shell::ctl_reset_edge();
            if axipcie3::shell::axi_reset_waits_for_ctl() {
                o.aresetn &= o.ctl_aresetn;
            }
        }
        o.mm = self.mm.drive().clone();
        o.bypass = self.byp.drive().clone();
        o.lite_m = self.lite.drive().clone();
        o.lite_s = self.s_state.out.clone();
        o.h2c = (0..self.cfg.h2c).map(|i| self.chans[i].st_out.clone()).collect();
        o.c2h_ready = (0..self.cfg.c2h).map(|i| self.chans[self.cfg.h2c + i].c2h_rdy).collect();
        o.h2c_sts = (0..self.cfg.h2c).map(|i| u8::from(self.chans[i].busy)).collect();
        o.c2h_sts = (0..self.cfg.c2h).map(|i| u8::from(self.chans[self.cfg.h2c + i].busy)).collect();
        o.h2c_byp_ready = (0..self.cfg.h2c).map(|i| self.chans[i].byp_rdy).collect();
        o.c2h_byp_ready = (0..self.cfg.c2h).map(|i| self.chans[self.cfg.h2c + i].byp_rdy).collect();
        o.log = std::mem::take(&mut self.core_out.log);
        o.done = self.core_out.done;
        o.fatal = self.core_out.fatal.clone();
        if let Some(v) = self.violations.first() {
            o.fatal.get_or_insert_with(|| v.clone());
        }
        if let Some(v) = self.mm.violations.first() {
            o.fatal.get_or_insert_with(|| v.clone());
        }
        self.out = o.clone();
        o
    }

    /// FLR: every register and engine back to reset.
    fn reset_state(&mut self) {
        for c in self.chans.iter_mut() {
            *c = Chan::new(c.c2h, c.idx, c.st, c.byp);
        }
        self.irq = IrqBlock::default();
        if let Some(b) = self.br.as_mut() {
            b.reset();
            self.irq.user_en = !0;
        }
        for v in 0..MSIX_VECTORS as usize {
            self.msix_tbl[v * 4..v * 4 + 4].copy_from_slice(&[0, 0, 0, 1]);
        }
        self.cq_q.clear();
        self.job = None;
    }
}

