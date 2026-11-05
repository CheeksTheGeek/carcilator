# v8-cal3: NVDLA's per-bit RAM conflict, Caliptra's forced aggregates

Base integ/v33. CPUs 28-31, regress `-j 2`. Builds and runs under `/mnt/ssd/carc-lanes/v8-cal3`.

## 1. NVDLA: 5 636 RAM-model Conflict units

### Cause
`vram_RAMDP_*` (`designs/NVDLA/src/RAMDP_*.v`) writes its array one bit per process:

```
genvar idx; for (idx = 0; idx < bits; idx++) begin : write
  always @(bitclk[idx] or w0_clk or w0_addr or w0_din[idx])
    if (bitclk[idx] && w0_clk) array[w0_addr][idx] <= w0_din[idx];
```

So the units per RAM are the data width by design (nothing splits a write: it is `bits` processes). The
run-time `w0_addr` made `carc-analyze` record each store as the longest static prefix, the whole array
(`footprint.rs`, `index()` of a run-time index returned `hull`), so the W writers of a RAM overlapped
bit for bit and `ProceduralShared` made every one of them dynamic.

### Change (`carc-analyze/src/footprint.rs`)
A constant select behind a run-time index of an unpacked array (`array[addr][idx]`, `array[addr][8*i +: 8]`,
`array[addr].field`) is now recorded for **writes** as one interval per element (`Loc { stride, count }`,
at most 4096 elements; a whole-element store still coalesces to the hull). Two writers of different lanes
no longer overlap; two writers of one lane still do. Reads keep the hull (narrower reads reordered the comb
schedule before, `CARC_NARROW_READS`). `CARC_NO_ARR_LANES=1` restores the hull (A/B).

Test (`carc-codegen-native/tests/arrlane.rs`, red first: `per_bit_writers_of_a_ram_stay_static` had 10
dynamic units, 8 of them the lane writers): the RAM above, lane writers in one module, same-lane writers keep
their order.

### Measured (NVDLA hello, RTLMeter list, flattened design)
| | cal2 (v33) | now |
|---|---|---|
| schedule dynamic units | 5 669 (20 forced) | **33 (13 schedule + 20 forced)** of 705 621 |
| dynamic Conflict | 5 639 | 3 |
| generation (gen only) | 427 s | 600 s (contended host) |

**Full NVDLA build/run: not measured.** Three full builds (30 min to 2 h each) were killed by the shared
memory slice (`n_c60`, 15-18 GB) or, in the first, by a rustc that did not finish: with the RAM units
static the trigger list grew by one entry per RAM bit and `static_eval` got `moved = a || b || ...` as ONE
1.4 MB expression (and `if !(g0 | g1 | ...)` of 122 KB); rustc spent over two hours on it. Fixed in
`stat.rs`: both chains are chunked into functions beyond 96 terms (`round_moved`, `a |= ..` blocks; test
`many_derived_clocks_are_chunked`). The last build (b4, with the fix) reached `n_c60` and was OOM-killed at
11 GB after 20 min. Reference Verilator hello: 3.28 s task-clock, 12.1 G instructions (cal2: 2.7 s).
cal2's 32.5 s with 5 636 dynamic units is therefore not re-measured; the cut-down reproducer
(`arrlane.rs`) runs with 0 lane-writer units dynamic and equals the interpreter.

## 2. Caliptra: forced aggregates

### Finding
`kv_reg_hwif_in`, `pv_reg_hwif_in`, `soc_ifc_reg_hwif_in` are **packed** structs (`pv_reg_pkg.sv`), i.e.
wide bit vectors (13k-19k bits), not unpacked struct aggregates. Their only obstacle to being native fields
was the testbench `force` of parts of them: `design.rs` put every forced variable into the kernel cells
("opaque"), and the closure rules (`ReadsDynamic`/`FeedsDynamic`) dragged everything that touches an
opaque cell onto the event kernel (2 627 + 232 units).

### Change: a force mask on a native field
A forced two-state bit-vector variable with no initialiser and no continuous driver
(`fast::force_native_candidate`) stays a native field and gets three more fields in the static state:
`fa<v>` (any bit forced), `fe<v>` (the forced bits), `fv<v>` (their values). Semantics are
`carc-interp` `store_cell` / `force_loc` / `release_loc`:

* `force v[a +: w] = x` (dynamic code, `body.rs emit_force`): stores the bits, `fe |= mask`, `fv` takes
  them, `fa = true`, then the usual native notification (dirty list, `np` sync).
