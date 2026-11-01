# v6-vpi spike: why the `t_vpi_*` tests fail (main 1906855)

Measured with the regress driver, `--filter '^t_vpi'` (62 tests): interp 4 pass, native-only 9 pass (the `CARCILATOR_CODEGEN=native` run gives the same 9).

The headline: **most tests fail before any `vpi_*` call is reached.** There are two gates.

* **Gate A (hand-written C++ `main`).** `--exe` (no `--binary`) with a test `.cpp` that defines `main()` and builds the model through
  `VerilatedContext` / `VM_PREFIX` (`topp->clk`, `topp->eval()`, `VerilatedVpi::callValueCbs()`...). `dpi_lib::classify` drops the file
  (it defines `main`), `native_driver` is false, so `-cc --exe` only verilates: no `.mk`, no executable, the driver reports
  `Exec of make failed`. Nothing of the VPI layer runs.
* **Gate B (`$c`).** `CPP_CALL(f)` is `$c32("[] { extern int f_cpp(); return f_cpp(); }()")`; also `$c("Verilated::scopesDump();")` and `$c(1)`.
  The front end rejects every `$c` (`Unsupported in carcilator: inline C code`), so the design never reaches the generator.

Other first gaps are listed per test. Columns: interp, native-only, main style in the `.py`, `$c` in the `.v`, gate, first message.

