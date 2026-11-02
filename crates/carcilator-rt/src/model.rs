// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! The model-facing API: the Rust counterpart of what a C++ testbench sees of Verilator,
//! i.e. `VerilatedContext` (as [`ContextRef`]), `VerilatedModel` (as [`VerilatedModel`]),
//! and the typed port access that generated `Vtop` classes expose as public members.
//!
//! References: `include/verilated.h:378-406` (`VerilatedModel`: `name`, `eval`,
//! `eventsPending`, `nextTimeSlot`, `contextp`, `finalize`, `trace`),
//! `include/verilated.h:505-700` (`VerilatedContext` accessors),
//! `examples/make_tracing_c/sim_main.cpp` (the canonical testbench shape), and the
//! generated-model entry points of `V3EmitCModel.cpp` (`Vtop::eval`, `eval_step`,
//! `eval_end_step`, `final`, `eventsPending`, `nextTimeSlot`).
//!
//! Deliberate departures from the C++:
//! * `VerilatedContext` is shared by `Rc<RefCell<..>>` ([`ContextRef`]) instead of a raw
//!   pointer plus global "current context"; `ContextRef::with` borrows it mutably for the
//!   duration of a closure (re-entrant borrows panic, they would be a data race in C++).
//! * The trait is named `VerilatedModel` so it coexists with the frozen region-hook trait
//!   [`crate::Model`] that `carc-emit` generates against. [`run_eval_step`] bridges a
//!   region-hook model to [`VerilatedModel::eval_step`].
//! * `trace` is generic over the waveform backend instead of taking a `VerilatedVcdC*`.
//! * Port values are little-endian `u64` limbs (`&[u64]`), not `CData/SData/IData/QData/VlWide`.

use crate::context::{Context, FileLine};
use crate::eval_loop;
use carcilator_trace::{Backend, Tracer};
use std::cell::RefCell;
use std::rc::Rc;

/// Shared handle to a [`Context`] (`VerilatedContext*`). Cloning shares the context, which
/// is how several models, a testbench, and DPI code see the same time and `$finish` state.
#[derive(Clone, Debug)]
pub struct ContextRef(Rc<RefCell<Context>>);

impl Default for ContextRef {
    fn default() -> Self {
        Self::new()
    }
}

impl ContextRef {
    /// `std::make_unique<VerilatedContext>()`.
    pub fn new() -> Self {
        Self(Rc::new(RefCell::new(Context::new())))
    }

    /// Wrap an existing context.
    pub fn from_context(ctx: Context) -> Self {
        Self(Rc::new(RefCell::new(ctx)))
    }

    /// A context whose output is captured and whose fatal errors panic (tests).
    pub fn for_test() -> Self {
        Self::from_context(Context::for_test())
    }

