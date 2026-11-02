# v7-cxx spike: Verilator's C++-harness and `$c` tests through the test-only C++ shim

Candidates: the 364 tests of `test_regress/t` whose `.py` builds a harness (`--exe`, `make_main`, ...) or whose `.v` contains `$c` (t_leak left out: it builds ten models in one process and the driver never times it out). Native-only (`CARCILATOR_CODEGEN=native`), `-j 4`, base 800fcb1.

Base (800fcb1, `CARCILATOR_CODEGEN=native`, hybrid fallback allowed): 114 pass. After this lane: 131 pass, no pass->fail. Re-run with `native-only` (no hybrid): 130 pass; t_dpi_accessors is the one new pass that needs the hybrid (`DPI export a_read result class BitVec`), so the native-only gain is 16 tests.

The first message in the base run was the same for 45 tests: the generated crate did not depend on `carcilator-vpi` unless `--vpi` was given (`cannot find module or crate carcilator_vpi`), and a design with a C++ `main` but no DPI import skipped the user C++ altogether. The bucket column is the first missing piece after those two were fixed (run `v7cxx-c`).

## Buckets of the tests that still fail

* C1 $c uses model internals (this->, vlSymsp, CData): 5
* F1 front end / generator unsupported: 31
* F2 front end error: 22
* H1 verilatedos.h: 10
* H2 verilated_cov.h / coveragep: 9
* H3 veriuser.h (legacy PLI): 3
* R1 V<top>___024root.h / public struct header: 5
* S1 Verilated::/VerilatedContext:: statics: 10
* S3 vl_finish/user hook override: 1
* V2 VPI result detail: 23
* Verilator internals (out): 7
* make/cmake/stats-file flow (out): 67
* other: 17

## Per test (tests that pass both before and after are left out)

