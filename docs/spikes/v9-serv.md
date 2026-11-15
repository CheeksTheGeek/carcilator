# v9-serv: Servant (bit-serial SERV core) against Verilator, per-cycle census and the clock-generator toggle

Base 064ad1d7. CPU 13 for every cycle figure (min / median of 11 interleaved runs with Verilator 5.053 two-state in the same set; the other lanes of the box
run on other CPUs), `instructions:u` exact. Servant `serv` and `qerv` (4-bit datapath), LRM default (four-state, `x_initial` X), stock RTLMeter
sources; the testbench is `servant_tb.v` (`always #31 wb_clk <= !wb_clk;`, UART decoder). A "cycle" below is one `wb_clk` posedge (the
`_rtlmeter_cycles.txt` count: 8 867 080 for `dhry +iterations=20`). Models: harness builds (`tools/bench/rtlmeter_carc.py`, one per config; scratch in
`/mnt/ssd/carc-lanes/v9-serv`), generated-crate rebuilds with line tables (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`) for the sampled profiles.

## 1. Census of the base (serv)

Schedule: 250 static units (223 comb in 18 clusters, 27 clocked in 16 dispatch bits, 24 of them skippable), 3 dynamic (the clock generator `tk0` as a kernel
`Tick`, two `initial` blocks), 0 forced dynamic. One clock, 2 triggers (posedge: mask of 15 units, negedge: `u264`, the UART decoder's sampler).
Run-time counters over 300 000 cycles (`CARC_XCL_STATS=1 CARC_RT_STATS=1`, a census build; counts do not depend on the instrumentation):

| per cycle | count |
|---|---:|
| kernel activations (the two `Tick` toggles) / `static_eval` calls / notifications | 2.0 / 2.0 / 0 |
| clocked unit runs (all fast bodies; no unit ever ran its four-state body) | 14.8 |
| comb cluster evaluations, fast branch / X branch (`dc<N>_x`) / total | 4.7 / 5.9 / 10.6 (of 18 clusters) |
| cluster bails (a unit leaving its fast body) | 0.22 |
| clusters on the X branch in 100 % of their evaluations | 4 of 18 (16, 9, 0, 10) |

The persistent X is real RTL state: `wb_gpio_rdt` (the GPIO `q` the program never reads back; X for 300 000 of 300 000 evaluations),
`csr.mstatus_mie`, `csr.mcause31/mcause3_0` (no reset, never written before a trap), `rf_ram.rdata` and `rf_ram.regzero` (the register file RAM is
uninitialised; X in 1.14 M of 3.6 M samples, toggling between X and known 453 k times). No rule can remove it (LRM 6.8); the X branch of the clusters
that read it is the price of four-state semantics, 16 % of the instructions (`dcN_x` 10.4 % + `_s` 5.9 %).

## 2. Instructions per simulated cycle, by class (serv dhry, `+max_cycles` 100 k and 1.1 M, difference)

| | per cycle | share |
|---|---:|---:|
| Verilator | 4 812 instr, 1 386 cycles | |
|   `_nba_sequent` (clocked logic) | | 25.6 % |
|   `_nba_comb` + RAM `_act_comb` (all comb logic) | | 12.6 % |
|   eval loop, delay scheduler, coroutines, `shared_ptr` of `VlProcess`, `cfree` | | ~55 % |
| Carcilator (base) | 7 256 instr, 2 205 cycles | |
|   `dw0` (the dirty-word walk: the 18 clusters' fast bodies inlined) | | 34.1 % |
|   kernel (`settle` 10.8, `exec_item` 2.7, `run_inner` 2.6) | | 16.1 % |
|   `crun0` (clocked dispatch) + `cra*` (arms) + `ccm0` (NBA commit) | | 11.8 + 6.5 + 3.5 % |
|   `dcN_x` + `uN_s` (four-state branch of the clusters and units) | | 10.4 + 5.9 % |
|   `static_eval` 3.6 %, `dirty_scan` 3.5 %, rest | | |

Logic against Verilator: Verilator's clocked + comb logic is 1 838 instructions per cycle; ours (everything except the kernel and `static_eval`) is
about 5 440, 3.0x. The event machinery goes the other way: Verilator spends ~2 970 instructions per cycle on timing (`VlDelayScheduler`,
coroutine handles, `shared_ptr<VlProcess>` copies, `evalImpl`), ours 1 430 (kernel + `static_eval`). The total 1.51x in instructions (1.56x in cycles)
is a 3x gap in the logic partly paid back by the cheaper kernel.

What Verilator "skips" that we execute: nothing it skips, it **inlines**. Its comb logic is one function of about 180 instructions per posedge
(`_nba_comb` 365 per cycle); the 223 comb units of the hierarchy (port connections, bit selects `b = a[k]`, one-bit decode wires) are folded into the
reader expressions (V3Inline/V3Gate/V3Const). We keep 164 straight-line unit bodies in 18 clusters (65 of them 1-4 operations: a select or a copy), each
output a stored variable with change detection. Copy forwarding (`carc-schedule/src/fwd.rs`) removes whole-variable copies of equal type (37
variables here) but a width-changing copy (`b = a[hi:lo]`, `b = a[k]`, zero-extension: 57 rejected copies in `CARC_FWD_LOG=1`, e.g.
`decode.co_alu_rd_sel <- funct3` kept as `bits 3 3` unequal types) is not forwarded; v8-cone measured that merging clusters into one function
loses on designs where the busy clusters feed cold ones, and Servant's clusters run 10.6 times per cycle in several rounds.

Sampled instruction lines (generated `main.rs`, `perf record -e instructions:u -c 200003`, the epilogue of each `dc<N>`: X-clear chain over the outputs
that were X, block diff `rmN`, per-group flags, `dm`/`cm` marks, all on one generated line): the 13 hottest cluster epilogues are 10.5 % of the
instructions; the snapshot copy at the cluster entry (`track::snap`, `ptr::read`) 14 %. The skid of a non-precise event concentrates samples on
the loads after a store-forwarding stall (a 16-byte `movdqu` of the block after narrow field stores, and the 48-byte `Item` moved out of the
queue: `kernel.rs:620` 5.8 %), so these shares are an upper bound on instructions and a fair guide to cycles.

Branches: Verilator 2.2 M mispredicts per `dhry +iterations=20` run against 22 M for ours (`dw` walk and `crun` dispatch: data-dependent which cluster of
a dirty word runs; the do-not-repeat remedies of v9-trig apply).

## 3. Changes and experiments

| # | change | serv dhry instr | verdict |
|---|---|---:|---|
| 0 | base | 63.503 G | |
| 1 | per-group flags `f |= (rm & mask) != 0` moved inside the `any_skip` guard (nothing changed -> no flag arithmetic) | 63.481 G (-0.03 %) | **negative, reverted**: a cluster runs because an output changed; the guard almost never skips |
| 2 | typed queue entry for the clock generator's `c <= !c` (`nba_t`, planes packed in a `u128`) instead of a `Box` closure per toggle | 60.917 G (-4.1 %) | **landed**, `CARC_NO_NBAQ_T=1` |
| 2b | the same for every whole-variable queued store of a process (EL2: 7 sites) | EL2 8.984 -> 8.994 G (+0.12 %) | rule narrowed to the clock generator: EL2's generated source is byte-identical to the base |
| 3 | `Item::WriteT` holds two `u64` instead of a `u128` (48 -> 40 bytes, 8-byte alignment) against the store-forwarding stalls | 60.846 G (-0.1 %), cycles +0.7 % | **negative, reverted** |

### The rule (change 2)

`always #d c <= !c;` (the NBA form of a clock generator; Servant's testbench) is a kernel `Tick` whose toggle queued `k.nba(Box::new(move |w, k| ..))`:
one allocation and one free per edge (`malloc`/`cfree` 2.4 % of the cycles), a 16-byte fat pointer in the queue. A whole-variable store of at most 64
bits by the generated tick function is now `k.nba_t(|w, k, nvq, _lb| { let qq = Qn::<T, W>::from_packed(nvq); .. }, (qq.v as u128) | ((qq.u as u128) << W), 0)`:
a capture-free function, the value planes in the entry, no allocation. The queue is the same FIFO (typed and boxed entries are applied in issue order),
the stored planes, the waiter notification, the dirty mark and the guards are the boxed closure's text. Exactness: no semantic change at all (the same
store in the same NBA region), only the representation of the queue entry.

