// SPDX-License-Identifier: LGPL-3.0-only OR Artistic-2.0
//! Simulation context.
//!
//! Ports the state and termination behaviour of `VerilatedContext` (`verilated.h:505`,
//! `verilated.cpp:3159-3440`, `3635-3781`) and the user-definable report functions
//! `vl_finish` / `vl_stop` / `vl_fatal` / `vl_warn` / `vl_stop_maybe` /
//! `vl_print_warn_error` (`verilated.cpp:126-243`).
//!
//! Differences from the C++ that are deliberate:
//! * there is no global "current context"; every function takes the context explicitly;
//! * output goes to a [`Sink`] so tests can capture it; the default sink writes through C
//!   stdio (`fwrite(stdout)`), the same stream `VL_PRINTF` and C DPI `printf` use, so
//!   interleaving with foreign code matches Verilator;
//! * `vl_fatal` ends in `std::process::exit(1)` ([`FatalAction::Exit`]) or, for tests, in a
//!   panic carrying the printed `%Error` line ([`FatalAction::Panic`]);
//! * the multithreaded message queue (`VL_*_MT`) is not needed yet, so the `_MT` entry
//!   points are the plain ones.

use crate::rand::{VlRng, pick_random_seed};

/// `file:line` of the Verilog statement that triggered a report.
#[derive(Clone, Copy, Debug)]
pub struct FileLine<'a> {
    /// Source file name (empty means "none", as a null `filename` in C++).
    pub file: &'a str,
    /// Line number.
    pub line: i32,
}

impl<'a> FileLine<'a> {
    /// A location.
    pub const fn new(file: &'a str, line: i32) -> Self {
        Self { file, line }
    }
}

/// Where `VL_PRINTF` output goes.
#[derive(Debug)]
pub enum Sink {
    /// Process stdout (the default).
    Stdout,
    /// Collected in memory (tests).
    Capture(Vec<u8>),
}

/// What `vl_fatal` does after printing `Aborting...`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FatalAction {
    /// `std::exit(1)`, like Verilator.
    Exit,
    /// Panic with the printed `%Error` line (for tests and embedding).
    Panic,
}

/// `$timeformat` state (`VerilatedContext::Serialized` timeFormat*).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TimeFormat {
    /// Units as a power of ten (0..-15), or [`TimeFormat::UNITS_NONE`] meaning "use the
    /// time precision".
    pub units: i32,
    /// Number of decimal places.
    pub precision: i32,
    /// Minimum field width.
    pub width: i32,
    /// Suffix string.
    pub suffix: String,
}

impl TimeFormat {
    /// `VerilatedContext::Serialized::UNITS_NONE`.
    pub const UNITS_NONE: i32 = 99;
}

impl Default for TimeFormat {
    fn default() -> Self {
        Self {
            units: Self::UNITS_NONE,
            precision: 0,
            width: 20,
            suffix: String::new(),
        }
    }
}

