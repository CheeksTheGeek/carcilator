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

## 2. The change: unknown-plane change flags in the planes-only bodies (`xq.rs` `_qc`, `qp::qput_plc`)

Candidates by the numbers: output change detection (xld + xne + flags, 65-75 of 279 instructions per slow run) is the largest overhead item, so (a)/(b) of the brief were weighed against it.
(b) steady-X compares are not cheaper than the compare that exists (one load, one compare, per word); (c) slow-arm sharing: the frame is 11 % and clusters do not share inputs; (d) word-sparse: the
real shape of the hot clusters is a 1 024-bit plane that twelve units each write 3-4 bits of, so **detecting the change where the plane is stored** removes the whole snapshot and compare.

**Rule (default on, `CARC_NO_XCHG=1` at generation time off).** A plane-closed unit whose body stores a part of a wide plane through one `qput_pl` gets a copy `<unit>_qc` that returns whether the store
changed the unknown plane (`qput_plc`: a limb of the unknown plane differs before and after). In the guarded slow sequence of a cluster, an output whose every writing step is one such unit
(`stat.rs`, `xchg`: epilogue/clean outputs, all writing steps single-unit dual units with a `_qc`) is not snapshotted at the entry and not compared at the exit: the run adds `cu<var> |= u_qc(s)`
and the exit sets the group flag from `cu<var>`; the fast arm of a run (inputs known) flags the variable when its X-present bit is set (it clears the plane). LRM: this is only change detection of
stored bits; the planes written are the same. The flags over a run are a superset of the change (a later unit may restore what an earlier one changed: a flag only wakes readers that recompute),
never a subset: every store of the sequence is flagged and a variable with any other writer keeps the snapshot.

Reducers (`tests/xspec.rs`, `tests/sv/xspec_xchg.sv`: eight stages of eight `always @*` bit stores into a 256-bit variable whose other bits stay X, driven by a pattern that moves X in and out
leaving every value plane 0): `units_of_a_slow_run_flag_the_change_of_the_unknown_plane_they_store` (native equals the interpreter with `CARC_XB_CHECK=1`; the source holds `_qc`; none with
`CARC_NO_XCHG=1`), `the_unsound_variants_fail_the_change_flag_reducer` (**red** with `CARC_XCHG_UNSAFE=nochg`: the readers are not woken). The fast-arm flag (`CARC_XCHG_UNSAFE=nof`) is reached only
when a cluster is slow for another reason while no input of one run holds X and the run's output still does; no reducer this small reached that shape (three tries), so its text is checked in
`xq::tests::the_fast_arm_of_a_run_flags_a_variable_whose_bit_is_set` and the claim "red with `nof`" is **not** made.

## 3. Measurements (instructions:u, one run each, deterministic to 5 digits; BlackParrot stdout identical to the base)

| design / test | base 5cca1986 | this lane | change | Verilator | ratio base -> lane |
|---|---:|---:|---:|---:|---|
| BlackParrot cmark 1 it. | 85.946 G | **85.159 G** | -0.92 % | 40.586 G | 2.118x -> **2.098x** |
| BlackParrot cmark, branch misses | 684 M | 555 M | -19 % | 19.5 M | |
| BlackParrot dhry 200 it. | 34.112 G | **33.973 G** | -0.41 % | 17.268 G | 1.975x -> 1.967x |
| BlackParrot dhry, branch misses | 311 M | 269 M | -14 % | 10.2 M | |
| XuanTie-E902 cmark 2 it. | 31.606 G | 31.648 G | +0.13 % | | |
| VeeR-EH1 asic dhry | 5.4291 G | 5.4367 G | +0.14 % | | |
| VeeR-EL2 dhry 30 it. (TRST testbench) | 2.3871 G | 2.3889 G | +0.07 % | | |

**The three small designs are 0.07-0.14 % worse, and the E902 figure is not the rule's doing**: a control that emits the `_qc` copies but converts no cluster (`CARC_XCHG_NOCONV`, since removed;
and a build with the unused copies dropped from the text) is +0.11-0.13 % too, and the run with the rule (276 converted sites) is only 3 M instructions above it; the cause is the shifted module and
crate partition of the generated text (the sources differ by 387 bytes and the module boundaries). Stdout of E902, EH1 and EL2 equals the base's (md5). Cycles of E902: equal within noise.

## 4. Experiments (BlackParrot cmark 1 it., instructions)

| variant | instructions | verdict |
|---|---:|---|
| base | 85.946 G | |
| **`qput_pl` stores only (this lane)** | **85.159 G** | lands |
| flags for every store, whole and `set_slice` too (x3) | 86.529 G (+0.7 %) | **negative**: the compare at a narrow store costs more than the snapshot and the compare |
| the same for variables with one writer only (x4) | 86.439 G (+0.6 %) | negative |
| only planes of 16 limbs, 8 writers, plus an arm for runs with X-free outputs that sets the flag from the bit (x6) | 85.973 G (+0.03 %) | negative: loses the gain |
| all `qput_pl` stores plus that arm (x7) | 86.222 G (+0.3 %) | negative: the duplicated run costs more than the flags |
| upper bound: no unknown-plane snapshot or compare at all (unsound, text edit) | not obtained: the run did not finish | |

## 5. What is left

Per slow run (279 instructions) the planes bodies are 104, the bitmap maintenance 38, the frame 32 and the rest of the change detection of the narrow outputs about 50; the narrow outputs are the part
this rule does not touch, because the compare at the store is dearer than the snapshot there (x3). The next candidates are the frame (the spill of 17 `ox` locals of a cluster with many outputs) and
the `plane_nz` scans of the maintenance of wide planes (skipped when the change flag is clear: exact, not done).
