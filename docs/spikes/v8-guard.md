# v8-guard: guard-by-enable wake for clocked units

Lane v8-guard, 2026-11-08, branch `lane/v8-guard` from `lane/v8-xs4` (473717c). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`; A/B runs pinned to CPU 21 (20 for the small designs), `perf stat -e cycles:u,instructions:u`, order
alternating per round, min of 3 (2 for default-chisel6), md5 of the non-`- ` stdout identical in every cell. The box was
shared with other lanes: **instructions are the decision column**, cycles move by 5-20 % with the load (builds of this lane
included, so the final cycle numbers were taken in a window with none of my builds running).

## 0. Result in one paragraph

The mechanism works and is exact (reducer, regress, `cargo test`), and it removes a third of the clocked-unit fires of
mini-chisel3 (266.1 M -> 173.2 M at 60 iterations, nothing it removes ever changed an output), but **the fires it removes are
cheap and the tests that remove them are not free**: the net effect is small. mini-chisel6 -5.2 % instructions / about -3 %
cycles, mini-chisel3 -0.6 % instructions / cycles unchanged, the other designs neutral. The v8-xs4 estimate "about 100
instructions per fire" does not hold for the fires that are guard-dead: they are warm, repeated every cycle, and the 93 M
fires removed from mini-chisel3 at 60 iterations saved 0.8 G of 35.7 G instructions net of the tests (about 9 per fire,
section 4.2), and the cycles did not follow at all. Numbers in section 5; what would still pay in section 6.

## 1. The problem (from v8-xs4 section 4)

On XiangShan mini-chisel3, 85.7 % of the clocked-unit fires change nothing. 642 arms fire on >= 90 % of the clock
edges (55.9 % of all fires) because they read a free-running counter (`busPMU_1.timer`, `ssit.state`,
`ssit.resetStepCounter`, `waittable.*`) beside an enable that is off about 86 % of the time. The Chisel shape is

```
always @(posedge clock or posedge reset)
  if (reset) latencyRecord_511_timeStamp <= 64'h0;
  else if (_T_371) begin
    if (9'h1ff == auto_in_a_bits_source) latencyRecord_511_timeStamp <= timer;
  end
```

`timer` is read only under `!reset && _T_371 && source == 511`, but it changes every cycle, so the unit is woken every
cycle.

## 2. Analysis: control reads and guarded data reads

Every clocked unit is a CFG of blocks (`carc_ir::Body`). For every block of a unit `guard.rs` computes the **facts** that
hold on every path from the entry to it: atoms "variable x is non-zero / zero / == c / != c" established by the branches on
the way (a forward dataflow over the DAG: `facts(B) = intersection over predecessors P of facts(P) + edge(P->B)`; the
edge of a `Branch` adds the atoms its condition implies: a variable, `!c`, `a && b` (true edge), `a || b` (false edge),
`var == const`, `var != const`, through zero-extension and casts; a loop in the unit refuses the whole body). The emitter
(`fast.rs`) records the facts of the block of each variable read it emits (`rd_facts`, aligned with `rd`), after the same copy
forwarding the read itself uses.

* A **control read** is a read with no facts (it happens on every run), or a variable that is a fact atom.
* A **guarded data read** of variable D by a unit: every read of D in the unit is in a block with facts. D is then needed only
  while one of the conjunctions of those facts holds (at most two atoms per conjunction, the most selective: `== c`, then a
  1-bit test; at most four conjunctions per unit).

Atoms are restricted to two-state native variables of at most 64 bits (a four-state guard, or a two-plane native variable, has
no atom: the read stays unguarded and the unit runs), not arrays, not forced (`is_forced_native`), read by the unit, and not
written by it. Atoms on variables named `*reset*`/`*rst*` are dropped from a conjunction (a weaker necessary condition is still
sound; a reset is almost never asserted, so testing it at the writer is wasted work). A read whose conjunction becomes empty
is unguarded.

### Census (mini-chisel3, `CARC_PROF_UNITS=1`, generation only, before the fan-out threshold of section 3)

| | |
|---|---:|
| clocked units | 34 406 |
| skippable units | 34 086 (324 `sys`, 5 `impure`: unchanged) |
| (unit, variable) read pairs of skippable units | 195 945 |
| ... of which guarded data reads | **60 939 (31 %)** |
| variables with at least one guarded reader | 37 531 |

The hot variables of v8-xs4 section 4 are all fully guarded: `busPMU_1.timer` 512 of its 513 reader bits,
`ssit.state` 1 024 of 1 027, `ssit.resetStepCounter` 1 024 of 1 026, `waittable._data_T_1` 1 024 of 1 024,
`ssit._T_12` 1 024 of 1 025. OpenTitan has 7 572 guarded pairs but only five variables with >= 16 guarded readers; EL2,
Caliptra, Vortex none.

Runtime census (`CARC_PROF_UNITS=1` build, all guarded pairs on, comb and non-blocking writers testing, 60 iterations):
unit arm fires 266.1 M -> 173.2 M (-35 %), runs that changed an output 38.2 M -> 38.1 M (unchanged: nothing needed was
skipped), arms that fire on >= 90 % of the edges 642 -> 154 (the rest are counters and `sys` units that really change). 78 %
of the remaining fires still change nothing: the biggest families are `latencyRecord_*_timeStamp` (512 arms, woken by every
change of `source` while the enable holds: a demultiplexer, section 6), the `age_*_*` matrices of the reservation stations,
`icache_fire_*`, `ahead_fh_oldest_bits_*`, `folded_gh_*`.

## 3. The wake

Exactness argument. A unit U is skipped only if nothing it reads changed since its last run. With guards: a change of a
guarded read D marks U **only if a conjunction of D's facts holds at the time of the change** (the writer tests the atom
variables in the store path). Every atom variable is itself a read of U, so a change of it marks U (unconditionally, or, when
it is itself guarded, under its own facts, which are about reads earlier on the path). Claim: if U is not marked, running it
would change nothing. Follow the path U took at its last run and would take now: the first read (no facts) has the same value
in both runs, else U was marked; at a read of X under facts F, the atom variables of F were read earlier on the path and have the
same values in both runs (induction), so F holds in both. If X changed between the runs, at the moment t of the change either F
held (U was marked) or an atom variable of F differed from its run value at t, hence changed between the runs, and that change
marked U (or, being guarded itself, by induction on the path order, some earlier unconditional read did). So an unmarked U reads
the same values and produces the same outputs. A guard that turns true at the very edge the data changes wakes U through the
guard's own change. The order of the writes inside one commit pass does not matter (the test may see the old or the new guard;
both give a wake when it matters). Four-state guards, forced guards, and guards the unit writes have no atom.

Where it is implemented (`stat.rs`):

* `skip_gd`: per skippable unit the validated guarded variables with their conjunctions; `fn_gd` is filled from the emitter at
  both emission sites. A variable is kept only when at least `CARC_GD_MIN` (default 16) units read it guarded (section 4.3).
* A unit that keeps a guarded variable gets its own dispatch bit (`CARC_GDCL`, default 1: a bit wakes for the facts of any
  member, so a larger cluster wakes more often); other units cluster as before.
* `clk_gd[v]`: the bits of `cm` that read `v` only under facts, with the union of their conjunctions. The bit stays in
  `clk_readers[v]`, so every site that does not test the facts (event-driven stores through `dirty_scan`, blocking stores of
  clocked units, arrays, sliced wide outputs) wakes it as before: always safe.
* The non-blocking commit of a scalar `v` (`bf_marks_g`) and the end of a comb cluster (one test per output group, `group_gd`)
  remove the guarded bits from the constant mask and OR in `(any conjunction) as u64).wrapping_neg() & mask` for each
  distinct set of facts, inside `if changed {..}`.
* `CARC_NO_GUARD_WAKE=1` (generation time) turns the analysis off: no facts, no guarded bit, the previous code.
  `CARC_GD_NO_COMB=1` leaves the comb clusters untested.

Tests: `tests/static_path.rs::guarded_data_reads_wake_only_while_the_guard_holds` on `tests/sv/guardwake.sv` (native ==
interpreter with the pass and with the switch, and the commit of the counter must contain the tests only with the pass; the
reducer holds positive, negative, equality, nested and conjunction guards, two readers with different guards, readers of a
combinational data wire, a read that is also its own guard, a read outside the branch, a reset, a forced guard and a guard that
starts unknown). Red-first: with the guard inverted (`!= 0` -> `== 0`) the test fails on the output (checked), with the switch
the guard count is zero.

## 4. What the measurements said while building it

### 4.1 Reducer

`guardwake.sv` run for 65 000 cycles (`CARC_GD_MIN=1`: the reducer has few readers per variable):

| | switch off | pass on |
|---|---:|---:|
| clocked-unit fires | 1 430 021 | 1 101 314 (-23 %) |
| instructions | 170.10 M | 175.90 M (+3.4 %) |
| cycles | 78.2 M | 86.6 M (+11 %) |

The units of the reducer are 3-10 instructions long, a fire costs 15; the test costs 6 per reader. With the default threshold
the reducer is not touched (the variables have < 16 readers) and is identical to the switch off. This is the reason for the
threshold: **a guard test pays only if a wake of a unit that does nothing costs more than about six times the
probability that the guard holds**.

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

93 M fires fewer saved 0.8 G instructions net (about 9 per fire after paying the tests); the cycles went up
because the tests were spread over thousands of comb clusters (13 188 clusters, the increase is diffuse: the top cluster is
+21 samples). The second version, tests only at non-blocking commits and no threshold, was neutral in cycles (instructions
+1.3 %, branch misses -10 %). Both show that the fires a guard removes are warm (the same 512-1 024 entries every cycle) and
short.

### 4.3 The fan-out threshold

A guard test is a few instructions per reader at every change of the variable. It pays for variables with many readers whose
guards are mostly false (tables with one-hot enables: `timer`, `ssit.*`, `waittable.*`), not for a wire with two readers. The
threshold (units reading the variable guarded >= `CARC_GD_MIN`, default 16) keeps the first kind, drops the diffuse
cost, and keeps the other units clustered by four. The first version of the threshold counted bits after clustering and let a
unit that lost its guarded variables keep a bit of its own (OpenTitan +1.0 % instructions); counting units before the clustering
fixed it (OpenTitan -1.2 %).

Variants measured on mini-chisel6 (100 iterations, instructions): all pairs with comb tests 35.377 G, all pairs without comb tests
35.318 G, threshold 16 with comb tests 35.407 G, first version (non-blocking only) 35.526 G, off 37.341 G.

## 5. Final numbers

@@TABLES@@

## 6. Not done, and what would pay

* **Demultiplexer wake.** The largest family of fires that remain (`latencyRecord_*_timeStamp`, 512 arms, about 18 % of the
  remaining no-change fires of mini-chisel3) is woken by every change of `source` while the enable holds, although only the
  entries `old == N` and `new == N` can react: the facts `source == N` are equality atoms on one variable with distinct
  constants, so the writer of `source` could wake `table[old]` and `table[new]` (two lookups instead of 512 wakes). It needs
  the old and the new value at the store site and a static table per (variable, group of equality atoms). Not attempted: at the
  net saving per removed fire of section 4.2 the whole family is worth well under 1 % of the instructions.
* Facts from `case` labels (`Switch`) and bit selects (`en[3]`); guarded reads under a `Mux` (both operands are evaluated).
* Writers that are blocking stores of clocked units, arrays and sliced wide outputs do not test the facts.
* The comb-cluster fixed cost (31-35 % of the cycles, 51 % of the runs change nothing) is untouched by this lane and is where
  the instructions of mini-chisel3 are.

## 7. Files

`crates/carc-codegen-native/src/guard.rs` (new), `fast.rs` (`rd_facts`, `function_io_g`), `stat.rs` (`read_guards`,
`skip_gd`, `clk_gd`, `gd_marks`, `split_gd`, `bf_marks_g`, `group_gd`, `UGUARD`/`UGVAR`/`UGRD` census, `UBIT` names the unit),
`tests/static_path.rs`, `tests/sv/guardwake.sv`. Switches (generation time): `CARC_NO_GUARD_WAKE`, `CARC_GD_MIN`, `CARC_GDCL`,
`CARC_GD_NO_COMB`; census `CARC_PROF_UNITS=1`, `CARC_PROF_GUARD=1`.
