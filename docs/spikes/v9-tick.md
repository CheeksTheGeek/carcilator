# v9-tick: the event kernel's cost per clock half-cycle (clock generators in SV)

Base 5ffebe79. CPU 5 (21 idle) for every cycle figure, min / median of 11 interleaved runs with Verilator 5.053 in the same set, `instructions:u` exact; LRM default
(four-state) harness builds (`tools/bench/rtlmeter_carc.py`, `RTLMETER_COMPAT=0`; scratch `/mnt/ssd/carc-lanes/v9-tick`). Builds ran on CPUs 4,6,7,22,23 while measuring.
Runtime-only change (`crates/carcilator-rt/src/native/kernel.rs`): the generated code is unchanged.

## 1. Census per simulated half-cycle

Servant serv (one generator, `always #31 wb_clk <= !wb_clk;`, `CARC_RT_STATS=1`): per half-cycle 1 activation (the `Tick`), 1 `static_eval`, 0 notifications; 16.08 M steps
in `dhry +iterations=3`. Base kernel entry points per half-cycle: `run_inner` iteration (end of step: `postponed`, `end_step`, `peek_time`, `run_preponed`, the timed move:
`peek_time` x3 + `pop_timed` = 4 generator scans, the heap peek each time, a 48-byte `Item::Tick` pushed to and popped from the Active queue), `settle` (3-5 loop passes, each the
status test, `pop_active` over comb/comb_late/active, `inactive`, `static_dirty`, `nba`, `observed`, `reactive`), `exec_item` x2 (the Tick, then the queued `WriteT` of the NBA form, a 48-byte
item written by narrow stores and read back by a 16-byte load: a store-forwarding stall, the hottest sampled IP of `settle`), `static_eval` x1, `postponed`, `end_step`.
Instructions (perf, `settle` 7.17 % + `run_inner` 5.21 % + `exec_item` 2.37 % of 55.4 G): about 510 per half-cycle in the kernel of 3 450 in total (14.8 %).

What LRM 4.4/4.5/9.4 needs for a step whose only event is the generator's delay expiry: advance time, run the toggle (Active), its NBA (NBA region) if it is the `<=` form, the
static evaluation the store triggers, then the Postponed region (nothing when no `$strobe`/`$monitor`). No other queue is touched.