/// The simulation context shared by one or more models.
#[derive(Debug)]
pub struct Context {
    /// Current simulation time in units of `time_precision` (`VerilatedContext::time`).
    pub time: u64,
    /// Time unit as a power of ten, e.g. -9 for ns (`timeunit()`).
    pub time_unit: i32,
    /// Time precision as a power of ten, e.g. -12 for ps (`timeprecision()`).
    pub time_precision: i32,
    /// A `$finish` or `$stop` executed.
    pub got_finish: bool,
    /// An error occurred (`$stop`, fatal).
    pub got_error: bool,
    /// Running generated `final` code.
    pub executing_final: bool,
    /// `$stop` / error is fatal (default true).
    pub fatal_on_error: bool,
    /// Number of `$stop`-class errors so far.
    pub error_count: i32,
    /// `+verilator+error+limit+` (default 1).
    pub error_limit: i32,
    /// `+verilator+rand+reset+`: 0 zeros, 1 ones, 2 random.
    pub rand_reset: i32,
    /// `+verilator+quiet`.
    pub quiet: bool,
    /// `$finish(0)` ran: nothing is printed for the finish (LRM 20.2).
    pub finish_quiet: bool,
    /// The 20.2 diagnostic level of the last `$finish`/`$fatal` (0 nothing, 1 location and time, 2 adds the
    /// statistics); a design that sets none runs at the LRM default 1, `--verilator-compat` sets 2
    /// (Verilator's full report).
    pub finish_level: u8,
    /// `--converge-limit` the model was built with (default 100).
    pub converge_limit: u32,
    /// `$timeformat` state.
    pub time_format: TimeFormat,
    /// Arguments passed to [`Context::command_args`] (without the program name).
    pub command_args: Vec<String>,
    /// What `vl_fatal` does at the end.
    pub fatal_action: FatalAction,
    /// Output sink.
    pub out: Sink,
    /// `VerilatedContext::threads()` (number of eval threads, default 1).
    pub threads: u32,
    /// `traceEverOn`: a model may be traced.
    pub trace_ever_on: bool,
    /// `dumpfile()`: the name `$dumpfile` set, which the first `$dumpvars` opens.
    pub dumpfile: String,
    /// The first `$dumpvars` ran (`__Vm_dumperp` exists): later ones do nothing.
    pub dump_tried: bool,
    /// Assertion-control state (`$assertcontrol`, `+verilator+noassert`).
    pub assert: crate::assertctl::AssertState,
    /// Writes to the output so far (wrapping): a generated unit that must not be skipped after a run
    /// that printed compares it before and after the run (lane v8-vx).
    pub fx: u32,
    /// The assertion-control state when [`Context::assert_changed`] last looked.
    assert_seen: crate::assertctl::AssertState,
    /// Per-assertion states once a scoped assertion control ran, and the rule count they were made for.
    pub(crate) assert_cache:
        std::collections::HashMap<(String, String), crate::assertctl::AssertState>,
    pub(crate) assert_cache_n: usize,
    pub(crate) files: crate::fileio::FileTable,
    /// The descriptor table of generated native models (`$fopen` and friends), shared by static and event-driven code: a descriptor
    /// opened in an `initial` block and written by a statically scheduled `always` block is one file (LRM 21.3.1). The interpreter
    /// keeps `files`.
    pub nfiles: crate::native::fileio::Files,
    /// The instances of the model's foreign modules (`crate::foreign`): each its own value, owned by this context.
    pub foreign: crate::foreign::Slots,
    /// Functional coverage (covergroups).
    pub cov: crate::cov::CovDb,
    pub(crate) args_loaded: bool,
    pub(crate) magic_cleared: bool,
    pub(crate) rand_seed: i32,
    pub(crate) rng: VlRng,
    pub(crate) rng_valid: bool,
    /// Per-process RNGs (IEEE 1800-2023 18.14.1), indexed by the scheduler's slot (thread id + 1).
    pub(crate) proc_rngs: Vec<crate::rand::ProcRng>,
    /// Per-process RNGs of static units that draw numbers (slots `0x8000_0000 | index`).
    pub(crate) unit_rngs: Vec<crate::rand::ProcRng>,
    /// The slot of each such unit by its number (0: not looked up yet).
    pub(crate) unit_slots: Vec<u32>,
    /// The slot of the running process (0: none, the initialisation RNG `rng`).
    pub cur_rng: u32,
    /// One global stream shared by every process (Verilator's `vl_thread_rng`), not per-process
    /// RNGs: `--legacy-random-stream`.
    pub(crate) rng_legacy: bool,
    pub(crate) rng_base: Option<u64>,
    /// Slot of the process with a key (`rng_set_key`, `rng_scope_key`).
    pub(crate) rng_keys: std::collections::HashMap<u64, u32>,
    pub(crate) prog_cache: crate::solve::ProgCache,
    pub(crate) no_unsatconstr: bool,
    start: std::time::Instant,
}

impl Default for Context {
    fn default() -> Self {
        Self::new()
    }
}

