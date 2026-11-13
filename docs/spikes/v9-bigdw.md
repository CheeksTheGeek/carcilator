# v9-bigdw: the dirty walk at any size

Base 0afa532d (v9-gatebud). CPUs 4-7,20-23, cycles on CPU 5 (21 idle), min/median of 11 interleaved runs, `cycles:u`, noisy where marked (other lanes' builds share the box).
Four-state default. Free generated-crate builds (`CARC_GEN_ONLY=1` + cargo), one per variant.

## 1. Measurements (before the change)

Table = `static DT<w>` indexed by the first set bit; tests = `if s.dm[w] & bit != 0 { dc<n>() }` in groups of 8.

| design | clusters | form | cycles G (min / med) | instr G | branch miss M | indirect miss M |
|---|---:|---|---:|---:|---:|---:|
| EH1 hiperf, cap 0 forced (`CARC_NO_GATE_BUDGET=1 CARC_GATE_SINGLE=0`) | 2 743 | tests | 26.17 / 26.88 | 58.24 | 40.8 | 5.0 |
| same, `CARC_DW_SEQ_MAX=2048` | 2 743 | table | 35.91 / 36.10 | 61.80 | 203.5 | 189.8 |
| OpenTitan, LRM default + TRST-style testbench fix, `+stop=200000` | 11 564 | table (old default) | 64.73 / 65.14 | 236.02 | 10.7 | 1.0 |
| same, `CARC_DW_SEQ_MAX=20000` | 11 564 | tests | 63.97 / 64.48 | 236.07 | 13.0 | 0.6 |

Density (`CARC_PROF_CL`, set bits per visit of a word):

* EH1 hiperf 2 743 clusters: 43 words, 11.3 M word passes, 365 M cluster runs: **32 of 64 bits set per pass**. The table's one indirect call per set bit
  goes wrong on 52 % of its 365 M executions; the bit tests are separate branch sites that the predictor learns.
* OpenTitan 11 564 clusters: 181 words, 0.84 M word passes, 2.9 M cluster runs: **3.5 bits per pass**, 153 cluster runs of 11 564 per round. The whole dirty walk
  is far below 1 % of the 236 G instructions of the window (cluster bodies, dynamic units and four-state plumbing are the run), so no dispatch form can move OpenTitan by more
  than about 1 %. The "tests 7 % slower on OpenTitan" that set the 2 048/3 072 limit does not reproduce at this base: the tests are 0.7-1.8 % faster.

So the cliff is not a function of the cluster count. It is the table on a dense design; the tests on a sparse one cost about the same as the table.

## 2. Candidates and what the data says

| candidate | verdict |
|---|---|
| two-level (summary word, per-word function) | the word summary exists (`if s.dm[w] != 0` in `run_dirty`) and the 8-bit group tests are the second level; OpenTitan has 181 words, so its summary level is 181 tests per pass: nothing to win |
| a jump table per word | that is the existing `DT<w>` (one per 64 clusters): the loser on EH1 |
| word functions with early-out | present already (`dw<w>` behind the `!= 0` test) |
| group size (`CARC_DW_GROUP`) on the dense design | 4: 26.48 G (+1.8 %), 16: 26.31 G (+1.1 %), 8 (default): 26.01 G. Negative |
| unconditional clusters from the static model (`CARC_UNCOND=static`, 217 of 2 743) | 32.14 G, 72.2 G instructions: +23 % cycles. Negative (the static rate says "dirty" for any cluster that reads a few variables) |
| bit tests ordered by static activity | not tried: the group tests already skip the sparse groups, and the static estimate failed above |

## 3. Change (default on)

No cluster-count limit: the dirty-walk words are bit tests at every size (`DW_SEQ_MAX` = `usize::MAX`). Switches kept: `CARC_DISPATCH_TABLE=1` (or `=dw`) and
`CARC_DW_SEQ_MAX=<n>` (a limit again: the table above n clusters) for an A/B run. The wire-folding unit budget of v9-gatebud (`gate::unit_limit`, 3 072 clusters x steps x 3/4)
had been derived from `dw_seq_max()`; it now has its own `stat::gate_cluster_budget()` (3 072, `CARC_DW_SEQ_MAX` still moves it): the smaller plan is faster by itself
(EH1 hiperf: 2 362 clusters 24.5 G cycles against 26.0 G for the unbudgeted 2 743), so its numbers do not change.

Generated code is byte-identical to the base for every design that had bit tests before (checked by `diff -r` of the generator output, only the crate-name hash differs):
E902, EH1 hiperf default, EL2 default. Their cycles are therefore the v9-gatebud numbers.

Reducer `dirty_words_test_their_bits_at_every_design_size` (`tests/xspec.rs`, `CARC_XB_CHECK=1`, `tests/sv/dw_big.sv`: 3 300 clusters with `CARC_CLUSTER=1`,
more than the old limit): native == interpreter; the source has the last word's `dw<w>` and no `static DT`
(red on the old source: a table); with `CARC_DW_UNSAFE=skipword` (generation time, unsound: the last dirty word is never walked) the output differs from
the interpreter's, so the reducer sees a skipped word. 150 s (two native builds of 3 300 clusters).

## 4. Per-change table (old default -> new default)

| design | clusters | old form | new form | cycles G min (old -> new) | median | instr G | branch miss M | indirect miss M |
|---|---:|---|---|---|---|---|---|---|
| EH1 hiperf, cap 0, `CARC_CLUSTER=4` (a dense design with 7 275 clusters) | 7 275 | table | tests | 105.27 -> 57.14 (-45.7 %) | 105.53 -> 57.96 | 91.90 -> 82.07 | 1 111 -> 321 | 781 -> 6.9 |
| OpenTitan LRM default, 2e5 ticks | 11 564 | table | tests | 64.11 -> 63.63 (-0.7 %, noisy: a test suite ran on the other CPUs) | 65.62 -> 64.46 (-1.8 %) | 236.02 -> 236.07 | 10.7 -> 12.9 | 1.0 -> 0.6 |
| EH1 hiperf default (2 362 clusters) | 2 362 | tests | tests | unchanged (byte-identical code) | | | | |
| EH1 hiperf cap 0 forced (2 743) | 2 743 | tests | tests | unchanged | | | | |
| E902 cmark, EL2 dhry | < 3 072 | tests | tests | unchanged (byte-identical code) | | | | |

stdout md5 equal between the forms in every pair. At 7 275 clusters the tests form itself is far from the 26 G of the 2 743-cluster plan (57 G, 321 M branch misses): finer clusters
mean more data-dependent tests, which is a cluster-size question (`cluster_steps`), not a dispatch one.

## 5. Not done

* Caliptra, NVDLA, XiangShan, OpenPiton 2x2 were not built (the brief lists four builds: OpenTitan, EH1, E902, EL2): their sizes are above the old limit and move to the tests;
  the two measured big designs (dense EH1 at 7 275 clusters, sparse OpenTitan at 11 564) bracket the density range, and the tests win or tie on both. If a sparse design much
  larger than OpenTitan shows tests losing, `CARC_DW_SEQ_MAX=<n>` is the A/B switch.
* A density-adaptive per-word form (tests for dense words, table for sparse) has no measurable room: the sparse side ties.
