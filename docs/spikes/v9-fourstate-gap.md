# v9 four-state gap: where LRM four-state loses to two-state Verilator (integrator analysis, 2026-11-16)

Goal: the default build (LRM four-state) beats Verilator two-state on every RTLMeter design. This note is the
integrator's own measurement; lanes v9-xarm, v9-xclus and v9-xdom start from it.

## 1. Cross-design (fresh sweep sweep2, binary integ-v122, `perf stat` same CPU)

Losing designs differ from winning ones by **branch misses**: BP1x1 15.7x Verilator's, E906 18.3x, Servant qerv
14.2x, Vortex mini 11.6x, EH1 10.8x, OP1x1 8.7x; every winning design is <= 1.5x. Misses alone explain only part:
at Verilator's miss rate BP1x1 dhry would still be 2.65x (3.05x now), Vortex mini 2.37x (2.70x). The rest is
instruction count (1.1-1.6x) times lower IPC (front end: the executed footprint).

## 2. Servant qerv dhry (+iterations=1500, CPU 30, instructions / cycles)

| build | instr G | cycles G | vs our 2s |
|---|---:|---:|---:|
| ours `--two-state` | 81.9 | 20.4 | 1.00 |
| ours LRM, RF RAM `'x` replaced by 0 ("no-X"; measurement only -- **correction (v9-xclus): ~171 X-present bits still persist** from never-written `ram.mem` / `rf_ram.memory`, undriven wb nets and `pc_adr`; clusters 0/6/8/11 stay slow) | 116.1 | 32.7 | 1.60 |
| **Verilator** | 107.9 | 32.0 | 1.56 |
| ours LRM default | 156.3 | 48.1 | 2.36 |
| ours LRM `--x-initial 0` | 158.6 | 48.4 | same as LRM: the X is not initial-value X |
| ours LRM `CARC_CLUSTER=32` / `=6` | 167.9 / 152.4 | 51.7 / 49.2 | cluster size is not the lever |

**X source (LRM-required, not removable):** `rtl/serv_rf_ram.v:25` `rdata <= i_ren ? memory[i_raddr] : {width{1'bx}};`
-- the designer drives X on every non-read cycle; it flows into `rf_ram_if.rdata0`, `alu.add_cy_r`, `alu.rs1_sx`,
`alu_rd`, `csr.mcause`, `csr.mstatus`. The X-present bits of those flip ~1 time per clock (300 iterations: 3.6 M
flips of `add_cy_r`, 3.3 M of `rdata0`, ~4 M clocks); 53 X-present bits stay set for the whole run.

So the gap has two halves of ~16 G cycles each:
- **A. four-state overhead with no X** (32.7 vs 20.4): alone it is level with Verilator.
- **B. the RTL's legitimate X traffic** (48.1 vs 32.7).

### A, by function kind (no-X build vs `--two-state`, instructions)

| part | no-X 4s | 2s | ratio |
|---|---:|---:|---:|
| comb clusters (`dw` + `dc_x` vs `dc` + `u_`) | 53.1 | 40.7 | 1.30 |
| **clocked arms (`crun` + `cra` + `ccm`)** | 29.3 | 13.8 | **2.12** |
| `static_eval` | 10.3 | 8.2 | 1.26 |
| `dirty_scan` | 7.4 | 6.9 | 1.07 |

A clocked arm (`cra0_2`) on the no-X path first ORs masked loads of 6 words of `s.xb` plus `s.nb` for its guard,
then per unit a second guard, then snapshots `qv`, an X-present flag and the X plane of each target (`bq`/`bg`/`bx`),
then after the body compares both planes (`qv != bq | (bg|xl(..)) && xld(qx) != bx`). Two-state is the body plus
`qv != bq`.

### B: cluster runs (CARC_PROF_CL, 8000 iterations, 108.5 M clocks)

