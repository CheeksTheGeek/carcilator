# sv-tests conformance (chipsalliance/sv-tests)

How Carcilator does on the in-tree sv-tests (1028 `.sv` files), against the reference Verilator 5.053. Measured by
lane v8-lrm1; the first columns of the baseline come from `/mnt/bulk/carc-scratch-ia/svtests-report.md`
(lane v8-svtests, main b4b52ab).

## How to run

`tools/svtests/` holds the runners and drivers. The runners subclass sv-tests' stock `tools/runners/Verilator.py`
(identical command line and modes; only the executable changes) and are copied to `<sv-tests>/tools/runners/`:

* `Carcilator_native.py`: `CARCILATOR_CODEGEN=native-only` (no hybrid, no interpreter linked into the model);
* `Carcilator_interp.py`: `--interp`.

```
CARCILATOR_BIN=<target>/release/carcilator SVT_PY=<sv-tests venv python> \
  python3 tools/svtests/run_suite.py <sv-tests> Carcilator_native <outdir> 8 ['<test regex>']
```

The driver runs the stock `tools/runner` per test and recomputes the stock verdict (`rc < 126` and
`should_fail == (rc != 0)`, plus `logparser.parseLog` for simulation tests). Preprocessing tests run
`carcilator -P -E`, parse/elab tests `--lint-only`, simulation tests `--binary` and then the model.
`tools/svtests/analyze.py` builds the comparison tables. The UVM tests need the submodule `third_party/tests/uvm`.

## Result

Tests passed per chapter. "before" is main b4b52ab (852 of 1028 in both modes); "after" is the final binary of this
lane (native-only and interpreter agree on all 1028 verdicts).

| chapter | tests | Verilator | native before | native after | interp before | interp after |
|---|---|---|---|---|---|---|
| chapter-5 | 50 | 50 | 50 | 50 | 50 | 50 |
| chapter-6 | 84 | 79 | 81 | 82 | 81 | 82 |
| chapter-7 | 104 | 101 | 83 | 101 | 82 | 101 |
| chapter-8 | 53 | 49 | 52 | 53 | 52 | 53 |
| chapter-9 | 46 | 42 | 46 | 46 | 46 | 46 |
| chapter-10 | 10 | 10 | 10 | 10 | 10 | 10 |
| chapter-11 | 88 | 82 | 86 | 86 | 86 | 86 |
| chapter-12 | 27 | 22 | 27 | 27 | 27 | 27 |
| chapter-13 | 15 | 15 | 15 | 15 | 15 | 15 |
| chapter-14 | 5 | 5 | 5 | 5 | 5 | 5 |
| chapter-15 | 5 | 5 | 5 | 5 | 5 | 5 |
| chapter-16 | 52 | 24 | 25 | 25 | 25 | 25 |
| chapter-18 | 134 | 134 | 57 | 122 | 57 | 122 |
| chapter-20 | 47 | 46 | 38 | 46 | 38 | 46 |
| chapter-21 | 29 | 29 | 24 | 29 | 25 | 29 |
| chapter-22 | 75 | 75 | 56 | 75 | 56 | 75 |
| chapter-23 | 3 | 3 | 3 | 3 | 3 | 3 |
| chapter-24 | 1 | 1 | 1 | 1 | 1 | 1 |
| chapter-25 | 1 | 1 | 1 | 1 | 1 | 1 |
| chapter-26 | 2 | 2 | 2 | 2 | 2 | 2 |
| generic | 184 | 184 | 184 | 184 | 184 | 184 |
| sanity.sv | 1 | 1 | 1 | 1 | 1 | 1 |
| testbenches | 11 | 1 | 0 | 0 | 0 | 0 |
| uvm | 1 | 1 | 0 | 1 | 0 | 1 |
| TOTAL | 1028 | 962 | 852 | 970 | 852 | 970 |

