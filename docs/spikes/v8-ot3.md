# v8-ot3: OpenTitan 12.9x -> 10x: loop census, notify cost, cell-level kernel filters

Lane v8-ot3 on lane/v8-ot2 (aa22e5d). Scratch `/mnt/bulk/carc-tmp/v8-ot3`; models built on CPUs 16-31, every run
measured on CPUs 20-21 (the machine was at load 8-17 the whole time: other lanes and my own builds/regress). Same flags
as `docs/spikes/v8-ot.md` / `v8-ot2.md` (flat OpenTitan hello, RTLMeter `chip_sim_tb`, `CARCILATOR_CODEGEN=native`).

## 0. Result

| model | what | wall | activations | stdout vs Verilator |
|---|---|---|---|---|
| base (aa22e5d rebuilt) | v8-ot2 final | **177.9 s** (v8-ot2: 173.1 s) | 127.4 M | identical |
| m1 | + bit-level loop cut-down, analysis fixes | 186.6 s (worse, section 1.4) | 93.4 M | identical |
| m2 | + loops through arrays stay dynamic as a whole | 170.2 s | 125.7 M | identical |
| m3 | + comb queues by level | 175.6 s | 120.8 M | identical |
| m5 | + value filter in the waiter lists (version 2) | 151.0 s | 120.8 M | identical |
| m7 | + direct BitVec clone, element filter (comb levels on) | 117.5 s (119.4 s with `CARC_RT_PROF`) | 120.8 M | identical |
| **m8 (shipped default: comb levels opt-in)** | m7 with `CARC_NO_COMB_LEVELS=1` at generation (= the default of `8f58e58`) | **125.0 s** | 125.7 M | identical |
| Verilator 5.053, same host, same flags (RTLMeter's `Vsim`) | | **11.3-11.6 s** | | |

Ratio: 15.5x (base) -> **10.9x** (shipped default, m8; 10.2x with the opt-in levels, m7). `CARC_RT_PROF` samples, base (v8-ot2) -> final: thread bodies 89 k -> 58 k, notify
63 k -> 43 k, static evaluation 8.4 k -> 7.8 k, kernel 8.2 k -> 8.2 k. Dynamic units, first plan 49 295 -> 38 532 with the
loop cut-down (the shipped switch setting keeps 49 207 because of section 1.4); final plan 57 283 -> 57 209.

What is *not* in the result: the dynamic unit count did not go down in the shipped configuration (section 1.4), and the
wide native boundary (section 3) is not done. The 34 % comes from the kernel (section 2).

## 1. LatchGlitch

### 1.1 What the rule refuses (first plan of flat OpenTitan, `CARC_SCHED_DEBUG`)

43 433 of the 49 295 dynamic units of the first plan are `LatchGlitch` seeds (the rest is closure). By pattern:

| pattern | units | SV example | where the rule is |
|---|---|---|---|
| combinational loop at unit level that is fed by comb logic and fails the whole-loop proof | 43 341 (12 loops: 20 957, 13 992, 2 566, 1 870, 1 667, 830, 750, 382, 166, 111, 35, 15) | TL-UL fabric: `flash_ctrl core_tl_req -> u_socket -> fifo_h/reqfifo (wvalid/rvalid/rready/wready) -> u_reg_core -> u_rsp_intg_gen -> flash_ctrl_core_tl_rsp -> u_xbar_main -> u_sm1_43 -> u_s1n_57 -> dfifo ...` (126 nodes in the shortest bit-level cycle of the 6 775-unit component); lc_ctrl/otp_ctrl (`otp_broadcast -> lc_ctrl_otp_device_id -> hw2reg -> transition_regwen -> lc_ctrl_fsm -> lc_otp_program -> otp_ctrl_lci -> part_fsm_err -> lc_escalate_en -> ... -> otp_broadcast`); AES control FSMs through `prim_buf` | `build.rs` loop section (`false_loop || unique_fixpoint`) |
| singleton hazard unit (keeps state on a path) with comb-written control reads that are not glitch-free | 102 (62 `always_latch` clock-gate cells `en_latch`, 40 `always_comb`: `u_ram_1p rdata_sram/rvalid_inst`, `otp_ctrl lc_escalate_en`) | `prim_clock_gating` latch, `prim_ram_1p` | `build.rs` latch section |

Why the 12 loops fail the proof (`SCHED-FALSELOOP` / `SCHED-PROOF`): 
* `false_loop` (bit-level acyclicity of the per-store dependence nodes) returns false as soon as one member keeps state
  (`hazard`: bits it writes but not on every path) or reads what it writes. Three kinds of member did this:
  * `keymgr_ctrl.sv:349-396`, `key_state_d = key_state_q; ... key_state_d[cdi_sel_o] = ...; key_state_d[i][0] ^= ...`:
    the dynamic-index store marked its whole hull "possibly stale" although `key_state_d` was assigned whole before it, so
    the variable was not a private temporary of the unit and the unit read what it writes. This one unit was the seed of
    **27 773** dragged units.
  * `otp_ctrl.sv:462-478` (`for (int k...) ... lc_tx_test_true_strict(lc_escalate_en[k])`) and
    `flash_mp_data_region_sel.sv:30-39` (`for (int i...) region_match[i] = ... mubi4_test_true_strict(...)`): a function
    call in the body of a counted loop made the loop non-canonical for the must-write analysis, so every element store
    counted as conditional.
* The whole-loop proof is all or nothing: one such member made the 20 957 units dynamic and the closure did the rest.
* After those are fixed, the same loops still contain **bit-level feedback** (section 1.3).

LRM view: nothing in IEEE 1800-2023 9.2.2.2 / 9.2.2.3 / 4.7 requires a combinational loop to be event-driven; the rule is
Carcilator's soundness condition (a loop that can keep state must not be fed by values that glitch on the way to their
settled value). Verilator has no such rule: V3SchedAcyclic.cpp (`:301-370`) breaks the cycles that remain after
V3BitBlast.cpp/V3Decompose.cpp (`:17`/`:19`) have removed the false loops at bit level, and orders the rest as a settle loop
that iterates to convergence (`UNOPTFLAT`, `DIDNOTCONVERGE`); `V3Order.cpp:50-57` makes the generated signal of comb logic
"cutable, as circular logic may require". It evaluates comb logic once per eval, so there is no glitch to be robust to.

