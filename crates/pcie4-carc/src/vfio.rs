// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `vfio_user` host program (`+PCIE4_HOST=vfio_user +PCIE4_VFIO_SOCK=<path>`): the root complex's host is a QEMU guest
//! connected through vfio-user (PLAN.md D8, full system).
//!
//! The simulated endpoint is enumerated by the root complex first ([`Host::enumerate`]: the RC owns the BAR addresses of the
//! simulated link), then the command register and MSI enable are cleared so the guest finds a fresh device, then a
//! vfio-user server is bound on the socket and served while the simulation clocks run:
//!
//! * config space accesses become Type-0 CfgRd/CfgWr TLPs; the BAR registers (0x10..0x28) are emulated for the guest (sizing
//!   and the values it writes) and never forwarded, so the simulated BARs stay where the RC put them. Writes to the MSI
//!   capability and to Device Control are mirrored back (the bridge reads the registers again) to learn the MSI address,
//!   data and vector count and the max payload/read request size the root complex must honour;
//! * BAR region offsets become MRd/MWr TLPs at (simulated BAR base + offset); reads are deferred until the CplD arrives;
//! * the endpoint's memory reads and writes are served from guest memory through [`Server::dma_read`] / `dma_write`
//!   (guest physical = PCIe address, no IOMMU), with the CplDs built by [`Host`]'s usual path; a write to the MSI address
//!   the guest programmed becomes [`Server::trigger`] of the vector in the data;
//! * when the client disconnects the program ends (`PCIE4: PASS` if no check failed).
//!
//! Operations from the client are queued by the [`Device`] methods (which have no access to the simulation) and executed in
//! order by [`run`]; the simulation never blocks while anything is in flight, and sleeps in `poll` only after the endpoint
//! has been quiet for [`IDLE_BLOCK`] clocks.

use crate::host::{Host, HostBackend};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;
use vfio_user::{Config, Device, IrqType, ReadStatus, Server};

/// Quiet clocks (no queued operation, no endpoint request) after which the simulation sleeps in `poll`.
/// (A 16 KB completion stream takes over 4000 clocks to cross a Gen3 x1 link without the host seeing a TLP, so this is generous.)
const IDLE_BLOCK: u64 = 200_000;
/// Config space the bridge forwards to the endpoint: the standard 256 bytes; the endpoint has no extended capabilities, so
/// the rest of the 4 KB reads as zero (no capability list).
const CFG_FORWARD: u32 = 0x100;
const BAR_REGS: std::ops::Range<u32> = 0x10..0x28;
const EIO: u32 = 5;

enum Op {
    CfgRead { id: u16, off: u32, len: usize },
    CfgWrite { off: u32, data: Vec<u8> },
    BarRead { id: u16, bar: usize, off: u64, len: usize },
    BarWrite { bar: usize, off: u64, data: Vec<u8> },
}

/// One emulated BAR register.
#[derive(Clone, Copy, Default)]
struct BarEmu {
    present: bool,
    /// Writable (address) bits.
    mask: u32,
    /// Read-only low bits (type, prefetchable).
    flags: u32,
    /// What the guest wrote last.
    val: u32,
}

/// The MSI capability as the guest programmed it.
#[derive(Clone, Copy, Default)]
struct Msi {
    enabled: bool,
    addr: u64,
    /// Multiple Message Enable (log2 of the vector count in use).
    mme: u32,
}

/// The vfio-user [`Device`]: queues what the client asks and answers what it can by itself.
struct BridgeDev {
    ops: VecDeque<Op>,
    bars: [BarEmu; 6],
}

impl BridgeDev {
    fn emu_dw(&self, d: u32) -> u32 {
        let b = self.bars[((d - BAR_REGS.start) / 4) as usize];
        if b.present { (b.val & b.mask) | b.flags } else { 0 }
    }

    fn emu_write_byte(&mut self, a: u32, v: u8) {
        let b = &mut self.bars[((a - BAR_REGS.start) / 4) as usize];
        let sh = 8 * ((a - BAR_REGS.start) % 4);
        b.val = b.val & !(0xff << sh) | u32::from(v) << sh;
    }
}

impl Device for BridgeDev {
    fn config_read(&mut self, _offset: u64, data: &mut [u8]) {
        data.fill(0); // (the server calls config_read_deferrable)
    }