| kind | tests | Verilator | native | interp |
|---|---|---|---|---|
| lint/elab/parse (should pass) | 578 | 560 | 578 | 578 |
| lint/elab/parse (should_fail) | 13 | 13 | 13 | 13 |
| preprocessing (should pass) | 77 | 77 | 77 | 77 |
| preprocessing (should_fail) | 13 | 13 | 13 | 13 |
| simulation (should pass) | 294 | 252 | 239 | 239 |
| simulation (should_fail) | 53 | 47 | 50 | 50 |


Native-only and interpreter: 970 each, up from 852 (Verilator: 962). No test went from pass to fail.

"lint/elab/parse (should pass)" counts the 64 UVM elaboration tests, which now pass because the compile no longer
aborts. 25 of the 77 should-pass preprocessing tests print nothing because they only define macros (Verilator: 31
of 77), so those verdicts are real now (before, `-P -E` printed nothing for any test).

## Re-measured on integ/v35, and after lane v8-svt (2026-11-04)

The tables above were measured by v8-lrm1 (970). Re-run on integ/v35 (`tools/svtests/run_suite.py`, fresh log
dirs, `-j 4`, native-only and interpreter agree on all 1028 verdicts, both before and after):

| | tests | Verilator | v35 before | v8-svt after |
|---|---|---|---|---|
| TOTAL | 1028 | 962 | 982 | **983** |
| simulation (should pass) | 294 | 252 | 251 | **252** |
| simulation (should_fail) | 53 | 47 | 50 | 50 |
| lint/elab/parse (should pass) | 578 | 560 | 578 | 578 |
| lint/elab/parse (should_fail) | 13 | 13 | 13 | 13 |
| preprocessing | 90 | 90 | 90 | 90 |
| chapter-18 | 134 | 134 | 134 | 134 |
| chapter-16 | 52 | 24 | 25 | 25 |
| chapter-20 | 47 | 46 | 46 | 47 |
| testbenches | 11 | 1 | 0 | 0 |

Chapter 18 is complete (the 12 `randsequence` tests were fixed by sv-lang rev ef2df4364; 109 of the 134 are
elaboration-only and none of the 25 simulation ones calls `randomize`). Every remaining chapter-16 failure is a
`-uvm` simulation test. The one gained test is 20.14 (`$coverage_*`). Simulation should-pass is now level with
Verilator (252), not ahead.

45 tests fail. Verilator passes 5 of them, we fail those: 16.9 `sequence-past-uvm` and `sequence-stable-uvm` and
`testbenches/uvm_test_run_test` (UVM must elaborate and run, see `docs/spikes/v8-svt.md`), 7 associative array
`'{default: "hello"}` (the default value is a property of the container), and 16.10 `sequence-local-var-fail`
(a should-fail simulation test that fails at run time as intended; the stock `parseLog` rejects the printed
failing assert). The other 40 fail in Verilator too: 34 UVM simulation tests, two LRM 6.5 should-fail tests
(multiple or mixed assignments to a variable: slang's `MultipleContAssigns`/`MixedVarAssigns` are dropped for
Verilator parity), two tagged-union tests, 11.4.14.4 dynamic streaming, and 7 `unpacked_multidim_array`
(signed/unsigned mismatch in the printed assert, unsatisfiable under `parseLog`).

## What changed (by cause)

