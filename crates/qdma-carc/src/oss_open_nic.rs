// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host program of the Xilinx/open-nic-shell run (`tools/oss/open_nic.sh`, `docs/ref/oss-open-nic.md`): the register sequence of the
//! design's own driver (open-nic-driver) against the unmodified shell: enumerate, wait for the shell's power-up reset, read the system
//! configuration and the function registers through BAR2 (the AXI4-Lite master of the QDMA, 4 MB, through the design's clock converter and
//! address-map crossbars), program the QDMA contexts of queue 0 (AXI-Stream, internal descriptors, completion ring), post C2H buffers, send
//! Ethernet frames on H2C and receive them on C2H after the CMAC stand-in loopback, completion entry in the design's own format.

use crate::driver::*;
use crate::programs::{Qd, Rec, RING, TIMEOUT};
use pcie4_carc::host::Host;
use pcie4_carc::programs::pattern;

// BAR2 address map of the shell (src/system_config/system_config_address_map.sv)
const SYSCFG: u64 = 0x0000;
const QDMA_FUNC: u64 = 0x1000;
const QDMA_SUB: u64 = QDMA_FUNC + 0x4000; // the subsystem's own register block sits at 0x4000 inside the QDMA subsystem window (0x1000..0x5FFF)
const ADAPTER: u64 = 0xB000;
const BUILD_TIMESTAMP: u64 = SYSCFG; // RO, the module parameter BUILD_TIMESTAMP (default 0x01010000)
const SYSTEM_STATUS: u64 = SYSCFG + 0x8; // RO bit 0: system reset done
const SHELL_STATUS: u64 = SYSCFG + 0x10;
const USER_STATUS: u64 = SYSCFG + 0x18;
const QCONF: u64 = QDMA_FUNC; // [31:16] base queue, [15:0] number of queues

