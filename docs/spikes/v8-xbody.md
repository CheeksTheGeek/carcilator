# v8-xbody: EL2 at the LRM default, persistent-X bodies and the front end

Base f9786e9a (= integ/v74: v72 + xfwd + xpers). VeeR-EL2 `dhry +iterations=100` with the TRST testbench fix (RTLMeter source copied, `jtag_trst_n` pulsed; without it the core prints
nothing at the LRM default), native-only. Numbers are free rebuilds of the generated crate of one generator output (`CARC_GEN_ONLY=1`, then `cargo build` of the crates with the
harness flags: `instructions:u`, one run, deterministic); the harness builds of the final commit are in section 5. Cycles are `cycles:u`, **minimum of 15 interleaved runs on CPU 25** (a second set on CPU 27 in section 5)
(its SMT sibling and every neighbour belong to other lanes: noisy, so only differences of more than 3 % mean anything), the reference two-state Verilator 5.053 run in the same session.
stdout of every run equals the base's (md5 of the output without the `$finish` path line: EL2 f07dfcb0, E902 cmark b0ac9859, in every build).

## 1. Result

| EL2 dhry +iterations=100 | instr:u | min cycles:u | cycles / Verilator two-state |
|---|---:|---:|---:|
| Verilator two-state (same session) | 4.248 G | 1.575 G | 1.000 |
| ours `--two-state` (generated code byte-identical to the base: EL2 and BlackParrot 1x1) | 3.560 G | 1.087 G | 0.690 |
| x0 (`--x-initial 0`) base -> now | 4.332 G -> 4.329 G | 1.480 G -> 1.481 G | 0.939 -> 0.940 |
| **LRM default**, base | 4.721 G | 2.016 G | 1.280 |
| LRM default, now (no profile: `qacc` is the only default-on change) | **4.659 G** (-1.3 %) | 1.961 G | 1.245 |
| LRM default + `CARC_XLIVE` profile (opt-in) | 4.594 G (-2.7 %) | 1.869 G | 1.186 |
| + rustc PGO, profile of the same run (opt-in) | 4.524 G (-4.2 %) | 1.589 G | 1.009 |
| + rustc PGO, profile of another program (cmark; opt-in) | 4.555 G (-3.5 %) | 1.668 G | 1.059 |
| XuanTie-E902 cmark +iterations=20, LRM default, base -> now | 3.6702e11 -> 3.6702e11 | (noise) | |

**The target (EL2 at the LRM default below 1.0x of Verilator two-state cycles) is not met by anything that is on by default** (1.280x -> 1.245x). The two opt-in modes, both
deterministic (same profile file and same generated code give the same binary), get to 1.059x (profile of another program) and 1.009x (profile of the measured run; 1.021x on a second CPU), so **the target is not met even with both**, by 1 % at best. x0 and two-state are no worse than
the base (x0 4.329 G against 4.332 G; two-state byte-identical). E902 is unchanged by the defaults (`qacc` finds nothing there) and the `CARC_XLIVE` profile does not help it (section 3).

## 2. What the cycles are (the finding of this lane)

`perf stat` on the base crates of the three modes, CPU 25 (counts, not cycles, except the first line):

| | two-state | x0 | LRM default |
|---|---:|---:|---:|
| cycles:u | 1.10 G | 1.51 G | 2.01 G |
| IPC | 3.27 | 2.88 | 2.34 |
| dispatch slots with no op from the front end (`de_no_dispatch_per_slot.no_ops_from_frontend`, 6 per cycle) | 33 % | 40 % | 46 % |
| backend stalls (`.backend_stalls`) | 11 % | 10 % | 11 % |
| L1i misses | 4.1 M | 9.2 M | 10.6 M |
| iTLB misses | 1 K | 1.1 M | 3.0 M |
| decoder redirects (`bp_de_redirect`) | 0.39 M | 1.78 M | 6.13 M |
| mispredicted branches | 0.9 M | 2.1 M | 5.3 M |
| L1d load misses | 4.5 M | 20.5 M | 35.7 M |
| hot code pages (4 KB pages with at least 3 of 16 000 cycle samples) | 158 | 381 | 517 |

