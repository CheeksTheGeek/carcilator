# v8-cal4: NVDLA's build memory, Caliptra's forced non-blocking stores

Base integ/v37 + lane/v8-cal3. CPUs 28-31, regress `-j 2`. Builds and runs under `/mnt/ssd/carc-lanes/v8-cal4`.

## 1. NVDLA: why one crate needed more than 11 GB, and what each crate needs now

The v8-cal3 build died in `n_c60` (11-18 GB). The crate was 9 MB of source and held **one function**:
`static_eval`, 131 358 lines. NVDLA has 24 267 triggers and 14 833 clocked groups, so `evalsplit.rs`
(which cuts `static_eval` into 200-statement functions once a design has more than 3 000 groups) was
supposed to apply. It returned `None` and left the function whole, silently, because the design uses the
*dispatching* form of the clocked groups (`use_disp`): the run section starts with
`let mut fw = [0u64; 569];`, followed by `fw[w] |= (gN as u64).wrapping_neg() & mask;` lines and
`if fw[w] != 0 { crunW(s, k, fw[w]); }` calls (`flush_seg`), and `blocks()` only knew `if gN { .. }` blocks.
The commit section has `if s.rn[w] != 0 { ccmW(s); }` lines the same way.

### Changes
1. `evalsplit.rs`: `blocks()` also handles the `fw[..] |= (gN ..)` lines (rewritten to read `gv[N]`), the
   `if fw[..]` / `if s.rn[..]` one-liners, and the `let mut fw` declaration (it stays in `static_eval`,
   the chunk functions take `fw: &mut [u64; C]`). The trigger-sampling chunks also take `dfr` (the NVDLA
   triggers read it). `CARC_EVALSPLIT_MIN` lowers the 3 000 threshold so a small design reaches the shape.
   Test `tests/evalsplit.rs dispatching_groups_are_split_into_functions` (red: `crun0` present, `evr_0`
   absent; 70 gated clocks, equal to the interpreter).
2. `stat.rs`: `trig_pre` / `trig_post` (15 000 one-line statements, 1.4 MB, 8.8 GB of rustc at -O0) are cut
   into 500-statement functions beyond 1 000 lines (`chunk_stmt_fns`; `CARC_NO_TRIG_CHUNK=1` = off). Test
   `trigger_priming_is_chunked` (red with the switch on).
