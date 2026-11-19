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

## LRM object model and values (lane v9-lrm3738, clauses 37-38)

* **Switch:** `--lrm-vpi` (default; off under `--verilator-compat`) chooses LRM classes/iteration/routines over Verilator's
  (`docs/divergences.md`, "VPI object model and routines").
* **Interpreter:** `--interp` has no VPI layer. It ignores `--vpi` and PLI sources without a diagnostic, so
  every `docs/lrm/ch37.tsv` / `ch38.tsv` row is `n/a` for it; VPI is native-only by design.
* **Four-state values.** `vpi_get_value`/`vpi_put_value` carry x and z in every format (clause 38.15 Table 38-3,
  Figure 38-8): `vpiBinStrVal` `x`/`z` characters, `vpiHexStrVal`/`vpiOctStrVal` digits `x`/`X`/`z`/`Z`, `vpiVectorVal`
  aval/bval (`ab`: 00 is 0, 10 is 1, 11 is x, 01 is z), `vpiScalarVal` `vpi0`/`vpi1`/`vpiZ`/`vpiX`; `vpiIntVal` maps x/z
  to 0. A two-state target drops them on store. `vpiObjTypeVal` and `vpiTimeVal` are supported.
  `vpiDecStrVal` of a value with unknown bits prints as `%d` does (`x`/`X`/`z`/`Z`): the LRM does not specify it.
* **Variable classes.** `vpiType` follows the declared type: `vpiReg` (`reg`/`logic`), `vpiBitVar`, `vpiIntVar`,
  `vpiIntegerVar`, `vpiByteVar`, `vpiShortIntVar`, `vpiLongIntVar`, `vpiTimeVar`, `vpiEnumVar`, `vpiRealVar`,
  `vpiStringVar`, `vpiNet`; arrays are `vpiRegArray` / `vpiNetArray`. `vpi_iterate(<class>, scope)` lists only that class
  (`vpiVariables` all variables, `vpiNet` nets, `vpiReg` regs; a parameter is never in a variable iteration). This differs
  from Verilator, whose `vpiReg` iteration lists everything. Packed structs and unions are `vpiStructVar`/`vpiUnionVar`
  (`vpiPacked` 1; members are table variables `s.member` that slice the parent's accessors: `packed_members` in
  `carc-codegen-native/src/vpi.rs`, `VarInfo::vkind` 10/11), and a packed array of them is `vpiPackedArrayVar` (`vkind` 12/13, dimensions
  from `VarAttrs::vpi_packed` because the IR type keeps only the width; `vpi_iterate(vpiElement, ..)`); a packed array of plain vectors
  stays `vpiReg` (37.18 detail 1). Under `--verilator-compat` they are `vpiReg`. `string` variables are readable and writable
  (`vpiStringVal`), with no value-change callbacks.
* **Generate scopes.** The elaborated design names a generate block's variables `gen[0].v`; `register_table` turns
  every such prefix into a `ScopeKind::Other` scope (`vpiGenScope`). `vpi_handle_by_name("t.gen")` is a
  `vpiGenScopeArray` (`Kind::GenArr`: `vpiSize`, `vpi_handle_by_index`, `vpiRange`, `vpi_iterate(vpiGenScope, array)`);
  `vpi_iterate(vpiInternalScope, module)` lists child modules, un-indexed generate scopes and generate scope arrays.
  `vpi_handle(vpiScope|vpiParent|vpiModule, h)` walk back up. `vpiPort` iteration yields port objects (name, direction,
  size, `vpiPortIndex`, `vpiLowConn`; no `vpiHighConn`).
* **Callbacks.** After a callback writes the model (`cbReadWriteSynch`, a value-change callback) the time step
  evaluates again (`Hooks::reeval`) before `cbReadOnlySynch` (`Hooks::read_only`), and `vpiInertialDelay` puts take
  effect before the evaluation; a removed `cbAfterDelay` leaves the deadline queue. `vpi_get_cb_info`,
  `vpi_compare_objects`, `vpi_get64` and the MCD routines (bit-mask descriptors, `vpi_mcd_name`) are implemented.
* **Force.** Under `--vpi` every public variable can be forced (`vpiForceFlag`/`vpiReleaseFlag`, also ports and nets):
  the design takes the kernel layout with the force state on every store (`body::set_vpi_force`).
* **C++ shim.** `Verilated::addExitCb`/`removeExitCb`, and the legacy `double sc_time_stamp()` (context time wins
  once `time(v)`/`timeInc(v)` was called with a non-zero value): cocotb's unmodified
  `share/lib/verilator/verilator.cpp` builds and runs (`tests/lrm/cocotb/run.sh`).