| | clusters | runs | per clock | slow (four-state) runs |
|---|---:|---:|---:|---:|
| 2s | 7 | 585 M | 5.4 | 0 |
| LRM | 16 | 1008 M | 9.3 | 521 M (52 %) |

A cluster goes slow when any variable it reads has its X-present bit set, even when the unit's result is decided by a
known operand (mux select, `& ~{regzero}`): the same pattern lane v9-gnet2 found in NVDLA `pp_fp16_*_sft`.

## 3. Directions (lanes)

1. **v9-xarm** (A, clocked): one maintained X counter per clocked arm (as `cx` for comb clusters, via `xflip`'s
   fan-out lists) instead of the multi-word `xb` OR; on the X-free branch snapshot/compare the value plane only.
2. **v9-xclus** (A, comb + static_eval): the X-free path of comb clusters and `static_eval` down to two-state cost.
3. **v9-xdom** (B): X-dominance guards -- a unit may run its fast body when the X-present inputs cannot reach the
   result under the known controls (unselected mux arm, AND with known 0, OR with known 1); exact by construction.

Fixture: Servant qerv builds in ~13 s (`tools/bench/rtlmeter_carc.py Servant:qerv`, FILE_SUBST as in
`tools/bench/v9/sweep.py`; the no-X variant adds `serv_rf_ram.v=<copy with 1'b0>`), so a lane can iterate freely.

## 4. Code-generation defects found by reading the generated source (not costs of four-state itself)

1. **NBA shadows for self-reading flops (four-state only).** Servant no-X: 34 `nv` shadow fields, 180 shadow writes,
   64 `qv = nv` commit copies; `--two-state`: 0 / 0 / 0. `ccm` 4.3 G vs 0.24 G instructions (18x). Cause:
   `stat.rs` ~3985-4060 stores a two-state NBA target in place (a unit that reads it uses a local copy), but a
   two-plane target goes to `direct_q`, which `Fast::plan_dq` (fast.rs ~3392) admits only if the unit never reads it --
   counters, shift registers and `q <= f(q)` all keep the shadow and the commit pass. (EL2: 11 shadows of 12 919
   two-plane values, EH1: 3 -- Servant-heavy, not universal.) -> v9-xarm item 1.
2. **Units with an X/Z constant have no fast body at all** (`has no fast body: constant with X or Z bits`): BlackParrot
   1x1 **1267** units, plus 278 "system function with a four-state result"; EH1 85. They run the four-state body on
   every evaluation whether or not anything is X (BaseJump `'X` defaults). Also BP 1118 "cannot leave its fast body:
   may read" and 356 / EH1 260 "writes a place that is not a variable or a local". -> v9-xconst.
3. ~~Every fast-body store carries an X-clear test~~ **Correction (v9-xclus):** the 319 `xbc` sites are in `u0_N_f` bodies
   that run only inside the slow `dc<N>_x` paths; the cluster fast path already has them stripped (`strip_xmarks`). < 0.3 G.
