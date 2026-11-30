// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The C-side host of the pipes: the Rust API over the registry and the thread-aware blocking calls of section 5.8.4.
//!
//! Two ways to drive a pipe from the host, both over [`World`]:
//!
//! * **Thread-neutral** (5.8.5): [`HostPipe::try_send`], [`HostPipe::try_receive`], [`HostPipe::try_flush`], the queries and notify
//!   callbacks ([`HostPipe::on_notify`]). Nothing blocks; a callback does the work when the pipe becomes serviceable.
//! * **Thread-aware** (5.8.4): [`Cosim::spawn`] runs host code on its own thread, where [`HostPipe::send`], [`HostPipe::receive`]
//!   and [`HostPipe::flush`] block. The blocking calls are the reference implementations of 5.8.5.6 over the thread-neutral ones: a
//!   blocked call waits for the notify of its pipe. Determinism (5.8.5.5) is kept by strict hand-off: the simulator thread and
//!   the host threads never run at the same time; [`Cosim::run`] (called by the simulator glue at its service points) resumes
//!   every host thread whose wait is satisfied, in spawn order, each until it blocks again or ends.
//!
//! A blocking call made on a thread that is not a host thread (for example inside a simulator callback) completes if it can
//! without waiting and otherwise panics with an explanation: there is no other thread to let the simulation advance.
//!
//! Host threads can also wait for simulation time ([`HostCtx::sleep_ps`]): the thread resumes at the first service at or after
//! the time. A host thread still blocked when the run ends is abandoned (never resumed, never joined; the process exit ends it):
//! Carcilator models abort on panic, so a thread cannot be unwound, and a panic in a host thread aborts the run there.

use crate::world::{ApiError, CallbackHandle, PipeHandle, World};
use std::cell::RefCell;
use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turn {
    Sim,
    Host,
}

struct Baton {
    turn: Mutex<Turn>,
    cv: Condvar,
}

impl Baton {
    fn new() -> Arc<Baton> {
        Arc::new(Baton { turn: Mutex::new(Turn::Sim), cv: Condvar::new() })
    }
    fn give(&self, to: Turn) {
        *self.turn.lock().unwrap_or_else(|e| e.into_inner()) = to;
        self.cv.notify_all();
    }
    fn wait_for(&self, me: Turn) {
        let mut g = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        while *g != me {
            g = self.cv.wait(g).unwrap_or_else(|e| e.into_inner());
        }
    }
}

struct Shared {
    /// Pipes with a C-side notify that no blocked call has consumed yet.
    notified: Mutex<HashSet<usize>>,
    shutdown: Mutex<bool>,
}

/// What a host thread is waiting for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Wait {
    Start,
    Pipe(usize),
    /// Until simulation time (ps).
    Time(u64),
    Done,
}

struct Thread {
    name: String,
    baton: Arc<Baton>,
    wait: Arc<Mutex<Wait>>,
    join: Option<JoinHandle<()>>,
    result: Arc<Mutex<Option<Result<(), String>>>>,
}

thread_local! {
    static CURRENT: RefCell<Option<HostCtx>> = const { RefCell::new(None) };
}

/// The calling host thread's context, if this is a host thread.
pub fn current() -> Option<HostCtx> {
    CURRENT.with(|c| c.borrow().clone())
}

/// The context a host thread runs with.
#[derive(Clone)]
pub struct HostCtx {
    world: Arc<World>,
    shared: Arc<Shared>,
    baton: Arc<Baton>,
    wait: Arc<Mutex<Wait>>,
    /// Pipes that already have the blocking layer's persistent callback.
    armed: Arc<Mutex<HashSet<usize>>>,
}

impl HostCtx {
    pub fn world(&self) -> &Arc<World> {
        &self.world
    }
    /// Simulation time (ps) as of the last glue entry (5.7).
    pub fn time_ps(&self) -> u64 {
        self.world.time()
    }
    /// Bind to the pipe endpoint at `path`.
    pub fn pipe(&self, path: &str) -> Result<HostPipe, ApiError> {
        let h = self.world.c_handle(path)?;
        Ok(HostPipe { world: Arc::clone(&self.world), h, ctx: Some(self.clone()) })
    }

