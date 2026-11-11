# v8-xthru: why four-state Caliptra and XiangShan do not finish, and what was fixed

Base lane/v8-calhang b11180aa (integ/v68 + v8-calx + the two Caliptra fixes). Design: RTLMeter `Caliptra:default`, test `hello`
(clean testbench, `--no-legacy-change-init --no-comb-nba-blocking`, `--legacy-random-stream` only in the final run). Four-state at the LRM
default (initial X), native-only. Builds on CPUs 24-31 (8 jobs, shared with other lanes), runs pinned to one CPU. Every number of
the run-time accounting is `instructions:u` (perf, one run each; they repeat to 3 digits whatever the load) of the first 50 us of
simulated time (`CARC_RT_STEPLOG=50000:1` ends the run at tick 50 000 ns, 500 clock cycles; the ROM reaches `CLP: ROM Flow in
progress...` inside it).

## 1. Accounting, Caliptra `hello`, first 50 us (base b11180aa)

| | two-state | four-state (base) | ratio |
|---|---:|---:|---:|
| `instructions:u` | 4.68 G | 125.5 G | 26.8x |
| `cycles:u` | 2.45 G | 72.9 G | 29.7x |
| wall of the window (one CPU) | 0.98 s | 20.3 s | |
| thread runs per posedge / per negedge | 642 / 67 | 4 387 / 842 | 6.8x / 12.6x |
| static-comb passes per posedge | 5.1 | 14.1 | 2.8x |
| static evaluations per step | 2 | 2 | |
| thread runs in the whole window | 351 k | 2 601 k | 7.4x |
| units: static / dynamic of 99 860 (first plan -> last plan) | 85 259 / 3 210 -> 85 232 / 3 237 | 78 369 / 10 130 -> 73 202 / 15 298 (3 840 forced dynamic) | dynamic 4.7x |
| clocked groups | 4 224 | 4 224 -> 1 515 | |

The cost is not in static four-state evaluation per se. Whole-run cost by owner (perf call graphs, each sample charged to the first
unit-level frame: a thread body `p<unit>`/`fi*`, a clocked-group runner `crun<N>`, `dc<N>`, `_s`/`_f` bodies, else the kernel):

| owner | two-state | four-state | extra |
|---|---:|---:|---:|
| thread bodies (event-driven units) | 2.8 G (60.2 %) | 59.4 G (47.3 %) | +56.6 G |
| `crun` (clocked-group runners with the unit bodies inlined) | 0.51 G (10.9 %) | 40.8 G (32.5 %) | +40.3 G |
| kernel (`check_waiter`, `notify_now`, `term_fire`, waiter vectors) | 0.15 G (3.1 %) | 23.8 G (18.9 %) | +23.6 G |
| `dc` clusters, `ccm`/`dw`, unit wrappers, `static_eval` | 0.39 G (8.6 %) | 0.6 G (0.5 %) | |
| time-0 initialisation (`wi0_new`) | 0.81 G (17.2 %) | 0.8 G (0.6 %) | |

By self time the four-state run is 56 % `BitVec`/`SmallVec`/allocation (`BitVec::sel` 9.2 %, `from_planes` 8.8 %, `resize` 5.9 %,
`cfree` 2.7 %), 15 % libc `memcpy`/`memset`, 11 % kernel; the static code that two-state spends its time in is under 1 %. So the run is
a set of event-driven bodies and static clocked bodies that compute on heap `BitVec`s, plus the wakeups of the threads.

### Which processes are threads in four-state and static in two-state, and why (first reason, final plan)

| first reason | two-state | four-state | what it is |
|---|---:|---:|---|
| `Forces` | 2 425 | 3 058 | testbench `force`/`release` of the register blocks' `hwif_in` (units run on the kernel in both) |
| `ReadsDynamic` | 138 | 5 331 | readers of a variable that cannot cross the static/dynamic boundary (`opaque`), written by one of the above |
| `Incomplete` (the emitter refused the unit) | 22 | 3 840 | see the causes below |
| `FeedsDynamic` | 40 | 2 480 | feeders of the above |
| `Timed`, `Conflict`, `Suspends` | 607 | 589 | same in both |

Cost of the threads by the reason that made them dynamic (share of the 125.5 G; thread bodies only): `Forces` 18.6 %, `ReadsDynamic`
7.0 %, `FeedsDynamic` 6.7 %, `Timed` 4.7 %, initial/fork 3.9 %, refused units 5.4 % (2.5 % wide variables, 2.5 % cascade), `Conflict` 0.6 %.
Single threads are small: the top one (`fi0_47`, a testbench loop) is 2.0 %, then 0.8 %, then 0.5 % each; the cost is the number of
them, and the `BitVec` work each does (a `force` of one member of a 13 000-bit `hwif_in` copies and merges the whole variable).

