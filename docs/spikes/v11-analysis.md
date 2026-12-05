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

## 8. BlackParrot 1x1 (tiered default, e66f94d7)

The tiered flow applies but changes nothing measurable (plain and tiered both 1.24 cmark / 1.48 dhry): the hello recording puts 16886 of
28783 four-state variables (59 %) in the X region and 1534 of 1600 clusters are hot (23 % of the training window's cluster runs slow).
9810 of the 16886 are the per-bit `gather` wires of `bsg_mux_one_hot` (`gather[j] = data_i[j][i] & sel[j]`, `data_o[i] = |gather`):
the crossbars of the core (`fe_lce`/`be_lce` `lce_cmd_fill_xbar`, `fwd_xbar`, `rev_xbar`, 193-200 bits each) and the I/O tile's
`hdr_piso` muxes select X message payloads (a gather is X only where the selected input is X or the select is). The rest: FIFO / memory
data (`data_o`, `data_r`, `mem_1rw_sync`), `unused`, `addr_r`, `read_en_r`.

So BlackParrot and Vortex lose for one reason: unreset payload data flows through muxes and buffers (LRM-correct X, masked by valid
bits downstream), 43-59 % of the variables are X in the training run, and nearly every cluster mixes cold control with hot payload logic,
so tier S cannot make them two-state.

## 9. Our own two-state builds of BlackParrot and Vortex (`--two-state`, same flow)

| BlackParrot 1x1 | ours two-state G cycles / G instr | Verilator | ratio |
|---|---:|---:|---:|
| cmark | 72.1 / 191 | 82.5 / 238 | **0.87** |
| dhry | 72.4 / 192 | 86.4 / 246 | **0.84** |

Stdout identical. So BlackParrot's whole loss (1.24 / 1.48 exact four-state) is the four-state cost: 45-75 % on this design, against
10-15 % on EH1. Our base code beats Verilator here.

Vortex mini in `--two-state` does not run: from t=3335 it floods `VX_scoreboard.sv:270 invalid writeback register` and never ends (a
defect of the two-state mode on this design, not of the four-state default; not investigated). No two-state ceiling for Vortex yet.

## 10. Where BlackParrot's run-time X comes from (dhry, `CARC_XCL_STATS`, plain dual build)

16 % of all cluster runs take the guarded slow path (154 M of 955 M); several heavy clusters never run fast (clusters 1567, 1543, 1207:
~5.5 M slow runs each, 0 fast). The guard variables that fire, weighted by slow runs (sets overlap):

| variable (tile `T.` prefix) | share |
|---|---:|
| `core_minimal.be.calculator.pipe_mem.dcache.data_mem_data_lo` | 5.9 % |
| `be.calculator.pipe_fma.rebox.raw_cast_i` | 5.0 % |
| `dcache.l1_lrsc.load_reserved_index_r` / `_tag_r` | 4.8 % each |
| `be.scheduler.frf_rs1` / `rs2` / `rs3` (FP register file reads) | 4.6 % each |
| `core_lite._lce_fill_header_i` / `_data_i`, `posedge_latch` / `negedge_latch` data | 3.8 % each |
| `core.clints.clints_register.reg_data` | 3.8 % |
| `dcache.ld_data_tv_n` / `_r`, `pipe_long_fwb_pkt` | 2.8-3.8 % |
| `scheduler.ptw.level_r`, `vaddr_r`, `ppn_r`, `partial_vpn`, `tlb_w_entry` | 2.7-2.9 % |
| `scheduler.int_regfile.rs_data_lo` | 2.5 % |

The X is LRM X of state the benchmark never writes (the FP register file of an integer benchmark, the LR/SC reservation, the page
walker without virtual memory, unfilled cache lines, message payloads); the FP pipe and the other readers compute on it every cycle and
their results are dropped. Verilator reads 0 there. The units that read these stay-X values run the generic four-state bodies every time.
The fix that this points at: a cheap exact form for units whose inputs are X in the ways seen here (a fully-X operand makes an arithmetic
result fully X; AND/OR/mux with known controls give the X plane bit by bit), instead of the generic per-operation four-state body.

## 11. Servant (qerv): run-time X sources (cmark, `CARC_XCL_STATS`, plain dual build)

The tiered model stays in tier S the whole run (1 entry, 0 exits, 215 M evaluations in S) and `tt_set` is 0 % of instructions, so the
tiered loss is not demotion churn: 32 % of instructions are four-state work (`dc_x` 13.8 %, `_s`/`_qn`/`_qx` 12.7 %, `xflip` 5.4 %).
51 % of all cluster runs are slow (515 M of 1003 M). The X comes from state SERV leaves without reset or never writes:
`rf_ram_if.rdata0` (register-file RAM read data) 34 %, `csr.mcause3_0` / `mcause31` 21 % each, `csr.mstatus_mie` 17 %, `cpu.lsb` 16 %,
the bit-serial ALU (`alu.cmp_r`, `result_add`, `add_cy`, `rs1_sx`) 11-15 %, `rf_ram.rdata` 13 %.

## 12. The common cause of every remaining loss

BlackParrot (FP register file, LR/SC, page walker, cache data, payloads), Servant (reset-less CSRs, register-file RAM), Vortex (buffer
payloads), EH1 (gated clocks with unset enables, DCCM): LRM X lives in unreset or never-written state, the design computes on it every
cycle (results dropped downstream), Verilator reads 0 there, and our slow paths run for it. Our own two-state builds tie or beat Verilator
where they work (EH1, BlackParrot 0.84-0.87). The work left is the cost of computing exact X on that path.

## 13. What a slow run costs on BlackParrot (instructions inside `dc*_x`, dhry, dual default)

38 788 samples of 279 189 fall in the out-of-line slow sequences. By instruction kind: vector loads/stores (`movdqa`, `movaps`,
`movdqu`, `movups`) 33.1 %, SIMD compare/mask (`pxor`, `por`, `pcmpeq`) 20.6 %, scalar moves 12.4 %, ALU 16.2 %, setcc/cmov 7.2 %,
test/cmp 5.8 %, branches 4.2 %, calls 0.5 %. Over half of a slow run is the entry snapshot of the outputs' unknown planes
(`ox = xld(&s.qx..)`) and the exit compare (`xne(&s.qx.., &ox)`) on BlackParrot's wide payloads (~192-bit crossbar data); the logic is
~16 %. `CARC_FINE=1` / `=3` change nothing here (they act on the twin form's hot twins; the dual slow sequences are already guarded per
unit). Next: detect the change of an unknown plane where the four-state body stores it, instead of a snapshot of every output plane at
entry and a compare at exit.

## 14. Hot form per cluster (`CARC_TIER_HOT=mix`) on the X-heavy designs (2026-11-22, Verilator min of 3)

| test | dual (default) | twin | mix |
|---|---:|---:|---:|
| BlackParrot cmark | 1.29 | 1.31 | **1.26** |
| BlackParrot dhry | 1.55 | **1.41** | **1.41** |
| Vortex saxpy | 1.47 | **1.32** | 1.37 |
| Vortex sgemm | **1.67** | 1.75 | 1.78 |
| EH1 cmark / cmark_iccm / dhry | **0.70 / 1.01 / 1.07** | - | 0.71 / 1.13 / 1.09 |

(Measured while another session's 66 GB CPU inference job shared memory bandwidth and L3 with CPU 12: every number of this round is
2-10 % above the previous day's; compare within the round only.) The form moves results by at most ~10 % and fixes no loss.

## 15. Next design: constant-X variables as a third tier-S class

The X that costs us is in state that is fully X and not written for the whole run (BlackParrot's FP register file and page walker,
Servant's reset-less CSRs and register-file RAM). Tier S already treats variables the recording saw X-free as constants (two-state
code, folded guards); the same move for variables the recording saw *fully X and never written* makes their reads the constant all-X,
and the compiler folds the logic that only propagates it (the FP pipe on X operands becomes constant all-X outputs). Exactness: any
store to such a variable demotes the twins that fold it (as a cold variable that takes an X does). New mechanism needed: the
demotion today fires on a flip of the variable's X-present bit (`xflip` -> `tt_set`), which a partial store into a fully-X variable does
not cause, so the writers of constant-X variables get a store hook in tier S (rare by construction). The recorder must record "fully X"
and "written in the window" per variable.

## 16. Constant-X class: measured payoff too small (2026-11-22)

The recorder now records constant all-X scalars (`F` records, 1de0ad55). BlackParrot: 3299 of them. Of its 20 top slow-path drivers,
7 are constant all-X (`l1_lrsc.load_reserved_index_r`/`_tag_r`, `frf_rs1`/`frf_rs2`, `_lce_fill_header_i`/`_data_i`,
`be_lce.command.dirty_data_selected`); the D-cache data, the page walker, the integer register-file reads and the payload latches are
only partly X. Against the guard sets of the slow runs (`XCLSET`, dhry): every fired guard variable constant-X in 14.1 % of the
146 M slow runs, some in 11.2 %, none in 74.7 %. So the class of section 15 removes at most ~14 % of the slow runs (a few % of time):
not built. Three quarters of BlackParrot's slow runs are driven by values that are partly X and change (cache lines with unknown
bytes, register-file reads that mix written and unwritten entries, payloads moving through buffers): the cost to attack is the
per-run cost of the slow path itself, not the X that never changes.

## 17. Slow runs that change nothing; the unsound upper bound (2026-11-22)

`CARC_XCL_STATS` now also counts the slow runs after which no change flag is set (`xs_cl_chg`): Servant cmark 121 M of 515 M
(23.5 %), BlackParrot dhry 55.9 M of 154.3 M (36 %). The cluster re-ran because an input moved, computed the full four-state result,
and it was what it already had (typically a select or enable that is known and masks the moved input).

`CARC_XFLOOR_PROBE=noxs` (UNSOUND, measurement only: the slow sequence without the snapshot and compare of the unknown planes) is not
an upper bound: BlackParrot dhry went from 193 G to 3304 G cycles with different output. The X-change flags are what wake readers when
only an unknown plane changes; without them the model goes wrong and churns.

## 18. Ideas ranked by the measurements

1. Smaller wake units for X logic: a cluster re-runs whole when any input changes; splitting X-heavy clusters cuts the slow runs and
   the no-change runs. Measure first: per slow cluster, the share of its units that read the fired X input.
2. Cheaper slow runs: plane operations fused into the cluster (no `_qn`/`_qx` calls), a snapshot only of the outputs a run can
   change, same flags. Measure first: instructions per slow run per cluster (clusters out of line).
3. Masked-X early exit per unit: skip a unit's four-state body when none of the inputs that can reach its output changed (the change
   marks per input exist). The dynamic, exact form of observability.
