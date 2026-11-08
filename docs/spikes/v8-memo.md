# v8-memo: the Level-block memo, and why promoting more of it hurt XuanTie-E902

Lane v8-memo, branch `lane/v8-memo` from `lane/v8-nvdla5` bed6383. CPUs 22-31, everything under
`/mnt/ssd/carc-lanes/v8-memo`. Input (v8-nvdla5): NVDLA anet is frontend bound (IPC 0.27-0.30 against Verilator's
0.66-0.76, about 10 MB of hot code); stripping every Level memo wrapper from the `mac16` reducer takes it from 579 M to
368 M cycles; but lifting the size cap of `promote_level_latches` (so that the 1025 booth memos go) cost XuanTie-E902
cmark +42-46 % instructions, and no size or term count separated the two designs' blocks.

Result in one paragraph: the cost was **not** the size. A few promoted blocks sat on a combinational loop, and the loop's
settle passes then ran their whole bodies on every pass where the memo had let only a changed pass through. With
"a unit on a combinational loop keeps its memo" the size cap can go completely: E902 gets 5 % faster instead of 42 %
slower, the `mac16` reducer takes the full upper-bound win (cycles -50 %), and no static size rule is left.

## 1. Tools added (measurement only, generation time)

* `CARC_PROF_LEVEL=1`: every Level wrapper counts its calls and the calls that ran the body and prints
  `LVPROF <def> <unit> <calls> <runs> terms <t> values <v>` to stderr at exit (`stat.rs`, next to the memo text), plus
  `LVCL <def> <unit> cluster <c> steps <n> ext <inputs> extra <inputs besides the unit's terms> wr <writer units of the
  terms> wclk <of them clocked>` at generation time (the cluster the unit runs in and what wakes it). Joins:
  `docs/spikes/v8-memo/lvjoin.py`, `lvjoin2.py`; reducer build `docs/spikes/v8-memo/mac.sh`.
* `CARC_LATCH_LOG=1` now prints the definition index in `LATCH cand` and a `LATCH loop` line for each refusal below.

## 2. What the memo costs, measured per unit

Profile build of the E902 cmark run with the v8-nvdla5 parent rules (`CARC_LATCH_MAX=24 CARC_LATCH_TERMS=0
CARC_NO_LATCH_PORTS=1`), so every block the old rule left alone has a counter: 98 Level units, **4.01 G wrapper calls,
1.60 G of them ran the body** (60 % of the calls find nothing changed). Taking the IR values of a body as its cost,
the bodies the memo skipped add up to 155 G values and the memo compares it executes to 30 G term compares (about
three instructions each); promoting everything is therefore close to break-even before the loop effect below, which
matches +550 G instructions measured once the loop effect is in.

Skip rate of the memo is a property of each unit, not of its shape. The `mac16` reducer (all classes of block, calls
summed over the instances):

| terms / values | instances | calls | body ran | memo skipped |
|---|---:|---:|---:|---:|
| 3 / 111 (booth encoder) | 1024 | 2.05 M | 2.02 M | **2 %** |
| 1 / 169 | 256 | 0.51 M | 0.51 M | 0 % |
| 8 / 26 | 256 | 0.51 M | 0.51 M | 0 % |
| 1 / 113 | 156 | 0.33 M | 0.026 M | 92 % |
| 1 / 295 | 40 | 0.08 M | 0.033 M | 59 % |
| 5 / 49 | 14 | 0.032 M | 0.012 M | 65 % |

