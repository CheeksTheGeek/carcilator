// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The EHCI, OHCI and UHCI controller models as Carcilator foreign modules (`EhciUser`, `OhciUser`, `UhciUser`) behind the same two simple
//! buses as the xHCI model (a register bus and a 16-byte DMA bus, wired to the xdma AXI Bridge shell by `tools/usbhc/gen_tb.py`), and the
//! three legacy drivers as PCIe host programs (`usbhc_ehci`, `usbhc_ohci`, `usbhc_uhci`).
//!
//! The register bus carries 32-bit lanes with byte enables: a write with all four enables is a 32-bit register write, with two enables
//! (the low or the high half) a 16-bit register write (the UHCI I/O registers, placed in a memory BAR here: defined here). The legacy drivers poll
//! (no MSI is raised). Parameters `PLUG1`, `PLUG2`: 0 none, 1 full speed, 2 high speed (EHCI: high speed only; OHCI, UHCI: full speed only).
//! Plusargs: `+USBHC_MFAULT=<name>` (controller defect), `+USBHC_FAULT=<name>` (driver defect), `+USBHC_SEED=n`, `+USBHC_PORT=n`.

use super::{CarcDma, DmaShared, UserPorts, limbs};
use carcilator_rt::foreign::{Foreign, Init, Io};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use usbhc::legacy::LegacyHc;
use usbhc::xhci::backend::{Plug, RootHub};

/// What a legacy controller model needs to be a foreign module.
pub trait LegacyCtl: LegacyHc + 'static {
    const NAME: &'static str;
    /// Largest `PLUG` value that is legal for this controller (1 = full speed only, 2 = high speed too).
    const PLUG: u64;
    fn make(init: &Init<'_>) -> Self;
    fn engine(x: Rc<RefCell<Self>>, dma: CarcDma, hub: RootHub) -> Pin<Box<dyn Future<Output = ()>>>;
}

/// A legacy controller as a clocked foreign module.
pub struct LegacyUser<C: LegacyCtl> {
    p: UserPorts,
    x: Rc<RefCell<C>>,
    dma: Rc<RefCell<DmaShared>>,
    fut: Pin<Box<dyn Future<Output = ()>>>,
    ack_last: bool,
    dm_active: bool,
    dm_gap: u32,
}

// SAFETY: a simulation instance is created and evaluated by one thread at a time; the `Rc`s are shared only between this struct and the
// engine future it owns, never with another thread.
unsafe impl<C: LegacyCtl> Send for LegacyUser<C> {}

impl<C: LegacyCtl> Foreign for LegacyUser<C> {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let p = UserPorts::new(init);
        let x = Rc::new(RefCell::new(C::make(init)));
        let mut hub = RootHub::new(2);
        for port in 1..=2u8 {
            let v = init.param_int(&format!("PLUG{port}")).unwrap_or(0);
            match v {
                0 => {}
                1 => hub.plug(port, Plug::Fs),
                2 => hub.plug(port, Plug::Hs),
                _ => panic!("usbhc-carc: PLUG{port}={v}: 0 none, 1 full speed, 2 high speed"),
            }
            if v as u64 > C::PLUG {
                panic!("usbhc-carc: {}: PLUG{port}={v} is not a speed this controller drives", C::NAME);
            }
        }
        let dma = Rc::new(RefCell::new(DmaShared { req: None, resp: None }));
        let fut = C::engine(x.clone(), CarcDma(dma.clone()), hub);
        LegacyUser { p, x, dma, fut, ack_last: false, dm_active: false, dm_gap: 0 }
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.drive_idle(io);
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        let p = &self.p;
        if io.input_u64(p.rstn) == 0 || io.input_has_x(p.rstn) {
            self.drive_idle(io);
            return;
        }
        self.x.borrow_mut().clock();
        let mut ack = false;
        let mut rdata = 0u32;
        if self.ack_last {
            self.ack_last = false;
        } else if io.input_u64(p.rb_req) != 0 {
            let off = io.input_u64(p.rb_addr) & !3;
            let be = io.input_u64(p.rb_be) as u32 & 0xf;
            let w = io.input_u64(p.rb_wdata) as u32;
            let mut x = self.x.borrow_mut();
            if io.input_u64(p.rb_we) != 0 {
                match be {
                    0xf => x.write(off, 4, w),
                    0x3 => x.write(off, 2, w & 0xffff),
                    0xc => x.write(off + 2, 2, w >> 16),
                    _ => {
                        // other strobes: the 16-bit halves that have an enable
                        if be & 3 != 0 {
                            x.write(off, 2, w & 0xffff);
                        }
                        if be & 0xc != 0 {
                            x.write(off + 2, 2, w >> 16);
                        }
                    }
                }
            } else {
                rdata = x.read(off, 4);
            }
            ack = true;
            self.ack_last = true;
        }
        if self.dm_active && io.input_u64(p.dm_ack) != 0 {
            let d = limbs(io.input(p.dm_rdata));
            let mut b = [0u8; 16];
            b[0..8].copy_from_slice(&d[0].to_le_bytes());
            b[8..16].copy_from_slice(&d[1].to_le_bytes());
            let mut s = self.dma.borrow_mut();
            s.resp = Some(b);
            s.req = None;
            self.dm_active = false;
            self.dm_gap = 1;
        }
        let mut cx = Context::from_waker(Waker::noop());
        if let Poll::Ready(()) = self.fut.as_mut().poll(&mut cx) {
            panic!("usbhc-carc: the {} controller engine returned", C::NAME);
        }
        let req = self.dma.borrow().req;
        if self.dm_gap > 0 {
            self.dm_gap -= 1;
            self.p.set_dm(io, None);
        } else if let Some(r) = req {
            self.dm_active = true;
            self.p.set_dm(io, Some(r));
        } else {
            self.p.set_dm(io, None);
        }
        io.set_output(self.p.irq, 0);
        io.set_output(self.p.rb_ack, u64::from(ack));
        io.set_output(self.p.rb_rdata, u64::from(rdata));
    }
}

