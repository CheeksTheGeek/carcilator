// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Timing: `VlDelayScheduler` and the coroutine executor.
//!
//! Ports `VlDelayScheduler` (`include/verilated_timing.cpp` / `.h`, Verilator 5.053
//! rev 1838b6ed0). Verilator's emitted code uses C++20 coroutines; here each coroutine
//! CFunc becomes an `async fn` and the scheduler owns the boxed futures.
//!
//! Executor protocol (there is no real waker; the scheduler is single threaded):
//!
//! * [`DelayScheduler::delay`] returns a [`Delay`] future. Its first poll stores the
//!   absolute wake time in the scheduler's request cell and returns `Pending`.
//! * [`spawn`] polls a freshly created coroutine once, immediately (a coroutine called
//!   without `co_await` runs until its first suspension), then files it according to the
//!   request cell.
//! * [`DelayScheduler::resume`] extracts the entries due at the current time before
//!   polling any of them, because a polled coroutine may insert new entries.
//!
//! Coroutines capture raw `*mut Root` / `*mut Context` pointers and re-derive short
//! lived `&mut` references between awaits; the root object must not move once the first
//! coroutine has been spawned.

use crate::context::{Context, FileLine};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll, RawWaker, RawWakerVTable, Waker};

/// A suspended coroutine.
pub type Task = Pin<Box<dyn Future<Output = ()>>>;

/// What a coroutine asked for when it returned `Pending`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    /// Resume at the given absolute time (`m_queue` entry).
    At(u64),
    /// Resume in the next Inactive iteration (`m_zeroDelayed`).
    ZeroDelay,
    /// Never resume (`delay(0xFFFF_FFFF_FFFF_FFFF)` pends forever, `cleanupForevered`).
    Forever,
}

fn noop_raw_waker() -> RawWaker {
    fn clone(_: *const ()) -> RawWaker {
        noop_raw_waker()
    }
    fn noop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    RawWaker::new(std::ptr::null(), &VTABLE)
}

fn noop_waker() -> Waker {
    // SAFETY: the vtable functions ignore the data pointer.
    unsafe { Waker::from_raw(noop_raw_waker()) }
}

/// `VlDelayScheduler`.
#[derive(Default)]
pub struct DelayScheduler {
    /// `m_queue`: a multimap ordered by time then insertion order.
    queue: BTreeMap<(u64, u64), Task>,
    /// `m_zeroDelayed`.
    zero_delayed: Vec<Task>,
    /// Coroutines that wait forever (`delay(UINT64_MAX)`); dropped by `cleanup_forevered`.
    forevered: Vec<Task>,
    seq: u64,
    request: Option<Request>,
}

impl DelayScheduler {
    /// `VlDelayScheduler()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// `delay(delay, ...)`: the `co_await`-able for `#delay`. The wake time is computed
    /// from `ctx.time` now, as `VlDelayScheduler::delay` does at call time.
    #[inline]
    pub fn delay(&mut self, ctx: &Context, delay: u64) -> Delay {
        let req = if delay == 0 {
            Request::ZeroDelay
        } else if delay == u64::MAX {
            Request::Forever
        } else {
            Request::At(ctx.time.wrapping_add(delay))
        };
        Delay { sched: self, req, polled: false }
    }

    /// `empty()`: nothing is waiting for time to advance (nor for a zero delay).
    #[inline]
    pub fn empty(&self) -> bool {
        self.queue.is_empty() && self.zero_delayed.is_empty()
    }

    /// `awaitingCurrentTime()`.
    #[inline]
    pub fn awaiting_current_time(&self, ctx: &Context) -> bool {
        // `m_queue.begin()->first <= time`: the multimap is ordered, so the front is min.
        !ctx.got_finish
            && self.queue.keys().next().is_some_and(|&(t, _)| t <= ctx.time)
    }

    /// `awaitingZeroDelay()`.
    #[inline]
    pub fn awaiting_zero_delay(&self) -> bool {
        !self.zero_delayed.is_empty()
    }