| tests | cause | fix |
|---|---|---|
| 64 | UVM: the process aborted (SIGABRT) in slang's analysis pass on every design that includes `uvm_pkg.sv` | slang's freeze sweep misses a method body of a class specialization first created inside another specialization; the analysis then binds it on the frozen compilation and the second assertion during unwinding is `std::terminate`. Not our call order and not a debug-assert slang. Written up with a reproducer as `BR-freeze-1` in `docs/binding-requests.md`; here the analysis (it only feeds lints) runs once in a forked child first and is skipped when the child died (`carc_front::compile`). `extern` class methods (`extern virtual function ...;` plus `function uvm_object::get_name`) were not methods at all: fixed in `carc-elab/src/class.rs`. |
| 19 | `-P -E` | `-E` now preprocesses only (slang preprocessor), prints the text, does not parse or elaborate: empty macro arguments (22.5.1), unknown pragmas (22.11), `` `define define`` is an error, PREPROCZERO still reported |
| 2 | `randcase` | cumulative weights, `$urandom_range`, error when all weights are zero |
| 7 | `$dist_*` | exact port of `verilated_probdist.cpp` (`carcilator-rt/src/probdist.rs`), seed written back |
| 7 | array locators with `with` (`find`, `find_index`, `find_first[_index]`, `find_last[_index]`) and `sum/product/and/or/xor with` | expanded in place to a loop; `item`, `item.index` and enclosing locals are visible (`carc-elab/src/agg.rs`, `locator_loop`) |
| 7 | unpacked and queue range selects | `q[a:b]` (clamped), `arr_b[5:3] = arr_a[2:0]`, `[b +: w]`, queue retyping between bounds |
| 2 | `==`/`!=` on unpacked arrays and slices | element-wise (integral and string elements) |
| 1 each | `$countbits`, `$monitoron/off`, `$ferror` (errno of the last failed open + `strerror`), `$ungetc` (push-back, `$fgetc` returns it), `$fread` into a scalar in native, `$dumpports` with a string variable file name, unpacked struct member default values, unpacked unions of vectors (one shared storage, interpreter and native), class parameter read through a handle (`obj.P`), keyed associative pattern literals, `$realtobits`/`$bitstoreal`, 6.19 sized enum literal of the wrong width (WIDTHTRUNC/WIDTHEXPAND, an error under `-Werror-WIDTH`) | see the commits |
| 1 | interpreter `exists()` printed -1 | the 1-bit result was not converted to the call's `int` type (`carc-interp/src/agg.rs`) |

## Remaining gaps (tests Verilator passes and we fail: 17 of 1028)

| tests | cause | why it is not done |
|---|---|---|
| 12 (18.17 x12) | `randsequence`: `Unsupported in carcilator: RandSequence statement` | the statements of a `{ ... }` code block are not reachable through sv-lang (`StatementBlockSymbol::tryGetStatement` has no C API; `slang_symbol_body` handles only procedural blocks and subroutines; the generic children walk skips it). `BR-randseq-1` in `docs/binding-requests.md`. Productions, rules, weights, `if`/`case`/`repeat` productions, `rand join` and arguments are all readable, so the lowering is a small job once the accessor exists. |
| 3 | UVM simulation (16.9 sequence-past-uvm, sequence-stable-uvm, testbenches/uvm_test_run_test) | the model now elaborates but needs, in the order they are reported: `get_randstate/set_randstate/srandom` (built-in class methods, 14+14+1 uses), `to_string` calls, `foreach` over a class-typed or associative-of-class container ("foreach over this type", 2), `uvm_callback_iter#(...)` and `uvm_object_registry#(...,"<unknown>")` class types, `next/first/get_next` on those, one `element select of this type`, one `class member outside a method`. The 34 UVM simulation tests that Verilator fails too are also still red. |
| 1 | 7 arrays/associative/literals: `'{default: "hello"}` | an associative array's default value (the value read for a missing key) is a property of the container that the container model (`Value::Map`, `dynv`) does not have; keyed literals `'{1: "a"}` work |
| 1 | 16.10 sequence-local-var-fail | a should-fail simulation test. We run it, it fails at run time as intended, but the stock `parseLog` marks the printed failing assert line as a failure; Verilator only passes it through a syntax error. Runner semantics, not a simulator gap. |

Also not done (no sv-tests verdict depends on them): `sort/rsort/min/max/unique ... with` (the `with` clause is expanded for
the locator and reduction methods only), `$fread` into a memory in native (interpreter has it), the original text of
`` `pragma`` lines in `-E` output (slang prints directives only together with all other directives), and
`-E` output formatting identical to Verilator's (whitespace and line breaks differ; the verdict is the exit code).

