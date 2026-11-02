# The C++ shim (test only)

Verilator's own tests include hand-written C++ `main()` files and `$c` text. Those are compiled
against stand-in headers (`crates/carcilator-vpi/include`) that forward every call to the native
Rust model. The shim is not an API: the Rust model API (`carcilator-rt`, `carcilator-vpi::sim`) is
the single implementation and the C++ layer holds no simulation logic.

How it runs: `dpi_lib::prepare_native` compiles the test's `.cpp` against the headers written to
`-Mdir`, renames its `main` to `carc_cxx_main` in the object (`objcopy --redefine-sym`, so a
`main` that falls off its end still returns 0), and archives it. The generated testbench calls
`carcilator_vpi::shim::run`, which publishes the model and the context and calls `carc_cxx_main`.

## Model object (`V<top>.h`, `V<top>___024root.h`)

Ports are plain members (`CData`/`SData`/`IData`/`QData`/`VlWide<N>`). `CarcPorts` moves them:
`push()` hands changed inputs to the model and `pull()` reads every port back, around `eval`,
`eval_step`, `final`, `eventsPending` and the `VerilatedVpi::` calls. Public variables
(`rootp->t__DOT__x`) are members of the root class, moved the same way.

| C++ | forwards to |
|---|---|
| port member read / write | `PortAccess::port` / `port_mut` (`carc_shim_port_get` / `_set`) |
| `rootp->a__DOT__b` | `core::lookup` + `core::read_bits` / `core::write_bits` (`carc_shim_var_get` / `_set`) |
| `eval`, `eval_step`, `eval_end_step`, `final` | `VerilatedModel::eval_step`, `eval_end_step`, `final_` |
| `eventsPending`, `nextTimeSlot` | `VerilatedModel::events_pending`, `next_time_slot` |
| `new V{"name"}` / `new V{ctx, "name"}` | the top instance is named `<name>.<module>` at generation time (`cxx_top_name`) |
| `top->trace(tfp, n)`; `tfp->open/dump/flush/close` (Vcd/Fst/Saif) | `carcilator_rt::model::TraceFile::{vcd,fst,saif}`, `dump`, `flush`, `close` |
| DPI export called from `main` | the generated export entry, finding the model through `native::vpi::access()` (needs `svSetScope`, as in Verilator) |

## Verilated / VerilatedContext

| C++ | forwards to |
|---|---|
| `time()`, `time(t)`, `timeInc`, `timeunit[String]`, `timeprecision[String]` | `ContextRef::time`, `set_time`, `time_inc`, `timeunit`, `timeunit_string`, ... |
| `assertOn[(f)]`, `commandArgsAdd` (a context no model was built on keeps its own `Context`; the model's once a `V<top>` is built on it) | `ContextRef::{assert_on,set_assert_on,command_args}` on that context |
| `gotFinish`, `gotError`, `errorCount[(n)]`, `errorLimit`, `fatalOnError` | `ContextRef::got_finish`, `got_error`, `Context::error_count`, `set_error_limit`, `set_fatal_on_error` |
| `commandArgs`, `commandArgsAdd`, `commandArgsPlusMatch` | `ContextRef::command_args` (once), `Context::arg_plus_match` |
| `threads`, `randReset`, `randSeed`, `traceEverOn` | `ContextRef::threads`, `set_threads`, `set_rand_reset`, `set_rand_seed`, `trace_ever_on` |
| `coveragep()->write(path)` | `ContextRef::write_coverage_to` |
| `Verilated::fatalOnVpiError` | `core::set_fatal_on_error` |
| `scopesDump`, `internalsDump` | `ContextRef::scopes_dump`, `internals_dump` (Verilator's text) |
| `rootp->a__DOT__x__VforceEn`, `__VforceVal` of a `forceable` bit-vector | the VPI variables `x__VforceEn`, `x__VforceVal` (`Kernel::force_ctl`: nets re-resolve their drivers on release, variables take the driver value kept while forced) |
| `tfp->set_time_unit/set_time_resolution/rolloverSize` | `TraceOptions` fields, applied at `open` (`TraceFile::*_with`) |
| `debug`, `quiet`, `calcUnusedSigs`, `useNumaAssign`, `mkdir` | no-ops / libc |
| `vpi_get_value_array`, `vpi_put_value_array` | `array::{prepare,get,put}` (the same functions `Vpi::get_array`/`put_array` call) |
| `VerilatedVpi::callCbs`, `callValueCbs`, `callTimedCbs`, `cbNextDeadline`, `hasCbs`, `doInertialPuts`, `evalNeeded` | the `core` / `value` functions of `carcilator-vpi` |
| `VL_PRINTF` | `carc_vpi_print` (prints through the context) |

`$c` text is compiled to C++ functions called as DPI imports (`dpi_lib::inline_c_glue`) against the
same headers; `-FI` headers are force-included.

## Not provided

One model and one context per process; the model internals (`verilated_imp.h`, `_save.h`,
`_syms.h`, `VerilatedScope`); `--lib-create`, make and cmake flows; `$c` that names generated
members (`this->`, `vlSymsp`); `VL_COVER_INSERT`; `forceable` unpacked arrays and structs. See `docs/spikes/v7-cxx.md`.
