// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs for the qdma shell (`+PCIE4_HOST=<name>`), written the way the Linux driver drives the IP: global CSRs, function map,
//! indirect context programming, descriptor rings in host memory, doorbells, MSI-X, completion rings. The register sequences are
//! those of [`crate::driver`] recorded and replayed through PCIe. Every transfer is checked byte for byte.

use crate::ctx::*;
use crate::driver::*;
use pcie4_carc::host::{Host, MSI_ADDR, MSI_DATA};
use pcie4_carc::programs::{pattern, register, ExtraFn};
use std::future::Future;
use std::pin::Pin;

type Fut<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn regs_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_regs(h))
}
fn mm_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_mm(h))
}
fn st_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_st(h, false))
}
fn st_aggr_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_st(h, true))
}
fn sriov_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::programs_sriov::qdma_sriov(h))
}
fn byp_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_byp(h))
}

/// Register the qdma host programs with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    for (n, f) in [("qdma_regs", regs_entry as ExtraFn), ("qdma_mm", mm_entry), ("qdma_st", st_entry), ("qdma_st_aggr", st_aggr_entry), ("qdma_byp", byp_entry), ("qdma_sriov", sriov_entry)] {
        register(n, f);
    }
}

pub const NAMES: &[&str] = &["qdma_regs", "qdma_mm", "qdma_st", "qdma_st_aggr", "qdma_byp", "qdma_sriov"];

/// A recording register port: the driver sequences write into it, the program replays them through PCIe.
#[derive(Default)]
pub struct Rec(pub Vec<(u32, u32)>);

impl Regs for Rec {
    fn rd(&mut self, _off: u32) -> u32 {
        0
    }
    fn wr(&mut self, off: u32, v: u32) {
        self.0.push((off, v));
    }
}

/// The DMA BAR (BAR0) and the AXI4-Lite master BAR (BAR2) of function 0.
pub struct Qd {
    pub dma: u64,
    pub lite: u64,
}

pub const RING: u32 = 64;
pub const BUFS: [u32; 4] = [256, 512, 1024, 4096];
pub(crate) const TIMEOUT: u64 = 3_000_000;

impl Qd {
    /// Enumerate, enable MSI-X (the table is in BAR0 at 0x30000, the host's messages are the MSI address / data of the pcie4 host),
    /// program the global CSRs and the function map of PF0 (queues 0..32).
    pub async fn setup(h: &mut Host) -> Result<Qd, String> {
        let en = h.enumerate().await?;
        let q = Qd { dma: en.bars[0].0, lite: en.bars[2].0 };
        h.check(en.bars[0].1 == 0x4_0000 && en.bars[2].1 == 0x1000, &format!("BARs {:x?}", en.bars));
        let (ptr, ..) = en.msix.ok_or("no MSI-X capability")?;
        let ctl = h.cfg_read(ptr).await? >> 16;
        h.cfg_write(ptr, (ctl | 0x8000) << 16, 0xc).await?;
        let mut r = Rec::default();
        setup_globals(&mut r, &[RING; 16], &BUFS);
        fmap_set(&mut r, 0, 0, 32);
        for v in 0..8u32 {
            msix_entry(&mut r, MSIX_PF, v, MSI_ADDR, u32::from(MSI_DATA) | v);
        }
        q.apply(h, &r).await?;
        Ok(q)
    }

    pub async fn apply(&self, h: &mut Host, r: &Rec) -> Result<(), String> {
        for (off, v) in &r.0 {
            h.mem_write(self.dma + u64::from(*off), &v.to_le_bytes()).await?;
        }
        Ok(())
    }

    pub async fn rd(&self, h: &mut Host, off: u32) -> Result<u32, String> {
        let v = h.mem_read(self.dma + u64::from(off), 4).await?;
        Ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }

    pub async fn wr(&self, h: &mut Host, off: u32, v: u32) -> Result<(), String> {
        h.mem_write(self.dma + u64::from(off), &v.to_le_bytes()).await
    }

