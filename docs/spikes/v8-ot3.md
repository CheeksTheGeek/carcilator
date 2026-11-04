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
| **m7 (final)** | + direct BitVec clone, element filter | **117.5 s** (119.4 s with `CARC_RT_PROF`) | 120.8 M | identical |
| Verilator 5.053, same host, same flags (RTLMeter's `Vsim`) | | **11.3-11.6 s** | | |

Ratio: 15.5x (base) -> **10.2x** (final). `CARC_RT_PROF` samples, base (v8-ot2) -> final: thread bodies 89 k -> 58 k, notify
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
| `b9b72cf` | comb queues by level (see 2.3); list entries carry a copy of the term state for **whole two-state variables and narrow selects**: a store that changes nothing the term watches is dismissed from the list alone; per-slot version `wgen` replaces reading the waiter to tell a stale entry. Tests `list_tests::select_waiters_on_one_cell_wake_only_their_bit` (48 waiters, 500 random stores, checked against the XOR of the values), `stale_entry_of_a_recycled_slot_is_ignored`, existing `narrow_terms_fire_like_the_general_path` (it compares the filtered and the unfiltered path) | |
| `a42b093` | **version 1 was 25 times slower** (56-byte entries and an eager sweep: a thread that re-arms every activation shifted a list of thousands of entries per insert). Entries are 40 bytes; stale entries stay in place until they are half the list, and a re-arming thread overwrites its own stale entry (same key) instead of inserting | m5: **151.0 s** |
| `a92fdad` | `BitVec` clones its limbs directly up to the inline capacity (no `Cloned` iterator) | |
| `808f3d1` | filter for a waiter on one constant element of an array variable (value copy of the leaf in the entry; unknown bits demote the entry to the general path). Test `element_waiters_on_one_array_wake_only_their_element` | m7: **117.5 s** |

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
(170.2 s -> 175.6 s). It stays on (`CARC_NO_COMB_LEVELS=1` is the generation-time A/B switch; tests
`level_tests::comb_threads_run_shallowest_first`, `shallower_wake_during_the_drain_goes_first`; written with the
implementation, not red first: `set_level` did not exist) because the regress is neutral; take it out if a later
measurement keeps showing no gain.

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

RTLMeter: see section 5.

## 5. RTLMeter (native, full stdout minus the `- ...` footer against RTLMeter's own `stdout.log`)

RESULTS_RTLMETER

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
