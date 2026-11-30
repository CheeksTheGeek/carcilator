// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs of the function-aware reference application (`rtl/ptile_ref_sr`): SR-IOV with PFs and VFs, each function with its own BAR0
//! and register window (the register map of `programs.rs`: `SRC_LO SRC_HI LEN DST CTRL STATUS IRQ_CTRL IRQ_STATUS` at BAR0 + 0xF000).
//!
//! * `ptile_sriov`: PF0, PF1 (when the configuration has it) and two enabled VFs: configuration of the VFs, BAR traffic isolated per
//!   function, a DMA and an interrupt on every function (MSI on a PF, MSI-X on all, the VFs' own tables), concurrent GOs, a function-level
//!   reset of a VF and of PF1.
//! * `ptile_vf_flr`: the VF FLR alone (the short program of the FLR fault runs).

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

pub const NAMES: &[&str] = &["ptile_sriov", "ptile_vf_flr"];

/// Register the programs with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    register("ptile_sriov", sriov_entry as ExtraFn);
    register("ptile_vf_flr", vf_flr_entry as ExtraFn);
}

/// One function of the run: its index (names its host memory region and MSI-X messages), function number, BAR0 and MSI-X table.
#[derive(Clone, Copy, Debug)]
struct Fun {
    idx: u64,
    func: u8,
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
async fn sriov_functions(h: &mut Host, nvf: u16) -> Result<(Vec<Fun>, Vec<u8>), String> {
    let en0 = h.enumerate().await?;
    let tbl = |en: &Enumerated| en.msix.map_or(0, |m| m.3);
    let mut v = vec![Fun { idx: 0, func: 0, bar: en0.bars[0].0, tbl: tbl(&en0), label: "PF0" }];
    let mut fnums = vec![0u8];
    if let Ok(en1) = h.enumerate_fn(1).await {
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
    h.check(id & 0xffff == 0xffff && id >> 16 != 0xffff, &format!("VF0 device / vendor ID {id:#010x}: Vendor ID reads FFFF, the Device ID is the VF Device ID"));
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
