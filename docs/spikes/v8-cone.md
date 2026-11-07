# v8-cone: evaluating a group of comb logic as straight-line code

Lane v8-cone, 2026-11-07, base main 16453e5. Pinned single CPU, `perf stat -e cycles:u,instructions:u`, min of 5
interleaved rounds, same binary for every column (the switch is a generation-time env var); stdout identical
(md5 of non-`- ` lines) in every row.

## 0. Result in one paragraph

The idea (merge busy clusters into one function, wires in locals, one change check at the group's outputs) is
**implemented behind `CARC_CONE=1` and does not pay without a profile**. The no-profile rules lose on most designs
(`CARC_CONE=1`: EH1 asic +14 % cycles, EL2 +28 %, OpenTitan +86 %; the better `CARC_CONE=2` wins 9-10 % on EH1 hiperf but
loses 4-29 % on asic, default and EL2). A profile oracle (knows which clusters run in the same rounds) gains 4 % on EH1
asic, 6 % default, 15 % hiperf and nothing on EL2/E902. The loss is measured (section 5): a merged group runs whenever
any member is woken, and cluster runs per design cycle range 0 .. 3.75 (several evaluation rounds), so merging makes
steps run that did not need to (EL2: +37 % steps per cycle), while the tracking saved is small because the busy
clusters feed colder consumers outside the stretch. What moves EH1 asic is *which steps share a cluster*: the
exact-profile order of v8-pass gives -17 % cycles, which no static predictor delivers. Default stays off; no
compile-time rule is proposed because none wins everywhere.

## 1. Design

### 1.1 What a group is

Today a cluster is 32 consecutive steps of the topological order (`CARC_CLUSTER`), has one dirty bit `dm`, and its
function takes a snapshot of its outputs at entry and diffs at exit (`track::snap/diff`, 16-byte compares), or
per-output late flags; a variable written and read only inside the cluster is a local (`fuse.rs`, `fv<N>`).

A **group** (cone, region) is a run of consecutive base clusters emitted as ONE cluster function:
* dirty bit: the one of the merged cluster (`cl_start` is variable-size already: `v8-cluster` mode 4), so the group
  wakes when a variable read by any member is marked, which is the union of the members' wakes;
* all member steps run in topological order, straight-line;
* a wire written and read only inside the group is a local (`fuse_locals` is computed per cluster over the new
  boundaries), so it is neither stored nor snapshotted nor compared; only the variables something outside the group
  reads (an *output*) keep storage and are compared (one block compare / flag per output group), and the marks of an
  output that is read by another member of the group are no longer set (`marks_parts(v, Some(c))` skips the cluster's
  own bit).
Implementation: `fuse::cone_merge` (pure: hot flags + sizes -> starts) and `fuse::cone_groups` (flags from the
rule), wired into the existing `domain_starts` hook of `stat.rs`; nothing in the emission changed.

### 1.2 Exactness (four-state, multi-driver, X)

The group does not change what any step computes. The steps keep the schedule's order (no reordering: RAW/WAR/WAW
preserved by construction), each step's text is the same text, the values are the same bits. What changes is
*when* a step runs: a step in the group runs when any member cluster is dirty, i.e. possibly when its own inputs did
not change. Running a pure comb step on unchanged inputs recomputes the stored value (same argument as for the
fixed 32-clusters: `docs/skipping.md`), so it is exact for every unit that is already allowed in a cluster
(four-state natives keep their masks, multi-driver nets are resolved by their own resolve units which are steps like
any other, X propagates through the same code). The units that must not re-run on unchanged inputs are the ones the
clustering already keeps out (Level units: `lg<N>`/`lm` memo, `sys_units`, dynamic units); they are not changed, a
group containing one still calls it in its place with the same `lmf` flag. Wire locals are only created under the
existing single-writer / all-readers-inside conditions. Native == interpreter is checked by the red-first test
(section 3).

### 1.3 Interaction with dirty marks downstream

Outputs are compared exactly as before (block compare or write flags, branch-free marks `s.dm[w] |= c & mask`), so
the change cut-off at the *group's* boundary is kept and a reader outside the group is woken only by a real change.
Inside the group the cut-off is lost: a member whose inputs did not change still runs when a sibling is dirty. That
is the whole price, and it is what section 5 measures.

