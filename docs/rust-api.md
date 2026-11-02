# Rust API vs the C++ compatibility shim

User rule (2026-11-01): the model API is Rust; the C ABI is for DPI/VPI only. The test-only C++
layer (`crates/carcilator-vpi/include/verilated*.h`, the generated `V<top>.h`, `shim.rs`,
`c/shim.c`) exists so Verilator's own C++ testbenches run unmodified. Nothing may be reachable
only through it. This page lists every capability the shim exposes, the Rust call that gives it,
and the test that exercises the Rust call.

"Before" is the state at integ/v12 800fcb1. "After" is lane v7-rustapi; rows 35-37 and the
changes to rows 10, 15, 16 and 33 are lane v8-rustapi2.

Legend: **yes** = a public, safe Rust call; **raw** = reachable only through
`ContextRef::with`, public fields of `Context`, or `unsafe`/C-ABI calls; **missing** = no Rust
equivalent; **n/a** = the shim's own version is a stub that does nothing.

## Inventory

### VerilatedContext / Verilated statics

| # | C++ shim (verilated.h) | Rust equivalent (after) | Before | After | Test |
|---|---|---|---|---|---|
| 1 | `time()`, `time(t)`, `timeInc(n)`, `vl_time_stamp64()` | `ContextRef::{time,set_time,time_inc}` | yes | yes | every port |
| 2 | `timeunit()`, `timeprecision()` | `ContextRef::{timeunit,timeprecision,set_*,*_string}` | yes | yes | `model_api::context_accessors` |
| 3 | `commandArgs(argc, argv)` | `ContextRef::command_args(&[..])` | yes | yes | `model_api::testbench_runs_to_finish` |
| 4 | args / plusargs match (`commandArgsPlusMatch`, `$test$plusargs`) | `ContextRef::{plus_match,test_plusargs,value_plusargs}` | raw | yes | `model_api::context_controls_round_trip` |
| 5 | `gotFinish()`, `gotFinish(f)` | `ContextRef::{got_finish,set_got_finish}` | yes | yes | `repetitive_cbs` |
| 6 | `gotError()` | `ContextRef::{got_error,set_got_error}` | yes | yes | `model_api::testbench_runs_to_finish` |
| 7 | `randReset(n)` / `randReset()` | `ContextRef::{set_rand_reset,rand_reset}` | setter only | yes | `context_controls_round_trip` |
| 8 | `randSeed(n)` / `randSeed()` | `ContextRef::{rand_seed,set_rand_seed}` | yes | yes | `model_api::context_accessors` |
| 9 | `threads(n)` / `threads()` | `ContextRef::{threads,set_threads}` | yes | yes | `model_api::context_accessors` |
| 10 | `assertOn(flag)` / `assertOn()`, `assertCtl*` | `ContextRef::{assert_on,set_assert_on,assert_ctl,assert_ctl_get}`; `+verilator+assert+lock` through `command_args`. `set_assert_on(false)` clears the `AssertState` the generated assertions query (`AssertQuery::On/AnyOn`), and only on that context. The shim gives a C++ `VerilatedContext` that no model was built on its own Rust context for `assertOn` / `commandArgsAdd` (v8-rustapi2) | raw | yes | `context_controls_round_trip`, `assert_on_is_per_context_and_lockable`; t_assert_ctl_arg(_noinl) now run (see the status line below the table) |
| 11 | `fatalOnError(flag)` / `fatalOnError()` | `ContextRef::{set_fatal_on_error,fatal_on_error}` | setter only | yes | `context_controls_round_trip` |
| 12 | `errorCount()`, `errorLimit(n)` / `errorLimit()` | `ContextRef::{error_count,set_error_count,error_limit,set_error_limit}` | raw | yes | `context_controls_round_trip` |
| 13 | `fatalOnVpiError(flag)` | `Vpi::set_fatal_on_error` (process global, as in Verilator) | yes | yes | none (a process-global flag; the shim and `Vpi` call the same function) |
| 14 | `traceEverOn(flag)` | `ContextRef::trace_ever_on` | yes | yes | `trace_main` |
| 15 | `statsPrintSummary()`, `quiet(flag)`, `coveragep()->write(path)` | `ContextRef::{stats_print_summary,quiet,set_quiet,write_coverage,write_coverage_to}` | raw (quiet) | yes | `context_controls_round_trip`, `onetime_cbs` |
| 16 | `debug(n)`, `internalsDump()`, `scopesDump()` | `ContextRef::{scopes_dump,internals_dump}` print Verilator's text (`SCOPE`/`VAR` lines in C-string order) through the context; `Vpi::scopes_dump` returns it as a `String`. `debug(n)` has no Rust form: Verilator's debug output is a build-time (`VL_DEBUG`) feature that no generated model has, so the shim's `debug` is a deliberate no-op | missing | yes | `native::vpi::tests::scopes_dump_is_sorted_like_the_name_maps`; t_vpi_interface_ref_hier (scopes dump compared) |
| 17 | `vl_fatal`, `vl_stop`, `vl_finish`, `VL_PRINTF` | `ContextRef::{fatal,stop,finish,print}`, `Vpi::{stop,finish}` | raw | yes | `context_controls_round_trip`, `forceable_unpacked_struct` |

