# v9-dwshape: the code shape of the dirty walk's clusters (BlackParrot 1x1 cmark): census, and why no shape rule pays

Base d1e7fef8 (main + v9-bphot: size rule 56 MB, BlackParrot on the shared bodies). BlackParrot 1x1 cmark `+init_mem=prog.mem +iterations=1`, LRM default (four-state), the harness command line
(`tools/bench/v9hot/gen.py BP`). Cycles `cycles:u`, **min / median of 11 interleaved runs on CPU 5** (21 idle), Verilator 5.053 in the same set; instructions exact. CPUs 4-7,20-23.
Scratch `/mnt/ssd/carc-lanes/v9-dwshape` (deleted at hand-back). **Result: three experiments, all negative (+1.7 .. +2.0 % cycles); nothing changes by default.** The census below is the deliverable.

## 1. Method (new tool `tools/bench/v9hot/dwcensus.py`, `CARC_PROF_CL` extended)

* A `CARC_NO_DC_INLINE=1` build (the `dc<N>` clusters are symbols) with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`. `ss.c` single-steps 2 windows of 8 M instructions (58 simulated cycles each, from 6 s in).
  `llvm-symbolizer` maps every executed instruction to (line, column) of the generated `main.rs`; the column is an offset into the one-line cluster text, so every executed byte and instruction is
  attributed to a region of the cluster source: **prologue** (block snapshots `rb`/`o` and flag inits), **guard** (`if xl(cx[..] != 0) { dc<N>_x }` test), **body** (the fused unit bodies up to the last `break 'u<N>;`),
  **xepi** (X-present bookkeeping after the body: `xbc` clears, `bail`), **chg** (`let rm = diff(&rb, &snap(..))`, scalar `!=` output compares), **marks** (`s.dm[..] |= (f as u64) << b`, `s.cm`/`s.um` ORs), **unk** (no source location: the frame, callee-saved pushes/pops).
* `CARC_PROF_CL=<prefix>` (generation time) now also counts the entries of every `dc<N>_x`: `<prefix>.counts` has a third column (slow runs). Run counts: runs, runs with a changed output, slow runs per cluster over the whole run.
* Outputs (`census.tsv`: one row per cluster: symbol bytes of `dc`/`dc_x`, calls and slow calls per window, runs / changed / slow of the whole run, source bytes per region, executed bytes per region), plus the hottest source lines.

## 2. Census

Whole run (cmark 1): **183.1 M cluster runs** over 1 588 of the 1 620 clusters; **64.5 % of the runs change an output** (118.1 M), **10.5 % take the slow sequence** (19.2 M, in 1 299 clusters). 318 clusters
take it in at least 90 % of their runs (13.5 M slow runs = 70 % of all; their `dc_x` text is 750 KB), 828 clusters in under 10 % (0.8 M runs, 2.5 MB of `dc_x` text that is almost never executed).
Per window (8 M instructions): 20 203 `dc` calls (504 distinct clusters), 2 121 `dc_x` calls (128 clusters).

Executed code per window, class level (`fpx.py`, noinl build, total 761 KB / 957 KB of lines):

| class | exec KB | lines KB | functions | % dyn instr |
|---|---:|---:|---:|---:|
| `dc<N>` (504 clusters) | 314.1 | 364.2 | 504 | 39.1 |
| `dc<N>_x` | 147.2 | 196.3 | 128 | 5.6 |
| `crun<N>` | 70.0 | 99.1 | 14 | 6.2 |
| `u_s`, `shs`, `_f`, `cra`, other | 230 | | | |

`dc<N>` by region of the source (504 executed clusters, executed bytes per window and dynamic instructions per window; per call = per cluster run):

| region | exec KB | share of exec | B / cluster | dyn instr (K/window) | share of dyn | instr / call | source KB (all 504) |
|---|---:|---:|---:|---:|---:|---:|---:|
| prologue | 9.9 | 3 % | 20 | 113 | 3.7 % | 5.6 | 115 |
| guard | 14.8 | 5 % | 30 | 121 | 3.9 % | 6.0 | 91 |
| **body** (fused unit bodies) | **183.7** | 58 % | 373 | 1 856 | **60.4 %** | 91.9 | 1 992 |
| xepi | 31.1 | 10 % | 63 | 249 | 8.1 % | 12.3 | 174 |
| chg | 26.8 | 9 % | 54 | 248 | 8.1 % | 12.3 | 141 |
| marks | 26.7 | 9 % | 54 | 214 | 7.0 % | 10.6 | 57 |
| unk (frame) | 21.2 | 7 % | 43 | 272 | 8.8 % | 13.4 | |

Everything but the body is 37 % of the executed bytes (172 B + 20 B prologue per cluster) and 31 % of the dynamic instructions of `dc` (12 % of all instructions). For clusters under 300 executed bytes
(129 of 504) the fixed part is 70 % (131 B each), above 1 200 B (61 clusters) 35 %. Median executed cluster 455 B, symbol 763 B (executed bytes are 52 % of the symbol bytes: the rest is the cold tails
and the not-taken arms). Body: 28.6 executed bytes per unit step, 34 per store statement; 12 steps (median) and 8 stores per cluster. `dc` classes up to digits: 452 distinct among the 504 executed (7 %
copies, 23 KB), `dc_x` 100 of 128 (19 % of the symbol bytes, but they differ in the unit functions called, so sharing would need indirect calls).

