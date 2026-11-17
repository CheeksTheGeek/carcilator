# v9-bp5: BlackParrot 1x1 after the self-profile -- still fetch-bound; the by-name `.carc_cold` section fights the profile (-1 to -1.5 %)

Base main 27c23470. Every number: `tools/bench/rtlmeter_carc.py` (NATIVE_ONLY=1 RTLMETER_COMPAT=0, COMB_NBA_BLOCKING=blackparrot), self-profile **trained on `hello`**
(build log: `self-profile: instrumented build ~140s, training 0.2s (4 profile file(s))`), `perf stat` on CPU 3 (19 idle), interleaved, min of 3.
Workloads are cut down: dhry `+iterations=1500`, cmark `+iterations=2` (BP), EH1 dhry 1500, E902 cmark 2, Vortex mini saxpy 1.
Each BP model was built once per variant: LRM (`def`), `--two-state` (`ts`, also hello-trained), and the experiments below.

## 1. Where the trained build stands (dhry 300 it unless noted; dhry 1500 it: LRM 19.7 G cycles / 45.2 G instr vs Verilator 12.8 / 37.4 = 1.54x)

| dhry 300 it | cycles G | instr G | branch-miss M | ic_fill_miss M (beyond L2) | frontend no-op slots G |
|---|---:|---:|---:|---:|---:|
| LRM, hello-trained | 9.55 | 22.05 | 37.1 | 188 | 27.6 |
| `--two-state`, hello-trained | 5.27 | 14.68 | 12.2 | 3.9 | 13.1 |
| Verilator | 6.60 | 18.81 | 11.2 | 2.9 | 14.0 |

cmark 1 it: LRM 19.0 / 46.4 vs Verilator 14.8 / 40.6 (1.29x); fills 262 M vs 7.5 M. dhry is worse than cmark because its loop is short and the fixed start-up work
(`real_main` readmem, boot) is a smaller share; the marginal cost per dhry iteration is 8.5 M cycles vs 5.2 M (1.65x).

Answers:
* **Still fetch-bound.** ic_fill_miss is 64x Verilator's (39x at 1500 it) and the frontend lost 2.9 slots/cycle vs 2.1. Of the 7 G cycle gap (1500 it), the instruction excess
  (1.21x) explains ~2.7 G at Verilator's IPC; the IPC gap (2.28 vs 2.92) the other ~4.3 G, almost all frontend.
* **The fast path is no longer the problem in instructions**: `dw`+`dc`+`_f` = 47.7 % of the 22 G instructions = 10.5 G, equal to the whole two-state comb path (~10.1 G).
  The extra 7.4 G over two-state is the slow path: `dc_x` 10.7 % + `u*_s` ~7.5 % + `shs` 5.8 % + `xflip` 2.6 % = ~27 % of instructions (5.9 G), and ~28 % of cycles.
* Cycles, ic fills, mispredicts are flat over the same hot sweep: `dw` 37.7 / 38.7 / 35.6 %, `crun`+`ccm` 12.8 / 14.1 / 22.6 %, `dc_x` 10.1 / 11.5 / 8.2 %, `xflip` 3.4 / 5.7 / 4.8 %.
  No single function or class dominates; the largest is the dirty walk.
* Slow-run census (`CARC_XSPEC_STATS=3`, 100 it): 67.1 M slow unit runs (vs 70.0 M fast entries); 41.8 M of them name no variable (X from a cluster-level source). Of the 25.3 M slow runs
  with an output record (`XSOUT`), 44 % end with a fully known output -- the v9-xfield/xfgate class of unnecessary slow runs, mined before (v9-bpx: 94 % of the slow runs read real X).
* Profile coverage is not the limit: training on dhry itself (`SELF_PROFILE_TRAIN=dhry`, 10 s cut) gives only -3 % more cycles (18.75 vs 19.35 G) and ic fills 0.31 -> 0.22 G.

## 2. What was tried (BP dhry 1500, cycles G, min of 3 interleaved; stdout identical)

