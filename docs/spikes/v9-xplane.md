# v9-xplane: cheaper four-state slow bodies on BlackParrot 1x1 (plane arithmetic): cycles -0.7 % cmark / -0.6 % dhry, instructions +0.5 %

Lane v9-xplane (2026-11-16), branch `lane/v9-xplane` from main 4d6c225f. CPUs 8-11,24-27 (measurements on CPU 11, 27 idle), scratch `/mnt/ssd/carc-lanes/v9-xplane` (deleted at hand-back).
Workload: RTLMeter BlackParrot 1x1 `cmark +iterations=1` and `dhry +iterations=400`, `+verilator+quiet +init_mem=prog.mem`, LRM default (four-state), the harness command line
(`rtlmeter_carc.py BlackParrot:1x1`, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`, `COMB_NBA_BLOCKING=blackparrot`). Numbers are `perf stat` `cycles:u` / `instructions:u`, min / median of N interleaved runs on CPU 11;
stdout (lines starting `- ` and the `$finish` line dropped) is **identical to Verilator's RTLMeter `Vsim` in every row** (cmark md5 1e8cf167, dhry 671e44bf), and base and new have the same md5 in all runs.
Harness builds of BlackParrot 1x1: **4 of 4** (base; base again with line tables for the profile; first change; final change), E902 and EL2 builds (2 + 2) for the neutrality check.

## 0. Result

| | base 4d6c225f | this lane | change |
|---|---:|---:|---:|
| cmark 1: cycles G, min / median of 11 | 33.811 / 34.567 | **33.579 / 34.169** | **-0.69 % / -1.15 %** |
| cmark 1: instructions G | 59.818 | 60.147 | +0.55 % |
| cmark 1: `ls_bad_status2.stli_other` M | 811 | 823 | +1.5 % |
| dhry 400: cycles G, min / median of 7 | 19.515 / 19.657 | **19.401 / 19.517** | **-0.59 % / -0.72 %** |
| dhry 400: instructions G | 30.362 | 30.475 | +0.37 % |
| E902 cmark +iterations=2: cycles G min / median of 5, instructions G | 10.287 / 10.317, 27.6578 | 10.277 / 10.303, 27.6578 | -0.09 % / -0.13 %, equal |
| EL2 dhry +iterations=300: cycles G min / median of 5, instructions G | 3.178 / 3.189, 8.6679 | 3.177 / 3.221, 8.6679 | -0.03 % / +0.98 % (noise), equal |

Small, and not what the brief hoped for: **the instruction count of the slow bodies is not what limits them**, and the first form of the change (-2.1 % instructions) was cycle-neutral (section 3). Two changes, both default on:

1. `qsel_pr` / `qput_pr` / `qput_prc` (`carcilator-rt::native::qp`): part selects and stores of a split wide variable with a **run-time offset** (the bodies of `sshare`, where every constant is a table entry) are a branch-free two-limb window
   (two aligned limb loads and a funnel shift per plane for a select; a two-limb read-modify-write per plane for a store) instead of the straddle branches of `qsel_pl` / `qput_pl`. `sshare::xplane_text` rewrites the shared bodies; `CARC_NO_XPLANE=1` (generation time) leaves them. Fields of 1 to 64 bits; others keep the limb form.
2. `Qn::and` / `or` / `xor` as the minimal plane formulas (section 4): no complement, no mask. Exhaustively equal to the old formulas by `qp_diff` (every operator at widths 1..200 over all of 0, 1, X, Z); no switch (a formula, not an emission choice).

## 1. Classification: where the slow-path instructions are (base, cmark 1)

`perf record -e instructions:u -c 200003` of a line-tables build of the base (same code), 265 453 samples, symbolised with `tools/bench/perf_symb.py`; a sample is charged to its outermost frame's class and, inside, to the first inline frame that is
not a `Pl` primitive of `qp.rs`. **Caveat (v9-xdcx): `instructions:u` samples skid to the instruction after a stall, so the shares are indicative, not exact** (section 3 is the proof: a 22 % shorter path was cycle-neutral).

| class of the whole run | % of samples |
|---|---:|
| `dw` (dirty walk with the clusters inlined) | 41.9 |
| `shs<K>` (shared four-state bodies) | **14.6** |
| `dc<N>_x` (guarded slow sequences) | 8.1 |
| `crun` | 7.7 |
| `dc<N>` | 6.9 |
| `u_s` (unshared four-state bodies) | 3.4 |
| `xflip` | 1.0 |

Inside the plane bodies (`shs` + `u_s`, 17.9 % of the run):

| what the instructions do | % of run | % of the class |
|---|---:|---:|
| the generated shared body itself: `sh_t` / `sh_k` table loads and pointer setup, prologue / epilogue, the X-present bit update (`xbp`, `plane_nz`) | 5.82 | 32.5 |
| select of a wide split variable (`qsel_pl`, `qsel_limb`) | 2.94 | 16.4 |
| operator formulas (`and`, `or`, `xor`, `not`, `mux`, compares, `index`) | 2.93 | 16.3 |
| plane splits / joins (`from_planes`, `to_planes`, `from_packed`, closures of `from_limbs`) | 1.43 | 8.0 |
| concatenation and replication (`put`, `rep`) | 1.36 | 7.6 |
| per-op masking (`Qn::new`, `raw`) | 1.32 | 7.4 |
| store into a wide split variable (`qput_pl`) | 1.08 | 6.0 |
| store into a local value (`set_slice`, `set_slice_in`) | 0.68 | 3.8 |
| select of a local value (`sel`) | 0.11 | 0.6 |

Findings:

* **One family is half of it**: ten to eleven shared bodies (`shs378`..`shs388`: `or put2 qput_pl qsel_pl2 sel`, the `bsg_encode_one_hot` stage that stores a 2-7 bit field of a 448-bit variable from the or of two run-time-offset selects) are **8.4 % of all instructions**
  (56 % of `shs` + `u_s`); `shs600` (one `case` body with 86 table loads) is 2.1 %. A static estimate of one body: about 160 instructions per run, of which 56 are the two selects, 45 the store, 22 the or and the masks, 15 the epilogue.
* The operator formulas themselves (`and`, `or`, `xor`, `not`) are 16 % of the class (2.9 % of the run) and masking 7 % (1.3 %): the "plane arithmetic" proper is 4 % of the run. `qacc`-style canonicalisation and conversions are not a class here (`from_planes` / `to_planes` 1.4 %).
* `dc<N>_x` is **94.5 % machinery** (snapshot, `ne_bytes`, `_mm_xor_si128` compares, entry tests: v9-xdcx section 1.2), 3.2 % `xl` / `xld`; its plane arithmetic is the `_s` / `shs` bodies it calls. `xflip` is its own loop.
* Store-to-load forwarding: `ls_bad_status2.stli_other` is **811 M** per cmark run (Verilator 295 M, v8-bp3); sampled, 61 % of the events are in `dw`, 11 % `dc`, 8 % `dc_x`, 6 % `shs`; 8.5 % at the `copy_nonoverlapping` of the output snapshots (v8-codeq measured that
  the interlock is not what limits the compare). Out of this lane's scope.

## 2. The change

* `sshare::xplane_text` (generation time, `CARC_NO_XPLANE=1` off): in the text of a shared body, `qp::qsel_pl::<` becomes `qp::qsel_pr::<`, `qp::qput_pl(` `qp::qput_pr(`, `qp::qput_plc(` `qp::qput_prc(`. Unshared bodies keep the limb forms (a constant offset
  folds to one limb access).
* `qp::win` / `win_rd` / `win_wr`: limb `l = lsb >> 6`, the next limb clamped to the last, shift `lsb & 63`; select `((hi:lo) >> sh) & mask`; store `(e & !m) | x` on the second limb first then the first (at the last limb both are the same limb and the second write
  counts). Range tests of `qsel_pl` (`lsb >= 0`, `lsb + W <= qw`, else the slow path) are unchanged; the result of `qput_prc` reports a change of the unknown plane from both limbs.

## 3. What was measured and rejected on the way (the instruction count is the wrong target)

| variant (BlackParrot 1x1 cmark 1, harness builds) | instructions G | cycles min / median of 5 and of 11 interleaved | `stli_other` M |
|---|---:|---|---:|
| base | 59.818 | 34.328 / 34.547 (5), 33.811 / 34.567 (11) | 811 |
| `new`: one unaligned 8-byte window load / RMW per plane at the byte of the first bit (a branch-free, 22 % shorter path; + the lean formulas) | **58.542 (-2.13 %)** | 33.701 / 33.943 (5, -1.8 %), **33.838 / 34.503 (11, +0.1 % / -0.2 %)** | **872 (+61 M)** |
| `new2` (landed): aligned two-limb window, funnel shift (+ the lean formulas) | 60.147 (+0.55 %) | 33.914 / 33.997 (5), **33.579 / 34.169 (11, -0.7 % / -1.15 %)** | 823 |

The byte window removes 1.28 G instructions and gained nothing: its loads straddle limbs that other bodies stored a few instructions earlier with limb-sized stores, and the store-to-load forward fails (`stli_other` +61 M, about 12 cycles each = the saved
instructions at IPC 1.7). The two-limb form executes **more** instructions than the original (the funnel and the unconditional second-limb read-modify-write cost more than a well-predicted single-limb path; LLVM does not use `shrd` / BMI2 for the generic x86-64
target) and is still faster, because every access is limb sized and limb aligned. Run-to-run noise on the loaded host is about +-0.5 %, so the landed gain is small and the 5-run sets (-1.2 % to -0.5 %, +0.3 %) disagree with each other more than 11 runs do.

## 4. The minimal formulas

`and`: `u = (au | bu) & (av | au) & (bv | bu)`, `v = av & bv & !(au | bu)` (X where an operand bit is unknown and neither is a known 0; Z reads as X); `or`: `v = (av & !au) | (bv & !bu)`, `u = (au | bu) & !v`; `xor`: `u = au | bu`, `v = (av ^ bv) & !u`.
None needs a complement of a plane or a width mask, given the invariant of `Qn` (planes zero at and above `W`); the old forms made 14 and 12 bit operations per limb plus two masks. On the E902 and EL2 slow bodies the instruction counts are unchanged to six digits
(their text does not reach these formulas, or LLVM had already reduced them); on BlackParrot the effect cannot be separated from the window forms (no harness build left), the profile of `new` shows `dw12` -22 % of its samples, the place where inlined slow
branches hold the formulas.

## 5. Tests

* `tests/qp_diff.rs::runtime_offset_plane_selects_and_stores_equal_the_limb_ones`: `qsel_pr` / `qput_pr` / `qput_prc` equal `qsel_pl` / `qput_pl` / `qput_plc` (value planes, return flags) at **every** offset from -W2-3 to W+3 for fields of 1, 2, 5, 8, 12, 32, 33, 57, 58, 64, 71 bits on planes of 64 to 1024 bits (including a field in the last limb and a 64-bit field in a 64-bit plane).
  The operator formulas are covered by the existing `operators_at_every_width`.
* `tests/xspec.rs::part_selects_and_stores_of_a_wide_variable_in_a_shared_body_take_the_window_forms` (`tests/sv/xspec_xplane.sv`: five instances of one module, offsets 0, 3, 61, 130, 185 of a 192-bit variable that stays partly X, a two-store block and a one-store unit, X and Z inputs): native equals the interpreter
  with `CARC_XB_CHECK=1` with the change and with `CARC_NO_XPLANE=1`; the source holds `qput_pr(` / `qsel_pr::<` only with the change. (No deliberately wrong variant: a wrong window would be caught by the all-offsets test above, not demonstrated red.)

## 6. What is left, ranked (shares of the base run)

1. **The shared body's own overhead: 5.8 % of the instructions** (table loads, 6-register prologue, the X-present epilogue with `plane_nz` over 7 limbs): a consequence of sharing (v9-sshare); passing the offsets in registers for the one-hot family (one fixed shape, 10 bodies) or not sharing it is the next experiment.
2. **The one-hot encoder family, 8.4 %**: its select / or / store of 2-7 bits could be one fused "or of two windows stored at a third" helper with a single bit-test epilogue; the real cost is latency (loads of a wide variable just stored: `stli`), not instructions.
3. **Store-forwarding failures, 811 M per run (61 % in `dw`)**: v8-codeq found the compare is not limited by them; the cycle effect of this lane's byte window (+61 M events cancelling -2.1 % instructions) says they cost real cycles on the plane bodies.
4. `put` / `rep` / `from_limbs` closures of `u_s` (about 2.8 %), `set_slice` on `L<K>` locals (0.7 %).

## 7. Gates

`cargo fmt --all` clean; `cargo clippy --release -p carcilator-rt -p carc-codegen-native --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release --no-fail-fast -p carc-codegen-native -p carcilator-rt`: every test binary of both crates ran, 650+ passed in the 1 700 s the codegen run was given (all test binaries of `carc-codegen-native` including `xspec` 124 passed / 2 ignored, then it timed out at the end), `carcilator-rt` rerun alone: all pass (`qp_diff` 11). 0 failed. Not run (speed override): regressions, the scheduling filter.
