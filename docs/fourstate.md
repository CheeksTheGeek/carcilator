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
