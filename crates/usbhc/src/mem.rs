// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Host memory, the DMA port of a controller and the register / memory view a driver has of one, plus a tiny executor.
//!
//! The same async code runs in two settings: with [`Mem`] behind [`MemDma`] every await completes at once (unit tests, protocol runs
//! in plain Rust); inside a Carcilator foreign module the DMA futures stay pending while the request travels over the bus pins.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

const PAGE: u64 = 4096;

/// Sparse little-endian byte memory (unwritten bytes read as zero).
#[derive(Default, Clone)]
pub struct Mem {
    pages: BTreeMap<u64, Box<[u8; PAGE as usize]>>,
}

impl Mem {
    pub fn new() -> Mem {
        Mem::default()
    }
    pub fn read(&self, addr: u64, buf: &mut [u8]) {
        for (i, b) in buf.iter_mut().enumerate() {
            let a = addr.wrapping_add(i as u64);
            *b = self.pages.get(&(a / PAGE)).map_or(0, |p| p[(a % PAGE) as usize]);
        }
    }
    pub fn write(&mut self, addr: u64, data: &[u8]) {
        for (i, &b) in data.iter().enumerate() {
            let a = addr.wrapping_add(i as u64);
            self.pages.entry(a / PAGE).or_insert_with(|| Box::new([0; PAGE as usize]))[(a % PAGE) as usize] = b;
        }
    }
    pub fn vec(&self, addr: u64, len: usize) -> Vec<u8> {
        let mut v = vec![0; len];
        self.read(addr, &mut v);
        v
    }
    pub fn r32(&self, addr: u64) -> u32 {
        let mut b = [0; 4];
        self.read(addr, &mut b);
        u32::from_le_bytes(b)
    }
    pub fn r64(&self, addr: u64) -> u64 {
        let mut b = [0; 8];
        self.read(addr, &mut b);
        u64::from_le_bytes(b)
    }
    pub fn w32(&mut self, addr: u64, v: u32) {
        self.write(addr, &v.to_le_bytes());
    }
    pub fn w64(&mut self, addr: u64, v: u64) {
        self.write(addr, &v.to_le_bytes());
    }
}

/// The bus-master port of a controller: reads and writes of host memory.
#[allow(async_fn_in_trait)]
pub trait Dma {
    async fn read(&mut self, addr: u64, buf: &mut [u8]);
    async fn write(&mut self, addr: u64, data: &[u8]);
}

/// A DMA port straight onto a [`Mem`] (every await is ready at once).
pub struct MemDma<'a>(pub &'a mut Mem);

impl Dma for MemDma<'_> {
    async fn read(&mut self, addr: u64, buf: &mut [u8]) {
        self.0.read(addr, buf);
    }
    async fn write(&mut self, addr: u64, data: &[u8]) {
        self.0.write(addr, data);
    }
}

/// What a driver sees of a controller: the register BAR (32-bit accesses), host memory and the passage of time.
#[allow(async_fn_in_trait)]
pub trait HostIf {
    /// 32-bit read of the BAR at byte offset `off`.
    async fn r32(&mut self, off: u64) -> Result<u32, String>;
    async fn w32(&mut self, off: u64, v: u32) -> Result<(), String>;
    /// Host memory (the driver's own view; the controller reads and writes the same bytes by DMA).
    fn mread(&mut self, addr: u64, len: usize) -> Vec<u8>;
    fn mwrite(&mut self, addr: u64, data: &[u8]);
    /// Let `n` controller clocks pass (the controller works while the driver waits).
    async fn wait(&mut self, n: u64);
    /// 16-bit register accesses (UHCI I/O registers are word registers).
    async fn r16(&mut self, off: u64) -> Result<u16, String> {
        let v = self.r32(off & !3).await?;
        Ok((v >> (8 * (off & 2))) as u16)
    }
    async fn w16(&mut self, _off: u64, _v: u16) -> Result<(), String> {
        Err("16-bit register writes are not supported by this host interface".into())
    }
    /// A test hook of the model's BAR (offset `0xf00 + 4 * code`, defined here): code 0 = the endpoint number the device stalls.
    async fn hook(&mut self, code: u64, v: u32) -> Result<(), String> {
        self.w32(0xf00 + 4 * code, v).await
    }
    /// Wait until the controller raises an interrupt (MSI) or `n` clocks pass; true when one arrived.
    async fn wait_irq(&mut self, n: u64) -> bool {
        self.wait(n).await;
        false
    }
}

fn noop_waker() -> Waker {
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VT)
    }
    fn noop(_: *const ()) {}
    static VT: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    // SAFETY: the vtable functions ignore the (null) data pointer.
    unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VT)) }
}

/// Poll `f` until ready; `between` runs after each pending poll (a test steps a controller there). Panics after `limit` polls.
pub fn block_on_with<T>(mut f: Pin<Box<dyn Future<Output = T> + '_>>, mut between: impl FnMut(), limit: u64) -> T {
    let w = noop_waker();
    let mut cx = Context::from_waker(&w);
    for _ in 0..limit {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        between();
    }
    panic!("block_on_with: future still pending after {limit} polls");
}

/// Poll `f` to completion with no outside stepping (every await must be ready on its own).
pub fn block_on<T>(f: impl Future<Output = T>) -> T {
    block_on_with(Box::pin(f), || {}, 1_000_000)
}

/// A future that is pending once (the executor polls again at its next step).
pub async fn yield_now() {
    struct Y(bool);
    impl Future for Y {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<()> {
            if self.0 {
                Poll::Ready(())
            } else {
                self.0 = true;
                Poll::Pending
            }
        }
    }
    Y(false).await
}
