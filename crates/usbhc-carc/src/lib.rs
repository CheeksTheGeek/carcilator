// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The usbhc models as Carcilator foreign modules.
//!
//! * [`XhciUser`] (`carc_foreign = "usbhc_carc::XhciUser"`, `carc_clock = "clk"`): the behavioural xHCI controller of `usbhc::xhci::model`
//!   behind two simple buses (`tools/usbhc/gen_tb.py` wires them to the xdma AXI Bridge shell through `rtl/usbhc_ref/axi_adapt.sv`):
//!   a register bus (`rb_*`, the BAR) and a 16-byte DMA bus (`dm_*`, the controller's bus-master reads and writes of host memory),
//!   plus the interrupt request `irq` / `irq_ack` (MSI vector 0). Root ports 1 and 2 are USB 2.0 (`PLUG1`, `PLUG2`: 0 none, 1 full
//!   speed, 2 high speed), ports 3 and 4 USB 3.x (`PLUG3`, `PLUG4`: 3 SuperSpeed) with the device models of `usbhc::xhci::backend`.
//!   `CLK_PER_UFRAME` is how many clocks one microframe lasts. Plusarg `+USBHC_MFAULT=<name>` injects a controller defect
//!   (`usbhc::xhci::model::ModelFault`).
//! * [`Shell`] (`carc_foreign = "usbhc_carc::Shell"`): the xdma shell with the xHCI driver registered as host program `usbhc_xhci`.
//!   Plusargs: `+USBHC_FAULT=<name>` (a `DrvFault`), `+USBHC_SEED=n`, `+USBHC_PORT=n` (root port to enumerate, default the first
//!   plugged one given by `+USBHC_PORT`, default 1), `+USBHC_IRQ` (wait for the MSI instead of polling), `+USBHC_NOSTALL`.
//!
//! Output lines (per instance name `<i>`): `USBHC VIOLATION [<i>] <rule id> <Name> t=<ps> ps: <message>`, `USBHC RULES [<i>] <sorted ids>`
//! and `USBHC E2E PASS [<i>] <counters>` or `USBHC E2E FAIL [<i>]: <reason>`.

use carcilator_rt::foreign::{Foreign, Init, Io};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use usbhc::mem::{Dma, yield_now};
use usbhc::xhci::backend::{Plug, RootHub};
use usbhc::xhci::model::{ModelFault, Xhc};
use usbhc::xhci::regs::XhciCfg;
use xdma_carc::XdmaCore;

pub mod fsline;
pub mod legacy;
pub mod pins;
pub mod programs;

pub use legacy::{EhciUser, OhciUser, UhciUser};
pub use fsline::FsLine;
pub use pins::{PipeLink, UtmiLink};

pub struct DmaShared {
    pub req: Option<DmaReq>,
    pub resp: Option<[u8; 16]>,
}

#[derive(Clone, Copy)]
pub struct DmaReq {
    pub we: bool,
    pub addr: u64,
    pub data: [u8; 16],
    pub be: u16,
}

pub struct CarcDma(pub Rc<RefCell<DmaShared>>);

impl CarcDma {
    async fn beat(&self, req: DmaReq) -> [u8; 16] {
        {
            let mut s = self.0.borrow_mut();
            s.req = Some(req);
            s.resp = None;
        }
        loop {
            yield_now().await;
            if let Some(r) = self.0.borrow_mut().resp.take() {
                return r;
            }
        }
    }
}