impl<C: LegacyCtl> LegacyUser<C> {
    fn drive_idle(&self, io: &mut Io<'_>) {
        self.p.set_dm(io, None);
        io.set_output(self.p.rb_ack, 0);
        io.set_output(self.p.rb_rdata, 0);
        io.set_output(self.p.irq, 0);
    }
}

fn fault_arg(init: &Init<'_>) -> String {
    init.plusarg("USBHC_MFAULT=").unwrap_or("").to_string()
}

impl LegacyCtl for usbhc::ehci::Ehci {
    const NAME: &'static str = "EHCI";
    const PLUG: u64 = 2;
    fn make(init: &Init<'_>) -> Self {
        let mut m = usbhc::ehci::Ehci::new();
        let n = fault_arg(init);
        m.fault = usbhc::ehci::EhciModelFault::parse(&n).unwrap_or_else(|| panic!("usbhc-carc: unknown +USBHC_MFAULT={n}"));
        m.clk_per_uframe = init.param_int("CLK_PER_UFRAME").unwrap_or(50).max(1) as u64;
        m
    }
    fn engine(x: Rc<RefCell<Self>>, mut dma: CarcDma, mut hub: RootHub) -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async move { usbhc::ehci::Ehci::run(&x, &mut dma, &mut hub).await })
    }
}

impl LegacyCtl for usbhc::ohci::Ohci {
    const NAME: &'static str = "OHCI";
    const PLUG: u64 = 1;
    fn make(init: &Init<'_>) -> Self {
        let mut m = usbhc::ohci::Ohci::new();
        let n = fault_arg(init);
        m.fault = usbhc::ohci::OhciModelFault::parse(&n).unwrap_or_else(|| panic!("usbhc-carc: unknown +USBHC_MFAULT={n}"));
        m
    }
    fn engine(x: Rc<RefCell<Self>>, mut dma: CarcDma, mut hub: RootHub) -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async move { usbhc::ohci::Ohci::run(&x, &mut dma, &mut hub).await })
    }
}

impl LegacyCtl for usbhc::uhci::Uhci {
    const NAME: &'static str = "UHCI";
    const PLUG: u64 = 1;
    fn make(init: &Init<'_>) -> Self {
        let mut m = usbhc::uhci::Uhci::new();
        let n = fault_arg(init);
        m.fault = usbhc::uhci::UhciModelFault::parse(&n).unwrap_or_else(|| panic!("usbhc-carc: unknown +USBHC_MFAULT={n}"));
        m
    }
    fn engine(x: Rc<RefCell<Self>>, mut dma: CarcDma, mut hub: RootHub) -> Pin<Box<dyn Future<Output = ()>>> {
        Box::pin(async move { usbhc::uhci::Uhci::run(&x, &mut dma, &mut hub).await })
    }
}

/// The EHCI controller model as a foreign module (`carc_foreign = "usbhc_carc::EhciUser"`).
pub type EhciUser = LegacyUser<usbhc::ehci::Ehci>;
/// The OHCI controller model as a foreign module (`carc_foreign = "usbhc_carc::OhciUser"`).
pub type OhciUser = LegacyUser<usbhc::ohci::Ohci>;
/// The UHCI controller model as a foreign module (`carc_foreign = "usbhc_carc::UhciUser"`).
pub type UhciUser = LegacyUser<usbhc::uhci::Uhci>;
