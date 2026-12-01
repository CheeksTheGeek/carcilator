// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs of the function-aware reference application (`rtl/ptile_ref_sr`): SR-IOV with PFs and VFs, each function with its own BAR0
//! and register window (the register map of `programs.rs`: `SRC_LO SRC_HI LEN DST CTRL STATUS IRQ_CTRL IRQ_STATUS` at BAR0 + 0xF000).
//!
//! * `ptile_sriov`: PF0, PF1 (when the configuration has it) and two enabled VFs: configuration of the VFs, BAR traffic isolated per
//!   function, a DMA and an interrupt on every function (MSI on a PF, MSI-X on all, the VFs' own tables), concurrent GOs, a function-level
//!   reset of a VF and of PF1.
//! * `ptile_vf_flr`: the VF FLR alone (the short program of the FLR fault runs).
//! * `ptile_cii` (a configuration with the CII): the application follows a VF's bus-master bit through the intercepted configuration writes, serves
//!   the Intel VSEC window (0xD00..) with data overrides, overrides a VF's Command write, and halts configuration requests.

use crate::programs::{le, rd32, REG, SRC};
use pcie4_carc::host::{Enumerated, Host, MSIX_ADDR, MSIX_DATA};
use pcie4_carc::programs::{pattern, register, ExtraFn};
use std::future::Future;
use std::pin::Pin;

type Fut<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn sriov_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(ptile_sriov(h))
}
fn vf_flr_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(ptile_vf_flr(h))
}
fn cii_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(ptile_cii(h))
}
fn scale_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(ptile_sriov_scale(h))
}
fn max_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(ptile_sriov_max(h))
}
fn intx_pf_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(ptile_intx_pf(h))
}

pub const NAMES: &[&str] = &["ptile_sriov", "ptile_vf_flr", "ptile_cii", "ptile_intx_pf", "ptile_sriov_scale", "ptile_sriov_max"];

/// Register the programs with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    register("ptile_sriov", sriov_entry as ExtraFn);
    register("ptile_vf_flr", vf_flr_entry as ExtraFn);
    register("ptile_cii", cii_entry as ExtraFn);
    register("ptile_intx_pf", intx_pf_entry as ExtraFn);
    register("ptile_sriov_scale", scale_entry as ExtraFn);
    register("ptile_sriov_max", max_entry as ExtraFn);
}

/// One function of the run: its index (names its host memory region and MSI-X messages), function number, BAR0 and MSI-X table.
#[derive(Clone, Copy, Debug)]
struct Fun {
    idx: u64,
    func: u16,
    bar: u64,
    tbl: u64,
    label: &'static str,
}

fn src_of(f: &Fun) -> u64 {
    SRC + 0x10_0000 * f.idx
}

/// A DMA run on function `f` with its own host memory (source at `src_of(f)`, the write-back after it).
async fn dma_f(h: &mut Host, f: &Fun, len: u32, dst: u32, irq_ctrl: u32) -> Result<u32, String> {
    h.mem_write(f.bar + REG + 20, &le(0xb)).await?;
    for (off, w) in [(0u64, src_of(f) as u32), (4, (src_of(f) >> 32) as u32), (8, len), (12, dst), (24, irq_ctrl), (16, 1)] {
        h.mem_write(f.bar + REG + off, &le(w)).await?;
    }
    poll_status(h, f).await
}

async fn poll_status(h: &mut Host, f: &Fun) -> Result<u32, String> {
    for _ in 0..4000 {
        let st = rd32(h, f.bar + REG + 20).await?;
        if st & 3 != 0 {
            return Ok(st);
        }
        h.idle(50).await;
    }
    Err(format!("{}: the DMA run never completed", f.label))
}

/// MSI-X: the function's own table with a message of its own per vector (a host memory region per function).
async fn msix_setup(h: &mut Host, f: &Fun, vectors: u64) -> Result<(), String> {
    for v in 0..vectors {
        let a = MSIX_ADDR + 0x4000 * f.idx + 0x40 * v;
        for (k, w) in [a as u32, (a >> 32) as u32, MSIX_DATA | (f.idx as u32) << 8 | v as u32, 0].into_iter().enumerate() {
            h.mem_write(f.bar + f.tbl + 16 * v + 4 * k as u64, &le(w)).await?;
        }
    }
    Ok(())
}

async fn msix_check(h: &mut Host, f: &Fun, v: u64) -> Result<(), String> {
    let (a, d) = (MSIX_ADDR + 0x4000 * f.idx + 0x40 * v, MSIX_DATA | (f.idx as u32) << 8 | v as u32);
    h.wait_until(&format!("{}: the message of MSI-X vector {v}", f.label), move |h| h.host_mem_read(a, 4) == d.to_le_bytes()).await
}

