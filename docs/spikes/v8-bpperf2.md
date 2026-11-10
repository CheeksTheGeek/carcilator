# v8-bpperf2: BlackParrot 1x1 and Vortex:mini sgemm against Verilator (two-state), second pass

Lane v8-bpperf2, 2026-11-10, branch `lane/v8-bpperf2` from integ/v67 f56dbd8d. CPUs 16-23, everything under
`/mnt/ssd/carc-lanes/v8-bpperf2`. Two builds each of BlackParrot:1x1 and Vortex:mini (base, final); everything else on gen-only
runs (`CARC_GEN_ONLY=1`, 17 s for BlackParrot) or on VeeR-EL2:default (22 s build) as the reducer.

## 0. Result

**Neither target is reached** (BlackParrot <= 21 s, Vortex sgemm <= 22 s; Verilator 23.3 s and 24.1 s). The generic changes that
landed are worth 0 to 2 % on these two designs, which is inside the run-to-run noise of this host (other lanes keep the load
average at 25-39 on 32 CPUs: the same binary measured 94.5 G and 108.2 G cycles on two occasions). The profile is flat; the remaining
gap is the code the generator emits per step and per unit, not a construct that can be tuned away (section 2).

**The big-design numbers below were measured on the build made before the last commit** (`6a8f737e`, which hoisted every constant
step; `ee891a07` then restricted the hoist to constants of 1024 bits and more after VeeR-EL2 dhry showed +6.2 % instructions with it).
BlackParrot and Vortex were already at their two-build cap, so the final commit was not rebuilt on them: it hoists 6 steps on
BlackParrot (was 207) and none on Vortex (was 1 216), checked with `CARC_GEN_ONLY=1`; VeeR-EL2 with the final commit has the base
instruction count (44.80 G against 44.75 G). A confirming BlackParrot (72 s) and Vortex (27 s) build is the first thing to do with a
cap exception.

Measured, `perf stat` on one pinned CPU, interleaved runs, minimum of N (instructions are the reliable column; cycles move +-5 %):

| | BlackParrot 1x1 dhry (1000 it) base | final | Verilator | Vortex sgemm (1 it, min of 8) base | final | Verilator |
|---|---:|---:|---:|---:|---:|---:|
| instructions:u G | 33.02 | 32.72 (-0.9 %) | 29.67 | 69.8 | 70.4 (+0.8 %) | 83.5 |
| cycles:u G (min) | 14.0 | 14.1 (+1 %, noise) | 12.5 | 33.0 | 32.5 (-1.5 %) | 34.6 |
| branch misses M | 52.0 | 53.6 | 23.5 | 147.3 | 145.7 (-1 %) | 57.4 |
| .text size (`size`) | 7.714 MB | 7.698 MB | 1.7 MB | 2.947 MB | 2.953 MB | 1.683 MB |
| build wall, user s | 93 s, 220 s | 72 s, 159 s | n/a | 21 s, 50 s | 26 s, 57 s | n/a |
| harness CPU s (one run, loaded host) | 57.2 | 37.6 | 38.2 / 29.5 | 39.5 | 29.6 | 41.3 / 27.9 |

The last row is not a comparison: each pair ran back to back at a different host load (the Verilator column of the same run
moved 38.2 -> 29.5 s and 41.3 -> 27.9 s), so only the ratio inside a pair means anything: BlackParrot 1.50 -> 1.27, Vortex 0.96 ->
1.06, both inside the spread of the Verilator run itself. Stdout: BlackParrot dhry `post-hook ok; stdout differs from Verilator`
(the known comb-NBA divergence of docs/divergences.md, same verdict as the v66 run), Vortex sgemm `post-hook ok; stdout identical
from Verilator`, as in /mnt/bulk/carc-scratch-ia/integ-v66/rm.jsonl.

## 1. Where the two designs lose (profile first)

### 1.1 Vortex:mini sgemm (not profiled by the previous lane)

Top-down (`perf stat -M PipelineL1,PipelineL2`, 1 iteration, same host load):

| | ours | Verilator |
|---|---:|---:|
| retiring | 28.4 % | 35.5 % |
| frontend bound (latency / bandwidth) | 46.1 % (31.6 / 14.5) | 45.2 % (25.5 / 19.7) |
| bad speculation | 4.8 % | 0.9 % |
| backend bound | 10.3 % | 8.8 % |
| SMT contention (host load) | 10.4 % | 9.5 % |

