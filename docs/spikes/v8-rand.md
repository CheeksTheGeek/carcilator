# v8-rand: constrained randomization, dynamic streaming, UVM simulation (lane v8-rand, branch lane/v8-rand from lane/v8-svt)

Goal of the lane: `randomize()` and friends (IEEE 1800-2023 clause 18), streaming of dynamically sized operands
(11.4.14), then get the UVM chain through the verifier and running (`testbenches/uvm_test_run_test`, 16.9
`sequence-past-uvm` / `sequence-stable-uvm`).

## Baseline

`obj.randomize()`, `std::randomize`, `rand_mode()` and `constraint_mode()` were `Unsupported in carcilator`, dynamic
streaming too. Reference Verilator 5.053 cannot be the oracle for the solver: it hands every `randomize()` to
`z3`/`cvc5` over a pipe (`verilated_random.cpp`) and without one prints `Unable to communicate with SAT solver`,
returns 0 and assigns nothing (only `randc`, which is solver-free, moves). Neither exists on this box. The
Verilator regress marks the 172 tests that need a solver `skip` through `test.have_solver` (a `z3 --help` probe);
this lane runs them with a fake `z3` on `PATH` (a shell script printing `usage:`) so the driver does not skip them.
Our oracle is therefore: self-checking tests (every constraint is checked after every call), interpreter ==
native, the LRM and the Verilator suite's own self-checking `t_constraint*`, `t_randomize*`, `t_randc*`,
`t_std_randomize*`, `t_stream*` tests (282 tests on the filter below).

## Design

```
slang constraint tree --carc-elab/randomize.rs--> solver program (text) + CIR glue
CIR: virtual hidden method __Vm_randomize(this, inline_program, inline_args) per randomizing class
        SysFn::RandPack / RandSolve / RandOut / RandMode   (interp: carc-interp/src/sys.rs, native: body.rs)
run time: carcilator-rt/src/{solve,randomize,stream}.rs
```

* **Solver (`solve.rs`)**: a finite-domain constraint solver, embedded in the run-time library and linked into
  every generated model (no external process, no interpreter dependency).
  - Variables hold the mathematical value of a vector (signed ones go negative) in a *domain* (sorted disjoint
    ranges); expressions are typed trees (`width`, `signed`) over the operators of the language
    (arithmetic with wrap-around, shifts, bit and part selects, concatenation, `inside`, `?:`, reductions,
    `$countones/$onehot/$onehot0/$clog2`, implication, equivalence).
  - *Propagation* is HC4 revise: forward intervals of every sub-expression, then the target interval pushed back
    to the operands (sound under wrap-around: a node whose interval can wrap gets its full range and no
    narrowing), with holes for `!=`, `inside`, `dist`, and exact narrowing for `x[hi:lo] == c` (the ranges that
    carry `c` there). A watch list per variable re-revises only the constraints that mention a changed variable.
  - *Search* picks the variable by (`solve ... before` level, randc first, smallest domain), draws a value
    uniformly from its domain (a `dist` picks an item with its weight, then a value in it), propagates, and on a
    conflict removes the value and retries; after 12 failures a large domain is bisected (halves tried in
    proportion to their size), so the search is complete on finite domains and bounded by a step budget. The leaf
    evaluates every hard constraint exactly, so propagation only has to be sound.
  - `soft` (18.5.13): all at once, else greedily from the highest priority (later = higher, derived and inline
    above base) while the system stays satisfiable; `disable soft x [-> guard]`. `randc` (18.4.2): a per-variable
    history of used values (hidden string property), full cycle, a new cycle when the constraints leave no unused
    value. `unique {...}`: pairwise `!=` (also over a dynamic array). `dist` with `:=` and `:/`, zero weights
    exclude the value, all-zero weights leave the variable free, random weights count as 1.
  - Dynamic arrays and queues: a size variable (random only if a constraint mentions `size()`, at most 4096) and
    elements that exist only once the size is known: phase one solves the constraints that name no element and
    fixes the sizes, phase two expands `foreach`, `a[i]`, `a.sum() [with]` ... over the chosen sizes and solves
    the rest; a size that leaves the elements without a solution is drawn again (8 times).
  - Unsatisfiable: `ok = 0`, nothing assigned, and a deletion-based minimal core of the constraint blocks is
    printed as Verilator's `%Warning-UNSATCONSTR` lines.