The default is **front-end bound**: it needs 3.3x the hot code of the two-state build (dc functions 1.18 MB against 0.45 MB; the guard, the epilogue clears and the marks of 1 224
clusters), the iTLB and the branch target buffer overflow, and the cost does not show in the instruction counts (the dc functions execute 2.89 G instructions against 2.94 G in two-state but
take 1 164 M cycles against 881 M). By class (`perf record -e cycles:u`, M cycles): dc 1 164 (two-state 881), `dc_x` 208 (0), `_s` 206 (0), clocked group runners 158 (66 + 37), `_f` not inlined 81,
dirty walk 74 (30), static_eval 45 (20), xflip 28. The persistent-X slow path (`dc_x` + `_s` + `_f`) is 495 M cycles of 2.0 G; even at zero cost the default would stay at 1.0x of the Verilator cycles
only if the rest ran at the two-state IPC, which it does not (2.5 against 3.3 in the dc functions).

The 64 clusters of the I-cache / ICCM / DCCM read paths hold 93 % of the slow cluster runs (1.85 M of 18.2 M cluster runs at the 12-step size, 82 % of their own runs): about 600
instructions per slow cluster run. The instrumented `CARC_XCL_STATS` run is `runs/defs.err` of the lane scratch.

**rustc profile-guided optimisation removes most of the front-end cost** (`CARC_RUSTC_PGO_GEN`/`_USE`, `tools/bench/pgo_rustc.sh`): the same generated source built with `-C profile-use` has
iTLB misses 3.0 M -> 0.2 M, decoder redirects 6.1 M -> 1.5 M, mispredicts 5.3 M -> 2.8 M, L1d misses 36 M -> 24 M, IPC 2.34 -> 2.82 (the profile places hot and cold functions apart and lays the
blocks out by their counts; no ordering heuristic without a profile does that: `#[cold]` on the 1 223 `dc_x` functions changed nothing, the ext-TSP placement the driver already uses cannot
know which of the 64 live slow sequences are hot).

## 3. Fixes

| # | change (switch) | what | EL2 default instr -> cycles | reducer |
|---|---|---|---|---|
| 1a | wide partial stores accumulated in a local (`qacc.rs`, `CARC_NO_QACC=1`) | the four-state body of a unit that fills a wide variable piece by piece (the I-cache read mux: 8 part stores into the 284-bit `wb_dout_way_pre`: 8 `qput_pl`, 8 `plane_nz` scans, 9 bitmap updates, 730 instructions per run) keeps it in a `Qn<L<k>, W>` local and stores the planes and the X-present bit once before every `return`; a text rewrite of the `_s` body that checks every use of the planes and the bit first and keeps the body when one is not a constant select, a part store, a whole store or a whole read, when the body passes the state to anything but the bitmap helpers, has a closure, or a `return` that is not a statement of its own | 4.721 G -> 4.659 G (-1.3 %); cycles 2.016 -> 1.961 G (-2.7 %, CPU 25; -0.7 % on CPU 27); x0 4.332 -> 4.329 G; E902 and two-state unchanged | `xbody_qacc.sv` / `a_wide_variable_filled_in_parts_is_accumulated_in_a_local` (red with `CARC_NO_QACC=1`); `qacc::tests` (text) |
| 1b | profile-guided cluster split (`CARC_XLIVE=<file>`, `tools/xlive_profile.py`; off without the file, `CARC_NO_XLIVE=1`, `CARC_XLIVE_NO_HINT=1`) | the units whose four-state body ran at least 1 000 times in a profiling build (`CARC_XSPEC_STATS=1`, run with `CARC_RT_STATS=1 CARC_XSPEC_ALL=1`: 605 of 14 688 steps on EL2) fill clusters of 4 steps (`CARC_XLIVE_STEPS`), the others clusters of 16 (`CARC_XLIVE_DEAD`), no cluster mixes the two, and the guard of an all-live cluster is hinted as taken (`quad::xh`) | 4.721 -> 4.632 G; cycles 1.976 -> 1.868 G (-5.5 %) (live 4 / dead 16 / hint; without the hint 1.893; with `qacc` too: 1.869 G against 2.016 G in the final session) | `a_profile_isolates_the_x_live_units_into_their_own_clusters` (the named unit is alone in a one-step cluster with the profile and shares a 12-step one without: red with `CARC_NO_XLIVE=1`); `fuse::tests::xlive_clusters_never_mix_liveness_and_respect_the_caps` |
| 2 | rustc PGO flags (`CARC_RUSTC_PGO_GEN=<dir>`, `CARC_RUSTC_PGO_USE=<file.profdata>`; `tools/bench/pgo_rustc.sh`) | the two-pass build is opt-in; nothing in the generated code changes | see section 1 (-14 % to -18 % cycles on the EL2 default) | `unroll_tests::rustc_pgo_flags_are_opt_in_and_the_generating_build_wins` |

