# v8-cycle: mid-size designs slower than Verilator per cycle

Lane v8-cycle, 2026-11-06, base integ/v47 (3a35146). Ratio = our CPU time over Verilator's, stdout identical to Verilator's
(harness `tools/bench/rtlmeter_carc.py`, `NATIVE_ONLY=1`, own paths in `/mnt/ssd/carc-lanes/v8-cycle/rm.sh`, 5 CPUs per run on a
loaded box, so harness seconds are good to about +-10 %; the A/B tables below are `perf stat` pinned to one CPU).

## 1. Census and profile, before any change

Profile = `perf record -F 1500` of the generated binary on one CPU, symbols bucketed by `/mnt/ssd/carc-lanes/v8-cycle/bucket.py`.

| design (test) | ratio at start | schedule census (CARC_NATIVE_LOG) | what the profile says |
|---|---:|---|---|
| Vortex mini (saxpy) | 3.0 (hello 2.5) | 11 dynamic + **38 forced dynamic** of 20 783 units | event kernel **31 %** of all cycles (rt kernel 19.9, BitVec 5.6, alloc 5.2, smallvec/mem), the rest: cluster bodies 28 %, clocked dispatchers `crun*`/`ccm*` 24 % |
| BlackParrot 1x1 (dhry) | 1.7-1.9 | 24 dynamic of 62 803 (first plan: 74 of 77 775), 0 forced | event kernel + BitVec + alloc **~24 %**; clusters 32 %, `crun` 24 %, static_eval 4 % |
| HammerBlade 2x1 (amoadd) | 1.02 (doc table said 1.73) | 102 dynamic of 47 587, 3 forced | nothing to fix; at parity on this box |

### Vortex mini: the 38 forced-dynamic units, by reason

| reason (`unit forced dynamic`) | units | shape |
|---|---:|---|
| `system task context without a warning scope` | 11 | **`$countones`** in a continuous assignment or `always_comb` (`VX_popcount`, `collision_count`, `active_warps_cnt`...): a *pure* system function, but any system call demanded the `Context` that only clocked units have |
| `non-bit value in the static path (string)` | 27 | a **string operand of `$error`/`$display`** (`ASSERT(0, ("%t: *** %s ...", $time, INSTANCE_ID, ...))`): the whole clocked unit left the static path, including the registers it writes (`mscratch`, `pending_reqs_time`) |

Those 38 units (clocked ones run on every clock edge) sat on the event kernel: subscribe / notify / check_waiter / VecDeque item per
unit per cycle. That is the 31 %.

### BlackParrot 1x1: why the kernel is still 24 %

Per simulated cycle: 8 kernel activations, 6 notifications (`CARC_RT_STATS=cells`, `+max_cycles=400000`). Three cells account for 2.4 M of
the 2.4 M notifications: `dut_clk` (2 waiters) and `core_lite.posedge_clk` / `negedge_clk`, the enables of two `bsg_dlatch` instances
(`always_latch if (clk_i) data_r <= data_i;`, 404-bit data, `NbaInComb`) that BlackParrot's two-tile cut uses as a half-cycle pipeline. They run
twice per cycle on `BitVec`s of 404 bits (heap allocation per evaluation: `from_planes`, `calloc`, `cfree`). A non-blocking latch is
*meant* to differ from a blocking one by a delta cycle, so it cannot simply be made static; see section 5. The other 70 dynamic units
(18 `assert` final / `$error` in `always_comb`, the chains `FeedsDynamic`/`ReadsDynamic` they pull in) are not the cost:
removing the chain (experiment, 74 -> 14 dynamic units) moved neither the kernel share (11.7 % self, unchanged) nor the time.

## 2. Changes (one per commit, each with a `CARC_NO_*` switch and a red-first test in `crates/carc-codegen-native/tests/sysfn_static.rs`)

