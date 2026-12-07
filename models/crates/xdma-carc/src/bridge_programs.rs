// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host program for AXI Bridge mode (`+PCIE4_HOST=xdma_bridge`), against the reference user design (`rtl/xdma_ref` `xdma_user_bridge`,
//! Rust twin `tests/model/bridge.rs`). Configuration it expects (`tools/xdma/samples/xdma_bridge128.json`): BAR0 128 KB -> AXI 0x0
//! (the user memory), BAR1 64 KB -> AXI 0x1000_0000 (the user's command block, `tap`), AXI BAR 0 = 0x4000_0000..=0x4000_FFFF (64 KB,
//! translation programmed at run time), AXI BAR 1 = 0x5000_0000..=0x5000_0FFF (4 KB) -> PCIe 0x1_2000_0000 (static, 64-bit).

use pcie4_carc::host::Host;
use pcie4_carc::programs::pattern;

pub fn pat(seed: u32, i: u32) -> u8 {
    (seed.wrapping_add(i).wrapping_mul(0x9E37_79B1) >> 24) as u8
}

pub const CMD_PROG: u32 = 2;
pub const CMD_WR: u32 = 4;
pub const CMD_RD: u32 = 8;
pub const CMD_IRQ: u32 = 0x10;
pub const CMD_FIXED: u32 = 0x20;
pub const CMD_INT: u32 = 0x40;

/// What the user design reports (BAR0 offsets 0x800..).
#[derive(Debug, Default)]
pub struct Status {
    pub mismatches: u32,
    pub resp: u32,
    pub info: u32,
    pub xlat_l: u32,
    pub decode: u32,
    pub int0: u32,
    pub int1: u32,
    pub int2: u32,
    pub decode_after: u32,
}

struct Bridge {
    mem: u64,
    ctl: u64,
}

fn u32le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

impl Bridge {
    async fn w32(&self, h: &mut Host, off: u64, v: u32) -> Result<(), String> {
        h.mem_write(self.ctl + off, &v.to_le_bytes()).await
    }

    /// Run one script on the user design and wait for its done word.
    #[allow(clippy::too_many_arguments)]
    async fn run(&self, h: &mut Host, cmd: u32, pcie: u64, len: u32, seed: u32, axi: u32) -> Result<Status, String> {
        h.mem_write(self.mem + 0x800, &0u32.to_le_bytes()).await?;
        for (off, v) in [(4, pcie as u32), (8, (pcie >> 32) as u32), (0xc, len), (0x10, seed), (0x14, axi)] {
            self.w32(h, off, v).await?;
        }
        self.w32(h, 0, cmd).await?;
        for _ in 0..4000 {
            h.idle(100).await;
            let d = h.mem_read(self.mem + 0x800, 4).await?;
            if u32le(&d) == 0x600d_0001 {
                let s = h.mem_read(self.mem + 0x804, 0x24).await?;
                let w = |i: usize| u32le(&s[4 * i..]);
                return Ok(Status {
                    mismatches: w(0),
                    resp: w(1),
                    info: w(2),
                    xlat_l: w(3),
                    decode: w(4),
                    int0: w(5),
                    int1: w(6),
                    int2: w(7),
                    decode_after: w(8),
                });
            }
        }
        Err(format!("the user design did not finish command {cmd:#x}"))
    }
}