**The body is flat.** The hottest source lines (digit-normalised) are `{ w_put(&mut s.g.qv, N, off, 64, v) }` (26 KB / 1.06 M dyn: one move per constant-offset 64-bit chunk; compiled to a plain store),
`w_get` 0.55 M, scalar stores 0.54 M, field inserts 0.47 M; no raw line above 0.45 % of the window's instructions (the 4097-bit `w_ashr`/`w_shr` selects of the register file are 0.74 % together).
The compiled fixed parts are tight (dc2: 158 bytes in all; the epilogue of a one-block cluster is `pxor/por/pcmpeqb/pmovmskb/xor/setne/shl/or [dm]`, 9 instructions).

**`dc_x`**: 147 KB executed for 5.6 % of the instructions. 100 KB of it is call sites: 22.5 k unit calls per window (`u<d>_<n>(s)` 39 KB, `_qn` 17.6, `_f` 17.1, `_qc` 15.8, `_qx` 11.9; 5 bytes each),
the rest the unknown-plane snapshots and compares (`xld`/`xne` 13 KB) and the change compares. The unit calls are distinct functions per cluster, so there is no shape to share.

**`crun`** (14 functions, 70 KB executed, 6.2 % of instructions): 7 700 `match b` dispatches per window (1 per 1 000 instructions: bphot's 1.1 mispredicts per 1 000 instructions are essentially every one of them),
~35-60 instructions per arm firing; the cost (12 of ~85 cycle-units in bphot) is the arm code streaming from L2/L3 (IPC 0.4 inside `crun`), not the dispatch: removing every `match` mispredict would be at most 2-3 % of the cycles (7.7 k x ~20 cycles of 5.7 M).
The bit-test form is the measured loser (v9-bp2s: +5.5 % cycles).

## 3. What would a shape rule save (bounds from the table)

* fanout marks as a const table + shared loop: marks are 10.6 instructions and 54 B per cluster, already one OR per word (`s.dm[w] |= (f as u64) << b`); a table loop is more instructions and a loop branch per cluster, to save at best the 27 KB (3.5 % of the footprint). Not built.
* shared out-of-line X tail: xepi is 63 B per cluster, a test of one counter on the common path plus `xbc` sites that are different per cluster (variable ids); the shared part (the `dc<N>_x` call and the flag merges) is under 20 B. Not built.
* change detection: 54 B / 12 instructions, vector compares already (`track::diff`). `ptest` would need SSE4.1 (baseline ISA).
* removing the whole non-body part of every cluster is bounded by 12 % of the instructions and 109 KB (14 %) of the executed footprint, and nothing can remove it: it is the work of the cluster contract (snapshot, guard, change test, marks).
  v9-xsplit measured the layout of the same code with PGO: 91 % of the bytes in the hot lines are executed, only 9 % never.

## 4. Experiments (11 interleaved runs, BlackParrot cmark 1, `m/<variant>/BP`, md5 of stdout equal in every row)

| variant | cycles G min / med | instr G | / Verilator (min / med) | verdict |
|---|---|---:|---|---|
| Verilator | 13.717 / 14.020 | 40.586 | 1 | |
| **base (d1e7fef8)** | **41.958 / 42.252** | 71.632 | 3.059x / 3.014x | |
| `CARC_CRUN_OUTLINE_BYTES=0` (every clocked arm its own function, `crun` = dispatch + calls) | 42.730 / 43.058 | 72.924 | 3.115x / 3.071x | **+1.8 % / +1.9 %**: negative (a call and a 128-byte-aligned entry per arm) |
| `CARC_DC_INLINE_MAX=6000` (clusters over 6 KB of source stay calls) | 42.682 / 42.861 | 71.632 | 3.112x / 3.057x | **+1.7 % / +1.4 %**: negative (instructions identical: layout only) |
| `CARC_NO_DC_INLINE=1` (no cluster inlined) | 42.815 / 43.285 | 72.130 | 3.121x / 3.087x | **+2.0 % / +2.4 %**: negative (the inlining still pays at 62.9 MB with the shared bodies) |

Three negative experiments: handed back as the brief says. No default changes: the generated code of every design is byte-identical to d1e7fef8 (`CARC_PROF_CL` is the only thing the commit touches, a measurement-only counter).
The per-change table of item 3 (C906, EH1, EL2, E902, EH2 against Verilator) has no rows: nothing changed for them to measure.

## 5. What is left

BlackParrot stays at 3.06x Verilator's cycles, 1.77x its instructions. The dirty walk's clusters are 58 % useful body at 28 bytes per unit step and a fixed 172 bytes per cluster that is already minimal code;
the executed footprint (761 KB, 957 KB of lines) is the sum of 504 `dc` + 128 `dc_x` + 14 `crun` + arms + unit bodies, flat (no line above 0.5 % of the instructions) and unique (7 % copies). What the data points at instead:

* **cluster granularity** (`CARC_CLUSTER`, 12 steps at the four-state default): a cluster costs 192 B of fixed executed code plus a walk test; 129 of the 504 executed clusters are under 300 B with a 70 % fixed share. Not tried here (the brief
  asks for rules that keep the cluster order and the cluster set; v9-front's `CARC_CLUSTER=64` was +10 % instructions); 16-24 is the untested range for this design.
* **persistent-X clusters** (318 clusters at >= 90 % slow runs, 70 % of the slow runs; 128 `dc_x` executed per window = 19 % of the footprint for 5.6 % of the instructions): the register-file and one-hot wires v9-xfield measured; a
  cheaper slow sequence (only the units whose inputs changed) is the `CARC_UMARK` item on the do-not-repeat list.
* 35 % of the cluster runs change nothing (65 M of 183 M): dirty-walk precision, a schedule question, not a code-shape one.