Reducer: `crates/carc-codegen-native/tests/sv/xnbatick.sv` (a known clock, a 3-bit generator that starts X and stays X, a slower one-bit generator;
static units on both edges and in comb logic), test `a_nonblocking_clock_generator_queues_a_typed_entry` in `tests/xspec.rs`: native == interpreter with
`CARC_XB_CHECK=1`; the source has typed entries; with `CARC_NO_NBAQ_T=1` none and the boxed form is back (the structural assertion is red with the off switch).
No unsafe variant: the rule skips no check.

## 4. Per-change table against Verilator (cycles min / median of 11, CPU 13; instructions exact; stdout identical in every row)

| design / test | Verilator instr / cycles min (med) | base instr | new instr | change | base cycles min (med) | new cycles min (med) | cycles change | base / Ver (instr, cycles min) | new / Ver (instr, cycles min) |
|---|---|---:|---:|---:|---|---|---:|---|---|
| serv hello | 0.262 G / 0.0769 G (0.0785) | 0.3962 G | 0.3807 G | -3.9 % | 0.1221 (0.1224) | 0.1175 (0.1179) | -3.8 % | 1.51, 1.59 | 1.45, 1.53 |
| serv dhry +iterations=20 | 42.721 G / 12.383 G (12.563) | 63.503 G | 60.939 G | -4.0 % | 19.351 (19.411) | 18.617 (18.732) | -3.8 % | 1.49, 1.56 | 1.43, 1.50 |
| serv cmark +iterations=1 +max_cycles=12M | 57.616 G / 16.693 G (16.823) | 80.531 G | 77.051 G | -4.3 % | 24.360 (24.555) | 23.336 (23.463) | -4.2 % | 1.40, 1.46 | 1.34, 1.40 |
| qerv hello | 0.0825 G / 0.0257 G (0.0263) | 0.1445 G | 0.1397 G | -3.3 % | 0.0471 (0.0474) | 0.0454 (0.0457) | -3.6 % | 1.75, 1.83 | 1.69, 1.77 |
| qerv dhry +iterations=20 | 13.140 G / 3.933 G (3.966) | 23.363 G | 22.577 G | -3.4 % | 7.458 (7.507) | 7.235 (7.264) | -3.0 % | 1.78, 1.90 | 1.72, 1.84 |
| qerv cmark +iterations=1 +max_cycles=12M | 57.722 G / 17.035 G (17.265) | 100.244 G | 96.764 G | -3.5 % | 31.834 (32.118) | 30.769 (31.024) | -3.3 % | 1.74, 1.87 | 1.68, 1.81 |
| EL2 dhry +iterations=300 (`EL2_tb_top.sv`) | 9.928 G / 3.653 G (3.683) | 8.984 G | 8.984 G (source byte-identical) | 0 | 3.492 (3.507) | same program | 0 | 0.905, 0.956 | 0.905, 0.956 |

