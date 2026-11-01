// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The bridge between Verilator's own C++ VPI tests and a native Rust model.
//!
//! Many `t_vpi_*` tests are one C++ file: VPI callbacks plus a hand-written `main()` that builds the
//! model (`VerilatedContext`, `new Vt_x{contextp, ""}`), drives it (`topp->clk = ..;
//! topp->eval();`) and calls `VerilatedVpi::callValueCbs()` between steps. The model stays Rust:
//! the generated testbench calls [`run`], which publishes the model to this module and runs the
//! test's `main` (compiled against the headers in `include/`, which forward every call to the
//! `carc_shim_*` functions below). Nothing here is part of the model API; it exists so that the
//! test sources, which are foreign C++, run unmodified.
//!
//! Verilator read: `include/verilated.h` (`VerilatedContext`, `VerilatedModel`),
//! `include/verilated_vpi.h` (`VerilatedVpi::callCbs`, `callValueCbs`, `cbNextDeadline`,
//! `callTimedCbs`), `src/V3EmitCModel.cpp` (the `eval`/`eval_step`/`final` entry points).
//! Departure: one model and one context per process (every test has exactly one).
#![allow(clippy::not_unsafe_ptr_arg_deref)]

use crate::core;
use carcilator_rt::FileLine;
use carcilator_rt::model::{ContextRef, PortAccess, VerilatedModel};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char};

/// What the C++ view needs of a model, object safe.
pub trait ShimModel {
    /// `eval_step()`.
    fn eval_step(&mut self);
    /// `eval_end_step()`.
    fn eval_end_step(&mut self);
    /// `final()`.
    fn final_(&mut self);
    /// `eventsPending()`.
    fn events_pending(&self) -> bool;
    /// `nextTimeSlot()`.
    fn next_time_slot(&self) -> u64;
    /// Limbs of port `name`.
    fn port_get(&self, name: &str) -> Option<Vec<u64>>;
    /// Set port `name` from limbs; false if there is no such port.
    fn port_set(&mut self, name: &str, v: &[u64]) -> bool;
    /// The model's context.
    fn ctx(&self) -> ContextRef;
}

impl<M: VerilatedModel + PortAccess> ShimModel for M {
    fn eval_step(&mut self) {
        VerilatedModel::eval_step(self);
    }
    fn eval_end_step(&mut self) {
        VerilatedModel::eval_end_step(self);
    }
    fn final_(&mut self) {
        VerilatedModel::final_(self);
    }
    fn events_pending(&self) -> bool {
        VerilatedModel::events_pending(self)
    }
    fn next_time_slot(&self) -> u64 {
        VerilatedModel::next_time_slot(self)
    }
    fn port_get(&self, name: &str) -> Option<Vec<u64>> {
        PortAccess::port(self, name).map(<[u64]>::to_vec)
    }
    fn port_set(&mut self, name: &str, v: &[u64]) -> bool {
        let Some(bits) = PortAccess::port_width(self, name) else {
            return false;
        };
        let Some(dst) = PortAccess::port_mut(self, name) else {
            return false;
        };
        for (i, d) in dst.iter_mut().enumerate() {
            *d = v.get(i).copied().unwrap_or(0);
        }
        carcilator_rt::model::mask_to_width(dst, bits);
        true
    }
    fn ctx(&self) -> ContextRef {
        VerilatedModel::context(self).clone()
    }
}