    /// Run `f` with exclusive access to the context.
    ///
    /// # Panics
    /// If the context is already borrowed (a nested `with`).
    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&mut Context) -> R) -> R {
        f(&mut self.0.borrow_mut())
    }

    /// Raw pointer to the shared context, for the VPI layer (valid while this handle lives).
    pub fn as_ptr(&self) -> *mut Context {
        self.0.as_ptr()
    }

    /// Both handles refer to the same context.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// `time()`.
    pub fn time(&self) -> u64 {
        self.0.borrow().time
    }
    /// `time(value)`.
    pub fn set_time(&self, t: u64) {
        self.0.borrow_mut().time = t;
    }
    /// `timeInc(add)`.
    pub fn time_inc(&self, add: u64) {
        self.0.borrow_mut().time_inc(add);
    }
    /// `dumpfile()`: the file name `$dumpfile` set (empty until then).
    pub fn dumpfile(&self) -> String {
        self.0.borrow().dumpfile.clone()
    }
    /// `dumpfile(name)`.
    pub fn set_dumpfile(&self, name: &str) {
        self.0.borrow_mut().dumpfile = name.to_owned();
    }
    /// `timeunit()` as a power of ten (e.g. -9).
    pub fn timeunit(&self) -> i32 {
        self.0.borrow().time_unit
    }
    /// `timeprecision()` as a power of ten.
    pub fn timeprecision(&self) -> i32 {
        self.0.borrow().time_precision
    }
    /// `timeunit(value)`.
    pub fn set_timeunit(&self, v: i32) {
        self.0.borrow_mut().set_time_unit(v);
    }
    /// `timeprecision(value)`.
    pub fn set_timeprecision(&self, v: i32) {
        self.0.borrow_mut().set_time_precision(v);
    }
    /// `timeunitString()`, e.g. `"1ns"`.
    pub fn timeunit_string(&self) -> String {
        pow10_string(self.timeunit())
    }
    /// `timeprecisionString()`.
    pub fn timeprecision_string(&self) -> String {
        pow10_string(self.timeprecision())
    }
    /// `gotFinish()`.
    pub fn got_finish(&self) -> bool {
        self.0.borrow().got_finish
    }
    /// `gotFinish(flag)`.
    pub fn set_got_finish(&self, v: bool) {
        self.0.borrow_mut().got_finish = v;
    }
    /// `gotError()`.
    pub fn got_error(&self) -> bool {
        self.0.borrow().got_error
    }
    /// `gotError(flag)`.
    pub fn set_got_error(&self, v: bool) {
        self.0.borrow_mut().got_error = v;
    }
    /// `fatalOnError(flag)`.
    pub fn set_fatal_on_error(&self, v: bool) {
        self.0.borrow_mut().fatal_on_error = v;
    }
    /// `errorLimit(n)`.
    pub fn set_error_limit(&self, n: i32) {
        self.0.borrow_mut().error_limit = n;
    }
    /// `randReset(n)`: 0 zeros, 1 ones, 2 random.
    pub fn set_rand_reset(&self, n: i32) {
        self.0.borrow_mut().rand_reset = n;
    }
    /// `randSeed()`.
    pub fn rand_seed(&self) -> i32 {
        self.0.borrow().rand_seed()
    }
    /// `randSeed(n)`.
    pub fn set_rand_seed(&self, n: i32) {
        self.0.borrow_mut().set_rand_seed(n);
    }
    /// `threads()`.
    pub fn threads(&self) -> u32 {
        self.0.borrow().threads
    }
    /// `threads(n)`.
    ///
    /// Zero is fatal ("Simulation threads must be >= 1", `verilated.cpp:3453`).
    pub fn set_threads(&self, n: u32) {
        let mut c = self.0.borrow_mut();
        if n == 0 {
            c.fatal(FileLine::new("", 0), "Simulation threads must be >= 1");
        }
        c.threads = n;
    }
    /// `randReset()`: 0 zeros, 1 ones, 2 random.
    pub fn rand_reset(&self) -> i32 {
        self.0.borrow().rand_reset
    }
    /// `fatalOnError()`.
    pub fn fatal_on_error(&self) -> bool {
        self.0.borrow().fatal_on_error
    }
    /// `errorCount()`.
    pub fn error_count(&self) -> i32 {
        self.0.borrow().error_count
    }
    /// `errorCount(n)`.
    pub fn set_error_count(&self, n: i32) {
        self.0.borrow_mut().error_count = n;
    }
    /// `errorLimit()`.
    pub fn error_limit(&self) -> i32 {
        self.0.borrow().error_limit
    }
    /// `quiet()`.
    pub fn quiet(&self) -> bool {
        self.0.borrow().quiet
    }
    /// `quiet(flag)`: no summary report.
    pub fn set_quiet(&self, on: bool) {
        self.0.borrow_mut().quiet = on;
    }
    /// `assertOn()`: any assertion type or directive is enabled.
    pub fn assert_on(&self) -> bool {
        self.0.borrow().assert.any_on()
    }
    /// `assertOn(flag)`: enable or disable every assertion (ignored once locked).
    pub fn set_assert_on(&self, on: bool) {
        self.0.borrow_mut().assert.set_all(on);
    }
    /// `assertCtl(control_type, types, directives)` (IEEE 1800-2023 Table 20-5).
    pub fn assert_ctl(&self, control: u32, types: u32, directives: u32) {
        self.0.borrow_mut().assert_ctl(control, types, directives);
    }
    /// `assertCtlGet(query, types, directives)`.
    pub fn assert_ctl_get(
        &self,
        query: crate::assertctl::AssertQuery,
        types: u32,
        directives: u32,
    ) -> u32 {
        self.0.borrow().assert_ctl_get(query, types, directives)
    }
    /// `commandArgsPlusMatch(prefix)`: the first `+arg` starting with `prefix` (without
    /// the `+`), or an empty string. Fatal before [`Self::command_args`], as in Verilator.
    pub fn plus_match(&self, prefix: &str) -> String {
        self.0.borrow_mut().arg_plus_match(prefix)
    }
    /// `$test$plusargs(prefix)`.
    pub fn test_plusargs(&self, prefix: &str) -> bool {
        self.0.borrow_mut().test_plusargs(prefix)
    }
    /// `$value$plusargs("name=%d", var)` into a `bits`-wide packed value (`out` limbs).
    pub fn value_plusargs(&self, bits: u32, format: &str, out: &mut [u64]) -> bool {
        self.0.borrow_mut().value_plusargs(bits, format, out)
    }
    /// `vl_fatal(file, line, hier, msg)`: print the error and abort (a test context panics).
    pub fn fatal(&self, file: &str, line: i32, msg: &str) {
        self.with(|c| c.fatal(FileLine::new(file, line), msg));
    }
    /// `vl_stop(file, line, hier)`.
    pub fn stop(&self, file: &str, line: i32) {
        self.with(|c| c.stop(FileLine::new(file, line)));
    }
    /// `vl_finish(file, line, hier)`: what `$finish` does (sets `gotFinish`).
    pub fn finish(&self, file: &str, line: i32) {
        self.with(|c| c.finish(FileLine::new(file, line)));
    }
    /// `VL_PRINTF`: text through the context's output, in order with `$display`.
    pub fn print(&self, text: &str) {
        self.with(|c| c.print(text.as_bytes()));
    }
    /// `traceEverOn(flag)`.
    pub fn trace_ever_on(&self, on: bool) {
        self.0.borrow_mut().trace_ever_on = on;
    }
    /// `commandArgs(argc, argv)`; `args` excludes the program name.
    pub fn command_args<S: AsRef<str>>(&self, args: &[S]) {
        self.0.borrow_mut().command_args(args);
    }
    /// `coveragep()->write()`: write the coverage database to `+verilator+coverage+file+<name>`
    /// or `coverage.dat` (nothing is written when no coverage was collected).
    pub fn write_coverage(&self) {
        self.0.borrow_mut().write_coverage();
    }
    /// `coveragep()->write(path)`; `None` is the default file name.
    pub fn write_coverage_to(&self, path: Option<&str>) {
        self.0.borrow_mut().write_coverage_to(path);
    }
    /// `scopesDump()`: Verilator's text for the model's scopes and variables, through the
    /// context's output (the list is empty before a model registered its table).
    pub fn scopes_dump(&self) {
        self.print(&crate::native::vpi::scopes_dump_text());
    }
    /// `internalsDump()`: the version, the command-line arguments and [`Self::scopes_dump`].
    pub fn internals_dump(&self) {
        let args = self.with(|c| c.command_args.clone());
        let argv0 = std::env::args().next().unwrap_or_default();
        self.print(&format!(
            "internalsDump:\n  Version: Verilator 5.053 devel\n  Argv: {argv0}{}\n",
            args.iter().fold(String::new(), |a, x| a + " " + x)
        ));
        self.scopes_dump();
    }
    /// `statsPrintSummary()`.
    pub fn stats_print_summary(&self) {
        self.0.borrow_mut().stats_print_summary();
    }
    /// `selfTestClearMagic()`: the context then looks deleted to new models.
    pub fn self_test_clear_magic(&self) {
        self.with(Context::self_test_clear_magic);
    }

    /// `VerilatedContext::checkMagic` then the add-model time check, as a model constructor does.
    pub fn check_new_model(&self, hier_name: &str) {
        self.with(|c| {
            c.check_magic();
            c.check_add_model(hier_name);
        });
    }

    /// Flush the output.
    pub fn flush(&self) {
        self.0.borrow_mut().flush();
    }
    /// Captured output so far (see [`Context::for_test`]).
    pub fn captured(&self) -> Vec<u8> {
        self.0.borrow().captured().to_vec()
    }
    /// Take and clear captured output.
    pub fn take_captured(&self) -> Vec<u8> {
        self.0.borrow_mut().take_captured()
    }
}

