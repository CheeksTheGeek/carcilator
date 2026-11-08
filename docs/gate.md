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

Modes (v8-vx3): the default is **copy mode** (`DUP=0`, `SINGLE=0`: only wires whose driver has no arithmetic, i.e. copies,
constants and selects; port connections of a hierarchy). A reader of a copy wakes on exactly the changes of the wire it
replaces, so no value-change cutoff is lost. `CARC_GATE=1` is the full pass (`DUP=2`, `SINGLE=200`, measured +22 % instructions on
E902 and off by default for that reason), `CARC_NO_GATE=1` switches the pass off.

Switches: `CARC_NO_GATE=1` (same-binary A/B), `CARC_GATE_DUP`, `CARC_GATE_SINGLE`,
`CARC_GATE_CENSUS=1` (prints the census below for the design being generated).

## Verilator code read

`V3Gate.cpp` (`GateVarVertex`/`GateLogicVertex`, `consumeReaders`, the simple-wire inlining decision),
`V3Dead.cpp` (`deadifyAll*`). Departures: eligibility comes from carc-schedule's static/dynamic
classification instead of a dataflow-graph heuristic; four-state exact; observation rules above.

## Census (before the pass; `CARC_GATE_CENSUS=1`, flattened design, generator run of this tree)

| | E902 | C906 | EL2 |
|---|---|---|---|
| processes (units) | 14,810 | 47,714 | 18,793 |
| variables | 14,826 | 44,400 | 31,949 |
| variables with exactly one whole blocking writer (single-driver wires) | 4,977 | 18,333 | 9,873 |
| their driver shapes: pure copy / constant / tiny (<=4 values) / straight-line / control flow | 1,045 / 580 / 1,833 / 1,517 / 2 | 3,996 / 1,011 / 6,866 / 6,446 / 14 | 272 / 250 / 3,690 / 5,644 / 17 |
| kept: used as an event term or sensitivity (clock trees, resets) | 453 | 1,872 | 37 |
| kept: too costly to duplicate (`CARC_GATE_DUP` 2) | 472 | 2,342 | 1,083 |
| kept: driver not a static acyclic comb unit | 218 | 0 | 308 |
| substituted (of which no reader at all) | 3,832 (431) | 14,112 (2,377) | 8,369 (1,132) |
| further dead units (every written variable unread) | 467 | 996 | 91 |
| processes removed | 4,299 | 15,108 | 8,460 |

(Partial-select reads of a wire were rare: none of these designs lost a wire to them. Readers that
write an input of the expression were the biggest EL2 loss, 2,148 wires, until the test was made
bit precise and a non-blocking write stopped counting: they are `rvdff` flops whose output feeds the
enable of their own input mux.)

## Measured (same binary `CARC_NO_GATE=1` vs default, `perf stat`, short runs, CPU 14, stdout identical to the
ungated build and, for E902, to Verilator's apart from the iteration count)

| | static units | generated text | instructions | cycles | branch misses |
|---|---|---|---|---|---|
| E902 cmark x3 | 14,752 -> 10,470 (-29%) | 4.60 -> 4.17 MB (-9%) | 77.87 -> 77.80 G | 55.0 -> 54.1 G (noise +-20%) | 502 -> 370 M |
| C906 memcpy x100 | 47,676 -> 32,568 (-32%) | 10.59 -> 9.35 MB (-12%) | 11.06 -> 11.22 G (+1.5%) | 14.30 -> 14.61 G | 185 -> 193 M |
| EL2 dhry x100 | 18,744 -> 10,324 (-45%) | 6.04 -> 5.31 MB (-12%) | 22.64 -> 22.47 G (-0.8%) | 14.95 -> 15.94 G | 116 -> 137 M |

Cycle counts on this shared machine moved by up to 20% between identical runs (E902 cmark: 54-60 G
for the same binary), so only instructions are quoted as a result. The duplication limit was swept on
E902 (instructions G, `CARC_GATE_DUP`): off 77.88, 0 75.51, 1 76.59, 2 76.23, 4 75.75, 8 75.64, 64
81.7, unlimited 160.9: duplicating arithmetic into many readers is what costs, copies are free.

What this says about the plan in `beat-verilator.md`: removing 29-45% of the units removes the
functions, stores and dirty marks of cheap, mostly inactive units, but the instruction count does not
move, because the units that ran every cycle keep the same snapshot/compare/mark bookkeeping and the
folded readers now wake on any input of the folded expressions (the value-change cut-off at the wire
is gone for expressions with arithmetic). The win is code size (-9..-12% text, fewer functions to
compile), not run time. Run time needs the coarse gating of v8-cluster on top of this.