stdout md5 equal between base and new in every row (serv dhry `88e63e64` and qerv dhry `aeaf9006` also equal Verilator's; the `max_cycles`-truncated cmark prints the two
start-up lines of the two `initial` blocks in the other order than Verilator in both builds, which is the base's behaviour, not this change's). The EL2 measurement of
the narrower rule is the same program as the base: its generated `main.rs` has the same md5 (`00dbeab2...`); the first (broader) version of the rule measured EL2 at
8.994 G (+0.12 %) with cycles min +0.25 %, which is why it was narrowed. The hello rows are 33-100 M cycles (noisy for Verilator: spread 71 %).
The `max_cycles`-truncated cmark runs (12 M of 104 M cycles) stand in for the 20 s full run; the full run is the same loop. EL2 dhry 300 was not re-run
with the final binary: nothing in its generated code changed.

## 5. Not done

* **Wire inlining of width-changing copies and selects** (the 3x logic gap): forwarding a read of `b = a[hi:lo]` as a part select of `a` in the readers
  (`fwd.rs` handles equal-type whole copies only). It is the one change that attacks what Verilator does (about 65 of the 164 comb bodies are such
  wires, plus their change detection and dirty marks), but it needs the part-select composition in the fast emitter's `resolve` and a proof that the
  select is not the target of a second writer; not started (this lane stopped after three negative or marginal experiments).
* **Kernel per half-cycle**: 16 % of the instructions for two toggles and two `static_eval` calls per cycle: `settle` (pop chain over `comb`,
  `comb_late`, `active`, `inactive`, static, `nba`), `postponed`, `end_step`, `peek_time`, `run_preponed`, the timed-queue move. A Tick whose
  NBA target and the one static group it triggers are the only events of that step could run straight from `static_eval`; the proof that no other
  process is runnable in that step is the hard part.
* The persistent-X clusters (4 of 18 never leave the X branch) are the four-state price of uninitialised RTL registers; nothing in the LRM lets us drop
  them.