impl Context {
    /// A fresh context. Defaults follow the 5.053 reference tree: seed 1
    /// (`verilated.h:565`, "default 1; +verilator+seed+0 picks at parse time"), time unit
    /// and precision 1ps (`Serialized::Serialized`), converge limit 100.
    pub fn new() -> Self {
        Self {
            time: 0,
            time_unit: -12,
            time_precision: -12,
            got_finish: false,
            got_error: false,
            executing_final: false,
            fatal_on_error: true,
            error_count: 0,
            error_limit: 1,
            rand_reset: 0,
            quiet: false,
            finish_quiet: false,
            finish_level: 1,
            converge_limit: 100,
            time_format: TimeFormat::default(),
            command_args: Vec::new(),
            fatal_action: FatalAction::Exit,
            out: Sink::Stdout,
            threads: 1,
            trace_ever_on: false,
            dumpfile: String::new(),
            dump_tried: false,
            assert: crate::assertctl::AssertState::default(),
            fx: 0,
            assert_seen: crate::assertctl::AssertState::default(),
            assert_cache: std::collections::HashMap::new(),
            assert_cache_n: 0,
            files: crate::fileio::FileTable::new(),
            nfiles: crate::native::fileio::Files::new(),
            foreign: crate::foreign::Slots::default(),
            cov: crate::cov::CovDb::new(),
            args_loaded: false,
            magic_cleared: false,
            rand_seed: 1,
            rng: VlRng::new(0),
            rng_valid: false,
            proc_rngs: Vec::new(),
            unit_rngs: Vec::new(),
            unit_slots: Vec::new(),
            cur_rng: 0,
            rng_legacy: false,
            rng_base: None,
            rng_keys: std::collections::HashMap::new(),
            prog_cache: Default::default(),
            no_unsatconstr: false,
            start: std::time::Instant::now(),
        }
    }

    /// A context whose output is captured in memory and whose fatal errors panic.
    pub fn for_test() -> Self {
        let mut c = Self::new();
        c.out = Sink::Capture(Vec::new());
        c.fatal_action = FatalAction::Panic;
        c
    }

    /// Captured output so far (empty unless the sink is [`Sink::Capture`]).
    pub fn captured(&self) -> &[u8] {
        match &self.out {
            Sink::Capture(v) => v,
            Sink::Stdout => &[],
        }
    }

    /// Take (and clear) the captured output.
    pub fn take_captured(&mut self) -> Vec<u8> {
        match &mut self.out {
            Sink::Capture(v) => std::mem::take(v),
            Sink::Stdout => Vec::new(),
        }
    }

    /// `VL_PRINTF`.
    pub fn print(&mut self, bytes: &[u8]) {
        self.fx = self.fx.wrapping_add(1);
        match &mut self.out {
            Sink::Stdout => crate::fileio::c_stdout_write(bytes),
            Sink::Capture(v) => v.extend_from_slice(bytes),
        }
    }

    /// True once after the assertion-control state changed (`$assertoff` and friends): the units that
    /// skip while their last run was silent run again, since the state decides whether they report.
    #[inline]
    pub fn assert_changed(&mut self) -> bool {
        if self.assert == self.assert_seen {
            return false;
        }
        self.assert_seen = self.assert.clone();
        true
    }

    /// The first `$dumpvars` (`_traceDumpOpen`): the file to open. Later calls give `None`, and so
    /// does a call with no `$dumpfile` before it, which prints Verilator's warning
    /// (`VerilatedContext::dumpfileCheck`).
    pub fn dump_open_request(&mut self) -> Option<String> {
        if std::mem::replace(&mut self.dump_tried, true) {
            return None;
        }
        if self.dumpfile.is_empty() {
            self.print(b"%Warning: $dumpvar ignored as not preceded by $dumpfile\n");
            return None;
        }
        Some(self.dumpfile.clone())
    }

    /// `VerilatedContext::timeWithUnitString` (`verilated.cpp:3428`).
    pub fn time_with_unit_string(&self) -> String {
        timescaled_double(self.sim_time_in_units(), TimescaleFmt::Plain)
    }