/// PIO + DMA + interrupt on one function, data checked in its own BAR0 and in the write-back; returns once the interrupt arrived.
async fn exercise(h: &mut Host, f: &Fun, seed: u64, msi: bool) -> Result<(), String> {
    let pat = pattern(seed, 512);
    h.mem_write(f.bar + 0x800, &pat).await?;
    let got = h.mem_read(f.bar + 0x800, 512).await?;
    h.check(got == pat, &format!("{}: BAR0 write/read-back", f.label));
    h.host_mem_write(src_of(f), &pattern(seed ^ 0x5a5a, 1024));
    let _ = h.pending_msis();
    let irq = if msi { 0 } else { 1 | 3 << 8 };
    let st = dma_f(h, f, 1024, 0x2000, irq).await?;
    h.check(st & 0xb == 1, &format!("{}: DMA STATUS {st:#x} (want DONE only)", f.label));
    if msi {
        h.wait_msi(0, 4_000_000).await?;
    } else {
        msix_check(h, f, 3).await?;
    }
    let src = h.host_mem_read(src_of(f), 1024);
    h.check(h.host_mem_read(src_of(f) + 1024, 1024) == src, &format!("{}: write-back of the 1 KiB read", f.label));
    let bar = h.mem_read(f.bar + 0x2000, 1024).await?;
    h.check(bar == src, &format!("{}: BAR0 contents after the DMA", f.label));
    Ok(())
}

/// The functions of the configuration: PF0, PF1 (when it exists) and the first `nvf` VFs of PF0.
async fn sriov_functions(h: &mut Host, nvf: u16) -> Result<(Vec<Fun>, Vec<u16>), String> {
    let en0 = h.enumerate().await?;
    let tbl = |en: &Enumerated| en.msix.map_or(0, |m| m.3);
    let mut v = vec![Fun { idx: 0, func: 0, bar: en0.bars[0].0, tbl: tbl(&en0), label: "PF0" }];
    let mut fnums = vec![0u16];
    if let Ok(en1) = h.enumerate_fn(1u16).await {
        h.cfg_fn = 1;
        h.cfg_write(en1.msix.map_or(0xa0, |m| m.0), 0x8000 << 16, 0xc).await?;
        h.cfg_fn = 0;
        v.push(Fun { idx: 1, func: 1, bar: en1.bars[0].0, tbl: tbl(&en1), label: "PF1" });
        fnums.push(1);
    }
    let vfs = h.sriov_enable(0, nvf).await?;
    let names = ["VF0", "VF1", "VF2", "VF3"];
    for (k, vf) in vfs.iter().enumerate() {
        h.cfg_fn = vf.func;
        let ms = h.cfg_read(pcie4_carc::cfgspace::MSIX_CAP + 4).await?;
        h.cfg_fn = 0;
        v.push(Fun { idx: 2 + k as u64, func: vf.func, bar: vf.bars[0].0, tbl: u64::from(ms & !7), label: names[k.min(3)] });
        fnums.push(vf.func);
    }
    h.cfg_write(en0.msix.map_or(0xa0, |m| m.0), 0x8000 << 16, 0xc).await?;
    Ok((v, fnums))
}