## After lane v8-rand (2026-11-04)

Interpreter, all 1028 tests (`tools/svtests/run_suite.py`, `-j 3`): **1014** (Verilator 962, v8-svt 983).

| chapter | tests | Verilator | v8-svt | v8-rand (interp) |
|---|---|---|---|---|
| chapter-11 | 88 | 82 | 86 | 87 (11.4.14.4 dynamic streaming) |
| chapter-16 | 52 | 24 | 25 | 46 (the UVM simulation tests) |
| testbenches | 11 | 1 | 0 | 9 |
| everything else | 877 | | | unchanged |

Still failing (14): `11.9 tagged_union_member_access-sim`, `16.10 sequence-local-var-fail` (runner semantics), five more 16.x UVM
tests (`16.11 sequence-subroutine`, `16.13 sequence-multiclock`, `16.17 expect`, `16.7 sequence-and`, `16.7 sequence-throughout`:
Verilator fails them too), `6.5` x2, `7 associative literals` (`'{default:}`), `7 unpacked_multidim_array`, `7 unions/tagged/basic`,
`testbenches/uvm_agent_active` and `uvm_driver_sequencer_env` (300 s timeout: the run never finishes).

The three UVM simulation tests Verilator passes (`16.9 sequence-past-uvm`, `sequence-stable-uvm`, `testbenches/uvm_test_run_test`) pass in the
interpreter. Native-only: the model generates, builds (about 6 minutes on 3 CPUs, 13 minutes of CPU) and runs `uvm_test_run_test` to
`SUCCESS, simple_test called` with the UVM report summary, but sv-tests' per-test limit is 300 s, so the native-only runner reports a timeout
for the UVM tests (`testbenches/uvm_sequence` fits and passes). The other 302-test subset (chapters 7, 16, 18, testbenches, uvm) agrees with the
interpreter wherever the build fits the limit.

## Re-measured on main 68bbbf1 (2026-11-05)

Binary: `/mnt/bulk/carc-target/main-bench/release/carcilator` built from main 68bbbf1. Run with `tools/svtests/run_suite.py` (`-j 6`,
CPUs 0-11), native and interp modes.

- Native: 984 of 1028 pass.
- Interp: 1014 of 1028 pass.
- Verilator: 962 of 1028 (carried from the prior table; no Verilator run was repeated here).
- Native and interp disagree on 30 tests. All 30 are UVM tests (chapter-16 `*-uvm.sv` and `testbenches/uvm_*.sv`): native reports FAIL,
  interp reports PASS. See the UVM note in the section above for the native-only cause.

Per chapter (tests, then pass counts):

| chapter | tests | Verilator | native | interp |
|---|---|---|---|---|
| chapter-5 | 50 | 50 | 50 | 50 |
| chapter-6 | 84 | 79 | 82 | 82 |
| chapter-7 | 104 | 101 | 101 | 101 |
| chapter-8 | 53 | 49 | 53 | 53 |
| chapter-9 | 46 | 42 | 46 | 46 |
| chapter-10 | 10 | 10 | 10 | 10 |
| chapter-11 | 88 | 82 | 87 | 87 |
| chapter-12 | 27 | 22 | 27 | 27 |
| chapter-13 | 15 | 15 | 15 | 15 |
| chapter-14 | 5 | 5 | 5 | 5 |
| chapter-15 | 5 | 5 | 5 | 5 |
| chapter-16 | 52 | 24 | 25 | 46 |
| chapter-18 | 134 | 134 | 134 | 134 |
| chapter-20 | 47 | 46 | 47 | 47 |
| chapter-21 | 29 | 29 | 29 | 29 |
| chapter-22 | 75 | 75 | 75 | 75 |
| chapter-23 | 3 | 3 | 3 | 3 |
| chapter-24 | 1 | 1 | 1 | 1 |
| chapter-25 | 1 | 1 | 1 | 1 |
| chapter-26 | 2 | 2 | 2 | 2 |
| generic | 184 | 184 | 184 | 184 |
| sanity.sv | 1 | 1 | 1 | 1 |
| testbenches | 11 | 1 | 0 | 9 |
| uvm | 1 | 1 | 1 | 1 |
| TOTAL | 1028 | 962 | 984 | 1014 |

