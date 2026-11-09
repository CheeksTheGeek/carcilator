# v8-frand3: remaining clause-18 elaborator gaps

Baseline: lane v8-solver (exact SAT solver). Measured with the 174 solver-gated Verilator tests (fake `z3`
on PATH) and the clause-18 probes of lane v8-lrmB (`tests/lrm/ch18`, 108 probes).

## Done

| item | change | evidence |
|---|---|---|
| 7 `$urandom(seed)` (18.13.1) | both engines ignored the seed argument (`SysFn::Urandom` with a value argument fell into the plain draw); interpreter and both native emitters now call `urandom_seeded_ii` | `tests/lrm/rand/urandom_seed_18_13_1`, probe `urandom_seed` |
| 8 randsequence return values (18.17.7) | a production with a return type writes its `return` value to a local; the caller keeps it in the rule variable slang declares (`v`, or `v[1]..v[n]` when the rule names the production n times) | `tests/lrm/rand/randseq_return_18_17_7` |
| 6 null rand handle (18.5.13) | see decision below | `tests/lrm/rand/guard_null_18_5_13`, probe `guards` |
| 5 `randomize(x)` of a non-rand member (18.11) | members named in any `randomize(...)` argument list become *optional* solver variables (mode bit fixed to 0, so they stay put unless the argument list names them, which activates them regardless of `rand_mode`) | `tests/lrm/rand/inline_var_18_11`, probes `inline_var_nonrand`, `inline_var_with`, t_randomize_within_func |
| 4 static rand / static modes (18.5.11, 18.8, 18.9) | `static rand` scalars and fixed arrays are solver variables read from and written to the class static; every base-most class gets two hidden statics `__Vm_srm` / `__Vm_scm` holding the shared `rand_mode` / `constraint_mode` bits; `obj.rand_mode(v)` also sets the static bits | `tests/lrm/rand/static_18_8`, t_constraint_mode_static, t_randomize_rand_mode_static |
| with on a member-select receiver | `a.b.randomize() with { a.b.x < 3 }`: `a.b` is the receiver, not a state expression | t_randomize_member_select |

### Decision: a null handle in a constraint (item 6)

IEEE 1800-2023 18.5.13 (constraint guards): "If the result is ERROR, then an unconditional error is generated and
the constraint fails." Predicates built from constants, state variables and handle comparisons are evaluated
before solving; a guard that is FALSE eliminates the constraint and "can generate no error"; subexpressions of a
guard "are also guarded from generating errors" (the Figure 18-3 truth table: `0 && E = 0`, `1 || E = 1`).

* Guarded (`n != null -> n.v > 5`, `if (n != null && n.next != null) ...`): the constraint is eliminated for a
  null `n` and `randomize()` succeeds. This failed because the elaborator evaluated both operands of `&&`/`||`/`?:`
  eagerly whenever neither called a subroutine: `n != null && n.next != null` dereferenced a null handle in
  plain procedural code too (a general bug, LRM 11.4.7). Operands with a class-handle member access now take the
  short-circuit path (`has_call_or_deref`).
* Unguarded (`constraint c { n.v > 5; }` with `n == null`): the constraint is an ERROR, so `randomize()` returns 0
  (with the UNSATCONSTR warning) and the variables keep their values. This already held; checked in both engines.

### Audit: random stability (item 7, 18.13-18.14)

Repeatability holds: the same seed gives the same sequence for `$urandom(seed)`, `process::srandom`,
`obj.srandom`, `get/set_randstate`. **Stability does not**: the simulator has one thread RNG shared by all
processes (inherited from the Verilator model of `vl_thread_rng`), so an extra `$urandom` call in another
`initial` block changes the values the first block draws (measured: `R 1604469840 ...` becomes `R 2003761928 ...`
in both engines). 18.14.1 wants each thread to own an RNG seeded from its parent at creation. Fixing that needs a
per-process RNG swapped in on every process resume in both schedulers (`carc-interp/src/sched.rs`,
`carcilator-rt/src/timing.rs` + the generated process shells); not done. Object RNGs are per object
(`__Vm_rng`) and seeded from the creating thread at first use rather than at construction, which only moves which
thread-RNG draw a stream gets.

## Not done (with the design)

* **1 Operands wider than 120 bits.** Still a build error. Design: keep `Val = i128` for the fast path and the
  elaborator for widths up to 120; add a limb value (`Vec<u64>`) for constants, state arguments, variable current
  values and `Outcome` only in the exact path (`blast.rs` is width-generic), route any program with a node or
  variable wider than `MAXW` straight to it (the fast path's domains cannot represent such values), add
  `K::WConst` to the program text, and widen the `RandPack` encoding of state arguments. A 128-bit-only shortcut
  (bit patterns in `i128`, SAT only) would cover `rand bit [127:0]` and t_constraint_redops but not the general case.
* **2 Associative arrays.** Design: reuse the dynamic-array machinery (an `ARG_ARRAY` of values in key order, size
  variable pinned to the current element count: 18.4 says no element is added), plus a keys array so that
  `foreach (a[i])` binds `i` to the key and a constant key (`a["Alice"]`) resolves to a position by a CIR scan of the
  keys; write-back is a CIR loop over `first/next` assigning `a[k]`. String keys need the position/key mapping in CIR.
* **3 foreach/size over dynamic arrays of structs and class handles, arrays of rand handles.** Design:
  structure-of-arrays: one solver array ("column") per scalar leaf (`items[i].val` is `Elem(col_val, i)`), all columns
  sharing one size variable (the solver already derives every array size from its size variable). Needs a CIR gather
  loop to build each column's current values, a resize plus scatter loop to write back, and, for handles, the element
  class's own constraint blocks instantiated per element (a `foreach`-shaped `Con::Foreach` with element-relative name
  resolution). Not started.
