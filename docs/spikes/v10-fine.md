# v10-fine: a finer X region (bit ranges of plane-unit reads): the exact version is built and tested, but NOT a default-on win (Vortex saxpy +8 % cycles / -1 % instructions with run-time range guards, BlackParrot cmark -2.2 % cycles); opt-in `CARC_FINE`

Lane v10-fine (2026-11-18), branch `lane/v10-fine` from fd79fca0. Code: `crates/carc-codegen-native/src/tiers_fine.rs` (new), hooks in `tiers_hot.rs` (`unit_info`, the plane-unit call
site of `xseq`), `tiers.rs` (variable names/widths for the census, census runtime), `xres.rs` (`var_entry`: per-variable recording lookup). Tests: `tests/tiers.rs`
`a_unit_reading_only_known_bits_of_a_hot_bus_runs_its_two_state_body` (+ `tests/sv/tiers_fine.sv`), `tiers_fine::tests` (5). Scratch `/mnt/ssd/carc-lanes/v10-fine`.
All measurements: Vortex mini saxpy `+iterations=1` (CPU 15, 31 idle) and BlackParrot 1x1 cmark `+init_mem=prog.mem +iterations=1` (CPU 13, 29 idle), min of 4 interleaved runs, twin build
(`CARC_TIERS=1 CARC_TIER_HOT=twin`), region from the `hello` recording (`x.vortex.hello.e8.txt`, `x.bp.hello.e8.txt`). stdout md5 identical to the base build in every build
(Vortex `8066e12a`, 633 `%Error` lines, `TEST PASSED`; BlackParrot `9d8249c6`, `[BSG-PASS]`).

## 1. Design decision: the guard is dynamic, the recording is only a predictor

The brief asks for the region at bit granularity with a per-range deopt check. Building that needs (a) a per-bit invariant at the G -> S test, (b) a check at EVERY store of the unknown plane
of a hot variable that has cold bits (3 000 checked stores already exist for whole cold variables; the NBA commit, arms and testbench ports are further sites) and (c) a recording that
does not lie: v10-stuck showed that what `hello` leaves X-free is not what saxpy leaves X-free (the `decode.op_type` class of miss). So the first thing built is the census (section 2) and
an exact form that needs none of that:

* **Read analysis** (`tiers_fine::data_reads`): in the text of a plane unit, per variable, which bits the unit DATA-reads. `Qn::raw(qv, qx)` / `from_planes` locals are followed to their
  `.sel::<U, W>(<const>i64)` uses (any other use = the whole variable), `qsel_pl` windows with a constant offset are taken as they are, anything else is the whole variable.
  Two things that the old classification counted as reads are not: **the read-back of the unit's own store** (`{ let nz = s.qx<N> != 0; xbp(..) }`, 10 425 of them in Vortex: the X-present bit
  maintenance, not an input) and **the preserving read of a partial store** (`raw(qv, qx).set_slice(..)`).
* **Range guard**: a plane unit with a two-state body runs `if (qx<N> & MASK) != 0 || .. { plane body } else { two-state body }` (wide variables: the limbs of the window). The guard reads the real
  unknown plane immediately before the unit runs, so it is exact whatever the training run said and whatever the program does: no deopt, no tier change, no invariant. A two-state body
  computes the four-state result when every bit it depends on is known, and it stores known outputs the way the fast units of the same cluster already do (hot output bit: `qx = 0`; cold `WC`
  variable: real bitmap tests, unchanged). This is the generalisation of v10-tiers2's `CARC_TIER_DUAL` (whole-variable guard that also tested the unit's own output read-back).
* Knobs (default off): `CARC_FINE=1` range guards on every eligible plane unit (+ the read-back fix in the classification), `CARC_FINE=2` guards only on units whose every range the recording
  leaves outside the unknown mask (a well-predicted guard), `CARC_FINE=3` the read-back fix only. `CARC_FINE_CENSUS=1` (+ `CARC_TIER_STATS=1`, `CARC_FINE_LOG=<file>`) counts the runs of every plane unit.

## 2. Census (Vortex saxpy `+iterations=1`, census build with counters; `py/cen.py`)

546.1 M runs of plane units (or units that were plane before the read-back fix) of the hot cluster twins. "whole" = a guard on the whole variables (read-back excluded), "range" = the range guard,
"static-cold" = every range of the unit lies outside the recorded ever-X mask (what a static bit-range REGION would decide).

| class (why plane today) | units | runs M | whole-var guard passes M | range guard passes M | static-cold runs M |
|---|---:|---:|---:|---:|---:|
| scalar reads (two-state body exists) | 1 972 | 439.9 | 283.5 | 346.4 | 158.9 |
| only the read-back of its own store (fast after the fix) | 335 | 31.9 | | | |
| no two-state body | 113 | 42.2 | | | |
| arrays with a dynamic index | 94 | 32.1 | | | |
| arrays with a constant index | 0 | 0 | | | |

* (a) bit-range granularity for scalars: **static** (recorded mask) makes 158.9 M of 439.9 M scalar runs cold (36 %), the **dynamic** range guard 346.4 M (79 %), the whole-variable guard 283.5 M
  (64 %). The recorded mask is a poor predictor of run-time knownness: the second-half OR over the window flags 79 % of all region bits (scalars 59 %).
* (b) constant-index array elements: none (every plane unit touching a hot array has a run-time index). (c) dynamic indices: 32.1 M runs (6 %); the recording has no element sets at all
  (`elems = *` for all 105 flagged Vortex arrays and all 194 BlackParrot ones: 91 % / 97 % of the elements, 97 % / 85 % of the array bits are in the region), so element granularity cannot decide anything
  from this recording; not built.
