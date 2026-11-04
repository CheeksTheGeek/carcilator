# v8-arrloop: dirty-driven static loop steps through unpacked arrays

Lane v8-arrloop on lane/v8-arrloop (integ/v28, f2ee584). Scratch `/mnt/bulk/carc-tmp/v8-arrloop`, builds and runs on
CPUs 17-21. Background: `docs/spikes/v8-ot3.md` section 1.4 (the bit-level loop cut-down was off for loops through
arrays because the generator evaluated such a loop whole, twice, per dirty input).

## 1. Interface (for v8-settle and any other producer of static loops)

`carc-codegen-native/src/stat.rs` takes `CombStep::Loop { units, proven }` from the schedule and, in a flattened design
(`dirty_ok`), turns it into one `CombStep::Unit` per member, in the loop's order, **when `proven` is true**. The members
then run as ordinary dirty-driven steps (clusters of `CARC_CLUSTER` = 32 consecutive steps share one dirty bit in `s.dm`;
a cluster runs when a variable one of its steps reads changed since it last ran; `run_dirty` repeats until no bit is
left). This is exact without a uniqueness proof: every step evaluation is a triggered evaluation of an always_comb-style
process, which IEEE 1800-2023 4.7, 9.2.2.2/9.2.2.3 and 10.3 allow in any order, and the loop ends only at quiescence
(nothing any step reads has changed since it ran).

What changed in this lane: **loops whose members read and write a native unpacked array are expanded too** (they were
one settle step, `through_array`). So a loop that v8-settle newly makes static needs nothing special for arrays; mark it
`proven: true` (or keep it `proven: false` for a settle step; `CARC_EXPAND_LOOPS=1` at generation time expands unproven
loops through arrays as well, which is how the non-convergence error is tested; the one-line predicate is
`expand_unproven` in `stat.rs`).

