# Wire substitution and dead-unit removal (lane v8-gate)

Verilator's `V3Gate` replaces a single-driver wire by its expression in the wire's readers and `V3Dead`
removes what no longer has readers; its optimised design therefore has far fewer, larger statements.
Carcilator generated one function, one store, one dirty mark and one reload per `assign a = b;`.
This lane adds the equivalent for a design that is one Definition and one instance (a plain top
module, or a hierarchy flattened by `carc_schedule::flatten`, which is the path E902, C906 and EL2
take).

## Where it lives and why

* `crates/carc-opt/src/gate.rs`: the IR transform. Pure CIR rewriting, no analysis types.
* `crates/carc-codegen-native/src/gate.rs`: decides what the transform may touch, from the real
  `carc-analyze` units and the `carc-schedule` placement, and re-optimises the patched bodies.
  `design.rs::emit_planned_in` runs it just before `stat::plan`.

Why not inside `carc_opt::optimize`: that pipeline runs per Definition before flattening and has no
schedule, but whether a reader of a wire is event driven (which decides whether the wire may
disappear) is only known from the schedule. Why not inside `carc-schedule`: the schedule is an
input, and the transform is an IR rewrite followed by planning the rewritten design again.

## Rules (a wire `w` driven by process `P`)

1. `w` is written by exactly one whole-variable blocking `Write` in `P` and mentioned nowhere else
   except as a plain whole-variable `Read` in the body of a process (no part select, event term,
   sensitivity, function, initialiser, call argument, ...).
2. `w` is not observable: not a top port, not `public`/`forceable`, not traced (when tracing is on
   every variable not marked `no_trace` is kept), no initialiser, a plain `wire` or variable of a
   packed type. With `--vpi` or any `force` in the design the pass is off.
3. `P` is a statically scheduled, acyclic, stateless combinational unit and a straight-line pure
   expression (one block, reads, constants, bit ops; the written value has the variable's type).
4. Every reader is a statically scheduled stateless combinational or clocked unit (never an `initial`,
   `final`, level-sensitive, latch or event-driven one), does not wait between the read and its start,
   and does not write (blocking) bits `P` reads. A non-blocking write is no conflict: it lands after
   every read of the unit. The check is bit precise (`AccessSet::overlaps`).
5. Cost: substitute when the expression has no arithmetic (copy, constant, select), has at most
   `CARC_GATE_DUP` (default 2) arithmetic ops times the extra read sites, or has one read site.

Exactness argument. The static schedule keeps `w == f(inputs)` whenever a static unit runs: inputs
changed by event-driven code are consumed by `run_dirty` before the clocked sampling, and NBA commits
are followed by a settle. So a static reader sees the same value from `Read(w)` and from the
expression's own reads, in two-state and four-state alike (the cloned ops are `P`'s own). An
event-driven reader would see a different event order (it is woken by `w`, not by the inputs), a
static `initial` would see `w` before its first evaluation, so none of them is eligible, and neither
is an event term. All readers of a wire are patched or none: a wire a reader cannot take keeps its
driver. Variables are handled consumers first, so a chain collapses in one sweep; a variable that
nobody reads is dead and its driver goes (V3Dead), as do units whose every written variable is unread.

Fixed point with the planner. The planner can still make a unit event driven (an emission failure,
or the schedule of the rewritten design). `emit_planned_in` compares the dynamic set of the final
plan with the schedule of the original design; a unit that was static and is not any more is treated
as event driven from the start and the pass runs again (at most 6 rounds), otherwise the original
design is emitted. Every emitted gated design therefore has exactly the original's static/dynamic
split for the surviving units.

Switches: `CARC_NO_GATE=1` (same-binary A/B), `CARC_GATE_DUP`, `CARC_GATE_SINGLE`,
`CARC_GATE_CENSUS=1` (prints the census below for the design being generated).

## Verilator code read

`V3Gate.cpp` (`GateVarVertex`/`GateLogicVertex`, `consumeReaders`, the simple-wire inlining decision),
`V3Dead.cpp` (`deadifyAll*`). Departures: eligibility comes from carc-schedule's static/dynamic
classification instead of a dataflow-graph heuristic; four-state exact; observation rules above.
