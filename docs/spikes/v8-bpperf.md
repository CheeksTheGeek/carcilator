# v8-bpperf: where BlackParrot 1x1 loses to Verilator, and what was fixed

Lane v8-bpperf, 2026-11-09, branch `lane/v8-bpperf` from integ/v66 4f2685d2. CPUs 24-27, everything under
`/mnt/ssd/carc-lanes/v8-bpperf`. Counters: `perf stat`, one pinned CPU, min of 3, `+iterations=1000` (about 185 k simulated
cycles) unless stated; Verilator is RTLMeter's `Vsim` of the same test. Instructions repeat to well under 1 %; cycles move with
the neighbours. Two BlackParrot builds were made (base `bp0`, final `bp1`); `bpgen` was a `CARC_GEN_ONLY=1` census run, not a
build. Stdout reference check: `/mnt/bulk/carc-scratch-ia/integ-v65/rm` does not exist on this host, so "same diff as v65" could
not be compared; base and final print the same stdout (only the `- ` timing lines differ).

## 0. Result

The target (BlackParrot <= 20 s, below Verilator's 22.9 s) is **not reached**; this lane found no single dominant cause, as
v8-bp3 did. Gap decomposition and the three small fixes that landed are below. Final: **34.69 s -> 32.98 s** (-4.9 %), Verilator
23.3 s (ratio 1.51 -> 1.41). Vortex and XiangShan were not touched.

| BlackParrot 1x1 dhry (`+iterations=1000`) | base (bp0) | final (bp1) | Verilator |
|---|---:|---:|---:|
| instructions G | 35.428 | **33.267 (-6.1 %)** | 29.673 |
| cycles G (min of 3) | 14.797 | **14.336 (-3.1 %)** | 10.232 |
| branch misses M | 54.4 | 57.5 | 15.3 |
| L1d demand fills M | 216.8 | 223.5 | 46.9 |
| full run (15000 it), harness CPU s | 34.69 | **32.98** | 23.33 (23.07 in the first run) |
| same, after `tools/bench/bolt.sh` (opt-in) | | 31.54 (pinned run: 32.48 -> 31.54) | |

## 1. Profile (base binary)

### 1.1 Top-down (`perf stat -M PipelineL1,PipelineL2`, 300 iterations)

| | ours | Verilator | cycles gap (G) |
|---|---:|---:|---:|
| retiring | 39.6 % | 48.4 % | +0.58 (22.7 G ops against 19.3 G) |
| frontend bound, latency | 20.5 % | 11.7 % | **+1.18** |
| frontend bound, bandwidth | 22.5 % | 24.0 % | +0.56 |
| bad speculation | 6.8 % | 1.5 % | +0.55 |
| backend bound | 10.0 % (memory 8.0) | 14.0 % (memory 11.6) | 0 |

Total 9.56 G against 6.63 G cycles. **The gap is the front end (59 %) and mispredicts (19 %), not data stalls**: the backend is
less busy than Verilator's. The earlier "4x L1d fills" is real but does not stall the core.

Counters (300 iterations): iTLB misses 8-14 M against 27 k; `ic_cache_fill_sys` (code from L3 or memory) 36-43 M against 3 M;
`ic_cache_fill_l2` 1.45 G for both; branch misses 36 M against 12 M; instructions 22.09 G against 19.88 G (1.19x on the 1000
iteration run: 35.4 G against 29.7 G).

### 1.2 Where the instructions, cycles and mispredicts are (`perf record`, 500 iterations)

| part | instructions | cycles | branch misses | L1d fills |
|---|---:|---:|---:|---:|
| comb cluster functions `dc*` (1655) | 68.3 % | 62.2 % | 55.3 % | 48.3 % |
| clocked arms `crun*` (13 dispatch functions) | 7.5 % | 12.5 % | 19.5 % | 15.9 % |
| clocked commit `ccm*` | 0.9 % | 2.2 % | 9.9 % | 1.6 % |
| libc (memcmp / memcpy) | 4.8 % | 5.1 % | 5.0 % | 7.1 % |
| event kernel + `static_eval` + `flush_warn` (the 22 dynamic units) | 4.4 % | 4.9 % | 1.8 % | 11.8 % |
| dirty-word dispatch `dw*` | 3.6 % | 3.1 % | 2.9 % | 1.3 % |
| unit functions `u0_*`, process bodies | 2.1 % | 1.6 % | 0.5 % | 4.0 % |

The biggest single function is 3.7 % of the instructions; 1141 of 4364 functions run at all in the dhrystone loop (BOLT's count).

### 1.3 Code footprint (the front-end finding)

* `.text` 6.4 MB (8.5 MB with rodata) against Verilator's 1.7 MB: `dc*` 1.56 MB (average 942 B per cluster), `crun*` 0.91 MB in 13
  functions, runtime 1.56 MB.
* Sampled code touches 6374 distinct 64-byte lines (400 KB) spread over 555 4 KB pages: 11 lines per page. The 4 KB pages
  overflow the iTLB (8-14 M misses); the lines overflow the 1 MB L2 together with the data (36-43 M code fetches from L3).
* Taken branches: BOLT's dyno stats on the sample show the straight-line cluster code taking 732 k branches where a profile-guided
  layout takes 330 k (-55 %), and 38.5 k unconditional jumps against 10 k.

### 1.4 Experiments that did not help (do not repeat)

| experiment | result |
|---|---|
| text on 2 MB pages (`LD_PRELOAD` shim, `madvise(MADV_HUGEPAGE)` + `MADV_COLLAPSE`, kernel THP for file text is on) | iTLB misses 8.5 M -> 0.8 M, cycles 9.32 -> 9.30 G (flat): the iTLB is not what stalls |
| `perf record` data-address attribution | not available for user data on this CPU (IBS not wired) |

### 1.5 Constant (input-less) steps in clusters

Census of the base generated source (`bp0`, 52 904 cluster steps): 453 steps (0.9 %) read nothing, in 60 clusters; 36 of them are
wide constant inserts of 2 208 bytes together. They sit in the same 32-step cluster as live logic and are rewritten at every run
of that cluster. The two worst are HardFloat's `lowMask_roundMask.c` (4097 bits = `{1'b1, 4096'b0}`, written by two partial
constant assigns, then arithmetic-shifted by a run-time amount) in `dc1100` and `dc1023`, which were 6 % of all instructions, 70 %
of each in the `w_ins` limb loop. `seqconst.rs` does not fold them because partial writes disqualify a variable ("Not done" in its
doc). Hoisting such steps to the first evaluation, or constant slice facts in seqconst, would also remove the 520-byte snapshot and
513-byte compare that each of these clusters still pays per run. Not done.

### 1.6 Not measured (no third build)

Eval-loop iterations per cycle and comb re-evaluation counts need an instrumented build (`CARC_PROF_CL`); v8-bp3 measured 130
clusters (4 160 steps) per evaluation of 1 655 on the same design and design shape: 724 M cluster runs, 65.5 % changing an
output, and that is unchanged by this lane.

## 2. Changes

| commit | change | effect | switch |
|---|---|---|---|
| `w_ins` / `w_ins_c` aligned fast path (`fast/wide.rs`) | a whole-limb insert from a limb boundary inside the vector is one limb copy loop (LLVM makes it a memset/memcpy for constants), not the generic per-limb shift/mask loop that never folded | reducer `tests/layout.rs::aligned_wide_inserts_equal_the_interpreter` shape (4097-bit constant shifted by a run-time amount): 104.3 M -> 56.8 M instructions, 25.6 M -> 15.7 M cycles, same output; BlackParrot -6.1 % instructions | none |
| `flush_warn` inline test | the call at the start of 100+ hot units was 0.9 % of the instructions | small | none |
| `panic = "abort"` in the generated workspace | no landing pads / cleanup edges | VeeR-EL2 asic text 3.37 -> 2.91 MB, -0.3 % instructions, cycles flat | `CARC_PANIC_UNWIND=1` |
| `CARC_EMIT_RELOCS=1`, `tools/bench/bolt.sh` | opt-in profile-guided layout | below | opt-in |

The `panic` change alters `rt_pool_manifest()`, so the runtime pool (`rtpool`) rebuilds once after this merges.

### BOLT (opt-in, not default)

`CARC_EMIT_RELOCS=1 carcilator --binary ...`, then `tools/bench/bolt.sh MODEL OUT +plusargs` (a 3 s training run with LBR samples,
`perf2bolt`, `llvm-bolt -reorder-blocks=ext-tsp -reorder-functions=cdsort -split-functions`; rustc's LLVM 22.1.6 matches
`/mnt/bulk/toolchains/llvm-22`). Output identical (md5 of stdout). Measured on BlackParrot 1x1 dhry:

| | cycles (1000 it) | iTLB misses | `ic_cache_fill_sys` | full run |
|---|---:|---:|---:|---:|
| bp1 | 14.27 G | 17.6 M | 40.9 M | 32.48 s |
| bp1 + BOLT (relocs, function order) | 13.45 G (-5.7 %) | 2.6 M | 17-22 M | 31.54 s (-2.9 %) |
| bp0 + BOLT (blocks only, no relocs, 300 it) | 8.79 G against 9.40 G (-6.5 %) | 3.2 M | 17-22 M | |

It needs a profile run, so it is a second build in disguise and stays opt-in.

## 3. Why the rest is not reachable by tuning

Cycles 14.3 G against 10.2 G after this lane: front-end latency and bandwidth (code 5x larger and sparse), 3.5x the branch misses
(the `crun`/`ccm` jump tables, `DT[b](s, k)` indirect calls in `dw*`), 12 % more retired ops. The levers that remain, largest
first: (1) code density: smaller code per step (a cluster step averages 160 bytes of text against about 35 for Verilator) and hot/cold
separation of the 74 % of functions the loop never runs; (2) fewer clocked arms entered per cycle (125, v8-compat); (3) constant
steps out of live clusters (1.5); (4) an in-flow PGO/BOLT stage if the user accepts a two-pass build.

## 4. Checks

* `tests/layout.rs::aligned_wide_inserts_equal_the_interpreter`: whole-limb, partial-last-limb and constant 4096-bit inserts,
  native == interpreter (not red first: the fast path preserves behaviour, so it is a guard; the reducer numbers above show the loop
  went away).
* `lib.rs` unit test `emit_relocs_is_opt_in`.
* VeeR-EL2 asic dhry (old binary against new, one run each): 36.56 s -> 35.86 s, stdout identical to Verilator.
  OpenTitan default hello (new binary, one run): 1.85 s against Verilator 11.34 s, stdout identical, post-hook ok.
* BlackParrot stdout: base and final identical; against Verilator only `Picoseconds for one run through Dhrystone` differs, 1750375
  against 1750374 (the known comb-NBA-in-`bsg_dlatch` divergence of docs/divergences.md, `--comb-nba-blocking` closes it).
* Gates on the final tree: `cargo fmt --all` clean, `cargo clippy ... --all-targets --release -- -D warnings` clean,
  `cargo test --release -p carc-codegen-native` 529 passed 0 failed. Scheduling-filter regress (401 tests, `-j 4`): interpreter
  271 pass, native 286 pass, native with `CARC_COMB_NBA_BLOCKING=1` 286 pass (identical rows to the default native run). Against
  `docs/regress-status-v2.tsv` / `-native.tsv`: 0 new failures except `t_assert_always_unbounded` and `t_wait_order`, which fail
  the same way on the base binary 4f2685d2 in both engines (the v8-fsva per-attempt assertion semantics and the supported
  `wait_order` of docs/divergences.md), so they are not from this lane; 5-6 fail->pass.
