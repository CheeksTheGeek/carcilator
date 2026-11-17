# v9-step: the per-time-step engine cost of the generated model

Fixture: Servant `qerv`, test `dhry` (`+iterations=1500` for the timings, 300 for the exact counts), build-time self-profile on
(trained on `hello`), base = main b468996c. Instructions and cycles are `perf stat -e instructions:u,cycles:u` pinned to CPU 11
(CPU 27 idle), base and new interleaved, 5 runs, min (median in the table where the spread is above 1 %).

## Where the instructions go (exact, not sampled)

`gdb` single-steps one whole clock (two `static_eval` calls) after 20 000 evaluations and attributes every instruction to its
function (`tools` scratch: a gdb python script over `nm -S`). Base, per clock: **6 506** instructions, of which the engine
(everything that is not the design's own `crun0`/`dw0`/`dc*`/`u0_*` code or the X-flag `xflip`) is about 1 050:

| function | instr / clock (base) | new |
|---|---|---|
| `Kernel::run_inner` (settle, postponed, `next_step`, `tick_quiet`, tick bookkeeping) | 580 | 504 |
| `static_eval` (both calls) | 256 | 291 (now holds the inlined drain loop) |
| `dirty_scan_go` | 114 | 0 (inlined) + `dirty_one` 20 |
| `tk0` + the NBA closure + `nba_t` + slot | ~190 | 188 |
| `sync_out` | ~50 | 49 (one non-empty call per clock; the other three are inline tests) |
| `warns_pending` (`LocalKey::with`) | ~16 | 0 |

(the base figures of the last three rows are read off the earlier profile, the rest are exact counts)

New total: **6 283** per clock (-223, -3.4 %). The brief's "per clock ~2300 instructions" does not match this fixture: `crun0` runs
6.48 M times in the 300-iteration run (one per clock, `perf probe`) and the run is 38.8 G instructions, of which about 15 G are
start-up, so a steady clock is 6.3 to 6.5 k instructions; the engine share is 16 %, not 20 %.

Call counts per clock (probes, 300 iterations): `static_eval` 2, `dirty_one` 2, `tk0` 2, `crun0` 1, `ccm0` 1, `run_dirty_go` 1,
`dw0` 1, `sync_out_go` 1, `static_comb` 0. The "4 `sync_out` per clock" are two per `static_eval` (after the first dirty pass, and
at the end); three of the four found `om` empty. They are now one inline load-and-test each.

## What changed (all in generated code or the kernel, no semantic change)

1. **`dirty_scan_go`**: the match over the dirty inputs sat inside the drain loop, and LLVM hoisted the loads and stores of every
   arm's previous-value field into the loop prologue (6 pushes, about 20 loads for the one clock input a toggle stores: 55
   instructions per call). For a design with at most 8 dirty-input arms (`DIRTY_ONE_ARMS`) the match is now `dirty_one(s, v)`,
   `#[inline(never)]`, and `dirty_scan_go` is `#[inline(always)]` into `static_eval`. Larger designs keep the loop form
   (E902, VeeR-EL2, BlackParrot gained nothing and showed +-0.5 % layout noise with the split). `CARC_NO_DIRTY_ONE=1` /
   `CARC_DIRTY_ONE=1` (generation time) force either form.
2. **`run_dirty` / `sync_out`**: the empty test is inline (`if (s.dm[0] | ..) != 0 { run_dirty_go(..) }`, same for `om`), the
   loop and the dispatch stay out of line. `CARC_NO_EMPTY_GUARD=1` restores the calls. Not with the profiling counters.
3. **The clock toggle**: `tk<pid>` of a lone `always #d clk <= ~clk` now calls `Kernel::nba_t_tick(w, f, v, lsb)`, which applies the
   one write in place when the slot path of `run_inner` would apply it at once (same conditions: in a lone tick step, slot and NBA
   queue empty, active/comb/inactive empty, no pending static evaluation, no error status) and otherwise is `nba_t` unchanged. No
   slot store/load, no indirect call, and the closure inlines into `tk0`. The generator has exactly one write (checked by
   `clock_gen`), so no other write can observe the early apply. `CARC_NO_TICK_INPLACE=1` restores the slot path.