### 1.2 Changes

| commit | change |
|---|---|
| `a1a66bf` (carc-schedule) | A loop that fails the whole-loop proof is cut down to its **bit-level feedback groups**: nodes for every member (a conservative node for a stateful or self-reading one), strongly connected components of the node graph (Tarjan), units sharing a component form a group. Only a group that is not stateless with one fixed point (`unique_fixpoint`) goes dynamic, and the closure drags only the group of the unit. The members off every feedback path keep the latch rule of their own and run as an ordinary proven loop step. `CARC_NO_LOOP_SPLIT=1` is the A/B switch. Tests `stateful_member_off_every_feedback_path_does_not_make_its_loop_dynamic` (red with the switch set: both units dynamic, `LatchGlitch`), `stateful_member_on_a_feedback_path_stays_dynamic`, and the scheduled-vs-interpreter design `stateful_member_off_feedback` in `equiv.rs` (green both ways: an equivalence guard, not red first) |
| `c182858` (carc-analyze) | Counted loops may contain calls with input-only arguments whose callee never touches the counter (`must_writes(.., callee)`; `None` = a call cannot be followed). Tests `counted_loop_with_a_pure_call_writes_every_element` (red first), `counted_loop_whose_call_takes_the_counter_by_reference_stays_a_hazard` |
| `3f79532` (carc-analyze) | A store at an unknown index no longer makes the bits already assigned on every path non-private (`must.rs walk`: only `hull - cur` is "bad"). Tests `dynamic_index_store_over_bits_already_assigned_keeps_a_temporary` (red first, checked by reverting the hunk), `..._not_assigned_is_not_a_temporary_beyond_the_assigned_ones` |
| `4ff8206`, `e18da23` | `CARC_SCHED_DEBUG`: `SCHED-LOOPCENSUS`, `SCHED-LOOPSPLIT`, `SCHED-CYCLE` (a shortest cycle of every large feedback component), `SCHED-READSDYN` (cells `ReadsDynamic` spreads through), `SCHED-PROOF-WHY` |

### 1.3 What is left after the cut-down

