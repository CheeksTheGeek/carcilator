# Four-state: defaults, semantics, cost (lane v8-4state)

Since lane v8-lrmdef four-state is the default (`--two-state` or `--verilator-compat` select the
two-state model; see the table at the top of `divergences.md`). Everything below that says "opt-in" or
"with `--four-state`" describes the same code, now reached by default.

## Defaults that follow the LRM

| Rule | Where | Test |
|---|---|---|
| LRM 6.8: a four-state variable nothing wrote starts as X, a net with no driver as Z, a two-state variable as 0. `--x-initial 0\|fast` selects 0 as in Verilator. | `Design::x_initial` (set by `interp_run::x_initial_is_x`) is read by the interpreter, the native generator (`ty::storage`, `ty::x_init`) and the hybrid runtime (`carc-codegen-rt`). Before, native and hybrid hard-coded 0. | `v8_4state four_state_variables_start_as_x`, `x_initial_zero_keeps_verilators_default` |
| A function that never assigns its return value returns X; a function local starts as X. With `--x-initial 0` both stay X in interpreter and native alike (a `Void` local reads as `unknown_value`): recorded, not Verilator's 0. | interpreter `read_place`, native `dflt(.., true)` | same |
| LRM 9.4.2: `always @(x)` waits for a change; it does not run at time 0 without one. A change made at time 0 (`logic clk = 0; initial clk = 1;`) fires it. `--x-initial-edge` still fires every sensitivity once. Exception kept from Verilator: a process `V3Active` makes combinational (all sensitivities plain changes, no `<=`/`$display`/task/wait, every variable read before written is in the list) runs once at time 0. | `carc_ir::runs_at_time0` decides in the interpreter (`spawn`), the native kernel (`time0`) and the static level units (`stat.rs`); everything else arms like any process. Verilator master did the same in #8911 (2026-10-27); 5.053, the reference build, runs every such body once at time 0. | `change_event_*`, `combinational_always_*`, `x_initial_edge_*`, `tests/interp/change_event_time0` |
| `$display` in a function called with constant arguments is not constant-folded away. | `carc-elab` `calls_stateful` / `body_has_effects` | `side_effecting_call_with_constant_arguments_is_not_folded` |
| `--fourstate` / `--no-fourstate` (Verilator's spelling) are `--four-state`. | `carc-options` | `fourstate_is_verilators_spelling_of_four_state` |

Goldens that encoded the 5.053 time-0 fire and were changed (checked against Verilator master and
iverilog, which agree): `tests/interp/change_event_time0.out` (the `b or posedge clk2` line at time 0),
`tests/interp/clocking_sched.out` (`b=0` now precedes `cb.a`/`cb.b`, `cb.b=1`; the same change #8911
made to `t_clocking_sched*`), `tests/interp/event_partselect_bounds.out` (133 to 122: two of the
three time-0 runs were not changes), native `parity waiter_first_change` (no `0 x=1` line), and
`hier triggers_on_wide_values_are_static` (the net no longer starts moving at the settle).

Known difference that stays: a net a continuous assignment moves during the time-0 settle
(`wire w = f(v)`, 0 to a value) is a change for native when the variable has two or more trigger
terms (Verilator keeps `__Vtrigprevexpr` from before the settle, `stat.rs` `trig_pre`) and not for the
interpreter, which arms after the settle; Verilator master and iverilog fire it. The interpreter fires
no settle edges (`divergences.md`).

## Cost: unknown planes proved zero (`carc_analyze::xfree`)

Upstream Verilator 7193 splits every four-state value into two two-state values and pays about 2x
over its own two-state code on known data (`/mnt/bulk/carc-scratch-ia/vlt4s-report.md`). Carcilator's
dynamic four-state path paid about 10x, because a four-state design never took the static
partition: `fast::nat_width` and every emitter in `fast.rs`/`stat.rs` are two-state (a four-state
variable is "not native"), so each process ran on the event kernel over `BitVec` cells
(`static_evals=0`, one activation per process per cycle).

`xfree::analyze` proves that **no bit of the whole design can be X or Z**. The driver
(`interp_run::elaborate`) then elaborates the design again as a two-state one, which the static
partition and the typed emitter handle at their usual speed. The proof is deliberately small
(see the module doc for the argument):

* only operations that map known operands to a known result: no `**`, no division unless the divisor
  is a non-zero constant, constant in-range bit selects only, no `inside`, reals, strings, calls,
  DPI, classes, arrays, structs, nets, ports, tasks, continuous assignments, `final`;
* no literal with an X/Z bit;
* the initial X of a four-state variable that is read must be dead: a blocking whole write
  dominates every read in each reading process (R_A), or exactly one `initial` can run at time 0
  before waiting and writes the variable in its straight-line prefix (R_B);
* a `negedge`/change term needs a declaration initialiser on a four-state variable (`X -> 0` is a
  negedge only in four-state); `posedge` agrees in both.

Not applied with waves, VPI, coverage, `--public`, `--x-initial`; `CARC_XFREE=0` turns it off for A/B
runs and `CARC_XFREE_WHY=1` prints the reason a design kept its planes.

### Measured

Synthetic micro of lane v8-vlt4s (`gen2.py`: N independent `always @(posedge clk) rK <= f(neighbours)`
registers beside an `always #5 clk = ~clk`), 50,000 cycles, native-only, min user seconds of 2 runs,
machine load 25-30 (two-state figures of one binary vary 0.95-1.5 s between runs). "Before" is the
same binary with `CARC_XFREE=0` (planes kept). Verilator 7193 `--fourstate` on the same files, same load.

| registers | Carcilator two-state | four-state before | four-state after | four-state with an X source | Verilator 7193 `--fourstate` |
|---|---|---|---|---|---|
| 192 x 32 bit | 0.95-1.5 s | 9.9 s (6.6-10x) | 1.4 s (1.0x) | 11.3 s | 0.04 s |
| 192 x 64 bit | 1.0-1.3 s | 9.9 s | 1.05 s (1.0x) | 9.5 s | 0.05 s |
| 96 x 128 bit | 0.5-0.6 s | 4.6 s | 0.57 s (1.0x) | 4.6 s | 0.12 s |

* Four-state cost relative to our own two-state: 10x before, 1.0x after, for a design the proof
  covers (the target was under 2x). The "after" binary runs the same generated code as two-state.
* Not met: "under Verilator 7193's numbers". Our two-state code on this micro is 25x slower than
  Verilator's (195 processes, 9.85M process activations in 50k cycles in both modes), so no four-state
  scheme can reach 0.04 s from here; that is the two-state scheduler's cost (lane v8-speed6), not four-state's.
* A design that can hold X keeps the planes: the same micro with one never-written register read into
  one update (`_x.sv` files) runs at the old cost (11.3 s, 9.5 s, 4.6 s).

### Why the general case is not done

A design that can hold X (any reset-driven design, any testbench with an uninitialised read) keeps
the dynamic path, about 10x its two-state cost. A static four-state path needs: two native fields per
variable, the `Q` (`carcilator_rt::native::quad`) operations in `fast.rs`'s static units (the
typed-process `Q` mode of `fast/quad.rs` reads kernel cells and writes two-state fields only), X-aware
edge sampling in `stat.rs`, the unknown plane through `sync_out`/`take_dirty`/`np` (the static/dynamic
boundary), and a guarded fast variant per unit for the known case. That is a rewrite of the two-state
assumptions of `fast.rs` (2.9k lines) and `stat.rs` (2.9k lines), which lane v8-speed6 is changing at
the same time; it was not attempted here.

## Cost of four-state by default (lane v8-lrmdef, 2026-11-09)

Same binary, `tools/bench/rtlmeter_carc.py` with `NATIVE_ONLY=1`, native-only codegen, CPUs 28-31 shared with other lanes
(machine load 25-38, so wall times are inflated; `instructions:u` is not). Default (four-state, `RTLMETER_COMPAT=0`)
against `--two-state` (`RTLMETER_COMPAT=two-state`). `CARC_XFREE_WHY=1` on both designs, default mode:
`four-state kept: more than one instance` (the X-free proof of `carc_analyze::xfree` refuses any design with more than
one instance of a module, so neither design drops its unknown planes).

| | `--two-state` | default (four-state) |
|---|---|---|
| VeeR-EL2 `default`, schedule | 16956 static units of 17772 | 2 static units of 18797 (17574 dynamic, 16936 forced dynamic) after four replans |
| VeeR-EL2 native build | 48 s | 627 s |
| VeeR-EL2 `dhry` (+iterations=17500), CPU | 38.1 s, stdout identical to Verilator's | no result in 499 s (Verilator: 55 s) |
| VeeR-EL2 `dhry` +iterations=1000, `instructions:u` | 2.095e9 | 7.80e11 reached when killed at 900 s with no output (at least 372x), never printed `Iterations:` |
| OpenTitan `default` schedule | 176082 static units, 16 of 208645 dynamic | 2 static units, 218891 of 228275 dynamic (28 forced dynamic) |
| OpenTitan `default` native build | 317 s | 6602 s (a first attempt hit the 3000 s harness limit) |
| OpenTitan `hello`, CPU | 1.87 s, stdout identical to Verilator's (Verilator 15.5 s) | no result in 165 s (harness) nor in 600 s (Verilator 13.2 s) |
| OpenTitan `hello`, `instructions:u` | 1.57e10 | 1.65e12 reached when killed at 600 s with no output (at least 105x) |

The four-state VeeR-EL2 run does not print its first `$display` in 120 s (`+iterations=1`), where two-state prints it at once, so
the slowdown is not only the dynamic path's per-cycle cost: the model is either extremely slow from the first cycle or
stalls on an X it should not hold (VeeR is written for four-state simulators). Not diagnosed here; this is the first thing
the follow-up four-state cost lane has to look at, together with the generator reasons printed in `native.build.log`
(`variable ... is not a native field (cause: four-state, N bits, not in the two-plane set)`, `four-state value in the static path`).

## Speculative two-state (lane v8-xspec1, slice 1)

`CARC_NO_XSPEC=1` (generation time) restores the scheme above; everything below is on by default.

**Representation.** A four-state variable of at most 64 bits that only static units and kernel-side code reach
keeps the packed two-plane field (`fast::nat_width`: value plane in the low half, unknown plane above, so
a value compare, the dirty marks, `ip`/`np` shadows and NBA shadows see both planes). What changed: event-driven
code now reads and writes such a field through `bvq`/`ubq` (`body.rs` `nat_bv`/`nat_ub`, `design.rs`/`hier.rs`
waits and initialisers) and the static side tells the waiters its four-state value (`notify_call`), so a
testbench variable (`clk`, `rst`, anything an `initial` writes or `$display` reads) no longer removes the variable
from the native set, and a unit that cannot be emitted no longer demotes the variables it touches. Unpacked arrays
of four-state elements of at most 64 bits are packed the same way (`ArrInfo::qw`), but only when no event-driven
code touches the array and only with the four-state body.

