// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Shared infrastructure of the UHCI / OHCI / EHCI models: a register-file trait, a generic in-process harness
//! ([`LegacySim`]: model + memory + USB 2.0 root hub, clocked by `wait`), and sized register access for the drivers.

use crate::mem::{Dma, HostIf, Mem};
use crate::xhci::backend::{Plug, RootHub, UsbBackend};
use crate::xhci::sim::{RcDma, SharedHub};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

/// A controller register file: sized accesses at byte offsets, and one clock.
pub trait LegacyHc {
    fn read(&mut self, off: u64, size: usize) -> u32;
    fn write(&mut self, off: u64, size: usize, v: u32);
    fn clock(&mut self);
}

/// The model, its host memory, its root hub and its engine future.
pub struct LegacySim<M: LegacyHc + 'static> {
    pub x: Rc<RefCell<M>>,
    pub mem: Rc<RefCell<Mem>>,
    pub hub: Rc<RefCell<RootHub>>,
    fut: Pin<Box<dyn Future<Output = ()>>>,
    pub clocks: u64,
}

impl<M: LegacyHc + 'static> LegacySim<M> {
    /// `run` builds the engine future from the shared model, a DMA port and the root hub.
    pub fn new(model: M, ports: usize, plugs: &[(u8, Plug)], run: impl FnOnce(Rc<RefCell<M>>, RcDma, SharedHub) -> Pin<Box<dyn Future<Output = ()>>>) -> LegacySim<M> {
        let x = Rc::new(RefCell::new(model));
        let mem = Rc::new(RefCell::new(Mem::new()));
        let hub = Rc::new(RefCell::new(RootHub::new(ports)));
        for &(p, w) in plugs {
            hub.borrow_mut().plug(p, w);
        }
        let fut = run(x.clone(), RcDma(mem.clone()), SharedHub(hub.clone(), None));
        LegacySim { x, mem, hub, fut, clocks: 0 }
    }

    pub fn step(&mut self) {
        self.x.borrow_mut().clock();
        let mut cx = Context::from_waker(Waker::noop());
        if let Poll::Ready(()) = self.fut.as_mut().poll(&mut cx) {
            panic!("the controller engine returned");
        }
        self.clocks += 1;
    }
}

impl<M: LegacyHc + 'static> HostIf for LegacySim<M> {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        Ok(self.x.borrow_mut().read(off, 4))
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.x.borrow_mut().write(off, 4, v);
        Ok(())
    }
    async fn r16(&mut self, off: u64) -> Result<u16, String> {
        Ok(self.x.borrow_mut().read(off, 2) as u16)
    }
    async fn w16(&mut self, off: u64, v: u16) -> Result<(), String> {
        self.x.borrow_mut().write(off, 2, u32::from(v));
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
}

/// What a legacy driver session did (the Carcilator runs print it; every counter of a run must be positive where the run exercises it).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub control: u64,
    pub bulk_out: u64,
    pub bulk_in: u64,
    pub interrupt: u64,
    pub stalls: u64,
    pub recoveries: u64,
}

/// splitmix-style generator of the seeded sessions (defined here).
pub fn rnd(s: &mut u64) -> u64 {
    *s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The fault named `s` among `all` (its variant name; the empty string and `None` are no fault: `default`).
pub fn parse_fault<T: Copy + std::fmt::Debug>(all: &[T], default: T, s: &str) -> Option<T> {
    if s.is_empty() || s == "None" {
        return Some(default);
    }
    all.iter().copied().find(|f| format!("{f:?}") == s)
}

static SLOW: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// A factor on the number of polls the legacy drivers wait for a slow controller (a pin-level controller core takes thousands of clocks for a port reset).
pub fn slow() -> u32 {
    SLOW.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn set_slow(n: u32) {
    SLOW.store(n.max(1), std::sync::atomic::Ordering::Relaxed);
}

/// Bit helpers.
pub fn bit(v: u32, n: u32) -> bool {
    v >> n & 1 != 0
}

pub fn field(v: u32, lo: u32, w: u32) -> u32 {
    (v >> lo) & ((1u32 << w) - 1)
}

/// Read `len` bytes of host memory through a DMA port (a model's view).
pub async fn dma_read<D: Dma>(d: &mut D, addr: u64, len: usize) -> Vec<u8> {
    let mut b = vec![0u8; len];
    d.read(addr, &mut b).await;
    b
}

pub async fn dma_r32<D: Dma>(d: &mut D, addr: u64) -> u32 {
    let b = dma_read(d, addr, 4).await;
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Execute a control transfer on a device behind `port` (a legacy controller's TD chain collapses to one USB transfer).
pub async fn control<U: UsbBackend>(usb: &mut U, port: u8, addr: u8, mps0: u16, setup: [u8; 8], out: &[u8]) -> Result<Vec<u8>, crate::xhci::backend::UsbErr> {
    usb.control(port, addr, mps0, setup, out).await
}

/// What a legacy checker sees: sized register accesses and the driver's memory accesses.
pub trait Observer {
    fn rd(&mut self, off: u64, size: usize, v: u32);
    fn wr(&mut self, off: u64, size: usize, v: u32);
    fn mem_wr(&mut self, addr: u64, data: &[u8]);
    fn mem_rd(&mut self, addr: u64, data: &[u8]);
    fn set_time(&mut self, _t: u64) {}
}

/// A [`HostIf`] that reports everything the driver does and sees to an [`Observer`].
pub struct Observed<H: HostIf, O: Observer> {
    pub h: H,
    pub o: Rc<RefCell<O>>,
    now: u64,
}

impl<H: HostIf, O: Observer> Observed<H, O> {
    pub fn new(h: H, o: Rc<RefCell<O>>) -> Self {
        Observed { h, o, now: 0 }
    }
}

impl<H: HostIf, O: Observer> HostIf for Observed<H, O> {
    async fn r32(&mut self, off: u64) -> Result<u32, String> {
        let v = self.h.r32(off).await?;
        self.o.borrow_mut().rd(off, 4, v);
        Ok(v)
    }
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String> {
        self.o.borrow_mut().set_time(self.now * 4000);
        self.o.borrow_mut().wr(off, 4, v);
        self.h.w32(off, v).await
    }
    async fn r16(&mut self, off: u64) -> Result<u16, String> {
        let v = self.h.r16(off).await?;
        self.o.borrow_mut().rd(off, 2, u32::from(v));
        Ok(v)
    }
    async fn w16(&mut self, off: u64, v: u16) -> Result<(), String> {
        self.o.borrow_mut().set_time(self.now * 4000);
        self.o.borrow_mut().wr(off, 2, u32::from(v));
        self.h.w16(off, v).await
    }
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8> {
        let d = self.h.mread(addr, len);
        self.o.borrow_mut().mem_rd(addr, &d);
        d
    }
    fn mwrite(&mut self, addr: u64, data: &[u8]) {
        self.o.borrow_mut().mem_wr(addr, data);
        self.h.mwrite(addr, data)
    }
    async fn wait(&mut self, n: u64) {
        self.now += n;
        self.h.wait(n).await
    }
}
