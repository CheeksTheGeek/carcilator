# VPI in natively generated code

`--vpi` makes the generated Rust model a VPI host: a PLI library (`libvpi.so`, or PLI sources
linked with the model) calls `vpi_*` functions that are served by `carcilator-vpi` against the
running native kernel. No interpreter is linked. The interpreter (`--interp`) does not support
`--vpi`.

## Pieces

* `carcilator-rt/src/native/vpi.rs`: the seam. A `Table` of scopes and public variables
  (`VarInfo` with typed get/put function pointers), `Hooks` (callbacks the VPI layer installs),
  and `with_access`, which publishes the running kernel, world and context to the VPI layer for
  the duration of an evaluation. `Kernel::eval_timed`, `run_finals` and `run_vpi` always wrap
  their work in it.
* `crates/carcilator-vpi`: the `vpi_*` C ABI (`api.rs`), the handle/callback core (`core.rs`)
  and the `vpi_user.h` constants (`ffi.rs`). It is the only place where the C ABI appears besides
  `carcilator-dpi`.
* `crates/carc-codegen-native/src/vpi.rs`: emits `vpi_register()` (scopes of every instance,
  public variables of the top instance when the single-instance kernel emitter laid them out as
  `World.s{i}`) and edits `main` into the `--vpi` main of `V3EmitCMain.cpp:106-157`
  (`vlog_startup_routines`, start-of-simulation, the `run_vpi` loop, end-of-simulation).
* `carcilator/src/rust_run.rs`: `--vpi` links the PLI sources (`prepare_native`) and exports
  symbols (`-rdynamic`) so `dlopen`ed libraries resolve `vpi_*`.

## Visibility

`--vpi` registers scopes only. Variables become VPI-visible only under `--public`,
`--public-flat-rw`, `--public-depth` or the pragmas (as in Verilator, `V3Options`). The
`--protect-ids` conflicts are diagnosed in `carc-options` (`V3Options.cpp:1017-1034`).

## Time

Testbench (`--timing` driver main) designs with `--vpi` plan with `all_dynamic` when the static
plan refuses them, so every unit runs in the kernel and the time/real/port variables are
reachable. `$printtimescale` prints `Time scale of <scope> is <unit> / <prec>`
(`verilated.cpp` `VL_PRINTTIMESCALE`).

## Verilator code read

`include/verilated_vpi.cpp` (handle classes, `vpi_get*`, `vpi_put_value`, callbacks, iterators,
`vpi_control`), `V3EmitCMain.cpp:100-165`, `verilated.cpp:310-354` and `:3144`,
`V3Options.cpp:1017-1034`.

## Departures and open blockers

* Accessors are typed Rust functions over `World`, not `void*` into the model
  (`V3EmitCSyms.cpp` `varInsert`).
* A test's own C++ `main()` (`--exe` with `-cc`) runs unchanged: `dpi_lib::classify` finds the file
  (`Parts::cpp_main`), `prepare_native` compiles it with `-Dmain=carc_cxx_main` against the shim
  headers of `crates/carcilator-vpi/include` (`verilated.h`, `verilated_vpi.h`, `verilated_vcd_c.h`,
  and a generated `V<top>.h` whose port members forward to the Rust model by name), and the generated
  testbench calls `carcilator_vpi::shim::run`, which publishes the model and runs that `main`. The
  shim covers `VerilatedContext` (time, finish, args), `VerilatedVpi::*`, `Verilated::fatalOnVpiError`,
  `VL_PRINTF`, `vl_fatal`/`vl_stop`. Tracing from such a main is not provided (`VM_TRACE` is 0).
  Not covered: the internals tests reach into (`verilated_imp.h`, `VerilatedIfaceRef`,
  `hierarchyMap`, `verilated_save.h`: t_vpi_hierarchy_clear, _interface_ref_lifecycle, _savable).
* `$c` in general (`Design::inline_c`): `$c("text")`/`$cN(...)` with non-literal text become a host
  C++ function `carc_cpp_<n>` (`dpi_lib::inline_c_glue`) called as a DPI import; string operands are
  text, other operands `long long` parameters. Only the host compiler can reject the text. The
  interpreter has no C++ to call, so it still cannot run those designs.
* Parameters are registered when public (`VarInfo.param`, also aggregates and strings); `public_flat_rd`
  variables are read-only (`vpi_put_value` is an error).
* Public variables of every instance are registered when the emitted `World` lays them out as a
  field (`s{i}` single-instance layout, `i{inst}.s{i}` hierarchy layout, told apart by the
  `WI{inst}` struct; a design with several instances and public variables takes the hierarchical
  emitter (`emit_planned`), whose per-instance structs hold them, instead of the static plan,
  which keeps them in native fields the table cannot reach); variables aliased to
  another instance's storage (interface and by-reference ports) are not, and there is no
  `vpiActual` on interface references (`t_vpi_interface_ref`, `_name`).
* `vpi_put_value` with `vpiForceFlag`/`vpiReleaseFlag` works on plain bit-vector variables
  (`Kernel::force_mark`/`force_release`); on nets and ports it fails with Verilator's
  "non-forceable signal" message. Native `force`/`release` and procedural `deassign` are in
  `body.rs` (`emit_force`).
* Unpacked struct variables register with `vpiStructVar` and dotted leaf members
  (`vpiMember`); packed structs are plain vectors.
* `--trace*` works from native models under the driver main (signal table, VCD/FST/SAIF); the
  `$dump*` system tasks are still ignored, so tests that need them (t_time_vpi_*, t_vpi_comb_trace) fail.
* `--protect-ids` name hashing and `__idmap.xml` are not implemented.
* Source pragmas and `.vlt` `public*` entries reach `VarAttrs.public` through
  `carc-front/src/public_spec.rs`; `public_on`/`public_off` regions and per-function `public`
  are not applied.
* Front-end blockers independent of VPI: `$c` inline C, `$dist_poisson`, forward typedef
  resolution in UVM, and `-Info` text on the UVM hello tests.

* `t/TestVpiMain.cpp`, the cocotb-style `main` of many `t_vpi_*` tests, is recognised by name
  (`dpi_lib::classify`, `Parts::vpi_main`) and replaced by the generated `--vpi` main
  (`vpi::apply`). Those tests now run; most still differ from the golden output in VPI detail
  (a two-state `logic` reports `vpiBitVar` where Verilator reports `vpiReg`, parameters and
  `string` variables are not registered, `vpiInternalScope` lists).
