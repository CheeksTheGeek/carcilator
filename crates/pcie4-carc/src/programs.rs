// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The registered host programs (`+PCIE4_HOST=<name>`).

use crate::host::Host;

/// Every program name.
pub const NAMES: &[&str] = &["pio_smoke", "dma_e2e", "rq_echo", "enum_only", "vfio_user"];

/// Run program `name` on `h`.
pub async fn run(name: &str, h: &mut Host) -> Result<(), String> {
    match name {
        "pio_smoke" => pio_smoke(h).await,
        "dma_e2e" => dma_e2e(h).await,
        "rq_echo" => rq_echo(h).await,
        "enum_only" => enum_only(h).await,
        "vfio_user" => crate::vfio::run(h).await,
        _ => Err(format!("no host program '{name}' (known: {})", NAMES.join(", "))),
    }
}

/// A deterministic byte pattern for a transfer.
pub fn pattern(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// DMA end to end against `rtl/pcie4_ref_ep` (register window at BAR0 + 0xF000): for each run, fill host memory at SRC,
/// program SRC/LEN/DST_OFFSET, GO, wait for the MSI, then check STATUS, the destination in BAR0 (PIO reads) and the
/// endpoint's write-back at SRC+LEN, byte for byte.
async fn dma_e2e(h: &mut Host) -> Result<(), String> {
    const REG: u64 = 0xf000;
    let en = h.enumerate().await?;
    let (bar, size) = en.bars[0];
    if size < 0x10000 {
        return Err(format!("BAR0 is {size:#x} bytes; the reference endpoint needs 64 KB"));
    }
    if en.msi_vectors == 0 {
        return Err("the endpoint has no MSI capability".into());
    }
    let wr = |v: u32| v.to_le_bytes();
    // (source in host memory, length, destination offset in BAR0)
    let runs: [(u64, u32, u32); 6] = [
        (0x1000_0000, 64, 0x0000),
        (0x1000_1104, 1004, 0x0800),
        (0x1000_3ff0, 8192, 0x2000),
        (0x1000_8000, 16, 0x0010),
        (0x2_0000_0000, 4096, 0x5000),
        (0x1001_0040, 0x3000, 0xa000),
    ];
    for (k, &(src, len, dst)) in runs.iter().enumerate() {
        let data = pattern(0xd0a + k as u64, len as usize);
        h.host_mem_write(src, &data);
        h.host_mem_write(src + u64::from(len), &vec![0u8; len as usize]);
        h.mem_write(bar + REG, &wr(src as u32)).await?;
        h.mem_write(bar + REG + 4, &wr((src >> 32) as u32)).await?;
        h.mem_write(bar + REG + 8, &wr(len)).await?;
        h.mem_write(bar + REG + 12, &wr(dst)).await?;
        h.mem_write(bar + REG + 16, &wr(1)).await?;
        h.wait_msi(0, 4_000_000).await?;
        let st = h.mem_read(bar + REG + 20, 4).await?;
        let st = u32::from_le_bytes([st[0], st[1], st[2], st[3]]);
        h.check(st & 0xb == 1, &format!("run {k}: STATUS {st:#x} (want DONE, no ERROR/MSI_FAIL)"));
        let got = h.mem_read(bar + u64::from(dst), len as usize).await?;
        let bad = (0..len as usize).filter(|&i| got[i] != data[i]).count();
        h.check(bad == 0, &format!("run {k}: {len} bytes {src:#x} -> BAR0+{dst:#x}: {bad} byte(s) differ in BAR0"));
        let wb = h.host_mem_read(src + u64::from(len), len as usize);
        let bad = (0..len as usize).filter(|&i| wb[i] != data[i]).count();
        h.check(bad == 0, &format!("run {k}: write-back at {:#x}: {bad} byte(s) differ", src + u64::from(len)));
        h.mem_write(bar + REG + 20, &wr(0xb)).await?; // clear DONE/ERROR/MSI_FAIL
        h.print(&format!("PCIE4: dma_e2e: run {k}: {len} bytes {src:#x} -> BAR0+{dst:#x} -> {:#x} checked", src + u64::from(len)));
    }
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("no unexpected MSIs ({extra:x?})"));
    let (rd, wrs, msi) = h.served;
    h.print(&format!("PCIE4: dma_e2e: served {rd} endpoint reads, {wrs} endpoint writes, {msi} MSIs"));
    Ok(())
}