4. `static_eval` +2.1 G on no-X Servant is the NBA shadow group copy (`s.nv = s.qv` for 28 variables + two multi-word
   guards per edge) -- the same defect as 1 (v9-xclus, `CARC_DQ_WHY=1` prints why `plan_dq` drops each target: "cfg
   read-after-store" for 20+). Fixing 1 should remove ~6 G (ccm + crun nv writes + static_eval copy).
5. Comb clusters: the X-free fast path is already two-state-like (~45 instr/run vs ~70 for 2s, but 1.7x more runs from
   `XCLUSTER_STEPS=12`); larger clusters lose because more of them contain a reader of a persistent X bit (32 steps:
   64 % slow runs vs 32 % at 12). Remaining ~12 G is spread 1-2 % items. Lever: put the units that read statically
   X-prone variables (RAM read data of never-written RAM, undriven nets, X/Z constants) in their own small clusters and
   the rest in large ones -- a static form of the `CARC_XLIVE` profile split.

## 5. VeeR-EH1 default dhry (integrator, main 3bfb7f3c, CPU 7)

`+iterations=38000`: Verilator 654.8 G instr / 224.8 G cycles / 0.07 G misses; ours `--two-state` 758.1 / 232.4 / 0.23;
ours LRM 888.7 / 321.6 / 1.25 (stdout identical). So on EH1 our two-state is only level with Verilator (the shared
engine needs work too: lane v9-core), and four-state adds 38 %.

EH1 four-state is **not** X-bound: `CARC_PROF_CL` (2000 it) LRM 1083 clusters / 237 M runs / only 5.3 M (2 %) slow;
two-state 553 clusters / 128 M runs. The `XCLUSTER_STEPS=12` cap doubles the clusters; 112 M of 168 M branch misses
are cluster dirty tests in `dw`. `CARC_CLUSTER=32 CARC_MINCUT=1`: cycles 42.9 -> 39.5 G (-8 %), misses 0.17 -> 0.04 G,
instructions +9 % (5000 it). Servant wants 12, EH1 wants 32 -> lane v9-xpart2 (a profile-free rule).

Negative so far: v9-xpart (XLIVE oracle split on Servant +6-9 %), v9-xdom (dominance guards +2.6 %, opt-in
`CARC_XDOM`: the cost of legitimate X is the cluster slow sequence, not unit bodies), `CARC_NO_XSPEC` (two-plane only:
Servant 100 iterations did not finish in 300 s vs 3 s).

## 6. EH1 dirty-walk branch misses (integrator, `perf record -e branch-misses:u`, 3000 it)

Flat over thousands of sites (worst 0.6 %). Every hot site: outputs stored as bytes/words, then the end-of-cluster block
compare reloads 16 bytes over them (`movdqu`/`pcmpeqb` -> store-forwarding stall), `pmovmskb`, then a data-dependent `jne`
skipping the dirty marks when nothing changed (59 % of EH1 LRM cluster runs change something). -> lane v9-chgreg:
compare in registers at the last store + branchless marks. Lanes v9-xpart2 (cluster size by design) negative: EH1 wants
32-step clusters (-6.5 %) but BP (+39 %), EL2 (+6 %), E902 (+13 %), Servant (+7 %) want 12; no static feature separates them.

## 7. The untried architecture: single-path two-plane code (no dual path)

Today four-state = a two-state fast body + a four-state slow body per unit (`_f`/`_s`/`_qn`/`_qx`), X-present bitmaps
(`xb`), per-cluster counters (`cx`), `xflip` fan-out, entry guards, `dc_x` slow sequences with X-plane snapshots and
compares -- the source is 3x the two-state source (Servant 851 KB vs 279 KB). On LRM Servant a slow cluster run costs about
the same as a fast one (fast path 39.6 G over ~48 % of runs, slow sequence 43.1 G over ~52 %): the X cost is the
machinery and the extra runs, not plane arithmetic.

`CARC_NO_XSPEC=1` is NOT a test of single-path planes: it falls back to the generic `BitVec` emitter (Servant: 7616
`BitVec` uses; 100 iterations did not finish in 300 s vs 3 s).

Untried: every unit always runs typed two-plane code (`Qn<uN, W>` for <= 64 bits, limb pairs above; and/or/xor 3-4
instructions, add/compare: value op + one `x != 0` smear, mux with X select per LRM 11.4.11 via masks), change detection on
both planes, with no `xb`/`cx`/`xflip`/guards/`dc_x`/dual bodies at all: branch-free, one body per unit, smaller text.
Estimate on Servant: design work ~2x two-state's 54 G = ~108 G + engine ~25 G => ~133 G instructions but far fewer
branches and a smaller footprint; whether it beats the dual path (148.5 G, 52 % slow) and Verilator (107.9 G /
32.0 G cycles) is the experiment. -> lane v9-plane (opt-in `CARC_PLANE=1` first, measured on Servant, EH1, BP1x1, EL2).

## 8. BlackParrot 1x1 (integrator, cmark `+iterations=8`, compiler at 19:40 = pre-xarm/xconst/qbody)

| build | instr | cycles | branch misses |
|---|---:|---:|---:|
| Verilator | 238.1 G | 82.5 G | 0.13 G |
| ours `--two-state` | **210.0 G** | **78.2 G (0.95x)** | 0.23 G |
| ours LRM | 333.6 G | 180.8 G (2.19x) | 1.18 G |

Our two-state already beats Verilator; the whole loss is four-state. Profile (2 iterations): fast comb (`dw` 37.9 +
`dc` 6.2 + `u_f` 3.6 G) is about two-state's whole comb (`dc` 40.8 + `u` 2.6 G); the X slow path is ~28 G (shared slow
bodies `shs*` ~15 G, `dc_x` 8.6 G, `u_s`/`xflip` ~3 G); misses 373 M vs 83 M (`dw` 115, `crun` 78 vs 34, `shs` 67, `dc_x` 33).

