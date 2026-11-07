# v8-wake2: the clusters that still run for nothing (VeeR-EH1, EL2, EH2, E902, C906, OpenTitan)

Lane v8-wake2, 2026-11-07, branch `lane/v8-wake2` from `lane/v8-wake` (301b7ee). v8-wake cut EH1 asic by 9.7 % and
hiperf by 17.4 % (clock-class clusters, byte-sliced marks of wide variables) and left 27 % (asic) to 53 % (hiperf)
of the steps run in clusters that change nothing (its causes C and D). This lane splits those two causes, tries a
no-profile cluster formation by read set, extends the slice marks to 65..128 bit, and looks at E902's +0.4 %.

## 0. Result in one paragraph

* **Census (section 1).** Neighbour waste (steps run that read none of the changed variables) is 64-71 % of the
  wasted steps of causes C and D on EH1 asic and default, and masking (the cluster reads the changed variable, the
  value computed does not change) is the rest. On hiperf it is the other way round: 72-87 % masking, because the
  waste is the BHT write port (six signals that change together, read by every bank's decode). Cause D is
  pipeline-stage registers that move together (`dec_i0_pc_d` + `dec_i1_pc_d`, `lsu_addr_dc2` + `end_addr_dc2`,
  `e1d..e4d`, `bht_wr_*`), not random sets.
* **Cluster formation by read set (section 2) loses.** `CARC_RDSEP` (a static class per dominant read variable in
  the `activity_order` scheduler) runs the same number of steps per cycle (EH1 asic 6 199 -> 6 223) or more and
  costs +0.3 .. +74 % instructions on seven of the eight designs (E902 +15 %, OpenTitan +74 %); the exception is
  EH1 hiperf (-0.2 % instructions, -6 % cycles, inside the layout noise of that design). Measurement switch, default off.
* **65..128-bit slicing (section 3) works as a mechanism and does not pay.** `CARC_SLICE_WIDE=1` removes
  97 steps per cycle (-1.8 %) on EH1 default and still costs +0.1 .. +0.5 % instructions on every design where it
  changes the code (C906 has no candidate: identical code). Default off.
* **E902 +0.4 % (section 4): cause found, no default fix.** 5 of 11 348 steps read a trigger source; the reorder
  for them alone moves every later cluster boundary. A minimum number of clock readers (`CARC_CLKSEP_MIN`) removes
  the E902 loss (back to the no-CLKSEP instruction count, byte-identical code) but removes EL2's equal gain (7
  readers, -0.4 %), so it is a switch, default 0.

**No default changes in this lane**: the generated source of every design is byte-identical to v8-wake's
(`cmp` of `main.rs`, v8-wake's final binary against this lane's, section 5).

Same-binary A/B (one carcilator binary, the variant is a generation-time environment variable; `perf stat -e
cycles:u,instructions:u`, one pinned CPU, min of 5 interleaved rounds, stdout md5 of the non-`- ` lines identical in
every cell). Workloads as in v8-wake: EH1/EL2 dhry `+iterations=300`, EH2 dhry 300, E902 cmark 1, C906 memcpy 150,
OpenTitan hello (full run). Cells: cycles G / instructions G (change of instructions against the default).
"default" is v8-wake's default and this lane's default (byte-identical code).

| design | default | `CARC_SLICE_WIDE=1` | `CARC_RDSEP=2` | `CARC_CLKSEP_MIN=16` |
|---|---|---|---|---|
| EH1 asic | 3.662 / 10.765 | 3.799 / 10.802 (+0.3 %) | 3.714 / 10.842 (+0.7 %) | identical code |
| EH1 hiperf | 3.622 / 10.984 | 3.637 / 11.032 (+0.4 %) | 3.404 / 10.963 (**-0.2 %**) | identical code |
| EH1 default | 2.503 / 7.978 | 2.566 / 8.010 (+0.4 %) | 2.591 / 8.002 (+0.3 %) | identical code |
| EL2 asic | 6.596 / 19.974 | 6.720 / 20.077 (+0.5 %) | 6.973 / 21.031 (+5.3 %) | 6.659 / 20.050 (**+0.4 %**) |
| EH2 default | 5.723 / 17.123 | 5.953 / 17.194 (+0.4 %) | 6.115 / 17.513 (+2.3 %) | identical code |
| E902 | 4.211 / 12.342 | 4.237 / 12.326 (-0.1 %) | 4.906 / 14.228 (+15.3 %) | 4.219 / 12.292 (**-0.4 %**) |
| C906 | 2.340 / 5.481 | 2.302 / 5.481 (identical code) | 2.539 / 5.714 (+4.3 %) | identical code |
| OpenTitan hello | 7.665 / 18.229 | 7.730 / 18.288 (+0.3 %) | 15.537 / 31.808 (+74 %) | not run (identical code expected: 0 readers) |