    /// Block the host thread until the C-side notify of `h` (5.8.5.6: `wait(*ok_to_send)`).
    fn wait_notify(&self, h: PipeHandle) {
        self.arm(h);
        {
            let mut n = self.shared.notified.lock().unwrap_or_else(|e| e.into_inner());
            if n.remove(&h.0) {
                // a notify arrived between the failed try and now: the wait is already satisfied
                return;
            }
        }
        *self.wait.lock().unwrap_or_else(|e| e.into_inner()) = Wait::Pipe(h.0);
        self.baton.give(Turn::Sim);
        self.baton.wait_for(Turn::Host);
    }

    /// Wait until simulation time `t_ps` (the thread resumes at the first service at or after it).
    pub fn wait_until_ps(&self, t_ps: u64) {
        if self.world.time() >= t_ps {
            return;
        }
        *self.wait.lock().unwrap_or_else(|e| e.into_inner()) = Wait::Time(t_ps);
        self.baton.give(Turn::Sim);
        self.baton.wait_for(Turn::Host);
    }

    /// Wait for `dt_ps` picoseconds of simulation time (a time event of the host, 5.8.5.2.2).
    pub fn sleep_ps(&self, dt_ps: u64) {
        self.wait_until_ps(self.world.time() + dt_ps);
    }

    /// Register the persistent notify callback of the blocking layer on `h` once (5.8.5.6.1: the callback posts the event).
    fn arm(&self, h: PipeHandle) {
        let mut a = self.armed.lock().unwrap_or_else(|e| e.into_inner());
        if a.insert(h.0) {
            let shared = Arc::clone(&self.shared);
            let id = h.0;
            let _ = self.world.set_notify_callback(
                h,
                Box::new(move || {
                    shared.notified.lock().unwrap_or_else(|e| e.into_inner()).insert(id);
                }),
                0,
                0,
            );
        }
    }
}

/// A bound C-side pipe endpoint.
#[derive(Clone)]
pub struct HostPipe {
    world: Arc<World>,
    h: PipeHandle,
    ctx: Option<HostCtx>,
}

impl HostPipe {
    /// Bind outside a host thread (thread-neutral use only, blocking calls need a host thread).
    pub fn bind(world: &Arc<World>, path: &str) -> Result<HostPipe, ApiError> {
        let h = world.c_handle(path)?;
        Ok(HostPipe { world: Arc::clone(world), h, ctx: current() })
    }

    /// Wrap an existing handle (the C functions do this on every call).
    pub fn from_handle(world: &Arc<World>, h: PipeHandle) -> HostPipe {
        HostPipe { world: Arc::clone(world), h, ctx: current() }
    }

    pub fn handle(&self) -> PipeHandle {
        self.h
    }
    pub fn bytes_per_element(&self) -> usize {
        self.world.get_bytes_per_element(self.h).unwrap_or(1)
    }
    /// `scemi_pipe_get_direction`: true for an input pipe.
    pub fn is_input(&self) -> bool {
        self.world.get_direction(self.h).unwrap_or(false)
    }
    pub fn depth(&self) -> usize {
        self.world.get_depth(self.h).unwrap_or(0)
    }
    pub fn set_eom_auto_flush(&self, on: bool) -> bool {
        self.world.set_eom_auto_flush(self.h, on).unwrap_or(false)
    }
    /// Register a notify callback; `threshold == 0` persistent, `> 0` one-time (5.8.5.3.3).
    pub fn on_notify(&self, threshold: usize, f: impl FnMut() + Send + 'static) -> CallbackHandle {
        self.world.set_notify_callback(self.h, Box::new(f), threshold, 0).expect("valid pipe handle")
    }
    pub fn clear_notify(&self, cb: CallbackHandle) -> Result<(), ApiError> {
        self.world.clear_notify_callback(cb)
    }

    // ---- thread-neutral calls