    fn sim_time_in_units(&self) -> f64 {
        self.time as f64
            * crate::fmt::time_multiplier(self.time_unit)
            * crate::fmt::time_multiplier(self.time_precision - self.time_unit)
    }

    /// `VerilatedContext::statsPrintSummary` (`verilated.cpp:3795`). The memory and cpu
    /// figures are approximations (wall-clock for cpu, zero MB).
    pub fn stats_print_summary(&mut self) {
        if self.quiet || self.finish_quiet {
            return;
        }
        let name = format!(
            "- S i m u l a t i o n   R e p o r t: Verilator {}\n",
            env!("CARGO_PKG_VERSION")
        );
        self.print(name.as_bytes());
        let endwhy = if self.got_error {
            "$stop"
        } else if self.got_finish {
            "$finish"
        } else {
            "end"
        };
        let wall = self.start.elapsed().as_secs_f64();
        let simtime = self.time_with_unit_string();
        if self.finish_level == 1 && self.got_finish {
            // 20.2 level 1: the simulation time and no statistics
            let l = format!("- Verilator: {endwhy} at {simtime}\n");
            self.print(l.as_bytes());
            return;
        }
        let perf = timescaled_double(
            if wall != 0.0 {
                self.sim_time_in_units() / wall
            } else {
                0.0
            },
            TimescaleFmt::Perf,
        );
        let l1 =
            format!("- Verilator: {endwhy} at {simtime}; walltime {wall:.3} s; speed {perf}/s\n");
        self.print(l1.as_bytes());
        let l2 = format!("- Verilator: cpu {wall:.3} s on 1 threads; allocated 0 MB\n");
        self.print(l2.as_bytes());
    }

    /// `Verilated::runFlushCallbacks`.
    pub fn flush(&mut self) {
        if let Sink::Stdout = self.out {
            crate::fileio::c_stdout_flush();
        }
    }

    // ----- random seed ------------------------------------------------------------------

    /// `randSeed()`.
    pub fn rand_seed(&self) -> i32 {
        self.rand_seed
    }

    /// Continue `from`'s random stream: the draws a model's initialisers made on its own
    /// construction-time context (`int x = $random();`) must not be drawn again by the shared
    /// context the model's steps run on.
    ///
    /// The whole random-number state moves: the initialisation stream, the per-process RNGs and their
    /// keys, and the stream mode (`--legacy-random-stream` is a property of the generated model, set on
    /// its own context at construction, and the steps run on the shared one: without it a `-cc --exe`
    /// driver's native model drew from the per-process RNGs whatever the option said).
    pub fn adopt_rng(&mut self, from: &Context) {
        self.rng = from.rng.clone();
        self.rng_valid = from.rng_valid;
        self.rng_legacy = from.rng_legacy;
        self.rng_base = from.rng_base;
        self.cur_rng = from.cur_rng;
        self.proc_rngs = from.proc_rngs.clone();
        self.unit_rngs = from.unit_rngs.clone();
        self.unit_slots = from.unit_slots.clone();
        self.rng_keys = from.rng_keys.clone();
    }

    /// `randSeed(int)`: sets the seed and makes the thread RNG reseed on next use.
    pub fn set_rand_seed(&mut self, seed: i32) {
        self.rand_seed = seed;
        self.rng_valid = false;
        self.rng_base = None;
        // processes reseed from their keys on next use (forked ones keep what they drew)
        for p in self.proc_rngs.iter_mut().chain(self.unit_rngs.iter_mut()) {
            if p.key != 0 {
                p.rng = None;
            }
        }
    }

    // ----- time -------------------------------------------------------------------------

    /// `timeInc`.
    #[inline]
    pub fn time_inc(&mut self, add: u64) {
        self.time += add;
    }

    /// `timeunit(int)`: accepts the exponent in either sign convention (`-9` or `9`).
    pub fn set_time_unit(&mut self, value: i32) {
        self.time_unit = -value.abs();
    }