    fn config_read_deferrable(&mut self, offset: u64, data: &mut [u8], msg_id: u16) -> ReadStatus {
        let (o, l) = (offset as u32, data.len());
        if o >= BAR_REGS.start && o + l as u32 <= BAR_REGS.end {
            for (i, x) in data.iter_mut().enumerate() {
                let a = o + i as u32;
                *x = self.emu_dw(a & !3).to_le_bytes()[(a & 3) as usize];
            }
            return ReadStatus::Done;
        }
        self.ops.push_back(Op::CfgRead { id: msg_id, off: o, len: l });
        ReadStatus::Deferred
    }

    fn config_write(&mut self, offset: u64, data: &[u8]) {
        let o = offset as u32;
        let mut k = 0usize;
        while k < data.len() {
            let a = o + k as u32;
            if BAR_REGS.contains(&a) {
                self.emu_write_byte(a, data[k]);
                k += 1;
            } else {
                let s = k;
                while k < data.len() && !BAR_REGS.contains(&(o + k as u32)) {
                    k += 1;
                }
                self.ops.push_back(Op::CfgWrite { off: o + s as u32, data: data[s..k].to_vec() });
            }
        }
    }

    fn bar_read(&mut self, bar: u32, offset: u64, data: &mut [u8], msg_id: u16) -> ReadStatus {
        self.ops.push_back(Op::BarRead { id: msg_id, bar: bar as usize, off: offset, len: data.len() });
        ReadStatus::Deferred
    }

    fn bar_write(&mut self, bar: u32, offset: u64, data: &[u8]) {
        self.ops.push_back(Op::BarWrite { bar: bar as usize, off: offset, data: data.to_vec() });
    }

    fn reset(&mut self) {
        // (function-level reset is not modelled in the endpoint: only the emulated BAR registers are cleared)
        for b in &mut self.bars {
            b.val = 0;
        }
    }
}

/// The server, the device state and the MSI the guest programmed; the endpoint's memory side of [`Host`].
struct Bridge {
    server: Server,
    dev: BridgeDev,
    msi: Msi,
}

impl HostBackend for Bridge {
    fn dma_read(&mut self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        self.server.dma_read(addr, buf).map_err(|e| format!("guest memory read failed: {e}"))
    }

    fn dma_write(&mut self, addr: u64, data: &[u8]) -> Result<(), String> {
        self.server.dma_write(addr, data).map_err(|e| format!("guest memory write failed: {e}"))
    }

    fn msi(&mut self, addr: u64, data: u32) -> Option<Result<(), String>> {
        if std::env::var_os("PCIE4_VFIO_TRACE").is_some() {
            eprintln!("vfio_user: endpoint write {data:#x} to {addr:#x} (MSI enabled {}, address {:#x})", self.msi.enabled, self.msi.addr);
        }
        if !self.msi.enabled || addr != self.msi.addr {
            return None;
        }
        let vector = data & ((1u32 << self.msi.mme) - 1);
        Some(match self.server.trigger(IrqType::Msi, vector) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("vector {vector} is not armed or is masked")),
            Err(e) => Err(format!("trigger vector {vector}: {e}")),
        })
    }
}

/// Re-read the MSI capability after the guest wrote it.
async fn refresh_msi(h: &mut Host, b: &Rc<RefCell<Bridge>>) -> Result<(), String> {
    let Some(mc) = h.en.msi_cap else { return Ok(()) };
    let ctl = h.cfg_read(mc).await? >> 16;
    let lo = u64::from(h.cfg_read(mc + 4).await? & !3);
    let hi = if ctl >> 7 & 1 != 0 { u64::from(h.cfg_read(mc + 8).await?) } else { 0 };
    // (the data register is not needed: the endpoint's MWr carries the vector in its low bits)
    b.borrow_mut().msi = Msi { enabled: ctl & 1 != 0, addr: hi << 32 | lo, mme: (ctl >> 4) & 7 };
    Ok(())
}

/// Re-read Device Control after the guest wrote it: the root complex splits its requests and the endpoint's completions at
/// what the device now has.
async fn refresh_devctl(h: &mut Host) -> Result<(), String> {
    let Some(pc) = h.en.pcie_cap else { return Ok(()) };
    let ctl = h.cfg_read(pc + 8).await?;
    h.mps = 128usize << ((ctl >> 5) & 7);
    h.mrrs = 128usize << ((ctl >> 12) & 7);
    Ok(())
}

