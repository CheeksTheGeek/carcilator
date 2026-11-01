// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Generated-`main` support: the simulation driver Verilator emits for `--binary` / `--main`
//! (`src/V3EmitCMain.cpp:30-165`) and the timed variant of the regression driver
//! (`test_regress/driver.py:2200-2400`).
//!
//! A generated `fn main()` is `std::process::exit(run_main::<Vtop>(&MainOptions::default()))`.
//!
//! Behaviour kept from the C++ main:
//! * order: context, `traceEverOn`, `threads`, `commandArgs`, model construction, then
//!   `while !gotFinish { eval; if timing && !eventsPending break; time = nextSlot }`;
//! * the next slot is `nextTimeSlot()` when the design has a delay scheduler, else
//!   `time + 1`;
//! * leaving the loop without `$finish` is silent (Verilator prints only under
//!   `VL_DEBUG`); `final()` and `statsPrintSummary()` still run; the exit code is 0;
//! * `$finish` prints `- file:line: Verilog $finish` ([`crate::Context::finish`]);
//!   `$stop` and fatal errors end the process with status 1 inside [`crate::Context::fatal`]
//!   (`vl_stop` -> `vl_fatal` -> `std::exit(1)`, `verilated.cpp:126-243`).
//!
//! Deliberate departures: no VPI callbacks in the loop yet (see [`MainHooks`] for the
//! seams the VPI layer uses); `--debug-runtime-timeout` (SIGALRM) is not ported; the
//! plusarg-driven savable-model protocol of the regression driver is not ported.

use crate::context::FileLine;
use crate::model::{ContextRef, VerilatedModel};
use carcilator_trace::{Backend, Tracer};

/// Options baked into a generated main (the `v3Global.opt` fields it reads).
#[derive(Clone, Debug)]
pub struct MainOptions {
    /// Command line arguments after the program name; `None` reads `std::env::args()`.
    pub args: Option<Vec<String>>,
    /// `--threads`.
    pub threads: u32,
    /// `--trace*`: call `traceEverOn(true)`.
    pub trace: bool,
    /// `--main-top-name` (`"-"` means the empty string).
    pub top_name: String,
    /// Print `statsPrintSummary()` at the end (Verilator always does for `--main`).
    pub stats: bool,
}

impl Default for MainOptions {
    fn default() -> Self {
        Self {
            args: None,
            threads: 1,
            trace: false,
            top_name: "TOP".to_owned(),
            stats: true,
        }
    }
}

/// Seams around the time loop, used by VPI callbacks and waveform dumping.
pub trait MainHooks<M: VerilatedModel> {
    /// After the model is built, before the loop (VPI `cbStartOfSimulation`).
    fn start(&mut self, _top: &mut M) {}
    /// Start of every iteration (VPI timed and `cbNextSimTime` callbacks).
    fn before_eval(&mut self, _top: &mut M) {}
    /// After `eval()` (VPI value-change and end-of-time callbacks, trace dump).
    fn after_eval(&mut self, _top: &mut M) {}
    /// The earliest time a hook needs to run again (`VerilatedVpi::cbNextDeadline`).
    fn next_deadline(&mut self) -> Option<u64> {
        None
    }
    /// After `final()` (VPI `cbEndOfSimulation`).
    fn end(&mut self, _top: &mut M) {}
}

/// No hooks.
pub struct NoHooks;
impl<M: VerilatedModel> MainHooks<M> for NoHooks {}

/// The generated `main()`: build the context and model from `opts`, simulate, return the
/// process exit status.
pub fn run_main<M: VerilatedModel>(opts: &MainOptions) -> i32 {
    run_main_hooked::<M, _>(opts, &mut NoHooks)
}

/// [`run_main`] with [`MainHooks`].
pub fn run_main_hooked<M: VerilatedModel, H: MainHooks<M>>(
    opts: &MainOptions,
    hooks: &mut H,
) -> i32 {
    let ctx = ContextRef::new();
    run_main_in::<M, H>(&ctx, opts, hooks)
}