* Region form: of 644 clusters that hold plane units, only **137 are entirely static-cold (30.3 M of the 546 M runs, 5.5 %)**; with the dynamic guard 298 clusters (170.9 M runs) have only
  units that pass >= 95 %. A bit-range REGION would therefore make about 5 % of the plane work cold at cluster level. Static analysis of BlackParrot (generation only): 3 445 of 3 748 plane units are
  scalar-class, 141 are read-back-only, 198 array, 105 no fast body.
* The census also settles the premise of the classification: the 3 826 "reads hot" units of v10-tiers2 contain 1 377 whose only hot read was the read-back of their own store (plane units
  5 673 after the fix, fast units 2 878 instead of 1 501).

## 3. Measurements (min of 4 interleaved runs; instructions are deterministic)

| build | Vortex cycles G | instr G | ic_fill_miss G | branch-miss G | BlackParrot cycles G | instr G | ic_fill G |
|---|---:|---:|---:|---:|---:|---:|---:|
| twin base | 31.69 (31.69-31.99) | 67.619 | 0.33-0.41 | 0.194 | 18.83 | 46.653 | 0.14-0.22 |
| `CARC_FINE=1` (range guards) | **34.33** (+8 %) | 66.971 (-1.0 %) | 0.49-0.51 | 0.222 | **18.42** (-2.2 %) | 44.931 (-3.7 %) | 0.12-0.14 |
| `CARC_FINE=2` (static-clear guards only) | 32.35 (+0.5 %, vs base 32.18 in its session) | 66.801 (-1.2 %) | 0.38-0.46 | 0.196 | 18.69 (-0.7 %) | 45.750 (-1.9 %) | 0.14-0.27 |
| `CARC_FINE=3` (read-back fix only) | 32.21 (0.0 %, vs base 32.14) | 67.544 (-0.1 %) | 0.41-0.49 | 0.197 | not built | | |

## 4. Why it is not a win on Vortex (and the bound on any finer region)

* The saving per converted run is tiny: 378 M runs became two-state (346 M by the guard, 32 M by the read-back fix) and the instruction count fell by 0.65 G = **1.7 instructions per run**
  net of the guard. A plane unit of a hot cluster is not the 80-instruction object of the v10-ceil estimate; the 951 expensive ones (v10-qops) are the wide-variable units, and they are the
  ones that read X. The cost of a plane run is the cluster machinery around it (snapshot/compare of the outputs, marks), which stays as long as ONE unit of the cluster is plane.
* Both copies of the unit are in the text: executed code grows, ic fills +0.15 G (+45 %) and mispredicted guards (+0.03 G branch misses; the pass rates are 64-79 %, not 0/100 %) cost more than the
  instructions saved. Mode 2 removes the mispredictions (guards that pass on every run in the census) and is then neutral on Vortex (-1.2 % instructions, +0.5 % cycles).
* BlackParrot is the opposite: -2.2 % cycles with the range guard (and -0.7 % with the static one); BlackParrot's twin was +9 % in instructions (v10-tiers2), most of its plane units read an
  X-free-most-of-the-time operand and its code is smaller. Mixed result -> not default-on.
* Upper bounds from the census: a static bit-range region is worth at most the 5.5 % of runs in fully cold clusters (about 1 % of cycles) plus 1.7 instructions on 159 M unit runs (0.3 G of 67 G);
  the dynamic guard's whole potential is the 0.65 G measured. Element-level regions for arrays: nothing to decide on (no element sets recorded; 6 % of the runs).

## 5. Exactness and tests

* `tiers_fine::tests`: narrow selects followed through the local to a mask (`0x20c`), a non-select use makes the variable whole, the read-back of a store and the preserving read of a partial store
  are not reads, wide windows with a constant offset become limb masks, a wide whole read is `plane_nz`.
* `tests/tiers.rs` `a_unit_reading_only_known_bits_of_a_hot_bus_runs_its_two_state_body` (`tests/sv/tiers_fine.sv`): a hot 12-bit bus whose data field is X at some cycles and whose valid field is X
  at others, readers of the valid field, the data field, both, a middle bit and a mix; a variable written in two halves by two units (the known half written while the other half is X); a table with
  X and known elements. Native equals the interpreter at every cycle under `hot:bus`, `hot:bus,w,d`, `allcold`, `rand:4`, `rand:9`, with the tier fuzzer (seeds 1-3, X and zero initial values),
  `CARC_XB_CHECK=1`; the source must contain the range guard (`0xc00u16) != 0`); mode 3 (no guards) the same.
* xspec corpus under `CARC_FINE=1 CARC_TIERS=1 CARC_TIER_HOT=twin CARC_TIER_REGION=rand:5 CARC_TIER_FUZZ=2 CARC_TIER_EVERY=2`: see the hand-back (source-shape tests that count guards or shared bodies
  fail under tiers as in v10-tiers2 section 4).
* `CARC_XB_CHECK=1` Vortex saxpy build with `CARC_FINE=1`: stdout md5 `8066e12a` (633 `%Error`, `TEST PASSED`), G->S 1 / deopt 0, no check failure (3 m 51 s run). The three modes give byte-identical stdout on Vortex and BlackParrot.

## 6. What would be needed for a win

A unit-level guard cannot pay on Vortex (section 4). The remaining exact lever is cluster-level: a run-time test of a hot cluster's external inputs (the ranges of this module, taken over the whole cluster)
that selects a straight two-state sequence for the units AND the cheap output compare of the hot outputs, with the plane twin kept out of line so the fast path does not grow the executed code
(298 Vortex clusters, 171 M runs, pass >= 95 %). Not built: three negative experiments reached.
