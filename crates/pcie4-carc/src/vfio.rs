// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `vfio_user` host program (`+PCIE4_HOST=vfio_user +PCIE4_VFIO_SOCK=<path>`): the root complex's host is a QEMU guest
//! connected through vfio-user (PLAN.md D8, full system).
//!
//! The [`Bridge`] (the vfio-user server, the guest's view of the device and the interrupt state) is created with the shell
//! core, so the socket is bound at simulation time 0, before the link trains, and the core's clock edge serves it
//! ([`Bridge::poll`], from `Core::tick`): QEMU's realize-time traffic (VERSION, DMA_MAP, region and IRQ info) is answered at
//! once while the link trains; config and BAR accesses that arrive before the root complex can issue them wait in the
//! operation queue (their replies deferred) and run in order once it has enumerated the endpoint. QEMU may be started before
//! or after the simulation.
//!
//! The root complex enumerates the endpoint first ([`Host::enumerate`]: it owns the BAR addresses of the simulated link and
//! programs the MSI-X table with host-kernel messages), then the command register and the MSI enable are cleared so the guest
//! finds a fresh device, and the queued operations are served:
//!
//! * config space accesses (all 4 KB) become Type-0 CfgRd/CfgWr TLPs; the BAR registers (0x10..0x28) are emulated for the
//!   guest (sizing and the values it writes) and never forwarded, so the simulated BARs stay where the RC put them. Writes to
//!   the MSI capability and to Device Control are mirrored back (the bridge reads the registers again) to learn the MSI
//!   address and vector count and the max payload/read request size the root complex must honour. A write of Device Control
//!   bit 15 and `DEVICE_RESET` are function-level resets: the root complex waits for the endpoint's FLR sequence
//!   (`cfg_flr_in_process` .. `cfg_flr_done`, config space back to its seeded values) and restores the BARs and its own
//!   programming;
//! * BAR region offsets become MRd/MWr TLPs at (simulated BAR base + offset); reads are deferred until the CplD arrives;
//! * the endpoint's memory reads and writes are served from guest memory through [`Server::dma_read`] / `dma_write` (guest
//!   physical = PCIe address, no IOMMU), with the CplDs built by [`Host`]'s usual path; a write to the MSI address the guest
//!   programmed becomes [`Server::trigger`] of the vector in the data; a write of the host-kernel MSI-X message of vector v
//!   becomes the MSI-X interrupt v (index 2); an Assert_INTx message becomes the INTx eventfd (index 0), re-raised after the
//!   client's unmask while the line stays asserted;
//! * when the client disconnects the program ends (`PCIE4: PASS` if no check failed).
//!
//! The simulation never blocks while anything is open (a queued or running operation, a deferred read, a TLP in either engine
//! or the core, an outstanding endpoint request, a beat on an AXI interface); once the system has been quiet for
//! `QUIET_TICKS` cycles it sleeps in `poll` for up to a millisecond between bursts of [`IDLE_BURST`] cycles and wakes on socket
//! input (see `Core::pump_vfio`).

use crate::cfg::CoreCfg;
use crate::host::{Host, HostBackend, MSIX_ADDR, MSIX_DATA};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::Duration;
use vfio_user::{Config, Device, IrqType, ReadStatus, Server};

/// `user_clk` cycles between non-sleeping polls of the socket while something is open.
pub const POLL_EVERY: u64 = 8;
/// `user_clk` cycles run after each sleeping poll of a quiet system.
pub const IDLE_BURST: u32 = 16;
const BAR_REGS: std::ops::Range<u32> = 0x10..0x28;
const EIO: u32 = 5;

