# v8-ot2: OpenTitan flat model, replan rounds, typed calls from event-driven threads

Lane v8-ot2 on lane/v8-el2 (8f446e1) + lane/v8-ot. Scratch `/mnt/bulk/carc-tmp/v8-ot2`; runs on CPUs 16-31 shared with other
lanes (load average 17-25 during every measurement below, Verilator included), regress `-j 2`.

## 1. Why the flat OpenTitan model stopped generating

Reproduced with the RTLMeter flags of `docs/spikes/v8-ot.md` (`CARC_NATIVE_LOG=1`). The refusal quoted in the brief,
`call target Pkg(pkg3, f0) (static partition on the kernel emitter: ...)`, is the first half of a two-part message: the
single-instance emitter (`design.rs emit_with`) does not take package calls and the hierarchical emitter beside the plan
(`hier.rs`) is the one that matters. Its reason is `event kernel access to / subscription to a native unpacked array
(NATARR:<var>)`: `design.rs` takes the named arrays out of the native fields and plans again, **at most 8 times**
(`excluded_rounds < 8`). Flat OpenTitan needs 23 rounds with that loop unchanged (arrays named per round: 287, 64, 28, 10,
9, 6, 6, 5, 8, 5, then 2 per round); each round is three plans of about 30 s.

Cause of the long tail: every array that event-driven code cannot reach sends the static units touching it to the kernel,
those subscribe to / copy other arrays (`rvfi_stage_*`, the `u_xbar_main` arbiter `data_i` arrays, the aes cipher state),
and an emission names only the **first** array a process cannot reach before it stops. v8-ot's head generated the flat
model because the typed-thread work merged since (effc605, f190811: native arrays in the general emitter) makes more
arrays native, so the cascade is longer than 8. I did not bisect the 175 commits: the loop bound is the cause (8 rounds at
the state of v8-el2 cannot reach the fixed point; 23 rounds can, and the result is the same 132 009 static units whether
the 23 rounds run or the 2 rounds of section 2).

| commit | change |
|---|---|
| `6d68a2b` | the loop ends when a round names no array still native (bound `MAX_REPLAN_ROUNDS = 64` for a pathological design). Test `array_replan_chain_converges_and_stays_static` (a chain of 14 whole-array copies; red before: nothing static) |
| `4458a2f` | `stat::array_cascade`: anticipates the units an excluded array sends to the kernel (an implicit-sensitivity unit that touches an excluded array subscribes to every array it reads); `CARC_NO_ARRAY_CASCADE=1` is the A/B switch. Test `array_replan_cascade_longer_than_the_round_limit_stays_static` (see the note below) |
| `580f8f4` | `hier.rs`: a thread that reaches an array the kernel cannot is emitted again with that array out of the native fields, so one emission names all of its arrays (`CARC_NO_ARRAY_RETRY=1`). Test `one_thread_reaching_many_arrays_is_replanned_in_one_round` |

Plan rounds of flat OpenTitan: 23 (cap lifted) -> **2** (cascade + retry: 401 and 15 arrays), generation 1 790 s -> **1 047 s**
(planning 35 min -> 4 min; the rest is rustc), the same plan (132 009 static units, 57 285 dynamic, 2 023 forced dynamic).
Note on the tests: the two cascade/retry tests are correctness tests against the interpreter (they pass with the switches
on and off: the small designs converge in a few rounds either way); the effect is measured on OpenTitan above.

## 2. Event kernel and package functions over native unpacked arrays

Not implemented as exact access. What the logs show: of the arrays named in round 1 (1 921 of them) 99 % are *subscriptions*
(`hier.rs collect_rw`: an implicit-sensitivity unit reads a native array, which has no cell to subscribe to), 0.2 % whole-array
*accesses* (`body.rs resolve`), a few element shapes of an unsupported width. Making them exact needs the static part to
publish array changes to dynamic waiters (`sync_out` compares a copy of every watched scalar; an array needs the same with a
`Value` notification) and the planner to stop excluding them: a boundary-protocol change in `stat.rs` that I did not start. The
replan (section 1) now reaches the same fixed point in two rounds, so the cost is the arrays that stay kernel values, not the
generation time.

## 3. "variable X is not a native field": causes

`CARC_NATIVE_LOG` now appends the cause (`fast.rs not_native_cause`) and prints a census of the wide candidates
(`stat.rs wide_native_set`). First plan of flat OpenTitan, units that cannot be emitted (the `-j` first round; 1 290 units):

