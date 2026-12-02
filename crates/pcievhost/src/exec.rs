// SPDX-License-Identifier: GPL-3.0-or-later
//! The clock-stepped executor: VProc without threads.
//!
//! In C each node's user program runs on a VProc thread. Every `VWrite`/`VRead` is an exchange with the wrapper; a *delta*
//! exchange happens at the current time and returns at once, a *tick* exchange happens at the current time and then blocks
//! until the next clock edge. Here the user program (and the protocol engine it calls) is one `async` future per node, and a
//! tick is an `.await` on [`Tick`]: [`Runner::clock`] polls the future once per edge, so it runs exactly up to its next tick.
//!
//! What VProc does at an edge, in order, and what [`Runner::clock`] does:
//! 1. sample the pins (`Bus::begin_clock`);
//! 2. if the interrupt input changed, call the registered interrupt handler with the new value (`VIrq`);
//! 3. resume the program until its next tick exchange (every delta exchange in between happens at this edge);
//! 4. the wrapper's non-blocking updates (clock count, `notResetLast`), then the pins out (`Bus::end_clock`).

use crate::bus::{Bus, Params, PinsIn, PinsOut};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

/// What the program and the runner share: the wrapper's registers and the interrupt handler.
pub struct Shared {
    pub bus: Bus,
    irq: Option<Box<dyn FnMut(u32)>>,
    /// `Port::stop` ran: later accesses are ignored.
    stopped: bool,
}

impl Shared {
    fn access(&mut self, addr: u32, data: u32, we: bool) -> u32 {
        if self.stopped { 0 } else { self.bus.access(addr, data, we) }
    }
}

/// The program's handle on its wrapper: `VWrite`, `VRead`, `VRegIrq`. Cheap to clone (the engine and the user program
/// each hold one).
#[derive(Clone)]
pub struct Port {
    shared: Rc<RefCell<Shared>>,
}

impl Port {
    /// `VWrite(addr, data, delta, node)`: a delta write returns at once; a tick write returns after the next edge. Either way
    /// the value returned is `DataIn` of this access (sampled now).
    pub async fn vwrite(&self, addr: u32, data: u32, delta: bool) -> u32 {
        let r = self.shared.borrow_mut().access(addr, data, true);
        if !delta {
            Tick::default().await;
        }
        r
    }

    /// `VRead(addr, &data, delta, node)`.
    pub async fn vread(&self, addr: u32, delta: bool) -> u32 {
        let r = self.shared.borrow_mut().access(addr, 0, false);
        if !delta {
            Tick::default().await;
        }
        r
    }

    /// A delta access needs no `.await`: the engine's register reads and writes that never tick can call this directly.
    pub fn access_now(&self, addr: u32, data: u32, we: bool) -> u32 {
        self.shared.borrow_mut().access(addr, data, we)
    }

    /// `VRegIrq(handler, node)`: `handler(value)` runs at each edge whose interrupt input differs from the previous edge's.
    pub fn register_irq(&self, handler: Box<dyn FnMut(u32)>) {
        self.shared.borrow_mut().irq = Some(handler);
    }

    /// The wrapper's parameters (node number, lanes, endpoint, ...).
    pub fn params(&self) -> Params {
        self.shared.borrow().bus.params
    }

    /// `VWrite(PVH_FATAL|PVH_STOP|PVH_FINISH, 0, 0, node)`: the simulation ends at this edge. In C the thread blocks in that
    /// exchange for good. Here (the model is built with `panic = "abort"`, so nothing may unwind) the control is recorded, the
    /// program's later register accesses are ignored and its printing is muted until it reaches its next `.await`, and
    /// [`Runner::clock`] then drops it. Synchronous, so error paths do not make their functions `async`; the port returns
    /// from the calling function right after (`self.port.stop(PVH_FATAL); return ...;`).
    pub fn stop(&self, addr: u32) {
        let mut s = self.shared.borrow_mut();
        if !s.stopped {
            s.bus.access(addr, 0, true);
            s.stopped = true;
        }
        PRINT_ENABLED.with(|p| p.set(false));
    }

    /// Has this node's program stopped the simulation?
    pub fn stopped(&self) -> bool {
        self.shared.borrow().stopped
    }
}

thread_local! {
    /// Printing of the node being polled (muted after its `Port::stop`): read by [`crate::vprint!`].
    pub static PRINT_ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// One clock edge of waiting: `Pending` once, `Ready` when polled again (at the next edge).
#[derive(Default)]
pub struct Tick {
    yielded: bool,
}

impl Future for Tick {
    type Output = ();
    fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
        if self.yielded {
            Poll::Ready(())
        } else {
            self.yielded = true;
            Poll::Pending
        }
    }
}

/// One node: its wrapper registers and its program.
pub struct Runner {
    shared: Rc<RefCell<Shared>>,
    program: Option<Pin<Box<dyn Future<Output = ()>>>>,
    irq_last: u32,
}

impl Runner {
    /// `make` builds the node's program (the `VUserMain<n>` equivalent) from its port.
    pub fn new<F, Fut>(params: Params, make: F) -> Self
    where
        F: FnOnce(Port) -> Fut,
        Fut: Future<Output = ()> + 'static,
    {
        let shared = Rc::new(RefCell::new(Shared { bus: Bus::new(params), irq: None, stopped: false }));
        let program = Box::pin(make(Port { shared: shared.clone() }));
        Runner { shared, program: Some(program), irq_last: 0 }
    }

