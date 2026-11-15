# v9-vtx2: Vortex mini front-end footprint: the slow sequences call the four-state bodies (saxpy 3.39x -> 3.06x Verilator's cycles)

Lane v9-vtx2 (2026-11-14), branch `lane/v9-vtx2` from 064ad1d7 (main + v9-bpx + v9-vtx + v9-e906 docs). CPUs 4-7,20-23, measurements on CPU 5 (21 idle), **min / median cycles:u of interleaved runs** (11 for Vortex/EL2/E902, 21 for E906, 9 for BlackParrot, 5-7 for the variant sweep), Verilator 5.053 (RTLMeter `Vsim`) in every set; instructions exact. LRM default (four-state). Vortex mini `+verilator+quiet +iterations=1`.
Builds: Vortex 1 harness build (`tools/bench/rtlmeter_carc.py`), then free generated-crate rebuilds via `tools/bench/v9hot/gen.py VX|E906|BP|EL2|E902` (a Vortex rebuild is 90 s). Scratch `/mnt/ssd/carc-lanes/v9-vtx2` (deleted at hand-back). Tools added: `tools/bench/v9hot/fpx2.py` (`fpx.py` for the v0-mangled symbols of these binaries: no demangler), `cov.py` (per class samples, executed functions and bytes to 50/80/90/95 % of the samples from a `perf report --sort sym`).

## 1. Result

| | Verilator | base 064ad1d7 | **new** | change | new / Verilator |
|---|---:|---:|---:|---:|---|
| Vortex saxpy cycles (11 runs) | 26.47 / 26.71 G | 89.67 / 90.04 G | **81.04 / 81.56 G** | **-9.6 % / -9.4 %** | **3.06x** (was 3.39x) |
| Vortex saxpy instructions | 76.25 G | 135.36 G | 137.42 G | +1.5 % | 1.80x |
| Vortex sgemm cycles (11 runs) | 28.89 / 29.22 G | 92.16 / 93.06 G | **87.51 / 88.01 G** | **-5.0 % / -5.4 %** | **3.03x** (was 3.19x) |
| Vortex sgemm instructions | 83.47 G | 133.49 G | 137.81 G | +3.2 % | 1.65x |
| L1i fills that miss the L2 (saxpy, `perf stat`, multiplexed) | | 4.69 G | 3.18 G | -32 % | |
| `de_no_dispatch_per_slot.no_ops_from_frontend` (slots) | | 333 G | 275 G | -17 % | |

