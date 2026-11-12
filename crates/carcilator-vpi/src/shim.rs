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
use carcilator_rt::model::{TraceFile, TraceOptions};
use carcilator_trace::{fst::FstWriter, saif::SaifWriter, vcd::VcdWriter};
use std::cell::{Cell, RefCell};
use std::ffi::{CStr, c_char};
use std::fs::File;
use std::io::BufWriter;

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
    /// `trace(tfp, levels); tfp->open(path)`: [`TraceFile`] of the format `kind` (0 VCD, 1 FST,
    /// 2 SAIF) with the settings made before `open`.
    fn trace_open(&mut self, kind: i32, path: &str, opts: &TraceOptions) -> std::io::Result<Sess>;
    /// `tfp->dump(time)`.
    fn trace_dump(&mut self, s: &mut Sess, time: u64);
}

/// An open waveform (`VerilatedVcdC`, `VerilatedFstC`, `VerilatedSaifC`): the Rust API's
/// [`TraceFile`] per file format.
pub enum Sess {
    /// `.vcd`.
    Vcd(Box<TraceFile<VcdWriter<BufWriter<File>>>>),
    /// `.fst`.
    Fst(Box<TraceFile<FstWriter<File>>>),
    /// `.saif`.
    Saif(Box<TraceFile<SaifWriter<BufWriter<File>>>>),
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
    fn trace_open(&mut self, kind: i32, path: &str, opts: &TraceOptions) -> std::io::Result<Sess> {
        Ok(match kind {
            1 => Sess::Fst(Box::new(TraceFile::fst_with(self, path, opts)?)),
            2 => Sess::Saif(Box::new(TraceFile::saif_with(self, path, opts)?)),
            _ => Sess::Vcd(Box::new(TraceFile::vcd_with(self, path, opts)?)),
        })
    }
    fn trace_dump(&mut self, s: &mut Sess, time: u64) {
        match s {
            Sess::Vcd(t) => t.dump(self, time),
            Sess::Fst(t) => t.dump(self, time),
            Sess::Saif(t) => t.dump(self, time),
        }
    }
}

thread_local! {
    static MODEL: Cell<Option<*mut (dyn ShimModel + 'static)>> = const { Cell::new(None) };
    static CTX: RefCell<Option<ContextRef>> = const { RefCell::new(None) };
    /// The C++ model object's `push` / `pull` (its port members <-> the Rust model).
    static SYNC: Cell<(Option<extern "C" fn()>, Option<extern "C" fn()>)> = const { Cell::new((None, None)) };
}

/// The C++ model registers how to move its port members to and from the Rust model.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_register_sync(
    push: Option<extern "C" fn()>,
    pull: Option<extern "C" fn()>,
) {
    SYNC.with(|s| s.set((push, pull)));
}

/// Hand the C++ view's changed inputs to the model (before it is evaluated or inspected).
pub fn sync_push() {
    if let Some(f) = SYNC.with(Cell::get).0 {
        f();
    }
}

/// Read the model's ports back into the C++ view (after it ran).
pub fn sync_pull() {
    if let Some(f) = SYNC.with(Cell::get).1 {
        f();
    }
}

static LEGACY_TIME: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static TIME_EXPLICIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The test's legacy `double sc_time_stamp()` (`VerilatedContext::time()` documents the order:
/// the context's time once `time(v)`/`timeInc(v)` was called with a non-zero value, else the
/// legacy function). cocotb's `verilator.cpp` runs on it.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_legacy_time(f: extern "C" fn() -> u64) {
    LEGACY_TIME.store(f as usize, std::sync::atomic::Ordering::Relaxed);
}

fn sync_legacy_time() {
    use std::sync::atomic::Ordering::Relaxed;
    let f = LEGACY_TIME.load(Relaxed);
    if f == 0 || TIME_EXPLICIT.load(Relaxed) {
        return;
    }
    // SAFETY: stored from an `extern "C" fn() -> u64` above.
    let f: extern "C" fn() -> u64 = unsafe { std::mem::transmute(f) };
    if let Some(c) = ctx_ref() {
        let t = f();
        if c.time() != t {
            c.set_time(t);
        }
    }
}