    /// Read a context back through the indirect interface.
    pub async fn ctx(&self, h: &mut Host, sel: u32, id: u32) -> Result<Ctx, String> {
        self.wr(h, IND_CMD, id << 7 | op::RD << 5 | sel << 1).await?;
        let mut c = Ctx::default();
        for i in 0..8 {
            c.0[i] = self.rd(h, IND_DATA + 4 * i as u32).await?;
        }
        Ok(c)
    }
}

/// An MM descriptor (32 bytes): source address, length, destination address.
pub fn mm_desc(src: u64, len: u32, dst: u64) -> Vec<u8> {
    let mut d = vec![0u8; 32];
    d[0..8].copy_from_slice(&src.to_le_bytes());
    d[8..12].copy_from_slice(&len.to_le_bytes());
    d[16..24].copy_from_slice(&dst.to_le_bytes());
    d
}

pub(crate) fn mm_queue(qid: u32, c2h: bool, base: u64, irq: bool, vec: u64) -> Queue {
    Queue { qid, func: 0, c2h, mm: true, ring_idx: 0, ring_base: base, dsc_sz: 2, wbk: true, wbi_chk: true, irq_en: irq, vec, ..Default::default() }
}

async fn qdma_regs(h: &mut Host) -> Result<(), String> {
    let q = Qd::setup(h).await?;
    let id = q.rd(h, 0).await?;
    h.check(id >> 16 == 0x1fd3, &format!("QDMA_GLBL2_ID {id:#x}"));
    let cap = q.rd(h, 0x120).await?;
    h.check(cap == 511, &format!("queue capability {cap}"));
    let f = q.ctx(h, sel::FMAP, 0).await?;
    h.check(f.get(fmap::QID_BASE) == 0 && f.get(fmap::QID_MAX) == 32, &format!("FMAP read-back {f:?}"));
    let mut r = Rec::default();
    mm_queue(3, false, 0x10_0000, false, 0).enable(&mut r);
    q.apply(h, &r).await?;
    let c = q.ctx(h, sel::SW_H2C, 3).await?;
    h.check(c.get(sw::QEN) == 1 && c.get(sw::DSC_BASE) == 0x10_0000, "software context read-back");
    let r1 = q.rd(h, RNG_SZ).await?;
    h.check(r1 == RING, &format!("ring size table {r1}"));
    Ok(())
}

async fn qdma_mm(h: &mut Host) -> Result<(), String> {
    let q = Qd::setup(h).await?;
    let (h2c_ring, c2h_ring) = (0x10_0000u64, 0x20_0000u64);
    let mut r = Rec::default();
    mm_queue(0, false, h2c_ring, true, 1).enable(&mut r);
    mm_queue(1, true, c2h_ring, true, 2).enable(&mut r);
    q.apply(h, &r).await?;
    // (length, user memory address, host offset inside a page): odd lengths, a host buffer that crosses 4 KB, several descriptors
    let cases: [(u32, u64, u64); 4] = [(1000, 0x100, 0), (3, 0x2000, 1), (8192 + 13, 0x3000, 0xff3), (60_000, 0x0, 0)];
    let mut pidx_h = 0u32;
    let mut pidx_c = 0u32;
    for (k, (len, uaddr, hoff)) in cases.iter().enumerate() {
        let src = 0x40_0000 + 0x2_0000 * k as u64 + hoff;
        let dst = 0x80_0000 + 0x2_0000 * k as u64 + hoff;
        let data = pattern(100 + k as u64, *len as usize);
        h.host_mem_write(src, &data);
        h.host_mem_write(h2c_ring + 32 * u64::from(pidx_h), &mm_desc(src, *len, *uaddr));
        pidx_h = (pidx_h + 1) % (RING - 1);
        let mut r = Rec::default();
        h2c_pidx(&mut r, Q_BASE_PF, 0, pidx_h, true);
        q.apply(h, &r).await?;
        h.wait_msi(1, TIMEOUT).await?;
        let wb = u64::from_le_bytes(h.host_mem_read(h2c_ring + 32 * u64::from(RING - 1), 8).try_into().unwrap());
        h.check(wb >> 16 & 0xffff == u64::from(pidx_h) && wb & 3 == 0, &format!("H2C status writeback {wb:#x} after case {k}"));
        h.host_mem_write(c2h_ring + 32 * u64::from(pidx_c), &mm_desc(*uaddr, *len, dst));
        pidx_c = (pidx_c + 1) % (RING - 1);
        let mut r = Rec::default();
        c2h_pidx(&mut r, Q_BASE_PF, 1, pidx_c, true);
        q.apply(h, &r).await?;
        h.wait_msi(2, TIMEOUT).await?;
        let back = h.host_mem_read(dst, *len as usize);
        h.check(back == data, &format!("MM case {k}: {len} bytes through the user memory at {uaddr:#x}"));
    }
    Ok(())
}

