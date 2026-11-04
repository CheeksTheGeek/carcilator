# Exact activity skipping beyond Verilator (lane v8-skip)

Design: `/mnt/bulk/carc-scratch-ia/aggressive-skipping.md` (the LRM argument, tricks 1-8). This file
holds what was **measured**, what was **built**, the **exactness argument** of each built mechanism and
what was **not built and why**. Numbers are from integ/v23 (75aceba) + this lane, instrumented generated
crates (E902 coremark x1, 512 k design cycles; C906 memcpy x20; EL2 dhrystone x100), `perf stat`
instructions (load-independent) for the A/B runs. Cycle counts on this box were taken while other lanes
ran and are not reported as results.

## 1. Measurements (step 1)

Method (`tools/skip/`): `CARC_SKIP_MASKS=<file>` makes the generator write, per comb cluster, the bit
intervals of every variable its units read (from the analysis access sets) and the variables it writes;
`inst_skip.py` rewrites the generated crate (`dc<N>` wrapped, `u0_<N>` prologue) and the run dumps
counters at exit; `summarize.py` / `clocknet.py` print the tables. Every rewrite keeps the semantics (the
output is compared with the uninstrumented binary's).

Per cluster evaluation three flags are recorded: *tv* (a read variable differs from its value at the
cluster's previous exit), *tb* (a read **bit** differs), *ch* (an output changed).

| quantity | E902 | EL2 | C906 |
|---|---|---|---|
| cluster evaluations / design cycle | 80.5 | n/a | n/a |
| evaluations that change no output | 34.7% | 42.8% | 50.8% |
| 4a: no read variable changed (stale mark) | 0.0% | 0.3% | 0.2% |
| 4a: no read **bit** changed | 0.0% | 0.3% | 0.2% |
| 4b (upper bound, see below): single-input independent | 19.2% | 14.8% | 12.7% |
| clusters that feed nothing (dead), share of evaluations | 2.5% | 0% | 21.6% |
| clusters feeding only clocked units (trick 5 bound) | 1.0% | 5.1% | 1.9% |
| unit evaluations whose every input equals its value at the unit's previous run | 29.6% | 46.6% | 47.7% |
| of the unit evaluations: pure copies (`b = a`) | 28.6% | | |
| of the unit evaluations: clock network proper (path root clock -> trigger source) | 1.6% | 0.0% | 3.6% |

Reading them:

* **4a (bit masks) is worth nothing.** The marks are set only when a variable's value changed, so a stale
  mark cannot happen; and the read bits of a changed variable are the whole variable in 99.7-100% of the
  evaluations. Not built.
* **4b is an upper bound, and a loose one.** The perturbation test applies each changed input alone
  (all other changed inputs reverted) and re-runs the cluster on a copy; "independent" means no single
  input moved an output. That also counts *value masking* (`a & b` with `b = 0`, a comparison that stays
  false), which a taken-path mechanism cannot exploit (it only sees `?:`, `if`/`case`, `&&`/`||`). The true
  path-sensitive fraction is unmeasured and smaller than the 13-19%. Testable clusters (scalar inputs and
  outputs) cover 92% (E902), 40% (EL2), 66% (C906) of the no-change evaluations; the other clusters are
  not in the estimate.
* **Per-unit sparse evaluation inside a cluster** (a dirty bit per unit in a register): 30-48% of the unit
  evaluations have unchanged inputs, but a unit body is 7.6 instructions and a test + the change
  propagation costs about as much; see section 4 for the cluster-size experiment, which is the direct
  measurement of that trade.
* **Trick 5 is bounded, not measured dynamically.** The static consumer class says how many cluster
  evaluations feed *only* clocked units (the only candidates for "load enable low"): <= 1.0% (E902),
  5.1% (EL2), 1.9% (C906) of cluster evaluations. Whether the flop's enable is low in a given cycle is not
  measured; the bound alone ranks it last.
* **The "clock network" of the design note (17% of unit evaluations on E902) is copies.** The four clusters
  (dc8, dc9, dc431, dc433) are woken by every clock edge because their units are copies of the clock
  (`child.clk = parent.clk`, `v13833 = v0`), not gates: the path root clock -> trigger source holds 13
  units on E902 (1.6% of unit evaluations). 28.6% of E902's unit evaluations are pure copies of any
  variable.

### Ranking of tricks 2-5 by measured gain

| rank | trick | measured | built |
|---|---|---|---|
| 1 | 3 as realised: copy forwarding (clock copies and every other plain copy) | E902 -6.5%, C906 -2.3%, EL2 -3.0% instructions | yes |
| 2 | 2: dead logic by observer reachability | E902 -0.10%, C906 -0.16%, EL2 -3.7% instructions (best on EL2) | yes |
| 3 | 4b taken-path sensitivity | bound 13-19% of cluster evaluations, realised fraction unmeasured | no (section 4) |
| 4 | 5 demand-driven cones | bound <= 5% | no |
| 5 | 4a bit masks | 0.0-0.3% | no |


## 2. Built: dead logic by observer reachability (trick 2)

`carc_schedule::dead::prune_dead` (called from `stat.rs` right after scheduling, in the analysis side: no
change to the cluster emission). A combinational step none of whose written cells is *needed* is removed
from `Schedule::ico`/`comb` and listed in `Schedule::dead`. Needed = read, triggered on or watched by a
unit that is not itself a removal candidate or that is live, plus the roots below, to a fixpoint (backward
liveness over cells).

Roots (observers): ports of the top instance, `public`/`public_flat_rd`/`forceable` variables, package
variables, class storage, unresolved hierarchical places and variant slots.
The pass is **off** (nothing removed) when something can observe state the access sets do not show: a DPI
export or inline `$c`, a unit with incomplete access sets or a DPI/hierarchical/method call, `$dumpvars` or
`$dumpfile`, and tracing or VPI (`design.rs::emit` sets `stat::set_observe_all`: with tracing every
variable is an observer again, so the logic returns).
Candidates are pure combinational units: class `Comb`, no side effect, suspension, force, DPI, opaque
call, non-blocking write; storage local to the instance; a body without function call, system call or
`Triggered` (a call may have effects the footprint does not show, `$random` advances a stream). A settle
loop is removed or kept whole. Coverage points are `SysFn::Cov` calls, so a unit containing one is never a
candidate and what it reads stays needed.

Exactness. LRM 10.3.2 asks for the value an observer sees; an unobserved cell has none. The removed step
is a pure function of its inputs, so not running it cannot change what any other step computes, and every
step that reads a cell it writes is itself removed (the fixpoint) or kept with the cell needed. The
interpreter ignores the pass (it keeps running every process, the oracle): interpreter and native output
are equal exactly when the removal is unobservable. Verilator: `V3Dead.cpp` (unreferenced variables; the
assignment goes with its variable) is the static half; the dynamic half of the design note (logic whose
observers are switched off at run time) is **not** done: it needs a live bit per step tested on the hot
path, and the three designs have no such observers.

Switch: `CARC_NO_DEAD=1` at generation time (a run-time switch would cost what the pass saves).

Measured (same binary, switch on/off, `perf stat` instructions, stdout equal after dropping the
`- Verilator:` report lines): the final plans differ only in the dead count (E902: 14,753 -> 13,455 static
units, same 52 dynamic, 36 forced).

| design | units removed | instructions off -> on |
|---|---|---|
| E902 cmark x1 | 1,298 of 13,481 | 26.065 G -> 26.040 G (-0.10%) |
| C906 memcpy x400 | 4,194 of 40,697 | 27.137 G -> 27.093 G (-0.16%) |
| EL2 dhry x100 | 1,623 of 15,816 | 11.267 G -> 10.848 G (-3.7%) |

The design note's "2.5% of unit evaluations" is a *count*; on E902 and C906 the removed units are mostly
copies of one load and one store, so the instruction share is a tenth of a percent; on EL2 (arithmetic
unread by the testbench) it is 3.7%. Trick 2 ranks below copy forwarding on E902 and C906 and above it on EL2.

## 3. Built: copy forwarding (trick 3 as the measurements shaped it)

The 17% of E902's unit evaluations that the design note attributes to clock-network gating are copies of
the clock; the real clock network is 13 units. The existing `alias` machinery of `stat.rs` redirects only
*trigger* sources of a one-bit copy and drops the copy when nothing static reads it. Copy forwarding
(`carc_schedule::fwd::copy_forwards`, `Fast::with_fwd`) lets every **static reader** of a plain copy
`assign b = a;` read `a`, and `stat.rs` drops the copy when no emitted read, trigger or event-driven use of
`b` is left.

Conditions (all checked on the analysis, per copy): one-instance design (a plain top or a flattened
hierarchy); the unit is a `Comb` unit whose body is exactly `Read(a); Write(b)` (constants aside), no
flags, whole variables of equal width (at most 64 bits) and the very same `Bits` type; `b` has exactly one
writer in the whole design (event-driven code included), is not a top port, not `public`/`forceable`, has
no initialiser; both are plain variables or single-driver wires (`Resolution::Wire`), the source may also
be a top input; every reader of `b` is a `Comb` or `Clocked` unit that neither suspends nor forks and does
not write `a` (blocking or not). If any reader fails these, **no** reader of `b` is forwarded.
Chains resolve to the root; a cycle is left alone.

Exactness. At every instant a static reader `R` runs, the copy `U` has run on the settled `a` (the levelized
order has the edge `a -> U -> b -> R` and the schedule is unchanged), so `b == a` bit for bit (equal types,
no conversion; two- and four-state alike): reading `a` returns the same value. The change detection stays
exact: `R` is a reader of `a` now, so it is marked when `a` changes, which is when `b` would have changed
(the order of the dirty pass is topological, the mark arrives earlier but the cluster runs at its place).
Excluded because the two reads could differ: a reader that writes `a` (inside one body the read of `b`
sees the old value); an `initial`/`final` or level-sensitive reader (can read before the first settle,
keeps previous terms); an event-driven reader (it keeps reading `b`, so the copy stays: `dyn_refs`). The
existing alias rules (a copy dead when no unit reads its target, dynamic reads redirected to the source)
were decided for designs whose static units read the copy, so they are still evaluated as if the
forwarded reads were there (`CopyFwd::was_read`): a variable keeps the event-order behaviour it had.
One trap found by bisecting a failing E902 build: the second emission of the units with direct
non-blocking stores (`stat.rs`) builds its own `Fast`; it has to carry the forwarding too, else the unit
reads a copy that was dropped. The order test `fwd_order.sv` fails without it (mutation checked).

Switch: `CARC_NO_FWD=1` at generation time. Bisect knobs `CARC_FWD_LIMIT`/`CARC_FWD_FROM`, log `CARC_FWD_LOG`.

Measured (same binary, switch on/off, `perf stat` instructions; "off" = dead logic on, forwarding off):

| design | variables forwarded | instructions off -> on |
|---|---|---|
| E902 cmark x1 | 633 | 26.040 G -> 24.352 G (-6.5%) |
| C906 memcpy x400 | 2,597 | 27.093 G -> 26.472 G (-2.3%) |
| EL2 dhry x100 | 177 | 10.848 G -> 10.528 G (-3.0%) |

Cycles. The box was shared with other lanes, so single runs of one binary spread over 12.6-18 G cycles and
no cycle number from them is reported. With the run pinned to four CPUs, the best of eight interleaved runs
(E902 cmark x1, `perf stat -e cycles:u,instructions:u,branch-misses:u`): forwarding off 14.06 G cycles,
26.00 G instructions, 48.9 M branch misses; forwarding on 12.94 G cycles (-7.9%), 24.32 G instructions
(-6.5%), 49.4 M branch misses (unchanged). C906 and EL2 cycles were not measured this way.

Full runs at the RTLMeter iteration counts (forwarding and dead logic on, native-only binary):

| run | stdout vs Verilator's reference | wall (shared box) | instructions |
|---|---|---|---|
| E902 cmark x120 | identical | 362 s | 2.615 T |
| EL2 dhry x17500 | identical | 143 s | 1.125 T |
| C906 memcpy x7000 | identical except one extra `simulation finished successfully` banner after `TEST PASSED`, printed by the unmodified integ/v23 binary too (checked: two banners in its output) | 146 s | 0.432 T |

## 4. Not built, with the numbers

* **Symbolic clock-network evaluation (ICG / gate / mux nets per edge).** The clock network proper is
  1.6% (E902), 0.0% (EL2) and 3.6% (C906) of the unit evaluations (`clocknet.py`; on C906 68.7% of them have
  unchanged inputs); the rest of the "17%" was copies, which section 3 removes. A symbolic scheme needs an
  expression-valued trigger (the trigger model is variable-place based) and per-pattern glitch proofs for
  at most 3.6% of the work.
* **Trick 4a (bit masks).** 0.0-0.3% measured: nothing to gain.
* **Trick 4b (taken-path sensitivity) and per-unit sparse evaluation inside clusters.** The cluster size
  is the existing knob for wake precision (`CARC_CLUSTER`, default 32). E902 cmark x1, instructions, dead
  logic and forwarding on: cs1 24.99 G, cs2 22.32 G, cs4 21.36 G, cs8 21.61 G, cs16 22.71 G, cs32 24.35 G,
  cs64 27.05 G (stdout equal). Finer clusters cut instructions by up to 12% (cs4-8 against cs32), but cs1 (the old
  per-unit tracking) is worse than cs32, so the bookkeeping a sparse scheme adds costs about what it saves. Cycles do not follow the instructions: best
  of eight interleaved runs pinned to four CPUs (`cycles:u`, `branch-misses:u`): cs32 13.42 G cycles /
  24.32 G instructions / 35.1 M branch misses; cs8 13.17 G (-1.9%) / 21.58 G (-11.3%) / 54.1 M (+54%); cs4
  14.28 G (+6.4%) / 21.32 G / 74.7 M. Finer wake precision turns instructions into branch misses and the
  cycles stay flat, so a per-unit or taken-path scheme (which adds data-dependent branches) is not built;
  the default cluster size stays 32 (the previous lane's choice for cycles is confirmed within noise).
  A taken-path mechanism (mark predicates `b` -> reader only while the select chooses `b`) would add a
  load and a test per mark; its realised gain is bounded by the 13-19% of the perturbation test minus value
  masking (unmeasured), and it lives in the mark emission of `stat.rs` that v8-cluster2 owns.
* **Trick 5.** Bounded by the static consumer class at 1.0-5.1% of cluster evaluations.
* **Unit-level bound for context.** 30% (E902), 47% (EL2), 48% (C906) of unit evaluations have every
  input equal to the value at the previous run; 29% of E902's unit evaluations are pure copies and a third of
  those are in that set.

## 5. Acceptance runs

Regress with a copy of the final binary (`CARCILATOR_BIN`), Verilator's suite via `xtask regress -j 2`, filter
= the scheduling filter plus `t_(x_|four|case|unopt|vpi|trace)` (756 tests; `clk|gate` are in the scheduling
filter), baselines `docs/regress-status-native.tsv` / `-v2.tsv` and `lanes-v8/sched_{n,i}.tsv`:

| mode | tests | baseline pass among them | now pass | pass -> fail |
|---|---|---|---|---|
| native-only | 756 | 429 (docs, integ/v12) | 427 | 2: `t_vpi_get_value_array`, `t_vpi_memory` (pre-existing, see below) |
| native-only, scheduling subset | 405 | 275 (sched_n.tsv) | 427 on the 756 | 0 |
| hybrid (native + fallback), scheduling filter | 401 | 283 | 283 | 0 |
| interpreter | 757 | 343 (docs) | 343 | 0 |

`t_vpi_get_value_array` and `t_vpi_memory` fail at the base commit as well: a build of 75aceba alone
generates byte-identical Rust for `t_vpi_memory` (`--vpi`, `w.sd.v1` array layout, VPI reads 0), and they
passed with the older integ-v23 binary, so a commit between that binary and 75aceba broke them, not this
lane (a lane that owns VPI should fix them).

Crate tests: `cargo test --release -p carc-schedule -p carc-codegen-native` (the long `matrix_w100/w128`
and `random_rust_equals_interp` suites included) and the new `carc-schedule` `dead`/`fwd` tests;
`cargo fmt --all --check` and `cargo clippy --workspace --exclude carc-passes --exclude carc-ast
--exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` are clean.

## 5b. Triggers and clocked dispatch on C906 (lane v8-c906)

Measured on C906 memcpy x300 (generated build of meas/v25c, frame pointers, `perf record`): the clock network
has 773 trigger terms. 411 are the root clock (already one sample, `let tN = t0`), 67 are resets and real
gates, **295 are singleton `Pos` terms on one-bit copies of the clock reached through *bits***: a gate cell
(`assign clk_out = clk_in`) drives an element of an unpacked array of vectors (`ie_wr_clk[i][j]`), a
replication `{32{kids_regs_clk[g]}}` fans a clock out, a flop's `.clk` takes one bit. The whole-variable
`alias` of `stat.rs` and `fwd` do not see a bit copy, so each was its own trigger sample and its own clocked
group: 321 groups for 3,573 clocked units, `static_eval` 12.0% of the cycles (sampling 3.8%, the `moved =`
round check 1.1%, group flags and the `fw` masks 1.8%, std helpers 3.6%), about 9 cycles per distinct
trigger on each of the 540 k evaluations. Verilator builds one 64-bit word `__VactTriggered[0]` from 29
`__Vtrigprevexpr_*` compares in one expression (`Vsim___024root__0.cpp`, `_eval_triggers_vec__act`) and runs
the flops of a trigger set as straight-line `_nba_sequent__TOP__N` bodies (59 functions), no per-process gate.

Built (`carc_schedule::bitfwd`, `stat.rs`): bit copies. A unit is a bit copy when it is a plain `Comb`
unit whose whole body is `dst[range] = src[k..k+n]` or `dst[range] = {n{src[k]}}` (constants and index
arithmetic aside; the footprint gives the exact ranges), the destination is plain two-state storage
(no port, `public`, `forceable`, initialiser) and **no other unit writes any bit of the range** (event-driven
code and forces included). Then at every sampling point the destination bit equals the source bit (the copy
has run on the settled source: the same argument as `fwd`), so a `Pos`/`Neg` trigger on the destination
samples the end of the chain instead (accepted only when the end is a one-bit variable and every variable of
the chain is two-state). 116 k bits of C906 are such copies; 328 triggers move; the clocked groups with
equal triggers merge by the existing `mgroups` rule: **321 groups -> 18**, 773 trigger terms -> 21 distinct.
A copy whose destination nothing reads any more (no static reader that stays, no trigger, no event-driven
use, every writer a bit copy) leaves the schedule, chains included (339 units on C906; the other copies
feed data logic). Switch `CARC_NO_BIT_COPIES=1`; logs `CARC_TRIG_LOG=1` (`BITALIAS`, `BITCOPY`),
`CARC_BITCOPY_LOG=1` (why each unit was refused), `CARC_BITCOPY_VARS=n,..`.
Test: `static_path.rs::clock_bit_copies_share_the_root_trigger` (`sv/bit_copy_clock.sv`; array-of-vector gate
cell, replication, bit of a bit, and a true `clk & en` gate that must stay its own group; 11 groups without
the switch, at most 4 with, output equal to the interpreter both ways).

Built (`stat.rs`): array queues committed in the writer's own dispatch arm. 625 array targets of C906 (the
SRAM models) were committed in `ccm`, a second `rn`-driven pass with its own indirect `match`: 26% of the
branch mispredicts and 10.7% of the cycles after the trigger change. An array with one writer unit that is
also the only *clocked* reader of it, not written by event-driven code, drains its queue right after the
unit in the `crun` arm (the queue still holds the writes until the unit returns, so its own reads see the old
contents; no other clocked unit runs between the arm and the old pass, and comb logic runs after both; the
marks the commit sets are only consumed after the run phase). `crun` leaves an `rn` bit only for the units
that still have a second-pass commit (`bit & mask`). `ccm` fell from 10.7% to 1.4% of the cycles. Switch
`CARC_NO_INLINE_ARR=1`. Test: `static_path.rs::array_commit_moves_into_the_writers_arm_when_nothing_else_reads_it`
(`sv/array_inline_commit.sv`: RAM read in the writing unit, an array a second clocked unit reads, an array two
units write; equal to the interpreter, drains in `ccm` fewer with than without).

Dispatch data (`CARC_PROF_UNITS=1` counts every dispatch bit; C906 memcpy, 135 k posedges): 429 clocked
units run per posedge of 3,573; 2,520 units run on under 1% of the posedges (2.2 runs per posedge), 56 on
1-10%, 660 on 10-50% (170 per posedge), 254 on 50-90% (171), 82 on at least 90% (84). Groups: the two big
ones run 279 and 107. So the gating is worth it for the cold 2,520 and the hot ~1,000 pay the dispatch.

Built (`stat.rs`, an existing knob turned on): clusters of consecutive clocked units. `CARC_CLCLK=<n>` (default
was 1) lets up to n consecutive units of one group that run on the same terms (all skippable, or all
always) share one `cm` bit: `crun` runs the cluster when any member is dirty, `ccm` commits all their
targets. Exact for the reason skipping is: a skippable unit with nothing changed in its reads and a single
writer for each of its targets recomputes what it stored last time. The fire data above says why it pays on
C906: 429 arms per posedge dispatched through one `match` whose target is the mispredicted indirect jump;
four units per arm cut the branch misses from 91 M to 44 M. Sweep of n (as-shipped builds, best of 5-6
interleaved rounds, G cycles; the box was shared, so only same-run comparisons count):

| n | C906 memcpy x300 | E902 cmark x1 | EL2 dhry x100 | E906 cmark x2 |
|---|---|---|---|---|
| 1 | 9.92 | 4.996 | 3.096 | 16.90 |
| 2 | 8.04 | 4.788 | 3.142 | - |
| 4 | **6.22** | 4.753 | 3.071 | **15.16** |
| 8 | 6.39 | **4.704** | 3.017 | 15.35 |
| 16 | 6.60 | 4.791 | **2.948** | 16.17 |

Default 4. Instructions fall too (C906 11.88 -> 11.52 G, E902 13.55 -> 13.34 G). `CARC_CLCLK=1` restores a
bit per unit. Test: `static_path.rs::clocked_units_of_a_group_share_a_dispatch_bit` (`sv/clk_cluster.sv`,
equal to the interpreter, an arm runs several units; with `CARC_CLCLK=1` in a child process none does).

Results, as-shipped builds (no frame pointers), `perf stat` pinned to one CPU, 6-7 interleaved rounds,
stdout identical between base and new in every row (the `$finish` line differs from Verilator's only in the
source path). Cycles are G, min-max over the rounds; instructions G. The box carried a regress and crate
tests during these runs, so only the interleaved ratios mean something.

| run | base (meas/v25c) | new | Verilator default | Verilator -O3 |
|---|---|---|---|---|
| C906 memcpy x300 | 12.03-12.80 / 16.15 | **6.03-6.37 / 11.52** | 6.81-7.68 / 14.32 | 14.95-15.48 / 13.46 |
| E902 cmark x1 | 5.08-5.49 / 13.87 | 4.68-4.81 / 13.34 | 5.79-6.04 / 16.26 | 5.48-5.89 / 16.19 |
| EL2 dhry x100 | 3.26-3.45 / 9.41 | 3.06-3.21 / 9.35 | 1.59-1.83 / 4.30 | 2.04-2.32 / 4.33 |
| E906 cmark x2 | 19.51-20.70 / 39.54 | 14.97-15.51 / 37.58 | 16.89-18.73 / 42.46 | - |

C906 is now 0.88x of Verilator's default build (was 1.73x slower) and 0.40x of -O3; E902 0.81x, E906 0.89x;
EL2 stays 1.9x slower (the wide-value and out-of-line-unit lane's area). C906 steps (frame-pointer builds of
one binary, before the clusters): base 16.45 G instructions, trigger change 12.65 G, + dead copies 12.64 G,
+ inline array commit 12.16 G; cycles 12.5-13.8 -> 10.7 -> 10.2 -> 8.7-9.1 -> (clusters) 6.2. Branch misses
119 M -> 77 M -> 44 M (Verilator 31-33 M), L1d misses 272 M -> 257 M (Verilator 158-161 M). Before the
clusters, what was left on C906 (cycles): unit bodies 27.5%, comb clusters (`dc` wrapper) 22.7%, `crun` 20.4%
(the dispatch loop, the wrapper compares and the inline commits), `dw` 3.1%, `static_eval` 1.7%, `ccm` 1.4%;
mispredicts: unit bodies 43% (write-enable branches, the bounds test of the array index), `crun` 22%,
runtime `track.rs` 8.6%, `dc` 7.3%.
Full runs at the RTLMeter iteration counts (final binaries, stdout identical to Verilator's reference):
C906 memcpy x7000 40 s, EL2 dhry x17500 90 s, E902 cmark x120 145 s, E906 cmark x48 190 s (loaded box).

Not built, with the reason: sampling the enable of a latch-based ICG instead of the gated net (C906's and the
other XuanTie gate cells are `assign clk_out = clk_in`, so every gate is a copy; the real gates left, `clk & en`,
are single triggers already); running the hot units (>= 50% of the posedges) without the dirty gate (exact, but
the dispatch jump remains and the 10-50% class would pay about 18 k extra instructions per posedge; the
clusters took the same mispredicts out more cheaply); clustering by similar read sets instead of by position; a
bit-level read forwarding for the data-bus copies (17,109 copy units are found, only 339 become dead).

## 6. Tools

`tools/skip/inst_skip.py` (instrument a generated crate), `summarize.py`, `clocknet.py`, `run.sh`,
`ab.sh` (same-stdout check and `perf stat` of several binaries), `full.sh` (default iteration count against
Verilator's reference stdout). Generator switches: `CARC_SKIP_MASKS=<file>`, `CARC_NO_DEAD`, `CARC_NO_FWD`.