/// Run `f` between a push and a pull.
fn synced<R>(f: impl FnOnce() -> R) -> R {
    sync_legacy_time();
    sync_push();
    let r = f();
    sync_pull();
    r
}

type CxxMain = unsafe extern "C" fn(i32, *const *const c_char) -> i32;

/// Run the test's C++ `main` against `top`; returns its exit status.
pub fn run<M: VerilatedModel + PortAccess + 'static>(top: &mut M, cxx_main: CxxMain) -> i32 {
    crate::init();
    std::hint::black_box(crate::force_link());
    let ctx = VerilatedModel::context(top).clone();
    carcilator_dpi::set_thread_context(Some(ctx.clone()));
    CTX.with(|c| *c.borrow_mut() = Some(ctx.clone()));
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
    // A `$stop` (or other error) under `fatalOnError` aborts the process in Verilator (`vl_stop` ->
    // `vl_fatal` -> `std::abort`); the generated code only records it, and the C++ main then
    // returns normally once `gotFinish` is set. Fail the run as Verilator would.
    if code == 0 && ctx.got_error() && ctx.fatal_on_error() {
        return 1;
    }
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
    synced(|| model(|m| m.eval_step()));
}

/// `Vtop::eval_end_step`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_eval_end_step() {
    synced(|| model(|m| m.eval_end_step()));
}

/// `Vtop::eval`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_eval() {
    synced(|| {
        model(|m| {
            m.eval_step();
            m.eval_end_step();
        })
    });
}

/// `Vtop::final`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_final() {
    synced(|| model(|m| m.final_()));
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
    sync_legacy_time();
    ctx_ref().map_or(0, |c| c.time())
}

/// `VerilatedContext::time(t)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_time(t: u64) {
    if t != 0 {
        TIME_EXPLICIT.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(c) = ctx_ref() {
        c.set_time(t);
    }
}

/// `VerilatedContext::timeInc(add)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_time_inc(add: u64) {
    if add != 0 {
        TIME_EXPLICIT.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if let Some(c) = ctx_ref() {
        c.time_inc(add);
    }
}

/// The running model's context when no C++ `main` registered one: `$c` code in a design driven
/// by a Rust main (`Verilated::threadContextp()->gotFinish(true)` in t_leak).
fn running_ctx<R>(f: impl FnOnce(&mut carcilator_rt::Context) -> R) -> Option<R> {
    let a = carcilator_rt::native::vpi::access()?;
    // SAFETY: `access` is set only while the model's eval runs on this thread, the same
    // aliasing the VPI C ABI relies on for calls from DPI and inline code.
    Some(f(unsafe { &mut *a.ctx }))
}

thread_local! {
    /// A C++ `VerilatedContext` object not (yet) attached to a model owns its own Rust context,
    /// so that one made only to try `assertOn` or `commandArgsAdd` does not touch the model's.
    /// `bound` is set when a model is built on it (or it is the default context): its calls
    /// then reach the running model's context, which is the only one the process drives.
    static LOCAL: RefCell<Vec<Option<(ContextRef, bool)>>> = const { RefCell::new(Vec::new()) };
}

/// `new VerilatedContext`: returns its id.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_ctx_new() -> i32 {
    LOCAL.with(|l| {
        let mut l = l.borrow_mut();
        l.push(Some((ContextRef::new(), false)));
        l.len() as i32 - 1
    })
}

/// A model was built on context `id` (`VerilatedModel(VerilatedContext&)`), or it is the
/// default context.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_ctx_bind(id: i32) {
    LOCAL.with(|l| {
        if let Some(Some(e)) = l.borrow_mut().get_mut(id as usize) {
            e.1 = true;
        }
    });
}

/// `delete contextp`. A static `VerilatedContext` is destroyed by `exit` after this thread's
/// locals are gone (t_dpi_export_context_bad exits from a DPI export); nothing is left to clear.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_ctx_delete(id: i32) {
    let _ = LOCAL.try_with(|l| {
        if let Some(e) = l.borrow_mut().get_mut(id as usize) {
            *e = None;
        }
    });
}