pub async fn xdma_bridge(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    let (m, c) = (en.bars[0], en.bars[1]);
    h.check(m.1 == 0x20000 && c.1 == 0x10000, &format!("BAR sizes {:#x} / {:#x}, want 128 KB / 64 KB", m.1, c.1));
    let b = Bridge { mem: m.0, ctl: c.0 };
    let mut total = 0u64;

    // ---- PCIe -> AXI: BAR0 offsets reach the user memory at the same AXI address (PCIEBAR2AXIBAR_0 = 0), byte enables and bursts
    for (k, &(off, len)) in [(0x1000u64, 256usize), (0x2001, 1), (0x3002, 3), (0x4003, 100), (0x6000, 1000), (0x9ffd, 4099), (0x1_0004, 64)].iter().enumerate() {
        let guard = 8usize;
        let fill = vec![0xeeu8; len + 2 * guard];
        h.mem_write(b.mem + off - guard as u64, &fill).await?;
        let data = pattern(0xb0 + k as u64, len);
        h.mem_write(b.mem + off, &data).await?;
        let got = h.mem_read(b.mem + off - guard as u64, len + 2 * guard).await?;
        let mut want = fill.clone();
        want[guard..guard + len].copy_from_slice(&data);
        let bad = (0..want.len()).filter(|&i| got[i] != want[i]).count();
        h.check(bad == 0, &format!("BAR0 round trip {k} ({len} bytes at {off:#x}): {bad} byte(s) differ (guard bytes included)"));
        total += len as u64;
    }
    h.print(&format!("PCIE4: xdma_bridge: PCIe -> AXI: {total} bytes through BAR0 written and read back, byte enables and guards checked"));

    // ---- AXI -> PCIe through AXI BAR 0, translation register programmed over the AXI4-Lite control port
    let hbuf = 0x2_3000_0123u64;
    let len = 3000u32;
    let seed = 0x1234_5678u32;
    h.host_mem_write(hbuf - 16, &vec![0xcc; len as usize + 32]);
    let s = b.run(h, CMD_PROG | CMD_WR | CMD_RD, hbuf, len, seed, 0x4000_0000 + (hbuf & 0xffff) as u32).await?;
    let got = h.host_mem_read(hbuf, len as usize);
    let bad = (0..len).filter(|&i| got[i as usize] != pat(seed, i)).count();
    h.check(bad == 0, &format!("AXI -> PCIe write through AXI BAR 0: {bad} of {len} host byte(s) differ"));
    let guard = h.host_mem_read(hbuf - 16, 16);
    let guard2 = h.host_mem_read(hbuf + u64::from(len), 16);
    h.check(guard.iter().chain(guard2.iter()).all(|&x| x == 0xcc), "AXI -> PCIe write touched bytes outside the burst");
    h.check(s.mismatches == 0 && s.resp == 0, &format!("AXI read back through the bridge: {} mismatches, resp {:#x}", s.mismatches, s.resp));
    h.check(s.xlat_l == (hbuf as u32 & 0xffff_0000), &format!("AXIBAR2PCIEBAR_0L reads {:#x}, want {:#x}", s.xlat_l, hbuf as u32 & 0xffff_0000));
    h.check(s.info & 0x9 == 0x9, &format!("Bridge Info {:#x}: want Gen2 and Gen3 capable (bits 0 and 3)", s.info));
    total += u64::from(len);
    h.print(&format!("PCIE4: xdma_bridge: AXI -> PCIe: {len} bytes via AXI BAR 0 (translation {hbuf:#x}) written and read back"));

    // ---- static 64-bit window (AXI BAR 1 -> 0x1_2000_0000)
    let h1 = 0x1_2000_0123u64;
    let len1 = 1500u32;
    h.host_mem_write(h1 - 16, &vec![0xcc; len1 as usize + 32]);
    let s = b.run(h, CMD_WR | CMD_RD, 0, len1, 0x77, 0x5000_0123).await?;
    let got = h.host_mem_read(h1, len1 as usize);
    let bad = (0..len1).filter(|&i| got[i as usize] != pat(0x77, i)).count();
    h.check(bad == 0 && s.mismatches == 0 && s.resp == 0, &format!("static 64-bit window: {bad} host byte(s) differ, {} mismatches, resp {:#x}", s.mismatches, s.resp));
    total += u64::from(len1);

    // ---- read only: the bridge reads host memory the host wrote (MRd / completions), compared by the user design
    let h2 = 0x0_4000_0ff0u64;
    let len2 = 5000u32;
    let data: Vec<u8> = (0..len2).map(|i| pat(0xabcd, i)).collect();
    h.host_mem_write(h2, &data);
    let s = b.run(h, CMD_PROG | CMD_RD, h2, len2, 0xabcd, 0x4000_0000 + (h2 & 0xffff) as u32).await?;
    h.check(s.mismatches == 0 && s.resp == 0, &format!("AXI read of host memory: {} mismatches, resp {:#x}", s.mismatches, s.resp));
    total += u64::from(len2);

    // ---- no AXI BAR covers the address: SLVERR on both channels
    let s = b.run(h, CMD_WR | CMD_RD, 0, 64, 5, 0x6000_0000).await?;
    h.check(s.resp == 0xa, &format!("address outside every AXI BAR: bresp | rresp << 2 = {:#x}, want 0xa (SLVERR both)", s.resp));

    // ---- interrupt decode / mask / interrupt_out: a FIXED burst is illegal (bit 25)
    let s = b.run(h, CMD_PROG | CMD_RD | CMD_FIXED | CMD_INT, h2, 64, 0xabcd, 0x4000_0000 + (h2 & 0xffff) as u32).await?;
    h.check(s.decode & 1 << 25 != 0, &format!("Interrupt Decode {:#x}: Slave Illegal Burst (bit 25) not set", s.decode));
    h.check(s.int0 == 0 && s.int1 == 1 && s.int2 == 0, &format!("interrupt_out before / after unmask / after clear: {} {} {}, want 0 1 0", s.int0, s.int1, s.int2));
    h.check(s.decode_after & 1 << 25 == 0, &format!("Interrupt Decode {:#x} after the RW1C write still has bit 25", s.decode_after));
    h.check(s.resp >> 2 == 2, &format!("illegal burst read response {:#x}, want SLVERR", s.resp >> 2));

    // ---- user interrupt -> MSI (usr_irq_req / usr_irq_ack), both from the command block and at the end of a script
    b.w32(h, 0x18, 1).await?;
    h.wait_msi(0, 4_000_000).await?;
    b.w32(h, 0x18, 0).await?;
    h.idle(200).await;
    let s = b.run(h, CMD_WR | CMD_IRQ, 0, 16, 9, 0x5000_0000).await?;
    h.check(s.resp == 0, "write with interrupt at the end");
    h.wait_msi(0, 4_000_000).await?;
    b.w32(h, 0x18, 0).await?;
    h.print(&format!("PCIE4: xdma_bridge: translation, static window, read-only, SLVERR, interrupt decode and MSI ok ({total} bytes moved)"));
    Ok(())
}