Notes on the cells. `SLICE_WIDE` and `RDSEP` cells on EL2 and E902 were built with the `CLKSEP_MIN=16` code path
active for `SLICE_WIDE` (their baseline is the `CLKSEP_MIN=16` cell: 20.050 / 12.292, so `SLICE_WIDE` is +0.1 % on EL2
and +0.3 % on E902 against it); `RDSEP` replaces the class vector and the guard does not apply. Cycle cells move with
the binary layout (v8-wake: identical code, 8 % apart): EH1 hiperf `RDSEP=2` at -6 % cycles with -0.2 % instructions
and C906 `SLICE_WIDE` at -1.6 % cycles with the same code are that noise. Nothing in the last three columns is
default on; the default column equals v8-wake's `cs` column (EH1 asic 3.771 / 10.765, hiperf 3.695 / 10.984,
default 2.483 / 7.978, EL2 6.633 / 19.974, EH2 5.745 / 17.123, E902 4.225 / 12.342, C906 2.386 / 5.481, OT 7.671 /
18.229: instructions equal to the digit, cycles within the layout spread).


## 1. Census: splitting C and D

Instrument: `CARC_PROF_WAKE=<file>` now also writes `<file>.wake.hist` (commit 9265838): per (cluster, set of read
variables that really changed since the cluster's last run) the number of runs and of runs that changed nothing; the
first 64 read variables of a cluster are tracked (runs whose only change is at index >= 64: 0.06 % of the wasted runs
on asic, 0.002 % hiperf, 0.03 % default). `tools/hist.py` (not committed) joins it with the step reads: of the
steps of a wasted run, those that read at least one changed variable are *masking* (the step ran on a real change
and computed the same value; an upper bound, it counts a step that reads another byte of the variable too), those
that read none are *neighbours*. EH1, dhry `+iterations=300`, defaults of v8-wake (clock class and slice marks on).
"Steps" are steps run per design cycle, wasted = the run changed no variable it writes.

| | EH1 asic | EH1 hiperf | EH1 default |
|---|---:|---:|---:|
| steps run per cycle | 6 199 | 8 510 | 5 430 |
| wasted steps per cycle (share of steps run) | 1 658 (26.7 %) | 4 468 (52.5 %) | 1 622 (29.9 %) |
| C, one variable changed: steps (share of run) / neighbour share | 727 (11.7 %) / 64 % | 1 350 (15.9 %) / 28 % | 732 (13.5 %) / 61 % |
| D2, two variables: steps / neighbour | 269 (4.3 %) / 71 % | 1 211 (14.2 %) / 24 % | 354 (6.5 %) / 70 % |
| D3-4, three or four: steps / neighbour | 315 (5.1 %) / 69 % | 1 460 (17.2 %) / 13 % | 286 (5.3 %) / 60 % |
| D5+: steps / neighbour | 344 (5.5 %) / 65 % | 447 (5.3 %) / 45 % | 250 (4.6 %) / 63 % |
| **neighbour waste, all of C and D** | **1 096 = 17.7 % of steps run** | **1 044 = 12.3 %** | **1 023 = 18.8 %** |
| **masking, all of C and D** | **559 = 9.0 %** | **3 424 = 40.2 %** | **599 = 11.0 %** |
| distinct (cluster, changed-set) pairs in D | 9 334 | 13 827 | 7 595 |

What the sets are (largest, steps per cycle; the sole-variable rows are cause C):
* asic and default: `cycleCnt` (32, 2 direct readers; the 32-step cluster runs every cycle for the counter),
  `dec_i0_pc_d` + `dec_i1_pc_d` (25, 1 direct reader of 32), `dec_csr_wraddr_wb` + `tlu.pc_wb` + `tlu.npc_wb` (19),
  `decode.e1d..e4d` (17-19), `way_status_new_ff` + `way_status_wr_en_ff` (12), the clock-gate enables `*.clkhdr.en_ff`
  (11), `bht_wr_addr1/2` + `bht_wr_data1/2` (10-17 across clusters), `lsu_addr_dc2` + `end_addr_dc2` (7-22),
  `int_timers.mitcnt0` + `mitcnt1` (37 on default). They are stage registers loaded together, so a pair or a
  quadruple is one event; D is a handful of such events seen by many clusters, not a long tail of coincidences.
* hiperf: the BHT write port. `bht_wr_addr1`, `bht_wr_addr2`, `bht_wr_en1`, `bht_wr_en2`, `bht_wr_data1`,
  `bht_wr_data2` changing together (every 2..6-subset): 2 067 steps per cycle, 24 % of the steps run and 46 % of the
  wasted ones, of which 99.6 % are direct readers of a changed port signal (2 787 steps per cycle, 33 %, in all
  sets that contain one of them). Every bank decoder `(wr_addr == bank) & wr_en` is woken by the port and only the
  addressed bank's output changes: masking in its pure form, removable only by a per-step input compare or a gate
  in front of the decoders.

Reading: on the designs where neighbours dominate (asic, default) there is a prize of about 18 % of the steps run
for a perfect regrouping; on hiperf the prize is 12 % and the larger 40 % masking is out of reach of clustering.

## 2. Neighbour waste: a class per dominant read (`CARC_RDSEP`, off)

### 2.1 What v8-cone and v8-cluster found, and how this differs

* v8-cone's `CARC_CONE=2` **merges** adjacent fixed clusters whose wake-domain sets are similar: the merged group
  runs whenever any member is woken, so it raises the number of steps run (EL2 +37 %), and the tracking it saves is
  small. This lane does not merge: the clusters stay 32 steps and their number is unchanged.
* v8-cluster's `CARC_DOMAIN=1/2` is the closer precedent: the same list scheduler (`activity_order`'s family), a class
  per wake domain (the hashed *transitive* set of roots that can reach the step), clusters of 8..64 steps. Every
  reordering variant lost (instructions +8 .. +40 % on EL2): the domain of a step deep in a cone is a union of
  many roots, so the classes carry no information about how often the step is woken, and moving a step away from its
  producers loses the fusion locals.