`CARC_XSPEC_STATS=3` (main 511c078a, 1 iteration): 90.7 M slow unit runs, **27.0 M (30 %) with a fully known output**:
standalone dual units whose entry guard tests the whole-variable X bit of a wide bus with X fields (`u0_11363` 925 K of
927 K known: `lce_cmd_fill_xbar.msg_data_i`; `ptw.walk_done`, `dcache.v_tv_reg.data_r`, `clints.data_li`). Persistent X
source by design: `bsg_encode_one_hot` row 0 of `addr` is `` `BSG_UNDEFINED_IN_SIM('0) `` = `'X` (bsg_defines.sv:70) and
unused positions are never assigned -> 448-1024-bit variables partly X forever while every reader's bits are known;
also `addr_o` is `'x` whenever the input is not one-hot (LRM-exact, kept). v9-xfield's plane-masked guards cover cluster
guards only -> lane v9-xfield2 extends them to unit-entry, in-sequence, shared-body and arm guards.

## 9. Vortex mini (integrator, main 451e44dc, saxpy)

`+iterations=3`: Verilator 228.8 G instr / 79.7 G cycles; ours `--two-state` **131.9 G / 64.2 G (0.81x)**; ours LRM
317.3 G / 183.9 G (2.31x). 1-iteration profile: X slow path `shs` 22.0 + `u_s` 14.0 + `dc_x` 13.0 + `xflip` 1.7 = 50.7
of 106.4 G (48 %); fast comb `dw`+`dc` 25 G vs two-state `dc` 21.5 G. `CARC_XSPEC_STATS=3`: 237.8 M slow unit runs, **135.0 M
(57 %) with a fully known output** -- readers of clean fields of wide buses/tables with permanently-X fields: dcache
`cache_data.line_wdata` x4 banks, icache/dcache `cache_mshr.write_table`/`addr_table`, `decode_if.data`,
`operands_if.data`, `lsu_unit.per_block_execute_if[0].data`, `csr_execute_if.data`, `mem_bus_cache_if.req_data`.
-> v9-xfield2 (read-bit guards everywhere), with Vortex as second target.

Pattern across BP, Vortex, Servant, EH1: **our two-state beats Verilator on BP (0.95x), Vortex (0.81x), Servant (0.64x)
and ties on EH1 (1.03x)**; the four-state loss is (a) slow runs triggered by whole-variable X bits on wide variables
with permanently-X fields (BP 30 %, Vortex 57 % of slow runs are unnecessary), (b) the cost of the slow path when X is
real, (c) on X-light designs (EH1) cluster-run overhead and change-detect branches.

## 10. XuanTie E906 (integrator, main 451e44dc, memcpy `+iterations=21000`)

