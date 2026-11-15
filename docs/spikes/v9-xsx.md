# v9-xsx: XiangShan mini never leaves reset at the LRM default

Base main 35bc9eb1. Design RTLMeter `XiangShan:mini-chisel6` (SimTop.v from `designs/XiangShan/src/mini-chisel6`).
Builds and runs through `tools/bench/rtlmeter_carc.py` (NATIVE_ONLY, `RUN_MULT=5`, one build per variant), probes in the
interpreter on a copy of `tb.v`. Scratch: `/mnt/ssd/carc-lanes/v9-xsx/`.

## Verdict

**The stall is the design's, not ours: XiangShan depends on two-state or randomised register initialisation, and the LRM
result of the RTL as RTLMeter compiles it is X forever.** Nothing in the generator, runtime or harness defines is wrong.
One real defect of ours turned up on the way (the front end took 35+ minutes on this design, below); it is fixed.

## 1. Which defines does Verilator get, which do we get

RTLMeter's `compile-0/_verilate/cmd` for this design: `+define+PRINTF_COND=0 +define+VERILATOR_5=1 +define+__RTLMETER_MAIN_CLOCK=tb.clock`,
no `--x-initial`/`--x-assign`, no `RANDOMIZE_*`/`INIT_RANDOM`/`SYNTHESIS`. `rtlmeter_carc.py` reuses that argument list
verbatim, so we get exactly those defines (nothing to change in the harness). Consequences in `SimTop.v`:

* `SYNTHESIS` is not defined, so `ENABLE_INITIAL_REG_` is (SimTop.v 41-45) and every module has its `initial` block.
* `RANDOMIZE_REG_INIT` / `RANDOMIZE_MEM_INIT` are not defined, so the `` `ifdef RANDOMIZE_REG_INIT `` part of each initial block (the
  `_RANDOM[..] = `RANDOM` seeding of every register, e.g. LoadQueueReplay 341293-341939) is compiled out.
* What stays is the `if (reset) begin ... end` tail of the block (341940-342088): it zeroes only the performance counters and
  `check_cond_REG_*` (`tb.v` declares `bit reset = 1`, so it is 1 when the initial blocks run). Registers without reset
  and without such a line start as the LRM says (6.8: `logic` is X) and the design never gives them a value.
* Verilator, with its default `--x-initial unique` and no `+verilator+rand+reset`, starts them at 0. That is the whole difference.

## 2. The first state that stays X, and the chain

LoadQueueReplay (SimTop.v, `module LoadQueueReplay` at 335871), the replay pipeline of load unit 0 (unit 1 is identical):

```
337281  reg s1_oldestSel_0_valid_r;                   // no reset, no initial value
336135  reg s2_oldestSel_0_valid_r;                   // no reset, no initial value
337305  wire _lastReplay_WIRE_0 = io_replay_0_ready & s2_oldestSel_0_valid_r;
337306  assign s1_can_go_0 = coldCounter_0 < thr & (~s2_oldestSel_0_valid_r | _lastReplay_WIRE_0) | s2_cancelReplay_0;
337291  wire s0_can_go_1 = s1_can_go_1 | <redirect kill terms> ...          (s0_can_go likewise for unit 0)
341163  if (s0_can_go)                s1_oldestSel_0_valid_r <= s0_oldestSel_0_valid;
341187  if (s1_can_go_0 | _lastReplay_WIRE_0)
341188    s2_oldestSel_0_valid_r <= s1_can_go_0 & s1_oldestSel_0_valid_r & ~(<cancel>);
```

With `s2_oldestSel_0_valid_r = X`: `~X | (ready & X)` is X, so `s1_can_go_0` is X (the `coldCounter` term is a defined 1 after
reset; the `s2_cancelReplay_0` term is 0 until a redirect), so `s0_can_go` is X, the enable of `s1_oldestSel_0_valid_r` is X, and
the enable of `s2_oldestSel_0_valid_r` is X. IEEE 1800-2023 12.4 (if-else): the first statement executes only if the condition "has a nonzero known value"; "if it evaluates to
false (that is, has a zero value or the value is x or z), the first statement shall not execute"; an X enable therefore runs no
assignment (and there is no else), so **no stage ever loads**. Three registers whose load enables are computed from their own X values: the loop is closed and the inputs (all defined,
50 clock cycles of reset) cannot reach it. (In silicon, or two-state, each bit is 0 or 1 and the pipeline drains in a cycle.)
`io_replay_0_valid = s2_oldestSel_0_valid_r` (342371) is then X; the rest is the chain v8-xthru recorded: LoadUnit `s0_valid`, the
load units' sbuffer/lsq-forward valids, `lsq.io_nack_rollback_valid`, `io_mem_to_ooo_memoryViolation_valid` (clock 58),
`redirectGen.io_stage2Redirect_valid` and `io_redirect_valid` (60, observed X at c=70 on the load queue), and the front end's
`pendingRedirect <= stage2Redirect_valid | ~REG & pendingRedirect` keeps the X (LRM 11.4.8: X | 0 = X). Every step is an LRM rule; no
operator is mis-evaluated.

