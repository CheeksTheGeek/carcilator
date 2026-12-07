// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs for descriptor bypass mode (`+PCIE4_HOST=xdma_dsc_mm|xdma_dsc_st`): no descriptors in host memory and no SGDMA
//! registers; the host starts the channel (Run) and tells the user design's descriptor injector (a register block in the AXI4-Lite
//! user BAR, `rtl/xdma_ref` `xdma_user_dsc`) which descriptors to load on `h2c_dsc_byp_*` / `c2h_dsc_byp_*`.

use crate::programs::{irq_on, Dma, C2H, CTRL_START, CTRL_STOP, H2C};
use pcie4_carc::host::Host;
use pcie4_carc::programs::pattern;

/// Injector register blocks in the user BAR: H2C channel i at 0x20 + 0x20 i, C2H channel i at 0xA0 + 0x20 i: +0 SRC_LO, +4 SRC_HI,
/// +8 DST_LO, +0xC DST_HI, +0x10 LEN, +0x14 CTL, +0x18 PUSH (a write queues the descriptor), +0x1C COUNT (loaded so far, read-only).
pub const INJ_H2C: u64 = 0x20;
pub const INJ_C2H: u64 = 0xa0;

/// One descriptor on a bypass port: (src, dst, len, ctl) with ctl bit 0 Stop, bit 1 Completed, bit 4 EOP.
pub type Dsc = (u64, u64, u32, u16);

/// Queue descriptors on channel `ch`'s bypass port through the user design's injector.
pub async fn inject(h: &mut Host, user: u64, base: u64, ch: u64, descs: &[Dsc]) -> Result<(), String> {
    let at = user + base + 0x20 * ch;
    for &(src, dst, len, ctl) in descs {
        for (k, v) in [src as u32, (src >> 32) as u32, dst as u32, (dst >> 32) as u32, len, u32::from(ctl)].into_iter().enumerate() {
            h.mem_write(at + 4 * k as u64, &v.to_le_bytes()).await?;
        }
        h.mem_write(at + 0x18, &1u32.to_le_bytes()).await?;
    }
    Ok(())
}

/// Descriptor bypass, memory mapped. Two runs per direction: a chain ended by a Stop descriptor (completion interrupt), and an
/// open-ended run (Completed on the last descriptor, no Stop) read by polling the completed count and ended by clearing Run.
pub async fn xdma_dsc_mm(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let user = d.user.ok_or("no user (AXI4-Lite) BAR")?;
    irq_on(h, &d, 0x3).await?;
    let ctrl_start = CTRL_START | 1 << 6; // + ie_idle_stopped
    let mut total = 0u64;
    let lens = [100u32, 4000, 17, 4096];
    for (k, stop) in [true, false].into_iter().enumerate() {
        let last_ctl: u16 = if stop { 0x3 } else { 0x2 };
        let mut want: Vec<(u64, u32, Vec<u8>)> = Vec::new();
        let mut h2c: Vec<Dsc> = Vec::new();
        let mut card = 0x1000u64 * (1 + 8 * k as u64);
        let host = 0x1000_0000u64 + 0x10_0000 * k as u64;
        for (i, &len) in lens.iter().enumerate() {
            let data = pattern(0xb100 + 16 * k as u64 + i as u64, len as usize);
            let src = host + 3 + 0x2000 * i as u64;
            h.host_mem_write(src, &data);
            h2c.push((src, card, len, if i + 1 == lens.len() { last_ctl } else { 0 }));
            want.push((card, len, data));
            card += u64::from(len) + 0x40;
        }
        for (blk, inj, is_h2c) in [(H2C, INJ_H2C, true), (C2H, INJ_C2H, false)] {
            let dir = if is_h2c { "H2C" } else { "C2H" };
            let descs: Vec<Dsc> = if is_h2c {
                h2c.clone()
            } else {
                want.iter()
                    .enumerate()
                    .map(|(i, (card, len, _))| (*card, 0x1800_0000 + 0x10_0000 * k as u64 + 0x2000 * i as u64 + 0x30, *len, h2c[i].3))
                    .collect()
            };
            if !is_h2c {
                for &(_, dst, len, _) in &descs {
                    h.host_mem_write(dst, &vec![0xa5; len as usize]);
                }
            }
            d.wr(h, blk + 0x90, ctrl_start & !1).await?;
            d.wr(h, blk + 0x04, ctrl_start).await?; // Run: only now does the channel accept bypass descriptors
            inject(h, user, inj, 0, &descs).await?;
            if stop {
                h.wait_msi(0, 8_000_000).await?;
            } else {
                let mut cdc = 0;
                for _ in 0..4000 {
                    h.idle(100).await;
                    cdc = d.rd(h, blk + 0x48).await?;
                    if cdc == descs.len() as u32 {
                        break;
                    }
                }
                h.check(cdc == descs.len() as u32, &format!("dsc bypass run {k} {dir}: completed count {cdc}, want {}", descs.len()));
            }
            let st = d.rd(h, blk + 0x40).await?;
            let cdc = d.rd(h, blk + 0x48).await?;
            h.check(cdc == descs.len() as u32, &format!("dsc bypass run {k} {dir}: completed descriptor count {cdc}"));
            if stop {
                h.check(st & 0x7 == 0x6 && st & !0x7 == 0, &format!("dsc bypass run {k} {dir}: status {st:#x}, want stopped+completed, no error"));
            } else {
                h.check(st & 0x7 == 0x5 && st & !0x7 == 0, &format!("dsc bypass run {k} {dir}: status {st:#x}, want completed + busy (no Stop descriptor)"));
                d.wr(h, blk + 0x04, ctrl_start & !1).await?; // clear Run: the engine goes idle
                h.idle(2000).await;
                let st = d.rd(h, blk + 0x44).await?;
                h.check(st & 1 == 0 && st & 0x40 != 0, &format!("dsc bypass run {k} {dir}: after Run cleared status {st:#x}, want idle_stopped, not busy"));
            }
            d.wr(h, blk + 0x04, ctrl_start & !1).await?;
            if !is_h2c {
                for (i, &(_, dst, len, _)) in descs.iter().enumerate() {
                    let got = h.host_mem_read(dst, len as usize);
                    let bad = (0..len as usize).filter(|&j| got[j] != want[i].2[j]).count();
                    h.check(bad == 0, &format!("dsc bypass run {k}: descriptor {i}: {bad} of {len} byte(s) differ after H2C then C2H"));
                    total += u64::from(len);
                }
            }
        }
        h.print(&format!(
            "PCIE4: xdma_dsc_mm: run {k} ({}): {} descriptors each way via the bypass ports",
            if stop { "Stop descriptor" } else { "Run cleared" },
            lens.len()
        ));
    }
    h.print(&format!("PCIE4: xdma_dsc_mm: {total} bytes verified after H2C then C2H through descriptor bypass"));
    Ok(())
}