Verilator 976.9 G instr / 378.8 G cycles; ours `--two-state` **661.4 / 250.5 (0.66x)**; ours LRM 1208.9 / 552.7 (1.46x).
LRM profile (3000 it): comb `dw` 61.3 + `dc` 6.5 + `u` 3.4 vs two-state `dc` 56.0 + `u` 1.8; clocked `shc` 16.7 + `cra` 11.6 +
`crun` 11.1 vs `crun` 24.4 + `ccm` 1.4; X slow `shs` 15.9 + `u_s` 12.1 + `dc_x` 2.2 + `xflip` 1.9; **kernel 9.4 vs 1.6,
static_eval 8.1 vs 4.1**. Cause of the kernel gap: the testbench watchdog (`tb.v` ~153, `#10; $finish` in a branch -> split
unit) is `forced dynamic` in four-state only: `split unit u0_8 stays event-driven: Unsupported("four-state value in the
static path (32 bits)")` -> 1.53 M notifies / 765 K extra activations per 1000 iterations vs 0 in two-state. Same in
C906 and E902 (not C910). -> lane v9-split4.

## 11. VeeR-EH2 (integrator, main 451e44dc binary, dhry_mt `+iterations=6300`)

Verilator 316.1 G instr / 127.2 G cycles / 0.12 G misses; ours `--two-state` **313.6 / 105.9 (0.83x) / 0.19**; ours LRM 434.4 /
208.9 (1.64x) / 0.77. Instructions only 1.39x two-state but cycles 1.97x (IPC 2.08 vs 2.96). Profile (1500 it): comb fast
`dw` 42.4 + `dc` 26.7 + `u_f` 11.0 vs two-state `dc` 56.7 + `u` 12.0 (1.17x); X slow ~9.5 G (9 %); clocked `crun`+`cra`+`shc`
12.1 vs 3.7 (3.3x). Misses: `dw` 85 M (v9-chgreg merged after this binary), clocked 43 M vs 14 M. Code: four-state 11.8 MB
(`dc_x` 7.0 MB cold) vs 1.5 MB; hot path ~2.2 MB vs ~1.5 MB (L2 1 MB). -> lane v9-armeh. Also: v9-plane (single path)
measured negative (+23 % instr Servant, EL2 2.3x cycles): the dual path stays.

## 12. Progress check: sweep3 (main 451e44dc binary, pre-chgreg) vs sweep2 (integ-v122), cycles / Verilator

BP1x1 dhry 3.05 -> 2.56, Vortex mini sgemm 2.70 -> 2.45, saxpy 2.63 -> 2.20, BP1x1 cmark 2.55 -> 2.08, EH2 dhry_mt 1.80 -> 1.66,
E906 memcpy 1.76 -> 1.49, HB 2x1 amoadd 1.60 -> 1.47, E906 cmark 1.52 -> 1.42, EH1 dhry 1.54 -> 1.40, E203 nodelay dhry
1.50 -> 1.40, C906 memcpy 1.94 -> 1.38, Servant qerv dhry 1.52 -> 1.32, OP1x1 dhry 1.46 -> 1.27; now winning: C906 cmark
1.24 -> 0.97, OP1x1 token 1.03 -> 0.81. Rows: /mnt/ssd/carc-lanes/v9-sweep3/rows.jsonl.

## 13. HummingbirdV2-E203 nodelay (integrator, main 451e44dc binary, dhry `+iterations=34000`)

