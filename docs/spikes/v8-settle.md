# v8-settle: latches and comb loops into the static schedule

Lane v8-settle on lane/v8-settle (integ/v28, f2ee584). Scratch `/mnt/bulk/carc-tmp/v8-settle`. Brief:
`/mnt/bulk/carc-scratch-ia/lanes-v8/v8-settle.md`. Companion lane v8-arrloop owns the code generator's dirty-driven
loop step (`stat.rs`); the interface between the two is section 4.

## 1. The question: what does the LatchGlitch rule protect?

`build.rs` ("latch glitches" and "loops") makes a latch, or a combinational loop that can keep state, event-driven when
combinational logic feeds it, "because intermediate values can be latched". The words cover two different things.

### 1.1 Two kinds of intermediate value

**Kind 1, order-dependent transients inside one region.** `assign p = f(x); assign q = g(x, p); always_latch if (q) l = d;`
When `x` changes, an event order can wake the `q` assignment on the new `x` before `p` was recomputed, so `q` shows a
value that the settled `x` never gives, and the latch stores `d` in that window. IEEE 1800-2023:

* 4.4.2.2: "The Active region holds the current active region set events being evaluated and can be processed in any
  order."
* 4.5, `execute_region`: `E = any event from region`; an update event "update[s] the modified object" and "schedule[s]
  evaluation event for any process sensitive to the object". Update events and evaluation events are separate events in
  one region, so an order that runs every pending update before any evaluation is allowed, and in it the transient value
  is never produced.
* 4.7: "active events can be taken off the Active or Reactive event region and processed in any order"; 4.8 gives the
  race `assign p = q; ... #1 q = 0; $display(p);` and says either result is correct.
* 9.2.2.2: an `always_comb` is "automatically triggered once at time zero, after all initial and always procedures have
  been started so that the outputs of the procedure are consistent with the inputs"; 9.2.2.2.1 b): "any expression that is
  also written within the block" is not in the implicit sensitivity (own writes do not retrigger); 9.2.2.3: `always_latch`
  is the same. 10.3: a continuous assignment happens "whenever the value of the right-hand side changes".

So the execution in which every combinational process runs after its inputs settled (topological order, loops iterated) is
a legal execution of the design, and a state element cannot latch a value that this legal execution does not produce.
A different legal execution (the interpreter's wake order) may latch the transient. Both are correct; a design whose
outcome depends on which one runs is racy (4.8). Which of the two the event-driven interpreter shows is not a property of
the design. Evidence in this repository: `carc-schedule/tests/random.rs` seed 403 (section 2.2).

**Kind 2, values mandated between regions.** Comb logic that reads a clock, or a variable that a clocked process writes
*blocking*, is triggered in the Active region before the NBA region (4.5: the Active/Inactive/NBA iteration; the NBA
region runs only when Active and Inactive are empty). A latch transparent at that moment sees the pre-NBA value of
everything the flops have not yet committed. That is not a glitch: a schedule that evaluates comb logic only after the NBA
commit would be wrong for it. Verilator knows the distinction: V3Sched.cpp:23-27 "All clocks (signals referenced in an
AstSenTree) generated via a blocking assignment (including combinationally generated signals) are computed within the act
region" (before `nba`), everything else after the flops.

### 1.2 What the static code does at those two points

The generated `static_eval` (stat.rs, "pre" ... "entry" ... loop) runs, in this order: the dirty-driven evaluation of
everything downstream of the changed inputs (`run_dirty` in `entry`, the `ico` point: inputs and clocks have their new
values, flops are not committed), then repeated rounds of {sample triggers, run the fired clocked groups, commit the NBA
targets, `eval_post` = `run_dirty` of everything downstream of the commit}. So a comb unit whose cone contains an input or a
clock *is* evaluated at the pre-NBA point, on pre-NBA flop outputs, and again after the commit when a flop output it reads
changed. Kind 2 for the primary clock and inputs is therefore reproduced by the existing structure; the schedule needs no
extra pre-NBA step for it. What is left of kind 2 is what the schedule already refuses for other reasons:

* a clocked body that writes a variable blocking which another unit reads: `BlockingRace`, both dynamic (test
  `blocking_write_seen_by_another_unit_is_dynamic`);
* comb logic that generates a clock for flops, and flops on such a clock that read comb values: `GeneratedClockReadsComb`
  (the gated-clock case: `gclk = clk & en_latched`, flops on `gclk` sampling values other flops update by NBA);
