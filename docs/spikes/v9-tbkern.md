# v9-tbkern: the event-kernel testbench path of E902 cmark

Base bf71d1e1 (= integ/v89). E902 `cmark +iterations=2` (511 996 clock cycles), LRM default, stock RTLMeter sources, native only. Instructions are `instructions:u`
(deterministic); cycles are `cycles:u`, min / median of 11 interleaved runs on CPU 5 with Verilator 5.053 two-state in the same set. stdout md5 equals the base's in every
build. Builds: E902 harness 2 (base, final), EL2 and C906 harness builds with the base and the final binary (4 + 2 intermediates, ~2 min each), E902 free generated-crate
rebuilds with line tables for the per-change table.

## 1. Attribution (E902, base binary, perf `cycles:u`, DWARF call chains)

The schedule has 13 501 static units and 6 dynamic ones (`Suspends` 3, `Timed` 2, one split unit). The testbench's samplers (`cycle_count`, `cpu_trans`/`cpu_addr`/`cpu_write`,
the UART divider) are static clocked units. What runs in the kernel per clock cycle:

| process (tb.v / mnt.v) | why dynamic | per cycle | cycles (% of run, base) | what it did per call |
|---|---|---|---|---|
| `tk0`: `always #5 clk = ~clk` (a `Tick`) | `Timed` | 2 toggles | 4.6 % incl. its notification | store, `k.notify(clk, &bvq(..))`: a `BitVec` built from the planes (`from_planes`, 1.8 %), then a walk over the waiters (`check_waiter`/`term_fire`, wake of 2 threads) |
| `tk1`: `always #16.5 jclk = ~jclk` | `Timed` | 0.6 toggle | in the line above | same, nobody waits on it |
| `p7`: `always @(posedge clk or negedge rst_b)` with `#10` before `$finish` on a path never taken (`retire_inst_in_period`) | `Suspends` | 1 run | 3.5 % (re-arm `a7` 2.2 %: two `term_cell(.., &bvq(..))` = two `from_planes`, `subscribe` 0.8 %) | one NBA write (`nba_t`, a queue push) |
| `p2`: mnt.v `always @(posedge clk)` that `$fwrite`s under `gpr_log_enabled` | `Suspends` | 1 run | 0.9 % | tests the plusarg flag, returns |
| `p10`: the finish-address checker (`$display; #10; $finish`) | split unit, static head + dynamic tail | static every cycle, tail never | in the static part | |
| `p3`, `p4`, `p5`, `p22`, `p37`, `p14806`, `p14809` | `initial` blocks (reset, `$readmemh`, file open, plusargs, max-time watchdog, cycles file) | once | `readmem` 0.4 % | |

