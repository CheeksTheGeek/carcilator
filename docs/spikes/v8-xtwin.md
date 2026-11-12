# v8-xtwin: the X-free four-state fast path must BE the two-state code

Base integ/v70 edd0bb3d (+ `fix/v70-xspec` 168cf241 merged for the 11 red `tests/xspec.rs` cases). VeeR-EL2 `dhry +iterations=100`, native-only,
`instructions:u` (perf stat, one run: deterministic). Four builds of one source: two-state (`--two-state`, "ts"), `--x-initial 0` ("x0"), LRM default
four-state with the TRST testbench fix of v8-xchain ("def"; EL2 prints nothing without it). Cycles are `cycles:u`, minimum of 7 interleaved runs on one
CPU (the SMT sibling of CPU 11 is shared: **noisy, labelled so**); Verilator is the reference 5.053 two-state build of the same test, run in the same
session. stdout of every four-state run equals the two-state one (the default differs only in the `$finish` source-path line).

## Result

| EL2 dhry +iterations=100 | instr:u | / ts | min cycles:u | cycles / Verilator ts |
|---|---:|---:|---:|---:|
| Verilator two-state (same session) | 4.248 G | | 1.581 G | 1.00 |
| ours `--two-state` | 3.448 G | 1.00 | 1.049 G | 0.66 |
| x0, base edd0bb3d | 6.145 G | 1.78 | 2.114 G | 1.34 |
| **x0, this lane** | **4.845 G** (-21.2 %) | **1.405** | **1.634 G** | **1.03** |
| LRM default, base | 7.310 G | 2.12 | 2.815 G | 1.78 |
| **LRM default, this lane** | **6.211 G** (-15.0 %) | **1.80** | **2.292 G** | **1.45** |
| XuanTie-E902 cmark +iterations=20, LRM default (base / this lane) | 5.490e11 / 5.447e11 (-0.8 %) | | | |

**The targets are not met**: x0 is 1.405x of our two-state instructions (target <= 1.15x) and the default 1.45x of Verilator's cycles (target below
1.0x). x0 reaches Verilator's cycles (1.03x), from 1.34x. What is left, and why the rest cannot be removed by floor work on this design, is in
sections 1 and 3.

## 1. Twin accounting

Method (the spikes of v8-xgap / v8-xfloor / v8-xslow): `perf record -e instructions:u` at 5 slightly different periods (200 003, 200 033, 199 961, 200 087,
199 931; the host caps the rate, one run holds about 8 000 samples, five give 41 000), each scaled to the `perf stat` total and averaged; symbols classed
by name. **Matching clusters by step label does not work**: 415 of 453 label sets are equal in the two builds, but the schedules differ (the units behind
the same labels are different: label `'u6304` is a different logic cone in ts `dc196` and x0 `dc197`). Clusters are paired by the variables each writes
alone (`CARC_STATE_CENSUS`, gen-only, majority vote both ways): 349 pairs, 104 ts / 110 x0 clusters unmatched. A cluster's cost is its `dc<N>` self time
plus `dc<N>_x` (its guarded slow sequence, out of line) plus the `u0_<n>_s/_f` it calls. Run counts: `CARC_XCL_STATS=1` + `CARC_XCL_ALL=1` (a third x0
build) for the x0 fast / slow runs; `perf probe` uprobes on `dc<N>` for the ts run counts (the same clusters run the same number of times in both builds
except where noted: see "extra runs").

### Per class, G instructions (EL2 dhry 100)