impl Dma for CarcDma {
    async fn read(&mut self, addr: u64, buf: &mut [u8]) {
        let mut off = 0usize;
        while off < buf.len() {
            let a = addr + off as u64;
            let base = a & !15;
            let lo = (a - base) as usize;
            let n = (16 - lo).min(buf.len() - off);
            let d = self.beat(DmaReq { we: false, addr: base, data: [0; 16], be: 0xffff }).await;
            buf[off..off + n].copy_from_slice(&d[lo..lo + n]);
            off += n;
        }
    }
    async fn write(&mut self, addr: u64, data: &[u8]) {
        let mut off = 0usize;
        while off < data.len() {
            let a = addr + off as u64;
            let base = a & !15;
            let lo = (a - base) as usize;
            let n = (16 - lo).min(data.len() - off);
            let mut d = [0u8; 16];
            d[lo..lo + n].copy_from_slice(&data[off..off + n]);
            let be = (((1u32 << n) - 1) << lo) as u16;
            self.beat(DmaReq { we: true, addr: base, data: d, be }).await;
            off += n;
        }
    }
}

pub struct UserPorts {
    pub rstn: usize,
    pub rb_req: usize,
    pub rb_we: usize,
    pub rb_addr: usize,
    pub rb_wdata: usize,
    pub rb_be: usize,
    pub rb_ack: usize,
    pub rb_rdata: usize,
    pub dm_req: usize,
    pub dm_we: usize,
    pub dm_addr: usize,
    pub dm_wdata: usize,
    pub dm_be: usize,
    pub dm_ack: usize,
    pub dm_rdata: usize,
    pub irq: usize,
    pub irq_ack: usize,
}

impl UserPorts {
    /// Look the ports of the user design up by name.
    pub fn new(init: &Init<'_>) -> UserPorts {
        let i = |n: &str| init.input_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no input port `{n}`", init.instance));
        let o = |n: &str| init.output_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no output port `{n}`", init.instance));
        UserPorts {
            rstn: i("rstn"),
            rb_req: i("rb_req"),
            rb_we: i("rb_we"),
            rb_addr: i("rb_addr"),
            rb_wdata: i("rb_wdata"),
            rb_be: i("rb_be"),
            rb_ack: o("rb_ack"),
            rb_rdata: o("rb_rdata"),
            dm_req: o("dm_req"),
            dm_we: o("dm_we"),
            dm_addr: o("dm_addr"),
            dm_wdata: o("dm_wdata"),
            dm_be: o("dm_be"),
            dm_ack: i("dm_ack"),
            dm_rdata: i("dm_rdata"),
            irq: o("irq"),
            irq_ack: i("irq_ack"),
        }
    }

    /// Drive the DMA request bus (`None`: idle).
    pub fn set_dm(&self, io: &mut Io<'_>, r: Option<DmaReq>) {
        match r {
            None => {
                io.set_output(self.dm_req, 0);
                io.set_output(self.dm_we, 0);
                io.set_output(self.dm_addr, 0);
                io.set_output_planes(self.dm_wdata, &[0, 0], &[0, 0]);
                io.set_output(self.dm_be, 0);
            }
            Some(r) => {
                io.set_output(self.dm_req, 1);
                io.set_output(self.dm_we, u64::from(r.we));
                io.set_output(self.dm_addr, r.addr);
                let lo = u64::from_le_bytes(r.data[0..8].try_into().unwrap());
                let hi = u64::from_le_bytes(r.data[8..16].try_into().unwrap());
                io.set_output_planes(self.dm_wdata, &[lo, hi], &[0, 0]);
                io.set_output(self.dm_be, u64::from(r.be));
            }
        }
    }
}

/// The behavioural xHCI controller as a clocked foreign module.
pub struct XhciUser {
    p: UserPorts,
    xhc: Rc<RefCell<Xhc>>,
    dma: Rc<RefCell<DmaShared>>,
    fut: Pin<Box<dyn Future<Output = ()>>>,
    ack_last: bool,
    dm_active: bool,
    dm_gap: u32,
    irq_active: bool,
    irq_gap: u32,
}

// SAFETY: a simulation instance is created and evaluated by one thread at a time (the generated model owns it; evaluation is
// sequential); the `Rc`s are shared only between this struct and the engine future it owns, never with another thread.
unsafe impl Send for XhciUser {}