### 1.4 Choosing groups at compile time without a profile

Inputs available statically: the wake domain of each step (set of root variables that can wake it, `fuse::wake_domains`),
the size, the outputs. The rule implemented: a base cluster is *hot* when the union domain of its steps holds at
least `CARC_CONE_T` roots (default 40); a maximal run of consecutive hot clusters (at most `CARC_CONE_MAX` = 256 steps)
becomes a group. The profile oracle (`CARC_CONE_PROF=<counts file of CARC_PROF_CL on the same base clustering>`,
`CARC_CONE_CYC=<evaluations>`) takes the cluster run rate instead: hot = rate in [`CARC_CONE_R`, `CARC_CONE_RMAX`]
(0.9 .. 1.15), the upper bound is needed because merging a cluster that runs 3 times per cycle with one that runs
once makes the second run 3 times (a first oracle without the bound ran 11046 steps/cycle where the base ran 7763
and was 27 % slower).

## 2. Counters per design (`CARC_PROF_CL`, base clustering, same workloads as section 3)

Share of the comb steps that run per design cycle, and how the clusters distribute by run rate (runs of the cluster
per design cycle). "wasted" = runs that changed no output.

| design (workload) | clusters | steps | steps run / design cycle | cluster runs / cycle | runs that change nothing | steps in clusters running >= 90 % of cycles | steps in clusters running 10-50 % (changed) |
|---|---:|---:|---:|---:|---:|---:|---|
| EH1 asic (dhry) | 308 | 9 839 | 7 763 (79 %) | 243 | 53 % | 5 322 (54 %) | 555 (35 %) |
| EH1 hiperf (dhry) | 914 | 29 242 | 12 594 (43 %) | 394 | 69 % | 2 497 (9 %) | 4 727 (**3.4 %**) |
| EH1 default (dhry) | 331 | 10 570 | 5 448 (52 %) | 171 | 32 % | 2 513 (24 %) | 604 (30 %) |
| EL2 asic (dhry) | 448 | 14 316 | 12 662 (88 %) | 397 | 67 % | 11 360 (79 %) | 762 (33 %) |
| E902 (cmark) | 355 | 11 348 | 962 (8 %) | 31 | 35 % | 98 (1 %) | 512 (73 %) |
| OpenTitan (hello, v8-pass) | 4 931 | ~148 k/eval | 93 runs per eval | | 37 % | not re-measured | |

Reading, per design, the a-priori estimate of what a "group the busy part" mode can gain:
* EH1 asic: 54 % of the steps sit in clusters that run on essentially every cycle, but those 99 clusters lie in 32
  runs of consecutive clusters (the longest run is 9), the rest of the topological order is interleaved with colder
  clusters. Tracking is 27 % of cycles (v8-codeq). Upper bound if every boundary between hot clusters vanished:
  the hot half of the tracking, 27 % x 54 % x (share of outputs that are internal, at most half) = **<= 7 %**.
* EL2 asic: 79 % of the steps are hot and EL2 is already 1.0x Verilator.
  Bound as above: <= 10 %.
* EH1 hiperf: only 9 % of the steps are hot; the 4 727 steps/cycle in clusters that run 10-50 % of the cycles and
  change an output in 3.4 % of the runs are the waste (96 % of those runs are for nothing). A grouping rule cannot
  remove them (the group would run as often as its busiest member); this is an activity problem.
* EH1 default: 24 % hot, bound <= 3 %. E902: 1 % hot, bound 0 and a merged group would run ~12 times too often.
* OpenTitan: 4 931 clusters, 93 runs per eval of 4 931: sparse (2 %); a merge can only add runs. Bound 0.

These estimates ignore the cost of running members that did not need to (section 5), so they are upper bounds.

## 3. Prototype: tests

* `fuse::tests::cone_merge_joins_runs_of_hot_clusters` (unit: runs merge, bound cuts, cold stay alone).
* `static_path::cone_groups_emit_one_straight_line_cluster` (`sv/fuse_internal.sv`, `CARC_CLUSTER=2 CARC_CONE=1
  CARC_CONE_T=0`): native == interpreter, fewer cluster functions (`fn dc`) and more locals (`let mut fv`) than
  without the switch. Red first: with `cone_enabled()` forced false the assertion failed
  (`(clusters, locals) off (3, 1) on (3, 1)`); green with the implementation.