/// SR-IOV: PF0, PF1 (if the configuration has it) and two enabled VFs of PF0, every function with its own BAR0 and register window. Config
/// space of the VFs (Vendor ID reads FFFF, the VF Device ID, BAR placement), BAR traffic isolated per function, a DMA and an interrupt per
/// function (MSI on PF0, MSI-X on the others: the VFs' own tables), concurrent GOs on several functions, then a function-level reset of a VF and
/// of PF1: the function's registers reset, BAR0 memory kept, the other functions untouched, the function usable again.
async fn ptile_sriov(h: &mut Host) -> Result<(), String> {
    let (funs, fnums) = sriov_functions(h, 2).await?;
    let vf0 = *funs.iter().find(|f| f.label == "VF0").ok_or("no VF0")?;
    let vf1 = *funs.iter().find(|f| f.label == "VF1").ok_or("no VF1")?;
    h.check(vf1.bar == vf0.bar + 0x10000, &format!("VF BAR0 of VF1 {:#x} follows VF0's {:#x} by the BAR size", vf1.bar, vf0.bar));
    h.cfg_fn = vf0.func;
    let id = h.cfg_read(0).await?;
    h.cfg_fn = 0;
    // PCIe Base 4.0+ 9.3.4.1.1 / 9.3.4.1.2: a VF's Vendor ID and Device ID both read FFFFh; the VF Device ID is in the PF's SR-IOV capability (+1Ah)
    h.check(id == 0xffff_ffff, &format!("VF0 device / vendor ID {id:#010x}: both read FFFFh"));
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
    h.check(matches!(vf_did, Some(d) if d != 0xffff), &format!("PF0 SR-IOV VF Device ID {vf_did:x?}"));
    // isolation of the BAR RAMs: the same offset in every BAR holds that function's own value
    for f in &funs {
        h.mem_write(f.bar + 0x100, &le(0xa000_0000 | f.idx as u32)).await?;
    }
    for f in &funs {
        let v = rd32(h, f.bar + 0x100).await?;
        h.check(v == 0xa000_0000 | f.idx as u32, &format!("{}: BAR0 offset 0x100 holds {v:#x}, its own value is {:#x}", f.label, 0xa000_0000 | f.idx as u32));
    }
    for f in &funs {
        msix_setup(h, f, 8).await?;
    }
    for (k, f) in funs.iter().enumerate() {
        exercise(h, f, 0x100 + k as u64, f.label == "PF0").await?;
    }
    // three functions start at once: the application's one DMA engine serves them in turn, every result right
    let trio = [funs[0], vf0, vf1];
    for f in &trio {
        h.mem_write(f.bar + REG + 20, &le(0xb)).await?;
        h.host_mem_write(src_of(f), &pattern(0x77 + f.idx, 512));
    }
    for f in &trio {
        for (off, w) in [(0u64, src_of(f) as u32), (4, 0), (8, 512), (12, 0x3000), (24, 1 | 5 << 8), (16, 1)] {
            h.mem_write(f.bar + REG + off, &le(w)).await?;
        }
    }
    for f in &trio {
        let st = poll_status(h, f).await?;
        h.check(st & 0xb == 1, &format!("{}: STATUS {st:#x} after three concurrent GOs", f.label));
        msix_check(h, f, 5).await?;
        let src = h.host_mem_read(src_of(f), 512);
        h.check(h.host_mem_read(src_of(f) + 512, 512) == src, &format!("{}: write-back of the concurrent run", f.label));
    }
    // FLR of VF0 through its own PCI Express capability: its registers reset, the others stay
    put(h, vf1.bar + REG + 8, 0x1234).await?;
    put(h, vf0.bar + REG + 8, 0x5678).await?;
    let n_flr = vf_flr(h, &vf0).await?;
    let (a, b, c) = (rd32(h, vf0.bar + REG + 8).await?, rd32(h, vf1.bar + REG + 8).await?, rd32(h, vf0.bar + 0x100).await?);
    h.check(a == 0, &format!("VF0 LEN after its FLR: {a:#x}"));
    h.check(b == 0x1234, &format!("VF1 LEN after VF0's FLR: {b:#x} (untouched)"));
    h.check(c == 0xa000_0002, &format!("VF0 BAR0 memory after its FLR: {c:#x} (kept)"));
    // the VF is usable again once the driver re-enables it
    vf_reenable(h, &vf0).await?;
    msix_setup(h, &vf0, 8).await?;
    exercise(h, &vf0, 0x321, false).await?;
    // FLR of PF1 (when there is one): its registers reset, PF0 and the VFs untouched
    if let Some(pf1) = funs.iter().find(|f| f.label == "PF1").copied() {
        put(h, pf1.bar + REG + 8, 0x4321).await?;
        put(h, funs[0].bar + REG + 8, 0x8765).await?;
        pf_flr(h, &pf1).await?;
        let (a, b) = (rd32(h, pf1.bar + REG + 8).await?, rd32(h, funs[0].bar + REG + 8).await?);
        h.check(a == 0, &format!("PF1 LEN after its FLR: {a:#x}"));
        h.check(b == 0x8765, &format!("PF0 LEN after PF1's FLR: {b:#x} (untouched)"));
    }
    h.print(&format!("PCIE4: ptile_sriov: {} functions ({fnums:?}): BAR isolation, DMA + interrupt on each, concurrent GOs, {n_flr} VF FLR, PF FLR", funs.len()));
    Ok(())
}

