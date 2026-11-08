# v8-nvdla3: sparse clocked passes

Lane v8-nvdla3, branch `lane/v8-nvdla3` from v8-nvdla2 2efcfe7. CPUs 22-31, everything under
`/mnt/ssd/carc-lanes/v8-nvdla3`. Input: v8-nvdla2 measured that 41-44 % of the time of NVDLA gnet/anet is the
clocked passes of `static_eval` (`evs/evg/evr/evm`), which walk all 24 100 triggers, 14 719 group flags and a
`gv[N]` test per group (about 6 MB of code) 4.95 times per clock period to fire about seven groups.

## 0. Result in one paragraph

* NVDLA gnet and anet run **1.54x and 1.46x faster** than the same exe with the sparse passes switched off
  (`CARC_NO_SPARSE_TRIG=1` at run time): gnet 108.5 / 111.9 s against 172.5 / 167.0 s (dense, same exe), anet 490.5 / 487.0 s
  against 718.2 / 707.2 s. Against Verilator, measured in one window with the two runs side by side: gnet 1.34x (was
  2.4x), anet 1.49x (was 2.4-3.0x). Stdout is identical to Verilator's in all runs, sparse and dense.
* The cause named by v8-nvdla2 was right: the clocked passes walk code, not data. The sparse round visits the
  6 215 trigger sources a writer marked and the groups that fired (a bitset of 14 719), so the six megabytes of
  `evs/evg/evr/evm` are no longer fetched four to five times per period.
* The existing mark machinery (`CARC_TG`) could not do it alone: 16 908 of NVDLA's 24 100 triggers sample one *bit*
  of a vector (narrow or 288-bit wide), which it did not map to a mark source. Now all 24 100 do.
* Small designs are untouched by default (the round is generated from 3 000 triggers plus groups; OpenTitan,
  VeeR-EL2, VeeR-EH1, Vortex mini and E902 have 6 to 414 triggers and 6 to 340 groups). Forced onto them
  (`CARC_SPARSE_MIN=1`) it is neutral to slightly negative (section 5), so the threshold stays.
* Scheduling-filter regress, interpreter 268 pass and native 284 pass, 0 pass->fail; also with the sparse round forced on
  62 of the designs of that filter and the mark self check on (284 pass, 0 pass->fail).

## 1. Census (generation of flat NVDLA, `CARC_GEN_ONLY=1`)

Flat plan: 615 193 static units, 14 719 clocked groups (after merging groups with equal triggers), 24 100 triggers
(after merging equal sources), 13 of 663 027 units dynamic. Of the 14 719 groups 11 276 are straight-line (every unit
of the group runs whenever it fires) and 3 443 dispatch through the `cm` words (`fw` / `crun`), in 102 segments.

What the 24 100 triggers sample (`trig_cur`, shapes with the digits masked), from the `CARC_NATIVE_LOG` census:

| shape | triggers | mark source before | mark source now |
|---|---:|---|---|
| `s.v#` (a whole variable) | 7 192 | yes | yes |
| `((s.v#) & 0x1u8)`, `((((s.v#) >> #)) & 0x1u8)` (one bit of a vector up to 128 bits) | 3 756 | no | yes |
| `(w_get(&s.v#, 288, #, 1) as u8)` (one bit of a wide vector) | 13 152 | no | yes |
| distinct source variables | 6 215 | 5 924 | 6 215 |

The mark machinery that already existed (`CARC_TG`, docs/perf-dynamic.md 52.3) names a trigger's source only when
the trigger samples a plain `s.vN`; on NVDLA that is 7 192 of the 24 100 triggers, and the other 16 908 (first sparse
build: "5 924 marked sources, 16 908 without a mark") would have been sampled every round, so 70 % of the sample pass
would have stayed. `trig_source` maps a bit of a vector, narrow or wide, to its vector: all 24 100 triggers have a
mark source (6 215 sources, 0 without a mark).

## 2. Reducers

`red/gc/tb.sv`, `tb2.sv` (kept next to this file in `docs/spikes/v8-nvdla3/`): thousands of clocked groups, each on
its own gated clock, a few firing per period.

* `tb.sv`: 6 000 cells, `wire gclk = clk & (sel == ID)`, one flop per cell, `sel` moves every 64 cycles.
* `tb2.sv`: 188 banks of a 32-bit gated-clock vector, one flop per bit (the shape of NVDLA's per-RAM-bit triggers:
  6 016 triggers that are bits of 188 vectors).

