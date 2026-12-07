// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The pipe registry ("world"): every HDL pipe endpoint registered by its path, the C-side API of section 5.8.2.1 over it (handles,
//! `try_*` calls, notify callbacks with thresholds, user data, autoflush), the HDL-side calls the simulator glue makes, notification
//! delivery in both directions and the rule checks that sit at the API boundary.
//!
//! Notifications: every transition of Figure 5.11 that carries a notify queues it for the *other* end of the pipe than the caller.
//! A notify to the C side runs the registered callbacks ([`World::dispatch_c`]); a notify to the HDL side sets a flag that the
//! simulator glue turns into the export call `scemi_pipe_hdl_notify_ok_to_receive` / `..._ok_to_send` of 5.8.5.4.1
//! ([`World::take_hdl_notify`]).
//!
//! Callbacks are called with no lock held, so a callback may call the pipe API (5.8.5.1.2: a callback may update the pipe).

use crate::check::PipeChecker;
use crate::pipe::{Dir, Pipe, PipeCfg, Side, Step};
use crate::rules::{PipeRule, Violation, Violations};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// A notify callback body (`scemi_pipe_notify_callback` with its context captured).
pub type NotifyFn = Box<dyn FnMut() + Send>;

/// Handle of a registered pipe (`void *pipe_handle` in the C API; never 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipeHandle(pub usize);

/// Handle of a registered notify callback (`scemi_pipe_notify_callback_handle`; never 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CallbackHandle(pub u64);

/// An error of the C-side API (the rule is also recorded as a violation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiError {
    pub rule: PipeRule,
    pub msg: String,
}

struct Callback {
    id: u64,
    f: Arc<Mutex<NotifyFn>>,
    threshold: usize,
    context: usize,
}

struct Entry {
    path: String,
    pipe: Pipe,
    checker: PipeChecker,
    callbacks: Vec<Callback>,
    /// Handles that were removed or expired (for the clear-callback error of 5.8.5.3.3).
    gone: Vec<u64>,
    user: HashMap<usize, usize>,
    /// Notifies for the C side waiting for [`World::dispatch_c`].
    c_pending: usize,
    /// A notify for the HDL side waiting for the glue.
    hdl_pending: bool,
    started: bool,
}

impl Entry {
    fn c_side(&self) -> Side {
        match self.pipe.dir() {
            Dir::Input => Side::Producer,
            Dir::Output => Side::Consumer,
        }
    }
}

struct Inner {
    pipes: Vec<Entry>,
    by_path: HashMap<String, usize>,
    t_ps: u64,
    viol: Violations,
    next_cb: u64,
    reverse_cb: bool,
}

/// The registry of pipes. One per simulation ([`World::global`] for the C ABI), or one per test.
pub struct World {
    inner: Mutex<Inner>,
}

impl Default for World {
    fn default() -> World {
        World::new()
    }
}

impl World {
    pub fn new() -> World {
        World {
            inner: Mutex::new(Inner {
                pipes: Vec::new(),
                by_path: HashMap::new(),
                t_ps: 0,
                viol: Violations::default(),
                next_cb: 1,
                reverse_cb: false,
            }),
        }
    }

    /// The process wide registry used by the `scemi_pipe_c_*` C functions and the Carcilator glue.
    pub fn global() -> &'static Arc<World> {
        static W: OnceLock<Arc<World>> = OnceLock::new();
        W.get_or_init(|| Arc::new(World::new()))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Simulation time in ps, set by the glue at every entry.
    pub fn set_time(&self, t_ps: u64) {
        self.lock().t_ps = t_ps;
    }
    pub fn time(&self) -> u64 {
        self.lock().t_ps
    }

