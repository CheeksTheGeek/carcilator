// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The xHCI driver as a PCIe host program (`+PCIE4_HOST=usbhc_xhci`): it enumerates the endpoint through the pcie4 host, takes BAR 0 as
//! the xHCI register space, and runs `usbhc::xhci::scenario::session` over it: register accesses are PCIe memory reads / writes of the
//! BAR, the driver's structures live in host memory the controller reaches by DMA, events arrive as MSI.

use carcilator_rt::foreign::Init;
use pcie4_carc::host::Host;
use pcie4_carc::programs::{ExtraFn, register};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use usbhc::legacy::Observed;
use usbhc::mem::HostIf;
use usbhc::xhci::checker::{Checker, Traced};
use usbhc::xhci::driver::{DrvFault, XhciDriver};
use usbhc::xhci::scenario::{Opts, session};

#[derive(Clone, Copy)]
struct Cfg {
    fault: DrvFault,
    seed: u64,
    port: u8,
    irq: bool,
    stall: bool,
    cmd_only: bool,
    ext: bool,
    hub: bool,
    pins: bool,
    pm: bool,
}

thread_local! {
    /// `+USBHC_FAULT=` as given (the legacy drivers parse it with their own fault enum).
    static FAULT_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    static CFG: RefCell<Cfg> = const { RefCell::new(Cfg { fault: DrvFault::None, seed: 1, port: 1, irq: false, stall: true, cmd_only: false, ext: false, hub: false, pins: false, pm: false }) };
}

/// Read the plusargs of the run (called when the shell is built).
pub fn configure(init: &Init<'_>) {
    let mut c = Cfg { fault: DrvFault::None, seed: 1, port: 1, irq: init.test_plusarg("USBHC_IRQ"), stall: !init.test_plusarg("USBHC_NOSTALL"), cmd_only: init.plusarg("USBHC_SCEN=") == Some("cmd"), ext: init.test_plusarg("USBHC_EXT"), hub: init.test_plusarg("USBHC_HUB"), pins: init.test_plusarg("USBHC_PINS"), pm: init.test_plusarg("USBHC_PM") };
    FAULT_NAME.with(|f| *f.borrow_mut() = init.plusarg("USBHC_FAULT=").unwrap_or("").to_string());
    if let Some(n) = init.plusarg("USBHC_FAULT=") {
        // the xHCI driver defects; a legacy run names its own driver defect, which is not an xHCI one
        c.fault = DrvFault::parse(n).unwrap_or(DrvFault::None);
    }
    if let Some(n) = init.plusarg("USBHC_SEED=") {
        c.seed = n.parse().unwrap_or_else(|_| panic!("usbhc-carc: bad +USBHC_SEED={n}"));
    }
    if let Some(n) = init.plusarg("USBHC_PORT=") {
        c.port = n.parse().unwrap_or_else(|_| panic!("usbhc-carc: bad +USBHC_PORT={n}"));
    }
    if let Some(n) = init.plusarg("USBHC_SLOW=").and_then(|v| v.parse().ok()) {
        usbhc::legacy::set_slow(n);
    }
    CFG.with(|x| *x.borrow_mut() = c);
}

type Fut<'a> = Pin<Box<dyn Future<Output = Result<(), String>> + 'a>>;

fn xhci_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(xhci_main(h))
}

/// Register the host programs with the pcie4-carc program table (before the core is built).
pub fn register_all() {
    register("usbhc_xhci", xhci_entry as ExtraFn);
    register("usbhc_ehci", ehci_entry as ExtraFn);
    register("usbhc_ohci", ohci_entry as ExtraFn);
    register("usbhc_uhci", uhci_entry as ExtraFn);
}

/// The driver's view of the controller over the PCIe host: BAR 0 accesses and host memory.
struct PcieIf<'a> {
    h: &'a mut Host,
    bar: u64,
}

