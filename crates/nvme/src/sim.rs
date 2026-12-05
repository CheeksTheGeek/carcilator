// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The model and a driver in one process: [`Sim`] is a [`HostIf`] whose BAR is the [`Ctrl`] register file, whose memory is a [`Mem`]
//! the controller reaches by DMA, and whose `wait` polls the controller's engine once per clock.

use crate::mem::{Dma, HostIf, Mem};
use crate::model::{Ctrl, ModelFault, NvmeCfg};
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
    pub c: Rc<RefCell<Ctrl>>,
    pub mem: Rc<RefCell<Mem>>,
    fut: Pin<Box<dyn Future<Output = ()>>>,
    pub clocks: u64,
    pending: Vec<u16>,
    log: Vec<u16>,
}

impl Sim {
    pub fn new(cfg: NvmeCfg) -> Sim {
        let c = Rc::new(RefCell::new(Ctrl::new(cfg)));
        let mem = Rc::new(RefCell::new(Mem::new()));
        let (c2, m2) = (c.clone(), mem.clone());
        let fut = Box::pin(async move {
            let mut d = RcDma(m2);
            Ctrl::run(&c2, &mut d).await;
        });
        Sim { c, mem, fut, clocks: 0, pending: Vec::new(), log: Vec::new() }
    }

    pub fn fault(&self, f: ModelFault) {
        self.c.borrow_mut().fault = f;
    }

    fn step(&mut self) {
        self.c.borrow_mut().clock();
        let mut cx = Context::from_waker(Waker::noop());
        if let Poll::Ready(()) = self.fut.as_mut().poll(&mut cx) {
            panic!("nvme sim: the controller engine returned");
        }
        let mut c = self.c.borrow_mut();
        while let Some(v) = c.irq.pop_front() {
            self.pending.push(v);
            self.log.push(v);
        }
        self.clocks += 1;
    }
}

impl HostIf for Sim {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        let v = self.c.borrow_mut().mmio_read(off);
        self.step();
        Ok(v)
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.c.borrow_mut().mmio_write(off, v);
        self.step();
        Ok(())
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        let mut v = vec![0u8; len];
        if self.c.borrow_mut().host_cmb_read(addr, &mut v) {
            return v;
        }
        self.mem.borrow().vec(addr, len)
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        if self.c.borrow_mut().host_cmb_write(addr, data) {
            return;
        }
        self.mem.borrow_mut().write(addr, data)
    }
    async fn wait(&mut self, n: u64) {
        for _ in 0..n {
            self.step();
        }
    }
    async fn wait_irq(&mut self, n: u64) -> bool {
        for _ in 0..n {
            if !self.pending.is_empty() {
                self.pending.clear();
                return true;
            }
            self.step();
        }
        let got = !self.pending.is_empty();
        self.pending.clear();
        got
    }
    fn take_irqs(&mut self) -> Vec<u16> {
        std::mem::take(&mut self.log)
    }
}
