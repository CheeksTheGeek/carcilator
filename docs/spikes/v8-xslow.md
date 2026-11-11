# v8-xslow: genuine X must be cheap (EL2 slow bodies), and a red xspec test

Base: lane/v8-xgap 074f63a0 (integ/v69 668b605f + loop-counter ranges + `Qn::rep` doubling). All numbers are EL2 `dhry +iterations=100`
unless stated, `instructions:u` (perf stat, deterministic), cycles are the minimum of 6 interleaved runs on CPU 25 (the host is shared; the
Verilator reference moved between 1.56 and 1.81 G across sessions, so a ratio is only comparable inside one table).

## 0. `unique_report_flushed_by_the_fast_body` (commit 714b8795)

`add_flush` (v8-calx e520032a) puts `flush_warn(id)` at the start of `{name}_f` and `{name}_s` of a dual unit. A guarded cluster does not
call `{name}_f`: its fast branch inlines the unit's fast body, and that copy (`DualRec::fbody`, built from `ftext` in `stat.rs` before
`add_flush` runs) had no flush, so a `unique` report queued by an earlier four-state run of the same process survived the re-run that LRM
12.5.3.1 says discards it. Fixed where the copy is made (`insert_flush` on the inlined body). `tests/xspec.rs`
`unique_report_flushed_by_the_fast_body` and `unique_report_of_a_persistent_x_selector` are green; the generated text of the reducer shows the
flush in all three bodies (`_s`, `_f`, the inlined copy).

## 1. Slow bodies without whole-value copies

What the four-state body did with a wide (> 64-bit) variable, per statement: `qpack::<2K>(&qv, &qx)` (a copy of both planes), a select or
`qput` on the packed copy, `qunpack` (two more copies) and `plane_nz` (a scan). For variables wider than the typed limit (1024 bits: the I-cache
tag/data arrays are 1632 and 5632 bits) the select went through a heap `BitVec` (`qsel_wide`), and a part store through `bvq_wide` +
`set_slice` + `stq_wide` of the whole variable. The first EL2 profile after only the 284-bit fix moved nothing (9.110 G vs 9.088 G): the cost was
in the > 1024-bit variables (554 whole-variable `set_slice` stores and 631 `qpack`s in the slow-body crates of the default build).

* `carcilator-rt` (`qp.rs`, `quad.rs`): `qsel_pl` / `qput_pl` (select and store on the two planes of a split variable, in place, only the limbs
  the select covers; `qput_pl` reports whether the stored bits have an unknown bit so the X-present bit is set without a scan, `xb_after_put`
  scans only when the bit was set and the new bits are known), `qsel2_pl` (a select of a select as one select when both lie inside, the two in
  turn otherwise: a bit outside reads X at either level), `Qn::from_planes` / `to_planes`, and the `BitVec` forms for > 1024 bits
  (`qsel_wide_pl`, `qput_wide_pl`, `stq_wide_pl`).
* emitter (`fast/qfield.rs`, `fast/quad.rs`, `fast.rs::plan_qsel`): a read of a wide split variable is `qsel_pl` / `from_planes`; a store is
  `qput_pl` / `to_planes`; a read of a whole variable that only selects of its block use, with no store between, is never made (`qsel`, `qsel_mid`:
  the select reads the planes, a select of that select is one `qsel2_pl`); a select of a > 1024-bit read goes straight to a `Qn`, no `BitVec`.
  `CARC_NO_QPLANES=1`, `CARC_NO_QSEL=1` (generation time) restore the old text.
* `L::from_limbs` is a loop (`core::array::from_fn` stayed an out-of-line `try_from_fn` call for the larger arrays: 2 % of the instructions).
* `{n{b}}` of one bit is two masks (a 71-bit replication was 7 doublings); `qsel_pl`/`qput_pl` check the plane length once and index unchecked.

EL2 default, gen-only census of the slow-body crates: `qpack` 631 -> 0, `stq_wide`/`bvq_wide` 554 -> 0, `qsel_wide` 77 -> 0.

Reducers (`tests/sv/xslow_planes.sv`, test `wide_variables_are_read_and_written_on_their_planes`, native equals the interpreter with
`CARC_XB_CHECK=1`, plus self-checks in the SV that print `FAIL` and are asserted absent): 200-bit and 1200-bit variables with X and Z in the data;
constant stores at and across limb boundaries; overlapping part-selects at a run-time index; indexed part-selects with an X index (LRM 11.5.1: a
read gives X, a write has no effect) and partly outside the vector (bits outside read X, the write drops them); a part of an element of a packed
array (a select of a select); a loop whose stores start at 0/60/120/180. `qp_diff.rs::plane_selects_and_stores_equal_the_bitvec_ones` compares
`qsel_pl`, `qsel2_pl` and `qput_pl` (value and the unknown flag) with `BitVec::sel` / `set_slice` from before the variable to past its end.
Each rule fails its reducer when broken (checked by mutating the source, one run each): `qsel_pl`'s outside-reads-X path returns 0;
`qput_pl`'s partial-store path drops the in-range bits; `qsel2_pl` tests the outer select against the variable instead of the inner value;
`xb_after_put` never sets the bit (the `CARC_XB_CHECK` invariant fires: the first version of `qput_pl` returned "no unknown bit" on a partly-outside
store that had stored one, found this way). Not provable by a reducer: the "no store between the read and the select" test of `plan_qsel`: a unit
that reads and writes the same wide variable is "unsupported: four-state value in the static path" and never reaches this emitter; the test is
defensive.

## 2. X arithmetic

