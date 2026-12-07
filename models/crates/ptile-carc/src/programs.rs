// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs for the Intel shells' reference applications (`rtl/ptile_ref`, `rtl/rtile_ref`), registered with the pcie4-carc
//! program table (`+PCIE4_HOST=<name>`): the interrupt and reset behaviour as a driver sees it, written against the register window at
//! BAR0 + 0xF000 (`SRC_LO SRC_HI LEN DST CTRL STATUS IRQ_CTRL IRQ_STATUS`; IRQ_CTRL bit 1 = INTx, bit 0 = MSI-X with the vector in
//! [15:8], neither = MSI with the vector in [23:16]).
//!
//! * `ptile_intx`: legacy interrupt: Assert_INTx when the application raises `app_int_i[0]`, Deassert_INTx when it drops, the Command
//!   register's Interrupt Disable bit gating the line, level re-raised when it is cleared.
//! * `ptile_flr`: function-level reset: registers reset, BAR0 memory kept, BAR traffic and a DMA after it; an FLR with a DMA in flight.
//! * `ptile_msi`: multi-vector MSI against Multiple Message Enable (all vectors, then fewer: a vector beyond MME is refused).
//! * `ptile_msi_off`: MSI disabled: the run ends with MSI_FAIL and no message.
//! * `ptile_msix_vec`: every MSI-X vector of the table delivers its own message.

use pcie4_carc::host::{Enumerated, Host, MSIX_ADDR, MSIX_DATA};
use pcie4_carc::programs::{pattern, register, ExtraFn};
use std::future::Future;
use std::pin::Pin;

type Fut<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

macro_rules! entry {
    ($name:ident, $f:ident) => {
        fn $name(h: &mut Host) -> Fut<'_> {
            Box::pin($f(h))
        }
    };
}
entry!(intx_entry, ptile_intx);
entry!(flr_entry, ptile_flr);
entry!(msi_entry, ptile_msi);
entry!(msi_off_entry, ptile_msi_off);
entry!(msix_vec_entry, ptile_msix_vec);
entry!(tag10_entry, ptile_tag10);

pub const NAMES: &[&str] = &["ptile_intx", "ptile_flr", "ptile_msi", "ptile_msi_off", "ptile_msix_vec", "ptile_tag10"];

/// Register the programs with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    crate::programs_sr::register_all();
    crate::rp::register_all();
    for (n, f) in [
        ("ptile_intx", intx_entry as ExtraFn),
        ("ptile_flr", flr_entry),
        ("ptile_msi", msi_entry),
        ("ptile_msi_off", msi_off_entry),
        ("ptile_msix_vec", msix_vec_entry),
        ("ptile_tag10", tag10_entry),
    ] {
        register(n, f);
    }
}

pub(crate) const REG: u64 = 0xf000;
pub(crate) const SRC: u64 = 0x1000_0000;

