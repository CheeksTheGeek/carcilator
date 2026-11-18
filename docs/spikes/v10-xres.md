# v10-xres: the X region of a design, recorded from the training run

Base 830b513d. First piece of exact infrastructure for `docs/design/fourstate-tiers.md` sections 2-3: the per-VARIABLE set of state
variables that hold an unknown bit in steady state, measured by scanning state, not by counting unit runs.

## 1. What was built

* **Recorder** `crates/carcilator-rt/src/native/xres.rs`, called from the generated model (`stat.rs`, next to the `CARC_XCENSUS` block).
  * Compiled in ONLY with `--cfg carc_xres`: the generated code is `#[cfg(carc_xres)]` (table, two plane-reader functions, two hooks). The instrumented
    self-profile build adds the cfg (`selfpgo::Step::Generate`); the normal and the profile-use builds contain none of it (checked by a test: the final
    model writes no file even with `CARC_XRES_OUT` set). Cost in the measured binary: zero. At run time the recorder is off unless
    `CARC_XRES_OUT=<file>`; `CARC_XRES_EVERY=<k>` (default 8) samples every k-th static evaluation.
  * Sample = OR of the X-present bitmap `xb` (one bit per two-plane variable; exact for scalars, a lazy superset for arrays) into accumulators:
    a few hundred word operations, no plane read. Plane reads (which bits, which elements) only at power-of-two samples and every 64th/256th.
  * **Between rounds** (`xres_mid`, after each settle round's commit): `xb | nb` (nb = non-blocking shadow bitmap) is OR-ed in as well. Essential: the end-of-step
    sample alone misses variables that are unknown only inside a step (Vortex MSHR `addr_table`, seen by the census at 75 % of unit entries, never at a step end).
  * Windows, all recorded (flags per variable): **A** second half of the run (two rolling doubling epochs, so the window is known without knowing the run
    length); **B** since an X-present bit last fell; **F** the last sample.
  * File: text, keyed by hierarchical variable name (`dut.clusters[0]...`, relative to the top; array element ranges, OR of the unknown plane), sorted, versioned
    (`carc-xres 1`), written at exit from the last sample (never reads the model from the watchdog thread).
* **Generation** `crates/carc-codegen-native/src/xres.rs`: `XRegion::{parse,load,to_text,is_x,map}`, `set_xregion`, `CARC_XRES_IN=<file>`, `CARC_XRES_WINDOW=half|clear|final`.
  `map` assigns the plan's variables (name, width, elements); `is_x_region(var)` (crate-private for the tiers lane) is true for every variable
  when no recording is loaded and for variables the recording does not mention (conservative). `CARC_NATIVE_LOG` prints the size.
* **Self-profile**: the training run gets `CARC_XRES_OUT=<raw dir>/xres.txt` (writable in the sandbox), `--binary` reads it and prints
  `x region N of M four-state variable(s)`; `CARC_XRES_SAVE=<file>` keeps a copy; `CARC_XRES_REGEN=1` calls the generator again with the region set before the profile-use build
  (off by default: no consumer yet, so the source would be identical).

## 2. Measurements (untrained LRM builds; `hello`; every=8; CPU 13)

| design | four-state vars | region (A) | share | samples | recorder cost (Vortex hello 0.3-0.5 s -> 0.55-0.8 s at every=8, 1.6 s at every=1) |
|---|---:|---:|---:|---:|---|
| Vortex mini | 11013 (112 arrays) | **4771** | 43.3 % | 15337 | |
| BlackParrot 1x1 | 28783 (275 arrays) | **17080** | 59.3 % | 1395 | |
| VeeR-EH2 | 31177 (28 arrays) | **9760** | 31.3 % | 4656 (every 1) | |
| VeeR-EH1 | 10780 (41 arrays) | **1756** | 16.3 % | 2094 (every 1) | |

Bits (A): Vortex scalars 250,642 of 424,531 (59 %), arrays 462,048 of 474,348 (almost every array has an X element; element sets are only known where a scan caught them); BP scalars 280,296 of 574,968 (49 %);
EH2 scalars 82,031 of 289,977 (28 %); EH1 scalars 10,790 of 96,368 (11 %). Array bits are an over-approximation (the array's whole width unless a scan saw the elements).
The region is much bigger than the integrator's 475 "X at the end of hello" figure, which counted only variables tested at dual-body unit entries.

**Window choice.** Sampling interval is irrelevant (Vortex: 4771 variables at every 1, 8, 64 and 512). The window is not:

| window | Vortex vars | steady slow runs covered (saxpy) | units covered |
|---|---:|---:|---:|
| A second half (+ between-round samples) | 4771 | **171,074,137 of 171,074,137 (100 %)** | 664 of 664 |
| B since last clear / F final (end-of-step only, 15337 samples: last clear at 15333, so B = F) | 4467 | 157,882,268 (92.3 %) | 570 of 664 |
| A without the between-round hook | 4666 | 144,737,796 (84.6 %) | 593 of 664 |

So default = **A, second half, with between-round sampling**. B is no good on a short training run: X bits keep falling until the end of `hello`.

**Coverage against the integrator's census** (`an2/cen.sax1.err` vs `sax2`, `bpcen.c1/c2`; steady = iterations=2 minus =1; a unit is covered if one variable of its non-empty
`XSRUN` set is in the region; names map by dropping `tb.` / `testbench.`; no census variable was missing from the recording):
* Vortex saxpy: 171,074,137 steady slow runs (the integrator's 171.1 M), **100 % covered, 664 of 664 units**; the 19 var-sets that read an FPU variable (245,777 runs) are covered.
* BlackParrot cmark: 35,924,381 steady slow runs, **100 %, 733 of 733 units**.

## 3. Cost of regeneration in the self-profile flow

* One extra generation of Vortex mini: ~13-17 s wall (CARC_GEN_ONLY, 6 CPUs), against a self-profile build of 93 s (instrumented) + 89 s (profile-use). BP/EH are larger designs, same order.
* **Warning for the tiers lane:** once a consumer changes the generated source, the PGO profile (taken from an instrumented build of the OLD source) no longer matches the new functions
  (`-pgo-warn-missing-function=false` silently drops them). Regeneration between the merge and the profile-use build therefore loses the profile for exactly the code that changed. The sound flow
  is one extra generation and one extra instrumented build: build 1 (xres + instrumented) -> region; regenerate; build 2 (instrumented tiered source) -> PGO profile; profile-use build. Cost about +50 % of
  today's 2x. `CARC_XRES_REGEN=1` implements the regeneration step only.
* Instrumented-build cost of the recorder: ~+0.2 s on a 0.3-0.5 s Vortex `hello` at every=8, inside the 10 s training budget.

## 4. Tests (`crates/carcilator/tests/xres.rs`, `carc-codegen-native` `xres::tests`)

* a design with an unreset register `u` (X forever), a reset register `r`, a register `t` that is X only while in reset, and a memory with one never-written element: the recorder reports exactly `u` (all three windows, every=1 and 7) and exactly element 2 of the memory; `XRegion` round-trips.
* the self-profile `--binary` run records, `CARC_XRES_SAVE` copies it, `CARC_XRES_REGEN=1` regenerates and the build still works, the final model has no recorder.
* reader unit tests: round trip, window membership, unrecorded names count as X, bad file is an error.
* Vortex mini through the real flow (`SELF_PROFILE_TRAIN=hello`): "x region 4771 of 11013", saved file identical in content to the direct recording.
* fmt, clippy -D warnings (carcilator-rt, carc-codegen-native, carcilator, all targets) clean. `CARC_XB_CHECK` xspec not run: the only change to default output is the `unexpected_cfgs` allow in the file header.

## 5. Limits

* Samples are taken at the end of a static evaluation and after each settle round; X that exists only inside one round is invisible (cannot be seen without hooking each `xb` store).
* Names are the top-relative flattened names; two variables with one name are merged by union.
* Vars of the design that are not two-plane (no `xb` bit) are not recorded.