    pub fn try_send(&self, byte_offset: usize, n: usize, data: &[u8], eom: bool) -> Result<usize, ApiError> {
        self.world.c_try_send(self.h, byte_offset, n, data, eom)
    }
    pub fn try_receive(&self, byte_offset: usize, n: usize, out: &mut [u8]) -> Result<(usize, bool), ApiError> {
        self.world.c_try_receive(self.h, byte_offset, n, out)
    }
    pub fn try_flush(&self) -> Result<bool, ApiError> {
        self.world.c_try_flush(self.h)
    }
    pub fn can_send(&self) -> Result<usize, ApiError> {
        self.world.c_can_send(self.h)
    }
    pub fn can_receive(&self) -> Result<usize, ApiError> {
        self.world.c_can_receive(self.h)
    }
    pub fn in_flush_state(&self) -> bool {
        self.world.c_in_flush_state(self.h).unwrap_or(false)
    }

    // ---- blocking calls (5.8.4)

    fn block(&self) {
        match &self.ctx {
            Some(c) => c.wait_notify(self.h),
            None => panic!(
                "scemi: a blocking pipe call on `{}` would block, but this is not a host thread (spawn one with Cosim::spawn, or use the try_* calls and notify callbacks)",
                self.world.path_of(self.h).unwrap_or_default()
            ),
        }
    }

    /// `scemi_pipe_c_send_bytes`: send `n` elements from `data` (any length), blocking while the pipe is full (5.8.5.6.1). With
    /// autoflush enabled and `eom` set it also waits for the flush (5.8.4.3.2).
    pub fn send(&self, n: usize, data: &[u8], eom: bool) -> Result<(), ApiError> {
        let bpe = self.bytes_per_element();
        let (mut off, mut left) = (0usize, n);
        while left > 0 {
            let sent = self.try_send(off, left, data, eom)?;
            if sent == 0 {
                self.block();
            } else {
                off += sent * bpe;
                left -= sent;
            }
        }
        if eom && self.world.eom_auto_flush(self.h) {
            self.flush()?;
        }
        Ok(())
    }

    /// `scemi_pipe_c_flush`: block until the consumer has taken every element sent so far (5.8.5.6.2).
    pub fn flush(&self) -> Result<(), ApiError> {
        while !self.try_flush()? {
            self.block();
        }
        Ok(())
    }

    /// `scemi_pipe_c_receive_bytes`: receive `n` elements into `out`, blocking until they arrive, an eom arrives or the pipe is
    /// flushed (5.8.5.6.3). Returns `(num_elements_valid, eom)`.
    pub fn receive(&self, n: usize, out: &mut [u8]) -> Result<(usize, bool), ApiError> {
        let bpe = self.bytes_per_element();
        let (mut off, mut left, mut valid, mut eom) = (0usize, n, 0usize, false);
        while left > 0 {
            let flush_before = self.in_flush_state();
            let (got, e) = self.try_receive(off, left, out)?;
            eom = e;
            valid += got;
            if eom || flush_before {
                return Ok((valid, eom));
            }
            left -= got;
            if left > 0 {
                off += got * bpe;
                self.block();
            }
        }
        Ok((valid, eom))
    }
}

/// The co-simulation scheduler: owns the host threads and hands control back and forth with the simulator thread.
pub struct Cosim {
    world: Arc<World>,
    shared: Arc<Shared>,
    threads: Vec<Thread>,
}

impl Cosim {
    pub fn new(world: &Arc<World>) -> Cosim {
        Cosim {
            world: Arc::clone(world),
            shared: Arc::new(Shared { notified: Mutex::new(HashSet::new()), shutdown: Mutex::new(false) }),
            threads: Vec::new(),
        }
    }

    pub fn world(&self) -> &Arc<World> {
        &self.world
    }

