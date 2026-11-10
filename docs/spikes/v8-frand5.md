# v8-frand5: random stability per LRM seeding order, arrays of structs and handles, multi-dimensional associative arrays

Base: lane v8-frand4 (`docs/spikes/v8-frand4.md`, 7586ece4). Measured with the 175 Verilator tests that gate on a solver
(`z3 --help` probe faked), the clause-18 probes of lane v8-lrmB (4 files, 146 rules, both engines) and the probes in
`tests/lrm/rand/` (`run.sh`: interpreter and native). A static process keeps its key when the native optimiser removes a
dead process before it: the keys are fixed after elaboration (`Design::compute_static_rng`) and `remap_static_rng` carries
them through `carc-opt`'s process removal and `flatten`.

## Done

| item | change | tests |
|---|---|---|
| 1 seeding order (18.14.1) | `Design::static_rng_keys`: every instance owns an initialization RNG; the n-th static process (in declaration order) and every class object made by a variable initializer take the n-th key of it: a hash of the instance path and the ordinal, mixed with the default seed at first use. The key no longer depends on source positions, only on their order, so blank lines, comments and processes, objects or instances appended at the end move no earlier draw. Processes that are not procedural blocks (continuous assignments, sampling and clocking processes) count in an ordinal space of their own. `flatten` carries the keys (`Design::static_rng`) so the flattened design numbers per instance, and the `initial` slot swap of `vl_initial_slots` keeps a block's key with the block. A variable initializer that creates an object runs in an RNG scope keyed by its ordinal (`Context::rng_init_scope`, interpreter `init_vars`, both native init emitters). `--legacy-random-stream` is unchanged. | `tests/lrm/rand/seed_order_18_14_1` (+ `.alt.sv`: `run.sh` checks that every draw of the base source is printed unchanged by the edited one), `crates/carcilator/tests/random_stability.rs` (3 new) |
| 2 arrays of structs and handles | `add_elem_array`: an array (fixed, dynamic, queue) of unpacked structs or class handles is a group of solver arrays, one *column* per random leaf, all with the array's size variable (the structure-of-arrays design of v8-frand3). `a[i].f` is `Elem(column, i)` (`elem_node`), `foreach (a[i])` iterates the first column, `a.size()` is the shared size variable. A CIR loop gathers each column (`col_gather`, 0 for a null handle) and stores the solution back (`group_scatter`) after resizing as 18.4 says: a dynamic array is copied (`new[n](old)`), a queue loses or gains elements at the back, a new handle is null. For handles the constraint blocks of the element class are translated once and wrapped in a `foreach` over the columns (members of the element become the column at the loop position); `pre_randomize`/`post_randomize` of each non-null element run. | `tests/lrm/rand/elem_arrays_18_4`; t_constraint_cls_arr_member, t_constraint_dynarray_struct, t_constraint_global_cls_arr, t_constraint_size_with_cls_arr, t_constraint_dist_randmode_dynamic_array, t_rand_undefined_var |
| 2 `rand_mode` on elements and members (18.8) | an element of a fixed array and a member of an unpacked struct have a mode bit of their own (`1 + 2 * variable number`); `a[i].rand_mode(v)` (constant or run-time index), `s.m.rand_mode(v)`, the read form, and the whole-variable call, which sets every element's bit. | `tests/lrm/rand/rand_mode_elem_18_8`, ch18 `rand_mode_array_elem` |
| 3 multi-dimensional associative arrays | an associative array whose elements are associative, fixed-size, dynamic or queue arrays of integral values is one solver array of its leaves, outer key first (`assoc2_gather`/`scatter`); `a[k1][k2]` with keys that hold no random variable is found by a CIR scan (`assoc2_position`). | `tests/lrm/rand/assoc2_18_4`; t_constraint_assoc_arr_basic, t_constraint_assoc_arr_wide |
| 3 key as a value | `foreach (a[i]) a[i] == i * 2; i > 3`: the keys of the array become a constant (inactive) solver array (`key_array`), `i` is `Elem(keys, position)`. Integral keys, in the class's own constraints. | `tests/lrm/rand/assoc_key_18_4` |
| 4 `rand real` (18.4) | 18.4 allows "singular variables of any integral or real type", so it is implemented: a random real is a 64-bit fixed-point number (value * 2^24, range about +-5e11, resolution 6e-8) because the solver reasons about integers; comparisons, `inside`, sums, differences and conversions of integral values translate (`rtr_real`), state reals are converted when the call starts. | `tests/lrm/rand/rand_real_18_4`, ch18 `rand_real` |