    /// `timeprecision(int)`: accepts either sign convention.
    pub fn set_time_precision(&mut self, value: i32) {
        self.time_precision = -value.abs();
    }

    /// `VerilatedContextImp::timeFormatUnits`: falls back to the time precision.
    #[inline]
    pub fn time_format_units(&self) -> i32 {
        if self.time_format.units == TimeFormat::UNITS_NONE {
            self.time_precision
        } else {
            self.time_format.units
        }
    }

    /// `VL_TIMEFORMAT_IINI` (`$timeformat`): each `Some` field is applied.
    pub fn timeformat(
        &mut self,
        units: Option<i32>,
        precision: Option<i32>,
        suffix: Option<&str>,
        width: Option<i32>,
    ) {
        if let Some(u) = units {
            self.time_format.units = u;
        }
        if let Some(p) = precision {
            self.time_format.precision = p;
        }
        if let Some(s) = suffix {
            self.time_format.suffix = s.to_owned();
        }
        if let Some(w) = width {
            self.time_format.width = w;
        }
    }

    // ----- termination ------------------------------------------------------------------

    /// `vl_print_warn_error` (`verilated.cpp:126`). A message of the form `CODE: text`
    /// (upper-case code) becomes `prefix-CODE: ...`.
    pub fn print_warn_error(&mut self, prefix: &str, fl: FileLine<'_>, msg: &str) {
        let code_len = msg.bytes().take_while(u8::is_ascii_uppercase).count();
        let rest = &msg[code_len..];
        let has_file = !fl.file.is_empty();
        let line = if let Some(text) = rest.strip_prefix(": ") {
            let code = &msg[..code_len];
            if has_file {
                format!("{prefix}-{code}: {}:{}: {text}\n", fl.file, fl.line)
            } else {
                format!("{prefix}-{code}: {text}\n")
            }
        } else if has_file {
            format!("{prefix}: {}:{}: {msg}\n", fl.file, fl.line)
        } else {
            format!("{prefix}: {msg}\n")
        };
        self.print(line.as_bytes());
    }

    /// Write the coverage database (`VerilatedCovContext::write`) when `--coverage` was given and
    /// a covergroup ran: to `+verilator+coverage+file+<name>` or `coverage.dat`.
    pub fn write_coverage(&mut self) {
        self.write_coverage_to(None);
    }

    /// [`Context::write_coverage`] to `path` (the driver main's `coveragep()->write("path")`).
    pub fn write_coverage_to(&mut self, path: Option<&str>) {
        if !self.cov.write_file || self.cov.is_empty() {
            return;
        }
        let name = path
            .or_else(|| {
                self.command_args
                    .iter()
                    .find_map(|a| a.strip_prefix("+verilator+coverage+file+"))
            })
            .unwrap_or("coverage.dat")
            .to_owned();
        let text = self.cov.write_text();
        if std::fs::write(&name, text).is_err() {
            let msg = format!("%Error: Can't write '{name}'\n");
            self.print(msg.as_bytes());
        }
    }

    /// The diagnostic level of a `$finish`/`$fatal` (IEEE 1800-2023 20.2).
    pub fn set_finish_level(&mut self, level: u8) {
        self.finish_level = level;
        self.finish_quiet = level == 0;
    }

    /// `vl_finish`: prints `- file:line: Verilog $finish` and sets `got_finish`.
    pub fn finish(&mut self, fl: FileLine<'_>) {
        if !self.finish_quiet {
            let line = format!("- {}:{}: Verilog $finish\n", fl.file, fl.line);
            self.print(line.as_bytes());
        }
        self.got_finish = true;
    }

    /// `vl_stop` (`$stop` / `$fatal` reporting).
    pub fn stop(&mut self, fl: FileLine<'_>) {
        if self.got_finish && !self.executing_final {
            return;
        }
        self.got_error = true;
        self.got_finish = true;
        if self.finish_quiet {
            // `$fatal(0)` (20.10, 20.2): the termination prints nothing
            return;
        }
        if self.fatal_on_error {
            self.fatal(fl, "Verilog $stop");
        } else {
            self.print_warn_error("%Error", fl, "Verilog $stop");
            self.flush();
        }
    }