/// `vl_time_str` (`verilated.cpp:3048`): `"1ns"`, `"10ps"`, `"100s"`; out of range is `"1s"`.
pub(crate) fn pow10_string(exp: i32) -> String {
    const NAMES: [&str; 18] = [
        "100s", "10s", "1s", "100ms", "10ms", "1ms", "100us", "10us", "1us", "100ns", "10ns",
        "1ns", "100ps", "10ps", "1ps", "100fs", "10fs", "1fs",
    ];
    let e = if !(-15..=2).contains(&exp) { 0 } else { exp };
    NAMES[(2 - e) as usize].to_owned()
}

/// A generated (or hand-written) model, as seen by a testbench or generated main.
///
/// Mirrors `VerilatedModel` plus the public methods `V3EmitCModel.cpp` puts on `Vtop`.
pub trait VerilatedModel: Sized {
    /// `Vtop(contextp, name)`: construct under `ctx` with the default instance name.
    fn new(ctx: &ContextRef) -> Self {
        Self::with_name(ctx, Self::MODEL_NAME)
    }
    /// `Vtop(contextp, name)`: construct with an explicit hierarchical instance name.
    fn with_name(ctx: &ContextRef, name: &str) -> Self;

    /// Default instance name, e.g. `"TOP"`.
    const MODEL_NAME: &'static str = "TOP";