impl HostIf for PcieIf<'_> {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        let d = self.h.mem_read(self.bar + off, 4).await?;
        Ok(u32::from_le_bytes(d[0..4].try_into().map_err(|_| "short BAR read".to_string())?))
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.h.mem_write(self.bar + off, &v.to_le_bytes()).await
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        self.h.host_mem_read(addr, len)
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        self.h.host_mem_write(addr, data)
    }
    async fn w16(&mut self, off: u64, v: u16) -> Result<(), String> {
        self.h.mem_write(self.bar + off, &v.to_le_bytes()).await
    }
    async fn wait(&mut self, n: u64) {
        self.h.idle(n).await
    }
    async fn wait_irq(&mut self, n: u64) -> bool {
        self.h.wait_msi(0, n).await.is_ok()
    }
}

pub async fn xhci_main(h: &mut Host) -> Result<(), String> {
    let cfg = CFG.with(|c| *c.borrow());
    let fname = FAULT_NAME.with(|f| f.borrow().clone());
    if DrvFault::parse(&fname).is_none() {
        return Err(format!("unknown +USBHC_FAULT={fname}"));
    }
    let en = h.enumerate().await?;
    let (bar, size) = en.bars[0];
    h.check(size >= 0x1000, &format!("BAR 0 is {size:#x} bytes"));
    let name = h.name.clone();
    h.print(&format!("USBHC: xhci driver on BAR 0 {bar:#x} ({size:#x} bytes), fault {:?}, seed {}, port {}", cfg.fault, cfg.seed, cfg.port));
    let chk = Rc::new(RefCell::new(Checker::new()));
    let res = {
        let mut t = Traced::new(PcieIf { h, bar }, chk.clone());
        t.ps_per_clock = 4000;
        t.chk.borrow_mut().uframe_clk = 250;
        if cfg.pins {
            // a link with LFPS exit handshakes on its pins takes as long as the handshake: at most 10 ms (USB 3.2 Table 6-30, U3 wakeup) of 4 ns clocks
            t.chk.borrow_mut().pls_wait = 2_500_000;
        }
        let mut d = XhciDriver::new(t, 0x10_0000);
        d.fault = cfg.fault;
        d.use_irq = cfg.irq;
        if cfg.pins {
            d.poll_limit = 800_000;
        }
        session(&mut d, Opts { port: cfg.port, stall: cfg.stall, seed: cfg.seed, irq: cfg.irq, cmd_only: cfg.cmd_only, ext: cfg.ext, hub: cfg.hub, pm: cfg.pm }).await
    };
    chk.borrow_mut().finish();
    let c = chk.borrow();
    let pm = usbhc::xhci::pinlink::pm_done();
    for v in c.viol.iter().take(40) {
        h.print(&format!("USBHC VIOLATION [{name}] {v}"));
    }
    // the rules the checkers on the pins of the links reported join those of the driver-visible checker
    let mut ids: Vec<String> = c.rules().iter().map(|r| r.id().to_string()).chain(usbhc::xhci::pinlink::pin_rules()).collect();
    ids.sort();
    ids.dedup();
    h.print(&format!("USBHC RULES [{name}] {}", ids.join(" ")));
    match res {
        Ok(k) if ids.is_empty() => h.print(&format!(
            "USBHC E2E PASS [{name}] commands={} control={} bulk_out={} bulk_in={} interrupt={} iso_out={} iso_in={} stalls={} recoveries={} stops={} resets={} cmd_stops={} irqs={} streams={} flags={} stop_events={} intervals={} pm={} hubs={} events={} xfer_trbs={} ux_exit={} u1_enter={} u2_enter={} u3_enter={}",
            k.commands, k.control, k.bulk_out, k.bulk_in, k.interrupt, k.iso_out, k.iso_in, k.stalls, k.recoveries, k.stops, k.resets, k.cmd_stops, k.irqs, k.streams, k.flags, k.stop_events, k.intervals, k.pm, k.hubs, c.events, c.transfers, pm[0], pm[1], pm[2], pm[3]
        )),
        Ok(_) => h.print(&format!("USBHC E2E FAIL [{name}]: rule violation(s) {}", ids.join(" "))),
        Err(e) => h.print(&format!("USBHC E2E FAIL [{name}]: {e}")),
    }
    Ok(())
}

