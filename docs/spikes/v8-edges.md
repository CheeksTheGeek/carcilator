# v8-edges: native correctness bugs found by the v8 lanes

Lane v8-edges on lane/v8-edges (integ/v31). Two items: the lost edge on a bit-select (v8-wide, v8-arrwake)
and `t_fork_finish`. Four separate native root causes came out of the first one and one interpreter bug.

## 1. Edges on a bit-select

Repro (`tests/edges.rs::posedge_of_a_bit_of_a_variable_written_by_an_initial`): `always_ff @(posedge sel[20])`
on a 64-bit `sel` toggled by a delayed `initial`: native n=1, interpreter n=2.

### Root causes (all found with the generated sweep, each with its own A/B switch)

1. **The static trigger source was not in the watch set** (`stat.rs`, `trig_top`). A trigger whose source is not a
   plain variable (`s.v1 >> 20 & 1`) was never added to `trig_top`; only `comb_in` (variables a clocked/comb unit
   *reads*) fed the watch set. The `always_ff` body reads `n`, not `sel`, so `dirty_scan` had no arm for `sel`, a
   store by an `initial` marked `dirty_in(sel)` and nothing asked `static_eval` to sample the trigger: the first
   edge was seen (the time-0 evaluation), later ones never. Not width-specific, not specific to selects of wide
   variables: any non-plain trigger on a variable that only event-driven code writes. Fix: the top-level
   variables a non-plain trigger names are trigger sources (`top_vars_named`), arrays included (the `flag[1]`
   case of v8-arrwake: an element of a 1-bit array is a non-plain trigger too). `CARC_NO_SELECT_WATCH=1`.
2. **A run-time select index was never read when the wait armed** (`design.rs` `fn t<n>`, `hier.rs`
   `fn t<tag><n>`, via `Em::const_defs`). `@(posedge v[ix])` armed with the index value `0` (the SSA value was
   declared but only constants were computed); for a bit-vector index of a 1-bit variable that is the right bit by
   luck, otherwise the wrong bit, and for a kernel net the unset `BitVec` index panicked
   (`BitVec::low_u64` on an empty plane). Fix: `Em::term_address_values` (the values the places of the event
   expression are computed from, transitively) are emitted by `const_defs_for` as reads, as the interpreter's
   `prefill_reads` does. `CARC_NO_ARM_READS=1`.
3. **Stale told copy `np<v>`** (`fast.rs`, `body.rs`, `stat.rs`). A variable written by a static unit and watched
   by event-driven code has a shadow `np<v>`: what the static part last told the kernel; `sync_out` reports a
   static store only if `v != np`. Event-driven stores tell the kernel themselves but did not move `np`. Sequence:
   `initial` sets 1 (kernel told, np still 0), a clocked NBA stores 0 (`0 == np`, nothing reported), the waiter
   still believes 1, the next 1 is no edge. Fix: event-driven stores to an `np` variable set `np<v> = v`
   (`np_synced`, registered per plan by `stat.rs`). Affects any waiter kind on such a variable, not only selects.
   `CARC_NO_NP_SYNC=1`.
4. **Interpreter**: `arm_explicit` fell back to `prefill_reads` for a term that needs a read, but did not recompute
   the pure operations on the values just read (the index cast), so `@(posedge v[ix])` failed at start-up
   (`expected a bit vector, found Void (starting processes)`) and the interpreter could not be the oracle.

### Sweep (`edge_select_sweep`)

Generator in `tests/edges.rs`: one design per (width, storage, writer). Widths 1/32/63/64/65/128/200; storage
variable, element of an unpacked array, `wire` fed by a variable, `tri` with a high-impedance second driver (a
kernel net); writers initial blocking, initial NBA, clocked NBA (case on a step counter), `always_comb`, and
`Both` (a clocked block stores another bit while an `initial` toggles the watched one). Each design has, for
posedge / negedge / `edge`: a constant-index and a run-time-index select, as an `always_ff` (static clocked unit)
and as an event-driven `always`; stores are vector stores, stores to the watched bit and stores to another bit.
Output is compared native vs interpreter. Default run: widths 1/64/200 and the Initial/Clocked/Both writers (24
designs, 25 s); `EDGES_FULL=1`: 140 designs, ~3 min. `EDGES_ONLY=<substring>` selects designs, `EDGES_BRIEF=1`
lists only the mismatching names. Also `edge_of_a_one_bit_array_element` (bit/logic, 4 writers incl. `flag[1]` and
`flag[ix]`) and `select_waiter_on_a_variable_written_by_static_and_event_driven_code` (cause 3, 10 lines).

