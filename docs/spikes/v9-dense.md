# v9-dense: the per-cluster-run overhead on VeeR-EH1 dhry, and why dense clusters do not land (opt-in, off)

Lane v9-dense, 2026-11-17, base a215f5cf. CPUs 0-3,16-19, measured on CPU 3 (19 idle; builds of the lane ran on 0-2,16-18), `perf stat`
`instructions:u` / `cycles:u` / `branch-misses:u`, interleaved base/new, min of 3 (5 where marked). Every build is the harness build
(`tools/bench/rtlmeter_carc.py`, TRST-fixed EH1 testbench, self-profile trained on `hello`) and every stdout is identical to the base's
(md5 of the output without the `- ` lines). Scratch `/mnt/ssd/carc-lanes/v9-dense` (deleted at hand-back).

**Result: negative under the measurement protocol (profile trained on `hello`), three negative experiments, nothing changes by default.**
The mechanism works and is exact (native equals the interpreter, EH1 stdout equals Verilator's), and with a profile of the *measured* workload it
gains 5.4-5.8 % cycles on EH1 dhry (a profile of dhry: 70.55 -> 68.50 G instructions, 24.3 -> 22.9 G cycles), but the dense set is a property of the
workload: the same profile makes EH1 cmark 16.9 % slower, and a `hello` profile (the only training the harness gives) does not pick the
right clusters. The code stays as an opt-in (`CARC_DENSE_PROFILE`), default generated code is byte-identical to a215f5cf (EH1 `main.rs` compared).

## 1. Where the ~195 instructions per cluster run go (EH1 dhry 3000 iterations, 70.55 G instructions, 908 595 design clocks = 77.6 K instructions per clock)

Counts: 121.3 M cluster runs per 1000 iterations (`CARC_PROF_CL`), 388 runs per clock; a run is 10.2 units, 7.5 stores, 152 lines of generated
source on average (7 pure-copy-only clusters; the copy cases are not the cause). Verilator: 57.8 K instructions per clock for everything, no per-cluster state.

Function classes (instruction samples, `perf record -e instructions:u -c 50021`, PGO build with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`):
`dw<N>` 58.7 % (the cluster bodies are inlined into the walk by the profile), `dc<N>` 13.9 %, `u*_f` unit fast bodies 11.0 %, `cra` 5.2 %, `crun` 4.0 %,
`dc*_x` 2.7 %, everything else under 2 %.

**By instruction class inside `dw`+`dc` (72 % of all instructions):** `pcmpeqb` 15 %, `pmovmskb` 12-16 %, `pxor` 3-4 %, `movdqa`/`movdqu` 5-8 %,
`test` 9-13 %, `or` 10-11 %, register moves 9-10 %, `and`/`shl`/`shr`/`setne` about 10 %, loads 3-5 %, stores 4 %, push/pop+call+ret **1.3 %**. So the block compare of the
outputs (`track::diff`: two 16-byte loads, compare, `pmovmskb`, `xor 0xffff`, then a `test`/`setne`/`or` per mark flag) and the flag arithmetic are about a third of the cluster
instructions, 24-25 % of everything (about 48 instructions per run); the dirty tests (`dw`) and the frame are small; the unit bodies are the rest. Hot sites are flat:
609 distinct `pcmpeqb`/`pmovmskb` sites, none above 0.4 % of the samples. The store-forwarding stall of v9-chgreg (`movdqa` over two just-stored 8-byte words, then `pxor`)
shows as the hottest single instruction of `dw16`.

(The `line:column` -> source-region attribution of v9-dwshape does not work on the PGO build: branch folding merges the compare/mark tails of different clusters
and keeps one debug location, so regions came out wrong (`dirty_scan_go` showed 7.6 % of the samples, the function itself has 0.2 %). The instruction classes above do not depend on it.)

Calls of `run_dirty`: 4 per design clock (gdb count, 414 821 calls in 103 697 cycles) and each finds a dirty bit, but a cluster runs at most once per clock
(312 488 runs of the busiest clusters in 303 K clocks): three of the four calls run a handful of clusters.

Activity: 37 clusters run on 99 % of the clocks, 113 on 90 %, 408 on 50 %; they are 82 % of the cluster runs and 59-77 % of their runs change an output. Of 2 475 reader
edges 56 % go to clusters that run on at least half of the clocks (7 are back edges).

## 2. What was built

`crates/carc-codegen-native/src/dense.rs` (+ `stat.rs` hooks, test `dense_readers_are_marked_without_a_compare_and_equal_the_interpreter`, design `tests/sv/dense_chain.sv`):
a cluster that is a pure function of what it reads (`hot.rs`'s `safe`: plain comb units, no side effect, no array output, no output read before its last writer) and is *dense*
is marked by its **earlier writers on every run of the writer**, as a fixed `s.dm[w] |= constant` (the existing `fixed` marks), instead of by the compare flags. Running a pure cluster
whose inputs did not change recomputes the same outputs, compares equal and marks nothing, so the marks are a superset of the needed ones and the walk stays exact. A writer all of whose readers
are dense (nothing clocked, no `om`/`tg` watch) loses the snapshot and compare of its outputs altogether. Only forward edges (reader after the writer) are changed: a back edge would add a pass.
Off by default; `CARC_DENSE_PROFILE=<prefix>` (a `CARC_PROF_CL` profile of the same design and options), then `CARC_DENSE_MIN=<share>` selects dense readers (runs >= share of the
`ncl/20`-th busiest cluster, rank-normalised so that a short training run lines up with the workload) and/or `CARC_DENSE_CONE=<k>` selects writers by the cost model of section 3, experiment 4.
`CARC_DENSE_FORCE=1` makes every pure cluster dense (the test). Unit tests of the two choosers in `dense.rs`.

## 3. Experiments (EH1 dhry `+iterations=3000`, cycles G min of 3; base 24.25-24.50 G, 70.554 G instructions, 85-96 M branch misses)

| # | variant | clusters | cycles | instructions | verdict |
|---|---|---:|---:|---:|---|
| 1 | seeded: `run_dirty` sets the bits of the dense set when anything is dirty and the forward marks into them are dropped, dhry profile, rate >= 0.9 | 113 | **46.64 (+92 %)** | 143.6 G (+104 %) | negative: `run_dirty` is entered 4 times a clock, every call dirty, so the dense set ran 4 times a clock instead of once (1 249 970 runs against 312 488) |
| 2 | dense readers marked on every run of the writer (section 2), dhry profile, rate >= 0.9 / 0.6 / 0.3 | 113 / 322 / 539 | 23.64 (-2.5 %) / **22.9-23.0 (-5.4..-5.8 %)** / 23.81 (-1.8 %) | 67.46 / 68.50 / 73.54 G (-4.4 / -2.9 / +4.2 %) | the working case, branch misses 85 -> 66 M at 0.6; **needs a profile of the measured workload** |
| 3 | writer-side cost model, all readers pure and later, spurious runs of readers weighted by their busy share, dhry profile, k = 1 / 0.5 | 495 / 470 | 24.30 (-0.3 %) / 24.59 (+1.0 %) | +1.5 / +2.2 % | negative (cascades of spurious runs through chains of marking writers) |
| 4 | same with the cone sum over the marking readers, k = 0.25 | dhry profile 253 | 24.97 (+3.0 %) | +1.6 % | negative; with the `hello` profile (171 writers) **-2.7 %** (5 runs: 24.50 -> 23.84 G, instructions +2.3 %, branch misses 92 -> 63 M) but see 6 |
| 5 | the readers of 2 chosen from the `hello` profile (the harness protocol), rate >= 0.6 / 0.8 (absolute rate >= 0.3 / 0.15 of `hello`'s cycles: 310 / 596) | 307 / 109 (310 / 596) | 25.19 (+2.5 %) / 24.41 (+0.6 %) (25.57 +4.5 % / 25.18 +2.9 %) | +6.3 / +2.9 % | negative: `hello` is start-up, only 64-75 % of the clusters it picks are dense in dhry (the rest run on 10-30 % of the clocks) |
| 6 | **cross-workload**: EH1 cmark `+iterations=2` (base 18.15 G, 54.76 G instructions) with the dhry-trained set of 2 (rate >= 0.6) / the `hello`-trained cone k = 0.25 / `hello` readers 0.8 | 322 / 171 / 109 | 21.22 (**+16.9 %**) / 18.72 (+3.2 %) / 19.35 (+6.6 %) | +21 / +6.4 / +11.6 % | negative: the dense set of one workload is wrong for another |

Why a `hello` profile cannot work on EH1: hello runs 1 038 cycles, mostly reset and print; its busiest clusters run on 40-50 % of the cycles where dhry's run on 100 %; the share of cycles a cluster
runs in the profile is not a function of how often it runs in the measured test, and the cost of a wrong choice is a full run of the reader every time its writer runs (+16.9 % on cmark).
The changed share per run does line up (correlation 0.91, mean 0.51 / 0.51) but the cost model that uses it (experiments 3-4) loses on the matched profile too, because
the spurious runs cascade through chains of writers that all mark unconditionally.

## 4. What is left

* The dense set picked from a profile of the workload to be run (`CARC_DENSE_PROFILE` from a `CARC_PROF_CL` run of that workload; the opt-in works for hand-run builds) gains EH1 dhry 5-6 %. To make it default the
  build-time self-profile would need the stats run of v9-pgcl (`archive/lane/v9-pgcl`, `pgcl_stats`) with a training workload that is the measured one; with `hello` it is a loss.
* A profile-free reduction of the 48 instructions per run of the compare: v9-chgreg (register compare at the last store) and v9-dwsf (per-variable compare) measured neutral on cycles; the `pmovmskb` -> flag arithmetic
  is the part not tried here (a table of flag bytes from the compare vector, SSE2 baseline only: `ptest` needs SSE4.1).
* `run_dirty` is entered four times per clock on EH1 and three calls run almost nothing: a cheap test that skips the sweep of 17 words when only the clock-derived clusters are dirty would save little (the sweep is 3 % of the
  instructions) and is not tried.

## 5. Gates

`cargo fmt --all` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `cargo test --release -p carc-codegen-native --lib dense` 3 tests;
`CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 248 passed, 0 failed, 2 ignored (1 959 s), including the new
`dense_readers_are_marked_without_a_compare_and_equal_the_interpreter`. EH1 default `main.rs` of this branch is byte-identical to a215f5cf's.