pub(crate) fn le(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

pub(crate) async fn rd32(h: &mut Host, a: u64) -> Result<u32, String> {
    let b = h.mem_read(a, 4).await?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// One DMA run (read `len` bytes from the host at SRC into BAR0 + `dst`, write them back after SRC + `len`) with `irq_ctrl`; returns
/// STATUS once DONE or ERROR is set, after clearing it first.
async fn dma(h: &mut Host, bar: u64, len: u32, dst: u32, irq_ctrl: u32) -> Result<u32, String> {
    h.mem_write(bar + REG + 20, &le(0xb)).await?;
    for (off, w) in [(0u64, SRC as u32), (4, 0), (8, len), (12, dst), (24, irq_ctrl), (16, 1)] {
        h.mem_write(bar + REG + off, &le(w)).await?;
    }
    for _ in 0..4000 {
        let st = rd32(h, bar + REG + 20).await?;
        if st & 3 != 0 {
            return Ok(st);
        }
        h.idle(50).await;
    }
    Err("the DMA run never completed".into())
}

async fn setup(h: &mut Host) -> Result<(u64, Enumerated), String> {
    let en = h.enumerate().await?;
    let (bar, size) = en.bars[0];
    if size < 0x10000 {
        return Err(format!("BAR0 is {size:#x} bytes; the reference endpoint needs 64 KB"));
    }
    h.host_mem_write(SRC, &pattern(0x17c, 4096));
    Ok((bar, en))
}

async fn msi_ctl(h: &mut Host, mc: u32, mme: u32, enable: bool) -> Result<(), String> {
    h.cfg_write(mc, ((mme << 4) | u32::from(enable)) << 16, 0x4).await
}

/// Legacy INTx and the Interrupt Disable bit.
async fn ptile_intx(h: &mut Host) -> Result<(), String> {
    let (bar, en) = setup(h).await?;
    // MSI and legacy interrupts are mutually exclusive (rule PT-IN-02): a driver using INTx leaves MSI disabled
    let mc = en.msi_cap.ok_or("the endpoint has no MSI capability")?;
    msi_ctl(h, mc, 0, false).await?;
    let cmd = h.cfg_read(0x04).await? & 0xffff;
    let st = dma(h, bar, 64, 0, 2).await?;
    h.check(st & 0xb == 1, &format!("INTx run: STATUS {st:#x} (want DONE only)"));
    h.wait_until("Assert_INTx", |h| !h.intx_log.is_empty()).await?;
    h.check(h.intx_log == [(true, 0)], &format!("INTx messages {:?}", h.intx_log));
    let s = rd32(h, bar + REG + 28).await?;
    h.check(s & 1 == 1, &format!("IRQ_STATUS {s:#x} with the line asserted"));
    // the driver clears the source: the application drops app_int_i[0]: Deassert_INTx
    h.mem_write(bar + REG + 28, &le(1)).await?;
    h.wait_until("Deassert_INTx", |h| h.intx_log.len() >= 2).await?;
    h.check(h.intx_log == [(true, 0), (false, 0)], &format!("INTx messages after the clear: {:?}", h.intx_log));
    // Interrupt Disable: the interrupt is raised but no message goes out; clearing the bit sends it (the level is still high)
    h.cfg_write(0x04, cmd | 0x400, 0x3).await?;
    let st = dma(h, bar, 64, 0, 2).await?;
    h.check(st & 0xb == 1, &format!("INTx run with Interrupt Disable: STATUS {st:#x}"));
    let t0 = h.clocks();
    h.wait_until("a quiet interval", move |h| h.clocks() > t0 + 4000).await?;
    h.check(h.intx_log.len() == 2, &format!("a message arrived while Interrupt Disable was set: {:?}", h.intx_log));
    h.cfg_write(0x04, cmd & !0x400, 0x3).await?;
    h.wait_until("Assert_INTx after Interrupt Disable cleared", |h| h.intx_log.len() >= 3).await?;
    h.check(h.intx_log[2] == (true, 0), &format!("INTx messages after the bit was cleared: {:?}", h.intx_log));
    h.mem_write(bar + REG + 28, &le(1)).await?;
    h.wait_until("the last Deassert_INTx", |h| h.intx_log.len() >= 4).await?;
    h.check(h.intx_log[3] == (false, 0), &format!("INTx messages: {:?}", h.intx_log));
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("no MSI during the INTx run ({extra:x?})"));
    h.print("PCIE4: ptile_intx: assert, deassert, Interrupt Disable gating and the re-raised level checked");
    Ok(())
}

/// FLR: the registers go back to reset, BAR0 memory stays, BAR traffic and a DMA work afterwards; an FLR with a DMA in flight leaves the
/// function idle and usable.
async fn ptile_flr(h: &mut Host) -> Result<(), String> {
    let (bar, en) = setup(h).await?;
    let pc = en.pcie_cap.ok_or("the endpoint has no PCI Express capability")?;
    // (A) state, FLR, state gone, memory kept, traffic works
    h.mem_write(bar + REG, &le(0x1234_5678)).await?;
    h.mem_write(bar + REG + 24, &le(0x0003_0001)).await?;
    h.mem_write(bar + 0x3f0, &le(0x600)).await?;
    // (a driver reads before it resets: the posted writes have reached the function, the FLR cannot overtake them)
    let sl = rd32(h, bar + REG).await?;
    h.check(sl == 0x1234_5678, &format!("SRC_LO before the FLR: {sl:#x}"));
    let n0 = h.flr_count();
    h.cfg_write(pc + 8, 1 << 15, 0b0010).await?;
    h.wait_flr(n0).await?;
    h.restore().await?;
    h.idle(200).await; // tl_cfg is time-multiplexed: the application sees the restored Command register within a sweep
    let (a, b, c) = (rd32(h, bar + REG).await?, rd32(h, bar + REG + 24).await?, rd32(h, bar + 0x3f0).await?);
    h.check(a == 0, &format!("SRC_LO after the FLR: {a:#x}"));
    h.check(b == 0, &format!("IRQ_CTRL after the FLR: {b:#x}"));
    h.check(c == 0x600, &format!("BAR0 memory after the FLR: {c:#x} (kept)"));
    let pat = pattern(0xf1c, 256);
    h.mem_write(bar + 0x100, &pat).await?;
    let got = h.mem_read(bar + 0x100, 256).await?;
    h.check(got == pat, "BAR0 write/read-back after the FLR");
    let st = dma(h, bar, 64, 0x40, 0).await?;
    h.check(st & 0xb == 1, &format!("DMA after the FLR: STATUS {st:#x}"));
    h.wait_msi(0, 4_000_000).await?;
    let wb = h.host_mem_read(SRC + 64, 64);
    h.check(wb == h.host_mem_read(SRC, 64), "write-back after the FLR");
    // (B) an FLR with the DMA of 8 KiB in flight
    h.mem_write(bar + REG + 20, &le(0xb)).await?;
    for (off, w) in [(0u64, SRC as u32), (4, 0), (8, 0x2000), (12, 0x1000), (16, 1)] {
        h.mem_write(bar + REG + off, &le(w)).await?;
    }
    h.idle(150).await;
    let n0 = h.flr_count();
    h.cfg_write(pc + 8, 1 << 15, 0b0010).await?;
    h.wait_flr(n0).await?;
    h.idle(8000).await; // stray completions and writes of the dropped run drain
    h.restore().await?;
    h.idle(200).await; // tl_cfg is time-multiplexed: the application sees the restored Command register within a sweep
    let st = rd32(h, bar + REG + 20).await?;
    h.check(st & 0xf == 0, &format!("STATUS after an FLR during a DMA: {st:#x} (idle, nothing done, no error)"));
    h.host_mem_write(SRC, &pattern(0x2c1, 128));
    let _ = h.pending_msis();
    let st = dma(h, bar, 128, 0x80, 0).await?;
    h.check(st & 0xb == 1, &format!("DMA after the FLR during a DMA: STATUS {st:#x}"));
    h.wait_msi(0, 4_000_000).await?;
    let got = h.mem_read(bar + 0x80, 128).await?;
    h.check(got == pattern(0x2c1, 128), "BAR0 contents of the DMA after the FLR during a DMA");
    h.print("PCIE4: ptile_flr: registers reset, memory kept, traffic and DMA after the FLR, FLR during a DMA");
    Ok(())
}

/// Multi-vector MSI: every enabled vector delivers its own data; a vector beyond Multiple Message Enable is refused.
async fn ptile_msi(h: &mut Host) -> Result<(), String> {
    let (bar, en) = setup(h).await?;
    let mc = en.msi_cap.ok_or("the endpoint has no MSI capability")?;
    if en.msi_vectors < 4 {
        return Err(format!("{} MSI vector(s) enabled: the test needs a configuration with at least 4 (msi_mmc_log2 >= 2)", en.msi_vectors));
    }
    let n = en.msi_vectors;
    for v in 0..n {
        let st = dma(h, bar, 64, 0, v << 16).await?;
        h.check(st & 0xb == 1, &format!("vector {v}: STATUS {st:#x} (want DONE only)"));
        h.wait_msi(v, 2_000_000).await?;
    }
    let st = dma(h, bar, 64, 0, n << 16).await?;
    h.check(st & 8 != 0, &format!("vector {n} (beyond the {n} enabled): STATUS {st:#x} (want MSI_FAIL)"));
    h.idle(2000).await;
    h.check(h.pending_msis().is_empty(), &format!("a message arrived for a refused vector: {:x?}", h.pending_msis()));
    // Multiple Message Enable down to 2 vectors: vector 1 still goes, vector 2 is refused
    msi_ctl(h, mc, 1, true).await?;
    let st = dma(h, bar, 64, 0, 1 << 16).await?;
    h.check(st & 0xb == 1, &format!("MME=2: vector 1: STATUS {st:#x}"));
    h.wait_msi(1, 2_000_000).await?;
    let st = dma(h, bar, 64, 0, 2 << 16).await?;
    h.check(st & 8 != 0, &format!("MME=2: vector 2: STATUS {st:#x} (want MSI_FAIL)"));
    h.idle(2000).await;
    h.check(h.pending_msis().is_empty(), "a message arrived for a vector beyond MME=2");
    h.print(&format!("PCIE4: ptile_msi: {n} vectors delivered, vectors beyond Multiple Message Enable refused"));
    Ok(())
}

/// MSI disabled: the interrupt cannot be sent (MSI_FAIL), nothing arrives.
async fn ptile_msi_off(h: &mut Host) -> Result<(), String> {
    let (bar, en) = setup(h).await?;
    let mc = en.msi_cap.ok_or("the endpoint has no MSI capability")?;
    msi_ctl(h, mc, 0, false).await?;
    let st = dma(h, bar, 64, 0, 0).await?;
    h.check(st & 8 != 0, &format!("MSI disabled: STATUS {st:#x} (want MSI_FAIL)"));
    h.idle(3000).await;
    h.check(h.pending_msis().is_empty(), &format!("a message arrived with MSI disabled: {:x?}", h.pending_msis()));
    h.print("PCIE4: ptile_msi_off: MSI_FAIL, no message");
    Ok(())
}

/// Every vector of the MSI-X table delivers its own message.
async fn ptile_msix_vec(h: &mut Host) -> Result<(), String> {
    let (bar, en) = setup(h).await?;
    let (mx, n, bir, tbl) = en.msix.ok_or("the endpoint has no MSI-X capability")?;
    if bir != 0 || n < 8 {
        return Err(format!("MSI-X capability: {n} vectors in BAR{bir}: the test needs at least 8 vectors in BAR0"));
    }
    let n = u64::from(n);
    h.cfg_write(mx, 0x8000 << 16, 0xc).await?;
    for v in 0..n {
        let a = MSIX_ADDR + 0x40 * v;
        for (k, w) in [a as u32, (a >> 32) as u32, MSIX_DATA | v as u32, 0].into_iter().enumerate() {
            h.mem_write(bar + tbl + 16 * v + 4 * k as u64, &le(w)).await?;
        }
    }
    for v in 0..n {
        let st = dma(h, bar, 16, 0x20, 1 | (v as u32) << 8).await?;
        h.check(st & 0xb == 1, &format!("vector {v}: STATUS {st:#x}"));
        let (a, d) = (MSIX_ADDR + 0x40 * v, MSIX_DATA | v as u32);
        h.wait_until(&format!("the message of vector {v}"), move |h| h.host_mem_read(a, 4) == d.to_le_bytes()).await?;
    }
    h.print(&format!("PCIE4: ptile_msix_vec: {n} vectors, each with its own message"));
    Ok(())
}

/// 10-bit tags and TLP prefixes (run the reference with `+PTILE_WIDE_TAGS=1|2` and/or `+PTILE_PREFIX=1`): the host enables the 10-bit tag
/// requester (Device Control 2 bit 12), a 4 KiB DMA reads the source with tags 256.. / 512.. and writes it back, byte for byte; the shell
/// restores T9/T8 on the completions and drops the prefix of the write-back (the inner link carries none).
async fn ptile_tag10(h: &mut Host) -> Result<(), String> {
    let (bar, en) = setup(h).await?;
    let pc = en.pcie_cap.ok_or("the endpoint has no PCI Express capability")?;
    h.cfg_write(pc + 0x28, 1 << 12, 0b0011).await?;
    let dc2 = h.cfg_read(pc + 0x28).await?;
    h.check(dc2 >> 12 & 1 == 1, &format!("Device Control 2 {dc2:#x}: the 10-bit tag requester enable did not stick"));
    h.idle(200).await; // the application sees p0_10bits_tag_req_en_o
    let st = dma(h, bar, 4096, 0, 0).await?;
    h.check(st & 0xb == 1, &format!("STATUS {st:#x} (want DONE only)"));
    h.wait_msi(0, 4_000_000).await?;
    let (src, wb) = (h.host_mem_read(SRC, 4096), h.host_mem_read(SRC + 4096, 4096));
    h.check(src == wb, "write-back of the 4 KiB read with 10-bit tags");
    let got = h.mem_read(bar, 4096).await?;
    h.check(got == src, "BAR0 contents after the read with 10-bit tags");
    h.print("PCIE4: ptile_tag10: 4 KiB DMA with the 10-bit tag requester enabled, data checked in BAR0 and in the write-back");
    Ok(())
}