    pub fn violations(&self) -> Vec<Violation> {
        self.lock().viol.all().to_vec()
    }
    pub fn violation_ids(&self) -> Vec<&'static str> {
        self.lock().viol.ids()
    }
    pub fn take_violations(&self) -> Vec<Violation> {
        self.lock().viol.take()
    }
    pub fn violation_count(&self) -> usize {
        self.lock().viol.len()
    }

    /// Test hook: call eligible callbacks in reverse registration order (the defect of rule `SCEMI-P-CB-ORDER`).
    #[doc(hidden)]
    pub fn set_reverse_callbacks(&self, on: bool) {
        self.lock().reverse_cb = on;
    }

    /// Test hook: make the engine of one pipe commit `fault`.
    #[doc(hidden)]
    pub fn set_fault(&self, h: PipeHandle, fault: Option<crate::pipe::Fault>) {
        if let Some(e) = self.lock().pipes.get_mut(h.0 - 1) {
            e.pipe.set_fault(fault);
        }
    }

    #[track_caller]
    fn report(inner: &mut Inner, rule: PipeRule, who: &str, msg: String) -> ApiError {
        let t = inner.t_ps;
        inner.viol.push(rule, t, who, msg.clone()); // wrapper: the site is the caller of `report`
        ApiError { rule, msg }
    }

    // ---- registration (HDL side, at elaboration)

    /// Register the HDL endpoint `path` (the hierarchical path of the interface instance). Configuration errors (5.8.5.1) are
    /// recorded as violations; the pipe is still created with the nearest legal configuration. Registering a path twice returns
    /// the existing handle.
    pub fn hdl_register(&self, path: &str, cfg: &PipeCfg) -> PipeHandle {
        let mut g = self.lock();
        if let Some(&i) = g.by_path.get(path) {
            return PipeHandle(i + 1);
        }
        for (rule, msg) in cfg.problems() {
            World::report(&mut g, rule, path, msg);
        }
        let pipe = Pipe::new(cfg);
        let checker = PipeChecker::new(path, &pipe);
        let started = false;
        g.pipes.push(Entry {
            path: path.to_string(),
            pipe,
            checker,
            callbacks: Vec::new(),
            gone: Vec::new(),
            user: HashMap::new(),
            c_pending: 0,
            hdl_pending: false,
            started,
        });
        let i = g.pipes.len() - 1;
        g.by_path.insert(path.to_string(), i);
        PipeHandle(i + 1)
    }

    /// The initial notification (5.8.5.2.4): an input pipe empty at simulation start tells its C-side producer it may send.
    /// Called once by the glue after elaboration.
    pub fn start(&self) {
        let mut g = self.lock();
        for e in g.pipes.iter_mut() {
            if !e.started {
                e.started = true;
                if let Some(side) = e.pipe.initial_notify() {
                    if side == e.c_side() {
                        e.c_pending += 1;
                    } else {
                        e.hdl_pending = true;
                    }
                }
            }
        }
    }

    // ---- C side: handles and queries (5.8.3, 5.8.2.1)

    /// `scemi_pipe_c_handle`: bind to the HDL endpoint at `path`.
    pub fn c_handle(&self, path: &str) -> Result<PipeHandle, ApiError> {
        let mut g = self.lock();
        match g.by_path.get(path) {
            Some(&i) => Ok(PipeHandle(i + 1)),
            None => Err(World::report(&mut g, PipeRule::Handle, path, format!("no pipe endpoint at `{path}`"))),
        }
    }

    pub fn paths(&self) -> Vec<String> {
        self.lock().pipes.iter().map(|e| e.path.clone()).collect()
    }

    fn entry<'a>(g: &'a mut Inner, h: PipeHandle, who: &str) -> Result<&'a mut Entry, ApiError> {
        if h.0 == 0 || h.0 > g.pipes.len() {
            return Err(World::report(g, PipeRule::Handle, who, format!("invalid pipe handle {}", h.0)));
        }
        Ok(&mut g.pipes[h.0 - 1])
    }

    pub fn path_of(&self, h: PipeHandle) -> Option<String> {
        self.lock().pipes.get(h.0.wrapping_sub(1)).map(|e| e.path.clone())
    }

    pub fn get_bytes_per_element(&self, h: PipeHandle) -> Result<usize, ApiError> {
        let mut g = self.lock();
        Ok(World::entry(&mut g, h, "scemi_pipe_get_bytes_per_element")?.pipe.bytes_per_element())
    }
    /// 1 for an input pipe, 0 for an output pipe.
    pub fn get_direction(&self, h: PipeHandle) -> Result<bool, ApiError> {
        let mut g = self.lock();
        Ok(World::entry(&mut g, h, "scemi_pipe_get_direction")?.pipe.dir() == Dir::Input)
    }
    /// `scemi_pipe_get_depth`: the buffer depth in elements (BUFFER_MAX_ELEMENTS).
    pub fn get_depth(&self, h: PipeHandle) -> Result<usize, ApiError> {
        let mut g = self.lock();
        Ok(World::entry(&mut g, h, "scemi_pipe_get_depth")?.pipe.capacity())
    }
    /// `scemi_pipe_set_eom_auto_flush`: returns the previous setting.
    pub fn set_eom_auto_flush(&self, h: PipeHandle, on: bool) -> Result<bool, ApiError> {
        let mut g = self.lock();
        Ok(World::entry(&mut g, h, "scemi_pipe_set_eom_auto_flush")?.pipe.set_autoflush(on))
    }

    /// The current eom autoflush setting.
    pub fn eom_auto_flush(&self, h: PipeHandle) -> bool {
        self.lock().pipes.get(h.0.wrapping_sub(1)).is_some_and(|e| e.pipe.autoflush())
    }

    pub fn put_user_data(&self, h: PipeHandle, key: usize, data: usize) -> Result<(), ApiError> {
        let mut g = self.lock();
        if data == 0 {
            return Err(World::report(&mut g, PipeRule::UserData, "scemi_pipe_put_user_data", "user_data is NULL".into()));
        }
        if h.0 == 0 || h.0 > g.pipes.len() {
            return Err(World::report(&mut g, PipeRule::UserData, "scemi_pipe_put_user_data", format!("invalid pipe handle {}", h.0)));
        }
        g.pipes[h.0 - 1].user.insert(key, data);
        Ok(())
    }
    /// 0 for an invalid handle or an unknown key.
    pub fn get_user_data(&self, h: PipeHandle, key: usize) -> usize {
        let mut g = self.lock();
        g.pipes.get_mut(h.0.wrapping_sub(1)).and_then(|e| e.user.get(&key).copied()).unwrap_or(0)
    }

    // ---- C side: notify callbacks (5.8.5.3.3)

    /// `scemi_pipe_set_notify_callback`. `threshold == 0`: persistent, called at every notify of the pipe; `> 0`: one-time, called
    /// when the pipe has room for (input) or holds (output, or flushed) at least `threshold` elements.
    pub fn set_notify_callback(&self, h: PipeHandle, f: NotifyFn, threshold: usize, context: usize) -> Result<CallbackHandle, ApiError> {
        let mut g = self.lock();
        let id = g.next_cb;
        g.next_cb += 1;
        let e = World::entry(&mut g, h, "scemi_pipe_set_notify_callback")?;
        e.callbacks.push(Callback { id, f: Arc::new(Mutex::new(f)), threshold, context });
        Ok(CallbackHandle(id))
    }

    /// `scemi_pipe_clear_notify_callback`.
    pub fn clear_notify_callback(&self, cb: CallbackHandle) -> Result<(), ApiError> {
        let mut g = self.lock();
        for e in g.pipes.iter_mut() {
            if let Some(p) = e.callbacks.iter().position(|c| c.id == cb.0) {
                e.callbacks.remove(p);
                e.gone.push(cb.0);
                return Ok(());
            }
        }
        let known_gone = g.pipes.iter().any(|e| e.gone.contains(&cb.0));
        let msg = if known_gone { format!("callback {} was already removed or has expired", cb.0) } else { format!("{} is not a callback handle", cb.0) };
        Err(World::report(&mut g, PipeRule::CbClear, "scemi_pipe_clear_notify_callback", msg))
    }

    /// `scemi_pipe_get_notify_context`: 0 when the handle is not live.
    pub fn get_notify_context(&self, cb: CallbackHandle) -> usize {
        let g = self.lock();
        g.pipes.iter().flat_map(|e| e.callbacks.iter()).find(|c| c.id == cb.0).map(|c| c.context).unwrap_or(0)
    }

    // ---- C side: transfers (5.8.5.3.1, 5.8.5.3.2)

    fn c_check_dir(e: &Entry, want: Dir, what: &str) -> Option<String> {
        (e.pipe.dir() != want).then(|| format!("{what} on the {:?} pipe `{}`", e.pipe.dir(), e.path))
    }

    fn arg_check(e: &Entry, byte_offset: usize, n: usize, len: usize, what: &str) -> Option<String> {
        if n == 0 {
            return Some(format!("{what} with num_elements 0 on `{}`", e.path));
        }
        let need = byte_offset + n * e.pipe.bytes_per_element();
        (need > len).then(|| format!("{what} needs {need} bytes of data but the buffer holds {len}"))
    }

    /// `scemi_pipe_c_try_send(_bytes)`: `data` is the whole user buffer, `byte_offset` the start of the elements.
    pub fn c_try_send(&self, h: PipeHandle, byte_offset: usize, n: usize, data: &[u8], eom: bool) -> Result<usize, ApiError> {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::entry(&mut g, h, "scemi_pipe_c_try_send")?;
        if let Some(m) = World::c_check_dir(e, Dir::Input, "scemi_pipe_c_try_send") {
            return Err(World::report(&mut g, PipeRule::Dir, "scemi_pipe_c_try_send", m));
        }
        let e = &mut g.pipes[h.0 - 1];
        if let Some(m) = World::arg_check(e, byte_offset, n, data.len(), "scemi_pipe_c_try_send") {
            let who = e.path.clone();
            return Err(World::report(&mut g, PipeRule::ArgCount, &who, m));
        }
        let sent = e.pipe.try_send(byte_offset, n, data, eom);
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        Ok(sent)
    }

    /// `scemi_pipe_c_try_receive(_bytes)`: fills `out` from `byte_offset`; returns `(elements, eom)`.
    pub fn c_try_receive(&self, h: PipeHandle, byte_offset: usize, n: usize, out: &mut [u8]) -> Result<(usize, bool), ApiError> {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::entry(&mut g, h, "scemi_pipe_c_try_receive")?;
        if let Some(m) = World::c_check_dir(e, Dir::Output, "scemi_pipe_c_try_receive") {
            return Err(World::report(&mut g, PipeRule::Dir, "scemi_pipe_c_try_receive", m));
        }
        let e = &mut g.pipes[h.0 - 1];
        if let Some(m) = World::arg_check(e, byte_offset, n, out.len(), "scemi_pipe_c_try_receive") {
            let who = e.path.clone();
            return Err(World::report(&mut g, PipeRule::ArgCount, &who, m));
        }
        let r = e.pipe.try_receive(byte_offset, n, out);
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        Ok(r)
    }

    /// `scemi_pipe_c_try_flush`.
    pub fn c_try_flush(&self, h: PipeHandle) -> Result<bool, ApiError> {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::entry(&mut g, h, "scemi_pipe_c_try_flush")?;
        if let Some(m) = World::c_check_dir(e, Dir::Input, "scemi_pipe_c_try_flush") {
            return Err(World::report(&mut g, PipeRule::Dir, "scemi_pipe_c_try_flush", m));
        }
        let e = &mut g.pipes[h.0 - 1];
        let r = e.pipe.try_flush();
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        Ok(r)
    }

    /// `scemi_pipe_c_can_send`.
    pub fn c_can_send(&self, h: PipeHandle) -> Result<usize, ApiError> {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::entry(&mut g, h, "scemi_pipe_c_can_send")?;
        if let Some(m) = World::c_check_dir(e, Dir::Input, "scemi_pipe_c_can_send") {
            return Err(World::report(&mut g, PipeRule::Dir, "scemi_pipe_c_can_send", m));
        }
        let e = &mut g.pipes[h.0 - 1];
        let r = e.pipe.can_send();
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        Ok(r)
    }

    /// `scemi_pipe_c_can_receive`.
    pub fn c_can_receive(&self, h: PipeHandle) -> Result<usize, ApiError> {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::entry(&mut g, h, "scemi_pipe_c_can_receive")?;
        if let Some(m) = World::c_check_dir(e, Dir::Output, "scemi_pipe_c_can_receive") {
            return Err(World::report(&mut g, PipeRule::Dir, "scemi_pipe_c_can_receive", m));
        }
        let e = &mut g.pipes[h.0 - 1];
        let r = e.pipe.can_receive();
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        Ok(r)
    }

    /// `scemi_pipe_c_in_flush_state`.
    pub fn c_in_flush_state(&self, h: PipeHandle) -> Result<bool, ApiError> {
        let mut g = self.lock();
        Ok(World::entry(&mut g, h, "scemi_pipe_c_in_flush_state")?.pipe.in_flush_state())
    }

    // ---- HDL side (called by the simulator glue)

    fn hdl_entry(g: &mut Inner, h: PipeHandle) -> &mut Entry {
        &mut g.pipes[h.0 - 1]
    }

    /// Argument checks of an HDL-side transfer: PAYLOAD_MAX_ELEMENTS (5.8.5.4) and, for the blocking calls, the sync_control of
    /// 5.8.5.4.1. Returns false when the call must not be performed.
    pub fn hdl_check_call(&self, h: PipeHandle, n: usize, sync_control: Option<i32>) -> bool {
        let mut g = self.lock();
        let (path, pmax, clocked) = {
            let e = World::hdl_entry(&mut g, h);
            (e.path.clone(), e.pipe.payload_max_elements(), e.pipe.clocked())
        };
        let mut ok = true;
        if crate::mutation::off("hdl_payload", n as i64) > pmax as i64 {
            World::report(&mut g, PipeRule::HdlPayload, &path, format!("num_elements {n} > PAYLOAD_MAX_ELEMENTS {pmax}"));
            ok = false;
        }
        if crate::mutation::off("hdl_zero", n as i64) == 0 {
            World::report(&mut g, PipeRule::ArgCount, &path, "HDL-side call with num_elements 0".into());
            ok = false;
        }
        if let Some(sc) = sync_control
            && sc > 0
            && !clocked
        {
            World::report(&mut g, PipeRule::HdlSync, &path, format!("sync_control {sc} on a pipe with IS_CLOCKED_INTF == 0"));
        }
        ok
    }

    /// HDL-side `try_send` on an output pipe. `data` holds `n * bytes_per_element` bytes from `byte_offset`.
    pub fn hdl_try_send(&self, h: PipeHandle, byte_offset: usize, n: usize, data: &[u8], eom: bool) -> usize {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::hdl_entry(&mut g, h);
        let r = e.pipe.try_send(byte_offset, n, data, eom);
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        r
    }

    /// HDL-side `try_receive` on an input pipe.
    pub fn hdl_try_receive(&self, h: PipeHandle, byte_offset: usize, n: usize, out: &mut [u8]) -> (usize, bool) {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::hdl_entry(&mut g, h);
        let r = e.pipe.try_receive(byte_offset, n, out);
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        r
    }

    /// HDL-side `try_flush` on an output pipe.
    pub fn hdl_try_flush(&self, h: PipeHandle) -> bool {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::hdl_entry(&mut g, h);
        let r = e.pipe.try_flush();
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        r
    }

    pub fn hdl_can_send(&self, h: PipeHandle) -> usize {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::hdl_entry(&mut g, h);
        let r = e.pipe.can_send();
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        r
    }

    pub fn hdl_can_receive(&self, h: PipeHandle) -> usize {
        let mut g = self.lock();
        let t = g.t_ps;
        let e = World::hdl_entry(&mut g, h);
        let r = e.pipe.can_receive();
        let mut v = Violations::default();
        World::post(e, t, &mut v);
        g.viol_extend(v);
        r
    }

    pub fn hdl_in_flush_state(&self, h: PipeHandle) -> bool {
        let mut g = self.lock();
        World::hdl_entry(&mut g, h).pipe.in_flush_state()
    }

    /// Is the pipe clocked (`IS_CLOCKED_INTF`)? A clocked pipe runs C callbacks in the call chain of the HDL call (5.8.5.1.2).
    pub fn is_clocked(&self, h: PipeHandle) -> bool {
        let mut g = self.lock();
        World::hdl_entry(&mut g, h).pipe.clocked()
    }

    /// A notify for the HDL side was raised since the last call (the glue then calls the export that triggers the ok-to-send or
    /// ok-to-receive event of the interface).
    pub fn take_hdl_notify(&self, h: PipeHandle) -> bool {
        let mut g = self.lock();
        std::mem::take(&mut World::hdl_entry(&mut g, h).hdl_pending)
    }

    /// Does any pipe have a notify queued for the C side?
    pub fn c_notify_pending(&self) -> bool {
        self.lock().pipes.iter().any(|e| e.c_pending > 0)
    }

    /// Call the C-side callbacks for the queued notifies of pipe `h` (and of any pipe that a callback leaves with queued notifies
    /// is picked up by the next call). Callbacks run with no lock held and in registration order (5.8.5.3.3).
    pub fn dispatch_c(&self, h: PipeHandle) {
        loop {
            let (todo, reverse) = {
                let mut g = self.lock();
                let reverse = g.reverse_cb;
                let e = World::hdl_entry(&mut g, h);
                let notified = e.c_pending > 0;
                e.c_pending = 0;
                let (input, can_send, can_recv, flushed) = (e.pipe.dir() == Dir::Input, e.pipe.peek_can_send(), e.pipe.peek_can_receive(), e.pipe.in_flush_state());
                let mut todo: Vec<(u64, Arc<Mutex<NotifyFn>>, bool)> = Vec::new();
                for c in e.callbacks.iter() {
                    let fire = if c.threshold == 0 {
                        notified
                    } else if input {
                        can_send >= c.threshold
                    } else {
                        can_recv >= c.threshold || flushed
                    };
                    if fire {
                        todo.push((c.id, Arc::clone(&c.f), c.threshold > 0));
                    }
                }
                for (id, _, one_time) in todo.iter() {
                    if *one_time {
                        e.callbacks.retain(|c| c.id != *id);
                        e.gone.push(*id);
                    }
                }
                (todo, reverse)
            };
            if todo.is_empty() {
                return;
            }
            let mut order: Vec<usize> = (0..todo.len()).collect();
            if reverse {
                order.reverse();
            }
            let mut last = 0u64;
            let mut bad = false;
            for i in order {
                let (id, f, _) = &todo[i];
                if *id < last {
                    bad = true;
                }
                last = *id;
                (f.lock().unwrap_or_else(|e| e.into_inner()))();
            }
            if bad {
                let mut g = self.lock();
                let path = g.pipes[h.0 - 1].path.clone();
                World::report(&mut g, PipeRule::CbOrder, &path, "eligible callbacks were called out of registration order".into());
            }
            // a callback can have queued another notify; loop until quiescent
            let again = self.lock().pipes[h.0 - 1].c_pending > 0;
            if !again {
                return;
            }
        }
    }

    /// Check the shadow of every pipe at the end of a run (the autoflush that never came).
    pub fn finish(&self) {
        let mut g = self.lock();
        let t = g.t_ps;
        let mut v = Violations::default();
        for e in g.pipes.iter_mut() {
            e.checker.finish(t, &mut v);
        }
        g.viol_extend(v);
    }

    /// `(elements in the pipe, state)` per registered pipe, for reports.
    pub fn snapshot(&self) -> Vec<(String, usize, crate::pipe::State)> {
        self.lock().pipes.iter().map(|e| (e.path.clone(), e.pipe.count(), e.pipe.state())).collect()
    }

    /// Drain the steps of `e`, run the checker on them and queue the notifies.
    fn post(e: &mut Entry, t: u64, v: &mut Violations) {
        let steps: Vec<Step> = e.pipe.drain_log();
        let c_side = e.c_side();
        for s in steps.iter() {
            e.checker.observe(s, t, v);
            if let Some(side) = s.notify {
                if side == c_side {
                    e.c_pending += 1;
                } else {
                    e.hdl_pending = true;
                }
            }
        }
    }
}

impl Inner {
    fn viol_extend(&mut self, mut v: Violations) {
        for x in v.take() {
            self.viol.push(x.rule, x.t, &x.who, x.msg);
        }
    }
}