## LRM defaults (lane v8-lrmdef, 2026-11-09)

Plain runs now follow the LRM: four-state values, a failed assertion (and `$error`) reports and the run continues,
cover pass actions run, packed-struct `inout` ports are connected (`docs/divergences.md`, top table). This runner
uses the defaults (no `--verilator-compat`). All 1028 tests, `tools/svtests/run_suite.py`, native-only and
interpreter, compared with the main 68bbbf1 table above.

| chapter | tests | Verilator | native 68bbbf1 | native LRM defaults | interp 68bbbf1 | interp LRM defaults |
|---|---|---|---|---|---|---|
| chapter-5 | 50 | 50 | 50 | 50 | 50 | 50 |
| chapter-6 | 84 | 79 | 82 | 82 | 82 | 82 |
| chapter-7 | 104 | 101 | 101 | 101 | 101 | 101 |
| chapter-8 | 53 | 49 | 53 | 53 | 53 | 53 |
| chapter-9 | 46 | 42 | 46 | 46 | 46 | 46 |
| chapter-10 | 10 | 10 | 10 | 10 | 10 | 10 |
| chapter-11 | 88 | 82 | 87 | 87 | 87 | 87 |
| chapter-12 | 27 | 22 | 27 | 27 | 27 | 27 |
| chapter-13 | 15 | 15 | 15 | 15 | 15 | 15 |
| chapter-14 | 5 | 5 | 5 | 5 | 5 | 5 |
| chapter-15 | 5 | 5 | 5 | 5 | 5 | 5 |
| chapter-16 | 52 | 24 | 25 | 25 | 46 | 44 |
| chapter-18 | 134 | 134 | 134 | 134 | 134 | 134 |
| chapter-20 | 47 | 46 | 47 | 47 | 47 | 47 |
| chapter-21 | 29 | 29 | 29 | 29 | 29 | 29 |
| chapter-22 | 75 | 75 | 75 | 75 | 75 | 75 |
| chapter-23 | 3 | 3 | 3 | 3 | 3 | 3 |
| chapter-24 | 1 | 1 | 1 | 1 | 1 | 1 |
| chapter-25 | 1 | 1 | 1 | 1 | 1 | 1 |
| chapter-26 | 2 | 2 | 2 | 2 | 2 | 2 |
| generic | 184 | 184 | 184 | 184 | 184 | 184 |
| sanity.sv | 1 | 1 | 1 | 1 | 1 | 1 |
| testbenches | 11 | 1 | 0 | 0 | 9 | 9 |
| uvm | 1 | 1 | 1 | 1 | 1 | 1 |
| TOTAL | 1028 | 962 | 984 | 984 | 1014 | 1012 |

* Interpreter 1014 -> 1012: `16.2--assert0-uvm.sv` and `16.2--assert-final-uvm.sv` now fail. The interface register `a` is
  never written before the deferred assertion `assert #0 (m_if.a != m_if.b)` runs, so it is X (LRM 6.8) and the
  assertion fails (LRM 16.3: only a true condition passes); the run continues and prints a `%Error` line, which
  the sv-tests log parser counts as failure. With `--verilator-compat` both pass.
* Native 984 -> 984: the native-only UVM failures are those of the 68bbbf1 section (28 UVM tests that the interpreter
  passes); in this run they appear as the 300 s test timeout (and, at four parallel jobs in a 12 GB scope, as an OOM-killed
  `rustc` of the generated crate): the generated crate of a UVM design is large in four-state (`docs/fourstate.md`, cost).
  The set is the same as in the 68bbbf1 run; whether the build would finish without the limit was not measured.
* `testbenches/uvm_*` interp: 9 of 11 as before.