    /// Create a host thread. It starts running at the first [`Cosim::run`].
    pub fn spawn(&mut self, name: &str, f: impl FnOnce(&HostCtx) + Send + 'static) {
        let baton = Baton::new();
        let wait = Arc::new(Mutex::new(Wait::Start));
        let result = Arc::new(Mutex::new(None));
        let ctx = HostCtx {
            world: Arc::clone(&self.world),
            shared: Arc::clone(&self.shared),
            baton: Arc::clone(&baton),
            wait: Arc::clone(&wait),
            armed: Arc::new(Mutex::new(HashSet::new())),
        };
        let (b2, w2, r2) = (Arc::clone(&baton), Arc::clone(&wait), Arc::clone(&result));
        let join = std::thread::Builder::new()
            .name(format!("scemi-host-{name}"))
            .spawn(move || {
                b2.wait_for(Turn::Host);
                CURRENT.with(|c| *c.borrow_mut() = Some(ctx.clone()));
                let shut = *ctx.shared.shutdown.lock().unwrap_or_else(|e| e.into_inner());
                let res = if shut { Ok(()) } else { catch_unwind(AssertUnwindSafe(|| f(&ctx))) };
                let out = match res {
                    Ok(()) => Ok(()),
                    Err(p) => match p.downcast::<String>() {
                        Ok(s) => Err(*s),
                        Err(p) => match p.downcast::<&str>() {
                            Ok(s) => Err((*s).to_string()),
                            Err(p) => {
                                let _ = &p;
                                Err("host thread panicked".to_string())
                            }
                        },
                    },
                };
                *r2.lock().unwrap_or_else(|e| e.into_inner()) = Some(out);
                *w2.lock().unwrap_or_else(|e| e.into_inner()) = Wait::Done;
                b2.give(Turn::Sim);
            })
            .expect("spawn host thread");
        self.threads.push(Thread { name: name.to_string(), baton, wait, join: Some(join), result });
    }

    /// Resume every host thread whose wait is satisfied, in spawn order, each until it blocks again or ends; repeat until none
    /// can run. Called by the simulator glue at its service points (never from a host thread). Returns the number of resumes.
    pub fn run(&mut self) -> usize {
        let mut resumes = 0;
        loop {
            let mut progressed = false;
            for t in self.threads.iter() {
                let w = *t.wait.lock().unwrap_or_else(|e| e.into_inner());
                let go = match w {
                    Wait::Start => true,
                    Wait::Done => false,
                    Wait::Pipe(p) => self.shared.notified.lock().unwrap_or_else(|e| e.into_inner()).remove(&p),
                    Wait::Time(t0) => self.world.time() >= t0,
                };
                if go {
                    t.baton.give(Turn::Host);
                    t.baton.wait_for(Turn::Sim);
                    progressed = true;
                    resumes += 1;
                }
            }
            if !progressed {
                return resumes;
            }
        }
    }

    /// Threads still running (blocked in a call).
    pub fn blocked(&self) -> Vec<String> {
        self.threads.iter().filter(|t| *t.wait.lock().unwrap_or_else(|e| e.into_inner()) != Wait::Done).map(|t| t.name.clone()).collect()
    }

    /// Has a host thread ended with a panic (a failed check of the host test)?
    pub fn failed(&self) -> bool {
        self.threads.iter().any(|t| matches!(&*t.result.lock().unwrap_or_else(|e| e.into_inner()), Some(Err(_))))
    }

    /// Have all host threads finished?
    pub fn all_done(&self) -> bool {
        self.blocked().is_empty()
    }

    /// End the co-simulation: join the host threads that have finished and return the failure of each one that ended with a
    /// panic (only visible where panics unwind, i.e. in unit tests; a Carcilator model aborts instead). A host thread that is
    /// still blocked (see [`Cosim::blocked`]) is abandoned: it is never resumed and the process exit ends it.
    pub fn shutdown(&mut self) -> Vec<(String, String)> {
        *self.shared.shutdown.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let mut failures = Vec::new();
        for t in self.threads.iter_mut() {
            let w = *t.wait.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(j) = t.join.take() {
                if w == Wait::Done {
                    let _ = j.join();
                } else {
                    drop(j); // detach
                }
            }
            if let Some(Err(m)) = t.result.lock().unwrap_or_else(|e| e.into_inner()).take() {
                failures.push((t.name.clone(), m));
            }
        }
        failures
    }
}

impl Drop for Cosim {
    fn drop(&mut self) {
        if self.threads.iter().any(|t| t.join.is_some()) {
            let _ = self.shutdown();
        }
    }
}
