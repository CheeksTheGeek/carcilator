# v9-trig: EH1 asic trigger sampling (vector sampler) and branch misses

Base bf71d1e1 (= integ/v89). CPUs 28-31, cycles on CPU 29 (31 idle), min and median of 11 interleaved runs with Verilator in the same set. Instructions:u and
branch-misses:u from `perf stat`, exact per binary. EH1 dhry `+iterations=1500` on the TRST testbench `v9-eh1/work3`, LRM default (four-state, `x_initial` X).

## 1. Attribution at the base (EH1 asic, 300 iterations)

Branch misses (18.5 M per 300 iterations; 83.5 M per 1 500 against Verilator 4.4 M), by class of the function holding the sample: `dw` 49.6 %, `crun/ccm` 26.4 %,
slow `_s/dc_x` 7.2 %, `dc` 4.9 %, `u_f` 3.6 %, **`static_eval` 2.7 %**, `xflip` 1.1 %, `rmv` 0.2 %. The trigger sampler is not where the branch misses are: no
trigger edge test, group flag or X guard shows among the sites. Top sites by generated line (`CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` build of the base crate,
21 080 samples at one per 1 009 misses; no site above 1.7 %):

| share | site (generated `main.rs`/runtime) |
|---:|---|
| 1.67 % | `copy_nonoverlapping` (the block snapshot copy of a cluster's outputs, `track.rs`) |
| 1.28 / 1.08 / 0.70 / 0.62 / 0.54 / 0.46 / 0.21 / 0.18 / 0.15 % | `match b {` of nine `dw` dirty-word walks (the jump table of the bit index) |
| 1.25 % | `track.rs:205` compare of a block (`m \|= u64::from(!eq & 0xffff) << j`) |
| 0.72 % | `sse2.rs` xor of the block compare |
| 0.51 % | `track.rs:159` block equality test |
| 0.33 / 0.29 % | `s.cm[9] &= !bit;` and a dispatch-word bit test of `crun` |
| 0.29 .. 0.10 % | the `xl(s.cx[k] != 0)` slow-path entries of the clusters (`dc` slow guards) |

All of them are data-dependent dispatches (which cluster of a dirty word runs, which unit of a clocked word runs). The ones on the do-not-repeat list (write-site marks, find-first-set
walk, hints, layout) are the only remedies this lane found for them; none was attempted again.

`static_eval` is the instruction cost, not the miss cost: 13.6 % of the instructions (6.7 G of 49.5 G; about 7.6 k instructions per round, 0.88 M rounds per 1 500 iterations),
11.7 % of the cycles, `rmv*` another 4.2 % of the instructions. Per round: 456 leader triggers of which 448 are a one-bit four-state variable sampled by the
same 11-14 instruction text (plane test, load, compare, store, flag), 880 trigger flags (424 aliases; 73 fire per round, v9-eh1), the mask statements and `round_moved` (220 sources).

## 2. Rule: vector sampler for the one-bit two-plane edge triggers (`trigvec`, default on)

A dense round (`dense_plain`, fused dispatch words) whose leader triggers are an edge on bit 0 of a one-byte two-plane variable (448 on EH1 asic; at least 32) gets:

1. **Layout.** The sources' value planes `qv<n>`, unknown planes `qx<n>` and the previous samples `tp<ti>` are three contiguous byte runs in trigger order
   (`fieldorder::sort_fields` pins, the `tfields` order; the sources leave the contiguous output blocks, `trig_vec_vars`). A source two leaders share (posedge and negedge) is the run's once.
   The struct is `#[repr(C)]`. `trigv_init` verifies once that the three runs are byte-contiguous (a group boundary of `tidy::split_state` can cut one) and records the offsets
   (`tvk` = 1 ok, 2 not); the run-time check makes a layout failure a performance, never a correctness, matter.
2. **Sample.** Per 16 triggers (`carcilator_rt::native::trigv`, SSE2, scalar fallback off x86_64): `x16` tests bit 0 of the 16 unknown planes; with none set `sample16` computes
   `fire = (c == v) & (tp != v)` for edge value `v` (posedge 1, negedge 0), stores `tp = c`, and returns the movemask. A chunk with an unknown bit (or `tvk != 1`) takes the
   base's per-trigger fast text; a deferred time-0 or initial-edge round takes the base's general text. The fast text is the base's, so the fallback costs the base's.
3. **Dispatch words.** A vectorised trigger with at most two dispatch words raises them from a table (`TVW`, `TVM`) in a loop over the set bits of the fired words; the rest keep the
   mask statements (`fw[w] |= (tN as u64).wrapping_neg() & m`).
4. **Round-moved check.** `rmvv`: `moved16` compares the four-state code of 16 sources with their samples under a mask of the sources static code can move (was ~220 scalar compares in 7 `rmv` functions).

Off: `CARC_NO_TRIGVEC=1` (generation time). Minimum run: `CARC_TRIGVEC_MIN` (default 32). Unsafe variant for the proof test: `CARC_TRIGVEC_UNSAFE=1` (the first trigger's table words dropped, so its edge never raises its group).
Debug: `CARC_TRIGV_LOG=1` at run time prints the run state (`state 1` = vector path).

Reducer: `tests/xspec.rs::dense_round_samples_the_one_bit_triggers_as_vectors` (`tests/sv/xtrigvec.sv`: 48 one-bit gated clocks, posedge and negedge, a clock walking through X and Z, enables
toggling, X enable bits; built and run once by hand with `CARC_TRIGV_LOG=1`: `48 triggers, runs true true true, state 1`, so it takes the vector path): native == interpreter (`CARC_XB_CHECK=1`) with and without the rule, `trigv::sample16(` present only with it, the unsafe variant differs. Unit test
`trigv::tests::the_vector_bodies_equal_the_scalar_definitions` (the SSE2 bodies against the byte definitions on random inputs).

## 3. Experiments

| # | change | EH1 asic instr (300 it) | cycles (300 it) | verdict |
|---|---|---:|---:|---|
| 0 | base | 11.356 G | 4.50-4.56 G | |
| 1 | layout only (sources pinned, `tp` order, no vector code) | 11.360 G | 4.48-4.58 G | neutral: the scattered lines are not what costs |
| 2 | vector sampler, whole round falls back when any unknown bit | 11.901 G (layout failed: `tvk` 2, general text everywhere) | 4.80-4.84 G | negative: duplicate source (posedge + negedge of one variable) broke the run |
| 3 | dedup of shared sources | 11.022 G | 4.54-4.57 G | layout now contiguous (`tvk` 1), but a source holds an unknown bit 0 in half of the rounds (measured: `any_x` true in 24 999 of 50 000), so the whole-round test sent every other round to the general text |
| 4 | per-chunk fallback | 10.406 G (-8.4 %) | 4.24-4.29 G (-6 %) | landed |
| 5 | + `rmvv` | 9.920 G (-12.6 %) | 4.11-4.16 G (-8.5 %) | landed |
| 6 | fallback chunk = base's fast text (neutral when the vector path is off) | 9.935 G | 4.06-4.12 G | landed |
| 7 | table loop with unchecked indexing | 9.840 G (-1 %) | 4.14-4.22 G (+2.5 %), branch misses +1 M | **negative, reverted** |

## 4. Per-change table (final binary, 1 500 iterations, stdout md5 identical to the base in every run; cycles min / median of 11 on CPU 29)

| design | base instr | new instr | change | base cycles (min / med) | new cycles (min / med) | Verilator instr / cycles (min) | base / Ver (instr, cyc) | new / Ver (instr, cyc) | branch misses base / new (min) |
|---|---:|---:|---:|---|---|---|---|---|---|
| EH1 asic default | 49.514 | 43.202 | **-12.7 %** | 19.645 / 20.019 | **17.901 / 17.973** (-8.9 % min) | 39.069 / 11.414 | 1.267, 1.721 | **1.106, 1.568** | 83.5 M / 87.8 M (+5 %) |
| EH1 hiperf default (rule inert) | 58.692 | 58.692 | 0 | 28.601 / 28.698 | 28.522 / 28.906 | 41.767 / 14.810 | 1.405, 1.931 | 1.405, 1.926 | 75.7 M / 76.3 M |
| E902 cmark `+iterations=2` (inert) | 30.392 | 30.392 | 0 | 11.398 / 11.459 | 11.386 / 11.441 | 30.209 / 10.695 | 1.006, 1.066 | 1.006, 1.065 | 17.9 M / 17.8 M |
| EL2 dhry `+iterations=300` (inert) | 9.018 | 9.018 | 0 | 3.593 / 3.608 | 3.593 / 3.614 | 9.928 / 3.650 | 0.908, 0.984 | 0.908, 0.984 | 8.8 M / 9.0 M |

stdout md5 is identical between base and new in every run of every design (asic `e0fd47d2`, hiperf `2cfce01d`, E902 `e9822676`, EL2 `737e5d1d`). The hiperf, E902 and EL2 binaries were generated by the
commit before the last two (`rmvv` and the neutral fallback do not apply there: no `trigv` run is built, `CARC_TRIGV_LOG=1` prints nothing, and the instruction counts equal the base's to the digit).
EH1 asic: the cycle gain is 1.76 G of 19.6 G; the instruction gain is 6.3 G. Branch misses rise 4 M (5 %): `static_eval`'s share of the misses goes from 2.7 % to 4.9 % at 300 iterations (the table loop's
exit per word, about 0.45 M of the 1.4 M rise); the rest is diffuse over `dw`/`crun` (layout noise, no site above 1.7 %). The cycle gain nets it out.
**Observation for the integrator (not investigated here):** the hiperf base of this set (bf71d1e1) measures 58.69 G instructions / 28.6 G cycles against v9-gatebud's final 57.45 G / 24.5 G (base 46720d3a), with Verilator in the
same set at 14.81 G against 15.20 G there, so the machine was not slower. Base and new are identical here (the rule is inert), so this is a hiperf change between 46720d3a and bf71d1e1, a possible
integ/v89 regression of about +4 G cycles.

## 5. Not done

* The branch misses themselves (`dw` 50 %, `crun` 26 %: the dirty-word and dispatch-word walks) are unchanged; every remedy this lane could see is on the do-not-repeat list.
* The table loop is now the largest piece of `static_eval` (about 45 % of what is left, ~20 instructions per fired trigger); the unchecked variant saved 1 % of the instructions and lost
  cycles. A word-for-word mapping of trigger bits to dispatch bits (no table) needs the dispatch numbering to follow the trigger order.
* EH1 hiperf, E902 and EL2 do not engage the rule (`CARC_TRIGV_LOG=1` prints nothing): the generated `main.rs` of each is byte-identical to the base's (the crates differ only in the `Cargo.toml` crate hash) and the instruction counts are equal to the digit.

## 6. Gates

fmt, clippy -D warnings (workspace minus carc-passes/ast/emit/sched, all targets, release) clean after the last edit; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --no-fail-fast`: 50 test binaries,
439 tests, 0 failed (the two failures the v9-eh1c/gatebud lanes recorded did not occur on this base); `cargo test -p carcilator-rt`: all pass including `trigv::tests::the_vector_bodies_equal_the_scalar_definitions`.
Not run (SPEED OVERRIDE): regressions, whole-workspace tests.