## 4. Same-binary A/B

Variants (all generated by the same binary `carc5`; the only difference is the env var at generation time):
* **base**: `CARC_CONE` unset.
* **st**: `CARC_CONE=1` (the static rule, default `CARC_CONE_T=40`, groups of at most 256 steps).
* **or**: `CARC_CONE=1` with the profile oracle (`CARC_CONE_PROF` = counts file of a `CARC_PROF_CL` run of the same
  clustering, `R=0.6`, `RMAX=1.15`). Not shippable (needs a profile); it is the ceiling of the merge idea.
* **s2 / s0**: `CARC_CONE=2` (no profile; a cluster joins the group when it adds at most 10 % / 0 % to the group's
  wake-domain weight).

Workloads: EH1/EL2 dhry `+iterations=300`, EH2 dhry 300, E902 cmark 1, C906 memcpy 150, OpenTitan hello (full).
Cells are cycles:u G / instructions:u G, min of 5, ratio to base in parentheses (cycles).

| design | base | st (`CARC_CONE=1`) | or (oracle) | s2 | s0 |
|---|---|---|---|---|---|
| EH1 asic | 4.205 / 12.448 | 4.806 / 14.909 (**+14.3 %**) | 4.018 / 12.395 (-4.4 %) | 5.008 / 15.781 (+20 %) | 4.366 / 13.379 (+4 %) |
| EH1 hiperf | 4.462 / 12.456 | 4.577 / 13.186 (+2.6 %) | 3.805 / 11.591 (**-14.7 %**) | 4.027 / 12.548 (-9.7 %) | 4.054 / 12.117 (-9.1 %) |
| EH1 default | 2.497 / 7.980 | 2.684 / 8.867 (+7.5 %) | 2.347 / 7.849 (-6.0 %) | 2.676 / 9.067 (+7.0 %) | 2.588 / 8.358 (+3.4 %) |
| EL2 asic | 6.672 / 20.049 | 8.548 / 27.441 (**+28 %**) | 6.629 / 19.893 (-0.6 %) | 8.579 / 27.665 (+29 %) | 7.788 / 24.515 (+17 %) |
| EH2 default | 5.872 / 17.213 | 6.379 / 20.461 (+8.6 %) | | | |
| E902 | 4.227 / 12.292 | 5.207 / 15.659 (+23 %) | 4.231 / 12.402 (+0.1 %) | | |
| C906 | 2.375 / 5.485 | 2.603 / 6.430 (+9.6 %) | | | |
| OpenTitan hello | 7.780 / 18.247 | 14.473 / 34.875 (**+86 %**) | | | |

(Same-session base columns differ by up to 0.5 % between the two A/B batches of EH1 asic: 4.174-4.205.)
Every cell has the same stdout as base (md5 of the non-`-` lines).

Other measurements that fixed the picture (EH1 asic, cycles G, base 4.18):
* plain bigger clusters, no rule: `CARC_CLUSTER=128` 5.25, `512` 8.32 (instructions 16.8 / 27.6 G against 12.4).
* oracle without the upper rate bound: 5.01 (+20 %); with it 4.07 (-3 %); R=0.6, RMAX 1.15: 4.01-4.07.
* exact-profile activity order, v8-pass `CARC_PGO` (profile from a `CARC_CLUSTER=1` run, same workload):
  **3.49 G cycles, 10.29 G instructions (-17 % both)**, stdout identical. Merging the busiest clusters of that
  order adds nothing (3.52 at R=0.9; the hot clusters of the activity order are still not consecutive:
  `#` = hot `.###.#.#..#....................###..#.....#..#..`) and merging more loses (3.85 at R=0.32).

## 5. Why it does not win