/// The Rust context behind C++ context `id`: the model's once bound, its own before.
fn ctx_of(id: i32) -> Option<ContextRef> {
    let own = LOCAL.with(|l| {
        l.borrow()
            .get(id as usize)
            .and_then(|e| e.as_ref())
            .map(|(c, bound)| (!*bound).then(|| c.clone()))
    });
    match own {
        Some(Some(c)) => Some(c),
        _ => ctx_ref(),
    }
}

/// `VerilatedContext::assertOn(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_ctx_set_assert_on(id: i32, f: i32) {
    if let Some(c) = ctx_of(id) {
        c.set_assert_on(f != 0);
    }
}

/// `VerilatedContext::assertOn()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_ctx_assert_on(id: i32) -> i32 {
    ctx_of(id).map_or(1, |c| i32::from(c.assert_on()))
}

/// `VerilatedContext::commandArgsAdd(argc, argv)`: on a context of its own the arguments are
/// applied (`+verilator+assert+lock`, ...); on the model's the process arguments are loaded
/// already.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_ctx_command_args_add(id: i32, argc: i32, argv: *const *const c_char) {
    let Some(c) = ctx_of(id) else { return };
    let args: Vec<String> = (0..argc.max(0) as usize)
        // SAFETY: `argv` holds `argc` NUL-terminated strings.
        .map(|i| name_of(unsafe { *argv.add(i) }))
        .collect();
    c.command_args(&args);
}

/// `VerilatedContext::gotFinish()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_got_finish() -> i32 {
    match ctx_ref() {
        Some(c) => i32::from(c.got_finish()),
        None => running_ctx(|c| i32::from(c.got_finish)).unwrap_or(0),
    }
}

/// `VerilatedContext::gotFinish(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_got_finish(f: i32) {
    match ctx_ref() {
        Some(c) => c.set_got_finish(f != 0),
        None => {
            running_ctx(|c| c.got_finish = f != 0);
        }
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

/// `Verilated::commandArgs(argc, argv)` / `VerilatedContext::commandArgs`: the generated
/// testbench has already loaded the process arguments, so the first call only registers them
/// when nothing did.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_command_args(argc: i32, argv: *const *const c_char) {
    let Some(c) = ctx_ref() else { return };
    if c.with(|c| c.args_loaded()) {
        return;
    }
    let args: Vec<String> = (1..argc.max(0) as usize)
        // SAFETY: `argv` holds `argc` NUL-terminated strings (the C++ `main`'s own).
        .map(|i| name_of(unsafe { *argv.add(i) }))
        .collect();
    c.command_args(&args);
}

/// `VerilatedContext::threads()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_threads() -> u32 {
    ctx_ref().map_or(1, |c| c.threads())
}

/// `VerilatedContext::threads(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_threads(n: u32) {
    if let Some(c) = ctx_ref() {
        c.set_threads(n);
    }
}

/// `VerilatedContext::fatalOnError(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_fatal_on_error(f: i32) {
    if let Some(c) = ctx_ref() {
        c.set_fatal_on_error(f != 0);
    }
}

/// `VerilatedContext::errorCount()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_error_count() -> i32 {
    ctx_ref().map_or(0, |c| c.with(|c| c.error_count))
}

/// `VerilatedContext::errorCount(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_error_count(n: i32) {
    if let Some(c) = ctx_ref() {
        c.with(|c| c.error_count = n);
    }
}

/// `VerilatedContext::errorLimit(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_error_limit(n: i32) {
    if let Some(c) = ctx_ref() {
        c.set_error_limit(n);
    }
}

/// `VerilatedContext::randReset(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_rand_reset(n: i32) {
    if let Some(c) = ctx_ref() {
        c.set_rand_reset(n);
    }
}

/// `VerilatedContext::randSeed(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_rand_seed(n: i32) {
    if let Some(c) = ctx_ref() {
        c.set_rand_seed(n);
    }
}

