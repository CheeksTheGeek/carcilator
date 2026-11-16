# v9-t0e: the time-0 edge of a net that settles to a constant, in the default build

Lane v9-t0e (branch `lane/v9-t0e` = lane/v9-nvp merged with main 493a63b8). CPUs 0-7,16-23, scratch `/mnt/ssd/carc-lanes/v9-t0e`.
Follow-up of `docs/spikes/v9-nvp.md`: NVDLA needed `--x-initial-edge` (a per-design harness switch) because its RAM wrappers tie an
async clear to 0 through gate cells and rely on the z -> 0 time-0 update being a negedge. This lane makes that the default
four-state behaviour, keyed on nets that are *proven* constant, so no per-design tuning is left.

## 1. The rule (LRM 6.6, 4.9.1, 4.7, 9.4.2 Table 9-2)

In the four-state default (not `--two-state`, not `--x-initial 0`, not `--verilator-compat`), every `posedge`/`negedge` term of an
`always @(...)` armed at time 0 that watches a *whole* net which settles to a known constant sees the edge z/x -> constant once:
`negedge` for 0, `posedge` for 1 (Table 9-2: z->0, x->0 negedge; z->1, x->1 posedge; the opposite edge does not fire). Delivered after
the `initial` blocks of time 0 ("armed before the continuous assignment ran"). Nothing else changes: change terms, variables with
initialisers (6.8), non-constant nets, terms through a select, `iff`-guarded terms in the event kernel.
`CARC_NO_T0_CONST_EDGE=1` turns it off (interpreter and generator); the divergence row is in `docs/divergences.md`.

## 2. Implementation

* **Analysis** `crates/carc-interp/src/t0const.rs` (`SettledConst`, shared by the interpreter and the generator): demand driven over
  `carc_analyze`'s global view. A cell is a *settled constant* when it is a four-state net / port / variable without initialiser
  (the cells that start at z or x) whose every driver is a whole-width continuous assignment or port connection that is a
  straight-line body of constants and settled-constant reads, evaluated with `carc_interp::pure::eval_pure_op` (gate primitives and
  gate-cell instances reduce to that after elaboration; all drivers must agree, as `equal_const_nets`). A variable with a
  constant initialiser that nothing writes (`logic zero = 0; wire rst = zero;`) is a constant *source* only (no edge for itself).
  Excluded: aliases (`inout`, `ref`, interfaces), `public`/`proc_tri`, forced storage, partial/NBA drivers, other net kinds.
* **Interpreter** (`sched.rs` `t0_const_edges` / `fire_t0_const_edges`, called from `start` and `run_inner`): after `spawn_all` the
  armed waiters' whole-cell edge terms on settled-constant cells are recorded `(waiter, thread, epoch, term)`; after the first
  settle each one whose epoch did not move (no real change woke it) and whose `iff` holds is woken once, as `fire_initial_edges`
  does for every waiter. No cost when no waiter has such a term (the analysis is built only if an armed edge term on a whole cell
  exists).
* **Native static partition** (`stat.rs` `t0_const_triggers`): a trigger on such a net takes the *opposite known bit* as its
  previous value from before the settle (`s.tp<N> = !K`), exactly the slot a net with several terms already uses; the existing `dfr`
  second evaluation then sees `!K -> K`. Works for the two-plane (`q4_edge`) and the plain samplers (the sparse/evalsplit samplers
  are generated from the same lines). `seqconst` (`carc-opt`) no longer folds a net with a declaration initialiser
  (`wire w = 1'b0;`) that an edge term watches (the F fact "constant from the start" is wrong for a net that starts at z).
* **Native event kernel** (`Kernel::t0_const`, `fire_t0_const_edges`, next to `fire_initial_edges`): the generated start-up code hands
  the kernel `(cell, bit)` of the settled-constant nets an explicit-sensitivity process watches (`Plan::t0_const`, or a fresh
  analysis for an unplanned design; hierarchy cells map through `cellbase`); after the first settle the waiters with a matching
  whole-cell, unguarded edge term are woken, except threads a real change already woke (one trigger, one run).
* **Harness**: the NVDLA `x_initial_edge` default is gone from `tools/bench/rtlmeter_carc.py` (`X_INITIAL_EDGE=all` stays as a manual
  override, default none for every design); the `axi_memory.v` testbench copy stays.

## 3. Tests (`crates/carc-codegen-native/tests/xspec.rs`, red first)

Each runs the interpreter, the static native partition and the event-kernel hierarchy emitter with `CARC_XB_CHECK=1` and requires
native == interpreter == the LRM value written in the test.

| test | shape | expected |
|---|---|---|
| `time0_edge_of_constant_nets` (`t0e_const_net.sv`) | `assign r = 1'b0`, `wire r = 1'b0`, gate primitive `and g(o,1'b0,1'b1)`, constant through a port + gate cell, const-1 `posedge` (assign and `or` primitive); `posedge` of a net that settles to 0 and `negedge` of one that settles to 1 | reset value 1 reached (edge) for the first six, `x` for the two non-edges |
| `time0_edge_of_the_nvdla_tie_off_shape` (`tied_async_reset_time0_edge.sv`, the v9-nvp reducer) | `NV_BLKBOX_SRC0_X` + `AN2D4PO4` | `q=0 q2=0` |
| `no_time0_edge_without_a_constant_net` (`t0e_no_edge.sv`) | net following an unwritten variable, variable with initialiser, `posedge` of a `1`-initialised variable | `x` (no edge) |
| `no_time0_edge_in_two_state` | the const-net file under `--two-state` | all `0`, no edge |
| `time0_edge_of_constant_nets_for_event_kernel_threads` (`t0e_kernel.sv`) | two-wait bodies (kernel threads) through a port/gate cell | each ran once |
| `asynchronous_reset_from_x_at_time_zero` | existing: case (a) `wire rst_a = zero_v` now resets at time 0 (`t=1 a=0111`) | |

