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

use super::bitvec::BitVec;
use super::dynv::Value;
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

/// A named block (or task activation) a thread is inside, which a `disable` can leave
/// (`carc-interp` `ScopeEntry`).
#[derive(Clone)]
struct ScopeEnt {
    scope: u32,
    /// The module instance of the code that entered it.
    inst: u32,
    /// The machine activation (frame) that owns the entry.
    fid: u32,
    /// Where that machine continues when the scope is disabled ([`RETURN`]: it returns).
    exit: u32,
    /// A fork branch of a task body (a function scope): `disable` of the task ends the thread.
    branch: bool,
}

/// `exit` of a function scope: the activation returns.
pub const RETURN: u32 = u32::MAX;

/// Scope numbers with this bit stand for the activation of a task (`Target::Func`).
pub const FUNC_SCOPE: u32 = 0x8000_0000;

/// Coroutine state of the kernel, indexed by thread id.
#[derive(Default)]
pub struct Coro {
    /// Scopes each thread is inside, outermost first.
    scopes: Vec<Vec<ScopeEnt>>,
    /// Named blocks (scope, instance) that were active in the ancestors when the thread was
    /// forked: `disable` of such a block ends the thread (LRM 9.6.2).
    anc: Vec<Vec<(u32, u32)>>,
    /// A pending redirect: the frame to continue in, and the block there.
    unwind: Vec<Option<(u32, u32)>>,
    next_fid: u32,
    futs: Vec<Option<Fut>>,
    group: Vec<u32>,
    children: Vec<Vec<u32>>,
    /// The thread that forked each thread (`NONE` for a process).
    parent: Vec<u32>,
    /// Blocked in `wait fork`.
    wait_fork: Vec<bool>,
    groups: Vec<Group>,
    free_groups: Vec<u32>,
    /// `process` object of each thread (`process::self()`), once asked for.
    proc_obj: Vec<Option<Value>>,
    killed: Vec<bool>,
    /// A fork branch that executed `$finish`: it ends without counting for its `join`/`join_any`.
    finished_in_fork: Vec<bool>,
}

impl Coro {
    fn slot(&mut self, tid: u32) {
        let n = tid as usize + 1;
        if self.futs.len() < n {
            self.futs.resize_with(n, || None);
            self.group.resize(n, NONE);
            self.children.resize_with(n, Vec::new);
            self.parent.resize(n, NONE);
            self.wait_fork.resize(n, false);
            self.proc_obj.resize(n, None);
            self.killed.resize(n, false);
            self.finished_in_fork.resize(n, false);
            self.scopes.resize_with(n, Vec::new);
            self.anc.resize_with(n, Vec::new);
            self.unwind.resize(n, None);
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
        // A process the running one creates takes its RNG seed from the creator's (18.14.1).
        self.ctx.rng_fork(t + 1);
        self.th[t as usize].prog = self.th[parent as usize].prog;
        if self.th[parent as usize].region == super::kernel::REGION_REACTIVE {
            self.th[t as usize].region = super::kernel::REGION_REACTIVE;
        }
        self.co.slot(t);
        self.co.slot(parent);
        self.co.group[t as usize] = group;
        self.co.children[parent as usize].push(t);
        self.co.parent[t as usize] = parent;
        // The named blocks the parent is inside end this branch when disabled.
        let mut anc = self.co.anc[parent as usize].clone();
        anc.extend(
            self.co.scopes[parent as usize]
                .iter()
                .filter(|e| e.scope & FUNC_SCOPE == 0)
                .map(|e| (e.scope, e.inst)),
        );
        self.co.anc[t as usize] = anc;
        t
    }

    /// A branch ended (finished or killed): count it and wake a waiting parent
    /// (`sched.rs` `child_finished`).
    fn child_done(&mut self, tid: u32) {
        // `$finish` in a fork branch ends the branch without its `done()`: the joining parent is
        // never resumed (Verilator `AstFinishFork`: `co_return` past the branch's `sync.done()`).
        if self
            .co
            .finished_in_fork
            .get_mut(tid as usize)
            .is_some_and(std::mem::take)
        {
            return;
        }
        // A parent in `wait fork` goes on when its last child ends.
        let p = self.co.parent.get(tid as usize).copied().unwrap_or(NONE);
        if p != NONE
            && self.co.wait_fork[p as usize]
            && !self.co.children[p as usize]
                .iter()
                .any(|&c| c != tid && self.th[c as usize].alive)
        {
            self.co.wait_fork[p as usize] = false;
            self.wake_joined(p);
        }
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
            self.wake_joined(parent);
        }
    }

    /// `$finish` executed by the thread `tid`: a fork branch then ends without waking its parent.
    pub fn finish_in_fork(&mut self, tid: u32) {
        self.co.slot(tid);
        if self.co.group[tid as usize] != NONE && std::env::var_os("CARC_NO_FORK_FINISH").is_none()
        {
            self.co.finished_in_fork[tid as usize] = true;
        }
    }