Red first: before the fixes the quick sweep failed 8 of 12 designs (all of width > 1), then `Tri` (23 designs) and
`Both` (2) as the sweep grew; every cause has a test that is red with its switch set (see the table).

| Cause | Red with switch | Test |
|---|---|---|
| 1 watch set | `CARC_NO_SELECT_WATCH=1` | repro, sweep, `edge_of_a_one_bit_array_element` |
| 2 arm reads | `CARC_NO_ARM_READS=1` | sweep (every run-time-index design) |
| 3 np copy | `CARC_NO_NP_SYNC=1` | `select_waiter_on_a_variable_written_by_static_and_event_driven_code`, sweep `*_1_*_Both` |

### Found and left alone (not a select bug)

An edge made by the **time-0 settle** on a kernel net (`tri sel; assign sel = drv; assign sel = 'z;` with `drv`
set by an `always_comb case (step) 0: ...`): interpreter 4 edges, native 3, Verilator 4 for the sweep design but 0
for a scalar variant (the interpreter 1); `wire sel = drv` native 1 / Verilator 0. These are the `dfr` /
`x_initial_edge` rules of the generated `static_eval` (an edge the time-0 settle made waits for the first
activation of the `initial` blocks) and Verilator's own corner cases; they do not involve a select. The sweep's
`Comb` writer keeps step 0 all zero for that reason.

## 2. `t_fork_finish`

`forever fork begin assert($c(1)) begin $write(..); $finish; end wait ($c(1)); end join_any end`: native and
interpreter printed `*-* All Finished *-*` for ever on integ/v31 (baseline TSV: native `pass`, interpreter `fail`;
the native line is stale, see the numbers below).

Verilator (`V3LinkJump.cpp:635-646`, `V3EmitCFunc.h:1429-1441`): `$finish` lexically inside a fork branch becomes
`AstFinishFork`: `vlProcess->disableFork(); VL_FINISH_MT(...); co_return;`. The `co_return` skips the branch's
`done()` at its end, so the joining parent is never resumed and the `forever` stops. (Outside a fork a
`$finish` in a loop jumps out of the loop; that part existed.) The test is not about the kernel not stopping:
`$finish` never stopped the *parent*, because the child kept going to the end of its branch (`wait`), reached the
join and woke the parent, which forked again.

Fix, in three places, all `$finish` (not `$stop`; Verilator only rewrites `AstFinish`):
* `carc-interp` (`sys.rs finish_in_fork`, `sched.rs`): a branch frame (`fork_resume.is_some()`) of a thread with a
  group that executes `$finish` (op or terminator) ends at once and `thread_done` does not call
  `child_finished`.
* `carcilator-rt` (`coro.rs`): `finish_in_fork(tid)`, `child_done` returns early for such a thread.
* `carc-codegen-native` (`body.rs`): `fork_branch_blocks` (blocks reachable from a branch start before the fork's
  join block); an async machine emits `k.finish(..); k.finish_in_fork(tc.tid); k.end(tc.tid); break 'run;` for a
  `$finish` op in those blocks; the `Terminator::Finish` arm calls `finish_in_fork` too.
`CARC_NO_FORK_FINISH=1` restores the old behaviour. Tests: `tests/fork_finish.rs` (join_any in a forever loop with a
bound that prints BAD, and a plain `join`), both red with the switch, both equal to Verilator.

Limits: the check is "the executing frame is the fork-branch frame"; a `$finish` inside a function called from a
branch does not end the branch (Verilator: `m_inFork` is lexical too, a function body is not in the fork).

## Interpreter and native: edits outside carc-codegen-native

* `crates/carc-interp/src/sched.rs` (commit a7cb348): one `prefill_consts` call after `prefill_reads`.
* `crates/carc-interp/src/{interp,sched,sys}.rs`, `crates/carcilator-rt/src/native/coro.rs`: the fork-finish rule.
