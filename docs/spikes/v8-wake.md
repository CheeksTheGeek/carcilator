# v8-wake: clusters woken for nothing (VeeR-EH1, EL2, EH2, E902, C906, OpenTitan)

Lane v8-wake, 2026-11-07, branch `lane/v8-wake` from `lane/v8-cone` (main 16453e5 + the cone switches). v8-cone found
that on EH1 hiperf 4 727 comb steps per cycle run in clusters that change an output in 3.4 % of their runs and that
on EH1 asic 47 % of cluster runs change nothing. This lane measures **why those clusters run** and removes the two
largest causes.

## 0. Result in one paragraph

The wakes are not random. Two causes carry most of the measurable waste and both are structural, so they can be cut
without a profile:

1. **Clock fan-out into mixed clusters** (EH1 asic: 34 % of the runs that change nothing, 11.8 % of all steps run):
   the gated-clock `clk & en` steps read the clock, the clock toggles twice per cycle, and each such step sits in a
   32-step cluster with unrelated cold steps that therefore run twice per cycle too. Fix: `CARC_CLKSEP` (default on)
   gives the steps that read a clock input their own clusters. EH1 asic: 12.6 % fewer cycles, 13.5 % fewer instructions.
2. **A wide variable woken as a whole** (EH1 hiperf: 48 % of the runs that change nothing, 32.7 % of all steps run):
   the 2048-bit `bht_bank_sel` is written one bit per step (a one-hot decode) and read one bit per step by 4 096
   readers in 257 clusters; any bit change wakes all 257 clusters (the mark is per variable). Fix: `CARC_SLICE_MARKS`
   (default on) compares the byte pieces at the writing cluster and wakes only the readers of the changed bytes.
   EH1 hiperf: 18 % fewer cycles, 11.8 % fewer instructions.

Mark granularity inside a *narrow* variable, a same-value rewrite without compare, and a clock-derived enable read
under a condition were each measured and are **not** causes here (section 2). What remains (section 5) is logic
masking: a read value really changes and the readers' outputs do not, which only per-step wake tracking could remove.

## 1. Instrument: `CARC_PROF_WAKE=<file>` (generation time, measurement only)

Every cluster function `dc<c>` is wrapped. At entry the wrapper compares every state variable the cluster reads
(not the fused locals) with its value at the end of the cluster's previous run, and classifies each by the bits the
analysis says the cluster reads (`Unit::reads` intervals of the steps that read the variable):

* **real**: a read bit changed since the last run (the wake was justified by a value);
* **slice**: only bits no step of the cluster reads changed (mark granularity);
* **none**: nothing the cluster reads changed (a mark without a change: a same-value write, a glitch back);
* **first**: the first run.

At exit it compares the written variables and records the run outcome: an output **with a mark** changed (what the
existing `CARC_PROF_CL` calls changed), only an **unmarked** variable changed (a trigger-source clock written by a
step; its readers are the edge samplers in `static_eval`, which have no mark), or **nothing** changed
(the run was wasted). Counters are kept per cluster, per read variable (real / slice, and the same restricted to
wasted runs, and "this was the only variable that changed"). `<file>` is the map, `<file>.steps` the reads and
writes of every step, `<file>.wake` the counters. The scripts that turn the counters into the tables below are not committed.

Cross-check against v8-cone's `CARC_PROF_CL`: EH1 asic 243.1 cluster runs and 7 763 steps per cycle (identical),
hiperf 394 / 12 594, default 171 / 5 448. v8-cone's 53 % of asic runs that change no marked output is
the sum of the 34.4 % that change nothing and the 18.7 % that change only an unmarked variable below.

## 2. Census (EH1, dhry +iterations=300, base build)

"Wasted" = the run changed no variable it writes, marked or not. "Steps" are steps run per design cycle.

| | EH1 asic | EH1 hiperf | EH1 default |
|---|---:|---:|---:|
| cluster runs per cycle | 243 | 394 | 171 |
| steps run per cycle | 7 763 | 12 594 | 5 448 |
| runs that changed a marked output | 46.9 % | 31.2 % | 68.0 % |
| runs that changed only an unmarked variable (clock gates) | 18.7 % | 0.8 % | 1.6 % |
| **wasted runs** | **34.4 %** (2 666 steps, 34.3 % of steps run) | **67.9 %** (8 555 steps) | **30.4 %** (1 643 steps) |