/// Legacy INTx of the PFs other than PF0 (R-tile `app_int_i[n]`, n >= 1): on every PF the configuration has beyond PF0 a DMA with the INTx interrupt
/// request sends an Assert_INTA whose requester ID is that PF's routing ID (and no other function's), clearing the source sends Deassert_INTA,
/// the PF's own Interrupt Disable bit gates the line (the other PFs unaffected) and clearing it re-sends the level.
async fn ptile_intx_pf(h: &mut Host) -> Result<(), String> {
    let en0 = h.enumerate().await?;
    h.host_mem_write(SRC, &pattern(0x17c, 4096));
    // the checker follows PF0's MSI enable for every PF (RT-IN-02): the driver of an INTx-only device leaves MSI off on PF0 too
    h.cfg_write(en0.msi_cap.ok_or("the endpoint has no MSI capability")?, 0, 0x4).await?;
    let mut n_pf = 0u16;
    for pf in 1..h.pf_count() {
        let en = h.enumerate_fn(u16::from(pf)).await?;
        n_pf += 1;
        // MSI and legacy interrupts are mutually exclusive (RT-IN-02): a driver using INTx leaves MSI disabled
        let mc = en.msi_cap.ok_or("the PF has no MSI capability")?;
        h.cfg_fn = u16::from(pf);
        h.cfg_write(mc, 0, 0x4).await?;
        h.cfg_fn = 0;
        let f = Fun { idx: u64::from(pf), func: u16::from(pf), bar: en.bars[0].0, tbl: 0, label: "PF" };
        h.host_mem_write(src_of(&f), &pattern(0x40 + u64::from(pf), 1024));
        let (first, n0) = (h.intx_log.len(), h.intx_rid_log.len());
        let st = dma_f(h, &f, 64, 0, 2).await?;
        h.check(st & 0xb == 1, &format!("PF{pf} INTx run: STATUS {st:#x} (want DONE only)"));
        h.wait_until("Assert_INTx of the PF", move |h| h.intx_log.len() > first).await?;
        h.check(h.intx_log[first..] == [(true, 0)], &format!("PF{pf}: INTx messages {:?}", &h.intx_log[first..]));
        h.check(h.intx_rid_log[n0..].iter().all(|r| r & 0xff == u16::from(pf)), &format!("PF{pf}: requester IDs of the message {:x?}", &h.intx_rid_log[n0..]));
        h.mem_write(f.bar + REG + 28, &le(1)).await?;
        h.wait_until("Deassert_INTx of the PF", move |h| h.intx_log.len() > first + 1).await?;
        h.check(h.intx_log[first..] == [(true, 0), (false, 0)], &format!("PF{pf}: INTx messages after the clear {:?}", &h.intx_log[first..]));
        // the PF's own Interrupt Disable: the interrupt is raised, no message; clearing the bit sends the level
        h.cfg_fn = u16::from(pf);
        let cmd = h.cfg_read(0x04).await? & 0xffff;
        h.cfg_write(0x04, cmd | 0x400, 0x3).await?;
        h.cfg_fn = 0;
        let st = dma_f(h, &f, 64, 0, 2).await?;
        h.check(st & 0xb == 1, &format!("PF{pf} INTx run with Interrupt Disable: STATUS {st:#x}"));
        let t0 = h.clocks();
        h.wait_until("a quiet interval", move |h| h.clocks() > t0 + 4000).await?;
        h.check(h.intx_log.len() == first + 2, &format!("PF{pf}: a message arrived while its Interrupt Disable was set: {:?}", &h.intx_log[first..]));
        h.cfg_fn = u16::from(pf);
        h.cfg_write(0x04, cmd & !0x400, 0x3).await?;
        h.cfg_fn = 0;
        h.wait_until("Assert_INTx after Interrupt Disable cleared", move |h| h.intx_log.len() > first + 2).await?;
        h.mem_write(f.bar + REG + 28, &le(1)).await?;
        h.wait_until("the last Deassert_INTx", move |h| h.intx_log.len() > first + 3).await?;
        h.check(h.intx_log[first + 2..] == [(true, 0), (false, 0)], &format!("PF{pf}: INTx messages {:?}", &h.intx_log[first..]));
        h.check(h.intx_rid_log[n0..].iter().all(|r| r & 0xff == u16::from(pf)), &format!("PF{pf}: requester IDs {:x?}", &h.intx_rid_log[n0..]));
    }
    h.check(n_pf >= 1, "the configuration has no PF beyond PF0");
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("no MSI during the INTx run ({extra:x?})"));
    h.print(&format!("PCIE4: ptile_intx_pf: {n_pf} PF(s) beyond PF0: Assert / Deassert with the PF's requester ID, Interrupt Disable gating per PF"));
    Ok(())
}