async fn r32(h: &mut Host, a: u64) -> Result<u32, String> {
    let b = h.mem_read(a, 4).await?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

async fn w32(h: &mut Host, a: u64, v: u32) -> Result<(), String> {
    h.mem_write(a, &v.to_le_bytes()).await
}

async fn r64(h: &mut Host, a: u64) -> Result<u64, String> {
    Ok(u64::from(r32(h, a).await?) | u64::from(r32(h, a + 4).await?) << 32)
}

/// An Ethernet II frame of `len` bytes: destination / source MAC, ethertype 0x0800, an IPv4 + UDP header and a pattern payload.
fn frame(len: usize, seed: u64) -> Vec<u8> {
    let mut f = pattern(seed, len);
    f[0..6].copy_from_slice(&[0x02, 0x00, 0x00, 0x00, 0x00, 0x01]);
    f[6..12].copy_from_slice(&[0x02, 0x00, 0x00, 0x00, 0x00, 0x02]);
    f[12..14].copy_from_slice(&[0x08, 0x00]);
    f[14] = 0x45; // IPv4, 20-byte header
    f[23] = 17; // UDP
    f
}

pub async fn open_nic(h: &mut Host) -> Result<(), String> {
    let qd = Qd::setup_with(h, 4 << 20).await?;
    let id = h.cfg_read(0).await?;
    let class = h.cfg_read(8).await? >> 8;
    h.check(id == 0x903f_10ee, &format!("IDs {id:#x}"));
    h.check(class == 0x02_8000, &format!("class code {class:#x} (network controller, the design's pf0_class_code_qdma)"));
    let lite = qd.lite;
    // the shell resets itself at power-up (system_config_register: reg_system_rst = 1 until every submodule reported done)
    let mut st = 0;
    for _ in 0..400 {
        st = r32(h, lite + SYSTEM_STATUS).await?;
        if st & 1 == 1 {
            break;
        }
        h.idle(200).await;
    }
    h.check(st & 1 == 1, &format!("system reset done (SYSTEM_STATUS {st:#x})"));
    let ts = r32(h, lite + BUILD_TIMESTAMP).await?;
    h.check(ts == 0x0101_0000, &format!("BUILD_TIMESTAMP {ts:#x}"));
    let (ss, us) = (r32(h, lite + SHELL_STATUS).await?, r32(h, lite + USER_STATUS).await?);
    h.print(&format!("PCIE4: open_nic: SHELL_STATUS {ss:#x} USER_STATUS {us:#x}"));
    // a register the design does not implement reads 0xDEADBEEF (its convention, system_config_register)
    let unmapped = r32(h, lite + SYSCFG + 0x40).await?;
    h.check(unmapped == 0xdead_beef, &format!("unmapped system register {unmapped:#x}"));
    // function registers: one queue at base 0
    w32(h, lite + QCONF, 1).await?;
    let q = r32(h, lite + QCONF).await?;
    h.check(q == 1, &format!("queue configuration {q:#x}"));
    let sub = r32(h, lite + QDMA_SUB + 0x10).await?;
    h.check(sub == 0xdead_beef, &format!("QDMA subsystem register block {sub:#x} (its default for an unimplemented register)"));
    // an address in no range of the system crossbar: the AXI4-Lite master BAR answers with a decode error, which the QDMA turns into a
    // completer abort (completion status 4) [shell behaviour, PG302 leaves the mapping of AXI errors open]
    let hole = r32(h, lite + 0x35_0000).await;
    h.check(hole.is_err_and(|e| e.contains("completion status 0x4")), "a read of an address in no crossbar range completes with completer abort");

    // queue 0: H2C stream (16-byte descriptors, internal mode), C2H stream (8-byte buffer descriptors), completion ring (8-byte entries)
    let (h2c_ring, c2h_ring, cmpt_ring) = (0x10_0000u64, 0x20_0000u64, 0x30_0000u64);
    let qid = 0u32;
    let mut r = Rec::default();
    Queue { qid, func: 0, c2h: false, mm: false, ring_idx: 0, ring_base: h2c_ring, dsc_sz: 1, wbk: true, wbi_chk: true, ..Default::default() }.enable(&mut r);
    Queue { qid, func: 0, c2h: true, mm: false, ring_idx: 0, ring_base: c2h_ring, dsc_sz: 0, fcrd: false, ..Default::default() }.enable(&mut r);
    let cc = CmptCfg { qid, func: 0, ring_idx: 0, base: cmpt_ring, desc_size: 0, trig: 1, en_int: true, en_stat: true, vec: 5, aggr: false, counter_idx: 0, timer_idx: 0, ovf_chk_dis: false };
    c2h_st_extras(&mut r, qid, 3, &cc); // buffer size index 3 = 4096 B
    qd.apply(h, &r).await?;
    for i in 0..16u64 {
        h.host_mem_write(c2h_ring + 8 * i, &(0x70_0000 + 0x1000 * i).to_le_bytes());
    }
    let mut r = Rec::default();
    c2h_pidx(&mut r, Q_BASE_PF, qid, 16, false);
    cmpt_cidx(&mut r, Q_BASE_PF, qid, 0, true, true, 1, 0, 0);
    qd.apply(h, &r).await?;

    // Ethernet frames through H2C -> p2p box -> packet adapter -> CMAC (loopback) -> adapter -> box -> C2H
    let sizes = [64usize, 590, 1514];
    let (mut pidx, mut cidx) = (0u32, 0u32);
    let (mut sent_bytes, mut used) = (0u64, 0u64);
    for (k, len) in sizes.iter().enumerate() {
        let f = frame(*len, 90 + k as u64);
        let src = 0x50_0000 + 0x1_0000 * k as u64;
        h.host_mem_write(src, &f);
        let mut d = [0u8; 16];
        d[0..4].copy_from_slice(&(*len as u32).to_le_bytes()); // metadata: the design takes the packet size from it (qdma_subsystem_h2c: tuser = mdata[15:0])
        d[4..6].copy_from_slice(&(*len as u16).to_le_bytes());
        d[8..16].copy_from_slice(&src.to_le_bytes());
        h.host_mem_write(h2c_ring + 16 * u64::from(pidx), &d);
        pidx = (pidx + 1) % (RING - 1);
        let mut r = Rec::default();
        h2c_pidx(&mut r, Q_BASE_PF, qid, pidx, false);
        qd.apply(h, &r).await?;
        h.wait_msi(5, TIMEOUT).await?;
        // the completion entry: the design's own (qdma_subsystem_c2h): [63:48] packet id, [47:32] length, [26:16] qid; the DMA stamps the color
        let ent = u64::from_le_bytes(h.host_mem_read(cmpt_ring + 8 * u64::from(cidx), 8).try_into().unwrap());
        let (plen, pqid, pid) = (ent >> 32 & 0xffff, ent >> 16 & 0x7ff, ent >> 48);
        h.check(plen == *len as u64 && pqid == u64::from(qid) && pid == k as u64 + 1 && ent >> 1 & 1 == 1, &format!("frame {k}: completion entry {ent:#x} (length {plen}, qid {pqid}, packet id {pid})"));
        let nbuf = (*len as u64).div_ceil(4096);
        let got = h.host_mem_read(0x70_0000 + 0x1000 * used, *len);
        let first = got.iter().zip(&f).position(|(a, b)| a != b);
        h.check(got == f, &format!("frame {k}: {len} bytes through the H2C -> CMAC loopback -> C2H path (first difference at byte {first:?})"));
        used += nbuf;
        sent_bytes += *len as u64;
        cidx = (cidx + 1) % (RING - 1);
        let mut r = Rec::default();
        cmpt_cidx(&mut r, Q_BASE_PF, qid, cidx, true, true, 1, 0, 0);
        qd.apply(h, &r).await?;
    }
    // the packet adapter's counters (BAR2 0xB000): TX packets / bytes, RX packets / bytes
    let (txp, txb) = (r64(h, lite + ADAPTER).await?, r64(h, lite + ADAPTER + 0x8).await?);
    let (rxp, rxb) = (r64(h, lite + ADAPTER + 0x20).await?, r64(h, lite + ADAPTER + 0x28).await?);
    h.print(&format!("PCIE4: open_nic: adapter TX {txp} packets {txb} bytes, RX {rxp} packets {rxb} bytes"));
    h.check(txp == sizes.len() as u64 && rxp == sizes.len() as u64, &format!("adapter counters: {txp} packets sent, {rxp} received"));
    // DESIGN BUG (open-nic-shell, not the shell): packet_adapter_rx samples `pkt_size` of axi_stream_size_counter in the cycle of the
    // packet's last beat, but that counter registers the size one cycle later, so every packet adds the size of the PREVIOUS packet to
    // RX_BYTES_RECV (the first adds 0). The counter therefore reads the sum of all but the last packet; the TX counter (sized from the
    // H2C metadata) is exact. The expectation below is that observed, specified behaviour of the design.
    let lag = sent_bytes - *sizes.last().unwrap() as u64;
    h.check(txb == sent_bytes, &format!("adapter TX byte counter {txb}, {sent_bytes} sent"));
    h.check(rxb == lag, &format!("adapter RX byte counter {rxb}: the design adds each packet's size one packet late ({lag} = {sent_bytes} - the last packet)"));
    Ok(())
}