Verilator 507.4 G instr / 177.1 G cycles; ours `--two-state` **422.2 / 134.0 (0.76x)**; ours LRM 670.2 / 243.7 (1.38x).
Profile (5000 it): `crun` 22.8 vs 5.3 G, kernel 8.6 vs 2.6, comb 48.3 vs 41.0, X slow ~5 G. Cause: 480 `sirv_gnrl_xchecker`
concurrent assertions (`assert property (@(posedge clk) ((^(i_dat)) !== 1'bx)) else $fatal`) -- folded away in two-state,
required in four-state (LRM ch. 16) but run as dynamic kernel threads (481 dynamic units, 2.54 M notifies / 2000 it vs 41 K).
-> lane v9-sva1 (single-cycle concurrent assertions as static clocked units). Verilator's RTLMeter build does not check them.
**Correction (v9-sva1):** the premise was wrong -- static lowering of single-cycle concurrent assertions already exists
(v9-svast*, v9-e203): all 472 xcheckers are static; the 481 "dynamic units" are mostly idle reporting threads (0 activations).
Only one assertion (`e203_exu_alu_muldiv`, `@(negedge clk) disable iff (~rst_n | flush_pulse)`, refused by the time-0 rule)
is a hot thread (982 K activations, ~2 M notifies / 2 cmark it); bound -9.6 % instr / -5.6 % cycles, not landed exactly.
Judge dynamic cost by activations/notifies (`CARC_RT_THDUMP`), not the census. The `crun` 4.3x needs its own analysis.
**Integrator follow-up:** `--no-assert` (measurement only) E203 dhry 5000 it: 99.33 -> 79.32 G instr, 36.30 -> 26.71 G cycles: the
472 static xchecker units cost 26 % of cycles (~30-40 instr each per clock: two `assert_ctl_get` queries, kill-counter compare
and store, `Qn` red_xor/case_ne, attempt counter store; minimal = `qx != 0`). Without them E203 LRM ~1.03x Verilator. -> v9-sva2.

## 14. HammerBlade 2x1 amoadd (integrator, main 451e44dc binary, `+iterations=60000`)

Verilator 409.8 G instr / 152.4 G cycles; ours `--two-state` **292.3 / 107.1 (0.70x)**; ours LRM 459.0 / 225.6 (1.48x).
LRM stdout differs from Verilator only by `bsg_tag_master` entering its error state on X after reset (its own message:
"run gate-level netlist to avoid sim/synth mismatch") and so not printing the header lines -- LRM four-state behaviour;
post-hook passes. Profile (10000 it): X slow `dc_x` 9.0 + `u_s` 5.7 = 14.7 G (19 %); comb fast 23.2 vs 20.0; `static_eval`
4.1 vs 0.8; clocked 10.5 vs 5.9; kernel 10.0 vs 11.8 (same dynamic units both modes: LatchGlitch 79, Timed 25,
SideEffectsInComb 20; ~3.6 M notifies / 3000 it in both).

**Summary of the per-design analysis (sections 2-14):** ours `--two-state` vs Verilator: Servant 0.64x, E906 0.66x,
HammerBlade 0.70x, E203 0.76x, Vortex 0.81x, EH2 0.83x, BP 0.95x, EH1 1.03x. The engine wins; every remaining loss is
four-state overhead.

## 15. OpenPiton 1x1 dhry (integrator, main 451e44dc binary, `+iterations=6200`)

Verilator 337.2 G instr / 127.4 G cycles; ours `--two-state` **272.2 / 89.3 (0.70x)**; ours LRM 340.7 / 166.0 (1.30x).
Profile (1500 it): X slow `dc_x` 11.1 + `u_s` 7.5 + `shs` 4.8 = 23.4 G (28 %); comb fast `dw` 26.7 + `dc` 8.7 + `u_f` 3.9 =
39.3 vs two-state `dc` 47.1 + `u` 4.1; kernel 4.8 vs 3.4 (Conflict-dynamic 13 vs 9). The loss is the X slow path (v9-xfield: OP
slow runs are mostly real reads of X, e.g. `address_tag`). v9-armsf (wide arm compare stalls) negative: arms hold 3.8 % of
EH2 store-forwarding failures, bound ~1 %.

## 16. BlackParrot is fetch-bound (integrator, ~c2489ccd binary, cmark 2 it)