Cause of the wasted runs (share of wasted runs / share of all steps run). "Sole" = exactly one read variable changed
in that run, so the attribution is exact; "several" = two or more changed, not attributable to one cause.

| cause | EH1 asic | EH1 hiperf | EH1 default |
|---|---:|---:|---:|
| A. clock fan-out: `core_clk` is the only change | 34.3 % / 11.8 % | 0 | 0 |
| B. wide variable (>= 128 bit) is the only change | 2.6 % / 0.9 % | **48.1 % / 32.7 %** | 8.5 % / 2.6 % |
| C. another single variable is the only change | 25.6 % / 8.8 % | 15.4 % / 10.5 % | 36.7 % / 11.2 % |
| D. several variables changed | 37.6 % / 12.8 % | 36.5 % / 24.8 % | 54.8 % / 16.4 % |
| mark granularity inside a narrow variable (class slice) | 0 | 0 | 0 |
| mark without any change (class none) | 0.1 % | 0.03 % | 0.1 % |
| first run | 0.001 % | 0.001 % | 0.003 % |

Reading:

* **Slice and none are zero.** Every wasted run was woken by a bit the cluster really reads having changed. A
  narrow variable is never marked for a bit nobody reads, and no write-site marks without comparing (all state
  stores compare; only arrays mark unconditionally and none is hot here). The first two hypotheses of the brief
  (mark granularity, same-value write) are refuted on narrow variables.
* **A (EH1 asic).** 36 clusters read `core_clk` (439 of their 1 152 steps do; the others are cold neighbours). All 36
  run on every clock toggle (207 405 = 2 x 103 697 cycles) and in every one of those runs nothing they write changes
  (4.5 M of the 7.5 M also have the gated clock itself change, which is unmarked and needed; the remaining 2.97 M are
  pure waste). 31 % of the steps in those runs are readers of the clock, 69 % are neighbours.
* **B (hiperf).** `bht_bank_sel` (2048 bit) is written by 2 048 steps in 65 clusters (`bht_bank_sel[i][k][j] =
  wr_en & wr_addr == j ...`, one bit each) and read by 4 096 steps in 257 clusters, each by a constant one-bit select
  (`w_get(&v, 2048, 2047, 1)`). The one-hot address moves every other cycle, which flips two bits and wakes all 257
  readers. That one variable is 38.8 % of the wasted runs, `bht_bank_wr_data` (4096 bit, the same shape) another 9.1 %.
  The analysis already knows the read is one bit, but only `CARC_NARROW_READS` (off) records it, and that switch
  also changes the schedule (hiperf with it: +60 % cycles, instructions 20.4 G against 12.5 G), which is why it is
  off. The fix keeps the schedule and uses the narrowed sets for the marks only.
* **C, D.** The long tail: pipeline registers (`lsu_pkt_dc5`, `ifu_ic_rw_int_addr_ff`, `dec_csr_wraddr_wb`, the BHT
  write address/data) whose readers' outputs do not change. In the sole-change runs 31 % of the steps run are direct
  readers of the changed variable and 69 % are neighbours in the cluster (asic: 520 against 1 149 steps per cycle).
  This is logic masking (a changed value that the downstream logic ignores) plus cluster neighbours; section 5.

## 3. Fixes (each behind a switch, default on, red-first reducer test)

### 3.1 `CARC_NO_CLKSEP=1` (default on): clock readers get their own clusters

`stat.rs`, before the clusters are cut: the order of the comb steps is recomputed by the existing dependence-keeping
list scheduler `fuse::activity_order` (the one `CARC_PGO` uses; RAW/WAR/WAW of the original order are kept, so the
evaluation is the same) with a **static class**: 1 when the step reads a trigger source that no step writes (a clock
input, `trig_top`), else 0. The scheduler fills each 32-step cluster from one class. No profile is needed.
Designs without such steps get the schedule's own order back (the scheduler picks the first ready step by original
index; hiperf's generated source is byte-identical with and without the switch).
Test: `static_path::clock_reading_steps_get_their_own_clusters` (`sv/clksep.sv`: three gated clocks interleaved
with cold wires, `CARC_CLUSTER=4`, cluster runs counted with `CARC_PROF_CL`, native == interpreter in both modes).
Red first: with the switch not yet implemented the counts were 440 and 440.

