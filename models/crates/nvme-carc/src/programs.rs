// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The NVMe driver as a PCIe host program (`+PCIE4_HOST=nvme_drv`): it enumerates the endpoint through the pcie4 host, takes BAR 0 as
//! the NVMe register space, and runs `nvme::scenario::session` over it: register accesses are PCIe memory reads / writes of the BAR,
//! the driver's queues and data live in host memory the controller reaches by DMA, interrupts arrive as MSI.

use carcilator_rt::foreign::Init;
use nvme::checker::{Checker, Traced};
use nvme::driver::{DrvFault, NvmeDriver};
use nvme::mem::HostIf;
use nvme::regs::{MSIX_DATA, bar2_base};
use nvme::scenario::Opts;
use pcie4_carc::host::Host;
use pcie4_carc::programs::{ExtraFn, register};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

#[derive(Clone, Copy)]
struct Cfg {
    fault: DrvFault,
    seed: u64,
    irq: bool,
    minimal: bool,
    msix: bool,
    nc: bool,
    cmb: bool,
    pmr: bool,
}

thread_local! {
    static CFG: RefCell<Cfg> = const { RefCell::new(Cfg { fault: DrvFault::None, seed: 1, irq: false, minimal: false, msix: false, nc: false, cmb: false, pmr: false }) };
}

/// Read the plusargs of the run (called when the shell is built).
pub fn configure(init: &Init<'_>) {
    let mut c = Cfg { fault: DrvFault::None, seed: 1, irq: init.test_plusarg("NVME_IRQ"), minimal: init.plusarg("NVME_SCEN=") == Some("min"), msix: init.test_plusarg("NVME_MSIX"), nc: init.test_plusarg("NVME_NC"), cmb: init.test_plusarg("NVME_CMB"), pmr: init.test_plusarg("NVME_PMR") };
    if let Some(n) = init.plusarg("NVME_FAULT=") {
        c.fault = DrvFault::parse(n).unwrap_or_else(|| panic!("nvme-carc: unknown +NVME_FAULT={n}"));
    }
    if let Some(n) = init.plusarg("NVME_SEED=") {
        c.seed = n.parse().unwrap_or_else(|_| panic!("nvme-carc: bad +NVME_SEED={n}"));
    }
    CFG.with(|x| *x.borrow_mut() = c);
}

type Fut<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn nvme_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(nvme_main(h))
}

/// Register the host programs with the pcie4-carc program table (before the core is built).
pub fn register_all() {
    register("nvme_drv", nvme_entry as ExtraFn);
}

/// The driver's view of the controller over the PCIe host: BAR 0 accesses and host memory.
struct PcieIf<'a> {
    h: &'a mut Host,
    bar: u64,
    /// BAR 2 (the Persistent Memory Region) and its size: the register bus offsets from `bar2_base(bar2_size)` on go there.
    bar2: u64,
    bar2_size: u64,
    /// The enabled CMB: controller address, BAR 0 offset, size. Host accesses to it are BAR accesses: writes are queued (`out`) and
    /// sent before the next register access, reads come from `cache`, which `sync_in` fills from the device.
    cmb: Option<(u64, u64, u64)>,
    out: Vec<(u64, Vec<u8>)>,
    cache: std::collections::BTreeMap<u64, u8>,
    taken: usize,
    waited: usize,
    msix: bool,
}

impl PcieIf<'_> {
    /// The BAR 0 offset of `len` bytes at controller address `addr` when they are in the enabled CMB.
    fn cmb_off(&self, addr: u64, len: usize) -> Option<u64> {
        let (cba, off, size) = self.cmb?;
        (addr >= cba && addr + len as u64 <= cba + size).then(|| off + (addr - cba))
    }

    /// The PCIe address of register-bus offset `off`: BAR 0, or BAR 2 from `bar2_base(bar2_size)`.
    fn addr(&self, off: u64) -> u64 {
        let base = bar2_base(self.bar2_size);
        if self.bar2_size != 0 && off >= base { self.bar2 + (off - base) } else { self.bar + off }
    }

    /// Send the CMB writes queued by `mwrite` (posted writes of at most 128 bytes, in order).
    async fn drain(&mut self) -> Result<(), String> {
        // the register bus serves single-beat AXI transfers (axi_adapt.sv): split at the 16-byte beats of the 128-bit bus
        for (o, d) in std::mem::take(&mut self.out) {
            let mut at = 0usize;
            while at < d.len() {
                let a = self.bar + o + at as u64;
                let n = ((16 - a % 16) as usize).min(d.len() - at);
                self.h.mem_write(a, &d[at..at + n]).await?;
                at += n;
            }
        }
        Ok(())
    }
}