    /// `name()`: the hierarchical instance name given at construction (e.g. `"TOP"`).
    fn name(&self) -> &str;
    /// `modelName()`: the name of the Verilog top module, e.g. `"Vtop"`.
    fn model_name(&self) -> &str;
    /// `contextp()`.
    fn context(&self) -> &ContextRef;
    /// Raw pointers to the model's world, kernel and shared context, for VPI calls made between
    /// `eval`s (a C++ test main). Default: none.
    fn vpi_access(&mut self) -> Option<crate::native::vpi::Access> {
        None
    }

    /// `eval_step()`: run the scheduler to quiescence at the current time.
    fn eval_step(&mut self);
    /// `eval_end_step()`: post-eval hook (trace flushing, profiling). Default: nothing.
    fn eval_end_step(&mut self) {}
    /// `eval()`: `eval_step()` then `eval_end_step()`.
    fn eval(&mut self) {
        self.eval_step();
        self.eval_end_step();
    }
    /// `final()`: run `final` blocks and release resources.
    fn final_(&mut self);
    /// `eventsPending()`: delayed events are scheduled (only meaningful with `--timing`).
    fn events_pending(&self) -> bool {
        false
    }
    /// `nextTimeSlot()`: absolute time of the next scheduled event.
    ///
    /// # Panics
    /// Models without a delay scheduler panic; check [`Self::events_pending`] first.
    fn next_time_slot(&self) -> u64 {
        panic!("{}: nextTimeSlot() without --timing", self.model_name())
    }
    /// `trace(tfp, levels)`: declare this model's signals on `tracer`. Default: no signals.
    fn trace<B: Backend>(&mut self, _tracer: &mut Tracer<B>, _levels: u32) {}
    /// Dump the current values to `tracer` (the `Vtop___024root__trace_*` full/chg path).
    fn trace_dump<B: Backend>(&mut self, _tracer: &mut Tracer<B>) {}
    /// Whether the design uses delays/timing controls (selects the generated-main loop).
    const TIMING: bool = false;
}

/// Evaluate a region-hook [`eval_loop::Model`] under a shared context: the body of a
/// generated `Vtop::eval_step`.
pub fn run_eval_step<M: eval_loop::Model>(m: &mut M, ctx: &ContextRef) {
    ctx.with(|c| eval_loop::eval_step(m, c));
}

/// Run `$final` blocks of a region-hook model (`Vtop::final`), guarding `executing_final`.
pub fn run_final<M: eval_loop::Model>(m: &mut M, ctx: &ContextRef) {
    ctx.with(|c| {
        c.executing_final = true;
        m.eval_final(c);
        c.executing_final = false;
    });
}

/// Report a `$finish` from model code (`VL_FINISH_MT`).
pub fn vl_finish(ctx: &ContextRef, file: &str, line: i32) {
    ctx.with(|c| c.finish(FileLine::new(file, line)));
}