pub fn limbs(b: &carcilator_rt::native::bitvec::BitVec) -> [u64; 2] {
    let v = b.val_plane();
    let u = b.unk_plane();
    [v.first().copied().unwrap_or(0) & !u.first().copied().unwrap_or(0), v.get(1).copied().unwrap_or(0) & !u.get(1).copied().unwrap_or(0)]
}

impl Foreign for XhciUser {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        let i = |n: &str| init.input_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no input port `{n}`", init.instance));
        let o = |n: &str| init.output_index(n).unwrap_or_else(|| panic!("usbhc-carc: instance {} has no output port `{n}`", init.instance));
        let p = UserPorts {
            rstn: i("rstn"),
            rb_req: i("rb_req"),
            rb_we: i("rb_we"),
            rb_addr: i("rb_addr"),
            rb_wdata: i("rb_wdata"),
            rb_be: i("rb_be"),
            rb_ack: o("rb_ack"),
            rb_rdata: o("rb_rdata"),
            dm_req: o("dm_req"),
            dm_we: o("dm_we"),
            dm_addr: o("dm_addr"),
            dm_wdata: o("dm_wdata"),
            dm_be: o("dm_be"),
            dm_ack: i("dm_ack"),
            dm_rdata: i("dm_rdata"),
            irq: o("irq"),
            irq_ack: i("irq_ack"),
        };
        let mut xhc = Xhc::new(XhciCfg::default());
        if let Some(name) = init.plusarg("USBHC_MFAULT=") {
            xhc.fault = ModelFault::parse(name).unwrap_or_else(|| panic!("usbhc-carc: unknown +USBHC_MFAULT={name}"));
        }
        xhc.clk_per_uframe = init.param_int("CLK_PER_UFRAME").unwrap_or(250).max(1) as u32;
        let mut hub = RootHub::new(4);
        // PIN<n>: root port n is a pin-level link (1: UTMI full speed, 2: UTMI high speed); its mailbox is served by the UtmiLink foreign module
        let mut pins: Vec<Option<(usbhc::xhci::pinlink::Link, u8)>> = vec![None; 4];
        for port in 1..=4u8 {
            let pin = init.param_int(&format!("PIN{port}")).unwrap_or(0);
            if pin != 0 {
                pins[usize::from(port) - 1] = Some((usbhc::xhci::pinlink::link(port), match pin {
                    1 => 1,
                    2 => 3,
                    3 => 4,
                    _ => panic!("usbhc-carc: PIN{port}={pin}: 1 UTMI full speed, 2 UTMI high speed, 3 PIPE SuperSpeed"),
                }));
                continue;
            }
            let v = init.param_int(&format!("PLUG{port}")).unwrap_or(0);
            match (port, v) {
                (_, 0) => {}
                (1 | 2, 1) => hub.plug(port, Plug::Fs),
                (1 | 2, 2) => hub.plug(port, Plug::Hs),
                (1 | 2, 4) => hub.plug(port, Plug::Hub),
                (3 | 4, 3) => hub.plug(port, Plug::Ss),
                _ => panic!("usbhc-carc: PLUG{port}={v}: ports 1, 2 are USB 2.0 (1 full speed, 2 high speed, 4 a High-speed hub with a full-speed function), ports 3, 4 SuperSpeed (3)"),
            }
        }
        let xhc = Rc::new(RefCell::new(xhc));
        let dma = Rc::new(RefCell::new(DmaShared { req: None, resp: None }));
        let (x2, d2) = (xhc.clone(), dma.clone());
        let fut = Box::pin(async move {
            let mut dm = CarcDma(d2);
            let mut hub = usbhc::xhci::pinlink::PinHub { inner: hub, stall_ep: None, pins };
            Xhc::run(&x2, &mut dm, &mut hub).await;
        });
        XhciUser { p, xhc, dma, fut, ack_last: false, dm_active: false, dm_gap: 0, irq_active: false, irq_gap: 0 }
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
        self.xhc.borrow_mut().clock();
        // ---- register bus
        let mut ack = false;
        let mut rdata = 0u32;
        if self.ack_last {
            self.ack_last = false;
        } else if io.input_u64(p.rb_req) != 0 {
            let off = io.input_u64(p.rb_addr) & !3;
            let be = io.input_u64(p.rb_be) as u32 & 0xf;
            let mut x = self.xhc.borrow_mut();
            if io.input_u64(p.rb_we) != 0 {
                let mut v = io.input_u64(p.rb_wdata) as u32;
                if be != 0xf {
                    let old = x.mmio_read(off);
                    let mask = (0..4).fold(0u32, |m, b| if be >> b & 1 != 0 { m | 0xff << (8 * b) } else { m });
                    v = (old & !mask) | (v & mask);
                }
                x.mmio_write(off, v);
            } else {
                rdata = x.mmio_read(off);
            }
            ack = true;
            self.ack_last = true;
        }
        // ---- DMA bus: a response ends the request in flight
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
        // ---- the controller
        let w = Waker::noop();
        let mut cx = Context::from_waker(w);
        if let Poll::Ready(()) = self.fut.as_mut().poll(&mut cx) {
            panic!("usbhc-carc: the controller engine returned");
        }
        // ---- drive the DMA bus
        let req = self.dma.borrow().req;
        if self.dm_gap > 0 {
            self.dm_gap -= 1;
            self.set_dm(io, None);
        } else if let Some(r) = req {
            self.dm_active = true;
            self.set_dm(io, Some(r));
        } else {
            self.set_dm(io, None);
        }
        // ---- interrupts (MSI vector 0)
        let p = &self.p;
        if self.irq_active && io.input_u64(p.irq_ack) != 0 {
            self.irq_active = false;
            self.irq_gap = 3;
            self.xhc.borrow_mut().irq.pop_front();
        }
        if self.irq_gap > 0 {
            self.irq_gap -= 1;
        } else if !self.irq_active && !self.xhc.borrow().irq.is_empty() {
            self.irq_active = true;
        }
        io.set_output(p.irq, u64::from(self.irq_active));
        io.set_output(p.rb_ack, u64::from(ack));
        io.set_output(p.rb_rdata, u64::from(rdata));
    }
}