enum Op {
    CfgRead { id: u16, off: u32, len: usize },
    CfgWrite { off: u32, data: Vec<u8> },
    BarRead { id: u16, bar: usize, off: u64, len: usize },
    BarWrite { bar: usize, off: u64, data: Vec<u8> },
    Reset,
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

/// The legacy interrupt line as the bridge delivers it to the client.
#[derive(Clone, Copy, Default)]
struct Intx {
    /// Assert_INTx received and not yet deasserted.
    asserted: bool,
    /// The eventfd was signalled for this assertion.
    delivered: bool,
    /// The client masked the line after the delivery (it unmasks at the guest's end of interrupt).
    saw_masked: bool,
}

/// The vfio-user [`Device`]: queues what the client asks and answers what it can by itself.
struct BridgeDev {
    ops: VecDeque<Op>,
    bars: [BarEmu; 6],
}

impl BridgeDev {
    fn new(cfg: &CoreCfg) -> BridgeDev {
        let mut bars = [BarEmu::default(); 6];
        let mut i = 0usize;
        while i < 6 {
            let b = cfg.bars[i];
            if b.size == 0 {
                i += 1;
                continue;
            }
            let pf = u32::from(b.prefetch) << 3;
            if b.io {
                bars[i] = BarEmu { present: true, mask: !(b.size - 1) as u32 & !3, flags: 1, val: 0 };
                i += 1;
            } else if b.is64 {
                bars[i] = BarEmu { present: true, mask: !(b.size - 1) as u32 & !0xf, flags: 4 | pf, val: 0 };
                bars[i + 1] = BarEmu { present: true, mask: (!(b.size - 1) >> 32) as u32, flags: 0, val: 0 };
                i += 2;
            } else {
                bars[i] = BarEmu { present: true, mask: !(b.size - 1) as u32 & !0xf, flags: pf, val: 0 };
                i += 1;
            }
        }
        BridgeDev { ops: VecDeque::new(), bars }
    }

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
        // the emulated BAR registers go back to 0 now (the guest's view); the endpoint's function-level reset runs in order
        for b in &mut self.bars {
            b.val = 0;
        }
        self.ops.push_back(Op::Reset);
    }
}

/// The vfio-user server, the device state, and the interrupts the guest programmed; the endpoint's memory side of [`Host`].
pub struct Bridge {
    server: Server,
    dev: BridgeDev,
    msi: Msi,
    intx: Intx,
    /// Assert_INTx messages received.
    intx_asserts: u64,
    /// The BAR bases and sizes the root complex assigned (known once it has enumerated).
    bases: [(u64, u64); 6],
    /// The enumeration is done and the device is fresh: queued operations may run.
    ready: bool,
    /// An operation is executing.
    busy: bool,
    connected: bool,
    disconnected: bool,
    /// A config or BAR access of the client has been queued at some time (the realize-time traffic has started).
    seen_access: bool,
    trace: bool,
    path: String,
}

impl Bridge {
    /// Bind the vfio-user socket at `path` for the device `cfg` describes (BAR regions, MSI/MSI-X vector counts).
    pub fn new(path: &str, cfg: &CoreCfg) -> Result<Bridge, String> {
        let mut vc = Config::default();
        let mut i = 0usize;
        while i < 6 {
            let b = cfg.bars[i];
            if b.size != 0 && !b.io {
                vc = vc.with_region(i as u32, b.size);
            }
            i += if b.is64 { 2 } else { 1 };
        }
        vc = vc
            .with_irq_count(IrqType::Msi, if cfg.msi_enabled { 1 << cfg.msi_mmc } else { 0 })
            .with_irq_count(IrqType::Msix, if cfg.msix_enabled { cfg.msix_table_size } else { 0 });
        let mut server = Server::bind(path, vc).map_err(|e| format!("cannot bind {path}: {e}"))?;
        // PCIE4_VFIO_TRACE=1 in the environment: every client command and every executed operation on stderr
        let trace = std::env::var_os("PCIE4_VFIO_TRACE").is_some();
        server.set_echo_log(trace);
        Ok(Bridge {
            server,
            dev: BridgeDev::new(cfg),
            msi: Msi::default(),
            intx: Intx::default(),
            intx_asserts: 0,
            bases: [(0, 0); 6],
            ready: false,
            busy: false,
            connected: false,
            disconnected: false,
            seen_access: false,
            trace,
            path: path.to_string(),
        })
    }

    /// The enumeration is done: queued operations are being served.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// No operation queued or executing and no read the client is waiting for.
    pub fn is_idle(&self) -> bool {
        self.dev.ops.is_empty() && !self.busy && self.server.pending_read_count() == 0
    }

    /// Serve the socket: commands, the (re)delivery of a legacy interrupt that is still asserted. Waits up to `wait` for the
    /// client.
    pub fn poll(&mut self, wait: Duration) -> Result<(), String> {
        self.server.poll(&mut self.dev, wait).map_err(|e| format!("vfio-user poll: {e}"))?;
        if self.server.is_connected() {
            self.connected = true;
        } else if self.connected {
            self.disconnected = true;
        }
        self.seen_access |= !self.dev.ops.is_empty();
        self.intx_service();
        Ok(())
    }

    /// The client has asked for a config or BAR access at some time (`+PCIE4_VFIO_HOLD_LINK` waits for this).
    pub fn seen_access(&self) -> bool {
        self.seen_access
    }

