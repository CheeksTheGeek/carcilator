# v8-xs3: XiangShan comb dispatch (`crun`), and the opt-level cliff behind it

Lane v8-xs3, 2026-11-08, branch `lane/v8-xs3` from `lane/v8-xs2` (ab12b6c). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`, test `dhry`, pinned CPU 21 for the A/B runs (CPUs 12-21 shared with other lanes). **Instructions are the
decision column** (`perf stat -e instructions:u` repeats to 1e-3 between identical runs; cycles move by 20-40 % with
the SMT sibling load), cycles are reported as min of the rounds.

## 0. Result in one paragraph

`crun` is not "comb dispatch" (that is `dw`/`dc`): it is the dispatch of the **clocked units** (`s.cm` bits), one function
per 64 units, each arm `{ copy the unit's outputs; call the unit; compare them; set the dirty bits }`. On XiangShan
mini-chisel6 it was 36.9 % of the instructions, and the cause was not in its logic: **`crun10` (1.16 MB of source) and
`crun14` (1.34 MB) are above `crates::HUGE_FN_BYTES` (1 MiB), so the two crates holding them (`n_c11`, `n_c12`, with the hot
units `u0_113510`, `u0_128478`, ... beside them) were built at opt-level 0.** Three fixes, one per commit, each behind a
switch, take mini-chisel6 dhry (100 iterations) from **86.106 G to 41.923 G instructions (-51.3 %)**, stdout identical:

| step (same generated program, generation-time switch) | instr G | step | cumulative |
|---|---:|---:|---:|
| base (all three switches off, = v8-xs2 `on`) | 86.106 | | |
| 1. `crun` arms with long bodies are functions of their own (`CARC_NO_CRUN_OUTLINE=1` off): no crate is huge because of `crun` | 60.914 | -29.3 % | -29.3 % |
| 2. a unit's wrapper tests all its outputs at once (`CARC_NO_UNIT_ANY=1` off) | 51.975 | -14.7 % | -39.6 % |
| 3. the outputs of a unit are compared as contiguous blocks (`CARC_NO_UNIT_BLOCKS=1` off) | 41.923 | -19.3 % | -51.3 % |

(Binaries: base = the v8-xs2 code (carc-base, ab12b6c); step 1 = commit 8fa6d5b with `CARC_NO_UNIT_ANY=1`; step 2 = the same
binary with the defaults; step 3 = commit 7d10295 (carc-c). A build of the wrapper change alone, without the outline, gave 51.831 G.
Section 5 repeats base and all-on with the one final binary and the switches.)

## 1. Where the 35.9 % went (before any change)

Profile build = the ordinary build (`perf record -e instructions:u -c 400000`, mini-chisel6 dhry, 60 iterations, 170 770 samples,
symbols are enough: `perf annotate` segfaults on the 72 MB binary, so the samples were classified by address against
`objdump -d` of each `crun*` function; scripts are not kept, the method is in this section).

| share of all instructions (base) | |
|---|---:|
| `crun0..17` (clocked-unit dispatch, incl. the arms and the wrappers inlined into them) | **36.9 %** |
| clocked / merged units `u0_N` called from it | 44.4 % |
| `dw`/`dc` comb clusters | 13.6 % |
| `ccm` commit pass | 1.3 % |
| rest | 3.8 % |

Inside `crun` (63 034 samples), instruction by instruction:

| inside `crun` | % of `crun` | % of all |
|---|---:|---:|
| change detection after the call: `cmp`/`setne`/`neg`/`and`/`or [dm]`/`mov [dm]` per output (12 instructions each, a store-forwarding chain on the same `dm` word) | 31.3 | 11.5 |
| stack traffic: the old values of the outputs spilled and reloaded (an arm has 50-300 of them live across the call) | 14.8 | 5.5 |
| the copies of the old values (`let b = s.vN`) | 2.1 | 0.8 |
| calls (`call u0_N`) | 0.04 | 0.0 |
| the walk over the `cm` word (`tzcnt`, bit clear, loop branch) | 1.2 | 0.4 |
| the rest (inlined `#[inline]` unit bodies, arm glue, O0 temporaries) | 51.8 | 19.1 |

Reading it: the sparse walk over dirty bits is already there (`dw*` visit `tzcnt` of `dm`, `crun*` visit `tzcnt` of `cm`; a clean
word costs one load and one test), the call overhead is nil, the i-cache is not the problem (L1-icache misses per 1 000 instructions
6.6 before, 7.0 after). What costs is the code shape: 12 instructions per output, branch-free, un-hoisted, **and compiled
at opt-level 0**: the instruction sequence `setne; and $1; movzbl; mov; xor; sub; and; or mem; mov mem` is what LLVM -O0 emits for
`((a != b) as u64).wrapping_neg() & mask`. The reason is in `Cargo.toml` of the generated workspace: `n_c11` and `n_c12` had
`opt-level = 0`, the setting `lib.rs` gives to a crate that holds a function of `HUGE_FN_BYTES` (1 MiB) or more, and
`crun10` (1 164 744 bytes of source) and `crun14` (1 341 372) are exactly that. The two crates also hold `u0_113510`,
`u0_128478`, `u0_119506`, ... (the perf-counter bank and the largest units): in the 60-iteration profile `u0_N` fell from 75 778
to 36 419 samples with the same unit source and the same call counts (45 488 calls of `u0_113510` in both, `perf probe`).

Against Verilator on the same 100-iteration run (reference binary of the harness): 54.23 G instructions (0.58 IPC), of which
`nba_comb` 40.7 %, `nba_sequent` 51.2 %, the rest 7.9 % (`__popcountdi2` 5.4 %). Ours was 86.11 G (1.59x), and 1.34x the
Verilator CPU time on the full run.

## 2. Fix 1: `crun` arms with long bodies are functions of their own (`CARC_NO_CRUN_OUTLINE=1` off)

`stat.rs`: an arm of `crun{w}` whose text is longer than 4 096 bytes (`CARC_CRUN_OUTLINE_BYTES`) becomes
`#[inline(never)] fn cra{w}_{b}(s, k)` and the dispatch calls it. `crun` then stays far below 1 MiB, and so does every other
function; no crate is at opt-level 0 because of it (mini-chisel6: 4 -> 2 crates at opt-level 0, the remaining two hold `dirty_scan`
(1.75 MB, 0.12 % of the instructions) and the cold start-up code). The call costs 5 instructions per unit run against arms of
30 KB. Test `static_path::long_dispatch_arms_are_functions` (`sv/unitany.sv`, threshold 1 byte so that the small design has
outlined arms: native == interpreter with and without the switch; no `fn cra` with the switch, one or more without).
mini-chisel6 dhry: 86.106 -> 60.914 G (-29.3 %).

Not re-trying v8-cone/v8-wake2: nothing here changes which clusters run or how they are formed; this is a code-placement fix.

## 3. Fix 2: the wrapper of a unit tests all its outputs at once (`CARC_NO_UNIT_ANY=1` off)

The wrapper `{ let b_i = s.v_i; ...; unit(s); { let ch = ((s.v_i != b_i) as u64).wrapping_neg(); s.dm[w] |= ch & m; ... } ... }`
becomes: one flag per set of outputs with **identical marks** (outputs that wake the same clusters/units/watchers: 56 outputs of
one unit mostly wake a handful of clusters), `if f0 | f1 | ... { masks; one OR per dirty word }`. When nothing changed (the common
case: 39 % of cluster runs change nothing, and most registers hold) the mask arithmetic is skipped, as `any_skip` does for the
`dc` clusters. Test `static_path::unit_wrapper_tests_all_outputs_at_once` (`sv/unitany.sv`: eight registers of one unit, a second
unit on the other clock edge reads them; inputs make some change every cycle, some rarely, some never; native == interpreter in
all three switch combinations; `let uf0 = ` appears only with the pass). Red by construction: the old generator has no `uf0`.
mini-chisel6, both opt-levels equal (fix 1 on): 60.914 -> 51.975 G (-14.7 %).

## 4. Fix 3: unit outputs compared as contiguous blocks (`CARC_NO_UNIT_BLOCKS=1` off)

The `dc` clusters already keep their outputs in contiguous, size-sorted, 16-byte-padded blocks (`region.rs`) and compare a block
with one `snap` before and one `diff` (SSE2 `pcmpeqb`/`pmovmskb`) after. A clocked unit's wrapper now does the same for its
outputs that no cluster block holds (variables written by one unit only, at most 128 bits, from 8 outputs up,
`CARC_UNIT_BLOCK_MIN`): `let ub = snap(&s.vFIRST); unit(s); let um = diff(&ub, &snap(&s.vFIRST));` and a group's flag is
`(um & bytes_of_the_group) != 0`. 300 outputs of one arm cost 5 vector ops instead of 300 loads, 300 spills and 300 compares.
Outputs another block already owns, and wider ones, keep the scalar compare. Test: the same
`unit_wrapper_tests_all_outputs_at_once` (`let ub...: [u8; N]` only without `CARC_NO_UNIT_BLOCKS`; native == interpreter).
mini-chisel6: 51.975 -> 41.923 G (-19.3 %).

## 5. Same-binary A/B (final binary = commit 061b5ed code, switches `CARC_NO_UNIT_ANY=1 CARC_NO_CRUN_OUTLINE=1 CARC_NO_UNIT_BLOCKS=1` off)

`perf stat -e cycles:u,instructions:u`, pinned CPU 21, alternating order, md5 of the non-`- ` stdout lines identical in every cell.
G = 1e9, min of the rounds; cycles share the box with other lanes (SMT siblings), read them as a check only.

| design (test, plusargs, rounds) | off instr | on instr | change | min cycles off -> on | note |
|---|---:|---:|---:|---|---|
| XiangShan mini-chisel6 (dhry, 100 it, 3) | 86.106 | 41.923 | **-51.3 %** | 110.154 -> 56.971 (-48.3 %) | crates at opt-level 0: 4 -> 2 |
| XiangShan mini-chisel3 (dhry, 150 it, 3) | 87.871 | 59.849 | **-31.9 %** | 119.886 -> 90.722 (-24.3 %) | opt-level 0 crates 4 -> 2 |
| VeeR-EH1 hiperf (dhry 300, 5) | 6.892 | 6.892 | 0 | 2.229 -> 2.238 (+0.4 %, noise) | generated units unchanged |
| VeeR-EL2 asic (dhry 300, 5) | 19.884 | 19.872 | -0.06 % | 6.702 -> 6.724 (+0.3 %, noise) | |
| XuanTie-E902 (cmark 120, 5) | 1312.944 | 1308.465 | -0.34 % | 474.016 -> 464.989 (-1.9 %) | |
| Vortex mini (hello, 5) | 2.846 | 2.846 | 0 | 1.093 -> 1.101 (+0.7 %, noise) | |
| OpenTitan hello (5-7) | 17.759 | 17.720 | -0.22 % | 7.555 -> 7.733 (+2.4 %; see below) | |

OpenTitan cycles are inside the layout noise of that design, not a mechanism: four more builds of the same final code with one
switch off each ran 7.555 (all off, 17.759 G), 7.632 (`CARC_NO_UNIT_ANY=1`, 17.759 G: identical instructions to all-off),
7.612 (`CARC_NO_CRUN_OUTLINE=1`, 17.720 G: identical instructions to all-on), 7.692 (`CARC_NO_UNIT_BLOCKS=1`, 17.736 G) and 7.733 (all on)
G min cycles, so builds with equal instruction counts differ by up to 1.6 % (v8-xs2 saw the same: 7.91 vs 7.96 and 7.55 vs 7.50
for one code). In an earlier pair of 7-round runs all-on was 7.623 / 7.554 against 7.510 / 7.536 all-off. Instructions go down by
0.22 % and stdout is identical, so default ON stays; the OpenTitan crun is below 1 MiB (the outline switch changes nothing there).

Decomposition on mini-chisel6 (100 it, instructions, different builds of the same code with the switches set accordingly):
base 86.106; outline only 60.914 (-29.3 %); outline + any 51.975 (-39.6 %); all three 41.923 (-51.3 %). Without the outline
fix, the any-flag alone gave 51.831 G because shrinking `crun10/14` under 1 MiB also took the crates off opt-level 0: the
two fixes are not independent, which is why the rows above are cumulative, not additive.

Harness full run (975 iterations, `NATIVE_ONLY=1`, CPU seconds ours / Verilator, run back to back under the same box load):
mini-chisel6 168.6 s / 125.4 s = **1.34x** with the switches off, 90.8 s / 117.2 s = **0.77x** with them on (ours faster than
Verilator; Verilator's own CPU time varies 117-170 s with the box load, so the ratio is the figure, not the seconds);
mini-chisel3 169.8 / 111.3 = 1.53x off, 117.6 / 107.8 = **1.09x** on. Build wall time is unchanged (mini-chisel6 327.8 -> 287.9 s,
mini-chisel3 883 -> 919 s, 4.8 / 10.0 GB peak both). default-chisel6 was not rebuilt (its 1 060 s build at 40 GB is outside this
lane's one-build allowance); it has the same shape (2.5x more of mini) and the same crun sizes scale up, so a similar cliff is
likely: not measured.

## 6. Profile after the three fixes (mini-chisel6, same method)

`crun`+`cra` 24.4 % of the instructions (was 36.9 %), of which 80 % is arm glue and inlined unit bodies, 14.8 % stack, 3.7 %
change detection; units `u0_N` 40.3 %, `dw`/`dc` clusters 27.2 %, `ccm` 2.6 %. What is left is the units themselves and the comb
clusters; the per-output wrapper is no longer visible.

## 7. Not done

* default-chisel6 build (see above) and OpenPiton/NVDLA/C910-size designs: any design whose `crun` or other dispatch function
  reaches 1 MiB is exposed to the same cliff; `ccm{w}` (the commit pass, same arm shape) is below it on every design measured but
  is not outlined.
* The huge functions still at opt-level 0 (`dirty_scan`: 1.75 MB in mini-chisel6, 0.12 % of the instructions) stay as they are.
* Wasted cluster runs (39 % of runs change nothing): not touched; the dispatch cost is now small enough that the census of
  v8-xs2 should be redone before spending on it.
* Units with fewer than 8 compared outputs keep the scalar (grouped) wrapper; a variable shared by several units is in at most
  one block.

## 8. Regress

Scheduling filter (401 tests, `-j 4`, binary of commit 7d10295 = final code): native **284 pass, 0 pass->fail** against
v8-xs2's `rg-n.tsv` (284) and `lanes-v8/sched_n.tsv` (278, 9 fail->pass); interpreter **268 pass, 0 pass->fail** against v8-xs2
(268); against `sched_i.tsv` the only difference is `t_scheduling_2` (fails in interp since main). `cargo test --release -p
carc-codegen-native`: 69 test binaries, 471 passed, 0 failed. Clippy over the workspace (`--exclude carc-passes carc-ast carc-emit
carc-sched`) clean, `cargo fmt --all` applied.

## 9. Files

`crates/carc-codegen-native/src/stat.rs` (all three fixes), `tests/static_path.rs`, `tests/sv/unitany.sv`.