* `release`: `fe &= !mask`, `fa = fe != 0`; the value stays (LRM 10.6.2: a variable keeps the forced value
  until the next write).
* every blocking store of static code to the variable (`fast.rs store`, `fast/wide.rs store_w`) is followed
  by `if s.fa<v> { s.v<v> = (s.v<v> & !s.fe<v>) | (s.fv<v> & s.fe<v>); }`: one flag test when nothing is
  forced. Dynamic stores take the generic `store_core_in` (which merges the forced bits back); the typed
  shortcut `emit_store_typed` is skipped for these variables.
* a non-blocking store to such a variable is not emitted statically (the unit runs on the event kernel,
  whose generic NBA closure merges the mask): 358 hmac/doe `field_storage` units in Caliptra.
* `force`/`release` writers are not counted as a second writer of the variable
  (`stat.rs forced_only_cells`), so the static comb drivers stay static.
* not taken (kernel cell as before): resolved nets, variables with a declaration initialiser, variables
  an `assign`/port connection drives (a release must return to the driver's value: `t_force_port_inline`),
  four-state variables, `forceable` (VPI). `CARC_NO_FORCE_NATIVE=1` keeps every forced variable in a cell.

Tests (`tests/forcenat.rs`, 8; red first: "nothing static"): partly forced comb-driven 40-bit and 200-bit
vectors, whole force + release keeps the value, hierarchical force of a child variable, forced register with
a non-blocking driver (found the typed-store bypass), dynamic waiter, wide register with blocking dynamic
writes while forced, continuously driven variable reverts on release. All equal `carc-interp`.

### Caliptra census (CARC_GEN_ONLY, schedule rounds)
| | v33 | + force mask |
|---|---|---|
| schedule dynamic | 3 544 | **688** |
| by first reason | Forces 660, ReadsDynamic 2 627, FeedsDynamic 232, Suspends 13, Conflict 11, Timed 1 | Forces 660, Suspends 13, Conflict 11, FeedsDynamic 3, Timed 1 |
| final round (after the emitter's refusals) | 4 112 | 1 044 (351 forced) |

Remaining causes (final round, `forced dynamic` + `cannot be emitted`): non-blocking write of a forced
variable 358 (hmac/doe `field_storage`: force of `...DOE_CTRL.CMD.value`), `$strobe/$monitor` 38, a value
of 19 320 bits (> MAX_WIDE 16 384) 8, `rvtop.dma_h*` / `responder_inst[n].hreadyout` nets forced by the BFM
(static `assign` writers, 2 units each), 4 parameters/nets "not a native field", and the 660 `Forces`
processes themselves (they contain the force statements: inherent).

### Hello (one CPU, `+verilator+quiet`, stdout equal to v33's, known BrkPoint lines only)
| | v33 | force mask |
|---|---|---|
| task-clock | 64.6 s | **35.0 s** (final binary; 40.8 s on the first force-mask binary) |
| instructions | 415.7 G | 237.2 G |
| threads / activations / waiters on notified | 3 875 / 13.4 M / 166 M | 1 412 / 8.1 M / 10.2 M |
| schedule dynamic (final binary) | 3 544 | 895 (continuously driven forced variables stay cells) |
| Verilator | 4.3 s | |

## 3. Counted-loop stores (opt-in, `CARC_LOOP_WRITES=1`)

`kv.sv keyvault_ctrl` writes `kv_reg_hwif_in.KEY_CTRL[entry]...` in `for (int entry..)`: the run-time loop
counter makes each store the hull of the whole struct, so it conflicts with the three other
`always_comb kv_reg_hwif_in.x = ..` blocks (`SingleWriterViolation`) and is dynamic. `footprint/must.rs
loop_may_writes` enumerates the counted loops the must-write analysis already detects and records the
stores per value of the counter (nested loops too, budget-bound). It removes the kv/pv/soc_ifc Conflict
units, which is 11 units (Caliptra schedule dynamic 688 -> 677 on top of the force mask, `Conflict` 11 -> 2),
so the lane gives up very little by leaving it off.

**It is off by default**: with it Caliptra hello does not finish (past time 780 k; v33 ends at 456 k). Bisect
(Caliptra builds, one per cell; loops on only for ...):

| builds | result |
|---|---|
| nothing / force mask only / lanes only | finishes, stdout equal |
| loops only | hangs |
| loops, bodies of 192/111/210/154 values; 255/124 values (kv/pv) | finishes, schedule unchanged |
| loops, stores to `soc_ifc_reg_hwif_in`, `generic_input_toggle`, `ready_for_mb_processing`, `cptra_obf_key_reg`, `obf_uds_seed` | hangs, same 8 units static as "loops only" |
| loops, stores to the kv/pv variables | finishes, schedule unchanged |

So the trigger is `soc_ifc_top`: eight units (`soc_ifc_reg_hwif_in` writers, the `ContAssign` copies of
`hwif_in`/`hwif_out`, `i_soc_ifc_reg.field_combo`, `ready_for_mb_processing`) leave the event kernel. The
per-store dependencies (`write_deps`) of a body with loops are `None` (body-local counter), the `SCHED-SETTLED`
log shows latch-with-hazard units of `soc_ifc_reg_hwif_in` among them; I did not find which of them the
static schedule orders differently (the hello depends on the BrkPoint handshake already). Not on by default
until that is understood. EL2 dhry is 4.524 G instructions with or without it, so nothing is lost.
The analysis unit tests (`analyses.rs`) and the codegen test `counted_loops_write_their_own_fields_of_a_struct`
cover the enumeration; `CARC_LOOP_WRITES_LOG/ONLY/VAR` are the bisect knobs.

## 4. Regress and crate tests
Filter: scheduling filter plus `t_(timescale|timeformat|time_|inst|hier|urandom|rand|isunk|sys_|func|force|
release|deposit|array|arr_|mem|unpack|wide|var_|struct|dyn)` (1 215 tests with a baseline, `-j 2`, CPUs
28-31), `t_fork_finish` excluded.

| mode | baseline | pass (base -> now) | pass -> fail |
|---|---|---|---|
| native-only (docs/regress-status-native.tsv) | 678 | 681 | 0 |
| hybrid (hierstat s-hybrid, 508 common) | 136 | 136 | 0 |
| interp (docs/regress-status-v2.tsv) | 640 | 640 | 0 |
Against cal2's r1 files (868 common): native 488/488, hybrid 174/174, interp 458/458, no change. The first
native run had one pass->fail, `t_force_port_inline` (an inlined port variable forced whole then released
returned to the stale forced value): fixed by not taking continuously driven variables, test added.

Crate tests (`cargo test --release -p carc-codegen-native -p carc-schedule -p carc-analyze -p carc-ir --
--test-threads 1`): 62 test binaries, 476 passed, 0 failed. New: `arrlane.rs` (5), `forcenat.rs` (8);
`analyses.rs` expectations of two hazard tests follow `CARC_LOOP_WRITES`.

## 5. OpenTitan hello and the four A/B designs
Gen+build 496 s, 7.6 GB. Schedule `6 472 of 228 274 dynamic, 94 forced` (identical with this lane's switches
off: OpenTitan has no `force` and no run-time-indexed lane writers, so nothing changes). Hello: 18.5 s
task-clock, 145.6 G instructions, `threads=6521 activations=30 389 431 static_evals=311 250`, stdout equal to
`vl.out` (ignoring `- ` lines).

A/B (`ab.sh`, one run each, stdout md5 equal to the v28 builds and to Verilator's where the earlier lanes
compared): instructions in G (Verilator / v28 / now): C906 memcpy 14.33 / 11.21 / 11.29, E902 cmark 16.27 /
13.20 / 13.12, EL2 dhry 4.31 / 4.53 / 4.52, E906 cmark 42.46 / 37.72 / 37.79. (cal2 measured EL2 5.40 and
E902 13.60 on its binary; that difference is not from this lane: EL2 is 4.524 G with the loop expansion off
and the force mask is not reached by these designs.)

## 6. Not done
* Counted-loop stores on by default (section 3): the Caliptra hello hang is not explained.
* Non-blocking stores to forced native variables (358 hmac/doe `field_storage` units): the commit pass of the
  static clocked groups would need the mask.
* `rvtop.dma_h*` / `hreadyout`: forced **nets** (the release re-resolves the drivers).
* Caliptra `keyvault_ctrl` is `LatchGlitch` (reads its own `key_entry_we` through a flattened hierarchy; it is
  static as a standalone `kv`).
* 19 320-bit values (> MAX_WIDE) and `$strobe/$monitor` in static code.
* The `Forces` processes (660) stay dynamic by design.
