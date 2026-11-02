# v8-flows: Rust equivalents of Verilator's build flows

User decision (2026-11-02): Verilator's build-flow features are not out of scope. They get Rust equivalents: a Rust library
crate instead of `--lib-create`, cargo instead of `--make gmake`/`--build`/`-j`, CMake over cargo instead of Verilator's CMake
package, a stats file of our own, a dependency file and a JSON build description. A test counts where what it checks is
behaviour (the library links and simulates, the stats file has the fields the test greps, `--build` yields a running binary),
not Verilator's makefile or C++ text. The model API stays Rust; C ABI only for DPI/VPI.

Verilator code read: `V3StatsReport.cpp:40-260` (stats file layout, stages), `V3ProtectLib.cpp:150-470` (wrapper SV, the C++
container, sequence numbers), `V3EmitMkJson.cpp:60-130` (`--make json`), `V3File.cpp:159` + `Verilator.cpp:793` (`__ver.d`),
`V3Options.cpp:960-1085` (backend conflicts), `verilator-config.cmake` (`verilate()`), `test_regress/driver.py:1154-1560`
(what the driver runs for gmake and CMake flows), and the reference outputs of `--lib-create`, `--protect-lib`, `--stats`.

## What was built

| Verilator | Carcilator (Rust equivalent) | code |
|---|---|---|
| `--exe --main` (+ makefile) | the `--binary` executable (generated main), installed as `<Mdir>/<prefix>`; a stub `<prefix>.mk` satisfies the driver's make step; `--main-top-name` names the top scope | `rust_run.rs` `native_driver` |
| `--build`, `-j`, `--build-jobs` | `cargo build` of the generated workspace; the job count becomes cargo's `-j` (cargo's own default, every CPU, when none was given) | `rust_run.rs` `cargo_build`, `carc-options` `build_jobs_given` |
| `--verilate`/`--no-verilate` | `--no-verilate` exits before parsing; with `--build` it rebuilds the workspace of the earlier run | `rust_run.rs` `rebuild`, `main.rs` |
| `--stats` | `<prefix>__stats.txt` with our stages and counters (every field documented in the module doc) | `stats.rs` |
| `--lib-create`, `--protect-lib` | a library crate: `lib<name>.a`, `lib<name>.so`, `lib<name>.rlib`; the DPI C ABI of Verilator's protected library (`<name>_protectlib_{check_hash,create,combo_update,seq_update,combo_ignore,final}`); the wrapper module `<name>.sv` with the same shape as Verilator's; `<prefix>.mk` whose `lib<name>.a` target runs cargo; `-LDFLAGS dir/lib<name>.a` or `lib<name>.a` links a library into the model that uses it | `libcreate.rs`, `dpi_lib.rs` `link_token` |
| `--make json` | `<prefix>.json`: Verilator's layout (`version` 1, `system`, `options`, `sources`) plus a `build` section naming the cargo manifest | `makejson.rs` |
| CMake package (`find_package(verilator)`, `verilate()`) | `tools/cmake/verilator-config.cmake`: `verilate(target ...)` runs the driver with `--exe --build`, the target's C++ `main` sources are consumed by the driver as `--exe` does, and the finished executable replaces the one the target would have linked; the xtask shim installs it in the fake `VERILATOR_ROOT` | `tools/cmake/`, `xtask/src/regress.rs` |
| `--dpi-hdr-only`, `__Dpi.h` of `-cc` | `<prefix>__Dpi.h` written by `-cc` (when the design has DPI) and, alone, by `--dpi-hdr-only` | `rust_run.rs` `verilate_only` |
| `<prefix>__ver.d`, `-MMD`, `--build-dep-bin` | make-syntax dependency file (outputs, inputs, phony targets) | `depfile.rs` |
| `--generate-key` | prints a fresh protect key | `main.rs` |
| `--l2-name` | renames the top scope in the v2 flow (was only in the frozen v1 pipeline) | `rust_run.rs` |

### The library crate

