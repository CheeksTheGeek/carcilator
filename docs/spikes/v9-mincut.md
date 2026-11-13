# v9-mincut: a static cost model and a min-cut segmentation of the cluster sequence

Lane v9-mincut, 2026-11-13, branch `lane/v9-mincut` from lane/v9-xfold (0c64f659). CPUs 4-7,20-23 shared with other lanes (load 12-40), so
every number below is `instructions:u` or `branch-misses:u` (min of 2-3 runs) unless it says cycles; cycles are the minimum of 11
interleaved runs on one CPU and are labelled noisy. Four-state LRM default unless a row says `--two-state`. Stdout md5 identical in every
row. Scratch: `/mnt/ssd/carc-lanes/v9-mincut` (deleted at hand-back).

## 0. Result

| design (workload) | base: affinity, fixed clusters (`CARC_NO_MINCUT=1`) | default now (blocks of 128 + DP) | change | branch misses base -> new |
|---|---:|---:|---:|---|
| VeeR-EL2 dhry 30 it. (TRST tb) | 2.4576 G | 2.3065 G | **-6.2 %** | 3.5 -> 3.6 M |
| VeeR-EL2 `--two-state` dhry 300 it. | 7.4599 G | 6.7714 G | **-9.2 %** | 5.5 -> 2.3 M |
| XuanTie-E902 cmark 2 it. | 33.654 G | 32.415 G | **-3.7 %** | 26 -> 44 M (see 4) |
| BlackParrot 1x1 cmark 1 it. | 105.28 G | 95.26 G | **-9.5 %** | 2089 -> 1570 M |
| BlackParrot 1x1 `--two-state` | 40.70 G | 38.09 G | **-6.4 %** | 29.7 -> 29.5 M |
| XuanTie-C906 memcpy 101 | 10.858 G | 10.545 G | **-2.9 %** | 131 -> 91 M |
| VeeR-EH1 asic dhry 300 it. | 15.989 G | 15.585 G | **-2.5 %** | 26 -> 17 M |
| OpenPiton 1x1 dhry 60 it., fold on | 6.068 G | 6.136 G | +1.1 % | 33.6 -> 16.3 M |
| OpenPiton 1x1 dhry 60 it., `CARC_NO_XCONST=1` | 6.185 G | 6.257 G | +1.2 % | 22.3 -> 18.9 M |