/// For an application that DMAs on its own (the Rust-level RQ/RC test): fill 4 KB of host memory at 0x1000_0000, wait for
/// MSI vector 0, then expect the first 256 bytes written back at 0x1000_2000.
async fn rq_echo(h: &mut Host) -> Result<(), String> {
    // (memory first: the application starts as soon as bus master and MSI are enabled)
    let data = pattern(77, 4096);
    h.host_mem_write(0x1000_0000, &data);
    h.enumerate().await?;
    h.wait_msi(0, 4_000_000).await?;
    let wb = h.host_mem_read(0x1000_2000, 256);
    let bad = (0..256).filter(|&i| wb[i] != data[i]).count();
    h.check(bad == 0, &format!("write-back at 0x10002000: {bad} byte(s) differ"));
    // (let the endpoint side see cfg_interrupt_msi_sent: the engine reports the MSI issued after the host has it)
    h.idle(500).await;
    Ok(())
}

/// Enumerate only (identification, BARs, MSI).
async fn enum_only(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    h.check(en.bars.iter().any(|b| b.1 != 0), "at least one BAR");
    Ok(())
}

/// PIO smoke test against a BAR0 RAM: enumerate, then write and read back 1/2/3/4/7/16/64/256/1024 bytes at several
/// offsets, every byte checked; finally the whole written image read back against a shadow copy.
async fn pio_smoke(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    let (base, size) = en.bars[0];
    if size == 0 || en.bar_is_io[0] {
        return Err("BAR0 is not a memory BAR".into());
    }
    let size = size.min(1 << 16) as usize;
    let mut shadow: Vec<Option<u8>> = vec![None; size];
    let lens = [1usize, 2, 3, 4, 7, 16, 64, 256, 1024];
    let mut transfers = 0u64;
    let mut bytes = 0u64;
    for (li, &len) in lens.iter().enumerate() {
        let room = size - len;
        let offs = [0usize, 1, 2, 3, (0x105 + 37 * li) % (room + 1), room.saturating_sub(5), room];
        for (oi, &off) in offs.iter().enumerate() {
            let data = pattern((li * 16 + oi) as u64 + 1, len);
            h.mem_write(base + off as u64, &data).await?;
            let got = h.mem_read(base + off as u64, len).await?;
            let bad: Vec<usize> = (0..len).filter(|&i| got[i] != data[i]).collect();
            h.check(
                bad.is_empty(),
                &format!(
                    "{len} bytes at BAR0+{off:#x}: {} byte(s) differ, first at +{:#x} (got {:#04x}, want {:#04x})",
                    bad.len(),
                    bad.first().copied().unwrap_or(0),
                    bad.first().map_or(0, |&i| got[i]),
                    bad.first().map_or(0, |&i| data[i])
                ),
            );
            for (i, &b) in data.iter().enumerate() {
                shadow[off + i] = Some(b);
            }
            transfers += 1;
            bytes += len as u64;
        }
    }
    // the whole image: nothing outside the writes moved
    let got = h.mem_read(base, size).await?;
    let mut bad = 0usize;
    for (i, s) in shadow.iter().enumerate() {
        if let Some(b) = s {
            if got[i] != *b {
                bad += 1;
            }
        }
    }
    h.check(bad == 0, &format!("full-BAR readback: {bad} byte(s) differ from the shadow"));
    let compared = bytes + shadow.iter().filter(|s| s.is_some()).count() as u64;
    h.print(&format!("PCIE4: pio_smoke: {transfers} write/read transfers, {compared} bytes compared"));
    Ok(())
}