`carcilator -cc --lib-create sub --prefix Vsub -Mdir d sub.v` writes `d/sub.sv` (wrapper) and `d/Vsub.mk`; `make -C d -f Vsub.mk
libsub.a` (or `--build`) runs cargo and installs `libsub.a`, `libsub.so`, `libsub.rlib` in `d`.

* Rust API: the generated crate (`d/.Vsub_rsn/c/n_top`, a package named `n_top` whose library is `sub`) is an ordinary Cargo
  dependency; `V<top>` implements `carcilator_rt::model::{VerilatedModel, PortAccess}`, so a Rust main or another design
  instantiates it in its own `ContextRef` (test `rust_main_drives_the_library_crate_as_a_dependency`).
* C ABI: the six `<name>_protectlib_*` functions with `svLogicVecVal` ports, linkable from any simulator or C program (test
  `library_builds_and_serves_the_dpi_c_abi`). The wrapper's `chandle` is created by the variable initializer so an
  `always_comb` that starts first never sees a null handle (the LRM leaves the order open; the event kernel runs it first).
* `%m` inside the library: the wrapper passes `$sformatf("%m")` to `create`; the library prints scope + its own path. The
  generated source bakes the top instance name as a token that `convert_to_lib` rewrites into a run-time call.
* `--protect-lib` adds `--protect-ids` (hashed names inside) and the wrapper/library hash check at start-up.
* Static library and runtime: `libsub.a` is a Rust staticlib that carries its own `carcilator-rt`; linking it into a model
  built from the same toolchain works (nine library-using tests pass), the library keeps its own context and state.
