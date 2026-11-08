# v8-xs4: why most clocked units of XiangShan were never skipped

Lane v8-xs4, 2026-11-08, branch `lane/v8-xs4` from `lane/v8-o0` (e63b400). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`, test `dhry`. A/B runs pinned to CPU 21, `perf stat -e cycles:u,instructions:u`, alternating order, min of
3 (EL2 5), md5 of the non-`- ` stdout identical in every cell. The box was loaded the whole time (other lanes, plus my own
builds on CPUs 12-20), so **instructions are the decision column**; cycles are reported as the min of the rounds and
move by 20-40 % with the SMT sibling's load. The A/B pairs are one binary (`bin/carc-x1`), only the generation-time
switch differs; the default-chisel6 and mini-chisel3 "off" side is v8-o0's kept model (same code as the switch off).

## 0. Result in one paragraph

On XiangShan chisel6, **77 % of the clocked units that cannot be skipped were refused for one reason: a zero-time `initial`
block also writes their registers** (Chisel's randomised register initialisation, 27 440 variables on mini-chisel6). The
skip rule (`stat.rs`, `skip_rd`) treats every variable in `dyn_writes` as "another writer may restore it", so 1 084 of
the 1 411 non-skippable units of mini-chisel6 ran at *every* clock edge although nothing they read had changed (91 % of unit
runs changed no output). An `initial` body the schedule placed `Initial` runs once before any edge, and `cm` starts all
ones, so each such unit still runs at its first fire and rewrites its outputs; afterwards it can be skipped like any other.
`dyn_writes_late` is the part of `dyn_writes` that can happen later (suspending/timed processes, delayed NBA sites, DPI
exports); the skip rule now asks that one (`CARC_NO_INIT_SKIP=1` restores the old rule). Results (instructions, min of 3):

| design (dhry) | off instr | on instr | change | min cycles off -> on |
|---|---:|---:|---:|---|
| XiangShan **default-chisel6** (100 it) | 82.847 G | 71.833 G | **-13.3 %** | 232.3 -> 174.3 G (-25 %) |
| XiangShan mini-chisel6 (100 it) | 41.923 G | 37.341 G | **-10.9 %** | 56.1 -> 41.9 G (-25 %) |
| XiangShan mini-chisel3 (150 it) | 59.656 G | 59.656 G | 0 (no `initial` writers: unaffected) | 96.0 -> 94.1 G (noise) |
| VeeR-EL2 asic (dhry 300, 5) | 19.872 G | 19.874 G | 0 | 6.625 -> 6.651 G (noise) |
| OpenTitan default (hello) | 17.720 G | 17.720 G | 0 (identical code) | 7.657 -> 7.583 G (noise) |

Against Verilator (interleaved on the same CPU, same box load, min of 3 rounds; Verilator = the harness's reference build):

| design (it) | Verilator instr / cycles | ours instr / cycles | ours / Verilator (cycles) |
|---|---:|---:|---:|
| default-chisel6 (100) | 120.149 G / 383.188 G | 71.833 G / 170.624 G | **0.45x** |
| mini-chisel6 (100) | 54.234 G / 86.838 G | 37.341 G / 43.241 G | **0.50x** |
| mini-chisel3 (150) | 56.661 G / 97.865 G | 59.656 G / 94.681 G | 0.97x |

Harness full runs (975 iterations, CPU seconds ours / Verilator, run back to back under heavy load of my own builds, so read
the ratio): default-chisel6 264.4 / 317.4 = **0.83x** (v8-o0: 1.01x); mini-chisel6 76.2 / 114.7 = **0.66x** with the pass
against 93.4 / 114.7 = 0.81x with `CARC_NO_INIT_SKIP=1`; mini-chisel3 142.1 / 108.0 = 1.32x (instructions unchanged: this
is load, see section 4). stdout identical to Verilator in every harness cell.

## 1. Census (before any change)

### 1.1 Where the cycles go, default-chisel6 (v8-o0's kept model `xs6d-on`, 100 it, perf record cycles:u 42 629 samples)

| class | share of cycles |
|---|---:|
| clocked units `u0_N` (the 3 162 units, including their wrappers when inlined elsewhere) | 61.6 % |
| `dw`/`dc` comb clusters | 18.6 % |
| `crun` + `cra` (clocked-unit dispatch and the outlined arms) | 16.1 % |
| `ccm` commit pass | 1.0 % |
| `dirty_scan` | 0.2 % |
| memcpy class (`memcpy`/`memmove`/`memset`) | 0.01 % |
| other | 2.5 % |

The flat profile is long: the largest unit is `u0_252986` (4.7 %, a 70 000-line priority-mux ladder), then `u0_47594` 2.3 %,
`u0_55422` 1.3 %, ... no single function above 5 %. perf stat of the same run: 82.8 G instr, 262.5 G cycles (IPC 0.32), L1-icache
misses 7.4 per 1 000 instructions, against Verilator 120.1 G instr, 351.0 G cycles (IPC 0.34). Verilator's own profile: `nba_sequent`
57.8 %, `nba_comb` 40.0 %, `__popcountdi2` 0.75 %. Dirty scanning and memcpy are not the cost on this design.

### 1.2 Clocked-unit census (`CARC_PROF_UNITS=1`, mini-chisel6, 100 it; default-chisel6 has the same shape)

New measurement mode (this lane). `UBIT`/`UWHY` are printed at generation time, `UFIRE <bit> <fires> <runs with a change>` at exit.
A "change" is any compared output of the unit's wrapper or any non-blocking target at the commit that differs.
(The profile builds of v8-xs3/v8-xs2 for `CARC_PROF_UNITS` had never compiled: a literal `unsafe unsafe extern`, an array sized by
the number of bits instead of the number of `cm` words, and top-level `static mut`/`extern "C" fn` items that make `crates::split`
refuse the split; all three fixed.)

| | before | after the fix |
|---|---:|---:|
| unit fires (arm runs, 1 arm = up to 4 units) | 126.3 M | 75.7 M |
| runs in which something changed | 10.9 M | 12.4 M |
| fires that changed nothing | **91.4 %** | 83.6 % |
| clocked units not skippable (`UWHY`) | 1 411 | 327 |
| ... `wr_dyn` (the unit writes a variable in `dyn_writes`) | **1 084** | 0 |
| ... `sys` ($display/$fwrite/DPI) | 322 | 322 |
| ... `impure` | 5 | 5 |
| share of fires in "always" arms | 76 % | 30 % |

`wr_dyn` is the cause: `CARC_DYN_WRITER_LOG=_` lists 27 440 dynamic writers of variables, 27 434 of them are `Initial` processes
(the 6 others are `ContAssign` of wide values). The `sys` units are the `assert(false.B)` blocks of `LogUtils.scala`
(`if (cond) $fwrite(..); dpi(..)` per assertion, 6.7 % of the cycles); they have side effects and stay always-run.

## 2. The fix (`CARC_NO_INIT_SKIP=1` off)

`stat.rs`: the part of the planner that builds `dyn_writes` also builds `dyn_writes_late`, which does not take the variables written
by a process with `Placement::Initial` (the `initial_once` flag the planner already computed: a non-suspending `initial` body the schedule
runs once before any edge) or by variable initialisers; delayed NBA sites (`q <= #d`), DPI exports and every other dynamic
process still add to it. `skip_rd` asks `dyn_writes_late` for the outputs of a unit (the read side of the rule is unchanged).
Why it is sound: `s.cm` starts all ones, so a unit runs at the first fire of its group (after the `initial` bodies, which run
before any edge), writes its outputs from its inputs there, and a skipped run afterwards can only differ if something it reads
changed, which wakes it. The initial body's own stores notify readers through the dynamic store path as before.