* an event-driven (dynamic) writer: the static side sees its value when the active region has drained
  (`SchedOptions::boundary`), a legal point.

### 1.3 Which kind each existing guard covers (experiment)

`CARC_NO_LATCH_RULE=1` (new, experiment switch kept for A/B) turns off both parts of the rule (latch section and glitchy
loop section). With it set, on the base commit:

| test | result | kind |
|---|---|---|
| `carc-schedule` shape `latch_with_glitch_free_condition_is_static_latch_on_comb_condition_is_not` (l3: `ee = en+1; if (ee) q = d`) | red (expects Dynamic) | 1: the transient window of `ee` |
| `part_select_writes_that_cover_the_variable_are_not_latches` (last case, partial store under a comb condition) | red | 1 |
| `stateful_member_on_a_feedback_path_stays_dynamic` | red | 1 (comb-fed loop `t = u; u[3:0] = t[3:0]` kept while `sel` clear) |
| `unit_level_loop_with_a_real_bit_cycle_stays_dynamic` | red | 1 |
| `cross_coupled_nor_latch_stays_dynamic` | red | 1 (a state-holding loop fed by comb logic) |
| `stateful_member_off_every_feedback_path_does_not_make_its_loop_dynamic` | red | artifact: it asserts `proven: true`, which the switch skips; no semantics |
| `random_differential` (`tests/random.rs`) | red at seed 403 only (of 700) | 1, a time-0 race (section 2.2) |
| `carc-schedule` equiv, flatten, hier, hrandom, fwd, global, dead, shared | green | none depends on the rule |

Native-only regress (`CARCILATOR_CODEGEN=native-only`, `-j 2`) over the scheduling filter plus
`t_(x_|four|wide|func|wait|hier|vpi|assoc|unopt|fork...)` (726 tests, `t_fork_finish` excluded) with
`CARC_NO_LATCH_RULE=1`: 462 pass, the baseline `regress-status-native.tsv` has 462 passes on the same tests, **no pass -> fail,
no fail -> pass**. No Verilator regress test depends on the rule, in either kind. (The `carc-codegen-native` suites were run
with the switch only through this regress; their tests do not encode it: the two that name latches, `sr_nor_loop` and
`handshake_*`, are fed by flops or proven.)

None of the guards is kind 2.

## 2. The condition

### 2.1 Statement

A latch or a loop group `G` that the old rule made event-driven (comb logic outside `G` writes something `G` reads, and the
reads are not a glitch-free clock) is **static by the settle rule** iff

1. every member of `G` is *idempotent*: its stores are functions of what it reads, so evaluating it again on the inputs it
   last saw leaves its outputs as they are (`!reads.subtract(temps).overlaps(writes)`: it does not read what it writes;
   stateless members, and latches `if (en) q = d`, qualify; `acc = acc ^ d` does not); and
2. nothing else keeps it event-driven: no side effect (`SideEffectsInComb`), no `BlockingRace`, no
   `GeneratedClockReadsComb`, no dynamic member (all separate reasons, applied as before), and
3. the code generator evaluates `G` only when something a member reads changed since it last ran (own writes do not
   retrigger it), in a fixed order, repeating while any member has work, bounded by `--converge-limit`.

Condition (a) of the brief (no active-region-before-NBA source) is subsumed: such sources are exactly the units the
other reasons already make dynamic, and everything else that reaches `G` reaches it at a point the static code evaluates
(section 1.2). Condition (b) holds for inputs and clocks by the structure of `static_eval`.

### 2.2 Why it is a legal execution

Take the event-driven execution that (i) at each step picks a pending evaluation event whose process is triggered (a read
changed), and (ii) orders the picks as the schedule does. Every step the static code takes is of that form: a member runs
only if one of its reads changed since it last ran, and a stateless or idempotent member that nothing triggered would leave
its outputs unchanged anyway (the cluster-fusion and settle-loop paths that run a member untriggered are therefore the same
execution, plus no-ops). Quiescence of the passes is quiescence of the event queue. No uniqueness-of-fixpoint proof is
needed: a loop with several fixed points reaches one of them, and the event-driven run reaches one of them too (4.7); the
choice depends on the order, the LRM does not fix it, and Verilator's does not either (V3SchedAcyclic.cpp:15-31: cycles are
broken by "hybrid" logic that is combinational plus an explicit change sensitivity on the cut variable, i.e. exactly a
dirty-driven evaluation; the run-time loop is `VerilatedEvalLoop`, `verilated.cpp:4166`, `DIDNOTCONVERGE` at `:4155`).
An oscillating loop has no quiescent state in any order: the event-driven run never leaves the time step, Verilator stops
at `--converge-limit`, and so does the bounded pass loop (section 4).