* This lane's class is the **direct** read: the root (a variable no comb step writes) the step reads that most steps
  read (`CARC_RDSEP=1`), or for a step that reads a wire, the majority class of the steps that produce it
  (`CARC_RDSEP=2`, a wire follows its cone); clocks keep their class. The census above says what a cluster of
  such steps would remove (neighbour waste, 18 %), and the test below says whether it does.

### 2.2 Implementation and test

`fuse::read_classes` + `stat.rs` (the CLKSEP branch takes the class vector from it when `CARC_RDSEP=1|2`;
`CARC_RDSEP_MIN`, default 4, is the minimum number of readers for a root to define a class). Classes are numbered
by first use in the schedule so that `activity_order`'s nearest-class fill stays local. The dependences are those of
`activity_order` (RAW/WAR/WAW kept), so the evaluation is the same.
Test: `static_path::clusters_grouped_by_dominant_read_run_less` (`sv/rdsep.sv`: three registers that change every
cycle / every 8 / every 16, with interleaved cones, `CARC_CLUSTER=4`, `CARC_RDSEP_MIN=1`; native == interpreter in
every mode). Red first (the mode forced to 0): cluster runs 628 / 628 / 628; green: 628 / 439 / 439.

### 2.3 Result: loses

EH1 asic, same-binary A/B (instructions G, cycles G, min of 3; stdout identical):

| variant | cycles | instructions | steps run per cycle | wasted steps per cycle |
|---|---:|---:|---:|---:|
| base (v8-wake default) | 3.671 | 10.765 | 6 199 | 1 658 |
| `RDSEP=1` (min 4) | 3.823 | 10.988 (+2.1 %) | | |
| `RDSEP=1 MIN=1` | 3.907 | 11.086 (+3.0 %) | 6 267 | 1 531 |
| `RDSEP=2` (min 4) | 3.696 | 10.842 (+0.7 %) | 6 223 | 1 671 |
| `RDSEP=2 MIN=1` | 3.810 | 11.012 (+2.3 %) | | |

