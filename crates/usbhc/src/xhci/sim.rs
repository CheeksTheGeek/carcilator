// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The model and a driver in one process: [`Sim`] is a [`HostIf`] whose BAR is the [`Xhc`] register file, whose memory is a [`Mem`]
//! the controller reaches by DMA, and whose `wait` polls the controller's engine once per clock.

use super::backend::{Plug, RootHub};
use super::model::{ModelFault, Xhc};
use super::regs::XhciCfg;
use crate::mem::{Dma, HostIf, Mem};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// DMA port onto a shared [`Mem`].
pub struct RcDma(pub Rc<RefCell<Mem>>);

impl Dma for RcDma {
    async fn read(&mut self, addr: u64, buf: &mut [u8]) {
        self.0.borrow().read(addr, buf);
    }
    async fn write(&mut self, addr: u64, data: &[u8]) {
        self.0.borrow_mut().write(addr, data);
    }
}

pub struct Sim {
    pub x: Rc<RefCell<Xhc>>,
    pub mem: Rc<RefCell<Mem>>,
    pub hub: Rc<RefCell<RootHub>>,
    fut: Pin<Box<dyn Future<Output = ()>>>,
    pub clocks: u64,
}

/// A [`RootHub`] shared with the engine so a test can plug and unplug devices while it runs.
pub struct SharedHub(pub Rc<RefCell<RootHub>>);

impl super::backend::UsbBackend for SharedHub {
    fn attached(&self, port: u8) -> Option<u8> {
        self.0.borrow().attached(port)
    }
    async fn reset(&mut self, port: u8, warm: bool) -> Option<u8> {
        // take the device out for the duration of the await: the engine is the only user
        let mut h = std::mem::replace(&mut *self.0.borrow_mut(), RootHub::new(0));
        let r = h.reset(port, warm).await;
        *self.0.borrow_mut() = h;
        r
    }
    async fn control(&mut self, port: u8, addr: u8, mps0: u16, setup: [u8; 8], out: &[u8]) -> Result<Vec<u8>, super::backend::UsbErr> {
        let mut h = std::mem::replace(&mut *self.0.borrow_mut(), RootHub::new(0));
        let r = h.control(port, addr, mps0, setup, out).await;
        *self.0.borrow_mut() = h;
        r
    }
    fn configure(&mut self, port: u8, eps: &[(u8, super::backend::Kind, u16, u8)]) {
        self.0.borrow_mut().configure(port, eps)
    }
    async fn out(&mut self, port: u8, addr: u8, ep: u8, kind: super::backend::Kind, data: &[u8]) -> Result<(), super::backend::UsbErr> {
        let mut h = std::mem::replace(&mut *self.0.borrow_mut(), RootHub::new(0));
        let r = h.out(port, addr, ep, kind, data).await;
        *self.0.borrow_mut() = h;
        r
    }
    async fn input(&mut self, port: u8, addr: u8, ep: u8, kind: super::backend::Kind, max: usize) -> Result<Vec<u8>, super::backend::UsbErr> {
        let mut h = std::mem::replace(&mut *self.0.borrow_mut(), RootHub::new(0));
        let r = h.input(port, addr, ep, kind, max).await;
        *self.0.borrow_mut() = h;
        r
    }
    fn clear_toggle(&mut self, port: u8, ep: u8) {
        self.0.borrow_mut().clear_toggle(port, ep)
    }
    fn set_stall(&mut self, ep: Option<u8>) {
        self.0.borrow_mut().set_stall(ep)
    }
    fn set_route(&mut self, port: u8, route: u32) {
        self.0.borrow_mut().set_route(port, route)
    }
}

impl Sim {
    pub fn new(cfg: XhciCfg, plugs: &[(u8, Plug)]) -> Sim {
        let x = Rc::new(RefCell::new(Xhc::new(cfg)));
        let mem = Rc::new(RefCell::new(Mem::new()));
        let hub = Rc::new(RefCell::new(RootHub::new(x.borrow().cfg.ports.len())));
        for &(p, w) in plugs {
            hub.borrow_mut().plug(p, w);
        }
        let (xc, mc, hc) = (x.clone(), mem.clone(), hub.clone());
        let fut = Box::pin(async move {
            let mut dma = RcDma(mc);
            let mut b = SharedHub(hc);
            Xhc::run(&xc, &mut dma, &mut b).await;
        });
        Sim { x, mem, hub, fut, clocks: 0 }
    }

    pub fn fault(&self, f: ModelFault) {
        self.x.borrow_mut().fault = f;
    }

    /// One controller clock.
    pub fn step(&mut self) {
        self.x.borrow_mut().clock();
        let w = Waker::noop();
        let mut cx = Context::from_waker(w);
        if let Poll::Ready(()) = self.fut.as_mut().poll(&mut cx) {
            panic!("the controller engine returned");
        }
        self.clocks += 1;
    }
}

impl HostIf for Sim {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        Ok(self.x.borrow_mut().mmio_read(off))
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.x.borrow_mut().mmio_write(off, v);
        Ok(())
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        self.mem.borrow().vec(addr, len)
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        self.mem.borrow_mut().write(addr, data);
    }
    async fn wait(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }
    async fn wait_irq(&mut self, n: u64) -> bool {
        for _ in 0..n {
            self.step();
            if self.x.borrow_mut().irq.pop_front().is_some() {
                return true;
            }
        }
        false
    }
}
