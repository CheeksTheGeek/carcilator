// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host programs for the xdma shell (`+PCIE4_HOST=<name>`), written the way the Linux driver drives the IP: descriptor chains in
//! host memory, SGDMA first-descriptor registers, channel control, interrupt enables, completion by MSI, status read-back.
//! Each transfer is checked byte for byte.

use pcie4_carc::host::Host;
use pcie4_carc::programs::{pattern, register, ExtraFn};
use std::future::Future;
use std::pin::Pin;

type Fut<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn mm_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xdma_mm(h))
}
fn st_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xdma_st(h))
}
fn irq_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xdma_irq(h))
}
fn msix_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xdma_msix(h))
}
fn regs_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xdma_regs(h))
}
fn uart_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::oss_xdma_uart::xdma_uart(h))
}
fn poll_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xdma_poll(h))
}

fn dsc_mm_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::dsc_programs::xdma_dsc_mm(h))
}
fn dsc_st_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::dsc_programs::xdma_dsc_st(h))
}
fn multi_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::misc_programs::xdma_multi(h))
}
fn perf_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::misc_programs::xdma_perf(h))
}
fn mgmt_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::misc_programs::xdma_mgmt(h))
}
fn noninc_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::misc_programs::xdma_noninc(h))
}
fn a3_slave_errors_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::bridge_programs::a3_slave_errors(h))
}
fn a3_master_errors_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::bridge_programs::a3_master_errors(h))
}
fn bridge_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(crate::bridge_programs::xdma_bridge(h))
}

/// Register the xdma host programs with the pcie4-carc program table (call before the core is built).
pub fn register_all() {
    for (n, f) in [
        ("xdma_mm", mm_entry as ExtraFn),
        ("xdma_st", st_entry),
        ("xdma_irq", irq_entry),
        ("xdma_msix", msix_entry),
        ("xdma_regs", regs_entry),
        ("xdma_poll", poll_entry),
        ("xdma_dsc_mm", dsc_mm_entry),
        ("xdma_dsc_st", dsc_st_entry),
        ("xdma_bridge", bridge_entry),
        ("a3_master_errors", a3_master_errors_entry),
        ("a3_slave_errors", a3_slave_errors_entry),
        ("xdma_multi", multi_entry),
        ("xdma_perf", perf_entry),
        ("xdma_noninc", noninc_entry),
        ("xdma_mgmt", mgmt_entry),
        ("xdma_uart", uart_entry),
    ] {
        register(n, f);
    }
}

pub const NAMES: &[&str] = &["xdma_mm", "xdma_st", "xdma_irq", "xdma_msix", "xdma_regs", "xdma_poll", "xdma_dsc_mm", "xdma_dsc_st", "xdma_bridge", "a3_master_errors", "a3_slave_errors", "xdma_multi", "xdma_perf", "xdma_mgmt", "xdma_noninc", "xdma_uart"];

pub(crate) const H2C: u32 = 0x0000;
pub(crate) const C2H: u32 = 0x1000;
const IRQ: u32 = 0x2000;
const SG: u32 = 0x4000;

const DESC_MAGIC: u32 = 0xAD4B_0000;
const D_STOP: u32 = 1;
const D_COMPLETED: u32 = 2;
const D_EOP: u32 = 0x10;

/// The driver's control value to start an engine (IE bits for errors, stopped, completed + RUN).
pub(crate) const CTRL_START: u32 = 1 | 1 << 1 | 1 << 2 | 1 << 3 | 1 << 4 | 0x1f << 9 | 0x1f << 19;
pub(crate) const CTRL_STOP: u32 = CTRL_START & !1;

pub struct Dma {
    pub cfg: u64,
    pub user: Option<u64>,
}