**Item 1b: what the sweep found.** The X-live set is not static; it is found by a profile. The first profile was taken at `CARC_CLUSTER=1` and was **wrong**: the unit numbers of a replanned design
depend on the cluster size (u0_18449, the hottest `_s`, does not exist in that build), so only 145 of the 605 live units were found and the first sweep (live 1, dead 32/12) was read as a loss. The
profile must come from a build with the options of the build it is used for (`CARC_XSPEC_STATS=1` only adds counters). With the right profile (cycles, 11 interleaved runs, base 2.000 G):

| live steps / dead steps | instr | cycles |
|---|---:|---:|
| 1 / 12 | 4.651 G | 2.504 G (11.9 M branch misses) |
| 2 / 12 | 4.576 G | 2.206 G |
| 4 / 12 | 4.466 G | 1.989 G |
| 6 / 12, 8 / 12 | 4.554 G, 4.571 G | 1.998 G, 1.975 G |
| 4 / 16 | 4.630 G | 1.890 G |
| 4 / 16 + taken hint | 4.632 G | **1.868 G** |
| 4 / 24 + hint | 4.811 G | 1.886 G |
| 4 / 32 + hint | 5.031 G | 1.951 G |

The instructions favour small clusters and the cycles do not (one-step live clusters: the dirty walk, the guards and the mispredicts of 596 more clusters), as in the xpers sweep. **E902 does
not benefit**: with a profile of `+iterations=2` (109 units with 1 000 or more four-state runs) cmark +iterations=20 has 3.7225e11 instructions against 3.6702e11 (+1.4 %, cycles +0.8 %); dead
clusters of 12: 4.057e11; units with 20 000 runs or more: 3.7549e11. The defaults of the mode (4 / 16) are the EL2 optimum; `CARC_XLIVE_STEPS`, `CARC_XLIVE_DEAD`, `CARC_XLIVE_SLOW` and
`CARC_XLIVE_MIN` are the knobs.

**Measured and dropped.** `#[cold]` on all `dc_x`: cycles -1.1 % (noise), the functions were already laid out after the dc functions. Counters of set bitmap bits as `u8` instead of `u32`
(`cx`, 9.2 KB, the largest hot array the four-state build adds): L1d misses 35.7 M -> 28.5 M, cycles -1.3 % to -2.5 % in two runs and +0.9 % in a third (noise): not worth a layout change. Cluster
sizes without a profile: nothing new beyond the xpers sweep.

## 4. What is left, ranked

1. **The front end** (section 2): the hot code of the default is 3.3x the two-state build's and the profile-guided build shows what a layout that knows the counts is worth (-14 % to -18 %). A static
   equivalent needs the hot/cold split of a cluster function made by the generator (the guard, the slow-sequence call, the epilogue clears and the marks are cold in 90 % of the runs; the clears
   of 1 224 clusters are about 1.5 KB each) or a text size diet for the epilogue; or the two-pass build becomes part of the flow (the user has not accepted that).
