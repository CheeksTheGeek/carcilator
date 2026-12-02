// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The registered host programs (`+PCIE4_HOST=<name>`).

use crate::host::Host;

/// Every program name.
pub const NAMES: &[&str] = &[
    "pio_smoke", "dma_e2e", "rq_echo", "enum_only", "irq_check", "vfio_user", "retrain", "retrain_seq", "retrain_cfg", "quiet_status", "intx_disable", "flr_only", "msix_pba", "tl_fault_atomic", "cto_fault",
];

/// A host program registered by another crate (the xdma shell's programs): the boxed future borrows the host.
pub type ExtraFn = for<'a> fn(&'a mut Host) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + 'a>>;

thread_local! {
    static EXTRA: std::cell::RefCell<Vec<(String, ExtraFn)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Register an additional host program under `name` (`+PCIE4_HOST=<name>`). A simulation is one thread: call before the core is built.
pub fn register(name: &str, f: ExtraFn) {
    EXTRA.with(|e| {
        let mut e = e.borrow_mut();
        e.retain(|(n, _)| n != name);
        e.push((name.to_string(), f));
    });
}

/// Is `name` a built-in or registered program?
pub fn is_known(name: &str) -> bool {
    NAMES.contains(&name) || crate::oss_programs::NAMES.contains(&name) || EXTRA.with(|e| e.borrow().iter().any(|(n, _)| n == name))
}

/// Run program `name` on `h`.
pub async fn run(name: &str, h: &mut Host) -> Result<(), String> {
    let extra = EXTRA.with(|e| e.borrow().iter().find(|(n, _)| n == name).map(|(_, f)| *f));
    if let Some(f) = extra {
        return f(h).await;
    }
    if let Some(r) = crate::oss_programs::run(name, h).await {
        return r;
    }
    match name {
        "pio_smoke" => pio_smoke(h).await,
        "dma_e2e" => dma_e2e(h).await,
        "rq_echo" => rq_echo(h).await,
        "enum_only" => enum_only(h).await,
        "irq_check" => irq_check(h).await,
        "intx_disable" => intx_disable(h).await,
        "flr_only" => flr_only(h).await,
        "msix_pba" => msix_pba(h).await,
        "tl_fault_atomic" => tl_fault(h, true).await,
        "cto_fault" => cto_fault(h).await,
        "vfio_user" => crate::vfio::run(h).await,
        "retrain" => retrain(h).await,
        "retrain_seq" => retrain_seq(h).await,
        "retrain_cfg" => retrain_cfg(h).await,
        "quiet_status" => quiet_status(h).await,
        _ => Err(format!("no host program '{name}' (known: {})", NAMES.join(", "))),
    }
}

/// A host that sends the endpoint one TLP that breaks a rule which exists only from some Base revision (the `+PCIE4_SPEC_REV=` fault runs of
/// `tools/pcie4/run_spec_rev.sh`): `atomic`: a FetchAdd of 3 DW (an AtomicOp has 1 or 2 DW: Base 3.0 and later, `CHK-TL:AtomicLength`). The
/// program ends after the TLP has crossed the link; the verdict is the checker's (a violation turns the run into `CHK-TL: FAIL`). (An LTR
/// message with TC 1 was tried too: the core terminates a local message and does not deliver it on CQ, so CHK-TL never sees it.)
async fn tl_fault(h: &mut Host, atomic: bool) -> Result<(), String> {
    let en = h.enumerate().await?;
    let (bar, _) = en.bars[0];
    let id = u32::from(crate::host::HOST_ID) << 16;
    if atomic {
        // Fmt 010 (3 DW header, data), Type 01100 (FetchAdd), Length 3: no operand size
        let hdr = [2 << 29 | 0b01100 << 24 | 3, id | 1 << 8 | 0xf, (bar as u32) & !3];
        h.send_raw_tlp(&hdr, &[1, 2, 3]).await;
    } else {
        // Fmt 001 (4 DW header, no data), Type 10100 (Msg, routed to the receiver), TC 1, code 10h
        let hdr = [1 << 29 | 0b10100 << 24 | 1 << 20, id | 0x10, 0, 0];
        h.send_raw_tlp(&hdr, &[]).await;
    }
    h.idle(2000).await;
    h.print(&format!("PCIE4: tl_fault: {} sent", if atomic { "FetchAdd of 3 DW" } else { "LTR message with TC 1" }));
    Ok(())
}

/// A completer that never completes (the Completion Timeout fault run of `tools/pcie4/run_spec_rev.sh`, `+PCIE4_DEVCAP2_CTO=1 +PCIE4_CTO_CHECK`): the host
/// programs Completion Timeout Value 0010b (1 ms to 10 ms, Range A) into the endpoint's Device Control 2 and reads it back (it sticks only where Device
/// Capabilities 2 advertises Range A: the run fails otherwise), the endpoint is told to DMA-read host memory, the host swallows the Completions of that
/// read and idles for the upper bound of the programmed range (at Base 6.0) plus 2 ms. The verdict is CHK-TL's, which reads the value from the endpoint's
/// configuration space: `CHK-TL:CplTimeout` where the revision's bound for that value has passed (Base 2.0 and later) and no violation at Base 1.0
/// (no Device Control 2: the timer must expire by 50 ms, which the 12 ms run does not reach).
async fn cto_fault(h: &mut Host) -> Result<(), String> {
    const REG: u64 = 0xf000;
    const WANT: u32 = 0b0010;
    let (khz, ratio) = crate::host::cto_clk();
    if khz == 0 {
        return Err("the cto_fault program needs +PCIE4_CHECK +PCIE4_CTO_CHECK and +PCIE4_DEVCAP2_CTO=<ranges>".into());
    }
    let en = h.enumerate().await?;
    let d2reg = en.pcie_cap.ok_or("no PCI Express capability")? + 0x28;
    let d2 = h.cfg_read(d2reg).await?;
    h.cfg_write(d2reg, (d2 & !0xf) | WANT, 0b0011).await?;
    let d2 = h.cfg_read(d2reg).await?;
    if d2 & 0xf != WANT {
        return Err(format!("Device Control 2 reads {d2:#x} after writing Completion Timeout Value {WANT:04b}: the endpoint advertises no such range (Device Capabilities 2)"));
    }
    let value = (d2 & 0xf) as u8;
    let (_, hi_us) = pcie_rev::SpecRev::V6_0.limits().cto_bounds_us(value).ok_or("a reserved Completion Timeout Value")?;
    let (bar, _) = en.bars[0];
    let wr = |v: u32| v.to_le_bytes();
    let (src, len) = (0x1000_0000u64, 64u32);
    h.host_mem_write(src, &pattern(0xc10, len as usize));
    h.drop_reads = 1_000;
    h.mem_write(bar + REG, &wr(src as u32)).await?;
    h.mem_write(bar + REG + 4, &wr((src >> 32) as u32)).await?;
    h.mem_write(bar + REG + 8, &wr(len)).await?;
    h.mem_write(bar + REG + 12, &wr(0)).await?;
    h.mem_write(bar + REG + 16, &wr(1)).await?; // GO: the endpoint reads 64 bytes, the host never answers
    let idle = (hi_us + 2_000) * u64::from(khz) / 1000;
    h.idle((idle as f64 * ratio).ceil() as u64).await; // (`idle` takes engine clocks)
    h.print(&format!("PCIE4: cto_fault: the host swallowed {} read request(s), idled {idle} user_clk cycles (Completion Timeout Value {value:04b})", 1_000 - h.drop_reads));
    Ok(())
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

/// A retrain: enumerate, a PIO round trip, then change the running link's speed to `+PCIE4_RETRAIN_TO` (L0 -> Recovery -> L0,
/// `Host::change_rate`), then the same round trips again on the new link (BAR0 RAM).
async fn retrain(h: &mut Host) -> Result<(), String> {
    let to = crate::host::retrain_to();
    if to == 0 {
        return Err("the retrain program needs +PCIE4_RETRAIN_TO=<generation 1..8>".into());
    }
    let en = h.enumerate().await?;
    let (base, size) = en.bars[0];
    if size < 0x2000 || en.bar_is_io[0] {
        return Err("BAR0 is not a memory BAR of at least 8 KB".into());
    }
    for (phase, seed) in [("before", 1u64), ("after", 2)] {
        if phase == "after" {
            h.change_rate(to).await?;
        }
        for (k, len) in [4usize, 64, 256, 1024].into_iter().enumerate() {
            let data = pattern(seed * 100 + k as u64, len);
            let off = base + 0x100 * (k as u64 + 1) + 0x1000 * (seed - 1);
            h.mem_write(off, &data).await?;
            let got = h.mem_read(off, len).await?;
            h.check(got == data, &format!("{len} bytes {phase} the speed change: read back differs"));
        }
    }
    h.print(&format!("PCIE4: retrain: link changed to generation {to} and traffic checked before and after"));
    Ok(())
}

/// A chain of speed changes (`+PCIE4_RETRAIN_SEQ=3,2,4`, `Host::change_rate` for each): enumerate, a round of BAR0 write/read
/// traffic at the trained speed, then for every target the change and the same traffic again (every byte checked, a new
/// pattern and offset each time). Changes to a lower rate need `CoreCfg::allow_downshift`.
async fn retrain_seq(h: &mut Host) -> Result<(), String> {
    let seq = crate::host::retrain_seq();
    if seq.is_empty() {
        return Err("the retrain_seq program needs +PCIE4_RETRAIN_SEQ=<generations 1..8, comma separated>".into());
    }
    let en = h.enumerate().await?;
    let (base, size) = en.bars[0];
    if size < 0x1000 * (seq.len() as u64 + 2) || en.bar_is_io[0] {
        return Err("BAR0 is not a memory BAR of at least 4 KB per stage".into());
    }
    for stage in 0..=seq.len() {
        if stage > 0 {
            h.change_rate(seq[stage - 1]).await?;
        }
        for (k, len) in [4usize, 64, 256, 1024].into_iter().enumerate() {
            let data = pattern(stage as u64 * 100 + k as u64 + 1, len);
            let off = base + 0x100 * (k as u64 + 1) + 0x1000 * stage as u64;
            h.mem_write(off, &data).await?;
            let got = h.mem_read(off, len).await?;
            h.check(got == data, &format!("{len} bytes at stage {stage}: read back differs"));
        }
    }
    h.print(&format!("PCIE4: retrain_seq: link changed through generations {seq:?} and traffic checked at every stage"));
    Ok(())
}

/// Link Status and Link Status 2 of the PCI Express capability as software reads them: `(speed, width, LBMS, LABS, link training,
/// Link Status 2)`, and the line the program prints for it (`PCIE4: <program>: <what> link status gen=.. width=.. lbms=.. labs=..
/// training=.. ls2=..`).
async fn read_link_status(h: &mut Host, prog: &str, what: &str) -> Result<(u32, u32, bool, bool), String> {
    use crate::cfgspace::{LINK_CTL, LINK_CTL2};
    let lc = h.cfg_read(LINK_CTL).await?;
    let lc2 = h.cfg_read(LINK_CTL2).await?;
    let (speed, width, training) = (lc >> 16 & 0xf, lc >> 20 & 0x3f, lc >> 27 & 1 != 0);
    let (lbms, labs) = (lc >> 30 & 1 != 0, lc >> 31 & 1 != 0);
    h.print(&format!(
        "PCIE4: {prog}: {what} link status gen={speed} width={width} lbms={} labs={} training={} ls2={:04x}",
        u8::from(lbms),
        u8::from(labs),
        u8::from(training),
        lc2 >> 16
    ));
    Ok((speed, width, lbms, labs))
}

/// Clear Link Bandwidth Management Status and Link Autonomous Bandwidth Status by writing 1 to them (write-1-to-clear), the way
/// software acknowledges them, and check both read back 0 and a write of 0 leaves them alone.
async fn clear_link_status_bits(h: &mut Host) -> Result<(), String> {
    use crate::cfgspace::LINK_CTL;
    let lc = h.cfg_read(LINK_CTL).await?;
    // a write of 0 to the status bits changes nothing
    h.cfg_write(LINK_CTL, lc & 0xffff, 0xf).await?;
    let same = h.cfg_read(LINK_CTL).await?;
    h.check(same >> 30 == lc >> 30, "a write of 0 to the write-1-to-clear status bits leaves them set");
    h.cfg_write(LINK_CTL, lc & 0xffff | 0xc000_0000, 0xf).await?;
    let now = h.cfg_read(LINK_CTL).await?;
    h.check(now >> 30 == 0, &format!("write 1 to clear: Link Status bits 15:14 read {:#x}", now >> 30));
    h.check(now & 0x3fff_ffff == same & 0x3fff_ffff, "the rest of Link Control / Link Status is unchanged by the clear");
    Ok(())
}

/// Speed changes started through the PCI Express capability: enumerate, BAR0 traffic, then for each generation of
/// `+PCIE4_RETRAIN_SEQ` (`Host::retrain_via_config`: Target Link Speed in Link Control 2, then Retrain Link in Link Control) the
/// change, the same traffic, and a print of Link Status (current speed, width, the Link Bandwidth Management / Autonomous Bandwidth
/// bits, Link Status 2), whose write-1-to-clear bits are then cleared and checked.
async fn retrain_cfg(h: &mut Host) -> Result<(), String> {
    let seq = crate::host::retrain_seq();
    if seq.is_empty() {
        return Err("the retrain_cfg program needs +PCIE4_RETRAIN_SEQ=<generations 1..8, comma separated>".into());
    }
    let en = h.enumerate().await?;
    let (base, size) = en.bars[0];
    if size < 0x1000 * (seq.len() as u64 + 2) || en.bar_is_io[0] {
        return Err("BAR0 is not a memory BAR of at least 4 KB per stage".into());
    }
    for stage in 0..=seq.len() {
        if stage > 0 {
            h.retrain_via_config(seq[stage - 1]).await?;
            h.idle(2000).await;
        }
        for (k, len) in [4usize, 64, 1024].into_iter().enumerate() {
            let data = pattern(stage as u64 * 100 + k as u64 + 1, len);
            let off = base + 0x100 * (k as u64 + 1) + 0x1000 * stage as u64;
            h.mem_write(off, &data).await?;
            let got = h.mem_read(off, len).await?;
            h.check(got == data, &format!("{len} bytes at stage {stage}: read back differs"));
        }
        read_link_status(h, "retrain_cfg", &format!("stage {stage}")).await?;
        clear_link_status_bits(h).await?;
    }
    h.print(&format!("PCIE4: retrain_cfg: link retrained through Link Control to generations {seq:?}, traffic and Link Status checked at every stage"));
    Ok(())
}

/// (`host::set_quiet_disable` sets Hardware Autonomous Speed / Width Disable first.) For changes the endpoint asks for on its own (`Core::request_autonomous_change` / `request_autonomous_width`, driven by the
/// harness when it sees the "PCIE4: quiet" line): enumerate, traffic, Link Status, a long quiet period for the change, traffic again
/// and Link Status again (with the bits that report the change), then the write-1-to-clear check.
async fn quiet_status(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    let (base, size) = en.bars[0];
    if size < 0x4000 || en.bar_is_io[0] {
        return Err("BAR0 is not a memory BAR of at least 16 KB".into());
    }
    let (no_speed, no_width) = crate::host::quiet_disable();
    if no_speed {
        let v = h.cfg_read(crate::cfgspace::LINK_CTL2).await?;
        h.cfg_write(crate::cfgspace::LINK_CTL2, v & 0xffff | crate::cfgspace::LINKCTL2_HASD, 0x3).await?;
    }
    if no_width {
        let v = h.cfg_read(crate::cfgspace::LINK_CTL).await?;
        h.cfg_write(crate::cfgspace::LINK_CTL, v & 0xffff | crate::cfgspace::LINKCTL_HAWD, 0x3).await?;
    }
    for (phase, seed) in [("before", 1u64), ("after", 2)] {
        if phase == "after" {
            h.idle(400_000).await;
        }
        for (k, len) in [4usize, 64, 1024].into_iter().enumerate() {
            let data = pattern(seed * 100 + k as u64, len);
            let off = base + 0x100 * (k as u64 + 1) + 0x1000 * (seed - 1);
            h.mem_write(off, &data).await?;
            let got = h.mem_read(off, len).await?;
            h.check(got == data, &format!("{len} bytes {phase} the change: read back differs"));
        }
        read_link_status(h, "quiet_status", phase).await?;
        if phase == "before" {
            h.print("PCIE4: quiet");
        } else {
            clear_link_status_bits(h).await?;
        }
    }
    h.print("PCIE4: quiet_status: traffic and Link Status checked before and after");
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
        if let Some(b) = s
            && got[i] != *b
        {
            bad += 1;
        }
    }
    h.check(bad == 0, &format!("full-BAR readback: {bad} byte(s) differ from the shadow"));
    let compared = bytes + shadow.iter().filter(|s| s.is_some()).count() as u64;
    h.print(&format!("PCIE4: pio_smoke: {transfers} write/read transfers, {compared} bytes compared"));
    Ok(())
}

/// The Command register's Interrupt Disable bit (bit 10) against an application that holds `cfg_interrupt_int[0]` high for the
/// whole run: the Assert_INTx of the line, then (bit set) a Deassert_INTx, then (bit cleared, the application still asserting)
/// an Assert_INTx again, then (bit set once more) a last Deassert.
async fn intx_disable(h: &mut Host) -> Result<(), String> {
    h.enumerate().await?;
    let cmd = h.cfg_read(0x04).await? & 0xffff;
    h.wait_until("Assert_INTx", |h| !h.intx_log.is_empty()).await?;
    h.check(h.intx_log == [(true, 0)], &format!("INTx messages {:?}", h.intx_log));
    h.cfg_write(0x04, cmd | 0x400, 0x3).await?;
    h.wait_until("Deassert_INTx after Interrupt Disable", |h| h.intx_log.len() >= 2).await?;
    h.check(h.intx_log == [(true, 0), (false, 0)], &format!("INTx messages with Interrupt Disable set: {:?}", h.intx_log));
    h.cfg_write(0x04, cmd & !0x400, 0x3).await?;
    h.wait_until("Assert_INTx after Interrupt Disable cleared", |h| h.intx_log.len() >= 3).await?;
    h.check(h.intx_log[2] == (true, 0), &format!("INTx messages after the bit was cleared: {:?}", h.intx_log));
    h.cfg_write(0x04, cmd | 0x400, 0x3).await?;
    h.wait_until("second Deassert_INTx", |h| h.intx_log.len() >= 4).await?;
    h.check(h.intx_log[3] == (false, 0), &format!("INTx messages: {:?}", h.intx_log));
    // quiet while disabled: nothing more arrives
    let t0 = h.clocks;
    h.wait_until("a quiet interval", |h| h.clocks > t0 + 4000).await?;
    h.check(h.intx_log.len() == 4, &format!("a message arrived while Interrupt Disable was set: {:?}", h.intx_log));
    Ok(())
}

/// Enumerate, then reset the function (Device Control bit 15) and wait for the FLR to end: with an application that never pulses
/// `cfg_flr_done` the shell's FLR guard stops the run (`CoreCfg::flr_timeout`).
async fn flr_only(h: &mut Host) -> Result<(), String> {
    let en = h.enumerate().await?;
    let pc = en.pcie_cap.ok_or("the endpoint has no PCI Express capability")?;
    let n0 = h.flr_count();
    h.cfg_write(pc + 8, 1 << 15, 0b0010).await?;
    h.wait_flr(n0).await?;
    let cmd = h.cfg_read(0x04).await?;
    h.check(cmd & 7 == 0, &format!("command register after the FLR: {cmd:#x}"));
    Ok(())
}

/// MSI-X pending bit array of `rtl/pcie4_ref_ep` (BAR0 register window at 0xF000, MSI-X table and PBA from the capability): a
/// DMA completion that raises a vector whose table entry is masked sets the vector's PBA bit and sends nothing (no MSI_FAIL); the
/// message goes out when the host unmasks the vector, and the bit clears; the same with the function mask (message control bit 14);
/// with MSI-X disabled the run ends with MSI_FAIL and no pending bit. The table is written through BAR0 like a driver does.
async fn msix_pba(h: &mut Host) -> Result<(), String> {
    use crate::host::{MSIX_ADDR, MSIX_DATA};
    let en = h.enumerate().await?;
    let (bar, size) = en.bars[0];
    if size < 0x10000 {
        return Err(format!("BAR0 is {size:#x} bytes; the reference endpoint needs 64 KB"));
    }
    let (mx, n, bir, tbl) = en.msix.ok_or("the endpoint has no MSI-X capability")?;
    if bir != 0 || n < 8 {
        return Err(format!("MSI-X capability: {n} vectors in BAR{bir}: the test needs at least 8 vectors in BAR0"));
    }
    let pba = u64::from(h.cfg_read(mx + 8).await? & !7);
    let u32le = |b: Vec<u8>| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    // MSI-X enabled, function not masked
    h.cfg_write(mx, 0x8000 << 16, 0xc).await?;
    let entry = |v: u64| (MSIX_ADDR + 0x40 * v, MSIX_DATA | v as u32);
    for v in [2u64, 5] {
        let (a, d) = entry(v);
        let ctrl = u32::from(v == 5); // vector 5 is masked
        for (k, w) in [a as u32, (a >> 32) as u32, d, ctrl].into_iter().enumerate() {
            h.mem_write(bar + tbl + 16 * v + 4 * k as u64, &w.to_le_bytes()).await?;
        }
    }
    h.host_mem_write(0x1000_0000, &pattern(0x9ba, 16));
    // a 16-byte DMA run whose completion raises MSI-X vector `v`; returns STATUS once DONE / ERROR is set
    async fn run(h: &mut Host, bar: u64, v: u64) -> Result<u32, String> {
        const REG: u64 = 0xf000;
        let wr = |x: u32| x.to_le_bytes();
        h.mem_write(bar + REG + 20, &wr(0xb)).await?;
        for (off, w) in [(0u64, 0x1000_0000u32), (4, 0), (8, 16), (12, 0x20), (24, 1 | (v as u32) << 8), (16, 1)] {
            h.mem_write(bar + REG + off, &wr(w)).await?;
        }
        for _ in 0..4000 {
            let st = u32::from_le_bytes(h.mem_read(bar + REG + 20, 4).await?[..4].try_into().expect("4 bytes"));
            if st & 3 != 0 {
                h.idle(300).await;
                return Ok(st);
            }
            h.idle(50).await;
        }
        Err("the DMA run never completed".into())
    }
    let got = |h: &Host, a: u64| u32::from_le_bytes(h.host_mem_read(a, 4)[..4].try_into().expect("4 bytes"));
    // (1) an unmasked vector: the message of its table entry, no pending bit left
    let (a2, d2) = entry(2);
    let st = run(h, bar, 2).await?;
    h.check(st & 0xb == 1, &format!("unmasked vector: STATUS {st:#x} (want DONE only)"));
    h.wait_until("the message of vector 2", move |h| got(h, a2) == d2).await?;
    let p = u32le(h.mem_read(bar + pba, 4).await?);
    h.check(p == 0, &format!("PBA after a delivered message: {p:#x}"));
    // (2) a masked vector: pending, nothing sent, no MSI_FAIL; the unmask delivers it and clears the bit
    let (a5, d5) = entry(5);
    let st = run(h, bar, 5).await?;
    h.check(st & 0xb == 1, &format!("masked vector: STATUS {st:#x} (want DONE, no MSI_FAIL)"));
    h.idle(2000).await;
    h.check(got(h, a5) == 0, "a message was sent for a masked vector");
    let p = u32le(h.mem_read(bar + pba, 4).await?);
    h.check(p == 1 << 5, &format!("PBA with vector 5 pending: {p:#x}"));
    h.mem_write(bar + tbl + 16 * 5 + 12, &0u32.to_le_bytes()).await?;
    h.wait_until("the message of vector 5 after the unmask", move |h| got(h, a5) == d5).await?;
    h.idle(500).await;
    let p = u32le(h.mem_read(bar + pba, 4).await?);
    h.check(p == 0, &format!("PBA after the unmask delivery: {p:#x}"));
    // (3) function mask (message control bit 14)
    h.host_mem_write(a2, &[0; 4]);
    h.cfg_write(mx, 0xc000 << 16, 0xc).await?;
    let st = run(h, bar, 2).await?;
    h.check(st & 0xb == 1, &format!("function masked: STATUS {st:#x}"));
    h.idle(2000).await;
    h.check(got(h, a2) == 0, "a message was sent while the function was masked");
    let p = u32le(h.mem_read(bar + pba, 4).await?);
    h.check(p == 1 << 2, &format!("PBA with the function masked: {p:#x}"));
    h.cfg_write(mx, 0x8000 << 16, 0xc).await?;
    h.wait_until("the message of vector 2 after the function unmask", move |h| got(h, a2) == d2).await?;
    h.idle(500).await;
    let p = u32le(h.mem_read(bar + pba, 4).await?);
    h.check(p == 0, &format!("PBA after the function unmask: {p:#x}"));
    // (4) MSI-X disabled: the run fails its interrupt (MSI_FAIL), nothing pending, nothing sent
    h.host_mem_write(a2, &[0; 4]);
    h.cfg_write(mx, 0, 0xc).await?;
    let st = run(h, bar, 2).await?;
    h.check(st & 0x8 != 0, &format!("MSI-X disabled: STATUS {st:#x} (want MSI_FAIL)"));
    h.idle(1000).await;
    h.check(got(h, a2) == 0, "a message was sent with MSI-X disabled");
    let p = u32le(h.mem_read(bar + pba, 4).await?);
    h.check(p == 0, &format!("PBA with MSI-X disabled: {p:#x}"));
    h.print("PCIE4: msix_pba: unmasked, masked (pending, delivered on unmask), function-masked and disabled cases checked");
    Ok(())
}

/// MSI-X, INTx, the extended configuration space and the function-level reset against the application model of
/// `tests/irq_rust.rs`: read the DSN capability at 0x100, enable MSI-X and wait for the message the application writes
/// (`MSIX_ADDR + 0x10`, `MSIX_DATA | 7`), wait for its Assert and Deassert_INTx, then reset the function (Device Control bit 15)
/// and check the writable configuration words went back to their seeded values and the DSN capability was re-applied; `restore`
/// then puts the BARs and the host's programming back.
async fn irq_check(h: &mut Host) -> Result<(), String> {
    use crate::host::{MSIX_ADDR, MSIX_DATA};
    let en = h.enumerate().await?;
    let (mx, n, bir, off) = en.msix.ok_or("the endpoint has no MSI-X capability")?;
    let pc = en.pcie_cap.ok_or("the endpoint has no PCI Express capability")?;
    h.check(n == 4 && bir == 0 && off == 0xe000, &format!("MSI-X capability: {n} vectors, BAR{bir} + {off:#x}"));
    let ext = [h.cfg_read(0x100).await?, h.cfg_read(0x104).await?, h.cfg_read(0x108).await?, h.cfg_read(0x10c).await?];
    h.check(ext == [0x0001_0003, 0x5566_7788, 0x1122_3344, 0], &format!("extended config 0x100.. = {ext:08x?}"));
    h.cfg_write(0x13c, 0xffff_ffff, 0xf).await?;
    let rw = h.cfg_read(0x13c).await?;
    h.check(rw == 0, &format!("extended config space is read-only: {rw:#x}"));
    // MSI-X enable (message control bit 15, the upper half of the DW)
    h.cfg_write(mx, 0x8000 << 16, 0xc).await?;
    let (addr, data) = (MSIX_ADDR + 0x10, MSIX_DATA | 7);
    h.wait_until("the application's MSI-X message", move |h| h.host_mem_read(addr, 4) == data.to_le_bytes()).await?;
    h.wait_until("Assert and Deassert_INTx", |h| h.intx_log.len() >= 2).await?;
    h.check(h.intx_log == [(true, 0), (false, 0)], &format!("INTx messages {:?}", h.intx_log));
    // function-level reset
    h.cfg_write(0x0c, 0x10, 0x1).await?; // cache line size: writable
    let v = h.cfg_read(0x0c).await?;
    h.check(v & 0xff == 0x10, &format!("cache line size {v:#x}"));
    let mps_before = h.cfg_read(pc + 8).await? & 0xe0;
    let n0 = h.flr_count();
    h.cfg_write(pc + 8, 1 << 15, 0b0010).await?;
    h.wait_flr(n0).await?;
    let (cls, cmd, bar0, mc, devctl) = (
        h.cfg_read(0x0c).await?,
        h.cfg_read(0x04).await?,
        h.cfg_read(0x10).await?,
        h.cfg_read(mx).await?,
        h.cfg_read(pc + 8).await?,
    );
    h.check(cls & 0xff == 0, &format!("cache line size after the FLR: {cls:#x}"));
    h.check(cmd & 7 == 0, &format!("command register after the FLR: {cmd:#x}"));
    h.check(bar0 & !0xf == 0, &format!("BAR0 after the FLR: {bar0:#x}"));
    h.check(mc >> 31 == 0, &format!("MSI-X enable after the FLR: {mc:#x}"));
    // PCIe Base 6.0 6.6.2: an FLR leaves Max_Payload_Size alone; the rest of Device Control returns to its initial value
    h.check(devctl >> 15 & 1 == 0 && devctl & 0xffff == 0x2810 | mps_before, &format!("Device Control after the FLR: {devctl:#x} (MPS before {mps_before:#x})"));
    let dsn = [h.cfg_read(0x104).await?, h.cfg_read(0x108).await?];
    h.check(dsn == [0x5566_7788, 0x1122_3344], &format!("DSN after the FLR: {dsn:08x?}"));
    h.restore().await?;
    let (bar0, cmd) = (h.cfg_read(0x10).await?, h.cfg_read(0x04).await?);
    h.check(bar0 & !0xf == 0x8000_0000 && cmd & 6 == 6, &format!("restore: BAR0 {bar0:#x}, command {cmd:#x}"));
    Ok(())
}
