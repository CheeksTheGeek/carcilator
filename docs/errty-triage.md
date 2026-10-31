# `<error>` type triage (lane v3-errty)

Method: `CARC_SLANG_DUMP=1 carcilator ...` prints every slang diagnostic (severity, code, file:line,
message, byte offset/length, whether a buffer is attached) before routing. An `<error>` type means
slang bound an expression or declaration it rejected with one of those diagnostics (Verilator accepts the
construct). 125 non-covergroup tests of `errty-tests.txt`; interp baseline 0 passing.

Fix status after this lane: interp 0 -> 57 of the 125 (+3 `*_stats` inspect tests that cannot pass: they read
Verilator's internal stats files); native 0 -> 66 (pure native except the three `t_dpi_arg_*_type`, hybrid).

| Cause (slang diagnostic) | Tests | Fix location | Status |
|---|---|---|---|
| `TypeHierarchical`: `typedef if0.rq_t t;`, `localparam type T = io.types.a_t;`, `$bits(types.x_t)` (type named through an instance or interface port) | ~62 (`t_lparam_assign_iface_typedef*`, `t_lparam_dep_iface*`, `t_iface_*`, `t_paramgraph_*`, `t_typedef_iface_typedef*`, ...) | carc-front `hier_types.rs` (source rewrite, second compile) | fixed: 57. Open: `t_lparam_assign_iface_typedef4` (`if0.rq_t[1:0]`: packed dimensions cannot follow `type(...)`), 3 `*_stats` (inspect tier), `t_typename_class*` (`i.is_t` inside a class-heavy test that also needs covergroups) |
| `AssignToNet`: procedural assignment to a `wire` / untyped `output` | 15 (`t_langext_*` 5, `t_opt_const*` 4, `t_trace_type_dupes_*` 6) | carc-front `hier_types.rs` `net_to_var` (declaration becomes `reg`) | fixed: langext 5, opt_const_no_opt 1 (other 3 are inspect-tier). `t_trace_type_dupes_*` now compile and run, but fail the VCD/SAIF compare: scope naming of generate blocks and packages in the trace (trace lane, not an `<error>` problem) |
| `InOutVarPortConn`: a variable connected to an `inout` port | `t_opt_const*` | same: variable declaration becomes `wire` | fixed |
| `UnboundedLiteral` `$` in `q[$-1]`, `inside {[$:100]}` | `t_queue_back`, `t_event_assoc`, `t_inside_unbounded_both` | carc-elab `expr.rs` | fixed: event_assoc, inside_unbounded_both. `t_queue_back` still needs queue range selects (`q[0:$-1]`, a new queue built from a slice) |
| `$size/$high/$low/$left/$right/$increment` of dynamic arrays / queues | `t_dynarray_multid` | carc-elab `agg.rs` `array_query` | fixed |
| `FormatUnspecifiedType`: `$display(arr)` implied `%p` | `t_mem`, `t_sys_sformat*`, `t_display` | carc-front rewrite to `$sformatf("%p", arg)` | fixed `t_mem`; `t_sys_sformat*` need the next two rows too |
| `$sformat/$swrite*` system tasks missing | `t_sys_sformat*` | carc-elab `sys.rs` | fixed (lowered to `SFormatF` + store); `%l` implemented |
| dynamic format string `$sformat(s, {"FMT=", fmt}, v)` | `t_sys_sformat*` | needs a runtime-format `SysFn` in carc-ir, interp, rt and native | not done |
| `BadAssignment`/`BadBinaryExpression` chandle vs integer macro (`define NULL 64'd0`) | `t_dpi_arg_{input,inout,output}_type` | carc-front rewrites the integer macro to `null`; DPI marshalling of chandle (interp `to_dpi_c`/`from_dpi`, export outputs, native export adapter) | input + inout fixed (interp), native falls back to the hybrid because exported strings are not native (`e_string`); `output` fails on `e_array_2_state_1` (packed-array output in DPI exports) |
| `FormatSpecifierWidthNotAllowed` (`%0C`, `%0v`, `%0u`, `%4p`) | `t_display*` 4 | slang rejects; needs a string-literal rewrite plus runtime support for the extra conversions | not done |
| `TaskFromFinal` (task call in `final`) | `t_display_m_combine`, `t_property_nfa_final_past`, `t_timescale_parse` | slang turns the call into an invalid statement (BR-elab-7); a rewrite would have to turn the task into a function | not done |
| `EmptyArgNotAllowed` (`$timeformat(-9,,,)`, `$past(in,2,,)`) | `t_display_time`, `t_past` | rewrite empty arguments to their defaults | not done |
| `GlobalClockEventExpr`, `InferredValDefArg`, no-clock assertions, `Property` items, unary property | `t_past_funcs`, `t_assert_disable_count`, `t_past`, `t_prop_always*`, `t_property_nfa_final_past` | assertion lane (v3-sva) | out of scope |
| `ConstEvalNonConstVariable`: `assign W[A1] = ...` with a port as the index | `t_tri_select*` | slang requires a constant net-lvalue index | not done |
| `SelectAfterRangeSelect`: `mem[2:5][2]` | `t_slice_display` | slang | not done |
| `BadIntegerCast`: `4'({<<{x}})` | `t_stream` | slang | not done |
| `ObjectTooLarge` (`longint a[1<<28]`) | `t_public_flat_rw_large_offset` | slang 2^31 byte limit | not done |
| `GenericClassScopeResolution`, `RecursiveClassSpecialization` | `t_class_param_noparen`, `t_typename_class*` | slang | not done |
| `ExpectedDeclarator`/`ExpectedToken` (C++ inside `` `systemc_header ``) | `t_extend*` | the `` `systemc_* `` directives would have to be skipped by the preprocessor | not done |
| unknown system names `$get_initial_random_seed`, `$dpii_display`, `$cpure`, `$unknown_sys_*` (`--bbox-sys`), multi-argument `$c` | `t_sys_get_init_seed`, `t_runflag_seed_zero`, `t_dpi_display`, `t_dpi_sys`, `t_cpure`, `t_flag_bboxsys`, `t_flag_csplit_eval`, `t_func_rand`, `t_verilated_debug`, `t_inside_unbounded` (`$c32`) | register user system functions (BR-elab-7) and add the matching `SysFn`s; `$c` with C++ text cannot run | not done |
| `type reference` expressions `case (type(real))` | `t_type_compare`, `t_type_expression_compare` | carc-elab type-expression lowering | not done |
| `$ferror` | `t_sys_file_basic`, `t_sys_file_autoflush` | new `SysFn` + runtime errno string | not done |
| `BadSystemSubroutineArg`: `$bits(chandle)` | `t_var_types` | slang | not done |
| `FormatUnspecifiedType` on `assoc_c` etc. in `t_display` | `t_display` | rewritten (see above) but the test also needs `%C/%v/%u` | not done |

## How `hier_types` works (the large win)

slang's `Lookup.cpp:572` refuses a type found through an instance and has no option to allow it, so the
front end recompiles with rewritten sources when pass 1 reports `TypeHierarchical`, `AssignToNet`,
`InOutVarPortConn`, `FormatUnspecifiedType` or a chandle `BadAssignment`:

* `if0.rq_t` becomes `type(if0.__carc_tv_rq_t)` and every `typedef ... rq_t;` directly in a module,
  interface or program body is followed on the same line by `rq_t __carc_tv_rq_t;`. `type()` of a
  hierarchical *value* is legal, and slang elaborates the dummy per instance, so parameters, nesting, arrays
  of instances and generate scopes are right with no evaluation of our own.
* Rewritten files go to a private 0700 temp directory (exclusive creation, absolute and `..` include names are
  never shadowed, nothing is written outside it), start with `` `line 1 "<original name>" 0 `` so names and
  line numbers are unchanged, and the directory is the first `-I` so rewritten includes win.
* Diagnostics that mention the dummy names are dropped; the extra first line is removed from diagnostic
  source text.
* A hierarchical type reference in a macro argument has no buffer in the diagnostic: the identifier is found
  on the diagnostic's line by length and by being a known body typedef name.
* A value parameter (`localparam p = if0.rq_t;`, Verilator error "Expecting a data type") is left alone.

Minimal repro for the slang limit (cannot be fixed outside slang):

```systemverilog
interface x_if; typedef logic [3:0] t; endinterface
module top; x_if i(); localparam type T = i.t; T v; endmodule  // TypeHierarchical
```
