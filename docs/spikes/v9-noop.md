# v9-noop: the cluster runs that change nothing, classified; bit-level backward edges remove the largest exactly fixable class (BlackParrot cycles -6.8 %, EL2 -2.8 %)

Base 1fe09f4e + v9-text (main with v9-bpx's slice marks for wide four-state variables). LRM default (four-state), harness command lines (`tools/bench/v9hot/gen.py`). Measurements: `cycles:u` / `instructions:u`, **min / median of 9 interleaved
runs on CPU 15** (31 idle), Verilator 5.053 (RTLMeter `Vsim`) in every set, stdout md5 equal base = new in every row; CPUs 12-15,28-31; scratch `/mnt/ssd/carc-lanes/v9-noop` (deleted at hand-back).
The brief's "35 % of the cluster runs change nothing (65 M of 183 M)" is the figure of the base before v9-bpx; on this base BlackParrot 1x1 cmark has **163.26 M cluster runs, 118.05 M that change an output, 45.2 M (27.7 %) that do not.**

## 1. Instrument (measurement only, generation-time env; commit 6a4530f4)

`CARC_PROF_CL=<p>` + `CARC_PROF_WAKE=<p>.wk` (v8-wake) wraps every cluster: at entry it compares each state variable the cluster reads with its value at the end of the cluster's previous run and classifies it by the bits the cluster reads:
**real** (a read bit changed), **slice** (only bits nobody in the cluster reads changed: mark grain), **none** (nothing the cluster reads changed since its last run: it was marked without a change), **first**; at exit the run is
**out-changed**, **unmarked-only** (a trigger-source clock changed; needed) or **wasted** (nothing changed). The instrument did not compile on four-state designs; now it handles split two-plane variables (value and unknown plane are two sources, `#v` / `#x`), takes the read
intervals from the narrowed sets the slice marks use (`Unit::reads_narrow`, so `slice` is exact) and records per cluster whether it has a self-marking output (`sr`). Scripts: `tools/bench/v9hot/wkclass.py` (class table, sole-variable attribution, concentration), `wknone.py`
(clusters of the no-input-change runs), `meas15.py` (the measurement loop).

## 2. Classification of the runs that change nothing

(a)-(f) of the brief map onto the classes as follows: (a) equal-value store marks anyway, (d) a clocked arm marks targets that did not change, (e) X re-marks -> **none** (the wrapper compares both planes, so an X-only change is *real*) ; (b) mark coarser than the read -> **slice**;
(c) input changed, outputs masked -> **real & wasted**; (f) settle iterations / self re-runs -> **none in a self-marking cluster** (`sr`).

| | BlackParrot 1x1 cmark | C906 memcpy (3 it) | Vortex mini saxpy |
|---|---:|---:|---:|
| cluster runs | 163 256 196 | 2 508 849 | 164 347 345 |
| runs that changed an output | 118.05 M (72.3 %) | 1.35 M (53.9 %) | 121.18 M (73.7 %) |
| unmarked-only (clock sources; needed) | 1.89 M (1.2 %) | 0.10 M (4.0 %) | 0.64 M (0.4 %) |
| **wasted** | **43.23 M (26.5 %)** | **1.15 M (45.9 %)** | **42.53 M (25.9 %)** |
| (c) real & wasted (masked) | 34.25 M (21.0 %) | 1.04 M (41.3 %) | 33.42 M (20.3 %) |
| (f) none in self-marking clusters | **8.84 M (5.4 %)** | 0.009 M (0.4 %) | **8.71 M (5.3 %)** |
| (a)(d)(e) none in the other clusters | 0.14 M (0.09 %) | 0.105 M (4.2 %) | 0.40 M (0.2 %) |
| (b) slice (mark grain) | 0 | 1 926 (0.08 %) | 0 |
| first run | 263 | 504 | 274 |

Also: runs with *no* read variable changed and an output changed (conservative X-plane / array flags of the cluster, not a wasted run): BlackParrot 0.77 M (0.5 %), Vortex 5.67 M (3.4 %).
Step weight (BlackParrot, steps run 2 288 M): wasted none 8.3 %, wasted real 21.1 %.

* **(f) is the largest class that can be removed exactly**, in the two designs that have it: 98 % of BlackParrot's no-input-change runs sit in clusters that mark themselves. The shape is the prefix scan / one-hot encoder tree (`bsg_scan`, `bsg_encode_one_hot`,
  `bsg_priority_encode`, HardFloat `lowMask`): a vector written one bit field per step and read by the next step. The cluster reads `t` before the last writer of `t`, so the variable-level `self_remark` marks the cluster itself on any change and the dirty walk runs it a
  second time; that run finds the state exactly as the first left it. 200 clusters carry the class; the top ones are 24-step clusters that run twice per cycle (`runs = 2 x cycles`, half of them wasted).