/// `VerilatedContext::randSeed()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_rand_seed() -> i32 {
    ctx_ref().map_or(0, |c| c.rand_seed())
}

/// `VerilatedContext::traceEverOn(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_ever_on(f: i32) {
    if let Some(c) = ctx_ref() {
        c.trace_ever_on(f != 0);
    }
}

/// `VerilatedContext::quiet(flag)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_set_quiet(f: i32) {
    if let Some(c) = ctx_ref() {
        c.set_quiet(f != 0);
    }
}

/// `VerilatedContext::quiet()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_quiet() -> i32 {
    ctx_ref().map_or(0, |c| i32::from(c.quiet()))
}

/// `Verilated::scopesDump()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_scopes_dump() {
    core::print(&carcilator_rt::native::vpi::scopes_dump_text());
}

/// `Verilated::internalsDump()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_internals_dump() {
    match ctx_ref() {
        Some(c) => c.internals_dump(),
        None => carc_shim_scopes_dump(),
    }
}

/// `VerilatedCov::write(path)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_cov_write(path: *const c_char) {
    let p = (!path.is_null()).then(|| name_of(path));
    if let Some(c) = ctx_ref() {
        c.write_coverage_to(p.as_deref());
    }
}

fn leak_cstr(s: &str) -> *const c_char {
    thread_local! {
        static KEEP: RefCell<Vec<std::ffi::CString>> = const { RefCell::new(Vec::new()) };
    }
    let c = std::ffi::CString::new(s).unwrap_or_default();
    let p = c.as_ptr();
    KEEP.with(|k| k.borrow_mut().push(c));
    p
}

/// `VerilatedContext::timeunitString()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_timeunit_string() -> *const c_char {
    leak_cstr(&ctx_ref().map_or_else(String::new, |c| c.timeunit_string()))
}

/// `VerilatedContext::timeprecisionString()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_timeprecision_string() -> *const c_char {
    leak_cstr(&ctx_ref().map_or_else(String::new, |c| c.timeprecision_string()))
}

/// `Verilated::commandArgsPlusMatch(prefix)`: the first `+arg` starting with `prefix` copied to
/// `out` (NUL-terminated); returns whether there was one.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_plus_match(prefix: *const c_char, out: *mut c_char, cap: usize) -> i32 {
    let p = name_of(prefix);
    let Some(m) = ctx_ref().map(|c| c.with(|c| c.arg_plus_match(&p))) else {
        return 0;
    };
    if m.is_empty() || cap == 0 {
        return 0;
    }
    let b = m.as_bytes();
    let n = b.len().min(cap - 1);
    // SAFETY: the caller passes room for `cap` bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(b.as_ptr(), out.cast::<u8>(), n);
        *out.add(n) = 0;
    }
    1
}

// ----- tracing (VerilatedVcdC / VerilatedFstC) -----

/// One `VerilatedVcdC`-style object of the C++ test: its format, the model it was attached to
/// with `trace(tfp, levels)` and, after `open`, the tracer.
struct TraceObj {
    kind: i32,
    levels: Option<u32>,
    unit: Option<String>,
    res: Option<String>,
    rollover: u64,
    sess: Option<Sess>,
}

thread_local! {
    static TRACES: RefCell<Vec<TraceObj>> = const { RefCell::new(Vec::new()) };
}

/// `new VerilatedVcdC` (`kind` 0), `VerilatedFstC` (1), `VerilatedSaifC` (2); returns its id.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_new(kind: i32) -> i32 {
    TRACES.with(|t| {
        let mut t = t.borrow_mut();
        t.push(TraceObj {
            kind,
            levels: None,
            unit: None,
            res: None,
            rollover: 0,
            sess: None,
        });
        t.len() as i32 - 1
    })
}

/// `model->trace(tfp, levels)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_attach(id: i32, levels: i32) {
    TRACES.with(|t| {
        if let Some(o) = t.borrow_mut().get_mut(id as usize) {
            o.levels = Some(levels.max(0) as u32);
        }
    });
}

