# v8-op: OpenPiton scaling and the 2x2 dhry outlier

Lane v8-op, 2026-11-07/08, branch `lane/v8-op` from main e6d153e. CPUs 6-11, builds under `carc-lanes.slice`.
Harness `tools/bench/rtlmeter_carc.py` (`NATIVE_ONLY=1`, scripts in `/mnt/ssd/carc-lanes/v8-op/*.sh`).
Instruction counts (`perf stat -e instructions:u`) are the stable column on this shared box; cycle counts of the
same binary moved by up to 30 % between runs (other lanes on the SMT siblings), so every cycle figure below is
quoted only as IPC from a quiet window or as a ratio inside one interleaved run.

## 0. Result in one paragraph

1. **2x2 dhry is activity, not an anomaly.** Verilator evaluates the whole design every cycle (110 us/cycle at 2x2,
   dhry and token alike). We only run what woke. In token three of the four Ariane cores sit in a wait loop (14.4 k
   of 62.4 k comb steps run per cycle, 93 us/cycle); in dhry all four cores execute (40.5 k steps, 65 % of the
   design, 156 us/cycle). Per core the cost equals the 1x1 run (about 10 k steps per core per cycle); IPC drops from
   2.5 (1x1 dhry, 0.36 MB of hot cluster code) to 1.5 (2x2 dhry, 1.5 MB, beyond the 1 MB L2).
2. **8x8 is slower per step, not more work per step.** Instructions per comb step are flat (hello: 75 at 2x2, 71 at
   8x8; token 37 / 50 at 2x2 / 4x4) and the steps run per cycle scale with the tiles that are active (hello: 6.1 k /
   97 k = 16x for 16x the tiles). What collapses is IPC: 1.99 (2x2 hello) -> 0.45 (8x8 hello), 1.8 (2x2 token) ->
   1.0 (4x4) -> 0.49 (8x8). Frontend-stalled cycles 34 % -> 76 %; L2 misses of instruction fetch per 1000
   instructions 20.6 -> 70.5; L2 data misses 2.9 -> 8.9; iTLB misses 2x. It is the cache footprint of the code and
   state that one simulated cycle walks (generated text 21.8 MB at 2x2, 321 MB at 8x8; the hot part of a cycle
   grows from 0.5 MB to about 6 MB of cluster code), not an O(units) term in the kernel (dirty words, kernel events,
   `dirty_scan` are 5-8 % of the samples at both sizes).
3. Fixes that cut the work per cycle (all behind switches, defaults on): slice marks for variables of 17..128 bit
   cut into one-bit pieces (`CARC_NO_SLICE_NARROW`, `CARC_NO_SLICE_BITS`): -9 % comb steps run and -3.7 %
   instructions on 1x1 dhry, -7.2 % on OpenTitan hello; split designs up to 1.5 GB of source build at -O2
   (`CARC_NO_SPLIT_O2`): -9 % instructions at 2x2 and 4x4, no measurable build-time cost. Together (instructions):
   2x2 dhry -11.0 %, 2x2 token -9.4 %, 4x4 token -8.9 %; 8x8 token 618 -> 608 s and fib 194 -> 180 s (section 7).
   The 8x8 gain in time is small because the 8x8 run is bound by instruction-fetch and data cache misses, not by
   instructions. A code prefetch of the next dirty cluster (tried, removed) did nothing at 2x2 and 4x4.

## 1. 2x2 dhry vs token (census)

Harness numbers (ours / Verilator CPU, main build): dhry 69.9 s / 49.9 s, token 44.4 s / 58.0 s. Verilator ran
448 568 cycles (dhry) and 480 150 (token) in about the same time. Counters (`CARC_PROF_GEN=1`, `CARC_RT_STATS=1`,
`CARC_PROF_CL`; the dhry and token runs back to back on one CPU):

| | dhry | token |
|---|---:|---:|
| cycles | 448 568 | 480 150 |
| comb steps run per cycle (of 62 365) | 40 500 (65 %) | 14 400 (23 %) |
| cluster runs per cycle (of 2 727) | 1 267 | 452 |
| cluster runs that changed no output | 52 % | 43 % |
| thread activations / static evals | 9.4 M / 2.25 M | 10.3 M / 2.48 M |
| instructions per cycle | 803 k | 528 k |
| IPC | 1.53 | 1.81 |
| ours, us per cycle | 156 | 93 |

The threads and the kernel are the same in both; the difference is the Ariane cores. Cluster runs per cycle per
core: 299 (dhry) against 92-104 (token); of those, `issue_stage_i` 232 (the scoreboard, below). 1x1 dhry is the same
core: 9 514 steps and 298 cluster runs per cycle, so 2x2 dhry is four times that and no more. Verilator's cost does
not move with activity, ours does: the ratio is high exactly when every core is busy and the hot code no longer fits
the L2.

## 2. Where a busy Ariane core spends steps (1x1 dhry, `CARC_PROF_WAKE`, v8-wake method)

1x1 builds in a minute, the core is identical, so the wake census ran on 1x1 (`+iterations=300`, the instrumented
binary is 10x slower; at 16 GB the 2x2 instrumented build is OOM-killed). 87 119 cycles.