Both need `CARCILATOR_FORCE_FLATTEN=1`: without it the per-Definition plan is accepted for these designs, the
hierarchy stays on the event kernel and `tb.sv` runs 20 000 cycles in 478 s (profile: `notify_now`, `calloc`,
`resolve_net`), 400x Verilator. NVDLA gets the flat plan because its per-Definition plan is refused. (An earlier
version of `tb.sv` had an array of wires `wire [7:0] ch [0:N]` for the chain; that is a resolved net and also puts
everything on the kernel. A reducer for this class must avoid both.)

Old text (`CARC_NO_SPARSE_TRIG=1`): `evs_*` 23 functions about 37 % of the cycles of `tb.sv`, `static_eval` itself 6.8 %:
the pass cost the lane is about is visible in the reducer.

Measurements (perf stat, pinned to one CPU, min of 3; instructions G / cycles G; the host was shared with other
lanes, so cycles of identical code differ by up to 10 % between sessions):

| reducer | old text (`CARC_NO_SPARSE_TRIG=1` at generation) | same exe, dense round (run-time switch) | same exe, sparse round | Verilator |
|---|---:|---:|---:|---:|
| `gclk_cells.sv` 6 000 cells | 5.556 / 2.307 | 5.647 / 2.206 | **1.637 / 0.902** | 10.53 / 4.57 |
| `gclk_bits.sv` 188 x 32 bits | 4.329 / 3.059 | 4.346 / 1.394 | **0.297 / 0.136** | 16.57 / 12.51 |

Output (`acc=`) is the same in all five. The sparse round is 2.4-2.6x and (against the more favourable dense
build of the bit reducer) 10x faster than the dense one, and 5x / 92x faster than Verilator, whose triggers are
all evaluated each iteration. (The dense cycles of `gclk_bits.sv` vary 3.06 / 2.96 / 1.39 G between three builds of
identical code with identical instruction counts: a branch-prediction effect of the build, which is also why the
dense round is the more fragile one.)

## 3. Design

`crates/carc-codegen-native/src/sparse.rs` (new), hooks in `stat.rs`, `evalsplit.rs` (merged blocks).

Generation. A design with at least `CARC_SPARSE_MIN` (default 3000) triggers plus groups, flat (one instance, the
dirty-list machinery `dirty_ok`), gets the sparse round beside the dense one. `CARC_NO_SPARSE_TRIG=1` at generation
time emits the old text only. The binary holds both rounds and picks at run time: `s.sp` is false when
`CARC_NO_SPARSE_TRIG` is set in the environment of the run (the same-binary A/B switch).

Sample. Every trigger source (a variable, or the vector a bit trigger reads) gets a bit of `s.tg`. Every store that
changes it sets the bit with the same branch-free `ch & mask` as the comb cluster marks (the existing `marks_for`:
comb outputs, clocked commits, blocking stores of units, event-driven stores through `dirty_scan`/`dirty_in`);
`tg` starts all ones (first evaluation samples everything, `xie` finds every edge) and `dfr` (deferred first edges)
re-marks everything for the second evaluation. `trig_sample_sp` visits the set bits with `ctz` and dispatches to one of
functions of 256 arms (`tsp_N`); each arm holds the unchanged four-state edge test of its triggers
(`tp` previous bit / value, `xie`, `dfr`, `cf` for change terms) and ORs the bits of the groups the trigger names
into the bitset `gf` (`gf[w] |= u64::from(t).wrapping_neg() & mask`, see section 4 for why branch-free). Triggers
without a mark (none on NVDLA) run every round from `tsp_rN`.

Passes. `sp_copy`, `sp_run`, `sp_commit` walk the set bits of `gf` in group order and dispatch to `spc_/spr_/spm_`
functions of 256 groups each. A dispatching group ORs its unit bits into `fw`; a straight-line group runs its body. The
dense order is kept exactly: a segment of dispatching groups is flushed (`crun` of its `cm` words, later `ccm` of its
`rn` words) before the next straight-line group runs and at the end, through a per-group segment table `SEG`; commits
follow the same walk. Groups that also fire at time zero (`cl`, rewritten `always_latch`) are OR-ed in before the
sample.

