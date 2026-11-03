# v8-ot: OpenTitan hello to completion (the stall at 518 565) and kernel waiter cost

Lane v8-ot on lane/v8-size4 (679c5bd). Scratch `/mnt/bulk/carc-tmp/v8-ot`, CPUs 0-15 (the machine ran at load 45 on 32
cores for most of the lane, so wall times below are upper bounds), regress `-j 2`.

## 1. The stall at 518 565 is a cost, not a livelock

Method: v8-size4's flat model (`CARCILATOR_FLATTEN_DROP_EXPORTS`) rebuilt on this branch (851 s), `CARC_RT_STATS=1`,
`gdb` breakpoints on `notify_now_inner` (the generated crates carry no debug info, so the breakpoint argument registers
give the cell id), then a temporary diagnostic in `notify_now_inner` (counts whole-array notifications; removed before the
commit, nothing of it is in the tree).

* Simulated time does not freeze: the `time=518565` of the last statistics line is only the time of the 29 360 128th
  activation. A counter put in `notify_now_inner` printed `time=518915` for a later notification, and the run was still
  inside check_waiter 30 minutes later with fewer than 100 000 further whole-array notifications.
* Every sampled `notify_now_inner` hit was cell 267 068, the array `logic [8:0] x [256]` (field `s267068`, 256 elements
  of 9 bits). Its writers are 2 304 per-bit continuous assignments (`x[j][i] = y[i][j]`, a 9 x 256 bit transposition of
  generate loops), its readers are 256 per-element continuous assignments (`assign o[j] = x[j]`), each of which waited on the
  **whole array**: the planner subscribes a process to every variable it reads (`hier.rs` `collect_rw`), a non-bit variable
  as one `term_val`. Each of the 2 304 stores therefore notified 256 waiters, and `check_waiter` cloned the whole
  256-element `Value::Array` twice per waiter (`cur.clone()` and `last = replace(..., cur.clone())`) and woke all 256
  readers. (Which SystemVerilog module this is I did not identify; the shape is all that matters.)
* So there was no loop to attribute to us or to Verilator: the LRM (10.3, 9.2.2.2.1) makes `assign o = x[3]` sensitive to
  `x[3]` only, Verilator evaluates it statically, and our whole-array watch is an over-approximation whose cost is
  `stores x readers x array size`.

Reproducer (`crates/carcilator/tests/array_elem_sensitivity.rs`): `logic [255:0] src [2]`, `logic [1:0] dst [256]`,
512 `assign dst[j][i] = src[i][j]`, 256 `assign out[j] = dst[j]`, a summing `always_comb`, 20 toggles. Expected text is
Verilator 5.053's (interpreter, native, flat, hierarchical all equal it). The 9 x 256 version of the same shape took
**296.5 s** with the v8-size4 binary (56 364 activations, 53 789 notifications, 12.5 M waiter checks: all cost) and
**0.35 s** after the fix. The test asserts the activation count (v8-size4: 16 940, now 6 466, bound 10 000 in native,
flat and hierarchical modes); red on the v8-size4 binary, green after.

## 2. What changed

| commit | change |
|---|---|
| `462ac0d` (kernel) | `check_waiter`: a non-bit term is compared in place (`t.lval == cur`) and copied only when it differs (it was cloned twice per waiter per store); location terms read through `dynv::peek_steps` (no leaf clone); an unchanged term allocates nothing |
| `67b626e` (hier.rs) | implicit sensitivity to `arr[k]` with a constant `k` of a non-bit unpacked array is per element (`term_loc`, `Step::Elem`), `elem_read` / `rw_terms` in `hier.rs`; `Body::const_value` made `pub` (carc-ir) |
| `db664e0` | flatten with dropped DPI exports is on by default again (`CARCILATOR_FLATTEN_DROP_EXPORTS=0` opts out): the gate of v8-size4 section 1c is met |
| `102317c` | forced flatten (item 4, section 5) |