| test | base | after | bucket | message after the dependency fix |
|---|---|---|---|---|
| t_array_index_side | fail | fail | F2 front end error | Exec of obj_vlt/t_array_index_side/Vt_array_index_side failed: %Error: t/t_array_index_side.v:43:  got=50 exp= |
| t_assert_ctl_arg | fail | fail | H2 verilated_cov.h / coveragep | t/t_assert_ctl_arg.cpp:9:10: fatal error: verilated_cov.h: No such file or directory |
| t_assert_ctl_arg_noinl | fail | fail | H2 verilated_cov.h / coveragep | t/t_assert_ctl_arg.cpp:9:10: fatal error: verilated_cov.h: No such file or directory |
| t_c_this | fail | fail | C1 $c uses model internals (this->, vlSymsp, CData) | t_c_this/Vt_c_this__inline_c.cpp:2:43: error: 'CData' does not name a type |
| t_c_width_bad | fail | fail | make/cmake/stats-file flow (out) | Exec of verilator ok, but expected to fail |
| t_class_nested | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: /mnt/bulk/carc-regress/v7cxx-c/carcilator/test_regress/Makefile_obj:18: Vt_class_nested.m |
| t_clocking_inout | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: Unsupported in carcilator: clocking input skew greater than zero |
| t_clocking_input_0_delay | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_clocking_input_0_delay.v:27:5: Unsupported in carcilator: this timing control |
| t_clocking_input_default | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_clocking_input_default.v:27:5: Unsupported in carcilator: this timing control |
| t_clocking_zero_delay | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_clocking_zero_delay.v:74:5: Unsupported in carcilator: non-constant cycle delay |
| t_constraint_dist_call_owner | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_constraint_dist_call_owner.v:30:24: Unsupported in carcilator: system call randomize |
| t_constraint_json_only | unsupported | unsupported | make/cmake/stats-file flow (out) | %Error-UNSUPPORTED: t/t_constraint_json_only.v:74:16: Unsupported in carcilator: system call randomize |
| t_cover_hier_inline | fail | fail | H2 verilated_cov.h / coveragep | t/t_cover_hier.cpp:8:10: fatal error: verilated_cov.h: No such file or directory |
| t_cover_hier_noinline | fail | fail | H2 verilated_cov.h / coveragep | t/t_cover_hier.cpp:8:10: fatal error: verilated_cov.h: No such file or directory |
| t_cover_lib | fail | fail | H2 verilated_cov.h / coveragep | t/t_cover_lib_c.cpp:12:10: fatal error: verilated_cov.h: No such file or directory |
| t_cover_lib_legacy | fail | fail | H2 verilated_cov.h / coveragep | t/t_cover_lib_c.cpp:12:10: fatal error: verilated_cov.h: No such file or directory |
| t_covergroup_binsof_ops | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_covergroup_binsof_ops.v:596:0: Unsupported in carcilator: type '<error>' |
| t_covergroup_cross_illegal | fail | fail | S1 Verilated::/VerilatedContext:: statics | t_covergroup_cross_illegal/Vt_covergroup_cross_illegal__inline_c.cpp:2:54: error: 'threadContextp' is not a me |
| t_covergroup_iff_illegal | fail | pass | S1 Verilated::/VerilatedContext:: statics | t_covergroup_iff_illegal/Vt_covergroup_iff_illegal__inline_c.cpp:2:54: error: 'threadContextp' is not a member |
| t_covergroup_inst_churn | fail | fail | S1 Verilated::/VerilatedContext:: statics | t_covergroup_inst_churn/Vt_covergroup_inst_churn__inline_c.cpp:2:54: error: 'threadContextp' is not a member o |
| t_covergroup_inst_handle | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_covergroup_inst_handle.v:36:14: Unsupported in carcilator: binary operator on non-inte |
| t_covergroup_inst_retain | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_covergroup_inst_retain.v:53:5: Unsupported in carcilator: type '<error>' |
| t_covergroup_inst_retire | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_covergroup_inst_retire.v:88:5: Unsupported in carcilator: type '<error>' |
| t_covergroup_merge_instances | fail | fail | S1 Verilated::/VerilatedContext:: statics | t_covergroup_merge_instances/Vt_covergroup_merge_instances__inline_c.cpp:2:54: error: 'threadContextp' is not  |
| t_covergroup_with | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_covergroup_with.v:367:23: Unsupported in carcilator: covergroup iff guard of this form |
| t_debug_emitv | fail | fail | F2 front end error | %Error: t/t_debug_emitv.v:133:26: index type cannot be or contain floating point types |
| t_dfg_break_cycles | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_dfg_break_cycles/obj_ref/Vref__stats.txt |
| t_dfg_peephole | fail | fail | F2 front end error | %Error: t/t_dfg_peephole.v:163:0: expected expression |
| t_dfg_synth_multi_driver | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_dfg_synth_multi_driver/obj_4000/Vt_dfg_synth_multi_driver__stats.txt |
| t_dfg_synthesis | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_dfg_synthesis/obj_ref/Vref__stats.txt |
| t_display_merge | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_display_merge/Vt_display_merge__stats.txt |
| t_display_p_elab | fail | fail | F2 front end error | Exec of obj_vlt/t_display_p_elab/Vt_display_p_elab failed: %Error: t/t_display_p_elab.v:33:  got='>'{5, 6}<' e |
| t_dpi_accessors | fail | pass | other | error: linking with `cc` failed: exit status: 1 |
| t_dpi_display | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_dpi_display.v:22:5: Unsupported in carcilator: type '<error>' |
| t_dpi_export | fail | fail | other | Exec of obj_vlt/t_dpi_export/Vt_dpi_export failed: %Error-CARC-INTERP: unsupported: DPI import call (no DPI ho |
| t_dpi_export_context2_bad | fail | fail | S1 Verilated::/VerilatedContext:: statics | t/t_dpi_export_context2_bad.cpp:25:16: error: 'debug' is not a member of 'Verilated' |
| t_dpi_export_context_bad | fail | pass | S1 Verilated::/VerilatedContext:: statics | t/t_dpi_export_context_bad.cpp:41:16: error: 'debug' is not a member of 'Verilated' |
| t_dpi_import | fail | fail | other | Exec of obj_vlt/t_dpi_import/Vt_dpi_import failed: %Error-CARC-INTERP: unsupported: DPI import call (no DPI ho |
| t_dpi_import_hdr_only | fail | fail | make/cmake/stats-file flow (out) | Did not produce DPI header |
| t_dpi_vams | fail | fail | F2 front end error | %Error: t/t_dpi_vams.v:18:3: use of undeclared identifier 'wreal' |
| t_dpi_var | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_dpi_var.v:112:5: Unsupported in carcilator: type '<error>' |
| t_dpi_var_vlt | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_dpi_var.v:112:5: Unsupported in carcilator: type '<error>' |
| t_event_control_expr | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_event_control_expr.v:43:0: Unsupported in carcilator: BinaryOp as an assignment target |
| t_export_packed_struct | fail | fail | other | <command-line>: error: 'Vt_export_packed_struct_in_t__struct__0' was not declared in this scope |
| t_export_packed_struct2 | fail | fail | other | t/t_export_packed_struct2.cpp:18:10: error: #include expects "FILENAME" or <FILENAME> |
| t_expr_types | fail | fail | F2 front end error | %Error: t/t_expr_types.v:263:0: invalid operands to conditional expression ('bit' and 'bit$[$]') |
| t_extend | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: Unsupported in carcilator: variable 'DID_INT_HEADER': type '<error>' |
| t_extend_c_class | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: Unsupported in carcilator: module item UninstantiatedDef '' |
| t_extend_class | fail | fail | F2 front end error | %Error: t/t_extend_class.v:53:12: value of type 'Cls' cannot be assigned to type 'string' |
| t_extract_static_const | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_extract_static_const/Vt_extract_static_const__stats.txt |
| t_extract_static_const_multimodule | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_extract_static_const_multimodule/Vt_extract_static_const_multimodule__ |
| t_flag_build | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_flag_build/Vt_flag_build__stats.txt |
| t_flag_build_jobs_and_j | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_flag_build_jobs_and_j/Vt_flag_build_jobs_and_j__stats.txt |
| t_flag_csplit | unsupported | unsupported | make/cmake/stats-file flow (out) | %Error-UNSUPPORTED: t/t_flag_csplit.v:94:20: Unsupported in carcilator: BinaryOp as an assignment target |
| t_flag_csplit_eval | unsupported | unsupported | make/cmake/stats-file flow (out) | %Error-UNSUPPORTED: t/t_flag_csplit_eval.v:24:29: Unsupported in carcilator: type '<error>' |
| t_flag_csplit_groups | unsupported | unsupported | make/cmake/stats-file flow (out) | %Error-UNSUPPORTED: t/t_flag_csplit.v:94:20: Unsupported in carcilator: BinaryOp as an assignment target |
| t_flag_csplit_off | unsupported | unsupported | make/cmake/stats-file flow (out) | %Error-UNSUPPORTED: t/t_flag_csplit.v:94:20: Unsupported in carcilator: BinaryOp as an assignment target |
| t_flag_fi | fail | pass | S1 Verilated::/VerilatedContext:: statics | t/t_flag_fi.cpp:25:16: error: 'debug' is not a member of 'Verilated' |
| t_flag_generate_key | fail | fail | other | %Error: File not found: t/t_flag_generate_key.v |
| t_flag_main | fail | fail | other | Exec of obj_vlt/t_flag_main/Vt_flag_main failed: /bin/bash: line 1: obj_vlt/t_flag_main/Vt_flag_main: No such  |
| t_flag_main_top_name | fail | fail | other | Exec of obj_vlt/t_flag_main_top_name/Vt_flag_main_top_name failed: /bin/bash: line 1: obj_vlt/t_flag_main_top_ |
| t_flag_main_top_name_empty | fail | fail | other | Exec of obj_vlt/t_flag_main_top_name_empty/Vt_flag_main_top_name_empty failed: /bin/bash: line 1: obj_vlt/t_fl |
| t_flag_main_vpi_noexe | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_flag_main_vpi_noexe/Vt_flag_main_vpi_noexe_classes.mk |
| t_flag_make_cmake | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_flag_make_cmake" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 (find_package |
| t_flag_make_cmake_pch | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_flag_make_cmake_pch" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 (find_pac |
| t_flag_make_json | fail | fail | make/cmake/stats-file flow (out) | obj_vlt/t_flag_make_json/Vt_flag_make_json.json does not exist |
| t_flag_output_groups | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_flag_output_groups/Vt_flag_output_groups_classes.mk |
| t_flag_output_groups_max_size | fail | fail | other |  |
| t_flag_output_groups_max_size_hdr | fail | fail | make/cmake/stats-file flow (out) | glob_one: pattern 'obj_vlt/t_flag_output_groups_max_size_hdr/*.h' does not match any files |
| t_flag_output_groups_max_size_unlimited | fail | fail | make/cmake/stats-file flow (out) | glob_one: pattern 'obj_vlt/t_flag_output_groups_max_size_unlimited/*.h' does not match any files |
| t_flag_sched_zero_delay_off_run | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: /mnt/bulk/carc-regress/v7cxx-c/carcilator/test_regress/Makefile_obj:18: Vt_flag_sched_zer |
| t_flag_verilate | fail | fail | make/cmake/stats-file flow (out) | Vt_flag_verilate.mk is unexpectedly created |
| t_force_complex_sel_unsup | fail | fail | F2 front end error | %Error: t/t_force_complex_sel_unsup.v:41:0: '$c' is not allowed in a constant context |
| t_forceable_net_cmt | fail | fail | H1 verilatedos.h | t/t_forceable_net.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_net_cmt_trace | fail | fail | H1 verilatedos.h | t/t_forceable_net.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_net_vlt | fail | fail | H1 verilatedos.h | t/t_forceable_net.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_net_vlt_trace | fail | fail | H1 verilatedos.h | t/t_forceable_net.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_unpacked_cmt | fail | fail | H1 verilatedos.h | t/t_forceable_unpacked.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_unpacked_scale | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_forceable_unpacked_scale/Vt_forceable_unpacked_scale__stats.txt |
| t_forceable_unpacked_vlt | fail | fail | H1 verilatedos.h | t/t_forceable_unpacked.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_var_cmt | fail | fail | H1 verilatedos.h | t/t_forceable_var.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_var_cmt_trace | fail | fail | H1 verilatedos.h | t/t_forceable_var.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_var_vlt | fail | fail | H1 verilatedos.h | t/t_forceable_var.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_forceable_var_vlt_trace | fail | fail | H1 verilatedos.h | t/t_forceable_var.cpp:7:10: fatal error: verilatedos.h: No such file or directory |
| t_foreach_delete | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_foreach_delete.v:29:11: Unsupported in carcilator: assignment pattern for this type |
| t_func_public | fail | fail | C1 $c uses model internals (this->, vlSymsp, CData) | t_func_public/Vt_func_public__inline_c.cpp:2:37: error: invalid use of 'this' in non-member function |
| t_func_rand | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_func_rand.v:17:7: Unsupported in carcilator: type '<error>' |
| t_func_return_init | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_func_return_init.v:31:7: Unsupported in carcilator: element select of this type |
| t_gantt_two | fail | fail | S1 Verilated::/VerilatedContext:: statics | t/t_gantt_two.cpp:20:15: error: 'class VerilatedContext' has no member named 'threads' |
| t_hier_block | fail | fail | C1 $c uses model internals (this->, vlSymsp, CData) | <command-line>: error: 'cplusplus' was not declared in this scope |
| t_hier_block_import_cmake | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_hier_block_import_cmake" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 (find |
| t_hier_block_libdir_pkg_cmake | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_hier_block_libdir_pkg_cmake" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 ( |
| t_hier_block_param_lib | fail | fail | S1 Verilated::/VerilatedContext:: statics | t_hier_block_param_lib/Vt_hier_block_param_lib__inline_c.cpp:2:54: error: 'threadContextp' is not a member of  |
| t_hier_scope_name | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: make: Entering directory 't_hier_scope_name' |
| t_initial | fail | pass | other | error: linking with `cc` failed: exit status: 1 |
| t_inst_ccall | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: Unsupported in carcilator: type '<error>' |
| t_inst_public | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_inst_public/Vt_inst_public_Pub.h |
| t_json_only_begin_hier | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_begin_hier/Vt_json_only_begin_hier.tree.json |
| t_json_only_debugcheck | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_json_only_debugcheck/Vt_json_only_debugcheck.tree.json |
| t_json_only_first | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_first/Vt_json_only_first.tree.json |
| t_json_only_flat | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_flat/Vt_json_only_flat.tree.json |
| t_json_only_flat_no_inline_mod | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_flat_no_inline_mod/Vt_json_only_flat_no_inline_mod.tr |
| t_json_only_flat_pub_mod | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_flat_pub_mod/Vt_json_only_flat_pub_mod.tree.json |
| t_json_only_flat_vlvbound | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_flat_vlvbound/Vt_json_only_flat_vlvbound.tree.json |
| t_json_only_output | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_output/renamed-t_json_only_output.tree.json |
| t_json_only_primary_io | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_primary_io/Vt_json_only_primary_io.tree.json |
| t_json_only_tag | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_json_only_tag/Vt_json_only_tag.tree.json |
| t_lib_prot_delay_bad | fail | fail | make/cmake/stats-file flow (out) | Exec of verilator ok, but expected to fail |
| t_lib_prot_inout_en | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_lib_prot_inout_en/secret.sv |
| t_lib_prot_secret | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: |
| t_mailbox_notiming | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: /mnt/bulk/carc-regress/v7cxx-c/carcilator/test_regress/Makefile_obj:18: Vt_mailbox_notimi |
| t_mem_multi_io2_cc | fail | fail | S1 Verilated::/VerilatedContext:: statics | t/t_mem_multi_io2.cpp:27:16: error: 'debug' is not a member of 'Verilated' |
| t_mem_multi_io3_cc | fail | pass | S1 Verilated::/VerilatedContext:: statics | t/t_mem_multi_io3.cpp:20:16: error: 'debug' is not a member of 'Verilated' |
| t_metacmt_fargs | fail | fail | other | %Error-BADVLTPRAGMA: t/t_metacmt_fargs.v:8:1: Unknown verilator comment: '/* verilator fargs -Wno-WIDTHTRUNC * |
| t_no_trace_top | fail | fail | S1 Verilated::/VerilatedContext:: statics | t/t_no_trace_top.cpp:20:16: error: 'debug' is not a member of 'Verilated' |
| t_opt_cond_double | fail | fail | make/cmake/stats-file flow (out) | glob_one: pattern 'obj_vlt/t_opt_cond_double/Vt_opt_cond_double___024root*.cpp' does not match any files |
| t_opt_const_big_logor_tree | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_opt_const_big_logor_tree/Vt_opt_const_big_logor_tree__stats.txt |
| t_opt_localize_max_size | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_opt_localize_max_size/Vt_opt_localize_max_size__stats.txt |
| t_opt_merge_cond | fail | fail | C1 $c uses model internals (this->, vlSymsp, CData) | t_opt_merge_cond/Vt_opt_merge_cond__inline_c.cpp:4:43: error: '_cnt' was not declared in this scope |
| t_opt_merge_cond_relaxed | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_opt_merge_cond_relaxed/Vt_opt_merge_cond_relaxed__stats.txt |
| t_order_dpi_export_1 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_1::Vt_order_dpi_export_1(const char*)' |
| t_order_dpi_export_2 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_2::Vt_order_dpi_export_2(const char*)' |
| t_order_dpi_export_3 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_3::Vt_order_dpi_export_3(const char*)' |
| t_order_dpi_export_4 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_4::Vt_order_dpi_export_4(const char*)' |
| t_order_dpi_export_5 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_5::Vt_order_dpi_export_5(const char*)' |
| t_order_dpi_export_6 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_6::Vt_order_dpi_export_6(const char*)' |
| t_order_dpi_export_7 | fail | pass | S2 legacy V(const char*) ctor | <command-line>: error: use of deleted function 'Vt_order_dpi_export_7::Vt_order_dpi_export_7(const char*)' |
| t_order_multidriven | fail | pass | other | error: linking with `cc` failed: exit status: 1 |
| t_param_in_func | fail | fail | F2 front end error | Exec of obj_vlt/t_param_in_func/Vt_param_in_func failed: %Error: t/t_param_in_func.v:42: Verilog $stop |
| t_param_public | fail | fail | C1 $c uses model internals (this->, vlSymsp, CData) | t_param_public/Vt_param_public__inline_c.cpp:2:43: error: invalid use of 'this' in non-member function |
| t_pipe_filter | fail | fail | F2 front end error | %Error: t/t_pipe_filter.v:11:1: use of undeclared identifier 'example' |
| t_preproc | fail | fail | F2 front end error | %Error: t/t_preproc.v:32:1: member not allowed at compilation unit scope |
| t_preproc_comments | fail | fail | F2 front end error | %Error: t/t_preproc.v:32:1: member not allowed at compilation unit scope |
| t_preproc_def09 | fail | fail | F2 front end error | %Error: t/t_preproc_def09.v:12:1: expected member |
| t_preproc_defines | fail | fail | F2 front end error | %Error: t/t_preproc.v:32:1: member not allowed at compilation unit scope |
| t_preproc_dump_defines | fail | fail | F2 front end error | %Error: t/t_preproc.v:32:1: member not allowed at compilation unit scope |
| t_preproc_ifexpr | fail | fail | F2 front end error | %Error: t/t_preproc_ifexpr.v:14:3: expected member |
| t_preproc_noline | fail | fail | F2 front end error | %Error: t/t_preproc_noline.v:11:1: use of undeclared identifier 'Hello' |
| t_preproc_persist | fail | fail | F2 front end error | %Error: t/t_preproc_persist.v:8:0: expected a declaration name |
| t_preproc_resolve | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_preproc_resolve/t_preproc_resolve.out != t/t_preproc_resolve.out |
| t_preproc_strify_join | fail | fail | F2 front end error | %Error: t/t_preproc_strify_join.v:17:0: expected member |
| t_probdist_cmake | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_probdist_cmake" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 (find_package) |
| t_process_self_srand | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_process_self_srand.v:24:5: Unsupported in carcilator: call of 'srandom' [Subroutine] ( |
| t_public_clk | fail | pass | R1 V<top>___024root.h / public struct header | t/t_public_clk.cpp:11:10: fatal error: Vt_public_clk___024root.h: No such file or directory |
| t_public_seq | fail | pass | R1 V<top>___024root.h / public struct header | t/t_public_seq.cpp:11:10: fatal error: Vt_public_seq___024root.h: No such file or directory |
| t_savable_open_bad2 | fail | fail | Verilator internals (out) | t/t_savable_open_bad2.cpp:10:10: fatal error: verilated_save.h: No such file or directory |
| t_sched_ico_change_detect_input_assigned | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_sched_ico_change_detect_input_assigned/Vt_sched_ico_change_detect_inpu |
| t_sched_ico_change_detect_input_assigned_off | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_sched_ico_change_detect_input_assigned_off/Vt_sched_ico_change_detect_ |
| t_sched_ico_change_detect_input_assigned_vpi | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_sched_ico_change_detect_input_assigned_vpi/Vt_sched_ico_change_detect_ |
| t_sched_ico_change_detect_input_assigned_vpi_on | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_sched_ico_change_detect_input_assigned_vpi_on/Vt_sched_ico_change_dete |
| t_scope_map | fail | fail | Verilator internals (out) | t/t_scope_map.cpp:10:10: fatal error: verilated_syms.h: No such file or directory |
| t_scope_shared | fail | fail | other |  |
| t_stream_type | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_stream_type.v:19:41: Unsupported in carcilator: streaming of non-integral operands |
| t_struct_unpacked_clean | fail | fail | F2 front end error | Exec of obj_vlt/t_struct_unpacked_clean/Vt_struct_unpacked_clean failed: %Error: t/t_struct_unpacked_clean.v:2 |
| t_sys_plusargs | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_sys_plusargs.v:107:9: Unsupported in carcilator: $value$plusargs with a non-constant f |
| t_sys_sformat | fail | fail | F2 front end error | Exec of obj_vlt/t_sys_sformat/Vt_sys_sformat failed: %Error: t/t_sys_sformat.v:122:  got='FMT=2'h%1h         3 |
| t_timescale_parse | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_timescale_parse.v:89:5: Unsupported in carcilator: type '<error>' |
| t_timing_cmake | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_timing_cmake" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 (find_package): |
| t_timing_debug2 | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_timing_class.v:61:13: Unsupported in carcilator: class member outside a method |
| t_timing_eval_act | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_timing_eval_act/vlt_sim.log != t/t_timing_eval_act.out |
| t_timing_osc | fail | fail | V2 VPI result detail | VCD miscompares obj_vlt/t_timing_osc/simx.vcd t/t_timing_osc.out |
| t_timing_write_expr | fail | fail | other | Exec of obj_vlt/t_timing_write_expr/Vt_timing_write_expr failed: %Error-CARC-INTERP: time step at 0 exceeded 5 |
| t_timing_zerodly_2 | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: /mnt/bulk/carc-regress/v7cxx-c/carcilator/test_regress/Makefile_obj:18: Vt_timing_zerodly |
| t_trace_class | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_trace_class.v:28:9: Unsupported in carcilator: class member 'PARAM' of this kind |
| t_trace_noflag_bad | fail | fail | other | cc1plus: fatal error: verilated_vcd_c.cpp: No such file or directory |
| t_trace_open_wrong_order_bad | fail | fail | make/cmake/stats-file flow (out) | Exec of obj_vlt/t_trace_open_wrong_order_bad/Vt_trace_open_wrong_order_bad ok, but expected to fail |
| t_trace_param_override | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: /mnt/bulk/carc-regress/v7cxx-c/carcilator/test_regress/Makefile_obj:18: Vt_trace_param_ov |
| t_trace_public_func | fail | fail | R1 V<top>___024root.h / public struct header | t/t_trace_public_func.cpp:20:11: fatal error: Vt_trace_public_func_t.h: No such file or directory |
| t_trace_public_func_vlt | fail | fail | R1 V<top>___024root.h / public struct header | t/t_trace_public_func.cpp:17:11: fatal error: Vt_trace_public_func_vlt_t.h: No such file or directory |
| t_trace_public_sig | fail | fail | R1 V<top>___024root.h / public struct header | t/t_trace_public_sig.cpp:18:11: fatal error: Vt_trace_public_sig_t.h: No such file or directory |
| t_trace_public_sig_vlt | fail | fail | R1 V<top>___024root.h / public struct header | t/t_trace_public_sig.cpp:15:11: fatal error: Vt_trace_public_sig_vlt_t.h: No such file or directory |
| t_trace_rollover | fail | fail | S1 Verilated::/VerilatedContext:: statics | t/t_trace_rollover.cpp:20:16: error: 'debug' is not a member of 'Verilated' |
| t_trace_timing1 | fail | fail | V2 VPI result detail | VCD miscompares obj_vlt/t_trace_timing1/simx.vcd t/t_trace_timing1.out |
| t_tri_inz | fail | fail | R1 V<top>___024root.h / public struct header | t/t_tri_inz.cpp:7:10: fatal error: Vt_tri_inz___024root.h: No such file or directory |
| t_tri_select | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: Unsupported in carcilator: type '<error>' |
| t_tri_select_pins_inout | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: Unsupported in carcilator: type '<error>' |
| t_tri_top_en_out | fail | fail | S1 Verilated::/VerilatedContext:: statics | t/t_tri_top_en_out.cpp:17:16: error: 'debug' is not a member of 'Verilated' |
| t_tri_top_en_out_bad | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_tri_top_en_out_bad/Vt_tri_top_en_out_bad.h |
| t_typename_class_json | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_typename_class_json/Vt_typename_class_json.tree.json |
| t_unroll_pragma_disable | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_unroll_pragma_disable/Vt_unroll_pragma_disable__stats.txt |
| t_unroll_pragma_full | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_unroll_pragma_full/Vt_unroll_pragma_full__stats.txt |
| t_unroll_pragma_none | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_unroll_pragma_none/Vt_unroll_pragma_none__stats.txt |
| t_unroll_stmt | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_unroll_stmt/Vt_unroll_stmt__stats.txt |
| t_var_pins_cc | fail | fail | make/cmake/stats-file flow (out) | File_contents file not found: obj_vlt/t_var_pins_cc/Vt_var_pins_cc.h |
| t_var_port_json_only | fail | fail | make/cmake/stats-file flow (out) | Files_identical file does not exist: obj_vlt/t_var_port_json_only/Vt_var_port_json_only.tree.json |
| t_verilated_debug | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_verilated_debug.v:16:5: Unsupported in carcilator: type '<error>' |
| t_verilated_finish_pending | fail | fail | Verilator internals (out) | t/t_verilated_finish_pending.cpp:17:10: fatal error: verilated_imp.h: No such file or directory |
| t_verilated_user_hooks | fail | fail | S3 vl_finish/user hook override | t/t_verilated_user_hooks.cpp:28:6: error: redefinition of 'void vl_finish(const char*, int, const char*)' |
| t_vlt_public_spec | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vlt_public_spec/vlt_sim.log != t/t_vlt_public_spec.out |
| t_vm_prefix_include_cmake | fail | fail | make/cmake/stats-file flow (out) | Exec of cd "obj_vlt/t_vm_prefix_include_cmake" && cmake failed: CMake Warning (dev) at CMakeLists.txt:98 (find |
| t_vpi_comb | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_comb/vlt_sim.log != t/t_vpi_comb.out |
| t_vpi_comb_corners | fail | fail | other | error: could not compile `n_top` (bin "n_top_e6edf004b13a") due to 4 previous errors |
| t_vpi_dump | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_dump/vlt_sim.log != t/t_vpi_dump.out |
| t_vpi_dump_missing_scopes | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_dump_missing_scopes/vlt_sim.log != t/t_vpi_dump_missing_scopes.out |
| t_vpi_dump_no_inline | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_dump_no_inline/vlt_sim.log != t/t_vpi_dump.out |
| t_vpi_dyn_types | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_dyn_types/Vt_vpi_dyn_types failed: %Error: t/t_vpi_dyn_types.cpp:73: str: GOT= NULL   EX |
| t_vpi_escape | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_escape/Vt_vpi_escape failed: %Error: t/t_vpi_escape.cpp:74: GOT= NULL   EXP!=NULL |
| t_vpi_force | fail | fail | other | %Error: Exiting due to 1 warning(s) |
| t_vpi_forceable_var | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_forceable_var/Vt_vpi_forceable_var failed: %Error: t_vpi_var.cpp:549: GOT = -1329586848  |
| t_vpi_get | fail | fail | V2 VPI result detail | Line 1 miscompares; obj_vlt/t_vpi_get/vlt_sim.log != t/t_vpi_get.out |
| t_vpi_get_value_array | fail | fail | other | error: linking with `cc` failed: exit status: 1 |
| t_vpi_hierarchy_clear | fail | fail | Verilator internals (out) | t/t_vpi_hierarchy_clear.cpp:17:10: fatal error: verilated_imp.h: No such file or directory |
| t_vpi_interface_ref_hier | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_interface_ref_hier/vlt_sim.log != t/t_vpi_interface_ref_hier.out |
| t_vpi_interface_ref_lifecycle | fail | fail | Verilator internals (out) | t/t_vpi_interface_ref_lifecycle.cpp:103:11: error: 'VerilatedIfaceRef' does not name a type |
| t_vpi_interface_ref_scopes | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_interface_ref_scopes/vlt_sim.log != t/t_vpi_interface_ref_scopes.out |
| t_vpi_lib_name | fail | fail | make/cmake/stats-file flow (out) | Exec of make failed: make: Entering directory 't_vpi_lib_name' |
| t_vpi_module_empty | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_module_empty/Vt_vpi_module_empty failed: %Error: t_vpi_module_empty.cpp:103: GOT = NULL  |
| t_vpi_multidim | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_multidim/Vt_vpi_multidim failed: %Error: t/t_vpi_multidim.cpp:60: GOT = 5   EXP = 3 |
| t_vpi_multiinst | fail | fail | V2 VPI result detail | Line 2 miscompares; obj_vlt/t_vpi_multiinst/vlt_sim.log != t/t_vpi_multiinst.out |
| t_vpi_packed_struct | fail | fail | F2 front end error | %Error-ENUMVALUE: t/t_vpi_packed_struct.v:120:21: Implicit conversion to enum 'e_t' from 'bit[0:0]' (IEEE 1800 |
| t_vpi_param | fail | fail | V2 VPI result detail | Line 12 miscompares; obj_vlt/t_vpi_param/vlt_sim.log != t/t_vpi_param.out |
| t_vpi_put_order | fail | fail | V2 VPI result detail | Line 0 miscompares; obj_vlt/t_vpi_put_order/vlt_sim.log != t/t_vpi_put_order.out |
| t_vpi_put_value_array | fail | fail | other | error: linking with `cc` failed: exit status: 1 |
| t_vpi_savable | fail | fail | Verilator internals (out) | t/t_vpi_dump.cpp:137:10: fatal error: verilated_save.h: No such file or directory |
| t_vpi_scope_topology | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: t/t_vpi_scope_topology.v:223:20: Unsupported in carcilator: streaming of non-integral oper |
| t_vpi_struct_members_many | unsupported | unsupported | F1 front end / generator unsupported | %Error-UNSUPPORTED: obj_vlt/t_vpi_struct_members_many/t_vpi_struct_members_many.v:10014:5: Unsupported in carc |
| t_vpi_var | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_var/Vt_vpi_var failed: %Error: t_vpi_var.cpp:549: GOT = 1614809832   EXP = 53 |
| t_vpi_var2 | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_var2/Vt_vpi_var2 failed: empty%Error: t_vpi_var.cpp:85: GOT = 5   EXP = 0 |
| t_vpi_var3 | fail | fail | V2 VPI result detail | Exec of obj_vlt/t_vpi_var3/Vt_vpi_var3 failed: empty%Error: t_vpi_var.cpp:85: GOT = 5   EXP = 0 |
| t_wrapper_clone | fail | fail | Verilator internals (out) | t/t_wrapper_clone.cpp:27:41: error: 'class Vt_wrapper_clone' has no member named 'prepareClone' |
| t_wrapper_context | fail | fail | H2 verilated_cov.h / coveragep | t/t_wrapper_context.cpp:10:10: fatal error: verilated_cov.h: No such file or directory |
| t_wrapper_context_fst | fail | fail | H2 verilated_cov.h / coveragep | t/t_wrapper_context.cpp:10:10: fatal error: verilated_cov.h: No such file or directory |
| t_wrapper_context_seq | fail | fail | H2 verilated_cov.h / coveragep | t/t_wrapper_context.cpp:10:10: fatal error: verilated_cov.h: No such file or directory |
| t_wrapper_legacy | fail | fail | H3 veriuser.h (legacy PLI) | t/t_wrapper_legacy.cpp:23:10: fatal error: veriuser.h: No such file or directory |
| t_wrapper_legacy_time64 | fail | fail | H3 veriuser.h (legacy PLI) | t/t_wrapper_legacy.cpp:23:10: fatal error: veriuser.h: No such file or directory |
| t_wrapper_legacy_timed | fail | fail | H3 veriuser.h (legacy PLI) | t/t_wrapper_legacy.cpp:23:10: fatal error: veriuser.h: No such file or directory |
| t_wrapper_multicontext | fail | pass | S1 Verilated::/VerilatedContext:: statics | t/t_wrapper_multicontext.cpp:41:20: error: 'threadContextp' is not a member of 'Verilated' |

## What was done, by group (native-only, before -> after)

| group | tests | before | after |
|---|---|---|---|
| C++ `main` using `Verilated::`/`VerilatedContext` statics, legacy `V(name)` ctor, port members | t_mem_multi_io3_cc, t_order_multidriven, t_wrapper_multicontext (1 model per thread) | 0 | 3 |
| `$c` text calling `VL_PRINTF`, `-FI` header functions | t_initial, t_flag_fi | 0 | 2 |
| public variables through `rootp->` | t_public_clk, t_public_seq | 0 | 2 |
| DPI exports called from the C++ `main` | t_order_dpi_export_1..7 (4 passed in the first step), t_dpi_accessors, t_dpi_export_context_bad | 0 | 9 |
| `$c` covergroup registry | t_covergroup_iff_illegal | 0 | 1 |
| everything else (114 passes before) | | 114 | 114 |

Total 114 -> 131 of 364 (130 native-only); no pass->fail. The 9 export tests are 8 native-only (t_dpi_accessors needs the hybrid).

## Left out, and why

* Verilator internals: `verilated_imp.h`, `verilated_save.h`, `verilated_syms.h`, `VerilatedIfaceRef`, `prepareClone` (t_verilated_finish_pending, t_vpi_hierarchy_clear, t_vpi_interface_ref_lifecycle, t_vpi_savable, t_savable_open_bad2, t_scope_map, t_wrapper_clone, t_verilated_user_hooks which redefines `vl_finish`).
* Make/cmake/stats-file flows (67 tests): they check generated C++ files, `.mk`, `.json`, `__stats.txt`.
* Several models in one process or one context (t_wrapper_context*, t_gantt_two, t_leak): the shim keeps one model and one context.
* `$c` that reaches into the generated model (`this->`, `vlSymsp`, `CData` locals): t_c_this, t_func_public, t_param_public, t_opt_merge_cond, t_hier_block*.
* Coverage-point API (`VL_COVER_INSERT`, line coverage by hierarchy): t_cover_lib*, t_cover_hier_*; the Rust coverage database is covergroup-only.
* `assertOn(bool)` of the context needs a way to clear the internal assertion bit in `carcilator-rt` (`AssertState`): t_assert_ctl_arg*.
* `forceable`: the meta-comment is not carried into CIR and `VforceEn`/`VforceVal` have no Rust counterpart; nets cannot be forced through the VPI table (t_forceable_*, 10 tests).
* Arrays and `__en` members of top ports (t_mem_multi_io2_cc, t_tri_top_en_out), Verilator-internal names (`d__en0`, t_tri_inz), public module structs (`top->t->glbl`, t_trace_public_*).
* VCD details of the Rust trace path: `--no-trace-top`, trace rollover into numbered files, and an extra edge counted on the first `eval` of a traced model whose clock is raised before it (t_no_trace_top, t_trace_rollover, t_trace_timing1, t_timing_osc).
* Legacy PLI `veriuser.h` (t_wrapper_legacy*).
* Front-end and VPI detail failures that were not C++-layer problems (F1, F2, V2 buckets).