/// `tfp->set_time_unit(str)` / `set_time_resolution(str)` (`which` 0 / 1).
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_time_str(id: i32, which: i32, s: *const c_char) {
    let v = name_of(s);
    TRACES.with(|t| {
        if let Some(o) = t.borrow_mut().get_mut(id as usize) {
            if which == 0 {
                o.unit = Some(v);
            } else {
                o.res = Some(v);
            }
        }
    });
}

/// `tfp->rolloverSize(n)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_rollover(id: i32, size: u64) {
    TRACES.with(|t| {
        if let Some(o) = t.borrow_mut().get_mut(id as usize) {
            o.rollover = size;
        }
    });
}

/// `tfp->open(path)`: create the file and declare the model's signals (`TraceFile::vcd` ...),
/// with what the test set before: levels, time unit and resolution, rollover size.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_open(id: i32, path: *const c_char) -> i32 {
    let p = name_of(path);
    let (kind, opts) = TRACES.with(|t| {
        let t = t.borrow();
        let o = &t[id as usize];
        (
            o.kind,
            TraceOptions {
                levels: o.levels.unwrap_or(99),
                time_unit: o.unit.clone(),
                time_resolution: o.res.clone(),
                rollover_size: o.rollover,
            },
        )
    });
    match model(|m| m.trace_open(kind, &p, &opts)) {
        Some(Ok(sess)) => {
            TRACES.with(|t| t.borrow_mut()[id as usize].sess = Some(sess));
            1
        }
        Some(Err(e)) => {
            core::fatal("verilated_vcd_c.cpp", 0, &format!("Can't write '{p}': {e}"));
            0
        }
        None => 0,
    }
}

/// `tfp->dump(time)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_dump(id: i32, time: u64) {
    sync_push();
    let Some(mut sess) = TRACES.with(|t| t.borrow_mut()[id as usize].sess.take()) else {
        return;
    };
    model(|m| m.trace_dump(&mut sess, time));
    TRACES.with(|t| t.borrow_mut()[id as usize].sess = Some(sess));
}

/// `tfp->flush()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_flush(id: i32) {
    TRACES.with(|t| match t.borrow_mut()[id as usize].sess.as_mut() {
        Some(Sess::Vcd(t)) => t.flush(),
        Some(Sess::Fst(t)) => t.flush(),
        Some(Sess::Saif(t)) => t.flush(),
        None => {}
    });
}

/// `tfp->close()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_close(id: i32) {
    let Some(sess) = TRACES.with(|t| t.borrow_mut()[id as usize].sess.take()) else {
        return;
    };
    let r = match sess {
        Sess::Vcd(t) => t.close(),
        Sess::Fst(t) => t.close(),
        Sess::Saif(t) => t.close(),
    };
    if let Err(e) = r {
        eprintln!("%Error: trace write failed: {e}");
    }
}

/// `tfp->isOpen()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_trace_is_open(id: i32) -> i32 {
    TRACES.with(|t| i32::from(t.borrow()[id as usize].sess.is_some()))
}

// ----- public variables (`rootp->t__DOT__x`) -----

/// Read public variable `name` (dotted full name, `top.t.sub.x`) into `out[0..n]` (limbs);
/// returns its limb count (0: no such variable). The VPI core does the read
/// (`core::read_bits`).
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_var_get(name: *const c_char, out: *mut u64, n: usize) -> usize {
    let Some(core::Found::Var(vh)) = core::lookup(&name_of(name), core::Within::Root) else {
        return 0;
    };
    let Some(bv) = core::read_bits(&vh) else {
        return 0;
    };
    let v = bv.val_plane();
    for k in 0..n {
        // SAFETY: the caller passes room for `n` limbs.
        unsafe { *out.add(k) = v.get(k).copied().unwrap_or(0) };
    }
    v.len()
}

