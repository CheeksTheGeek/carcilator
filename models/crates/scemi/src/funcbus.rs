// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host side of the function-based interface (5.6, 4.7, 4.10): calls from the C side to exported HDL functions, the handlers of
//! imported HDL functions, the scope utilities, and the call chain checker, over one [`FuncBus`].
//!
//! Where the simulator's DPI allows it the C side calls an exported function directly ("outside a context import chain", the
//! extension of 4.10). Carcilator offers exports only inside a context import that runs in the exporting scope (see
//! `docs/ref/scemi/README.md`), so a host thread's call is queued and executed by the next run of the *poll* import of that scope
//! (`svc_poll`, called by the transactor at each clock edge): [`FuncBus::call_export`] blocks the host thread until the HDL side
//! has run it and returns its result. The chain a call takes is then `svc_poll` (import) -> the export, the two levels of 5.6.2.3.
//!
//! The simulator glue supplies an [`Exports`] implementation (for Carcilator the `cx.<export>()` methods of the import being run).

use crate::func::{CallTracker, Kind, Scope, ScopeTable};
use crate::host::HostCtx;
use crate::rules::{Violation, Violations};
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard};

/// A value passed through a DPI call (the types of Table 5.3, widths as the SystemVerilog types give them).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    Bit(bool),
    U8(u8),
    U16(u16),
    U32(u32),
    U64(u64),
    I32(i32),
    I64(i64),
    /// A packed vector or struct wider than 64 bits, 32 bit words, word 0 = bits 31..0.
    Words(Vec<u32>),
    Str(String),
}

impl Val {
    pub fn as_u32(&self) -> u32 {
        match self {
            Val::Bit(b) => u32::from(*b),
            Val::U8(v) => u32::from(*v),
            Val::U16(v) => u32::from(*v),
            Val::U32(v) => *v,
            Val::U64(v) => *v as u32,
            Val::I32(v) => *v as u32,
            Val::I64(v) => *v as u32,
            Val::Words(w) => w.first().copied().unwrap_or(0),
            Val::Str(_) => 0,
        }
    }
    pub fn as_bool(&self) -> bool {
        self.as_u32() != 0
    }
}

/// The exported functions of the scope the glue is running in.
pub trait Exports {
    /// Call the exported function `name` with `args`; returns its result (`None` for a void function).
    fn call(&mut self, name: &str, args: &[Val]) -> Option<Val>;
}

type Handler = Box<dyn FnMut(&str, &[Val], &mut dyn Exports) -> Option<Val> + Send>;

struct Pending {
    id: u64,
    scope: String,
    name: String,
    args: Vec<Val>,
}

struct Inner {
    queue: VecDeque<Pending>,
    done: HashMap<u64, Option<Val>>,
    next_id: u64,
    t_ps: u64,
}

/// The function-based interface host side: one per simulation ([`FuncBus::global`]) or per test.
pub struct FuncBus {
    inner: Mutex<Inner>,
    handlers: Mutex<HashMap<String, Handler>>,
    scopes: Mutex<ScopeTable>,
    tracker: Mutex<CallTracker>,
    extra: Mutex<Violations>,
}

static GLOBAL: Mutex<Option<Arc<FuncBus>>> = Mutex::new(None);

impl Default for FuncBus {
    fn default() -> Self {
        FuncBus::new()
    }
}

