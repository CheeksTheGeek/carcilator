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
use std::cell::Cell;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context as TaskContext, Poll, RawWaker, RawWakerVTable, Waker};

/// A suspended coroutine.
pub type Task = Pin<Box<dyn Future<Output = ()>>>;

/// What a coroutine asked for when it returned `Pending`. The poller files the task
/// accordingly; the pointers are the schedulers inside the (non-moving) model root.
#[derive(Clone, Copy)]
enum Request {
    /// Resume at the given absolute time (`m_queue` entry).
    At(*mut DelayScheduler, u64),
    /// Resume in the next Inactive iteration (`m_zeroDelayed`).
    ZeroDelay(*mut DelayScheduler),
    /// Never resume (`delay(0xFFFF_FFFF_FFFF_FFFF)` pends forever, `cleanupForevered`).
    Forever(*mut DelayScheduler),
    /// Wait for a trigger (`VlTriggerScheduler::trigger`); `true` files it as already fired.
    Trigger(*mut TriggerScheduler, bool),
}

thread_local! {
    /// The request of the coroutine being polled. There is no real waker: the executor is
    /// single threaded and every suspension is a `Delay` or a `TriggerWait` future.
    static REQUEST: Cell<Option<Request>> = const { Cell::new(None) };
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

/// Poll `task` once and file it again, according to its request, if it did not finish.
fn poll_task(mut task: Task) {
    REQUEST.with(|r| r.set(None));
    let waker = noop_waker();
    let mut cx = TaskContext::from_waker(&waker);
    if task.as_mut().poll(&mut cx).is_pending() {
        let req = REQUEST.with(Cell::take);
        // SAFETY: the scheduler pointers were taken from live schedulers by the futures
        // that made the request; the executor is single threaded.
        unsafe {
            match req {
                Some(Request::At(s, t)) => {
                    let s = &mut *s;
                    s.seq += 1;
                    let key = (t, s.seq);
                    s.queue.insert(key, task);
                }
                Some(Request::ZeroDelay(s)) => (*s).zero_delayed.push(task),
                Some(Request::Forever(s)) => (*s).forevered.push(task),
                Some(Request::Trigger(s, true)) => (*s).fired.push(task),
                Some(Request::Trigger(s, false)) => (*s).awaiting.push(task),
                // A coroutine suspended on something other than a scheduler: unsupported.
                None => drop(task),
            }
        }
    }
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
        let s: *mut DelayScheduler = self;
        let req = if delay == 0 {
            Request::ZeroDelay(s)
        } else if delay == u64::MAX {
            Request::Forever(s)
        } else {
            Request::At(s, ctx.time.wrapping_add(delay))
        };
        Delay { req, polled: false }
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
            && self
                .queue
                .keys()
                .next()
                .is_some_and(|&(t, _)| t <= ctx.time)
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
        ctx.fatal(FileLine::new("", 0), "There is no next time slot scheduled");
        0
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
            poll_task(task);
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
            poll_task(task);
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
        REQUEST.with(|r| r.set(Some(self.req)));
        Poll::Pending
    }
}

/// `VlTriggerScheduler`: coroutines waiting for an event trigger.
#[derive(Default)]
pub struct TriggerScheduler {
    /// `m_awaiting`: suspended before `ready()` was called (not resumable).
    awaiting: Vec<Task>,
    /// `m_fired`: triggered (all of `awaiting` is moved here by `ready()`).
    fired: Vec<Task>,
    /// `m_toResume`: resumed by the next `resume()`.
    to_resume: Vec<Task>,
}

impl TriggerScheduler {
    /// `VlTriggerScheduler()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// `empty()`: no coroutines awaiting.
    #[inline]
    pub fn empty(&self) -> bool {
        self.fired.is_empty() && self.awaiting.is_empty()
    }

    /// `trigger(ready, ...)`: the `co_await`-able for `@(event)`.
    #[inline]
    pub fn trigger(&mut self, ready: bool) -> TriggerWait {
        TriggerWait {
            sched: self,
            ready,
            polled: false,
        }
    }

    /// `ready()`: moves everything from `awaiting` to `fired`.
    pub fn ready(&mut self, ctx: &Context) {
        if ctx.got_finish {
            self.fired.clear();
            self.awaiting.clear();
            return;
        }
        self.fired.append(&mut self.awaiting);
    }

    /// `moveToResumeQueue()`: swaps `fired` into `to_resume`.
    pub fn move_to_resume_queue(&mut self, ctx: &Context) {
        if ctx.got_finish {
            self.to_resume.clear();
            self.fired.clear();
            return;
        }
        std::mem::swap(&mut self.fired, &mut self.to_resume);
    }

    /// `resume()`: resumes everything in `to_resume`.
    pub fn resume(&mut self, ctx: &Context) {
        if ctx.got_finish {
            self.to_resume.clear();
            self.fired.clear();
            self.awaiting.clear();
            return;
        }
        let batch = std::mem::take(&mut self.to_resume);
        for task in batch {
            poll_task(task);
        }
    }
}

/// The `co_await`-able returned by [`TriggerScheduler::trigger`].
pub struct TriggerWait {
    sched: *mut TriggerScheduler,
    ready: bool,
    polled: bool,
}

impl Future for TriggerWait {
    type Output = ();
    #[inline]
    fn poll(mut self: Pin<&mut Self>, _cx: &mut TaskContext<'_>) -> Poll<()> {
        if self.polled {
            return Poll::Ready(());
        }
        self.polled = true;
        REQUEST.with(|r| r.set(Some(Request::Trigger(self.sched, self.ready))));
        Poll::Pending
    }
}

/// Start a coroutine called without `co_await`: it runs until its first suspension.
pub fn spawn<F: Future<Output = ()> + 'static>(fut: F) {
    poll_task(Box::pin(fut));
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
        spawn(ticker(wp, 5, 3));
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
        spawn(ticker(wp, 2, 2));
        spawn(ticker(wp, 4, 1));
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
        spawn(ticker(wp, 0, 1));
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
        spawn(ticker(wp, 5, 3));
        w.ctx.got_finish = true;
        assert!(!w.sched.awaiting_current_time(&w.ctx));
        let (sched, ctx) = (&raw mut w.sched, &raw mut w.ctx);
        // SAFETY: valid distinct fields.
        unsafe { (*sched).resume(&mut *ctx) };
        assert!(w.sched.empty());
    }
}