"Base" already has the cluster affinity order of v9-bp2s (it was not in v9-xfold's tip; its two commits are cherry-picked, 2f2aed0a and 336220b3),
so the table is the effect of the segmentation alone. Everything wins in instructions except OpenPiton (+1.1 %, section 5); cycles (min of 11 interleaved, noisy) win on every design including OpenPiton, EH1 excepted (+3.7 % and -2.0 % in two sets, i.e. noise): section 4.

## 1. What was built (`crates/carc-codegen-native/src/mincut.rs`, hooks in `stat.rs`, `fuse.rs`)

1. **Static cost model of a partition.** Per variable an activity `D(v)`: written by a clocked unit `1-(1-p_reg)^(bits^gamma)`, a root (input, dynamic
   output) the same with `p_in`, a trigger source 1, a comb output `att * (1 - prod(1 - D(r)))` over the reads of its writer (propagated in step order, three
   passes for backward edges). A cluster runs with `P = 1 - prod(1 - D(v))` over the values it reads from outside itself. Its cost is
   `P * (F + b * steps + sum of crossing outputs X(v)) + L`; a crossing output is a value a step of the cluster writes that a comb step outside it
   reads (snapshot, compare, group test, wake mark at the end of every run: v9-bp2s measured 60 % of BlackParrot's instructions in that class),
   `X = 8 + 2 * ceil(bits / 64)`, `F = 12`, `b = 6`, `L = 3` (the cost a cluster has whether it runs or not). Defaults `p_reg 0.01`, `p_in 0.5`,
   `att 0.8`, `gamma 0.5`; every constant has a `CARC_MC_*` variable (generation time).
2. **Segmentation.** `mincut::segment`: dynamic programming over the sequence `activity_order` produced, cluster sizes `cs/3 ..= 2*cs`
   (4-24 at the four-state default of 12, 10-64 at the two-state default of 32), minimum model cost, ties to the earliest cut. Deterministic, O(steps *
   max size * writes). Cluster starts go through the existing variable-size `cl_start` path (`domain_starts`); the layout rank of fields now
   uses the real cluster of a step (it was `i / cs`, wrong for variable clusters; instruction counts unchanged).
3. **Block-restricted order.** `fuse::blocked_activity_order`: `activity_order` runs inside blocks of about 128 steps whose cut points are the steps whose
   key hash (`u<def>_<unit>`) is 0 mod 128, at least 64 steps apart, so the cut points follow the unit identities, not positions. A difference in the step
   set cannot be carried by the greedy ready front further than its block.
4. Switches: `CARC_NO_MINCUT=1` (fixed clusters as before), `CARC_MC_BLOCK=<n>` (0: no blocks), `CARC_MC_ORDER=orig` (cut the schedule's own order),
   `CARC_MC_{PREG,PIN,ATT,GAM,F,B,X,XW,L,MIN,MAX}`; measurement: `CARC_MINCUT_GRAPH=<file>` (kinds, widths, steps with reads/writes in final order,
   cluster starts), `CARC_MINCUT_LOG=1` (cluster counts and model cost of the cut and of the fixed partition).

## 2. Does the model predict wake rates? (the validation asked for)

`CARC_PROF_CL` builds of the fixed (affinity) partition, per-cluster run counts, against the model's `P` of the same cluster from `CARC_MINCUT_GRAPH`
(`py/corr.py` style script in the scratch). Spearman and Pearson of logs (`log P` against `log runs/max`), 1223 / 991 / 4419 / 1631 clusters:

| design | this model | `hot.rs::estimate` (q0 0.1, r 0.65, cluster graph) | number of external reads |
|---|---:|---:|---:|
| EL2 dhry | 0.30 / 0.25 | 0.31 / 0.15 | 0.14 |
| E902 cmark | 0.51 / 0.37 | 0.64 / 0.24 | 0.44 |
| BlackParrot cmark | 0.57 / 0.65 | 0.16 / -0.13 | 0.19 |
| OpenPiton dhry | 0.15 / 0.19 | 0.18 / 0.19 | 0.18 |

**The static wake model is weak (Spearman 0.15 - 0.57).** It is better than the existing estimate on BlackParrot and worse on E902; on OpenPiton nothing
static predicts anything because 27 % of its clusters never run (`comb only` clusters: 33 % never run, `flop only` 11 %): they are cold because the
workload does not use that logic, which is data, not structure. The parameters come from a grid over the four designs pooled (mean Spearman 0.38 at
`gamma 0.5, p_reg 0.01, att 0.8`; `gamma 0` (no width term) 0.32; the optimum is flat in `p_reg` and `p_in`, and the best `att` is 0.8 in three of the four
designs); there is no held-out design. The Rust model and an independent Python implementation agree exactly on the model cost of an EL2 partition
(93 508 for the cut, 111 329 for the fixed one).

What the segmentation really optimises is therefore the exact structural term (crossings) with a weak wake term. Crossings (a value written in a
cluster and read by a comb step outside it, counted from the graph of the final partition): EL2 5393 -> 4860 (-9.9 %), E902 3310 -> 2831 (-14.5 %),
OpenPiton 6404 -> 4714 (-26 %), BlackParrot 10618 -> 6270 (-41 %, the DP picks 3036 clusters of 17.5 steps instead of 4419 of 12); the v9-bp2s
model figure was -14 %.

## 3. Insensitivity to small unit-set changes (fold on and off)

OpenPiton 1x1, constant-X fold on and off (`CARC_NO_XCONST=1`): 527 of 19 571 units differ between the two plans (the replanning rounds), so at 12 steps a
cluster at most about 72 % of the clusters can be untouched. Clusters (as sets of units, after dropping the units only one plan has) identical in both:

| partition | clusters identical | steps in identical clusters |
|---|---:|---:|
| fixed 12, affinity order (base) | 57.2 % | 58.8 % |
| DP on the activity order | 66.1 % | 72.5 % |
| DP, blocks of 4096 / 1024 / 384 | 69.9 / 73.5 / 74.6 % | 76.6 / 81.4 / 83.3 % |
| DP, blocks of 128 (default) | 76.1 % | 85.3 % |

The sequence is the unstable part (88 % of the adjacent pairs of the activity order survive the fold, measured on the unblocked orders), not the cut: the DP re-synchronises
within a few clusters, the greedy fill does not, which is why the blocks help.

**The instruction count does not follow the partition identity.** OpenPiton, instructions (fold on / fold off): fixed 6.068 / 6.185 G (+1.9 %),
DP 6.180 / 6.040 (-2.3 %), blocks 384 6.221 / 6.210 (-0.2 %), blocks 128 6.136 / 6.257 (+2.0 %), schedule order 6.292 / 6.328 (+0.6 %). The +-2 % partition
lottery of v9-xfold is still there for every partition that wins elsewhere: the wake model is too weak on OpenPiton to tell a good co-membership from a bad one
(section 2). The schedule's own order is stable (0.6 %) and worse everywhere (E902 32.92 G against 31.92, OpenPiton +3-4 %).

## 4. Variants, and cycles

Instructions (G), base (fixed) / DP without blocks / blocks 384 / blocks 128:

| | base | no blocks | 384 | 128 |
|---|---:|---:|---:|---:|
| EL2 four-state | 2.4576 | 2.3813 | 2.3964 | 2.3065 |
| EL2 two-state | 7.4599 | 7.1078 | | 6.7714 |
| E902 | 33.654 | 31.924 | 32.506 | 32.415 |
| BlackParrot | 105.28 | 94.76 | 95.34 | 95.26 |
| BlackParrot two-state | 40.70 | 37.55 | | 38.09 |
| C906 | 10.858 | 10.511 | | 10.545 |
| EH1 asic | 15.989 | 15.647 | | 15.585 |

Against the real v9-xfold tip (no affinity: `CARC_NO_CL_AFF=1 CARC_NO_MINCUT=1`, the old generator output): EL2 2.4679 G, EL2 `--two-state` 7.9118 G, E902 34.080 G, so affinity plus
segmentation together are -6.5 % / -14.4 % / -4.9 % on those three.

Model constants on EL2 / E902 (no blocks, instructions): defaults 2.381 / 31.92; `F 20` 2.391 / 32.24; `X 12` 2.332 / 33.16; `L 1` 2.324 / 32.25. No setting
wins on both; the defaults were kept (no tuning on two designs).

Cycles, `cycles:u`, min of 11 interleaved runs of base and default on one CPU, shared host (load 12-40), noisy (two sets of the same EH1 pair gave +3.7 % and
-2.0 %): the instruction wins do not cost cycles, and OpenPiton's +1 % instructions is -4 to -6 % cycles.

| | base | default | change |
|---|---:|---:|---:|
| EL2 four-state | 0.9759 G | 0.9111 G | -6.7 % |
| EL2 `--two-state` | 2.2215 G | 2.1554 G | -3.0 % |
| E902 | 12.316 G | 12.083 G | -1.9 % |
| BlackParrot | 132.49 G | 121.06 G | -8.6 % |
| C906 | 9.601 G | 8.878 G | -7.5 % |
| EH1 asic | 6.194 / 6.293 G | 6.421 / 6.168 G | +3.7 % / -2.0 % (two sets) |
| OpenPiton fold on | 3.505 G | 3.307 G | -5.7 % |
| OpenPiton `CARC_NO_XCONST=1` | 3.624 G | 3.481 G | -3.9 % |

(BlackParrot two-state cycles not measured.)

## 5. What is not solved

* OpenPiton +1.1 % / +1.2 % (the base draw was lucky by about 1.5 % against its own fold-off build; the DP without blocks gives +1.9 % / -2.3 %). Nothing in a
  static wake model that predicts 0.15 of the cluster-run ranking can fix a co-membership lottery; the fix has to be a better predictor (sequential constant
  propagation of the flops that only hold their reset value is the idea left from v8-cluster, `CARC_PGO`-style profile input, or a per-design size rule).
* Branch misses are not monotone: E902 at blocks of 128 shows 44 M against 26 M for the base (no blocks 20 M; counts vary 20-43 M between runs of the
  same binary under this load), BlackParrot / C906 / EH1 / EL2 two-state go down 25-50 %.
* No held-out design for the model's parameters; no cycles for the model-constants sweep.

## 6. Tests

* `mincut::tests`: `cuts_between_independent_chains`, `respects_the_size_bounds_and_covers_the_sequence`, `deterministic_and_local` (one extra step at
  the front leaves every later cut where it was), `block_starts_follow_the_keys_not_the_positions`.
* `fuse::tests::blocked_activity_order_keeps_blocks_contiguous_and_dependences`.
* `tests/xspec.rs::mincut_segmentation_changes_the_partition_and_keeps_the_result`: `bhtmask.sv` at `CARC_CLUSTER=3` with the segmentation on and off
  (`CARC_NO_MINCUT=1`), four-state and `--two-state`, `CARC_XB_CHECK=1`: native equals the interpreter every time and the generated source of the two
  partitions differs.

Existing tests that assert the shape of fixed-size clusters (`cluster_outputs_are_compared_as_blocks`, `four_state_designs_with_x_initial_values_are_scheduled_in_small_clusters`,
`non_idempotent_comb_units_do_not_see_held_value_stores`) now run with `CARC_NO_MINCUT=1`; an explicit `CARC_CLUSTER=<n>` keeps fixed clusters unless `CARC_MINCUT=1`
(that is how the new reducer asks for the model at a size of 3). Full `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native -p carc-schedule`: all pass after those
edits (the three above were the only failures; 144 + the three re-run green).