## Measured

| | before (frand4 + item 1 = 7586ece4 build) | after |
|---|---|---|
| solver-gated Verilator tests, interp pass | 121 | 129 |
| solver-gated Verilator tests, native pass | 121 | 129 |
| pass -> fail | | 0 interp, 0 native |
| ch18 probes (146 rules), interp pass | 143 | 145 |
| ch18 probes, native pass | 143 | 145 |

Random stability must not cost run time (`instructions:u`, `perf stat`, RTLMeter flow, native, stdout identical to
Verilator's in both): VeeR-EL2 dhry (17500 iterations) 388 977 511 355 (this lane) vs 388 977 508 801 (v8-frand4 build),
OpenTitan hello 15 709 223 475 vs 15 709 224 685 (differences 0.0000007 % and 0.000008 %). The generated native source
of both designs is identical except the RNG key constants (EL2: 9 constants, OpenTitan: 64), and the schedule census is
identical (EL2 16956 static units / 3 of 17772 dynamic; OpenTitan 176082 static / 16 of 208645 dynamic).
Scheduling filter (401 tests; baseline `docs/regress-status-v2.tsv` / `-native.tsv`): interpreter 268 pass, native 284 pass,
0 pass -> fail in either. `cargo test --release --no-fail-fast` for carc-ir, carc-elab, carc-interp, carc-schedule,
carcilator-rt, carc-codegen-native, carcilator: 948 passed, 0 failed. fmt and clippy `-D warnings` clean.
`tests/lrm/rand/run.sh` (25 probes, interpreter and native): all ok.

Newly passing Verilator tests (both engines): t_constraint_cls_arr_member, t_constraint_dist_randmode_dynamic_array,
t_constraint_dynarray_struct, t_constraint_global_cls_arr, t_constraint_size_with_cls_arr, t_rand_undefined_var,
t_constraint_assoc_arr_basic, t_constraint_assoc_arr_wide. ch18: `rand_mode_array_elem` (was a build error) and
`rand_real` uniformity now pass; the one failing rule left, `18.5.6.implication-antecedent-false-free`, expects `s -> x == 9`
to give `s == 1` in over a quarter of the draws, but a joint-uniform solver (18.5.10) gives 1/17 (the probe's expectation, not
the solver, is wrong).

## Not done

* t_constraint_foreach_classref (was unsupported, now fails): `od_arr[i].randomize() with { od_arr[i].items[0].val > 10; }`
  names the receiver through the caller's scope. By 18.7 that name resolves in the scope containing the call, so it is a state
  variable and the constraint is unsatisfiable; Verilator treats it as a random member. Following the LRM.
* foreach over arrays nested inside struct elements (`cfg[i].subcfg[j].d`, t_constraint_foreach class F), dynamic arrays of
  dynamic arrays, `solve cfg[i].a before cfg[i+1].a` (element variables in `solve before`), `foreach (m[i][j])` written as two
  brackets (not LRM syntax), arrays or handles that are members of an element class, element classes with randomizing derived
  classes, per-element `rand_mode`/`constraint_mode` of the objects in an array of handles, a state member named in the
  element class's constraints (reported at build time), keys used as values inside an inline `with`, string keys as values.
* A rand real inside a struct or an array of structs/handles, `shortreal`, products and quotients of random reals.
* `docs/lrm/ch18.tsv` lives on lane v8-lrmB (not an ancestor of this branch): the rows this lane changes were in
  `ch18-frand5.tsv`, merged into `ch18.tsv` at integration v67 (one row per rule).

## Notes for the integrator

* A drawing unit of a Definition with several instances is still run by the event kernel (v8-frand4 note).
* The default seed is implementation-defined (18.14.1); each instance's initialization RNG is keyed by its path so that two
  instances of a module draw different numbers (`docs/divergences.md`).