impl HostIf for PcieIf<'_> {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        self.drain().await?;
        let d = self.h.mem_read(self.addr(off), 4).await?;
        Ok(u32::from_le_bytes(d[0..4].try_into().map_err(|_| "short BAR read".to_string())?))
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.drain().await?;
        self.h.mem_write(self.addr(off), &v.to_le_bytes()).await
    }
    fn cmb_window(&mut self, cba: u64, bar_off: u64, size: u64) {
        self.cmb = Some((cba, bar_off, size));
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        match self.cmb_off(addr, len) {
            Some(o) => (0..len as u64).map(|i| self.cache.get(&(o + i)).copied().unwrap_or(0)).collect(),
            None => self.h.host_mem_read(addr, len),
        }
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        match self.cmb_off(addr, data.len()) {
            Some(o) => {
                for (i, b) in data.iter().enumerate() {
                    self.cache.insert(o + i as u64, *b);
                }
                self.out.push((o, data.to_vec()));
            }
            None => self.h.host_mem_write(addr, data),
        }
    }
    async fn sync_in(&mut self, addr: u64, len: usize) {
        if let Some(o) = self.cmb_off(addr, len) {
            let _ = self.drain().await;
            let mut done = 0usize;
            while done < len {
                let a = self.bar + o + done as u64;
                let n = ((16 - a % 16) as usize).min(len - done);
                if let Ok(d) = self.h.mem_read(a, n).await {
                    for (i, b) in d.iter().enumerate() {
                        self.cache.insert(o + (done + i) as u64, *b);
                    }
                }
                done += n;
            }
        }
    }
    async fn wait(&mut self, n: u64) {
        let _ = self.drain().await;
        self.h.idle(n).await
    }
    async fn wait_irq(&mut self, n: u64) -> bool {
        let _ = self.drain().await;
        // true when an MSI arrived since the last call returned (also one that arrived before this call)
        let mut left = n;
        loop {
            let len = self.h.pending_msis().len();
            if len > self.waited {
                self.waited = len;
                return true;
            }
            if left == 0 {
                return false;
            }
            let step = left.min(8);
            self.h.idle(step).await;
            left -= step;
        }
    }
    fn take_irqs(&mut self) -> Vec<u16> {
        // every MSI the endpoint sent since the last call: with the MSI-X table of the controller the data names the vector
        // (`MSIX_DATA + vector`), with the bridge's single MSI it is always vector 0
        let all = self.h.pending_msis();
        let out = all.iter().skip(self.taken).map(|&(_, d)| if self.msix { d.wrapping_sub(MSIX_DATA) as u16 } else { 0 }).collect();
        self.taken = all.len();
        out
    }
}

pub async fn nvme_main(h: &mut Host) -> Result<(), String> {
    let cfg = CFG.with(|c| *c.borrow());
    let en = h.enumerate().await?;
    let (bar, size) = en.bars[0];
    let (bar2, bar2_size) = if cfg.pmr { en.bars[2] } else { (0, 0) };
    let mut nvec = 1u16;
    if cfg.msix {
        let (ptr, n, ..) = en.msix.ok_or("NVME_MSIX: the endpoint has no MSI-X capability")?;
        nvec = n as u16;
        let ctl = h.cfg_read(ptr).await? >> 16;
        h.cfg_write(ptr, (ctl | 0x8000) << 16, 0xc).await?;
    }
    h.check(size >= 0x2000, &format!("BAR 0 is {size:#x} bytes"));
    let name = h.name.clone();
    h.print(&format!("NVME: driver on BAR 0 {bar:#x} ({size:#x} bytes), fault {:?}, seed {}", cfg.fault, cfg.seed));
    let chk = Rc::new(RefCell::new(Checker::new()));
    {
        let mut c = chk.borrow_mut();
        c.msix = cfg.msix;
        c.msix_table = cfg.msix;
        c.vectors = nvec;
        c.pmr_bytes = bar2_size;
    }
    let res = {
        let mut t = Traced::new(PcieIf { h, bar, bar2, bar2_size, cmb: None, out: Vec::new(), cache: Default::default(), taken: 0, waited: 0, msix: cfg.msix }, chk.clone());
        t.ps_per_clock = 4000;
        let mut d = NvmeDriver::new(t, 0x10_0000);
        d.fault = cfg.fault;
        d.poll_limit = 4_000_000;
        if bar2_size != 0 {
            d.pmr_bytes = bar2_size;
        }
        let o = Opts { seed: cfg.seed, irq: cfg.irq, vectors: nvec, rounds: 2, hook: !cfg.minimal, coalescing: cfg.msix, intms: !cfg.minimal && !cfg.msix, negatives: true, minimal: cfg.minimal, msix_table: cfg.msix, noncontig: cfg.nc, cmb: cfg.cmb, pmr: cfg.pmr };
        nvme::scenario::session(&mut d, o).await
    };
    let c = chk.borrow();
    for v in c.viol.iter().take(40) {
        h.print(&format!("NVME VIOLATION [{name}] {v}"));
    }
    let ids: Vec<&str> = c.rules().iter().map(|r| r.id()).collect();
    h.print(&format!("NVME RULES [{name}] {}", ids.join(" ")));
    match res {
        Ok(k) if ids.is_empty() => h.print(&format!(
            "NVME E2E PASS [{name}] admin={} io={} nc_queues={} msix_masks={} cmb_cmds={} pmr_checks={} reads={} writes={} compares={} compare_fail={} zeroes={} dsm={} flushes={} prp_lists={} sgls={} buckets={} negatives={} queues={} aers={} aborts={} formats={} irqs={} resets={} shutdowns={} logs={} features={} events={} commands={}",
            k.admin, k.io, k.nc_queues, k.msix_masks, k.cmb_cmds, k.pmr_checks, k.reads, k.writes, k.compares, k.compare_fail, k.zeroes, k.dsm, k.flushes, k.prp_lists, k.sgls, k.buckets, k.negatives, k.queues, k.aers, k.aborts, k.formats, k.irqs, k.resets, k.shutdowns, k.logs, k.features, c.events, c.commands
        )),
        Ok(_) => h.print(&format!("NVME E2E FAIL [{name}]: rule violation(s) {}", ids.join(" "))),
        Err(e) => h.print(&format!("NVME E2E FAIL [{name}]: {e}")),
    }
    Ok(())
}