#[derive(Default)]
struct Counts {
    cfg_r: u64,
    cfg_w: u64,
    bar_r: u64,
    bar_w: u64,
}

async fn exec(h: &mut Host, b: &Rc<RefCell<Bridge>>, bases: &[(u64, u64); 6], op: Op, n: &mut Counts) -> Result<(), String> {
    match op {
        Op::CfgRead { id, off, len } => {
            n.cfg_r += 1;
            let mut out = vec![0u8; len];
            let first = off & !3;
            let last = (off + len as u32 + 3) & !3;
            let mut res = Ok(());
            for d in (first..last).step_by(4) {
                let v = if BAR_REGS.contains(&d) {
                    b.borrow().dev.emu_dw(d)
                } else if d >= CFG_FORWARD {
                    0
                } else {
                    match h.cfg_read(d).await {
                        Ok(v) => v,
                        Err(e) => {
                            res = Err(e);
                            break;
                        }
                    }
                };
                for (k, x) in v.to_le_bytes().iter().enumerate() {
                    let a = d + k as u32;
                    if a >= off && a < off + len as u32 {
                        out[(a - off) as usize] = *x;
                    }
                }
            }
            let r = match &res {
                Ok(()) => b.borrow_mut().server.complete_read(id, &out),
                Err(_) => b.borrow_mut().server.fail_read(id, EIO),
            };
            h.check(res.is_ok(), &format!("config read {off:#x}+{len}: {}", res.as_ref().err().map_or("", |e| e.as_str())));
            let _ = r; // (a vanished client ends the run through the disconnect check)
            Ok(())
        }
        Op::CfgWrite { off, data } => {
            n.cfg_w += 1;
            let first = off & !3;
            let last = (off + data.len() as u32 + 3) & !3;
            for d in (first..last).step_by(4) {
                let (mut v, mut be) = (0u32, 0u8);
                for k in 0..4u32 {
                    let a = d + k;
                    if a >= off && a < off + data.len() as u32 {
                        v |= u32::from(data[(a - off) as usize]) << (8 * k);
                        be |= 1 << k;
                    }
                }
                if d >= CFG_FORWARD {
                    continue;
                }
                let r = h.cfg_write(d, v, be).await;
                let ok = r.is_ok();
                h.check(ok, &format!("config write {d:#x}: {}", r.err().unwrap_or_default()));
                if h.en.msi_cap.is_some_and(|mc| d >= mc && d < mc + 16) {
                    refresh_msi(h, b).await?;
                }
                if h.en.pcie_cap.is_some_and(|pc| d == pc + 8) {
                    refresh_devctl(h).await?;
                }
            }
            Ok(())
        }
        Op::BarRead { id, bar, off, len } => {
            n.bar_r += 1;
            let r = match bases.get(bar) {
                Some(&(base, size)) if size != 0 && off + len as u64 <= size => h.mem_read(base + off, len).await,
                _ => Err(format!("BAR{bar} access outside the BAR")),
            };
            match r {
                Ok(d) => {
                    h.check(true, "BAR read");
                    let _ = b.borrow_mut().server.complete_read(id, &d);
                }
                Err(e) => {
                    h.check(false, &format!("BAR{bar} read {off:#x}+{len}: {e}"));
                    let _ = b.borrow_mut().server.fail_read(id, EIO);
                }
            }
            Ok(())
        }
        Op::BarWrite { bar, off, data } => {
            n.bar_w += 1;
            let r = match bases.get(bar) {
                Some(&(base, size)) if size != 0 && off + data.len() as u64 <= size => h.mem_write(base + off, &data).await,
                _ => Err(format!("BAR{bar} access outside the BAR")),
            };
            h.check(r.is_ok(), &format!("BAR{bar} write {off:#x}+{}: {}", data.len(), r.err().unwrap_or_default()));
            Ok(())
        }
    }
}