impl Dma {
    /// Find the register BAR the way the driver does (identifiers at 0x2000 / 0x3000) and the other memory BAR as the user BAR.
    pub async fn find(h: &mut Host) -> Result<Dma, String> {
        let en = h.enumerate().await?;
        let (mut cfg, mut user) = (None, None);
        for (i, &(base, size)) in en.bars.iter().enumerate() {
            if size == 0 || en.bar_is_io[i] {
                continue;
            }
            if size >= 0x8000 && cfg.is_none() {
                let a = h.mem_read(base + 0x2000, 4).await?;
                let b = h.mem_read(base + 0x3000, 4).await?;
                let (a, b) = (u32::from_le_bytes([a[0], a[1], a[2], a[3]]), u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                if a & 0xffff_0000 == 0x1fc2_0000 && b & 0xffff_0000 == 0x1fc3_0000 {
                    cfg = Some(base);
                    continue;
                }
            }
            if user.is_none() {
                user = Some(base);
            }
        }
        Ok(Dma { cfg: cfg.ok_or("no BAR carries the XDMA IRQ and config block identifiers")?, user })
    }

    pub async fn rd(&self, h: &mut Host, off: u32) -> Result<u32, String> {
        let v = h.mem_read(self.cfg + u64::from(off), 4).await?;
        Ok(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }

    pub async fn wr(&self, h: &mut Host, off: u32, v: u32) -> Result<(), String> {
        h.mem_write(self.cfg + u64::from(off), &v.to_le_bytes()).await
    }
}

/// libxdma's xdma_get_next_adj: adjacent descriptors after the one at `next_lo`, blocks aligned to 64 descriptors.
fn next_adj(remaining: usize, next_lo: u64) -> u32 {
    if remaining <= 1 {
        return 0;
    }
    let idx = (((next_lo & 4095) >> 5) % 64) as usize;
    (64 - idx - 1).min(remaining - 1) as u32
}

/// Build a chain at `at`: (src, dst, len) per descriptor; the last gets STOP | COMPLETED | EOP (as libxdma transfer_init).
/// `c2h_wb`: for C2H stream, the result buffer address of descriptor 0 (one 32-byte result each, as libxdma).
fn build_chain(descs: &[(u64, u64, u32)], at: u64, c2h_wb: Option<u64>) -> Vec<u8> {
    let n = descs.len();
    let mut out = Vec::with_capacity(32 * n);
    for (i, &(src, dst, len)) in descs.iter().enumerate() {
        let next = at + 32 * (i as u64 + 1);
        let mut control = DESC_MAGIC;
        if i + 1 == n {
            control |= D_STOP | D_EOP | D_COMPLETED;
        }
        control |= next_adj(n - i - 1, next) << 8;
        let src = c2h_wb.map_or(src, |w| w + 32 * i as u64);
        for w in [control, len, src as u32, (src >> 32) as u32, dst as u32, (dst >> 32) as u32, next as u32, (next >> 32) as u32] {
            out.extend_from_slice(&w.to_le_bytes());
        }
    }
    out
}

/// One engine run: descriptors at `at`, channel `ch` of block `blk` (H2C / C2H), wait for the MSI, read back status.
#[allow(clippy::too_many_arguments)]
pub async fn run_engine(h: &mut Host, d: &Dma, blk: u32, ch: u32, chain: &[u8], at: u64, n: usize, timeout: u64) -> Result<(u32, u32), String> {
    let reg = blk + ch * 0x100;
    h.host_mem_write(at, chain);
    let sg = SG + blk + ch * 0x100;
    d.wr(h, sg + 0x80, at as u32).await?;
    d.wr(h, sg + 0x84, (at >> 32) as u32).await?;
    d.wr(h, sg + 0x88, next_adj(n, at)).await?;
    d.wr(h, reg + 0x90, CTRL_START & !1).await?; // interrupt enable mask: the same bits as the control IE bits
    d.wr(h, reg + 0x04, CTRL_START).await?;
    h.wait_msi(0, timeout).await?;
    let st = d.rd(h, reg + 0x44).await?; // status, read-clear (as libxdma engine_status_read(clear))
    let cdc = d.rd(h, reg + 0x48).await?;
    d.wr(h, reg + 0x04, CTRL_STOP).await?; // engine_service_shutdown
    Ok((st, cdc))
}

/// Enable the channel interrupts the way libxdma does (channel_interrupts_enable) for `mask`.
pub(crate) async fn irq_on(h: &mut Host, d: &Dma, mask: u32) -> Result<(), String> {
    d.wr(h, IRQ + 0x14, mask).await
}

async fn xdma_regs(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let id = |v: u32| (v >> 20 & 0xfff, v >> 16 & 0xf, v >> 8 & 0xf);
    let h0 = d.rd(h, H2C).await?;
    let c0 = d.rd(h, C2H).await?;
    h.check(id(h0) == (0x1fc, 0, 0), &format!("H2C0 identifier {h0:#x}"));
    h.check(id(c0) == (0x1fc, 1, 0), &format!("C2H0 identifier {c0:#x}"));
    let i = d.rd(h, IRQ).await?;
    h.check(i >> 16 == 0x1fc2, &format!("IRQ identifier {i:#x}"));
    let c = d.rd(h, 0x3000).await?;
    h.check(c >> 16 == 0x1fc3, &format!("config identifier {c:#x}"));
    d.wr(h, IRQ + 0x14, 0x3).await?;
    let e = d.rd(h, IRQ + 0x10).await?;
    h.check(e == 3, &format!("channel_int_enable w1s: {e:#x}"));
    d.wr(h, IRQ + 0x18, 0x1).await?;
    let e = d.rd(h, IRQ + 0x10).await?;
    h.check(e == 2, &format!("channel_int_enable w1c: {e:#x}"));
    d.wr(h, H2C + 0x04, 0x3e).await?;
    d.wr(h, H2C + 0x08, 0x1000).await?;
    d.wr(h, H2C + 0x0c, 0x2).await?;
    let c = d.rd(h, H2C + 0x04).await?;
    h.check(c == (0x3e | 0x1000) & !0x2 && c & 1 == 0, &format!("control w1s/w1c: {c:#x}"));
    h.print("PCIE4: xdma_regs: identifiers and w1s/w1c registers ok");
    Ok(())
}

/// Memory-mapped: H2C of several descriptor chains into the card's memory, C2H back, byte for byte.
async fn xdma_mm(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    irq_on(h, &d, 0x3).await?; // H2C0 = bit 0, C2H0 = bit 1
    // (host source, card address, length) of each descriptor of each transfer: unaligned, page-crossing, short, big
    #[allow(clippy::type_complexity)]
    let cases: [(&str, Vec<(u64, u64, u32)>); 5] = [
        ("one 4 KB page", vec![(0x1000_0000, 0x0, 4096)]),
        ("three descriptors, odd lengths", vec![(0x1000_2003, 0x1000, 100), (0x1000_4000, 0x1064, 4000), (0x1000_9ff1, 0x2004, 17)]),
        ("two pages across a 4 KB boundary", vec![(0x1001_0ff0, 0x3000, 0x1000)]),
        ("16 x 4 KB (64 KB)", (0..16).map(|k| (0x1002_0000 + 0x1000 * k, 0x4000 + 0x1000 * k, 4096)).collect()),
        ("above 4 GB host address", vec![(0x2_0000_0040, 0xa000, 1500)]),
    ];
    let mut total = 0u64;
    for (k, (what, descs)) in cases.iter().enumerate() {
        // fill the host sources, record the expected card image
        let mut want: Vec<(u64, Vec<u8>)> = Vec::new();
        for (j, &(src, dst, len)) in descs.iter().enumerate() {
            let data = pattern(0x1d0 + 16 * k as u64 + j as u64, len as usize);
            h.host_mem_write(src, &data);
            want.push((dst, data));
        }
        let at = 0x1100_0000 + 0x1000 * k as u64;
        let chain = build_chain(descs, at, None);
        let (st, cdc) = run_engine(h, &d, H2C, 0, &chain, at, descs.len(), 8_000_000).await?;
        h.check(cdc == descs.len() as u32, &format!("{what}: H2C completed descriptor count {cdc}, want {}", descs.len()));
        h.check(st & 0x7 == 0x6 && st & 0x1 == 0, &format!("{what}: H2C status {st:#x}: want stopped+completed, not busy"));
        h.check(st & !0x7 == 0, &format!("{what}: H2C status {st:#x} has error bits"));
        // C2H: read the card memory back into fresh host buffers
        let mut back = Vec::new();
        let cdescs: Vec<(u64, u64, u32)> = descs
            .iter()
            .enumerate()
            .map(|(j, &(_, dst, len))| {
                let host = 0x1800_0000 + 0x10_0000 * k as u64 + 0x2_0000 * j as u64 + 0x30;
                back.push((host, len as usize));
                (dst, host, len)
            })
            .collect();
        for &(host, len) in &back {
            h.host_mem_write(host, &vec![0xa5; len]);
        }
        let at2 = 0x1200_0000 + 0x1000 * k as u64;
        let chain2 = build_chain(&cdescs, at2, None);
        // for MM C2H the descriptor's src is the card address and dst the host address (build_chain's tuple order)
        let (st, cdc) = run_engine(h, &d, C2H, 0, &chain2, at2, cdescs.len(), 8_000_000).await?;
        h.check(cdc == descs.len() as u32, &format!("{what}: C2H completed descriptor count {cdc}"));
        h.check(st & 0x7 == 0x6 && st & !0x7 == 0, &format!("{what}: C2H status {st:#x}"));
        let mut bad = 0;
        for (j, ((host, len), (_, data))) in back.iter().zip(want.iter()).enumerate() {
            let got = h.host_mem_read(*host, *len);
            let n = (0..*len).filter(|&i| got[i] != data[i]).count();
            if n != 0 {
                h.print(&format!("PCIE4: ***Error --- {what}: descriptor {j}: {n} of {len} byte(s) differ"));
            }
            bad += n;
            total += *len as u64;
        }
        h.check(bad == 0, &format!("{what}: {bad} byte(s) differ after H2C then C2H"));
        h.print(&format!("PCIE4: xdma_mm: {what}: {} descriptors each way checked", descs.len()));
    }
    h.print(&format!("PCIE4: xdma_mm: {total} bytes verified after H2C then C2H"));
    Ok(())
}

/// Stream: H2C of packets into the user's loopback, C2H back with the writeback result checked.
async fn xdma_st(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    irq_on(h, &d, 0x3).await?;
    let mut total = 0u64;
    for (k, &len) in [64u32, 1000, 4096, 5000, 17].iter().enumerate() {
        let data = pattern(0x57 + k as u64, len as usize);
        let src = 0x1000_0000 + 0x1_0000 * k as u64 + 3;
        h.host_mem_write(src, &data);
        // the loopback FIFO holds the packet; C2H first (it waits on the stream), H2C then feeds it: start C2H, then H2C
        let dst = 0x1800_0000 + 0x1_0000 * k as u64 + 8;
        let wb = 0x1900_0000 + 0x100 * k as u64;
        h.host_mem_write(dst, &vec![0x5a; len as usize + 64]);
        h.host_mem_write(wb, &[0u8; 32]);
        let at_c = 0x1200_0000 + 0x1000 * k as u64;
        let at_h = 0x1100_0000 + 0x1000 * k as u64;
        let c_chain = build_chain(&[(0, dst, 8192)], at_c, Some(wb));
        let h_chain = build_chain(&[(src, 0, len)], at_h, None);
        h.host_mem_write(at_c, &c_chain);
        h.host_mem_write(at_h, &h_chain);
        for (blk, at, n) in [(C2H, at_c, 1), (H2C, at_h, 1)] {
            let sg = SG + blk;
            d.wr(h, sg + 0x80, at as u32).await?;
            d.wr(h, sg + 0x84, (at >> 32) as u32).await?;
            d.wr(h, sg + 0x88, next_adj(n, at)).await?;
            d.wr(h, blk + 0x90, CTRL_START & !1).await?;
            d.wr(h, blk + 0x04, CTRL_START).await?;
        }
        h.wait_msi(0, 8_000_000).await?;
        h.wait_msi(0, 8_000_000).await?;
        let stc = d.rd(h, C2H + 0x44).await?;
        let sth = d.rd(h, H2C + 0x44).await?;
        let (cc, ch) = (d.rd(h, C2H + 0x48).await?, d.rd(h, H2C + 0x48).await?);
        d.wr(h, C2H + 0x04, CTRL_STOP).await?;
        d.wr(h, H2C + 0x04, CTRL_STOP).await?;
        h.check(cc == 1 && ch == 1, &format!("packet {k}: completed counts C2H {cc} H2C {ch}"));
        h.check(stc & !0x7 == 0 && sth & !0x7 == 0, &format!("packet {k}: status C2H {stc:#x} H2C {sth:#x}"));
        let res = h.host_mem_read(wb, 8);
        let (rs, rl) = (u32::from_le_bytes([res[0], res[1], res[2], res[3]]), u32::from_le_bytes([res[4], res[5], res[6], res[7]]));
        h.check(rs & 1 == 1 && rl == len, &format!("packet {k}: writeback status {rs:#x} length {rl}, want EOP and {len}"));
        let got = h.host_mem_read(dst, len as usize);
        let bad = (0..len as usize).filter(|&i| got[i] != data[i]).count();
        h.check(bad == 0, &format!("packet {k}: {bad} of {len} byte(s) differ"));
        let guard = h.host_mem_read(dst + u64::from(len), 64);
        h.check(guard.iter().all(|&b| b == 0x5a), &format!("packet {k}: bytes after the packet were written"));
        total += u64::from(len);
        h.print(&format!("PCIE4: xdma_st: packet {k}: {len} bytes H2C -> loopback -> C2H checked"));
    }
    h.print(&format!("PCIE4: xdma_st: {total} bytes verified through the stream loopback"));
    Ok(())
}

/// User interrupts (usr_irq_req) and the AXI4-Lite BAR: the reference design's registers at the user BAR: 0x00 scratch,
/// 0x04 [0] drives usr_irq_req[0] (held until cleared), 0x08 = 0x5d0a_0001.
async fn xdma_irq(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let user = d.user.ok_or("no user (AXI4-Lite) BAR")?;
    let w = |v: u32| v.to_le_bytes();
    let id = h.mem_read(user + 8, 4).await?;
    h.check(u32::from_le_bytes([id[0], id[1], id[2], id[3]]) == 0x5d0a_0001, &format!("user design id {id:x?}"));
    for (k, v) in [0x1234_5678u32, 0xdead_beef, 0, 0xffff_ffff].iter().enumerate() {
        h.mem_write(user, &w(*v)).await?;
        let r = h.mem_read(user, 4).await?;
        h.check(r == w(*v), &format!("AXI-Lite scratch round trip {k}: {r:x?}"));
    }
    // byte enables through the AXI-Lite strobes
    h.mem_write(user, &w(0x1122_3344)).await?;
    h.mem_write(user + 1, &[0xaa]).await?;
    let r = h.mem_read(user, 4).await?;
    h.check(r == w(0x1122_aa44), &format!("byte write through wstrb: {r:x?}"));
    // a multi-DW read of the lite space
    let r = h.mem_read(user, 16).await?;
    h.check(r.len() == 16 && r[..4] == w(0x1122_aa44), &format!("4 DW read: {r:x?}"));
    // user interrupt 0
    d.wr(h, IRQ + 0x08, 1).await?; // user_int_enable w1s
    h.mem_write(user + 4, &w(1)).await?;
    h.wait_msi(0, 4_000_000).await?;
    let req = d.rd(h, IRQ + 0x40).await?;
    h.check(req & 1 == 1, &format!("user_int_request {req:#x} while usr_irq_req is held"));
    let pend = d.rd(h, IRQ + 0x48).await?;
    h.check(pend & 1 == 1, &format!("user_int_pending {pend:#x}"));
    d.wr(h, IRQ + 0x0c, 1).await?; // the ISR disables, services, the user clears its source
    h.mem_write(user + 4, &w(0)).await?;
    h.idle(200).await;
    let req = d.rd(h, IRQ + 0x40).await?;
    h.check(req == 0, &format!("user_int_request {req:#x} after the source cleared"));
    // masked: no new MSI while disabled
    h.mem_write(user + 4, &w(1)).await?;
    h.idle(2000).await;
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("MSI while the user interrupt is disabled: {extra:x?}"));
    d.wr(h, IRQ + 0x08, 1).await?; // enabling with the source still up is a new request
    h.wait_msi(0, 4_000_000).await?;
    h.mem_write(user + 4, &w(0)).await?;
    h.print("PCIE4: xdma_irq: AXI4-Lite BAR and user interrupt ok");
    Ok(())
}

async fn rd32(h: &mut Host, a: u64) -> Result<u32, String> {
    let b = h.mem_read(a, 4).await?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// MSI-X delivery (configurations with `pf0_msix_enabled`; the enumeration enables MSI only): the table of the capability is
/// programmed by the host (entry = address, upper address, data, vector control), MSI-X is enabled with MSI off, user interrupt 0 is
/// routed to vector 5 through the IRQ block's user vector registers, and the message that arrives must carry the data of the table
/// entry. A masked entry holds the message (PBA bit set, nothing sent) until it is unmasked; the Function Mask holds every message;
/// an entry with address 0 never sends one.
async fn xdma_msix(h: &mut Host) -> Result<(), String> {
    use pcie4_carc::host::{MSI_ADDR, MSI_DATA};
    let en = h.enumerate().await?;
    let (ptr, n, bir, toff) = en.msix.ok_or("the endpoint has no MSI-X capability")?;
    h.check(n == crate::cfg::MSIX_VECTORS, &format!("MSI-X table size {n}"));
    let (base, size) = en.bars[bir];
    h.check(toff == u64::from(crate::cfg::MSIX_TABLE_OFF), &format!("MSI-X table offset {toff:#x}"));
    let pba = h.cfg_read(ptr + 8).await?;
    h.check(pba & 7 == bir as u32 && u64::from(pba & !7) == u64::from(crate::cfg::MSIX_PBA_OFF), &format!("MSI-X PBA register {pba:#x}"));
    h.check(size > toff + 16 * u64::from(n), "the table lies inside its BAR");
    // the DMA BAR holds the MSI-X table (the identifiers of the configuration block are checked), any other memory BAR is the user BAR
    let ids = (rd32(h, base + 0x2000).await?, rd32(h, base + 0x3000).await?);
    h.check(ids.0 & 0xffff_0000 == 0x1fc2_0000 && ids.1 & 0xffff_0000 == 0x1fc3_0000, &format!("the table's BAR carries the IRQ and config identifiers {ids:x?}"));
    let user = (0..6).find(|&k| k != bir && en.bars[k].1 != 0 && !en.bar_is_io[k]).map(|k| en.bars[k].0).ok_or("no user (AXI4-Lite) BAR")?;
    let d = Dma { cfg: base, user: Some(user) };
    let w = |v: u32| v.to_le_bytes();
    let tbl = base + toff;
    let pbar = base + u64::from(pba & !7);
    // every entry starts masked (Transport 1.4 3.5.2: vector control bit 0 resets to 1)
    for v in [0u64, 5, 6, 31] {
        let c = rd32(h, tbl + 16 * v + 12).await?;
        h.check(c & 1 == 1, &format!("table entry {v}: vector control {c:#x} at reset"));
    }
    // program vectors 5 (unmasked), 6 (left masked) and 7 (address 0, unmasked)
    for (v, addr, data, ctl) in [(5u32, MSI_ADDR as u32, u32::from(MSI_DATA) | 5, 0u32), (6, MSI_ADDR as u32, u32::from(MSI_DATA) | 6, 1), (7, 0, u32::from(MSI_DATA) | 7, 0)] {
        let mut e = Vec::new();
        for dw in [addr, (MSI_ADDR >> 32) as u32, data, ctl] {
            e.extend_from_slice(&w(dw));
        }
        h.mem_write(tbl + 16 * u64::from(v), &e).await?;
        let back = h.mem_read(tbl + 16 * u64::from(v), 16).await?;
        h.check(back == e, &format!("table entry {v} reads back {back:x?}"));
    }
    // MSI off, MSI-X on (Message Control bit 15)
    if let Some(mc) = en.msi_cap {
        let ctl = h.cfg_read(mc).await? >> 16;
        h.cfg_write(mc, (ctl & !1) << 16, 0xc).await?;
    }
    let ctl = h.cfg_read(ptr).await? >> 16;
    h.cfg_write(ptr, (ctl | 0x8000) << 16, 0xc).await?;
    let ctl = h.cfg_read(ptr).await? >> 16;
    h.check(ctl & 0x8000 != 0 && ctl & 0x4000 == 0, &format!("MSI-X Message Control {ctl:#x} after enable"));
    // user interrupt 0 -> vector 5
    d.wr(h, IRQ + 0x80, 5).await?;
    d.wr(h, IRQ + 0x08, 1).await?; // user_int_enable w1s
    h.mem_write(user + 4, &w(1)).await?;
    h.wait_msi(5, 4_000_000).await?;
    let p = rd32(h, pbar).await?;
    h.check(p & (1 << 5) == 0, "PBA bit 5 clear after the message was sent");
    d.wr(h, IRQ + 0x0c, 1).await?; // ISR: disable, clear the source, re-enable
    h.mem_write(user + 4, &w(0)).await?;
    h.idle(200).await;
    // a masked entry: the message is held, the pending bit is set
    d.wr(h, IRQ + 0x80, 6).await?;
    d.wr(h, IRQ + 0x08, 1).await?;
    h.mem_write(user + 4, &w(1)).await?;
    h.idle(3000).await;
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("MSI-X message of a masked vector was sent: {extra:x?}"));
    let p = rd32(h, pbar).await?;
    h.check(p & (1 << 6) != 0, &format!("PBA {p:#x}: bit 6 set while vector 6 is masked"));
    // unmasking sends it
    h.mem_write(tbl + 16 * 6 + 12, &w(0)).await?;
    h.wait_msi(6, 4_000_000).await?;
    let p = rd32(h, pbar).await?;
    h.check(p & (1 << 6) == 0, &format!("PBA {p:#x}: bit 6 clear after the held message was sent"));
    d.wr(h, IRQ + 0x0c, 1).await?;
    h.mem_write(user + 4, &w(0)).await?;
    h.idle(200).await;
    // the Function Mask (Message Control bit 14) holds every message, clearing it sends them
    let ctl = h.cfg_read(ptr).await? >> 16;
    h.cfg_write(ptr, (ctl | 0x4000) << 16, 0xc).await?;
    d.wr(h, IRQ + 0x80, 5).await?;
    d.wr(h, IRQ + 0x08, 1).await?;
    h.mem_write(user + 4, &w(1)).await?;
    h.idle(3000).await;
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("MSI-X message sent under the Function Mask: {extra:x?}"));
    h.cfg_write(ptr, ((ctl | 0x8000) & !0x4000) << 16, 0xc).await?;
    h.wait_msi(5, 4_000_000).await?;
    d.wr(h, IRQ + 0x0c, 1).await?;
    h.mem_write(user + 4, &w(0)).await?;
    h.idle(200).await;
    // an entry whose address is 0 never sends a message
    d.wr(h, IRQ + 0x80, 7).await?;
    d.wr(h, IRQ + 0x08, 1).await?;
    h.mem_write(user + 4, &w(1)).await?;
    h.idle(3000).await;
    let extra = h.pending_msis();
    h.check(extra.is_empty(), &format!("MSI-X message sent from an entry with address 0: {extra:x?}"));
    h.mem_write(user + 4, &w(0)).await?;
    h.print("PCIE4: xdma_msix: MSI-X table, mask, function mask and pending bits ok");
    Ok(())
}