EH1 default: base 7.978 G instructions; `RDSEP=1 MIN=1` 8.589 (+7.7 %), `RDSEP=2` 8.002 (+0.3 %). The seven-design
row of `RDSEP=2` is in the table at the top: EL2 +5.3 %, E902 +15.3 %, C906 +4.3 %, EH2 +2.3 %, OpenTitan +74 %, EH1 asic +0.7 %,
default +0.3 %, and hiperf -0.2 % instructions (-6 % cycles; v8-wake measured 8 % cycle spread between identical
builds of that design, so not a result). Hiperf is the design where masking is 72-87 % and neighbours are the
smaller part, so a regrouping that gains there is not what the census predicts either.

Mechanism: the wasted steps fall a little with `MIN=1` (1 658 -> 1 531) but the steps run do not (6 199 -> 6 267): the
grouped clusters are woken by their *other* reads (a step takes one dominant class and reads several roots; a cone
step reads wires of other classes), so the cluster of class X still runs for every root any member reads. The
fusion locals fall (192 -> 174 / 136 / 180 / 186 `let mut fv` in the generated source for the four variants) and
the number of `ne_range`/snapshot sites moves, so each extra output costs tracking. The static dominant read is a
worse predictor of what wakes a step than the schedule's own locality (steps of one RTL module read the same
registers and sit next to each other), which is the v8-cluster finding again with a different class. Tuning stopped after
the EH1 pair as planned (the other designs were measured once with `RDSEP=2`); kept as a measurement switch
(`CARC_RDSEP`, off).

## 3. 65..128-bit slicing (`CARC_SLICE_WIDE`, off)

`stat.rs`: the slice-mark candidates include non-array two-state variables of 65..128 bit (a `u128`), and such a
variable is excluded from the contiguous output blocks (`region.rs`) of its writer cluster (otherwise the block
compare would flag the whole variable); the slice computation moved ahead of the block construction for that
(no change of behaviour for the wider variables). **Region-block case: handled by exclusion**; the alternative, a
piece map over the bytes of a block, is not done. `CARC_SLICE_WIDE_MIN` (default 8) keeps a `u128` unsliced when
fewer reader clusters than that hang on all its pieces together (a first run sliced 131 variables of EH1 default,
99 of them with 1-2 readers).
Test: `static_path::u128_variable_wakes_readers_by_byte` (`sv/slicewide.sv`, a 128-bit select vector written and
read one bit per assign, clusters of 8). Red first (switch forced off): cluster runs 6432 / 6432; green 6432 / 3632.

Result (instructions G, min of 3, stdout identical; the other designs, min of 5, are in the table at the top:
EH1 asic +0.3 %, hiperf +0.4 %, E902 +0.3 %, C906 identical code):

| design | base | `SLICE_WIDE=1` (min 8) | min 16 | min 3 | no guard |
|---|---:|---:|---:|---:|---:|
| EH1 default | 7.978 | 8.010 (+0.4 %) | 7.992 (+0.2 %) | 8.023 (+0.6 %) | 8.035 (+0.7 %) |
| EH2 default | 17.123 | 17.194 (+0.4 %) | 17.181 (+0.3 %) | | |
| EL2 asic | 19.974 | 20.001 (+0.1 %) | 19.993 (+0.1 %) | | |

