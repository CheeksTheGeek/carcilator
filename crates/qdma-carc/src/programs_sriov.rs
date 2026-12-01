// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The multi-function host program of the qdma shell: PF1 and the SR-IOV VFs of PF0 (`docs/design/qdma-shell.md`, Q3).

use crate::ctx::*;
use crate::driver::*;
use crate::programs::{mm_desc, mm_queue, Qd, Rec, TIMEOUT};
use pcie4_carc::cfgspace::{DEV_CTL, MSIX_CAP};
use pcie4_carc::host::{Host, MSI_ADDR, MSI_DATA};
use pcie4_carc::programs::pattern;

/// Enable MSI-X in function `f`'s capability (configuration space access of the host, function `f`).
async fn enable_msix(h: &mut Host, f: u16) -> Result<(), String> {
    h.cfg_fn = f;
    let r = async {
        let ctl = h.cfg_read(MSIX_CAP).await? >> 16;
        h.cfg_write(MSIX_CAP, (ctl | 0x8000) << 16, 0xc).await
    }
    .await;
    h.cfg_fn = 0;
    r
}

/// The first four MSI-X vectors of a function's table: the host's message with the vector in the data.
async fn msix_table(h: &mut Host, q: &Qd, tbl: u32) -> Result<(), String> {
    let mut r = Rec::default();
    for v in 0..4u32 {
        msix_entry(&mut r, tbl, v, MSI_ADDR, u32::from(MSI_DATA) | v);
    }
    q.apply(h, &r).await
}

/// Where a function's queue registers are and which queues it uses.
struct Fq<'a> {
    /// The function's own BAR0 (its doorbells and mailbox are written through it).
    bar: &'a Qd,
    func: u32,
    /// Queue register space (PF: absolute queue numbers, VF: function-relative) and the queue index in it.
    base: u32,
    rel: u32,
    /// Absolute queue number of the H2C queue (the C2H queue is the next one).
    qid: u32,
}

/// One memory-mapped round trip of a function: H2C of `len` bytes to user memory at `uaddr`, then C2H back, every byte compared. The
/// context interface of PF0 (`pf0`) programs every function's queues, as the PF driver does for its VFs.
async fn mm_round(h: &mut Host, pf0: &Qd, f: &Fq<'_>, uaddr: u64, len: u32, vec: u64, host: u64) -> Result<(), String> {
    let (h2c_ring, c2h_ring) = (host, host + 0x1000);
    let mut r = Rec::default();
    for (c2h, ring, qid) in [(false, h2c_ring, f.qid), (true, c2h_ring, f.qid + 1)] {
        let mut q = mm_queue(qid, c2h, ring, true, vec);
        q.func = f.func;
        q.enable(&mut r);
    }
    pf0.apply(h, &r).await?;
    let data = pattern(u64::from(f.func) * 17 + 3, len as usize);
    h.host_mem_write(host + 0x2000, &data);
    h.host_mem_write(h2c_ring, &mm_desc(host + 0x2000, len, uaddr));
    let mut r = Rec::default();
    h2c_pidx(&mut r, f.base, f.rel, 1, true);
    f.bar.apply(h, &r).await?;
    h.wait_msi(vec as u32, TIMEOUT).await?;
    h.host_mem_write(c2h_ring, &mm_desc(uaddr, len, host + 0x4000));
    let mut r = Rec::default();
    c2h_pidx(&mut r, f.base, f.rel + 1, 1, true);
    f.bar.apply(h, &r).await?;
    h.wait_msi(vec as u32, TIMEOUT).await?;
    let back = h.host_mem_read(host + 0x4000, len as usize);
    h.check(back == data, &format!("function {}: {len} bytes through the user memory at {uaddr:#x}", f.func));
    Ok(())
}

/// The queue-enable bits of VF1's, VF0's and PF1's H2C queues (72, 64, 32).
async fn qens(h: &mut Host, q0: &Qd) -> Result<(u64, u64, u64), String> {
    Ok((q0.ctx(h, sel::SW_H2C, 72).await?.get(sw::QEN), q0.ctx(h, sel::SW_H2C, 64).await?.get(sw::QEN), q0.ctx(h, sel::SW_H2C, 32).await?.get(sw::QEN)))
}