/// Stream loopback: H2C packets of different sizes (descriptors of 16 bytes: metadata, length, address), the user logic returns each
/// on the C2H stream of the same queue with a completion entry carrying its length; with `aggr` the completion interrupt goes through
/// the interrupt aggregation ring.
async fn qdma_st(h: &mut Host, aggr: bool) -> Result<(), String> {
    let qd = Qd::setup(h).await?;
    let (h2c_ring, c2h_ring, cmpt_ring, aggr_ring) = (0x10_0000u64, 0x20_0000u64, 0x30_0000u64, 0x38_0000u64);
    let qid = 2u32;
    let mut r = Rec::default();
    let hq = Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: h2c_ring, dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() };
    hq.enable(&mut r);
    let cq = Queue { qid, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: c2h_ring, dsc_sz: 0, fcrd: false, ..Default::default() };
    cq.enable(&mut r);
    let (cmpt_vec, irq_vec) = if aggr { (1, 4) } else { (5, 5) }; // with aggregation the cmpt context names the ring, the ring the MSI-X vector
    let cc = CmptCfg { qid, func: 0, ring_idx: 0, base: cmpt_ring, desc_size: 0, trig: 1, en_int: true, en_stat: true, vec: cmpt_vec, aggr, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
    c2h_st_extras(&mut r, qid, 3, &cc); // buffer size index 3 = 4096 B
    if aggr {
        intr_ring(&mut r, 1, 0, aggr_ring, 4, 0);
    }
    qd.apply(h, &r).await?;
    // C2H buffers: 4096 B each, 16 of them, posted up front
    for i in 0..16u64 {
        h.host_mem_write(c2h_ring + 8 * i, &(0x70_0000 + 0x1000 * i).to_le_bytes());
    }
    let mut r = Rec::default();
    c2h_pidx(&mut r, Q_BASE_PF, qid, 16, false);
    cmpt_cidx(&mut r, Q_BASE_PF, qid, 0, true, true, 1, 0, 0);
    qd.apply(h, &r).await?;
    let sizes = [64usize, 129, 4096, 1000, 1, 4097 + 2000];
    let (mut pidx, mut cidx, mut used) = (0u32, 0u32, 0u64);
    let mut ring_c = 0u32;
    for (k, len) in sizes.iter().enumerate() {
        let data = pattern(7 + k as u64, *len);
        let src = 0x50_0000 + 0x1_0000 * k as u64;
        h.host_mem_write(src, &data);
        let mut d = [0u8; 16];
        d[0..4].copy_from_slice(&(0x1000 + k as u32).to_le_bytes());
        d[4..6].copy_from_slice(&(*len as u16).to_le_bytes());
        d[8..16].copy_from_slice(&src.to_le_bytes());
        h.host_mem_write(h2c_ring + 16 * u64::from(pidx), &d);
        pidx = (pidx + 1) % (RING - 1);
        let mut r = Rec::default();
        h2c_pidx(&mut r, Q_BASE_PF, qid, pidx, false);
        qd.apply(h, &r).await?;
        h.wait_msi(irq_vec, TIMEOUT).await?;
        let nbuf = (*len as u64).div_ceil(4096).max(1);
        if aggr {
            let e = u64::from_le_bytes(h.host_mem_read(aggr_ring + 8 * u64::from(ring_c), 8).try_into().unwrap());
            h.check(e >> 63 == 1 && (e >> 39 & 0x7ff) == u64::from(qid), &format!("aggregation ring entry {e:#x}"));
            ring_c += 1;
            let mut r = Rec::default();
            int_cidx(&mut r, Q_BASE_PF, qid, 1, ring_c);
            qd.apply(h, &r).await?;
        }
        // the completion entry in the driver's format: [1] color, [2] error stamped by the DMA, [3] desc_used, [19:4] length
        let ent = u64::from_le_bytes(h.host_mem_read(cmpt_ring + 8 * u64::from(cidx), 8).try_into().unwrap());
        h.check(ent >> 3 & 1 == 1 && ent >> 4 & 0xffff == *len as u64 && ent >> 1 & 1 == 1, &format!("packet {k}: completion entry {ent:#x} for {len} bytes"));
        let mut got = Vec::new();
        for b in 0..nbuf {
            got.extend(h.host_mem_read(0x70_0000 + 0x1000 * (used + b), (*len - got.len()).min(4096)));
        }
        h.check(got == data, &format!("ST packet {k}: {len} bytes through the stream loopback"));
        used += nbuf;
        cidx = (cidx + 1) % (RING - 1);
        let mut r = Rec::default();
        cmpt_cidx(&mut r, Q_BASE_PF, qid, cidx, true, true, 1, 0, 0);
        qd.apply(h, &r).await?;
    }
    Ok(())
}