### 3.2 `CARC_NO_SLICE_MARKS=1` (default on): readers of a wide variable are woken by the changed bytes

* `carc-analyze` (separate commit, outside the lane's area): `Footprint::reads_nd` / `Unit::reads_narrow` = the read
  set with every constant bit/part select of a variable narrowed (`needed_bits`, the code `CARC_NARROW_READS` uses),
  computed in addition to `reads`, which stays whole-variable so the schedule is unchanged. Everything that is not a
  plain `read; extract` (calls, loops, dynamic selects, aggregates, triggers) is mirrored whole.
* `stat.rs`: for each non-array two-state variable wider than 128 bit (so not in a region block) whose comb readers
  all have analysis intervals, the variable is cut into **pieces**: maximal byte ranges with the same set of reader
  clusters (cut points = the readers' byte intervals rounded out to bytes). A variable with 2..1024 pieces is
  sliced (`CARC_SLICE_MAX`). The writer cluster keeps its entry copy but, instead of one flag for the variable,
  compares only the pieces that overlap the bytes its steps can write (`Unit::writes` intervals; unknown -> all pieces)
  with `track::ne_range` (new, `carcilator-rt`) and ORs each piece's marks: the dirty bits of that piece's reader clusters
  (not the writer's own), plus the clocked/output/trigger marks of the variable, which every piece carries. Pieces with
  the same mark set share a flag, so the existing mask arithmetic is unchanged. Exactness: a reader is woken when
  any byte of its (byte-rounded, superset) interval changed; a reader whose step uses any form the analysis does not
  narrow reads the whole variable; other writers (clocked units, non-blocking commits, dynamic code) still mark the
  whole variable. Self-remarking outputs, quad-state variables, arrays and designs with `CARC_LM` are not sliced.
  Test: `static_path::wide_variable_wakes_readers_by_byte` (`sv/slicemarks.sv`: a 256-bit vector written and read
  one bit per assign, clusters of 8, cluster runs counted with `CARC_PROF_CL`, native == interpreter in both modes).
  Red first: a first version of the test failed with equal counts because its readers also read a toggling register;
  fixed in the test (not in the generator) and the count then differs.
  On hiperf 152 `ne_range` sites are emitted.

## 4. Same-binary A/B

One carcilator binary generated every column (the switch is a generation-time environment variable;
`base` = `CARC_NO_CLKSEP=1 CARC_NO_SLICE_MARKS=1`, `clk` = only 3.1, `slc` = only 3.2, `cs` = both = the new default).
`perf stat -e cycles:u,instructions:u`, one pinned CPU, min of 5 interleaved rounds, stdout md5 of the non-`- ` lines
identical in every row. Workloads: EH1/EL2 dhry `+iterations=300`, EH2 dhry 300, E902 cmark 1, C906 memcpy 150.
Cells: cycles G / instructions G (ratio of cycles to base).

| design | base | clk | slc | cs (default) |
|---|---|---|---|---|
| EH1 asic | 4.178 / 12.448 | 3.653 / 10.767 (**-12.6 %**) | 4.200 / 12.450 (+0.5 %) | 3.771 / 10.765 (-9.7 %) |
| EH1 hiperf | 4.475 / 12.456 | 4.845 / 12.456 (identical code, layout noise) | 3.671 / 10.984 (**-18.0 %**) | 3.695 / 10.984 (-17.4 %) |
| EH1 default | 2.510 / 7.980 | 2.493 / 7.980 (-0.7 %) | 2.513 / 7.978 (+0.1 %) | 2.483 / 7.978 (-1.1 %) |
| EL2 asic | 6.661 / 20.049 | 6.655 / 19.974 (-0.1 %) | 6.669 / 20.050 (+0.1 %) | 6.633 / 19.974 (-0.4 %) |
| EH2 default | 5.919 / 17.213 | 5.868 / 17.213 (-0.9 %) | 5.773 / 17.123 (-2.5 %) | 5.745 / 17.123 (-2.9 %) |
| E902 | 4.222 / 12.292 | 4.243 / 12.342 (+0.5 %) | 4.200 / 12.292 (-0.5 %) | 4.225 / 12.342 (+0.1 %) |
| C906 | 2.324 / 5.485 | 2.349 / 5.485 (+1.1 %) | 2.337 / 5.481 (+0.6 %) | 2.386 / 5.481 (+2.7 %) |
| OpenTitan hello (full run) | 7.617 / 18.247 | | | 7.671 / 18.229 (+0.7 %, instructions -0.1 %: noise) |

Noise: cycles on this box move with the binary layout even for identical code. EH1 hiperf `base` and `clk` have
byte-identical generated Rust (`cmp` of `main.rs`) and the same 12.456 G instructions, yet 4.475 and 4.845 G cycles;
C906 `cs` has fewer instructions than `base` and 2.7 % more cycles. Instructions are the stable column; the cycle
cells within about 3 % of base with equal instructions (EL2, EH1 default, E902, C906) are noise, not a loss. The only
rows with more instructions than base are E902 `clk`/`cs` (+0.4 %, 50 M of 12.3 G): the reordered clusters change
the composition a little; cause not investigated.

Post-fix census (same method, defaults on): EH1 asic 243 -> 194 cluster runs and 7 763 -> 6 199 steps per cycle
(-20 %); wasted runs 34.4 % -> 26.8 %; cause A 11.8 % -> 0.6 % of steps. EH1 hiperf 394 -> 266 runs and 12 594 ->
8 510 steps per cycle (-32 %); cause B 32.7 % -> 0.3 %.

## 5. What is left (not done)

* **Logic masking and cluster neighbours (C, D)**: 27 % (asic) / 53 % (hiperf) / 30 % (default) of the steps run
  are still in runs that change nothing; a changed pipeline register wakes readers whose outputs do not change, and
  the other steps of their clusters. Only per-step wake tracking (a dirty bit per step or a cheap compare of each
  step's inputs) or an exact-profile order (v8-pass `CARC_PGO`, -17 % on asic) removes them; none is free.
* **Variables of 65..128 bit** (a `u128`) are not sliced: they may sit in a region block whose compare is per block.
  EH1 default has `bht_bank_sel` at 128 bit (6.4 % of its wasted runs); a piece map over the block bytes would do it.
* **Several variables changed together (D)** is a third of the wasted runs on every design and cannot be split with
  the sole-change counters; a per-run changed-set histogram would tell which pairs (pipeline stage registers that
  move together) dominate.
* The clock fix keys on the trigger sources no step writes; designs whose clock is a written gated clock fan out of
  one root the same way and are not separated (E902/C906 show nothing there).

## 6. Regress

Scheduling filter (401 tests), native and interpreter, binary of this branch with the defaults on, `-j 4`:
native 284 pass, **0 pass->fail** against `sched_n.tsv`; interpreter 268 pass, 0 pass->fail against
`docs/regress-status-v2.tsv` (`t_scheduling_2` fails in both, as in `sched_i.tsv`). Crate tests: `cargo test --release -p carc-codegen-native` (66 test binaries, all pass), `-p carc-analyze -p carcilator-rt` pass; clippy `-D warnings` clean on the three touched crates. OpenTitan builds (default on vs both off) took 4m21s and 5m39s.

## 7. Files

`crates/carc-codegen-native/src/stat.rs` (`CARC_PROF_WAKE`, clock class, slice marks), `fuse.rs` (`clksep_enabled`),
`tests/static_path.rs`, `tests/sv/clksep.sv`, `tests/sv/slicemarks.sv`; outside the native generator, in a separate
commit: `crates/carc-analyze/src/{footprint,units}.rs` (`reads_narrow`), `crates/carcilator-rt/src/native/track.rs`
(`ne_range`).