* 9 514 steps run per cycle, **54 % in runs that changed nothing** (5 125 steps/cycle); classes: B wide variable 1.1 %,
  C one other variable 28 %, D several 25 %.
* **The scoreboard is 5 691 of the 9 514 steps (60 %), 3 111 of them wasted.** 64 `rr_arb_tree`s (GPR and FPR
  clobber selectors, 9 inputs) and the `rs1/rs2/rs3` selectors. The largest single cause was
  `i_scoreboard.clobber_fu` (36 bit = 9 entries x 4 bit): a **narrow** variable read by 64 trees' leaf copies
  (`data_nodes[leaf] = data_i[e]`, 4 bits at a constant offset). Its mark is per variable, so a change of any
  entry woke all 180 clusters that read it: 1 679 steps/cycle (18 % of everything run), in clusters that read one
  nibble that did not change. v8-wake cut only variables wider than 128 bit.

## 3. Fix: slice marks for narrow variables

`stat.rs` slice marks (v8-wake) now cover variables of 17..128 bit (was > 128): `fuse::slice_min_bits`, 16 by
default, `CARC_SLICE_MIN=<bits>` sets it, `CARC_NO_SLICE_NARROW=1` restores the old bound (128, 64 with
`CARC_SLICE_WIDE`). The existing guard stays (a 128-bit-or-narrower variable is sliced only when at least
`CARC_SLICE_WIDE_MIN`=8 reader clusters hang on it; the variable leaves its contiguous output block). A second step
cuts the narrow ones into **one-bit pieces** compared with a masked xor (`(s.v ^ o) & MASK != 0`) instead of byte
ranges through `ne_range` (`CARC_NO_SLICE_BITS=1`): `clobber_fu` entries are 4 bits, two to a byte.

Tests (`crates/carc-codegen-native/tests/static_path.rs`, `tests/sv/narrowslice.sv`):
`narrow_variable_wakes_readers_by_byte`: a 36-bit vector with nine 4-bit entries written by one assign each, 36
readers, only entry 0 changes; native == interpreter with the switch on and off; cluster runs (`CARC_PROF_CL`)
fewer with the new default. Red first: with `CARC_SLICE_MIN=128` the counts are equal (1022 against 1022) and the
test fails.

Effect (same binary, generation switches; instructions, one run each, stdout identical to the reference):

| workload | before | after | |
|---|---:|---:|---:|
| 1x1 dhry comb steps run | 16.60 G | 15.05 G | -9.3 % |
| 1x1 dhry instructions | 356.5 G | 343.3 G | -3.7 % |
| OpenTitan hello instructions | 17.25 G | 16.01 G | -7.2 % |
| EL2 dhry instructions | 402.7 G | 403.7 G | +0.2 % |
| Vortex mini hello instructions | 1.906 G | 1.906 G | 0 |

Byte pieces first (-2.8 % instructions on 1x1 dhry), one-bit pieces on top (-0.7 %). The rest of the scoreboard
waste (947 steps/cycle after the fix) is logic masking: an entry's `fu` really changes, the 64 leaf copies
really change, and the `rr_arb_tree` outputs do not (the request bits select another entry). Only per-step
wake tracking removes it.

## 4. Scaling 2x2 -> 4x4 -> 8x8 (counters `CARC_PROF_GEN`, `perf stat`, main build)

| | 2x2 hello | 8x8 hello | 2x2 token | 4x4 token | 8x8 token |
|---|---:|---:|---:|---:|---:|
| comb steps | 62 365 | 976 873 | 62 365 | 242 905 | 976 873 |
| cycles | 6 598 | 20 692 | 480 150 | 98 171 | 135 886 |
| steps run / cycle | 6.1 k (10 %) | 97 k (10 %) | 14.4 k (23 %) | 40.0 k (16.5 %) | 152.9 k (15.6 %) |
| instructions / cycle | 461 k | 6.94 M | 528 k | 2.02 M | ~8 M |
| instructions / step | 75 | 71 | 37 | 50 | ~52 |
| IPC | 1.99 | 0.45 | 1.81 | 1.01 | 0.49 |
| frontend-stalled cycles | 34 % | 76 % | 41 % | 60 % | 75 % |
| L2 instruction-fill misses / 1000 instr | 20.6 | 70.5 | 37 | | 74 |
| L2 data misses / 1000 instr | 2.9 | 8.9 | 4.1 | | 9.4 |
| generated text | 21.8 MB | 321 MB | 21.8 MB | 81 MB | 321 MB |
| ours, us per cycle | 67 | 3 630 | 93 | 456 | 4 550 |
| Verilator, us per cycle | 110 | 3 000 | 112 | 460 | 2 950 |

* The work per cycle follows the number of active tiles, as it should (hello: exactly 16x). Instructions per step do
  not grow. **IPC divides by 4**, which is the whole superlinear term (ours 54x for 16x the design on hello;
  Verilator itself is 27x).