/// PG194 Table 56 (`a3_master_errors`, Rust-level model only: the SystemVerilog memory never answers an error): the master port's memory has a DECERR window
/// (BAR 0 offsets 0x1F000..) and a SLVERR window (0x1E000..). A non-posted request into them is completed with Unsupported Request / Completer Abort, a posted write
/// raises Master DECERR / SLVERR (Interrupt Decode bits 26 / 27, read back by the user design after the next command), and the same request outside the windows is
/// answered normally (the rule's at-limit neighbours: the last good DW, the first bad DW).
pub async fn a3_master_errors(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    let (m, c) = (en.bars[0], en.bars[1]);
    let b = Bridge { mem: m.0, ctl: c.0 };
    // neighbours: the last DW below the SLVERR window and the first DW of each window
    let good = h.mem_read(m.0 + 0x1dffc, 4).await;
    h.check(good.is_ok(), &format!("read just below the error windows: {good:?}"));
    for (off, want, name) in [(0x1e000u64, "0x4", "SLVERR -> Completer Abort"), (0x1efff - 3, "0x4", "SLVERR window, last DW"), (0x1f000, "0x1", "DECERR -> Unsupported Request"), (0x1fffc, "0x1", "DECERR window, last DW")] {
        let r = h.mem_read(m.0 + off, 4).await;
        h.check(matches!(&r, Err(e) if e.contains(&format!("completion status {want}"))), &format!("A3-MST-5/6 {name} at BAR0+{off:#x}: {r:?}"));
    }
    // a longer read that starts below and runs into the SLVERR window is a Completer Abort too
    let r = h.mem_read(m.0 + 0x1df00, 0x200).await;
    h.check(matches!(&r, Err(e) if e.contains("completion status 0x4")), &format!("read across the window edge: {r:?}"));
    // posted writes: no completion, but the interrupt decode bits
    h.mem_write(m.0 + 0x1e040, &[0x11; 16]).await?;
    h.mem_write(m.0 + 0x1f040, &[0x22; 16]).await?;
    h.idle(200).await;
    let s = b.run(h, CMD_RD | CMD_INT, 0x4000_0ff0, 64, 0x55, 0x5000_0000).await?;
    h.check(s.decode & 1 << 26 != 0 && s.decode & 1 << 27 != 0, &format!("Interrupt Decode {:#x}: Master DECERR (26) and Master SLVERR (27) both expected", s.decode));
    h.print("PCIE4: a3_master_errors: DECERR -> UR, SLVERR -> CA, MDE / MSE raised, neighbours unaffected");
    Ok(())
}