* **(c) masking is the bulk (79 % of the wasted runs in BlackParrot, 91 % in C906) and has no exact mark rule**: 70 % of it has one changed variable (narrow 15.9 M, wide 7.9 M runs, the wide ones are the register-file and one-hot select vectors at their narrowed grain), the rest several;
  the changed variable is a pipeline register or decode vector (`dcache.decode_tv_r` 1.5 M, `wbuf_entry_out` 1.0 M, `tag_mem_addr_li` 0.9 M ...) whose readers' outputs really do not change, and 69 % of the steps of such a run are neighbours of the direct readers (v8-wake). Removing it needs per-step wake
  tracking (the cluster granularity, measured by `CARC_CLUSTER` 16/20/24: +14/+16/+28 % cycles on this design) or evaluating conditions before the run; neither is a mark rule.
* **(b) is refuted**: with the narrowed intervals a run woken only by bits nobody reads is 0 in BlackParrot and Vortex and 0.08 % of C906 (the slice marks of v8-wake / v9-bpx already do it).
* **(a)(d)(e): 0.09 % of the runs in BlackParrot**: clocked commits already compare before marking (`ch = (new != old) as u64 .wrapping_neg(); s.dm[..] |= ch & mask`, one flag per distinct mark set). C906's 4.2 % are 105 K runs in non-self-marking clusters (not traced further; small in absolute terms).
* C906's no-change runs are 91 % masking: its cost is not in this class.

## 3. The rule: a backward edge is decided by bits (`CARC_NO_BACKEDGE=1` off)

`stat.rs`, new closure `bit_back(v, lo, hi)`: the cluster `lo..hi` has a backward edge on `v` when some step `i` reads bits of `v` that a *later* step `j > i` writes. `self_remark(v)` (a reader before the last writer of `v`) is now that variable-level condition **and** `bit_back`. The read ranges
are those of the slice marks (`unit_reads_of`: narrowed sets, copy and selection forwardings re-rooted, `Whole` when the analysis has no range), the write ranges those of `Unit::writes`; a unit of another definition, a variable the analysis gives no range for and a non-blocking write are the whole variable. Intervals are logical bits,
the same for both planes of a two-plane variable. A cluster that no longer self-marks takes the late snapshot (compare right after the last writer) like any output and does not re-run.

Why it is exact: a cluster runs its steps once in schedule order. A step's result can be stale after the run only if a later step of the same cluster changes bits that step read: no such overlap, no staleness, nothing to re-run. A prefix chain or an encoder tree written one field per step reads the fields written *before* it (the schedule orders
them), never the later ones. Edges that cross clusters keep their dirty-walk marks. A cluster that keeps any edge (a reverse-ordered chain, a true feedback) keeps its self mark exactly as before.

Assumptions the rule rests on (both already carried by the slice marks): the analysis' read and write ranges are supersets (`footprint.rs`: a constant select narrows exactly, a non-constant select keeps the interval of the prefix before it and marks the access inexact, so a dynamic-index write is the range it may touch and a read the same), and a `CombStep::Loop` step (members iterated to a fixed point inside the step) is treated as the whole variable.

**Checking build (`CARC_BACKEDGE_CHECK=1`, generation time):** a cluster whose variable-level edges were *all* dropped runs its body twice and aborts if the second pass changes the value or unknown plane of any variable it writes (a pass that finds something to change is a wake the rule lost). Full runs of the final code: **BlackParrot cmark 142 clusters wrapped, `[BSG-PASS]`; EL2 dhry 300 15 clusters, completes; Vortex saxpy 60 clusters, completes; no abort.**
(The first version of the check wrapped clusters that kept one edge and aborted on BlackParrot cluster 332: its steps read `vs0` before a later step writes it, a kept edge, so the second pass legitimately changes `v`; the condition now excludes clusters that keep an edge. That abort was a wrong check, not a lost wake.)