First plan: dynamic units 49 295 -> **38 532** (-22 %), static 139 701 -> 150 426. The groups left dynamic are 11 280 units in the hierarchical plan (6 775, 2 173, 1 545, 619, 165, 3) and 7 584 in the flat one
(5 005, 1 401, 766, 299, 110, 3): real, if over-approximated, bit-level feedback. Their proof fails:
"budget exhausted at depth 40" (2 173-unit group), "two writers of a bit, or too many bits" (the 6 775-unit TL-UL
component: `MAX_BITS`), and the per-component shortest cycles above are structural paths of valid/ready handshakes whose
combinational dependence (`a_ready`/`d_valid` through FIFO bypasses, arbiters, `hold_all_requests`) is excluded by logic
(TL-UL guarantees `a_valid` never depends on `a_ready`), which needs the three-valued case-split proof at a scale
(thousands of units) it was not built for. I did not extend the proof.

Closure, measured (`SCHED-READSDYN`, `CARC_SCHED_DEBUG`): 26 769 of the units dragged in the hierarchical plan and 25 762 in
the flat one are `ReadsDynamic` through **opaque wide cells** (no native field): OTBN `u_rd_mux_a.in_i` / `u_rd_mux_b.in_i`
(9 984 + 9 984), the register file `rf` (19 968 in the flat plan), `ispr_rdata_no_intg_mux.in_i` (2 304),
`u_logical_res_mux.in_i` (1 024) ... So a dynamic seed in the OTBN cone drags ~25 000 units through cells that cannot cross
the boundary; removing the seeds without the wide boundary (section 3) only moves them.

### 1.4 Why the cut-down is not on for loops through arrays, and the measurement that showed it

m1 (cut-down on everywhere) did less event work (activations 127 M -> 93 M, waiter checks 1.10 G -> 0.88 G, threads
57 k -> 48 k) and ran **5 % slower** (186.6 s against 177.9 s): static evaluation went from 8.4 k to 58.6 k samples. The
code generator keeps a proven loop that reads and writes an unpacked array one settle step (`stat.rs through_array`: an array
write marks only the readers after the writer), and `CARC_LOOP_LOG` showed three such loops of 5 598 - 6 326 units
(OTBN register file): evaluated twice, whole, whenever one input is dirty. Commit `e18da23` leaves a loop whose units read and
write one unpacked array dynamic as a whole (`Sched::through_array`). With it the final plan is the base plan to within 74
units (m2). To make the cut-down pay, the dirty-driven expansion of a proven loop through an array has to be done first.

## 2. Notify

### 2.1 Where 116 M notifications become 1.1 G checks

`CARC_RT_STATS=cells` (new, `kernel.rs`) and `CARC_CELL_NAMES=<ids>` (new, prints the variables behind the ids), base model:

| cell | notifies | waiter checks | fires | waiters |
|---|---|---|---|---|
| `u_xbar_main.u_s1n_32.tl_u_o` (array of `tl_h2d_t`, 25 elements) | 12.9 M | **322 M (29 %)** | 1.4 M | 25 |
| `ibex.g_pmp.pmp_i.region_match_{eq,gt,lt}` x 2 (ibex and its lockstep shadow core; 48 bits, one select waiter per bit) | 1.26 M each | 6 x 60 M = **361 M** | 1.7-4.0 M each | 48 |
| `ibex.g_pmp.pmp_i.region_match_{all,basic_perm_check}` x 2 | 0.05-0.6 M | 17 M | | 6-48 |
| `u_xbar_main.tl_s1n_32_ds_h2d`, `u_s1n_27.tl_u_o`, `u_otbn ... ispr_rdata_no_intg_mux.in_mux` (256 waiters) | | 28 M, 14 M, 35 M | | |
| everything else | | ~270 M | | |

Seven cells are 62 % of the checks and under 7 % of their checks fire (arrays and bit-selects: a store changes one
element/bit, every waiter on the cell is looked at). The notify phase costs ~58 ns per check on average (64 s for 1.1 G):
the list is `(key, slot)`, so a check reads the waiter (a 200-byte-per-term structure), the thread and the term, and
`sweep` read every waiter a second time.

`perf` (dwarf call graphs of the generated binary) also showed what `CARC_RT_PROF`'s "thread bodies" and "notify" phases hide:
`SmallVec::extend(Cloned<slice::Iter<u64>>)` + `SmallVec::drop` + `Cloned::next` + malloc/free were 28 % of all samples. They
are `BitVec::clone` (the derived `Clone` goes through `SmallVec::from(&[u64])`), i.e. the wide-value `BitVec` code of the
event-driven bodies, not the waiter scans.