### Model (`V<top>`, `VerilatedModel`)

| # | C++ shim | Rust equivalent | Before | After | Test |
|---|---|---|---|---|---|
| 18 | `Vtop(contextp, name)`, `name()`, `modelName()`, `contextp()` | `VerilatedModel::{new,with_name,name,model_name,context}` | yes | yes | `model_api` |
| 19 | `eval()`, `eval_step()`, `eval_end_step()`, `final()` | `VerilatedModel::{eval,eval_step,eval_end_step,final_}` | yes | yes | every port |
| 20 | `eventsPending()`, `nextTimeSlot()` | `VerilatedModel::{events_pending,next_time_slot}` | yes | yes | `onetime_cbs` (`generated_main`) |
| 21 | top-level port read/write by name (`topp->clk = 1`) | `PortAccess::{get_*,set_*,port,port_mut}` | yes | yes | every port |
| 22 | public (non-port) signals, parameters | `WithVpi::vpi(\|vpi\| ..)` then `Vpi::{var,var_in,vars,params,get,put,..}` | missing | yes | `values`, `forceable_unpacked_struct` |

### VerilatedVpi and the `vpi_*` objects a test's C++ main calls

`Vpi` is `carcilator_vpi::sim::Vpi`; see the module docs of `sim.rs`. The C ABI (`api.rs`) and
the Rust API are thin layers over the same functions (`value.rs`: formats, puts, force;
`core.rs`: name lookup, iteration, callback queues).

| # | C++ shim / C ABI | Rust equivalent | Before | After | Test |
|---|---|---|---|---|---|
| 23 | `vpi_handle_by_name`, `_by_index`, `_by_multi_index`, `vpi_handle(vpiScope/..)` | `Vpi::{scope,var,var_in,member,index,index_multi,part_select}`, `Var::scope` | missing | yes | `values` (names, `[i]`, `[hi:lo]`, missing names), `forceable_unpacked_struct` (struct members) |
| 24 | `vpi_iterate` / `vpi_scan`: scopes, variables, parameters, ranges, array elements, struct members | `Vpi::{top_scopes,child_scopes,vars,params,members,elements,ranges}` | missing | yes | `values`, `forceable_unpacked_struct` |
| 25 | `vpi_get` / `vpi_get_str` properties | `Var::{name,full_name,size,var_type,type_name,direction,is_signed,is_scalar,is_param,range,bits}`, `Scope::{name,full_name,def_name,kind,time_unit}` | missing | yes | `values` |
| 26 | `vpi_get_value`, all `vpi*Val` formats | `Vpi::{get,get_u64,get_bits}`, `Format`, `Value` | missing | yes | `values` (bin, oct, hex, dec, int, scalar, vector, string, real) |
| 27 | `vpi_put_value`: formats, `vpiNoDelay`, `vpiInertialDelay`, force/release | `Vpi::{put,put_u64,put_inertial,force,release}` | missing | yes | `values` (every format, inertial, force and release of a `forceable` variable), `forceable_unpacked_struct` |
| 28 | `vpi_register_cb` (value change, `cbAfterDelay`, `cbNextSimTime`, `cbReadWriteSynch`, `cbReadOnlySynch`, `cbAtStart/EndOfSimTime`, start/end of sim) with a closure | `Vpi::{on_value_change,on,after_delay,at_time}` | missing | yes | `cb_iter`, `repetitive_cbs`, `onetime_cbs`, `zero_time_cb`, `values` |
| 29 | `vpi_remove_cb`, `vpi_release_handle` | `Vpi::remove_cb`; handles are plain values, nothing to release | missing | yes | `cb_iter`, `repetitive_cbs`, `values` |
| 30 | `VerilatedVpi::callCbs(reason)`, `callValueCbs()`, `callTimedCbs()`, `cbNextDeadline()`, `hasCbs(reason)` | `Vpi::{call_cbs,call_value_cbs,call_timed_cbs,next_deadline,has_cbs}` | missing | yes | `cb_iter`, `repetitive_cbs`, `onetime_cbs`, `values` |
| 31 | `VerilatedVpi::doInertialPuts()`, `evalNeeded()`, `clearEvalNeeded()` | `Vpi::{do_inertial_puts,eval_needed,clear_eval_needed}` | missing | yes | `values` |
| 32 | `vpi_get_time`, `vpi_chk_error` | `Vpi::{time,time_precision,last_error}`, errors returned as `VpiError` | missing | yes | `values`, `onetime_cbs` |