* Not carried (error `%Error-UNSUPPORTED`): `inout` and `ref` ports, ports of unpacked-array, real or string type (the
  generated model's port API does not expose them), DPI exports in the library; delays with `--timing` are refused as in
  Verilator. The library's `$time` stays 0 and a `$finish` inside it does not end the caller's simulation; a library does not
  register its signals in the caller's waveform; VPI names inside a library are not visible.

## Classification of the tests (68 of the bucket plus the library, waveform and flow neighbours)

"countable": a behavioural check we can meet. "Verilator-text-only": the test checks makefile, C++ or Verilator-internal text. "blocked": the flow is implemented but a missing simulator/model feature stops the test. "other": not a flow.

| test | Verilator feature | what the test checks | Rust-equivalent design | verdict | native-only before -> after |
|---|---|---|---|---|---|
| t_c_width_bad | `$c` width diagnostic (not a flow) | lint fails with "$c can't generate wider than 64 bits" | front-end diagnostic, inline-code path (v8-inline) | other | fail -> fail |
| t_class_nested | `--exe --main` | runs the generated-main executable | `--exe --main` builds the `--binary` executable through cargo, stub `.mk` for the driver's make step | countable | fail -> pass |
| t_constraint_json_only | `--json-only` | `V<name>.tree.json` identical to Verilator's AST dump | none: the file is Verilator's internal AST in JSON (also needs `randomize`) | Verilator-text-only | unsupported -> unsupported |
| t_dfg_break_cycles | `--stats` (DFG counters) | `Vref__stats.txt` lines of Verilator's DFG break-cycles pass | none: the counters are those of V3DfgBreakCycles | Verilator-text-only | fail -> fail |
| t_dfg_synth_multi_driver | `--stats` stage `_dfg-synthesize` | time of Verilator's DFG synthesis stage scales at most 8x for 4x drivers | no such pass here; the stage name is Verilator's | Verilator-text-only | fail -> fail |
| t_dfg_synthesis | `--stats` (DFG counters) | synthesised/reverted `always` counts of V3DfgSynthesize | none | Verilator-text-only | fail -> fail |
| t_display_merge | `--stats` node counts | `Node count, DISPLAY 44 27 27 6` | none: counts nodes of Verilator's optimiser stages | Verilator-text-only | fail -> fail |
| t_dpi_import_hdr_only | `--dpi-hdr-only` | exactly one file, `*__Dpi.h`, identical to the one `-cc` writes | `-cc` and `--dpi-hdr-only` write `<prefix>__Dpi.h` (same text), nothing else | countable | fail -> pass |
| t_extract_static_const | `--stats` (ConstPool) | `Prelim extracted value to ConstPool 8`, `CONST emitted 1` | none: Verilator's constant pool | Verilator-text-only | fail -> fail |
| t_extract_static_const_multimodule | `--stats` (ConstPool) | same counters, two modules | none | Verilator-text-only | fail -> fail |
| t_flag_build | `--build`, `-j`, `--stats` | executable builds and runs; stats has a `_released` stage | `--build` = cargo build; stats file has stages (`released` last) | countable | fail -> pass |
| t_flag_build_jobs_and_j | `--build-jobs`, `-j` | stats says `Build jobs: 2` for `-j 10 --build-jobs 2` | `--build-jobs` wins over `-j`, becomes cargo `-j`; `Build jobs` field | countable | fail -> pass |
| t_flag_csplit | `--output-split` | `*__1.cpp`, `Syms__1`, ctor/dtor split files exist | none: C++ file splitting | Verilator-text-only | unsupported -> unsupported |
| t_flag_csplit_eval | `--output-split-cfuncs` | `__eval_body__nba__N(...) {` in several `.cpp` | none | Verilator-text-only | unsupported -> unsupported |
| t_flag_csplit_groups | `--output-split` | no `__ALL.cpp`, split sizes | none | Verilator-text-only | unsupported -> unsupported |
| t_flag_csplit_off | `--output-split 0` | `__ALL.cpp` present, no split files, gcc flags in the make log | none | Verilator-text-only | unsupported -> unsupported |
| t_flag_main_vpi_noexe | `--vpi` makefile | `VM_VPI = 1` in `_classes.mk` | none: makefile text | Verilator-text-only | fail -> fail |
| t_flag_make_cmake | `--make cmake` (CMake `verilate()`) | `CMakeCache.txt` exists, the executable runs | `tools/cmake/verilator-config.cmake`: `find_package(verilator)` + `verilate()` run the driver (`--exe --build`) and install its executable as the target | countable | fail -> pass |
| t_flag_make_cmake_pch | CMake, `--output-split 1` | builds and runs (PCH use) | same; the split flag is accepted and ignored | countable | fail -> pass |
| t_flag_make_json | `--make json` | `V<prefix>.json` exists, `jq .version` works | `--make json` writes the cargo build description (`makejson.rs`) | countable | fail -> pass |
| t_flag_output_groups | `--output-groups` | `vm_classes_1` in `_classes.mk` | none: makefile text | Verilator-text-only | fail -> fail |
| t_flag_output_groups_max_size_hdr | `--output-groups-size` | header bytes > 1 MiB, no `vm_classes_` | none | Verilator-text-only | fail -> fail |
| t_flag_output_groups_max_size_unlimited | `--output-groups-size 0` | header bytes, `vm_classes_1` | none | Verilator-text-only | fail -> fail |
| t_flag_sched_zero_delay_off_run | `--exe --main --timing` | runs to `$finish` | `--exe --main` | countable | fail -> pass |
| t_flag_verilate | `--verilate`, `--no-verilate`, `--build` | `--no-verilate` does nothing, `--verilate` writes the `.mk`, `--build --no-verilate` builds without re-verilating | `--no-verilate` exits before parsing; with `--build` it rebuilds the workspace of the earlier run | countable | fail -> pass |
| t_forceable_unpacked_scale | `--stats` (time, memory) | `_sched*` stage time scales <= 8x for 4x elements, peak memory <= 500 MB | stats file: `sched-codegen` stage and `Peak Memory Usage (MB)` (the stage runs for `-cc --stats` too) | countable | fail -> pass |
| t_hier_block_import_cmake | CMake + `--hierarchical` | `VsubA/subA.sv` hier-block wrapper, `HierBlock` stats = 2 | none: Verilator's hierarchical-block outputs | Verilator-text-only | fail -> fail |
| t_hier_block_libdir_pkg_cmake | CMake + `--hierarchical -y` | builds and runs | CMake flow; `--hierarchical` is accepted (the build is flat) | countable | fail -> pass |
| t_hier_scope_name | `--lib-create` (nested), `--hierarchical` | `%m` of tasks/blocks inside libraries equals the flat build's | library crate; `create(scope)` gives the library its scope, `%m` is scope + inner path | countable | fail -> pass |
| t_inst_public | `_Pub.h` | header exists, `__Syms.h` lacks `Dead` | none: C++ header text | Verilator-text-only | fail -> fail |
| t_json_only_begin_hier | `--json-only` | AST JSON identical to golden | none | Verilator-text-only | fail -> fail |
| t_json_only_debugcheck | `--json-only`/`--flatten` | `"type":"MODULE"` in valid JSON | none: AST JSON | Verilator-text-only | fail -> fail |
| t_json_only_first | `--json-only` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_json_only_flat | `--json-only --flatten` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_json_only_flat_no_inline_mod | `--json-only --flatten` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_json_only_flat_pub_mod | `--json-only --flatten` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_json_only_flat_vlvbound | `--json-only --flatten` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_json_only_output | `--json-only-output` | AST JSON in the named file, nothing else created | none | Verilator-text-only | fail -> fail |
| t_json_only_primary_io | `--json-only` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_json_only_tag | `--json-only` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_lib_prot_delay_bad | `--protect-lib --timing` | fails with "--lib-create with --timing and delays" | same check, on `Terminator::Delay` in any body | countable | fail -> pass |
| t_lib_prot_inout_en | `--protect-lib --pins-inout-enables` | wrapper has `z_secret`, `z_secret__out`, `z_secret__en`; `_tristate.tree` dump | blocked: the model port API has no inout/enable ports; the tree dump is Verilator-text-only | Verilator-text-only | fail -> unsupported |
| t_lib_prot_secret | `--protect-lib` (make) | `make -f Vt.mk` builds the library | blocked: ports of unpacked arrays and an `inout` (model port API) | blocked | fail -> unsupported |
| t_mailbox_notiming | `--exe --main --no-timing` | runs | `--exe --main` | countable | fail -> pass |
| t_opt_cond_double | generated C++ | no `$c expression at` in `*__024root*.cpp`, `VL_WRITEF_NX(...)` text | none | Verilator-text-only | fail -> fail |
| t_opt_const_big_logor_tree | `--stats` (const folding) | `Member access predicate node visits` <= 12000 | none: counter of V3Const | Verilator-text-only | fail -> fail |
| t_opt_localize_max_size | `--stats` (V3Localize) | `Vars localized 1` | none | Verilator-text-only | fail -> fail |
| t_opt_merge_cond_relaxed | `--stats` (V3MergeCond) | `MergeCond merges 4` | none | Verilator-text-only | fail -> fail |
| t_probdist_cmake | CMake flow | builds and runs `t_probdist` | CMake flow works; blocked by `$dist_*` system calls (simulator feature) | blocked | fail -> fail |
| t_sched_ico_change_detect_input_assigned | `--stats` ('ico' triggers) | `'ico' change detect triggers 1` | none: V3Sched counter | Verilator-text-only | fail -> fail |
| t_sched_ico_change_detect_input_assigned_off | same, `-fno-ico-change-detect` | `... 0` | none | Verilator-text-only | fail -> fail |
| t_sched_ico_change_detect_input_assigned_vpi | same, `--vpi` | `... 0` | none | Verilator-text-only | fail -> fail |
| t_sched_ico_change_detect_input_assigned_vpi_on | same | `... 1` | none | Verilator-text-only | fail -> fail |
| t_timing_cmake | CMake + `--main --timing` | builds | CMake flow | countable | fail -> pass |
| t_timing_zerodly_2 | `--exe --main --timing` | runs to `$finish` | `--exe --main` | countable | fail -> pass |
| t_trace_open_wrong_order_bad | C++ main trace order | `VerilatedContext::trace()` after `open()` is an error | trace API of the C++ shim (v8-rustapi2) | other | fail -> fail |
| t_trace_param_override | `--exe --main --trace-vcd` | VCD from `$dumpfile`/`$dumpvars` equals golden | the generated main does not dump `$dumpvars` (carcilator-trace) | other | fail -> fail |
| t_tri_top_en_out_bad | model header | no `internal_sub_io__out`/`__en` in `V<prefix>.h` | none: C++ header text | Verilator-text-only | fail -> fail |
| t_typename_class_json | `--json-only` | `dtypeNameFull` strings in AST JSON | none | Verilator-text-only | fail -> fail |
| t_unroll_pragma_disable | `--stats` (V3Unroll) | `Pragma unroll_disable 4` | none | Verilator-text-only | fail -> fail |
| t_unroll_pragma_full | `--stats` (V3Unroll) | `Unrolled loops 11`, `iterations 61` | none | Verilator-text-only | fail -> fail |
| t_unroll_pragma_none | `--stats` (V3Unroll) | `Unrolled loops 5` ... | none | Verilator-text-only | fail -> fail |
| t_unroll_stmt | `--stats` (V3Unroll) | `Unrolled loops 13`, `iterations 77` | none | Verilator-text-only | fail -> fail |
| t_var_pins_cc | model header | `VL_IN8(&i1,0,0);` and similar in `V<prefix>.h` | none: C++ class text | Verilator-text-only | fail -> fail |
| t_var_port_json_only | `--json-only --bbox-unsup` | AST JSON identical | none | Verilator-text-only | fail -> fail |
| t_vm_prefix_include_cmake | CMake + DPI header | `VM_PREFIX_INCLUDE_DPI` C++ compiles against `dpi_c_decl` | CMake flow works; blocked by the `dpi_c_decl` metacomment in the DPI header | blocked | fail -> fail |
| t_vpi_lib_name | `--lib-create --vpi` + C++ main | VPI names of variables inside a library | blocked: VPI through a library, C++ main | blocked | fail -> fail |
| t_lib_port_order | `--lib-create`, `-LDFLAGS lib.a` | wrapper keeps port order and declared ranges (`[2:8]`) | library crate; wrapper uses slang's declared ranges | countable | fail -> pass |
| t_lib_prot_comb | `--protect-lib`, combinational library | outputs follow inputs | library crate, no clock: combinational path only | countable | fail -> pass |
| t_lib_inst_name | `--lib-create`, `--hierarchical` | `%m` in library instances | `create(scope)` | countable | fail -> pass |
| t_lib_inst_name_flat | `--lib-create`, `-fno-inline` | same | same | countable | fail -> pass |
| t_lib_inst_name_noinl | `--lib-create` | same | same | countable | fail -> pass |
| t_lib_inst_name_l2name_both | `--l2-name` | `%m` uses the l2 name in library and top | `--l2-name` renames the top scope (v2 flow) | countable | fail -> pass |
| t_lib_inst_name_l2name_lib | `--l2-name` | same, library only | same | countable | fail -> pass |
| t_lib_inst_name_l2name_top | `--l2-name` | same, top only | same | countable | fail -> pass |
| t_lib_clk_vec | `--lib-create`, clock vector | unpacked array output `cnt[N]` | blocked: unpacked-array port | blocked | fail -> fail |
| t_lib | `--lib-create` (secret design) | library of the `t_lib_prot_secret` design | blocked: unpacked arrays and `inout` ports | blocked | fail -> fail |
| t_lib_prot | `--protect-lib` | same design, `inout logic z_secret` in the wrapper | blocked | blocked | fail -> fail |
| t_lib_prot_shared | `--protect-lib`, shared library | same design, `libsecret.so` | blocked | blocked | fail -> fail |
| t_lib_prot_clk_gated | `--protect-lib -GGATED_CLK=1` | same design | blocked | blocked | fail -> fail |
| t_lib_prof_exec | `--lib-create --prof-exec` | `verilator_gantt` output | blocked (same design) and profile data is Verilator-text | blocked | fail -> fail |
| t_lib_nolib | no library (control) | trace names of the secret design | needs `-trace` of an inout design (not a flow) | other | unsupported -> unsupported |
| t_display_m_combine_lib | `--lib-create --stats` | `Optimizations, Combined CFuncs 2` | library flow works; the counter is Verilator's | Verilator-text-only | fail -> fail |
| t_trace_lib_default_vcd | waveform through libraries | library signals appear in the main model's trace | blocked: libraries do not register in the caller's waveform | blocked | fail -> fail |
| t_trace_lib_default_fst | same | same | blocked | blocked | fail -> fail |
| t_trace_lib_default_saif | same | same | blocked | blocked | fail -> fail |
| t_trace_lib_notop_vcd | same, `--main-top-name -` | same | blocked | blocked | fail -> fail |
| t_trace_lib_notop_fst | same | same | blocked | blocked | fail -> fail |
| t_trace_lib_notop_saif | same | same | blocked | blocked | fail -> fail |
| t_trace_lib_as_top_vcd | same, library as top | same | blocked | blocked | fail -> fail |
| t_trace_lib_as_top_fst | same | same | blocked | blocked | fail -> fail |
| t_trace_lib_as_top_saif | same | same | blocked | blocked | fail -> fail |
| t_trace_lib_as_top_vcd_l2name | same | same | blocked | blocked | fail -> fail |
| t_flag_main | `--main` | generated main builds and runs | `--exe --main` | countable | fail -> pass |
| t_flag_main_top_name | `--main-top-name ALTOP` | `%m` is `ALTOP.top` | top instance gets the name prefix | countable | fail -> pass |
| t_flag_main_top_name_empty | `--main-top-name -` | `%m` is `top` | default | countable | fail -> pass |
| t_flag_names | `--mod-prefix`, `--top-module`, `--l2-name` | compiles and runs | `--l2-name` renames the top scope (v2 flow) | countable | fail -> pass |
| t_flag_mmd | `-MMD -MP` | `__ver.d` lists the source | `<prefix>__ver.d` (`depfile.rs`) | countable | fail -> pass |
| t_flag_build_dep_bin | `--build-dep-bin` | `__ver.d` lists the given path | same | countable | fail -> pass |
| t_flag_build_bad2 | `--build --MAKEFLAGS illegal` | make fails | none: flags of GNU make | Verilator-text-only | fail -> fail |
| t_flag_skipidentical | `--skip-identical` | C++ output files keep their mtime | none: C++ files | Verilator-text-only | fail -> fail |
| t_flag_stats | `--stats` | compiles | `--stats` (stats file) | countable | pass -> pass |
| t_flag_generate_key | `--generate-key` | prints a key `VL-KEY-...` and exits without reading files | `--generate-key` prints a fresh protect key (`main.rs`) | countable | fail -> pass |

## Results (the scoped run: the 68 tests of the bucket, `t_lib*`, `t_trace_lib*`, `t_flag_*`, `t_display_m_combine*`, `t_vpi_lib_name`, `t_hier_scope_name`, `t_dpi_import_hdr_only`, `t_trace_param_override`, `t_var_pins_cc`: 228 tests)

| mode | before (84a5f65) | after | pass -> fail |
|---|---|---|---|
| native (`CARCILATOR_CODEGEN=native`, hybrid allowed) | 88 | 119 | 0 |
| native-only (`CARCILATOR_CODEGEN=native-only`, no hybrid) | 88 | 119 | 0 |
| interp (`--interp`) | 81 | 93 | 0 |

Native-only equals native: none of the gained tests used the hybrid. The interpreter gains are `--exe --main` (the
`--interp` executable script now covers it), the CMake tests, `t_flag_generate_key`, the `t_lib_inst_name*` family and
`t_lib_prot_delay_bad`; the library flow itself (`--lib-create` runs before `--interp` in `main.rs`) builds with the native
generator whatever the tier.

Full frontend-only regress (4524 tests) against `docs/regress-status-frontend.tsv`: 2995 -> 2996 passing. One test left the
pass set, `t_interface_modport_many`, because the *reference* Verilator was killed (status 137): it peaks at 8.3 GB and the lane
runs under an 8 GB cap; run alone it passes. No real pass -> fail.

New countable passes (31): `t_class_nested`, `t_dpi_import_hdr_only`, `t_flag_build`, `t_flag_build_dep_bin`,
`t_flag_build_jobs_and_j`, `t_flag_generate_key`, `t_flag_main`, `t_flag_main_top_name`, `t_flag_main_top_name_empty`,
`t_flag_make_cmake`, `t_flag_make_cmake_pch`, `t_flag_make_json`, `t_flag_mmd`, `t_flag_names`,
`t_flag_sched_zero_delay_off_run`, `t_flag_verilate`, `t_forceable_unpacked_scale`, `t_hier_block_libdir_pkg_cmake`,
`t_hier_scope_name`, `t_lib_inst_name`, `t_lib_inst_name_flat`, `t_lib_inst_name_l2name_{both,lib,top}`,
`t_lib_inst_name_noinl`, `t_lib_port_order`, `t_lib_prot_comb`, `t_lib_prot_delay_bad`, `t_mailbox_notiming`,
`t_timing_cmake`, `t_timing_zerodly_2`.

## Not done, and why

* Verilator-text-only (listed in the table, not implemented): the AST JSON of `--json-only` (13 tests), the optimiser counters
  of `--stats` (V3Const, V3Unroll, V3MergeCond, V3Localize, V3Sched, DFG, ConstPool, node counts), C++ output splitting
  (`--output-split*`, `--output-groups*`), makefile and C++ header text (`_classes.mk`, `_Pub.h`, `VL_IN8(...)`), `--MAKEFLAGS`, `--skip-identical` on C++ files.
* Library ports: `inout`, `ref`, unpacked-array, real and string ports are refused with `%Error-UNSUPPORTED`: the generated
  model's port API (`carcilator-rt` `model.rs`, v8-rustapi2) does not expose them. Blocks `t_lib`, `t_lib_prot`,
  `t_lib_prot_secret`, `t_lib_prot_shared`, `t_lib_prot_clk_gated`, `t_lib_prof_exec`, `t_lib_clk_vec` and the two
  `t_lib_prot_inout_en` greps. An unpacked-array-only library (`t_lib_clk_vec`) could be done with a flattening shim module
  compiled with the design; `inout` needs tristate enables in the port API (v8-trifsm).
* Waveform and VPI through a library (`t_trace_lib_*`, `t_vpi_lib_name`): the library builds and the model simulates, but its
  signals are not registered in the caller's waveform and its VPI names are not visible.
* CMake tests that need more than the flow: `t_hier_block_cmake`/`_symlink` (Verilator's hierarchical-block outputs, and a
  C++ `main.cpp` that needs `TEST_THREADS` from the target's compile definitions), `t_probdist_cmake` (`$dist_*` system calls),
  `t_vm_prefix_include_cmake` (the `dpi_c_decl` metacomment in the DPI header).
* `t_trace_param_override` (`$dumpvars` in a generated main) and `t_trace_open_wrong_order_bad` (trace call order in the C++
  shim) belong to carcilator-trace / v8-rustapi2. `t_c_width_bad` is a `$c` diagnostic (v8-inline).
* `--no-verilate --build` (`rebuild`) only finds the native workspace (`.<prefix>_rsn`); after a hybrid-only run it reports
  that there is nothing to build.
* The library crate is one crate (`defs_per_group` is huge) so the `%m` rewrite and the C ABI live next to the model: a very
  large library costs rustc time in one crate.
* `__ver.d` lists the design files named on the command line, not `` `include ``d files or `-y` directories.