4. Byte-granular X summaries for wide payloads (cache lines and payloads are partly X in whole bytes).
5. Footprint: tier G and slow code in cold sections (Vortex, BlackParrot).
Rejected by measurement: form choice (<= 10 %), constant-X folding (14 % of slow runs), static observability (CPU data paths reach
decisions), dropping the X flags (unsound, 17x slower), layout tricks (+-4 %).

## 19. Inside a slow run: how many units really do X work (BlackParrot dhry, `CARC_XSPEC_STATS` + `CARC_XCL_STATS`)

Unit wrappers were entered 1983 M times with the fast body and 449 M times with the four-state body; 154 M slow cluster runs. The wrapper
call sites are almost all in the slow sequences (6228 in `dc*_x`, 892 in clusters, 367 in clocked arms). So a slow run enters ~16 units
and ~3 of them (18 %) take their four-state body: the other ~82 % ride along, paying the per-unit guard and the cluster's plane
snapshot/compare because they share a cluster with X units (idea A of `docs/design/x-cost.md`).

The existing cold/hot cut of the tiered build (`tiers::clus_hot`) never applies to BlackParrot: it is skipped above 25 % hot steps
(`CARC_TIER_CLUS_MAXHOT`) and a step is hot when it touches any X-region variable (59 % of BlackParrot's variables). New:
`CARC_TIER_CLUS=units` classes a step hot when one of its units took its four-state body in >= `CARC_TIER_CLUS_UNIT_PCT` % (default
50) of its recorded runs (the training run's `U` records), with no cap. Measured next against the default and the uncapped region cut
(`CARC_TIER_CLUS_MAXHOT=100`: 1428 clusters instead of 1600).

## 20. Idea A measured: cutting clusters by X behaviour does not pay (BlackParrot, one round, all stdout identical)

| test | default | region cut uncapped (`CARC_TIER_CLUS_MAXHOT=100`) | per-unit cut (`CARC_TIER_CLUS=units`) |
|---|---:|---:|---:|
| cmark | 104.3 G cyc / 255 G instr | 105.8 G / 263 G (+1.4 %) | 107.7 G / 267 G (+3.3 %) |
| dhry | 127.0 G / 279 G | 127.1 G / 286 G (0 %) | 130.8 G / 292 G (+3.0 %) |

More, smaller clusters add walk and change-detection work that outweighs the ride-along units of the slow runs (section 19): the
ride-along is real but is not where the time goes. `CARC_TIER_CLUS=units` stays opt-in (Vortex and Servant measured next).

## 21. Idea E bounded: the hot code is large, not scattered

All code is in one `.text` (PGO does not split sections here). The 149 functions that take 90 % of BlackParrot's dhry samples are
1747 KB; they touch 1751 KB of 64-byte lines and 2028 KB of 4 KB pages over a 14.4 MB span: contiguous enough, and larger than the 1 MB
L2 by themselves (the walker twins inline fast path and X handling together). Cold-block splitting is what BOLT `-split-functions`
does, measured +2-4 % on Vortex on top of PGO: not built.

## 22. Where this leaves the analysis

To beat Verilator on BlackParrot dhry (84.3 G) from 126.7 G, with our two-state build at 72.2 G, ~77 % of the four-state overhead
must go. Every incremental lever derived from the measurements is now tested or bounded at <= ~10-15 %: form choice, constant-X folding,
static observability, cluster cuts (A), footprint (E), unconditional clusters, change-detection variants, layout, target CPU. What
remains is the executed four-state work itself on values that are partly X and change every cycle, and its code size.

## 23. A bound: exact X cannot win the X-heavy designs by itself

The X that costs us is captured in state (buffers, register files, payload registers) and dropped later depending on valid bits. At
capture no one can know whether a later read will be decision-relevant, and the exact plane cannot be rebuilt afterwards, so exactness
forces computing the plane of anything captured while X: lazy or skipped X is not exact. The dual tier/guard structure is the right
shape. The best an exact implementation can do on the X-carrying part is about value work + plane work (~2x). With BlackParrot's 16 %
X-carrying cluster runs, an ideal four-state build costs about two-state x 1.16 = 72.2 G x 1.16 ~ 84 G, against Verilator's 84.3 G:
a tie at best. Servant (51 % X runs) cannot be won through the X path at all.

So the X-heavy designs are won only by a two-state base that beats Verilator by more than the inherent X cost (BlackParrot needs a
base of ~0.7, EH1 below ~0.9), plus an X path brought toward its ~2x floor (today ~4-5x per slow run). Next: where our two-state build
spends its time against Verilator (BlackParrot, EH1), at instruction level.

## 24. The per-unit cut by design: a win where X is pervasive (2026-11-23, one round per design, stdout identical)

| test | default | `CARC_TIER_CLUS=units` | Verilator | ratio with the cut |
|---|---:|---:|---:|---:|
| Servant cmark | 175.7 G | **156.5 G (-11 %)** | 152.7 G | 1.03 |
| Servant dhry | 179.6 G | **160.7 G (-10.5 %)** | 160.0 G | 1.00 |
| Servant phil | 183.4 G | **163.4 G (-11 %)** | 173.4 G | **0.94** |
| Vortex saxpy | 117.1 G | 122.7 G (+5 %) | 80.8 G | |
| Vortex sgemm | 146.9 G | 163.3 G (+11 %) | 88.1 G | |
| BlackParrot (section 20) | | +3 % | | |

The training run's hot-cluster slow share separates them: Servant 56 % gains, Vortex 33 % and BlackParrot 23 % lose. Rule (now the
default of the tiered flow): the per-unit cut is on when the recorded cluster runs were >= `CARC_TIER_CLUS_AUTO_PCT` % (default 50)
slow; `CARC_TIER_CLUS=units` forces it, any other value keeps the region cut. Checked: on for Servant, off for BlackParrot.

## 25. Per-output gating of wide plane snapshots: no gain (reverted)

Gating the entry snapshot / exit compare of each wide output on its own X-present bit (instead of the set's common gate) left
BlackParrot cmark's instructions unchanged (255.4 G vs 256.4 G) and cycles +4 %: the wide vector moves of the slow sequences are not
mostly snapshots. They are the four-state bodies' wide `Qn` values inlined into them: BlackParrot's hottest `_s` bodies are struct
packers (`u0_3056_s` builds a 366-bit value, `u0_3371_s` a 474-bit one) that copy the destination's two planes into a local
(`from_planes`), insert each field with `set_slice` on the multi-limb copy, and re-read the same source variable's full planes several
times. Next target: in-place field stores and no redundant plane loads in the wide four-state bodies.

## 26. BlackParrot's tier-G instructions: entry with tainted cold bits (region miss on the network links)

`CARC_TIER_STATS=1` on dhry (default tiered build): G->S once, after 4080 evaluations; 8 347 880 evaluations in S, none back in G. The
first six entry attempts are blocked by cold variables that hold X: the tile's coherence-network links and headers
(`core_lce_cmd_link_lo`, `lce_cmd_link_o`, `lce_req_header_lo`/`_data_lo`, `lce_resp_*`, `mem_fwd_header_lo`/`_data_lo`,
`dma_link_lo`, `req_router_cord.cce_id_i`, ...). They were X-free in the `hello` recording and are X in dhry; tier S is entered with up
to 256 such bits as taint (v10-eh1t), and every twin that folds one of them runs tier G's text for as long as the bit stays tainted:
the ~16 G instructions of tier-G code in tier S. Same kind of region miss as Servant's ALU wires. Next: which twins stay demoted and
for how long (per-twin demotion time), and whether these link variables are X for the whole run or only between messages.

## 27. Where BlackParrot's X comes from: uninitialised state (probe, not LRM)

`--x-initial 0` (four-state build, every variable starts 0 instead of X; same tiered/self-profile flow, one round, stdout identical):

| test | default four-state | x-initial 0 | Verilator |
|---|---:|---:|---:|
| dhry | 128.5 G cyc / 279 G instr | **89.3 G / 223 G** | 84.8 G |
| cmark | 105.3 G / 255 G | **85.5 G / 225 G** | 81.0 G |

~80 % of the four-state overhead on BlackParrot is X from storage that is never initialised, carried every cycle through the
datapaths (the FP register file: `frf_rs1/2/3` are all-X through dhry, so the dispatch packer `u0_3056` takes its four-state body on
every one of its 4 M entries, 30 of its 33 inputs known). The X that is semantically created by the design (explicit `'x`,
uninitialised reads that a test observes) is the other ~20 %. The LRM requires the initial X, so the lever is the cost of carrying a
few X inputs through a body whose other inputs are known: the input-X specialisation of the four-state bodies (`xsub.rs`).

## 28. Input-X specialisation of the four-state bodies (`xsub.rs`): first valid result

Each four-state body `u<d>_<n>_s` gets, in front of itself, a guarded copy in which the plane of every input outside the recorded X
region reads as the constant zero (the guard: those inputs' X-present bits clear), so the compiler drops the plane logic only they
feed. BlackParrot: 853 of 19 617 bodies specialised (14 410 have no region input, 2 864 no input outside it, 1 490 call out).

| test | default | specialised |
|---|---:|---:|
| cmark | 102.7 G cyc / 255.4 G instr | 101.7 G / 248.7 G (-1.0 % / -2.6 %) |
| dhry | 126.6 G / 279.2 G | 124.0 G / 269.8 G (-2.1 % / -3.4 %) |

Stdout identical; self-profile build succeeded (`merge+profile build` in the log). The same copy for the plane-closed forms
(`_q`, `_qn`, `_qx`, `_qc`) specialised 63 more bodies and changed no instruction count, and it is NOT exact: under a random region
(`CARC_XSUB_REGION=rand:1`, `CARC_XB_CHECK=1`) five xspec tests lost an X (`xspec_q1bit` step 6: `y=1` for `y=x`). Those forms run inside
the slow sequences, where an input written earlier in the same sequence does not have its X-present bit current yet, so a clear bit there
does not prove a zero plane. The `_s`-only pass passes the same five tests with specialisations in each. Not kept.

Getting there: four builds silently fell back to the non-profiled model (+45-55 % cycles, the missing profile, not the pass). The pass
ended a body at the first line holding a lone `}`, which is also how a labelled block of the body closes; the half-copied body balanced
its braces by accident and the crate split then lost every name after it. Found offline with `CARC_DUMP_PRESPLIT` and an ignored
test that cuts the dump into items. The pass now matches braces. Every bpxs binary before `bpxs12` is invalid.

Where it works it works well: `u0_3056_s` (the dispatch packer, 3 region inputs of 33) falls from 1.31 % to 0.14 % of the
instructions on dhry (about 9x), `u0_7504_s` 0.41 % -> 0.12 %. The four-state bodies as a whole fall only 9.8 % -> 8.1 % and the slow
sequences 13.8 % -> 12.8 %: most hot bodies have no input outside the region (every input is X-capable, so a per-unit guard has nothing
to fold) or call out. The X there sits in values that are X in some bits and known in others, inside the same variables. Next: constant-X
folding of storage the training run never wrote (section 27: ~80 % of BlackParrot's X cost is uninitialised state), which makes the
planes downstream of it constants without a per-unit choice.

## 29. BlackParrot's X is not stale and not constant: it is re-made every evaluation at the memories' read addresses

Constant planes (`K` records, recorder extended): 15 796 of the 16 421 scalars that hold X in dhry have one unknown plane at every
plane scan, the same in `hello` (all 15 796, same planes). But 12 424 of them are a ZERO plane with the X-present bit set at every
sample. Folding the recorded planes as constants behind an equality test (`xsub` `K` constants) made dhry slower (128.5 G vs 126.1 G):
the guards fail inside the evaluation.

Refreshing the bits (`CARC_XB_REFRESH=64`, clear every set bit whose plane is zero every 64th evaluation; exact) cost 5.2 % of the
instructions for the scan and saved nothing in the four-state categories: the bits are set again within the next evaluations.

`CARC_XFLIP_COUNT` (per-bit flip counts; dhry, recorder model, 8.35 M static evaluations): 92.1 M flips on, 92.1 M off over 12 813 bits,
11 per evaluation each way. The top flippers are the registered read addresses of the synthesised memories: `bht_mem`/`btb_mem`
`r_addr_r` (825 k each), the integer register file's `r1_addr_r` and bypass data (630 k), the eight icache data memories' `addr_r`
(300-410 k each), the dcache tag memory (359 k) and its 40 data banks' `addr_r` (287 k each). On idle cycles an address register latches
an unknown address, the read through it is X, and the X runs down the datapath until a valid bit drops it; the next useful cycle makes
it known again. This is LRM X made and dropped every cycle, which Verilator two-state turns into 0. With `--x-initial 0` the upstream
sources start known and none of it happens (section 27). It is neither stale bitmap state nor a constant: it is the dynamic cost the
design asks for, so the lever is the price of a slow run (B in x-cost.md), not avoiding it.

## 30. The four-state bodies cost what exact X costs; the flip table halved; the two-state base matches Verilator's pipeline profile

Hottest four-state bodies after `xsub` (dhry, instructions per entry from the profile and the per-unit entry counts): 59-254, e.g.
`u0_1385_s` 160 for unpacking a 582-bit struct into 12 fields (value bits, unknown bits, each field's X-present update: ~13 per field,
2-3x the two-state move). Nothing large is wasted in them; the X overhead is the number of slow runs (~18 per evaluation) times the
work exact X needs per run.

The flip table `XF4` with u16 counter indices when the counters fit (BlackParrot: 7 573): 460 -> 230 KB. Min of 3 rounds: dhry
124.6 -> 122.8 G (-1.5 %), cmark 100.7 -> 101.2 G (noise).

Two-state build vs Verilator, dhry, `perf stat -M PipelineL2` (share of the 6 dispatch slots per cycle):

| | ops dispatched | frontend starved | backend stalled | instructions | cycles |
|---|---:|---:|---:|---:|---:|
| carcilator `--two-state` | 51 % | 34 % | 15 % | 191.8 G | 71.7 G |
| Verilator | 50 % | 37 % | 13 % | 246.2 G | 85.9 G |

Same machine profile; the two-state base wins by issuing 20 % fewer ops. With the four-state overhead at ~50 G cycles on top of a 72 G
base against Verilator's 85 G, BlackParrot is won only by both: fewer ops in the base (it lifts every design and every twin) and an X
overhead brought to about a quarter of today's.

## 31. Profile-guided size optimisation sizes down benchmark-hot code; cold-code-only for two-state models

Precise op sampling (AMD IBS, `ibs_op`) of the two-state model: the 23 % on `pcmpeqb`/`pmovmskb` in the cycle profile was skid; on the
ops themselves the change-detection compares and vector moves are under 8 % of cluster ops, the rest bit-field ALU work (the design).
But 3.4 % of cluster ops were `rep movs` (microcoded, `ex_ret_ucode_ops` 9.9 G): 72-byte copies (`[u64; 9]` assignments and snapshots)
that LLVM inlines as moves unless the function is optimised for size. LLVM's profile-guided size optimisation sizes every function
outside the hottest 95 % of the training counts, and the training run is `hello`, so dhry's hot clusters were sized down (2 682 `rep
movs` in 106 functions of the two-state model).

| BlackParrot, min of 3 | cmark two-state | dhry two-state | cmark four-state | dhry four-state |
|---|---:|---:|---:|---:|
| default | 71.06 G | 71.49 G | 100.48 G | 122.46 G |
| `-pgso=false` | -3.4 % | -2.9 % | +1.7 % | +3.1 % |
| `-pgso-cold-code-only=true` | **-4.3 %** | **-3.7 %** | +0.5 % | +1.2 % |
| limb copies of 9..32-limb whole copies (pass, dropped) | -0.2 % | -0.6 % | | |

The gain is not the `rep movs` (cold-code-only leaves 2 626 of them): it is the other size-for-speed choices in the sized-down hot
functions. The four-state model loses because its X machinery runs in training without being hot and grows. Rustc flags are
per-build and stable Rust has no per-function `optimize` attribute, so: two-state models (`--two-state`) build with cold-code-only
sizing; four-state models keep the default. `CARC_NO_PGSO=1` / `CARC_PGO_USE_EXTRA="<flags>"` remain for measuring.

## 32. `#[cold]` on the X machinery does not carry the two-state gain to four-state (reverted)

The slow sequences and four-state bodies marked `#[cold]` (LLVM treats a cold-attribute function as cold for size optimisation), with
`-pgso-cold-code-only` and with the default: BlackParrot four-state, min of 3, cmark 100.51 -> 101.29 / 101.38 G, dhry 123.03 ->
124.66 / 124.06 G, text 15.78 -> 16.01 / 15.80 MB. Worse both ways; not kept.

## 33. NVDLA four-state: the self-profile flow did not link, the training stopped in reset, and the tiered flow is slower

`gnet` (48 409 cycles), user+sys on CPU 13, stdout identical across our builds:

| build | gnet |
|---|---:|
| two-state model (`v9-bench/ts`, 11-12) | 19.5 s |
| four-state, default flow before this section (instrumented build fails to link, falls back to a plain build) | 570 s |
| four-state, tiered flow linking, 10 s training (32 evaluations, all in reset: X region = 84 % of the variables) | 761 s |
| four-state, tiered flow, 180 s training (39 232 samples, X region 45 %) | 516 s |
| four-state, plain self-profile flow (`CARC_TIERS=0`) | **377 s** |
| four-state, the binary of the v10-big merge (708e95b5) and its harness, today | 400 s |
| Verilator | 63.8 s |

The 155 s of `docs/spikes/v10-big.md` does not reproduce with that binary on this machine (400 s): there is no regression since 11-19,
and the four-state X cost on gnet is about 20x the two-state model (377 / 19.5 s). Fixes:

1. The instrumented and recorder builds of a giant design (`crates::GIANT_DESIGN_BYTES`) did not link: `R_X86_64_PC32 out of range`
   (`.carc_cold` 2 GB from its references, then jump tables in `.rodata` 2 GB from `.text`, then the prebuilt runtime's calls into the
   allocator), then `.eh_frame` PC offsets. The cold section is dropped for the instrumented builds too (the profile-use build drops it
   already); giant designs build their self-profile models and the runtime with `-C code-model=large -C force-unwind-tables=no`.
2. The separate opt-level-0 recorder build (`auto3`) of NVDLA is more than 4 GB of code; in a tiered build of a giant design the
   recorder rides in the instrumented model (`auto2`), and the tier rewrite's shadow-initialisation twin is not made for a section whose
   braces do not balance (NVDLA's sparse evaluation form put its end marker after the enclosing loop: invalid Rust).
3. The training budget of a giant design is 180 s (10 s: the instrumented model was still in reset).
4. A giant design takes the plain self-profile flow by default (tiered 516 s, plain 377 s). `CARC_TIERS=auto2` builds it tiered.

Open: our current models print one `0 MSEQ: ERROR: Unsupported command in master sequencer.` line that Verilator and the 11-19 binary
do not (the LRM `always @*` rule since a02aefb9 leaves a command X at the sequencer's first edge); whether that is the LRM's output
needs an interpreter run of NVDLA. The 20x X cost of gnet is the next NVDLA target.

Partly settled 2026-12-05 (the mechanism; NVDLA's time-0 print itself is not yet shown to be the LRM's). `csb_master_seq` has `reg [7:0] cs = MSEQ_BOOT_1;` and computes `ns` in an `always @*`;
the declaration initializer runs before any process starts (6.8) and so is no event, and `always @*` waits for one before its first
run (9.2.2.2.1), so `ns` is X until a read input changes; the first `cs <= ns` with `reset` high loads X and the `default` arm prints.
A reduction (the real `csb_master_seq.v` under a minimal `tb_top` with the gnet `input.txn.raw` / `slave_mem.cfg`) prints the line
in the interpreter (`--interp`) and in the native model alike (`20 MSEQ: ERROR cs=xxxxxxxx reset=1 ns=xxxxxxxx`); iverilog and
Verilator settle combinational blocks at time 0 and do not. `--legacy-change-init` reproduces their output.
Not settled: the reduction prints at its first clock edge (20), NVDLA at `0`. Either `csb_master_seq` gets a coarser `` `timescale ``
from an earlier file of NVDLA's list (several set their own) so the first edge rounds to 0, or something at time 0 wakes the block
in the full design; and interpreter-equals-native shows consistency, not the LRM. Open until a reduction prints `0` too.
