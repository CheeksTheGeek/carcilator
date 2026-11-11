# v8-xfloor: a four-state run with no live X must cost what a two-state run costs

Base integ/v69 668b605f (the v8-xport tip). VeeR-EL2 `dhry +iterations=100`, `instructions:u` (perf stat, one run: instruction counts are
stable), CPUs 20-23 (SMT siblings of 4-7: count metrics only; cycles are noisy and not used as a verdict). Three configurations from one binary,
native-only: two-state (`--two-state`), `--x-initial 0` ("x0") and the LRM default four-state with the TRST testbench fix ("def").
stdout of all three equals the base's stdout (modulo the `$finish` source path line).

## Result

**The targets are missed** (x0 <= 1.25x, default <= 2.0x two-state): 1.93x and 3.24x with this lane alone, 1.76x and 2.45x merged with v8-xgap. The finding
that reframes them: `--x-initial 0` is not X-free on EL2. The RAM macros assign `'x` to their output on every write, so 264 k of 9.3 M cluster runs
(2.8 %) take the slow branch even at x0, and the probe that turns the guard, the output compare and the epilogue off altogether (unsound) still costs
1.56x. Scaffolding removal alone cannot reach 1.25x on this design; the rest is live-X work (stage D, check at use), the clusters without a fast branch
(v8-xgap) and fast-branch scaffolding that this lane could not attribute per instruction (no valgrind or pin on the host; `perf` samples skid to
stalled instructions).

| | two-state | x0 | def |
|---|---:|---:|---:|
| base 668b605f (v8-xgap's measurement of the same commit) | 3.442 G | 7.101 G (2.06x) | 11.716 G (3.40x) |
| this lane (6b560712) | 3.442 G | 6.630 G (**1.93x**) | 11.145 G (**3.24x**) |
| this lane merged with lane/v8-xgap (scratch merge, not committed) | 3.442 G | 6.040 G (**1.76x**) | 8.431 G (**2.45x**) |
| lane/v8-xgap alone (its hand-back) | 3.442 G | 6.563 G (1.91x) | 9.088 G (2.64x) |
| targets | | <= 1.25x | <= 2.0x |

The targets are **not met**. Section 4 says where the rest is. L1d misses of x0 fell from 48.6 M to 34 M (the shadow planes and their copies
are gone), generated source of x0 from 39.7 MB to 35.7 MB, the generated crates of x0 build in 174 s wall / 231 s user on 4 CPUs.
Two-state generated code is byte-identical to the base for EL2 and BlackParrot (gen-only, Cargo.toml and Cargo.lock excluded).

Other designs, LRM default, same binary: **E902 cmark +iterations=20: 6.351e11 instr:u** (base 7.018e11 in the v8-xport measurement, two-state
1.985e11: 3.20x, from 3.54x); stdout identical to v8-xgap's run, which v8-xgap found identical to the xport run (no base E902 build in this lane: the
chain is this lane -> xgap a6 -> xport tip = the base). **Vortex mini hello: 4.626e9 instr:u** (base 4.911e9, a base build made for this check),
`TEST PASSED`, stdout identical to the base's; against Verilator it differs only by 634 `[5] %Error ... Assertion failed` lines at time 5 (the
assertions see X before reset, LRM 6.8; v8-xgap found the same on sgemm).

Gates: `tests/xspec.rs` with `CARC_XB_CHECK=1`: 56 pass, 1 fail (`unique_report_flushed_by_the_fast_body`, see below), 2 ignored; cargo tests of
carc-codegen-native (all test binaries) and carcilator-rt: everything else passes; clippy `-D warnings` (workspace minus carc-passes, carc-ast,
carc-emit, carc-sched) and `cargo fmt --check` clean on the final commit. Scheduling-filter regress (401 tests), native and interpreter, with and
without `CARC_REGRESS_LRM=1`, against the base's TSVs (v8-xgap's run of the same commit): 256/288/246/272 pass in both, **no pass->fail**.
Builds: this lane ran 17 EL2 design builds (5 iteration builds of x0, 4 probe builds, 3 statistics/check builds, 3 final, 2 merged)
against a budget of 6 (it rebuilt through the benchmark harness every time instead of rebuilding generated crates only), E902 1, Vortex mini 2 (the
second is the base, for the stdout comparison).

## 1. Why four-state kept 2284 shadow variables