### Tracing and inline code

| # | C++ shim | Rust equivalent | Before | After | Test |
|---|---|---|---|---|---|
| 33 | `VerilatedVcdC/FstC tfp; topp->trace(tfp, 99); tfp->open(f); tfp->dump(t); tfp->close()` | `TraceFile::{vcd,fst,saif,attach}`, `dump(&mut top, t)`, `close()` | raw | yes | `trace_main` (waveform compared with the reference's) |
| 36 | `tfp->set_time_unit(s)`, `set_time_resolution(s)`, `rolloverSize(n)` before `open` | `TraceOptions{levels,time_unit,time_resolution,rollover_size}` with `TraceFile::{vcd,fst,saif}_with` / `attach_with`; a VCD rolls over into `<stem>_cat0000.vcd` (header only), `_cat0001`, ... as `VerilatedVcd::openNextImp` does | recorded, not applied | yes | `trace_options_apply_before_open`, `carcilator-trace` `rollover_splits_header_and_data`, `rollover_file_names`; t_trace_rollover, t_no_trace_top native |
| 35 | `vpi_get_value_array`, `vpi_put_value_array` (IEEE 1800-2023 38.15), all six formats | `Vpi::{get_array,put_array}`, `ArrayFormat`, `ArrayValue`; the C ABI and the Rust API share `array::prepare` (checks and Verilator's messages) | missing | yes | `array::tests` (wrap-around, descending ranges, vector and raw layouts, 69-bit elements, every error text); t_vpi_get_value_array, t_vpi_put_value_array native |
| 34 | `$c("...")` as host C++ (`carc_cpp_<n>`) | `--inline-rust`: the text is Rust and gets `carcilator_rt::inline::InlineCx` (section below) | missing | yes | `crates/carcilator/tests/inline_rust.rs` |

**Counts.** Before: 13 of 34 capabilities had a safe Rust equivalent (6 raw, 2 setter-only,
13 missing). After v7-rustapi: 32 of 34. After v8-rustapi2 and v8-inline: 36 of 36 (row 34 is
`--inline-rust`); row 16's `debug(n)` is a deliberate no-op (there is nothing to print).

Done in v8-dumpforce: `$dumpfile`/`$dumpvars` in native code (`SysFn::DumpFile`/`DumpVars`, the
kernel's model-internal `Dumper`, which uses the same `Tracer` and `Table` as `TraceFile`: opened
by the first `$dumpvars` on the `$dumpfile` name, fed at the end of every eval, closed at the end
of the run; `$dumpon/off/all/flush/limit` are ignored, as in Verilator; `ContextRef::{dumpfile,
set_dumpfile}`), and `forceable` (a `/*verilator forceable*/` or `.vlt forceable` bit-vector
variable or net gets two VPI variables, `<x>__VforceEn` and `<x>__VforceVal`, that a Rust main
reaches through `Vpi::var(..).put`, and a C++ main through `rootp->t__DOT__x__VforceEn`).
Forceable arrays and structs are not done (t_forceable_unpacked_*, t_forceable_array_*).

Not done in v8-rustapi2 (and why): t_assert_ctl_arg's last six lines (concurrent assertions that fire in the time step
that runs `$finish`: the native kernel stops the step at `$finish`) and its `coverage.dat`
(`--coverage-user` `cover` points are not in the Rust coverage database).

## Tests

`crates/carcilator-rt/tests/model_api.rs::context_controls_round_trip` covers the context rows.
`crates/carcilator/tests/rust_vpi_ports.rs` builds each case of `test_regress_rs/vpi/` with
`--exe --vpi` on the native generator (no interpreter, no C++ main, no C VPI library; the test
fails on a hybrid fallback or on `carc_interp` symbols in the binary) and compares the run's
output with `expected.txt`, the stdout of the **reference Verilator** running the original C++
(`LC_ALL=C`; run-time statistics and `VerilatedVpi::dumpCbs` debug lines are dropped on both
sides). The case runs a Rust testbench, `test_regress_rs/t/rsvpi_<case>.rs`, which does what the
C++ `main` and the C VPI library of the original do:

| Case | Mirrors | What it proves |
|---|---|---|
| `zero_time_cb` | `t_vpi_zero_time_cb` | start/end-of-sim callbacks, a zero-delay `cbAfterDelay` registered from a callback |
| `cb_iter` | `t_vpi_cb_iter` | value-change and `cbReadWriteSynch` callbacks that remove and re-register themselves while the lists are walked, fillers that stay |
| `onetime_cbs` | `t_vpi_onetime_cbs` | every timed reason (`AtStartOfSimTime`, `ReadWriteSynch`, `ReadOnlySynch`, `NextSimTime`, `AtEndOfSimTime`) is one-shot, fires at the expected times under the `--binary --vpi` main loop (`vpi_main::generated_main`) |
| `forceable_unpacked_struct` | `t_vpi_forceable_unpacked_struct` | member iteration of a struct (nested), `vpiSize`, put/get through members |
| `repetitive_cbs` | `t_vpi_repetitive_cbs` | a value-change callback through registered / again / removed+re-registered / removed, inertial-free timing driven by `cbAfterDelay` |
| `values` | C++ twin `vpi/values/t_rsvpi_values.cpp` (written for this lane, built with the reference) | scope/variable/parameter iteration, `vpiType`/`vpiSize`/`vpiSigned`/`vpiScalar`, ranges, indices, part selects, missing names, every read format and put format, inertial puts, force/release of a `forceable` variable (the value stays forced after release, LRM 10.6.2), `evalNeeded`, value-change and timed callbacks, `cbNextDeadline`, `hasCbs` |
| `trace_main` | C++ twin `vpi/trace_main/t_rsvpi_trace.cpp` | `TraceFile::vcd` open / dump / close: the VCD equals `VerilatedVcdC`'s (names, widths, types and every value change; ids and scope layout differ) |

Cases were not ported when the original needs a host compiler or a generator feature that is
missing, not an API: `t_vpi_get`, `_var`, `_memory`, `_param`, `_time_cb`, `_module`, ... call
`$c` or a DPI import implemented in the test's C++ (blocked on the `$c` note below);
`t_vpi_dyn_types` and `t_vpi_module_empty` fail natively because the generator does not
register those variables (hierarchical layout, interface variables; `docs/vpi.md`);
`t_wrapper_*` use `$dumpvars` and threads; `t_vpi_force`, `_forceable_var` need forceable nets and 2900 lines of C++ (`vpi_put_value` force on a plain `forceable` variable is covered by `values`).

## What the twin tests changed in the shared VPI code

Running the Rust API against the reference exposed four differences in the code both ABIs
share; all are fixed in `core.rs`/`value.rs` and now agree with Verilator:
`vpi_iterate(vpiReg, scope)` lists parameters too (`VerilatedVpioVarIter` walks every
`VerilatedVar`), a binary-string put sets a bit only for `'1'` (`verilated_vpi.cpp:3986`; a `_`
is a zero), `vpiSize` of a `real` is 1, and `vpiStringVal` is bytes (a variable's bytes need
not be UTF-8). `cbNextSimTime` callbacks are now removable (the handle carried time 0, the key
was the registration time).

## The Rust form of `$c` / `$cpure` (`--inline-rust`)

Decision (2026-11-02): the Rust form of `$c` hands the body a **scoped handle**. No thread-local
pointer, no `unsafe` in user code. The C++ `$c` (host C++ compiled as `carc_cpp_<n>` against the
test-only shim headers, `dpi_lib::inline_c_glue`) is unchanged and stays the default; the option
`--inline-rust` (`carc-options`, flag `inline-rust`, `--no-inline-rust` to turn it off) makes the
text of every `$c(...)`, `$cN(...)` and `$cpure(...)` in the design **Rust**. Native only: the
interpreter does not run Rust text, and `--inline-rust` without the native generator is a usage
error (`%Error: --inline-rust needs CARCILATOR_CODEGEN=native`).

Verilator code read: `verilog.y:4254-4261, 4418-4433, 5406-5409` (`yD_C`/`yD_CPURE`, `cStrList`:
a list of strings and expressions, all concatenated), `V3Width.cpp:2175-2190` (`AstCExprUser`
takes the width the context wants, at most 64 bits: `$c can't generate wider than 64 bits`),
`V3Width.cpp:7466-7470` (`AstCStmtUser`: operands at their natural size). Departure: Verilator
splices an expression's C++ text into the output, so `$c("x = ", y)` can name any generated
member; here an expression operand is a **typed Rust value** bound to a parameter, never text.

### What the body is

Each distinct `$c` (text pieces + operand list + result width) becomes one function of the
generated module `inline_rust.rs`:

```rust
/// `$c` at t.v:12
pub fn carc_inline_3(cx: &mut Inline<'_>, a0: u64, a1: i32) -> u32 { /* the text */ }
```

* **Operands** `a0, a1, ..` stand where an expression operand sits in the `$c` argument list
  (`$c("x = ", sig, ";")` is the text `x = a0;`). Their Rust type follows the SystemVerilog type
  through the DPI marshalling (`docs/dpi.md`, type mapping), see below: `int` is `i32`, `bit [7:0]`
  is `u8`, a 64-bit unsigned vector `u64`, wide vectors `&BitVec`, `string` `&str`.
  A string literal piece is text, as in Verilator; an operand of type `string` is a `&str`.
* **Statement or expression.** `$c(...)` as a statement (and any text ending in `;`, as in
  Verilator) is a function returning `()`: the text is its body. As an expression the text is the
  body's tail expression, of the result type: an unsigned integer `u32` (width 32 or less) or
  `u64`, which the call truncates or zero-extends to the width the context gives, exactly as
  Verilator lets `$c` take the context's width (`V3Width.cpp:2175`). Wider than 64 bits is
  `%Error-UNSUPPORTED: Unsupported: $c can't generate wider than 64 bits`, the same text.
* **`$cpure(...)`** is an expression with no side effects: the function takes **no handle**
  (`pub fn carc_inline_n(a0: ..) -> ..`), is marked `pure` and is an ordinary pure DPI import,
  so it may sit in continuous assignments and combinational blocks and runs on the static
  schedule like any pure import.
* **`$c`** takes the handle `cx` first, so it keeps its order against other effects and, because
  it may read or write any public variable, its unit stays on the event kernel
  (`DynReason::Dpi`, like an opaque `context` import) instead of the static schedule.

### The handle

`carcilator_rt::inline::InlineCx<'a, W>` (alias `Inline<'a>` in the model crate) is two real
borrows and the call site:

```rust
pub struct InlineCx<'a, W> { w: &'a mut W, k: &'a mut Kernel<W>, scope: &'static str, file: &'static str, line: i32 }
```

It is built by the generated wrapper of the call (`dpiw<n>`, which already owns `w: &mut World`
and `k: &mut Kernel<World>`) from re-borrows of those two and passed to the body as
`&mut InlineCx<'_, World>`. Soundness: the handle cannot outlive the wrapper's borrows and the
kernel is borrowed mutably for the whole call, so nothing else touches the model while the body
runs. The handle is not `Clone`, not `Send`, and a body cannot store it (it would need
`'static`). The one `unsafe` is inside `inline.rs`: the typed accessor functions the generator
registers for public variables (`native::vpi::VarInfo::get/put`) take type-erased pointers, and
`InlineCx::new` is `unsafe` because the table must be the one generated for `W`; only generated
code calls it (one model per process).

What it exposes:

| Need | Call |
|---|---|
| simulation context (`gotFinish`, time, print, error counters, plusargs, randomness) | `cx.ctx() -> &mut Context` (all of `Context`), plus `cx.time()`, `cx.got_finish()`, `cx.set_got_finish(b)`, `cx.print(&str)`, `cx.finish()` (a `$finish` at the `$c`'s `file:line`), `cx.scope() -> &str` (the hierarchical name of the enclosing scope) |
| read / write a **public** variable of the enclosing scope by name | `cx.get(name) -> Option<BitVec>`, `cx.get_u64(name) -> Option<u64>`, `cx.put(name, &BitVec) -> bool`, `cx.put_u64(name, u64) -> bool`; a write wakes the processes that wait on the variable and the continuous assignments that read it (same path as `vpi_put_value`) |
| resolve once, access many times | `cx.var(name) -> Option<Var>` (a plain index, `Copy`), then `cx.read(v)`, `cx.read_u64(v)`, `cx.write(v, &BitVec)`, `cx.write_u64(v, x)`, `cx.var_in(scope, name)` for another scope |
| VPI-like lookup | `cx.vars()` lists the scope's variables; `Var::{name, width, signed, is_param}`; `cx.scopes()` |

Public here is the same notion as for VPI: `/*verilator public*/`, `public_flat_rd/rw`,
`--public-flat-rw`; a variable the design never marked public is not registered and `get`
returns `None`. (Verilator's `$c` can name any member of the generated class, so a design that
reads an unmarked variable needs the marker. The generated Rust has no stable field names to
offer instead.) Typed access by field (`cx.s.x`) is not offered: the layout of the model is not
an API.

### From the SystemVerilog source line to a rustc error

rustc is the checker. The generator records, for each function, the line it occupies in
`inline_rust.rs` and the SystemVerilog `file:line` of its `$c`; the generated build runs
`cargo` with the usual error format and the driver rewrites diagnostics whose span is in
`inline_rust.rs` to `%Error: file.v:LINE: inline Rust: <rustc message>` followed by the
original diagnostic. The function also carries the SV location in its doc comment and a
`// file:line` comment, so the generated file is readable on its own.

### How a call with operands reaches the elaborator

slang's system functions have a fixed argument list, so a `$c` with more than one argument is
rejected and its expression is the error type. With `--inline-rust`, `carc_front::inline_c`
rewrites the command-line sources into a shadow copy (line numbers unchanged): `$c("a", x, "b")`
becomes `$c({"a", x, "b"})`, one concatenation argument. `carc-elab` reads the concatenation's
operands back in order (`sys.rs` `c_operands`): string literals are text, anything else an
operand bound to `a<i>` with its own type. Consequences: an operand must be legal in a
concatenation (a `real` operand is not; pass `$realtobits(r)` and convert in the body), and a
`$c` in an *included* file keeps the one-argument form (only the files named on the command line
are rewritten).

The operands' Rust types are chosen by width and signedness, not by the declared type: two-state
values up to 64 bits are `u8/u16/u32/u64` (unsigned) or `i8..i64` (signed, sign-extended from the
value's own width), wider or four-state values are `&BitVec`, `string` is `&str`.

### Plain run loop

`VerilatedContext::gotFinish(true)` from a body ends the run like Verilator's main loop does:
`Kernel::run` now stops when `ctx.got_finish` is set (it only looked at `$finish`'s own status
before), the finals run and no `$finish` message is printed.

### Not offered

Calling DPI exports from a body (a `DpiCx` is not the same handle; use a `context` DPI import
for that), `$c` in a package or class (the model is not in scope there; the generator reports
`unsupported`), C DPI libraries in the same design as `--inline-rust` (the Rust import path is
all-or-nothing, as for any Rust DPI module), and a design simulated by the interpreter.