* Most of the generated text is one-time init (`wi_init`, `icoloop`, `setloop`: 12 of 21.5 MB at 2x2); the cycle's
  code is the cluster functions (`dc<N>`, 1.2 KB each, 3.4 MB at 2x2) and the clocked-group functions (`crun`,
  0.9 MB), which run every cycle. `perf record`: `dc` 39 % -> 30 %, `crun` 12.5 % -> 21 %, `evs` 11.5 % -> 13 %,
  kernel 7 % -> 5 %, `dirty_scan`/`run_dirty`/`sync_out` 3 %: **no per-cycle O(units) term in the kernel**; the
  per-cluster dirty-word scan is 477 words at 8x8 and below 1 % of the samples.
* The state is 47 MB at 2x2 and 682 MB at 8x8 (harness peak RSS); the hot cluster code of an 8x8 token cycle is
  about 5.8 MB (153 k steps x 38 B), against 1 MB L2 and 16 MB L3 per CCD of the EPYC 9124.

Things tried for the cache term:

* **Code prefetch** (`prefetcht1` of the first 16-20 lines of the next dirty cluster's function from `dw<N>`, built
  as `CARC_PF_LINES`): 2x2 token cycles +2 % (instructions +1 %), 4x4 token no change within the noise
  (168 G against 167 G / 217 G for the same binary). Removed again.
* **-O2 for split designs** (they were built at -O1, `SPLIT_OPT_LEVEL`): 2x2 token instructions 280.6 G -> 256.3 G
  (-8.7 %), cycles -7 %; 4x4 197.9 G -> 180.7 G (-8.7 %), build 551 s -> 586 s (+6 %). Kept for designs up to
  1.5 GB of generated source (`SPLIT_O2_MAX_BYTES`; OpenPiton 8x8 is 1.3 GB); `CARC_NO_SPLIT_O2=1` restores -O1,
  `CARCILATOR_SPLIT_OPT=<0|1|2|3|s|z>` overrides.

## 5. Not done

* **Shared code per instance.** 64 tiles run 64 copies of the same code at different state offsets; a cycle that
  touches every tile streams 64 times the code of one. Parameterising the unit and cluster functions by a tile base
  (so the L2 holds one copy) is the fix that attacks the 4x IPC loss; it is a generator rewrite (clusters are
  formed per instance, state is one flat struct), not an increment.
* Logic masking in the scoreboard (`rr_arb_tree` data muxes): 3.1 k of 8.7 k steps per core per cycle still run in
  runs that change nothing. Per-step wake tracking only.
* `CARC_SLICE_WIDE_MIN=2` (-1.3 % instructions on 1x1 dhry) left at 8: it moves more variables out of the
  contiguous output blocks on designs not measured.

## 6. Regress and tests

Scheduling filter (401 tests), final binary: native 284 pass, **0 pass->fail** against `docs/regress-status-native.tsv`
(283; `t_timing_class` fail->pass as in v8-wake); interpreter see the hand-back. `cargo test --release -p
carc-codegen-native -p carc-analyze -p carcilator-rt`: see the hand-back. The v8-wake2 test
`u128_variable_wakes_readers_by_byte` compared `CARC_SLICE_WIDE=1` against the default; narrow slicing made the two
equal (3632 against 3632 cluster runs), so it now compares the default against `CARC_NO_SLICE_NARROW=1`.

## 7. Results (instructions: `perf stat -e instructions:u`, same binary, generation switches
`CARC_NO_SLICE_NARROW=1 CARC_NO_SLICE_BITS=1 CARC_NO_SPLIT_O2=1` for "before"; stdout identical to Verilator)

| workload | before | after | |
|---|---:|---:|---:|
| OpenPiton 1x1 dhry | 356.5 G | 343.3 G | -3.7 % |
| OpenPiton 2x2 dhry | 390.5 G | 347.4 G | **-11.0 %** |
| OpenPiton 2x2 token | 282.9 G | 256.3 G | -9.4 % |
| OpenPiton 4x4 token | 198.0 G | 180.3 G | -8.9 % |
| OpenTitan hello | 17.25 G | 16.01 G | -7.2 % |
| VeeR-EL2 default dhry | 402.7 G | 403.7 G | +0.2 % |
| Vortex mini hello | 1.906 G | 1.906 G | 0 |

OpenPiton 8x8 (full harness runs, CPU seconds; ours / Verilator CPU of the same session; the box was busier during
the second session, which is why Verilator's own time moved):

| test | main (docs/bench) | before, this lane | after |
|---|---:|---:|---:|
| token | 660.5 / 398.8 (1.66) | 617.8 / 400.5 (1.54) | 607.7 / 471.3 (1.29) |
| fib | 194.3 / 129.9 (1.50) | | 180.4 / 140.5 (1.28) |
| build | | 2736 s | 2656 s (-O2) |

The ratio to Verilator improves mostly because Verilator's reference run was slower in the second session (471 s
against 400 s for the same binary); ours moved -1.7 % (token) and -7 % (fib against the docs number). Do not
read the 1.29 as a gain of that size.

## 8. Files

`crates/carc-codegen-native/src/{stat.rs,fuse.rs,lib.rs}`, `tests/static_path.rs`, `tests/sv/narrowslice.sv`.