Round check. After a round, "did static code move a trigger source" is `trig_moved` over the marked sources that
static code can move (chunked like the sample) instead of the dense `rmv*` over every such source.

Duplicate drains. `merge_identical_blocks` merges adjacent `if gA { B }` `if gC { B }` blocks of the copy-in and commit
sections into `if gA | gC { B }` (the bodies are idempotent: a copy, a compare-and-store, the drain of a write queue).
`evm_47` drained one queue five times; it drains it once. It applies to the dense text only; the sparse round
visits fired groups, each fired group runs its own commit arm (an `is_empty` check for the repeats).

`CARC_TG_CHECK=1` (generation time) makes `trig_sample_sp` panic when an unmarked source disagrees with its
recorded sample; used in the tests and on both reducers.

## 4. Pitfalls found on the way

* First sparse sample used `if t { gf[w] |= m }`: on `tb2.sv` 30.8 % of all branches mispredicted, IPC 0.43, 7.8 G
  cycles against 3.0 G dense. Thousands of data-dependent branches in one round overwhelm the predictor; the old dense
  code was branch-free. Branch-free fire, `&`/`|` instead of `&&`/`||` and `s.tp = if dfr {..} else {c}` fixed it
  (0.136 G cycles).
* The trigger expression of a bit of a vector has the shapes in section 1; the existing `CARC_TG` accepted only
  `s.vN`.
* Dense rounds of the same binary cost about 1.6 % more instructions than the old text (resident marks; the marks
  are set whether or not the sparse round runs, `tb.sv`: 5.647 G vs 5.556 G).

## 5. Small designs (does anything lose?)

Generation numbers of the sparse round when forced (`CARC_SPARSE_MIN=1`), from `native.build.log`:

| design | triggers | groups | marked sources | without a mark |
|---|---:|---:|---:|---:|
| OpenTitan default | 414 | 340 | 344 | 0 |
| VeeR-EL2 default | 43 | 11 | 11 | 1 |
| VeeR-EH1 hiperf | 78 | 9 | 8 | 0 |
| Vortex mini | 6 | 6 | 5 | 0 |
| XuanTie-E902 | 90 | 21 | 14 | 0 |

All are far below 3 000, so by default they get the old text and the A/B is the identity. The forced runs, one exe
built with `CARC_SPARSE_MIN=1`, run with the round on and off (`CARC_NO_SPARSE_TRIG=1` in the run environment), perf
stat min of 3 (instructions G / cycles G); "old text" is a build with `CARC_NO_SPARSE_TRIG=1` at generation time:

| test | old text | forced exe, dense | forced exe, sparse | sparse / dense cycles |
|---|---:|---:|---:|---:|
| OpenTitan hello | 17.96 / 11.96 | 18.18 / 12.24 | 17.19 / 12.61 | 1.031 |
| VeeR-EL2 default dhry | 403.07 / 136.17 | 403.24 / 142.56 | 405.89 / 145.01 | 1.017 |
| VeeR-EH1 hiperf dhry | 414.41 / 162.98 | 414.86 / 157.72 | 416.28 / 164.05 | 1.040 |
| Vortex mini sgemm | 416.16 / 204.87 | 416.19 / 178.31 | 417.62 / 202.27 | 1.134 |
| XuanTie-E902 cmark | 1321.8 / 593.4 | 1337.5 / 504.0 | 1372.3 / 499.4 | 0.991 |

The same-code columns (old text vs forced exe dense) differ by 3-15 % in cycles with +-0.3 % instructions: that is
the noise of the shared host, and it is larger than any effect. What the table does say: forced sparse does not
win on a design with a few dozen groups (+2 to +13 % cycles, one 1 % gain), and it costs +0.5 to +1 %
instructions. With 3 000 as the threshold none of them is affected. (The C906-class case that docs/perf-dynamic.md
52.3 measured as a loss, 400 sources that all follow the clock, is below the threshold too.)

## 6. NVDLA (one build, `od/F`)

Build of main + this lane: 1 218 s wall, 10.9 GB peak (16 GB cap, as specified; the host was loaded, v8-nvdla2's end
build took 1 044 s). `sparse round: 24100 triggers (6215 marked sources, 0 without a mark), 14719 groups (11276
straight-line, 3443 dispatching in 102 segments), 197 functions`. The exe runs hello in 0.58 s (stdout identical to
Verilator).

