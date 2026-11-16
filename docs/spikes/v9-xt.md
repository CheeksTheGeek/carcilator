# v9-xt: XuanTie C906 / E906 slower than Verilator at the LRM default: two static experiments negative, the profile oracle is -43 % / -25 %

Base 98d9d96e. XuanTie-C906:default and XuanTie-E906:default, LRM default (four-state), the harness build command (`tools/bench/v9hot/gen.py C906|E906`), Verilator 5.053 two-state = the RTLMeter `Vsim`.
`memcpy +iterations=300`, `perf stat` `cycles:u` / `instructions:u` on CPU 11 (27 idle), min of 5-9 interleaved runs (the host carried load 12-15 from other lanes: medians are noisy, the mins are quoted).
stdout (without the `$finish` line) is identical to Verilator's in every row that was compared (C906 md5 cfb65d28, E906 1f420083). Scratch `/mnt/ssd/carc-lanes/v9-xt` (deleted at hand-back).
Three experiments, two negative, one oracle. Nothing is landed in the generator: **no static change helped both designs**, so no code is committed (the experiment switches were reverted).

## 1. Where the cycles are (steady state, memcpy N=300)

| | instr G | cycles G (min) | cycles / Verilator | IPC |
|---|---:|---:|---:|---:|
| C906 base | 15.92 | 10.90-11.0 | 1.67-1.69x | 1.45 |
| C906 Verilator | 14.12 | 6.51-6.65 | 1 | 2.15 |
| E906 base | 20.70 | 9.16-9.34 | 1.49-1.52x | 2.2 |
| E906 Verilator | 16.00 | 6.14-6.19 | 1 | 2.6 |

Slope between N=300 and N=1000 (C906): 33.8 M cycles per iteration against Verilator's 19.1 M (1.77x), 47.9 M instructions against 39.9 M (1.20x): the gap is IPC, not instructions. (At N=100 the boot dilutes it
to 1.4x; the 7000-iteration harness run is 2.0x.)