/// Write public variable `name` from `v[0..n]`; false if there is no such variable. The VPI
/// core does the write and wakes the kernel (`core::write_bits`).
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_var_set(name: *const c_char, v: *const u64, n: usize) -> i32 {
    use carcilator_rt::native::bitvec::BitVec;
    let Some(core::Found::Var(vh)) = core::lookup(&name_of(name), core::Within::Root) else {
        return 0;
    };
    // SAFETY: the caller passes `n` readable limbs.
    let s = unsafe { std::slice::from_raw_parts(v, n) };
    let unk = vec![0u64; s.len()];
    let bv = BitVec::from_planes(s.len() as u32 * 64, s, &unk);
    i32::from(core::write_bits(&vh, &bv))
}

// ----- VerilatedVpi -----

/// `VerilatedVpi::callCbs(reason)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_call_cbs(reason: u32) -> i32 {
    synced(|| i32::from(core::call_cbs(reason as i32)))
}

/// `VerilatedVpi::callValueCbs()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_call_value_cbs() -> i32 {
    synced(|| i32::from(core::call_value_cbs()))
}

/// `VerilatedVpi::cbNextDeadline()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_cb_next_deadline() -> u64 {
    core::cb_next_deadline()
}

/// `VerilatedVpi::callTimedCbs()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_call_timed_cbs() {
    synced(core::call_timed_cbs);
}

/// `VerilatedVpi::hasCbs(reason)`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_has_cbs(reason: u32) -> i32 {
    i32::from(core::has_cbs(reason as i32))
}

/// `VerilatedVpi::doInertialPuts()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_do_inertial_puts() {
    synced(crate::api::do_inertial_puts);
}

/// `VerilatedVpi::evalNeeded()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_eval_needed() -> i32 {
    i32::from(crate::value::eval_needed())
}

/// `VerilatedVpi::clearEvalNeeded()`.
#[unsafe(no_mangle)]
pub extern "C" fn carc_shim_vpi_clear_eval_needed() {
    crate::value::clear_eval_needed();
}

/// A `vpi_put_value` changed the model: it needs an `eval` (`VerilatedVpiImp::evalNeeded`).
pub fn set_eval_needed() {
    crate::value::set_eval_needed();
}

/// Addresses to keep the exported shim functions linked.
pub fn anchors() -> Vec<usize> {
    vec![
        carc_shim_register_sync as *const () as usize,
        carc_shim_var_get as *const () as usize,
        carc_shim_var_set as *const () as usize,
        carc_shim_trace_new as *const () as usize,
        carc_shim_trace_attach as *const () as usize,
        carc_shim_trace_time_str as *const () as usize,
        carc_shim_trace_rollover as *const () as usize,
        carc_shim_trace_open as *const () as usize,
        carc_shim_trace_dump as *const () as usize,
        carc_shim_trace_flush as *const () as usize,
        carc_shim_trace_close as *const () as usize,
        carc_shim_trace_is_open as *const () as usize,
        carc_shim_command_args as *const () as usize,
        carc_shim_threads as *const () as usize,
        carc_shim_set_threads as *const () as usize,
        carc_shim_set_fatal_on_error as *const () as usize,
        carc_shim_error_count as *const () as usize,
        carc_shim_set_error_count as *const () as usize,
        carc_shim_set_error_limit as *const () as usize,
        carc_shim_set_rand_reset as *const () as usize,
        carc_shim_set_rand_seed as *const () as usize,
        carc_shim_rand_seed as *const () as usize,
        carc_shim_trace_ever_on as *const () as usize,
        carc_shim_cov_write as *const () as usize,
        carc_shim_scopes_dump as *const () as usize,
        carc_shim_set_quiet as *const () as usize,
        carc_shim_quiet as *const () as usize,
        carc_shim_internals_dump as *const () as usize,
        carc_shim_ctx_new as *const () as usize,
        carc_shim_ctx_bind as *const () as usize,
        carc_shim_ctx_delete as *const () as usize,
        carc_shim_ctx_set_assert_on as *const () as usize,
        carc_shim_ctx_assert_on as *const () as usize,
        carc_shim_ctx_command_args_add as *const () as usize,
        carc_shim_timeunit_string as *const () as usize,
        carc_shim_timeprecision_string as *const () as usize,
        carc_shim_plus_match as *const () as usize,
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