Where the refusals come from (3 829 distinct units over the 22 plans of the base build; plan 1 refused 2 001, the other 1 828 are the cascade):

| # | cause | units | note |
|---|---|---:|---|
| 1 | four-state variable above 5 632 bits is not a native field (`MAX_QWIDE`), 5 888 to 524 288 bits | 1 696 in plan 1 | NTT ROMs `zeta`, `sib_mem.mem`, the register blocks' `field_storage` (8 550 bits and up) |
| 2 | `kept out of the native fields (resolved net or array)`: a cascade over six replans | 1 698 | root: `always_ff @(posedge clk or negedge hwif_in.reset_b)`: an edge on a select of a two-plane variable removed `hwif_in` from the native fields (`refuse_quad`), every unit that touches it went dynamic, each dynamic writer excluded the next net |
| 3 | local unpacked array of four-state elements (`rk = sel ? ka : kb`, AES cipher core) | 149 | the seed of the AES drag: 1 113 + 19 + 14 units |
| 4 | `inside` of four-state operands | 101 | NTT twiddle factor mux: drags 170 |
| 5 | four-state unpacked arrays (AES `in_i`, `key_mem`) | 134 | cascade of 3 |
| 6 | other (`$strobe`, typed limit, ...) | 51 | |

And the 16 four-state variables the testbench forces (`FORCE-NATIVE no ... (four-state)`: `kv_reg_hwif_in`, `pv_reg_hwif_in`,
`hmac...field_storage`, `doe...field_storage`, `sha256 wntz_*`, ...) were kernel cells: `force_native_candidate` refused every
four-state variable, so each was `opaque` to the schedule and its 3 700 readers (`ReadsDynamic`) and 500 feeders were threads.


## 2. Causes fixed (all generic, each with an off switch and a reducer in `crates/carc-codegen-native/tests/xspec.rs`)

Every rule has a reducer in `tests/sv/xthru_*.sv` whose native output must equal the interpreter's (`reducer`, four-state default, initial X)
and whose static/dynamic unit counts are asserted; each reducer is red with the switch set (`CARC_XB_CHECK=1` in the runs below).
The plan column is the dynamic-unit count of the Caliptra census after the step (gen-only, `CARC_SCHED_DEBUG`; two-state: 3 232):

| # | commit | cause | change | switch | reducer | dynamic units after |
|---|---|---|---|---|---|---:|
| 0 | | base | | | | 15 298 |
| 1 | cf0ff446 | a four-state variable above 5 632 bits was no native field (kernel value, `opaque` to the schedule), the readers of what the testbench writes became threads | `MAX_QWIDE` = `PLAIN_WIDE` (20 480 bits): a four-state variable crosses the boundary wherever the two-state one does; arrays keep 5 632 | `CARC_QWIDE_LEGACY=1` | `xthru_wide_var` | 11 546 |
| 2 | 101b1f03 | `always_ff @(posedge clk or negedge hwif_in.reset_b)` removed `hwif_in` from the native fields (an edge on a select of a two-plane variable was refused); a replan cascade of six rounds | an edge term on a constant select (up to 64 bits) of a two-plane variable of any width samples that bit's four-state value (`trigger_q4` from the sample width; LRM 9.4.2 table 9-2) | `CARC_NO_QSEL_EDGE=1` | `xthru_sel_edge` | 8 316 |
| 3 | 160d7896 | the 16 four-state variables the testbench `force`s (`kv_reg_hwif_in`, `pv_reg_hwif_in`, `*field_storage`, ...) were kernel cells: `force_native_candidate` refused every four-state variable, so each was opaque and its 3 700 readers and 500 feeders threads | a forced four-state variable stays a native two-plane field with a force mask: `fe` has the logical width (it applies to both planes), `fv` the field's layout; the stores (`store_qk`, `store_qf_src`, `store_qf_proc`), the non-blocking commit and event-driven `force`/`release`/stores put the forced bits back. A fast body never stores one (`xbirth`: the forced bits may be X whatever the inputs) | `CARC_NO_QFORCE=1` | `xthru_force_quad` | 5 682 |
| 4 | 1f26f7a5 | `inside` of four-state operands had no four-state body (101 units, drag 170) | `a ==? item` per set value, `>=`/`<=` per range, four-state OR (LRM 11.4.13; wildcard X/Z in set values) | `CARC_NO_QINSIDE=1` | `xthru_inside` | |
| 5 | 8db63f59 | a local unpacked array of four-state elements (`rk = sel ? ka : kb`, the AES cipher core) had no body: 149 units, the seed of an 1 100-unit drag | a local array of two-plane fields that the body only copies whole (element access refuses) | `CARC_NO_QLARR=1` | `xthru_local_array` | 4 126 (4 and 5) |
| 6 | 599beee9 | a part of at most 1 024 bits of a four-state variable above 1 024 bits went through a heap `BitVec` of the whole variable (`bvq_wide` + `set_slice` + `stq_wide`; 92 of the 134 units of one clocked-group runner): the `crun` 32 % | the select (`wsel`) and the part store read and write the limbs in place (`qsel`, `qput`) | `CARC_NO_WIDE_INPLACE=1` | `xthru_wide_part` | (run time only) |
| 7 | f887b383 | the 384 `always @(negedge clk)` force blocks of the testbench stayed threads (the schedule knew only two-state forced natives): 770 thread runs per negedge, 50 % of the remaining instructions | `force`/`release` of a forced two-plane variable in a clocked static unit: mask update, `fv` through `qput`, store with the force fix; the schedule counts a forced four-state variable as native | `CARC_NO_QFORCE=1` | `xthru_force_static` | 3 512 |

