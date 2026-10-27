// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Coroutine threads of a natively generated model: processes and tasks that fork, and tasks
//! that wait, are generated as Rust `async` machines instead of the frame-and-resume-block state
//! machines of plain suspending processes.
//!
//! A thread whose body is a future runs through [`coro_run`]: the kernel calls it like any
//! thread function, it polls the thread's future once with a no-op waker, and the future either
//! finishes (the thread ends) or returns `Pending` from a [`suspend`] await, after the generated
//! code arranged the wake-up through the ordinary kernel calls (`delay`, `subscribe`, a fork
//! group, `wake`). Nothing else ever wakes a future, so the waker is inert.
//!
//! The semantics are those of `carc-interp` (`sched.rs` `do_fork`, `child_finished`, `kill`,
//! `thread_done`): a fork creates one thread per branch, queued in branch order and never run
//! synchronously; the parent waits for all (`join`) or the first (`join_any`) to end, or goes on
//! (`join_none`); `disable fork` kills the children of the calling thread, recursively.
//!
//! The generated code reaches the world and the kernel through [`wk`], which hands out the
//! pointers [`coro_run`] stored for the duration of the poll. A future may therefore keep them in
//! locals across awaits: both objects live as long as the run and are only used by the one thread
//! being polled. (Verilator reference for the structure: `include/verilated_timing.h`
//! `VlCoroutine`, `VlForkSync`, `V3Fork.cpp` `ForkVisitor`; departure: no per-primitive
//! awaiters, the kernel's own queues carry every wake-up.)

use super::kernel::{Kernel, Tc};
use std::cell::{Cell, UnsafeCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

/// A thread body that waits: it ends when the future completes.
pub type Fut = Pin<Box<dyn Future<Output = ()>>>;

/// A function-shaped coroutine: what a generated async machine returns.
pub type Co<T> = Pin<Box<dyn Future<Output = T>>>;

/// "No group": the group of a `join_none` branch.
pub const NONE: u32 = u32::MAX;

thread_local! {
    static CUR: Cell<(*mut (), *mut ())> = const { Cell::new((std::ptr::null_mut(), std::ptr::null_mut())) };
}

/// The world and the kernel of the thread being polled.
///
/// Only valid inside a future driven by [`coro_run`] of the same `W`.
pub fn wk<W: 'static>() -> (&'static mut W, &'static mut Kernel<W>) {
    let (w, k) = CUR.with(Cell::get);
    debug_assert!(!w.is_null() && !k.is_null());
    // SAFETY: `coro_run` stored pointers derived from its own `&mut` arguments and holds no other
    // use of them while the future runs; one thread runs at a time.
    unsafe { (&mut *w.cast::<W>(), &mut *k.cast::<Kernel<W>>()) }
}

/// Suspend the running thread once: the future returns `Pending` the first time it is polled and
/// completes at the next poll (the kernel's re-run of the thread).
pub fn suspend() -> Suspend {
    Suspend(false)
}

/// See [`suspend`].
pub struct Suspend(bool);

impl Future for Suspend {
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

/// Shared, interior-mutable storage of the locals of one task activation (a fork branch and its
/// parent see the same variables; `deep` snapshots them for a branch that outlives its parent).
pub struct Lc<T>(Rc<UnsafeCell<T>>);

impl<T> Clone for Lc<T> {
    fn clone(&self) -> Self {
        Lc(Rc::clone(&self.0))
    }
}

impl<T> Lc<T> {
    pub fn new(v: T) -> Self {
        Lc(Rc::new(UnsafeCell::new(v)))
    }

    /// The storage. Generated code takes it afresh in every iteration of a block loop and does
    /// not keep it across a call that could reach the same `Lc`.
    #[allow(clippy::mut_from_ref)]
    pub fn get(&self) -> &mut T {
        // SAFETY: single-threaded; no reference is held across the uses (see above).
        unsafe { &mut *self.0.get() }
    }
}

impl<T: Clone> Lc<T> {
    /// An independent copy of the current contents.
    pub fn deep(&self) -> Self {
        Lc::new(self.get().clone())
    }
}

/// One `fork` in progress.
struct Group {
    /// Children still running.
    remaining: u32,
    /// `join_any`: wake the parent at the first end.
    any: bool,
    /// The parent was already woken.
    woke: bool,
    parent: u32,
}

/// Coroutine state of the kernel, indexed by thread id.
#[derive(Default)]
pub struct Coro {
    futs: Vec<Option<Fut>>,
    group: Vec<u32>,
    children: Vec<Vec<u32>>,
    groups: Vec<Group>,
    free_groups: Vec<u32>,
}

impl Coro {
    fn slot(&mut self, tid: u32) {
        let n = tid as usize + 1;
        if self.futs.len() < n {
            self.futs.resize_with(n, || None);
            self.group.resize(n, NONE);
            self.children.resize_with(n, Vec::new);
        }
    }
}

fn noop_waker() -> Waker {
    fn clone(_: *const ()) -> RawWaker {
        RawWaker::new(std::ptr::null(), &VTABLE)
    }
    fn nop(_: *const ()) {}
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, nop, nop, nop);
    // SAFETY: every vtable function ignores the data pointer.
    unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) }
}