### 2.2 Changes (`carcilator-rt/src/native/kernel.rs`, `bitvec.rs`)

| commit | change | OpenTitan |
|---|---|---|
| `b9b72cf` | comb queues by level (see 2.3); list entries carry a copy of the term state for **whole two-state variables and narrow selects**: a store that changes nothing the term watches is dismissed from the list alone; per-slot version `wgen` replaces reading the waiter to tell a stale entry. Tests `list_tests::select_waiters_on_one_cell_wake_only_their_bit` (48 waiters, 500 random stores, checked against the XOR of the values), `stale_entry_of_a_recycled_slot_is_ignored`, existing `narrow_terms_fire_like_the_general_path` (it compares the filtered and the unfiltered path). These are exactness guards: they pass on the unfiltered kernel too, they were **not red first** | |
| `a42b093` | **version 1 was 25 times slower** (56-byte entries and an eager sweep: a thread that re-arms every activation shifted a list of thousands of entries per insert). Entries are 40 bytes; stale entries stay in place until they are half the list, and a re-arming thread overwrites its own stale entry (same key) instead of inserting | m5: **151.0 s** |
| `a92fdad` | `BitVec` clones its limbs directly up to the inline capacity (no `Cloned` iterator) | |
| `808f3d1` | filter for a waiter on one constant element of an array variable (value copy of the leaf in the entry; unknown bits demote the entry to the general path). Test `element_waiters_on_one_array_wake_only_their_element` (an exactness guard, **not red first**) | m7: **117.5 s** |

(The m4 run of version 1 is the "25 times slower" run; m5 is the fix without the clone and element changes; m7 has all.)

Exactness argument: an entry's copy is the term's own state (`Term::lv`/`lu`/`last`), updated at exactly the points where
`check_waiter` updates the term (a changed value goes to `check_waiter`, which stores it, and the entry is refreshed with the
same value); a value equal to the remembered one cannot fire any edge or change term (`check_waiter` falls through its
comparisons with no state change for them either). IEEE 1800-2023 9.4.2: an event expression sees a change of the bits it
names, nothing else.

### 2.3 Comb queues by level

`comb` / `comb_late` are queues by the thread's depth in the combinational network (`GlobalView.comb.level`, handed to
the spawn code by `fast::comb_level_stmt`), first in first out within a level, so that a thread whose inputs are computed by
other woken threads runs after them once instead of once per late input (IEEE 1800-2023 4.7: the order of active events is
nondeterministic, so any order is legal; the static schedule is levelized for the same reason; Verilator orders comb logic
by rank, `V3Order.cpp:57-75`). Measured effect on OpenTitan: activations -4 % (125.7 M -> 120.8 M), wall time within the noise
(m2 170.2 s -> m3 175.6 s). On C906 `memcpy` it was slower (section 5). It is therefore **opt-in** since `8f58e58`
(`CARC_COMB_LEVELS=1` at generation time; the kernel queues and `set_level` stay). Tests
`level_tests::comb_threads_run_shallowest_first`, `shallower_wake_during_the_drain_goes_first` were written with the
implementation, not red first (`set_level` did not exist). The regress (section 4) was run with the levels off, i.e. the
shipped default.

### 2.4 The final profile, mapped to SV

Final model (m7), `CARC_RT_PROF` 119 k samples: thread bodies 58.4 k (49 %), notify 42.8 k (36 %), kernel 8.2 k, static
evaluation 7.8 k, nba 2.1 k. The profile is flat: 57 258 threads, no thread above 1.0 % (thread 56617, 101 710 activations,
1 219 samples; then 545, 495, 471, 437 ...), and the generated process functions themselves are under 0.35 % of the
samples each (`perf`); the cost sits in shared helpers: `SmallVec` drop 7.2 %, `check_waiter` 7.0 %, `notify_now_inner` 2.8 %,
`Value::clone` 2.5 %, `free` 2.5 %, `BitVec::clone` 3.5 %, `malloc` 1.3 %. The processes with the largest own time
(`perf`, `CARC_NATIVE_PROCS`):