The one thing the argument cannot cover is a member that is **not idempotent**. SV example:

```
wire en_c = a ^ b;                    // comb: may show a transient 1 for one update of a and b
always_comb if (en_c) cnt = cnt + 1;  // reads what it writes; not retriggered by its own write (9.2.2.2.1 b)
```

An event order that runs it once per settled change counts once; a code generator that evaluates it untriggered (it is a
member of a fused cluster, or of a snapshot-iterated settle loop) counts again. That is not an execution the LRM allows, so
such a unit stays event-driven (`DynReason::LatchGlitch` is kept for exactly this case; tests
`latch_that_reads_what_it_writes_stays_dynamic_on_comb_input`, `feedback_member_that_reads_what_it_writes_stays_dynamic`).

The experiment's seed 403 is the second thing worth stating: the schedule and the event-ordered interpreter differ at time 0
(`always_latch if (lq == c4) lat = c3 ? w0 : c1;` where the interpreter ran the `c1` block before the `c4` block, so the latch
saw `lq == c4 == 0` and stored `c1 = ~0`; the schedule runs `c4` first, so `lq != c4` and `lat` stays 0). Both are executions
the LRM allows (4.5, 4.7, 9.2.2.2: every always_comb starts at time 0 in no stated order). The random differential therefore
compares the scheduled run with the interpreter only for designs without settled units (`Schedule::settled`), and checks that
the scheduled run finishes for the others (56 of the 57 designs with settled units agree with the interpreter anyway).

## 3. Census (OpenTitan, flat plan)

Flat plan of OpenTitan `hello` (the last of the plans the generator builds; `CARC_SCHED_DEBUG`, lines `SCHED-SETTLED`;
plan of base f2ee584: 132 009 static, 57 285 dynamic units; with the rule, default switches: **132 901 static, 56 393 dynamic**).
Sources are the leaves of the combinational cone that feeds the unit: `input` = nothing writes it, `nba` = written
non-blocking by a clocked body, `blk` = a clocked body also writes it blocking, `dyn` = event-driven code writes it (the AST
clock oscillators, the testbench), `clk` = event source of some clocked body.

| what | count | units | hazard members | non-idempotent members | cone leaves (units with at least one leaf of the kind) |
|---|---|---|---|---|---|
| singleton latches (`en_latch` of `prim_clock_gating`: 30; `u_ast` `*_pok` and others: 4) | 34 | 34 | 34 | 0 | nba 31, dyn 33, clk 30, input 2, **blk 0** |
| feedback groups made static (AES entropy handshake; Keccak pad `u_pad.keccak_ack`) | 2 | 769 (766 + 3) | 0 | 0 | nba 2, dyn 2, input 2, blk 0, clk 0 |
| loops kept event-driven: through an unpacked array (`Sched::through_array`) | 4 | 16 355 (13 992, 1 870, 382, 111) | 0 | 598 | nba 4, dyn 2, blk 0, clk 0 |
| loops kept event-driven: one unit that reads what it writes (`prim_present_{enc,dec}.round_key`) | 2 | 2 | 0 | 2 | nba 2 |

(The first plan the generator builds has 68 singleton latches, every later plan 34; the brief's 102 is v8-ot3's count on the code before its analysis fixes, which I did not rebuild.) Nothing in
the OpenTitan plan has a `blk` leaf: kind 2 does not occur there. No remaining group has a hazard member on a feedback path
(the stateful members of the old rule's 12 loops were the latches and the always_comb with must-write gaps, which the earlier
fixes cleaned); the loops that stay are kept by `through_array` (a code-generator limit, section 4) and by members that read
what they write.

Dynamic units of that plan by their own reason: ReadsDynamic 30 229, LatchGlitch 16 357, FeedsDynamic 7 776, Incomplete 2 019,
a handful of others. `SCHED-ATTR` roots: 46 096 of the units hang off the loop of 13 992 units (`cyc13992:whole`), 2 269 off the
1 870-unit one, 642 off 382, then loops of 589, 375, 765, 388 units. Same table with `CARC_SETTLE_ARRAYS=1` (array loops cut
down to feedback groups and, where every member is idempotent, settled): **47 214 dynamic** (ReadsDynamic 29 410, FeedsDynamic
7 245, LatchGlitch 6 782, Incomplete 3 765 (+1 746: units the generator cannot emit statically that now sit in settled loops)).
What is left of `LatchGlitch` there are 5 feedback groups of 6 780 units with 241 members that read what they write (group of
4 969 units, 81 such members, roots 35 438 of the dynamic units).