Red before the change (interpreter `x`), green after in all three engines; each goes red again with `CARC_NO_T0_CONST_EDGE=1`.
The first version of the analysis lacked the "never-written variable with a constant initialiser" source and made the interpreter
and native disagree on case (a) of `xspec_async_reset_t0` (native's `seqconst` had folded `zero_v` into the net): found by the full
xspec run, fixed in `t0const.rs`.

## 4. Where the rule fires (generation only, `CARC_NATIVE_LOG`)

| design | controls that fire | nets | edge terms on settled-constant nets |
|---|---|---|---|
| VeeR-EL2 default | 2 | 1 (`tb_top.jtag_tck` = 0, negedge) | 6 |
| OpenTitan default | 0 | 0 | 2 |
| BlackParrot 1x1 | 0 | 0 | 0 |
| OpenPiton 1x1 | 10 | 2 (`i_dmi_jtag_tap.tck_n` = 1 posedge, `i_riscv_peripherals.trst_n` = 0) | 18 |
| Caliptra default | 7 | 2 (`jtag_tck` = 0, `jtag_trst_n` = 0) | 11 |
| XuanTie-C906 default | 0 | 0 | 0 |

Every hit is a JTAG tie-off in the testbench or the debug module (`tck`/`trst_n` tied), the expected benign shape (the TAP flops
get their async reset at time 0, as under iverilog/VCS).

NVDLA default (the confirming build): the rule fires on 969 edge controls of 168 distinct nets, every one a `mbist_ramaccess_rst_` = 0
(`nv_ram_*` DFT tie-off, `NV_BLKBOX_SRC0_X` + `AN2D4PO4`), 168 of 24268 static triggers plus the kernel threads.

## 5. Harness runs at the default (no per-design switch)

Builds used: NVDLA 1 (confirming, 8648 s, 18.5 GB peak, `RTLMETER_COMPAT=0`, `axi_memory.v` testbench copy only) + 3 other
(VeeR-EL2, OpenPiton 1x1, Caliptra, the three designs where gen-only shows the rule fires). No build with the switch, none per design.

| design / test | result | ours (wall) | Verilator (wall) | cycles ours / Verilator |
|---|---|---|---|---|
| NVDLA hello | pass, stdout identical | 3.7 s | 3.1 s | 2400 / 2400 |
| NVDLA gnet | pass, stdout identical | 336.9 s | 64.6 s | 48409 / 48409 |
| NVDLA conv | pass, post-hook ok; stdout differs only by the `$readmem ... more data than the specified range` warnings (as in v9-nvp) | 43.0 s | 73.3 s | 68672 / 68672 |
| NVDLA relu | pass, stdout identical | 48.7 s | 81.8 s | 80940 / 80940 |
| NVDLA pool | pass, stdout identical | 54.4 s | 82.0 s | 81724 / 81724 |
| VeeR-EL2 default hello | pass, stdout identical | 0.03 s | 0.02 s | 2229 / 2229 |
| OpenPiton 1x1 hello | pass, stdout identical | 0.08 s | 0.11 s | 4753 / 4753 |
| Caliptra default hello | pass, post-hook ok; stdout differs in the documented `$urandom` draw count only (`SoC: Polling Flow Status...` instead of `Breakpoint not set; skipping BOOTFSM_GO step`, `docs/divergences.md` Caliptra row), not caused by this rule | 4.6 s | 3.4 s | 4870 / 4870 |

The three `MSEQ: ERROR: Unsupported command in master sequencer.` lines that `--x-initial-edge` printed in v9-nvp are gone (the
narrow rule does not run every always block at time 0). gnet is still 5x slower per cycle than the other NVDLA tests (not investigated).
Caliptra's output difference was not re-built with the rule off (the build budget of 4 other builds was kept for the three fire
cases); it is the known `$urandom` stream divergence and the cycle count equals Verilator's.

## 6. Checks

* `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 232 passed, 0 failed, 2 ignored (2183 s on 8 CPUs).
  The first full run (before the "never-written variable" source) had one failure,
  `asynchronous_reset_from_x_at_time_zero` (interpreter vs native disagreement described in section 3); fixed, full run repeated.
* `cargo test --release -p carc-interp` (goldens, regions, ...), `-p carc-opt`, `-p carcilator --test v8_4state` (`--x-initial-edge`,
  change-event time 0): all pass. `cargo fmt --all --check` clean; `cargo clippy --workspace --exclude carc-passes --exclude carc-ast
  --exclude carc-emit --exclude carc-sched --all-targets --release -- -D warnings` clean. No regress runs (lane rule).

## 7. Not done / limits

* The kernel path skips `iff`-guarded terms and terms through a select; `inout`/`ref`/interface aliases are never classed constant.
* Sequential constants (a flop that never leaves its initial value, folded by `seqconst`) are not constants for the interpreter's
  analysis but can be for native after `seqconst`: a net driven from such a flop could see the edge only in native. The analysis
  classes only combinational constants plus never-written initialised variables; no design of the sweep hits the difference.
* `--x-initial-edge` is unchanged (still fires every sensitivity once); `X_INITIAL_EDGE=all` remains a harness override.