/// Descriptor bypass: the user logic (`qdma_user_byp`) receives each fetched descriptor on `h2c_byp_out` / `c2h_byp_out` and returns it
/// on `*_byp_in_mm` with `sdi`, which makes the status writeback; the data moves exactly as in internal mode.
async fn qdma_byp(h: &mut Host) -> Result<(), String> {
    let q = Qd::setup(h).await?;
    let (h2c_ring, c2h_ring) = (0x10_0000u64, 0x20_0000u64);
    let mut r = Rec::default();
    for (qid, c2h, ring, vec) in [(0u32, false, h2c_ring, 1u64), (1, true, c2h_ring, 2)] {
        let mut qq = mm_queue(qid, c2h, ring, true, vec);
        qq.bypass = true;
        qq.wbi_chk = false;
        qq.enable(&mut r);
    }
    q.apply(h, &r).await?;
    let (len, uaddr) = (2000u32, 0x400u64);
    let data = pattern(11, len as usize);
    h.host_mem_write(0x40_0000, &data);
    h.host_mem_write(h2c_ring, &mm_desc(0x40_0000, len, uaddr));
    let mut r = Rec::default();
    h2c_pidx(&mut r, Q_BASE_PF, 0, 1, true);
    q.apply(h, &r).await?;
    h.wait_msi(1, TIMEOUT).await?;
    h.host_mem_write(c2h_ring, &mm_desc(uaddr, len, 0x80_0000));
    let mut r = Rec::default();
    c2h_pidx(&mut r, Q_BASE_PF, 1, 1, true);
    q.apply(h, &r).await?;
    h.wait_msi(2, TIMEOUT).await?;
    let back = h.host_mem_read(0x80_0000, len as usize);
    h.check(back == data, "bypass MM round trip");
    let wb = u64::from_le_bytes(h.host_mem_read(h2c_ring + 32 * u64::from(RING - 1), 8).try_into().unwrap());
    h.check(wb >> 16 & 0xffff == 1, &format!("bypass status writeback {wb:#x} (sdi)"));
    Ok(())
}