Test (`xspec.rs`, `tests/sv/backedge.sv`, `a_backward_edge_is_decided_by_bits_not_by_variable`, eight-step clusters, `CARC_XB_CHECK=1`): `t` is a prefix chain written in dependency order (a variable-level edge, no bit-level one), `u` the same chain written in the *reverse* order (a true bit-level edge: each step reads the bit the next step writes, one pass settles one bit), plus a latch across the two bits of one variable.
Native == interpreter with the rule on and off; fewer cluster runs with the rule (`CARC_PROF_CL` counts; `t` loses its self mark, `u` keeps it); the checking build runs to the end with the interpreter's output and contains the check; and **the unsound rule (`CARC_BACKEDGE_UNSAFE=1`, no edge is ever found) produces output that differs from the interpreter**
(the reverse chain is left after one pass), which is the "would catch a missed wake" evidence. `v9-bpx`'s slice reducer pins `CARC_NO_BACKEDGE=1` for its self-mark part (its fields are disjoint, so the new rule removes the very self mark it counts).

## 4. Result

Runs (`CARC_PROF_CL`): BlackParrot **163.26 M -> 154.44 M (-5.4 %)**, steps run 2 288 M -> 2 099 M (-8.3 %), no-change runs 45.2 M -> 36.9 M (27.7 % -> 23.9 %), none-in-self-marking runs 8.84 M -> 0.30 M; changed runs 118.05 M -> 117.55 M (0.5 M fewer; consistent with second passes whose conservative unknown-plane compare flags counted as a change, not traced further). Vortex 164.35 M -> 160.65 M (-2.3 %; none-in-self-marking runs 8.71 M -> 5.01 M). C906 unchanged (2.509 M).

Cycles / instructions, same binary with `CARC_NO_BACKEDGE=1` as base (min / median of 9 interleaved runs on CPU 15; ratios to Verilator 5.053 in the same set):

| workload | base cycles G | new cycles G | new / base | instr G base -> new | new / Verilator (cycles min, instr) |
|---|---|---|---:|---|---|
| BlackParrot cmark 1 | 37.202 / 37.508 | **34.660 / 35.042** | **-6.8 % / -6.6 %** | 65.352 -> 59.559 (-8.9 %) | 2.527x, 1.467x (was 2.712x, 1.610x) |
| EL2 dhry 300 (`EL2_tb_top.sv`) | 3.278 / 3.320 | **3.187 / 3.222** | **-2.8 % / -2.9 %** | 8.905 -> 8.710 (-2.2 %) | 0.867x, 0.877x (was 0.892x) |
| Vortex mini saxpy 1 | 78.146 / 78.617 | 77.776 / 79.116 | -0.5 % / +0.6 % | 139.248 -> 138.742 (-0.4 %) | 2.936x, 1.820x |
| C906 memcpy 101 | 4.454 / 4.721 | 4.580 / 4.657 | +2.8 % / -1.4 % (spread of the set is +-3 %) | 6.745 -> 6.730 (-0.2 %) | 1.628x, 1.084x |
| Servant serv dhry 20 | 15.975 / 16.028 | 16.010 / 16.090 | +0.2 % / +0.4 % (noise) | 53.028 -> 53.028 (identical) | 1.263x, 1.241x |

Verilator cycles in the sets: BlackParrot 13.717 G, EL2 3.675, Vortex 26.490, C906 2.812, Servant 12.680. stdout md5 equal base = new in all five rows. C906 and Servant do not have the shape (no self-marking no-change runs), Vortex has it at a smaller share than the census suggests (see 5).

## 5. Left open

* **Vortex keeps 5.0 M of its 8.7 M self-marking no-change runs**: its `VX_find_first` / arbiter trees are written in the *reverse* order, a step reads the bits `(4,12)` that the next step writes `(4,8)`: a true bit-level backward edge, so the cluster needs several passes (up to one per level) and the rule keeps it. The scheduler orders the steps of a
  variable-level cycle without looking at bits; ordering them by the bit-level dependencies (a topological order of the steps within the strongly connected component) would make these clusters single-pass and the rule would then remove the edge. Not done: a scheduler change, and the same tools (`CARC_BACKEDGE_LOG=1` prints the per-step read / write ranges per decision) find the clusters.
* **(c) masking, 21 % of the runs**: no exact mark rule exists; per-step wake tracking or a finer cluster contract is the only lever and `CARC_CLUSTER` smaller/larger measured negative (v9-bpx 5.1: +14 .. +28 %).
* The 0.77 M (BlackParrot) / 5.67 M (Vortex) runs whose inputs did not change but whose outputs did (conservative unknown-plane flags): not traced.
