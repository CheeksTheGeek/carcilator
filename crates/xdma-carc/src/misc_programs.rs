// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs for the remaining PG195 features: several channels at once (`xdma_multi`, 1..4 H2C and C2H, MM or ST, found from
//! the identifier registers) and the performance monitor, descriptor halt and descriptor credits (`xdma_perf`).

use crate::programs::{irq_on, Dma, C2H, CTRL_START, CTRL_STOP, H2C};
use pcie4_carc::host::Host;
use pcie4_carc::programs::pattern;

const SG: u32 = 0x4000;
const COMMON: u32 = 0x6000;
const MAGIC: u32 = 0xAD4B_0000;

/// A chain of single-descriptor blocks (`Nxt_adj` 0 everywhere): (src, dst, len) each; STOP | EOP | COMPLETED on the last.
fn chain_flat(descs: &[(u64, u64, u32)], at: u64) -> Vec<u8> {
    let mut out = Vec::new();
    for (i, &(src, dst, len)) in descs.iter().enumerate() {
        let next = at + 32 * (i as u64 + 1);
        let control = MAGIC | if i + 1 == descs.len() { 0x13 } else { 0 };
        for w in [control, len, src as u32, (src >> 32) as u32, dst as u32, (dst >> 32) as u32, next as u32, (next >> 32) as u32] {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }
    out
}

async fn start(h: &mut Host, d: &Dma, blk: u32, ch: u32, at: u64, ctrl: u32) -> Result<(), String> {
    let sg = SG + blk + ch * 0x100;
    d.wr(h, sg + 0x80, at as u32).await?;
    d.wr(h, sg + 0x84, (at >> 32) as u32).await?;
    d.wr(h, sg + 0x88, 0).await?;
    d.wr(h, blk + ch * 0x100 + 0x90, CTRL_START & !1).await?;
    d.wr(h, blk + ch * 0x100 + 0x04, ctrl).await
}

/// Channels present, counted the way the driver does: identifier `0x1fc<target><...><channel>` at 0x100 intervals.
async fn count(h: &mut Host, d: &Dma, blk: u32) -> Result<(u32, bool), String> {
    let mut n = 0;
    let mut st = false;
    for ch in 0..4 {
        let v = d.rd(h, blk + ch * 0x100).await?;
        if v >> 20 != 0x1fc || (v >> 16 & 0xf) != blk >> 12 || (v >> 8 & 0xf) != ch {
            break;
        }
        st = v & 0x8000 != 0;
        n += 1;
    }
    Ok((n, st))
}

/// All channels at once: H2C of a different buffer on every H2C channel, then C2H back on every C2H channel (memory mapped: each
/// channel its own card region; stream: H2C channel k loops back to C2H channel k), completion by MSI, every byte compared.
pub async fn xdma_multi(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let ((nh, st), (nc, _)) = (count(h, &d, H2C).await?, count(h, &d, C2H).await?);
    h.check(nh >= 1 && nc >= 1, &format!("channels found: {nh} H2C / {nc} C2H"));
    let n = nh.min(nc);
    // channel interrupt bits: all H2C channels first, then all C2H channels
    irq_on(h, &d, (1u32 << (nh + nc)) - 1).await?;
    let mut total = 0u64;
    let lens: Vec<u32> = (0..n).map(|k| 1500 + 777 * k).collect();
    let datas: Vec<Vec<u8>> = lens.iter().enumerate().map(|(k, &l)| pattern(0x3c + k as u64, l as usize)).collect();
    if !st {
        for k in 0..n {
            let src = 0x1000_0000 + 0x10_0000 * u64::from(k) + u64::from(k);
            h.host_mem_write(src, &datas[k as usize]);
            let at = 0x1100_0000 + 0x1000 * u64::from(k);
            h.host_mem_write(at, &chain_flat(&[(src, 0x1_0000 * u64::from(k) + 0x100, lens[k as usize])], at));
            start(h, &d, H2C, k, at, CTRL_START).await?;
        }
        for _ in 0..n {
            h.wait_msi(0, 12_000_000).await?;
        }
        for k in 0..n {
            let (s, c) = (d.rd(h, H2C + k * 0x100 + 0x44).await?, d.rd(h, H2C + k * 0x100 + 0x48).await?);
            h.check(s & 0x7 == 0x6 && s & !0x7 == 0 && c == 1, &format!("H2C channel {k}: status {s:#x}, completed {c}"));
            d.wr(h, H2C + k * 0x100 + 0x04, CTRL_STOP).await?;
        }
        for k in 0..n {
            let dst = 0x1800_0000 + 0x10_0000 * u64::from(k) + 5;
            h.host_mem_write(dst, &vec![0xa5; lens[k as usize] as usize]);
            let at = 0x1200_0000 + 0x1000 * u64::from(k);
            h.host_mem_write(at, &chain_flat(&[(0x1_0000 * u64::from(k) + 0x100, dst, lens[k as usize])], at));
            start(h, &d, C2H, k, at, CTRL_START).await?;
        }
        for _ in 0..n {
            h.wait_msi(0, 12_000_000).await?;
        }
        for k in 0..n {
            let (s, c) = (d.rd(h, C2H + k * 0x100 + 0x44).await?, d.rd(h, C2H + k * 0x100 + 0x48).await?);
            h.check(s & 0x7 == 0x6 && s & !0x7 == 0 && c == 1, &format!("C2H channel {k}: status {s:#x}, completed {c}"));
            d.wr(h, C2H + k * 0x100 + 0x04, CTRL_STOP).await?;
            let dst = 0x1800_0000 + 0x10_0000 * u64::from(k) + 5;
            let got = h.host_mem_read(dst, lens[k as usize] as usize);
            let bad = (0..got.len()).filter(|&i| got[i] != datas[k as usize][i]).count();
            h.check(bad == 0, &format!("channel {k}: {bad} of {} byte(s) differ after H2C then C2H", lens[k as usize]));
            total += u64::from(lens[k as usize]);
        }
    } else {
        for k in 0..n {
            let src = 0x1000_0000 + 0x10_0000 * u64::from(k) + u64::from(k);
            h.host_mem_write(src, &datas[k as usize]);
            let dst = 0x1800_0000 + 0x10_0000 * u64::from(k) + 8;
            let wb = 0x1900_0000 + 0x100 * u64::from(k);
            h.host_mem_write(dst, &vec![0x5a; 8192]);
            h.host_mem_write(wb, &[0u8; 32]);
            let (ac, ah) = (0x1200_0000 + 0x1000 * u64::from(k), 0x1100_0000 + 0x1000 * u64::from(k));
            h.host_mem_write(ac, &chain_flat(&[(wb, dst, 8192)], ac));
            h.host_mem_write(ah, &chain_flat(&[(src, 0, lens[k as usize])], ah));
            start(h, &d, C2H, k, ac, CTRL_START).await?;
        }
        for k in 0..n {
            let ah = 0x1100_0000 + 0x1000 * u64::from(k);
            start(h, &d, H2C, k, ah, CTRL_START).await?;
        }
        for _ in 0..2 * n {
            h.wait_msi(0, 12_000_000).await?;
        }
        for k in 0..n {
            let (sh, sc) = (d.rd(h, H2C + k * 0x100 + 0x44).await?, d.rd(h, C2H + k * 0x100 + 0x44).await?);
            h.check(sh & !0x7 == 0 && sc & !0x7 == 0, &format!("channel {k}: status H2C {sh:#x} C2H {sc:#x}"));
            d.wr(h, H2C + k * 0x100 + 0x04, CTRL_STOP).await?;
            d.wr(h, C2H + k * 0x100 + 0x04, CTRL_STOP).await?;
            let wb = h.host_mem_read(0x1900_0000 + 0x100 * u64::from(k), 8);
            let (rs, rl) = (u32::from_le_bytes([wb[0], wb[1], wb[2], wb[3]]), u32::from_le_bytes([wb[4], wb[5], wb[6], wb[7]]));
            h.check(rs & 1 == 1 && rl == lens[k as usize], &format!("channel {k}: write-back status {rs:#x} length {rl}, want EOP and {}", lens[k as usize]));
            let got = h.host_mem_read(0x1800_0000 + 0x10_0000 * u64::from(k) + 8, lens[k as usize] as usize);
            let bad = (0..got.len()).filter(|&i| got[i] != datas[k as usize][i]).count();
            h.check(bad == 0, &format!("channel {k}: {bad} of {} byte(s) differ through the stream loopback", lens[k as usize]));
            total += u64::from(lens[k as usize]);
        }
    }
    h.print(&format!("PCIE4: xdma_multi: {nh} H2C / {nc} C2H channels ({}), {total} bytes verified, {n} concurrent transfers each way", if st { "AXI4-Stream" } else { "memory mapped" }));
    Ok(())
}

async fn poll_cdc(h: &mut Host, d: &Dma, reg: u32, want: u32) -> Result<u32, String> {
    let mut c = 0;
    for _ in 0..400 {
        h.idle(50).await;
        c = d.rd(h, reg + 0x48).await?;
        if c == want {
            break;
        }
    }
    Ok(c)
}

/// Performance monitor (0xC0..0xD0), descriptor-fetch halt (0x6010..) and descriptor credits (0x6020.., SGDMA 0x8C), memory mapped.
pub async fn xdma_perf(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    irq_on(h, &d, 0x3).await?;
    // ---- performance monitor: run + auto, one 4 KB descriptor each way, then 8 KB
    let mut beats = [0u32; 2];
    for (k, (blk, name)) in [(H2C, "H2C"), (C2H, "C2H")].into_iter().enumerate() {
        h.host_mem_write(0x1000_0000, &pattern(0x9e, 8192));
        let (src, dst) = if blk == H2C { (0x1000_0000u64, 0x2000u64) } else { (0x2000, 0x1800_0000) };
        d.wr(h, blk + 0xc0, 2).await?; // clear
        d.wr(h, blk + 0xc0, 5).await?; // run + auto
        let at = 0x1100_0000 + 0x1000 * k as u64;
        h.host_mem_write(at, &chain_flat(&[(src, dst, 4096)], at));
        let (c0, d0) = (d.rd(h, blk + 0xc4).await?, d.rd(h, blk + 0xcc).await?);
        h.check(c0 == 0 && d0 == 0, &format!("{name}: counters before the run: cycles {c0} data {d0}"));
        start(h, &d, blk, 0, at, CTRL_START).await?;
        h.wait_msi(0, 8_000_000).await?;
        let (c1, d1, ctl) = (d.rd(h, blk + 0xc4).await?, d.rd(h, blk + 0xcc).await?, d.rd(h, blk + 0xc0).await?);
        h.idle(500).await;
        let (c2, d2) = (d.rd(h, blk + 0xc4).await?, d.rd(h, blk + 0xcc).await?);
        h.check(c1 > 40 && d1 >= 4096 / 64, &format!("{name}: after 4 KB cycles {c1} data beats {d1}"));
        h.check(c1 == c2 && d1 == d2, &format!("{name}: counters moved after the Stop descriptor with auto set ({c1} -> {c2}, {d1} -> {d2})"));
        h.check(ctl & 4 == 0 && ctl & 1 == 1, &format!("{name}: control {ctl:#x}: auto should have stopped the counters (bit 2 clear), auto stays set"));
        d.wr(h, blk + 0x04, CTRL_STOP).await?;
        beats[k] = d1;
        // the same with 8 KB: twice the data beats (auto clears the counters when Run is set again)
        let at2 = at + 0x100;
        d.wr(h, blk + 0xc0, 5).await?;
        h.host_mem_write(at2, &chain_flat(&[(src, dst, 8192)], at2));
        start(h, &d, blk, 0, at2, CTRL_START).await?;
        h.wait_msi(0, 8_000_000).await?;
        let (c3, d3) = (d.rd(h, blk + 0xc4).await?, d.rd(h, blk + 0xcc).await?);
        h.check(d3 == 2 * d1 && c3 > c1 / 2, &format!("{name}: 8 KB gives {d3} data beats, want twice {d1}; cycles {c3}"));
        let hi = d.rd(h, blk + 0xc8).await?;
        h.check(hi == 0, &format!("{name}: cycle count high word {hi:#x}"));
        d.wr(h, blk + 0x04, CTRL_STOP).await?;
        d.wr(h, blk + 0xc0, 2).await?;
        let (c4, d4) = (d.rd(h, blk + 0xc4).await?, d.rd(h, blk + 0xcc).await?);
        h.check(c4 == 0 && d4 == 0, &format!("{name}: clear left cycles {c4} data {d4}"));
        d.wr(h, blk + 0xc0, 0).await?;
    }
    h.check(beats[0] == beats[1], &format!("4 KB is {} data beats H2C but {} C2H", beats[0], beats[1]));

    // ---- descriptor halt: no fetches while the halt bit is set (SGDMA common 0x10 / W1S 0x14 / W1C 0x18)
    h.host_mem_write(0x1000_0000, &pattern(0x77, 4096));
    let at = 0x1300_0000u64;
    h.host_mem_write(at, &chain_flat(&[(0x1000_0000, 0x4000, 1024), (0x1000_0400, 0x4400, 1024), (0x1000_0800, 0x4800, 1024), (0x1000_0c00, 0x4c00, 1024)], at));
    d.wr(h, COMMON + 0x14, 1).await?;
    let hv = d.rd(h, COMMON + 0x10).await?;
    h.check(hv == 1, &format!("descriptor halt reads {hv:#x}"));
    start(h, &d, H2C, 0, at, CTRL_START).await?;
    h.idle(3000).await;
    let (c, s) = (d.rd(h, H2C + 0x48).await?, d.rd(h, H2C + 0x40).await?);
    h.check(c == 0 && s & 1 == 1, &format!("halted channel: completed {c}, status {s:#x}: must be busy and not have fetched"));
    d.wr(h, COMMON + 0x18, 1).await?;
    h.wait_msi(0, 8_000_000).await?;
    let c = d.rd(h, H2C + 0x48).await?;
    h.check(c == 4, &format!("after the halt cleared: completed {c}, want 4"));
    d.wr(h, H2C + 0x04, CTRL_STOP).await?;
    let hv = d.rd(h, COMMON + 0x10).await?;
    h.check(hv == 0, &format!("descriptor halt after W1C reads {hv:#x}"));

    // ---- descriptor credits: the fetch engine fetches only as many descriptors as credits were written (0x6020 / 0x8C)
    d.wr(h, COMMON + 0x24, 1).await?;
    let cm = d.rd(h, COMMON + 0x20).await?;
    h.check(cm == 1, &format!("credit mode enable reads {cm:#x}"));
    start(h, &d, H2C, 0, at, CTRL_START).await?;
    h.idle(3000).await;
    let c = d.rd(h, H2C + 0x48).await?;
    h.check(c == 0, &format!("credit mode, no credits: completed {c}"));
    d.wr(h, SG + 0x8c, 2).await?;
    let c = poll_cdc(h, &d, H2C, 2).await?;
    h.idle(3000).await;
    let (c2, cr) = (d.rd(h, H2C + 0x48).await?, d.rd(h, SG + 0x8c).await?);
    h.check(c == 2 && c2 == 2 && cr == 0, &format!("two credits: completed {c} / {c2}, credits left {cr}"));
    d.wr(h, SG + 0x8c, 5).await?;
    h.wait_msi(0, 8_000_000).await?;
    let (c, cr) = (d.rd(h, H2C + 0x48).await?, d.rd(h, SG + 0x8c).await?);
    h.check(c == 4 && cr == 3, &format!("two more credits (5 written): completed {c}, credits left {cr}, want 4 and 3"));
    d.wr(h, H2C + 0x04, CTRL_STOP).await?;
    let cr = d.rd(h, SG + 0x8c).await?;
    h.check(cr == 0, &format!("credits after Run fell: {cr}, want 0 (PG195: cleared on the falling edge of Run)"));
    d.wr(h, COMMON + 0x28, 1).await?;
    let got = h.mem_read(d.cfg + 0x3000, 4).await?;
    h.check(got[2] == 0xc3 && got[3] == 0x1f, "config block still readable");
    h.print("PCIE4: xdma_perf: performance counters, descriptor halt and descriptor credits ok");
    Ok(())
}