Diagnostics added (permanent, behind `CARC_NATIVE_LOG`): `forced native variables (n of them two-plane)`.

What stays dynamic (3 512 against 3 232): `Forces` 2 425 (the same as two-state), `Timed` 549, 218 units the emitter still refuses (the AES
masked S-box and the NTT reduction functions index four-state local arrays element by element: 144; `$strobe`/`$monitor`: 18; typed limit: 18).


## 3. XiangShan `mini-chisel6`, `dhry` (+iterations=975)

**The Caliptra causes do not apply: the plan is already static, and the run is not slow, it is stuck.**

* Plan (gen-only with all fixes): 146 728 static units, 8 dynamic of 148 490 (first plan: 6); 223 454 two-plane variables; the emitter refuses two units
  (`busPMU_1._GEN_30`, 32 768 bits, above the 20 480-bit limit). Nothing to cut: the six dynamic units are the clock, the reset and four `BlockingRace`
  testbench wires.
* Build 1, LRM default (initial X): 62 crates, 340 MB, 3 216 s wall / 9 289 s user (contended host). Run: in 150 s of one CPU it reaches tick 916 178 (458 000
  clocks, about 6 100 ticks/s: Verilator's own pace is 4 800 ticks/s) and **prints nothing after `Iterations: 975`**. The two-state run finishes in 606 000 ticks:
  the four-state model runs past it and never gets to the program. Under gdb the only DPI call after the testbench's `ram_write(iterations)` is none: no
  `flash_read` and no `ram_read` ever happens, so the core never issues its first instruction fetch (`peripheral_0_arvalid` stays 0).
* Why (interpreter on a copy of `tb.v` with `$isunknown` probes, scratch under `/mnt/ssd/carc-lanes/v8-xthru/xs/probe`, the same X at the same cycles in the
  interpreter and the native model): the core leaves reset at clock 51; the load-queue replay logic (`LoadQueueReplay`: `lastReplay_*`, `s1_cancel_REG`,
  `s2_replay*`, registers without reset) already holds X at clock 49, so `io_replay_0_valid` is X, then `LoadUnit_0.s0_valid`, `dtlb_ld.io_requestor_0_resp_valid`
  (clock 54), the load units' `sbuffer`/`lsq forward` valids, `lsq.io_nack_rollback_valid` and `io_mem_to_ooo_memoryViolation_valid` (58), then the backend's
  `redirectGen.io_stage2Redirect_valid` and `io_redirect_valid` (60) and with it the front end's `ftq.io_toBpu_redirect_valid`, and `pendingRedirect <=
  stage2Redirect_valid | ~REG & pendingRedirect` keeps the X alive: a self-sustaining X loop that no engine can leave (LRM 11.4.8: X | 0 = X). Every step is an
  LRM rule (the operator audit of v8-xchain covers them); XiangShan is written for two-state or randomised-initial-value simulation (`RANDOMIZE_REG_INIT`).
* Build 2, `--x-initial 0` (the LRM's compat knob: variables nothing wrote start as 0): 62 crates, 2 541 s wall. The run **finishes**, `Hit Good Trap`,
  stdout **identical to Verilator's including `cycle 303088 inst 416430 ipc 1.373957`**: 352 s CPU (`instructions:u` 3.93e11, IPC 0.31), against 2.05e11
  instructions for the two-state model (v8-xbtime) and 127 s for Verilator: 1.9x the instructions, 2.8x Verilator's CPU. The low IPC is the 540 MB state, not the
  four-state code (143 521 of 146 728 static units are combinational; the clocked groups' `_s` bodies are 2 % of the instructions of the first 50 us of Caliptra).

So at the LRM default XiangShan is not fixable by the simulator (the X loop is correct), and the lane's step 3 reduces to: the Caliptra fixes change
nothing here (the plan was already static), the default stall is the design's uninitialised state, and with the initial-value knob it finishes bit-exact.

## 4. Results

Caliptra `hello`, four-state LRM default, native-only, one CPU. First 50 us = 500 clocks (`instructions:u`, perf; wall in brackets); full run = `instructions` of the whole
test and `user` seconds; stdout compared with `/mnt/bulk/carc-bench/rtlmeter/work/Caliptra/default/execute-0/hello/_execute/stdout.log` (timestamps stripped).

| | two-state | four-state base (f1) | + fixes 1, 2 (f2) | + fixes 1-6 (f3) | **final (f4, fixes 1-7)** |
|---|---:|---:|---:|---:|---:|
| dynamic units (last plan, gen-only) | 3 232 | 15 298 | 8 316 | 4 126 | **3 512** |
| first 50 us, `instructions:u` | 4.68 G | 125.5 G | 123.8 G | 46.8 G | **23.5 G (5.0x two-state)** |
| first 50 us, wall | 0.98 s | 20.3 s | 20.3 s | 11.6 s | **5.5 s** |
| thread runs per posedge / negedge | 642 / 67 | 4 387 / 842 | 2 403 / 842 | 1 119 / 838 | **663 / 67** |
| static-comb passes per posedge | 5.1 | 14.1 | 11.1 | 5.8 | 5.8 |
| whole `hello` | 3.7 s | not finished in 3 600 s (361 us at 1 800 s) | not run | **TESTCASE PASSED, 97.8 s** | **TESTCASE PASSED, 26.1 s (7.7x Verilator's 3.4 s)** |
| build wall (8 jobs, host load 15-35) | 226 s | 2 155 s | 2 289 s | 4 307 s | 440 s |
| owner of the 50 us: threads / `crun` / kernel | 60 / 11 / 3 % | 47 / 33 / 19 % | 41 / 33 / 14 % | 78 / 1 / 2 % | 58 / 4 / 1 % (`dc1443` 24 %) |

stdout of f3 and f4 equals Verilator's except one line: `SoC: Breakpoint not set; skipping BOOTFSM_GO step` is `Polling Flow Status... Writing BootGo register` (the
testbench draws `$urandom_range(1,0)`: 1 here, 0 in Verilator, also with `--legacy-random-stream`, which v8-calx identified; not a four-state effect). The `abr_reg`
`rd_ack` `%Error` flood of v8-calhang fix 2 is gone (0 lines). No `%Warning`/`%Error` line at all.

What is left of the 5.0x (23.5 G, first 50 us): the testbench threads (`fi0_47`, `fi0_48` and the 549 `Timed` units: they compute on heap `BitVec`s in four-state,
on typed integers in two-state; 58 % of the window, 74 % of the whole run) and one 1.3 MB cluster function `dc1443` (24 % of the window, 5 % of the run) that
selects 512-bit slices at run-time offsets out of 12 288-bit `BitVec` values (the NTT delay lines: `bvq_wide(12818, ..)`, `ops::extract`). Typed (`Qn`) bodies
for event-driven four-state code, and a composed select (`Extract` of an `Extract` of a wide read) for the second, are the next two steps; neither was started.

VeeR-EL2 `dhry +iterations=100`, LRM default four-state, native, first 2 000 000 ticks (the default run does not finish in 300 s in either binary: the unfixed
testbench's TRST X, v8-xchain): `instructions:u` base 7.1005e9, branch 7.0951e9 (-0.08 %). Generated code of `--two-state` EL2 and BlackParrot 1x1 (gen-only,
`Cargo.toml`/`Cargo.lock` excluded) is byte-identical to the base (`diff -r`: no output); every change is under `quad_w`/four-state conditions.

Gates on the final commit: `cargo fmt --all -- --check` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast --exclude carc-emit
--exclude carc-sched --all-targets --release -- -D warnings` clean; `tests/xspec.rs` with `CARC_XB_CHECK=1`: 52 passed, 2 ignored (the seven new reducers are red with
their switch); scheduling-filter regress (401 tests), base against branch: native 288 / 288 pass, interpreter 272 / 272, with `CARC_REGRESS_LRM=1` native 256 / 256,
interpreter 246 / 246, no pass -> non-pass in any of the four.