thread_local! {
    static MODEL: Cell<Option<*mut (dyn ShimModel + 'static)>> = const { Cell::new(None) };
    static CTX: RefCell<Option<ContextRef>> = const { RefCell::new(None) };
    static EVAL_NEEDED: Cell<bool> = const { Cell::new(false) };
}

type CxxMain = unsafe extern "C" fn(i32, *const *const c_char) -> i32;

/// Run the test's C++ `main` against `top`; returns its exit status.
pub fn run<M: VerilatedModel + PortAccess + 'static>(top: &mut M, cxx_main: CxxMain) -> i32 {
    crate::init();
    std::hint::black_box(crate::force_link());
    let ctx = VerilatedModel::context(top).clone();
    carcilator_dpi::set_thread_context(Some(ctx.clone()));
    CTX.with(|c| *c.borrow_mut() = Some(ctx));
    let access = VerilatedModel::vpi_access(top);
    let p: *mut dyn ShimModel = top;
    MODEL.with(|m| m.set(Some(p)));
    let args: Vec<std::ffi::CString> = std::env::args()
        .map(|a| std::ffi::CString::new(a).unwrap_or_default())
        .collect();
    let mut argv: Vec<*const c_char> = args.iter().map(|a| a.as_ptr()).collect();
    argv.push(std::ptr::null());
    let call = || {
        // SAFETY: the test's `main` (renamed), called once with a NULL-terminated argv.
        unsafe { cxx_main(args.len() as i32, argv.as_ptr()) }
    };
    let code = match access {
        Some(a) => carcilator_rt::native::vpi::with_access(a, call),
        None => call(),
    };
    MODEL.with(|m| m.set(None));
    code
}

fn model<R>(f: impl FnOnce(&mut dyn ShimModel) -> R) -> Option<R> {
    let p = MODEL.with(Cell::get)?;
    // SAFETY: set by `run` from a live `&mut` for the duration of the C++ `main`, on this thread.
    Some(f(unsafe { &mut *p }))
}

fn ctx_ref() -> Option<ContextRef> {
    CTX.with(|c| c.borrow().clone())
}

fn name_of(p: *const c_char) -> String {
    // SAFETY: a NUL-terminated name from the generated C++ view.
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

// ----- the model -----

/// `Vtop::eval_step`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_eval_step() {
    model(|m| m.eval_step());
}

/// `Vtop::eval_end_step`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_eval_end_step() {
    model(|m| m.eval_end_step());
}

/// `Vtop::eval`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_eval() {
    model(|m| {
        m.eval_step();
        m.eval_end_step();
    });
}

/// `Vtop::final`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_final() {
    model(|m| m.final_());
}

/// `Vtop::eventsPending`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_events_pending() -> i32 {
    model(|m| i32::from(m.events_pending())).unwrap_or(0)
}

/// `Vtop::nextTimeSlot`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_next_time_slot() -> u64 {
    model(|m| m.next_time_slot()).unwrap_or(u64::MAX)
}

/// Read port `name` into `out[0..n]` (limbs); returns the port's limb count (0: no such port).
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_port_get(name: *const c_char, out: *mut u64, n: usize) -> usize {
    let Some(Some(v)) = model(|m| m.port_get(&name_of(name))) else {
        return 0;
    };
    for i in 0..n {
        // SAFETY: the caller passes room for `n` limbs.
        unsafe { *out.add(i) = v.get(i).copied().unwrap_or(0) };
    }
    v.len()
}

/// Write port `name` from `v[0..n]`; the port is masked to its width.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_port_set(name: *const c_char, v: *const u64, n: usize) -> i32 {
    // SAFETY: the caller passes `n` readable limbs.
    let s = unsafe { std::slice::from_raw_parts(v, n) };
    i32::from(model(|m| m.port_set(&name_of(name), s)).unwrap_or(false))
}

// ----- the context -----

/// `VerilatedContext::time()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_time() -> u64 {
    ctx_ref().map_or(0, |c| c.time())
}

/// `VerilatedContext::time(t)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_time(t: u64) {
    if let Some(c) = ctx_ref() {
        c.set_time(t);
    }
}

/// `VerilatedContext::timeInc(add)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_time_inc(add: u64) {
    if let Some(c) = ctx_ref() {
        c.time_inc(add);
    }
}

/// `VerilatedContext::gotFinish()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_got_finish() -> i32 {
    ctx_ref().map_or(0, |c| i32::from(c.got_finish()))
}

/// `VerilatedContext::gotFinish(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_got_finish(f: i32) {
    if let Some(c) = ctx_ref() {
        c.set_got_finish(f != 0);
    }
}

