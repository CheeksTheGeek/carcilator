# Verilator test_regress failures: LRM gaps vs Verilator-only behaviour (lane v8-vtri)

Input: the v63 native and interpreter runs of Verilator's own suite (4524 tests; native 2687 pass, interpreter 2523
pass; per-test logs of the failures were still on disk). Every test that does not pass on at least one engine is
classified in `verilator-regress-triage.tsv` (2003 rows: test, class, interp, native, category, clause, cause, basis).

Categories: **a** LRM gap in Carcilator (clause given), **b** Verilator-specific behaviour the LRM does not require,
**c** Verilator deviates from the LRM and Carcilator is right (clause quoted; listed in `docs/divergences.md`),
**d** harness or tooling problem. A trailing `?` in the TSV means the verdict is a guess after a bounded look (250 rows);
the counts below fold `?` into the base letter. The `basis` column says how the row was decided: `rule` (cause-text rule),
`rule-measured` (rule plus a measurement), `agent:read|ran|inferred` (a reviewing agent read the logs and source, ran the
interpreter, or inferred it from the failure message).

## Counts

| class | a | b | c | d | rows |
|---|---|---|---|---|---|
| semantic_sim | 302 | 480 | 49 | 250 | 1081 |
| diag_text | 32 | 519 | 6 | 5 | 562 |
| internal_inspect | 13 | 272 | 2 | 34 | 321 |
| diag_fail_nogold | 4 | 14 | 0 | 1 | 19 |
| lint_accept | 1 | 9 | 2 | 0 | 12 |
| other | 2 | 6 | 0 | 0 | 8 |
| **total** | **354** | **1300** | **59** | **290** | **2003** |

Rows include the 254 tests the driver skipped on both engines (177 "no constraint solver", 71 SystemC, others), and
tests that fail on only one engine. `c` rows: 21 have the LRM sentence checked against the PDF by me (listed in
`docs/divergences.md`), the other 38 are `c?` (agent verdict, unverified, do not act on them yet).

diag_text and internal_inspect were not sampled: every row was classified, diag_text by rule from Verilator's expected
messages (lint warnings, "Unsupported:" gates, same-location text differences) plus three reviewing agents for the 222
rows the rules left over.

### What the (b) and (d) rows are

(b), 1300 rows: Verilator-generated-file inspection (C++, tree, json, stats, log: 243), Verilator "Unsupported:" errors on
LRM-legal code (166: Carcilator is not wrong there), Verilator lint warnings as the whole expectation (87), same error
location with different wording (81), SystemC (71), C++ harnesses on `verilated.h`/`Vtop.h`/VPI (36 + 26), VCD/FST/SAIF
files that differ only in scope or variable naming (49), `$c` (16), coverage.dat/vlcov (17), `-E` output (11), CLI
flags, `--lib-create`, the rest. The VCD verdicts were checked with a script (strip headers, map ids to hierarchical
names, compare value changes of the common signals): 24 of 26 verifiable dumps have identical values (2 more had no dump file); the two with
different values (`t_trace_packed_struct_cc_vcd`, `t_trace_type_dupes_default_vcd`) are tagged `b?` for a second look.

(d), 290 rows, the ones that matter:

* **The driver skips 177 constraint tests with "No constraint solver installed" (`z3 --help || cvc5 --help` fails on
  this host).** Carcilator needs no external solver. Run bare under `--interp`, **90 of the 177 pass** (6 of 6 sampled
  also pass native), so the harness hides them; the other 87 fail for real reasons and are classified in the (a) list
  (constraints/randomize, 18.x). The suite therefore measures clause 18 only through the 87 failures. Fixing the
  capability probe (not done: no fixes in this lane) would turn 90 skips into passes.
* 24 native-only failures "Exec of make failed: Vt_x.mk: No such file". Reproduced with the regress driver (24/24 again),
  so not a race. The shim exits 0 with an empty compile log and writes no `.mk` (`native_driver()` in
  `crates/carcilator/src/rust_run.rs` returned false, so the `-cc` path does nothing). Standalone, `t_unicode` gets its `.mk` when the `--exe` main.cpp path resolves from the current directory and is silent
  (exit 0, nothing written) when it does not (`../obj_vlt/..` from a directory where it is missing); the driver's cwd
  handling for these 24 was not isolated.
  Root cause not isolated. A silent success that builds nothing is the dangerous kind of harness bug.