| process | kind | writes (SV) | own samples |
|---|---|---|---|
| p189320 | AlwaysFF | `keymgr.u_ctrl.key_state_q`, `key_state_ecc_q` | 0.34 % |
| p148289 / p148291 | ContAssign | `kmac.u_sha3.u_keccak.u_keccak_p.state_in` | 0.27 % / 0.23 % |
| p228269 | Always | `u_sw_test_status_if.sw_test_status_prev`, `sw_test_status`, `in_terminal_state`, `num_iterations` | 0.11 % |
| p136840 | AlwaysFF | `aes.u_aes_core.key_init_q` | 0.10 % |
| p217480 | AlwaysComb | lockstep shadow core `cs_registers_i.csr_rdata_int` | 0.10 % |
| p215981 | AlwaysFF | `ibex_lockstep.shadow_inputs_q` | 0.09 % |
| p147961 / p147962 | AlwaysFF | `kmac.sw_key_data_reg` | 0.07 % each |
| p125370 | AlwaysFF | `rv_plic.u_gateway.ia` | 0.06 % |

## 3. Wide native boundary: not done, and what the data says

Of the three causes of "not a native field" the largest, a wide (> 128 bit) variable or an array of wide elements that
event-driven code touches, needs a boundary protocol the static emitter does not have. What I established:

* The static emitter already has `[u64; K]` fields (`wide_native_set`); the thread emitter (`body.rs`) reads a native
  variable as `bv(w, w.sd.v<i> as u128)` and writes it back as `ub(&cur) as <ty>`, typed paths (`read_typed`, the integer
  store with `setb`, `nba_t`) assume at most 128 bits, and the planner's `inputs` / `written` / `sync_out` / `np` /
  `trig_cur` fields are `u128` based. A conversion layer (`bvw`/`ubw` for `[u64;K]`, `sync_out` and `np` for wide
  scalars, an element conversion for arrays of wide elements) plus guards in the typed paths is the work; every unsupported
  shape already falls back through the `NATARR:` tag and the replan, which keeps the change incremental.
* It is the lever for the closure (section 1.3), not for the 1 028 + 70 first-round units alone: the OTBN cone is ~25 000
  units, the `rf` array has 19 968 readers.
* The kernel still pays for wide values in the BitVec bodies (28 % of the samples before `a92fdad`; `SmallVec` drop 7 % and
  `BitVec` clone 3.5 % after it).

I did not start it: after the loop census (section 1) it was clear that removing the dynamic seeds is a prerequisite
(`ignore_rf_bignum_spurious_we_errs` is inside a 6 775-unit feedback group) and that both are needed to change the unit
count; the kernel work (section 2) was the part that moved the wall time.

## 4. Verification

Frozen binary `808f3d1`; the later commit `2f2d073` is behaviour-neutral (a type alias for the loop nodes in
`carc-schedule/src/build.rs`, `cargo fmt` of `kernel.rs`/`design.rs`) and was checked by rerunning the `carc-schedule`,
`carc-analyze` and `carcilator-rt` tests and `cargo clippy` (clean) on it. Regress `-j 2`, CPUs 16-19. Filter: scheduling filter plus
`t_(x_|four|wide|func|latch|event|timing|wait|fork|hier|vpi|assoc)`, 713 tests (`t_fork_finish` excluded: it is a
pass -> fail **inherited at aa22e5d**, not caused by this lane — the aa22e5d binary prints `*-* All Finished *-*` forever after
`$finish` inside `forever fork ... join_any` (1.5 GB of output in two minutes natively; `regress-status-native.tsv` says pass,
`regress-status-v2.tsv` fail), and the output would fill the disk; I did not chase the cause):

| run | pass | baseline pass on the same tests | pass -> fail | fail -> pass |
|---|---|---|---|---|
| interp vs `regress-status-v2.tsv` | 422 | 422 | none | none |
| native-only vs `regress-status-native.tsv` | 458 | 458 | none | none |
| native (hybrid allowed) vs `regress-status-native.tsv` | 458 | 458 | none | none |