// ---------------------------------------------------------------------------------------
// Typed port access
// ---------------------------------------------------------------------------------------

/// Port direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortDir {
    /// `input`.
    Input,
    /// `output`.
    Output,
    /// `inout`.
    Inout,
}

/// Static description of a top-level port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// Port name.
    pub name: &'static str,
    /// Width in bits.
    pub width: u32,
    /// Direction.
    pub dir: PortDir,
    /// Declared signed.
    pub signed: bool,
}

/// Number of 64-bit limbs holding `bits` bits.
#[inline]
pub const fn limbs(bits: u32) -> usize {
    (bits as usize).div_ceil(64)
}

/// Clear the bits of `w` above `bits` (Verilator's "clean" invariant).
pub fn mask_to_width(w: &mut [u64], bits: u32) {
    let n = limbs(bits);
    for x in w.iter_mut().skip(n) {
        *x = 0;
    }
    if !bits.is_multiple_of(64)
        && let Some(top) = w.get_mut(n - 1)
    {
        *top &= (1u64 << (bits % 64)) - 1;
    }
}

/// Read `width` (1..=64) bits starting at bit `lsb`; bits beyond the slice read as 0.
pub fn get_bits(w: &[u64], lsb: u32, width: u32) -> u64 {
    debug_assert!((1..=64).contains(&width));
    let (li, sh) = ((lsb / 64) as usize, lsb % 64);
    let lo = w.get(li).copied().unwrap_or(0) >> sh;
    let hi = if sh != 0 {
        w.get(li + 1).copied().unwrap_or(0) << (64 - sh)
    } else {
        0
    };
    let v = lo | hi;
    if width == 64 {
        v
    } else {
        v & ((1u64 << width) - 1)
    }
}

/// Write `width` (1..=64) bits of `val` starting at bit `lsb`; bits beyond the slice are dropped.
pub fn set_bits(w: &mut [u64], lsb: u32, width: u32, val: u64) {
    debug_assert!((1..=64).contains(&width));
    let mask = if width == 64 { !0 } else { (1u64 << width) - 1 };
    let val = val & mask;
    let (li, sh) = ((lsb / 64) as usize, lsb % 64);
    if let Some(x) = w.get_mut(li) {
        *x = (*x & !(mask << sh)) | (val << sh);
    }
    if sh != 0
        && sh + width > 64
        && let Some(x) = w.get_mut(li + 1)
    {
        let m = mask >> (64 - sh);
        *x = (*x & !m) | (val >> (64 - sh));
    }
}

/// Lower-case hex of a `bits`-wide value, as `%h` without leading zero stripping.
pub fn to_hex(w: &[u64], bits: u32) -> String {
    let digits = (bits as usize).div_ceil(4).max(1);
    (0..digits)
        .rev()
        .map(|d| {
            let nib = get_bits(w, (d * 4) as u32, 4) as u32;
            char::from_digit(nib, 16).unwrap_or('?')
        })
        .collect()
}

/// Named access to a model's top-level ports. Generated models implement this over their
/// fields; the typed accessors below are provided on top.
pub trait PortAccess {
    /// All top-level ports, in declaration order.
    fn ports() -> &'static [PortInfo]
    where
        Self: Sized;
    /// Value of port `name` as limbs, or `None` if there is no such port.
    fn port(&self, name: &str) -> Option<&[u64]>;
    /// Mutable value of port `name`.
    fn port_mut(&mut self, name: &str) -> Option<&mut [u64]>;
    /// Width of port `name`.
    fn port_width(&self, name: &str) -> Option<u32>;