/// [`run_main_hooked`] on a caller-provided context (tests pass a capturing one).
pub fn run_main_in<M: VerilatedModel, H: MainHooks<M>>(
    ctx: &ContextRef,
    opts: &MainOptions,
    hooks: &mut H,
) -> i32 {
    if opts.trace {
        ctx.trace_ever_on(true);
    }
    ctx.set_threads(opts.threads);
    match &opts.args {
        Some(a) => ctx.command_args(a),
        None => ctx.command_args(&std::env::args().skip(1).collect::<Vec<_>>()),
    }
    let name = if opts.top_name == "-" {
        ""
    } else {
        &opts.top_name
    };
    let mut top = M::with_name(ctx, name);
    hooks.start(&mut top);
    simulate(&mut top, hooks);
    top.final_();
    ctx.with(|c| c.write_coverage());
    hooks.end(&mut top);
    if opts.stats {
        ctx.stats_print_summary();
    }
    0
}

/// The `while (!gotFinish)` loop of the emitted main.
pub fn simulate<M: VerilatedModel, H: MainHooks<M>>(top: &mut M, hooks: &mut H) {
    let ctx = top.context().clone();
    while !ctx.got_finish() {
        hooks.before_eval(top);
        top.eval();
        hooks.after_eval(top);
        // Verilator's `eventsPending()` is false once `$finish` ran: the time stays.
        if M::TIMING && (!top.events_pending() || ctx.got_finish()) {
            break;
        }
        let mut next = if M::TIMING {
            top.next_time_slot()
        } else {
            ctx.time() + 1
        };
        if let Some(d) = hooks.next_deadline() {
            next = next.min(d);
        }
        ctx.set_time(next);
    }
}

/// Dump hooks for a [`Tracer`]: `topp->trace(tfp, 99); tfp->open(); ... tfp->dump(time)`.
pub struct TraceHooks<'a, B: Backend> {
    /// The open tracer.
    pub tracer: &'a mut Tracer<B>,
}

impl<M: VerilatedModel, B: Backend> MainHooks<M> for TraceHooks<'_, B> {
    fn after_eval(&mut self, top: &mut M) {
        self.tracer.set_time(top.context().time());
        top.trace_dump(self.tracer);
    }
}

/// Settings of the regression-driver main (`driver.py:2236-2400`) for tests that need a
/// bounded run: `sim_time` ticks of `time_multiplier` precision units.
#[derive(Clone, Copy, Debug)]
pub struct BoundedRun {
    /// `self.sim_time` (default 1100).
    pub sim_time: u64,
    /// `MAIN_TIME_MULTIPLIER`.
    pub time_multiplier: u64,
}

impl Default for BoundedRun {
    fn default() -> Self {
        Self {
            sim_time: 1100,
            time_multiplier: 1,
        }
    }
}

/// The driver's timing-style loop: `eval`, then jump to the next slot, bounded by
/// `sim_time`; with a `clk` toggled once per whole cycle when no earlier event is pending.
/// Afterwards a missing `$finish` is `vl_fatal(.., "main", "%Error: Timeout; never got a
/// $finish")` (exit status 1). Returns the exit code (0).
///
/// `toggle_clk`: `Some(f)` mirrors the `'clk' in self._inputs` branch.
pub fn run_bounded<M: VerilatedModel>(
    top: &mut M,
    run: BoundedRun,
    mut toggle_clk: Option<&mut dyn FnMut(&mut M)>,
) -> i32 {
    let ctx = top.context().clone();
    let limit = run.sim_time * run.time_multiplier;
    while (toggle_clk.is_none() || ctx.time() < limit) && !ctx.got_finish() {
        top.eval();
        match toggle_clk.as_deref_mut() {
            Some(f) => {
                let cycles = ctx.time() / run.time_multiplier;
                let mut new_time = (cycles + 1) * run.time_multiplier;
                if top.events_pending() && top.next_time_slot() / run.time_multiplier <= cycles {
                    new_time = top.next_time_slot();
                } else {
                    f(top);
                }
                ctx.set_time(new_time);
            }
            None => {
                if !top.events_pending() || ctx.got_finish() {
                    break;
                }
                ctx.set_time(top.next_time_slot());
            }
        }
    }
    if !ctx.got_finish() {
        ctx.with(|c| {
            c.fatal(
                FileLine::new("main.rs", 0),
                "%Error: Timeout; never got a $finish",
            )
        });
    }
    top.final_();
    0
}