The kernel change alone is not enough: a binary with only it (same flat model, whole-array watch) got from time 518 915 to
522 845 in the 16 minutes until I stopped it (9.1 M whole-array notifications, the busiest array then was cell 242 005 with
312 waiters), about 250 time units per minute where 500 000 remain, against more than 30 minutes without 100 000
notifications before; the per-waiter clone was a constant factor, the quadratic part is the number of woken readers. The
per-element watch is what removes it (the statistics line after 518 565, 33.5 M activations at time 684 875, came minutes later, and the whole
run took 23 minutes). Only the hierarchical emitter (`hier.rs`, which also emits the flat design) has it; the single-instance
emitter (`design.rs` `collect_rw`) still watches whole arrays.

## 3. OpenTitan hello, flat (RTLMeter flags, `CARCILATOR_CODEGEN=native`)

Gate: stdout identical to Verilator's, apart from the report footer (`- ...` lines, which carry the file path, the version
and the wall time): **identical** (`765125: SW test transitioned to SwTestStatusInBootRom.`, `945135: ... InTest.`, `Hello`,
`1027075: ... Passed.`, `==== SW TEST PASSED ====`, `1027085: Verilator sim termination requested`, the banner).

| | wall | notes |
|---|---|---|
| Verilator 5.053 (`--main`, same flags, 13 s run) | **13.1 s** | build about 3 min |
| Carcilator flat | **1 394.6 s** (23 min), 431 MB | build 1 055 s, 7.4 GB; load average 45 during the run |

CARC_RT_STATS: 128 010 046 activations, 116 219 903 notifications, 1.116 G waiter checks, 333 204 static evaluations.
`CARC_RT_PROF=1` (a second run, 1 885 s under load, output identical): thread bodies 68 % of the samples, static
evaluation 22 %, notify 8.5 %, kernel 0.9 %. The 15 hottest threads: tids 57 610 to 57 617 (`p148289` to `p148298`, the
1 600-bit `keccak` round of the KMAC share arrays, generic `BitVec` code behind a `fi0_67` function call) take 37 % of all
samples at about 5 ms per activation. That cost is the general emitter's wide-value code (v8-cluster2's area), not the
kernel's.

## 4. OpenTitan hello, hierarchical

`CARCILATOR_FLATTEN_DROP_EXPORTS=0` (the hierarchical emitter, 387 849 threads, no static plan): stdout **identical** to
Verilator's (the same eight lines and banner as section 3), wall **7 166 s** (119 min, 1.42 GB; built in 1 829 s), 3.51 G
activations, 2.77 G notifications, 7.19 G waiter checks (flat: 128 M, 116 M, 1.12 G). v8-size2 measured 453 000 simulated
time units in 40 minutes with this path; the bugs it shared with the flat model (always_comb sensitivity, first
static evaluation, array watch) are fixed, and it now finishes. The hierarchical path is 5 x slower than the flat one,
which is why the flat one is the default.

## 5. Forced-flatten audit (the 11 pass -> fail tests of v8-size4 section 1d)

Rerun on the final binary (`CARCILATOR_CODEGEN=native-only CARCILATOR_FORCE_FLATTEN=1`): 7 of the 11 were real bugs in
paths the default does not always reach, and are fixed:

* `t_lib_inst_name`, `_flat`, `_l2name_both`, `_l2name_lib`, `_l2name_top`, `_noinl` (6): the `--lib-create` glue
  (`libcreate.rs`, `GenOptions::main_tail`) is written against the `V<top>` class of the emission; a flat emission has none
  (`model_code` needs a top with only native ports), so the library did not compile (`ContextRef`, `Vlib` not found).
  `Layout::needs_model`: a flat emission without `impl VerilatedModel` is rejected (`has_model`), the design falls back to
  the hierarchical emitter. The same hole existed for any hierarchy flattened by the default rule under `--lib-create`.