    /// The counting half of `vl_stop_maybe(.., maybe = true)`: true when the error limit lets
    /// the run go on (the note is printed on the first such `$stop`); false when it must stop.
    pub fn stop_ignored(&mut self, fl: FileLine<'_>) -> bool {
        self.error_count += 1;
        if self.error_count < self.error_limit {
            if self.error_count == 1 {
                self.print_warn_error(
                    "-Info",
                    fl,
                    "Verilog $stop, ignored due to +verilator+error+limit",
                );
            }
            return true;
        }
        false
    }

    /// `vl_stop_maybe`: `$stop` honouring `+verilator+error+limit+`.
    pub fn stop_maybe(&mut self, fl: FileLine<'_>, maybe: bool) {
        if maybe {
            if !self.stop_ignored(fl) {
                self.stop(fl);
            }
        } else {
            self.error_count += 1;
            self.stop(fl);
        }
    }

    /// `vl_warn`.
    pub fn warn(&mut self, fl: FileLine<'_>, msg: &str) {
        self.print_warn_error("%Warning", fl, msg);
        self.flush();
    }

    /// `vl_fatal`: report, print `Aborting...`, then exit (or panic, see [`FatalAction`]).
    #[cold]
    #[inline(never)]
    pub fn fatal(&mut self, fl: FileLine<'_>, msg: &str) {
        self.got_error = true;
        self.got_finish = true;
        let before = self.captured().len();
        self.print_warn_error("%Error", fl, msg);
        let printed: String = match &self.out {
            Sink::Capture(v) => String::from_utf8_lossy(&v[before..]).trim_end().to_owned(),
            Sink::Stdout => format!("%Error: {msg}"),
        };
        self.flush();
        self.print(b"Aborting...\n");
        self.flush();
        match self.fatal_action {
            FatalAction::Exit => std::process::exit(1),
            FatalAction::Panic => panic!("{printed}"),
        }
    }

    /// `selfTestClearMagic`: make this context look deleted to [`Self::check_magic`].
    pub fn self_test_clear_magic(&mut self) {
        self.magic_cleared = true;
    }

    /// `VerilatedContext::checkMagic`: a model may not be created in a deleted context.
    pub fn check_magic(&mut self) {
        if self.magic_cleared {
            self.fatal(
                FileLine::new("", 0),
                "Attempt to create model using a bad/deleted VerilatedContext pointer",
            );
        }
    }

    /// `VerilatedContext::addModel`'s time check: models are added at time zero only.
    pub fn check_add_model(&mut self, hier_name: &str) {
        if self.time != 0 {
            let msg = format!(
                "Adding model '{hier_name}' when time is non-zero. ... Suggest check time(), or for restarting model use a new VerilatedContext"
            );
            self.fatal(FileLine::new("", 0), &msg);
        }
    }

    /// Whether [`Self::command_args`] has been called.
    pub fn args_loaded(&self) -> bool {
        self.args_loaded
    }

    // ----- +verilator+ runtime arguments ------------------------------------------------

    /// `commandArgs`: remember `args` (program name excluded) and apply the `+verilator+`
    /// options this skeleton supports: `seed`, `rand+reset`, `error+limit`, `quiet`,
    /// `noassert`-class flags that only affect later milestones are accepted and ignored.
    pub fn command_args<S: AsRef<str>>(&mut self, args: &[S]) {
        self.args_loaded = true;
        for a in args {
            let a = a.as_ref().to_owned();
            self.command_arg_vl(&a);
            self.command_args.push(a);
        }
    }