stdout md5 equal to base in every row. The change: in a design that takes the shared four-state bodies and is under 56 MB of generated source (Vortex mini only), the out-of-line slow sequences `dc<N>_x` of the clusters call `u<d>_<u>_s(s);` (the shared four-state body) instead of the wrapper `u<d>_<u>(s);` that inlines the whole fast body `_f` next to the test. New module `crates/carc-codegen-native/src/xslow.rs`, called from `lib.rs` before `sshare::share`. Off switch `CARC_NO_XSLOW_S=1`, `CARC_XSLOW_MAX=<bytes>`.
Soundness: the four-state body is correct for known inputs too (the wrapper's fast branch is a shortcut), and the plane-closed forms and plain units (no `_s`) keep their calls.

### Other designs (not slower)

| design | stdout vs Verilator | new cycles min / med | base cycles min / med | Verilator min / med | new / Verilator | instr new / Verilator |
|---|---|---|---|---|---|---|
| EL2 dhry 300 | identical | 3.481 / 3.521 G | 3.490 / 3.515 G | 3.639 / 3.674 G | 0.957 / 0.958 | 0.905 |
| E906 cmark 1 | identical | = base (pass off, 84.3 MB) | 14.214 / 14.634 G | 8.863 / 8.959 G | 1.604 / 1.633 | 1.290 |
| E902 cmark 2 | identical | 10.595 / 10.747 G | = new (pass off, 32.1 MB) | 10.699 / 10.890 G | 0.990 / 0.987 | 0.944 |
| BlackParrot 1x1 cmark 1 | identical | = base (pass off, 63.0 MB) | 38.76 / 39.48 G | 13.91 / 14.02 G | 2.787 / 2.816 | 1.624 |

EL2 (48.13 MB) and E902 (32.10 MB) are under the shared bodies' size limit (49 MB): the generator output (and the instruction count, 8.9839 G both) is the base's. E906 and BlackParrot are over the new rule's 56 MB limit: also the base's output (no census line in the generator log, checked).

## 2. Census at 064ad1d7 (saxpy)

Executed footprint, exact (`ss.c` single-steps 2 windows of 8 M instructions from 6 s in, `fpx2.py`; bytes of instructions executed, and 64-byte lines touched, per window):

| class | text KB | base exec KB | base lines KB | % dyn | new exec KB | new lines KB | % dyn |
|---|---:|---:|---:|---:|---:|---:|---:|
| `dc<N>_x` (slow sequences) | 3 011 | 263.5 | 367.9 | 12.5 | 144.6 | 170.3 | 7.5 |
| `dw<N>` (dirty walks, `dc` clusters inlined) | 912 | 237.8 | 276.2 | 12.9 | 240.7 | 278.4 | 13.2 |
| `shs<K>` (shared four-state bodies) | 703 | 83.2 | 99.5 | 39.9 | 101.2 | 121.2 | 43.7 |
| other (`m<N>u<d>_<u>_s` bodies not shared, kernel) | 2 544 | 84.3 | 108.1 | 10.9 | 90.8 | 117.1 | 11.3 |
| `cra<w>_<b>` clocked arms | 461 | 87.6 | 112.4 | 4.4 | 88.8 | 113.5 | 4.5 |
| `crun<N>` | 142 | 36.9 | 52.8 | 7.4 | 37.3 | 52.9 | 7.1 |
| `u<d>_<u>_s` wrappers | 409 | 32.1 | 37.4 | 2.2 | 43.3 | 51.1 | 3.2 |
| `ccm`, `dc<N>`, `static_eval`, rest | | 82 | 95 | 6 | 87 | 99 | 6 |
| **total** | 12 290 | **913** | **1 154** | | **836** | **1 006** | |

Cumulative (new, same windows): 50 % of the dynamic instructions in 39 KB, 80 % in 246 KB, 90 % in 404 KB, 99 % in 760 KB (base 38 / 262 / 424 / 693 KB). Per `perf record` samples of `instructions:u` (functions executed anywhere in the run): 285 functions / 1.74 MB of symbols for 90 % of the samples, 395 / 1.95 MB for 95 %; of 12.3 MB of text. L2-fill-miss samples (`l2_cache_req_stat.ic_fill_miss`) are spread like the instructions (dw 21.7 %, dc_x 19.8 %, shs 19.8 %, other 15.1 %, cra 6.4 %): no one class owns the misses, the whole cyclic sweep (1.15 MB of lines per window against a 1 MB L2 that also holds 1.9 G data fills) is the problem. Layout: executed bytes are 79 % of the touched 64-byte lines (913 of 1 154 KB), so function-internal padding is not the lever.

What `dc<N>_x` is: 1 256 functions (1.6 MB of source, 3.0 MB of text), 173 of them executed per window, 1.5 KB executed each. Each is the cluster's units in order; a unit call `u<d>_<u>(s);` is `if xl(X-present bit) { _s(s) } else { _f(s) }` and `#[inline(always)]` puts the whole `_f` body (a copy of the two-state logic that the cluster's own fast branch, inlined in `dw`, holds already) into the sequence: 34 % of the executed bytes are `mov`, 20 % are stack references (the frame holds the unknown-plane snapshots `ox<i>`), calls are 1.8 %. 8 761 unit calls in 1 256 sequences.

## 3. Experiments (Vortex saxpy; stdout md5 equal in all)

