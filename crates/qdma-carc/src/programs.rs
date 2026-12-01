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
fn byp_st_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_byp_st(h))
}
fn multi_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_multi(h, true, true))
}
fn multi_mm_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_multi(h, true, false))
}
fn multi_st_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_multi(h, false, true))
}
fn burst_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_c2h_burst(h))
}
fn open_nic_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::oss_open_nic::open_nic(h))
}
fn axil_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(qdma_axil(h))
}

/// Register the qdma host programs with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    for (n, f) in [("qdma_regs", regs_entry as ExtraFn), ("qdma_mm", mm_entry), ("qdma_st", st_entry), ("qdma_st_aggr", st_aggr_entry), ("qdma_byp", byp_entry), ("qdma_byp_st", byp_st_entry), ("qdma_sriov", sriov_entry), ("qdma_multi", multi_entry), ("qdma_multi_mm", multi_mm_entry), ("qdma_multi_st", multi_st_entry), ("qdma_c2h_burst", burst_entry), ("qdma_axil", axil_entry), ("open_nic", open_nic_entry)] {
        register(n, f);
    }
}

pub const NAMES: &[&str] = &["qdma_regs", "qdma_mm", "qdma_st", "qdma_st_aggr", "qdma_byp", "qdma_byp_st", "qdma_sriov", "qdma_multi", "qdma_multi_mm", "qdma_multi_st", "qdma_c2h_burst", "qdma_axil", "open_nic"];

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
        Self::setup_with(h, 0x1000).await
    }

    /// `setup` for an IP whose AXI4-Lite master BAR (BAR2) is `lite_size` bytes (the default IP: 4 KB).
    pub async fn setup_with(h: &mut Host, lite_size: u64) -> Result<Qd, String> {
        let en = h.enumerate().await?;
        let q = Qd { dma: en.bars[0].0, lite: en.bars[2].0 };
        h.check(en.bars[0].1 == 0x4_0000 && en.bars[2].1 == lite_size, &format!("BARs {:x?}", en.bars));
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

/// Stream descriptor bypass (the AXI-Stream-only IP of Xilinx/open-nic-shell with `Descriptor_bypass_and_internal`; PG302 Tables 71, 73,
/// 75, 76): one H2C and one C2H stream queue (same qid) in bypass mode. The user logic (`qdma_user_byp_st`) receives every fetched
/// descriptor on `h2c_byp_out` / `c2h_byp_out` and returns them on `h2c_byp_in_st` (two descriptors = one packet: SOP, EOP + sdi on
/// the second) and `c2h_byp_in_st_csh` (cache bypass: the C2H buffer address and the prefetch tag). Each packet is looped back by the
/// stream loopback of `qdma_user`; the C2H data lands in the buffers the user returned, the completion entry carries the length, the H2C
/// status writeback comes only with `sdi` and the echoed cidx. A user design that breaks a bypass rule (`+byp-fault`, see
/// `tools/qdma/run_all.sh`) makes this program fail.
async fn qdma_byp_st(h: &mut Host) -> Result<(), String> {
    let qd = Qd::setup(h).await?;
    let (h2c_ring, c2h_ring, cmpt_ring) = (0x10_0000u64, 0x20_0000u64, 0x30_0000u64);
    let qid = 2u32;
    let mut r = Rec::default();
    let hq = Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: h2c_ring, dsc_sz: 1, bypass: true, wbk: true, wbi_chk: false, ..Default::default() };
    hq.enable(&mut r);
    let cq = Queue { qid, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: c2h_ring, dsc_sz: 0, bypass: true, fcrd: false, ..Default::default() };
    cq.enable(&mut r);
    let cc = CmptCfg { qid, func: 0, ring_idx: 0, base: cmpt_ring, desc_size: 0, trig: 1, en_int: true, en_stat: true, vec: 5, aggr: false, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
    c2h_st_extras(&mut r, qid, 3, &cc);
    qd.apply(h, &r).await?;
    // 16 C2H buffers of 4096 B: the descriptors go to the user logic, which returns each address on the bypass-in interface
    for i in 0..16u64 {
        h.host_mem_write(c2h_ring + 8 * i, &(0x70_0000 + 0x1000 * i).to_le_bytes());
    }
    let mut r = Rec::default();
    c2h_pidx(&mut r, Q_BASE_PF, qid, 16, false);
    cmpt_cidx(&mut r, Q_BASE_PF, qid, 0, true, true, 1, 0, 0);
    qd.apply(h, &r).await?;
    // three packets of two descriptors each (the user logic groups pairs): (100 + 156), (1000 + 24), (4096 + 2000) bytes
    let pkts: [[usize; 2]; 3] = [[100, 156], [1000, 24], [4096, 2000]];
    let (mut pidx, mut cidx, mut used) = (0u32, 0u32, 0u64);
    for (k, parts) in pkts.iter().enumerate() {
        let total: usize = parts.iter().sum();
        let data = pattern(40 + k as u64, total);
        let src = 0x50_0000 + 0x1_0000 * k as u64;
        h.host_mem_write(src, &data);
        let mut off = 0usize;
        for len in parts {
            let mut d = [0u8; 16];
            d[0..4].copy_from_slice(&(0x2000 + k as u32).to_le_bytes());
            d[4..6].copy_from_slice(&(*len as u16).to_le_bytes());
            d[8..16].copy_from_slice(&(src + off as u64).to_le_bytes());
            h.host_mem_write(h2c_ring + 16 * u64::from(pidx), &d);
            pidx = (pidx + 1) % (RING - 1);
            off += len;
        }
        let mut r = Rec::default();
        h2c_pidx(&mut r, Q_BASE_PF, qid, pidx, false);
        qd.apply(h, &r).await?;
        h.wait_msi(5, TIMEOUT).await?;
        let nbuf = (total as u64).div_ceil(4096).max(1);
        let ent = u64::from_le_bytes(h.host_mem_read(cmpt_ring + 8 * u64::from(cidx), 8).try_into().unwrap());
        h.check(ent >> 3 & 1 == 1 && ent >> 4 & 0xffff == total as u64 && ent >> 1 & 1 == 1, &format!("packet {k}: completion entry {ent:#x} for {total} bytes"));
        let mut got = Vec::new();
        for b in 0..nbuf {
            got.extend(h.host_mem_read(0x70_0000 + 0x1000 * (used + b), (total - got.len()).min(4096)));
        }
        h.check(got == data, &format!("packet {k}: {total} bytes, two bypass descriptors in, buffers from the user logic out"));
        // the H2C status writeback: only the sdi (second) descriptor makes one, with the cidx the user echoed (the ring index after it)
        let wb = u64::from_le_bytes(h.host_mem_read(h2c_ring + 16 * u64::from(RING - 1), 8).try_into().unwrap());
        h.check(wb >> 16 & 0xffff == u64::from(pidx), &format!("packet {k}: H2C status writeback {wb:#x}, echoed cidx must be {pidx}"));
        used += nbuf;
        cidx = (cidx + 1) % (RING - 1);
        let mut r = Rec::default();
        cmpt_cidx(&mut r, Q_BASE_PF, qid, cidx, true, true, 1, 0, 0);
        qd.apply(h, &r).await?;
    }
    Ok(())
}

/// Queues in parallel: four MM queues in each direction and two stream queues, every doorbell rung before any transfer is waited for.
/// Phase 1: 4 x 3 H2C MM descriptors (6000, 2500 and 77 bytes each, odd host and AXI offsets) and one packet on each of two stream
/// queues (loopback: the user logic returns it on the C2H stream of the same queue with a completion entry) move at once; phase 2:
/// the four C2H MM queues read the user memory back at once. Every byte is compared. `mm` / `st` select the interfaces the instance has
/// (an MM-only or ST-only IP runs only its half).
async fn qdma_multi(h: &mut Host, mm: bool, st: bool) -> Result<(), String> {
    let q = Qd::setup(h).await?;
    qdma_multi_with(h, &q, mm, st).await
}

async fn qdma_multi_with(h: &mut Host, q: &Qd, mm: bool, st: bool) -> Result<(), String> {
    let nmm: u32 = if mm { 4 } else { 0 };
    let nst: u32 = if st { 2 } else { 0 };
    let lens = [6000usize, 2500, 77];
    let uoff = [0u64, 0x1800, 0x2200];
    let h2c_ring = |k: u32| 0x10_0000u64 + 0x1000 * u64::from(k);
    let c2h_ring = |k: u32| 0x20_0000u64 + 0x1000 * u64::from(k);
    let st_h2c_ring = |j: u32| 0x11_0000u64 + 0x1000 * u64::from(j);
    let st_c2h_ring = |j: u32| 0x21_0000u64 + 0x1000 * u64::from(j);
    let st_cmpt_ring = |j: u32| 0x31_0000u64 + 0x1000 * u64::from(j);
    let st_buf = |j: u32, i: u64| 0x90_0000u64 + 0x10_0000 * u64::from(j) + 0x1000 * i;
    let st_lens = [1500usize, 4200];
    let mut r = Rec::default();
    for v in 8..16u32 {
        msix_entry(&mut r, MSIX_PF, v, MSI_ADDR, u32::from(MSI_DATA) | v);
    }
    for k in 0..nmm {
        mm_queue(k, false, h2c_ring(k), true, u64::from(1 + k)).enable(&mut r); // vectors 1..4
        mm_queue(k, true, c2h_ring(k), true, u64::from(8 + k)).enable(&mut r); // vectors 8..11
    }
    for j in 0..nst {
        let qid = 8 + j;
        Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: st_h2c_ring(j), dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() }.enable(&mut r);
        Queue { qid, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: st_c2h_ring(j), dsc_sz: 0, fcrd: false, ..Default::default() }.enable(&mut r);
        let cc = CmptCfg { qid, func: 0, ring_idx: 0, base: st_cmpt_ring(j), desc_size: 0, trig: 1, en_int: true, en_stat: true, vec: u64::from(5 + j), aggr: false, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
        c2h_st_extras(&mut r, qid, 3, &cc);
    }
    q.apply(h, &r).await?;
    for j in 0..nst {
        for i in 0..16u64 {
            h.host_mem_write(st_c2h_ring(j) + 8 * i, &st_buf(j, i).to_le_bytes());
        }
    }
    let mut r = Rec::default();
    for j in 0..nst {
        c2h_pidx(&mut r, Q_BASE_PF, 8 + j, 16, false);
        cmpt_cidx(&mut r, Q_BASE_PF, 8 + j, 0, true, true, 1, 0, 0);
    }
    q.apply(h, &r).await?;
    // phase 1 data and descriptors
    let mut want = Vec::new();
    for k in 0..nmm {
        for (i, len) in lens.iter().enumerate() {
            let src = 0x40_0000 + 0x1_0000 * u64::from(k) + 0x4000 * i as u64 + 1 + 2 * i as u64;
            let uaddr = 0x4000 * u64::from(k) + uoff[i] + 3 * i as u64;
            let data = pattern(300 + 10 * u64::from(k) + i as u64, *len);
            h.host_mem_write(src, &data);
            h.host_mem_write(h2c_ring(k) + 32 * i as u64, &mm_desc(src, *len as u32, uaddr));
            want.push((k, i, uaddr, data));
        }
    }
    let mut st_want = Vec::new();
    for j in 0..nst {
        let len = st_lens[j as usize];
        let data = pattern(500 + u64::from(j), len);
        let src = 0x50_0000 + 0x1_0000 * u64::from(j);
        h.host_mem_write(src, &data);
        let mut d = [0u8; 16];
        d[0..4].copy_from_slice(&(0x2000 + j).to_le_bytes());
        d[4..6].copy_from_slice(&(len as u16).to_le_bytes());
        d[8..16].copy_from_slice(&src.to_le_bytes());
        h.host_mem_write(st_h2c_ring(j), &d);
        st_want.push(data);
    }
    // every doorbell back to back
    let mut r = Rec::default();
    for k in 0..nmm {
        h2c_pidx(&mut r, Q_BASE_PF, k, 3, true);
    }
    for j in 0..nst {
        h2c_pidx(&mut r, Q_BASE_PF, 8 + j, 1, false);
    }
    q.apply(h, &r).await?;
    for k in 0..nmm {
        h.wait_msi(1 + k, TIMEOUT).await?;
        let wb = u64::from_le_bytes(h.host_mem_read(h2c_ring(k) + 32 * u64::from(RING - 1), 8).try_into().unwrap());
        h.check(wb >> 16 & 0xffff == 3 && wb & 3 == 0, &format!("H2C queue {k}: status writeback {wb:#x}"));
    }
    for j in 0..nst {
        h.wait_msi(5 + j, TIMEOUT).await?;
        let len = st_lens[j as usize];
        let ent = u64::from_le_bytes(h.host_mem_read(st_cmpt_ring(j), 8).try_into().unwrap());
        h.check(ent >> 3 & 1 == 1 && ent >> 4 & 0xffff == len as u64, &format!("stream queue {}: completion entry {ent:#x} for {len} bytes", 8 + j));
        let mut got = Vec::new();
        for b in 0..(len as u64).div_ceil(4096) {
            got.extend(h.host_mem_read(st_buf(j, b), (len - got.len()).min(4096)));
        }
        h.check(got == st_want[j as usize], &format!("stream queue {}: {len} bytes through the loopback", 8 + j));
    }
    if !mm {
        return Ok(());
    }
    // phase 2: all four C2H MM queues at once, from the user memory the H2C queues filled
    let mut r = Rec::default();
    for k in 0..nmm {
        for (i, len) in lens.iter().enumerate() {
            let uaddr = 0x4000 * u64::from(k) + uoff[i] + 3 * i as u64;
            let dst = 0x80_0000 + 0x1_0000 * u64::from(k) + 0x4000 * i as u64 + 5;
            h.host_mem_write(c2h_ring(k) + 32 * i as u64, &mm_desc(uaddr, *len as u32, dst));
        }
        c2h_pidx(&mut r, Q_BASE_PF, k, 3, true);
    }
    q.apply(h, &r).await?;
    for k in 0..nmm {
        h.wait_msi(8 + k, TIMEOUT).await?;
    }
    for (k, i, _, data) in &want {
        let dst = 0x80_0000 + 0x1_0000 * u64::from(*k) + 0x4000 * *i as u64 + 5;
        let back = h.host_mem_read(dst, data.len());
        h.check(back == *data, &format!("MM queue {k} descriptor {i}: {} bytes host -> user memory -> host", data.len()));
    }
    Ok(())
}

/// Packet lengths of the C2H burst: the user logic of `qdma_c2h_burst` sends, for every length in turn, one packet to each of the queues
/// 4..7 with the data `pattern(burst_seed(qid, k), BURST_LENS[k])`, back to back, as soon as it sees the first H2C packet.
pub const BURST_LENS: [usize; 6] = [64, 700, 1500, 33, 2100, 512];

pub fn burst_seed(qid: u16, k: usize) -> u64 {
    77 + u64::from(qid) * 10 + k as u64
}

/// Four C2H stream queues receive 24 packets back to back (the engines carry several at a time): every byte is in its buffer, every
/// completion entry in its ring, per queue in order.
async fn qdma_c2h_burst(h: &mut Host) -> Result<(), String> {
    let q = Qd::setup(h).await?;
    let c2h_ring = |qid: u32| 0x21_0000u64 + 0x1000 * u64::from(qid - 4);
    let cmpt_ring = |qid: u32| 0x31_0000u64 + 0x1000 * u64::from(qid - 4);
    let buf = |qid: u32, i: u64| 0xa0_0000u64 + 0x10_0000 * u64::from(qid - 4) + 0x200 * i;
    let mut r = Rec::default();
    Queue { qid: 2, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: 0x11_0000, dsc_sz: 1, wbk: false, ..Default::default() }.enable(&mut r);
    for qid in 4..8u32 {
        Queue { qid, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: c2h_ring(qid), dsc_sz: 0, fcrd: false, ..Default::default() }.enable(&mut r);
        let cc = CmptCfg { qid, func: 0, ring_idx: 0, base: cmpt_ring(qid), desc_size: 0, trig: 1, en_int: false, en_stat: false, vec: 5, aggr: false, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
        c2h_st_extras(&mut r, qid, 1, &cc); // 512 B buffers
    }
    q.apply(h, &r).await?;
    let mut r = Rec::default();
    for qid in 4..8u32 {
        for i in 0..40u64 {
            h.host_mem_write(c2h_ring(qid) + 8 * i, &buf(qid, i).to_le_bytes());
        }
        c2h_pidx(&mut r, Q_BASE_PF, qid, 40, false);
        cmpt_cidx(&mut r, Q_BASE_PF, qid, 0, false, false, 1, 0, 0);
    }
    q.apply(h, &r).await?;
    // the go signal: one small H2C packet (the user logic starts its burst when it sees it)
    h.host_mem_write(0x50_0000, &pattern(1, 8));
    let mut d = [0u8; 16];
    d[4..6].copy_from_slice(&8u16.to_le_bytes());
    d[8..16].copy_from_slice(&0x50_0000u64.to_le_bytes());
    h.host_mem_write(0x11_0000, &d);
    let mut r = Rec::default();
    h2c_pidx(&mut r, Q_BASE_PF, 2, 1, false);
    q.apply(h, &r).await?;
    let n = BURST_LENS.len() as u64;
    h.wait_until("the last completion entry of every queue", |h| (4..8u32).all(|qid| h.host_mem_read(cmpt_ring(qid) + 8 * (n - 1), 8)[0] & 2 != 0)).await?;
    for qid in 4..8u32 {
        let mut used = 0u64;
        for (k, len) in BURST_LENS.iter().enumerate() {
            let ent = u64::from_le_bytes(h.host_mem_read(cmpt_ring(qid) + 8 * k as u64, 8).try_into().unwrap());
            h.check(ent >> 1 & 1 == 1 && ent >> 4 & 0xffff == *len as u64, &format!("queue {qid} packet {k}: completion entry {ent:#x} for {len} bytes"));
            let data = pattern(burst_seed(qid as u16, k), *len);
            let mut got = Vec::new();
            for b in 0..(*len as u64).div_ceil(512) {
                got.extend(h.host_mem_read(buf(qid, used + b), (*len - got.len()).min(512)));
            }
            h.check(got == data, &format!("queue {qid} packet {k}: {len} bytes in the buffers"));
            used += (*len as u64).div_ceil(512);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------------------------------------
// BAR2: the AXI4-Lite register block of the reference user design (rtl/qdma_ref/qdma_user.sv), and what the DMA made the design do.

const AX_ID: u64 = 0x000;
const AX_CFG: u64 = 0x004;
const AX_SCRATCH: u64 = 0x010;
const AX_ST_PKTS: u64 = 0x040;
const AX_ST_QMAX: u64 = 0x044;
const AX_WR_BURSTS: u64 = 0x050;
const AX_WR_MAX: u64 = 0x054;
const AX_WR_OOO: u64 = 0x058;
const AX_RD_BURSTS: u64 = 0x05c;
const AX_RD_MAX: u64 = 0x060;
const AX_RD_OOO: u64 = 0x064;
const AX_RD_ILV: u64 = 0x068;
const AX_CLEAR: u64 = 0x07c;

async fn lrd(h: &mut Host, q: &Qd, off: u64) -> Result<u32, String> {
    let v = h.mem_read(q.lite + off, 4).await?;
    Ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
}

/// Six packets on each of two stream queues (10 and 11) behind one doorbell each: the user logic stores them as they come and sends
/// them back to back, so several C2H packets are in flight in the DMA; every byte and every completion entry is compared.
async fn st_pipe(h: &mut Host, q: &Qd) -> Result<(), String> {
    const LENS: [usize; 6] = [1500, 64, 4000, 33, 2500, 700];
    let h2c_ring = |j: u32| 0x12_0000u64 + 0x1000 * u64::from(j);
    let c2h_ring = |j: u32| 0x22_0000u64 + 0x1000 * u64::from(j);
    let cmpt_ring = |j: u32| 0x32_0000u64 + 0x1000 * u64::from(j);
    let buf = |j: u32, i: u64| 0xb0_0000u64 + 0x10_0000 * u64::from(j) + 0x1000 * i;
    let src = |j: u32, i: u64| 0x60_0000u64 + 0x10_0000 * u64::from(j) + 0x1000 * i;
    let lens = |j: u32, i: usize| LENS[(i + 3 * j as usize) % LENS.len()];
    let mut r = Rec::default();
    for j in 0..2u32 {
        let qid = 10 + j;
        Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: h2c_ring(j), dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() }.enable(&mut r);
        Queue { qid, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: c2h_ring(j), dsc_sz: 0, fcrd: false, ..Default::default() }.enable(&mut r);
        let cc = CmptCfg { qid, func: 0, ring_idx: 0, base: cmpt_ring(j), desc_size: 0, trig: 1, en_int: false, en_stat: false, vec: 5, aggr: false, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
        c2h_st_extras(&mut r, qid, 3, &cc); // 4096 B buffers
    }
    q.apply(h, &r).await?;
    let mut r = Rec::default();
    for j in 0..2u32 {
        for i in 0..16u64 {
            h.host_mem_write(c2h_ring(j) + 8 * i, &buf(j, i).to_le_bytes());
        }
        c2h_pidx(&mut r, Q_BASE_PF, 10 + j, 16, false);
        cmpt_cidx(&mut r, Q_BASE_PF, 10 + j, 0, false, false, 1, 0, 0);
    }
    q.apply(h, &r).await?;
    for j in 0..2u32 {
        for i in 0..LENS.len() {
            let len = lens(j, i);
            h.host_mem_write(src(j, i as u64), &pattern(900 + 10 * u64::from(j) + i as u64, len));
            let mut d = [0u8; 16];
            d[0..4].copy_from_slice(&(0x3000 + i as u32).to_le_bytes());
            d[4..6].copy_from_slice(&(len as u16).to_le_bytes());
            d[8..16].copy_from_slice(&src(j, i as u64).to_le_bytes());
            h.host_mem_write(h2c_ring(j) + 16 * i as u64, &d);
        }
    }
    let mut r = Rec::default();
    for j in 0..2u32 {
        h2c_pidx(&mut r, Q_BASE_PF, 10 + j, LENS.len() as u32, false);
    }
    q.apply(h, &r).await?;
    let n = LENS.len() as u64;
    h.wait_until("the last completion entry of both pipe queues", |h| (0..2u32).all(|j| h.host_mem_read(cmpt_ring(j) + 8 * (n - 1), 8)[0] & 2 != 0)).await?;
    for j in 0..2u32 {
        for i in 0..LENS.len() {
            let len = lens(j, i);
            let ent = u64::from_le_bytes(h.host_mem_read(cmpt_ring(j) + 8 * i as u64, 8).try_into().unwrap());
            h.check(ent >> 1 & 1 == 1 && ent >> 4 & 0xffff == len as u64, &format!("pipe queue {} packet {i}: completion entry {ent:#x} for {len} bytes", 10 + j));
            let got = h.host_mem_read(buf(j, i as u64), len);
            h.check(got == pattern(900 + 10 * u64::from(j) + i as u64, len), &format!("pipe queue {} packet {i}: {len} bytes through the loopback", 10 + j));
        }
    }
    Ok(())
}

/// The AXI4-Lite register block through BAR2 (identification, scratch words with byte strobes, a burst read, read-only registers, an
/// unmapped address answered SLVERR -> a Completer Abort completion), then a multi-queue workload and the counters of what the user
/// logic saw: several write / read bursts open at once, out-of-order write responses, interleaved read data, several packets held in
/// the stream loopback.
async fn qdma_axil(h: &mut Host) -> Result<(), String> {
    let q = Qd::setup(h).await?;
    let id = lrd(h, &q, AX_ID).await?;
    h.check(id == 0x0d3a_0001, &format!("AXI4-Lite ID {id:#x}"));
    let cfg = lrd(h, &q, AX_CFG).await?;
    let (has_st, has_mm) = (cfg >> 31 & 1 == 1, cfg >> 30 & 1 == 1);
    h.check(matches!(cfg & 0xffff, 128 | 256 | 512) && cfg >> 16 & 0x3fff == 0, &format!("AXI4-Lite CFG {cfg:#x}"));
    // scratch words: whole words, then a byte and a halfword through the strobes
    for k in 0..8u64 {
        h.mem_write(q.lite + AX_SCRATCH + 4 * k, &(0x1111_1111u32 * (k as u32 + 1)).to_le_bytes()).await?;
    }
    h.mem_write(q.lite + AX_SCRATCH + 1, &[0xab]).await?;
    h.mem_write(q.lite + AX_SCRATCH + 4 * 7 + 2, &[0xcd, 0xef]).await?;
    let all = h.mem_read(q.lite + AX_SCRATCH, 32).await?;
    let w = |k: usize| u32::from_le_bytes(all[4 * k..4 * k + 4].try_into().unwrap());
    h.check(w(0) == 0x1111_ab11 && w(1) == 0x2222_2222 && w(6) == 0x7777_7777 && w(7) == 0xefcd_8888, &format!("scratch words and strobes {all:02x?}"));
    // read-only registers ignore writes (answered SLVERR, which a posted write cannot report)
    h.mem_write(q.lite + AX_ID, &0xffff_ffffu32.to_le_bytes()).await?;
    let id2 = lrd(h, &q, AX_ID).await?;
    h.check(id2 == 0x0d3a_0001, &format!("ID is read-only: {id2:#x}"));
    // an unmapped read: SLVERR on the AXI4-Lite read channel -> Completer Abort completion
    let e = h.mem_read(q.lite + 0x200, 4).await;
    h.check(matches!(&e, Err(m) if m.contains("completion status 0x4")), &format!("unmapped AXI4-Lite read is a Completer Abort: {e:?}"));
    // the workload
    h.mem_write(q.lite + AX_CLEAR, &1u32.to_le_bytes()).await?;
    for off in [AX_ST_PKTS, AX_WR_BURSTS, AX_RD_BURSTS, AX_WR_MAX, AX_RD_MAX] {
        let v = lrd(h, &q, off).await?;
        h.check(v == 0, &format!("counter {off:#x} cleared: {v}"));
    }
    qdma_multi_with(h, &q, has_mm, has_st).await?;
    let mut npk = if has_st { 2u32 } else { 0 };
    if has_st {
        st_pipe(h, &q).await?;
        npk += 12;
    }
    let mut c = std::collections::BTreeMap::new();
    for (n, off) in [("st_pkts", AX_ST_PKTS), ("st_qmax", AX_ST_QMAX), ("wr_bursts", AX_WR_BURSTS), ("wr_max", AX_WR_MAX), ("wr_ooo", AX_WR_OOO), ("rd_bursts", AX_RD_BURSTS), ("rd_max", AX_RD_MAX), ("rd_ooo", AX_RD_OOO), ("rd_ilv", AX_RD_ILV)] {
        c.insert(n, lrd(h, &q, off).await?);
    }
    h.print(&format!("PCIE4: qdma user logic: {c:?}"));
    if has_st {
        h.check(c["st_pkts"] == npk, &format!("{npk} packets looped back, counter {}", c["st_pkts"]));
        h.check(c["st_qmax"] >= 2, &format!("the stream loopback held {} packets at once", c["st_qmax"]));
    }
    if has_mm {
        h.check(c["wr_bursts"] >= 12 && c["rd_bursts"] >= 12, &format!("MM bursts: {} writes, {} reads", c["wr_bursts"], c["rd_bursts"]));
        h.check(c["wr_max"] >= 2 && c["rd_max"] >= 2, &format!("several bursts open at once: {} writes, {} reads", c["wr_max"], c["rd_max"]));
        h.check(c["wr_ooo"] >= 1, &format!("write responses out of order: {}", c["wr_ooo"]));
        h.check(c["rd_ilv"] >= 1, &format!("interleaved read beats: {}", c["rd_ilv"]));
    }
    Ok(())
}
