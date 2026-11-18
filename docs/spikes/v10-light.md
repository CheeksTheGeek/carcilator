# v10-light: the comb side of the ceiling build -- de-mix hot clusters, fold cold operands: 29.8 G -> 26.1 G cycles (target 24 G NOT reached)

Lane v10-light (2026-11-17/18), branch `lane/v10-light` from 041179de. Vortex mini, saxpy `+iterations=1`, same harness flow and hot-unit file as v10-ceil
(`CARC_CEIL=hot.units CARC_NO_SSHARE=1`, trained on `hello`; every build's `self-profile:` line shows `training 0.2-0.5s`, i.e. the training run is clean).
Measured on CPU 5 (21 idle), `perf stat`, min of 3 interleaved. The ceiling build re-made from this tree (c0) is 29.74-30.2 G / 70.345 G instructions, identical to
v10-ceil's (29.83 G): the baseline reproduces. References on this machine: Verilator 26.5 G, our two-state 18.25 G (re-measured 18.27-18.44), base LRM 38.72 G.

## 1. What was built (generation-time text passes in `ceil.rs`, both knobs off by default; unit tests in `ceil::tests`)

* `CARC_CEIL_DEMIX=1` (lever 1). Hot variables = the variables a hot unit body stores (`qx<N>` / NBA shadow `nx<N>`; 1864 of them for the 2103-unit hot file; plus
  everything `crun` stores). In a hot cluster's slow sequence:
  * a cold unit none of whose stored variables is hot runs its two-state `uD_U_f` body (2293 calls here, in the wrapper form and flattened out of the
    `if guard { _qn.. } else { _f.. }` groups, 763 groups);
  * the snapshot (`oxI = xld(..)`) and compare (`xne`, also the `{ let xc = xne(..); f |= xc; xf |= xc; }` block form) of the unknown plane of a variable that is
    not hot is dropped (2138 statements). The value-plane change detection is untouched.
  * A cold unit that stores a hot variable keeps its plane body (a `_f` store would leave the stale unknown bit of the hot writer).
* `CARC_CEIL_FOLD=1` (lever (c)). In the bodies of hot units (and the cold units kept in plane form) the unknown plane of a variable that no hot unit stores reads as
  zero: `Qn::raw(s.qv<N>, s.qx<N>)` -> `Qn::raw(s.qv<N>, 0)`, `from_planes(&qv, &qx)` -> `from_planes(&qv, &ZEROS)`, `qsel*_pl(&qv, &qx, qw, ..)` -> `&ZEROS[..ceil(qw/64)]`
  (`qp::ZEROS`, a 1024-limb zero static: LLVM folds the loads, every operator whose operands are all cold folds to its value form and `u = 0`). 12 957 reads folded.
  (A first version passed `&ZEROS` whole to `qsel_pl`: it asserts the plane length equals the variable's, SIGSEGV in training. The length-exact form costs nothing.)
* `CARC_CEIL_REGION=1` + `CARC_XRES_IN=<recording>` (the coordinator's request): hot units = units whose four-state body reads the unknown plane of an X-region variable;
  hot variables = the region plus what those hot units store. For this the generator files of main a55068db (`xres.rs`, plan mapping, recorder) were checked out into this branch
  (no rebase); `xres::region_ids_if` is the only addition. `CARC_CEIL_NOARMS=1` leaves the clocked arms alone (see section 4).

## 2. Numbers (min of 3; instructions are deterministic; stdout of every row is byte-identical to the ceiling build's, `TEST PASSED`, zero `%Error`)

| build | cycles G | instr G | note |
|---|---:|---:|---|
| ceiling (v10-ceil, c0 re-made here) | 29.74 | 70.345 | |
| **lever 2 only** (FOLD) | 27.44 | 62.16 | |
| lever 1 only (DEMIX) | -- | -- | NOT MEASURABLE, see below |
| **DEMIX + FOLD** | **26.14** (26.14-26.62) | **59.07** | -3.6 G cycles, -11.3 G instructions vs the ceiling |
| + exact-length `qsel` folds (line-tables build, used for the profile) | 26.56 | 59.10 | no change: noise / the qsel sites were already cheap |
| Verilator | 26.5 | 76.3 | |
| two-state | 18.25 | 38.71 | |

**Lever 1 alone is not a valid build in this inexact scheme.** `DEMIX` without `FOLD` floods `%Error ... missed mshr replay` (10 GB of stdout; the training run of the
self-profile takes 10 s instead of 0.3 s): the demixed `_f` bodies write only the value plane and the hot readers then read an unknown plane that is not the one the plane
body would have written. With FOLD the readers see the zero the tier-S invariant promises and the output equals the ceiling's. So in the exact design (M3) the
"cold unit runs `_f`" half is only sound together with the invariant check (X-free inputs, G->S test); the ceiling-shape pair is measured as one lever.

## 3. Where the cycles are (perf `cycles:u`, line-tables builds, `perf_symb.py` inline frames; G cycles, 200 003-cycle sampling)

| class | ceiling (lt0) | DEMIX+FOLD (c4) | two-state (v10-ceil) |
|---|---:|---:|---:|
| clocked arms (`crun`, `cra`, `ccm` incl. their units) | 7.62 | 7.33 | 5.6 |
| hot units (plane `_s` bodies) | 5.68 | **4.60** | -- |
| cluster value-plane compare/snapshot (`ne_all`, `ne_range`, `snap`, `diff`) | 5.10 | 4.93 | |
| `dw`/`dc` other (dirty walk, marks) | 4.17 | 3.69 | |
| cold units in hot clusters (`_qn`/`_s`/`_f`/`_qc`) | 2.40 | **1.26** (mostly `_f`) | |
| cluster unknown-plane snapshot/compare | 1.27 | **0.89** | -- |
| `static_eval`, other | 3.62 | 3.80 | |
| total | 30.2 | 26.9 | 18.3 |

* Hot units are 20 % of the cycles and their cost is flat: the top 20 units hold 24 % of it, the top 100 61 %, 1000 units 99.9 %; no 20 units can be fixed to matter.
  The frames inside them are the **wide variables** (`L<K>` of 3-7 limbs): `qsel_limb`, `shl`/`or` over limbs, `to_planes<L<K>>` (both planes stored limb by limb), the closures of
  `from_limbs`. 1-bit and narrow forms are not what costs; the remaining excess over two-state is the L<K> limb loops and the clocked arms.
* The cluster machinery that remains (value compare/snapshot 4.9 G, dirty walk 3.7 G) is NOT plane overhead: the same constructs are in the two-state build. Per output variable the
  slow sequence snapshots once (827 snapshots for 823 distinct variables over the 1011 slow sequences: no redundancy to merge).
* One unit is 3.6 % of all cycles by itself in every build: `u0_3476`, a four-state-ONLY unit (no `_f`/`_s`: an `all_x` array-initialisation loop of 4x51 `qput` stores, called from a
  clocked arm). It is outside the hot file (the census counts dual-body units only), so it runs in plane form in every tier. Units with a four-state-only body are a class the hot
  set and any "cold = two-state" scheme must treat as hot or lower specially: ~1.1 G cycles on Vortex.
* How many operands of hot units are cold (lever (c)): of 9941 `qx` mentions in the 2223 hot bodies, 2727 (27 %) name a variable no hot unit stores; 12 957 reads folded in the
  built source (the bodies inlined into 522 clusters).

## 4. Region-hot build (`CARC_CEIL_REGION`, recording `x.vortex.hello.e8.txt`: 4771 of 11013 variables)

* The hot set grows from 2103 units to **4303 hot unit names** (+ 4689 with the arms), 533 of 1204 clusters hot (522 before), hot variables 5859 (region 4771 + stores of hot units).
* With the 158 region-hot clocked arms treated like the 4 of the ceiling build the run is WRONG (`invalid PC=0`, `invalid writeback register`, 349 errors in the first 100 KB):
  the ceiling pass's arm handling (hot arms take plane form with `nb` shadows and `ccm` commits left alone) is not sound beyond the 4 arms it was made for. That is the v10-arm lane's
  area; the exact design must handle arms writing region variables itself. `CARC_CEIL_NOARMS=1` leaves them cold two-state (inexact, as everything here).
* Region hot, arms cold, DEMIX + FOLD: **26.25 G cycles (26.25-26.49), 58.94 G instructions**, stdout identical, `TEST PASSED` -- no worse than the unit-run hot set (26.14 G) although
  2.1x as many units take the plane form: lever (c) (folding every non-region operand) pays for the extra units. How many unit RUNS the larger set taxes was not counted (no census build
  of the region set); by units, 4303 vs 2092.

## 5. Not done / verdict

* **Target 24 G not reached: 26.1 G (-12 % vs the ceiling), still 1.0x Verilator on cycles (26.5) but 0.77x on instructions (59 vs 76 G).** The remaining excess over two-state (7.9 G) is
  arms (+1.7 G, v10-arm's), wide-variable plane bodies (~4.6 G hot units), cold units `_f` (1.1 G) and the plane-vs-value difference in the compare. Next levers: wide `L<K>` forms
  (a value-only `to_planes`/select when the unknown limbs fold to zero; a four-state-only-unit census), then the arms.
* Executed bytes (LBR `codeden`) and a per-class instruction split were not measured (cycle profile only); per-run instruction counts per unit were not isolated (total instructions only).
* Exactness: all knobs are inexact by design (unknown planes start at zero, an X reaching a cold variable is not noticed, folded reads); no xspec run (no default-on code changed).

Reproduce: `CARC_CEIL_DEMIX=1 CARC_CEIL_FOLD=1` on top of the v10-ceil recipe; region: `CARC_CEIL_REGION=1 CARC_XRES_IN=x.vortex.hello.e8.txt CARC_CEIL_NOARMS=1` and no `CARC_CEIL`. Scratch `/mnt/ssd/carc-lanes/v10-light`.


**Correction (integrator, 2026-11-18):** this build is not faithful four-state (unknown planes start at 0 / FOLD zeroes the planes of genuinely-X region variables; the base's X-assertion lines are missing), so its cycles do not bound the exact model. The exact tier model measures ~38 G on Vortex saxpy (docs/spikes/v10-tiers2.md).