/// Poll mode as libxdma runs it (`poll_mode=1`): no completion interrupts, control = RUN | POLL_MODE_WB | error enables, the completed
/// descriptor count written to host memory at the write-back address, which the driver polls (bit 31 = error, 23:0 = count).
async fn xdma_poll(h: &mut Host) -> Result<(), String> {
    let d = Dma::find(h).await?;
    let ctrl_poll: u32 = 1 | 1 << 3 | 1 << 4 | 1 << 26 | 0x1f << 9 | 0x1f << 19;
    let wb = [0x1700_0000u64, 0x1700_0100];
    let data = pattern(0xb011, 8192);
    h.host_mem_write(0x1000_0000, &data);
    let runs = [
        (H2C, vec![(0x1000_0000u64, 0x2000u64, 4096u32), (0x1000_1000, 0x3000, 4096)]),
        (C2H, vec![(0x2000, 0x1800_0000, 4096), (0x3000, 0x1800_1000, 4096)]),
    ];
    for (k, (blk, descs)) in runs.into_iter().enumerate() {
        let at = 0x1100_0000 + 0x1000 * k as u64;
        h.host_mem_write(wb[k], &0u32.to_le_bytes());
        h.host_mem_write(at, &build_chain(&descs, at, None));
        d.wr(h, blk + 0x88, wb[k] as u32).await?;
        d.wr(h, blk + 0x8c, (wb[k] >> 32) as u32).await?;
        d.wr(h, SG + blk + 0x80, at as u32).await?;
        d.wr(h, SG + blk + 0x84, (at >> 32) as u32).await?;
        d.wr(h, SG + blk + 0x88, next_adj(descs.len(), at)).await?;
        d.wr(h, blk + 0x04, ctrl_poll).await?;
        let mut count = 0;
        for _ in 0..2000 {
            h.idle(200).await;
            let w = h.host_mem_read(wb[k], 4);
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            if v & 0x00ff_ffff == descs.len() as u32 {
                count = v;
                break;
            }
        }
        h.check(count == descs.len() as u32, &format!("poll write-back {count:#x}, want count {} and no error", descs.len()));
        let st = d.rd(h, blk + 0x44).await?;
        h.check(st & 1 == 0, &format!("Busy after the poll write-back: status {st:#x}"));
        d.wr(h, blk + 0x04, ctrl_poll & !1).await?;
    }
    let got = h.host_mem_read(0x1800_0000, 8192);
    let bad = (0..8192).filter(|&i| got[i] != data[i]).count();
    h.check(bad == 0, &format!("{bad} byte(s) differ after H2C then C2H in poll mode"));
    h.print("PCIE4: xdma_poll: 8 KB H2C then C2H in poll mode, count write-back checked");
    Ok(())
}