CPU seconds, one exe, run back to back on a pinned CPU; "dense" = `CARC_NO_SPARSE_TRIG=1` in the run environment.
Stdout (without the `- ` report lines) is byte-identical across sparse, dense and Verilator for gnet and anet.

| test | sparse | dense (same exe) | sparse speed-up | Verilator, same window, concurrently on a neighbouring CPU | sparse / Verilator |
|---|---:|---:|---:|---:|---:|
| gnet | 108.5, 111.9 (132.1 in the Verilator window) | 172.5, 167.0 | 1.54x | 98.3 | 1.34x |
| anet | 490.5, 487.0 (465.5 in the Verilator window) | 718.2, 707.2 | 1.46x | 311.7 | 1.49x |

Before this lane (v8-nvdla2, bench of main 16453e5 and the end build): gnet 152.6 / 63.8 = 2.39x, 181.65 / 75.2 =
2.42x; anet 676.4 / 224.1 = 3.02x, 732.6 / 300.9 = 2.43x. The Verilator seconds of this session (98 and 312-321) are
higher than the 64-75 and 224-301 s of that lane: the host is shared, so compare the ratios.

The dense round of the new exe is about as fast as the old build (172.5 / 167.0 against 181.65 and 152.6, 718 / 708
against 732.6 and 676.4): the marks that stay in the dense round cost little at this size.

## 7. Tests and regress

* `crates/carc-codegen-native/tests/sparse_trig.rs` (child of `CARC_SPARSE_MIN=1 CARC_TG_CHECK=1`, native ==
  interpreter, red against the old text because `trig_sample_sp` / `sp_run` do not exist there):
  `derived_clocks_run_the_sparse_round` (`sv/trig_marks.sv`: divider, gated and xor clocks, both edges, async reset),
  `mixed_straight_and_dispatching_groups_keep_their_order` (`sv/sparse_mix.sv`: segments `[0, NONE, 1, NONE, 2]`: dispatching groups
  and a group with `$display`, two clocks writing one array, a change trigger), `bits_of_wide_vectors_are_marked`
  (`sv/sparse_wide.sv`: bits of a 288-bit and a 16-bit gated-clock vector, no trigger without a mark),
  `the_switch_restores_the_dense_round`.
* unit tests: `trig_source` (bit shapes, rejected shapes), `fire_stmts`, `match_fns`, `merge_identical_blocks`
  (`sparse.rs`), `evalsplit` parses merged `if gA | gB` blocks.
* `CARC_TG_CHECK=1` run on both reducers (40 banks / 60 cells, `CARC_SPARSE_MIN=1`): no panic, output equal to the
  old text.
* `cargo test --release -p carc-codegen-native`: 471 passed, 0 failed; `-p carcilator`: 145 passed, 0 failed;
  clippy (workspace minus the four excluded crates, `-D warnings`) clean.
* Scheduling filter (401 tests): interpreter 268 pass vs 267 in `regress-status-v2.tsv`, 0 pass->fail
  (`t_timing_class` fail->pass); native default 284 vs 283 in `regress-status-native.tsv`, 0 pass->fail; native with
  `CARC_SPARSE_MIN=1 CARC_TG_CHECK=1` 284, 0 pass->fail, and `CARC_SPARSE_LOG` shows the sparse round was generated for
  62 of the designs (1 to 6 triggers).

## 8. Not done, caveats

* The sparse round does not merge the repeated queue drains (each fired group runs its own commit arm; the dense
  text does). Cheap (`is_empty`), not worth a table.
* Everything the dense text did per round that is not trigger/group related is unchanged: `static_eval` is still
  entered 4.95 times per period, the comb part (CMAC, 55-74 k steps per period) is untouched and is now the
  largest cost; v8-nvdla2 section 6.2 (how many of a CMAC cluster's 32 steps change their output) is the next step.
* The sparse round needs `dirty_ok` (a flat design: the dirty lists and marks exist only there). A hierarchy on the
  per-Definition path keeps the old text. The switch is read when the model is created; it cannot be flipped
  mid-run.
* `gf` is scanned word by word three times per round (230 words on NVDLA); a summary word per 64 would save a few
  hundred loads per round if it ever shows up in a profile.

