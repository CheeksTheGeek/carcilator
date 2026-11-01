# Interpreter-passes, native-did-not: causes and fixes (lane v4-parity)

Gap list: `docs/native-gaps.tsv` (generator verdicts), 31 unsupported before, 11 after (the remaining 11 are
drive strengths / pulls / tri, `Mode::nets4`, lane v3-perf3). Tests: `crates/carc-codegen-native/tests/parity.rs`
plus the regress ids below.

| Cause | Fix | Tests |
|---|---|---|
| Design with no top module (packages, classes, UDPs, `$unit` variables) | `design::emit` adds an empty `$root` module | t_mod_nomod, t_udp_binary, t_class_defaultparam_import, t_recursive_module_bug |
| `$fgets` / `$fscanf` / `$sscanf` / `$system` had no native form (place arguments) | `body.rs` emit_fgets/emit_scanf; `scan` moved into `carcilator-rt` `scanio` and shared with carc-interp | t_sys_fgets_loop, t_sys_file_eof, t_sys_file_scan, t_sys_file_scan2, t_sys_file_scan_delay, t_sys_system |
| Comb/wait sensitivity refused a package/class call | `hier.rs` `collect_rw` follows package, static and method calls like carc-interp | t_class_param_typedef3/4/5, t_multidriven_funcret0, t_struct_param_overflow, t_unpacked_str_init |
| `@(e[k])` on a named event in an associative/dynamic array | `loc_term` watches the element as a location | t_event_assoc, t_process_fork |
| DPI export with a `string` argument; import `chandle` output | `dpi.rs` adapters; `carcilator_dpi::native::stash_cstr` keeps the returned C string | t_dpi_arg_input_type, t_dpi_arg_inout_type |
| Dead-storage pass deleted module variables only class methods read | `carc-opt` deadstore counts class-body upward references | t_class_nested_split_var |
| Model exposed only the first top's ports | `model.rs` ports of all tops, clashing names `<top>.<port>` | t_multitop_sig |
| `/*verilator tracing_off*/` ignored | `carc-front::trace_spec` + `no_trace` in `rust_run` | t_trace_empty |
| VPI accessors read stale `w.s{i}` of variables the static partition holds; `--protect-ids` | `vpi.rs` accessors over `w.sd.v{i}`; keyed ids (SHA-512, as Verilator) and `<exe>__idmap.xml` | t_vpi_comb_protect_ids |

## Not fixed
* t_x_assign_unique_0/1: `--x-assign unique` (Verilator's default) gives each X constant a random value; the
  elaborator maps X to 0, so native builds with a C++ main see 0. A fix changes constants for every test (the
  harness passes `--x-assign unique` everywhere): needs a decision. The interpreter run passes only because
  no C++ main checks the values.
* t_randomize_bbox: expects Verilator to fail the lint; the reference Verilator here exits 0 as well. The
  interpreter "passes" by hitting `$stop` while simulating. Not a native gap.
* t_clang_constructor_limit: separate lane.