/// Descriptor bypass, AXI4-Stream: a packet of one or two H2C descriptors (EOP on the last) into the user's loopback, C2H back
/// through one bypass descriptor (source = the metadata write-back address).
pub async fn xdma_dsc_st(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let user = d.user.ok_or("no user (AXI4-Lite) BAR")?;
    irq_on(h, &d, 0x3).await?;
    let mut total = 0u64;
    for (k, (l0, l1)) in [(64u32, 0u32), (3000, 2000), (17, 4096)].into_iter().enumerate() {
        let len = l0 + l1;
        let data = pattern(0xb2 + k as u64, len as usize);
        let src = 0x1000_0000 + 0x1_0000 * k as u64 + 3;
        h.host_mem_write(src, &data);
        let dst = 0x1800_0000 + 0x1_0000 * k as u64 + 8;
        let wb = 0x1900_0000 + 0x100 * k as u64;
        h.host_mem_write(dst, &vec![0x5a; len as usize + 64]);
        h.host_mem_write(wb, &[0u8; 32]);
        let h_descs: Vec<Dsc> = if l1 == 0 { vec![(src, 0, l0, 0x13)] } else { vec![(src, 0, l0, 0), (src + u64::from(l0), 0, l1, 0x13)] };
        let c_descs: Vec<Dsc> = vec![(wb, dst, 8192, 0x13)];
        for (blk, inj, descs) in [(C2H, INJ_C2H, &c_descs), (H2C, INJ_H2C, &h_descs)] {
            d.wr(h, blk + 0x90, CTRL_START & !1).await?;
            d.wr(h, blk + 0x04, CTRL_START).await?;
            inject(h, user, inj, 0, descs).await?;
        }
        h.wait_msi(0, 8_000_000).await?;
        h.wait_msi(0, 8_000_000).await?;
        let (stc, sth) = (d.rd(h, C2H + 0x44).await?, d.rd(h, H2C + 0x44).await?);
        let (cc, ch) = (d.rd(h, C2H + 0x48).await?, d.rd(h, H2C + 0x48).await?);
        d.wr(h, C2H + 0x04, CTRL_STOP).await?;
        d.wr(h, H2C + 0x04, CTRL_STOP).await?;
        h.check(cc == 1 && ch == h_descs.len() as u32, &format!("packet {k}: completed counts C2H {cc} H2C {ch}"));
        h.check(stc & !0x7 == 0 && sth & !0x7 == 0, &format!("packet {k}: status C2H {stc:#x} H2C {sth:#x}"));
        let res = h.host_mem_read(wb, 8);
        let (rs, rl) = (u32::from_le_bytes([res[0], res[1], res[2], res[3]]), u32::from_le_bytes([res[4], res[5], res[6], res[7]]));
        h.check(rs & 1 == 1 && rl == len, &format!("packet {k}: writeback status {rs:#x} length {rl}, want EOP and {len}"));
        let got = h.host_mem_read(dst, len as usize);
        let bad = (0..len as usize).filter(|&i| got[i] != data[i]).count();
        h.check(bad == 0, &format!("packet {k}: {bad} of {len} byte(s) differ"));
        total += u64::from(len);
        h.print(&format!("PCIE4: xdma_dsc_st: packet {k}: {len} bytes in {} bypass descriptor(s) H2C -> loopback -> C2H checked", h_descs.len()));
    }
    h.print(&format!("PCIE4: xdma_dsc_st: {total} bytes verified through descriptor bypass and the stream loopback"));
    Ok(())
}