**After the merge with v8-arrloop** (integ/v29: dirty-driven array loops, `Sched::through_array` no longer blocks the cut-down;
per-store idempotence, commit `fd598ef`): all groups of the flat plan are settled except one: the 4 969-unit group (root of
35 438 dynamic units) has 3 members that read what they write by the analysis' account: `flash_mp_data_region_sel`'s
`region_end[i] = base + size; ... < region_end[i]` (an array element written and read back in one counted-loop iteration,
twice: software and hardware region select, plus the eflash region select) and `dm_csrs` `a_abstractcs = '0; ...
a_abstractcs.cmderr` (a struct assigned whole first and read later). Both are temporaries in the source; `private_temps`
does not see them (module-level array element / packed struct, `write_deps` is `None` for them). Teaching
`must::temps` these two shapes would make the group idempotent and turn the 4 969 units and their closure static. Not done
(section 7). The 2 one-unit loops `u_prim_present_{enc,dec}.round_key` read their own 256-bit output (`assign round_key = f(round_key)`
style), a real self-dependency, and stay event-driven.



## 4. Interface with the code generator (v8-arrloop)

What `carc-schedule` hands over and what it expects (the lane brief asks for this to be agreed with v8-arrloop; their
worktree had no `docs/spikes/v8-arrloop.md` while I worked, so this is the proposal as implemented and tested):

* `CombStep::Loop { units, proven, settled }`. `proven` is unchanged (stateless, one fixed point). **`settled`** (new):
  not proven, but static by the settle rule; every member is stateless or an idempotent latch (`Sched::idempotent`: does not
  read what it writes), `units` is in `settle_order`. It is never set together with `proven`. A generator that does not know
  the flag may keep running the loop as an iterated settle loop (snapshot compare of the written variables until nothing
  changes): that is still a legal execution, only slower for big loops.
* `stat.rs` (this lane, commit `58b0af0`): `proven || settled` loops of a flat design are expanded into per-unit steps of the
  dirty-driven evaluation (the `proven` expansion that existed), so a member runs only when something it reads changed. The
  repetition is bounded: the dirty pass loops `run_dirty`, `dw<N>` count their passes and stop at `--converge-limit` with
  `DIDNOTCONVERGE: ... (settled loops: <n> units at <instance>.<first written variable>, ...)` (up to 8 loops named; the
  cluster mark that a backward edge sets inside one cluster is bounded by the same counter). Test
  `oscillating_settled_loop_reports_didnotconverge` (red first: the generated simulator spun for ever).
* Loops through an unpacked array: `stat.rs through_array` still keeps them one iterated settle step (an array write marks
  only the readers after the writer), and `Sched::through_array` keeps them event-driven unless `CARC_SETTLE_ARRAYS=1`. When
  v8-arrloop makes array edges dirty-driven it should (a) drop the `through_array` guard in `stat.rs` for `settled` loops and
  (b) drop `settle_arrays()` (one function in `build.rs`) so the schedule applies the rule to array loops by default. With
  `CARC_SETTLE_ARRAYS=1` the schedule already cuts such loops down to feedback groups.
* `Schedule::settled`: the units that are static only because of the rule (for tests, census).
* Env switches (generation time): `CARC_NO_SETTLE=1` restores the old rule exactly, `CARC_SETTLE_ARRAYS=1` (above),
  `CARC_NO_LATCH_RULE=1` (experiment of section 1.3: no latch/loop is ever made dynamic by `LatchGlitch`), `CARC_SCHED_DEBUG=1`
  prints `SCHED-SETTLED latch|group|loop` and `SCHED-SETTLED kept-latch|kept-group|kept-loop|kept-loop-array` census lines.

## 5. Measurements (OpenTitan hello, flat, CPUs 12-13, machine load 20-30, base and lane runs side by side)

Base = f2ee584 as built by v8-incomplete (`/mnt/bulk/carc-tmp/v8-incomplete/ot/base`). stdout (footer `- ...` lines excluded) is
identical to Verilator's in every row.

