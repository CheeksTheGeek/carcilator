# v8-frand4: the last clause-18 gaps and random stability

Base: lane v8-frand3 (`docs/spikes/v8-frand3.md`). Measured with the 174 solver-gated Verilator tests (fake `z3` on
PATH) and the clause-18 probes of lane v8-lrmB (108 probes in four files).

## Done

| item | change | tests |
|---|---|---|
| 4 random stability (18.14) | every process owns an RNG (`Context::proc_rngs`, selected by `cur_rng`): a static process is seeded from a key (`Design::proc_rng_keys`: source location and ordinal among processes with that location, instance order) mixed with the default seed; a `fork` branch from its parent's RNG when it is created (18.14.2); an object's RNG from the creating process's at `new` (18.14.3, elaborated as `RngEnsure` without an operand in the base-most constructor). Both schedulers set `cur_rng` at every resume (`Kernel::run_thread`/`run_sync`, `Interp::run_thread`/`run_finals`). A native static unit that draws and whose Definition has one instance runs under an `RngScope` guard (`c.rng_scope_unit(idx, key)`); other drawing units stay on the event kernel. `--legacy-random-stream` (both engines) keeps Verilator's single global stream and first-use object seeding. | `tests/lrm/rand/stability_18_14`, `crates/carcilator/tests/random_stability.rs` (interp equals native, an extra draw moves nothing, legacy stream shares) |
| 1 operands wider than 120 bits | `K::WConst` (limbs, text tag `m`), `VarInfo.curw`, `Input.wide_args`, `Outcome.wvals`; a program with any node or variable wider than `MAXW` (`tree_wide`) skips the interval search and goes straight to `blast::solve_exact_w`, which blasts wide variables that constraints mention and returns their limbs; wide state arguments become `WConst` in `resolve` (thread-local `CUR_WIDE`); `rtr` no longer refuses wide operands and sends a wide constant through a run-time argument. | `tests/lrm/rand/wide_18_4`, solver unit test `variables_and_constants_wider_than_120_bits`, probe `wide`, t_constraint_redops |
| 2 associative arrays (one dimension) | an associative array of integral elements is a solver array in key order (`RArr.assoc`): packed with a CIR `first`/`next` loop into a queue (`assoc_gather`), written back by the mirror loop (`assoc_scatter`), `foreach (a[i])` and `a[i]` use the position, a key that holds no random variable is found by a CIR scan (`assoc_position`, strings compare with `StrOp::Eq`), the size variable is pinned (no element is added or removed). | `tests/lrm/rand/assoc_18_4`, t_constraint_assoc_arr_others, t_constraint_solve_before_assoc |

## Not done

* **2, multi-dimensional associative arrays** (`m[string][int]`, `m[string][2]`): t_constraint_assoc_arr_basic and
  t_constraint_assoc_arr_wide need them. The same gather/scatter works level by level if the solver array is the
  flattened (key1, key2) order with one position per pair; the key of the outer level has to be found by a scan per
  access. A key used as a value (`foreach (a[i]) i > 3`) needs a keys array next to the values.
* **3 foreach/size over dynamic arrays of structs and class handles, arrays of rand handles**: not started. The
  structure-of-arrays design of the v8-frand3 spike still applies; the blocker is `rand_ref`, which resolves a
  property path to one variable and has no notion of an element in the path, so `items[i].val` has no `RProp` to
  resolve to.

## Notes for the integrator

* `crates/carc-elab/tests/randinit.rs` (Verilator's `x_rand_stability` goldens) now runs with the legacy stream.
* RTLMeter's Caliptra configs build with `--legacy-random-stream` (`tools/bench/rtlmeter_carc.py`, `LEGACY_RANDOM`).
  Lane v8-lrmdef adds `--verilator-compat`; fold `--legacy-random-stream` under it.
* A drawing unit of a Definition with several instances is still run by the event kernel (`CARC_NATIVE_LOG`:
  "random draw in a static unit (per-process RNG)"); a flat static unit does not know which instance runs it.