| variant | cycles | ic_fill G | verdict |
|---|---:|---:|---|
| base (`.carc_cold` for `dc_x`/`u_s`/startup functions, then PGO) | 19.57-19.71 | 0.32-0.36 | |
| **no `.carc_cold` (`CARC_NO_COLD_SECTION=1`) + PGO** | 19.24-19.34 | 0.25 | **-1.5 %** |
| + `-z keep-text-section-prefix` (`.text.hot` / `.text.unlikely` separate) | 19.42-19.58 vs 19.36-19.39 | 0.30 vs 0.27 | negative (+0.3-1 %) |
| + `-C llvm-args=-enable-split-machine-functions` | 19.35-19.66 vs 19.40-19.51 | 0.26-0.30 | negative (neutral) |
| + `-C llvm-args=-hot-cold-split=true` | 19.61-19.73 vs 19.4-19.5 | 0.29-0.34 | negative (+1 %) |
| diagnostic: trained on dhry (no `.carc_cold`) | 18.67-18.82 vs 19.27-19.36 | 0.22 | upper bound of a better profile: -3 % |

Why the section loses: the by-name rule (docs/spikes/v9-xfoot.md, written before the self-profile) puts every `dc<N>_x`, `u<d>_<u>_s` and start-up function in `.carc_cold`, an orphan output
section. With a profile the slow functions that do run (10-12 % of BP's instructions, 11.5 % of its ic fills) end up there unsorted, among 7.5 MB of functions that never run, and outside the
call-graph ordering lld applies inside `.text`. Leaving the placement to the profile cuts the beyond-L2 fills 30 % (0.35 -> 0.25 G) at identical instructions.

## 3. The change (commit "self-profile: drop the by-name .carc_cold section for the profile-guided build")

`selfpgo::run`, between the training run and the profile-guided build, removes the `.carc_cold` attribute lines from the generated workspace sources
(`carc_codegen_native::drop_cold_section_for_pgo`; the attribute does not change the IR a profile is matched against, and the PGO build recompiles every crate anyway). If the profile build fails the
lines are put back (`restore_cold_section`) before the normal build. A build without a self-profile keeps the section (it is the static fallback). `CARC_PGO_KEEP_COLD_SECTION=1` keeps it
(the A/B switch). Removing only the slow functions and keeping the start-up ones in `.carc_cold` was measured too: 19.41-19.79 vs 19.34-19.52 for removing all (the leftover 1 MB section costs
~0.9 %), so all are removed.
Tests (`coldsec.rs`): `unmarking_removes_every_attribute_and_marking_restores_it` (round trip), `a_workspace_is_unmarked_in_place_and_restored` (nested files rewritten, `target/` and unmarked files untouched, restore
is exact).

## 4. Per-change table (final binary, base = `CARC_PGO_KEEP_COLD_SECTION=1`, hello-trained, min of 3 interleaved, CPU 3)

| workload | base cycles G | new cycles G | change | instr G | vs Verilator (cycles) | stdout |
|---|---:|---:|---:|---:|---|---|
| BP 1x1 dhry 1500 | 19.56 | 19.32 | **-1.2 %** | 45.22 (=) | 1.52x -> 1.50x (12.85) | identical |
| BP 1x1 cmark 2 | 31.63 | 31.30 | **-1.0 %** | 79.31 (=) | 1.357x -> 1.343x (23.31) | identical |
| EH1 dhry 1500 | 11.81 | 11.72 | -0.8 % | 34.04 (=) | 1.285x -> 1.275x (9.19) | identical |
| E902 cmark 2 | 7.399 | 7.438 | +0.5 % (min; three pairs all +0.3-0.4 %) | 22.68 (=) | 0.68x (10.84) | identical |
| Vortex mini saxpy 1 | 44.58 | 44.15 | -1.0 % (medians -0.4 %) | 99.73 (=) | 1.65x (26.71) | = base; both differ from Verilator by the documented X-message lines |

E902's +0.4 % is at the edge of the +-0.5 % spread of these sets; every other design is flat or faster.

## 5. What is left

BP is at 1.50x (dhry) / 1.34x (cmark) of Verilator's cycles with the same instruction count in the fast path as two-state; the loss is the ~27 % of instructions in the slow path and a hot sweep of
~1 MB that does not stay in the 1 MB L2. Placement flags (keep-text-section-prefix, machine-function splitting, hot/cold outlining) and a perfect profile (-3 %) do not close it.
