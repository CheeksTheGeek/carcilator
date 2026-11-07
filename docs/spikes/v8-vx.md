# v8-vx: Vortex mini and BlackParrot 1x1 against Verilator

Lane v8-vx, 2026-11-07, branch `lane/v8-vx` from integ/v52 (9e15b93). Ratio = our CPU time over Verilator's on the
same workload, stdout identical (BlackParrot's differs by the known banner order, docs/spikes/v8-bpcal.md section 3).
Machine: pve, CPUs 6-11, other lanes running; cycles move by +-10 % with the load, so every A/B below is judged on
instructions (`perf stat -e cycles:u,instructions:u`, one pinned CPU, min of 5 interleaved rounds) and cycles are shown
beside them. The table of docs/bench/rtlmeter.md (Vortex mini 2.4 / 2.6 / 4.4, BlackParrot 1x1 2.1 / 1.5 / 1.9) is
older than v8-cycle; on this base the starting ratios are already lower (section 1).

## 0. Result in one paragraph

Most of Vortex's remaining cost was **clocked units that ran at every edge for nothing**. 864 of its 1 461 clocked
units (all the stages of unrolled pipelines such as `fpnew`'s `out_pipe_*_q`, one `always_ff` per stage writing its own
slice of one packed register) were not skippable, because the rule "a unit that writes a variable another unit also
writes always runs" does not look at bit ranges. 222.7 commit arms ran per simulated cycle and 1.66 % of them changed
anything. `carc_codegen_native::stat` now lets a clocked unit be skipped when the bit intervals of all writers of
every variable it writes are disjoint (`CARC_NO_SLICE_WRITERS=1` restores the old rule). Vortex mini sgemm goes from
**44.3 s to 35.0 s (1.86x to 1.47x Verilator, instructions -22 %)**, hello -31 % cycles. BlackParrot has no such
units (its clocked part is 17 % of the time and 136 of its 200 arms per cycle are assertion units), so it does not
move. A second change (skip a unit that reports on some path, while its last run was silent) is correct but does not
pay everywhere and stays **opt-in** (`CARC_SILENT_SKIP=1`).

## 1. Census (integ/v52 default build)

| | Vortex mini sgemm | BlackParrot 1x1 dhry |
|---|---:|---:|
| CPU s, ours / Verilator (ratio) | 44.26 / 23.79 (1.86) | 40.93 / 23.23 (1.76) |
| instructions per simulated cycle, ours / Verilator | 99.5 K / 59.8 K | 129.1 K / 88.5 K |
| IPC, ours / Verilator | 2.55 / 2.84 | 2.33 / 2.90 |
| units: comb steps / clocked units / dynamic / forced dynamic | 15 302 / 1 461 / 11 / **0** | 55 706 / 2 317 / 12 / 0 |
| event kernel + dynamic threads | 5.3 % of cycles (4 activations per simulated cycle) | 3.6 % |
| `static_eval` + `dirty_scan` | 2.9 % | 2.2 % |
| comb cluster functions `dc*` | **44.0 %** | **62.3 %** |
| clocked dispatchers `crun*` / `ccm*` | **38.6 %** | 17.4 % |
| single-unit functions `u*` | 0.9 % | 5.1 % |

Forced-dynamic units: none left on either design (the 38 of v8-cycle were fixed there; Vortex has 11 dynamic units,
BlackParrot 12, all `Timed`/`SideEffectsInComb`/`BlockingRace`, none in the hot path).

### Comb clusters (`CARC_PROF_WAKE` / `CARC_PROF_CL`, same workloads)

| | Vortex mini sgemm | BlackParrot dhry |
|---|---:|---:|
| clusters (32 steps) | 561 | 1 764 |
| cluster runs per simulated cycle | 95.2 | 286.8 |
| steps run per cycle (share of the comb steps) | 3 048 (20 %) | 9 177 (16 %) |
| runs that changed a marked output | 76.2 % | 68.7 % |
| runs that changed nothing at all (wasted) | 20.4 % (620 steps/cycle) | 31.3 % |
| wasted, by v8-wake's classes (share of the steps run) | B wide variable 1.2 %, C one other variable 6.5 %, D several variables 12.6 % | not classified: the wake-instrumented build needs more than the 10 GB cap (rustc killed) |

Wasted steps cap what any masking or wake refinement can win on Vortex at 20 % of 44 % of the cycles, about 9 %,
and v8-wake2/v8-mask showed the cause-D part is logic masking that only per-step tracking removes. Nothing structural
(clock fan-out, one wide variable) is left in Vortex: B and A are near zero.

### Clocked units (instrumented copy of the generated crate, counters in `crun`/`ccm`)

Vortex mini has 554 dispatch arms (up to four units each) in six words:

* **280 arms entered per simulated cycle** (50 % of all arms), **222.7 of them with a non-blocking commit, and 1.66 %
  of those commits changed any variable**. 221 arms ran at every edge and never changed anything.
* `CARC_NATIVE_LOG`, new line `clocked units: N skippable, not skippable by reason {..}`: 503 skippable; **864 "writes a
  variable another unit writes"**; 94 "system task unit".
* The 864 are pipeline stages: `genblk[i]` per stage, `out_pipe_aux_q[i*5 +: 5] <= ...`; each unit writes one
  slice of a packed register (`n14837 = (n14837 & !0x1f) | v`). `writers[v].len() > 1` made them all "always".

BlackParrot 1x1 has 2 317 clocked units: 1 761 skippable, 556 "system task unit" (assertions, `$error` under
conditions). 200 arms are entered per cycle, 8.3 of them with a commit (36 % change something); **136 arms run at
every edge** and are the assertion units. The slice rule does not apply (no multi-writer variable).

## 2. Changes

| commit | change | switch | test (red without, green with) |
|---|---|---|---|
| f909952 | a clocked unit stays skippable when every other writer of each variable it writes writes disjoint bits (`Unit::writes` intervals; inexact intervals are hulls); census line under `CARC_NATIVE_LOG` | `CARC_NO_SLICE_WRITERS=1` | `static_path::disjoint_slice_writers_of_one_register_are_skippable` (`sv/slicewriters.sv`: a four-stage slice pipeline and an overlapping pair; red: 2 always-run units both ways, green: only the overlapping pair is "always"; native == interpreter in both modes) |
| 2d13505, 781c41d | a unit whose system calls are `$display`/`$write`/`$error`/`$warning`/`$info`/`$finish`/`$stop`, assertion queries and the time (printed only) is skippable while its last run printed nothing; `Context::fx` counts writes, `assert_changed` wakes the units when `$assertoff`/`$asserton` changes the state (also right after a clocked unit that calls them); pure system functions alone no longer pin a unit | `CARC_SILENT_SKIP=1` (**opt-in**) | `static_path::reporting_units_skip_while_silent` (`sv/silentskip.sv`: a checker and an immediate assertion that report at every edge while failing, then `$assertoff` and `$asserton` with unchanged inputs; mutation-checked: without `assert_changed` or without the re-arm after a report, native differs from the interpreter) |

Why the second stays opt-in: section 3.

## 3. Same-binary A/B

One carcilator binary generated every column (the switch is a generation-time environment variable). `off` =
`CARC_NO_SLICE_WRITERS=1`, `on` = the default of this lane, `sil` = default plus `CARC_SILENT_SKIP=1`. `perf stat -e
cycles:u,instructions:u`, CPU 7 or 8, min of 5 interleaved rounds, stdout md5 of the non-`- ` lines identical in every
row. The box carried other lanes' builds and runs, so cycles of identical code move by 1-2 % (rows marked "identical
code" have the same instruction count to the digit). Cells: cycles G / instructions G.

| design (workload) | off | on (default) | change (cycles / instructions) |
|---|---|---|---|
| **Vortex mini sgemm** (`+iterations=3`) | 165.619 / 416.481 | **128.932 / 326.338** | **-22.2 % / -21.6 %** |
| **Vortex mini hello** | 1.087 / 2.879 | **0.752 / 1.919** | **-30.8 % / -33.4 %** |
| BlackParrot 1x1 dhry (`+iterations=15000`) | 153.410 / 359.421 | 152.089 / 359.421 | identical code |
| HammerBlade 2x1 amoadd | 160.562 / 414.692 | 163.879 / 414.547 | +2.1 % / -0.04 % (cycles: load noise) |
| EH1 hiperf dhry 300 | 2.205 / 6.885 | 2.221 / 6.885 | identical code |
| EL2 asic dhry 300 | 6.552 / 19.898 | 6.630 / 19.898 | identical code |
| E902 cmark 1 | 4.196 / 12.342 | 4.197 / 12.343 | +0.01 % instructions |
| OpenTitan hello | 7.569 / 17.801 | **7.093 / 17.253** | **-6.3 % / -3.1 %** |

With the harness (`tools/bench/rtlmeter_carc.py`, CPU time against Verilator's `Vsim` run back to back): Vortex mini
sgemm 44.26 s (1.86x) -> **35.04 s (1.47x)** with Verilator at 23.8 s, stdout identical.

Nothing loses: five designs generate the same instruction count to the digit or within 0.04 %, and Vortex and
OpenTitan gain. (OpenTitan has multi-writer slice registers too; EH1/EL2/E902/BlackParrot have none that qualify.)

### `CARC_SILENT_SKIP=1`, why it is not a default

| design | on (default) | `sil` | change (cycles / instructions) |
|---|---|---|---|
| BlackParrot 1x1 dhry | 152.089 / 359.421 | **135.714 / 347.508** | **-10.8 % / -3.3 %** |
| Vortex mini sgemm | 128.932 / 326.338 | 170.756 / 325.413 (run under load) | cycles not comparable; -0.3 % instructions |
| E902 cmark 1 | 4.197 / 12.343 | 4.247 / 12.451 | **+1.2 % / +0.9 %** |
| EH1 hiperf, EL2 asic (first version of the change) | 2.221 / 6.885, 6.630 / 19.898 | 2.221 / 6.897, 6.699 / 19.917 | +0.2 % / +0.1 % instructions |

It cuts the arms entered per cycle on BlackParrot from 200 to 125 (always-run arms 136 -> 60) and on Vortex from 71
to 61 (27 -> 7), but a skippable assertion unit costs about as much to look at as to run, so the instruction gain is
small. E902's one affected unit is the testbench's `+max_cycles` check (`cycle >= max_cycles`), dirty at every
edge: nothing to skip, the cost is the dispatch. The brief's rule (nothing may lose beyond noise) keeps it opt-in;
BlackParrot's -10.8 % of cycles is the reason to keep the code.

## 4. Regress (scheduling filter, 401 tests, `-j 4`)

* interpreter: 268 pass, 0 pass->fail against `docs/regress-status-v2.tsv` (1 fail->pass)
* native: 284 pass, 0 pass->fail against `docs/regress-status-native.tsv` (1 fail->pass)
* second filter over the assertion / display / task / function / unroll / enum tests (491 tests): interpreter 286
  pass, native 298 pass, 0 pass->fail in both.
(Both runs with `CARC_SILENT_SKIP` unset; the opt-in path is covered by its crate test.) `cargo test --release -p
carc-codegen-native -p carcilator-rt`: 237 passed, 0 failed; clippy (`-D warnings`) and fmt clean on the touched crates.

## 5. Not done, and leads

* Vortex's remaining time is the comb clusters (58 %) and the clocked arms that really have work (21 %); 20 % of
  the comb runs change nothing, 3 % more only an unmarked clock variable. No structural cause is left; masking
  needs per-step wake tracking (v8-wake2 section 5).
* BlackParrot: 136 assertion arms per cycle are the largest clocked item; skipping them with `CARC_SILENT_SKIP=1`
  saves 3.3 % of the instructions. The E902 loss comes from the testbench's `+max_cycles` check (`cycle >= max`,
  dirty at every edge) becoming a dispatched unit; a profile-free rule that keeps such units "always" would make the
  switch a default (a unit reading a counter that its own group increments every edge).
* BlackParrot's wake classification needs a smaller instrumented build (the wrapper makes rustc exceed 10 GB).
* In the commit dispatch (`ccm*`) the commits of the units of one arm repeat identical compare-and-copy lines
  (`v11346 = n11346` four times in arm 34 of Vortex); deduplicating across the units of an arm is a small gain.