    /// Port value as `u64` (low 64 bits).
    ///
    /// # Panics
    /// If the port does not exist.
    fn get_u64(&self, name: &str) -> u64 {
        self.port(name)
            .unwrap_or_else(|| panic!("no port '{name}'"))
            .first()
            .copied()
            .unwrap_or(0)
    }
    /// Port value as `u128` (low 128 bits).
    fn get_u128(&self, name: &str) -> u128 {
        let w = self
            .port(name)
            .unwrap_or_else(|| panic!("no port '{name}'"));
        let lo = w.first().copied().unwrap_or(0) as u128;
        let hi = w.get(1).copied().unwrap_or(0) as u128;
        lo | (hi << 64)
    }
    /// Set a port from `u64`, masking to its width and clearing higher limbs.
    ///
    /// # Panics
    /// If the port does not exist.
    fn set_u64(&mut self, name: &str, v: u64) {
        self.set_u128(name, v as u128);
    }
    /// Set a port from `u128`, masking to its width.
    fn set_u128(&mut self, name: &str, v: u128) {
        let bits = self
            .port_width(name)
            .unwrap_or_else(|| panic!("no port '{name}'"));
        let w = self.port_mut(name).expect("port exists");
        for (i, x) in w.iter_mut().enumerate() {
            *x = match i {
                0 => v as u64,
                1 => (v >> 64) as u64,
                _ => 0,
            };
        }
        mask_to_width(w, bits);
    }
    /// A one-bit port as `bool`.
    fn get_bool(&self, name: &str) -> bool {
        self.get_u64(name) & 1 != 0
    }
    /// Set a one-bit port.
    fn set_bool(&mut self, name: &str, v: bool) {
        self.set_u64(name, v as u64);
    }
}

// ---------------------------------------------------------------------------------------
// Tracing from a Rust main
// ---------------------------------------------------------------------------------------

/// A waveform file attached to one model: `VerilatedVcdC` / `VerilatedFstC` / `VerilatedSaifC`
/// as a testbench uses them.
///
/// ```ignore
/// ctx.trace_ever_on(true);                       // before the model is created
/// let mut top = Vtop::new(&ctx);
/// let mut tfp = TraceFile::vcd(&mut top, "wave.vcd", 99)?;   // topp->trace(tfp, 99); tfp->open()
/// loop { top.eval(); tfp.dump(&mut top, ctx.time()); }       // tfp->dump(time)
/// tfp.close()?;                                              // tfp->close()
/// ```
///
/// Departure: `dump` takes the model (the C++ `VerilatedVcdC` keeps pointers into it from
/// `trace()`), and `trace` is not callable on a model twice with the same file.
pub struct TraceFile<B: Backend> {
    tracer: Tracer<B>,
}

/// What a testbench sets on `VerilatedVcdC` before `open`: `trace(tfp, levels)`,
/// `set_time_unit`, `set_time_resolution` and (VCD only) `rolloverSize`.
#[derive(Clone, Debug)]
pub struct TraceOptions {
    /// Hierarchy levels to trace (`trace(tfp, levels)`); 99 is "all".
    pub levels: u32,
    /// `set_time_unit("1ns")`: the unit of the `dump` times (default: the context's).
    pub time_unit: Option<String>,
    /// `set_time_resolution("1ps")`: the `$timescale` (default: the context's).
    pub time_resolution: Option<String>,
    /// `rolloverSize(n)`: continue in the next `<name>_catNNNN.vcd` once more than `n` bytes
    /// are flushed to the current one; 0 is off. Only a VCD rolls over.
    pub rollover_size: u64,
}

impl Default for TraceOptions {
    fn default() -> Self {
        Self {
            levels: 99,
            time_unit: None,
            time_resolution: None,
            rollover_size: 0,
        }
    }
}

impl<B: Backend> TraceFile<B> {
    /// Declare `top`'s signals to a tracer on `backend` and start the file (`topp->trace(tfp,
    /// levels); tfp->open()`). The time unit and resolution come from the model's context.
    pub fn attach<M: VerilatedModel>(top: &mut M, backend: B, levels: u32) -> Self {
        Self::attach_with(
            top,
            backend,
            &TraceOptions {
                levels,
                ..TraceOptions::default()
            },
        )
    }

    /// [`Self::attach`] with the settings made before `open` ([`TraceOptions`]).
    pub fn attach_with<M: VerilatedModel>(top: &mut M, backend: B, opts: &TraceOptions) -> Self {
        let ctx = top.context().clone();
        let mut tracer = Tracer::new(backend);
        tracer.set_time_unit(opts.time_unit.as_deref().unwrap_or(&ctx.timeunit_string()));
        tracer.set_time_resolution(
            opts.time_resolution
                .as_deref()
                .unwrap_or(&ctx.timeprecision_string()),
        );
        tracer.open();
        top.trace(&mut tracer, opts.levels);
        Self { tracer }
    }