    /// One `clk_main` rising edge.
    pub fn clock(&mut self, pins: PinsIn) -> PinsOut {
        self.shared.borrow_mut().bus.begin_clock(pins);
        let irq = self.shared.borrow().bus.interrupt();
        if irq != self.irq_last {
            self.irq_last = irq;
            // the handler may touch the port: take it out of the cell while it runs
            let h = self.shared.borrow_mut().irq.take();
            if let Some(mut h) = h {
                h(irq);
                let mut s = self.shared.borrow_mut();
                if s.irq.is_none() {
                    s.irq = Some(h);
                }
            }
        }
        if let Some(p) = self.program.as_mut() {
            let waker = noop_waker();
            let mut cx = Context::from_waker(&waker);
            PRINT_ENABLED.with(|e| e.set(true));
            let ready = p.as_mut().poll(&mut cx).is_ready();
            PRINT_ENABLED.with(|e| e.set(true));
            // a returned program, or one that stopped the simulation at this edge (`Port::stop`), is never polled again
            if ready || self.shared.borrow().stopped {
                self.program = None;
            }
        }
        self.shared.borrow_mut().bus.end_clock()
    }

    /// Turn the spec-mode physical layer on for this node (the engine then publishes its coding mode, see `specphy`).
    pub fn enable_spec(&mut self) {
        self.shared.borrow_mut().bus.spec_en = true;
    }

    /// The coding mode the engine last published (`specphy::PhyMode::to_reg`).
    pub fn spec_mode(&self) -> u32 {
        self.shared.borrow().bus.spec_mode
    }

    /// Switch the Completion Timeout observer of this node's engine on (`cto`).
    pub fn cto_enable(&mut self) {
        self.shared.borrow_mut().bus.cto_en = true;
    }

    /// The oldest outstanding Non-Posted Request the engine published: `(tag or cto::NONE, CLK_COUNT at its issue, symbol time in 1/32 ns, CLK_COUNT now)`.
    pub fn cto_state(&self) -> (u32, u32, u32, u32) {
        let b = &self.shared.borrow().bus;
        (b.cto_tag, b.cto_t0, b.cto_sym, b.clk_count())
    }

    /// Has the program returned?
    pub fn finished(&self) -> bool {
        self.program.is_none()
    }

    /// The node number (`NodeNum` parameter).
    pub fn node(&self) -> u32 {
        self.shared.borrow().bus.params.node
    }
}

fn noop_waker() -> Waker {
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    fn noop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    // SAFETY: every vtable function ignores the (null) data pointer.
    unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bus::addr;
    use std::cell::Cell;

    #[test]
    fn a_tick_exchange_ends_the_edge_and_returns_this_edges_input() {
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s2 = seen.clone();
        let mut r = Runner::new(Params { link_width: 1, ..Default::default() }, move |port| async move {
            port.vwrite(addr::LINK_STATE, 0, true).await; // out of electrical idle, same edge
            for k in 0..3u32 {
                let got = port.vwrite(0, 0x100 + k, false).await;
                s2.borrow_mut().push(got);
            }
        });
        let mut outs = Vec::new();
        for k in 0..4u16 {
            let mut pins = PinsIn { not_reset: true, ..Default::default() };
            pins.link_in[0] = 0x10 + k;
            outs.push(r.clock(pins).link_out[0]);
        }
        // the write of each edge is on the pins at that edge; the value returned is the input of that edge
        assert_eq!(outs[..3], [0x100, 0x101, 0x102]);
        assert_eq!(*seen.borrow(), vec![0x10, 0x11, 0x12]);
        assert!(r.finished());
    }

    #[test]
    fn the_interrupt_handler_runs_before_the_program_on_each_change() {
        let flag = Rc::new(Cell::new(0u32));
        let f2 = flag.clone();
        let log = Rc::new(RefCell::new(Vec::new()));
        let l2 = log.clone();
        let mut r = Runner::new(Params::default(), move |port| async move {
            let f3 = f2.clone();
            port.register_irq(Box::new(move |v| f3.set(f3.get() | v)));
            loop {
                l2.borrow_mut().push(f2.get());
                port.vread(addr::RESET_STATE, false).await;
            }
        });
        for nr in [false, false, true, true] {
            r.clock(PinsIn { not_reset: nr, ..Default::default() });
        }
        // edge 0: program registers the handler; edge 2: reset rises, handler (value 4) runs before the program resumes
        assert_eq!(*log.borrow(), vec![0, 0, 4, 4]);
    }

    #[test]
    fn a_fatal_stop_ends_the_program_at_its_edge() {
        let mut r = Runner::new(Params::default(), |port| async move {
            port.vwrite(addr::LINK_STATE, 0, false).await;
            port.stop(addr::PVH_FATAL);
            // (code after a stop runs to the next await with its accesses ignored)
            port.vwrite(addr::PVH_FINISH, 0, true).await;
            loop {
                port.vread(addr::RESET_STATE, false).await;
            }
        });
        assert_eq!(r.clock(PinsIn::default()).control, crate::bus::Control::Run);
        assert_eq!(r.clock(PinsIn::default()).control, crate::bus::Control::Fatal);
        assert!(r.finished());
        assert_eq!(r.clock(PinsIn::default()).control, crate::bus::Control::Run);
    }
}