* 35 + 4: `--interp` cannot run C++ harnesses (`--exe` without `--binary`); 128 interp-only failures in total where
  native passes (trace, file checks, SAIF, DPI open arrays in the interpreter's DPI host).
* 10 native: two models in one process (`t_trace_two_*`) fail in `make`; 2 generated-Rust compile errors
  (`cannot find type ContextRef`, `t_multitop_inst_name_*`); `Dpi.h` emitting `extern void =();` (3).

## (a) causes ranked

Ranked by tests, then by how common the construct is in real RTL/testbench code. "corpus" = files containing the construct
among the 8143 `.sv/.v/.svh` files of RTLMeter designs plus OpenTitan under `/mnt/bulk/carc-bench` (crude greps, an
upper bound that also hits comments; RTLMeter designs include their testbenches). `repro` = the red reproducer in
`tests/lrm/triage/` (red on `--interp` and on `CARCILATOR_CODEGEN=native-only`; golden written from the LRM).

| # | cause (clause) | tests | real-RTL commonness | repro |
|---|---|---|---|---|
| 1 | Constrained randomization: rand structs/arrays/assoc/queues, `foreach`, global constraints through nested handles, function calls and reductions in constraints, `std::randomize`, `randomize() with` scoping (18.4-18.12) | 70 (+87 hidden behind the solver skip, partly the same) | high in DV code: `constraint` in 731 corpus files, `.randomize(` in 99 | `rand_global_nested_18_5_8`, `rand_unpacked_struct_18_4` |
| 2 | System tasks and format details: `$monitor` re-evaluation of `$time` (5 tests), `$finish` not immediate (2, a known copy of Verilator, see divergences.md), `$display` empty arguments, `$fopen` MCD, non-literal `$sformat` format, `$timeunit`, `$exit`, `$acosh`, `$left/$right` on types, `$sscanf` details (21.x, 20.x) | 32 | `$monitor` and `$display` are everywhere in testbenches | `monitor_time_21_2_3` |
| 3 | Aggregate operators: `==`/`!=`/`===`/`!==` on unpacked arrays/structs/assoc, unpacked-array concatenation `{a,5,6}`, unpacked slices `a[7:1] <= a[6:0]`, `inside {array/queue}`, queue slice assignment, streaming into/over unpacked types (11.2.2, 10.10, 7.4.6, 11.4.13, 11.4.14) | 29 | medium: unpacked slice/`inside` used in testbenches | `aggregate_eq_11_4_5`, `unpacked_slice_7_4_6`, `inside_array_11_4_13` |
| 4 | Operators: `&&`/`||` do not short-circuit a null class handle (`h != null && h.x`, 11.3.5; 5 tests), `real++`, `?:` over class handles/derived classes or with a string predicate (panic), signed/unsigned mix in a continuous assign, `a[f()]++` double evaluation, out-of-range select reads, `foreach(a[,j])` (11, 12) | 28 | **very high** for the null guard: any class-based testbench | `short_circuit_null_11_3_5`, `string_cond_11_4_11` |
| 5 | Class features: shallow copy `new obj` (7 tests), implicit `super.new()` with defaulted arguments, `extends Base(5)`, virtual calls through interface-class handles (diamond), `C#(0)::member`, extern prototypes in nested classes (8.12-8.26) | 28 | UVM-style code: high for super.new/extends; `new obj` copy rare | `class_shallow_copy_8_12` |
| 6 | Clocking blocks: drive/read of a clockvar through a hierarchical or virtual-interface path, intra-assignment `<= ##N`, positive input skew, `#1step`, `default clocking cb;` (14.x, 9.4.1) | 22 | `clocking` in 85 corpus files; `#1step` in 5 | `clocking_drive_hier_14_16` |
| 7 | Assertions: `disable iff` is sampled at clock edges rather than asynchronous (16.12.14), match counts of `[=N]`, `within`, `intersect`, `throughout`, `$past` with inferred clock in procedural code, `let`/`untyped` formals, `checker` instances, `$inferred_disable` (16.x, 17) | 20 (about half are count mismatches marked `a?`) | high: `$rose/$fell` in 281 files, `$past` 176, `assert property` 83 | none (counts need a cycle-accurate golden; see Not done) |
| 8 | Covergroups: option assignment, `bins ... with` plus `iff`, handle `== null`, constructor-event covergroups, class-embedded covergroup arguments, missing bin diagnostics (19.x) | 15 | `covergroup` in 116 files | none |
| 9 | Event control on expressions: `@(a^b)`, `@(posedge expr)`, constants in an event list, `<= @(ev) v`, `iff` in a class task (9.4.2, 9.4.5) | 14 | medium | none |
| 10 | `force`/`release` are not continuous: `force b = a` does not follow `a`; `release` of a net or array element does not restore its driver (10.6.x) | 14 | `force` in 287 files | `force_continuous_10_6_2` |
| 11 | Hierarchical references into named blocks, other instances and other top modules, hierarchical task calls through a top name, upward references in generate scopes (23.6-23.8) | 13 (plus clocking and virtual-interface tests that fail on the same message) | **very high**: instance-path references in testbenches and bind code | `hierref_named_block_23_6` |
| 12 | Front-end accepts illegal code: duplicate class methods, `extends` of an undeclared class or cycle, trailing comma in `#( )`, ANSI port redeclared in the body, `` `default_nettype none`` ignored, `export` of a missing package (3.13, 8.13, 23.2.2.2, 23.10, 22.8, 26.6) | 10 + 32 diag_text rows | low for RTL, relevant for lint-grade compliance | `diag_param_trailing_comma_23_10` |
| 13 | Virtual interface and interface arrays: instance array to virtual-interface array, parameter through a virtual handle (25.9) | 9 | `virtual interface` in 278 files | none |
| 14 | `disable <block>` from another process; `process` class `suspend/resume/kill` (9.6.2, 9.7) | 9 | `disable name` in 657 files, but most are same-thread; the gap is the cross-process case | `disable_block_other_thread_9_6_2` |
| 15 | Parameters of struct type or from function calls, `localparam type` from interface typedef (6.18-6.20) | 8 | medium | none |
| 16 | Net alias `alias a = b;` (10.11) | 7 | low (19 corpus hits are mostly comments) | `alias_10_11` |
| 17 | Net-declaration delay `wire #3 v;` ignored (6.7.1) | 3 | very low (2 files) | `net_delay_6_7_1` |
| 18 | DPI: export called back from an import (context), same import in two specializations (35.x) | 4 | medium for DPI users | none |
| 19 | Other single-test gaps (class handle as associative key collides: 7.8; `$cast` between non-class types; `config` use clause assertion; `specify $setuphold`) | 19 | `assoc_class_key_7_8` | `assoc_class_key_7_8` |

Most of the checked reproducers were wrong at least once on the first try, so every reproducer was run on both engines
before it was kept; three drafts were dropped because they were green or because my first reading of the LRM was wrong
(chained unary `- ~c` is not legal per A.8.3 `unary_operator primary`, a variable initialiser plus a continuous assign
needs a clause I could not confirm, and `rand` dynamic arrays with `foreach` pass).

## Not done / caveats

* 250 rows are `?` guesses; 38 `c?` rows are not verified against the LRM text. Re-check the `basis=agent:inferred` rows first.
* No reproducers for the SVA count mismatches (need a cycle-accurate golden from the LRM semantics), covergroups, event
  control on expressions, virtual-interface arrays, DPI, parameters of struct type. Their test names are in the TSV.
* The diag_text "no diagnostic" bucket: false accepts were confirmed with `--interp` for the six listed in row 12, not for
  every row.
* The native engine was exercised only for the reproducers and 6 solver-skipped tests; the interpreter was used for the
  rest of the probing. Rows tagged `[interp-only]` mean the native engine passes.
* Corpus counts are crude greps (see above).