`Qn` already is straight plane arithmetic (and/or/xor/not/mux/concat are a few ops per limb, no per-bit loops, values up to 128 bits live in
registers): nothing to change there. What cost instructions was around the operators (the by-value copies, item 1) and `rep`. On the
200 000-cycle `xgap_icloop` shape (unit `u0_1_s`): 1.851 G -> 1.521 G instructions (the unit alone 0.73 G -> 0.34 G) from item 1; the op-class
microbench (`and/or/xor/mux/rep/ECC reductions`) is dominated by the dynamic clocked process (`BitVec::from_planes`), not by the slow bodies, so it
cannot rank operators; the ranking comes from the EL2 profile: the slow bodies are flat (375 units, the two I-cache assembly loops are 39 % of
them, no hot instruction inside them).

## 3. Start-up

There is no start-up-specific cost. The profile of the first iteration (`+iterations=1`, 100 003-instruction sampling) has the same class mix as
the steady state (dc 63.6 % vs 67.9 %, slow bodies 10.6 % vs 11.2 %, static_eval 5.6 % vs 5.8 %, libc 3.8 % vs 3.7 %): it is the first half-million
cycles of the boot program running with most of the memory still X, at the same per-cycle cost. Start-up is 2.729 G (default) / 2.338 G (x0)
of the final build, the two-state model's is 1.296 G; the per-iteration cost is 49.3 M (default) / 41.5 M (x0) against 21.6 M, i.e. 2.28x / 1.92x
against start-up's 2.11x / 1.80x: the same factor. Fixing the slow-run cost fixes both.

## 4. The guard on a whole unknown plane

The unit entry guard (and so the cluster guard that reuses the unit tests) on a wide variable read at a run-time index was
`if bit { qx[0..=K-1].iter().fold(0, |a, e| a | *e) } else { 0 }`: a scan of every limb of the plane (88 limbs for the 5632-bit tag RAMs), run at every
evaluation of every cluster that reads one. When the range is the whole plane the scan says what the bit says (the invariant `CARC_XB_CHECK`
verifies: the bit is set exactly when the plane is non-zero), so the test is the bit. 2574 scans -> 4 in the EL2 default text. Instructions
8.168 G -> 7.611 G (-6.8 %). Test `a_test_of_a_whole_unknown_plane_is_the_bitmap_bit` (fails with `CARC_NO_WHOLE_PLANE_BIT=1`).

## 5. Result

| EL2 dhry +iterations=100 | instr:u | min cycles:u | cycles / Verilator two-state | start-up (1 it) instr |
|---|---:|---:|---:|---:|
| Verilator two-state (same session) | 4.248 G | 1.562 G | 1.00 | |
| x0, this lane | 6.448 G | 2.237 G | 1.43 | 2.338 G |
| x0, v8-xgap tip (earlier session: 6.563 G / 2.507 G with Verilator at 1.811 G = 1.38) | 6.563 G | | | 2.388 G |
| LRM default (TRST fix), base 074f63a0 (built here) | 8.887 G | 3.835 G | 2.46 | 3.146 G |
| **LRM default, this lane** | **7.611 G** (-14.4 %) | **3.036 G** (-20.8 %) | **1.94** | 2.729 G |

The target (default <= 1.6x Verilator cycles) is **not met**: 1.94x. stdout of every run equals the base's (the default differs only in the `$finish`
source path line). E902 cmark `+iterations=20`, LRM default: 6.767e11 (v8-xgap tip 6.779e11, stdout identical).

Where the default's gap sits now (class profile at 100 it, scaled to the `perf stat` total, extra over the two-state build): dc cluster functions
+2.54 G (5.3 G), slow bodies +0.62 G (was +1.18 G at the base of this lane, +3.63 G before v8-xgap), static_eval +0.43 G, libc +0.34 G, `_f` bodies
+0.20 G. The slow bodies are no longer the gap: 69 % of the instructions are in the cluster functions. Found there, not changed (v8-xfloor owns the
cluster guard/epilogue; not analysed further here):
* `dc392` is the largest caller of libc (37 of the 124 libc samples of a call-graph profile at 20 iterations; libc is 4.8 % of the instructions now): not traced to a statement;

## 6. Found, not fixed (base bug)

A part-select write that is partly outside the variable is dropped whole by the fast body and the two-state emitter
(`if lb >= 0 && lb + W <= qw { w_put(..) }`); LRM 11.5.1 and the interpreter write the bits that are inside. Smallest reproducer: a 200-bit
reg, `w[jx +: 16] = 16'hbeef` with `jx = 190` and known data (the four-state body, `qput_pl`, does it right: `xslow_planes.sv` (b2)). The
two-state code is shared with Verilator-compat behaviour, so a fix changes the two-state text; `xslow_planes.sv` keeps its known-index stores in range.

## 7. Verification

* `tests/xspec.rs` with `CARC_XB_CHECK=1`: 56 pass, 0 fail, 2 ignored (`cargo test --release -p carc-codegen-native --test xspec`).
* Two-state generated code of EL2 and BlackParrot 1x1 (`--two-state`, gen-only, Cargo.toml and Cargo.lock excluded): byte-identical to 074f63a0.
* Scheduling-filter regress (401 tests), base 074f63a0 vs this lane, `--simulator carcilator` (native) and `carcilator-interp`, with (`CARC_REGRESS_LRM=1`) and without: pass counts 256 / 288 (native LRM / compat) and 246 / 272 (interp LRM / compat) in both, no test changes status (0 pass->fail, 0 fail->pass).
* `cargo fmt --all --check` clean; clippy `-D warnings` (workspace minus carc-passes, carc-ast, carc-emit, carc-sched, all targets) clean;
  `cargo test --release --no-fail-fast` of `carcilator-rt` (119 tests) and `carc-codegen-native` (612 tests, all binaries): all pass.