    fn command_arg_vl(&mut self, arg: &str) {
        let Some(_) = arg.strip_prefix("+verilator+") else {
            return;
        };
        if let Some(v) = self.vl_uint64(arg, "+verilator+error+limit+", 0, i32::MAX as u64) {
            self.error_limit = v as i32;
        } else if arg == "+verilator+quiet" {
            self.quiet = true;
        } else if let Some(v) = self.vl_uint64(arg, "+verilator+rand+reset+", 0, 2) {
            self.rand_reset = v as i32;
        } else if let Some(mut v) = self.vl_uint64(arg, "+verilator+seed+", 0, i32::MAX as u64) {
            // +verilator+seed+0 means "pick a random seed" (verilated.cpp:3697).
            if v == 0 {
                v = pick_random_seed();
            }
            self.set_rand_seed(v as i32);
        } else if arg == "+verilator+assert+lock" {
            self.assert.locked = true;
        } else if arg == "+verilator+noassert" {
            self.assert.no_assert();
        } else if arg == "+verilator+debug"
            || arg.starts_with("+verilator+debugi+")
            || arg.starts_with("+verilator+coverage+file+")
            || arg.starts_with("+verilator+log+file+")
            || arg.starts_with("+verilator+prof+")
            || arg.starts_with("+verilator+solver+file+")
        {
            // Accepted, handled by later milestones.
        } else if let Some(v) = arg.strip_prefix("+verilator+wno+unsatconstr+") {
            self.no_unsatconstr = v != "0";
        } else if let Some(lib) = arg.strip_prefix("+verilator+vpi+") {
            crate::native::vpi::command_arg(self, arg, lib);
        } else if arg == "+verilator+V" || arg == "+verilator+version" || arg == "+verilator+help" {
            self.fatal(
                FileLine::new("COMMAND_LINE", 0),
                "Exiting due to command line argument (not an error)",
            );
        } else {
            let msg = format!("Unknown runtime argument: {arg}");
            self.fatal(FileLine::new("COMMAND_LINE", 0), &msg);
        }
    }

    /// `commandArgVlUint64`: `Some(value)` if `arg` starts with `prefix`; fatal if the
    /// rest is not an unsigned integer in `min..=max`.
    fn vl_uint64(&mut self, arg: &str, prefix: &str, min: u64, max: u64) -> Option<u64> {
        let rest = arg.strip_prefix(prefix)?;
        let fail = |this: &mut Self, extra: &str| {
            let mut msg = format!("Argument '{prefix}' must be an unsigned integer");
            if min != 0 {
                msg.push_str(&format!(", greater than {}", min - 1));
            }
            if max != u64::MAX {
                msg.push_str(&format!(", less than {}", max + 1));
            }
            if !extra.is_empty() {
                msg.push_str(". ");
                msg.push_str(extra);
            }
            this.fatal(FileLine::new("COMMAND_LINE", 0), &msg);
        };
        if rest.bytes().any(|c| !c.is_ascii_digit()) {
            fail(self, "");
        }
        let v = match rest.parse::<u64>() {
            Ok(v) => v,
            Err(_) => {
                fail(self, "Value out of range of uint64_t");
                0
            }
        };
        if v < min || v > max {
            fail(self, "");
        }
        Some(v)
    }
}

enum TimescaleFmt {
    /// `"%0.0f%s"`.
    Plain,
    /// `"%0.3f %s"`.
    Perf,
}

/// `vl_timescaled_double` (`verilated.cpp:3126`).
fn timescaled_double(value: f64, fmt: TimescaleFmt) -> String {
    let (suffix, scaled) = if value >= 1e0 {
        ("s", value)
    } else if value >= 1e-3 {
        ("ms", value * 1e3)
    } else if value >= 1e-6 {
        ("us", value * 1e6)
    } else if value >= 1e-9 {
        ("ns", value * 1e9)
    } else if value >= 1e-12 {
        ("ps", value * 1e12)
    } else if value >= 1e-15 {
        ("fs", value * 1e15)
    } else if value >= 1e-18 {
        ("as", value * 1e18)
    } else {
        ("s", value)
    };
    match fmt {
        TimescaleFmt::Plain => format!("{scaled:.0}{suffix}"),
        TimescaleFmt::Perf => format!("{scaled:.3} {suffix}"),
    }
}