The two-state emitter stores a non-blocking target without a shadow when the writer is its only writer, a clocked unit, and every other clocked
reader runs before it in the group (`stat.rs`, "non-blocking targets without a shadow": the `direct` list and the readers-before-writer order of the
group). The value goes into a local (`d<N>`) or straight into the field, and the store is a blocking store as far as the commit pass is concerned:
there is no `n<N>` field, no copy-in before the group and no compare-and-copy commit after it. EL2 two-state ends with 8 shadow fields.

For a two-plane variable that list was cut off at the door (`if quad_w(..).is_some() { return None }`: "a two-plane variable is stored whole from the
unit's `Q`, no local copy"), and `Fast::store_qf_src` / `store_qk` refused a direct target. So every non-blocking target of a four-state variable kept
its shadow planes `nv<N>`/`nx<N>` and the `nb` bit, and because the store is conditional or sits in a branching body (`self.multi || !whole`: the
`partial` flag) the group copied `nv = qv` (and `nx = qx` under a bitmap test) before every clocked iteration and committed with a compare and a copy
after it. x0 EL2: 2284 shadow variables, 4747 copy-in statements, 311 KB of text inside `static_eval` (+0.39 G instructions) and the plane copies
behind it.

### The rule now (`Fast::plan_dq`, `stat.rs` second emission)

A non-blocking store to a two-plane variable is a blocking store of its planes (the value plane as in two-state, the unknown plane only when the
bitmap bit says it may be non-zero: `xb_known_store` / `store_qf_src`) when
* the writer is the variable's only writer, a clocked unit that runs once per group, no other clocked unit reads it after the writer's position
  (the existing `direct` eligibility: `ordered`), the variable is not forced, and the unit has no intra-assignment delay or lvalue concatenation on it;
* the writing unit reads it only before its first store: never (any unit), or, in a straight-line unit, every read comes earlier in the operation list
  than the first store (`r <= r + 1`). A branching unit that reads its own target, and a unit that reads it after the store (`q <= d; r <= q;`), keep the
  shadow: 24 of the 2284 variables on EL2 (testbench inputs and counters in branching units).

LRM 10.4.2: non-blocking assignments "shall be evaluated in two steps": the right-hand sides are evaluated, the update lands at the end of the time
step. The in-place store is the second step performed at once; it is unobservable exactly when nothing of the same clocked set reads the target after it
(the order rule, the read rule). The comb readers, the event triggers and the testbench run after the clocked groups, as in two-state.

The unit wrapper detects the change (`wrap_q`): the value plane is compared, the unknown plane only when the bitmap bit of the old or the new value
is set. A unit stored in place keeps its fast body: the second emission rebuilds the dual (`_f` + `_s`) with the same targets (before that fix 2253 of
16927 units lost their fast body; `units_have_a_fast_and_a_four_state_body` caught it).

Reducers (`tests/xspec.rs`, native == interpreter, `CARC_XB_CHECK=1`): `xfloor_nba.sv` (a swap through two processes, readers written after the writer,
a unit reading its target after the assignment, X to 0 and 0 to X, partial X stores, a memory written with X data and read at an X index,
intra-assignment delays, a flop read only by combinational logic), `xfloor_dual.sv` (no shadow for in-place flops, a read-after-store keeps one, the fast
bodies stay). Each rule has a knob that breaks it (`CARC_DQ_UNSAFE=order|reads`, generation time, unsound) and a test that the reducer then differs
from the interpreter (`without_the_reader_order_...`, `without_the_read_scan_...`: both fail with the rule broken).

Effect (x0): 7.101 G -> 6.815 G, static_eval 459 M -> 238 M, L1d misses 48.6 M -> 26.3 M.

## 2. One guard test per cluster entry

What a guarded cluster with no live X executes beyond the two-state cluster, measured by removing parts (probes `CARC_XFLOOR_PROBE=noguard,noxo`,
`CARC_XEPI_OFF=1`: generation time, unsound, numbers only; x0 after step 1): guard 0.76 G (`noguard`: 6.815 -> 6.051), output compare and epilogue
0.69 G (-> 5.363 G with everything off). Most of that is **not** test overhead: with the guard off the slow branch never runs, and at x0 EL2 it does
(next section). The tests themselves were a masked load per 8 bytes of the cluster's input set (up to 25 words in a guard), twice for the outputs, once
for the epilogue.

Change: one counter per distinct set of bitmap bits a cluster tests (`XSets` in `stat.rs`), `s.cx[k]` = number of its bits that are set. All writers
of the bitmap go through `xbp`/`xbc` (generated, `#[inline(always)]`), which call the cold `xflip` only when a bit changes; `xflip` updates `xb`, `xn` and
the counters of every set the bit belongs to (a static table `XFO`/`XFL`). The guard, the unknown-plane compare of the outputs (entry and exit) and the
epilogue test are `s.cx[k] != 0`: one load. Limb/array tests of wide variables keep their form. `CARC_XB_CHECK=1` verifies every counter against the
bitmap after every evaluation (`xb_verify_set`; EL2 x0, 10 iterations, clean). `CARC_NO_XCOUNT=1` keeps the bit tests (A/B).

Reducers: `xfloor_cx.sv` (40 known cycles in the one-load guard, then an input becomes X, known again, X again with the same value plane as the known value
it replaces, a second input), the existing `xspec_cluster_epi` (epilogue clears once when X leaves), `xspec_region_x` (the bf8d714e shape: X confined to the
unknown plane). The rule has a proof knob, `CARC_XCOUNT_UNSAFE=noinc` (a bit turning on does not raise the counters): both `xfloor_cx` and
`xspec_cluster_epi` then differ from the interpreter (`without_the_counters_rising_the_cluster_reducers_fail`).

Also: the guarded slow sequence of a cluster runs out of line (`dc<N>_x`, flags returned as a mask) when it needs no local but the flags and the
cluster-internal variables (`free_locals`, unit-tested): the fast branch is then a function without the slow code's register pressure. `CARC_NO_XSLOW_OOL=1`
keeps it inline. 450 clusters.

Effect (x0): 6.815 G -> 6.658 G (counters) -> 6.630 G (slow sequence out of line).

## 3. Floor after each step (x0, 100 iterations)

| step | x0 instr:u | x0 / ts | L1d misses |
|---|---:|---:|---:|
| base | 7.101 G | 2.06 | 48.6 M |
| 1 in-place stores (+ dual rebuilt) | 6.815 G | 1.98 | 26.3 M |
| 2 counters | 6.658 G | 1.93 | 34.5 M |
| 2 slow sequence out of line (final) | 6.630 G | 1.93 | |

## 4. What is left (EL2 x0, final)

* **The brief's accounting of `memmove` was off.** The 0.33 G of libc `memmove` was attributed to the shadow copy-in and the cluster epilogues. The copy-in
  is gone and libc stayed at 0.3 G (338 M after step 1, 339 M final, 309 M in the probe with every test off): the callers are the fast and slow bodies of
  the wide I-cache clusters (dc384, dc197, dc146 by a `perf --call-graph dwarf` sample), the by-value limb copies v8-xgap found in `Qn<L<K>>` loops. Unexplained
  for the next lane.
* **Live X, not floor.** `--x-initial 0` does not mean X-free: the RAM macros assign `'x` to their output on every write. 9.03 M cluster runs of 100
  iterations take the fast branch, 264 k the slow one (2.8 %; `CARC_XCL_STATS`), 266 M instructions more than the same clusters cost with the guard
  off, plus the `_s` bodies (285 M), `memmove` of the wide plane copies in the I-cache read loop (about 300 M) and BitVec (55 M): about 0.9 G of the
  3.2 G above two-state is work the LRM requires while X is live. Check-at-use (stage D) is the lever for it.
* 9 clusters have no guarded fast branch at the base (a select the emitter cannot prove in range): 1.1 G of dc in them, about 0.8 G above
  two-state. lane v8-xgap's loop-counter ranges remove them (their x0: 6.563 G alone; merged with this lane: see Result).
* never-slow clusters (275 of 397, 6.0 M runs) still cost 1.44x the matching two-state clusters: about 100 instructions per run of fast-branch scaffolding
  (the change flags `f<N>`, the block snapshot compare, the unknown-plane compare of the outputs) on top of text that is the two-state text.
  Cluster-by-cluster comparison with two-state is not possible (the schedules differ, the units of a cluster are not the same).

`unique_report_flushed_by_the_fast_body` fails at the base commit too (run here in a detached worktree at 668b605f: same failure; v8-xgap saw it as well).
Intra-assignment delays (`xfloor_nba.sv` (g)): a delayed non-blocking write to a four-state variable is not emitted by a static unit
(`delayed non-blocking write of a concatenation or four-state value`), the unit is event-driven, so the reducer checks that path against the interpreter
and does not exercise an in-place store; nothing can be stored in place with a delay.

Not done: a cheaper change test for in-place stores (the wrapper loads the bitmap byte before and after the call: about 8 instructions per unit run;
a flag set by the cold `xflip` and by the four-state stores would remove it), the flop micro of v8-xmeas (192 flops in a dependency ring: 2.35x
four-state / two-state, unchanged: a ring forces shadows for the back edges, as in two-state).