    /// `nextTimeSlot()`.
    pub fn next_time_slot(&self, ctx: &mut Context) -> u64 {
        if let Some(&(t, _)) = self.queue.keys().next() {
            return t;
        }
        if !self.zero_delayed.is_empty() {
            return ctx.time;
        }
        ctx.fatal(
            FileLine::new("", 0),
            "There is no next time slot scheduled",
        );
        0
    }

    /// File a coroutine that just returned `Pending` according to its request.
    fn file(&mut self, task: Task) {
        // SAFETY: see `poll_task`.
        let req = unsafe {
            let r = std::ptr::read_volatile(&raw const self.request);
            std::ptr::write_volatile(&raw mut self.request, None);
            r
        };
        match req {
            Some(Request::At(t)) => {
                self.seq += 1;
                self.queue.insert((t, self.seq), task);
            }
            Some(Request::ZeroDelay) => self.zero_delayed.push(task),
            Some(Request::Forever) => self.forevered.push(task),
            // A coroutine suspended on something other than a delay: unsupported, drop.
            None => drop(task),
        }
    }

    /// Poll `task` once and file it again if it did not finish.
    fn poll_task(&mut self, mut task: Task) {
        // The request cell is written through a raw pointer by `Delay::poll` while this
        // `&mut self` is live and not passed to the callee, so the accesses must be
        // volatile: otherwise `noalias` lets the optimiser forward the `None` store.
        // SAFETY: `request` is a valid, aligned field of `self`.
        unsafe { std::ptr::write_volatile(&raw mut self.request, None) };
        let waker = noop_waker();
        let mut cx = TaskContext::from_waker(&waker);
        if task.as_mut().poll(&mut cx).is_pending() {
            self.file(task);
        }
    }

    /// `resume()`: resume everything that is due at the current time.
    pub fn resume(&mut self, ctx: &mut Context) {
        if ctx.got_finish {
            // Process-wide shutdown: destroy all suspended coroutines.
            self.queue.clear();
            self.zero_delayed.clear();
            self.forevered.clear();
            return;
        }
        // Extract the due entries first: resuming one may add new entries.
        let mut due: Vec<Task> = Vec::new();
        while let Some(entry) = self.queue.first_entry() {
            if entry.key().0 != ctx.time {
                break;
            }
            due.push(entry.remove());
        }
        let resumed = !due.is_empty();
        for task in due {
            self.poll_task(task);
        }
        if !resumed && ctx.time != 0 {
            ctx.fatal(
                FileLine::new("", 0),
                "%Error: Encountered process that should've been resumed at an earlier \
                 simulation time. Missed a time slot?\n",
            );
        }
    }

    /// `resumeZeroDelay()`.
    pub fn resume_zero_delay(&mut self) {
        let due = std::mem::take(&mut self.zero_delayed);
        for task in due {
            self.poll_task(task);
        }
    }

    /// `cleanupForevered()`: coroutines that wait forever can be freed at the end of
    /// every eval (they can never be resumed).
    #[inline]
    pub fn cleanup_forevered(&mut self) {
        if !self.forevered.is_empty() {
            self.forevered.clear();
        }
    }
}

/// The `co_await`-able returned by [`DelayScheduler::delay`].
pub struct Delay {
    sched: *mut DelayScheduler,
    req: Request,
    polled: bool,
}

impl Future for Delay {
    type Output = ();
    #[inline]
    fn poll(mut self: Pin<&mut Self>, _cx: &mut TaskContext<'_>) -> Poll<()> {
        if self.polled {
            return Poll::Ready(());
        }
        self.polled = true;
        // SAFETY: the scheduler outlives every coroutine it owns and is only touched on
        // this thread; `poll_task` is not holding a reference into it while polling.
        unsafe { std::ptr::write_volatile(&raw mut (*self.sched).request, Some(self.req)) };
        Poll::Pending
    }
}