    /// Signal INTx if the line is asserted and not yet delivered; after a delivery wait for the client's mask and unmask (its
    /// end of interrupt) and raise it again if the line is still asserted.
    fn intx_service(&mut self) {
        let x = self.intx;
        if !x.asserted {
            return;
        }
        if x.delivered {
            let masked = self.server.irq_masked(IrqType::Intx, 0);
            if masked {
                self.intx.saw_masked = true;
            } else if x.saw_masked {
                self.intx.delivered = false;
                self.intx.saw_masked = false;
            }
        }
        if !self.intx.delivered {
            // (not armed or masked: tried again at the next poll)
            if let Ok(true) = self.server.trigger(IrqType::Intx, 0) {
                self.intx.delivered = true;
                self.intx.saw_masked = false;
            }
        }
    }
}

impl HostBackend for Bridge {
    fn dma_read(&mut self, addr: u64, buf: &mut [u8]) -> Result<(), String> {
        self.server.dma_read(addr, buf).map_err(|e| format!("guest memory read failed: {e}"))
    }

    fn dma_write(&mut self, addr: u64, data: &[u8]) -> Result<(), String> {
        self.server.dma_write(addr, data).map_err(|e| format!("guest memory write failed: {e}"))
    }

    fn msi(&mut self, addr: u64, data: u32) -> Option<Result<(), String>> {
        if self.trace {
            eprintln!("vfio_user: endpoint write {data:#x} to {addr:#x} (MSI enabled {}, address {:#x})", self.msi.enabled, self.msi.addr);
        }
        if addr == MSIX_ADDR && data & !0xfff == MSIX_DATA {
            let vector = data & 0xfff;
            return Some(match self.server.trigger(IrqType::Msix, vector) {
                Ok(true) => Ok(()),
                Ok(false) => Err(format!("MSI-X vector {vector} is not armed or is masked")),
                Err(e) => Err(format!("trigger MSI-X vector {vector}: {e}")),
            });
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

    fn intx(&mut self, assert: bool, pin: u8) -> Result<(), String> {
        if self.trace {
            eprintln!("vfio_user: {}_INTx pin {pin}", if assert { "Assert" } else { "Deassert" });
        }
        if pin != 0 {
            return Err(format!("INTx pin {pin}: only INTA is exported"));
        }
        self.intx_asserts += u64::from(assert);
        self.intx = Intx { asserted: assert, ..Intx::default() };
        self.intx_service();
        Ok(())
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

/// A fresh device for the guest: memory/bus master off, MSI off (the guest enables what it uses).
async fn fresh(h: &mut Host, b: &Rc<RefCell<Bridge>>) -> Result<(), String> {
    h.cfg_write(0x04, 0, 0x3).await?;
    if let Some(mc) = h.en.msi_cap {
        h.cfg_write(mc, 0, 0x4).await?;
    }
    b.borrow_mut().msi = Msi::default();
    Ok(())
}

/// The endpoint has just completed (or is about to complete) a function-level reset started at completion count `n0`: wait
/// for it, put back what the root complex owns and hand the guest a fresh device.
async fn after_flr(h: &mut Host, b: &Rc<RefCell<Bridge>>, n0: u64) -> Result<(), String> {
    h.wait_flr(n0).await?;
    h.restore().await?;
    fresh(h, b).await?;
    h.print(&format!("PCIE4: vfio_user: function-level reset done (config space restored), {} clocks", h.clocks()));
    Ok(())
}

#[derive(Default)]
struct Counts {
    cfg_r: u64,
    cfg_w: u64,
    bar_r: u64,
    bar_w: u64,
    resets: u64,
}

async fn exec(h: &mut Host, b: &Rc<RefCell<Bridge>>, bases: &[(u64, u64); 6], op: Op, n: &mut Counts) -> Result<(), String> {
    match op {
        Op::CfgRead { id, off, len } => {
            n.cfg_r += 1;
            let mut out = vec![0u8; len];
            let first = off & !3;
            let last = (off + len as u32 + 3) & !3;
            // the DWs the endpoint serves (the BAR registers are the bridge's): one pipelined burst
            let regs: Vec<u32> = (first..last).step_by(4).filter(|d| !BAR_REGS.contains(d)).collect();
            let res = h.cfg_read_many(&regs).await;
            if let Ok(vals) = &res {
                let mut it = vals.iter();
                for d in (first..last).step_by(4) {
                    let v = if BAR_REGS.contains(&d) { b.borrow().dev.emu_dw(d) } else { *it.next().expect("one value per DW") };
                    for (k, x) in v.to_le_bytes().iter().enumerate() {
                        let a = d + k as u32;
                        if a >= off && a < off + len as u32 {
                            out[(a - off) as usize] = *x;
                        }
                    }
                }
            }
            let r = match &res {
                Ok(_) => b.borrow_mut().server.complete_read(id, &out),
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
                let flr = h.en.pcie_cap.is_some_and(|pc| d == pc + 8) && be & 2 != 0 && v >> 15 & 1 != 0;
                let n0 = h.flr_count();
                let r = h.cfg_write(d, v, be).await;
                let ok = r.is_ok();
                h.check(ok, &format!("config write {d:#x}: {}", r.err().unwrap_or_default()));
                if flr {
                    // Device Control bit 15: the guest initiated a function-level reset
                    n.resets += 1;
                    after_flr(h, b, n0).await?;
                    continue;
                }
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
        Op::Reset => {
            n.resets += 1;
            // DEVICE_RESET is a function-level reset of the endpoint: Device Control bit 15
            if let Some(pc) = h.en.pcie_cap {
                let n0 = h.flr_count();
                let r = h.cfg_write(pc + 8, 1 << 15, 0b0010).await;
                h.check(r.is_ok(), &format!("FLR write: {}", r.err().unwrap_or_default()));
                after_flr(h, b, n0).await?;
            }
            Ok(())
        }
    }
}

/// The host program.
pub async fn run(h: &mut Host) -> Result<(), String> {
    let bridge = h.vfio_bridge().ok_or("the vfio_user program needs the shell core's vfio-user bridge")?;
    h.msix_table = true;
    let en = h.enumerate().await?;
    // the regions the guest will see are the ones the RC assigned
    let mut bases = [(0u64, 0u64); 6];
    let mut i = 0usize;
    while i < 6 {
        let size = en.bars[i].1;
        if size == 0 || en.bar_is_io[i] {
            i += 1; // (I/O BARs are not exported: the bridge issues memory TLPs only)
            continue;
        }
        bases[i] = en.bars[i];
        i += if (en.bar_flags[i] >> 1) & 3 == 2 { 2 } else { 1 };
    }
    h.backend = Some(bridge.clone());
    fresh(h, &bridge).await?;
    let (path, early, queued) = {
        let mut g = bridge.borrow_mut();
        g.bases = bases;
        g.ready = true;
        (g.path.clone(), g.server.command_log().len(), g.dev.ops.len())
    };
    h.print(&format!(
        "PCIE4: vfio_user: serving {path} (bound at time 0; BAR bases under RC control: {bases:x?}); {early} client commands \
         answered before the link was up and the endpoint enumerated, {queued} config/BAR accesses of them waiting"
    ));
    let trace = bridge.borrow().trace;
    let mut n = Counts::default();
    loop {
        let (op, gone) = {
            let mut g = bridge.borrow_mut();
            let op = g.dev.ops.pop_front();
            g.busy = op.is_some();
            (op, g.disconnected)
        };
        let Some(op) = op else {
            if gone {
                break;
            }
            h.tick().await;
            continue;
        };
        if trace {
            let d = match &op {
                Op::CfgRead { id, off, len } => format!("cfg read id={id} {off:#x}+{len}"),
                Op::CfgWrite { off, data } => format!("cfg write {off:#x} {data:02x?}"),
                Op::BarRead { id, bar, off, len } => format!("bar{bar} read id={id} {off:#x}+{len}"),
                Op::BarWrite { bar, off, data } => format!("bar{bar} write {off:#x}+{}", data.len()),
                Op::Reset => "device reset".to_string(),
            };
            eprintln!("vfio_user: clk {}: {d}", h.clocks());
        }
        let r = exec(h, &bridge, &bases, op, &mut n).await;
        bridge.borrow_mut().busy = false;
        r?;
    }
    // let the endpoint finish what it was doing, then report
    h.idle(2000).await;
    let (rd, wr, msi) = h.served;
    h.print(&format!(
        "PCIE4: vfio_user: {} config reads, {} config writes, {} BAR reads, {} BAR writes, {} resets; endpoint DMA: {rd} reads, {wr} writes, {msi} MSI/MSI-X, {} INTx asserts; {} clocks",
        n.cfg_r,
        n.cfg_w,
        n.bar_r,
        n.bar_w,
        n.resets,
        bridge.borrow().intx_asserts,
        h.clocks()
    ));
    let connected = bridge.borrow().connected;
    h.check(connected, "a vfio-user client connected");
    Ok(())
}
