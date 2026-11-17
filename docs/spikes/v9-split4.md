# v9-split4: four-state split units stay static (lane v9-split4, 2026-11-17)

Starting point: the integrator's finding on XuanTie E906/C906/E902 (LRM vs `--two-state`): the testbench watchdog
`always @(posedge clk or negedge rst_b)` (`retire_inst_in_period`, `cycle_count % 5000`, a `#10; $finish` in the failure
branch) is a split unit (a timing control in one branch). The generator logged
`split unit u0_8 stays event-driven: Unsupported("four-state value in the static path (32 bits)")` and forced the unit
dynamic, so every clock paid a kernel notify and an extra activation that `--two-state` does not.

## Cause

`stat.rs` already retries a split unit's continuation (`proc_function` with `split: true`) with the two-plane emitter. That
retry failed with `split unit with a value live across a suspension`: a continuation re-creates only the constants its blocks
use (the static prefix's locals are gone), and `Fast::proc_function` refused every such constant that is held as a `Qn`
(`is_q`). The watchdog's continuation (after the delay) reaches the `retire_inst_in_period <= 32'b0` of the join, a 32-bit
four-state constant. The first error (from the two-state attempt) is what the log printed, which hid the real refusal.

Second site: `hier.rs` (instances beside a static plan) returned `split continuation cannot be emitted` from the two-state
attempt before it tried the two-plane emitter at all. With only the first fix E906 failed there (`emission of the plan
failed: ... split continuation cannot be emitted`); `design.rs` already tried two-plane first.

## Change (default on, no switch: it removes a refusal)

* `fast.rs` `proc_function`: a spilled four-state `Const` is re-created in the continuation prologue like a two-state one
  (`emit_op` assigns the spilled `Qn`/`BitVec` field under `multi`). Only constants qualify, as before; any other value live
  across a suspension still keeps the unit event-driven, so the X planes of `cycle_count`, `retire_inst_in_period` (state, not
  spilled values) survive as they do for every static unit: they live in the module state, not in the frame.
* `hier.rs`: try the two-plane emitter before refusing a split continuation.
* `stat.rs`: the refusal log prints both errors (two-state attempt, two-plane attempt, epilogue) instead of the first.

Test: `xspec_split4.sv` (`tests/xspec.rs::split_unit_over_four_state_state_stays_static_and_equals_the_interpreter`): a
watchdog with `#10` in one branch over 32-bit four-state state that X arrives in (`1'bx` retire, `32'h00ff_xx00` noise), the
failure branch is reached and finishes. Red before (four-state 3 static / 3 dynamic vs two-state 4 / 2), green after (4 / 2);
native equals the interpreter with `CARC_XB_CHECK=1`.

## Numbers (CPU 3, CPU 19 idle, base e5c9fd26 vs new, interleaved, n=5, `perf stat ... :u`, LRM default)

| design / test | base instr G | new instr G | base cycles G min/med | new cycles G min/med | notifies base -> new | activations base -> new |
|---|---:|---:|---:|---:|---:|---:|
| E906 memcpy +iterations=3000 | 176.65 | 170.69 (-3.4 %) | 77.84 / 78.09 | 72.86 / 75.22 (-6.4 % / -3.7 %) | 1.53 M -> 0 (1000 it) | 2.77 M -> 2.01 M |
| C906 memcpy +iterations=3000 | 138.23 | 135.18 (-2.2 %) | 78.22 / 79.37 | 77.35 / 78.21 (-1.1 % / -1.5 %) | 0.80 M -> 0 (1000 it) | 1.41 M -> 1.01 M |
| E902 cmark +iterations=40 | 501.33 | 463.76 (-7.5 %) | 182.29 / 182.43 | 163.59 / 163.92 (-10.3 % / -10.1 %) | 18.58 M -> 0 (20 it) | 33.68 M -> 24.39 M |

Instruction counts are deterministic (min = every run). Build logs of all three no longer contain `stays event-driven` or
`forced dynamic: split unit`. Output of base and new is byte-identical (`cmp`), and the full default-iteration runs
report `stdout identical from Verilator` for the new builds.

VeeR-EL2 dhry and BlackParrot 1x1 cmark: their base generator logs contain no split-unit refusal, so the new code is
unreachable there and the generated source is the same as base (generation-only census on both, not re-measured).

Not done: the E906 gap to `--two-state` beyond this unit (1208.9 vs 661.4 G instr in the integrator's table) is the
remaining four-state machinery (other lanes).