| cause | units | representative |
|---|---|---|
| unpacked array of wide (256-bit) elements that event-driven code touches, so it is a kernel value | 1 028 (1 024 of them are the per-bit units of one `prim_onehot_mux`) | `otbn_alu_bignum.ispr_rdata_no_intg_mux_in` |
| non-bit value in the static path (real, string, struct) | 158 | `u_ast.u_adc.u_adc_ana.adc_vi0` |
| wide value reached an integer-only path | 70 | `alert_handler` `alert_init_trig` (a `mubi4_t [64:0]` output port connected through a concatenation lvalue) |
| non-blocking write to a dynamic part of an array element | 20 | |
| parameter array (unpacked array `localparam`) | 3 | `ThetaIndexX1` (and every function reading Keccak's tables, section 4) |
| four-state value / aggregate constants / array shape copies | 3 / 7 / 2 | |

Wide census (flat design, 1 137 wide candidates): 226 become native, 911 stay kernel values because event-driven units
touch them; the biggest: `otbn rf` (20 032 event-driven procs touch it), `ispr_rdata_no_intg_mux_in` (1 285),
`logical_res_mux_in` (1 028), `ispr_rdata_intg_mux_in` (939), kmac `prng_data` (801), `rv_plic.reg2hw` (757).
Why those procs are event-driven: 49 295 of 228 274 units are dynamic in the first plan. `CARC_SCHED_WHY` over one run
(the lines of all its plans together, so read the ratios, not the counts): `LatchGlitch` (a latch-like `always_comb` fed by
comb-written values) 43 433, closed over by `ReadsDynamic` 51 503 and `FeedsDynamic` 12 339; `Timed` 2, `Suspends` 2,
`Conflict` 10, `BlockingRace` 4.

The largest cause (a wide variable that is written by static units and read by event-driven code) needs a wide native
boundary (`bv`/`ub` for `[u64; K]`, `sync_out` for wide scalars and arrays): not done. The only cause class fixed here is the
parameter array (section 4).

## 4. Typed values for wide threads: calls into the static emitter's functions

Typing every operation of `body.rs` over `[u64; K]` was not done. Reading the Keccak threads showed the cost is in the
*functions* (`theta`, `pi`, `chi`, `iota`, `box_to_bitarray` over 1 600-bit values with per-bit loops: 5 ms per activation in
`BitVec` code), and the static emitter already generates exactly those functions as typed Rust (`uN` / `[u64; K]`, `w_*`
helpers). So an event-driven call of a function that names no module variable and no system task, with input arguments only,
is now a call of that function (`body.rs try_pure_call`, `fast.rs pure_function` / `pure_module`: module `pf` beside the integer
helpers of the typed thread bodies; arguments become `uN` / `[u64; K]` once, the result a `BitVec`). `CARC_NO_PUREFN=1` keeps the
`BitVec` call. Exactness: the typed function is the code a static unit runs; the A/B test compares both with the interpreter.

Two things stopped the Keccak functions (found with the new log line `function f66 ... is not called typed ...`):
* unpacked array `localparam`s (`ThetaIndexX1`, `PiRotate`, `RC`, `ChiIndexX1`) were not readable by the typed emitter:
  `Root::PArr`, a `const A: [uN; len]` item at the use (storage order, descending ranges and two dimensions in the test);
* a function refused once was left "active" and every later caller got "recursive function" (`ensure_func`).

| commit | change |
|---|---|
| `7016782` | `pure_function`, `try_pure_call`, the `pf` module; causes of "not a native field" and the wide census in `CARC_NATIVE_LOG`; test `pure_functions_called_from_event_driven_threads_run_typed` (wide args and results, a callee, a package function, narrow result, signed arguments; red with `CARC_NO_PUREFN=1`) |
| `f81b240` | `Root::PArr` (array parameters in typed code, also for static units), the false-recursion fix, test extended (`const A: [` asserted) |

Not done here: "wide value reached an integer-only path" (70 units), calls with output/ref arguments and functions that read
module variables (they need the kernel's cells).

## 5. OpenTitan hello, flat (RTLMeter flags, `CARCILATOR_CODEGEN=native`, same host, load average 17-25)

Gate: stdout identical to Verilator's apart from the `- ...` footer lines: **identical in all three runs**; activations,
notifications and waiter checks are equal (127 427 906 / 115 774 014 / 1 102 323 895; the last run has two fewer threads, two
units went static through the array parameters).

| run | wall | |
|---|---|---|
| v8-ot head (docs/spikes/v8-ot.md, load average 45) | 1 395 s | |
| this lane, cap lifted only (model generates again), nothing else | **305.5 s** | 23 plan rounds, 1 790 s generation |
| + typed calls (`pf`), Keccak still refused by the array parameters | 201.3 s | |
| + array parameters (**final**) | **173.1 s** (173.4 s with `CARC_RT_PROF`) | 2 plan rounds, 1 191 s generation |
| Verilator 5.053, same flags, same host | **13.4 s** | 12.9 x |

(The first row is the v8-ot measurement on a machine twice as loaded; the second row is the fair "before" for the typed
calls.) `CARC_RT_PROF` of the final model, 171 995 samples: thread bodies 51.9 %, **notify 36.8 %**, static evaluation 4.9 %,
kernel 4.8 %, nba-write 1.6 %. Before (`pf` without array parameters, 209 410 samples): thread bodies 51.5 %, notify 37.2 %.
The ten Keccak threads that were 37 % of the v8-ot run are now below 1 % each (tids 56 327-56 331 of the profile, 281-435
samples each; they were 3 140-4 001 before the array parameters and ~5 ms per activation before the typed calls).

Top threads of the final profile (thread -> process -> what it writes):

| samples | process | kind | writes |
|---|---|---|---|
| 1 635 (0.95 %) | p189320 | AlwaysFF | `keymgr.u_ctrl.key_state_q`, `key_state_ecc_q` |
| 560 | p125370 | AlwaysFF | `rv_plic.u_gateway.ia` |
| 546 / 506 | p147962 / p147961 | AlwaysFF | `kmac.sw_key_data_reg` |
| 521 | p193348 | ContAssign | `csrng_state_db.state_db_*` |
| 435 / 354 | p148290 / p148292 | ContAssign | `kmac.u_sha3.u_keccak.keccak_out` |
| 415 / 384 | p136840 / p125369 | AlwaysFF | `aes_core.key_init_q`, `rv_plic.ip` |
| 392 / 273 / 270 | p210897 / p209172 / p215981 | AlwaysFF | ibex `rvfi_stage_*`, lockstep `shadow_inputs_q` |
| 288 / 274 | p220906 / p221260 | ContAssign | `u_xbar_main.u_sm1_*.gen_arb_ppc.u_reqarb.data_i` |

The profile is flat: no thread above 1 %, 57 331 threads, 127 M activations each waking ~9 waiters (1.1 G waiter checks, 37 %
of the time in `notify`). The remaining cost is the number of event-driven units (57 285 of 228 274, mostly the schedule's
`LatchGlitch` rule and its closure) and their wake-up traffic, not any single computation. The generated crates
carry no debug info, so symbol-level SV attribution is by process (`CARC_NATIVE_PROCS=<ids>` prints the written variables of
the named processes at generation).

## 6. Verification

Final binary = `f81b240` (the later commits only add env-gated logging and this note). Regress over the scheduling filter plus
`t_(x_|four|wide|func|dpi|flag_|hier|lib_|vpi|class|assoc)` (1 132 tests), `-j 2`, frozen binary:

| run | pass | baseline pass on the same tests | pass -> fail | fail -> pass |
|---|---|---|---|---|
| interp (`carcilator-interp`) vs `regress-status-v2.tsv` | 654 | 651 | none | `t_flag_timescale`, `_override`, `_override2` (v8-size3) |
| native-only vs `regress-status-native.tsv` | 718 | 715 | none | the same three |
| native (hybrid allowed) vs `regress-status-native.tsv` | 719 | 715 | none | the same three, `t_dpi_accessors` |

RTLMeter, native, full stdout minus the `- ...` footer, against Verilator's: **identical** for EL2 dhry (58 lines), E902 cmark
(23), C906 memcpy (10); OpenTitan hello identical (section 5). Crate tests of `carc-codegen-native` (lib + 29 integration
suites, `static_path` with `--test-threads 1`: 65 pass) and the `carcilator` tests `array_elem_sensitivity`,
`comb_partial_write`, `initial_order`, `timescale_option`, `ibex_static_start`: all pass except the one failure that is
already on lane/v8-el2 (section 8). `cargo fmt --check` and `cargo clippy -D warnings` (both crates, all targets): clean.

## 7. Edits outside the owned area

None outside `carc-codegen-native` (`body.rs`, `design.rs`, `fast.rs`, `hier.rs`, `stat.rs`, tests, this note).
`stat.rs` / `fast.rs` are v8-el2 / v8-c906 territory: the edits are `array_cascade`, `wide_native_set` log, `Root::PArr`,
`not_native_cause`, `pure_function` (new functions, no change of existing behaviour except the false-recursion fix).

## 8. Not done

* Exact subscription to / access of native unpacked arrays by the event kernel (section 2); the wide native boundary
  (sections 3, 4): 1 028 + 70 first-round units stay on the kernel, `otbn_alu_bignum` among them.
* Typed `[u64; K]` values in `body.rs` in general: only calls of whole pure functions are typed.
* `notify` is 37 % of the OpenTitan run: 1.1 G waiter checks for 116 M notifications.
* A pre-existing failure of `static_path::four_state_nets_read_by_static_units_are_native_two_plane_fields` (13 static units
  under the minimum) on lane/v8-el2 8f446e1 itself, with every switch of this lane on or off.