    /// The future of `tid` completed (`sched.rs` `thread_done`).
    pub(crate) fn thread_finished(&mut self, tid: u32) {
        self.th[tid as usize].alive = false;
        self.prog_dirty |= self.th[tid as usize].prog != u32::MAX;
        self.proc_ended(tid);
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
            self.prog_dirty |= self.th[tid as usize].prog != u32::MAX;
            self.co.futs[tid as usize] = None;
            self.co.killed[tid as usize] = true;
            self.proc_ended(tid);
            self.child_done(tid);
        }
        for c in kids {
            self.kill(c);
        }
    }

    /// LRM 24.3: when every `initial` procedure of a program has reached its end, the program
    /// terminates the descendant threads of those procedures. A thread of a program that is not
    /// a fork branch is one of its `initial` procedures.
    pub(crate) fn prog_reap(&mut self) {
        let mut roots_alive: Vec<u32> = Vec::new();
        let mut any_alive: Vec<u32> = Vec::new();
        for t in 0..self.th.len() as u32 {
            let p = self.th[t as usize].prog;
            if p == u32::MAX || !self.th[t as usize].alive {
                continue;
            }
            any_alive.push(p);
            self.co.slot(t);
            if self.co.parent[t as usize] == NONE {
                roots_alive.push(p);
            }
        }
        any_alive.sort_unstable();
        any_alive.dedup();
        for p in any_alive {
            if roots_alive.contains(&p) {
                continue;
            }
            for t in 0..self.th.len() as u32 {
                if self.th[t as usize].prog == p && self.th[t as usize].alive {
                    self.kill(t);
                }
            }
        }
    }

    /// `$exit` by `tid`: end every thread of its program (a thread outside programs: ignored).
    /// Returns whether `tid` was in a program (and so is now dead).
    pub fn prog_exit(&mut self, tid: u32) -> bool {
        let p = self.th[tid as usize].prog;
        if p == u32::MAX {
            return false;
        }
        for t in 0..self.th.len() as u32 {
            if self.th[t as usize].prog == p && self.th[t as usize].alive {
                self.kill(t);
            }
        }
        true
    }

    /// `disable fork`: kill every thread `tid` forked.
    pub fn disable_children(&mut self, tid: u32) {
        self.co.slot(tid);
        let kids = std::mem::take(&mut self.co.children[tid as usize]);
        for c in kids {
            self.kill(c);
        }
    }

    /// Does `tid` have a forked child still running (`wait fork` would block)?
    pub fn fork_pending(&mut self, tid: u32) -> bool {
        self.co.slot(tid);
        self.co.children[tid as usize]
            .iter()
            .any(|&c| self.th[c as usize].alive)
    }

    /// `wait fork` blocks: the last child to end wakes the thread.
    pub fn wait_fork_arm(&mut self, tid: u32) {
        self.co.slot(tid);
        self.co.wait_fork[tid as usize] = true;
    }

    /// A new machine activation id (see [`Kernel::scope_enter`]).
    pub fn new_frame(&mut self) -> u32 {
        self.co.next_fid += 1;
        self.co.next_fid
    }

    /// The activation `fid` of `tid` ended: its scopes are gone.
    pub fn frame_exit(&mut self, tid: u32, fid: u32) {
        self.co.slot(tid);
        self.co.scopes[tid as usize].retain(|e| e.fid != fid);
    }

    /// The thread enters named block `scope` of instance `inst` in activation `fid`; a
    /// `disable` of the block continues at `exit` (`Terminator::ScopeEnter`). `branch` marks a
    /// fork branch of the task body for a function scope.
    pub fn scope_enter(
        &mut self,
        tid: u32,
        scope: u32,
        inst: u32,
        fid: u32,
        exit: u32,
        branch: bool,
    ) {
        self.co.slot(tid);
        let sc = &mut self.co.scopes[tid as usize];
        sc.retain(|e| !(e.scope == scope && e.inst == inst && e.fid == fid));
        sc.push(ScopeEnt {
            scope,
            inst,
            fid,
            exit,
            branch,
        });
    }

    /// `Op::ScopeLeave`: the block is left normally.
    pub fn scope_leave(&mut self, tid: u32, scope: u32, inst: u32, fid: u32) {
        self.co.slot(tid);
        let sc = &mut self.co.scopes[tid as usize];
        if let Some(p) = sc
            .iter()
            .rposition(|e| e.scope == scope && e.inst == inst && e.fid == fid)
        {
            sc.truncate(p);
        }
    }

    /// `disable` of named block (or task, `FUNC_SCOPE`) `scope` of instance `inst`, run by
    /// `tid` (`carc-interp` `disable_op`): the threads forked from inside the block end, and every
    /// thread inside it, the caller included, is redirected to the block's exit. A redirected
    /// thread other than the caller is woken to unwind; the caller (if redirected) must check
    /// [`Kernel::unwinding`] when this returns.
    pub fn disable_scope(&mut self, tid: u32, scope: u32, inst: u32) {
        self.co.slot(tid);
        let n = self.th.len();
        if scope & FUNC_SCOPE == 0 {
            let doomed: Vec<u32> = (0..n as u32)
                .filter(|&t| {
                    self.th[t as usize].alive
                        && self
                            .co
                            .anc
                            .get(t as usize)
                            .is_some_and(|a| a.contains(&(scope, inst)))
                })
                .collect();
            for t in doomed {
                self.kill(t);
            }
        }
        for t in 0..n as u32 {
            if !self.th[t as usize].alive {
                continue;
            }
            let Some(sc) = self.co.scopes.get_mut(t as usize) else {
                continue;
            };
            let Some(p) = sc.iter().position(|e| e.scope == scope && e.inst == inst) else {
                continue;
            };
            let e = sc[p].clone();
            sc.truncate(p);
            if e.branch {
                // A fork branch of the task body ends with the task.
                self.kill(t);
                continue;
            }
            self.co.unwind[t as usize] = Some((e.fid, e.exit));
            if t != tid {
                self.redirect(t);
            }
        }
    }

    /// Drop everything a suspended thread waits for and run it again (`cancel_and_wake`).
    fn redirect(&mut self, t: u32) {
        let m = &mut self.th[t as usize];
        m.queued = false;
        m.run_gen += 1;
        m.epoch += 1;
        self.wake(t);
    }

    /// Is the thread being unwound to an enclosing activation?
    #[inline]
    pub fn unwinding(&self, tid: u32) -> bool {
        self.co
            .unwind
            .get(tid as usize)
            .is_some_and(Option::is_some)
    }

    /// If the pending redirect of `tid` targets activation `fid`, take it: the block to
    /// continue at ([`RETURN`]: return from the activation).
    pub fn take_unwind(&mut self, tid: u32, fid: u32) -> Option<u32> {
        match self.co.unwind.get_mut(tid as usize) {
            Some(u) if u.is_some_and(|(f, _)| f == fid) => u.take().map(|(_, b)| b),
            _ => None,
        }
    }

    /// The thread ended (or was killed): generated code stops running it.
    pub fn is_dead(&self, tid: u32) -> bool {
        !self.th[tid as usize].alive
    }
}