(The regress ran twice; the first interp run died at 400 MB of driver log from `t_fork_finish`, and a first native run was
discarded because I edited the kernel under it: generated crates depend on the worktree's `carcilator-rt` by path.)

`cargo test --release`: carc-analyze (all), carc-schedule (all suites incl. `equiv`, `shape`), carcilator-rt (37 lib
tests + suites), carc-codegen-native (lib + 29 suites; `static_path` with `--test-threads 1`: 65 pass, 1 fail =
`four_state_nets_read_by_static_units_are_native_two_plane_fields`, the failure v8-ot2 section 8 already records at
aa22e5d), carcilator `array_elem_sensitivity`, `comb_partial_write`, `initial_order`, `timescale_option`,
`ibex_static_start`: pass.

OpenTitan hello stdout identical to Verilator's (footer `- ...` lines excluded) in every model above.

The regress was repeated on the shipped default (`8f58e58`: comb levels off): native-only 458 = 458, hybrid 458 = 458, no pass -> fail (the interp run is unaffected: `carc-codegen-native` is not in its path). A 902-test stratified sample (`--sample 900`, native-only, first binary): 507 = 507 with one pass -> fail, `t_benchmark_mux4k_onecpu` (needs `numactl` with the lane's CPUs, `v8-ot.md` section 5, not a bug) and one fail -> pass, `t_flag_timescale_override` (v8-size3).

## 5. RTLMeter (native, full stdout minus the `- ...` footer against RTLMeter's own `stdout.log`)

Built with the final code (comb levels on, binary `m7`; levels off changes nothing for E902/EL2 and see C906 below), run
on CPUs 20-21 with nothing else of mine there, against the aa22e5d binary ("before"), and against Verilator's own `Vsim` from
the RTLMeter work tree on this host (CPU 24). All six model runs print stdout identical to RTLMeter's `stdout.log`
(its `  167.22 | ` timestamp prefixes stripped, the `- ...` footer lines excluded).

| design / test | before (aa22e5d) | after | Verilator, this host | RTLMeter's own time |
|---|---|---|---|---|
| VeeR-EL2 `dhry` +iterations=17500 (59 lines) | 58.9 s | 57.5 s | 49.3 s | 49.9 s |
| XuanTie-E902 `cmark` +iterations=120 (24 lines) | 146.7 s | 144.9 s | 167.3 s | 167.3 s |
| XuanTie-C906 `memcpy` +iterations=7000 (11 lines) | 68.4, 67.6, 67.5 s | levels on: 73.6, 74.3, 73.3 s; levels off: 68.7, 70.8, 72.7 s | 36.0 s | 34.0 s |
| OpenTitan `hello` (section 0) | 177.9 s | 117.5 s (levels on) | 11.3-11.6 s | 16.5 s |

C906 is the one design that got slower (+9 % with the level queues, up to +8 % without them in the noisy reps): the
level queues were not justified by any measurement, so they are now **opt-in** (`CARC_COMB_LEVELS=1`, commit `8f58e58`);
the remaining C906 difference after that (68.7-72.7 s against 67.5-68.4 s) is within the spread of three reps on a machine
with other lanes' work, and I did not find its cause (the candidates are the value filter's 40-byte list entries and the
`BitVec::clone_from` rewrite; neither has a switch, section 7).

(`rtlm_all.log` shows two "stdout DIFFERS" lines for E902 and C906: the diff script did not strip RTLMeter's timestamp prefix
yet. The corrected comparison is the table above.)

## 6. Edits outside the owned area

| file | edit | commit |
|---|---|---|
| `crates/carc-analyze/src/footprint.rs`, `footprint/must.rs`, `units.rs` | `must_writes` takes the callee accesses; counted loops with pure calls; inexact stores and temporaries | `c182858`, `3f79532` |
| `crates/carc-codegen-native/src/stat.rs`, `fast.rs`, `design.rs`, `hier.rs` | comb levels handed to the spawn code (`set_comb_levels`, `comb_level_stmt`), `CARC_CELL_NAMES`; v8-el2b territory is the race/hybrid rules and `stat.rs` split units, none of which this touches | `b9b72cf` |
| `crates/carc-schedule/src/build.rs` | loop cut-down, debug output | `a1a66bf`, `4ff8206`, `e18da23` |
| `crates/carcilator-rt/src/native/kernel.rs`, `bitvec.rs` | section 2 | `b9b72cf`..`808f3d1` |

## 7. Not done

* The wide native boundary (section 3) and, with it, the OTBN closure; the unit counts did not move in the shipped
  configuration.
* Dirty-driven expansion of a proven loop through an unpacked array (needed before the cut-down can be applied to the OTBN
  loops, section 1.4).
* A proof for the TL-UL handshake components (6 775 and 2 173 units, section 1.3).
* `BitVec` temporaries of the thread bodies: `SmallVec` drop 7 %, `BitVec` clone 3.5 %, `check_waiter` 7 % are the top of
  the final profile; typed `[u64; K]` thread values (v8-ot2 section 8) remain the way to remove them.
* `t_fork_finish` prints forever (section 4).

## 8. Why each thread is dynamic (final plan, m8-equivalent, `CARC_RT_PROF` + `CARC_RT_THDUMP`)

Tools added for this (debug only): `CARC_SCHED_DEBUG` prints `SCHED-ATTR` per dynamic unit (seed = root of the drag chain,
reasons of both, loop group `cycN:size` or `:whole`, own and seed write); `CARC_ATTR=1` prints `CARC-GID` (global unit ->
process); `CARC_RT_THDUMP=1` (with `CARC_RT_PROF=1`) prints every thread's run function, activations and samples; the join
(`nm` of the binary, thread function `...m<k>p<pid>`) is a 60-line script in the scratch directory. 57 258 threads, all
mapped; 125.45 M activations; 64 757 samples attributed to threads (the kernel's current-thread slot: thread body and notify
phases; the rest of the run's samples is kernel/static). The final plan has **57 209 dynamic units, by own reason:
ReadsDynamic 30 229, LatchGlitch 17 157, FeedsDynamic 7 776, Incomplete 2 035** (Incomplete = the generator cannot emit the
unit, the "forced dynamic" ones), a handful of Conflict/BlockingRace/Timed/Suspends.

**Key fact: the 13 992-unit flat loop is dynamic as a whole.** `cyc13992:whole` is the glitching loop of section 1 that the
cut-down skips because it goes through an unpacked array (section 1.4): it is the seed of most of the dynamic activations
below. With the cut-down it would be 5 005 + the rest.

| seed / reason (root module) | threads | activations | % | samples |
|---|---|---|---|---|
| LatchGlitch loop cyc13992 (whole), seeds in `u_xbar_main.u_s1n_32` (`tl_u_o`) | 240 | 12.39 M | 9.9 | 15.4 k |
| LatchGlitch loop cyc13992, seeds in `u_rv_core_ibex.u_core.u_ibex_core` | 471 | 9.75 M | 7.8 | 2.9 k |
| Incomplete (forced), `ibex ... gen_lockstep` shadow core | 1 104 | 7.50 M | 6.0 | 4.0 k |
| FeedsDynamic closure of cyc13992 seed `u_kmac.u_sha3.state_guarded` | 1 070 | 7.17 M | 5.7 | 5.9 k |
| ReadsDynamic closure of cyc13992 seed `u_otbn.u_otbn_core.u_otbn_alu_bignum` | 23 878 | 7.02 M | 5.6 | 4.0 k |
| ReadsDynamic closure of seed `u_kmac.u_sha3.state_guarded` | 138 | 5.94 M | 4.7 | 7.1 k |
| ReadsDynamic closure of cyc13992 seeds in `u_ibex_core` | 879 | 4.37 M | 3.5 | 1.3 k |
| FeedsDynamic seed in ibex lockstep (cyc388) | 219 | 3.71 M | 3.0 | 0.4 k |
| FeedsDynamic closure of cyc13992 seeds in `u_ibex_core` | 152 | 2.58 M | 2.1 | 1.3 k |
| LatchGlitch cyc13992, `u_s1n_27.tl_u_o` | 40 | 2.19 M | 1.7 | 0.8 k |
| LatchGlitch cyc13992, `ibex gen_rams` | 84 | 2.04 M | 1.6 | 0.7 k |
| ReadsDynamic closure of Incomplete ibex lockstep | 101 | 1.97 M | 1.6 | 0.4 k |
| FeedsDynamic closure, OTBN alu seed | 1 635 | 1.53 M | 1.2 | 0.7 k |
| csrng cyc382 (`u_csrng_ctr_drbg_gen/upd`) seeds and closures | 240 | 2.3 M | 1.8 | 1.9 k |
| other (the long tail of 20+ rows of < 1 %: more `s1n`/`sm1` fifos, rom_ctrl, sram scrambler, flash `Incomplete`) | | rest | | |

Only latch-section singletons are absent from the top: the 102 clock-gate/ram latches are small. Every row except the ibex
lockstep `Incomplete` ones and the `Incomplete` flash/xbar ones is a consequence of the one loop.

By module prefix (the thread's own written variable, 2 levels; activations / samples):

| prefix | threads | activations | % | samples |
|---|---|---|---|---|
| `u_rv_core_ibex.u_core` (core, icache, PMP, lockstep shadow core) | 2 949 | 30.5 M | 24.3 | 11.0 k |
| `u_xbar_main.u_s1n_32` | 809 | 21.2 M | 16.9 | 17.0 k |
| `u_kmac.u_sha3` (Keccak) | 403 | 13.0 M | 10.3 | 12.9 k |
| `u_otbn.u_otbn_core` | 28 956 | 8.3 M | 6.6 | 4.5 k |
| `u_xbar_main.u_s1n_27` | 106 | 4.5 M | 3.6 | 1.2 k |
| `u_xbar_main.u_sm1_28` / `_30` / `_31` / `_29` / `_36` | ~90 each | 2.4 / 1.7 / 1.6 / 1.2 / 0.6 M | 1.9 / 1.3 / 1.2 / 0.9 / 0.5 | |
| `u_csrng.u_csrng_core` | 616 | 2.2 M | 1.8 | 2.0 k |
| `u_flash_ctrl.u_eflash` | 954 | 1.6 M | 1.3 | 0.5 k |
| `u_rom_ctrl.u_reg_regs` / `gen_rom_scramble_enabled` | 75 / 24 | 1.35 / 0.94 M | 1.1 / 0.8 | 0.6 k |
| `u_ast.u_ast_clks_byp` | 10 | 1.28 M | 1.0 | 0.1 k |
| `u_xbar_main.tl_s1n_32_ds_h2d` | 24 | 1.19 M | 0.9 | 1.4 k |
| `u_sram_ctrl_main.*` | 84 | 1.75 M | 1.4 | 0.5 k |

**Is OTBN mostly idle? Yes.** It owns 29 670 of the 57 258 threads (52 %) but 8.8 M activations (7 %) and 4.5 k of 64.8 k
samples (7 %): the wide boundary (section 3) would at best remove that 7 % of thread/notify time (plus the BitVec cost it
carries) in `hello`; it matters for the unit count and for OTBN-active workloads, not for this run. The time is in the
**ibex core + lockstep shadow core (24 % of activations, 17 % of samples)**, the **TL-UL fabric** (`u_xbar_main`:
`s1n_32` 17 %/26 % of samples, `s1n_27`, the `sm1_*` sockets: ~30 % of activations, ~34 % of samples), and **Keccak**
(`u_kmac.u_sha3`: 10 % of activations, 20 % of samples, the most expensive per activation: `state_guarded` closure).

**Why is ibex (PMP `region_match_*`) dynamic at all?** Two rules, by unit:
* The core proper (`u_ibex_core`, `g_pmp`, `icache`, `gen_rams`): `LatchGlitch`, through the 13 992-unit flat glitchy loop
  (the core's data/instruction request, `gnt`/`rvalid` comb paths into the TL-UL fabric close a handshake loop that goes
  through `u_xbar_main...tl_u_o`, an unpacked array) -> the loop is dynamic as a whole (section 1.4). The PMP units
  themselves are not stateful: they are dragged by `ReadsDynamic`/`FeedsDynamic` from the loop's seeds, 9.3 M activations
  for `g_pmp` threads (about 1 790 threads).
* The lockstep shadow core (`ibex_lockstep.u_shadow_core`, including its own `g_pmp`): `Incomplete`, i.e. the code
  generator cannot emit the unit (forced dynamic; 2 035 such units in the plan), and `FeedsDynamic`/`ReadsDynamic` of those,
  inside a 388-unit cycle. Its `region_match_*` cells are half of the hot cells of section 2.1 (the other half belong to the main core).

What would move the numbers, in order: (1) make the loop cut-down apply to the loops through arrays (dirty-driven expansion
of a proven loop through an unpacked array, section 7) - it turns the largest seed from 13 992 units into groups of at most
5 005 and removes the root of the `ibex`/`s1n`/`kmac` closures; (2) the 2 035 `Incomplete` units (lockstep shadow core: find
which constructs the emitter refuses; `CARC_NATIVE_LOG` has the reasons); (3) only then the wide boundary for the OTBN cone.