**Dual bodies.** A static unit that the two-state emitter refuses for four-state values is emitted twice:
the four-state body (`Q` operations, as before; now also partial stores of a variable and of array elements) and a fast
body (`Fast` with `xfast()`: four-state values are plain integers, a two-plane field is read through its value
plane and written with a zero unknown plane). The entry `u<d>_<u>` tests `(s.v<N> >> w) != 0` for each two-plane
variable the unit reads (a comb unit's first-written variables excluded) and calls `_s` or `_f` (`stat.rs dual_unit`).
Units with an X-birth site have no fast body (`CARC_NATIVE_LOG` prints `has no fast body: <reason>`): an X/Z constant
outside a case label, division or modulo by anything but a non-zero constant, `**`, a select that cannot be shown to lie
inside the value (an unsigned index of `n` bits over a value of at least `2^n - 1 + w` bits is proved), a call, a
four-state local, a system function with a four-state result, any access to a four-state array. Because there is no
guard inside a body, no deopt has to undo a store: the choice is made before the body runs.

**Edges.** `posedge`/`negedge` of a whole two-plane variable sample its four-state bit 0 (0, 1, X, Z as 0..3) and use
LRM table 9-2 (`stat.rs q4_edge`); a select of a two-plane variable as an edge source still removes the variable.

**Tests.** `crates/carc-codegen-native/tests/xspec.rs`: one reducer per row of the lane brief (X before reset, never-reset
register, partly written memory, byte lanes, division by zero, out-of-range index, Z net, casex with X, wide X, X through
a comb loop, edges through X/Z): native equals the interpreter with initial X, and the static/dynamic unit counts are
no worse than `--two-state`'s. Open reducers: `out_of_range_index` (array written by an `initial`) and `wide_x` (65+ bits).

**Not done (slice 2).** Four-state variables wider than 64 bits and arrays touched by event-driven code are not
native (VeeR-EL2: about 4 500 of 17 700 units stay on the event kernel, 1 380 of them over values wider than 128 bits);
they need wide four-state operations in the four-state body (the `Q` type stops at 128 bits) and `bvq`-style element
access in `body.rs`. Fast bodies for array readers need a per-word guard with an undo of blocking stores. Calls and
four-state locals need a callee analysis before they get a fast body. Build time is not at 1.3x (see the table below).

### Measured (lane v8-xspec1, 2026-11-09; native-only, CPUs 16-27 shared, load noisy)

Built from the lane tip, `tools/bench/rtlmeter_carc.py`; build "user" is CPU seconds. `instructions:u` (min of 3) was not
taken: the four-state runs did not finish in a useful time, so the CPU seconds of one run stand in.

| design / test | `--two-state` | four-state default | ratio |
|---|---|---|---|
| XuanTie-E902 `cmark` build (user) | 36 s (wall 20 s) | 293 s (wall 135 s) | 8x (6.7x wall) |
| XuanTie-E902 `cmark` run, CPU | 130 s | not finished after 1270 s (killed) | > 9.8x |
| Vortex `sane` build (user) | 730 s (wall 246 s) | 3952 s (wall 1135 s) | 5.4x (4.6x wall) |
| Vortex `sane` `sgemm` run, CPU | 28.6 s | timeout at 600 s | > 21x |
| VeeR-EL2 `hello` with `--x-initial 0` run, CPU | 0.03 s | 7.97 s (was 24.4 s at v8-f4perf; stdout equals Verilator's) | 270x (was 810x) |
| VeeR-EL2 `--x-initial 0` build (wall) | 32-48 s | 130 s (was 192 s) | 2.7-4x |

Targets (CPU within 1.1x, build within 1.3x) are **not met**. VeeR-EL2's first plan keeps 16 945 of 17 761 units static
(two-state: 16 956 of 17 772), the replans then settle at about 12 000 static units (the units over wider-than-64-bit
variables, arrays that event-driven code touches and element values wider than 128 bits stay on the kernel). Build
time grows because every unit over four-state values is emitted twice and the four-state body is `Q` code. The EL2 dhry,
E902 and Vortex `instructions:u` comparisons need slice 2 (wide variables, arrays touched by the testbench) before they
can finish.

## Speculative two-state, slice 2 (lane v8-xspec2)

**Wide four-state values (item 1).** A four-state variable of 65..5632 bits that only static units and
kernel-side code reach is a native two-plane field `[u64; 2K]` (`K = ceil(width / 64)`): the `K` limbs of the
value plane, then the `K` limbs of the unknown plane, both masked to the width (`fast::qf_phys`; up to 64 bits the
packed integer of slice 1 stays). The fast body reads the value limbs in place (`w_get` on `&s.v<N>[..K]`, no copy
for a select) and a store writes the value limbs and zeroes the unknown limbs of the written bits; the may-X test
of the unit prologue is `s.v<N>[K..].iter().any(|x| *x != 0)` (`fast::qf_unk_test`). The four-state body holds a
four-state value of more than 128 bits as a `BitVec` and computes it with the `ops::*` calls the event-driven
emitter uses (`quad.rs emit_op_wq`; a `Q` or a wide two-state operand enters through `bv_known`/`to_bv`, a narrow
result leaves through `Q::from_bv`); reads of a select go through `qsel_wide` (only the limbs the select covers),
stores through `stq_wide`/`stq_q`. Event-driven code reaches such a field through `bvq_wide`/`ubq_wide`
(`fast::qf_bv`/`qf_ub` replace the six `bvq`/`ubq` sites of slice 1; the fast "put into a wide field" store of
`body.rs` is skipped for two-plane fields, which was a real bug: a testbench `tbw[10] = 1'bx` lost its X). Edge
triggers on a whole wide field are refused (the variable leaves the native set). Lvalue concatenations over two-plane
variables are stored part by part from the value's `BitVec` (`store_concat_q`; 91 of the VeeR-EL2 units that had
no four-state body were of this shape). `CARC_NO_QWIDE=1` (generation time) restores the 64-bit limit.

**Event-driven access to two-plane arrays (item 2).** `body.rs` reads and writes the elements of a two-plane array with
`bvq`/`ubq` (element read, bit select, store core, whole-array `natv`/`nats`, `$writemem`), the waiters are told
four-state `BitVec`s (`term_nelem_big`, `arr_sync` `notify_elem_big`), and `quad_native_set` no longer excludes arrays
the testbench touches (`CARC_NO_QARR_EVENTS=1` restores that); a shape the general emitter cannot express still
replans the array out through `NATARR`. A net with one writer that runs on the event kernel is a two-plane field too
(its plain store is the resolution; `CARC_NO_QNET_DYN=1` keeps such nets in the kernel): VeeR-EL2 went from 115 to 107
rejected candidates for that rule and 533 to 86 dynamic units together with the concatenation stores.

**Not done.** Item 3 (fast bodies for array readers: a per-array may-X flag with a rescan after a four-state store, bodies
that read an element of a two-plane array still have only the four-state body); item 4 (build time) beyond a measurement:
the four-state bodies are 8.9 MB of the 26.5 MB generated for VeeR-EL2 (two-state: 12.0 MB) and cost about 4x the CPU per
byte of the rest; calling `Q::un`/`Q::bin` out of line (`CARC_Q_OUTLINE=1`) saves 6 % of rustc CPU and doubles the
instructions of the bodies that run, so it is off; item 5 (calls: 55 of the 86 remaining dynamic units of VeeR-EL2 call a
function with four-state arguments, the PMP checks; the four-state body would need functions with `Q` parameters and locals).
`CARC_XSPEC_STATS=1` (generation time) counts the runs of every dual unit's fast and four-state body
(`CARC_RT_STATS=1` prints the top 40): on VeeR-EL2 dhry the four-state bodies are 20 % of the entries of the most
four-state-heavy units, and those units read a variable that stays X or Z (`--x-initial 0` leaves undriven nets Z).

### Measured (lane v8-xspec2, 2026-11-09; native-only, CPUs 16-27 shared with other lanes and with this lane's own test runs)

`tools/bench/rtlmeter_carc.py`, final commit; build "user" is CPU seconds. `instructions:u` is the min of 3 interleaved
runs (identical to 6 digits). Four-state = LRM defaults (initial X) except VeeR-EL2, which is `--x-initial 0` as in slice 1.

| design / test | `--two-state` | four-state | ratio |
|---|---|---|---|
| VeeR-EL2 static units (first plan / last plan) | 16956 of 17772 / same | 16945 of 17761 / 16872 (78 dynamic: 55 call a function with four-state arguments) | slice 1: 16945 / about 12000 |
| VeeR-EL2 `--x-initial 0` build, wall / user | 29 s / 69 s | 153 s / 348 s (slice 1: 130 s wall) | 5.3x / 5.0x |
| VeeR-EL2 dhry `+iterations=100`, `instructions:u` | 3.53e9 | 5.90e10 (the same run was 2.1e11 at the start of this lane) | 16.7x |
| VeeR-EL2 dhry +iterations=17500, CPU | 34.7 s | not finished in 600 s | > 17x |
| XuanTie-E902 `cmark` build, wall / user | 16.6 s / 32.2 s | 98 s / 243 s (slice 1: 135 s / 293 s) | 5.9x / 7.5x |
| XuanTie-E902 `cmark` run | 165.7 s | not finished in 1673 s | > 10x |
| Vortex `sane` build, wall / user | 177 s / 535 s | 2431 s / 8654 s | 13.7x / 16x |
| Vortex `sane` sgemm run, CPU | 23.4 s | not finished in 600 s | > 25x |
| OpenTitan `hello` | NOT RUN (the four-state build alone took 6602 s in lane v8-lrmdef) | NOT RUN | |

Targets (CPU within 1.1x, build within 1.3x) are **not met**. What moved: wide four-state values, testbench-touched memories,
part-select level terms, lvalue concatenations, `$display` of four-state values and nets with an event-driven writer no
longer send their units to the event kernel (VeeR-EL2 dynamic units 533 to 78, dhry instructions 3.6x down). What is left:

* VeeR-EL2: 55 units call functions with four-state arguments (the PMP checks); the remaining 36 activations per cycle
  (672 000 per 18 000 cycles, two-state: 40 000) and the four-state bodies of units that read a variable that stays X or Z
  explain the 17x. Calls need functions with `Q` parameters and locals (not started).
* E902: the first plan keeps 13502 of 14810 units static, then replans (a unit cannot be emitted, a variable is written by both
  dynamic and static code, an edge on a four-state variable in a split unit) remove arrays and 80/320/960/2560-bit
  variables one cascade at a time and end at 5824 static units. Not diagnosed further.
* Vortex: the hierarchical design is mostly dynamic (1661 of 252958 units static; the schedule marks 127 000 units
  `ReadsDynamic` and 123 000 `FeedsDynamic` from a handful of roots: 128 `SideEffectsInComb`, one DPI unit), so four-state
  values never reach the static path; the build user time (8654 s against 3952 s in slice 1) was taken while this lane's
  regress and test runs shared the CPUs and has not been repeated alone.

## Speculative two-state, slice 3 (lane v8-xspec3)

### Phase A: attribution (CARC_XSPEC_STATS=2, generation time; `CARC_RT_STATS=1` prints it at exit)

`XSU` (unit table, build log), `XSN` (units with no fast body and why), `XSVAR` / `XSRUN` / `XSNOFAST` (per variable instance:
observations with a zero / non-zero unknown plane and zero-to-unknown transitions; per unit: runs by the set of variables that
sent it to the four-state body). Class (a) = unknown whenever observed, (b) = unknown only before a first known value,
(c) = unknown again after a known value.

**EL2 dhry `+iterations=100`, `--x-initial 0`, 281.5 M fast-body entries of dual units, 1.87 M four-state-body entries (0.66 %):**
all 1 874 883 four-state runs involve class (c) variables only (252 variable instances; (a) and (b): none observed;
12 189 instances never unknown). The top units read DCCM bank data (`dccm_bank_dout/ecc`, `dccm_rdata_*_m`, 700 to 2 900
known-to-unknown transitions each) and the I-cache write-back words (`wb_packeddout_pre`). So constant-X folding (class a) has
nothing to fold on EL2 and was not built. Default (`--x-initial` X): the core does not reach dhry (X pessimism in reset, lane
v8-xchain's area), the run never ends, no table.
The four-state bodies of dual units are not the cost. Units with *no* fast body ran 21.2 M entries: 18.0 M "four-state array in the
fast body" (PMP config arrays, 3 and 16 elements), 3.0 M "part select that may lie outside" (I-cache 142-bit words), 0.16 M "select
of a variable that may lie outside". Activations: 1 484 801 vs 101 369 with `--two-state` (14.6x; 81 kernel threads vs 8; 78 dynamic
units, 57 of them calls with four-state arguments), static evaluations 253 398 vs 106 412. Instructions:u 5.89e10 vs 3.5e9.
Giving the PMP array readers a fast body (below) did not move instructions (5.99e10): those bodies were narrow `Q` code; the cost
sits in `BitVec` code (from_planes, resize, set_slice, SmallVec alloc/free: about 40 % of self time) of wide four-state bodies, the
kernel threads of the 78 dynamic units and the boundary notifications.

**Vortex `sane` (A2).** 250 399 of 252 958 units were dynamic. Cause: `plan_with` built the schedule's `opaque` set from
`nat_width`, which reads the set of native two-plane variables made *after* the schedule (empty on the first plan), so every
four-state variable was opaque to the schedule. The 129 `SideEffectsInComb` units (fpnew `local_operands` / `final_exp`: functions
with `$fatal` on a default arm no enum value reaches) are dynamic in both models; in two-state their readers cross the boundary through the
native fields, in four-state the boundary was closed, so `ReadsDynamic` / `FeedsDynamic` spread over the glitchy 58-unit fpnew loops and
everything behind them. Reproducer: `tests/sv/xspec_preset.sv` (0 static / 6 dynamic before, equal to two-state after).

**E902 (A3).** First plan 13 502 static; the emitter then refuses units on 55 variables and the replans force 7 359 units dynamic
(5 824 static at the end). Classes by failing units: arrays of four-state *nets* (`data_in_2d` 32-bit x2560, `prio_in_2d` 16-bit
x1360, `*_sel_id_vec.data_in_2d` 12-bit x960, 4-bit x320), wide *nets driven in parts by 80 `assign v[i] = ..` units* (80, 320, 960,
2560 bits; `kid_arb_int_all_vec`, `busif_kid_sel`, `id_vec`, `kid_busif_rdata_vec`), small part-driven nets (pmp_csr_sel 20 writer
units, user_write_en 32 bits, gpio 8), arrays of 80-bit elements (`*_2d_rev`, 5 184 units). All rejected by `net_writers_ok`
(one writer unit) or by `MAX_QUAD` for array elements.

### Changes

1. **Preset** (`stat.rs plan_with`): the set of two-plane variables that do not depend on the schedule is installed before the schedule
   (`quad_native_set(.., None, ..)`; the post-schedule set is a superset). `CARC_NO_QUAD_PRESET=1` restores the old order.
2. **Nets driven in disjoint parts, arrays of nets** are two-plane fields when every writer drives exact, non-overlapping bits of the
   net (LRM 6.5: a bit with one driver takes its value; undriven bits start as Z; array of nets starts as Z). `CARC_NO_QNET_PARTS=1`.
3. **Fast bodies for readers of small four-state arrays** (<= 64 elements, constant indexes, no stores): the entry scans the array's
   unknown planes (`xarr_unk_test`); a known constant of the fast body is a constant index (it was not: every generate-indexed
   array read lost its fast body).
4. Census: `CARC_NATIVE_LOG` prints `two-plane rejected <var>: <kind>, <n> writer units`.

Reducers (`tests/xspec.rs`, native equals interpreter, static count >= `--two-state`): `testbench_written_variable_does_not_demote_its_readers`,
`nets_driven_in_parts_and_arrays_of_nets`, `units_reading_small_four_state_arrays_take_the_fast_body`,
`generate_indexed_reads_of_array_ports_take_the_fast_body`.

### Measured
Native-only, CPUs 16-23 shared with this lane's own gates (wall times inflated), `--two-state` beside. EL2 is `--x-initial 0`.

| design / test | `--two-state` | four-state before (xspec2) | four-state now |
|---|---|---|---|
| EL2 static units (last plan) | 16956 of 17772 | 16872 of 17761 | 16872 of 17761 |
| EL2 dhry +iterations=100 instructions:u | 3.53e9 | 5.90e10 (16.7x) | 5.99e10 (17.0x) |
| EL2 build wall / user | 26.6 s / 48 s | 153 s / 348 s | 115 s / 327 s |
| EL2 dhry +iterations=17500 | 35.5 s | not finished | NOT RUN (17x, not within 3x) |
| E902 static units (last plan) | 12818 of 13782 | 5824 of 14810 | 6788 of 14810 |
| E902 cmark run CPU | 110 s | not finished in 1673 s | 1426 s, output = Verilator's (13x) |
| E902 build wall / user | 28 s / 45 s | 98 s / 243 s | 105 s / 216 s (3.7x / 4.8x) |
| Vortex sane static units (first plan) | 242205 of 243234 | 1661 of 252958 | 251929 of 252958 (final 238685) |
| Vortex build wall / user | 184 s / 553 s | 2431 s / 8654 s | 2026 s / 4893 s (11x / 8.9x) |
| Vortex sgemm run | 24.1 s | not finished in 600 s | not finished in 600 s |

### Not done
Arrays of four-state elements wider than 64 bits (E902 `*_2d_rev`, 5 184 units: now the first failing class), calls with four-state
arguments (57 EL2 units, run on the kernel: the biggest remaining EL2 cost), selects whose index cannot be proved in range (3.0 M
entries), nets driven by dynamic code and several drivers. Targets (CPU <= 1.1x, build <= 1.3x) are not met on any of the three designs.

## Speculative two-state, slice 4 (lane v8-xspec4)

Target of the lane: VeeR-EL2 dhry within 1.3x of `--two-state`, stdout identical to Verilator. **Not met**: instructions 2.4x,
CPU 2.8x (slice 3: 17x / 17x), and Verilator is still 1.9x faster than the four-state model. What follows is what moved, and where
the rest sits.

### Phase A: why 14.6x activations and 2.4x static evaluations (slice-3 build, `CARC_RT_STATS`, `CARC_RT_THDUMP`)

All of it was 78 units on the event kernel, and the boundary they create. Two-state has 3 dynamic units (and 8 threads), four-state had 78
(81 threads). Per time step a kernel thread that writes something the static side reads costs one more static evaluation, and every
evaluation costs the whole dirty walk (about 1 000 unit entries, 33 000 instructions two-state), so the units multiplied everything:

| dynamic units | what | why it was dynamic | activations / 20 iterations |
|---|---|---|---|
| 57 | PMP `region_perm_check`, `pmp_chan_err`, 2 bitflip, `num_valids`, `CmdPtr*` | a call with four-state arguments | 12 989 each (60 % of all) |
| 13 | testbench `axi_slv` `output reg` nets (`ifu_axi_arready`, ..) and their readers | the net has two writers (an `initial` and an `always` writing the reg behind the port) | 23 306 |
| 2 | `u0_48`, `u0_49` testbench `always` blocks with an event control inside | a split unit (static prefix, event-driven continuation) cannot wait on or store a four-state variable | 21 807 / 28 347 |
| 2 | I-cache RAM models `ic_bank_sb_way_data` | array of 142-bit four-state elements | 23 306 each |

Notifications of unknown-plane changes that do not change the value were not a cost (`notifies` 1.57 M came from the threads above).
The cost per static evaluation itself is the second finding: with the same schedule and the same evaluations four-state still costs
5x per evaluation (`CARC_PROF_CL`: 9.9 M cluster runs against 8.4 M, 1 950 against 420 instructions per run). The rest of this section is
what was done about both.

### Changes

1. **Functions and tasks with four-state arguments, results and locals** (item B). `ensure_func` makes two variants of a function over
   four-state values: the four-state one (`Q` parameters and results, `Q` locals starting as X, partial stores with `set_slice`,
   output arguments stored through `store_q_place`; `QFN` bit of the function number) and the fast one (plain integers, `XFN`). The fast
   variant is usable when no read of a local can see the initial X, which `fast/defn.rs` proves by a must-analysis over the blocks (bits
   of each local assigned on every path; a `case` whose constant items name every value of its selector has no default edge on
   known inputs, `unique case ({lock, execute}) .. default: ;`). The callee records its own X-births (`FuncOut::xbirth`), every
   caller inherits them. 57 call units became static; EL2: 78 dynamic units to 3.
2. **A net whose only writers are procedural** (`output reg` behind a port: any number of processes write the one variable) is one driver
   and a two-plane field starting as that variable (X), not as an undriven net (Z) (`PROC_NETS`; the reducer caught a Z start).
3. **Split units over four-state variables.** Event terms on two-plane variables (`term_cell`/`term_bits` over the four-state value),
   the re-arm of a split unit samples the four-state edge state (`q4_edge`), and the continuation is a typed process that stores
   two-plane fields itself (`store_qf_proc`: planes, waiters, `np`, dirty list; non-blocking stores by closure).
4. **Arrays of four-state elements wider than 64 bits** are native two-plane arrays of `[u64; 2K]` elements (four-state body: element
   reads through `bvq_wide`/`qsel_wide`/`q_wide`, stores through `stq_wide`, non-blocking stores queued as (position, element, mask)
   over both planes with `qa_put`/`qa_mask`). Only when no event-driven code touches the array and no fast body (a reader of a wide array
   has the four-state body only). `CARC_NO_QWIDE_ARR=1` restores the old limit. (The E902 `*_2d_rev` class, 80-bit elements.)
5. **Fast bodies for units that store into four-state arrays** (601 EL2 units): the value plane and a zero unknown plane.
6. **A fast body leaves for the four-state body** (item C, `Fast::bail`): a select, an array index or a division that would create X
   is tested at run time and the body calls `<unit>_s` and returns, for a combinational unit the four-state body can redo from its
   start (`unit_redoable`: blocking stores to variables, no call or system task, and every variable it both stores and reads is stored,
   in the bits read, before the read on every path, `defn::vars_stored_before_read`). The check is one comparison per select.
   `CARC_NO_XBAIL=1` refuses these units a fast body as before.
7. **Cluster fast path.** The dual units of a cluster (no unit with only a four-state body, none that can leave its fast body) are tested
   once: the unknown planes of the variables the cluster reads from outside (minus those an earlier unit assigns on every path) are
   ORed and compared with zero, and the fast bodies run in sequence without their own tests (`if (..) != 0 { u0_a(s); ..; } else {
   u0_a_f(s); .. }` around the steps of `dc<N>`). `CARC_NO_XCLUSTER=1`. Unknown-plane tests are branch-free ORs now (array: `fold`, which
   vectorises; `any` was a compare and a branch per element). Dual wrappers and small fast bodies are `#[inline(always)]`, the four-state body is
   `#[inline(never)]` (the old inlined slow path gave every entry a six-register prologue): -42 % CPU, same instructions
   (`CARC_NO_XINLINE=1`).
8. **BitVec**: 5 inline limbs (320 bits, was 2): the 142- and 284-bit words of the I-cache no longer allocate; `zero`/`from_planes`
   without the generic `from_elem`.
9. Tooling: `CARC_XSPEC_STATS` counts the entries of every unit (also in a two-state design) and prints the totals; the harness
   `ONLY_BUILD=1` builds without the reference run.

Reducers (`tests/xspec.rs`; native equals the interpreter, and the static-unit count is checked against the two-state harness where
that is meaningful, else absolutely): `functions_with_four_state_arguments_and_locals_are_static`,
`net_written_by_several_processes_through_an_output_reg`, `units_storing_into_four_state_arrays_take_the_fast_body`,
`fast_body_leaves_for_the_four_state_body_when_an_operation_creates_x` (goldens from LRM 11.5.1, 7.4.6, 11.4.2),
`split_unit_waiting_on_and_storing_four_state_variables`, `arrays_of_four_state_elements_wider_than_64_bits_are_native`,
`a_cluster_of_dual_units_tests_its_outside_inputs_once`. The harness' "two-state" run is not `--two-state` (four-state variables stay
four-state in it), so its counts prove little; the new reducers assert absolute counts too.