LRM 44.2 G cycles / 85.2 G instr; two-state 22.7 / 60.2; Verilator 23.7 / 68.9. `l2_cache_req_stat.ic_fill_miss`: LRM 1.18 G vs 0.02 G
(two-state and Verilator) -- 59x; no-ops-from-frontend slots 150 G vs 61 G. The ~1.16 G extra beyond-L2 instruction fills are about the
whole cycle gap. Code: LRM `.text` 4.4 MB + `.carc_cold` 7.9 MB (`dc_x` 4.4 MB, `u_s` 1.9 MB) vs two-state 3.0 + 1.0 MB; ~30 % of BP
runs are slow, so the "cold" slow path is executed; `dc_x` re-inlines the units' fast bodies (duplicate of `dw`). -> lane v9-bpfoot.
Also measured: `CARC_XDOM=1` on Vortex saxpy: no change (105.1 vs 104.9 G instr, cycles noise); v9-xfgate2: read-bit guards on Vortex
cap at -2.5 % and cost others 1-5 % (code footprint) -> opt-in `CARC_XFEXTRA=1`; Vortex's remaining unnecessary slow runs are X
dominance inside clusters and unpacked arrays.
Vortex mini saxpy 1 it (same method): LRM 58.67 G cycles / 104.93 G instr / frontend no-op slots 203.8 G / **ic_fill_miss 2.25 G**;
two-state 21.48 / 43.96 / 59.5 / 0.01; Verilator 26.67 / 76.25 / 66.9 / 0.00 -- 225x the L2-missing instruction fills, about the whole gap.
**The two worst designs are fetch-bound: their executed four-state code does not fit the cache.**

## 17. Fetch-bound across designs (ic_fill_miss LRM vs two-state; 5 runs in parallel, so absolute counts include L3 sharing)

EH2 dhry_mt 2.83 G vs 0.39 G, OpenPiton dhry 1.82 vs 0.07, HammerBlade amoadd 0.91 vs 0.01, E906 memcpy 0.86 vs 0.01 (plus BP 1.18 vs 0.02,
Vortex 2.25 vs 0.01 above); EH1 0.02 vs 0.00 (not fetch-bound). -> v9-bpfoot (slow-path footprint) + v9-fastfoot (fast-path footprint).
sweep4 (c2489ccd, pre-sva2) vs start of day: BP dhry 3.05 -> 2.31, cmark 2.55 -> 1.87; Vortex 2.6-2.7 -> 2.2-2.3; EH2 dhry_mt 1.80 -> 1.47;
HB 1.60 -> 1.46; E203 1.50 -> 1.38 (sva2 -17 % not included); C906 memcpy 1.94 -> 1.36; Servant 1.52 -> 1.31; OP 1.46 -> 1.29; EH1 1.54 -> 1.28;
E906 1.76 -> 1.26; wins: C906 cmark 0.94, OP fib/token 0.80-0.81, EH2 cmark_iccm_mt 1.00.

## 18. Executed footprint of BlackParrot (v9-fastfoot LBR, 1 iteration) and the two footprint negatives

Fast path LRM 1013 KB (comb `dw` 601 + `dc` 129 + `u0_f` 48, `crun` 204, `ccm` 31) vs two-state 756 KB; slow path ~480 KB (`dc_x` 315, `u_s`
116); ~1.9 MB executed per iteration vs 1 MB L2 (two-state fits). Fast-path unit logic is identical (639 vs 648 KB); the +257 KB is spread
(change marks 70 KB, `xl` guards 30, flags 28, doubled cluster count). v9-bpfoot (more sharing/outlining: fills up, +4-7 % cycles) and
v9-fastfoot (crun prologue LICM, pq push, outline/inline knobs: +1-3 %) negative. Remaining structural lever: one form for X-hot
clusters (v9-xhot, running) to remove the duplicated executed copy.

## 19. v9-xhot: one form for X-hot clusters -- even the profile oracle wins only 2-5 %