### Proof: seed exactly these four registers and the core leaves reset

Interpreter on a copy of `tb.v` that writes `1'b0` at time 0 to `s1_oldestSel_{0,1}_valid_r` and `s2_oldestSel_{0,1}_valid_r` of
`top.l_soc.core_with_l2.core.memBlock.lsq.loadQueue.loadQueueReplay` and nothing else (LRM default, every other variable X):

| | seeded two of the four (s2 only) | seeded all four |
|---|---|---|
| s2 valid at clock 2 | X again: `s2 <= s1_can_go & s1_valid_r(X)` | 0 |
| load queue `io_redirect_valid` | X from c=70 | **0 at c=70, 100, 200, 400, 800, 1500** |
| `peripheral_0_arvalid` (first fetch from flash) | never | **first 1 at clock 2124** |

(the 2-register run is the evidence that seeding the second stage alone is not enough; the first stage is the root of the loop).
The probe log is `xs/z1.out`/`xs/z2.out` in the scratch dir; z2 runs the four-seed variant.

Reducer for the semantics: `crates/carc-codegen-native/tests/sv/xsx_valid_loop.sv`, test
`xiangshan_unreset_valid_loop_stays_x_until_seeded` in `tests/xspec.rs` (`CARC_XB_CHECK=1`): the same three-register loop, instance
`a` unseeded stays `x` for ever, instance `b` seeded by a hierarchical write at time 0 drains; native equals the interpreter.

## 3. What was ours: the front end

Building XiangShan (`carcilator --interp --binary`, and every build of it) spent 35+ minutes of single-thread time **before the
design was even lowered**: `diag_router::classify` called `slang_accepts::checker_output_connection(d)` (which masks all
comments of the 40 MB source buffer, `mask_comments`) for **every** slang diagnostic, before testing whether the diagnostic was a
multiple/mixed driver or reversed part-select at all. XiangShan emits thousands of warnings under `-Wno-fatal`. Reordering the
conditions (code test first, source scan only for the three codes that need it) takes the front end of this design to
**17 s** (gdb samples of the stuck process: `mask_comments` in 4 of 4). Commit 616c2f19. (Caliptra-class designs had the same cost
at smaller scale.)

## 4. Results, `XiangShan:mini-chisel6`, native-only, one CPU each, LRM defaults versus the Verilator parity switch

Builds: LRM default 1 366 s, `--x-initial 0` 1 295 s (4 jobs, host load 9-16). Verilator = RTLMeter's own `Vsim` of the same checkout.
Status is the harness's: post-hook + stdout against Verilator's, with the harness bound `max(120 s, 5 x Verilator)`.

| test | Verilator CPU / cycles | LRM default (X init) | `--x-initial 0` (Verilator's two-state start) |
|---|---|---|---|
| hello | 1.67 s / 4 804 kcycles | timeout at 120 s, no output past `Iterations` | pass, stdout identical, 1.93 s (1.2x) |
| cmark | 101.6 s / 293 571 | timeout at 570 s | pass, stdout identical, 259.3 s (2.6x) |
| dhry | 122.9 s / 341 981 | timeout at 679 s | pass, stdout identical (`cycle 303088 inst 416430 ipc 1.373957`), 303.7 s (2.5x) |
| microbench | 118.4 s / 352 165 | timeout at 600 s | pass, stdout identical, 301.4 s (2.5x) |

The `--x-initial 0` rows reproduce v8-xthru's dhry numbers exactly (cycle count, instruction count). The 2.5x CPU ratio on the three
long tests is the known throughput gap of the four-state model (v8-xthru: 1.9x the instructions of the two-state model, IPC 0.31), not a
new finding. Not run: chisel3 `hello`/`cmark` (the build budget of this lane was two XiangShan builds; the chisel3 netlists come from
the older FIRRTL flow, so the same unreset-valid pattern is likely but it is not verified).

## 5. Conclusions and what is left

* LRM-correct result: with RTLMeter's defines the design reads X forever (section 2). The simulator is right to stall; making it run
  at the default would mean treating X as 0, which is exactly `--x-initial 0` (the LRM's own initial-value knob and Verilator's start).
  The harness already passes the defines Verilator gets; `RTLMETER_COMPAT=x0` (or the default `--verilator-compat`) is the setting to use for
  XiangShan rows, `RTLMETER_COMPAT=0` rows for this design are expected `timeout`.
* The `docs/bench` / sweep notes for XiangShan should say "needs `--x-initial 0`: design start-up depends on two-state initial values
  (SimTop.v 337281/336135)" rather than "not investigated".
* Open: whether four registers are the *only* X roots (the four-seed run fetches at clock 2124 and keeps `redirect_valid` defined through
  clock 1500 but was not run to the end: the interpreter does about 400 cycles per 3 minutes); the 2.5x throughput gap.