### Measured (native-only, `--x-initial 0`, CPUs 16-23, other lanes' load on the host; EL2 `+iterations=100` `instructions:u`)

| step | instructions:u | static evals | dynamic units |
|---|---|---|---|
| slice 3 (6666363d) | 5.99e10 | 253 398 | 78 |
| calls (B), reg nets | 4.43e10 | 217 647 | 12 |
| + BitVec 4 limbs | 3.89e10 | | |
| + split units, redo analysis | 1.81e10 | 168 468 | 5 |
| + wide arrays | 1.72e10 | **106 412 (= two-state)** | **3 (= two-state)** |
| + redo per bit | 1.28e10 | | |
| + branch-free tests | 1.05e10 | | |
| + cluster fast path, BitVec 5 limbs | **8.7e9** (`--two-state`: 3.53e9, 2.5x) | 106 412 | 3 |

| design / test | `--two-state` | four-state before (slice 3) | four-state now | Verilator 5.053 |
|---|---|---|---|---|
| EL2 dhry full (`+iterations=17500`), CPU | 34.7 s | not finished (17x) | **96.2 s (2.8x)** | 49.5 s |
| EL2 dhry full, instructions:u | 3.89e11 | | 9.49e11 (2.4x) | 4.98e11 |
| EL2 stdout vs Verilator | identical | | identical | |
| EL2 dhry +iterations=100, instructions:u | 3.53e9 | 5.99e10 | 8.7e9 | |
| EL2 build wall / user | 27 s / 48 s | 115 s / 327 s | 120 s / 241 s | |
| E902 cmark CPU | 131 s | 1426 s | 647 s (4.9x), stdout identical | 209-229 s |
| E902 build wall / user | 33 s / 59 s | 105 s / 216 s | 111 s / 279 s | |

Where the 2.4x sits (EL2, same schedule and the same 106 412 evaluations as two-state, `perf record -e instructions:u`): the dirty-chunk
functions `dc<N>` 54 %, `BitVec` code of the wide four-state slow bodies 18 % (the I-cache words, `ops::*`/`from_planes`/`sel`/`set_slice`;
they run when an input has unknown bits, 1.9 M entries per 100 iterations), the rest kernel and runtime. Two-state fuses 14 395 of
14 476 units into their cluster with 2 868 variables as locals (`FUSE steps` log); the four-state cluster fast path does not fuse (the
dual units are calls to inlined bodies, every intermediate value goes through the state struct): worth about 1.2x in two-state (`CARC_NO_FUSE=1`: 3.53e9 to 4.15e9), so not the
whole 2.4x. Per unit entry the four-state fast path costs about 2x the two-state one (code size: `dc` functions are 1.8 MB, two-state 0.5 MB).

### Not done

* Fusion of dual units with locals for the cluster-internal variables, and a limb-based type (`QW<K>`) instead of `BitVec` for four-state
  values wider than 128 bits (item D of the brief: only the allocation and the `from_planes`/`zero` paths were made cheaper).