| commit | change | switch | test (red with the switch, green without) |
|---|---|---|---|
| pure system functions | `$countones`/`$onehot`/`$onehot0`/`$isunknown` need no `Context`: a non-clocked unit that only uses them stays static (`fast::only_pure_sys`, `emit_sys` takes a dummy context for them) | `CARC_NO_PURE_SYS=1` | `countones_in_a_combinational_unit` |
| string operands | a string literal / string parameter as a `$display`/`$error` operand in a static unit is rendered from its bytes (`FmtVal::Str`) | `CARC_NO_STR_ARG=1` | `string_operand_in_a_clocked_unit` |
| dead pure queries | `$assertoff` query / `$time` with an unused result are not DCE roots; a constant-true `always_comb assert (W % 8 == 0)` (bsg_mem_*, 18 units in BlackParrot, 12 in HammerBlade) now empties its unit instead of staying `SideEffectsInComb` dynamic | `CARC_NO_PURE_QUERY_DCE=1` | `constant_assertion_in_always_comb_is_dead` |

Also: `CARC_NATIVE_LOG` now names the system function behind `system task context without a warning scope`, and `CARC_NATIVE_LOG_DYN`
gives the source line of a dynamic unit's first system task.

## 3. Same-binary A/B (A = generation with the three switches, B = default; one carcilator binary)

Generated source of EL2 default, E902 default and OpenTitan default is **byte-identical** A vs B (md5 of `main.rs`), so those three are exactly neutral by construction
(the harness seconds below are the same program run twice).

| design (test) | A CPU s | B CPU s | Verilator CPU s | A/Verilator | B/Verilator |
|---|---:|---:|---:|---:|---:|
| Vortex mini hello | 0.56 | 0.30 | 0.22 | 2.5 | 1.4 |
| Vortex mini saxpy | 65.68 | 40.78 | 21.9 | 3.0 | 1.86 |
| VeeR-EL2 default dhry | 35.37 | 35.64 | 50.1 | 0.71 | 0.71 (identical source) |
| E902 default cmark | 124.06 | 123.45 | 169 | 0.73 | 0.73 (identical source) |
| OpenTitan default hello | - | - | - | - | identical source |
| BlackParrot 1x1 dhry | 49.1 | 55.6 (noise: another run shared the box) | 29-31 | 1.70 | 1.75-1.88 |

`perf stat` pinned to one CPU, min of 3 interleaved rounds, Vortex mini saxpy (`+iterations=3`):

| | instructions:u | cycles:u (min of 3) | cycles per round |
|---|---:|---:|---|
| A (switches) | 606.80 G | 241.63 G | 241.63 / 245.60 / 242.28 |
| B (default) | 373.89 G | 147.22 G | 148.12 / 148.30 / 147.22 |
| B / A | 0.616 | **0.609** | |

Profile of Vortex mini saxpy after the change (B): cluster bodies 43.9 %, `crun`/`ccm` 38.0 %, event kernel 4.3 % (was 19.9), alloc 1.8 % (was 5.2), BitVec 0.6 % (was 5.6).

## 4. Regress (scheduling filter, 401 tests, `-j 2`)

* interpreter: 268 pass, 0 pass->fail against `docs/regress-status-v2.tsv` (1 fail->pass)
* native: 284 pass, 0 pass->fail against `docs/regress-status-native.tsv` (1 fail->pass)

## 5. Not done, and leads

* **BlackParrot non-blocking latches** (`NbaInComb`, two 404-bit `bsg_dlatch`): about 20 % of BlackParrot's time. Needs a static model of a latch whose commit lands one
  delta later (the schedule has the Latch unit for clock-gate latches, `CARC_NO_LATCH_GATE`, but not for NBA data latches), or at least a `u128`-chunked fast path in the
  kernel's notify/`BitVec` handling of wide cells.
* The remaining Vortex and BlackParrot gap (1.7-1.9x) is generated-code shape, not scheduling: cluster bodies and the clocked dispatchers (`crun`: 24-38 %). That is the
  v8-codeq finding (change tracking / dispatch) again; nothing new was found in these designs beyond it.