3. `crates.rs` (crate splitter), found by `-Ztime-passes` on single crates (`RUSTC_BOOTSTRAP=1 cargo rustc
   -p n_cN -- -Ztime-passes`): the remaining 6-9 GB crates were the ones made of chunk functions that only
   call other functions (`icochunk_`, `setchunk_`: `u123(s);` lines, one call every 14 bytes). rustc's memory
   follows the number of distinct cross-crate callees (about 15 KB each: glob binding, metadata, extern
   declaration, collector, LLVM declaration), not the source bytes: 8 MB of those took 7 GB, 8 MB of unit
   functions 2 GB.
   * Tried and dropped: named imports (`use dep::{a, b}`) instead of `use dep::*`. Same peak (7.0 GB against
     7.0 GB; the import lists themselves were 4 MB of text). Reverted, no switch.
   * Call-dense functions (more than one `(` per 20 bytes, over 4 KB) count 3x toward the 8 MB crate budget
     (`weight`; `CARC_FLAT_BUDGET=1` = bytes). Test `call_dense_functions_count_triple`.
   * A function that calls at least 64 other functions moves into the crate of its latest callee instead
     of a crate after all of them (a chunk calls 1.4 crates' worth of units on average), crates it emptied
     are dropped (`CARC_NO_CALLER_MOVE=1` = off). Dependents sit at or after the old crate, so they still
     import it. Test `a_chunk_of_calls_moves_next_to_its_callees` (red with the switch).
   * `thread_local!` item names took `'static str` for a `static` declaration (name `str`): fixed.

### Peak rustc RSS per crate (NVDLA full build, `ps` sampled every 3 s; the machine was shared)
| step | max crate | next |
|---|---|---|
| cal3 (nothing split) | `static_eval` crate OOM-killed at 11 GB | |
| + dispatching evalsplit | 8.8 GB (`trig_pre` crate, -O0) | 7.2 GB (`icochunk_` crate) |
| + trigger chunks + named imports (reverted) | 9.0 GB (`setchunk_`, 12 MB crate) | 8.7 GB |
| + 3x weight for call-dense functions | 6.2 GB (`setchunk_`) | 5.3 GB |
| + callers move next to their callees | **3.9 GB** | 3.8 GB, 3.1 GB, 2.8 GB |

Every crate of the last build is below 4 GB (Verilator's own build is the target of "comfortably"; ours is
65 crates). Whole build with generation: 2 672 s wall on the shared slice
(1 348 s for the 6.2 GB step; the extra is contention with the regress, and the caller-move crates form a
longer dependency chain).

### NVDLA hello (RTLMeter list, one CPU, `+verilator+quiet`, stdout identical to Verilator's ignoring `- ` lines)
| | task-clock | instructions |
|---|---|---|
| Verilator (cal3 measurement) | 3.28 s | 12.1 G |
| carcilator, this lane | 23.7 s | 71.7 G |

Schedule: 33 dynamic of 705 621 (13 + 20 forced), `CARC_RT_STATS threads=396 activations=15180
static_evals=11929`. The remaining time is not simulation: `perf record` shows 25 % in `BitVec` allocation
(`Vec::extend_with`, `BitVec::clone`, kernel page faults, `sync_regs`), i.e. the event kernel's start-up
(cell construction for the 396 dynamic threads' variables). That is the next NVDLA lever, not in this lane.

## 2. Caliptra: non-blocking stores to forced native variables

A forced native variable (v8-cal3 force mask `fa/fe/fv`) used to refuse every non-blocking store
("non-blocking write of a forced variable"): 358 hmac/doe `field_storage` units ran on the event kernel.
The store goes to the shadow `n<v>` and the commit pass copies it to `v`; the commit now first puts the
forced bits into the shadow (`fast::force_fix_shadow`, emitted in `stat.rs` ahead of the commit of any
forced native target), the same `if fa { n = (n & !fe) | (fv & fe) }` as the blocking path. Forced native
variables are never `direct` (a local written back in place would skip the mask). Switch
`CARC_NO_FORCE_NBA=1` restores the refusal.

Tests (`tests/forcenat.rs`, red: "3 dynamic units (want <= 2)"): `forced_register_with_a_nonblocking_driver`
(now also asserts static) and `forced_registers_with_partial_and_wide_nonblocking_stores` (200-bit register
with run-time-indexed field stores, a 40-bit one, bit selects, whole-variable force, partial releases); both
equal `carc-interp` and run with two dynamic units (clock generator, force process).

### Census (CARC_GEN_ONLY, final planning round, same inputs)
| | cal3 binary | now |
|---|---|---|
| first round (schedule only) | 895 dynamic | 895 |
| final round | 1 317 dynamic, 422 forced | **1 136 dynamic, 241 forced** |
| "non-blocking write of a forced variable" | 181 units (two passes: 358) | 0 |

What remains in the final round, by cause (`schedule dynamic by first reason` plus the emitter's refusals):
Forces 660 (the force/release processes themselves), ReadsDynamic 162, FeedsDynamic 48, Suspends 13,
Conflict 11, Timed 1, then the 241 emitter refusals: **190 units that write a variable dynamic code also
writes** (`soc_ifc_reg_hwif_in` 108, `abr_reg_hwif_in` 50, `doe hwif_in` 18, `sha hwif_in` 8, `pv`/`kv` 3 each:
the testbench BFM deposits/forces them and they are not eligible for the mask because a continuous driver
exists), 18 `$strobe/$monitor`, 16 values wider than 16 384 bits (`mldsa`/`mlkem` random buffers), 8+5
non-native wide/resolved variables, 2 `unique case` in comb, 2 string values.

### Caliptra hello (one CPU, `+verilator+quiet`, stdout identical to the cal3 final binary's)
| | cal3 final | now |
|---|---|---|
| task-clock | 35.0 s | 34.4 s |
| instructions | 237.2 G | 240.3 G |
| threads / activations / waiters on notified | 1 412 / 8.13 M / 10.2 M | 1 231 / 7.26 M / 8.48 M |
| Verilator | 4.3 s | |

The 181 fewer dynamic units cut 11 % of the activations but not the time: the cost is elsewhere (the 660
`Forces` processes, 162 `ReadsDynamic`, 190 hwif writers). Caliptra max rustc RSS 2.6 GB.

## 3. OpenTitan hello and the four A/B designs
OpenTitan (gen+build 681 s, 7.5 GB): schedule 16 of 208 634 dynamic in the first round, 94 (82 forced) in
the final round; `threads=143 activations=435 403 static_evals=307 759`; 24.73 G instructions, stdout
identical to `vl.out`. A/B with every switch of this lane on the old behaviour (`CARC_NO_FORCE_NBA`,
`CARC_NO_TRIG_CHUNK`, `CARC_FLAT_BUDGET`, `CARC_NO_CALLER_MOVE`): 24.39 G, same threads/activations; the
lane's crate layout costs +1.4 % instructions on OpenTitan (cross-crate placement of the moved chunks).
(Task-clock 4.6 s / 3.3 s was measured next to builds on the same CPUs; instructions are the figure.)

A/B (`ab.sh`, instructions in G, Verilator / v28 / now; stdout md5 equal to v28's): C906 memcpy 14.32 /
11.20 / 10.97, E902 cmark 16.26 / 13.20 / 12.54, EL2 dhry 4.30 / 4.53 / 4.19, E906 cmark 42.45 / 37.71 /
35.95. These designs build as one crate and do not reach any rule of this lane; the gain over cal3's
(11.29 / 13.12 / 4.52 / 37.79) comes from the integ/v37 base.

## 4. Regress and crate tests
Filter as v8-cal3 (scheduling filter plus `timescale|timeformat|time_|inst|hier|urandom|rand|isunk|sys_|func|
force|release|deposit|array|arr_|mem|unpack|wide|var_|struct|dyn`, 1 215 tests).

| mode | baseline | pass (base -> now) | pass -> fail |
|---|---|---|---|
| native-only (docs/regress-status-native.tsv) | 678 | 702 | 0 (see note) |
| hybrid (hierstat s-hybrid, 508 common) | 136 | 138 | 0 |
| hybrid (cal3 r1, 1 215 common) | 231 | 234 | 0 |
| interp (docs/regress-status-v2.tsv) | 640 | 661 | 1: `t_randomize_bbox` (see note) |

Note: `t_randomize_bbox` (interpreter, `diag_fail_nogold`: "Exec of verilator ok, but expected to fail") fails
in a rerun too; it passed in cal3's run and the interpreter/front end are not touched by this lane (the base moved
from integ/v33 to integ/v37). `t_mem_func` failed once in the native run because this lane deleted the shared runtime pool slot
(`rtpool/slot0`) under it ("could not write output ... No such file"); rerun alone: pass. `t_func_return_init`
(baseline `unsupported`) now builds natively and loops forever (not a pass at baseline, not from this lane's
rules: no force, no split; recorded as fail).

Crate tests: `cargo test --release -p carc-codegen-native -p carc-schedule -p carc-analyze -p carc-ir --
--test-threads 1`: 512 passed, 0 failed (66 binaries). New: `evalsplit.rs` (2), `crates.rs` (2: `call_dense_functions_count_triple`,
`a_chunk_of_calls_moves_next_to_its_callees`), `forcenat.rs` (+1, one strengthened). The evalsplit, forcenat and arrlane binaries also pass with `CARCILATOR_SPLIT_MIN=1
CARCILATOR_CRATE_BYTES=6000` (forced crate split).

## 5. Not done
* Per-crate memory is 3.9 GB, not "a comfortable 1-2 GB": the remaining cost is the cross-crate callee count
  of the units' parents; a table-driven settle/ico (one array of function pointers per crate) would remove the
  per-call cost and is the next step if NVDLA must build in 2 GB.
* NVDLA hello is 7x Verilator in time, 6x in instructions (see section 1: start-up allocation).
* Caliptra: the 190 hwif writers that dynamic code also writes (testbench deposits), the `Forces` processes,
  `$strobe/$monitor` in static code, values over 16 384 bits.
* `t_func_return_init` now loops forever natively (previously `unsupported`; from the base, not this lane).