2. **The persistent-X bodies**: `dc_x` + `_s` + `_f` is still 1.12 G instructions (495 M cycles) of the default, 600 instructions per slow cluster run of the 64 live clusters; the part stores of
   the I-cache mux are now one store (item 1a; 13 variables in EL2: the other wide muxes of the I-cache, `wb_dout_ecc` and the ICCM read, are not that shape), the rest is plane arithmetic on 71 to
   284-bit values and the unit entry tests of the slow sequence.
3. **c220 copy forwarding from a two-state source into four-state variables** (0.9 % of the run) and **c377 -> c378/c379 constant-index array output marks** (about 3 % of those clusters' cost): not
   started; both are small beside 1 and 2.
4. `xflip` 28 M cycles, 169 K mispredicts (its fan-out loop has a data-dependent trip count); the `cx` counter array 9.2 KB (section 3).

## 5. Verification

Final commit 8316af2e (+ docs) = `carcilator-xb7`.

* `tests/xspec.rs` with `CARC_XB_CHECK=1`: 119 passed, 0 failed, 2 ignored (the two new reducers each shown red with its switch: `CARC_NO_XLIVE=1`: "with the profile u0_10 is alone in its cluster (12 steps)",
  `CARC_NO_QACC=1`: "no accumulator local in the generated four-state body").
* Scheduling-filter regress (401 tests), native and interpreter, with and without `CARC_REGRESS_LRM=1`, base f9786e9a run once: pass counts 256 / 288 (native LRM / compat) and 246 / 272 (interpreter
  LRM / compat) in both, **0 pass->fail, 0 fail->pass**.
* Two-state generated code of EL2 and BlackParrot 1x1 (gen-only, `--two-state`, `Cargo.toml`/`Cargo.lock`/`Vsim__ver.d` excluded): byte-identical to the base.
* stdout: every EL2 run (base and new defaults, x0, the profile modes, the PGO builds, the harness builds) has md5 f07dfcb0 (without the `$finish` path line); E902 cmark +iterations=20 of the base, `qacc`, the
  harness build and the profile builds: md5 b0ac9859 (same exclusion).
* `cargo fmt --all --check`, clippy `-D warnings` (workspace excluding carc-passes carc-ast carc-emit carc-sched, all targets, release): clean; `cargo test --release --no-fail-fast` of carc-codegen-native and
  carcilator-rt: 808 passed, 0 failed.
* Builds: EL2 harness builds 4 (default and x0, base and final: instr 4.72128 -> 4.65926 G and 4.33226 -> 4.32929 G, equal to the free crates of the same generator output to 6 digits), E902 harness 1 (final:
  3.67022e11, equal to the free crate; the E902 base is the free crate of the base generator output, 3.67022e11: this lane reproduces 3.6702e11, not the 3.6017e11 of the xpers report, for the same
  `+iterations=20` default; before and after are measured in the one flow here). Every other number is a free rebuild of a generated crate.
* Cycles, second set (CPU 27, 15 interleaved runs, Verilator 1.566 G): base 2.005 (1.281x), `qacc` 1.991 (1.272x), + profile 1.857 (1.186x), + PGO self 1.598 (1.021x), + PGO of cmark 1.675 (1.070x).
  The host was at load average 30; the maxima of the 15 runs are 1.2 to 2x the minima.

PGO flow used: `CARC_RUSTC_PGO_GEN=<dir>` build of the generated crates, run (`LLVM_PROFILE_FILE=<dir>/p-%p.profraw`) dhry +iterations=100 or cmark +iterations=1, `llvm-profdata merge` (LLVM 22 of
`/mnt/bulk/toolchains/llvm-22`, rustc 1.97.1), `CARC_RUSTC_PGO_USE=<merged>` build; the profile's training run is 0.6 s (dhry) or 3.7 s (cmark) of the uninstrumented model.