/// Start a coroutine called without `co_await`: it runs until its first suspension.
///
/// # Safety
/// `sched` must point to the live scheduler inside the model root.
pub unsafe fn spawn<F: Future<Output = ()> + 'static>(sched: *mut DelayScheduler, fut: F) {
    // SAFETY: caller guarantees `sched` is valid.
    unsafe { (*sched).poll_task(Box::pin(fut)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct World {
        sched: DelayScheduler,
        ctx: Context,
        log: Vec<u64>,
    }

    async fn ticker(w: *mut World, step: u64, count: u32) {
        for _ in 0..count {
            // SAFETY: test-only; `w` outlives the coroutine.
            let d = unsafe {
                let w = &mut *w;
                w.sched.delay(&w.ctx, step)
            };
            d.await;
            // SAFETY: as above; the reference is re-derived after the await.
            unsafe {
                let w = &mut *w;
                w.log.push(w.ctx.time);
            }
        }
    }

    #[test]
    fn delays_resume_at_their_times() {
        let mut w = Box::new(World {
            sched: DelayScheduler::new(),
            ctx: Context::for_test(),
            log: Vec::new(),
        });
        let wp: *mut World = &mut *w;
        // SAFETY: `wp` points into the box that lives to the end of the test.
        unsafe { spawn(&raw mut (*wp).sched, ticker(wp, 5, 3)) };
        assert!(!w.sched.empty());
        while !w.sched.empty() {
            let t = w.sched.next_time_slot(&mut w.ctx);
            w.ctx.time = t;
            assert!(w.sched.awaiting_current_time(&w.ctx));
            let (sched, ctx) = (&raw mut w.sched, &raw mut w.ctx);
            // SAFETY: both pointers are valid and distinct fields of the box.
            unsafe { (*sched).resume(&mut *ctx) };
        }
        assert_eq!(w.log, vec![5, 10, 15]);
    }

    #[test]
    fn two_processes_interleave_in_insertion_order() {
        let mut w = Box::new(World {
            sched: DelayScheduler::new(),
            ctx: Context::for_test(),
            log: Vec::new(),
        });
        let wp: *mut World = &mut *w;
        // SAFETY: as above.
        unsafe {
            spawn(&raw mut (*wp).sched, ticker(wp, 2, 2));
            spawn(&raw mut (*wp).sched, ticker(wp, 4, 1));
        }
        while !w.sched.empty() {
            let t = w.sched.next_time_slot(&mut w.ctx);
            w.ctx.time = t;
            let (sched, ctx) = (&raw mut w.sched, &raw mut w.ctx);
            // SAFETY: valid distinct fields.
            unsafe { (*sched).resume(&mut *ctx) };
        }
        assert_eq!(w.log, vec![2, 4, 4]);
    }

    #[test]
    fn zero_delay_goes_to_its_own_list() {
        let mut w = Box::new(World {
            sched: DelayScheduler::new(),
            ctx: Context::for_test(),
            log: Vec::new(),
        });
        let wp: *mut World = &mut *w;
        // SAFETY: as above.
        unsafe { spawn(&raw mut (*wp).sched, ticker(wp, 0, 1)) };
        assert!(w.sched.awaiting_zero_delay());
        assert!(!w.sched.awaiting_current_time(&w.ctx));
        w.sched.resume_zero_delay();
        assert!(w.sched.empty());
        assert_eq!(w.log, vec![0]);
    }

    #[test]
    fn finish_clears_everything() {
        let mut w = Box::new(World {
            sched: DelayScheduler::new(),
            ctx: Context::for_test(),
            log: Vec::new(),
        });
        let wp: *mut World = &mut *w;
        // SAFETY: as above.
        unsafe { spawn(&raw mut (*wp).sched, ticker(wp, 5, 3)) };
        w.ctx.got_finish = true;
        assert!(!w.sched.awaiting_current_time(&w.ctx));
        let (sched, ctx) = (&raw mut w.sched, &raw mut w.ctx);
        // SAFETY: valid distinct fields.
        unsafe { (*sched).resume(&mut *ctx) };
        assert!(w.sched.empty());
    }
}