/// The thread function of every coroutine thread: poll its future once.
pub fn coro_run<W: 'static>(w: &mut W, k: &mut Kernel<W>, tc: Tc) {
    let tid = tc.tid;
    let Some(mut f) = k.co.futs.get_mut(tid as usize).and_then(Option::take) else {
        return;
    };
    let wp: *mut () = std::ptr::from_mut(w).cast();
    let kp: *mut () = std::ptr::from_mut(k).cast();
    let prev = CUR.with(|c| c.replace((wp, kp)));
    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);
    let r = f.as_mut().poll(&mut cx);
    CUR.with(|c| c.set(prev));
    match r {
        Poll::Ready(()) => k.thread_finished(tid),
        Poll::Pending => {
            if k.th[tid as usize].alive {
                k.co.futs[tid as usize] = Some(f);
            }
        }
    }
}

impl<W: 'static> Kernel<W> {
    /// A coroutine thread without a body yet (see [`Kernel::set_future`]).
    pub fn new_async_thread(&mut self, inst: u32, static_always: bool, comb: bool) -> u32 {
        let t = if comb {
            self.new_comb_thread(coro_run::<W>, inst)
        } else {
            self.new_thread(coro_run::<W>, inst, static_always)
        };
        self.co.slot(t);
        t
    }

    /// Give a coroutine thread its body.
    pub fn set_future(&mut self, tid: u32, f: Fut) {
        self.co.slot(tid);
        self.co.futs[tid as usize] = Some(f);
    }

    /// `fork` with a waiting parent: a group of `n` children (`any`: `join_any`).
    pub fn fork_group(&mut self, parent: u32, any: bool, n: u32) -> u32 {
        let g = Group {
            remaining: n,
            any,
            woke: false,
            parent,
        };
        if let Some(i) = self.co.free_groups.pop() {
            self.co.groups[i as usize] = g;
            i
        } else {
            self.co.groups.push(g);
            (self.co.groups.len() - 1) as u32
        }
    }

    /// A thread for one branch of a fork by `parent` (`group` from [`Kernel::fork_group`] or
    /// [`NONE`]); the caller sets its future and wakes it.
    pub fn alloc_child(&mut self, parent: u32, group: u32, inst: u32) -> u32 {
        let t = self.new_thread(coro_run::<W>, inst, false);
        self.co.slot(t);
        self.co.slot(parent);
        self.co.group[t as usize] = group;
        self.co.children[parent as usize].push(t);
        t
    }

    /// A branch ended (finished or killed): count it and wake a waiting parent
    /// (`sched.rs` `child_finished`).
    fn child_done(&mut self, tid: u32) {
        let Some(g) = self.co.group.get_mut(tid as usize) else {
            return;
        };
        let gi = std::mem::replace(g, NONE);
        if gi == NONE {
            return;
        }
        let gr = &mut self.co.groups[gi as usize];
        gr.remaining -= 1;
        let wake = if gr.any { !gr.woke } else { gr.remaining == 0 };
        gr.woke |= wake;
        let parent = gr.parent;
        if gr.remaining == 0 {
            self.co.free_groups.push(gi);
        }
        if wake {
            self.wake(parent);
        }
    }

    /// The future of `tid` completed (`sched.rs` `thread_done`).
    pub(crate) fn thread_finished(&mut self, tid: u32) {
        self.th[tid as usize].alive = false;
        self.child_done(tid);
    }

    /// Kill a thread and, recursively, the threads it forked (`sched.rs` `kill`). Killing a thread
    /// that already ended only kills its children. The caller must stop running the killed thread
    /// if it is the running one (its future is dropped when the poll returns).
    pub fn kill(&mut self, tid: u32) {
        self.co.slot(tid);
        let kids = std::mem::take(&mut self.co.children[tid as usize]);
        if self.th[tid as usize].alive {
            let t = &mut self.th[tid as usize];
            t.alive = false;
            t.epoch += 1;
            self.co.futs[tid as usize] = None;
            self.child_done(tid);
        }
        for c in kids {
            self.kill(c);
        }
    }

    /// `disable fork`: kill every thread `tid` forked.
    pub fn disable_children(&mut self, tid: u32) {
        self.co.slot(tid);
        let kids = std::mem::take(&mut self.co.children[tid as usize]);
        for c in kids {
            self.kill(c);
        }
    }

    /// The thread ended (or was killed): generated code stops running it.
    pub fn is_dead(&self, tid: u32) -> bool {
        !self.th[tid as usize].alive
    }
}