/// `VerilatedContext::gotError()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_got_error() -> i32 {
    ctx_ref().map_or(0, |c| i32::from(c.got_error()))
}

/// `Verilated::fatalOnVpiError(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_fatal_on_vpi_error(f: i32) {
    core::set_fatal_on_error(f != 0);
}

/// `VerilatedContext::timeunit()` (power of ten).
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_timeunit() -> i32 {
    ctx_ref().map_or(0, |c| c.timeunit())
}

/// `VerilatedContext::timeprecision()` (power of ten).
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_timeprecision() -> i32 {
    ctx_ref().map_or(0, |c| c.timeprecision())
}

/// `vl_fatal(file, line, hier, msg)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_fatal(file: *const c_char, line: i32, msg: *const c_char) {
    core::fatal(&name_of(file), line, &name_of(msg));
}

/// `vl_stop(file, line, hier)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_stop(file: *const c_char, line: i32) {
    let f = name_of(file);
    core::with_ctx(|c| c.stop(FileLine::new(&f, line)));
}

// ----- VerilatedVpi -----

/// `VerilatedVpi::callCbs(reason)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_call_cbs(reason: u32) -> i32 {
    i32::from(core::call_cbs(reason as i32))
}

/// `VerilatedVpi::callValueCbs()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_call_value_cbs() -> i32 {
    i32::from(core::call_value_cbs())
}

/// `VerilatedVpi::cbNextDeadline()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_cb_next_deadline() -> u64 {
    core::cb_next_deadline()
}

/// `VerilatedVpi::callTimedCbs()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_call_timed_cbs() {
    core::call_timed_cbs();
}

/// `VerilatedVpi::hasCbs(reason)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_has_cbs(reason: u32) -> i32 {
    i32::from(core::has_cbs(reason as i32))
}

/// `VerilatedVpi::doInertialPuts()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_do_inertial_puts() {
    crate::api::do_inertial_puts();
}

/// `VerilatedVpi::evalNeeded()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_eval_needed() -> i32 {
    i32::from(EVAL_NEEDED.with(Cell::get))
}

/// `VerilatedVpi::clearEvalNeeded()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_clear_eval_needed() {
    EVAL_NEEDED.with(|c| c.set(false));
}

/// A `vpi_put_value` changed the model: it needs an `eval` (`VerilatedVpiImp::evalNeeded`).
pub fn set_eval_needed() {
    EVAL_NEEDED.with(|c| c.set(true));
}

/// Addresses to keep the exported shim functions linked.
pub fn anchors() -> Vec<usize> {
    vec![
        carc_shim_eval_step as *const () as usize,
        carc_shim_eval_end_step as *const () as usize,
        carc_shim_eval as *const () as usize,
        carc_shim_final as *const () as usize,
        carc_shim_events_pending as *const () as usize,
        carc_shim_next_time_slot as *const () as usize,
        carc_shim_port_get as *const () as usize,
        carc_shim_port_set as *const () as usize,
        carc_shim_time as *const () as usize,
        carc_shim_set_time as *const () as usize,
        carc_shim_time_inc as *const () as usize,
        carc_shim_got_finish as *const () as usize,
        carc_shim_set_got_finish as *const () as usize,
        carc_shim_got_error as *const () as usize,
        carc_shim_fatal_on_vpi_error as *const () as usize,
        carc_shim_timeunit as *const () as usize,
        carc_shim_timeprecision as *const () as usize,
        carc_shim_fatal as *const () as usize,
        carc_shim_stop as *const () as usize,
        carc_shim_vpi_call_cbs as *const () as usize,
        carc_shim_vpi_call_value_cbs as *const () as usize,
        carc_shim_vpi_cb_next_deadline as *const () as usize,
        carc_shim_vpi_call_timed_cbs as *const () as usize,
        carc_shim_vpi_has_cbs as *const () as usize,
        carc_shim_vpi_eval_needed as *const () as usize,
        carc_shim_vpi_do_inertial_puts as *const () as usize,
        carc_shim_vpi_clear_eval_needed as *const () as usize,
    ]
}