Both are front-end bound by the same amount; ours executes 16 % fewer instructions (209 G against 250 G over the whole 3-iteration
run) at about the same cycles (120 G against 121 G; on the 1-iteration run in section 0 ours is 6 % below Verilator's cycle count, while
the harness' quiet-host CPU seconds of the v66 run were 25.9 against 24.1: the pinned-core cycle counts are inflated by the
SMT neighbours' load, which does not hit the two binaries equally). The cycle gap is mispredicts: 548 M branch misses against 218 M (x2.5), ex_ret_brn_misp 205 M against 69 M, 4.4 % of
the slots. L1i misses are fewer than Verilator's (242 M against 586 M), iTLB misses 14x more (25.5 M against 1.8 M, not a stall:
the previous lane's huge-page experiment moved them without moving cycles).

Where (`perf record`, 61 k samples): comb clusters `dc*` 50.4 % of cycles, clocked arms `crun0/1/2` 19.8 % (crun0 alone 9.3 %),
libc 9.0 %, kernel + dynamic processes 8 %, `static_eval` 3.0 %, `ccm` 2.0 %, `dirty_scan` 1.9 %. Branch misses: `dc` 44 %, `crun`
34 %, libc 10 %, `ccm` 4.8 %. Inside `crun0` the samples are spread over its whole 140 KB body (the hottest offset has 3 % of them):
the arms are one wrapper per clocked unit (snapshot of the outputs, call, compare, mark), so the mispredicts are the data-dependent
"did this output change" branches of a hundred units per arm, not one dispatch.

The libc share was `bcmp`: LBR call counts (`perf record -j any_call`) put 150 k `crun0/1/2 -> bcmp@plt` calls, 10 k from
`static_eval`, 10 k from each of `dc392`, `dc488` and others, all comparing 40-80 byte values.

### 1.2 BlackParrot 1x1 (additions to v8-bpperf)

LBR call census (900 k branch-stack call entries): `dc*` 411 k entries, unit functions `u0_*` 81 k, `bcmp@plt` 64 k (static_eval 22.7 k,
`crun1` 8.6 k, `crun12` 7 k, the two HardFloat clusters 4.3 k), a `LocalKey::with` for the pending-unique test 34 k + 32 k, `Vec::drain`
17.5 k. libc was 3.5 % of the instructions and 5 % of the cycles. The generated text is 49 787 cluster steps, only 300 of them whole-variable
copies (so wire-copy chains are not the bulk, although one cluster, `dc1377`, is made of them for a 368-bit bundle: `copy_forwards`
refuses copies of more than 64 bits and of unequal types, 351 and 1 637 such units).

### 1.3 Knobs tried on VeeR-EL2:default (reducer), min of 4 interleaved runs of `+iterations=2000`

| variant | instr G | cycles G | branch misses M | .text |
|---|---:|---:|---:|---:|
| base | 44.75 | 15.14 | 25.8 | 2.744 MB |
| `CARC_NO_ANY_SKIP=1` (branch-free cluster end) | 45.86 (+2.5 %) | 16.01 | 23.5 (-9 %) | 2.737 MB |
| `CARC_NO_UNIT_ANY=1` (per-output marks in unit wrappers) | 44.75 | 15.46 | 27.7 | 2.744 MB |
| `CARGO_PROFILE_RELEASE_OPT_LEVEL=s` | 54.60 (+22 %) | 18.28 | 21.6 | 2.587 MB |
| `CARGO_PROFILE_RELEASE_OPT_LEVEL=3` | 44.23 (-1.2 %) | 14.82 (-2 %) | 25.7 | 2.770 MB |
| `RUSTFLAGS=-C target-cpu=x86-64-v3` | 44.04 (-1.6 %) | 14.86 (-1.8 %) | 24.0 | 2.746 MB |

None is worth a default (x86-64-v3 is also not portable; -O3 raises the build time of the huge designs). Cycle differences below
about 3 % are noise here.

## 2. Changes (all general, none design-specific)

| commit | change | effect |
|---|---|---|
| `f60e0e80` | `warns_pending()` reads a const-init `Cell<bool>` mirror of "a `unique` report is pending", not `WARNS.with(|w| !w.borrow().is_empty())` (the Vec's thread-local owns a destructor, so every access was an out-of-line `LocalKey::with`, in 124 unit prologues) | 66 k calls of a 900 k-call sample gone |
| `910a591d` (1) | `a != b` on a value of more than 128 bits (a `[u64; N]`, whose `!=` is libc `bcmp`) is `track::ne_all` inline in the clocked unit wrappers, NBA commits, input and notify previous-value compares; `ne_bytes` inlines up to 128 bytes (was 64) | Vortex libc 9.0 % -> 0.9 % of cycles, branch misses -1 %, instructions +0.8 %, cycles -1.5 % (min of 8) |
| `910a591d` (2) | the NBA array queue commits with an index loop and `clear()` instead of `Vec::drain` | 17.5 k calls of the BlackParrot sample |
| `910a591d`, `ee891a07` (3) | constant steps (a pure continuous assignment that reads nothing, whose variable has no other writer: no clocked, dynamic, forced or public one) of 1024 bits and more leave the steady-state clusters; they still run in the settle and in the first evaluation (`CARC_NO_HOIST_CONST=1` keeps them). Below 1024 bits it loses: the constant is a local of its readers' cluster and LLVM folds it into them, a field is read back from memory (VeeR-EL2 dhry, every constant hoisted: instructions +6.2 %, cycles +6 %; the 32 of 256 bits and more: +0.8 %) | BlackParrot: the 4097-bit HardFloat constants of `dc1017/1023/1100` (rewritten, snapshotted and compared as 513 bytes at every cluster run) are gone from the clusters; the all-constant variant hoisted 207 BlackParrot and 1 216 Vortex steps (Vortex measured +0.8 % instructions with it and the compare change together; not separated, no third build) |
| `9a4f1c61` | `tools/bench/rtlmeter_carc.py`: `SKIP_REF=1` does not run the reference Verilator beside ours | tooling |

Tests: `layout::constant_steps_leave_the_clusters` (a 4097-bit constant in two partial assigns hoisted, a variable with a clocked second
writer and a scalar constant keep their steps, native == interpreter; red with `CARC_NO_HOIST_CONST=1`), `track::ne_range_equals_the_slice_compare_for_every_range` now
covers 0..=144 bytes (the inline path up to 128 and the slice path above it), the `static_path` queue census counts the indexed
commit.

## 3. Why the rest is not reachable by a general tweak

* Instructions: BlackParrot executes 12 % more than Verilator, Vortex 16 % fewer; BlackParrot's extra is the change detection and
  marking around 130 clusters (4 160 steps) per evaluation of 1 655, 35 % of the cluster runs changing nothing (v8-bp3).
* Cycles: both designs are about 46 % front-end bound, as Verilator is; the difference is 2.5-3.5x the branch misses, which come
  from many data-dependent change branches spread over 1.5 MB of cluster code and 0.9 MB of clocked arms, none above 3 % of the misses.
* The only tools that moved cycles by more than noise are the layout ones (BOLT, opt-in, -5.7 %, a second build in disguise).

What would still help, in order: (1) per-step smaller clusters or step-level skipping for the 35 % of cluster runs that change
nothing; (2) forwarding copies of more than 64 bits and of struct/vector pairs of equal width in `carc-schedule/src/fwd.rs`
(1 988 units in BlackParrot, one cluster `dc1377` is made of them); (3) a table dispatch for `dirty_scan` (1.9 % of Vortex);
(4) an in-flow profile-guided layout stage if the user accepts a second pass.

## 4. Checks (final commit `ee891a07`)

* VeeR-EL2:default dhry (final binary, one run): stdout identical to Verilator, post-hook ok, 53.6 s against Verilator 74.9 s in
  the same loaded run (0.72; v66: 35.0 / 49.9 = 0.70); instructions with the final commit 44.80 G against 44.75 G for the base
  (`+iterations=2000`, `perf stat`). OpenTitan:default hello (one run): stdout identical, post-hook ok, 1.86 s (v66: 1.9 s).
* `cargo fmt --all --check` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit
  --exclude carc-sched --all-targets --release -- -D warnings` clean; `cargo test --release -p carc-codegen-native -p
  carcilator-rt` 638 passed, 0 failed.
* Scheduling-filter regress (401 tests, `-j 6`) against `docs/regress-status-v2.tsv` / `-native.tsv`: interpreter 271 pass,
  interpreter with `CARC_COMB_NBA_BLOCKING=1` 271 pass, native 286 pass, native with `CARC_COMB_NBA_BLOCKING=1` 286 pass; default and
  compat rows identical in each engine; fail->pass 6 / 5, pass->fail 2 in every run: `t_assert_always_unbounded` and `t_wait_order`,
  which also fail in the interpreter (which this lane does not touch) and fail on the previous lane's base the same way (v8-fsva
  per-attempt assertion semantics, supported `wait_order` of docs/divergences.md).
