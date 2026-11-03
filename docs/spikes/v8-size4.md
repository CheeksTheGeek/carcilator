# v8-size4: flat OpenTitan correctness, Caliptra initial order, per-instance code sharing

Lane v8-size4 on lane/v8-size3 (d099bf7). Scratch `/mnt/bulk/carc-tmp/v8-size4`, CPUs 16-31 shared, design
builds in one `systemd-run` scope (20 GB).

## 1. Flat OpenTitan: the bug was never the flattener

v8-size3 saw the flat OpenTitan model print nothing and run past Verilator's finish time. The hierarchical path
was the proposed reference; it never gets as far as the failing point, and it is wrong in the same way (below).
Three independent bugs sat between OpenTitan `hello` and the reference output. None is in `flatten`.

Method (each step is minutes, not the 17-minute design build):

1. A probe testbench (a copy of `chip_sim_tb` with `$display` of a few internal signals every 20 us) built with
   Verilator (2 minutes) and with the flat native build; first divergence = first differing probe line.
2. Once a divergence is localised to a module, a **standalone harness** of that module (inputs driven by a
   10-line testbench, the real OpenTitan sources from the RTLMeter filelist) built with Verilator, the interpreter
   and the native generator: seconds per iteration instead of 17 minutes. Generated sources are kept in
   `<Mdir>/.<prefix>_rsn/c/n_top/src/main.rs`; editing them and running `cargo build --release --offline` in that
   workspace (`CARGO_TARGET_DIR=<CARCILATOR_TARGET_DIR>/slot0`) takes 1 minute and lets `eprintln!` probes go
   into the generated code.

### 1a. `always_comb` dropped a whole variable from its sensitivity list (interpreter and native)

Symptom: at t = 20 us the ROM-check FSM reads the KMAC through `kmac_app`; Verilator's `kmac_app` leaves `StIdle`
within 3 cycles, ours never did: `arb_valid = 0` with `app_reqs = 100`.
`prim_arbiter_fixed` is a binary tree of `always_comb` blocks over one vector `req_tree`
(`req_tree[Pa] = req_tree[C0] | req_tree[C1]`). LRM 9.2.2.2.1 leaves out of the implicit sensitivity list only the
expressions the block also writes, by longest static prefix; the interpreter and both native emitters dropped the
**variable** as soon as the block wrote any part of it. Each node block therefore never woke for its children.