fn lk<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FuncBus {
    pub fn new() -> FuncBus {
        FuncBus {
            inner: Mutex::new(Inner { queue: VecDeque::new(), done: HashMap::new(), next_id: 1, t_ps: 0 }),
            handlers: Mutex::new(HashMap::new()),
            scopes: Mutex::new(ScopeTable::new()),
            tracker: Mutex::new(CallTracker::new()),
            extra: Mutex::new(Violations::default()),
        }
    }
    pub fn global() -> Arc<FuncBus> {
        Arc::clone(lk(&GLOBAL).get_or_insert_with(|| Arc::new(FuncBus::new())))
    }

    /// Simulation time of the glue's current entry (ps).
    pub fn set_time(&self, t_ps: u64) {
        lk(&self.inner).t_ps = t_ps;
        lk(&self.scopes).set_time(t_ps);
    }
    fn time(&self) -> u64 {
        lk(&self.inner).t_ps
    }

    // ---- scopes (5.6.2.4)

    /// A scope appears (the HDL side's registration import runs in it, during elaboration).
    pub fn define_scope(&self, name: &str) -> Scope {
        lk(&self.scopes).define(name)
    }
    /// Design elaboration is complete: the scope functions are usable.
    pub fn elaboration_done(&self) {
        lk(&self.scopes).elaboration_done();
    }
    /// `svGetScopeFromName`.
    pub fn scope_from_name(&self, name: &str) -> Option<Scope> {
        lk(&self.scopes).get_scope_from_name(name)
    }
    /// `svGetNameFromScope`.
    pub fn name_from_scope(&self, s: Scope) -> Option<String> {
        lk(&self.scopes).get_name_from_scope(s).map(str::to_string)
    }
    /// `svPutUserData`.
    pub fn put_user_data<T: Any + Send>(&self, s: Scope, key: usize, data: T) {
        lk(&self.scopes).put_user_data(s, key, data);
    }
    /// `svGetUserData`, with the data used inside `f`.
    pub fn with_user_data<T: Any + Send, R>(&self, s: Scope, key: usize, f: impl FnOnce(&mut T) -> R) -> Option<R> {
        lk(&self.scopes).get_user_data::<T>(s, key).map(f)
    }

    // ---- HDL imports (HDL -> C)

    /// Register the C implementation of the imported HDL function `name`. The handler gets the calling scope's name, the
    /// arguments, and the exports of that scope (to call from inside the import, the second level of 5.6.2.3).
    pub fn register_import(&self, name: &str, h: impl FnMut(&str, &[Val], &mut dyn Exports) -> Option<Val> + Send + 'static) {
        lk(&self.handlers).insert(name.to_string(), Box::new(h));
    }
    /// The glue calls this when the HDL calls the import `name` in `scope`.
    pub fn import_call(&self, scope: &str, name: &str, args: &[Val], ex: &mut dyn Exports) -> Option<Val> {
        let t = self.time();
        lk(&self.tracker).enter_import(name, Kind::Function, true, t);
        let h = lk(&self.handlers).remove(name);
        let r = match h {
            Some(mut h) => {
                let r = h(scope, args, ex);
                lk(&self.handlers).insert(name.to_string(), h);
                r
            }
            None => None,
        };
        lk(&self.tracker).exit_import(t);
        r
    }

    // ---- HDL exports (C -> HDL)

    /// Host thread: call the exported function `name` of `scope` and wait for the result. The call runs at the next poll of the
    /// scope (one clock edge later at the earliest).
    pub fn call_export(&self, ctx: &HostCtx, scope: &str, name: &str, args: Vec<Val>) -> Option<Val> {
        let id = {
            let mut g = lk(&self.inner);
            let id = g.next_id;
            g.next_id += 1;
            g.queue.push_back(Pending { id, scope: scope.to_string(), name: name.to_string(), args });
            id
        };
        loop {
            if let Some(r) = lk(&self.inner).done.remove(&id) {
                return r;
            }
            ctx.sleep_ps(1);
        }
    }
    /// Call an exported *task* from the C side outside a context import chain: 5.6.2.1 does not allow it (rule SCEMI-F-TASK-CTX);
    /// Carcilator cannot run one either. The call is recorded as a violation by the call tracker and not made.
    pub fn call_export_task(&self, scope: &str, name: &str) {
        let t = self.time();
        lk(&self.tracker).enter_export(name, Kind::Task, t);
        lk(&self.tracker).exit_export();
        let _ = scope;
    }

    /// The glue calls this from the poll import of `scope` at every edge: run the host's queued calls for that scope.
    pub fn poll(&self, scope: &str, t_ps: u64, ex: &mut dyn Exports) {
        self.set_time(t_ps);
        lk(&self.tracker).enter_import("svc_poll", Kind::Function, true, t_ps);
        loop {
            let call = {
                let mut g = lk(&self.inner);
                match g.queue.iter().position(|p| p.scope == scope) {
                    Some(i) => g.queue.remove(i),
                    None => None,
                }
            };
            let Some(c) = call else { break };
            lk(&self.tracker).enter_export(&c.name, Kind::Function, t_ps);
            let r = ex.call(&c.name, &c.args);
            lk(&self.tracker).exit_export();
            lk(&self.inner).done.insert(c.id, r);
        }
        lk(&self.tracker).exit_import(t_ps);
    }

    /// Are calls still queued?
    pub fn pending(&self) -> usize {
        lk(&self.inner).queue.len()
    }

    // ---- violations

    pub fn take_violations(&self) -> Vec<Violation> {
        let mut v = lk(&self.scopes).take_violations();
        v.extend(lk(&self.tracker).take_violations());
        v.extend(lk(&self.extra).take());
        v
    }
}

/// An `Arc` wrapper so a `Handler` closure can share the bus.
pub type SharedBus = Arc<FuncBus>;