| model | dynamic units | threads | activations | wall | static-eval samples (`CARC_RT_PROF`) |
|---|---|---|---|---|---|
| base | 57 285 | 57 258 | 125.66 M | 177.2 s / 149.7 s / 143.2 s (three side-by-side runs, load varies) | 8 783 |
| settle rule, arrays off (`new`, commit 4f51956) | 56 393 | 56 442 | 121.30 M | 176.9 s (against base 177.2 s, same time) | 10 571 |
| settle rule + `CARC_SETTLE_ARRAYS=1`, old generator (`arr`) | 47 214 | 47 263 | 87.44 M | 175.4 s (base 149.7 s) | **63 761** (array loops as snapshot settle loops) |
| **merged with integ/v29 (arrloop), default** | **47 104** | 47 153 | **87.40 M** | **109.3 s** (base 143.2 s side by side: -24 %) | 7 115 |

`CARC_RT_PROF` of the merged model: kernel 6.3 k, notify 37.8 k, nba-write 2.3 k, static-eval 7.1 k (base 8.9 / 55.6 / 2.9 /
8.8). Arrloop alone reports 48 073 dynamic units: the settle rule is worth 969 more units; the large remainder (the 4 969 group)
needs section 3's analysis fix. Without the dirty-driven array step the schedule half is a loss (row 3), which is why
`Sched::through_array` blocked it and why this lane's work waited for arrloop.

RTLMeter outputs and cycles: final binary against the v28 builds (`prof4/v28-*`), interleaved `perf stat`, 3 rounds, CPU 15 under load: output md5 identical
to base for VeeR-EL2 dhry, XuanTie-E902 cmark, E906 cmark, C906 memcpy; mean cycles new/base: EL2 1.470/1.477 G, E902 4.570/4.586 G,
C906 5.739/5.871 G, E906 15.59/15.26 G (+2 %, inside the spread of the rounds: 15.2-18.2 G; instructions +0.4 %). The settle rule
changes their plans by 3 (E902) and 2 (E906) units; EL2 and C906 have none.

## 6. Verification

* `carc-schedule`: all suites green (shape 30, random_differential 700 cases with 57 settled designs, equiv, hier, flatten ...).
  New/changed shape tests: `latch_with_glitch_free_condition_is_static_latch_on_comb_condition_is_not` (l3 now Comb + settled),
  `stateful_member_on_a_feedback_path_is_a_settled_loop`, `unit_level_loop_with_a_real_bit_cycle_is_a_settled_loop`,
  `cross_coupled_nor_latch_is_settled_not_proven`, `part_select...` (red first: all five fail with `CARC_NO_SETTLE=1`), and the guards
  `latch_that_reads_what_it_writes_stays_dynamic_on_comb_input`, `feedback_member_that_reads_what_it_writes_stays_dynamic` (fail
  when `idempotent` is mutated to `true`).
* `carc-codegen-native` `static_path` (`--test-threads 1`): `settled_loop_and_latch_run_as_dirty_driven_steps` (native == interpreter; 6
  static units with `CARC_NO_SETTLE=1`, 9 with the rule), `settled_latch_sees_the_pre_nba_clock_instant` (kind 2 guard),
  `oscillating_settled_loop_reports_didnotconverge` (red first: spun for ever). Whole crate (`--test-threads 1`, 32 suites, merged code): no failure (the known `four_state_nets_read_by_static_units...` one passes at this base).
* Regress (726 tests: scheduling filter plus `x_|four|wide|func|wait|hier|vpi|assoc|unopt|fork` without `t_fork_finish`):
  native-only 462 = baseline 462, hybrid-allowed 462 = 462, interp 426 = 426, **no pass -> fail and no fail -> pass** in all three,
  both with the first commits (rule only) and after the merge with arrloop. With `CARC_NO_LATCH_RULE=1` too (section 1.3).

## 7. Not done

* The 3 non-idempotent members of the 4 969-unit OpenTitan group (section 3): `private_temps` for a module-level array element
  written and read back in one counted-loop iteration, and for a packed struct assigned whole first. With them the last big seed
  (35 k dynamic units) goes static; I did not find why `private_temps` returns empty for `region_end[i]` in a small reproducer
  (no `TEMPS` debug output at all) and stopped there.
* The Incomplete units (v8-incomplete) and wide fields (v8-wide) are untouched; settled loops that contain a unit the generator
  cannot emit stay one iterated settle step.
* Interp/native difference classes: only seed 403 of the random differential (a time-0 race, section 2.2).

## 8. Edits outside the owned crates

`crates/carc-codegen-native/src/stat.rs` (expansion of `settled` loops through arrivals of arrloop's step, naming/bounding for non-array
settled loops), tests `crates/carc-codegen-native/tests/static_path.rs` and `tests/sv/settle_*.sv`; `docs/divergences.md` (one row).