/// Function counts at scale (8 PFs, up to 248 VFs: every function number below 256): every PF's VFs are enabled, then the functions at the edges of the
/// 64-bit words of the FLR bookkeeping (function numbers 63 / 64, 127 / 128, 191 / 192, the last one) and the first and last VF of every PF are exercised:
/// BAR traffic isolated per function, a DMA and an MSI-X interrupt on each, the FLR of a VF below and of one above function 64 (its registers reset,
/// the neighbours untouched, the function usable again) and of PF 7 (its VFs included).
async fn ptile_sriov_scale(h: &mut Host) -> Result<(), String> {
    let counts = h.vf_counts();
    let pfs = h.pf_count();
    let en0 = h.enumerate().await?;
    let tbl = |en: &Enumerated| en.msix.map_or(0, |m| m.3);
    let mut funs = vec![Fun { idx: 0, func: 0, bar: en0.bars[0].0, tbl: tbl(&en0), label: "PF0" }];
    for pf in 1..pfs {
        let en = h.enumerate_fn(u16::from(pf)).await?;
        h.cfg_fn = u16::from(pf);
        h.cfg_write(en.msix.map_or(0xa0, |m| m.0), 0x8000 << 16, 0xc).await?;
        h.cfg_fn = 0;
        funs.push(Fun { idx: u64::from(pf), func: u16::from(pf), bar: en.bars[0].0, tbl: tbl(&en), label: "PF" });
    }
    h.cfg_write(en0.msix.map_or(0xa0, |m| m.0), 0x8000 << 16, 0xc).await?;
    // every VF of every PF, in the numbering of the core (VFs of PF 0 first)
    let mut vfs: Vec<(u8, u16, VfAt)> = Vec::new();
    for pf in 0..pfs {
        let n = counts[usize::from(pf)];
        if n == 0 {
            continue;
        }
        let list = h.sriov_enable(pf, n).await?;
        h.check(list.len() == usize::from(n), &format!("PF{pf}: {} VFs enabled, {n} asked", list.len()));
        for (k, v) in list.iter().enumerate() {
            vfs.push((pf, k as u16, VfAt { func: v.func, bar: v.bars[0].0 }));
        }
    }
    let total: usize = counts.iter().map(|c| usize::from(*c)).sum();
    h.check(vfs.len() == total, &format!("{} VFs enabled in all, {total} configured", vfs.len()));
    let nf = funs.len() + vfs.len();
    h.check(nf <= 256, &format!("{nf} functions"));
    // the probe set: the first and last VF of every PF, and the VFs at the edges of the 64-function words
    let mut pick: Vec<usize> = Vec::new();
    for pf in 0..pfs {
        let of: Vec<usize> = vfs.iter().enumerate().filter(|(_, v)| v.0 == pf).map(|(i, _)| i).collect();
        if let (Some(a), Some(b)) = (of.first(), of.last()) {
            pick.push(*a);
            pick.push(*b);
        }
    }
    for edge in [63u16, 64, 127, 128, 191, 192, 255] {
        if let Some(i) = vfs.iter().position(|v| v.2.func == edge) {
            pick.push(i);
        }
    }
    pick.sort_unstable();
    pick.dedup();
    let mut probe: Vec<Fun> = vec![funs[0], funs[usize::from(pfs) - 1]];
    for (n, i) in pick.iter().enumerate() {
        let v = &vfs[*i];
        probe.push(Fun { idx: 16 + n as u64, func: v.2.func, bar: v.2.bar, tbl: 0xe000, label: "VF" });
    }
    // the MSI-X table of a VF is in its BAR0 at the configured offset (VF_MSIX_TABLE_OFFSET)
    for f in &probe {
        h.mem_write(f.bar + 0x100, &le(0xa000_0000 | f.func as u32)).await?;
    }
    for f in &probe {
        let v = rd32(h, f.bar + 0x100).await?;
        h.check(v == 0xa000_0000 | f.func as u32, &format!("function {}: BAR0 offset 0x100 holds {v:#x}, its own value is {:#x}", f.func, 0xa000_0000 | f.func as u32));
    }
    for f in &probe {
        msix_setup(h, f, 8).await?;
        exercise(h, f, 0x200 + u64::from(f.func), false).await?;
    }
    // the VF FLR below and above function 64
    let low = *probe.iter().find(|f| f.label == "VF" && f.func < 64).ok_or("no probe VF below function 64")?;
    let high = *probe.iter().rev().find(|f| f.label == "VF" && f.func >= 64).ok_or("no probe VF from function 64")?;
    let mut n_flr = 0;
    for f in [low, high] {
        let other = if f.func == low.func { high } else { low };
        put(h, f.bar + REG + 8, 0x1111 + u32::from(f.func)).await?;
        put(h, other.bar + REG + 8, 0x2222 + u32::from(other.func)).await?;
        n_flr += vf_flr(h, &f).await?;
        let (a, b) = (rd32(h, f.bar + REG + 8).await?, rd32(h, other.bar + REG + 8).await?);
        h.check(a == 0, &format!("function {} LEN after its FLR: {a:#x}", f.func));
        h.check(b == 0x2222 + u32::from(other.func), &format!("function {} LEN after the FLR of function {}: {b:#x} (untouched)", other.func, f.func));
        vf_reenable(h, &f).await?;
        msix_setup(h, &f, 8).await?;
        exercise(h, &f, 0x321, false).await?;
    }
    // the FLR of the last PF takes its VFs along; the PF is usable again
    let last = funs[usize::from(pfs) - 1];
    put(h, last.bar + REG + 8, 0x4321).await?;
    pf_flr(h, &last).await?;
    let a = rd32(h, last.bar + REG + 8).await?;
    h.check(a == 0, &format!("PF{} LEN after its FLR: {a:#x}", last.func));
    h.print(&format!("PCIE4: ptile_sriov_scale: {pfs} PFs, {total} VFs ({nf} functions): {} functions exercised, {n_flr} VF FLR, PF FLR", probe.len()));
    Ok(())
}

/// The VFs of the 2048-VF configuration the function-aware application implements (`app_sparse_vfs` of `tools/rtile/samples/rtile_x8_sriov2k.json`:
/// `pf:vf`): both sides of the function offsets 255 / 256 (PF 0's VFs 247 and 248: function offsets 8 + 247 and 8 + 248, bus + 0 and bus + 1) and of 511 / 512,
/// the first and last VF of several PFs, and the very last VF of the device (function offset 2055, bus + 8).
const MAX_PROBES: [(u8, u16); 12] = [(0, 0), (0, 247), (0, 248), (0, 503), (0, 504), (0, 999), (1, 0), (1, 499), (3, 99), (5, 39), (7, 0), (7, 19)];