* **Elaboration (`carc-elab/src/randomize.rs`)**: every random variable of a class (scalars, enums, elements of
  fixed unpacked arrays, dynamic arrays and queues of integral elements) is a solver variable numbered base class
  first, so a handle of a base type and the dynamic derived class agree on the numbers of the base's variables.
  A sub-expression of a constraint with no random variable in it (constants, state variables, `local::x`,
  function calls with ordinary arguments) is evaluated by CIR at the call and handed to the solver as a *state
  argument*; only what mentions a random variable is translated, and `foreach` over fixed arrays is unrolled
  here (over dynamic arrays the solver does it when the size is known). `rand_mode` (per property),
  `constraint_mode` (per constraint name: a derived block of the same name replaces the base's and shares its
  bit) and `randc` histories live in three hidden string properties of the base-most class. Every class that
  randomizes something of its own gets a *virtual* hidden method (so `base_handle.randomize()` uses the dynamic
  class's constraints): `pre_randomize`, read variables and mode bits, solve on the object's RNG (the
  per-object stream of 18.14, `srandom` and `get_randstate` work), write back, randomize `rand` sub-objects,
  `post_randomize`. `randomize(a, b)` (only those are random), `randomize(null)` (a check), `with {...}`
  including `local::`, `this.x`, `std::randomize(v...) [with]`, `obj.rand_mode(0/1)`, `obj.v.rand_mode()`,
  `obj.c.constraint_mode(...)`, `null.randomize()` (returns 0). Switches: `CARC_NO_RANDOMIZE=1` (the former
  "Unsupported" error) and `CARC_NO_DYN_STREAM=1`.
* **Streaming (`carcilator-rt/src/stream.rs`)**: a stream with a dynamically sized operand, with an operand that is
  not an integral scalar, assigned to a queue/dynamic array/fixed unpacked array/string, or on the left of an
  assignment (unpack) is a run-time bit string (`SysFn::StreamPack/Reorder/Take/Arr/Str`): flatten
  operands, reverse `n`-bit blocks counted from the right for `{<< n {...}}`, then take the leftmost bits (padded
  with zeros) for a fixed target, the rest as `ceil(bits/w)` elements for a queue/dynamic array.
  Fixed-size integral streams keep the earlier static lowering.
* **UVM**: see "UVM" below.

## UVM

The 26 verifier errors of v8-svt were four shapes, three of them one bug each:

1. `call passes 2 arguments (plus this), callee takes 1` (`uvm_resource_pool::get_highest_precedence` is `static`
   and is called as `rp.get_highest_precedence(tq)`): a static method called through a handle passed the handle as
   an argument. The receiver operand is dropped.
2. `virtual call: receiver is not a class handle with that vtable slot` (`uvm_barrier`, `uvm_transaction`):
   `m_event.trigger()` with `trigger(T data = get_default_data())`. A default argument is written in the callee's
   class scope, but was lowered with the caller's `this`. It is now lowered with the receiver as `this`
   (`Lower::this_override`); which arguments are defaults is read off the call's source text (positional count,
   named `.name(...)` arguments), because slang fills them in without saying so.
3. `writes tX into a place of type tY` (`uvm_tlm_generic_payload::do_compare`): `cond ? m_extensions[e] : null`
   left the `null` arm typed `null` in a class-typed temporary.
4. (`constant width does not match its type` of the recipe did not show up any more.)

Then the run: `wait (q.size() != 0)` on a *static* class property in a static task never woke (UVM's
`uvm_objection::m_execute_scheduled_forks`, so no objection ever dropped), `all[k].push_back(x)` on a missing
associative-array entry of queue type raised "push on a non-queue" in the interpreter, `queue !== queue` and
`queue == queue` were unsupported, and a class constraint the solver cannot take (`foreach` over a queue of
objects in `uvm_mem_mam`) is dropped with a run-time warning instead of failing the build.

## Results

Verilator regress (fake `z3` on PATH so the 172 solver tests run), filter
`^t_(constraint|randomize|randc|std_randomize|rand_|randstate|stream|cast_stream|assoc_array_constraints)` (282 tests):
semantic_sim pass 13 -> 131 of 219 interpreter, 131 native-only, 132 hybrid (`CARCILATOR_CODEGEN=native`); no
pass->fail except `t_randomize_bbox` (it expects the lint to fail, see divergences). The scheduling filter plus the class
filter (1012 tests, interpreter): 644 pass, one pass->fail (`t_randomize_bbox`), 134 gained. Native-only over
`t_(class_|order_|latch|queue|assoc|wait_)` (343): no pass->fail.

sv-tests: see `docs/svtests.md` (interpreter 1014 of 1028, was 983).

Not done: unpacked struct members, associative arrays and class-handle arrays as `rand`; function calls over random
variables; global constraints (joint solving across `rand` sub-objects); `with` slices in streams; `rand` real; the
verbatim LRM order of `pre_randomize` of sub-objects; bit-level reasoning beyond selects (`$countones` of 33 bits,
shifts by a random amount over wide values rely on retries and can report an unsatisfiable system); sv-tests
native-only UVM runs exceed the runner's 300 s build limit.

OpenTitan hello (CARC_GEN_ONLY census identical, full run): control (base commit efda6ef) and this lane both 188780 static units,
94 of 228274 dynamic, 82 forced dynamic, threads 143, activations 435403, static evals 307759, 38.15 G instructions,
task-clock 4.39 s / 4.40 s, stdout identical to Verilator's `vl.out`. EL2 dhry, E902 cmark, C906 memcpy and E906 cmark native
outputs are identical to Verilator's (report lines ignored); instructions 4.48 G vs 4.30 G (Verilator), 13.1 vs 16.3, 11.3 vs 14.3, 37.8 vs 42.5.