Reproducers: a 3-line `v[1] = v[0]` chain and an 8-line tree (`crates/carcilator/tests/comb_partial_write.rs`,
red before: `000 001 000` against Verilator's `000 111 000`), and `kmac_app` itself in a 30-line harness
(`valid`/`idx` did not follow the requests in interpreter, native, flat and hierarchical native alike).

Fix: `Body::comb_uncovered_reads` (carc-ir `body.rs`): the variables an `always_comb` reads through bits no write of
the block covers. Writes are whole variables or constant part-selects (`Slice` with a constant offset, evaluated with
a small constant folder because slang leaves `1 - 1` style offsets of `[N:0]` ranges unfolded), reads are `Extract`s
of a constant offset from a `Read` of the variable, or the whole variable; anything else (calls, dynamic offsets,
element or member selects, hierarchical places) keeps the old rule, so no design gets less sensitive. The interpreter
(`sched.rs` `spawn`), the hierarchical emitter (`hier.rs`) and the single-instance emitter (`design.rs`) keep such a
variable in the sensitivity list. The static analyser (`carc-analyze`) already worked on bit ranges.

### 1b. Native `start` ran the pass-1 event threads before the first static evaluation

After 1a the boot ROM check completed (HB probes identical to Verilator through 780 us), but the CPU trapped at its
first `auipc`: the data address was `pc` without the `0x10018000` immediate. A harness of `ibex_top` (a 70-line
testbench with a tiny instruction memory) matched Verilator in the interpreter and was wrong in native with
the hierarchy flattened, per-definition and with `CARC_NO_DIRTY=1` unset. `CARC_NO_BOUNDARY=1` and
`CARC_NO_DIRTY=1` made it right: the dirty-tracking notification of static outputs to event threads.

Cause (probes in the generated `main.rs`): `ibex_id_stage` has `assign alu_op_b_mux_sel = lsu_addr_incr_req ?
OP_B_IMM : alu_op_b_mux_sel_dec`, a continuous assignment the planner keeps on the event kernel (it feeds dynamic
units). `start()` spawns the pass-1 (continuous assignment) threads and then calls `k.settle(w)`; `settle` takes the
active threads **before** the static evaluation, so the thread read the decoder output (static) as 0, and the first
static evaluation, which takes the `np` snapshot waiters are told changes against *after* it ran, then moved the
decoder output to 1 without telling anyone: the thread never ran again and `alu_op_b_mux_sel` stayed 0 for ever.
`Kernel::run` already runs the static evaluation first ("static units settle before the initial blocks,
`createSettle`"); `start()` did not for the pass-1 settle.

Fix (`hier.rs` `start`): when there is a static plan, run `static_eval` once before `k.run_preponed(w); k.settle(w)`.
Test: `crates/carcilator/tests/ibex_static_start.rs` (the ibex harness against Verilator's output; needs
`OPENTITAN_SRC`, skipped otherwise; red before the fix: `ST addr=00008080` for `1001ff38`). I did not find a small
SystemVerilog reproducer: eight shapes of "dynamic assignment reads a static output that changes at the first
evaluation" all computed the right value, so the trigger depends on the planner's dirty-list layout of a design
this size.

### 1c. Result: OpenTitan hello is NOT demonstrated; flattening with dropped exports is opt-in again

With 1a alone (flat4) the model passes the ROM check and runs on; with 1a + 1b (flat7) the probes agree with
Verilator up to 780 us (flat5, 1a only, same HB lines; the 1b-only symptom is the `auipc` trap at 361 us) and the CPU
now executes real code. But no `hello` line was produced: sim time stopped advancing at 518 565 for more than 30 minutes
at 100 % CPU (killed after 75 min, the first reference line is at 765 125). Statistics lines (one per 4.2 M activations)
came every 3-6 minutes before and none after 518 565; `gdb` samples sat in `run_thread -> flush_notes ->
notify_now_inner -> check_waiter -> Vec<Value>::clone`, the per-waiter clone cost already named in v8-size2 section 5.
I could not tell a livelock from a quadratic notify cost. flat4 (without 1b) reached 2.8 M in 45 min only because
its CPU had trapped and parked.

Because the gate (hello identical to Verilator) is not met, `flatten_unreachable_exports` is **opt-in**:
`CARCILATOR_FLATTEN_DROP_EXPORTS=1` (`design.rs`). Without it OpenTitan takes the hierarchical emitter again, which has
bugs 1a and 1b too, now fixed, but runs at about 453 k simulated time in 40 minutes (v8-size2) so its `hello` was not
run either. The integrator can switch the default back once the notify cost is handled (v8-speed's area).

### 1d. Flatten audit by forcing it on the Verilator suite

`CARCILATOR_FORCE_FLATTEN=1` (new developer knob, `design.rs`) flattens every multi-instance design before the
static plan. Of the 4524 suite tests 744 flatten ; native-only regress of those with the
flatten forced: 628 pass, 11 pass -> fail against the baseline (the list of flattening tests came from a throw-away debug hook, since removed). Four are not flatten bugs (`t_benchmark_mux4k_onecpu`:
numactl against the lane's CPU set; `t_lib_inst_name*` x5: a `ContextRef` build error in `--lib-create` designs
that the default path never flattens; `t_vpi_interface_ref_hier`) and the three `t_x_rand_stability*` differ in
the per-instance order of `--x-initial unique` randomisation, which a flat variable order changes. None is an
OpenTitan issue and none reaches a design that is flattened by default (the knob is off by default).

## 2. Caliptra initial order

### 2a. Untimed `initial` blocks start before timed ones (interpreter, hierarchical and single-instance native, flatten)

Verilator's `_eval_initial` runs every untimed `initial` and then starts the coroutines (`Vtiming__<n>`) of the timed
ones; both orders are LRM-legal. `Design::vl_initial_slots` (interpreter `spawn_all`, flatten), the hierarchical
emitter's `vl_initials` and the single-instance emitter's spawn list now take the untimed blocks first and the timed
ones after, each group in `vl_order`. "Timed" is `Design::process_is_timed`: the body has a delay, event wait,
`wait`, `wait fork` or `fork`, or calls (transitively, through definition, package, class, virtual and hierarchical
calls) a task that does. Test `crates/carcilator/tests/initial_order.rs` (one module, a hierarchy, a block calling a
waiting task; interpreter, native, flatten forced, hierarchical event kernel; expected text is Verilator 5.053's;
red before in the interpreter).

### 2b. Module fanout counts cells, not elaborated instances

`V3Graph::orderDFSIterate` (`V3GraphAlg.cpp:541`) adds the number of in-edges of a *module* vertex, that is the
instantiating **cells**, to its fanout. `Design::vl_order` counted elaborated instances, so a leaf below a module that
is instantiated n times counted n times and outweighed a sibling with a truly larger sub-hierarchy. Reference
(`%m` in an `initial` of every module, Verilator 5.053) for `t: p1..p4 (P: a (A: l)), q (Q: l1 l2 l3)` is
`t q q.l3 q.l2 q.l1 p4 p4.a p4.a.l p3 ...`; before, `p4` went first. Test `fanout_counts_instantiating_cells_not_instances`
(carc-ir `tests/order.rs`, red first).

Verilator inlines every non-interface module of Caliptra (its model has classes for the six interface types only), so
this order is the whole of `Vsim`'s `_eval_initial` order for it.

### 2c. Caliptra hello with (a) + (b) only

Native, RTLMeter flags, build 896 s, run about 20 min (Verilator 3.4 s). The stdout is identical to Verilator's
except for one branch: the `DCCM pre-load` / `Randomized mode` / `STRAP_*` lines and everything after the boot FSM
match, the lines of the reference's `Breakpoint not set; skipping BOOTFSM_GO step` are replaced by
`Polling Flow Status...`, `Ready for Fuses deasserted after polling 1 times`, `Writing BootGo register`
(`BootFSM_BrkPoint = $urandom_range(1,0)` takes the other value).

(c), the hoisting of `force x = $urandom()` to time 0 (`VforceRHS`), is **not** implemented. Experiment: inserting
`repeat (46) void'($urandom());` before the `BrkPoint` draw (the 46 hoisted draws of v8-size3's table) left the branch
unchanged (same diff, 30 min run). I did not re-trace the draw index (v8-size3 used gdb on the reference and a counter in
the interpreter), so this does not show whether the draw number or something else differs; an implementation of (c) would
be a guess. It would also need Verilator's unrolling of the generate loops and constant pruning of `slot_id == 23` to get
the count of 46, which has no counterpart in a procedural-loop IR. Left open, nothing is added to `docs/divergences.md`.

## 3. Per-instance code sharing: not done

Not started. After sections 1 and 2 (three root causes found, each by building a 17-minute OpenTitan model several
times) there was no budget left for the redesign: it replaces every `inst`-keyed emitter path in `hier.rs`,
`body.rs`, `dpi.rs` and the kernel's thread table by a (Definition, parameter block) pair, and each of C910, Caliptra,
OpenTitan and NVDLA takes 15-30 minutes per build. Measured before this lane (v8-size2): Caliptra 156 707 process
functions have 38 554 distinct shapes, OpenTitan 387 849 have 61 094. Sizes and build times today (this lane, native,
RTLMeter flags, 20 GB scope): OpenTitan flat 994-1 140 s to build; Caliptra hierarchical 896-936 s. C910 and NVDLA
were not rebuilt.

## 4. Verification

Final binary (`d998d55` plus nothing else), regress over the scheduling filter plus
`t_(time|urandom|random|dpi|flag_timescale|initial|force)` (687 tests; the brief's `order` is in the filter):

| run | pass | baseline pass on the same tests | pass->fail | fail->pass |
|---|---|---|---|---|
| interp (`carcilator-interp`) vs `regress-status-v2.tsv` | 346 | 342 | none | `t_flag_timescale`, `_override`, `_override2`, `t_timescale_default` |
| native (`CARCILATOR_CODEGEN=native`) vs `regress-status-native.tsv` | 388 | 384 | none | the three `t_flag_timescale*`, `t_dpi_accessors` |
| native-only | 387 | 384 | none | the three `t_flag_timescale*` |

(the fail->pass are v8-size3's `--timescale` work, which this branch carries.) That run used the binary of commit
`1cbd3d7`; the last commit only moves the OpenTitan flatten gate behind an environment variable and removes a debug
hook, so `t_(dpi|export|vpi)` native-only (129 tests, 52 pass = baseline, no pass->fail) was run on the final binary.
`t_(x_rand_stability|assert_ctl_immediate)` (the tests `vl_order` was derived from, outside the filter), interp and
native: same status as the baselines (`t_assert_ctl_immediate_noinl` is a native fail and an interp unsupported in both).

`cargo test --release` of carc-ir, carc-schedule, carc-interp, carc-codegen-native (40 test binaries): all pass;
new tests `initial_order` (3), `comb_partial_write` (2), `fanout_counts_instantiating_cells_not_instances`,
`ibex_static_start` (needs `OPENTITAN_SRC`; green on the final binary, red on the binary before 1cbd3d7). `cargo clippy` with the brief's exclusions and
`cargo fmt --check`: clean.

Hello gate, native, RTLMeter flags, final binary: **EL2 identical** (0.24 s), **C906 identical** (0.13 s);
**Caliptra** identical except the `BrkPoint` branch (section 2c); **OpenTitan** not demonstrated (1c); C910 not
rebuilt (a 20-30 minute build per attempt and no change to its definitions' timing or flattening).

## 5. Edits outside the owned files

| file | edit | why |
|---|---|---|
| `crates/carc-ir/src/body.rs` | `Body::comb_uncovered_reads`, `const_value` | 1a (always_comb sensitivity) |
| `crates/carc-ir/src/design.rs` | `process_is_timed`, `FnKey`, `vl_initial_slots`, fanout count | 2a, 2b (owned: vl_order) |
| `crates/carc-interp/src/sched.rs` | `spawn`: keep partially written variables in an `always_comb` sensitivity list | 1a |
| `crates/carc-codegen-native/src/hier.rs` | comb sensitivity (1a), `start` runs the static evaluation first (1b), initial order | owned file; behaviour change for every hierarchical-emitter design with a plan |
| `crates/carc-codegen-native/src/design.rs` | comb sensitivity (1a), initial order, `CARCILATOR_FORCE_FLATTEN`, `CARCILATOR_FLATTEN_DROP_EXPORTS` | owned file |

`stat.rs`, `fast.rs`, `kernel.rs` (v8-speed6, v8-4state) are not touched by this lane.

## 6. Not done, and why

* OpenTitan `hello` (1c): the flat model does not reach the first reference line in 75 minutes (stalled at 518 565).
* Per-instance code sharing (3).
* Caliptra BrkPoint branch (2c); `VforceRHS` (c) not implemented, the draw index was not re-traced.
* The three `t_x_rand_stability*` flatten differences (1d) and the `--lib-create` `ContextRef` error under a forced
  flatten are flatten bugs of modes the default never reaches; not fixed.