/// The device at the guide's maximum (8 PFs, 2048 VFs, function offsets up to 2055 on nine bus numbers): every PF enables all its VFs; every VF is touched
/// (Vendor ID / Device ID read FFFFh through its own 16-bit routing ID), a function beyond the last answers Unsupported Request, and the VFs the application
/// implements (`MAX_PROBES`) are exercised: BAR traffic isolated per function, a DMA and an MSI-X interrupt on each, then the FLR of a VF on a further bus
/// number (PF 0's VF 248, function offset 256) before the one on the captured bus below it (VF 247, 255), of the last VF of the device and of PF 7.
async fn ptile_sriov_max(h: &mut Host) -> Result<(), String> {
    let counts = h.vf_counts();
    let pfs = h.pf_count();
    let en0 = h.enumerate().await?;
    let tbl = |en: &Enumerated| en.msix.map_or(0, |m| m.3);
    let mut funs = vec![Fun { idx: 0, func: 0, bar: en0.bars[0].0, tbl: tbl(&en0), label: "PF0" }];
    for pf in 1..pfs {
        let en = h.enumerate_fn(u16::from(pf)).await?;
        h.cfg_fn = u16::from(pf);
        h.cfg_write(en.msix.map_or(0xa0, |m| m.0), 0x8000 << 16, 0xc).await?;
        h.cfg_fn = 0;
        funs.push(Fun { idx: u64::from(pf), func: u16::from(pf), bar: en.bars[0].0, tbl: tbl(&en), label: "PF" });
    }
    h.cfg_write(en0.msix.map_or(0xa0, |m| m.0), 0x8000 << 16, 0xc).await?;
    let mut vfs: Vec<(u8, u16, VfAt)> = Vec::new();
    for pf in 0..pfs {
        let n = counts[usize::from(pf)];
        if n == 0 {
            continue;
        }
        let list = h.sriov_enable_with(pf, n, &|k| MAX_PROBES.contains(&(pf, k as u16))).await?;
        h.check(list.len() == usize::from(n), &format!("PF{pf}: {} VFs enabled, {n} asked", list.len()));
        for (k, v) in list.iter().enumerate() {
            vfs.push((pf, k as u16, VfAt { func: v.func, bar: v.bars[0].0 }));
        }
    }
    let total: usize = counts.iter().map(|c| usize::from(*c)).sum();
    h.check(vfs.len() == total, &format!("{} VFs enabled in all, {total} configured", vfs.len()));
    let slots = if pfs > 4 { 8 } else { 4 };
    let last_fn = vfs.last().map_or(0, |v| v.2.func);
    h.check(usize::from(last_fn) + 1 == slots + total, &format!("the last VF is function offset {last_fn}"));
    // every VF answers through its own 16-bit routing ID
    let mut beyond = 0usize;
    for (_, _, v) in &vfs {
        h.cfg_fn = v.func;
        let id = h.cfg_read(0).await?;
        h.cfg_fn = 0;
        h.check(id == 0xffff_ffff, &format!("function offset {}: configuration DW0 {id:#010x} (a VF reads FFFFh)", v.func));
        beyond += usize::from(v.func > 255);
    }
    h.cfg_fn = last_fn + 1;
    let r = h.cfg_read(0).await;
    h.cfg_fn = 0;
    h.check(r.is_err(), &format!("function offset {} (beyond the last VF) is answered Unsupported Request", last_fn + 1));
    // the probes
    let mut probe: Vec<Fun> = vec![funs[0], funs[usize::from(pfs) - 1]];
    for (n, (pf, k)) in MAX_PROBES.iter().enumerate() {
        let v = vfs.iter().find(|v| v.0 == *pf && v.1 == *k).ok_or_else(|| format!("no VF {k} of PF{pf}"))?;
        probe.push(Fun { idx: 16 + n as u64, func: v.2.func, bar: v.2.bar, tbl: 0xe000, label: "VF" });
    }
    for f in &probe {
        h.mem_write(f.bar + 0x100, &le(0xa000_0000 | u32::from(f.func))).await?;
    }
    for f in &probe {
        let v = rd32(h, f.bar + 0x100).await?;
        h.check(v == 0xa000_0000 | u32::from(f.func), &format!("function offset {}: BAR0 offset 0x100 holds {v:#x}, its own value is {:#x}", f.func, 0xa000_0000 | u32::from(f.func)));
    }
    for f in &probe {
        msix_setup(h, f, 8).await?;
        exercise(h, f, 0x200 + u64::from(f.func), false).await?;
    }
    // the VF FLR on a further bus number first (function offset 256), then the one below it on the captured bus (255), then the last VF of the device
    let func_of = |pf: u8, k: u16| vfs.iter().find(|v| v.0 == pf && v.1 == k).map(|v| v.2.func);
    let by_func = |f: u16| probe.iter().find(|p| p.label == "VF" && p.func == f).copied();
    let hi = func_of(0, 248).and_then(by_func).ok_or("no probe VF 248 of PF0")?;
    let lo = func_of(0, 247).and_then(by_func).ok_or("no probe VF 247 of PF0")?;
    let end = func_of(7, 19).and_then(by_func).ok_or("no probe VF 19 of PF7")?;
    let mut n_flr = 0;
    for (f, other) in [(hi, lo), (lo, hi), (end, hi)] {
        put(h, f.bar + REG + 8, 0x1111 + u32::from(f.func)).await?;
        put(h, other.bar + REG + 8, 0x2222 + u32::from(other.func)).await?;
        n_flr += vf_flr(h, &f).await?;
        let (a, b) = (rd32(h, f.bar + REG + 8).await?, rd32(h, other.bar + REG + 8).await?);
        h.check(a == 0, &format!("function offset {} LEN after its FLR: {a:#x}", f.func));
        h.check(b == 0x2222 + u32::from(other.func), &format!("function offset {} LEN after the FLR of function {}: {b:#x} (untouched)", other.func, f.func));
        vf_reenable(h, &f).await?;
        msix_setup(h, &f, 8).await?;
        exercise(h, &f, 0x321, false).await?;
    }
    let lastpf = funs[usize::from(pfs) - 1];
    put(h, lastpf.bar + REG + 8, 0x4321).await?;
    pf_flr(h, &lastpf).await?;
    let a = rd32(h, lastpf.bar + REG + 8).await?;
    h.check(a == 0, &format!("PF{} LEN after its FLR: {a:#x}", lastpf.func));
    h.print(&format!(
        "PCIE4: ptile_sriov_max: {pfs} PFs, {total} VFs (function offsets up to {last_fn}, {beyond} VFs on further bus numbers): every VF touched, {} functions exercised, {n_flr} VF FLR, PF FLR",
        probe.len()
    ));
    Ok(())
}

