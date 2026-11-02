# Rust API vs the C++ compatibility shim

User rule (2026-11-01): the model API is Rust; the C ABI is for DPI/VPI only. The test-only C++
layer (`crates/carcilator-vpi/include/verilated*.h`, the generated `V<top>.h`, `shim.rs`,
`c/shim.c`) exists so Verilator's own C++ testbenches run unmodified. Nothing may be reachable
only through it. This page lists every capability the shim exposes, the Rust call that gives it,
and the test that exercises the Rust call.

"Before" is the state at integ/v12 800fcb1. "After" is this lane's result (columns are filled in
by the later sections of this file).

## Inventory

Legend for the Rust column: **yes** = a public, safe Rust call existed before; **raw** = reachable
only through `ContextRef::with` / public fields of `Context` or through `unsafe`/C-ABI calls;
**missing** = no Rust equivalent.

### VerilatedContext / Verilated statics

| # | C++ shim (verilated.h) | Rust before | Status before |
|---|---|---|---|
| 1 | `time()`, `time(t)`, `timeInc(n)`, `vl_time_stamp64()` | `ContextRef::{time,set_time,time_inc}` | yes |
| 2 | `timeunit()`, `timeprecision()` | `ContextRef::{timeunit,timeprecision,set_*,*_string}` | yes |
| 3 | `commandArgs(argc, argv)` | `ContextRef::command_args(&[..])` | yes |
| 4 | args / plusargs match (`commandArgsPlusMatch`, `$test$plusargs`) | `Context::{arg_plus_match,test_plusargs,value_plusargs}` | raw |
| 5 | `gotFinish()`, `gotFinish(f)` | `ContextRef::{got_finish,set_got_finish}` | yes |
| 6 | `gotError()` (`gotError(f)`) | `ContextRef::{got_error,set_got_error}` | yes |
| 7 | `randReset(n)` / `randReset()` | `set_rand_reset` only | missing getter |
| 8 | `randSeed(n)` / `randSeed()` | `ContextRef::{rand_seed,set_rand_seed}` | yes |
| 9 | `threads(n)` / `threads()` | `ContextRef::{threads,set_threads}` | yes |
| 10 | `assertOn(flag)` / `assertOn()`, `assertCtl*` | `Context::{assert, assert_ctl, assert_ctl_get}` | raw |
| 11 | `fatalOnError(flag)` / `fatalOnError()` | `set_fatal_on_error` only | missing getter |
| 12 | `errorCount()`, `errorLimit(n)` / `errorLimit()` | `set_error_limit` only; `Context::error_count` field | raw |
| 13 | `fatalOnVpiError(flag)` (`Verilated::`, `VerilatedContext::`) | `carcilator_vpi::set_fatal_on_error` (process global, no getter) | yes (global) |
| 14 | `traceEverOn(flag)` | `ContextRef::trace_ever_on` | yes |
| 15 | `statsPrintSummary()`, `quiet(flag)` | `ContextRef::stats_print_summary`; `Context::quiet` field | raw (quiet) |
| 16 | `debug(n)`, `internalsDump()`, `scopesDump()` | none | missing |
| 17 | `vl_fatal`, `vl_stop`, `vl_finish`, `VL_PRINTF` | `Context::{fatal,stop,finish,print}` via `ContextRef::with`; `model::vl_finish` | raw |

### Model (`V<top>`, `VerilatedModel`)

| # | C++ shim | Rust before | Status before |
|---|---|---|---|
| 18 | `Vtop(contextp, name)`, `name()`, `modelName()`, `contextp()` | `VerilatedModel::{new,with_name,name,model_name,context}` | yes |
| 19 | `eval()`, `eval_step()`, `eval_end_step()`, `final()` | `VerilatedModel::{eval,eval_step,eval_end_step,final_}` | yes |
| 20 | `eventsPending()`, `nextTimeSlot()` | `VerilatedModel::{events_pending,next_time_slot}` | yes |
| 21 | top-level port read/write by name (`topp->clk = 1`) | `PortAccess::{get_*,set_*,port,port_mut}` | yes |
| 22 | public (non-port) signals, parameters, `rootp->...` | none (only through the C `vpi_*` ABI) | missing |

### VerilatedVpi and the `vpi_*` objects a test's C++ main calls

| # | C++ shim / C ABI | Rust before | Status before |
|---|---|---|---|
| 23 | `vpi_handle_by_name`, `_by_index`, `_by_multi_index`, `vpi_handle(vpiScope/..)` | none (C ABI, raw handles) | missing |
| 24 | `vpi_iterate` / `vpi_scan`: scopes, variables, parameters, ranges, array elements, struct members | none | missing |
| 25 | `vpi_get` / `vpi_get_str` properties (type, size, direction, signed, names, ranges) | none | missing |
| 26 | `vpi_get_value`, all `vpi*Val` formats | none | missing |
| 27 | `vpi_put_value`: formats, `vpiNoDelay`, `vpiInertialDelay`, force/release | none | missing |
| 28 | `vpi_register_cb` for value change, `cbAfterDelay`, `cbNextSimTime`, `cbReadWriteSynch`, `cbReadOnlySynch`, start/end of sim, ... with a closure | none (C function pointers only) | missing |
| 29 | `vpi_remove_cb`, `vpi_release_handle` | none | missing |
| 30 | `VerilatedVpi::callCbs(reason)`, `callValueCbs()`, `callTimedCbs()`, `cbNextDeadline()`, `hasCbs(reason)` | `core::*` private to the crate | missing |
| 31 | `VerilatedVpi::doInertialPuts()`, `evalNeeded()`, `clearEvalNeeded()` | `api::do_inertial_puts` (pub, C-style), flag private | missing |
| 32 | `vpi_get_time`, `vpi_chk_error` (last error) | none | missing |

### Tracing and inline code

| # | C++ shim | Rust before | Status before |
|---|---|---|---|
| 33 | `VerilatedVcdC/FstC tfp; topp->trace(tfp, 99); tfp->open(f); tfp->dump(t); tfp->close()` | `VerilatedModel::{trace,trace_dump}` + `carcilator_trace::Tracer` (the driver main wires them); no helper | raw |
| 34 | `$c("...")` as host C++ (`carc_cpp_<n>`) | none | missing (see the design note below) |

Counts before: 34 rows: 13 with a safe Rust equivalent (yes), 6 raw, 2 with a setter but no getter, 13 missing.

(The rest of this file is filled in below as each section lands.)