Tests (`tests/static_path.rs`, `tests/sv/initskip.sv`):
* `initial_written_registers_are_skippable_units`: eight registers (one per rate: every cycle, rarely, never, hold) written by a
  zero-time `initial` and a clocked unit; native == interpreter with and without the switch; the unit is dispatched through `cm`
  (`fw[0] |= (g0 as u64)` in the source) only with the pass. Red by construction (the generator without the pass has no `cm` bit).
* `clocked_groups_without_skippable_units_are_straight_line` (existing): its design (`stateval.sv`) initialises its registers in an
  `initial` block, so with the pass it has skippable units; the test now asks for the old rule (`CARC_NO_INIT_SKIP=1`) to keep testing the
  straight-line group.

## 3. Checks

* Scheduling filter (401 tests, `-j 4`): native **284 pass, 0 pass->fail** against v8-o0's `rg-n.tsv` (284); interpreter **268 pass,
  0 pass->fail** against v8-o0 (268).
* `cargo test --release -p carc-codegen-native --no-fail-fast`: 69 binaries, 473 passed, 0 failed. Clippy over the workspace
  (`--exclude carc-passes carc-ast carc-emit carc-sched`) clean, `cargo fmt --all` applied.
* Build cost of the generated programs: default-chisel6 1 083 s (v8-o0: 1 012 s, noise of a loaded box), mini-chisel6 328 s,
  EL2 134 s / 102 s (on/off, load), OpenTitan 464 s both.