and E902 has every rate from 100 % skipped (`pmp_enc.lsu_access_deny`, 80 M calls, 1 run) to 15 % (`clk_aligner.save_clk_en`,
231 M calls, 197 M runs). So the memo pays when it skips and costs when it does not, and the booth encoders (1024 of them, the
largest block of NVDLA's hot code) are the case where it never skips.

Predictors that did not work (profile joined to generation-time facts, `lvjoin.py`/`lvjoin2.py`):

* Inputs the unit's cluster has besides the unit's own terms: booth sits in clusters with 10 or more extra inputs and
  still skips 2 %; the classes 4-9 / 10-39 / 40+ extra inputs skip 1 % / 15 % / 75 % in the reducer but contain the
  booth encoders in the middle one.
* Number and clockedness of the units that write the terms: `wr=3, some clocked` (booth) skips 2 %, `wr=1, no clocked`
  skips 38 %, `wr=0` skips 100 %; nothing separates the cases that matter.
* A change flag set by the writers (`CARC_LM`, existing, off by default): the mark groups it adds cost more than the
  compares it removes (measured before this lane); not retried.

## 3. The cause: promotion changes what a combinational loop costs

An E902 build whose big blocks were promoted from a profile of E902 itself (experiment `CARC_LATCH_PGO`, below) took
**1918 G instructions (+47 % against bed6383's 1302 G)**. `perf record -e instructions:u`: one function,
`dcNNNN_loop0`, is **39 % of all instructions**. It is the settle loop the scheduler generates for a combinational loop:

```
loop { let before = (...snapshot of the loop's variables...); u0_77(s); u0_78(s); ... u0_400(s); ... if before == after { break } }
```

with several hundred unit calls in it (one function; the generated source of the same design with the loop members left as
Level units, `Sc` and `Su` below, has **no** `_loopN` function at all, the promoted one has exactly one). So a
cycle that has a Level member is not scheduled as a settle loop; promoting a member makes it one, and the whole
strongly connected component then re-runs until nothing moves, every pass paying for every member's body. The blocks
this concerns are few: with the size cap lifted, four E902 units are refused by the loop rule (`LATCH loop` lines):
the multiplier/divider state block `x_cr_iu_mad.mad_rs#_cst_#` (6 terms, 235 values), `x_cr_cp#_iui.data_out`
(31 terms, 337 values; the profile experiment promoted this one because its memo never skips), and the two
`x_cr_had_bkpt{a,b}.data_bkpt_vld_pre` blocks (5 terms, 39 values).

This explains the whole record of the previous lane: the cap-24/32 happened to keep these blocks out; the uncapped runs
let them in (+42-46 %); and the booth encoders, which are not on any loop, only ever gained.

The PGO experiment itself (a `CARC_LATCH_PGO=<LVPROF file>` consumer keyed by the digit-normalised tail of the written
variable, deciding "memo pays iff skipped calls x values > calls x terms") was removed again: with the loop rule it is not
needed. It also found that a flattened design has no source location on its processes (`Process.loc` is
`SrcLoc::NONE`), so a profile of one build cannot be keyed to another.

## 4. The fix (commits 90ac68f, 0189c2f)

1. `promote_level_latches`: a candidate on a cycle of `CombGraph` (the existing unit graph over bit ranges, built once
   per Definition that has candidates) stays a Level unit. `CARC_LATCH_ON_LOOPS=1` promotes it anyway (A/B). Exactness
   is unchanged: this only withholds a promotion that is valid.
2. The size cap is no longer the default (`CARC_LATCH_MAX`, default unlimited; `CARC_LATCH_MAX=32` is the v8-nvdla5
   rule, with `CARC_LATCH_TERMS` as before). The term-ratio rule only matters under a cap.
3. A memo that is left (units on a loop, blocks that read outside their terms, incomplete lists) stores its terms once:
   the first-call branch and the changed branch shared one copy of the `lp = c` stores (`CARC_NO_MEMO_ONCE=1` keeps two).
   For 129 terms that is 129 stores less in code. Used from 8 terms (`CARC_MEMO_ONCE_MIN`): for 1-3 terms it costs a flag
   on the body path (+0.3 % instructions on the reducer, no code saved).

Tests (`crates/carc-codegen-native/tests/levelcomb.rs`, native == interpreter in each):
`big_blocks_on_a_comb_loop_keep_the_memo` (two long blocks form an SR-latch loop, a third does not; cap lifted: the loop
members keep the memo and the third loses it; red against the old behaviour with `CARC_LATCH_ON_LOOPS=1`, which makes
the count 0), `the_memo_stores_each_term_once` / `the_once_switch_restores_two_stores` (red against the old text through the
switch), `the_switch_restores_the_memo`, `many_terms_lose_the_memo`, `an_incomplete_list_still_ignores_the_unlisted_variable`
(time-0 and incomplete-sensitivity rules still hold). `latchgate.rs` `a_big_latch_body_stays_a_level_unit` now runs
under `CARC_LATCH_MAX=24` (it asserted the old default). The test names must not be prefixes of one another (the
harness reads every crate whose directory starts with the test name: the flake that showed up as doubled memo counts).

## 5. Measurements

Exact `instructions:u`, `perf stat`, one run per binary (instructions are deterministic to 1e-6); cycles in the same
runs, five designs running side by side, so only large cycle differences mean anything. The parent is emulated with the
three v8-nvdla5 switches, the bed6383 column is the v8-nvdla5 binary, "new" is the final binary of this lane.

| design / test | parent (G) | bed6383 (G) | new (G) |
|---|---:|---:|---:|
| OpenTitan hello | 17.790567 | 17.790565 | 17.790562 |
| VeeR-EL2 dhry | 402.727335 | 402.727343 | 402.727347 |
| VeeR-EH1 hiperf dhry | 414.039791 | 414.039798 | 414.039802 |
| Vortex mini sgemm | 415.678955 | 415.678959 | 415.678965 |
| XuanTie-E902 cmark | 1320.581 | 1302.318 | **1234.953 (-6.5 % / -5.2 %)** |

E902 cycles, the three binaries running side by side on three CPUs, three rounds, min: parent 522.9 G, bed6383 520.5 G,
new **484.3 G (-7.4 %)**. The other four designs are unchanged in instructions; their cycle columns in the five-design
run (one round, everything at once) differ by up to 5 % either way and are noise.

(Outputs of every run equal, same stdout as Verilator on the harness runs.) E902 with the cap lifted and the loop rule
off: 1871-1934 G; the loop rule alone fixes it. The four other designs have no Level block the change touches.

`mac16` reducer (2000 cycles, 2 MACs, min of 3, `acc` identical in all builds):

| build | instructions | cycles |
|---|---:|---:|
| parent rules | 459.15 M | 606 M |
| bed6383 | 438.41 M | 510 M |
| new (no cap, loop rule, memo-once from 8 terms) | 394.88 M | 249 M |
| new, old two-copy memo text | 394.88 M | 245 M |
| bed6383 with one copy of the stores for every memo (booth, 3 terms) | 438.21 M | 468-503 M |
| bed6383 with the old two-copy text | 438.41 M | 574-655 M |

(the last two rows, from an intermediate build, show what the once-form is worth while 1025 small memos still exist: -15 %
cycles at equal instructions; once the booth memos are promoted there is nothing left for it to save.)

NVDLA (one build, `NVDLA:default`, native-only): see section 6.

Scheduling-filter regress (about 400 tests), interpreter and native, against the v8-nvdla5 results: **0 pass->fail**,
0 fail->pass (interpreter 268 pass, native 284 pass). `cargo clippy ... -D warnings` clean; `cargo test --release -p
carc-codegen-native -p carc-analyze` see section 6.

## 6. NVDLA (one build, `NVDLA:default`, native-only, 18.8 min, 10.5 GB peak)

Native output equals Verilator's on both tests (the harness post-hook: "stdout identical from Verilator"); 771 228 static
units. Binaries: the v8-nvdla4 `N` build, the v8-nvdla5 (bed6383) `N` build, this lane's build, and the RTLMeter Verilator
`Vsim`, all four run at the same time on CPUs 22-25 (`docs/spikes/v8-memo/nvdla.sh`), three rounds, `perf stat`
`instructions:u,cycles:u`. Instructions are the minimum (deterministic); cycles are the per-round value because the
machine is shared (the absolute numbers move 30 % between rounds, the ratio inside a round does not).

| | instructions (G) | x Verilator | cycles, rounds 1 / 2 / 3 (G) | x Verilator per round |
|---|---:|---:|---|---|
| gnet v8-nvdla4 | 93.5 | 0.38 | 423 / 403 / 379 | 1.00 / 1.12 / 1.05 |
| gnet v8-nvdla5 | 91.6 | 0.37 | 345 / 323 / 365 | 0.81 / 0.90 / 1.01 |
| gnet **this lane** | 87.7 | 0.36 | 264 / 204 / 206 | **0.62 / 0.57 / 0.57** |
| gnet Verilator | 244.9 | 1 | 425 / 358 / 362 | 1 |
| anet v8-nvdla4 | 391.1 | 0.47 | 1925 / 1796 / 1709 | 1.25 / 1.27 / 1.45 |
| anet v8-nvdla5 | 382.1 | 0.46 | 1936 / 1822 / 1738 | 1.25 / 1.29 / 1.48 |
| anet **this lane** | 361.7 | 0.43 | 1160 / 995 / 864 | **0.75 / 0.70 / 0.74** |
| anet Verilator | 837.7 | 1 | 1544 / 1412 / 1175 | 1 |

anet is now about 0.7-0.75x Verilator's cycles (it was 1.25-1.45x), gnet about 0.6x. The bed6383 build barely moved
anet in cycles (1.25-1.48x): its cap of 32 left the 1025 booth memos in place; the loop rule is what lets them go.

## 7. Checks

* `cargo test --release -p carc-codegen-native -p carc-analyze --no-fail-fast`: all pass (the first run found one
  stale assertion, `latchgate::a_big_latch_body_stays_a_level_unit`, which encoded the old default and now runs under
  `CARC_LATCH_MAX=24`, and a flake from test names that are prefixes of one another).
* Scheduling filter, interpreter and native: 0 pass->fail against v8-nvdla5's results (401 tests; 268 / 284 pass).
* `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit --exclude carc-sched
  --all-targets --release -- -D warnings`: clean (run on bed6383 and again before the last commit).

## 8. Not done / notes

* Why a cycle with a Level member is not a settle loop in the generated schedule was observed (no `_loopN` function in the
  generated source of the Level build, one in the promoted build) but the scheduler code that decides it was not
  read to the end; the rule only relies on the observation and on `CombGraph` cycles being the same set in both.
  A promoted unit on a loop is valid, only slow (`CARC_LATCH_ON_LOOPS=1`).
* The memo of a unit on a loop, a block that reads outside its terms, or an incomplete list is still there. NVDLA has
  few of them in the hot path; E902 has about a hundred (4.0 G calls, 60 % of which skip the body), where it earns its keep.
* Not retried: the writer-set change flag (`CARC_LM`), per-instance code sharing of the 1024 identical booth bodies (the
  remaining frontend cost: every flattened instance has its own copy of the function).
