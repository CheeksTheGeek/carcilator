# v9-xslow: the cost of one slow run on persistent X (BlackParrot 1x1, LRM default)

Lane v9-xslow (2026-11-13), branch `lane/v9-xslow` from 5cca1986 (= integ/v84). CPUs 2-3,18-19, scratch `/mnt/ssd/carc-lanes/v9-xslow`. Host load 25+ all lane: **every figure is a count**
(`instructions:u`, `branch-misses:u`; AMD IBS op samples for shares, scaled to the perf instruction total). Workload: RTLMeter BlackParrot 1x1 `cmark +iterations=1` and `dhry +iterations=200`.
Model: one generator output (`CARC_GEN_ONLY=1` harness run, `NATIVE_ONLY=1 RTLMETER_COMPAT=0`), free `cargo build -p n_top` rebuilds with line tables, `CARC_NO_HUGE_TEXT=1`.

## 0. Base

| | instructions:u | branch misses |
|---|---:|---:|
| cmark 1 it., base 5cca1986 | 85.946 G | 684 M |
| dhry 200 it., base | 34.112 G | 311 M |
| Verilator (v9-bp4s) cmark / dhry | 40.586 G / 17.268 G | |

(2.12x / 1.98x of Verilator.) `CARC_XCL_STATS` run (`CARC_RT_STATS=1`): 1 045 clusters with a guarded slow sequence, 99.9 M fast runs, **87.6 M slow runs**; the 40 clusters with the most slow runs
are 26.5 M of them and have **zero fast runs** (every run is slow: the fast branch of those is dead code at run time).

## 1. Anatomy of one slow run

IBS op samples (`perf record -a -C 2 -e ibs_op/cnt_ctl=1/ -c 40000`, 585 k samples) classified by the outermost symbol, the inlined frames and the generated source text at the frame column
(`tools/bench/perf_symb.py` + the classifier `anat.py` of the lane scratch, same idea as `perf_dcsplit.py`). Outer classes (G instructions): `dc<N>_x` 26.7, `dw` (dirty walk with the clusters
inlined) 23.7, `u_s` 8.1, `crun`/`ccm` 5.0, `dc` 3.4, `u_f` 2.9, other (kernel, rt, libc, static_eval) 14.7.

`dc<N>_x` = **26.7 G = 305 instructions per slow run** over the 87.6 M slow runs (the 40 hottest: 279 per run). Per slow run of the 40 hottest clusters (26.5 M runs):

| item | instr / slow run | share of `dc_x` | what a minimal slow run needs |
|---|---:|---:|---|
| unit bodies, planes (`_qn`; both planes are computed together by the `Qn` methods, so value and unknown plane cannot be split by inline frame; a `Qn` op does 2 loads, 2 ops, 2 stores per limb pair: about half and half) | 104.0 | 37 % | the work itself |
| unit bodies, fast arm (`_f`, inlined) + unit entry wrappers | 22.7 | 8 % | the work itself |
| X-present bitmap maintenance (`_qx`: `plane_nz` of the written variable, `xbp`) | 38.4 | 14 % | one test per variable written in the run, none where the plane provably stays non-zero |
| frame: 6 pushes, `sub rsp`, zero-init and spills of the `ox` snapshots, flag zero-init | 32.1 | 11.5 % | nothing |
| unknown-plane compare `xne` (+ the flag `f<g> \|=`, flag pack, `xo`/`cx` tests) | 30.8 + 8.6 + 4.5 + 3.1 + 2.8 | 18 % | one compare per output word that can change |
| unknown-plane snapshot `xld` (volatile loads, stored to the stack: 2 instructions per word) | 24.2 | 8.7 % | none if the change is detected where the plane is stored |
| input X test of a run (`xbw`), misc | 3.5 | 1 % | |
| total `dc_x` | 278.6 | | |

Caller side of the same 40 clusters (`dc<N>` / the walk): 3.8 instructions per slow run (the guard `xl(cx[g] != 0)`, the call, the flag unpack); the value-plane snapshots and compares of the caller
are the same as on the fast branch. `u_s` bodies (units that are not plane-closed): 92.6 instructions per slow run of all 87.6 M (8.1 G); they are called from `dc_x`, not attributable per cluster.

The 14 hottest `dc_x` of the profile are the `v` wire arrays of the `bsg_encode_one_hot` priority encoders (clz): one 1 024-bit variable (`[u64; 16]` planes), twelve units that each `qput_pl` a 3-4
bit slice into it. There the snapshot/compare of the output is 16 volatile loads + 16 stores + 16 compares to learn whether twelve narrow slice stores changed the unknown plane, and `plane_nz`
scans the 16 limbs again for the bitmap bit.

Largest overhead item: **output unknown-plane change detection** (`xld` + `xne` + flags + the frame share of the `ox` zero-init) = 65-75 instructions of 279 (25 %); next the bitmap maintenance (14 %).