## 4. mini-chisel3: not a `wr_dyn` design

mini-chisel3 has 34 406 clocked units (10x mini-chisel6: one per register) and **no** `wr_dyn` unit (`UWHY`: 324 `sys`, 5 `impure`), so the
fix changes nothing there (59.656 G instructions both ways, stdout identical). It stays the weakest config: 0.97x of Verilator in
cycles, 1.05x in instructions (section 0). Its census (`CARC_PROF_UNITS`, 60 it, 8 717 arms, 266.1 M arm fires; `CARC_PROF_CL`, 13 188 clusters):

| mini-chisel3 | |
|---|---:|
| cycles by class (perf, 29 890 samples) | clusters `dw`/`dc` 33.1 %, `crun` 28.4 %, units 26.6 %, `cra` 5.2 %, `ccm` 1.5 %, other 5.2 % |
| unit arm fires that changed no output | **85.7 %** (38.2 M of 266.1 M) |
| arms that fire at >= 90 % of the clock edges | 642 arms = **55.9 % of all fires**, their fires change something 14.3 % |
| all other arms (8 075) | 117.4 M fires, 14.4 % change |
| cluster runs (`CARC_PROF_CL`) | 87.0 M runs, 51.1 % change nothing (v8-xs2 saw 39 % on mini-chisel6) |
| variables most arms wait on (`UREAD`) | `reset_sync_resetSync_o_reset` 8 146 arms (changes a few times); 257-258 arms each on `busPMU_1.timer`, `busPMU_1.resolveRecord`, `ssit.state`, `ssit.resetStepCounter`, `waittable.*`, ... (free-running counters and the records they feed) |

Reading it: about half of the unit runs of mini-chisel3 are the logging/PMU registers (`busPMU`, `ssit`, `waittable`, the
ChiselDB-style record tables) that read a free-running counter (`timer`, a step counter) beside an enable: the counter changes every cycle,
so the 257 units that read it are woken every cycle, and in 86 % of the runs the enable is off and nothing is stored. That is the
guard-by-enable shape (the value read matters only when the enable holds), not a code-placement problem: the per-run cost is
the dispatch, the old-value copy, the call and the compare (about 100 instructions for a 1-output unit; the unit body is 30), so a cheaper
per-run path would give at most a few percent, and the structural fix is to make the wake conditional on the enable (a data read whose
only use is under a branch of a control read need not wake the unit while the control read is false). Not attempted in this lane:
it needs a per-unit analysis of which reads are control and which are guarded data, a new wake kind in `marks_for`, and a reducer with
guarded and unguarded readers; the numbers above are the brief for it.


## 5. Not done

* The 322 `sys` units (assertion blocks, 30 % of the unit fires, 6.7 % of the cycles) stay always-run: they have side effects whose
  condition may hold in consecutive cycles without any read changing.
* 84 % of the remaining unit fires still change nothing on mini-chisel6 and 86 % on mini-chisel3: a unit wakes when any of its reads
  changes, and most reads are enable/data signals of registers that hold (section 4: guard-by-enable wake is the next structural step;
  mini-chisel3 is the config that did not get below Verilator by a margin in this lane).
* The ladder-shaped giant units (`u0_252986`, a 70 000-line priority mux of 12 557 nested labelled blocks) are still one function each.

## 6. Files

`crates/carc-codegen-native/src/stat.rs` (`dyn_writes_late`, `UWHY`/`UFIRE`/`UCHG` census), `tests/static_path.rs`, `tests/sv/initskip.sv`,
`docs/spikes/v8-xs4.md`. Switch: `CARC_NO_INIT_SKIP=1` (generation time). Measurement: `CARC_PROF_UNITS=1`.