Per 1000 instructions, C906 memcpy N=300, ours / Verilator: cycles 692 / 486; instruction-cache fills from beyond L2 (`ic_cache_fill_sys`) **41-44 / 7.2**; fills from L2 51 / 75 (so the L1i miss counts are equal,
112 / 113: ours misses the L2, Verilator's code does not); decoder redirects 4.5 / 1.6; branch mispredicts 5.6 / 1.9; taken branches 70 / 77. By symbol class (sampled `ic_cache_fill_sys`): `dw` 44 %, `cra` 11 %, `u` 8 %,
`u_s` 6 %, `dc_x` 5 %, `shs`/`shc` 4.6/4.5 %, `crun` 4 %. Samples of cycles: `dw` 30 %, `cra` 12 %, `shc` 9 %, `shs` 7.5 %, `u_s` 8 %, `u` 6 %, `crun` 5 %. Nothing is above a third: the whole sweep is slow, which is the
v9-c906hot / v9-c906c finding (a cyclic sweep over more code than the 1 MB L2 holds next to the data). The `spec_fill` that shows in perf at small N (3.8 % at N=60) is `D0::new` (boot), not steady state.

## 2. Experiment 1 (negative): software code prefetch of the next group of clusters

The dirty walk's groups of 8 clusters (`dw_group`) are bracketed by two asm labels; a dirty group issues `prefetcht1` for every line of the next group (between its labels), when the next group is dirty too (variant
`CARC_CPF_ALWAYS`: unconditionally). Both asm labels need `.ifndef` (LLVM duplicates the end label's block). Instructions +7.4 % (+11 % always), C906 cycles **+3.0 %** (+5.7 % always); `ic_cache_fill_sys` 41.1 ->
37.6 (37.7 always) per 1000 instructions, i.e. in absolute terms **unchanged** (654 M -> 643 / 668 M), and `ic_cache_fill_l2` unchanged: the prefetches do not turn beyond-L2 fills into L2 fills. Dead end.

## 3. Experiment 2 (negative): the dirty-bit tests of the dirty walk hinted as the rare outcome

`if xl(s.dm[w] & bit != 0)` on every group and cluster test (the bodies of the clusters move out of the chain of tests; `cold_path`). Generated code verified (`test; jne <body out of line>`).

| min cycles G, interleaved | base | hinted | instr |
|---|---:|---:|---:|
| C906 memcpy 300 | 10.87 / 11.53 | 10.42 / 10.56 (-4 % / -8 %) | +3.8 % |
| **E906 memcpy 300** | 9.338 | 10.085 (**+8 %**) | +4.0 % |
| **E902 cmark 2** | 9.921 | 10.420 (**+5 %**) | +4.6 % |

Dirty rates are design dependent (E906 and E902 run dense words); a static "dirty is rare" hint costs where the dirty rate is high and gains only where it is low. Not landable as a default; a per-cluster hint needs the
rates, which is the profile.

## 3b. The oracle: rustc profile-guided optimisation of the same generated source (opt-in, already in the tree)

`CARC_RUSTC_PGO_GEN=<dir>` build, one short training run (`+iterations=60`, 1 s), `llvm-profdata merge`, `CARC_RUSTC_PGO_USE=<file>` build of the same source (`tools/bench/pgo_rustc.sh`; 2.2 min per build):

| memcpy N=300, min of 5 interleaved | instr G | cycles G | cycles / Verilator |
|---|---:|---:|---:|
| C906 base | 15.92 | 10.90 | 1.67x |
| **C906 PGO** | 15.60 | **6.24 (-43 %)** | **0.96x** (Verilator 6.51) |
| E906 base | 20.70 | 9.16 | 1.49x |
| **E906 PGO** | 20.14 | **6.85 (-25 %)** | **1.11x** (Verilator 6.14) |

stdout equal to Verilator's. C906 per 1000 instructions, base -> PGO: cycles 692 -> 408, `ic_cache_fill_sys` 41 -> 8.0, L1i misses 112 -> 66, taken branches 70 -> 33, decoder redirects 4.5 -> 0.38, mispredicts 5.6 -> 1.0.
The function sizes are the same (16.6 MB -> 15.8 MB of text, `dw` 1.87 -> 1.82 MB): the gain is block layout (hot clusters inline, cold clusters out of line, taken branches halved, the executed lines contiguous), and it
is uniform over the classes (cycle samples of one interleaved pair of runs: `dw` 2.0x, `cra` 2.4x, `shs` 1.7x, `u_s` 2.6x fewer). This is the largest lever left on both designs and it is the one that needs a profile (training run with representative
plusargs). A fully static form would have to know which clusters are dirty in the steady state, which section 3 shows differs per design.

## 4. What is left

* The brief's target (C906/E906 below 1.0x at the four-state default) is met only with the profile (C906 0.96x, E906 1.11x). Without it both stay front-end bound by layout: 1.67x / 1.49x steady state.
* If a profile is allowed for the benchmark harness (not for the default `--binary` flow), `rtlmeter_carc.py` could run the 3-step build for the designs that are over the code-size rule (C906, E906, BlackParrot, EH2); the
  existing switches are all that is needed (no generator change), and the profile is deterministic (same profile + same source = same binary).
* Static candidates not tried: restructure the marks so that no conditional is in the common path (v9-xsplit); a find-first-set dirty walk (v8-xlayout measured the table form neutral).

## 5. Verification

No generator, runtime or test change is committed (experiment switches reverted), so fmt/clippy/xspec/`CARC_XB_CHECK` were not run (nothing to gate). Builds: 2 carcilator binaries, 15 harness builds of C906 / E906 /
E902 / EL2 (1-2.3 min each), 0 regressions run.

## 6. v9-dwffs: find-first-set (table) dirty walk, landed for designs above 3 072 clusters (C906 -9 % cycles, no profile)

Base 76582e98, C906/E906/E902/EL2/BP1x1 harness builds (`tools/bench/v9hot/gen.py`), CPU 11 (27 idle), min of 5 interleaved runs, stdout md5 identical to the base build in every row.
`CARC_NO_DW_FFS=1` (generation time) keeps the bit-test sweep; `CARC_DW_FFS_MIN=<n>` sets the cluster count above which the walk is the table (default 3 072, the `gate_cluster_budget` size).

| cycles G (min) | base | table walk everywhere (`CARC_DISPATCH_TABLE=1`) | table, density-gated sweep (popcount >= 16, bodies out of line) |
|---|---:|---:|---:|
| C906 memcpy 300 | 10.85-11.00 | **9.74-9.76 (-10 %)** | 10.20 (-6 %) |
| C906 cmark 1 (landed default) | 19.74 | 18.48 (-6.4 %) | |
| E906 memcpy 300 | 9.21-9.27 | 9.36-9.46 (+2 %) | 9.67 (+5 %) |
| E902 cmark 2 | 9.82-9.91 | 10.14-10.20 (+3 %) | 9.96 (+1 %) |
| EL2 dhry 1500 | 12.95-13.03 | 14.10-14.17 (+9 %) | 13.56 (+4.7 %) |
| BP 1x1 cmark 1 | 32.58 | 31.82 (-2.3 %) | 32.66 |

* Experiment 1, the table walk (`trailing_zeros`, one indirect call through a table of out-of-line cluster functions, `s.dm[w]` re-read after each cluster so a mark into a later bit is still seen in order): C906 `ic_cache_fill_sys` 38 -> 23.4 per 1000 instructions, branch misses 0.030 -> 0.023 G (N=100), instructions +1.4 %. The `match` form (jump table into inlined arms) is not better than the base (C906 11.18 G): the win is the out-of-line, separately aligned cluster functions plus never touching a clean cluster's code.
* The run-time density check (the brief's first choice) is **negative**: C906 has dense words as well (the table is better there than the sweep, 9.74 against 10.20 with the check), EH1 hiperf and EL2 too (table 14.1 against 13.0), so the population of a word does not tell them apart; the footprint does. The check also needs a software popcount (no `popcnt` in the generic x86-64 target: +2 % instructions on E902), and keeping the inlined bodies for the sweep (a second copy of the text, `dc<N>i`) still left EL2 +4.7 %, E906 +5 %, E902 +1 %. Dropped.
* The rule that stays is by size: more than 3 072 clusters (C906 3 255; E906 2 326, BP1x1 1 781, Vortex mini 1 340, EL2 1 223, E902 900 keep the sweep, their generated source is byte-identical to the base: md5 of all crate sources equal for E902 and EL2). Cluster *source* bytes are no guide (BP's 1.3 MB of `dw` text is 7 MB of source, E906's 1.1 MB is 11 MB). `dw` text against the 1 MB L2: C906 1.87 MB, BP 1.30, E906 1.14, EL2 0.59, E902 0.46.
* Not covered: designs above 3 072 clusters that were not measured here (OpenTitan 11 564 clusters was neutral with the table in v9-bigdw: tests 1.2 % faster; Vortex, BP 4x4, NVDLA unmeasured). `CARC_NO_DW_FFS=1` restores them.
* After the table, C906's remaining beyond-L2 fills are 42 % cluster bodies (`dc<N>`), 6 % `shc`, 6 % `crun`, 5.5 % `shs`, 3 % `dw`: the executed lines inside the clusters are scattered, the PGO gain (-43 %) is the block layout inside every function, which the walk shape cannot give. E906 is not helped (words dense, code 1.14 MB).
* Gates: `static_path` dirty_word tests (new form 3 = the table walk by size) pass; xspec with `CARC_XB_CHECK=1`: 237 pass, the one that asserted "no table above 3 072 clusters" (`dirty_words_test_their_bits_at_every_design_size`) updated to assert the table by default and the bit tests with `CARC_NO_DW_FFS=1` (native == interpreter in both), passes; fmt + clippy -D warnings clean.
* Not tried (stopped after the negative density result): branch-free marks (the clusters already use `wrapping_neg` masks for scalar outputs, `xl` hints on the unknown path), a contiguous-section emission of the cluster functions.