Marks for an array that a loop iterates through (`loop_arr`):
* a cluster that writes such an array snapshots it at entry (`s.sn<v>`, a scratch `Vec` of the array's type) and compares
  element by element at its end;
* a changed element sets the dirty bits of the readers that can read it, found from the access intervals of each
  reader step (`Unit.reads`/`trigger`, in elements of the array: element `e` is bits `[e*w, (e+1)*w)` of the slot),
  before or after the writer (tables `LAO<v>`/`LAE<v>`, built at generation time); a reader whose reads are not found, or
  an array of more than 65 536 elements, marks as a whole; clocked readers, watched outputs and trigger terms are marked
  on any change;
* the writer's own cluster is marked again only when one of its steps reads the array before the last step that writes
  it (own writes do not retrigger a unit; a cluster is re-run as a whole);
* nothing is marked when no element changed, so a loop that has settled stops.

Bound: with an expanded array loop, `run_dirty` and every dirty word loop count passes and stop at
`--converge-limit` (default 10 000) with `DIDNOTCONVERGE: combinational logic (<n> units through <variable>) did not
converge after '--converge-limit' of N tries` (`dirty_fail`, which clears the dirty bits). Without an expanded array
loop the generated code is unchanged (no counters).

Switches (generation time): `CARC_ARRAY_LOOP_SETTLE=1` keeps loops through arrays as before this lane (settle step in
`stat.rs`, loop kept dynamic as a whole in `carc-schedule/src/build.rs`); `CARC_OLD_MARKS=1` (the branchy marks have no
element compare) implies it for `stat.rs`.

Limits: the granularity is the cluster (32 steps), not the single unit, as for every other dirty-driven step; the initial
`ico` evaluation and `static_settle` still run a loop as a settle step once (`both`, not `dsteps`).

## 2. Tests (`crates/carc-codegen-native/tests/static_path.rs`, `--test-threads 1`)

| test | proves |
|---|---|
| `proven_loop_through_an_array_runs_dirty_driven` (`array_dyn_loop.sv`) | red first (the loop was `dc0_loop0`, a settle step); now dirty-driven steps, output equals the interpreter |
| `array_loop_settle_switch_restores_the_settle_step` | the A/B switch restores the old step, same output |
| `array_loop_element_marks_cross_clusters` | `CARC_CLUSTER=1/2/3`: element marks across clusters in both directions, equal to the interpreter, on `array_dyn_loop.sv` and `array_loop_shapes.sv` (2-D and wide-element chains against the data flow, dynamic-index store and read) |
| `array_loops_with_dynamic_indices_and_wide_elements_equal_the_interpreter` | the shapes at the default cluster size |
| `oscillating_array_loop_reports_didnotconverge` (`array_osc_loop.sv`, `CARC_EXPAND_LOOPS=1`) | an oscillating loop ends with an error exit and `dirty_fail` in the source, not a hang |

The earlier `proven_loop_through_an_array_keeps_its_settle_loop` (`array_chain_loop.sv`) asserted only output equality, and
that design is not a `Loop` step at all (its element accesses are exact), so it never exercised the path; replaced by the
tests above.

## 3. Measurements

Flat OpenTitan hello (RTLMeter `chip_sim_tb`, flags of `v8-ot.md`), base = integ/v28 binary (`prof4/carcilator-v28`), new = this
branch, both built by the same script under `flock` (base 948 s / 8.0 GB, new 881 s / 7.4 GB), run interleaved on one CPU
(21) three times each with the machine at load 17-26 (other lanes):

| | base (f2ee584) | new | note |
|---|---|---|---|
| wall, 3 interleaved runs | 145.3 / 130.7 / 145.5 s | **109.2 / 110.0 / 109.9 s** | median 145.3 -> 109.9 s (-24 %) |
| dynamic units, first plan | 49 207 | **38 532** | the cut-down (`a1a66bf`) now applies to array loops |
| dynamic units, final plan (threads) | 57 209 (57 258) | **48 073 (48 122)** | forced dynamic (`Incomplete`) 2 035 -> 3 781: units that became static now meet generator gaps (v8-incomplete) |
| activations | 125.66 M | **93.40 M** (-25.7 %) | |
| notifies / waiter checks | 114.1 M / 1.094 G | 83.3 M / 0.878 G | |
| `CARC_RT_PROF` samples (one run each, loaded) | 143 865 | 134 363 | thread bodies 69.4 k -> 64.5 k, notify 54.0 k -> 48.5 k, kernel 9.0 k -> 8.0 k, **static evaluation 8.7 k -> 10.5 k** (v8-ot3 m1 without this work: 58.6 k) |
| stdout | identical to Verilator's (footer `- ...` lines excluded) in all six runs | | |

RTLMeter designs, interleaved `perf stat` (scripts of `prof4/ab.sh`, CPU 19, five rounds each, base = v28 binary), output md5 equal in
all four:

| design | cycles base (5 rounds) | cycles new | instructions base -> new |
|---|---|---|---|
| EL2 `dhry` 100 | 1.49-1.89 G (median 1.52) | 1.48-1.56 G (median 1.52) | 4.525 -> 4.525 G |
| E902 `cmark` 1 | 4.55-4.87 G (median 4.67) | 4.55-4.90 G (median 4.56) | 13.196 -> 13.197 G |
| C906 `memcpy` 300 | 5.67-5.96 G (median 5.87) | 5.63-6.21 G (median 5.81) | 11.20 -> 11.33 G (+1.2 %: the PLIC chains are array loops now, one snapshot and compare per writer cluster) |
| E906 `cmark` 2 | 15.16-15.96 G (median 15.30) | 15.00-15.50 G (median 15.30) | 37.715 -> 37.715 G |

## 4. Verification

* `cargo test --release`: carc-schedule (all), carc-codegen-native (lib + 29 suites; `static_path` with `--test-threads 1`: 80 pass,
  0 fail, including the five tests of section 2; `four_state_nets_read_by_static_units_are_native_two_plane_fields` passed here).
* Regress `-j 2`, CPUs 17-21, 693 tests (the scheduling filter plus `t_(x_|four|wide|func|unopt|array|unpacked|mem)`; `t_fork_finish`
  is not matched): native-only 463 pass = 463 baseline (`regress-status-native.tsv`), hybrid-allowed 463 = 463, no pass -> fail,
  no fail -> pass; interpreter run: see the hand-back (the interpreter path does not use `carc-codegen-native`).
