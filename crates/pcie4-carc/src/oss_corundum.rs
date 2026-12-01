// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host program for corundum's `fpga_core` (`tools/oss/corundum.sh`): the register-level flow of corundum's own Python driver model
//! (`fpga/mqnic/Alveo/fpga_100g/tb/fpga_core/mqnic.py`, used by its cocotb test `test_fpga_core.py`): register-block walk, interface
//! init, one event queue, one RX and one TX queue each with a completion queue, port and scheduler enable, then one packet sent from host
//! memory (TX descriptor, DMA read of the descriptor and the data), looped back by the testbench's CMAC stub, received (RX descriptor and
//! data DMA write, completion record) and checked with the RX checksum; interrupts arrive as MSI-X messages from the design's own table.

use crate::host::{Host, MSIX_ADDR, MSIX_DATA};
use crate::oss_programs::{r32, w32};
use crate::programs::pattern;

#[derive(Clone, Copy, Debug)]
struct Rb {
    typ: u32,
    ver: u32,
    at: u64,
}

/// Walk a register-block list starting at `base + off` (offsets in the chain are relative to `base`).
async fn walk(h: &mut Host, base: u64, mut off: u64) -> Result<Vec<Rb>, String> {
    let mut v: Vec<Rb> = Vec::new();
    loop {
        let (typ, ver, next) = (r32(h, base + off).await?, r32(h, base + off + 4).await?, r32(h, base + off + 8).await?);
        v.push(Rb { typ, ver, at: base + off });
        if next == 0 {
            return Ok(v);
        }
        if next & 3 != 0 || v.iter().any(|b| b.at == base + u64::from(next)) || v.len() > 64 {
            return Err(format!("register block chain: bad next pointer {next:#x} after block {typ:#x} at {off:#x}"));
        }
        off = u64::from(next);
    }
}

fn find(v: &[Rb], typ: u32, ver: u32, idx: usize) -> Result<Rb, String> {
    v.iter().filter(|b| b.typ == typ && b.ver == ver).nth(idx).copied().ok_or_else(|| format!("no register block {typ:#010x} v{ver:#x} #{idx}"))
}

fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// 16-bit ones' complement SUM of `d` (big-endian words, odd length padded with a zero byte; scapy's `checksum` is its complement).
fn csum(d: &[u8]) -> u16 {
    let mut s: u32 = 0;
    for c in d.chunks(2) {
        s += u32::from(c[0]) << 8 | u32::from(*c.get(1).unwrap_or(&0));
    }
    while s >> 16 != 0 {
        s = (s & 0xffff) + (s >> 16);
    }
    s as u16
}

/// Write `v` to register `reg` of queue `q` of the queue manager window `w` = (base, stride).
async fn cmd(h: &mut Host, w: (u64, u64), q: u64, reg: u64, v: u32) -> Result<(), String> {
    w32(h, w.0 + q * w.1 + reg, v).await
}

