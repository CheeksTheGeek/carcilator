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
| wait | `wait (m_queue.size() != 0) / `wait (flag)` inside a class task lowered the condition in a body that has no `this` ("class member outside a method"); it is now evaluated inline and re-armed on a change of `this`'s properties and of a container method's receiver | `class_wait_prop.sv` | `CARC_NO_WAIT_THIS=1` |
| strings | `foreach (s[i])` over a string; `s[i] = c` (putc semantics, LRM 6.16) | `string_foreach_putc.sv` | |
| class RNG | per-object `srandom`, `get_randstate`, `set_randstate` (hidden `__Vm_rng` string property of the base-most class; `SysFn::RngEnsure/RngSeed/RngSet`, rt `Context::rng_*`) | `class_randstate.sv` (output equals Verilator, including the `set_randstate` warning) | `CARC_NO_CLASS_RNG=1` |
| process RNG | `process::srandom/get_randstate/set_randstate` replay `$urandom` (all processes share the thread RNG: divergence) | `process_randstate.sv` | |
| arrays | `sort`/`rsort with (key)` (stable, any element type, signed keys by value: Verilator orders signed bytes unsigned, divergence); `unique`/`unique_index with (key)` | `sort_with.sv`, `unique_with.sv` | |
| strings | `s inside {"a", "b"}` | `string_inside.sv` | |
| coverage | `$coverage_control/_get/_get_max/_merge/_save`, `$get_coverage`, `$set_coverage_db_name`, `$load_coverage_db` | `coverage_routines.sv` | |
| extern ctor | `extern function new(...)` made the out-of-block body an ordinary method, so `super.new(x)` in a derived class failed the CIR verifier ("call passes 1 arguments (plus this), callee takes 1"): every `uvm_*` class. A second commit: an implicit `super.new()` pads the defaults of an extern base constructor | `class_extern_ctor.sv` (B with the extern constructor, D calling `super.new(name, 9)`, F calling `super.new("f")` with a defaulted second formal, E with no constructor) | `CARC_NO_EXTERN_CTOR=1` (both) |

Divergences are in `docs/divergences.md` ("Random stability, array ordering and coverage routines").

## UVM chain: where it stands

`uvm_test_run_test` needs the whole of `uvm_pkg` to elaborate and verify. The elaborator reported (stopping after
50 errors, so in layers): `get_randstate/set_randstate/srandom` (29 sites: `process` methods, see above), `to_string`
and `check` on static calls of class specializations, `foreach` over a string, string element assignment,
`wait` in class tasks, `uvm_callback_iter#(...)`, `uvm_resource#(...)`, `uvm_object_registry#(...)`, `sort with`,
`unique with`, `inside` over strings. All of those are fixed above.

What is left on this branch (`-error-limit 2000` shows it all) is of two kinds.

**Unsupported constructs (the elaborator says so):**
1. `streaming of dynamically sized operands` (`{<< 8 {a, b, dyn_array}}`, `{<< bit {arr}} = x`; 18 sites in
   `uvm_tlm2_generic_payload`, the `uvm_pack_intN`/`uvm_unpack_intN` macros, `uvm_reg_map`) and the
   `conversion from 'void' to 'bit[$]'` that comes with it. LRM 11.4.14.1-11.4.14.4: the stream is a run-time
   length bit queue; a pack loop per operand kind, the block reordering counted from the right end, a greedy
   dynamic unpack, `with` ranges.
2. `obj.randomize()` (6 sites: `uvm_sequencer_base`, `uvm_sequencer_param_base`, `uvm_mem_mam`, three register
   sequences) and `rand_mode()` (2 sites in `uvm_reg_field`): no solver exists.
3. `binary operator on non-integral operands` in `uvm_reg_mem_hdl_paths_seq` (`uvm_field_queue_string` macro).

**Elaborator bugs (malformed CIR; the verifier rejects the model).** Seen after stubbing (1) to (3) in a copy of
the UVM sources, with all fixes of this lane, 26 errors in four shapes:
* `virtual call: receiver is not a class handle with that vtable slot` (`uvm_transaction` x3, `uvm_barrier` x2);
* `call passes 2 arguments (plus this), callee takes 1` (`uvm_resource` body13 in 13 specializations,
  `uvm_component` x2);
* `writes tX into a place of type tY` (`uvm_reg_map` body60 x4, `uvm_tlm_generic_payload` body8; probably the
  stubbed `VAR = 0` sites, check before chasing);
* `constant width does not match its type` (`uvm_pkg` body27).

Two such verifier errors were found and fixed on the way (both are in every `uvm_*` class): an `extern function
new(...)` was lowered as an ordinary method (so `super.new(x)` of a derived class called a 0-parameter
default constructor), and an implicit `super.new()` of a class without a constructor lists no arguments when the
base constructor is `extern` (slang binds the call before the out-of-block definition gives the formals).

### Recipe for the next lane (reproducible)

```
cp -r <sv-tests>/third_party/tests/uvm/src uvmp/src      # then, in the copy:
#  macros/uvm_packer_defines.svh: delete `{ << bit { __array}} = VAR;`, `VAR = { << bit { __array }};` -> `VAR = 0;`,
#                                  `VAR = TYPE'({ << bit { __array }});` -> `VAR = TYPE'(0);`
#  reg/uvm_reg_map.svh:2160,2169: delete the two `{<< 8 {bit_q_t'({<< {..}}) }}` assignments
#  seq/uvm_sequencer_param_base.svh:313, seq/uvm_sequencer_base.svh:1474, reg/uvm_mem_mam.svh:717: `randomize()` -> 0
#  reg/uvm_reg_field.svh:699,706: delete the two `rand_mode` uses; reg/sequences/*: delete `void'(rand_reg_val.randomize());`
#  reg/sequences/uvm_reg_mem_hdl_paths_seq.svh: delete the `uvm_field_queue_string(abstractions, UVM_DEFAULT)` line
carcilator --interp --timing --binary -Wno-fatal -Wno-context -Iuvmp/src -I<sv-tests>/tests/testbenches \
  -DUVM_NO_DPI -error-limit 2000 --Mdir out <sv-tests>/tests/testbenches/uvm_test_run_test.sv
```

Test shapes for the verifier errors are easiest found by bisecting the failing method (`uvm_resource` body13 is
the 14th method of the class: `write`/`get_highest_precedence`, which call `q.get(i)` and `record_write_access`).

## Not done

* The constrained-random solver (`randomize`, `rand_mode`, `constraint_mode`, `dist`, implication, `foreach`
  constraints, `soft`, `solve before`, `randc`, inline `with`, pre/post_randomize). No sv-tests verdict depends
  on it; it is a new subsystem (sv-lang exposes the constraint tree: `constraint_block_constraints`).
* Streaming of dynamically sized operands, tagged unions, associative-array default values, LRM 6.5
  mixed/multiple continuous assignments (see the census table), the UVM verifier errors above.