/// A VF's function number and BAR0 (`ptile_sriov_scale`).
#[derive(Clone, Copy, Debug)]
pub struct VfAt {
    func: u16,
    bar: u64,
}

/// A register write the function has seen before the next step (a read behind the posted write: a driver does the same before it resets).
async fn put(h: &mut Host, addr: u64, v: u32) -> Result<(), String> {
    h.mem_write(addr, &le(v)).await?;
    let r = rd32(h, addr).await?;
    h.check(r == v, &format!("register at {addr:#x} reads {r:#x} after writing {v:#x}"));
    Ok(())
}

/// FLR of one VF through its Device Control register; waits until its configuration space is back at reset values. Returns 1.
async fn vf_flr(h: &mut Host, f: &Fun) -> Result<u32, String> {
    let dc = pcie4_carc::cfgspace::DEV_CTL;
    h.cfg_fn = f.func;
    let r = async {
        let cmd = h.cfg_read(0x04).await?;
        h.check(cmd & 4 != 0, &format!("{}: bus master set before the FLR ({cmd:#x})", f.label));
        h.cfg_write(dc, 1 << 15, 0b0010).await?;
        for _ in 0..2000 {
            if h.cfg_read(0x04).await? & 4 == 0 {
                return Ok(());
            }
            h.idle(20).await;
        }
        Err(format!("{}: the FLR never finished (the function's Command register was not reset)", f.label))
    }
    .await;
    h.cfg_fn = 0;
    r.map(|()| 1)
}

/// FLR of a PF 1.. ; the driver then brings it back (BAR0, memory space, bus master, MSI-X).
async fn pf_flr(h: &mut Host, f: &Fun) -> Result<(), String> {
    let dc = pcie4_carc::cfgspace::DEV_CTL;
    h.cfg_fn = f.func;
    let r = async {
        h.cfg_write(dc, 1 << 15, 0b0010).await?;
        for _ in 0..2000 {
            if h.cfg_read(0x04).await? & 4 == 0 {
                return Ok(());
            }
            h.idle(20).await;
        }
        Err(format!("{}: the FLR never finished", f.label))
    }
    .await;
    r?;
    h.cfg_write(0x10, f.bar as u32, 0xf).await?; // the FLR cleared the BAR register: the driver restores it
    h.cfg_write(0x04, 0x6, 0x3).await?;
    h.cfg_write(pcie4_carc::cfgspace::MSIX_CAP, 0x8000 << 16, 0xc).await?;
    h.cfg_fn = 0;
    Ok(())
}

async fn vf_reenable(h: &mut Host, f: &Fun) -> Result<(), String> {
    h.cfg_fn = f.func;
    h.cfg_write(0x04, 0x4, 0x3).await?;
    h.cfg_write(pcie4_carc::cfgspace::MSIX_CAP, 0x8000 << 16, 0xc).await?;
    h.cfg_fn = 0;
    Ok(())
}