* 16 EL2 units keep only a four-state body: three call a function with a select that may lie outside (`pmp_chan_err`; the callee cannot
  leave the caller's fast body), eight have an X/Z constant outside a case label, two read-modify-write through a variable read in the
  loop before it is stored, the two RAM units read or store a wide array.
* Fast bodies that read arrays of wide elements; four-state arrays of nets with several writers; edges and selects of wide variables in event terms.
* Targets (CPU <= 1.3x, build <= 2x) are not met on EL2 (2.8x, 5x), nor on E902.

## Speculative two-state, slice 4 (lane v8-xspec5: E902 and Vortex)

Base: lane/v8-xspec3 6666363d, merged with lane/v8-xspec4 (30f6e0c7, see its slice 4 above) at the end. Brief: E902 `cmark` and Vortex `mini` sgemm within 1.3x of `--two-state`, builds within 2x.
**Not met** (numbers below); the static partition now equals `--two-state`'s on E902 (6 dynamic units against 5) and on Vortex mini (11 against 11).

### Attribution

Harness config `mini` (21 578 units; `sane` has 252 958, both reported). `CARC_XSPEC_STATS=1`, `CARC_RT_STATS=1`, `perf`
(frame-pointer rebuild of the generated crate for call graphs). Runs of `+iterations=N` on E902 are the cmark iteration count
(the harness passes 120): a run without it is the 50-second boot only, which cost one wrong profile before it was noticed.

| | before (6666363d) | now |
|---|---|---|
| Vortex mini static units, first plan -> last plan (total) | 21509 -> 16770 of 18010 (1182 dynamic, 1110 forced) | 21509 -> 21454 of 21578 (66 dynamic, 55 forced); `--two-state` 20714 -> 17177 of 17246 (11 dynamic) |
| Vortex sane static units, first -> last plan | 251929 -> 238685 of 252958 (13375 dynamic, 7378 forced) | 251929 -> 251089 of 252958 (971 dynamic); `--two-state` 242205 of 243234 |
| E902 static units, first -> last plan | 13502 -> 6788 of 14810 (6719 dynamic) | 13502 -> 13501 of 14810 (6 dynamic); `--two-state` 12818 of 13782 (5 dynamic) |

**The replan loss on Vortex (251929 -> 238685) is one cascade, not a plan-quality problem.** In the first plan 11 units are dynamic
in both models (DPI, `$fatal` in fpnew, time). Then the emitter refused 66 units (CARC_NATIVE_LOG, mini): 20 four-state `integer` loop
variables of always blocks (`per_cycle_collision`, `fill`/`scan` of `VX_scan`), 17 nets driven by several `assign fill = {N{1'b0}}`
(one per level of a prefix tree: `net_writers_ok` wants one writer), calls with four-state arguments (60), `$countones` (11) and
arrays of 512-bit elements. Each refused unit is dynamic, so its readers are `ReadsDynamic` and its feeders `FeedsDynamic`
(586 + 180 units), and every net a dynamic unit drives leaves the native fields ("nets driven by dynamic code leave the native
fields": 85 two-plane variables), which refuses the units that read them, which are replanned dynamic in the next round.

Run cost (mini sgemm, iterations 1, stats build): four-state-body entries of the top 40 units 86.6 M against 0.15 M fast-body entries,
5.5 M static evaluations, 16.2 M activations (two-state: the same count of evaluations per cycle, 18.3 M activations for the whole
run). The hot units are *persistently* X (data payloads of caches and operand collectors are never reset, so they stay X for the
whole run): the speculation "X is rare" does not hold on Vortex. `perf`: 40 % of the time is `BitVec` code of the four-state
bodies of wide (> 128 bit) values (`from_planes`, `SmallVec`, `calloc`/`free`, `extract`, `set_slice`), the rest the static
code. E902: 41 threads, 9 activations per static evaluation (two-state: 10 threads, 1.05) because 25 clocked units of the testbench
(`always @(posedge clk) .. #10; $finish`) were dynamic ("edge of a four-state variable in a split unit"); after the change below
12 threads and 2.5 activations.

### Changes (after the merge with v8-xspec4)

Both lanes built the same mechanisms from the same base; one implementation of each is kept, chosen by the E902 numbers
(xspec4 alone 647 s, xspec5 alone 624 s, merged 576 s) and by which was the more complete:

| mechanism | kept | dropped |
|---|---|---|
| arrays of four-state elements wider than 64 bits | xspec4 `[u64; 2K]` elements (`nat_array`, any width to 5632, event-driven access) | xspec5 "flat two-plane array" (the whole array one field; same E902 result, no event-driven access) |
| fast body leaves for the four-state body at an operation that would create X | xspec4 `Fast::bail` / `xguard` (combinational units whose second run is provably the same: `unit_redo_why`) | xspec5 `XBAIL` (fast body returns `false`; also clocked units, with a weaker safety test) |
| four-state locals in the four-state body | xspec4 `Root::QL`, `defn::locals_read_defined` | xspec5 `Root::Local` as `Q`, `local_written_first` |
| split units on edges of four-state variables | identical in both (merged by git) | |
| `$countones`/`$onehot`/`$isunknown` of four-state values | xspec5 (the only one) | |

What is xspec5's and stays:

1. **Entry tests cover what the fast body reads** (`XSpan`, `dual_unit`): a reader of constant elements of a long array tests those
   elements, a reader of a constant part of a wide field the limbs that cover it (21 120 E902 plan entries had no fast body:
   "array too long for the entry test"). `CARC_NO_XSPEC_PARTS=1`.
2. **Fast bodies store to small two-plane arrays** (whole element or constant bit range): the packed element takes the value with
   a zero unknown plane (E902's arrays of nets had only the four-state body).
3. **Equal-constant multi-driver nets** (`equal_const_nets`): every driver stores the same known constant -> one plain field (LRM
   28.12: equal strong known values resolve to it). `CARC_NO_QNET_CONST=1`.
4. **`$countones`, `$onehot`, `$onehot0`, `$isunknown` of four-state operands** in the four-state body (only bits that are 1 count,
   LRM 20.9; never X).
5. **Wide four-state reads and stores without `BitVec`**: a whole read of a > 128-bit field that is only copied or cut into
   constant parts stays a field expression (`lazy_wq`: `copy_from_slice`, `qsel_q`); parts of at most 128 bits of a > 64-bit field
   are read with `qsel_q` and stored with `qput_q` in place (rt test against the `BitVec` route for every offset class).
   `CARC_NO_LAZY_WQ=1`.
6. **Interval proof of dynamic indexes** (`irange`, `place_idx_safe`): signed and unsigned arithmetic, extensions, sums, products,
   masks, concatenations, packed and unpacked dimensions; units whose indexes provably stay inside keep the fast body.
7. **`sel ? a : 1'bx`** (an X or Z constant that only a `?:` arm uses): the fast body runs while the known arm is selected and
   leaves for the four-state body (`xguard`) when the X arm is.

Reducers (`crates/carc-codegen-native/tests/xspec.rs`, native equals the interpreter, static/dynamic counts no worse than
`--two-state`): `arrays_of_wide_four_state_elements_are_flat_two_plane_fields` (xspec_wide_array5.sv: now over xspec4's arrays), `four_state_locals_of_static_bodies`,
`population_counts_of_four_state_operands_count_ones_only`, `readers_of_one_element_of_a_long_array_take_the_fast_body`,
`wide_four_state_copies_and_constant_selects_build_no_bitvec`, `provable_dynamic_indexes_take_the_fast_body_and_the_others_read_x`,
`x_and_z_arms_of_conditionals_hand_over_only_when_selected`, `split_units_wait_on_edges_of_four_state_variables`; `carcilator-rt`
`limb_select_and_put_equal_the_bitvec_route`.

### Build time

E902 generated source (before the merge): 21.7 MB before, 18.7 MB (two-state 7.4 MB). Of the 18.7 MB, 7.4 MB are four-state bodies (`_s`, 13 430
units), 40 %; Vortex mini 34 MB (two-state 12.6 MB), of which 14.4 MB `_s`. Experiment (E902, same host, uncontended, all 13 430 `_s`
bodies replaced by `unreachable!()`): build 96 s wall / 175 s user -> 42 s / 77 s, so the four-state bodies are 57 % of the
build; the rest (fast bodies, entries, dual units that cannot be fused into clusters because `fuse::unit_body` wants a single
function) is still 3x the two-state build (14 s / 28 s). Emitting a four-state body only for units that cannot see X does not apply:
the closure of "may hold X" from the never-reset registers covers every unit. Sharing identical bodies needs the constant offsets
as parameters (the `*_2d_rev` writers differ only in them); not done. A separate crate at a lower optimisation level for the `_s` bodies
(the split machinery of `crates.rs` has the levels) is the next lever and is not done.

### Measured

Native-only, `tools/bench/rtlmeter_carc.py`, CPUs 24-31 shared with this lane's gate runs (Verilator's own CPU time in the same run
is the load indicator: 230 s for E902 instead of 170 s, 34 s for Vortex instead of 24.5 s).

| | `--two-state` | Verilator | four-state before (6666363d) | xspec5 alone | xspec4 alone | **merged** |
|---|---|---|---|---|---|---|
| E902 cmark CPU, s | 117 (155 at load 29) | 167-176 (211 at load 29) | 1426 | 624 | 647 (xspec4 report; its two-state 131) | **576** (same run: Verilator 224); 4.9x of 117, 2.6x of that Verilator |
| E902 static / dynamic units | 12818 / 5 of 13782 | | 6788 / 6719 of 14810 | 13501 / 6 | | 13501 / 6 of 14810 |
| E902 build wall / user, s | 14 / 28 | | 95 / 228 | 113 / 244 (contended) | | 107 / 286 (contended) |
| Vortex mini sgemm CPU, s | 27.2 (40 at load 29) | 24.5 (35 at load 29) | not finished in 900 (slice 3: `sane` not in 600) | 678 (Verilator 34 in the run) | | **668** (Verilator 29.6 in the run); 25x of 27.2, 22x of Verilator |
| Vortex mini static / dynamic | 17177 / 11 of 17246 | | 16770 / 1182 of 18010 | 21454 / 66 of 21578 | | 17612 / 11 of 17681 |
| Vortex mini build wall / user, s | 24 / 60 | | 214 / 654 (stats build) | 162-247 / 540-576 | | 153 / 307 |
| Vortex sane static / dynamic | 242205 / 131 of 243234 | | 238685 / 13375 of 252958 | 251089 / 971 of 252958 | | NOT RUN (gen-only not repeated after the merge) |

E902 stdout is identical to Verilator's; Vortex's differs only by the documented immediate-assertion `%Error` lines of the reset
(633 lines, the same count as before) and the simulator's footer. All runs are one core of CPUs 24-31; the host was at load average 25-30 from
other lanes, so only the pairs inside one row are comparable.

### Not done

* The four-state bodies of wide (> 128 bit) values are still `BitVec` code (heap allocation per operation). The Vortex hot units
  are X-carrying data paths, so this is now the cost; a limb-array `Q` for wide values (and the fusion of dual units into cluster
  functions, which the two-state build gets and the dual units do not) is the next step.
* Calls with four-state arguments: done by lane v8-xspec4 (Vortex mini has 11 dynamic units, as two-state).
* One E902 split unit whose continuation reads a two-plane variable; four-state locals that are not written first
  (100 Vortex plan entries); X/Z constants outside a `?:` arm (E902 220 plan entries); a long array read at a run-time index.

## Speculative two-state, slice 6 (lane v8-xform): four-state bodies as plane arithmetic

1. **Typed four-state values** (`carcilator-rt/src/native/qp.rs`): `Qn<T, W>` holds the value and unknown planes in the
   width's own integer type (`u8`..`u128`, `L<K>` limbs above 128 bits) with the width a const generic; every operator is
   a method, so the operator and width are fixed when the model is compiled, and nothing allocates. The emitter
   (`fast/quad.rs`) writes four-state bodies of values up to 1024 bits with it; wider values, `**` and `case` ranges stay on
   `BitVec`. `tests/qp_diff.rs` compares every operator against `ops`/`Q` over random planes at widths 1..200;
   `xspec_xform_ops` compares native with the interpreter at every plane width.
2. **Four-state bodies in their own crates** (`crates::split_xs`): the `_s` unit bodies go to library crates compiled at
   opt-level 1 beside the hot crate when they total at least 4 MB (`CARC_XCRATE_MIN`, `CARC_XCRATE_OPT`, `CARC_NO_XCRATE=1`).
3. `fast/qfield.rs` is the one module that knows how a native two-plane field is laid out (for the plane split).

### Measured (base 407a2a65 vs this lane; same binary pairs run back to back on one reserved CPU)

| run | instructions:u base -> new | cycles base -> new | CPU s base -> new |
|---|---|---|---|
| EL2 dhry +iterations=100, `--x-initial 0` | 7.94e9 -> 6.83e9 | 2.79-2.86e9 -> 2.40-2.53e9 (-13 %) | |
| E902 cmark | 5.402e12 -> 5.400e12 | 1.93e12 -> 1.84e12 (-5 %) | 531.6 -> 506.5 |
| Vortex mini sgemm (separate runs, loaded host) | 4.569e12 -> 0.764e12 | 2.085e12 -> 0.495e12 | 576.1 -> 136.5 |
| micro, persistently-X data, 9 widths | 5.03e9 -> 0.76e9 (15.15e9 with `% W` selects) | 1.42e9 -> 0.23e9 | |

With the crate split off (`CARC_NO_XCRATE=1`) EL2 runs 6.48e9 instructions and the same cycles as with it, E902 is within
noise: the opt-level-1 crates cost no run time. A first unpaired measurement on a host at load 53 had shown +12 % / +37 %
cycles; the paired runs above replace it. Stdout of all runs equals the base's. E902's instructions do not move: its cost is
not in the four-state bodies (kernel threads and activations, see slice 5). Build user CPU (loaded host): EL2 226 -> 204 s,
E902 256 -> 185 s, Vortex mini 318 -> 304 s.
## Four-state build failures and build time (lane v8-xbuild)

Base d653a487 (`lane/v8-xform`). Builds on CPUs 12-15 (`taskset`), `CARGO_BUILD_JOBS=4`, native-only, LRM default (four-state, initial X).
The host was shared (SMT siblings of those CPUs ran other lanes), so wall and user seconds repeat to only about 15 %; instruction
counts (`perf stat -e instructions:u` over the whole `cargo build` of the generated crates) repeat to 4 digits and are the figure to compare.

### Caliptra four-state: three generator bugs, all fixed (reducers in `crates/carc-codegen-native/tests/xspec.rs`)

xmeas's two failures (E0308 `fill(0x0u64)` into a `[u128]` slice; E0425 `v5` not in scope in `n_c8`) were looked for on this base:
the first reproduces, the second does not (`CARC_GEN_ONLY=1`, then `cargo check` of all 36 generated crates: no E0425, and no
`stq_wide(.. ops::fit(v5 ..))` outside the function that declares `v5`; the base's partition and locals differ from 30f6e0c7). After the
first fix `cargo check` found two more errors that the earlier build never reached:

| # | symptom (Caliptra) | cause | fix | reducer (red before) |
|---|---|---|---|---|
| 1 | E0308 `fill(0x0u64)`, `push((.., 0x3u64, 0xffffffffffu64))` into a `[u128]` array, 12 sites | the literals of a constant aggregate stored into an array of four-state elements were the logical width (`lit(v, w)`); the storage is the two-plane element (`qf_phys`: `u8..u128` or `[u64; 2K]`); the queued non-blocking mask and the zero of an array copy had the same fault | `Gen::aggq` holds the two-plane literals; `qfull` is the both-plane mask; used by the constant store and the array-to-array copy | `xspec_agg_const_store.sv` (12, 40, 100-bit elements, blocking, non-blocking, copies) |
| 2 | E0425 `QLOCAL_MISUSE` | `{a, b} = f(x)` where every part is a four-state function local (`Root::QL`): only two-plane variables took the concatenation path, the generic path wrote the placeholder `root_expr` | `store_concat_q` takes `Root::QL` parts (`store_ql_src`) | `xspec_concat_lvalues.sv` |
| 3 | E0308 `s.g52.v69408[1] = (..) as u8` against a `u16` element | the same concatenation with array-element parts: the generic path stored the logical value into the packed element (silently wrong code, not just a build error) | `store_qa` / `store_qa_bits` / `store_qa_wide` take a `QSrc`; the concatenation stores each slice through them | `xspec_concat_lvalues.sv` |

### Caliptra four-state: builds, does not finish `hello`

Build of the generated model (36 crates, native-only, CPUs 12-15, one run each, LRM default): 1 231 s wall / 4 056 s user / 5.7 GB peak;
the same with `--x-initial 0`: 1 288 s / 4 226 s (two-state ours 592 s / 1 267 s, Verilator verilate + make 1 219 s / 3 367 s). Census:
73 537 static units, 12 543 of 90 498 dynamic, 3 836 of them forced dynamic.

Run (`hello`, Verilator 3.4 s CPU, 4 731 cycles): our native model was killed at 1 800 s (default), 1 500 s (x0) and 6 000 s (default, a rerun under `script`), and the `--interp` model at 170 s, all with the same stdout so far, which equals Verilator's up to and including
`SoC: Writing obfuscated UDS to fuse bank` (cycle 25; the harness lost the output because the C stdout is block-buffered and the
run was killed: run under `script` for a line-buffered stdout). Beyond that line neither engine gets in 6 000 s, although Verilator's
next line is 48 clock cycles later. The default run also prints `%Warning ... entropy_src_reg_top.sv:3825: case statement has no matching item
and no default` at time 0 (a `unique case` on an all-X address, LRM 12.5.3; the interpreter prints none), absent with x0. The run is not
deadlocked: with the AXI BFM patched to print (`axi_write`, private copy of `axi_if.sv`, interpreter) each write completes in 3 cycles with
`awready=1` and the loop leaves, about 7 writes in 150 s. The cost is time per clock edge: `perf probe` on `Kernel::run_preponed` counts
about 80 time steps per second, about 0.3 clock cycles per second, so about 120 settle steps per clock edge, each over the 12 543
dynamic units (`BitVec` 6 % of samples, `check_waiter`, `SmallVec` waiters). The four-state default differs from Verilator at BOOTFSM_GO
or not could not be decided: the run needs more than 2 000 times the two-state time (2.7 s). Next step for a lane:
count steps per edge by process (`CARC_RT_STATS`) and find what re-triggers the dynamic units at the same time.

### `winit_*` initialisers as data tables

`inittab` (the init table of `docs/spikes/v8-cold.md`) parsed only `ops::fit(BitVec::from_planes(..), w2, false)`. Every four-state
variable's initialiser is `fit(.., w, true)` (unknown bits kept), so the event-kernel `BitVec` state of a four-state design stayed
16 487 statements in 11 `winit_*` functions (EL2). `Rec::Planes` now carries `four`; kinds 7/8 of `ops::init_bitvecs` are kinds 1/2
with `fit(.., true)`; a value without unknown bits encodes as the two-state kinds (the two fits agree on it). Round trip vs the
constructors over 4 000 random records is in `inittab::roundtrip` (both fits). Generation time is unchanged (EL2 `CARC_GEN_ONLY`:
user 4.46-4.50 s before, 4.44-4.52 s after).

| | EL2 before | EL2 after | E902 before | E902 after |
|---|---:|---:|---:|---:|
| `n_top` source | 14.95 MB | 13.24 MB | 14.71 MB | 13.99 MB |
| `n_top` machine code, other than `dc`/`_s` (`winit_*`, `World::new`) | 10.99 MB | 2.79 MB | 5.21 MB | 1.69 MB |
| text symbols, whole `Vsim` | 16.43 MB | 8.23 MB | 7.88 MB | 4.37 MB |
| rustc instructions, `cargo build` of the generated crates | 1.0946e12 | 0.8448e12 (-22.8 %) | 0.8545e12 | 0.7205e12 (-15.7 %) |
| user s (two runs each, EL2) | 166.6 / 189.4 | 163.7 / 186.7 | 134.6 | 117.5 (-12.7 %) |
| wall s | 127.8 / 147.1 | 126.3 / 132.5 | 120.1 | 100.1 |
| cycles (`cycles:u`) | 692.9e9 | 677.6e9 (-2.2 %) | 493.3e9 | 429.9e9 (-12.9 %) |
| harness build (`rtlmeter_carc.py`, wall / user) | 129.7 / 193.4 | 115.1 / 186.6 | 105.2 / 157.7 | 107.7 / 174.3 |

xmeas measured -94 s of 256 s by emptying the `winit_*` bodies at 30f6e0c7 with `-j1`; at this base (the `_s` bodies already in
low-optimisation crates) the instructions fall by a quarter but the straight-line initialisers compile at a high IPC, so the time falls
less: about 2 % of EL2's user CPU, about 13 % of E902's, the part the host noise lets be told apart. `rustc -Z time-passes` on `n_top`
alone (EL2, one run each, noisy): total 165.8 s before, 103.7 s after, LLVM passes 126.4 s and 70.6 s.

Run time unchanged: E902 cmark `+iterations=10`: 4.50549e11 instructions before, 4.50548e11 after, stdout identical (md5).
EL2 dhry `+iterations=100` with `--x-initial 0` (the default-X run needs the TRST fix of xmeas): 6.8289e9 before, 6.8280e9 after, stdout identical;
the x0 harness build (wall / user) 183.0 / 245.8 s before and 116.3 / 189.4 s after (one run each, host noise as above).

### Where the `dc` growth over two-state is made of (E902, 395 fns)

Source: `dc` 4.56 MB (two-state 2.77 MB, 355 fns); machine code 1.03 MB (two-state 0.39 MB), median 2.1 KB, largest 12 KB: no
huge function. A cluster is `if (inputs' unknown planes != 0) { u(s); .. } else { u_f(s); .. }`, then the snapshot/diff/dirty code (as
in two-state); the unit wrappers `u<N>` are `#[inline(always)]` (`if test { u_s(s) } else { u_f(s) }`) and so are the `_f` bodies, so
LLVM sees every fast body twice in a test cluster (the else branch and each inlined wrapper), and in the 253 clusters without a cluster
test each unit's wrapper (test, call, inlined `_f`). Experiments on the generated source (E902, same instruction/cycle method):

| variant | instructions | user s | cycles |
|---|---:|---:|---:|
| as generated | 720.5e9 | 117.5 | 429.9e9 |
| all 395 `dc` bodies emptied | 489.8e9 (-32 %) | 77.3 | 282.8e9 |
| slow branch of the 142 test clusters removed (`_f` only) | 703.6e9 (-2.4 %) | 108.5 | 397.0e9 |
| all 8 219 wrappers `#[inline(never)]` | 666.1e9 (-7.5 %) | 102.1 | 372.3e9 |
| `#[cold]` on the 7 564 `_s` bodies | 725.0e9 (+0.6 %) | 118.4 | 429.4e9 |

So the dual machinery's cost sits in the inlined fast bodies with their wider planes and per-unit tests, not in the duplicate slow
branch (2.4 %), and `#[cold]` does nothing. The only variant that pays is out-of-line wrappers (-7.5 % instructions, -13 % cycles),
but it puts a call in front of every dual unit on the hot path, which is not run-time neutral, so no change was made. A wrapper out
of line only in the cluster slow branch is neutral where X is rare but is bounded by the 2.4 % above.

### Verification

`cargo fmt`, `clippy -D warnings` (workspace minus carc-passes/ast/emit/sched, all targets), `cargo test --release -p
carc-codegen-native -p carcilator-rt` (663 passed). Scheduling-filter regress (401 tests), native: no pass->non-pass against
`docs/regress-status-native.tsv`; with `CARC_REGRESS_LRM=1` the base d653a487 and this branch give the same 255 passes and the same
failures.
## Plane split, stage C: the cluster-level guard (lane v8-xsplitC)

Stage B (per-unit bitmap tests, a store check per fast store) cost 11.5 G instructions on EL2 (`--x-initial 0`, +iterations=100;
`--two-state` 3.53 G) because about 1.2 k unit runs per simulated cycle each paid a guard and a store check. Stage C puts one guard on
the cluster and runs the cluster's fast bodies as fused two-state code behind it (`FastCl` in `stat.rs`).

**Why dropping the store check hung (step 0).** The invariant is "a known store zeroes the unknown plane of the stored bits; the
bit is only the summary". Without the clear a variable that was ever X keeps a stale unknown plane: its readers' guards read the bit
and take the four-state body, which reads the stale plane and recomputes X; change detection compares the value planes (the unknown
planes only when the bit is set, and then before and after are the same stale value), so nothing is woken. X is never replaced, spreads
through the readers, and the testbench never sees its end condition. No unit spins; the program does not terminate. The cluster
epilogue keeps the invariant: it clears exactly the variables whose store checks it cut, those are stored whole on every path
(`fuse::defined_vars`; a conditional store would otherwise clear a live X), nothing reads a plane or bit between the store and the
epilogue (the guard excludes what an earlier unit defines), and it flags the variable changed when its bit was set (X to known is a
change even if the value plane is equal). `tests/sv/xspec_cluster_epi.sv` is the reducer; with `CARC_XEPI_OFF=1` (cuts the clear,
unsound, generation time) it differs from the interpreter (`without_the_epilogue_the_cluster_reducer_fails`).

**What the cluster function holds now.**
* Guard: the bitmap bits of every variable the cluster reads from outside (minus what an earlier unit defines), merged by byte and by
  8-byte word (`quad::xbw`, one masked load per word), OR-ed with the array and wide-limb tests, through `quad::xl` (rare hint).
* Fast branch: the units' `_f` bodies inlined as labelled blocks with the branch's own locals (`fv<N>` = value plane of a variable only
  the cluster uses), no per-unit test, no store check for the variables stored whole on every path (marks `/*XS<v>*/..check../*XE*/`
  in `fast.rs`, cut by `strip_xmarks`); epilogue: one `xl(xb_any(..) != 0)`, then per variable `xb_clr` + `qx = 0` + the change flag.
* Bail: a body that can create X (`Fast::bail`) becomes `bail = true; break 'fc;`; the branch is abandoned, every output is flagged
  changed and the guarded slow sequence runs from its start. Only when the steps can run again (`redoable`: no unit reads, before
  writing it, what a later unit writes; a unit that accumulates into its own output must pass `unit_redo_why`).
  `without the redo` the reducer `xspec_cluster_bail.sv` fails.
* Slow branch: the dual units in sequence, each with its own tests (unchanged); the outputs in the epilogue set are compared there only.
* Outputs outside the epilogue set: one test of the bitmap bits of the set at the entry and at the exit, the planes are read and
  compared only when it fires (C5: written, tested by the reducers, **not measured on a big design**).
* Also: shadow copy-in of runs of two-plane variables tests `xb | nb` once per run (`fast::group_copy_in`); `quad::xbw` was first a
  `copy_from_slice` (an out-of-line call and a libc `memcpy` per word: 11 % of EL2's instructions, found with perf); whole stores of
  wide split variables are array assignments.
* Switches: `CARC_NO_XFUSE=1` (old per-unit fast branch), `CARC_NO_XCLUSTER=1`, `CARC_XCL_STATS=1` (generation time: per cluster fast/slow
  runs and which variable fired, printed with `CARC_RT_STATS=1`), `CARC_XEPI_OFF=1` (unsound, for the proof test).

**Measured (EL2 `dhry` +iterations=100, `--x-initial 0`, CPU 30, min of 3, shared host: cycles noisy, instructions not).**

| | instr:u | cycles | taken br / 20 it | cond br / 20 it |
|---|---|---|---|---|
| `--two-state` | 3.53 G | 1.14 G | 60 M | 61 M |
| base 6a039651 (dual units, packed planes) | 6.83 G | 2.43 G | | |
| stage A | 7.99 G | 3.23 G | 190 M | 200 M |
| stage B-final 70ae9093 | 11.49 G | 4.45 G | | |
| stage C (a82deafa) | **8.45 G** | **3.14 G** | **175 M** | 311 M |

Acceptance of step 1 is **not met** (<= 1.1x two-state, i.e. 3.9 G; kill criterion 1.3x = 4.6 G): C is 2.4x. Taken branches are within stage
A's 191 M. By 20-iteration `perf record` (M instructions): base 1937 (dc 1296, libc 199, slow bodies 94, static_eval 47, copy-in 44); stage A
2537 (dc 1497, libc 198, slow 138, copy-in 122, static_eval 105, dirty walk 99); stage C 2489 (dc 1633, slow 151, libc 150,
static_eval incl. copy-in 143, dirty walk 118); `--two-state` 1291 (dc 939, libc 56, dirty walk 34, static_eval 20). Stage A's extra over base
was the cluster and entry code (+201 M), copy-in (+78 M), static_eval (+58 M) and the dirty walk (+99 M); stage C's fused clusters do not
make dc cheaper than A's overall (+136 M) because the ten clusters without a fast branch (below) cost 263 M, against about 170 M in A.
Where the rest sits:
* 10 of 459 clusters have no fast branch (about 10 % of the instructions): units with only a four-state body (RAM-like `u0_12488`,
  `u0_17380`, `u0_17091`: "part select that may lie outside" and not redoable), feedback loops inside a cluster (`reads <var>
  before a later step writes it`), one bail unit that is not inlined (`CARC_NATIVE_LOG=1` prints the reason per cluster).
* X that is live at `--x-initial 0`: the DCCM read data (`dccm_bank_dout`, `dccm_bank_ecc`, `lsu_result_m`, `sec_data_*_m`);
  clusters 331, 349, 329 take the guarded slow branch on 55 %, 55 %, 60 % of their runs, 2.8 % of all cluster runs (264 k of 9.3 M).
  The slow branch is the stage-B code. This is what "Stage D" (check at use) is for.
* Conditional branches are 5x two-state's (311 M against 61 M per 20 iterations).
* Per kind of check, dynamic: cluster guards: about 9.3 M tests per 100 iterations (one per cluster run); epilogue: one test per
  cluster run that has one; non-epilogue outputs: 1611 sites, one test per set (C5, unmeasured); fast-store checks that remain inside
  fast bodies: partial and conditional stores (6.8 k `xb_clr` sites in the cluster functions, most of them the cold epilogue clears).

**EL2 at the LRM default does not run to the first output on any commit of the last day.** `el2d_c5` (stage C), `el2d_c0` (70ae9093) and
`el2d_base` (6a039651, before the plane split) all print nothing in 90 s and are still running after 11 min (`+iterations=100`); with
`CARC_RT_STATS=1` the simulated time advances normally (8 M static evaluations at time 40 M in 45 s, 26 k instructions per evaluation:
the model is idle, the CPU never starts). The xmeas binary of 30f6e0c7 (`/mnt/ssd/carc-lanes/v8-xmeas/bench/el2_xd`) finishes the same
test in 4.9 s CPU with the same `minstret = 46828, mcycle = 49176`. So the stall was introduced between 30f6e0c7 and 6a039651 (the xspec5
merge, the typed `Qn` bodies, `fast/qfield.rs`), not by stages A to C. It needs a bisect (one default-mode EL2 build per commit). The
three counts at the LRM default are therefore reported per evaluation only (stage C: 26.2 k instructions and 1.04 k taken branches per
static evaluation over the first 8.75 M evaluations).

## Plane split on top of the two-state emitter (lane v8-xport)

Stages A-C of lane v8-xsplit/v8-xdiag (17 commits, built on 6a039651) were re-applied commit by commit onto integ/v68 8a69aa55
(cluster fusion moved, `qp_freeze`, `widechg`, `rdinfo`/`wc_wrap`, `ne_txt`, dirty-word groups). Two conflicts needed more than a textual
merge: stage B3 (change compares: split variables are compared on their planes, `plane_pair`, and take the whole-compare path, never the
byte-range/`ne_all` forms of the base) and stage C1 (the fusion section moved: the base's *coverage locals* now live inside C1's `pick`
closure and use its `inlined` predicate and `local_w`). After every commit the generated code of `--two-state` EL2 and BlackParrot was
byte-identical to the base (gen-only, Cargo.toml excluded: it holds a hash).

What the fast branch shares with the two-state emitter: the compares (`pre`/`post` maps, `wc_wrap`, `rdinfo`, dirty-word groups and
the mark emission are one code path for both branches and both modes; widechg is skipped for split variables, which are not wide
value variables). Found and fixed: the three bit/wide non-blocking array pushes of `fast/quad.rs` and `fast.rs::store_ka_bits` did not set the
queue's pending bit (`fast::qpend`) that the base's commit now tests (reducer `xspec_qpend`: failed before).

**Contiguous blocks for `qv<N>`.** `region::reorder` accepts `qv<N>`, block snapshots read the value plane's own bytes (`fast::plane_val`;
xdiag's patch snapped `plane_pair`, a tuple temporary), the unknown planes are compared apart (`xouts` moved before the `in_region` continue).
The EL2 x0 hang was a lost wakeup, found by bisecting clusters with `CARC_REGION_CL=lo:hi` (builds: 0:230 ok, 230:459 hang, ... cluster 369):
the marks of a cluster with blocks were emitted under `if rm != 0 || f<g>` where `f<g>` was only included for groups with a
non-region member, so a cluster whose only change was an unknown plane (X to 0: equal value planes, flagged by the epilogue or the
`xouts` compare) set no marks and its readers kept the old X forever. Reducer `xspec_region_x` fails before, passes after.

**Partial stores that cover a variable.** In a cluster's fast branch, constant-position part writes (`fuse::part_io`, straight-line bodies)
whose union covers every bit of a split variable count as a whole store: the per-store X-clear check is cut and the epilogue clears the
plane (`CARC_NO_XCOVER=1` keeps the checks). EL2 x0: partial-store clears in `dc` functions 2493 -> 1934 (the rest are stores that are
conditional, in variable positions, or in clusters without a fast branch). Reducer `xspec_cover`.

**Layout.** The shadow planes `nv<N>` sort after every value plane (`fieldorder.rs`): value planes occupy 10 groups like two-state (were 11,
interleaved with 2 284 shadows). Struct 70.2 KB (qv 26.3 KB + `v` 3.0 KB value bytes, qx 26.3 KB, nv/nx 4.7 KB each, xb/nb 1.9 KB each) against
28.9 KB two-state; the hot value bytes are 29.3 KB against 28.5 KB.

Also ported from lane v8-xfast dd35a60e: wide two-plane packs/stores with constant-size copies (`quad::qunpack`).

Measured (EL2 dhry +iterations=100, instructions:u): two-state 3.428e9; `--x-initial 0` 7.096e9 (was 8.22e9 stage C stats build); LRM default
with the TRST testbench fix 1.170e10; E902 cmark +iterations=20 LRM default 7.02e11 (two-state 1.985e11). Stdout identical to two-state.

## Caliptra four-state at "0.3 clock cycles per second" (lane v8-calx)

Base 41888b61, builds on CPUs 12-15 (`taskset`), default LRM (four-state, initial X). New diagnostics behind the stats switches:
`CARC_RT_STATS=<window>` in the interpreter (per-process run counts and activations per time step, printed every `window` steps or
2^18 activations) and `CARC_RT_STEPLOG=<from>[:<n>]` in the native kernel (per time step: runs, static-comb passes, static evals; for
`n` steps from tick `from` the event sequence, the dirty cells behind each pass, the wake edges and the waits of the non-persistent
threads, then the run ends).

**The premise was wrong: nothing re-triggers.** The "80 time steps/s, 0.3 cycles/s, 120 settle steps per edge" came from a probe on
`Kernel::run_preponed`, which is entered more often than once per time step, and from the interpreter's own speed. Measured:

| engine | time per clock edge | speed |
|---|---|---|
| interpreter | 13 k to 27 k activations per half period, every process 1 to 2 times (`CARC_RT_STATS`), no zero-delay loop | 12 k activations/s, about 0.4 cycles/s (hello would take hours) |
| native, four-state default | posedge 3 987 thread runs (3 789 distinct threads), 8 to 23 static-comb passes, 2 static evals; negedge 842 runs, 1 pass, 2 evals; time 0 once: 32 127 runs, 4 522 passes | 85 time steps/s = 42 cycles/s (Verilator: about 1 400) |

Occasionally one step carries a long ripple of dynamic threads each followed by a comb pass (t=9050: 177 threads writing one cell,
531 passes); it is a dependency chain through forced-dynamic units, not a loop, and it settles. LRM 4.4/4.5/9.2.2.2 need no
repeated evaluation beyond that chain, and none is oscillating, so there is no change-detection artifact to fix (nothing was
changed in semantics for speed).

**What did go wrong in native: the default build never leaves the first AXI write.** The run is not slow; the testbench stops after
`SoC: Writing obfuscated UDS` (awvalid stays 1, DUT `req_valid=1 req_ready=0 txn_active=1`, the BFM never reaches its `fork`). The
interpreter completes each write in 3 cycles. The same BFM tasks with the real `axi_sub`, `soc_ifc_arb`, a gated clock, wrapper
levels and calls through an interface port all pass natively as reducers (kept out of the tree: they never failed). The hang depends
on the generated world layout: adding one `$display` inside the `do @(posedge clk) while(!awready)` loop (it changes the
group layout, the clock moves from group g51 to g0) makes the native model run to `$finish`: 157 s wall, 157 s user, `TESTCASE PASSED`,
`mcycle = 4731`, stdout equal to Verilator's except the `BOOTFSM_GO` line (the testbench draws `$urandom_range(1,0)` for the
breakpoint, 1 here and in the interpreter, 0 in Verilator) and the file path. Not found: the layout-dependent defect itself.
The clean testbench still hangs; localising it needs a layout-preserving probe (no source change), e.g. the waiter dump of
`CARC_RT_STEPLOG` on a build whose testbench is untouched.

**`unique case` warning at time 0 (fixed).** `entropy_src_reg_top.sv:3825` is a `unique case` on a selector that is X when the
always_comb first runs and known later in the same time step. LRM 12.5.3.1: a violation check "shall be immune to false violation
reports due to zero-delay glitches"; the report matures in the Observed region and is discarded when the process is resumed (12.4.2.1
flush point). The interpreter was right. Native flushed in the unit entry only; a dual cluster calls the fast body directly, so a
pending report of an earlier four-state run survived. `add_flush` now flushes in both bodies of a dual unit. Reducers
`xspec_unique_flush.sv` (red before: native printed the report, interpreter did not) and `xspec_unique_persist.sv` (a selector
that stays X to the end of the step is still reported once), tests in `tests/xspec.rs`. Verified on Caliptra: no warning.

Build (one run each, 36 crates): 1 273 s wall / 4 353 user / 5.8 GB, with the instrumented testbench 1 555 s / 5 197 s.

## Caliptra four-state: the native hang and the stuck X (lane v8-calhang)

Base integ/v68 8a69aa55 plus lane v8-calx. Caliptra `hello` at the LRM default (four-state), clean testbench: the native model stopped
after `SoC: Writing obfuscated UDS to fuse bank` and printed a flood of `abr_reg.sv:70` `rd_ack` assertion errors the interpreter never
printed. Two independent native-only bugs, both found with the calx step log (`CARC_RT_STEPLOG`, whose waiter dump now groups waiters by
their terms instead of stopping after 60, and lists the state of the threads that ran at most three times).

**1. The dead-logic pass dropped a port copy a task wait needed (the hang).** The testbench instance `m_axi_bfm_if (.clk(core_clk))` connects a
four-state `logic clk` to a two-state `bit` clock (a copy with a cast). The only reader of the interface's `clk` is `@(posedge clk)` inside the
interface task `axi_write`, called by the BFM. `carc_analyze::footprint::scan_body` recorded a wait's event terms only as `watches`, never as
reads, so neither the calling process nor the task summary read `clk`: `carc_schedule::dead::prune_dead` found no live reader, removed the copy,
and the waiting thread subscribed to a cell nothing wrote (last value X, never an edge). LRM 23.3.3.2 makes a port connection a continuous
assignment and 9.4.2 resumes a waiter on a change of its event expression, so the copy must run. The wait's event cells (and their `iff` reads) are
now reads of the body, exactly as `WaitCond` already was (commit 58b973c9). The pass only fires when the schedule has at least one static unit
(an all-dynamic design runs every process as a thread), which is why small reducers and an extra `$display` (a different layout) hid it.
Reducer `tests/sv/xspec_iface_clk_wait.sv`: at the parent of the fix the interpreter prints `done n=3 t=25` and native `TIMEOUT`; green after.

**2. Change detection of a wide two-plane variable ignored the unknown plane (the rd_ack flood).** `hwif_out` of `abr_reg` is a 6201-bit packed
struct whose members are copied from a 211-bit `decoded_reg_strb`. A native two-plane variable keeps its unknown plane in the upper half of
its object, and the narrowed change detection (`stat.rs` `write_ranges`, `track::ne_range`) compared only the byte ranges of the value plane.
`X -> 0` changes only the unknown plane, so the cluster saw no change, marked no reader, and `hwif_out.MLKEM_MSG.req` stayed X while the
interpreter had 0. The asserts `!external_rd_ack || (external_pending | external_req)` then evaluated X, which LRM 16.3 treats as a failure
("X, Z or 0" is false), so the native model reported errors the interpreter's correct 0 did not. `write_ranges` now adds the mirrored
unknown-plane ranges for a native two-plane variable (commit 9df7fb5f). Reducer `tests/sv/xspec_struct_member_assign.sv` (a 6 kbit struct port
fed by member copies of an always_comb struct): native `t=20 req=x` before, `req=0` after; the standalone `abr_reg` with unknown cpuif inputs
now matches the interpreter line for line.

Lines touched in the four-state plane-split code: `stat.rs` only, the `write_ranges` closure (about 12 added lines); nothing in `fast*` or `qsplit.rs`.

**Result.** Caliptra build #3 (fix 1 only; build #4 with fix 2 was not run) gets through the whole fuse sequence and "CLP: ROM Flow in
progress..." but needs more than an hour of CPU to reach `TESTCASE PASSED` (Verilator: 3.4 s), and still prints the rd_ack errors, which fix
2 removes at the unit level (the standalone `abr_reg` matches). The per-edge profile (calx measured about 4000 thread runs per posedge; the step log shows hundreds of persistent threads waiting on `clk_cg`/`soc_ifc_clk_cg`/`rdc_clk_cg` and the core clock, each with its own waiter) is the next lane: making those static is a scheduling change, not part of this fix.

Gates: `tests/xspec.rs` 45 passed with `CARC_XB_CHECK=1`; scheduling-filter regress native and interpreter, with and without
`CARC_REGRESS_LRM=1`, no pass->fail against 8a69aa55 for fix 1.

## The no-X floor (lane v8-xfloor)

Full account: `docs/spikes/v8-xfloor.md`. Three changes on the v8-xport emitter, all native-only and confined to the four-state emitter (the
`--two-state` generated code of EL2 and BlackParrot is byte-identical to the base):

* **Non-blocking stores in place.** A two-plane variable whose only writer is a clocked unit that reads it only before its first store, with every
  other clocked reader earlier in the group, is stored as a blocking store of its planes (no `nv`/`nx` shadow, no copy-in, no commit): EL2 x0 keeps 24
  of 2284 shadow variables. `Fast::plan_dq`, the second emission in `stat.rs` (which also rebuilds the unit's dual), the unit wrapper's `wrap_q` change
  test. `CARC_NO_DQ=1` turns it off; `CARC_DQ_UNSAFE=order|reads` breaks a rule for the reducers that prove it.
* **Counters of set bitmap bits.** Each distinct set of bits a cluster function tests (guard, unknown-plane compare of the outputs, epilogue) has a
  counter `s.cx[k]`; `xbp`/`xbc`/`xflip` (generated) keep them on every flip of a bit, so each test is one load. `CARC_NO_XCOUNT=1` keeps the bit tests,
  `CARC_XB_CHECK=1` verifies the counters, `CARC_XCOUNT_UNSAFE=noinc` breaks them for the proof test.
* **Slow sequence out of line.** The guarded slow sequence of a cluster is a function of its own (`dc<N>_x`) when it needs no local but the flags.
  `CARC_NO_XSLOW_OOL=1` keeps it inline.

EL2 `dhry` +iterations=100, instructions:u: two-state 3.442 G; x0 7.101 G -> 6.630 G (2.06x -> 1.93x; 1.76x merged with v8-xgap); LRM default 11.716 G ->
11.145 G (3.40x -> 3.24x; 2.45x merged). Not at the 1.25x / 2.0x targets: about 0.9 G of the x0 gap is live X (the RAM macros write `'x`), 0.8 G is the
clusters v8-xgap's loop ranges give a fast branch. Probes `CARC_XFLOOR_PROBE=noguard|noxo|nowrapx` (unsound, measurement only; `nowrapx` compares the value plane only and the EL2 run does not finish: an X to known change is never noticed).


## Four-state dynamic process bodies as typed planes (lane v8-xdyn)

Base 8a69aa55 (integ/v68). Brief: E902 `cmark` at the LRM default ran 1.92x Verilator's cycles; the cost was not in the static
clusters but in the dynamic (testbench, kernel-thread) code, which typed only two-state values of 1..128 bits.

### Changes

1. **Typed four-state values in the dynamic emitter** (`body/dynq.rs`, the module doc has the details). A four-state value of
   1..=1024 bits is one `Qn<T, W>` local (`carcilator_rt::native::qp`, both planes in the width's own integer type; `L<K>` above
   128 bits), `Em::tq` next to `Em::tv`. Operators are the `Qn` methods the static four-state bodies use (`emit_op_q` of
   `fast/quad.rs` is the model: unary, binary, shifts, logical, concat, replicate, select, casts, `?:`), a two-state result of
   a four-state operand is the value plane (`known_v`). Branches and asserts on a `Qn` call `truth()` (LRM 12.4: an X or Z
   condition takes the `x_is` side), `case`/`casez`/`casex` call `Qn::case_match`, a `Qn` index is `Qn::index`. Reads and stores of a
   native two-plane variable (whole or bit-selected, array element, blocking and non-blocking, `nba_t` for a packed one) go through
   `fast/qfield.rs` without a `BitVec`. Everything else keeps the old route through two conversions: `Em::vn` of a `Qn` is
   `to_bv()`, `Em::assign` of a `BitVec` result is `Qn::from_bv(&..)` (calls, system functions, kernel cells, forced or net
   variables, concatenation targets, wider than 1024 bits, reals, strings). `CARC_NO_DYNQ=1` (generation time) turns it off;
   `CARC_DYNQ_OFF=ops,read,store,switch` switches single parts off for bisecting.
   `Qn::to_bv` builds no heap vector up to 128 bits.
2. **Four-state clock generators are kernel ticks.** `always #5 clk = ~clk;` over `logic clk` was a kernel thread in the
   LRM default (two activations per toggle: the delay and the re-arm) because `Fast::clock_gen` refused four-state values;
   it was a `Kernel::new_tick` (no thread) in `--two-state`. `clock_gen` now emits the typed toggle (`design.rs`/`hier.rs` retry
   with `with_quad` and the split-unit store `store_qf_proc`). E902: 12 kernel threads -> 10 (= `--two-state`), activations 6.09 M
   -> 3.53 M (cmark `+iterations=2`), static evaluations unchanged at 2.44 M.

### Why `static_eval` runs so often (answer to the brief)

`CARC_RT_WHY=1` on E902: 2 440 990 evaluations in `+iterations=2`, 1 826 244 caused by `dirty_in` of cell 0 and 608 748 by cell 1
(the two testbench clocks, `clk`/`hclk`), 5 995 by generated code. One evaluation per clock toggle is inherent (the static side must
see every toggle), and is the same count as `--two-state`; the 2.5 activations per evaluation of v8-xdiag were the two clock
threads waking twice per toggle plus the testbench `always @(posedge clk)` thread. After change 2: 1.45 activations per evaluation.
`static_eval` itself (its dirty-chunk walk, about 4 K instructions per evaluation at E902) is 87 G of 515 G and unchanged by
this lane; making a toggle cheaper is the two-state scheduler's business.

### Measured (E902 `cmark +iterations=20`, LRM default, native-only)

Counters: `perf stat -e instructions:u,cycles:u` (instructions: min of 3 runs, identical to 4 digits; cycles: min of 10
interleaved runs, base on one CPU and new on another, swapped each round, Verilator beside; the CPUs 28-31 were shared with this
lane's own regress runs and other lanes, so only the minima are meaningful). Classes: `perf record -e instructions:u -c 100000007`
by symbol (`dc*` cluster functions, `static_eval`, `BitVec` = `carcilator_rt::native::bitvec`, `_s` four-state bodies, dynamic =
`p*`/`crun*`/`ccm*`, runtime = other `carcilator_rt`/`alloc`/`core`, libc).

| | base 8a69aa55 | + typed dynamic bodies | + clock ticks |
|---|---:|---:|---:|
| instructions:u | 622.8 G | 543.4 G (-12.7 %) | **514.8 G (-17.3 %)** |
| min cycles:u | 229.7 G | n/a | **179.9 G (-21.7 %)** |
| `dc*` clusters | 274.8 G | 272.3 G | 273.0 G |
| `static_eval` | 90.2 G | 88.7 G | 87.0 G |
| dynamic (`p*`, `crun*`, `ccm*`) | 73.2 G | 61.4 G | 50.3 G |
| `BitVec` (rt) | 70.2 G | 14.4 G | 12.1 G |
| runtime (other rt, alloc, core) | 56.6 G | 52.1 G | 33.4 G |
| `_s` four-state bodies | 27.3 G | 24.3 G | 27.0 G |
| other generated | 27.3 G | 26.8 G | 29.6 G |
| libc | 3.1 G | 3.0 G | 2.3 G |
| kernel threads / activations (`+iterations=2`) | 12 / 6.09 M | 12 / 6.09 M | 10 / 3.53 M |

Verilator 5.053 (same run directory): 287.0 G instructions, 121.0 G min cycles. Ratio to Verilator: instructions 2.17x -> 1.79x,
min cycles 1.90x -> 1.49x. The stdout of the three builds is identical (24 lines, md5 `20e75eb995203d5d02b60a70018924ef`).
Vortex mini sgemm (`+iterations=3`) builds and, in the LRM default, prints the same `%Error` assertion flood as the base
(a four-state reset effect that is also in the base; Verilator prints none): the first 300 000 stdout lines of the base and of
this lane are byte-identical (md5 `c7930ae4...`); the run does not finish in either.

Not done: the remaining `dynamic` 50 G is the testbench `always @(posedge clk)` thread and the kernel-cell variables it reads
(not native two-plane fields); four-state locals are still `BitVec` locals (`scalar_locals` is two-state only).

### Reducers (`crates/carc-codegen-native/tests/xspec.rs`, native equals the interpreter)

`dynamic_processes_over_every_operator_class_with_x_and_z` (`tests/sv/xdyn_ops.sv`: every unary and binary operator, concat,
replicate, selects with run-time index, `?:`, `if`, `case`/`casez`/`casex`, loops, blocking and non-blocking stores and bit stores at
1, 8, 32, 65 and 140 bits with X/Z/known operands, `%` and `/` by X and by zero), `dynamic_processes_over_wide_typed_values`
(`xdyn_wide.sv`, 200..1030 bits), `dynamic_processes_with_calls_waits_loops_and_branches_on_x` (`xdyn_flow.sv`: function and task
calls with four-state arguments, `wait`, `@`, `$display` of X, memories, branch on X and Z) and
`four_state_clock_generator_is_a_tick` (`xdyn_clock.sv`, also asserts `new_tick` in the generated source).
Edits outside the brief's own files: `fast.rs` (`clock_gen` four-state values, `mod qfield`/`mod quad` made `pub(crate)`), `fast/qfield.rs`
(`pub(super)` -> `pub(crate)` on its seven functions).

## Four-state throughput: why Caliptra did not finish (lane v8-xthru)

Base b11180aa. Accounting and numbers: `docs/spikes/v8-xthru.md`. Caliptra `hello` at the LRM default now runs to `TESTCASE PASSED` in 26 s CPU (two-state
3.7 s, Verilator 3.4 s; before: not finished in 3 600 s), stdout equal to Verilator's but for the testbench's `$urandom_range` line. The model had 15 298
event-driven units against 3 232 in two-state; it has 3 512. Seven generic rules, each with an off switch and a reducer (`tests/xspec.rs`, `tests/sv/xthru_*.sv`):

1. A four-state variable is a native two-plane field up to `PLAIN_WIDE` (20 480 bits, was 5 632), so it crosses the static/dynamic boundary where the two-state one
   does. `CARC_QWIDE_LEGACY=1`.
2. An edge term on a constant select (up to 64 bits) of a two-plane variable of any width samples that bit's four-state value (PeakRDL `negedge hwif_in.reset_b`);
   before it removed the whole variable and cascaded through six replans. `CARC_NO_QSEL_EDGE=1`.
3. A forced four-state variable stays a native two-plane field with a force mask (`fe` of the logical width, applied to both planes; `fv` in the field's layout):
   stores, the non-blocking commit and event-driven `force`/`release` put the forced bits back; a fast body never stores one. `CARC_NO_QFORCE=1`.
4. `inside` over four-state operands has a four-state body (`==?` with wildcard set values, ranges as `>=`/`<=`). `CARC_NO_QINSIDE=1`.
5. A local unpacked array of four-state elements that the body only copies whole (`rk = sel ? ka : kb`) is a local of two-plane fields. `CARC_NO_QLARR=1`.
6. A part of at most 1 024 bits of a four-state variable above 1 024 bits is read and written from the limbs in place (`qsel`/`qput`), not through a `BitVec` of the
   whole variable. `CARC_NO_WIDE_INPLACE=1`.
7. `force`/`release` of a forced two-plane variable in a clocked static unit updates the mask (`fe`), puts the forced value into `fv` through `qput` and stores
   with the force fix; the schedule counts a forced four-state variable as native (`forces_are_static`). `CARC_NO_QFORCE=1`.

XiangShan `mini-chisel6` is the other case: its plan was already static (8 dynamic units of 148 490) and the model runs at Verilator's pace, but at the LRM default it
never fetches an instruction: registers without reset in the load-queue replay logic hold X, the X reaches the backend's redirect valid at clock 60 and sustains
itself (`pendingRedirect <= stage2Redirect_valid | ..`). The interpreter shows the same X at the same clocks. With `--x-initial 0` it finishes `dhry` with the stdout of
Verilator (352 s CPU, 1.9x the two-state instructions).

What remains: event-driven four-state bodies compute on heap `BitVec`s (58 % of the first 50 us of Caliptra, 74 % of the whole run: the testbench's 549 `Timed` units
and `initial` loops), and one cluster (`dc1443`) slices 12 288-bit `BitVec`s at run-time offsets.

## The fast path as the two-state code (lane v8-xtwin)

Full account and the twin accounting (per class, per cluster pair): `docs/spikes/v8-xtwin.md`. Four changes on the v8-xport emitter, all native-only (the `--two-state`
generated code of EL2 and BlackParrot is byte-identical to the base): fast bodies read wide four-state variables in place like the two-state emitter
(`CARC_NO_XALIAS=1`); the outputs whose store checks a fast branch still held join the cluster guard, so the branch stores without checks and only the guarded slow
sequence compares their unknown planes (`CARC_NO_XCLEAN=1`); index-select loops over four-state invariants jump to the next match (`CARC_NO_IDXSEL_X=1`); the
out-of-line slow sequence returns its changed flags in a `u64`. EL2 dhry +iterations=100 instructions:u: x0 6.145 G -> 4.845 G (two-state 3.448 G, 1.405x; cycles
1.34x -> 1.03x of Verilator two-state), LRM default 7.310 G -> 6.211 G (cycles 1.78x -> 1.45x). Targets (x0 <= 1.15x, default < 1.0x Verilator) are not met; the
rest is live X from the RAM macros (about 1.1 G), copy variables the two-state build forwards (about 0.25 G) and the wrapper/`static_eval` scaffolding.

## Persistent X: cluster size, bail flags, unit entry tests (lane v8-xpers)

Full account: `docs/spikes/v8-xpers.md`. Three changes, all in the four-state emitter (the `--two-state` generated code of EL2 and BlackParrot 1x1 is
byte-identical to the base): a four-state design that starts with X (the LRM default) is scheduled in clusters of 12 steps instead of 32 (`cluster_steps`,
`XCLUSTER_STEPS`; two-state and `--x-initial 0` keep 32; `CARC_CLUSTER` overrides), because a cluster in its slow sequence runs the entry test and the
four-state body of every unit it holds and the I-cache/ICCM read paths of EL2 at the LRM default are slow in 80 % of their cluster runs (instructions fall with
smaller clusters everywhere, cycles only for the X-initial designs: x0 at 12 steps is 9 % slower in cycles); a cluster whose fast branch bails no longer flags
every output group changed (the block diff and the slow sequence's own flags decide for the groups in region blocks; `CARC_NO_BAILFLAGS=1`), which woke the
readers of unchanged outputs at every run; the entry test of a dual unit merges the bitmap bits of its variables by 8-byte word (`CARC_NO_UXWORD=1`).
`CARC_XWAKE=<clusters|all>` (generation time) is the instrument of the run counts: per cluster and input, runs with no input changed, with an input
changed and no output, with an output changed. EL2 dhry +iterations=100 instructions:u: LRM default 5.823 G -> 4.738 G (cycles 1.371x -> 1.235x of Verilator
two-state), x0 4.353 G -> 4.336 G (0.94x), E902 cmark +iterations=20 4.446e11 -> 3.602e11.

## The front end, X-live clusters, wide accumulators (lane v8-xbody)

Full account: `docs/spikes/v8-xbody.md`. EL2 at the LRM default is front-end bound, not instruction bound: against the two-state build it has 3.3x the hot code (dc functions 1.18 MB against 0.45 MB),
14 000 times the iTLB misses, 16 times the decoder redirects and an IPC of 2.34 against 3.27, so 1.2 G of extra instructions (the persistent-X slow path) cost 0.9 G cycles and the dc functions cost 283 M
cycles more at the same instruction count. One default-on change: the four-state body of a unit that fills a wide variable piece by piece keeps it in a local and stores the planes and the X-present bit
once (`qacc.rs`, `CARC_NO_QACC=1`; EL2 default 4.721 G -> 4.659 G instructions, -2.4 % cycles; two-state generated code byte-identical, x0 and E902 no worse). Two opt-in modes, both
deterministic (same file, same generated code, same binary): `CARC_XLIVE=<profile>` (profile from `tools/xlive_profile.py` over a `CARC_XSPEC_STATS=1` run of the same build) puts the units that run
their four-state body often into clusters of 4 and the others into clusters of 16 with the guard of the live ones hinted as taken (EL2 default cycles -5.5 %; E902 does not benefit), and
`CARC_RUSTC_PGO_GEN`/`CARC_RUSTC_PGO_USE` (`tools/bench/pgo_rustc.sh`) build the generated crates with rustc's profile-guided optimisation (EL2 default cycles -14 % with a profile of another program,
-18 % with a profile of the measured run). The default stays at 1.24x of the Verilator two-state cycles; with both opt-ins 1.059x.

## Persistent X, huge-page text (lane v8-xlive)

Full account: `docs/spikes/v8-xlive.md`. At the LRM default VeeR-EL2 holds X in 4 745 variables for the whole run (never in a turn: the census `CARC_XCENSUS=1` samples the
X-present bitmap at the end of every evaluation; 10 014 more are X only while reset settles, about 200 flip) and **27 clusters of the RAM read cones (I-cache, ICCM) are 0.55 G of
the 4.51 G instructions**: a slow cluster runs every unit of it, 72 % of the four-state unit runs have no input changed since the unit's last run (`CARC_XUNIT=1`), and nothing static separates them:
a per-unit input memo of the four-state body (+5 % instructions, 13 385 units; no gain above 600 bytes either) and the cone of the X sources by construction (precision 0.04, 1.0 M of 3.6 M slow
runs outside it) were measured and removed. One change lands: the generated `main` first replaces its own text mapping by a copy on transparent huge pages (`carcilator_rt::hugetext`,
`mremap(MREMAP_FIXED)` at the same address, no privilege, `CARC_NO_HUGE_TEXT=1` leaves it out): iTLB second-level misses 4.8 M -> 0.56 M, EL2 default cycles -3.3 %
(1.186x -> 1.146x of Verilator two-state), BlackParrot 1x1 two-state -4.0 %, E902 -1 %, x0 and two-state equal; instructions unchanged. The target (default below 1.0x) is not met.

## Persistent X, writer-set unit marks (lane v9-xram)

Full account: `docs/spikes/v9-xram.md`. The 27 RAM read-cone clusters of EL2 at the LRM default (0.56 G of 4.51 G instructions) are slow in every run because of X inputs that never change (RAM macro
outputs, 0 of the X sources move) while a known input (the fetch address and enable pipeline) changes; 72.6 % of their 3.0 M unit runs have every input plane equal to the unit's previous run, and in 66 % of
their runs an output really changes. One mechanism lands, **opt-in** (`CARC_UMARK=1`, `CARC_NO_UMARK=1` wins): a bit of `s.um` per dual-unit step of a cluster with a guarded slow sequence, set by the writers
together with the reader cluster's dirty bit (`marks_parts` kind `"um"`) and by an earlier step of the same cluster that ran; the slow sequence runs a step only when its bit is up. It is exact (reducer
`umark_cone.sv`, native equals the interpreter; two unsound switches show the reducer sees the defects) and with the 25 census clusters chosen it removes 81 M instructions (-1.8 %) and 4-5 % of the
cycles; every choice a generator can make without a profile (body size, cone depth from the array-reading clocked units, wide variables) pays as much as it costs or less (+0.06 % to +9.4 % instructions).
The generated code of every default configuration is byte-identical to the base; the target (EL2 default below 1.0x of Verilator two-state) is not met (1.148x).

## Four-state cluster overhead, whole-design accounting (lane v9-xdcx)

Full account: `docs/spikes/v9-xdcx.md`. No behaviour changes; the default stays at 1.150x of Verilator two-state cycles (1.8029 G against 1.5673 G, min of 15 interleaved). The whole-design attribution (AMD IBS op
sampling of a line-tables build, classified by inline frame and generated-source column: `tools/bench/perf_symb.py`, `perf_kinds.py`) finds no single item above 3 % of the run: the `dcN_x` slow sequences are 10 % of the
instructions (a third of that the units' own fast bodies, 6.8 % machinery: entry tests 2.6 %, frame 1.6 %, output compares and snapshots 1.8 %), `_s` bodies 11 % of the ops (six units are 39 % of them), and the
per-cluster machinery shared with x0 (marks 9 %, dirty walk 4.5 %, guards 2.8 %, snapshots and diffs 3.4 %) is 20 %. Measured and dropped: unit marks at 32-step clusters (5.65 G instructions without,
5.64-5.79 G with marks), static X-live sets (wide bodies, big bodies: +2.3 %) and a static RAM cone with larger clusters elsewhere (+7 % to +19 %). Bound: a zero-cost slow path leaves about 1.0x at 12-step clusters.

## Executed code footprint (lane v9-xfoot)

Full account: `docs/spikes/v9-xfoot.md`. The target (default below Verilator two-state cycles) stays unmet: 1.144x-1.148x (base 1.135x-1.151x, min of 15 interleaved, two quiet sets). The default executes 949 KB of 64-byte lines
(Verilator 247 KB, our two-state build 453 KB, x0 873 KB; LBR, `tools/bench/lbr_*.py`); 405 KB of it runs less than once in ten evaluations and is 7 % of the instruction fetches, the share that is served from beyond the L2
(`ic_cache_fill_sys`: 0.1 M at 453 KB, 6-9 M at 873 KB, 16-27 M at 949 KB: a cliff). Two profile-free static rules land (default-on for designs over 4 MB of generated source): the whole text on huge pages whatever ASLR does
(`-z max-page-size=0x200000`, `hugetext::plan`: L1 iTLB misses 9.8 M -> 0.0005 M, and the explanation of the `if2m` variance) and the cold functions (`dc<N>_x`, `u<d>_<u>_s`) in a section of their own
(`.carc_cold`: `ic_cache_fill_sys` median -22 % to -33 %, median cycles -1 % to -2 %, minimum cycles inside the noise). Measured and dropped: `opt-level = "s"` for the four-state crates (instructions +36 %), software prefetch of
the next dirty cluster (no fewer fills), data on huge pages. Left: layout by line hotness (29-33 % of the L2 sets hold more than 8 executed lines; needs a profile), shared code across identical instances, a compact slow path.

## Shrinking the executed footprint (lane v9-xslim)

Full account: `docs/spikes/v9-xslim.md`. No behaviour change; default stays at 1.146x-1.151x. The cycle gap to Verilator two-state is instructions x1.063 times IPC x1.078 (both front-end bound alike), not beyond-L2 fills. 58 % of the clusters (53 % of cluster bytes) run under 0.1 times per evaluation but the static activity estimate cannot name them. Profile-oracle slow-only clusters raise fills and instructions; oracle not-inlining of rare clusters is -0.7 % at best; static inline budgets and `_s` opt-level 2/3 are noise. Shared-instance code is bounded at 5-9 % of the footprint and not prototyped.

## Top-down stall attribution (lane v9-xtop)

Full account: `docs/spikes/v9-xtop.md`. A measurement lane; no behaviour change. At this base, on one testbench (`work2`) and one session, min of 15 interleaved cycles: default 1.14x of Verilator two-state, x0 at 32-step clusters 1.025x
(x0's own default), **x0 at 12-step clusters 0.990x**, our two-state 0.71x; E902 cmark at the LRM default 1.303x. The brief's x0@32 = 0.93x came from a x0 crate built on the stock testbench (TRST held): on `work2` it is 1.025x,
so x0@12 is faster than x0@32 (IPC 2.57 against 2.89, but 14 % fewer instructions). The default's gap to x0@12 is instructions only (same IPC); its gap to Verilator is 1.063x instructions times 1.07x IPC, and in
dispatch slots it is all front end (+0.253 G cycles; the backend is 0.110 G better than Verilator's). The 12-step machinery (dirty walk 140 M cycles at 1.05 cycles per added instruction, guard, marks) is where the IPC
falls; the cluster functions cost the same cycles at 12 and 32 steps with 494 M fewer instructions. Measured negative: 8-byte loads for the output compares (store-forwarding of `w_put`'s two stores: IPC unchanged).
Bounds: persistent-X removal 0.99x, plus x0@32's IPC 0.88x. No static lever is named.

## OpenPiton 1x1 at the LRM default: not X cost (lane v9-opx)

Full account: `docs/spikes/v9-opx.md`. v9-xbfix's OpenPiton 1x1 default was 4.3-7.0x Verilator two-state (dhry 7.0x); the profile showed that most of it was not the persistent X (3 702 variables never leave X, the X work is
`dc_x` + `_s` = 17 % of the steady state) but two generator gaps: **46 % of the instructions were `BitVec` code** of four-state bodies computing powers (`(2 ** l1) - 1` with a known loop counter, 20 %) and case ranges
(`case (x) inside [lo:hi]` of cva6's decoder, 17 %) whose operands were all known, and **8 units were refused** ("four-state parameter or result wider than the typed limit": cva6's 6 434-bit `ariane_cfg_t` constant passed to
`is_inside_execute_regions`) which made 71 instead of 22 units event-kernel processes (29 % of the instructions plus the static/dynamic boundary). Three default-on changes (off switches `CARC_NO_QKNOWN`, `CARC_NO_CONSTARG`,
`CARC_NO_ARRSYNC_CHUNK`): known operands of power/range/unary `BitVec` operators computed in machine words (`qp::Qn::bin_bv/un_bv/case_range`), wide literal arguments of `automatic` functions bound into a copy of the
function (`carc_opt::cargs`), `arr_sync` comparing eight elements per step. dhry per iteration 272 M -> 73.5 M instructions (two-state 48 M, Verilator 54 M); full tests, CPU seconds against Verilator in the same run:
hello 2.3x -> 1.4x, dhry 7.0x -> 2.5x, token 4.3x -> 1.54x, fib 4.8x -> 1.51x, stdout identical; `--two-state` 4.26 -> 4.17 G, x0 11.89 -> 5.96 G (dhry 60). E902 and EL2 generate byte-identical crates. The target (below 1.0x) is
not met: IPC (1.6 against Verilator's 2.7: 163 M L1d and 25 M L1i misses, 47 M branch misses) and the X slow path remain.

## Array event controls and OpenPiton cache RAMs (lane v9-arrwk)

Full account: `docs/spikes/v9-arrwk.md`. Two native bugs fixed: `always @(mem[k])` (any level-sensitive unit that is not a function of its event terms) ran on every pass of its four-state dual cluster because the cluster's fast branch inlined the unit's `_f` body past the
wrapper that compares the event terms (101 wakes against the LRM's 5-6; `CARC_NO_LEVEL_GUARD=1`), and a level term over a two-plane array element was typed with the logical instead of the packed width (rustc E0308 for 32-bit and four-state 64-bit elements). Three default-on
changes cut OpenPiton's kernel boundary (`CARC_NO_NOTIFY_SKIP`, `CARC_NO_ELEM_SYNC`, `CARC_NO_WIDE_ARR_EVENTS`: the four cache RAM arrays become static units): dhry per iteration 73.5 M -> 71.2 M instructions, boot 1.081 G -> 0.812 G (Verilator 0.991 G), full-test CPU seconds
against Verilator hello 1.4x -> 1.2x, dhry 2.5x -> 2.43x, token 1.54x -> 1.43x, fib 1.51x -> 1.44x; E902 cmark and EL2 dhry instructions unchanged. Target not met (Verilator 54 M per iteration).


## Constant-X folding and `@*` over arrays (lane v9-xconst)

Full account: `docs/spikes/v9-xconst.md`. `carc_opt::seqconst` now proves **F facts with an X/z initial value** (a variable that starts at X, LRM 6.8, and is only ever written X; undriven nets are the constant z, LRM 6.6; arrays of
four-state elements only written X), with the four-state edge table of LRM 9.4.2 for the settle; K facts of X/z-initial variables exist behind `CARC_XCONST_K=1` (they cost +1.1 % on E902, +2.1 % on EL2). Default result: probe 3.64 G -> 2.58 G,
EL2 dhry -1.9 % (0.986x Verilator), E902 and C906 unchanged in instructions with 5-9 % fewer branch misses; `CARC_NO_XCONST=1` is the old rule. Part 1: v9-arrwk's 1002-vs-501 `@*` over-wake does not reproduce on this base; 9.4.2.2 adds identifiers, so waking on any element of a run-time-indexed array is the specified behaviour.

## Structural X-freedom census, trigger sampling (lane v9-xfree)

Full account: `docs/spikes/v9-xfree.md`. `carc_schedule::xfree` proves a four-state variable X-free by structure (known declaration initialiser, X-free stores to the whole variable; `CARC_XFREE_CENSUS=1` prints the
tiers). On E902, C906, EH1, EL2 and BlackParrot it proves 4, 4, 0, 0 and 137 cells of 7 744-30 723 and no clocked unit, so the per-unit two-state wrapper has nothing to apply to; the item stops. Plane-direct trigger
sampling is closed too: after v9-xsched `static_eval` is 11.7 % of EH1 asic (1.52 G of 13.03 G; two-state 1.09 G) and 2.84 % of C906 (24 % before), the probe's remaining gap is `crun`. No generator change.

## Non-idempotent comb units and the per-instance fold (lane v9-heldwk)

Full account: `docs/spikes/v9-heldwk.md`. A static combinational process whose body keeps state (`n = n + 1`, an accumulator, a `static` variable of a called function) re-ran whenever a mark of something it read was set: its cluster ran (members run together), or an array store marked it
without comparing the element (102 runs against the interpreter's 1 / 27; LRM 9.4.2: only a value change resumes an event control). Such a unit (`reads - covered` overlaps `writes`, `__V*` bookkeeping excepted) is now event-driven (`DynReason::NonIdempotent`, off switch
`CARC_NO_NONIDEM=1`); `Unit::covered` follows chains of constant extracts so a 2-D packed `f[i][j]` read after its write is not mistaken for one (`CARC_NO_DEEP_NEEDED=1`). No benchmark design changes (generated crates byte-identical on E902, C906, EL2, EH1, BlackParrot, OpenPiton).
Part 2: the premise was wrong, every benchmark design is flattened before `seqconst` runs, so the fold is already per instance (OpenPiton 1x1: 1 130 constants). Finding: that fold costs OpenPiton dhry +2.5 % instructions (5.973 G -> 6.122 G, `CARC_NO_XCONST=1` is the old rule).



## XuanTie-C906 at the LRM default: boot, footprint (lane v9-c906)

Full account: `docs/spikes/v9-c906.md`. At this base C906 memcpy is 1.26x Verilator's instructions per iteration (52.5 M against 41.5 M; cmark 1.09x), no longer the 1.75x of v9-bench; the persistent X (8 284 variables
never reset: VPU, LSU, JTAG DTM) costs 3 % of it (x0 is 50.8 M), the four-state machinery the rest (x0 against two-state: 1.9x), in classes none of which is above 14 %. IPC 1.2 against 2.1 comes from the executed
footprint (1 378 KB of 64-byte lines against two-state's 645 KB, over the 1 MB L2: 560 M fills from beyond L2 per 101 iterations against 5 M). Two default-on rules remove the **boot** (5.47 G against Verilator's 2.06 G, two-state
0.66 G): a blocking part-select store of a typed value into one element of a four-state array by an event-driven process writes the element's planes in place (the testbench program loader `mem[i][7:0] = x` went through
`BitVec` reads, merges and conversions; `CARC_NO_DYNQ_ELEMBITS=1`), and a large four-state array starts as X through a zeroed allocation and a vectorised fill (`filled_vec`; `vec![0xff00u16; N]` is `Vec::extend_with`,
33.5 M elements at 24 instructions; `CARC_NO_FILLED_VEC=1`). C906 boot 5.47 G -> 1.72 G, memcpy 700 iterations 41.8 G -> 38.1 G (-9.0 %, cycles -12.7 %), cmark +1 -9.1 %, E902 cmark boot -2.6 %, EL2 and EH1 asic neutral,
stdout identical. Measured and dropped: wire folding (`CARC_GATE=big`) on C906's 477 KB state (units -20 %, instructions +5 %). The steady-state target (default below Verilator) is not met.

## The X-free branch of a clocked unit's arm (lane v9-crun)

Full account: `docs/spikes/v9-crun.md`. At the LRM default every output of every clocked unit paid the four-state wrapper even when nothing the unit touches holds an X (the `crun`/`ccm` arms: per output a snapshot, an
X-present test and an unknown-plane load before the call, the test again and a plane compare after it, a store check in the fast body, a shadow with `nb`/`xb` tests for a target read after a store). Three default-on rules
(`CARC_NO_XARM=1`, `CARC_NO_XARM_S=1`, `CARC_NO_XARM_BIT=1`): one test of the X-present bits of the unit's inputs, its stored variables and its NBA shadows; when clear the arm is the two-state arm (fast body inlined with no
store check, value planes snapshotted and compared, no unknown plane read) and the commit of an arm whose targets are all clean copies the value planes alone; a dispatch bit whose units all have such a branch gets one guard
over all of them. Probe `v9b_crun_x.sv` 9.76 G -> 6.73 G (two-state 3.86 G). C906 memcpy slope 52.1 -> 48.4 M per iteration (-7.0 %, 1.27x -> 1.18x Verilator at 700 iterations), cmark slope 31.5 -> 29.3 G (**1.01x** Verilator),
branch misses -27 %, executed footprint 1 346 -> 1 288 KB (arms 562 -> 479 KB); EH1 asic -3.0 % instructions (cycles -6.5 %, noisy), E902 cmark -3.4 %, EL2 -2.1 %; stdout identical. Reducer `xarm` (native == interpreter
with `CARC_XB_CHECK=1`, off switches, `CARC_XARM_UNSAFE=noguard`). Left: the NBA shadow + `ccm` of units that read a target after storing it (two-state stores through a local).

## BlackParrot at the LRM default: plane-closed runs in the slow sequence (lane v9-bp4s)

Full account: `docs/spikes/v9-bp4s.md`. Attribution (cmark +iterations=1): the LRM default is 2.61x Verilator's instructions (106.1 G; x0 1.93x, `--two-state` 1.06x) and 26x its branch misses; 32 % of the 280 M cluster
runs are slow and the slow clusters are bit plumbing (selects, copies, bitwise operators of `bsg_encode_one_hot`/clz/mux trees in the FP and integer pipes: 95 % of `dc<N>_x` and 89 % of the four-state bodies are plane-closed).
The 9 124 persistent X variables are X from the first evaluation (unwritten register files and memories, `BSG_UNDEFINED_IN_SIM`, unreset flops) and are genuine LRM behaviour. One default-on rule (`xq.rs`, `CARC_NO_XQ=1`
off, `CARC_NO_XQ_RUNS=1` without the bitmap split): a run of consecutive plane-closed units of a guarded slow sequence is one test of the unknown planes of its inputs and two arms, the planes-only inline bodies back to back
(planes stay in registers, one bitmap maintenance per variable at the end) or the fast bodies. BlackParrot cmark 105.8 -> 98.4 G instructions (-7.0 %; 2.61x -> 2.42x Verilator), dhry 41.5 -> 39.0 G (-6.1 %; 2.40x -> 2.26x),
branch misses about halved, x0 -2.0 %, `--two-state` source byte-identical, E902 cmark -0.20 %, EL2 dhry -0.99 %; the target (below 1.0x) is not met: `dc<N>` is 44.8 G against 29.3 G in the two-state build.
Two traps: unconditional bodies (no test) regress E902 (+0.34 %) and EL2 (+0.71 %), and a test per unit breaks the run and costs +8.5 %; `qsel_pl`'s closures were left out of line once the slow sequence held two copies of its
units (+38 %), now closure-free.

## Four-state bit lanes: the four-state schedule was 3.3x the two-state one (lane v9-dcfast)

BlackParrot at the LRM default ran 55 371 static units against 16 867 in the two-state build: `bitlane.rs` (one-bit continuous assignments of a generate loop into word operations; a wire driven by constant slices folded into its
single reader) was restricted to two-state values. It now admits four-state values (both planes per bit: LRM 11.4.8 / 11.4.11 / 11.4.9 / 11.5.1; wires of kind `wire`/`tri`/`uwire` with one driver and variables only; constants with
unknown bits are not merged): 16 952 units, BlackParrot cmark 1 it. 98.380 -> 86.768 G (-11.8 %, 2.42x -> 2.14x of Verilator), dhry 200 it. 38.983 -> 34.431 G (-11.7 %), `--x-initial 0` -9.5 %, Vortex mini -12.5 % of its units; the
other four-state designs fold no lanes (unit counts unchanged) and `--two-state` output is byte-identical. `CARC_NO_BITLANE_X=1` returns to two-state values only. On clusters paired by what they write (118 M of 210 M runs) the four-state cluster
function costs 128 instructions per run against 136 in the two-state one: **the fast branch has no excess left; the rest is the persistent-X slow sequences (+27 G) and composition.** `CARC_CLUSTER=24/32` on the merged schedule: +5.7 % / +12 %.
Account, decomposition tables and the trap (a lane word typed two-state passes BlackParrot's stdout and loses the unknown plane): `docs/spikes/v9-dcfast.md`.



## Data layout of the four-state model state (lane v9-dlayout, 2026-11-13)

Spike: `docs/spikes/v9-dlayout.md`. Two static rules, default on: the X-present counters `s.cx[k]` take the narrowest integer that holds their largest set (`CARC_NO_CX_NARROW=1` keeps `u32`), and
the unknown planes `qx<i>`/`nx<i>` are ordered like the value planes (`CARC_NO_QX_ORDER=1` keeps variable order at the end of the struct). L1d fills from L2 at the LRM default: EL2 dhry -14 to -27 %,
E902 cmark -35 %, EH2 asic dhry -30 %; instructions unchanged, cycles within noise (EH2 -3 %). No static order of the value planes beats another by more than 5 % (the hot fields are interleaved with cold
ones at the grain of a cluster); a hot-aware layout needs a profile. `CARC_LAYOUT_STATS=1` / `CARC_LAYOUT_DUMP=<file>` are generation-time measurement aids.

## One slow run on persistent X (lane v9-xslow)

Full account: `docs/spikes/v9-xslow.md`. Anatomy of a guarded slow run on BlackParrot cmark (279 instructions: plane bodies 104, bitmap maintenance 38, frame 32, unknown-plane snapshot + compare + flags 70).
One change lands, default on (`CARC_NO_XCHG=1` off): the `qput_pl` part stores of a wide plane in the planes-only bodies of a slow run return whether they changed the unknown plane
(`xq.rs` `_qc`, `qp::qput_plc`), replacing the snapshot and the compare of that output. BlackParrot cmark 85.946 G -> 85.159 G (2.12x -> 2.10x of Verilator), branch misses -19 %, dhry -0.41 %;
E902, EH1, EL2 +0.07-0.14 % (a layout effect of the added text: a control with no converted cluster has it too). Compare-at-store for narrow or whole stores and an X-free arm were measured and are worse.

## Field-grain X guard (lane v9-xfield)

Full account: `docs/spikes/v9-xfield.md`. One change, default on (`CARC_NO_XFIELD=1` off at generation time): the guard of a cluster tests, for a variable it reads and for an output it stores in part (a "clean output"), the unknown plane over the
bits its steps read or write (`s.qx<v> & MASK`, limbs of a wide plane; the ranges are the narrowed read sets and the write intervals of the analysis) instead of the one X-present bit of the whole variable, behind one counter load of the
bitmap bits of every variable the guard names (`FastCl::xf`): a struct whose `address_tag` is X for ever no longer sends the readers of its `data_req` to the slow sequence, and a wide wire that a cluster stores 3 bits of no longer
sends that cluster there for the X in the other bits. Exact by construction (the planes themselves are tested; the bitmap and its counters are untouched, so `CARC_XB_CHECK=1` has nothing refined to check); reducer
`xspec.rs field_grain_guards_test_the_read_bits_of_the_unknown_plane` (red with the switch off in a structural count, red with `CARC_XFIELD_UNSAFE=lowbit`). Bound from the census (slow runs whose every fired variable is X only outside the
bits the cluster reads): OpenPiton dhry 29.6 %, BlackParrot cmark 58.7 %, Vortex 0 %. Instructions: BlackParrot cmark -18.9 % (cycles -21.9 %), OpenPiton dhry -2.4 % per iteration, Vortex saxpy -2.45 %, E902 cmark -0.12 %, EL2 dhry -0.66 %.
Generation-time instruments: `CARC_XFIELD_LOG=1|2`, `XCLRD` / `XCLSET` / `XCMASK` lines with `CARC_XCL_STATS=1` / `CARC_XCENSUS=1` (`CARC_XC_FROM`, `CARC_XC_EVERY`). Found on the way: EL2 at the LRM default does not converge in the
base unless `CARC_NO_XCHG=1` (v9-xslow's change flags), see the spike.