/// Two PFs and the SR-IOV VFs of PF0: configuration of PF1 and the VFs (ARI function numbers, SR-IOV capability, BARs, MSI-X per
/// function), queues of PF1 and of the VFs, the VF <-> PF mailbox, FLR of one VF, and the interrupt-ring ownership rule (INTR-OWN).
pub async fn qdma_sriov(h: &mut Host) -> Result<(), String> {
    let q0 = Qd::setup(h).await?;
    // PF1: its own enumeration, device ID 0x913F (PG302: 903F, 913F, 923F, 933F)
    let en1 = h.enumerate_fn(1).await?;
    h.check(en1.vendor_id == 0x10ee && en1.device_id == 0x913f, &format!("PF1 id {:04x}:{:04x}", en1.vendor_id, en1.device_id));
    h.check(en1.bars[0].1 == 0x4_0000 && en1.bars[0].0 != q0.dma, &format!("PF1 BAR0 {:x?} (PF0 at {:#x})", en1.bars[0], q0.dma));
    let q1 = Qd { dma: en1.bars[0].0, lite: en1.bars[2].0 };
    enable_msix(h, 1).await?;
    // a function that does not exist answers with an Unsupported Request
    h.cfg_fn = 3;
    let ur = h.cfg_read(0).await;
    h.cfg_fn = 0;
    h.check(matches!(&ur, Err(m) if m.contains("completion status 1")), &format!("PF3 is not in this configuration: the configuration request is completed Unsupported Request ({ur:?})"));
    // the VFs of PF0: function numbers after the PFs (ARI)
    let vfs = h.sriov_enable(0, 2).await?;
    let nf = u32::from(vfs.first().map_or(0, |v| v.func));
    h.check(vfs.len() == 2 && vfs[1].func == vfs[0].func + 1 && nf >= 2, &format!("VF function numbers {:?}", vfs.iter().map(|v| v.func).collect::<Vec<_>>()));
    h.check(vfs[0].bars[0].1 == 0x8000 && vfs[1].bars[0].0 == vfs[0].bars[0].0 + 0x8000, &format!("VF BAR0 {:x?} / {:x?}", vfs[0].bars[0], vfs[1].bars[0]));
    h.cfg_fn = vfs[0].func;
    let vid = h.cfg_read(0).await?;
    h.cfg_fn = 0;
    // PCIe Base 4.0+ §9.3.4.1.1 / §9.3.4.1.2: a VF's Vendor ID and Device ID both read FFFFh; the VF Device ID comes
    // from the PF's SR-IOV capability (VF Device ID at +1Ah, §9.3.3.11)
    h.check(vid == 0xffff_ffff, &format!("VF0 device/vendor {vid:#x} (both read FFFFh)"));
    let (mut off, mut vf_did, mut guard) = (0x100u32, None, 0);
    while off != 0 && guard < 16 {
        let hd = h.cfg_read(off).await?;
        if hd & 0xffff == 0x0010 {
            vf_did = Some(h.cfg_read(off + 0x18).await? >> 16);
            break;
        }
        off = (hd >> 20) & 0xffc;
        guard += 1;
    }
    h.check(vf_did == Some(0xa03f), &format!("PF0 SR-IOV VF Device ID {vf_did:x?}"));
    let (v0, v1) = (Qd { dma: vfs[0].bars[0].0, lite: vfs[0].bars[2].0 }, Qd { dma: vfs[1].bars[0].0, lite: vfs[1].bars[2].0 });
    let (f0, f1) = (u32::from(vfs[0].func), u32::from(vfs[1].func));
    // function maps: PF0 queues 0..32 (by setup), PF1 32..48, VF0 64..72, VF1 72..80
    let mut r = Rec::default();
    fmap_set(&mut r, 1, 32, 16);
    fmap_set(&mut r, f0, 64, 8);
    fmap_set(&mut r, f1, 72, 8);
    q0.apply(h, &r).await?;
    msix_table(h, &q1, MSIX_PF).await?;
    msix_table(h, &v0, MSIX_VF).await?;
    msix_table(h, &v1, MSIX_VF).await?;
    // queues of PF1 (absolute queue numbers) and of both VFs (function-relative numbers in their own space)
    let pf1 = Fq { bar: &q1, func: 1, base: Q_BASE_PF, rel: 32, qid: 32 };
    let vf0 = Fq { bar: &v0, func: f0, base: Q_BASE_VF, rel: 0, qid: 64 };
    let vf1 = Fq { bar: &v1, func: f1, base: Q_BASE_VF, rel: 0, qid: 72 };
    mm_round(h, &q0, &pf1, 0x0100, 1500, 1, 0x100_0000).await?;
    mm_round(h, &q0, &vf0, 0x4000, 2000, 1, 0x200_0000).await?;
    mm_round(h, &q0, &vf1, 0x8000, 3000, 1, 0x300_0000).await?;
    // a VF cannot reach queues beyond its function map: VF0's relative queue 8
    let mut r = Rec::default();
    h2c_pidx(&mut r, Q_BASE_VF, 8, 1, false);
    v0.apply(h, &r).await?;
    let e = q0.rd(h, 0x264).await?;
    h.check(e >> 5 & 1 == 1, &format!("TRQ_ERR_STS {e:#x}: a VF access beyond its function map is logged (qid_range)"));
    q0.wr(h, 0x264, 1 << 5).await?; // write 1 to clear: the next check must see its own error
    let e = q0.rd(h, 0x264).await?;
    h.check(e >> 5 & 1 == 0, &format!("TRQ_ERR_STS {e:#x} cleared"));
    // mailbox: VF0 -> PF0, then PF0 -> VF0
    let mut r = Rec::default();
    for (i, w) in [0xc0de_0001u32, 0xc0de_0002].iter().enumerate() {
        r.wr(MBOX_VF + 0xc00 + 4 * i as u32, *w);
    }
    r.wr(MBOX_VF + 4, 1); // msg_send
    v0.apply(h, &r).await?;
    let st = q0.rd(h, MBOX_PF).await?;
    h.check(st & 1 == 1 && st >> 4 & 0xff == f0, &format!("PF0 mailbox status {st:#x}: message from function {f0}"));
    let m = (q0.rd(h, MBOX_PF + 0x800).await?, q0.rd(h, MBOX_PF + 0x804).await?);
    h.check(m == (0xc0de_0001, 0xc0de_0002), &format!("PF0 incoming message {m:x?}"));
    let mut r = Rec::default();
    r.wr(MBOX_PF + 4, 2); // msg_rcv of the VF's message
    r.wr(MBOX_PF + 0x0c, f0); // reply target = the VF
    r.wr(MBOX_PF + 0xc00, 0xfeed_0001); // PF outbox
    r.wr(MBOX_PF + 4, 1); // msg_send
    q0.apply(h, &r).await?;
    let st = v0.rd(h, MBOX_VF).await?;
    h.check(st & 1 == 1, &format!("VF0 mailbox status {st:#x}: reply from PF0"));
    let m = v0.rd(h, MBOX_VF + 0x800).await?;
    h.check(m == 0xfeed_0001, &format!("VF0 incoming message {m:#x}"));
    // interrupt-ring ownership: a ring owned by PF0 with an interrupt pending; VF0's INT_CIDX write must be dropped, PF0's must work
    let mut c = Ctx::default();
    c.set(intr::VALID, 1);
    c.set(intr::VEC, 3);
    c.set(intr::COLOR, 1);
    c.set(intr::BADDR_4K, 0x400_0000 >> 12);
    c.set(intr::PIDX, 1);
    c.set(intr::INT_ST, 1);
    c.set(intr::FUNC, 0);
    let mut r = Rec::default();
    ctx_op(&mut r, sel::INT_COAL, 2, op::CLR);
    ctx_write(&mut r, sel::INT_COAL, 2, &c);
    q0.apply(h, &r).await?;
    let mut r = Rec::default();
    int_cidx(&mut r, Q_BASE_VF, 0, 2, 1);
    v0.apply(h, &r).await?;
    let st = q0.ctx(h, sel::INT_COAL, 2).await?;
    h.check(st.get(intr::INT_ST) == 1, "INTR-OWN: the VF's INT_CIDX write to a PF0 ring was dropped (ISR state kept)");
    let e = q0.rd(h, 0x264).await?;
    h.check(e >> 5 & 1 == 1, &format!("TRQ_ERR_STS {e:#x}: the foreign INT_CIDX is logged"));
    let mut r = Rec::default();
    int_cidx(&mut r, Q_BASE_PF, 0, 2, 1);
    q0.apply(h, &r).await?;
    let st = q0.ctx(h, sel::INT_COAL, 2).await?;
    h.check(st.get(intr::INT_ST) == 0, "INTR-OWN: the owner's INT_CIDX write is accepted");
    // FLR of VF1 (Device Control bit 15 of its own configuration space): its queues and MSI-X state go, VF0 and PF1 keep theirs
    let before = qens(h, &q0).await?;
    h.check(before == (1, 1, 1), &format!("queue enables before the FLR {before:?}"));
    h.cfg_fn = vfs[1].func;
    h.cfg_write(DEV_CTL, 0x8000 | 0x2810, 0x3).await?;
    h.cfg_fn = 0;
    h.idle(400).await;
    let after = qens(h, &q0).await?;
    h.check(after == (0, 1, 1), &format!("queue enables after the FLR of VF1 {after:?}"));
    h.cfg_fn = vfs[1].func;
    let cmd = h.cfg_read(0x04).await?;
    h.cfg_fn = 0;
    h.check(cmd & 4 == 0, &format!("VF1 command {cmd:#x}: bus master cleared by the FLR"));
    // ... and the VF comes back: enable it again and move data
    h.cfg_fn = vfs[1].func;
    h.cfg_write(0x04, 0x4, 0x3).await?;
    h.cfg_fn = 0;
    enable_msix(h, vfs[1].func).await?;
    msix_table(h, &v1, MSIX_VF).await?;
    mm_round(h, &q0, &vf1, 0x8000, 700, 1, 0x300_0000).await?;
    Ok(())
}