Measured mechanism. `CARC_PROF_CL` on the merged build (EL2 asic, `CARC_CONE=2` s0): steps run per design
cycle **12 662 -> 17 396 (+37 %)**, the instruction increase (+22 %..+38 %) is the same number. A merged group runs
whenever *any* member is woken, and a design cycle holds several evaluation rounds (cluster runs per cycle range
0 .. 3.75; the wake-domain similarity of the members is no help because the rounds, not the roots, differ: in a later
round only a few members have a dirty input, the whole group re-runs). Every merge therefore costs
`(rate of the busiest member - rate of the other members) x its steps` extra steps, and a step is 8-10 instructions
while the tracking it saves is about 135 instructions per 607-instruction cluster (v8-codeq 2.4). Break-even needs the
members to run in the same rounds, which is a property of the dynamics, not of the netlist: the static domain weight
does not predict it (EH1 asic, clusters sorted by weight: fraction running on >= 90 % of cycles 0.26 .. 0.59 with no
trend; same finding as v8-cluster, AUC 0.65), and the oracle rule that does know it gains 4 % (asic), 6 % (default),
15 % (hiperf; there the merged clusters absorb a block of 10-50 %-rate clusters whose rate matches) and 0 on EL2/E902.

Why it lost where the earlier experiments lost: the fixed cost of tracking sits in each cluster's outputs and those
are mostly consumed *outside* the busy stretch (the hot clusters feed colder consumers), so merging neighbours
removes few outputs, while the cut-off that the merge gives up is exactly the 47-67 % of runs that change nothing.
Straight-line code inside a group is not the win either: fusion already makes every inside-wire a local, and v8-codeq
measured the statement code at +-1 instruction of Verilator; what Verilator avoids is not tracking inside blocks but
*doing nothing on cycles when nothing happens*, which it gets from the trigger vector, not from straight-line code.

What does move EH1 asic is the order, not the grouping: the exact-profile activity order (v8-pass) is -17 %.
That is the lever, and the open problem is the profile (section 6).

## 6. Not done / leads

* **Default stays off; no compile-time rule is proposed**: the best static rule (s0/s2) wins 9-10 % on EH1 hiperf and
  loses 4-29 % on asic/default/EL2, the weight rule (`st`) loses everywhere (+3 .. +86 %). `CARC_CONE=1/2` and
  `CARC_CONE_PROF` stay in the tree as measurement switches (`fuse::cone_groups`).
* The measured prize that no lane has a no-profile answer to: EH1 asic -17 % and hiperf -15 % from knowing which steps
  run together. A runtime-adaptive version is the thing to try next: count per cluster the runs that changed
  nothing in the first N evaluations (one counter per cluster, off the hot path when N is reached) and re-cluster at
  a quiescent point. It needs the model to regroup at run time (clusters are code), so the realistic form is a
  two-pass build (`CARC_PGO` from a short training run bundled in the build flow), not a lane of this size.
* Hiperf: 4 727 steps/cycle run in clusters that change an output in 3.4 % of their runs. Finding what wakes them (a
  clock-derived or enable variable that toggles without changing any value they read bitwise?) is the cheapest
  untested lead for that design.
* OpenTitan oracle was not run (the counting build took 78 min in v8-pass); the static rule result there
  (+86 %) is the reason to expect none.

## 7. Regress

Scheduling filter (401 tests; baselines `lanes-v8/sched_n.tsv`, `sched_i.tsv`, `docs/regress-status-v2.tsv`), binary
of this branch, `-j 4`:
* native default: 284 pass, 0 pass->fail.
* native with `CARC_CONE=1 CARC_CONE_T=0 CARC_CLUSTER=2 CARC_CONE_MAX=64` (every pair of 2-step clusters merged: the stress
  case of the switch): 284 pass, 0 pass->fail.
* interpreter: 268 pass; the only difference against `sched_i.tsv` is `t_scheduling_2`, which `docs/regress-status-v2.tsv`
  (the repository baseline) lists as failing already, and the interpreter does not read any file this lane touched.

## 8. Files

`crates/carc-codegen-native/src/fuse.rs` (`cone_enabled`, `cone_merge`, `cone_groups`, unit test),
`stat.rs` (the `cone_on` hook into `domain_starts`, and the oracle on the PGO order), `tests/static_path.rs`
(`cone_groups_emit_one_straight_line_cluster`). Nothing outside the native generator.