| test | interp | native | main | $c | gate | first message |
|---|---|---|---|---|---|---|
| t_vpi_cb_iter | unsupported | fail | --exe |  | A |  |
| t_vpi_comb | unsupported | fail | TestVpiMain |  | - |  |
| t_vpi_comb_corners | unsupported | fail | TestVpiMain |  | - | error[E0502]: cannot borrow `*w` as mutable because it is also borrowed as immutable |
| t_vpi_comb_protect_ids | pass | pass | --binary |  | passes |  |
| t_vpi_comb_trace | fail | fail | --binary |  | - |  |
| t_vpi_const_type | unsupported | fail | --exe |  | A |  |
| t_vpi_dump | unsupported | fail | TestVpiMain |  | - |  |
| t_vpi_dump_missing_scopes | unsupported | fail | TestVpiMain |  | - |  |
| t_vpi_dump_no_inline | unsupported | fail | TestVpiMain |  | - |  |
| t_vpi_dyn_types | unsupported | fail | TestVpiMain |  | - | %Error: verilated_vpi.cpp:0: vpi_put_value: Unsupported format (vpiIntVal) for 't.st' |
| t_vpi_empty | pass | pass | --binary |  | passes |  |
| t_vpi_escape | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_escape.v:81:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_finish | fail | pass | other |  | passes |  |
| t_vpi_force | fail | fail | --binary | yes | B | %Error: Exiting due to 1 warning(s) |
| t_vpi_forceable_bad | fail | pass | --binary |  | passes |  |
| t_vpi_forceable_unpacked_struct | pass | pass | --binary |  | passes |  |
| t_vpi_forceable_var | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_var.v:250:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_get | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_get.v:65:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_get_public_rw_switch | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_get.v:65:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_get_value_array | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_get_value_array.v:91:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_hierarchy_clear | unsupported | fail | --exe |  | A |  |
| t_vpi_interface_ref | fail | fail | --binary |  | - | %Error-PROCASSWIRE: t/t_vpi_interface_ref.v:77:5: cannot assign to a net within a procedural context |
| t_vpi_interface_ref_array | pass | pass | --binary |  | passes |  |
| t_vpi_interface_ref_hier | unsupported | unsupported | --binary | yes | B | %Error-UNSUPPORTED: t/t_vpi_interface_ref_hier.v:52:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_interface_ref_lifecycle | unsupported | fail | --exe |  | A |  |
| t_vpi_interface_ref_name | fail | fail | --binary |  | - | %Error-PROCASSWIRE: t/t_vpi_interface_ref.v:77:5: cannot assign to a net within a procedural context |
| t_vpi_interface_ref_nopublic | unsupported | unsupported | --binary | yes | B | %Error-UNSUPPORTED: t/t_vpi_interface_ref_scopes.v:52:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_interface_ref_scopes | unsupported | unsupported | --binary | yes | B | %Error-UNSUPPORTED: t/t_vpi_interface_ref_scopes.v:52:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_interface_ref_trace | fail | fail | --binary |  | - | %Error-PROCASSWIRE: t/t_vpi_interface_ref.v:77:5: cannot assign to a net within a procedural context |
| t_vpi_lib_name | fail | fail | other |  | - |  |
| t_vpi_memory | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_memory.v:40:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_module | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_module.v:43:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_module_dpi | unsupported | fail | --exe | yes | A+B |  |
| t_vpi_module_empty | unsupported | fail | --exe |  | A |  |
| t_vpi_multidim | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_multidim.v:35:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_multiinst | unsupported | fail | TestVpiMain |  | - |  |
| t_vpi_onetime_cbs | fail | pass | --binary |  | passes |  |
| t_vpi_package | unsupported | fail | --exe |  | A |  |
| t_vpi_packed_struct | fail | fail | --binary | yes | B | %Error-ENUMVALUE: t/t_vpi_packed_struct.v:120:21: Implicit conversion to enum 'e_t' from 'bit[0:0]' (IEEE 1800 |
| t_vpi_param | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_param.v:46:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_depth | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_depth.v:41:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_depth_off | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_depth.v:41:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_depthn_1 | unsupported | unsupported | other | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_depthn.v:39:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_depthn_2 | unsupported | unsupported | other | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_depthn.v:39:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_depthn_3 | unsupported | unsupported | other | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_depthn.v:39:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_off | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_depth.v:41:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_public_params | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_public_params.v:35:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_put_order | unsupported | unsupported | TestVpiMain | yes | B | %Error-UNSUPPORTED: t/t_vpi_put_order.v:149:5: Unsupported in carcilator: inline C code ($c) |
| t_vpi_put_value_array | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_put_value_array.v:62:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_release_dup_bad | fail | pass | other |  | passes |  |
| t_vpi_repetitive_cbs | unsupported | fail | --exe |  | A |  |
| t_vpi_savable | unsupported | fail | TestVpiMain |  | - | %Error: compiling t/t_vpi_dump.cpp failed: |
| t_vpi_sc | skip | skip | --exe |  | - |  |
| t_vpi_scope_topology | unsupported | unsupported | TestVpiMain |  | - | %Error-UNSUPPORTED: t/t_vpi_scope_topology.v:223:20: Unsupported in carcilator: streaming of non-integral oper |
| t_vpi_stop_bad | fail | pass | other |  | passes |  |
| t_vpi_struct_members_many | unsupported | unsupported | --binary |  | - | %Error-UNSUPPORTED: obj_vlt/t_vpi_struct_members_many/t_vpi_struct_members_many.v:10014:5: Unsupported in carc |
| t_vpi_time_cb | unsupported | fail | --exe |  | A |  |
| t_vpi_unimpl | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_unimpl.v:29:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_var | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_var.v:250:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_var2 | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_var2.v:165:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_var3 | unsupported | unsupported | --exe | yes | A+B | %Error-UNSUPPORTED: t/t_vpi_var3.v:144:0: Unsupported in carcilator: inline C code ($c) |
| t_vpi_zero_time_cb | unsupported | fail | --exe |  | A |  |

## Groups (native-only fails and unsupported, 53 tests)

1. Gate A, no `$c`: cb_iter, const_type, hierarchy_clear, interface_ref_lifecycle, module_empty, package, repetitive_cbs, time_cb, zero_time_cb, (sc skipped: SystemC).
2. Gate A + B: get, get_public_rw_switch, get_value_array, memory, module, module_dpi, multidim, param, public_depth, public_depth_off, public_off, public_params, put_value_array, unimpl, var, var2, var3, forceable_var, escape.
3. Gate B only (`--binary`/other flow, own `$c`): force (also WIDTHEXPAND on `'h155555552aaaaaaa`: 61 vs 62 bits), interface_ref_hier/_scopes/_nopublic (`$c("Verilated::scopesDump();")`), public_depthn_1..3, packed_struct (also ENUMVALUE).
4. `TestVpiMain` tests that run and differ in VPI detail (the only rows with true VPI gaps): dump, dump_missing_scopes, dump_no_inline (`reg`/`logic` report `vpiBitVar`, missing parameters / `vpiGenScope` / `vpiInternalScope`), comb, multiinst (same), dyn_types (`Unsupported format` is fatal; TestVpiMain sets `fatalOnVpiError(false)`), comb_corners (rustc E0502 in generated code).
5. Front end, not VPI: interface_ref / _name / _trace (PROCASSWIRE), scope_topology (streaming of non-integral), struct_members_many (type `<error>`), packed_struct (ENUMVALUE).
6. Other: comb_trace (`$dumpfile`/`$dumpvars` ignored), savable (`verilated_save.h`), put_order (`$c` and TestVpiMain), lib_name.

## Plan

* VPI detail fixes (group 4): `vpiReg` for declared `logic`/`reg`, non-fatal VPI errors for TestVpiMain, parameters and generate scopes.
* Gate A: compile the test's own `main` unchanged against a small C++ view of the Rust model (`VerilatedContext`, `V<top>` with port proxies, `VerilatedVpi::*`), linked into the native executable; the generated Rust main calls it as the testbench. The C++ is the test's own code, the model stays Rust.
* Gate B: lower `$c32("[] { extern int F_cpp(); return F_cpp(); }()")` (and the one/two-argument forms) to a call of the C++ function `F_cpp`, and `$c("Verilated::scopesDump();")` to the shim's `scopesDump`.

## Result (after this lane)

Native-only `^t_vpi`: 9 -> 24 pass of 62. Interp: 4 -> 4 (the interpreter cannot call host C++, so the `$c` designs now fail there instead of being rejected). No pass->fail over `t_(vpi|public|dpi)` (129 tests; native 39 -> 54, interp 27 -> 27).

| test | interp before | interp after | native before | native after |
|---|---|---|---|---|
| t_vpi_cb_iter | unsupported | unsupported | fail | pass |
| t_vpi_const_type | unsupported | unsupported | fail | pass |
| t_vpi_escape | unsupported | unsupported | unsupported | fail |
| t_vpi_forceable_var | unsupported | unsupported | unsupported | fail |
| t_vpi_get | unsupported | unsupported | unsupported | fail |
| t_vpi_get_public_rw_switch | unsupported | unsupported | unsupported | pass |
| t_vpi_get_value_array | unsupported | unsupported | unsupported | fail |
| t_vpi_interface_ref_hier | unsupported | fail | unsupported | fail |
| t_vpi_interface_ref_nopublic | unsupported | fail | unsupported | fail |
| t_vpi_interface_ref_scopes | unsupported | fail | unsupported | fail |
| t_vpi_memory | unsupported | unsupported | unsupported | pass |
| t_vpi_module | unsupported | unsupported | unsupported | pass |
| t_vpi_module_dpi | unsupported | unsupported | fail | pass |
| t_vpi_multidim | unsupported | unsupported | unsupported | fail |
| t_vpi_package | unsupported | unsupported | fail | pass |
| t_vpi_param | unsupported | unsupported | unsupported | fail |
| t_vpi_public_depth | unsupported | unsupported | unsupported | pass |
| t_vpi_public_depth_off | unsupported | unsupported | unsupported | pass |
| t_vpi_public_depthn_1 | unsupported | fail | unsupported | fail |
| t_vpi_public_depthn_2 | unsupported | fail | unsupported | fail |
| t_vpi_public_depthn_3 | unsupported | fail | unsupported | fail |
| t_vpi_public_off | unsupported | unsupported | unsupported | pass |
| t_vpi_public_params | unsupported | unsupported | unsupported | pass |
| t_vpi_put_order | unsupported | unsupported | unsupported | fail |
| t_vpi_put_value_array | unsupported | unsupported | unsupported | fail |
| t_vpi_repetitive_cbs | unsupported | unsupported | fail | pass |
| t_vpi_time_cb | unsupported | unsupported | fail | pass |
| t_vpi_unimpl | unsupported | unsupported | unsupported | pass |
| t_vpi_var | unsupported | unsupported | unsupported | fail |
| t_vpi_var2 | unsupported | unsupported | unsupported | fail |
| t_vpi_var3 | unsupported | unsupported | unsupported | fail |
| t_vpi_zero_time_cb | unsupported | unsupported | fail | pass |

Still failing, by cause:

* internals of Verilator's C++ runtime (`verilated_imp.h`, `VerilatedIfaceRef`, `hierarchyMap`, `verilated_save.h`): hierarchy_clear, interface_ref_lifecycle, savable; not provided by the shim.
* `scopesDump` output (public_depthn_1..3, interface_ref_scopes/_hier/_nopublic) needs the `TOP` scope of top-level ports and a sorted scope/variable listing.
* top-level ports belong to scope `TOP` in Verilator's naming (`TOP.a`), packed-struct members as variables (`PARAM_PAIR.a`, `cf_cts.hi`), `vpiStringVar`, generate-block scopes and `vpiInternalScope` (dump, dump_missing_scopes, dump_no_inline, comb, multiinst, packed_struct, param, var*).
* array details: multidim, get_value_array/put_value_array (`vpi_get_value_array`/`vpi_put_value_array` are not implemented), t_vpi_var line 549 (struct member sizes).
* front end: t_vpi_force (WIDTHEXPAND on an unsized hex literal), PROCASSWIRE (interface_ref*), scope_topology (streaming), struct_members_many (type `<error>`), comb_trace (`$dump*`), escape (escaped identifiers, `\\9num`), comb_corners (rustc E0502 in generated code), lib_name, get (interface scopes `sub.the_intf.*`).