The mechanism works: with min 16 EH1 default runs 5 331 steps per cycle against 5 430 (-1.8 %) and cause B falls from
122 to 25 steps per cycle; 97 steps are about 1 000 instructions per 77 000 per cycle. The extra tracking (an entry
copy per sliced output, one compare per piece at every run of each writer cluster, `ne_range` sites 28 -> 119
without the guard, and the variable's removal from its block) costs more than that on every design, so the switch
stays off. Unlike the 2048- and 4096-bit variables of hiperf, a `u128` is cheap to compare whole.

## 4. E902 +0.4 % instructions under CLKSEP: cause and fix (default on)

`CARC_CLKSEP_LOG=1` (new, generation time) prints which trigger sources the class-1 steps read:

| design | steps that read a trigger source | of | sources |
|---|---:|---:|---|
| EH1 asic | 439 | 9 839 | `core_clk` |
| E902 | 5 | 11 348 | `clk` 3, `jclk` 2, `jrst_b` 2, `rst_b` 1 |
| EL2 asic | 7 | 14 316 | `core_clk` 4, `rst_l` 2, `porst_l` 1 |
| C906 | 2 | 36 210 | `clk` 1, `rst_b` 1 |
| EH1 default, hiperf, EH2 default | 0 | | |

Cause: not the reset sources lumped with the clock (they never toggle) and not the cluster structure (E902 has 355
clusters, 109 fusion locals both ways; snapshot sites 324 vs 320). Five clock readers cannot save anything (one
cluster's worth at most) but `activity_order` still starts a cluster for them, pads it with the next ready cold
steps, and shifts every later cluster boundary: E902 steps run +0.19 % (936.65 M -> 938.42 M), cluster runs -1.5 %,
but clusters that changed an output +4.1 % (19.57 M -> 20.37 M, each costs its marks), +50 M instructions of 12.29 G.
Fix tried: below `CARC_CLKSEP_MIN` readers the schedule's own order is kept. With the minimum at 16 (half a
cluster) E902's generated source is byte-identical to `CARC_NO_CLKSEP=1` (`cmp`): 12.292 G instructions against
12.342 G, cycles 4.219 against 4.211 (noise). **EL2 asic, however, has 7 readers and loses what v8-wake measured
for it** (reproduced in this lane): 19.974 G instructions with the clock separation against 20.050 G without, +0.4 %.
So the guard moves a 50 M loss on E902 to a 76 M loss on EL2: the reorder for a handful of readers is a
perturbation of the cluster boundaries whose sign depends on the design, not a mechanism (on E902 the loss shows as
+4 % clusters that changed an output). A threshold
between 5 and 7 would fit these two points and nothing else. **Left as a switch, default 0**; C906 (2 readers) and the
designs with 0 or 439 readers are identical either way. Test:
`static_path::a_lone_clock_reader_keeps_the_schedule_order` (`sv/clksep1.sv`, one clock reader, `CARC_CLKSEP_MIN=2`:
the map of clusters to steps from `CARC_PROF_CL` is equal with and without CLKSEP, and differs with
`CARC_CLKSEP_MIN=0`, so the comparison can fail; native == interpreter in all three). The test is its own red:
the `min0` leg is the unguarded behaviour and must differ.

## 5. Regress

Scheduling filter (401 tests, `-j 4`, binary of this branch, defaults): native 284 pass, **0 pass->fail** against
`lanes-v8/sched_n.tsv`; interpreter 268 pass, 0 pass->fail against `docs/regress-status-v2.tsv` (267 pass on the same
tests) and one against `lanes-v8/sched_i.tsv` (`t_scheduling_2`, which `regress-status-v2.tsv` already lists as
failing; as in v8-wake). Crate tests: `cargo test --release -p carc-codegen-native --test static_path` all 100 pass
(including the three new ones and the four of v8-wake); clippy `-D warnings` clean on carc-codegen-native. Generated
source of every design (EH1 asic/hiperf/default, EL2 asic, EH2 default, E902, C906, OpenTitan) compared with `cmp`
against the output of v8-wake's final binary with the same switches: identical.

## 6. Not done

* Masking (hiperf 40 %, asic 9 %, default 11 % of the steps run) needs a per-step or per-group input compare; the BHT
  write port of hiperf (six signals, 128 decoders) is the one case with a structural answer (a guard step that
  computes `wr_en & (wr_addr == bank)` once per bank group), not tried.
* The region-block case of the slice marks by a piece map over block bytes.
* Neighbour waste by a regrouping that is not a static read class: the profile order (`CARC_PGO`) remains the only
  thing that wins, and v8-cone's runtime-adaptive two-pass idea is still the open lead.

## 7. Files

`crates/carc-codegen-native/src/{stat,fuse}.rs`, `tests/static_path.rs`, `tests/sv/{slicewide,rdsep,clksep1}.sv`.
Nothing outside the native generator.
