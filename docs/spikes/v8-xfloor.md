# v8-xfloor: a four-state run with no live X must cost what a two-state run costs

Base integ/v69 668b605f (v8-xport tip). EL2 `dhry +iterations=100`, `instructions:u` (perf stat), CPUs 20-23 (SMT siblings of 4-7: count metrics
only; cycles are noisy and only quoted as min of several runs). Three configurations from the same binary, native-only: two-state
(`--two-state`), `--x-initial 0` ("x0") and the LRM default with the TRST testbench fix ("def").

## 1. Why four-state kept 2284 shadow variables

The two-state emitter stores a non-blocking target without a shadow when the writer is its only writer, a clocked unit, and every other clocked
reader runs before it in the group (`stat.rs`, "non-blocking targets without a shadow": the `direct` list, the readers-before-writer order). The
value goes into a local (`d<N>`) or straight into the field, and the store is a blocking store as far as the commit pass is concerned: there is no
`n<N>` field, no copy-in before the group and no compare-and-copy commit after it. EL2 two-state ends with 8 shadow fields.

For a two-plane variable that list was cut off at the door (`if quad_w(..).is_some() { return None }`: "a two-plane variable is stored whole from the
unit's `Q`, no local copy"), and `Fast::store_qf_src` / `store_qk` refused a direct target. So every non-blocking target of a four-state variable kept
its shadow planes `nv<N>`/`nx<N>` and the `nb` bit, and because the unit's store is conditional or inside a branching body (`self.multi || !whole`:
the `partial` flag) the group copied `nv = qv` (and `nx = qx` under a bitmap test) before every clocked iteration, and committed with a compare and
a copy after it. x0 EL2: 2284 shadow variables, 4 747 copy-in statements, 311 KB of text inside `static_eval` (+0.39 G instructions) and the wide plane
copies behind it.

## 2. The rule now

A non-blocking store to a whole or partial two-plane variable is stored in place, as the planes of a blocking store, when
* the writer is the variable's only writer and a clocked unit that runs once per group, no other clocked unit reads it after the writer's position
  (the existing `direct` eligibility: the readers-before-writer order of the group, `ordered`), the variable is not forced, and the unit has no
  intra-assignment delay or lvalue concatenation on it (`Fast::plan_dq`);
* the writing unit never reads the variable itself (an operation that could read it by a route the scan does not see keeps every shadow). A unit
  that reads its own target (`cnt <= cnt + 1`) keeps its shadow: 24 of the 2284 variables on EL2.

LRM 10.4.2: non-blocking assignments "shall be evaluated in two steps": the right-hand sides are evaluated, and the update is scheduled for the end
of the time step. The in-place store is the second step performed at once; it is unobservable exactly when no other evaluation of the same clocked
set reads the target afterwards (the order rule) and the unit does not read it after the store (the read rule). The comb readers, the event triggers
and the testbench run after the clocked groups, as in two-state.

The change of the target is detected by the unit wrapper (`wrap_q` in `stat.rs`): the value plane is compared, the unknown plane only when the
bitmap bit of the old or the new value is set (a clear bit means a zero plane). A unit stored in place keeps its fast body: the second emission of a
unit with direct targets rebuilds the dual (`_f` + `_s`) with the same direct targets.

Reducers (`tests/xspec.rs`, native == interpreter with `CARC_XB_CHECK=1`): `xfloor_nba.sv` (a swap through two processes, readers written after the
writer, a unit reading its target after the assignment, X to 0 and 0 to X, partial X stores, a memory written with X data and read at an X index,
intra-assignment delays, a flop read only by combinational logic) and `xfloor_dual.sv` (no shadow for in-place flops, the fast bodies stay). Each
rule has a knob that breaks it (`CARC_DQ_UNSAFE=order|reads`, generation time, unsound) and a test that the reducer then differs from the interpreter.
