// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host program for the LitePCIe standalone core (`tools/oss/litepcie.sh`).

use crate::host::Host;
use crate::oss_programs::{poll, r32, w32};
use crate::programs::pattern;

/// LitePCIe standalone core (USPPCIEPHY, `tools/oss/cfg/litepcie_usp.yml`): the CSR map and DMA table protocol of litepcie's own
/// Linux driver (`litepcie/software/kernel/main.c`: `litepcie_dma_{reader,writer}_start`, `litepcie_enable_interrupt`):
/// enumerate, check the PHY status CSRs, the scratch register, the MMAP window (BAR0 + 0x20000, a RAM in the testbench), then the
/// DMA loopback: reader table of host buffers with a pattern, writer table of host buffers, loopback on, both enabled; the
/// writer buffers must carry the reader buffers' bytes; MSIs of the DMA and of a user interrupt line (`msi_irqs`, raised by a write
/// of the line mask to the testbench RAM's last word).
pub async fn litepcie_usp(h: &mut Host) -> Result<(), String> {
    const CSR_SCRATCH: u64 = 0x4;
    const PHY: u64 = 0x1000;
    const MSI: u64 = 0x1800;
    const DMA: u64 = 0x4000;
    const MMAP: u64 = 0x2_0000;
    let en = h.enumerate().await?;
    let (b0, s0) = en.bars[0];
    h.check(en.vendor_id == 0x10ee && en.device_id == 0x9034, &format!("IDs {:04x}:{:04x}", en.vendor_id, en.device_id));
    h.check(s0 == 0x40000 && !en.bar_is_io[0], &format!("BAR0 {s0:#x}"));
    let msi_vectors = en.msi_vectors;
    h.print(&format!("PCIE4: litepcie_usp: BAR0 {b0:#x} ({s0:#x} bytes), {msi_vectors} MSI vector(s) enabled"));
    // PHY status CSRs
    let ls = r32(h, b0 + PHY).await?;
    h.check(ls & 1 == 1 && ls & 2 == 0, &format!("link_status {ls:#x}: link up expected"));
    let bm = r32(h, b0 + PHY + 8).await?;
    h.check(bm & 1 == 1, &format!("bus_master_enable {bm:#x}"));
    let msi_en = r32(h, b0 + PHY + 4).await?;
    h.check(msi_en & 1 == 1, &format!("phy msi_enable {msi_en:#x}"));
    let (mrs, mps) = (r32(h, b0 + PHY + 0xc).await?, r32(h, b0 + PHY + 0x10).await?);
    h.print(&format!("PCIE4: litepcie_usp: link_status {ls:#x}, max_request_size {mrs}, max_payload_size {mps}"));
    // scratch register and the MMAP window
    w32(h, b0 + CSR_SCRATCH, 0x1234_5678).await?;
    let sc = r32(h, b0 + CSR_SCRATCH).await?;
    h.check(sc == 0x1234_5678, &format!("scratch {sc:#x}"));
    for k in 0..8u64 {
        w32(h, b0 + MMAP + 4 * k, 0xa5a5_0000 | k as u32).await?;
    }
    for k in 0..8u64 {
        let v = r32(h, b0 + MMAP + 4 * k).await?;
        h.check(v == (0xa5a5_0000 | k as u32), &format!("MMAP word {k}: {v:#x}"));
    }
    // DMA loopback: 4 buffers of 4 KB each way
    const N: u64 = 4;
    const SZ: u64 = 0x1000;
    let (rbuf, wbuf) = (0x2000_0000u64, 0x3000_0000u64);
    let mut want = Vec::new();
    for i in 0..N {
        let d = pattern(0x11c0 + i, SZ as usize);
        h.host_mem_write(rbuf + i * SZ, &d);
        h.host_mem_write(wbuf + i * SZ, &vec![0u8; SZ as usize]);
        want.push(d);
    }
    w32(h, b0 + MSI, 0x3).await?; // pcie_msi_enable: reader (bit 0) and writer (bit 1) interrupts
    w32(h, b0 + DMA + 0x40, 1).await?; // loopback_enable
    for (base, buf) in [(DMA, wbuf), (DMA + 0x20, rbuf)] {
        // (the writer block is at DMA + 0, the reader block at DMA + 0x20: enable, table value (2 words), we, loop_prog_n, ..., reset)
        w32(h, b0 + base, 0).await?; // enable
        w32(h, b0 + base + 0x1c, 1).await?; // table reset (flush)
        w32(h, b0 + base + 0x10, 0).await?; // loop_prog_n
        for i in 0..N {
            let a = buf + i * SZ;
            // length + parameters (last_disable bit 25 as the driver without DMA_BUFFER_ALIGNED; irq on every buffer), address LSB, address MSB
            w32(h, b0 + base + 4, (1 << 25) | SZ as u32).await?;
            w32(h, b0 + base + 8, a as u32).await?;
            w32(h, b0 + base + 0xc, (a >> 32) as u32).await?;
        }
        w32(h, b0 + base + 0x10, 1).await?; // loop_prog_n: run the table in a loop
    }
    w32(h, b0 + DMA, 1).await?; // writer enable
    w32(h, b0 + DMA + 0x20, 1).await?; // reader enable
    // wait until the writer has completed two laps of its table (loop_status: [31:16] loops, [15:0] index)
    let ls = poll(h, b0 + DMA + 0x14, 4000, |v| v >> 16 >= 2).await?;
    h.check(ls >> 16 >= 2, &format!("writer loop_status {ls:#x}: fewer than 2 laps"));
    w32(h, b0 + DMA + 0x20, 0).await?; // reader off first, then the writer
    h.idle(2000).await;
    w32(h, b0 + DMA, 0).await?;
    h.idle(500).await;
    for i in 0..N {
        let got = h.host_mem_read(wbuf + i * SZ, SZ as usize);
        let hit = want.iter().position(|w| *w == got);
        h.check(hit.is_some(), &format!("writer buffer {i}: matches none of the reader buffers (first bytes {:02x?})", &got[..8]));
        if let Some(k) = hit {
            h.print(&format!("PCIE4: litepcie_usp: writer buffer {i} carries reader buffer {k}"));
        }
    }
    let seen = h.pending_msis();
    h.check(!seen.is_empty(), "no MSI from the DMA interrupts");
    h.print(&format!("PCIE4: litepcie_usp: {} MSI(s): {:x?}", seen.len(), seen.iter().map(|m| m.1).collect::<Vec<_>>()));
    // a user interrupt line through the MSI path: msi_irqs[2] is MSI source 16 + 2 = 18 (litepcie gen.py: user IRQs from bit 16),
    // enabled in pcie_msi_enable like any other source
    while h.wait_msi(0, 200).await.is_ok() {}
    w32(h, b0 + MSI, 0x3 | 1 << 18).await?;
    let before = h.served.2;
    w32(h, b0 + MMAP + 0x3fc, 1 << 2).await?;
    h.wait_until("the MSI of user interrupt line 2", move |h| h.served.2 > before).await?;
    let (rd, wr, msi) = h.served;
    h.print(&format!("PCIE4: litepcie_usp: served {rd} endpoint reads, {wr} endpoint writes, {msi} MSIs"));
    Ok(())
}