    /// `tfp->dump(time)`: write the model's changed signals at `time`.
    pub fn dump<M: VerilatedModel>(&mut self, top: &mut M, time: u64) {
        self.tracer.set_time(time);
        top.trace_dump(&mut self.tracer);
    }

    /// `tfp->flush()`.
    pub fn flush(&mut self) {
        self.tracer.flush();
    }

    /// `tfp->close()`; reports the first I/O error of the file.
    pub fn close(mut self) -> std::io::Result<()> {
        self.tracer.close()
    }

    /// The tracer, for `dumpvars` and the other controls.
    pub fn tracer(&mut self) -> &mut Tracer<B> {
        &mut self.tracer
    }
}

type FileOut = std::io::BufWriter<std::fs::File>;

impl TraceFile<carcilator_trace::vcd::VcdWriter<FileOut>> {
    /// A VCD file at `path` (`VerilatedVcdC`).
    pub fn vcd<M: VerilatedModel>(
        top: &mut M,
        path: impl AsRef<std::path::Path>,
        levels: u32,
    ) -> std::io::Result<Self> {
        Self::vcd_with(
            top,
            path,
            &TraceOptions {
                levels,
                ..TraceOptions::default()
            },
        )
    }

    /// A VCD file at `path` with the settings made before `open`. With a `rollover_size` the
    /// header is `<stem>_cat0000.vcd` and the dump continues in `_cat0001`, `_cat0002`, ...
    pub fn vcd_with<M: VerilatedModel>(
        top: &mut M,
        path: impl AsRef<std::path::Path>,
        opts: &TraceOptions,
    ) -> std::io::Result<Self> {
        use carcilator_trace::vcd::{VcdWriter, next_cat_name};
        let create = |p: &str| std::fs::File::create(p).map(std::io::BufWriter::new);
        let name = path.as_ref().to_string_lossy().into_owned();
        let backend = if opts.rollover_size > 0 {
            let first = next_cat_name(&name);
            VcdWriter::new(create(&first)?)
                .with_rollover(opts.rollover_size, first, move |p| create(p))
        } else {
            VcdWriter::new(create(&name)?)
        };
        Ok(Self::attach_with(top, backend, opts))
    }
}

impl TraceFile<carcilator_trace::fst::FstWriter<std::fs::File>> {
    /// An FST file at `path` (`VerilatedFstC`).
    pub fn fst<M: VerilatedModel>(
        top: &mut M,
        path: impl AsRef<std::path::Path>,
        levels: u32,
    ) -> std::io::Result<Self> {
        Self::fst_with(
            top,
            path,
            &TraceOptions {
                levels,
                ..TraceOptions::default()
            },
        )
    }

    /// [`Self::fst`] with the settings made before `open` (a rollover size is ignored).
    pub fn fst_with<M: VerilatedModel>(
        top: &mut M,
        path: impl AsRef<std::path::Path>,
        opts: &TraceOptions,
    ) -> std::io::Result<Self> {
        let f = std::fs::File::create(path)?;
        Ok(Self::attach_with(
            top,
            carcilator_trace::fst::FstWriter::new(f),
            opts,
        ))
    }
}

impl TraceFile<carcilator_trace::saif::SaifWriter<FileOut>> {
    /// A SAIF file at `path` (`VerilatedSaifC`).
    pub fn saif<M: VerilatedModel>(
        top: &mut M,
        path: impl AsRef<std::path::Path>,
        levels: u32,
    ) -> std::io::Result<Self> {
        Self::saif_with(
            top,
            path,
            &TraceOptions {
                levels,
                ..TraceOptions::default()
            },
        )
    }

    /// [`Self::saif`] with the settings made before `open` (a rollover size is ignored).
    pub fn saif_with<M: VerilatedModel>(
        top: &mut M,
        path: impl AsRef<std::path::Path>,
        opts: &TraceOptions,
    ) -> std::io::Result<Self> {
        let f = std::io::BufWriter::new(std::fs::File::create(path)?);
        Ok(Self::attach_with(
            top,
            carcilator_trace::saif::SaifWriter::new(f),
            opts,
        ))
    }
}