impl<W: 'static> Kernel<W> {
    /// `process::self()`: the first call gives the thread the freshly allocated `cand` object as
    /// its process handle (field 0 holds the thread id), later calls return that handle
    /// (`carc-interp` `sys.rs` `ProcSelf`).
    pub fn proc_self(&mut self, cand: &Value) -> Value {
        let t = self.cur as usize;
        self.co.slot(self.cur);
        if self.co.proc_obj[t].is_none() {
            if let Value::Handle(Some(o)) = cand {
                o.fields.borrow_mut()[0] = Value::Bits(BitVec::from_u64(32, u64::from(self.cur)));
            }
            self.co.proc_obj[t] = Some(cand.clone());
        }
        self.co.proc_obj[t].clone().unwrap_or(Value::Handle(None))
    }

    fn proc_tid(&mut self, p: &Value) -> Result<u32, ()> {
        let Value::Handle(Some(o)) = p else {
            self.fail("null object dereference".to_string());
            return Err(());
        };
        Ok(match &o.fields.borrow()[0] {
            Value::Bits(b) => b.to_u64().unwrap_or(0) as u32,
            _ => 0,
        })
    }

    /// `p.status()`: 0 finished, 1 running, 2 waiting, 4 killed.
    pub fn proc_status(&mut self, p: &Value) -> u64 {
        let Ok(t) = self.proc_tid(p) else { return 0 };
        self.co.slot(t);
        if self.co.killed[t as usize] {
            4
        } else if !self.th[t as usize].alive {
            0
        } else if self.th[t as usize].suspended {
            3
        } else if t == self.cur {
            1
        } else {
            2
        }
    }

    /// `p.suspend()`.
    pub fn proc_suspend(&mut self, p: &Value) {
        let Ok(t) = self.proc_tid(p) else { return };
        if self.th[t as usize].alive {
            self.th[t as usize].suspended = true;
        }
    }

    /// `p.resume()`.
    pub fn proc_resume(&mut self, p: &Value) {
        let Ok(t) = self.proc_tid(p) else { return };
        let m = &mut self.th[t as usize];
        if m.alive && std::mem::take(&mut m.suspended) && std::mem::take(&mut m.susp_pending) {
            self.wake(t);
        }
    }

    /// `p.kill()`.
    pub fn proc_kill(&mut self, p: &Value) {
        let Ok(t) = self.proc_tid(p) else { return };
        if t != self.cur && self.th[t as usize].alive {
            self.kill(t);
        }
    }
}

impl<W> Kernel<W> {
    /// A thread with a process object ended: bump the object's version so `await` re-checks
    /// (`sched.rs` `proc_ended`).
    pub(crate) fn proc_ended(&mut self, tid: u32) {
        let Some(Some(Value::Handle(Some(o)))) = self.co.proc_obj.get(tid as usize) else {
            return;
        };
        {
            let mut f = o.fields.borrow_mut();
            let cur = match f.get(1) {
                Some(Value::Bits(b)) => b.to_i64(true).unwrap_or(0),
                _ => return,
            };
            f[1] = Value::Bits(BitVec::from_i64(32, cur + 1));
        }
        self.notify_heap();
    }
}
