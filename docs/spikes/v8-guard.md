# v8-guard: guard-by-enable wake for clocked units

Lane v8-guard, 2026-11-08, branch `lane/v8-guard` from `lane/v8-xs4` (473717c). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`. A/B runs pinned to CPU 21 (20 for the small designs), `perf stat -e cycles:u,instructions:u`, order
alternating per round, min of 3 (5 for OpenTitan), md5 of the non-`- ` stdout identical in every cell of every table. The
box was shared with other lanes: **instructions are the decision column**, cycles move by 5-20 % with the load, so the
cycle columns are the min of the rounds taken while none of this lane's builds ran. The "off" side is v8-xs4's kept model
(same code as `CARC_NO_GUARD_WAKE=1`) except for the small designs, where it is the same binary with the switch.

## 0. Result

**The mechanism is exact and does what it was built for, but it does not pay on the target, so it ships off by default**
(`CARC_GUARD_WAKE=1` turns it on; with it off the generated code is the old code). On mini-chisel3 it removes 35 % of the
clocked-unit fires (266.1 M -> 173.2 M at 60 iterations; the runs that change an output stay 38.1 M), yet mini-chisel3
cycles go **up 2.4 %** with it (instructions -0.4 %), mini-chisel6 up 2.5 % (+0.6 % instructions): the fires it removes are warm,
short and repeated every cycle, and the tests at the writers cost about what they save. It wins where the tested variables are
few and the readers many: default-chisel6 -2.1 % instructions / -4.2 % cycles, OpenTitan -1.2 % / -2.2 %; EL2, Vortex and
Caliptra are untouched (no variable has 16 guarded readers).

The useful finding is a side effect. My first mini-chisel6 numbers (-5 % instructions) came from giving the units with guarded
reads a dispatch bit of their own, not from the tests: **a dispatch cluster of 4 units that wake for different reasons runs all 4
for each reason.** A cluster policy that joins a unit only if its reads overlap the cluster's first member by >= 50 %
(`CARC_CLJ=50`, off by default) gives, with no guard test at all, mini-chisel6 **-6.5 % instructions, -5.5 % cycles**
(0.492x -> 0.465x of Verilator), mini-chisel3 -1.4 % / -1.1 % (0.922x -> 0.912x); the guard tests add nothing on top (-6.4 % / -6.7 %,
-1.5 % / +0.1 %). It is off because OpenTitan runs the same instructions with 6 % more cycles when its clusters shrink; a per-design
choice (or a measured wake rate) has to decide it.

## 1. The problem (from v8-xs4 section 4)

On XiangShan mini-chisel3, 85.7 % of the clocked-unit fires change nothing. 642 arms fire on >= 90 % of the clock edges
(55.9 % of all fires) because they read a free-running counter (`busPMU_1.timer`, `ssit.state`, `ssit.resetStepCounter`,
`waittable.*`) beside an enable that is off about 86 % of the time. The Chisel shape is

```
always @(posedge clock or posedge reset)
  if (reset) latencyRecord_511_timeStamp <= 64'h0;
  else if (_T_371) begin
    if (9'h1ff == auto_in_a_bits_source) latencyRecord_511_timeStamp <= timer;
  end
```

`timer` is read only under `!reset && _T_371 && source == 511`, but it changes every cycle, so the unit is woken every cycle.

## 2. Analysis: control reads and guarded data reads

Every clocked unit is a CFG of blocks (`carc_ir::Body`). For every block of a unit `guard.rs` computes the **facts** that hold
on every path from the entry to it: atoms "variable x is non-zero / zero / == c / != c" established by the branches on the way
(a forward dataflow over the DAG: `facts(B) = intersection over predecessors P of facts(P) + edge(P->B)`; the edge of a `Branch`
adds the atoms its condition implies: a variable, `!c`, `a && b` (true edge), `a || b` (false edge), `var == const`,
`var != const`, through zero-extension and casts; a loop in the unit refuses the whole body). The emitter (`fast.rs`) records
the facts of the block of each variable read it emits (`rd_facts`, aligned with `rd`), after the same copy forwarding the read
itself uses.

* A **control read** is a read with no facts (it happens on every run), or a variable that is a fact atom.
* A **guarded data read** of variable D by a unit: every read of D in the unit is in a block with facts. D is then needed only
  while one of the conjunctions of those facts holds (at most two atoms per conjunction, the most selective: `== c`, then a
  1-bit test; at most four conjunctions per unit).

Atoms are restricted to two-state native variables of at most 64 bits (`nat_width_2s`; a four-state variable or a two-plane
native variable has no atom, so a read under an X/Z-capable guard is unguarded and the unit runs: this is structural, the
reducer's `fq` guard goes through the event kernel and never reaches the check), not arrays, not forced (`is_forced_native`),
read by the unit, and not written by it. Atoms on variables named `*reset*`/`*rst*` are dropped from a conjunction (a weaker
necessary condition is still sound; a reset is almost never asserted, so testing it at the writer is wasted work). A read whose
conjunction becomes empty is unguarded.

### Census (mini-chisel3, `CARC_PROF_UNITS=1`, generation only, every guarded pair)

| | |
|---|---:|
| clocked units | 34 406 |
| skippable units | 34 086 (324 `sys`, 5 `impure`: unchanged) |
| (unit, variable) read pairs of skippable units | 195 945 |
| ... of which guarded data reads | **60 939 (31 %)** |
| variables with at least one guarded reader | 37 531 |

The hot variables of v8-xs4 section 4 are all fully guarded: `busPMU_1.timer` 512 of its 513 reader bits, `ssit.state` 1 024 of
1 027, `ssit.resetStepCounter` 1 024 of 1 026, `waittable._data_T_1` 1 024 of 1 024, `ssit._T_12` 1 024 of 1 025. OpenTitan has
7 572 guarded pairs but five variables with >= 16 guarded readers (`csr_wdata_int` of the two Ibex cores, the PWM and ADC
register write data); EL2, Caliptra and Vortex have none that reach 16.

Runtime census (`CARC_PROF_UNITS=1` build, every guarded pair tested at the commits and the comb clusters, 60 iterations): unit
arm fires 266.1 M -> 173.2 M (-35 %), runs that changed an output 38.2 M -> 38.1 M (nothing needed was skipped), arms that fire
on >= 90 % of the edges 642 -> 154 (the rest are counters and `sys` units that really change). 78 % of the remaining fires still
change nothing; the biggest families are `latencyRecord_*_timeStamp` (512 arms, woken by every change of `source` while the
enable holds: a demultiplexer, section 6), the `age_*_*` matrices of the reservation stations, `icache_fire_*`,
`ahead_fh_oldest_bits_*`, `folded_gh_*`.

## 3. The wake

Exactness argument. A unit U is skipped only if nothing it reads changed since its last run. With guards: a change of a guarded
read D marks U **only if a conjunction of D's facts holds at the time of the change** (the writer tests the atom variables in the
store path). Every atom variable is itself a read of U, so a change of it marks U (unconditionally, or, when it is itself guarded,
under its own facts, which are about reads earlier on the path). Claim: if U is not marked, running it would change nothing.
Follow the path U took at its last run and would take now: the first read (no facts) has the same value in both runs, else U was
marked; at a read of X under facts F, the atom variables of F were read earlier on the path and have the same values in both
runs (induction), so F holds in both. If X changed between the runs, at the moment t of the change either F held (U was marked)
or an atom variable of F differed from its run value at t, hence changed between the runs, and that change marked U (or, being
guarded itself, by induction on the path order, some earlier unconditional read did). So an unmarked U reads the same values and
produces the same outputs. A guard that turns true at the very edge the data changes wakes U through the guard's own change. The
order of the writes inside one commit pass does not matter (the test may see the old or the new guard; both give a wake when it
matters). Four-state guards, forced guards and guards the unit writes have no atom.

Where it is implemented (`stat.rs`):

* `skip_gd`: per skippable unit the validated guarded variables with their conjunctions; `fn_gd` is filled from the emitter at both
  emission sites. A variable is kept only when at least `CARC_GD_MIN` (default 16) units read it guarded (section 4.3).
* A unit that keeps a guarded variable gets its own dispatch bit (`CARC_GDCL`, default 1: a bit wakes for the facts of any member,
  so a larger cluster wakes more often; 1 and 4 are within 0.1 % on mini-chisel6); other units cluster as before.
* `clk_gd[v]`: the bits of `cm` that read `v` only under facts, with the union of their conjunctions. The bit stays in
  `clk_readers[v]`, so every site that does not test the facts (event-driven stores through `dirty_scan`, blocking stores of clocked
  units, arrays, sliced wide outputs) wakes it as before: always safe.
* The non-blocking commit of a scalar `v` (`bf_marks_g`) and the end of a comb cluster (one test per output group, `group_gd`) remove
  the guarded bits from the constant mask and OR in `(any conjunction) as u64).wrapping_neg() & mask` for each distinct set of facts,
  inside `if changed {..}`.
* `CARC_GUARD_WAKE=1` turns the pass on (generation time; `CARC_NO_GUARD_WAKE=1` wins). `CARC_GD_NO_COMB=1` leaves the comb clusters
  untested. `CARC_CLJ=<percent>` is the clustering rule of section 4.4.

Tests: `tests/static_path.rs::guarded_data_reads_wake_only_while_the_guard_holds` on `tests/sv/guardwake.sv` (native == interpreter
with the pass, with the switch, by default, and with `CARC_CLJ=50`, `CARC_GD_NO_COMB=1`, `CARC_GDCL=4`; the commit of the counter
contains the tests only with the pass, none by default). The reducer holds positive, negative, equality, nested and conjunction
guards, two readers with different guards, readers of a combinational data wire, a read that is also its own guard, a read outside
the branch, a reset, a forced guard, a guard that starts unknown and one that takes Z. Red-first: with the guard inverted
(`!= 0` -> `== 0`) the test fails on the output (checked); before the pass existed there was no test to count.

## 4. What the measurements said while building it

### 4.1 Reducer (`CARC_GD_MIN=1`: the reducer has few readers per variable), 65 000 cycles

| | switch off | pass on |
|---|---:|---:|
| clocked-unit fires | 1 430 021 | 1 101 314 (-23 %) |
| instructions | 170.10 M | 175.90 M (+3.4 %) |
| cycles | 78.2 M | 86.6 M (+11 %) |

The units of the reducer are 3-10 instructions long, a fire costs about 15; a test costs 6 per reader. A guard test pays only if
a wake of a unit that does nothing costs more than about six times the probability that the guard holds.

### 4.2 What a removed fire is worth (mini-chisel3, 60 iterations, perf record, cycles:u)

First version (every guarded pair, tests at the commits and at the comb clusters, `GDCL=1`):

| | switch off | guard on |
|---|---:|---:|
| unit arm fires | 266.1 M | 173.2 M |
| instructions | 35.71 G | 34.91 G (-2.2 %) |
| cycles | 54.6-55.4 G | 58.1-59.1 G (+6 %) |
| branch misses | 1.003 G | 1.008 G |
| samples: `dw`/`dc` comb clusters | 7 400 | 9 311 (+26 %) |
| samples: `crun` | 6 677 | 7 815 (+17 %) |
| samples: units + `cra` | 7 619 | 6 885 (-10 %) |

93 M fires fewer saved 0.8 G instructions net (about 9 per fire after paying the tests); the cycles went up because the tests were
spread over thousands of comb clusters (13 188 of them; the increase is diffuse, the worst cluster is +21 samples). A second
version with the tests only at the non-blocking commits and no threshold was neutral in cycles (instructions +1.3 %, branch misses
-10 %). Both show that the fires a guard removes are warm (the same 512-1 024 entries every cycle) and short.

### 4.3 The fan-out threshold

A guard test is a few instructions per reader at every change of the variable. It pays for variables with many readers whose
guards are mostly false (tables with one-hot enables: `timer`, `ssit.*`, `waittable.*`), not for a wire with two readers. The
threshold (units reading the variable guarded >= `CARC_GD_MIN`, default 16) keeps the first kind, drops the diffuse cost, and keeps
the other units clustered by four. Counting bits after the clustering instead of units before it let a unit that lost its guarded
variables keep a bit of its own (OpenTitan +1.0 % instructions, +5 % cycles); counting units before the clustering fixed it.

### 4.4 Where the mini-chisel6 gain actually came from

Every guarded-pair variant measured on mini-chisel6 (100 iterations) saved 5 % of the instructions (all pairs with comb tests 35.377 G,
all pairs without comb tests 35.318 G, threshold 16 with comb tests 35.407 G, non-blocking only 35.526 G, off 37.341 G), and the
final configuration (threshold 16, units with guarded reads alone in their bit) saved nothing (37.583 G). What varied was how many
units lost their cluster. Isolating it (guard off, instructions, branch misses):

| mini-chisel6, 100 it | instr | branch misses |
|---|---:|---:|
| clusters of 4 units (the default) | 37.341 G | 648 M |
| clusters of 2 (`CARC_CLCLK=2`) | 36.000 G | 629 M |
| clusters of 1 (`CARC_CLCLK=1`) | 35.057 G | 576 M |
| clusters of 1, guard on | 35.050 G | 582 M |
| clusters of 4 whose members share >= 50 % of their reads (`CARC_CLJ=50`) | 34.923 G | 573 M |
| ... >= 75 % / 100 % | 34.960 G / 34.939 G | 581 M / 614 M |
| ... >= 50 % and guard on | 34.955 G | 566 M |

Consecutive units in a Chisel design are registers of one module with different enables; a cluster runs all four when any wakes.
`stat.rs` joins a unit to the open cluster only if the Jaccard overlap of the variables it reads with those of the cluster's first
member is >= `CARC_CLJ` percent (default 0 = any, the old rule). Units that read the same things (the same enable) still share a bit.

## 5. Final numbers

All cells: stdout md5 identical across the cells of a table (and to Verilator for the XiangShan, EL2, Vortex and OpenTitan cells;
Caliptra's output differs from Verilator on the off side as well, a pre-existing difference).

### Default (guard off, `CARC_CLJ` off) = v8-xs4

| mini-chisel6 (dhry 100 it) | v8-xs4 kept model | this branch, default | |
|---|---:|---:|---|
| instructions (min of 2) | 37 340 533 762 | 37 340 533 068 | identical to 6 digits (the generated code is the old code) |
| cycles (min of 2) | 43.422 G | 41.590 G | box noise, same instructions |

(EL2, Vortex and Caliptra are identical by construction: nothing in them reaches the 16-reader threshold, so the opt-in rows below
show their instruction counts unchanged.)

### Opt-in: `CARC_GUARD_WAKE=1` (threshold 16, `GDCL=1`, comb clusters tested)

| design (test) | off instr | on instr | change | off cycles (min) | on cycles (min) | change |
|---|---:|---:|---:|---:|---:|---:|
| XiangShan mini-chisel6 (dhry 100 it) | 37.341 G | 37.583 G | +0.6 % | 42.479 G | 43.555 G | **+2.5 %** |
| XiangShan mini-chisel3 (dhry 150 it) | 59.656 G | 59.410 G | -0.4 % | 89.575 G | 91.683 G | **+2.4 %** |
| XiangShan default-chisel6 (dhry 100 it, 3 rounds) | 71.833 G | 70.292 G | **-2.1 %** | 163.431 G | 156.630 G | **-4.2 %** |
| OpenTitan default (hello, 5 rounds) | 17.720 G | 17.500 G | -1.2 % | 7.564 G | 7.394 G | **-2.2 %** |
| VeeR-EL2 asic (dhry 7000 it) | 395.259 G | 395.259 G | 0 (identical code) | 130.113 G | 132.468 G | noise |
| Vortex mini (sgemm) | 411.721 G | 411.721 G | 0 (identical code) | 164.005 G | 165.665 G | noise |
| Caliptra default (hello) | 25.997 G | 25.969 G | -0.1 % | 13.967 G | 13.926 G | -0.3 % |

Against Verilator (same CPU, interleaved, min of 3 rounds):

| design | Verilator instr / cycles | off cycles / Verilator | opt-in cycles / Verilator |
|---|---:|---:|---:|
| mini-chisel6 | 54.234 G / 86.275 G | 0.492x | 0.505x |
| mini-chisel3 | 56.661 G / 97.129 G | 0.922x | 0.944x |
| default-chisel6 | 120.148 G / 320.298 G | 0.510x | 0.489x |

(v8-xs4 reported mini-chisel3 at 0.97x; that number was taken on a loaded box, the same kept model measures 0.922x in the quiet
window of this lane.)

### Opt-in: `CARC_CLJ=50` (guard off) and with the guard

| design | instr | change | cycles (min) | change | cycles / Verilator |
|---|---:|---:|---:|---:|---:|
| mini-chisel6 off | 37.341 G | | 42.479 G | | 0.492x |
| mini-chisel6 `CARC_CLJ=50` | 34.923 G | **-6.5 %** | 40.126 G | **-5.5 %** | **0.465x** |
| mini-chisel6 `CARC_CLJ=50` + guard | 34.955 G | -6.4 % | 39.619 G | -6.7 % | 0.459x |
| mini-chisel3 off | 59.656 G | | 89.575 G | | 0.922x |
| mini-chisel3 `CARC_CLJ=50` | 58.846 G | -1.4 % | 88.581 G | -1.1 % | 0.912x |
| mini-chisel3 `CARC_CLJ=50` + guard | 58.754 G | -1.5 % | 89.688 G | +0.1 % | 0.923x |
| OpenTitan `CARC_CLJ=50` | 17.715 G | 0 | 8.030 G | **+6.2 %** | |
| VeeR-EL2 asic `CARC_CLJ=50` (1500 it) | 87.248 G | +0.15 % | 29.07 G | -1 % | |

### Checks

* Reducer: native == interpreter by default, with the pass, with `CARC_NO_GUARD_WAKE=1`, `CARC_CLJ=50`, `CARC_GD_NO_COMB=1`, `CARC_GDCL=4`.
* Scheduling filter (401 tests, `-j 4`), native: 284 pass, 0 pass->fail against v8-xs4 (`rg-n.tsv`), by default and with
  `CARC_GUARD_WAKE=1 CARC_GD_MIN=1 CARC_CLJ=50` (every variable with a guarded reader tested, the run that exercises the mechanism);
  interpreter 268 pass, 0 pass->fail.
* `cargo test --release -p carc-codegen-native --no-fail-fast`: 69 binaries, 474 passed (v8-xs4: 473, plus the new test), 0 failed. Clippy
  over the workspace (excluding carc-passes, carc-ast, carc-emit, carc-sched) clean, `cargo fmt --all` applied.

## 6. Not done, and what would pay

* **Demultiplexer wake.** The largest family of fires that remain (`latencyRecord_*_timeStamp`, 512 arms, about 18 % of the
  remaining no-change fires of mini-chisel3) is woken by every change of `source` while the enable holds, although only the entries
  `old == N` and `new == N` can react: the facts `source == N` are equality atoms on one variable with distinct constants, so the
  writer of `source` could wake `table[old]` and `table[new]` (two lookups instead of 512 wakes). It needs the old and the new value
  at the store site and a static table per (variable, group of equality atoms). Not attempted: at the net saving per removed fire of
  section 4.2 the whole family is worth well under 1 % of the instructions.
* A **measured** cluster policy: `CARC_CLJ=50` helps both mini-chisel designs and hurts OpenTitan by 6 % at equal instructions
  (the smaller clusters change the code layout, not the work). Choosing per design from the wake rates of a `CARC_PROF_UNITS` run,
  or sizing the cluster by the observed co-wake, would make it a default; this lane did not have a static rule that separates them.
* Facts from `case` labels (`Switch`) and bit selects (`en[3]`); guarded reads under a `Mux` (both operands are evaluated).
* Writers that are blocking stores of clocked units, arrays and sliced wide outputs do not test the facts.
* The comb-cluster fixed cost (31-35 % of the cycles, 51 % of the runs change nothing) is untouched by this lane and is where the
  instructions of mini-chisel3 are.

## 7. Files

`crates/carc-codegen-native/src/guard.rs` (new), `fast.rs` (`rd_facts`, `function_io_g`, `note_rd`, facts computed per unit),
`stat.rs` (`read_guards`, `skip_gd`, `clk_gd`, `gd_marks`, `split_gd`, `bf_marks_g`, `group_gd`, the cluster rule, `UGUARD`/`UGVAR`/`UGRD`
census, `UBIT` names the unit), `tests/static_path.rs`, `tests/sv/guardwake.sv`. Switches (generation time): `CARC_GUARD_WAKE`,
`CARC_NO_GUARD_WAKE`, `CARC_GD_MIN`, `CARC_GDCL`, `CARC_GD_NO_COMB`, `CARC_CLJ`; census `CARC_PROF_UNITS=1`, `CARC_PROF_GUARD=1`.