pub async fn corundum_mqnic(h: &mut Host) -> Result<(), String> {
    const EQ_ENABLE: u32 = 0x4000_0100;
    const Q_SIZE: u32 = 0x8002_0000;
    const Q_PROD: u32 = 0x8080_0000;
    const Q_CONS: u32 = 0x8090_0000;
    const Q_CQN: u32 = 0xc000_0000; // also SET_EQN / SET_IRQN
    const ARM: u32 = 0x4000_0200;
    const CTRL: u64 = 0x08;
    let en = h.enumerate().await?;
    let (b0, s0) = en.bars[0];
    h.check(en.vendor_id == 0x1234 && en.device_id == 0x1001, &format!("IDs {:04x}:{:04x}", en.vendor_id, en.device_id));
    h.check(s0 == 1 << 24, &format!("BAR0 {s0:#x}"));
    let (mx, nvec, bir, toff) = en.msix.ok_or("no MSI-X capability")?;
    h.check(bir == 0 && toff == 0x10000, &format!("MSI-X table BAR{bir}+{toff:#x} ({nvec} vectors)"));
    h.cfg_write(mx, 0x8000 << 16, 0xc).await?;
    for v in 0..u64::from(nvec) {
        for (k, w) in [MSIX_ADDR as u32 + 0x40 * v as u32, (MSIX_ADDR >> 32) as u32, MSIX_DATA | v as u32, 0].into_iter().enumerate() {
            w32(h, b0 + toff + 16 * v + 4 * k as u64, w).await?;
        }
    }
    // register blocks of the control BAR
    let top = walk(h, b0, 0).await?;
    let fw = find(&top, 0xffff_ffff, 0x100, 0)?;
    let (fpga_id, board_id) = (r32(h, fw.at + 0x0c).await?, r32(h, fw.at + 0x18).await?);
    h.print(&format!("PCIE4: corundum_mqnic: {} register blocks, FPGA ID {fpga_id:#x}, board ID {board_id:#x}", top.len()));
    h.check(fpga_id == 0x04b3_7093 && board_id == 0x10ee_90c8, &format!("FW ID block: FPGA {fpga_id:#x} board {board_id:#x}"));
    let ifb = find(&top, 0xc000, 0x100, 0)?;
    let (if_off, if_cnt, if_stride, if_csr) = (
        u64::from(r32(h, ifb.at + 0x0c).await?),
        r32(h, ifb.at + 0x10).await?,
        u64::from(r32(h, ifb.at + 0x14).await?),
        u64::from(r32(h, ifb.at + 0x18).await?),
    );
    h.check(if_cnt >= 1, &format!("interface count {if_cnt}"));
    let ib = b0 + if_off; // interface 0
    let _ = if_stride;
    let rbs = walk(h, ib, if_csr).await?;
    let ctrl = find(&rbs, 0xc001, 0x400, 0)?;
    let (features, ports, scheds) = (r32(h, ctrl.at + 0x0c).await?, r32(h, ctrl.at + 0x10).await?, r32(h, ctrl.at + 0x14).await?);
    let (max_tx, max_rx) = (r32(h, ctrl.at + 0x20).await?, r32(h, ctrl.at + 0x24).await?);
    h.print(&format!("PCIE4: corundum_mqnic: interface 0: features {features:#x}, {ports} port(s), {scheds} scheduler block(s), max MTU {max_tx}/{max_rx}"));
    h.check(ports >= 1 && scheds >= 1, "ports and scheduler blocks");
    let mtu = max_tx.min(max_rx).min(9214);
    w32(h, ctrl.at + 0x28, mtu).await?;
    w32(h, ctrl.at + 0x2c, mtu).await?;
    // queue managers: (window offset, count, stride)
    let mut qm = Vec::new();
    for (t, name) in [(0xc010u32, "EQ"), (0xc020, "CQ"), (0xc030, "TXQ"), (0xc031, "RXQ")] {
        let rb = find(&rbs, t, 0x400, 0)?;
        let (o, c, s) = (u64::from(r32(h, rb.at + 0x0c).await?), r32(h, rb.at + 0x10).await?, u64::from(r32(h, rb.at + 0x14).await?));
        h.print(&format!("PCIE4: corundum_mqnic: {name}: offset {o:#x} count {c} stride {s:#x}"));
        h.check(c >= 1, &format!("{name} count {c}"));
        qm.push((ib + o, s));
    }
    let (eq0, cq_base, txq0, rxq0) = (qm[0], qm[1], qm[2], qm[3]);
    // RX queue map: every packet to queue 0
    let qmap = find(&rbs, 0xc090, 0x200, 0)?;
    let ind = ib + u64::from(r32(h, qmap.at + 0x10).await?);
    w32(h, qmap.at + 0x14, 0).await?; // rss mask
    w32(h, qmap.at + 0x18, 0).await?; // app mask
    w32(h, ind, 0).await?; // indirection table entry 0 -> queue 0
    // port 0 and its control block, scheduler block 0 and its round-robin scheduler
    let port = find(&rbs, 0xc002, 0x200, 0)?;
    let port_off = u64::from(r32(h, port.at + 0x0c).await?);
    let prbs = walk(h, ib, port_off).await?;
    let pctl = find(&prbs, 0xc003, 0x300, 0)?;
    for o in [0x10u64, 0x14, 0x1c] {
        w32(h, pctl.at + o, 0).await?;
    }
    let sb = find(&rbs, 0xc004, 0x300, 0)?;
    let sb_off = u64::from(r32(h, sb.at + 0x0c).await?);
    let srbs = walk(h, ib, sb_off).await?;
    let rr = find(&srbs, 0xc040, 0x100, 0)?;
    let rr_regs = ib + u64::from(r32(h, rr.at + 0x0c).await?);
    // host memory: rings and buffers (4 KB aligned: the low 12 bits of a base address carry the VF)
    const EQB: u64 = 0x4000_0000;
    const CQRX: u64 = 0x4000_1000;
    const CQTX: u64 = 0x4000_2000;
    const RXR: u64 = 0x4000_3000;
    const TXR: u64 = 0x4000_4000;
    const RXBUF: u64 = 0x4010_0000;
    const TXBUF: u64 = 0x4020_0000;
    let (log_q, n) = (4u32, 16u64);
    for a in [EQB, CQRX, CQTX, RXR, TXR] {
        h.host_mem_write(a, &vec![0u8; 4096]);
    }
    // EQ 0 (IRQ 0), CQ 0 (RX) and CQ 1 (TX) on it
    cmd(h, eq0, 0, CTRL, EQ_ENABLE).await?;
    cmd(h, eq0, 0, 0, EQB as u32).await?;
    cmd(h, eq0, 0, 4, (EQB >> 32) as u32).await?;
    cmd(h, eq0, 0, CTRL, Q_SIZE | log_q).await?;
    cmd(h, eq0, 0, CTRL, Q_CQN).await?; // SET_IRQN 0
    cmd(h, eq0, 0, CTRL, Q_PROD).await?;
    cmd(h, eq0, 0, CTRL, Q_CONS).await?;
    cmd(h, eq0, 0, CTRL, EQ_ENABLE | 1).await?;
    cmd(h, eq0, 0, CTRL, ARM | 1).await?;
    for (q, base) in [(0u64, CQRX), (1, CQTX)] {
        cmd(h, cq_base, q, CTRL, EQ_ENABLE).await?;
        cmd(h, cq_base, q, 0, base as u32).await?;
        cmd(h, cq_base, q, 4, (base >> 32) as u32).await?;
        cmd(h, cq_base, q, CTRL, Q_SIZE | log_q).await?;
        cmd(h, cq_base, q, CTRL, Q_CQN).await?; // SET_EQN 0
        cmd(h, cq_base, q, CTRL, Q_PROD).await?;
        cmd(h, cq_base, q, CTRL, Q_CONS).await?;
        cmd(h, cq_base, q, CTRL, EQ_ENABLE | 1).await?;
        cmd(h, cq_base, q, CTRL, ARM | 1).await?;
    }
    // RXQ 0 (CQ 0) with 16 buffer descriptors, TXQ 0 (CQ 1)
    for (w, ring, cqn) in [(rxq0, RXR, 0u32), (txq0, TXR, 1)] {
        cmd(h, w, 0, CTRL, EQ_ENABLE).await?;
        cmd(h, w, 0, 0, ring as u32).await?;
        cmd(h, w, 0, 4, (ring >> 32) as u32).await?;
        cmd(h, w, 0, CTRL, Q_SIZE | log_q).await?; // descriptor block size 1: bits 15:8 = 0
        cmd(h, w, 0, CTRL, Q_CQN | cqn).await?;
        cmd(h, w, 0, CTRL, Q_PROD).await?;
        cmd(h, w, 0, CTRL, Q_CONS).await?;
    }
    for i in 0..n {
        let mut d = [0u8; 16];
        d[4..8].copy_from_slice(&4096u32.to_le_bytes());
        d[8..16].copy_from_slice(&(RXBUF + i * 4096).to_le_bytes());
        h.host_mem_write(RXR + 16 * i, &d);
        h.host_mem_write(RXBUF + i * 4096, &vec![0u8; 4096]);
    }
    cmd(h, rxq0, 0, CTRL, Q_PROD | n as u32).await?;
    cmd(h, rxq0, 0, CTRL, EQ_ENABLE | 1).await?;
    cmd(h, txq0, 0, CTRL, EQ_ENABLE | 1).await?;
    // ports on, scheduler on, queue 0 scheduled
    w32(h, pctl.at + 0x10, 1).await?;
    w32(h, pctl.at + 0x14, 1).await?;
    w32(h, rr.at + 0x18, 1).await?;
    w32(h, rr_regs, 3).await?;
    r32(h, b0).await?; // all writes done
    // one packet: 1024 bytes 0..255 repeating, as the design's own test; data 10 bytes into its buffer
    let data: Vec<u8> = (0..1024u32).map(|x| (x % 256) as u8).collect();
    h.host_mem_write(TXBUF + 10, &data);
    let mut d = [0u8; 16];
    d[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
    d[8..16].copy_from_slice(&(TXBUF + 10).to_le_bytes());
    h.host_mem_write(TXR, &d);
    cmd(h, txq0, 0, CTRL, Q_PROD | 1).await?;
    // wait for the RX completion (CQ 0 record 0, valid = bit 31 of its last word set while the consumer pointer is 0)
    h.wait_until("the RX completion record", |h| le32(&h.host_mem_read(CQRX + 28, 4), 0) & 0x8000_0000 != 0).await?;
    h.wait_until("the TX completion record", |h| le32(&h.host_mem_read(CQTX + 28, 4), 0) & 0x8000_0000 != 0).await?;
    let (rc, tc) = (h.host_mem_read(CQRX, 32), h.host_mem_read(CQTX, 32));
    let len = usize::from(u16::from_le_bytes([rc[4], rc[5]]));
    h.check(len == data.len(), &format!("RX completion: length {len}, sent {}", data.len()));
    h.check(u16::from_le_bytes([rc[2], rc[3]]) == 0, "RX completion: ring index 0");
    h.check(u16::from_le_bytes([tc[2], tc[3]]) == 0, "TX completion: ring index 0");
    let got = h.host_mem_read(RXBUF, len.min(4096));
    let bad = (0..len.min(data.len())).filter(|&i| got[i] != data[i]).count();
    h.check(bad == 0, &format!("looped-back packet: {bad} of {} bytes differ", data.len()));
    let rx_csum = u16::from_le_bytes([rc[14], rc[15]]);
    // the design's test asserts `rx_checksum == ~scapy.checksum(data[14:]) & 0xffff`; scapy's checksum is the complemented ones' complement sum, so that is the sum
    let want = csum(&data[14..]);
    h.check(rx_csum == want, &format!("RX checksum {rx_csum:#06x}, want {want:#06x} (ones' complement sum of data[14:])"));
    // events and interrupts: the EQ has completion events for both CQs and MSI-X vector 0 was sent
    h.wait_until("the MSI-X message of vector 0", |h| h.host_mem_read(MSIX_ADDR, 4) == MSIX_DATA.to_le_bytes()).await?;
    let ev = h.host_mem_read(EQB, 32);
    h.check(u16::from_le_bytes([ev[0], ev[1]]) == 0 && le32(&ev, 28) & 0x8000_0000 != 0, &format!("event 0: {:02x?}", &ev[..8]));
    let (rd, wr, msi) = h.served;
    h.print(&format!("PCIE4: corundum_mqnic: served {rd} endpoint reads, {wr} endpoint writes, {msi} MSIs"));
    Ok(())
}