* **Debugging:** `CARC_VPI_TRACE=1` prints every `vpi_iterate`/`vpi_handle`/`vpi_get`/`vpi_get_str`/`vpi_scan` call.
* **User system tasks and functions** (lane v9-vpi2, `crates/carcilator-vpi/src/systf.rs`): with `--vpi` an unknown `$name` is not an
  error. `carc-front` `compile_with_user_systf` recompiles with each unknown name registered as a non-constant `integer` function whose
  argument count is the one at the call site (read from the source at the diagnostic's offset); `carc-elab` `user_systf` lowers a call to
  `SysFn::Ignored("systf\u{1}<name>\u{1}<site>")` (operands read without slang's conversion, so width, x/z and `real` survive) and
  `resolve_systf` fills `Design::systf`; `carc-codegen-native` emits `vpi::systf_call(site, scope, &[args])` (the static `fast.rs` path
  refuses it) and the `Table` carries the sites. At the end of compilation (`hook_start`, after the startup routines) each site's
  `sizetf` and `compiletf` run, and a name no library registered is a fatal error with its source line. `calltf` runs per call with
  `vpi_handle(vpiSysTfCall, NULL)` the site; `vpiArgument` iteration; an argument that is a plain public variable is that variable
  (`vpi_get_value`/`vpi_put_value`), anything else a snapshot; `vpi_put_value` on the call sets the (32-bit) result;
  `vpi_get_systf_info`, `vpi_get_userdata`/`vpi_put_userdata` on call handles. The interpreter has none of it.
* **Static objects (lane v9-lrm37b, clause 37).** `--vpi` makes the elaborator keep what the IR drops (`carc_ir::VpiMeta`,
  `carc-elab/src/defs/vpimeta.rs`, filled only under `--vpi`, so designs that never call VPI elaborate and generate exactly as before):
  typespec objects (37.25: enum/struct/union/packed/unpacked/built-in, `vpiElemTypespec`, `vpiTypedefAlias`, ranges) and the typedefs of
  each definition, named events and arrays, modports with io decls, interface tf decls, property/sequence/let/class declarations, gates and
  UDPs, continuous assignments, member-level assertions (type, label, source line), class and virtual interface variables, dynamic/assoc/queue
  variables (objects only), the task/function io decls, whole-variable port connections (`vpiHighConn`) and driver links. The code generator
  emits them into `Table::objs`/`items`/`var_ts`/`scope_ty`/`conns`/`drivers`/`local_params` (`meta_code` in `carc-codegen-native/src/vpi.rs`);
  `carcilator-vpi/src/meta.rs` serves them through `Kind::Obj`/`Kind::ObjIter` (`vpi_handle`, `vpi_iterate`, `vpi_get`, `vpi_get_str`,
  `vpi_get_value` of an enum constant, `vpi_handle_by_name` of objects that have no table variable). Named blocks, tasks, functions and clocking
  blocks are scopes (`ScopeKind::Block`, type from `Table::scope_ty`); programs stay module scopes typed `vpiProgram`; instance arrays are
  `vpiModuleArray`/`vpiInterfaceArray` (`arr_type`). Under `--lrm-vpi` an inapplicable property returns `vpiUndefined` instead of a
  fatal error, and compiler-generated `__V*` variables are not listed. `CARC_VPI_DUMP=1` prints the members the collector sees.
  Gaps are listed per row in `docs/lrm/ch37.tsv`: loads, expression trees, class members, primitive terminals, `nettype` and `interconnect`
  (rejected by the front end).
* **Ports, ranges, attributes, time queue (lane v9-lrm37c).** `ref`, interface and modport ports have no table variable: `vpi_extra_ports`
  (`carc-elab/src/defs/vpimeta.rs`) makes a `vpiPort` object per definition (index, direction `vpiRef`, `vpiPortType`
  `vpiInterfacePort`/`vpiModportPort`) with a `vpiRefObj` as `vpiLowConn`; `VpiMeta::conns` ties each instance's port to its actual
  (`@<scope>` for an interface instance, resolved after all instances exist, `=<n>` a constant, else a variable of the parent), which
  `vpiActual`/`vpiHighConn` follow (`carcilator-vpi/src/meta.rs` `port_actual`). `scope_port_list` merges them with the variable ports at their
  declared positions. `vpiConnByName`/`vpiExplicitName` are `#port`/`!port` entries of `conns`, from the connection syntax. Declared bounds:
  instance arrays keep their range (item marker `-6`), and under `--vpi` a one-dimensional vector keeps its declared packed bounds
  (`VarAttrs::vpi_packed`), so `[0:3]` and `[1:0]` report their declared left bound. Attributes are item marker `-7` under the object's full
  name; `vpiParamAssign` objects come from the parameters; the time queue is `Kernel::vpi_times` (published through `vpi::set_times`, so the
  generated `Access` initialisers are unchanged).
* **Assertion callbacks and control (39.4, 39.5).** Under `--vpi` the lowering of a concurrent assertion (`carc-elab/src/assertion.rs`, `vobj`)
  emits `SysFn::Ignored("vpiassert\u{1}<obj>\u{1}e<event>|q<query>")` ops: events (attempt start each tick while on, success, vacuous success,
  failure) and queries (new attempts allowed, pass/vacuous/fail action enabled, kill counter). `carc-codegen-native` turns them into
  `vpi::assert_event`/`assert_query` calls (the static fast path refuses them, so such units run in the kernel);
  `carcilator-vpi/src/assertion.rs` keeps the per-assertion and system state, `vpi_register_assertion_cb`, the `cbAssertionSys*` callbacks and
  `vpi_control` (whose C shim now reads the handle arguments of operations 620-648). Designs not built with `--vpi` generate the same code.
  Not done: step callbacks, `cbAssertionDisabledEvaluation`, `failExpr`, immediate and procedural assertions, per-attempt kill.
* **Not done:** `vpi_handle_multi`, specify objects/delays, `vpiHighConn`, `vpiStrengthVal`,
  struct/union variable classes for packed aggregates, `vpiPackedArrayVar`.

## Object model additions (lane v10-vpi)

Expression objects (`vpiOperation`, constants, selects, calls), the property and sequence tree of concurrent assertions,
immediate assertions, property/sequence formals, `vpiInterconnectNet`, `vpi_handle_multi(vpiInterModPath, ...)` and
`vpi_control(vpiSetInteractiveScope, ...)` are described in `docs/spikes/v10-vpi.md`.
