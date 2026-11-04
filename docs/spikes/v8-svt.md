# v8-svt: sv-tests simulation gap (lane v8-svt, branch lane/v8-svt from integ/v35)

Goal of the lane: beat Verilator on the sv-tests simulation tests (chapter 18 constrained random, the simulation
gap, chapter 16, the testbenches). Measured with `tools/svtests/` (see `docs/svtests.md`).

## Census on integ/v35 (before; native-only and interpreter agree on all 1028 verdicts)

970/1028 in `docs/svtests.md` was stale: v35 already passes **982** (Verilator 962) in both modes. Chapter 18 is
134/134 (the 12 `randsequence` tests were fixed by sv-lang rev ef2df4364, `BR-randseq-1`), so the brief's
"solver coverage" list is not demanded by any test: 109 of the 134 chapter-18 tests are elaboration-only
(`--lint-only`) and the 25 simulation ones are randcase/randsequence/the `*_mode` and constraint tests that
elaborate without calling `randomize`. `obj.randomize()` and `rand_mode()` are still
`Unsupported in carcilator: system call randomize` (no solver exists; nothing in sv-tests runs one).

The 46 failures, by cause (Verilator column: does Verilator pass it):

| tests | Verilator | cause |
|---|---|---|
| 37 | 3 pass (16.9 sequence-past-uvm, sequence-stable-uvm, testbenches/uvm_test_run_test), 34 fail | UVM simulation: the model must elaborate all of `uvm_pkg` and then run `run_test()`. See "UVM chain" below. |
| 2 | fail | 6.5 variable_mixed_assignments / variable_multiple_assignments are should-fail simulation tests: LRM 6.5 makes a second continuous assignment to a variable (or a continuous plus a procedural one) an error; slang's `MultipleContAssigns`/`MixedVarAssigns` are dropped on purpose (`slang_quirks.rs`, Verilator parity: `t_cover_toggle` `strl.a`), so we run the design and exit 0. |
| 1 | pass | 7 associative `'{default: "hello"}`: the default value of an associative array is a property of the container (`Value::Map`, `dynv`, the native assoc layout have none). |
| 1 | fail | 11.4.14.4 dynamic_array_stream: streaming of dynamically sized operands (see below). |
| 2 | fail | tagged unions (`tagged Valid(42)`, `.Valid`, `%p` of a tagged union): `TaggedUnion expression` unsupported. |
| 1 | fail | 20.14 coverage routines (`$coverage_control` ...): fixed here. |
| 1 | fail | 7 unpacked_multidim_array: the printed assert has a signed `-1515870811` on one side and `2779096485` on the other; the stock `parseLog` evaluates it as Python, so the verdict cannot be green (same in Verilator). |
| 1 | pass | 16.10 sequence-local-var-fail: should-fail simulation test that fails at run time as intended; `parseLog` marks the printed failing assert (runner semantics, `docs/svtests.md`). |

## What this lane fixed (red test first, native-only == interpreter == Verilator where Verilator supports it)

Tests are `crates/carcilator/tests/sem/*.sv` run by `sem_regress.rs` (interpreter; `CARC_TEST_NATIVE=1` adds the
native generator, no hybrid fallback allowed). Every one below was run against the interpreter, the native
generator and the reference Verilator by hand while writing it.

| commit | what | test | A/B switch |
|---|---|---|---|
| class bodies | a class specialization named only in a method body, a property initialiser or an `extern` method's body (`uvm_object_registry#(T)::get()`, `uvm_callback_iter#(T,CB) it = new(...)`) is declared | `class_spec_in_body.sv` | `CARC_NO_CLASS_BODY_CALLS=1` |
| wait | `wait (m_queue.size() != 0)` / `wait (flag)` inside a class task lowered the condition in a body that has no `this` ("class member outside a method"); it is now evaluated inline and re-armed on a change of `this`'s properties and of a container method's receiver | `class_wait_prop.sv` | |
| strings | `foreach (s[i])` over a string; `s[i] = c` (putc semantics, LRM 6.16) | `string_foreach_putc.sv` | |
| class RNG | per-object `srandom`, `get_randstate`, `set_randstate` (hidden `__Vm_rng` string property of the base-most class; `SysFn::RngEnsure/RngSeed/RngSet`, rt `Context::rng_*`) | `class_randstate.sv` (output equals Verilator, including the `set_randstate` warning) | `CARC_NO_CLASS_RNG=1` |
| process RNG | `process::srandom/get_randstate/set_randstate` replay `$urandom` (all processes share the thread RNG: divergence) | `process_randstate.sv` | |
| arrays | `sort`/`rsort with (key)` (stable, any element type, signed keys by value: Verilator orders signed bytes unsigned, divergence); `unique`/`unique_index with (key)` | `sort_with.sv`, `unique_with.sv` | |
| strings | `s inside {"a", "b"}` | `string_inside.sv` | |
| coverage | `$coverage_control/_get/_get_max/_merge/_save`, `$get_coverage`, `$set_coverage_db_name`, `$load_coverage_db` | `coverage_routines.sv` | |
| extern ctor | `extern function new(...)` made the out-of-block body an ordinary method, so `super.new(x)` in a derived class failed the CIR verifier ("call passes 1 arguments (plus this), callee takes 1"): every `uvm_*` class | `class_extern_ctor.sv` | `CARC_NO_EXTERN_CTOR=1` |

Divergences are in `docs/divergences.md` ("Random stability, array ordering and coverage routines").

## UVM chain: how far it goes

`uvm_test_run_test` needs the whole of `uvm_pkg` to elaborate. Errors reported by the elaborator on v35, in the
order they appear (the elaborator stops after 50): `get_randstate/set_randstate/srandom` (29 sites),
`to_string` and `check` on static calls of class specializations, `foreach` over a string, string element
assignment, `wait` in class tasks, `uvm_callback_iter#(...)`, `uvm_resource#(...)`, `uvm_object_registry#(...)`,
`sort with`, `unique with`, `inside` over strings. All of those are fixed above. What remains on this branch,
checked by replacing the offending sites in a copy of the UVM sources (`uvmp/`) and running the result:

1. `streaming of dynamically sized operands` (`{<< 8 {a, b, dyn_array}}`, `{<< bit {arr}} = x`, 18 sites in
   `uvm_tlm2_generic_payload`, the `uvm_pack_intN`/`uvm_unpack_intN` macros, `uvm_reg_map`) and the conversion
   `void -> bit[$]` that comes with it (LRM 11.4.14.1-11.4.14.4: the stream is a run-time length bit queue;
   needs a pack loop per operand kind, the block reordering counted from the right end, a greedy dynamic
   unpack). Not done.
2. `obj.randomize()` (6 sites) and `rand_mode()` (2 sites): no solver exists.
3. `binary operator on non-integral operands` in `uvm_reg_mem_hdl_paths_seq` (the `uvm_field_queue_string` macro).

With these stubbed in the copy the elaborator accepts `uvm_pkg`, and the next failure is the CIR verifier on
`extern function new` (fixed above: `class_extern_ctor.sv`). See "Not done" for what was measured after it.

## Not done

* The constrained-random solver (`randomize`, `rand_mode`, `constraint_mode`, `dist`, implication, `foreach`
  constraints, `soft`, `solve before`, `randc`, inline `with`, pre/post_randomize). No sv-tests verdict depends
  on it; it is a new subsystem (sv-lang exposes the constraint tree: `constraint_block_constraints`).
* Streaming of dynamically sized operands (above), tagged unions, associative-array default values, LRM 6.5
  mixed/multiple continuous assignments.