fn ehci_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(legacy_main::<EhciRun>(h))
}
fn ohci_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(legacy_main::<OhciRun>(h))
}
fn uhci_entry(h: &mut Host) -> Fut<'_> {
    Box::pin(legacy_main::<UhciRun>(h))
}

/// What the generic legacy host program needs of one controller family: its driver session and its rule checker.
trait LegacyRun {
    const NAME: &'static str;
    /// Run the seeded session of the driver (with the defect named `fault`) over `h`; the checker's rule ids and its violation lines.
    async fn run(h: PcieIf<'_>, fault: &str, seed: u64, port: u8) -> (Result<usbhc::legacy::Counts, String>, Vec<String>, Vec<String>);
}

macro_rules! legacy_run {
    ($ty:ident, $name:literal, $m:ident, $Fault:ident, $Driver:ident, $Checker:ident) => {
        struct $ty;
        impl LegacyRun for $ty {
            const NAME: &'static str = $name;
            async fn run(h: PcieIf<'_>, fault: &str, seed: u64, port: u8) -> (Result<usbhc::legacy::Counts, String>, Vec<String>, Vec<String>) {
                use usbhc::$m::{$Checker, $Driver, $Fault};
                let chk = Rc::new(RefCell::new($Checker::new()));
                let mut d = $Driver::new(Observed::new(h, chk.clone()), 0x10_0000);
                d.fault = match $Fault::parse(fault) {
                    Some(f) => f,
                    None => return (Err(format!("unknown +USBHC_FAULT={fault}")), vec![], vec![]),
                };
                let r = d.session_seeded(port, seed).await;
                let c = chk.borrow();
                (r, c.rules().iter().map(|r| r.id().to_string()).collect(), c.viol.iter().take(40).map(|v| format!("{v}")).collect())
            }
        }
    };
}
legacy_run!(EhciRun, "EHCI", ehci, EhciFault, EhciDriver, EhciChecker);
legacy_run!(OhciRun, "OHCI", ohci, OhciFault, OhciDriver, OhciChecker);
legacy_run!(UhciRun, "UHCI", uhci, UhciFault, UhciDriver, UhciChecker);

async fn legacy_main<R: LegacyRun>(h: &mut Host) -> Result<(), String> {
    let cfg = CFG.with(|c| *c.borrow());
    let fault = FAULT_NAME.with(|f| f.borrow().clone());
    let en = h.enumerate().await?;
    let (bar, size) = en.bars[0];
    h.check(size >= 0x1000, &format!("BAR 0 is {size:#x} bytes"));
    let name = h.name.clone();
    h.print(&format!("USBHC: {} driver on BAR 0 {bar:#x} ({size:#x} bytes), fault {fault:?}, seed {}, port {}", R::NAME, cfg.seed, cfg.port));
    let (res, ids, viol) = R::run(PcieIf { h, bar }, &fault, cfg.seed, cfg.port).await;
    for v in &viol {
        h.print(&format!("USBHC VIOLATION [{name}] {v}"));
    }
    h.print(&format!("USBHC RULES [{name}] {}", ids.join(" ")));
    match res {
        Ok(k) if ids.is_empty() => h.print(&format!(
            "USBHC E2E PASS [{name}] control={} bulk_out={} bulk_in={} interrupt={} stalls={} recoveries={}",
            k.control, k.bulk_out, k.bulk_in, k.interrupt, k.stalls, k.recoveries
        )),
        Ok(_) => h.print(&format!("USBHC E2E FAIL [{name}]: rule violation(s) {}", ids.join(" "))),
        Err(e) => h.print(&format!("USBHC E2E FAIL [{name}]: {e}")),
    }
    Ok(())
}