| variant | cycles min | vs base | instr | verdict |
|---|---:|---:|---:|---|
| base (5-11 runs) | 89.2-89.7 G | | 135.36 G | |
| dc clusters shared (saved v9-e906 patch + a fix: a `[0u64; 8]` repeat operand must stay a constant; shared bodies 10 392 of 18 504 units in 901 functions) | 94.11 G | **+5.5 %** | 145.6 G | negative (as on E906: the per-cluster tables and 54-place pointer prologues cost more L2 than the code saves) |
| `CARGO_PROFILE_RELEASE_OPT_LEVEL=s` | 141.1 G | +57 % | 205.5 G | negative (text -6 %, instructions +52 %) |
| `CARC_NO_XINLINE=1` (7 runs) | 89.92 G | +0.3 % | 134.7 G | no change (a 5-run set had shown -1.7 %: noise) |
| `CARC_NO_COLD_SECTION=1` | 90.09 G | +0.5 % | 135.4 G | no change |
| `CARC_NO_DC_INLINE=1` | 91.72 G | +2.3 % | 135.7 G | negative |
| **slow sequences call `_s` (this lane)** | 80.6-81.5 G | **-9.1 .. -10.0 %** | 137.4 G | landed |
| also the fast branch of the plane-closed forms (`_f` -> `_s`) | 84.09 G | -6.1 % | 138.8 G | worse than the landed one |

Variants of the landed change were built as a patch of `stat.rs` first (`dc<N>_x` calls rewritten while generating), then as the text pass `xslow.rs` (same text, same text size 10.74/10.75 MB: 12.29 -> 10.75 MB, -12.5 %).

## 4. Where it does not pay, and the rule

Forced on (`CARC_XSLOW_MAX` raised), XuanTie-E906 (21 runs) is **+3.1 % / +2.4 %** (14.657 / 14.986 G against 14.214 / 14.634 G; instructions +1.6 %) and BlackParrot 1x1 (9 runs) **+2.6 % / +5.3 %** (39.76 / 41.57 G against 38.76 / 39.48 G): there the slow sequences are a small part of the executed code (E906: 1.8 % of the dynamic instructions, BlackParrot 5.6 % in v9-dwshape) and the four-state body costs more than the fast body it replaces. Vortex runs 12.5 % of its instructions in them (X values in the cache and register-file state persist), where the saved code footprint dominates.
No static measure separates the designs (bytes of the slow sequences in the generated source: Vortex 1.63 MB of 50.1 MB = 3.2 %, E906 2.84 of 84.3 = 3.4 %, BlackParrot 2.40 of 63.0 = 3.8 %, EL2 2.14 of 48.1 = 4.4 %, E902 1.07 of 32.1 = 3.3 %; calls per sequence 7.0 / 8.7 / 4.6 / 5.6 / 10.7), so the rule is the size window of the design that measures positive, the middle of the gap between Vortex and BlackParrot: `49 MB <= generated source < 56 MB`. Like the shared bodies' own limit it stands for the executed footprint and is measured on one design (unit test `xslow::tests::the_size_rule_follows_the_measured_designs`; the census line under `CARC_NATIVE_LOG=1` prints the numbers above for any design).

## 5. Tests

* `xslow::tests::the_units_with_a_four_state_body_are_called_by_it`, `the_size_rule_follows_the_measured_designs` (unit).
* Reducer `xspec.rs::the_slow_sequences_of_a_big_design_call_the_four_state_bodies` (`xpers_clusters`, `CARC_SSHARE_MIN=0` as the size rule): native == interpreter with `CARC_XB_CHECK=1` with the pass, with `CARC_NO_XSLOW_S=1` and on a small design; the structural check (slow sequences hold `_s(s);` calls) is red with the off switch and with the small design.
* Run once at the end: `the_four_state_bodies_of_instances_of_one_module_are_one_function`, `the_cold_functions_of_a_big_design_get_a_section_of_their_own` (green), fmt, clippy `-D warnings` on `carc-codegen-native` (green). No regressions run (lane rules).

## 6. What is not done

* Vortex stays at 3.03-3.06x Verilator's cycles. What is left of the footprint (836 KB exec, 1 006 KB of lines per window): `dw` 278 KB of lines (the fused two-state cluster logic itself, flat: v9-dwshape), `shs` 121, `dc_x` 170 (calls, unknown-plane snapshots `xld`/`xne`, the changed-flag compares), `cra` 114, `_s` 168. The next lever would be the snapshots of the unknown planes (18 `ox<i>` locals in the largest sequences) as a table-driven loop, or sharing the plane-closed `_qn/_qx` bodies; neither measured.
* The size rule is a proxy (see section 4); a design between 49 and 56 MB other than Vortex mini would take the pass unmeasured.
* BlackParrot and E906 measure slower with the pass; a per-sequence criterion that keeps the pass where X is common would need run-time data (`CARC_PROF_CL` counts exist but no profile is required of any build).