HammerBlade 2x1 (two generators, same period, so they tie every step): 113 290 `static_eval` and 415 625 activations per 300 iterations (3.7 per step: the clocks' waiters),
383 646 notifications. The 12 % kernel share there is waiter notification (`notify_now`, `check_waiter`), not the step structure; the rule reaches 80 104 of 113 290 steps and saves little.
EL2: 46 609 of 51 658 `static_eval`s in `dhry +iterations=20` are lone-toggle steps.

## 2. The rule (default on, `CARC_NO_TICKSTEP=1` restores the general loop; read when the kernel is built, grep: unused elsewhere)

`Kernel::next_step` (one pass over the generators and one heap peek instead of four) returns the time of the next step and the first generator due, when the heap's earliest entry is
strictly later; `tick_quiet` is the O(1) emptiness test (comb, comb_late, active, inactive, nba, observed, reactive, preponed, `gq`, no diag, no error status: each a length compare).
When both hold `run_inner` does what the general path would do for an empty Active region with the toggle pushed last: sets the time, `preponed_for`, runs the toggle (`exec_tick`,
the same text as the `Item::Tick` arm) without the queue round trip, and applies the typed NBA write the toggle queued (`nba_t` during the toggle puts the first write of an empty NBA
queue in a slot, `tick_slot`) directly when nothing runs before the NBA region (comb/comb_late/active/inactive empty, `static_dirty` false); otherwise the write goes to the queue
(front, if a boxed write was queued after it). Generators due at the same time (HammerBlade's two clocks): the first by insertion order runs directly, the others go to the
front of the Active region in insertion order, so waiters the first toggle woke run after them, as in the general loop. Everything else (a heap entry at that time: a `#d` process,
`#0`/Inactive, `$strobe`, `$monitor`, `final`, `$finish`, PLI/VPI, a non-empty region, a pending guard) takes the unchanged general loop; the Postponed region, `end_step`, the dumper and
`$finish` handling after the step are the general loop's code, run for every step (so `$monitor`/`$strobe` print exactly where they did).

Reducers (`crates/carc-codegen-native/tests/sv/xtick{alone,mon,0,dyn}.sv`), test `a_lone_clock_toggle_step_takes_the_fast_path_and_equals_the_interpreter` (`xspec.rs`):
native == interpreter with `CARC_XB_CHECK=1` for a generator alone (blocking and NBA forms), with `$monitor` + `$strobe`, with a `#0` process in some toggle steps, and with an
event-driven `@(negedge clk)` process plus a second generator that lands on the same time; the runtime counter (`CARC_RT_STATS=1` prints `tick_steps`) is > 0 with the rule and 0 with
`CARC_NO_TICKSTEP=1` (the structural check is red with the off switch), and the output is the same either way. `common/mod.rs` gained `last_stderr()` for it.

## 3. Experiments

| # | change | result | verdict |
|---|---|---|---|
| 0 | base | serv dhry 60.939 G instr | |
| 1 | lone toggle runs directly (no Active push/pop, one generator scan) | serv 53.88 G (-2.9 %), cycles unchanged: the NBA queue's store-forwarding stall remained | landed |
| 2 | + first NBA write in a slot, applied directly | serv 52.92 G (-4.5 %), cycles -6.2 % (3 iterations, one run) | landed |
| 3 | inline fast `postponed`/`end_step` early returns (skip `mature`, strobe/monitor/postponed tests, dumper tests) | serv +0.9 % instructions, +0.8 % cycles | **negative, reverted** (`mature_viol` is set for such designs, so the test rarely skips; inlining grew `run_inner`) |
| 4 | generators due together (HammerBlade) | tick steps 0 -> 80 104 of 113 290; HB instructions -0.5 % | landed |
| 5 | `exec_tick` `#[inline(always)]`; or a separate copy kept for the general `Item::Tick` arm; or the fast block in an `#[inline(never)] tick_step` | HB cycles +1 % .. +3.5 % in all, rule on or off | **negative, reverted** (code placement: see section 5) |

## 4. Per-change table against Verilator (cycles min (median) of 11, CPU 5; instructions exact; stdout md5 identical base/new in every row)

| design / test | Verilator instr / cycles | base instr | new instr | change | base cycles | new cycles | change | base / Ver (instr, cycles) | new / Ver |
|---|---|---:|---:|---:|---|---|---:|---|---|
| serv dhry +iterations=20 | 42.721 G / 12.391 G (12.537) | 60.939 G | 58.015 G | -4.8 % | 18.665 (18.750) | 17.717 (17.767) | -5.1 % | 1.43, 1.51 | 1.36, 1.43 |
| serv cmark +iterations=1 +max_cycles=3M | 14.407 G / 4.177 G (4.222) | 19.980 G | 19.056 G | -4.6 % | 6.086 (6.120) | 5.813 (5.848) | -4.5 % | 1.39, 1.46 | 1.32, 1.39 |
| qerv dhry +iterations=20 | 13.140 G / 3.886 G (3.948) | 22.577 G | 21.678 G | -4.0 % | 7.241 (7.371) | 6.970 (6.998) | -3.7 % | 1.72, 1.86 | 1.65, 1.79 |
| qerv cmark +iterations=1 +max_cycles=3M | 14.431 G / 4.264 G (4.314) | 24.010 G | 23.086 G | -3.8 % | 7.658 (7.735) | 7.350 (7.403) | -4.0 % | 1.66, 1.80 | 1.60, 1.72 |
| EL2 dhry +iterations=300 (`EL2_tb_top.sv`) | 9.928 G / 3.667 G (3.724) | 8.984 G | 8.967 G | -0.2 % | 3.479 (3.519) | 3.475 (3.533) | -0.1 % | 0.905, 0.949 | 0.903, 0.948 |
| HammerBlade 2x1 amoadd +iterations=6000 | 41.035 G / 15.097 G (15.215) | 50.757 G | 50.506 G | -0.5 % | 27.504 (27.739) | 28.082 (28.249) | **+2.1 %** | 1.24, 1.82 | 1.23, 1.86 |

HammerBlade stdout differs from Verilator's in both builds in the same way (the X-initial `bsg_tag_master`, v9-hb section 1); base and new md5 are equal (`1b2fe037`).

## 5. The HammerBlade cycles

HB cycles rose 2.1 % (min; median +1.8 %) with fewer instructions. The same binary with the rule switched off (`CARC_NO_TICKSTEP=1`) is just as slow (3 000 iterations, 9 interleaved runs:
base 13.75 G, rule off 14.06 G (+2.2 %), rule on 14.02 G (+1.9 %), branch misses 87.0 / 91.1 / 90.9 M), so the rule itself is a 0.3 % gain there and the loss is the placement/inlining
effect of the changed `run_inner` and `Kernel` layout on a 44 MB generated crate (branch misses +4 M). Three variants of the kernel text (`exec_tick` always inlined; the general `Item::Tick`
arm left as the base's own text; the fast block outlined) moved it between +1 % and +3.5 % with no relation to what they do, i.e. layout noise of the same size as the effect. Servant, qerv
and EL2 (small hierarchies) do not show it. Not resolved here; the integrator may want a PGO/BOLT pass (`tools/bench/pgo_rustc.sh`, `bolt.sh`) judged on HammerBlade.

## 6. Not done

* HammerBlade's 12 % kernel share is notification and waiter checks on the two clocks (every toggle wakes tens of waiters), not step bookkeeping; the lone-toggle rule cannot reach it.
* The remaining serv kernel (about 215 instructions per half-cycle: `run_inner` 3.1 %, `settle` 2.4 %, `exec_tick` 1 %): `settle`'s pass over the empty queues after the static evaluation, and `static_eval`'s own call.