* `t_vpi_interface_ref_hier`: a flat model has no `--public-flat-rw` variables of the instances it removed (`foo_saw_plain`,
  `some_intf_var`); the developer knob now leaves `--vpi` designs alone. (The default 'other' branch of `emit_planned_in`
  can still flatten a `--vpi` design that has no static plan; none of the suite's VPI tests does.)

Not bugs of the flatten (unchanged): `t_benchmark_mux4k_onecpu` (needs `numactl` with the CPUs of the lane), and
`t_x_rand_stability`, `_add`, `_zeros`: every `--x-initial unique` value equals the reference (`uninitialized`, `big`, the
`no_init` values of the four sub-instances), but the flat model prints one extra `rand =` line, i.e. one more `posedge clk`
at the start; I did not find why in this lane (the manual compile of that test with the knob fails on `port variable clk`,
so it needs the regress harness's C++ main to reproduce).

## 6. Verification

Final binary (`102317c`); regress over the scheduling filter plus `t_(time|urandom|random|dpi|initial|force|wait)`
(695 tests):

| run | pass | baseline pass on the same tests | pass -> fail | fail -> pass |
|---|---|---|---|---|
| interp (`carcilator-interp`) vs `regress-status-v2.tsv` | 351 | 350 | none | `t_timescale_default` (v8-size3) |
| native-only vs `regress-status-native.tsv` | 392 | 392 | none | none |
| native (hybrid allowed) | 393 | 392 | none | `t_dpi_accessors` |

(the interp and native-only runs used the binary of `db664e0`; `102317c` only adds the two flatten guards, so
`t_(lib|vpi|dpi|export|x_rand|assert_ctl_immediate)` (160 tests) was rerun native-only on the final binary: 70 = 70 baseline,
no pass -> fail.)

Hello, native, RTLMeter flags, before (v8-size4 binary) and after: EL2, C906, E902 stdout identical to Verilator in both;
`CARC_RT_PROF` kernel+notify share of the samples (hello runs last 0.3-0.5 s, 100-270 samples, so the shares are coarse):
EL2 4 % -> 4 % (notify 3/195 -> 4/269), C906 0 % -> 0 %, E902 12 % -> 10 % (notify 6/100 -> 4/103); wall time is within
the noise of a loaded machine (EL2 0.40 s -> 0.40-0.45 s).

`cargo test --release` of carc-ir, carcilator-rt, carc-codegen-native, carc-schedule, carc-interp and of the carcilator
tests `array_elem_sensitivity`, `comb_partial_write`, `initial_order`, `timescale_option`, `ibex_static_start`: all pass
(62 suites, 343 tests in the five crates; the carcilator tests 1 + 2 + 3 + 4 + 1, `ibex_static_start` skips without
`OPENTITAN_SRC`); `cargo clippy` (the brief's exclusions, `-D warnings`) and `cargo fmt --check`: clean.

## 7. Edits outside the owned area

| file | edit | commit |
|---|---|---|
| `crates/carcilator-rt/src/native/kernel.rs`, `dynv.rs` | `check_waiter` Val paths, `peek_steps` (waiter/notify code only) | `462ac0d` |
| `crates/carc-ir/src/body.rs` | `Body::const_value` is `pub` | `67b626e` |
| `crates/carc-codegen-native/src/lib.rs` | `Layout::needs_model` from `main_tail` | `102317c` |

## 8. Not done

* OpenTitan is 106 x slower than Verilator (1 395 s against 13 s). The kernel is now 9 % of it; the rest is the wide-value
  code of 1 600-bit keccak rounds and the static evaluation.
* The single-instance emitter's `collect_rw` (`design.rs`) still watches whole arrays.
* Two-dimensional constant-index reads (`a[1][2]`) and dynamic-index reads still watch the whole array.
* `t_x_rand_stability*` under the forced flatten (section 5).