/// The VF FLR alone (the short program of the FLR fault runs): enable two VFs, one FLR, the VF's registers back at reset values.
async fn ptile_vf_flr(h: &mut Host) -> Result<(), String> {
    let (funs, _) = sriov_functions(h, 2).await?;
    let vf0 = *funs.iter().find(|f| f.label == "VF0").ok_or("no VF0")?;
    put(h, vf0.bar + REG + 8, 0x55).await?;
    vf_flr(h, &vf0).await?;
    let a = rd32(h, vf0.bar + REG + 8).await?;
    h.check(a == 0, &format!("VF0 LEN after its FLR: {a:#x}"));
    h.print("PCIE4: ptile_vf_flr: one VF reset, its registers back at reset values");
    Ok(())
}

/// Write a VF's Command register (bus master bit) through its own configuration space; returns the register read back.
async fn vf_bme(h: &mut Host, f: &Fun, on: bool) -> Result<u32, String> {
    h.cfg_fn = f.func;
    let r = async {
        h.cfg_write(0x04, if on { 0x4 } else { 0 }, 0x3).await?;
        h.cfg_read(0x04).await
    }
    .await;
    h.cfg_fn = 0;
    r
}

/// A DMA run that must be refused: the application does not know a bus master (STATUS ERROR with code 0xD, no data moved).
async fn dma_refused(h: &mut Host, f: &Fun, what: &str) -> Result<(), String> {
    h.host_mem_write(src_of(f), &pattern(0xd0 + f.idx, 256));
    let st = dma_f(h, f, 256, 0x100, 0).await?;
    h.check(st & 2 != 0 && st >> 4 & 0xf == 0xd, &format!("{}: {what}: STATUS {st:#x} (want ERROR with code 0xD: no bus master)", f.label));
    h.mem_write(f.bar + REG + 20, &le(0xb)).await?;
    Ok(())
}

/// The configuration intercept interface end to end (run with `rtl/ptile_ref_sr` built with CII = 1).
async fn ptile_cii(h: &mut Host) -> Result<(), String> {
    let (funs, _) = sriov_functions(h, 2).await?;
    let vf0 = *funs.iter().find(|f| f.label == "VF0").ok_or("no VF0")?;
    let vf1 = *funs.iter().find(|f| f.label == "VF1").ok_or("no VF1")?;
    for f in [&vf0, &vf1] {
        msix_setup(h, f, 8).await?;
    }
    // (1) the application learned from the intercepted writes that the VFs are bus masters: a DMA with an MSI-X works
    exercise(h, &vf0, 0x40, false).await?;
    // (2) the host clears VF0's bus master bit: the application sees the write and refuses the next DMA; setting it again restores it
    let cmd = vf_bme(h, &vf0, false).await?;
    h.check(cmd & 4 == 0, &format!("VF0 Command {cmd:#x} after clearing bus master"));
    dma_refused(h, &vf0, "bus master cleared").await?;
    let cmd = vf_bme(h, &vf0, true).await?;
    h.check(cmd & 4 != 0, &format!("VF0 Command {cmd:#x} after setting bus master"));
    exercise(h, &vf0, 0x41, false).await?;
    // (3) the Intel VSEC window: reads return what the application holds (the override replaces the completion's data), writes reach it
    for (k, v) in [(2u32, 0xcafe_0001u32), (3, 0x1234_5678), (15, 0xffff_ffff)] {
        h.cfg_write(0xd00 + 4 * k, v, 0xf).await?;
    }
    for (k, v) in [(2u32, 0xcafe_0001u32), (3, 0x1234_5678), (15, 0xffff_ffff), (4, 0)] {
        let got = h.cfg_read(0xd00 + 4 * k).await?;
        h.check(got == v, &format!("VSEC register {k} reads {got:#x}, wrote {v:#x}"));
    }
    // (4) the application overrides a VF's Command write (BLOCK_BME): the controller stores the overridden data
    h.cfg_write(0xd00, 1, 0xf).await?;
    let cmd = vf_bme(h, &vf1, true).await?;
    h.check(cmd & 4 == 0, &format!("VF1 Command {cmd:#x}: the write of bus master was overridden to clear it"));
    dma_refused(h, &vf1, "bus master write overridden").await?;
    h.cfg_write(0xd00, 0, 0xf).await?;
    let cmd = vf_bme(h, &vf1, true).await?;
    h.check(cmd & 4 != 0, &format!("VF1 Command {cmd:#x} once the override is off"));
    exercise(h, &vf1, 0x42, false).await?;
    // (5) the application halts configuration requests: the same read takes longer by the halt
    let t0 = h.clocks();
    h.cfg_read(0).await?;
    let base = h.clocks() - t0;
    h.cfg_write(0xd04, 3000, 0xf).await?;
    let t1 = h.clocks();
    h.cfg_read(0).await?;
    let held = h.clocks() - t1;
    h.cfg_write(0xd04, 0, 0xf).await?;
    h.check(held > base + 1000, &format!("a configuration read takes {base} engine clocks, {held} while the application holds cii_halt_i for 3000 cycles"));
    h.print(&format!("PCIE4: ptile_cii: bus master followed through the CII, VSEC window, write override, halt ({base} -> {held} clocks)"));
    Ok(())
}