Oracle (`CARC_XHOT`, profile of slow rates, >= 50 % / >= 20 % slow): BP -2.2 % / -1.9 % cycles, Vortex -4.4 % / -4.9 %; ic_fill_miss Vortex
2.18 -> 1.81 G, BP 1.10 -> 1.04 G (two-state ~0.01-0.02). Static selector (X-source hop depth <= 1 / 0): BP +59 % / +62 %, Vortex +3.8 % / +1.4 %
(only 28 % / 38 % of selected clusters are actually slow >= 20 %). Code not merged (archive/lane/v9-xhot; it refactors `xf_taint`).
**Conclusion of the footprint work (v9-bpfoot, v9-fastfoot, v9-xhot): no static sharing, outlining, layout or form-selection rule crosses the
fetch cliff on BP/Vortex.** Remaining structural options: a much smaller slow-path code shape (fewer bytes per four-state unit: loops over
plane limbs / a compact table-driven evaluator for slow runs), or fewer executed bytes per cluster run in the fast path.

## 20. v9-xcompact: compact slow-path shape -- negative, and bounded

All 42 `Qn` ops out of line: Vortex +105 % cycles / +94 % instr / ic_fill 2.17 -> 5.63 G; BP +55 % / +41 % / 1.02 -> 2.31 G (kernels are per
op x plane type x width x crate, constants no longer fold). Six ops only: Vortex +75 %. A table evaluator is bounded out: BP's FAST path alone
executes ~1013 KB (vs 1 MB L2; two-state 756 KB), so even a zero-byte slow path leaves BP at the cliff; the slow path is only 30 % (BP) / 51 %
(Vortex) of the beyond-L2 fills (ceiling ~-13 % / ~-30 %) and an evaluator's instruction cost eats most of it.
**State after the footprint work:** the remaining four-state gap on BP and Vortex is the executed code size of the dual-path design (fast path
~1.34x two-state executed bytes plus the slow path). No static single-thread rule tried (sharing, outlining, layout, form selection, cluster
size, compact slow shape) closes it. A profile-guided layout does (C906 -43 %, v9-xt) but profiles are excluded from the default build.

## 21. MAKE IT FIT (user directive 2026-11-17): the code is duplicated per instance

BlackParrot generated source with every digit stripped (upper bound of "same code modulo instance"): `u_f` 10.46 -> 2.28 MB unique (4.6x),
`u_s` 13.96 -> 5.35 MB (2.6x), `u`/`u_qn`/`u_qc`/`u_qx` 11.1 -> 0.65 MB; clusters `dc` 6.76 -> 5.26 (1.3x), `dc_x` 2.52 -> 1.88, `crun` 1.22 -> 1.22.
We flatten the hierarchy and emit each instance's unit logic separately (Verilator emits per module and passes `this`); clusters mix units
of different instances. Table-indexed sharing (sshare) failed because each field goes through an offset table; v9-pinst's per-instance
layout was never combined with code sharing. -> lane v9-perdef: per-instance contiguous state + one copy of each unit per definition
called with the instance base pointer. Target: BP executed ~1.9 MB -> toward 1 MB together with v9-selfpgo's layout.
**Correction (v9-perdef):** the 4.6x applied to the standalone `u_f`/`u_s` functions, not to the code that runs: the fast path executes
units as inline blocks inside the cluster bodies (`dc`/`dw`), fused with change compares and marks. Over the 17 549 such blocks (4.84 MB
source) erasing what a per-instance layout makes equal removes only 4 %; erasing every variable id 30 % (~200 KB executed at best). Measured:
pinst + per-definition sharing of 20 424 units: executed footprint unchanged (1886 vs 1880 KB of lines), +3 % cycles, +5-8 % ic fills.
Per-definition code does not make it fit. Executed BP footprint ~1.45 MB of bytes (fast ~1.0 MB, `dw` 556 KB alone) vs two-state 756 KB.
The open bet is v9-selfpgo: layout packs the HOT working set, which is smaller than the bytes executed once per iteration (C906 PGO cut
beyond-L2 fills 41 -> 8 per 1000 instructions).