/// The host program.
pub async fn run(h: &mut Host) -> Result<(), String> {
    let path = crate::host::vfio_sock().ok_or("the vfio_user program needs +PCIE4_VFIO_SOCK=<socket path>")?;
    let en = h.enumerate().await?;
    // the BAR registers the guest will see: sizes and flag bits of what the RC just programmed
    let mut cfg = Config::default().with_irq_count(IrqType::Msix, 0).with_irq_count(IrqType::Msi, en.msi_vectors);
    let mut bars = [BarEmu::default(); 6];
    let mut bases = [(0u64, 0u64); 6];
    let mut i = 0usize;
    while i < 6 {
        let size = en.bars[i].1;
        if size == 0 {
            i += 1;
            continue;
        }
        let raw = h.cfg_read(0x10 + 4 * i as u32).await?;
        if en.bar_is_io[i] {
            bars[i] = BarEmu { present: true, mask: !(size - 1) as u32 & !3, flags: raw & 3, val: 0 };
            i += 1; // (I/O BARs are not exported: the bridge issues memory TLPs only)
        } else if (raw >> 1) & 3 == 2 {
            bars[i] = BarEmu { present: true, mask: !(size - 1) as u32 & !0xf, flags: raw & 0xf, val: 0 };
            bars[i + 1] = BarEmu { present: true, mask: (!(size - 1) >> 32) as u32, flags: 0, val: 0 };
            bases[i] = en.bars[i];
            cfg = cfg.with_region(i as u32, size);
            i += 2;
        } else {
            bars[i] = BarEmu { present: true, mask: !(size - 1) as u32 & !0xf, flags: raw & 0xf, val: 0 };
            bases[i] = en.bars[i];
            cfg = cfg.with_region(i as u32, size);
            i += 1;
        }
    }
    // a fresh device for the guest: memory/bus master off, MSI off (the guest enables what it uses)
    h.cfg_write(0x04, 0, 0x3).await?;
    if let Some(mc) = en.msi_cap {
        h.cfg_write(mc, 0, 0x4).await?;
    }
    let mut server = Server::bind(&path, cfg).map_err(|e| format!("cannot bind {path}: {e}"))?;
    // PCIE4_VFIO_TRACE=1 in the environment: every client command and every executed operation on stderr
    let trace = std::env::var_os("PCIE4_VFIO_TRACE").is_some();
    server.set_echo_log(trace);
    let bridge = Rc::new(RefCell::new(Bridge { server, dev: BridgeDev { ops: VecDeque::new(), bars }, msi: Msi::default() }));
    h.backend = Some(bridge.clone());
    h.print(&format!("PCIE4: vfio_user: listening on {path} (BAR bases under RC control: {bases:x?})"));
    let (mut connected, mut idle, mut tick_no) = (false, 0u64, 0u64);
    let mut n = Counts::default();
    loop {
        let blocking = idle > IDLE_BLOCK;
        if blocking || tick_no % 16 == 0 {
            let mut g = bridge.borrow_mut();
            let g = &mut *g;
            g.server
                .poll(&mut g.dev, if blocking { Duration::from_millis(1) } else { Duration::ZERO })
                .map_err(|e| format!("vfio-user poll: {e}"))?;
            if g.server.is_connected() {
                connected = true;
            } else if connected {
                break;
            }
        }
        loop {
            let op = bridge.borrow_mut().dev.ops.pop_front();
            let Some(op) = op else { break };
            if trace {
                let d = match &op {
                    Op::CfgRead { id, off, len } => format!("cfg read id={id} {off:#x}+{len}"),
                    Op::CfgWrite { off, data } => format!("cfg write {off:#x} {data:02x?}"),
                    Op::BarRead { id, bar, off, len } => format!("bar{bar} read id={id} {off:#x}+{len}"),
                    Op::BarWrite { bar, off, data } => format!("bar{bar} write {off:#x}+{}", data.len()),
                };
                eprintln!("vfio_user: clk {}: {d}", h.clocks());
            }
            exec(h, &bridge, &bases, op, &mut n).await?;
            idle = 0;
            tick_no = 0;
        }
        if !blocking {
            let before = h.activity;
            h.tick().await;
            idle = if h.activity == before { idle + 1 } else { 0 };
            tick_no += 1;
        }
    }
    // let the endpoint finish what it was doing, then report
    h.idle(2000).await;
    let (rd, wr, msi) = h.served;
    h.print(&format!(
        "PCIE4: vfio_user: {} config reads, {} config writes, {} BAR reads, {} BAR writes; endpoint DMA: {rd} reads, {wr} writes, {msi} MSIs; {} clocks",
        n.cfg_r,
        n.cfg_w,
        n.bar_r,
        n.bar_w,
        h.clocks()
    ));
    h.check(connected, "a vfio-user client connected");
    Ok(())
}