/// PG194 Table 55 (`a3_slave_errors`, Rust-level model only: the root-complex engine answers the bridge's reads with an error): a read through AXI BAR 0 whose
/// completion is Unsupported Request is answered DECERR and raises Slave Unsupported Request (bit 20); Completer Abort: SLVERR and bit 24; a poisoned completion: SLVERR and bit 23;
/// a completion that matches no outstanding request is discarded and raises Slave Unexpected Completion (bit 21). A read of an error-free range right after each is ordinary.
pub async fn a3_slave_errors(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    let (m, c) = (en.bars[0], en.bars[1]);
    let b = Bridge { mem: m.0, ctl: c.0 };
    let base = 0x2_3000_0000u64;
    let data: Vec<u8> = (0..4096u32).map(|i| pat(0x77, i)).collect();
    h.host_mem_write(base, &data);
    // (host range kind, expected rresp, expected decode bit, name); Interrupt Decode is write-1-to-clear and the user design leaves it, so the bits accumulate
    let mut acc = 0u32;
    for (k, (kind, rresp, bit, name)) in [(0u8, 3u32, 20u32, "UR -> DECERR + SUR"), (1, 2, 24, "CA -> SLVERR + SCA"), (2, 2, 23, "poisoned completion -> SLVERR + SEP")].into_iter().enumerate() {
        let at = base + 0x400 * k as u64;
        h.err_ranges.clear();
        h.err_ranges.push((at, at + 0x3ff, kind));
        let s = b.run(h, CMD_PROG | CMD_RD | CMD_INT, at, 64, 0x77, 0x4000_0000 + (at & 0xffff) as u32).await?;
        h.check(s.resp >> 2 == rresp, &format!("A3-SLV {name}: rresp {} want {rresp}", s.resp >> 2));
        h.check(s.decode & 1 << bit != 0, &format!("A3-SLV {name}: Interrupt Decode {:#x} lacks bit {bit}", s.decode));
        acc |= 1 << bit;
        h.check(s.decode == acc, &format!("A3-SLV {name}: Interrupt Decode {:#x}, want {acc:#x} (this cause and the earlier ones only)", s.decode));
    }
    h.err_ranges.clear();
    // an ordinary read afterwards is clean (the decode was cleared by the user design after each command)
    let s = b.run(h, CMD_PROG | CMD_RD | CMD_INT, base + 0x1000 - 0x100, 64, 0x77, 0x4000_0000 + ((base + 0xf00) & 0xffff) as u32).await?;
    h.check(s.resp >> 2 == 0 && s.decode == acc, &format!("ordinary read after the errors: resp {:#x} decode {:#x}, want {acc:#x}", s.resp, s.decode));
    // a completion with no request behind it (tag 0x7e)
    let rid = u32::from(0x0100u16) << 16;
    h.send_raw_tlp(&[0x0a00_0000, 0x0000_0004, rid | 0x7e << 8], &[]).await;
    h.idle(400).await;
    let s = b.run(h, CMD_PROG | CMD_RD | CMD_INT, base + 0x1000 - 0x100, 64, 0x77, 0x4000_0000 + ((base + 0xf00) & 0xffff) as u32).await?;
    h.check(s.decode == acc | 1 << 21, &format!("A3-SLV unexpected completion: Interrupt Decode {:#x}, want {:#x}", s.decode, acc | 1 << 21));
    h.print("PCIE4: a3_slave_errors: UR -> DECERR + SUR, CA -> SLVERR + SCA, EP -> SLVERR + SEP, unexpected completion -> SUC");
    Ok(())
}