| class | ts | x0 base | x0 after fixes 1+2 | x0 final |
|---|---:|---:|---:|---:|
| `dc<N>` cluster functions (guard, fast branch, epilogue) | 2.829 | 4.326 | 3.782 | 3.589 |
| `dc<N>_x` guarded slow sequences | 0 | 0.552 | 0.541 | 0.197 |
| clocked-group runners, copy-in, dynamic (`crun`, `ccm`, ...) | 0.147 | 0.308 | 0.310 | 0.298 |
| `static_eval` | 0.056 | 0.204 | 0.199 | 0.192 |
| `_f` fast bodies not inlined | 0 | 0.174 | 0.156 | 0.120 |
| `_s` four-state bodies | 0 | 0.120 | 0.093 | 0.115 |
| libc (`memmove`, `bcmp`) | 0.015 | 0.135 | 0.089 | 0.031 |
| dirty walk | 0.079 | 0.093 | 0.079 | 0.081 |
| `BitVec` (runtime) | 0.051 | 0.042 | 0.041 | 0.052 |
| `xflip` (bitmap flips) | 0 | 0.025 | 0.010 | 0.030 |
| other (kernel, runtime, alloc) and unit fns | 0.270 | 0.167 | 0.152 | 0.141 |
| **total** | **3.448** | **6.145** | **5.452** | **4.845** |

(The "unit fns" row of two-state, 0.111, is clocked units that the four-state build names differently; they are in "other" there.)

### Where the dc extra sits, by how often a cluster takes its slow branch (349 pairs, M instructions)

| pairs | n | ts | x0 base | x0 final | x0 final / ts |
|---|---:|---:|---:|---:|---:|
| slow < 0.1 % of runs (the floor) | 281 | 1989 | 3134 | 2446 | 1.23 |
| slow 0.1-5 % | 4 | 52 | 87 | 70 | 1.35 |
| slow 5-50 % | 22 | 204 | 413 | 366 | 1.79 |
| slow > 50 % (persistent X) | 7 | 215 | 459 | 337 | 1.57 |
| never run in the x0 stats build | 35 | 25 | 0 | 0 | |
| unmatched (104 ts / 110 x0 clusters) | 214 | 452 | 941 | 747 | 1.65 |
| all matched (349) | 349 | 2484 | 4093 | 3220 | 1.30 |

