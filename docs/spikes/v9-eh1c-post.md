# v9-eh1c (post pass census): why static cluster merging does not pay on EH1 dhry, and struct-view copy forwarding (neutral, opt-in)

(The earlier `v9-eh1c.md` is another lane of the same name, gate big mode. This one: branch `lane/v9-eh1c2` from df6dd13f.) CPUs 8-9,24-25, measured on CPU 9
(25 idle), `perf stat` min/3 interleaved, harness build (`tools/bench/rtlmeter_carc.py VeeR-EH1:default`, `self-profile:` line "instrumented build 112s, training 0.1s
(4 profile file(s))" = trained on `hello`), stdout md5 identical to Verilator's in every row. EH1 dhry `+iterations=300`; 100 iterations = 43 986 design clocks.

## 1. Census (EH1 dhry, `CARC_PROF_CL` counts + new `CARC_CL_GRAPH=<file>` static dump, cluster = one `dc<N>`)

* Ours 7.786 G instr / 2.69-2.77 G cycles (IPC 2.87); Verilator 6.072 G / 2.09-2.17 G (IPC 2.90): cycles ratio 1.28 = instruction ratio 1.28 (59.0 K vs 46.0 K per clock). Branch
  misses 9.7 M vs 1.4 M (about 7 % of our cycles).
* 1083 clusters, 10 666 steps; 384.5 cluster runs per clock (16.91 M runs / 43 986 clocks), 58.7 % of runs change an output, 2.2 % take the X slow branch.
* **Runs are not tiny.** Run-weighted mean 10.3 steps, 5.7 KB of generated source, 5.6 output variables per run. Only 15 clusters (< 1.2 KB) are "tiny" and they run 0.5 times per
  clock. Run share by steps: 1-4 steps 94 runs/clk, 5-6 87, 7-8 61, 9-12 27, 13-16 23, 17-24 92. The fixed cost (dirty test, snapshot, compare, marks) is about 30-48 of the
  ~120 instructions of a run (v9-dense's instruction-class split agrees), never dominant.
* Dirtiness: 37 clusters run on 99 % of clocks, 96 on >= 90 % (89.5 runs/clk); 35 of those change an output on every run (pipeline-register copies and clock-class logic).
  41 % of runs (and 41 % of cost x runs) change nothing: the waste is flat (top 30 clusters = 13 % of it).
* Static shapes behind the post pass: 266 clusters read no comb output (only state: woken by clocked writes, 49 runs/clk); 232 have no comb reader (feed clocked units / watchers
  through `cm`; 70 runs/clk, 18 %); 259 have exactly one reader cluster. Identical read-set families (6 + 6 + 8 clusters writing different bit slices of one wide variable, e.g.
  v1918 with 64 reader clusters, 762-767 / 775-780 / 921-928) are 9 % of runs, but each member changes its output on only 3-30 % of runs.
* **Pure chains A -> B (B reads only A, A is read only by B): 0 in the design.** Single-reader clusters exist, but their reader also reads other clusters.

## 2. Why "statically merge clusters" loses (arithmetic from the census)

Merging A into B removes A's compare and marks (about 30-48 instructions) and B's dirty test, but B's steps then run whenever A runs, including the 41 % of A's runs that
change nothing (A's output-change rate is 59 % on average, 3-30 % in the identical-read-set families): about 0.41 x 120 = 50 instructions of spurious B work against 35-50
saved. Neutral at best on average, a loss for the low-change families, a win only where A changes on ~every run (35 clusters, and those are profile facts, v9-dense's result).
The mincut segmentation (v9-mincut) already optimises this trade with a model. Nothing profile-free is left here; not implemented.

## 3. Experiment: forward copies across a struct view (opt in, no gain)

The fwd pass (`carc-schedule/src/fwd.rs`) rejected 190 copies of equal width whose type ids differ only by the packed-struct view (`e4d <- e4ff.dout`, `i1_e4c <- i1_e4c_ff.dout`: the
VeeR decode pipeline) and every copy over 64 bits (`CARC_FWD_WIDE`). `CARC_VIEWFWD=1` now accepts two `Type::Bits` of one width/signedness/state count (and the identity
`Cast` of such a copy); with `CARC_FWD_WIDE=1` as well the pass forwards about 75 more copies on EH1 (359 vs 211 `fwd:` log lines, `CARC_FWD_LOG=all`).

| EH1 dhry 300 | instr G | cycles G min of 3 |
|---|---:|---:|
| base | 7.7860 | 2.694 / 2.690 (two sets) |
| view only | 7.8035 | 2.696 |
| wide only | 7.7860 (identical code) | 2.719 |
| view + wide (two builds of the same code) | 7.7892 | 2.648 and 2.719 |

Instructions do not move (+0.04 %); the -3.4 % of one build is the build-to-build noise of the self-profiled builds (the identical second build measured +1.0 %). Verdict:
negative; both switches stay opt in (default generated code is byte-identical to df6dd13f; `tests/fwd.rs::copies_across_a_struct_view_...` checks native = interpreter with
and without `CARC_VIEWFWD`; its unit-count control did not fire on the small design, whose copy units are not candidates, so it asserts equality only).

Other finding, not acted on: `u0_8751_f` (one unit of cluster 541, a 31-iteration loop over a 992-bit table with four-state `xbc` store tests) is 5.6 % of all instructions and the
largest single function; a loop-invariant hoist of the X-bitmap tests is the one lever of that size, outside the post-pass machinery.

## 4. Not run
The other-design pairs (EL2, E902, Servant, BlackParrot) and cmark: the EH1 dhry gate failed, so they were not built. `CARC_XB_CHECK=1` xspec not run: default output unchanged.
