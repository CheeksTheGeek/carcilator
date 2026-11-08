# v8-guard: guard-by-enable wake for clocked units

Lane v8-guard, 2026-11-08, branch `lane/v8-guard` from `lane/v8-xs4` (473717c). Harness `tools/bench/rtlmeter_carc.py`
`NATIVE_ONLY=1`, test `dhry`.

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
cycle; 100 instructions of dispatch, old-value copy, call and compare for a 30-instruction body.

## 2. Analysis: control reads and guarded data reads

Every clocked unit is a CFG of blocks (`carc_ir::Body`). For every block of a unit `guard.rs` computes the **facts** that
hold on every path from the entry to it: atoms "variable x is non-zero / zero / == c / != c" established by the branches on
the way (a forward dataflow over the DAG: `facts(B) = intersection over predecessors P of facts(P) + edge(P->B)`, where the
edge of a `Branch` adds the atoms its condition implies: a variable, `!c`, `a && b` (true edge), `a || b` (false edge),
`var == const`, `var != const`, through zero-extension and casts; a loop in the unit refuses the whole body). The emitter
(`fast.rs`) records the facts of the block of each variable read it emits (`rd_facts`, aligned with `rd`), after the same copy
forwarding the read itself uses.

* A **control read** is a read with no facts (it happens on every run), or a variable that is a fact atom.
* A **guarded data read** of variable D by a unit: every read of D in the unit is in a block with facts. D is then needed only
  while one of the conjunctions of those facts holds (at most two atoms per conjunction, the most selective: `== c`, then a
  1-bit test; at most four conjunctions per unit).

Atoms are restricted to two-state native variables of at most 64 bits (an X/Z guard has no atom, so the read stays
unguarded and the unit runs), not arrays, not forced (`is_forced_native`), read by the unit, and not written by it. Atoms on
variables named `*reset*`/`*rst*` are dropped from a conjunction (a weaker necessary condition is still sound; a reset is
almost never asserted, so testing it at the writer is wasted work). A unit whose conjunction becomes empty is unguarded.

### Census (mini-chisel3, `CARC_PROF_UNITS=1`, generation only)

| | |
|---|---:|
| clocked units | 34 406 |
| skippable units | 34 086 (324 `sys`, 5 `impure`: unchanged) |
| (unit, variable) read pairs of skippable units | 195 945 |
| ... of which guarded data reads | **60 939 (31 %)** |
| variables with at least one guarded reader | 37 531 |
| (dispatch bit, variable) pairs with guarded bits only | 60 939 of 134 965 (45 %) |

The hot variables of v8-xs4 section 4 are all fully guarded: `busPMU_1.timer` 512 of its 513 reader bits,
`ssit.state` 1 024 of 1 027, `ssit.resetStepCounter` 1 024 of 1 026, `waittable._data_T_1` 1 024 of 1 024,
`ssit._T_12` 1 024 of 1 025. (Bits are one per unit: units with guarded reads do not share a dispatch bit with others,
section 3.)

## 3. The wake

Exactness argument (the invariant the pass relies on). A unit U is skipped only if nothing it reads changed since its last
run. With guards: a change of a guarded read D marks U **only if a conjunction of D's facts holds at the time of the change**
(the writer tests the atom variables in the store path). Every atom variable is itself a read of U, so a change of it marks U
(unconditionally, or, when it is itself guarded, under its own facts, which are about reads earlier on the path). Claim: if U
is not marked, running it would change nothing. Follow the path U took at its last run and would take now: the first read
(no facts) has the same value in both runs, else U was marked; at a read of X under facts F, the atom variables of F were read
earlier on the path and have the same values in both runs (induction), so F holds in both. If X changed between the runs,
at the moment t of the change either F held (U was marked) or an atom variable of F differed from its run value at t, hence
changed between the runs, and that change marked U (or, being guarded itself, by induction on the path order, some earlier
unconditional read did). So an unmarked U reads the same values and produces the same outputs. A guard that turns true at the
very edge the data changes wakes U through the guard's own change. The order of the writes inside one commit pass does not
matter (guard and data are tested in the same pass: the test may see the old or the new guard, both give a wake when it
matters).

Where it is implemented (`stat.rs`):

* `skip_gd`: per skippable unit the validated guarded variables with their conjunctions; `fn_gd` is filled from the emitter at
  both emission sites.
* A unit with guarded reads gets its own dispatch bit (`CARC_GDCL`, default 1: a bit wakes for the facts of any member, so a
  larger cluster wakes more often; measured below).
* `clk_gd[v]`: the bits of `cm` that read `v` only under facts, with the union of their conjunctions. The bit stays in
  `clk_readers[v]`, so every site that does not test the facts (event-driven stores through `dirty_scan`, comb clusters, blocking
  stores, arrays) wakes it as before: always safe.
* The non-blocking commit of a scalar `v` (the free-running counter is one) uses `bf_marks_g`: the guarded bits are removed from
  the constant mask and ORed in as `ch & (((conj) as u64) << bit | ...)`, the atoms read as `s.v<x> != 0` / `== c`.
* `CARC_NO_GUARD_WAKE=1` (generation time) turns the analysis off: no facts, no guarded bit, the previous code.

Not done: facts from `case`/`Switch` labels, bit-selects (`en[3]`), and the blocking/comb write sites do not test guards (a
guarded variable written by a comb cluster still wakes every reader).

## 4. Measurements

(see below)
