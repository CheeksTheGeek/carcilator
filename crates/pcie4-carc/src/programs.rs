// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The registered host programs (`+PCIE4_HOST=<name>`).

use crate::host::Host;

/// Every program name.
pub const NAMES: &[&str] = &["pio_smoke", "enum_only"];

/// Run program `name` on `h`.
pub async fn run(name: &str, h: &mut Host) -> Result<(), String> {
    match name {
        "pio_smoke" => pio_smoke(h).await,
        "enum_only" => enum_only(h).await,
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