impl XhciUser {
    fn set_dm(&self, io: &mut Io<'_>, r: Option<DmaReq>) {
        let p = &self.p;
        match r {
            None => {
                io.set_output(p.dm_req, 0);
                io.set_output(p.dm_we, 0);
                io.set_output(p.dm_addr, 0);
                io.set_output_planes(p.dm_wdata, &[0, 0], &[0, 0]);
                io.set_output(p.dm_be, 0);
            }
            Some(r) => {
                io.set_output(p.dm_req, 1);
                io.set_output(p.dm_we, u64::from(r.we));
                io.set_output(p.dm_addr, r.addr);
                let lo = u64::from_le_bytes(r.data[0..8].try_into().unwrap());
                let hi = u64::from_le_bytes(r.data[8..16].try_into().unwrap());
                io.set_output_planes(p.dm_wdata, &[lo, hi], &[0, 0]);
                io.set_output(p.dm_be, u64::from(r.be));
            }
        }
    }

    fn drive_idle(&self, io: &mut Io<'_>) {
        self.set_dm(io, None);
        let p = &self.p;
        io.set_output(p.rb_ack, 0);
        io.set_output(p.rb_rdata, 0);
        io.set_output(p.irq, 0);
    }
}

/// The xdma shell with the xHCI host programs registered.
pub struct Shell(XdmaCore);

impl Foreign for Shell {
    const CLOCKED: bool = true;

    fn new(init: &Init<'_>) -> Self {
        programs::configure(init);
        programs::register_all();
        Shell(XdmaCore::new(init))
    }

    fn reset(&mut self, io: &mut Io<'_>) {
        self.0.reset(io)
    }

    fn eval(&mut self, io: &mut Io<'_>) {
        self.0.eval(io)
    }
}