4. **`WARN_ANY`**: a process-wide `AtomicBool` (Relaxed) instead of a thread-local `Cell<bool>`; the thread-local was not inlined
   (`LocalKey<Cell<bool>>::with`, a 30-byte function called from `drain_warns` at every step). One generated binary runs one
   simulation thread, so a global flag is as exact as the thread-local was; `WARNS` itself stays thread-local. Servant: -1.3 G
   instructions, -0.5 % cycles against keeping the thread-local (measured with a build of each).

## A bug found on the way (not in the brief)

b468996c made `Kernel::drain_dirty` borrow the kernel for the whole drain, but the arms of a hierarchy design call `ein0(s, k)`:
the generated crate does not compile (E0500/E0501) for a design with input-event arms: 8 `static_path` tests were red in this
tree before the fix (7 uncompilable crates; `dirty_scan_dispatch_is_a_decision_tree` reads the text of the wrong function). The
arm text is unchanged from b468996c, so they are red there too (not re-run at the base). New `Kernel::drain_dirty_k(|k, v| ..)` hands the
kernel to the closure (the inputs stored before the call run in store order, ones an arm stores wait for the next call: the old
`take_dirty` semantics); `drain_form` picks it when an arm names `k`. All 127 `static_path` tests pass.

## Numbers (self-profile on, min of 5; `ver` = Verilator 5.053, same plusargs; all stdout md5 equal to Verilator's)

| design / test | base cycles | new cycles | base instr | new instr | Verilator cycles / instr |
|---|---|---|---|---|---|
| Servant qerv dhry (1500) | 35.45 G | **34.17 G (-3.6 %)** | 133.25 G | **128.25 G (-3.8 %)** | 32.34 G / 107.89 G |
| VeeR-EL2 dhry (1500) | 12.21 G | 12.23 G (+0.1 %) | 35.95 G | 35.90 G | 16.11 G / 43.99 G |
| XuanTie-E902 cmark (15) | 55.38 G | 55.32 G (-0.1 %) | 173.74 G | 172.79 G | 76.48 G / 215.65 G |
| BlackParrot 1x1 cmark | 110.42 G | 111.40 G (+0.9 %; median +0.5 %) | 284.56 G | 284.19 G | 80.36 G / 238.13 G |

The Servant gap to Verilator in cycles went from +9.6 % to +5.7 %, in instructions from +23.5 % to +18.9 %. BlackParrot's
+0.5 to +0.9 % is inside its 1 to 1.5 % run-to-run spread and moves with the build (a variant with only the `WARN_ANY` change
and one with the thread-local restored measured -0.5 % to +0.4 % around the base, branch misses 220 M to 240 M in all
variants): code layout of the self-profiled build, not a path this lane changed (BlackParrot has more than 8 dirty arms, so
none of 1 and 2's loop changes apply to it beyond the inline empty tests, whose instruction effect is -0.13 %).

## Not done, and why

* Candidate 2 (hoist `static_eval`'s first-call / late-static / `cfire` flags): the steady-state call is about 70 instructions of
  flag loads and tests, then the trigger code; without a combined "steady" flag word it is 20 to 30 instructions per call at
  most (0.4 % per clock). Left.
* The rest of the engine is `run_inner`: about 250 instructions per time step, almost all of it one-field emptiness tests of
  queues and optional features (the pop chain of `settle` twice, `postponed`, `end_step`, `next_step`, the 11 tests of
  `tick_quiet`). Cutting it needs a "nothing is registered" summary word maintained at every registration point
  (strobe, monitor, dumper, `lrm`, `ports`, diag), a kernel-wide change that deserves its own lane.
* The X-flag `xflip` (160 per clock, five calls) and the design's `crun0`/`dw0` are not engine.

## Tests

* `delay_nba::lone_nba_clock_generator_applies_in_place_and_equals_the_interpreter` (new, `tests/sv/nba_clkgen_lone.sv`): a lone
  NBA clock with a flop, an event thread, a combinational reader and a timed `initial` waking at the toggle's instants; native
  equals the interpreter, the source uses `nba_t_tick` and `dirty_one`.
* `static_path`: 127 pass (8 were red before the `drain_dirty_k` fix), `typed` 7, `delay_nba` 4.
* `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 247 passed, 2 ignored (1849 s). fmt and `clippy -D warnings` on carc-codegen-native and carcilator-rt clean.