* `assert final (...)` in `always_comb` (bsg_circular_ptr: 8-12 units per design) is still `SideEffectsInComb` dynamic and pulls its producers in; making them
  observers (no `FeedsDynamic` through a write-less assertion unit) cut BlackParrot from 74 to 14 dynamic units but gave no measurable time, so it was not committed.
* OpenTitan still has 4 forced-dynamic units (not investigated, no time effect measured).

## 6. Round 2: NBA data latches (main 5c9191f, corrected after review)

* **NBA data latches** (`CARC_NO_NBA_LATCH`, `crates/carc-codegen-native/src/nbalatch.rs`): an `always_latch` whose stores are all non-blocking and that has no calls
  becomes `always @(a or b ..)` (change term per variable read); the analyser already makes a level-sensitive NBA-only process a clocked process (sample, run,
  NBA commit, settle), the interpreter's delta order. **LRM 9.2.2.3 time-0 run kept**: the rewritten processes are registered (thread-local, `is_time0_latch`); the
  static plan ORs the first post-`initial` evaluation (`cl`, the `late_static` pass) into the trigger flag of any group holding one, and the event-kernel emitters
  (`hier.rs`, `design.rs`) spawn them into `k.time0`. Tests (`tests/nbalatch.rs`): `latch_pair_glitches_and_same_time_updates` (posedge/negedge pair, glitchy enables,
  data changing in the enable's step, a flop sampling at the opening edge; native == interpreter, 4 -> 2 dynamic units) and `latch_runs_at_time_zero` (enable high,
  data never changes: `q` takes the data at t=0; red without the `cl` term, prints `q=0`).
* **`assert final` in `always_comb`**: the clocked rewrite reported at its sample point, not in the Postponed region with the flush of an earlier execution of the same
  step (LRM 16.4), so it is **off by default** (`CARC_FINAL_ASSERT=1` opts in; not covered by a glitch test). The default keeps the process on the event kernel, whose
  deferred report is glitch free: `assert_final_is_deferred_and_glitch_free` (a transient failing value inside one step prints nothing, a persistent failure prints once at
  its time). Finding: the **interpreter** prints the transient (`[10] ... w=9`) where native does not; that divergence predates this lane (the rewrite is not involved) and
  native is the LRM-correct side. The test pins the native output instead of comparing with the interpreter.
* BlackParrot 1x1 schedule: 24 dynamic units -> 12 (the 8 `bsg_circular_ptr` assertions stay, plus dram mem x2, tb initial, clock).
* **OpenTitan forced-dynamic units**: four continuous assigns of `real` values in `u_dut.u_ast.u_adc.u_adc_ana` (`adc_vi0`, `adc_vi1`, `adc_d_ch0_o`, `adc_d_ch1_o`); the static
  path has no `real`; not cheap, not done.

Same-binary A/B (A = `CARC_NO_NBA_LATCH=1` at generation), `perf stat` pinned to one CPU, min of 3, BlackParrot 1x1 (`+init_mem=prog.mem`):

| test | A instr | B instr | A cycles (min) | B cycles (min) | B/A cycles |
|---|---:|---:|---:|---:|---:|
| dhry (`+iterations=15000`) | 391.27 G | 364.77 G | 166.97 G | 148.70 G | 0.891 |
| cmark (`+iterations=8`) | 392.47 G | 365.70 G | 154.84 G | 141.66 G | 0.915 |

OpenTitan default (hello) and VeeR-EL2 default (dhry): generated `main.rs` byte-identical A vs B for the round-2 switches (checked before the time-0 change; the change
only adds `cl` to groups holding a rewritten latch, which neither design has).
Native regress (`^t_display` + scheduling filter + `t_assert*`, 531 tests): 363 pass, 0 pass->fail. (Interpreter untouched by the lane's changes; 346 pass, 0 pass->fail earlier.)
Earlier BlackParrot profiles in this document ran the testbench without `+init_mem`/`+iterations` (an idle model); the latch cells they found are real.