Runtime paths that dominated (cycles outside the static units, 14.5 % of the run): `Kernel` methods (`notify_now`/`check_waiter`/`term_fire`/`subscribe`/`settle`/`exec_item`/
`pop_active`) 6.7 %, `BitVec::from_planes` 2.5-2.9 %, `real_main` (inlined kernel loop) 2.5 %, the thread functions 1.6 %, queue pushes and allocations 0.5 % + `push_back_mut`
1.3-1.5 %. Two findings explain the cost per call beyond the instruction count: (a) `VecDeque::push_back_mut` is an out-of-line call that receives the 48-byte `Item` through a
stack copy; the item is built with 8-byte stores and loaded with a 16-byte `movaps` (store-forwarding failure: 53 % of that function's samples sit on the load); (b) the NBA queue was
`mem::take`n for every drain, so each time step freed and reallocated its buffer (`malloc`/`cfree`/`finish_grow` in the profile).

Comparison (base binaries, same classes): C906 memcpy has 5 dynamic units (3 `Suspends`, 2 `Timed`, the same testbench shape) and 4.7 % of its cycles in this path; EL2 (TRST-fixed
testbench) has 4 dynamic units (3 `Suspends`, 1 `Timed`) and 1.7 %. Only E902 has `always @(posedge clk ...)` processes that stay event-driven (the `#10` path in `p7` and the
`$fwrite`s of `p2`): in EL2 and C906 the equivalent samplers are static.

## 2. Changes (default on, each with an off switch)

1. **Plane-built notifications and terms** (`notify_q`, `term_q` in `crates/carcilator-rt/src/native/kernel.rs`; emitted by `fast/quad.rs`, `fast.rs` `proc_terms`, `body.rs` `packed_q_root`,
   `body/dynq.rs`, `stat.rs` `notify_call`). A narrow (1-64 bit) four-state variable is told as `Now::Small` when its unknown plane is zero (the waiters' value filter already compares
   planes), else through a `BitVec` as before; a process's event term is an `n4` term built from `lv`/`lu` with a placeholder `last` (`term_hit` compares planes for two such terms).
   Switch: `CARC_NO_TBQ=1` at generation. (The scans `prune_notifies` and `term_cells` now know `term_q(`.)
2. **Vec FIFO queues** (`Fifo` in kernel.rs for `active`, `inactive`, `nba`, `observed`, `reactive`): `Vec::push` writes the item in place (no stack copy, no stall), pops move the
   item out, the buffer survives each drain, the NBA drain runs the items queued so far in place instead of taking the queue. No switch (a data-structure replacement; the
   queue order is unchanged: FIFO, `push_front` for `wake_joined`).
3. **Edge filter** (`Ent::edge`): a waiter that watches one edge of a whole narrow variable with no guard keeps the edge in its list entry; a change that is not that edge (LRM
   9.4.2: `posedge` is 0 to 1/x/z or x/z to 1) only updates the entry, the waiter is not looked at. The term is written back from the entry before it is next examined
   (`sync_term`), so the compared value is exactly what an every-change check would have left. Switch: `CARC_NO_EDGE_FILTER=1` (runtime).

## 3. Results (E902 cmark, free line-table builds, same flags, one run each; instructions exact)

| step | instructions | cycles (single run) |
|---|---:|---:|
| base | 30.392 G | 11.446 G |
| + `notify_q` in the clock toggle (`tk0`) | 29.808 G | 11.525 G |
| + `term_q` in the re-arm (`t7`/`a7`) | 29.166 G | 11.336 G |
| + Vec FIFOs, NBA buffer recycled | 28.927 G | 11.058 G |
| + edge filter | 28.860 G | 10.897 G |
| + pop by moving out, NBA drain in place | 28.688 G | 10.911 G |
| + the same for NBA closures and static-unit notifications (final) | 28.690 G | |

Final binaries, harness builds, min / median of 11 interleaved runs (CPU 5), against Verilator in the same set:

| design / test | base instr | final instr | Verilator instr | base cycles min (med) vs Ver | final cycles min (med) vs Ver |
|---|---:|---:|---:|---:|---:|
| E902 cmark x2 | 30.392 G | 28.709 G (0.950x Ver) | 30.209 G | 1.064x (1.064x) | 1.001x (1.004x) |
| EL2 dhry x1000 | 26.640 G | 26.645 G (0.894x) | 29.796 G | 0.961x (0.975x) | 0.958x (0.964x) |
| C906 memcpy x300 | 15.358 G | 15.111 G (1.070x) | 14.122 G | 2.973x (2.948x) | 2.884x (2.873x) |

E902 instructions are 5.5 % below the base and 5.0 % below Verilator; its cycles reach parity with Verilator (min 1.001x) from 1.064x. EL2's instruction count is +4.9 M (+0.018 %)
with the final binary: the off switches show it is neither the plane-built constructors nor the edge filter (the same 26.646 G with `CARC_NO_TBQ=1` generation and
`CARC_NO_EDGE_FILTER=1` at run time), so it comes from the queue type (inlining of the settle loop); not a hot-path regression, and its cycles are unchanged. C906 memcpy is
1.6 % fewer instructions. (The C906 memcpy cycle ratio against Verilator, 2.9x, predates this lane: at 300 iterations the run is dominated by start-up and is not a target here.)

Event-kernel path (cycles outside the static units) of the E902 run: 14.5 % of 11.456 G = 1.66 G cycles before (`Kernel` 6.7, `from_planes` 2.9, `real_main` 2.5, thread
functions 1.6, queues 0.5), 10.9 % of 10.776 G = 1.18 G after (`Kernel` 6.4, thread functions 2.1, `real_main` 2.0, `from_planes` 0.14, queues 0.11): -29 %. What is left is the
per-cycle wake of `p7` and `p2` (two thread runs), the re-subscription of `p7` and the two clock toggles.

## 4. Verification

* Reducer `crates/carc-codegen-native/tests/sv/xtbkern.sv` (a four-state clock generator, event-driven `posedge`/`negedge`/change waiters over a flag that moves through X and Z and over a nibble
  with X bits, static units reading the same variables; native == interpreter under `CARC_XB_CHECK=1`).
  * `testbench_waiters_and_notifications_of_narrow_four_state_variables_use_the_planes`: the source has `term_q(`/`k.notify_q(` and no `bvq(`-built term or notification; with `CARC_NO_TBQ=1` the reverse.
  * `the_edge_filter_off_switch_gives_the_same_output`.
  * `without_the_term_sync_the_edge_filter_reducer_fails`: with `CARC_EDGE_UNSAFE=nosync` (the filter skips writing the entry back to the term) the output differs from the interpreter's, i.e.
    the reducer exercises the filter and sees the unsound variant.
* Per the speed override no regressions were run; fmt, clippy `-D warnings`, `carcilator-rt` tests and `xspec` once at the end (see the hand-back).

## 5. Not done

* The per-cycle wake of `p7`/`p2` is a thread run per posedge (a re-subscription, an NBA write). A static path for an `always @(posedge clk)` whose only timing control sits on a path
  the analysis cannot prove dead (`p7`'s `#10`) would need that proof; `p2` (mnt.v) is gated by a plusarg read once and never changes, which a runtime-constant fold could remove.
* Persistent subscriptions for `always @(list)` threads (no re-arm per run) change the wake semantics while the body is suspended in a delay; not attempted.
