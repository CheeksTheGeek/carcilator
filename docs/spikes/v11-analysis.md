# v11 analysis: where the remaining losses to two-state Verilator come from (measured, 2026-11-20/21)

Every number here is measured (`perf stat` / `perf record`, `instructions:u` / `cycles:u`, pinned CPU, min of 3 unless noted).
Training of self-profile and tiered builds is always on `hello`. Ratios are ours / Verilator (below 1.0: we are faster).

## 1. Correctness bug found on the way (fixed, 3806f521)

Since v10-xcnt every `CARC_TIERS=auto` build (and its plain fallback) was wrong: the recorder's counter at the head of the guarded slow
sequence made `free_locals` treat `cfg`/`carc_xres` as free locals, so no slow sequence went out of line, and the inline form never set `xf`
(the any-changed condition leaves out the flags `xf` stands for). Vortex saxpy: dcache bank X write-enable at t=75; E203/E902/C906 training
check failures. The inline form now merges fresh flags and sets `xf` (`inline_slow_with_xf`).

## 2. LRM `always @*` cost (fixed, 7075827b, c9ce331f)

E203 at the LRM default ran 3.75x slower (dhry 627 G cycles vs 167 G with `--legacy-star-init`): `always @*` became a change-event process,
`traceunroll` unrolled its constant loops, a module loop counter several blocks share (`integer j`) became write-only, lost its
private-temporary status, and a ProceduralShared conflict took 8257 of 19118 units dynamic. Fix: the unread-private rule also covers
comb-like writers. E203 at the LRM default now 0.81 / 0.96.

## 3. Scoreboard (main c9ce331f, default build): `docs/bench/rtlmeter-2026-11-20.md`

Losses: Vortex 1.38-1.50, BlackParrot 1.24-1.48, EH1 dhry 1.18 / cmark_iccm 1.07, EH2 dhry_mt 1.11, Servant 1.03-1.11, C906 memcpy 1.02,
NVDLA gnet 2.44 (v10-big). Everything else wins (OpenTitan 0.19-0.32 etc.).

## 4. Vortex mini saxpy (tiered twin, 94-95 G vs Verilator 80 G)

| counter | ours / Verilator |
|---|---:|
| instructions | **0.88** |
| L1i misses | 0.77 |
| L2 instruction-fetch misses (`l2_cache_req_stat.ic_fill_miss`) | **138x** (1.46 G vs 0.011 G) |
| branch mispredicts | 3.8x |

Top-down: frontend latency 22.5 % vs 10.9 %. The L2 misses are in the tier-S walker twins `dw*_t` (executed 500 KB of 1.47 MB; the two-state
build executes 455 KB). Rejected, all exact, all measured: BOLT on top of PGO (+2-4 %), shared four-state bodies after the tier rewrite
(0 / +2 %), X region "all cold" (+34 %, demotion churn), X region from the final window (+22 %). Vortex's X region is 4666 of 10901
variables, almost all data payloads of unreset pipeline / skid / cache buffers.

## 5. EH1 (VeeR-EH1 default)

| dhry | G cycles | G instructions |
|---|---:|---:|
| ours, default four-state | 261.3 | 776 |
| ours, tiered dual | 237.9 | 744 |
| **ours, two-state (`--two-state`)** | **226.8** | **697** |
| Verilator two-state | 225.1 | 655 |

Our two-state build ties Verilator on dhry and wins cmark_iccm (0.96) and cmark (0.66): the four-state cost is the EH1 loss (+15 %),
the tiered build removes 9 points of it.

* Change detection (region snapshot + SIMD compare, `track::diff`) is 16.6 % of instructions (`pcmpeqb`+`pmovmskb`) plus snapshot
  loads, but it pays: setting every comb mark without the compare (exact, readers are pure) is **+9 % cycles / +14 % instructions**.
  Profile-driven unconditional clusters: -2.5 % (hello or dhry profile alike); static estimate: **+43 %**. Unconditional + no compare for
  the readers dirty >= 95 % of passes: -1..-3 %. None is the lever (measurement switches reverted).
* `hello` does not represent `dhry` on EH1: 289 of 1083 clusters are on opposite sides of 50 % dirty (cluster 276: 90 % in hello, 0 % in
  dhry).
* Per cluster: one pass over the profiled clusters costs 81 k instructions; we spend 53 k/cycle in clusters (the heavy ones run every
  cycle). The costliest cluster (ifu aligner bit gathering, 1072 instructions/run) is the same linear code Verilator emits.
* Machine code of the fast path: four-state 1174 KB vs two-state 659 KB (1.78x; clocked arms 334 vs 126 KB). Tier S: clocked twins
  111 KB (fixed), comb twins `dw_t`+`dc_t` 800 KB vs 474 KB (1.69x).
* EH1's X region (hello): gated clocks (`rvclkhdr` `l1clk`, `bht_bank.clk` x128, `ic_way*_tagvalid_dup.clk` x320, clock-gate `en`/`TE`),
  DCCM `ram_core`, store-buffer data.

## 6. Servant (qerv)

Default 1.10-1.12 (646 G vs 517 G instructions). Profile: `dw0` 36 %, `crun0` 17 %, kernel `run_inner` 11 %, X slow paths ~15 %
(`dc_x`, `xflip`, `_s`). Opcodes: SIMD compares 15.5 %, snapshot loads 11.6 %. Tiered dual is 2 % worse than default (region miss: ALU
wires X in cmark, not in hello, v10-mixform).

## 7. Conclusion

The common cause of the remaining losses is the size and cost of the four-state fast path (EH1 1.78x code, Vortex/BlackParrot L2-bound
on it), not the logic code (our two-state build ties or beats Verilator on EH1) and not change detection (it pays).