At the base the floor alone was +1144 M of the +2697 M gap (1.58x its two-state cost); after fixes 1 and 2 the same 281 clusters cost 2766 M (1.39x) and
in the final build 2446 M (1.23x). (The slow-run classes come from the base x0 stats build; the final build's slow runs were not counted.)

### The top 20 pairs by base delta, and the extras named in their text

(`x0 runs`: cluster runs in 100 iterations. "per-store X-clear checks" = the `xl((s.xb[..] & m) != 0) { qx &= !m; xbp(..) }` of a partial store and the
`if xbc(s, N) { qx = 0 }` of a whole store that is not on every path; "unknown-plane loads/compares" = the output compare of the cluster at its entry and exit.
Counts are static, in the base text of the x0 cluster. The "final" column is the same pair in the final build; per-cluster figures carry about 5 %
sampling error.)

| # | cluster ts / x0 | two-state M | x0 base M | x0 final M | x0 runs | extras named in the base text |
|---|---|---:|---:|---:|---:|---|
| 1 | dc196 / dc197 | 21.9 | 276.8 | 39.2 | 54129 | 38 per-store X-clear checks; index-select loop run in full (two-state jumps to the next match); 22 unknown-plane loads/compares of outputs |
| 2 | dc379 / dc384 | 67.8 | 180.6 | 89.4 | 91347 | 7 by-value copies of a wide variable; 39 per-store X-clear checks; 26 unknown-plane loads/compares of outputs; live X: 91311 of 91347 runs on the slow branch |
| 3 | dc57 / dc57 | 34.5 | 143.3 | 86.9 | 66922 | 37 per-store X-clear checks; 14 unknown-plane loads/compares of outputs; 1.7x the two-state cluster runs (38445 -> 66922) |
| 4 | dc339 / dc343 | 141.3 | 233.5 | 123.5 | 50458 | 40 per-store X-clear checks; 6 unknown-plane loads/compares of outputs; 5 run-time index/select guards (bail) |
| 5 | dc345 / dc349 | 24.4 | 98.6 | 89.6 | 75423 | 10 by-value copies of a wide variable; 27 per-store X-clear checks; live X: 75359 of 75423 runs on the slow branch |
| 6 | dc374 / dc379 | 76.9 | 136.4 | 108.1 | 75679 | 30 per-store X-clear checks; 6 unknown-plane loads/compares of outputs; 1 run-time index/select guards (bail) |
| 7 | dc367 / dc372 | 20.3 | 68.7 | 67.5 | 71811 | 8 by-value copies of a wide variable; 20 per-store X-clear checks; 1.5x the two-state cluster runs (47768 -> 71811); live X: 4679 of 71811 runs on the slow branch; 4 run-time index/select guards (bail); 1 out-of-line `_f` calls |
| 8 | dc206 / dc207 | 35.2 | 83.0 | 80.5 | 50446 | 18 per-store X-clear checks; 2 unknown-plane loads/compares of outputs; 7 run-time index/select guards (bail); 1 out-of-line `_f` calls |
| 9 | dc120 / dc121 | 15.5 | 58.4 | 19.4 | 31632 | 11 per-store X-clear checks; index-select loop run in full (two-state jumps to the next match); 2 unknown-plane loads/compares of outputs |
| 10 | dc366 / dc370 | 39.7 | 75.2 | 38.0 | 48398 | 24 per-store X-clear checks; 10 unknown-plane loads/compares of outputs |
| 11 | dc383 / dc388 | 15.0 | 48.8 | 19.7 | 50597 | 1 by-value copies of a wide variable; 25 per-store X-clear checks; 8 unknown-plane loads/compares of outputs; live X: 50506 of 50597 runs on the slow branch |
| 12 | dc48 / dc48 | 30.2 | 62.6 | 50.5 | 36417 | 30 per-store X-clear checks; 24 unknown-plane loads/compares of outputs; live X: 3747 of 36417 runs on the slow branch |
| 13 | dc348 / dc352 | 13.8 | 44.1 | 53.0 | 75805 | 24 per-store X-clear checks; 4 unknown-plane loads/compares of outputs |
| 14 | dc371 / dc376 | 28.4 | 56.9 | 60.6 | 75950 | 11 per-store X-clear checks; 2 unknown-plane loads/compares of outputs; 12 out-of-line `_f` calls |
| 15 | dc215 / dc216 | 0.0 | 27.0 | 38.1 | 101364 | 19 per-store X-clear checks; 101364 runs against 6 in the two-state build |
| 16 | dc380 / dc385 | 32.8 | 58.2 | 40.9 | 50558 | 4 by-value copies of a wide variable; 26 per-store X-clear checks; 6 unknown-plane loads/compares of outputs; live X: 50499 of 50558 runs on the slow branch |
| 17 | dc137 / dc138 | 21.5 | 44.0 | 36.8 | 50163 | 24 per-store X-clear checks; 6 unknown-plane loads/compares of outputs; 1 out-of-line `_f` calls |
| 18 | dc354 / dc358 | 9.8 | 29.8 | 25.0 | 31934 | 19 per-store X-clear checks; 2 unknown-plane loads/compares of outputs; live X: 31898 of 31934 runs on the slow branch |
| 19 | dc85 / dc85 | 1.3 | 19.1 | 13.7 | 50676 | 51 per-store X-clear checks; 34 unknown-plane loads/compares of outputs; 14.1x the two-state cluster runs (3605 -> 50676) |
| 20 | dc390 / dc395 | 18.1 | 35.2 | 20.8 | 50503 | 18 by-value copies of a wide variable; 18 per-store X-clear checks; 4 unknown-plane loads/compares of outputs; live X: 50426 of 50503 runs on the slow branch |


### What the extras are, ranked by the instructions they own (x0 base, 2.70 G over two-state)

| extra | owned | where | fixed here |
|---|---:|---|---|
| X-live: clusters whose inputs are X in almost every run (RAM macros write `Q <= 'x` on every write: `dc_x` + `_s` + `_f` + their dc part) | about 1.1-1.2 G (estimate: `dc_x` 0.55 + `_s` 0.12 + `_f` 0.17 + the dc part of the 29 pairs with slow runs, +0.4) | the 29 pairs with slow runs | no (genuine X, LRM 6.8/11.4; see section 3) |
| per-store X-clear checks inside fast branches (about 85 M dynamic occurrences = static count x fast runs, 2-3 instructions each) | about 0.25 G (estimate) | 4 118 partial-store checks + 482 whole-store checks in the base text | **fix 2** |
| by-value copies of a wide variable at every read in the fast body (a 1 024-bit table copied 128 bytes per select) and the `memmove` behind them | about 0.2 G (libc 0.135 -> 0.089 G with fixes 1+2) | `fast.rs::plan_alias` gated on `!four_state` | **fix 1** |
| index-select loops (`for (j < 256) if (addr == 8'(j)) ..`) run in full where the two-state build jumps to the next match | about 0.3 G (EL2 `BHT_rd_mux`: 256 iterations, one of them does anything; `dc197` alone 0.24 G) | `idxsel.rs` refused four-state invariants | **fix 3** |
| copy variables the two-state build forwards (`bridge.clk`, clock-tree copies): x0 has 208 more unit steps and runs `dc216` 101 364 times against 6, `dc85` 50 676 against 3 605, `dc57` 66 922 against 38 445 | about 0.2-0.3 G (estimate from the run counts) | `fast.rs::read_place` forwards `Root::Field` only, four-state fields are `Root::QF` | no |
| change test of the clocked-unit wrappers (`wrap_q`: bitmap load before and after the call, about 8 instructions per unit run) | about 0.16 G (`crun*`, measured) | `crun*` | no |
| `static_eval`: 47 four-state trigger samples (2-plane edge classification), NBA shadow copy-in under bitmap tests | about 0.15 G (measured: 0.204 vs 0.056) | `static_eval` | no |
| cluster entry / exit: output unknown-plane compare at entry and exit, `ox` zero-initialisation | about 0.1 G | `slow_x_pre/post` | **partly (fix 2)**: clean outputs are compared only in the slow sequence |

Layout: the value plane of a split variable (`qv<N>`) has the type and the limb layout of the two-state field `v<N>` (an integer of the width, or `[u64; K]`);
the unknown plane is a separate field (`qx<N>`) and the X-present bit lives in the bitmap `xb`. So one layout serves both: the fast body is the two-state
emitter's output on `s.qv<N>`, which is why almost all of the difference above is the extras and the optimisations that the four-state gating missed
(in-place wide reads, index-select loops, copy forwarding), not different storage. The struct is larger (70.2 KB against 28.9 KB: the unknown planes, the
bitmap, the shadows), the hot value bytes are the same size (29.3 KB against 28.5 KB, v8-xport).

## 2. Fixes (generic; the two-state generated code of EL2 and BlackParrot 1x1 is byte-identical to the base after each)

1. **In-place reads of wide variables in fast bodies** (`fast.rs`, `plan_alias`; `CARC_NO_XALIAS=1` off). The two-state emitter names a read of a whole wide
   variable in place (`w_get(&s.v1784, ..)`); in a fast body of a four-state unit the same read was a `let vN: [u64; K] = s.qvN` copy per read, because the
   alias rule asked for a two-state type and found a four-state one. The read of a wide two-plane field (`Root::QF`) that the body never writes now aliases
   the value-plane field. Reducer `xtwin_wide_read.sv` / `wide_reads_in_the_fast_body_are_in_place` (native equals the interpreter with X in the table; the
   generated source holds no `[u64; 16] = s.qv` copy; red with `CARC_NO_XALIAS=1`). EL2 x0: 1 910 copies gone; libc 135 -> 89 M.
2. **Clean outputs** (`stat.rs`, `FastCl::clean`; `CARC_NO_XCLEAN=1` off, `CARC_XCLEAN_UNSAFE=noguard` is the unsound proof knob). The variables whose store
   checks a fast branch still holds (stored in part, in a loop, or on some paths only: the epilogue cannot clear them) join the guard: the guard of a cluster is
   the bitmap bits of its inputs AND of these outputs (one counter, `cx[k]`, one load). With all of them clear every store of the branch stores known bits into
   a plane that is zero: the branch is the two-state text with no check, and the cluster's compare of the outputs' unknown planes runs only in the guarded slow
   sequence (the planes cannot change in the fast branch). An output that holds X while the inputs are known sends the cluster to the slow sequence (per-unit
   tests, the `_f` bodies keep their checks), which clears it as it stores. Why it is sound: a bit clear means the plane is zero (the invariant
   `CARC_XB_CHECK=1` verifies after every evaluation); a known store into zero planes leaves them zero; a body that leaves the branch (`bail`) is redone by the
   slow sequence from its start. Reducer `xtwin_clean_out.sv` (outputs stored bitwise in a loop, on a condition, through a run-time lane, none read by the
   storing cluster, with X in the inputs and then known): `clean_outputs_join_the_guard_and_the_fast_branch_stores_without_checks` (no `xb[` / `xbc(` left in
   the fused branch) and `without_the_outputs_in_the_guard_the_clean_reducer_fails` (red with the rule broken: native differs from the interpreter). The
   store checks left in the dc functions fell from 4 118 partial + 482 whole to 0 + 112 (the 112 are in clusters without a guarded fast branch; the 6 200 `xbc` sites that remain are the epilogue clears behind `cx != 0`). x0 6.145 -> 5.452 G with fixes 1 and 2.
3. **Index-select loops over four-state invariants** (`idxsel.rs`; `CARC_NO_IDXSEL_X=1` off). The pass jumps a counted loop to the next iteration a guard
   `inv == f(iv)` can take, but wanted `inv` two-state, so no loop of a four-state design qualified (EL2: 32 jump blocks in ts, 20 in x0). A four-state
   invariant is admitted: the equality is 1 only when every bit of `inv` is known and equal (LRM 11.4.5), so an invariant with an unknown bit takes no iteration;
   the jump block reads the invariant as a two-state value (`Cast`: unknown bits as 0), which can only make it stop earlier at an iteration whose guard is then
   false, never skip a taking one. EL2 x0: 20 -> 28 jump blocks; `dc197` (the BHT read, 54 129 runs) 276.8 -> 39.2 M. Reducer `xtwin_idxsel.sv` through
   `fold_bit_loops` (address X, partly X, Z, out of range, two guards in one loop; native equals the interpreter before the rewrite;
   `index_select_loops_over_four_state_invariants_skip_to_the_next_match` fails with `CARC_NO_IDXSEL_X=1`: 0 loops rewritten).
4. **A latent build failure found on the way** (`stat.rs`): the out-of-line slow sequence returned its changed flags in a `u32`; fix 2 moved the output compares
   of clean outputs into it and the first EL2 build failed (`dc87`, 41 flags: `fx >> 40` overflows). The flags come back in a `u64`, and a sequence with
   more than 64 stays inline. Reducer `xtwin_many_groups.sv` (80 conditionally stored outputs x 2, 160 reader groups): the carcilator of the step before
   fails to build the generated crate (130 error lines), the fixed one builds and equals the interpreter.

## 3. The global switch (design only; not built)

*Proposal.* A global count of set X-present bits (`s.xn`, kept by `xflip`) is exactly zero: run a second schedule whose clusters are the two-state text with no
guard; drop back to the four-state schedule at the first X-producing event.

*Soundness against LRM 4.x and 6.8.* The two schedules would be two implementations of one schedule (same regions, same order, same change marks), so
switching at a time-step boundary changes nothing observable provided no X can be born in the middle of a step of the fast schedule. X is born by X/Z
constants, out-of-range selects (7.4.6, 11.5.1), division and modulo by zero (11.4.2), Z resolution of nets with several drivers, and four-state system function
results. Each such site would have to be a guarded exit; an exit in the middle of a step needs an undo of everything the step stored (the clocked groups'
shadows, the NBA queues, the dirty marks), because the four-state schedule must redo the step from its start. That is the `bail` of one cluster generalised
to a whole evaluation: a snapshot of the 70 KB state per evaluation (106 412 evaluations per 100 iterations) costs more than the 1.4x it saves. The only
cheap case is a design with **no** reachable X-birth site and no X in the initial state, which the existing `carc_analyze::xfree` proof already turns into a
two-state design (v8-4state: 1.0x of two-state).

*Why it cannot pay on EL2.* The condition "global count is zero" never holds at x0. `CARC_XCL_STATS` shows nine clusters whose inputs are X in all but a
few of their runs (`fast=36 slow=91 311`, `fast=124 slow=99 967`, ...: the DCCM/ICCM/I-cache RAM macros write `'x` to their output on every write, so the
read data of the banks is X whenever it is not read), 723 168 slow cluster runs in 9.8 M, and 8 X-constant units without a fast body. A schedule switch keyed on the global
count would stay on the four-state schedule for the whole run. At the LRM default it is worse (never-reset state).

## 4. What is not done, ranked

1. Copy forwarding for two-plane fields (`read_place` forwards `Root::Field` only; the four-state readers read the copy, so the copy unit runs and wakes its
   readers every clock toggle): about 0.2-0.3 G on EL2 by the run counts above; needs the same substitution in `read_place` (xfast QF read), `read_q`/`place_q`
   (four-state body) and `read_place_w` for fields of equal plane layout, and the dead-copy test then drops the unit.
2. The clocked-unit wrapper change test (`wrap_q`), `static_eval` trigger sampling and shadow copy-in (about 0.3 G together).
3. X-live clusters (about 1 G): the four-state bodies of the nine persistent-X clusters are `Qn` plane arithmetic already (v8-xform); what remains is the
   per-unit entry tests of the slow sequence. A guard on the bits actually read does not help (the data paths read all their bits).
4. 5 of 8 residual top floor clusters carry run-time index guards (`bail`) on array indexes the interval proof cannot bound (`pmp` arrays, 4-bit indexes of
   16-entry arrays: `irange` does not use the type's own range).

## 5. Verification

Final commit (see the log of `lane/v8-xtwin`):

* `cargo fmt --all --check`: clean. `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched --all-targets
  --release -- -D warnings`: clean.
* `cargo test --release --no-fail-fast -p carcilator-rt`: all pass. `-p carc-codegen-native`: every test binary passes (run at 21ce7382; its one failure was
  the new `xtwin_many_groups` reducer's static-count assertion, fixed in the next commit, which also adds `CARC_XFLAGS_U32=1`).
* `tests/xspec.rs` with `CARC_XB_CHECK=1` on the final tree (fix branch merged): **75 passed, 0 failed, 2 ignored**.
* Reducers added, each shown red with its rule broken and green with it:

  | reducer | test | red with |
  |---|---|---|
  | `xtwin_wide_read.sv` | `wide_reads_in_the_fast_body_are_in_place` | `CARC_NO_XALIAS=1` (the `let v0: [u64; 16] = s.qv1` copy returns) |
  | `xtwin_clean_out.sv` | `clean_outputs_join_the_guard_and_the_fast_branch_stores_without_checks`, `without_the_outputs_in_the_guard_the_clean_reducer_fails` | `CARC_XCLEAN_UNSAFE=noguard` (checks cut, outputs not in the guard: native differs from the interpreter) |
  | `xtwin_idxsel.sv` | `index_select_loops_over_four_state_invariants_skip_to_the_next_match` | `CARC_NO_IDXSEL_X=1` (0 loops rewritten) |
  | `xtwin_many_groups.sv` | `many_changed_flags_come_back_from_the_out_of_line_slow_sequence` | `CARC_XFLAGS_U32=1` (`attempt to shift left by 32` in the generated crate) |

* Scheduling-filter regress (401 tests, `--simulator carcilator` native and `carcilator-interp`, with and without `CARC_REGRESS_LRM=1`), base edd0bb3d run once
  against this lane: pass counts 256 / 288 (native LRM / compat) and 246 / 272 (interpreter LRM / compat) in both, **0 pass->fail, 0 fail->pass**.
* Two-state generated code of EL2 and BlackParrot 1x1 (`--two-state`, gen-only, `Cargo.toml`/`Cargo.lock` excluded): byte-identical to the base (`diff -r`).
* stdout of every EL2 run equals the base's (x0 and default; the default differs only in the `$finish` path line), E902 cmark: identical.

Generation-time switches added (all default off, for A/B and the red runs): `CARC_NO_XALIAS`, `CARC_NO_XCLEAN`, `CARC_XCLEAN_UNSAFE=noguard`,
`CARC_NO_IDXSEL_X`, `CARC_XFLAGS_U32`.

Builds (full EL2 harness builds, `RTLMETER_COMPAT` as named): ts, x0, x0 with `CARC_XCL_STATS`, x0 after fixes 1+2 (intermediate), x0 final (the first final
build failed on the `u32` flag overflow, section 2 item 4, and was rebuilt), def base, def final, plus E902 base and final: **9 EL2 builds against a budget of 6**
(the stats build, the intermediate and the failed one are the overspend) and 2 E902 builds against 1 (the base is needed for the before number).

## 6. Continued in v8-xfwd (copy forwarding, cluster flags, X-live bodies)

Base 48979e30 (= the tree above). Same measurements (`instructions:u`, EL2 dhry +iterations=100, harness builds, the base rebuilt from the generated crate with the same flags (instructions equal to the xtwin figures); cycles: minimum of 7 interleaved runs on CPU 26, whose SMT sibling is shared with another lane: noisy; Verilator ts 1.580 G in the same session):

| EL2 dhry 100 | instr:u base | instr:u now | / ts now | min cycles:u now (noisy, one SMT-shared CPU) | / Verilator ts |
|---|---:|---:|---:|---:|---:|
| ours `--two-state` | 3.448 G | 3.448 G (generated code byte-identical, EL2 and BlackParrot 1x1) | 1.00 | 1.043 G | 0.66 |
| x0 | 4.845 G | 4.353 G (-10.2 %) | 1.26 | 1.481 G (base 1.627 G) | 0.94 (base 1.03) |
| LRM default (TRST fix) | 6.211 G | 5.823 G (-6.2 %) | 1.69 | 2.166 G (base 2.279 G) | 1.37 (base 1.44) |
| XuanTie-E902 cmark +iterations=20, LRM default | 5.490e11 | 4.455e11 (-19 %), stdout identical | | | |

Changes (generation-time switches off with `CARC_NO_*`, one reducer each, red with its rule broken):

1. **Copy forwarding of two-plane fields** (`fast.rs` `fwd_loc`/`resolve_rd`, `stat.rs` alias rule). The pass `carc_schedule::fwd` already decided the copies for four-state designs (187 on EL2 x0) but only `Root::Field` readers used the decision, so no copy unit ever left the schedule (0 of 187 dead; two-state: 206 of 206). A static reader of `b` where `assign b = a;` now reads `a` through the fast, four-state (`read_q`, `read_wq`) and wide read paths and in the in-place-store scans (`plan_dq`); the planes, the layout and the bitmap bit are the source's. One-bit four-state continuous copies (clock and reset trees: `nat_width` is 2 for them, the alias rule wanted 1) alias for trigger sampling. EL2 x0: 187 of 187 copy units dead, `dc57` runs 38 445 times as in two-state (66 922 before), 4.845 -> 4.482 G. Reducer `xfwd_copy.sv` (X and Z in the source, an X-only change, a chain with an X break, clock copies through posedge/negedge with X and Z, a flop reading the copy of its own output); `CARC_NO_XFWD=1` off; `CARC_XFWD_UNSAFE=dropall` (copy units dropped, reads not forwarded) turns it red.
2. **One `xf` flag in the any-changed condition of a cluster** (`stat.rs`). The groups whose flags only an unknown-plane compare, an epilogue clear or the slow sequence can set (their value planes sit in region blocks) are one boolean now, not one test each: 2 630 `|| f<n>` terms on EL2 became 198. -2.4 % on x0, -2 % at the default. `CARC_NO_XF=1` off, `CARC_XF_UNSAFE=1` (nothing sets it) turns the cluster reducers red.
3. **Wide unknown-plane loads and compares inline** (`quad::xld`, `quad::xne`): a `[u64; K]` plane read or compared by value was a libc `memcpy` / `bcmp` call (libc 104 M at the default, 40 M now).
4. **`always_comb` constant-control loops unroll in four-state definitions** (`traceunroll.rs`; two-state untouched). The four-state body of a rolled loop selects and stores at run-time bit positions (generic limb code per iteration); unrolled, the positions are constants. 86 loops on EL2 (148 -> 62 left), default -2.4 %. `CARC_NO_UNROLL_COMB=1` off. An op cap of 300 on these bodies (to leave the 32-way register-file read mux to `idxsel`) was measured and was worse; not kept.
5. **Whole-store X checks deduplicated in a fast body** (`fast.rs` `dedup_xmarks`): of several whole stores of one variable on one path only the first keeps its check (block structure decides dominance; an arm of a `match` without braces counts for nothing). `CARC_NO_XDEDUP=1` off, `CARC_XDEDUP_UNSAFE=1` (a branch's check counts after the branch) turns the reducer red.

Not done / measured and dropped: the clocked-unit wrapper change test (`wrap_snap`/`wrap_ne`) rewritten with one bitmap byte read before and after the call: -0.8 M of 4.4 G, dropped (LLVM already emits the same code); the four-state crates at `opt-level = 2` instead of 1: -0.1 % (x0), -0.7 % (default), not worth the build time. The 9 persistent-X clusters stay the bulk of the default's excess (`dc_x` 0.96 G + `_s` 0.62 G + `_f` 0.33 G of the 2.4 G over two-state): their bodies are plane arithmetic at about 3x the instructions of the two-state text per operation and run 1.5x as often as in two-state (genuine X/known transitions of the RAM macros' `Q <= 'x`, the debug and CSR paths); making them cheaper needs a different representation of X-live data paths, not a cheaper emitter. dc215 (the reset tree) runs 101 364 times against 6 in two-state, `dc225`/`dc228` 50 000 times against about none: the inputs that toggle are not found yet.

## 7. Continued in v8-xpers (run counts explained, cluster size, bail flags)

The run counts of 6 (dc215 / dc225 / dc228 / dc380) are explained in `docs/spikes/v8-xpers.md` section 1: the extra runs are not X events (the unknown
plane of an input changes a handful of times per input); one was a spurious wake-up (a bailing cluster flagged every output changed, fixed), one a copy
of a two-state clock read by four-state clock variables (genuine events, avoidable work), one the I-cache read logic that follows the fetch address of
every cycle (genuine). The cost of the persistent-X clusters was mostly the 32-unit slow sequence: clusters of 12 steps for X-initial four-state designs take the
LRM default from 5.82 G to 4.74 G instructions (2.16 G -> 1.95 G cycles).


## 8. Continued in v8-xbody (the front end, wide accumulators, profile-guided modes)

The remaining gap of EL2 at the LRM default is the front end (3.3x the hot code, iTLB and decoder redirects), not the instruction count; account and the opt-in profile modes in `docs/spikes/v8-xbody.md`.
One default-on change: wide variables filled in parts are accumulated in a local of the four-state body (4.721 G -> 4.659 G instructions). The default is 1.24x of the Verilator two-state cycles; with a
`CARC_XLIVE` profile and a rustc PGO build (both opt-in) 1.059x.
