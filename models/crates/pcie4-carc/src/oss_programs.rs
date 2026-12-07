// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs for the public open-source designs of `tools/oss/` (docs/ref/oss-*.md). Each drives the unmodified design through
//! its own register map, the way the design's own driver / cocotb test does.

use crate::host::{Host, MSIX_ADDR, MSIX_DATA};
use crate::programs::pattern;

/// Program names of this module.
pub const NAMES: &[&str] = &["vpcie_alveo", "litepcie_usp", "corundum_mqnic"];

pub(crate) async fn w32(h: &mut Host, a: u64, v: u32) -> Result<(), String> {
    h.mem_write(a, &v.to_le_bytes()).await
}

pub(crate) async fn r32(h: &mut Host, a: u64) -> Result<u32, String> {
    let b = h.mem_read(a, 4).await?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Poll a 32-bit register until `done(value)`, at most `n` polls; the last value.
pub(crate) async fn poll(h: &mut Host, a: u64, n: u32, done: impl Fn(u32) -> bool) -> Result<u32, String> {
    let mut v = 0;
    for _ in 0..n {
        v = r32(h, a).await?;
        if done(v) {
            return Ok(v);
        }
        h.idle(40).await;
    }
    Ok(v)
}

/// Run `name` if it is one of this module's programs.
pub async fn run(name: &str, h: &mut Host) -> Option<Result<(), String>> {
    match name {
        "vpcie_alveo" => Some(vpcie_alveo(h).await),
        "corundum_mqnic" => Some(crate::oss_corundum::corundum_mqnic(h).await),
        "litepcie_usp" => Some(crate::oss_litepcie::litepcie_usp(h).await),
        _ => None,
    }
}

/// verilog-pcie `example/Alveo/fpga` (AU250 / `fpga_au200.v`): BAR0 control registers + DMA engine, BAR2 RAM, BAR4 MSI-X table.
/// Mirrors the design's own cocotb test (`tb/fpga_core/test_fpga_core.py`: BAR2 write/read, single DMA read, single DMA write,
/// immediate write, 32-block DMA read + write) and adds the checks the cocotb test leaves out: the enumerated IDs, BAR sizes, the
/// MSI-X capability, and the MSI-X message of vector 0 after each completion (the example raises vector 0).
async fn vpcie_alveo(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    h.check(en.vendor_id == 0x1234 && en.device_id == 0x0001, &format!("IDs {:04x}:{:04x}", en.vendor_id, en.device_id));
    let (b0, s0) = en.bars[0];
    let (b2, s2) = en.bars[2];
    let (b4, s4) = en.bars[4];
    h.check(s0 == 1 << 24 && s2 == 1 << 24 && s4 == 1 << 16, &format!("BAR sizes {s0:#x} {s2:#x} {s4:#x}"));
    let (mx, nvec, bir, off) = en.msix.ok_or("no MSI-X capability")?;
    h.check(nvec == 32 && bir == 4 && off == 0, &format!("MSI-X: {nvec} vectors, table BAR{bir}+{off:#x}"));
    h.print(&format!("PCIE4: vpcie_alveo: BAR0 {b0:#x} BAR2 {b2:#x} BAR4 {b4:#x}, MSI-X {nvec} vectors in BAR{bir}"));
    // MSI-X: enable the function, program vector 0 (the design's table lives in BAR4)
    h.cfg_write(mx, 0x8000 << 16, 0xc).await?;
    for (k, w) in [MSIX_ADDR as u32, (MSIX_ADDR >> 32) as u32, MSIX_DATA, 0].into_iter().enumerate() {
        w32(h, b4 + 4 * k as u64, w).await?;
    }
    let tbl = r32(h, b4 + 8).await?;
    h.check(tbl == MSIX_DATA, &format!("MSI-X table read-back {tbl:#x}"));
    let msg_seen = |h: &Host| h.host_mem_read(MSIX_ADDR, 4) == MSIX_DATA.to_le_bytes();
    // BAR2: the RAM
    h.mem_write(b2, &[0x11, 0x22, 0x33, 0x44]).await?;
    let got = h.mem_read(b2, 4).await?;
    h.check(got == [0x11, 0x22, 0x33, 0x44], &format!("BAR2 read-back {got:02x?}"));
    // single DMA read (host -> RAM) then write (RAM -> host)
    let mem = 0x1000_0000u64;
    let src = pattern(0x7a1, 1024);
    h.host_mem_write(mem, &src);
    w32(h, b0, 1).await?;
    w32(h, b0 + 0x8, 3).await?;
    for (off, v) in [(0x100u64, mem as u32), (0x104, (mem >> 32) as u32), (0x108, 0x100), (0x110, 0x400), (0x114, 0xaa)] {
        w32(h, b0 + off, v).await?;
    }
    let st = poll(h, b0 + 0x118, 400, |v| v != 0).await?;
    h.check(st == 0x8000_00aa, &format!("read status {st:#x} (want 0x800000aa)"));
    h.wait_until("the MSI-X message of vector 0 after the DMA read", msg_seen).await?;
    h.host_mem_write(MSIX_ADDR, &[0; 4]);
    for (off, v) in [(0x200u64, (mem + 0x1000) as u32), (0x204, ((mem + 0x1000) >> 32) as u32), (0x208, 0x100), (0x210, 0x400), (0x214, 0x55)] {
        w32(h, b0 + off, v).await?;
    }
    let st = poll(h, b0 + 0x218, 400, |v| v != 0).await?;
    h.check(st == 0x8000_0055, &format!("write status {st:#x} (want 0x80000055)"));
    h.wait_until("the MSI-X message of vector 0 after the DMA write", msg_seen).await?;
    let back = h.host_mem_read(mem + 0x1000, 1024);
    let bad = (0..1024).filter(|&i| back[i] != src[i]).count();
    h.check(bad == 0, &format!("host -> RAM -> host: {bad} of 1024 bytes differ"));
    // immediate write
    for (off, v) in [(0x200u64, (mem + 0x1000) as u32), (0x204, ((mem + 0x1000) >> 32) as u32), (0x208, 0x4433_2211), (0x210, 4), (0x214, 0x8000_00aa)] {
        w32(h, b0 + off, v).await?;
    }
    let st = poll(h, b0 + 0x218, 400, |v| v == 0x8000_00aa).await?;
    h.check(st == 0x8000_00aa, &format!("immediate write status {st:#x}"));
    h.idle(400).await;
    let imm = h.host_mem_read(mem + 0x1000, 4);
    h.check(imm == [0x11, 0x22, 0x33, 0x44], &format!("immediate write data {imm:02x?}"));
    // block operations: 32 blocks of 256 bytes, 8 KB region, read into RAM then written back to another host region
    let (region, blk, cnt) = (0x2000u64, 256u32, 32u32);
    let (src_off, dst_off) = (0x10_0000u64, 0x10_4000u64);
    let data = pattern(0xb10c, region as usize);
    h.host_mem_write(mem + src_off, &data);
    w32(h, b0 + 0x8, 0).await?;
    for (base, is_write) in [(0x1000u64, false), (0x1100, true)] {
        let host = mem + if is_write { dst_off } else { src_off };
        let regs: [(u64, u32); 17] = [
            (0x80, host as u32), (0x84, (host >> 32) as u32), (0x88, 0), (0x8c, 0), (0x90, (region - 1) as u32), (0x94, 0),
            (0x98, blk), (0x9c, 0), (0xc0, 0), (0xc4, 0), (0xc8, 0), (0xcc, 0), (0xd0, (region - 1) as u32), (0xd4, 0),
            (0xd8, blk), (0xdc, 0), (0x08, 0),
        ];
        for (off, v) in regs {
            w32(h, b0 + base + off, v).await?;
        }
        w32(h, b0 + base + 0x0c, 0).await?;
        w32(h, b0 + base + 0x10, blk).await?;
        w32(h, b0 + base + 0x18, cnt).await?;
        w32(h, b0 + base + 0x1c, 0).await?;
        w32(h, b0 + base, 1).await?;
        let left = poll(h, b0 + base + 0x18, 2000, |v| v == 0).await?;
        if left != 0 {
            // (the design's own counters: active reads / writes, read requests, read completions, write requests)
            let mut c = Vec::new();
            for off in [0x18u64, 0x1c, 0x20, 0x24, 0x28, 0x40] {
                c.push(r32(h, b0 + off).await?);
            }
            h.print(&format!("PCIE4: vpcie_alveo: counters active_rd/wr {} {} rd_req {} rd_cpl {} wr_req {} rx_cpl_stall {}", c[0], c[1], c[2], c[3], c[4], c[5]));
        }
        h.check(left == 0, &format!("block {} did not finish: {left} blocks left", if is_write { "write" } else { "read" }));
        h.idle(400).await;
    }
    let out = h.host_mem_read(mem + dst_off, region as usize);
    let bad = (0..region as usize).filter(|&i| out[i] != data[i]).count();
    h.check(bad == 0, &format!("block read + write: {bad} of {region} bytes differ"));
    let (rd, wr, _) = h.served;
    h.print(&format!("PCIE4: vpcie_alveo: served {rd} endpoint reads, {wr} endpoint writes"));
    Ok(())
}
