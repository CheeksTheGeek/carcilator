# v9-xsplit: a static hot/cold split inside the cluster functions

Base 9454911e (integ/v79 + xfoot huge text and `.carc_cold`). VeeR-EL2 `dhry +iterations=100`, TRST-fixed testbench (`v8-xlive/work2`), native, LRM default (four-state), free rebuilds of one generator output
with the flags of a real build (`rustflags_for`: EL2 splits into crates, so no unroll marker; relro partial + ext-tsp). Cycles are `cycles:u`, minimum of 8-15 interleaved runs on CPU 5 (noisy: only differences above
about 3 % mean anything), Verilator two-state re-measured in the same set. stdout md5 of every build equals the base's (`f72fc22a...`, `$finish` line excluded).

## Result

**Nothing lands; the generated code is byte-identical to the base in every mode (no generator or runtime change is committed).** Base: 4.5135 G instructions, 1.79-1.81 G min cycles = **1.14-1.157x** of Verilator two-state
(4.2475 G, 1.56-1.57 G). Static layout rules cannot reach 1.0x on this design: the premise (cold blocks sit between hot ones) is false for the base, and the real cause of the PGO win is taken branches whose common
outcome the compiler cannot know without counts.

| experiment (free rebuild of the same source) | instr | min cycles vs base | verdict |
|---|---:|---:|---|
| base | 4.5135 G | 1.000 (1.14-1.157x Verilator) | |
| `-C llvm-args=-hot-cold-split=true` (static `cold` attributes) | 4.5133 G | 1.82 vs 1.80 (noise); text +7 KB, no `.cold` function made | no effect: rustc's `cold_path` is a branch weight, not a call of a cold function, so HotColdSplitting finds no cold block without a profile summary |
| unit crates `n_c1..3` at `opt-level=s` / `z` (they are `opt-level=1` today) | 6.13 G (+36 %) | 1.85x | worse; text 10.88 / 11.44 MB against 11.07 |
| hint the epilogue's any-changed test `if rmN != 0 \|\| .. { marks }` as rare (`xl(..)`, or `cold_path()` inside) | 4.556 G (+0.9 %) | 1.043 (4.6 % more cycles; branch misses 4.5 -> 5.8 M) | worse |
| same test hinted as common (`xh(..)`) | 4.565 G (+1.1 %) | 1.043 | worse |
| `xl(..)` inside `dcN_x` (X is present there by construction) turned neutral | 4.5125 G | 0.990 (noise) | neutral; as `xh(..)`: 0.997 and branch misses 7.2 M |
| rustc PGO with the profile of the same run (the oracle, opt-in) | 4.4101 G (-2.3 %) | **0.875** (1.5705 G = 0.998x Verilator in the same set) | what a static rule would have to reproduce |

Three negative experiments (the first three rows after the base) plus two neutral ones: handed back per the lane rule.

## What was measured (tools in `tools/bench/lbr/`)

AMD Zen 4 has LBR v2: `perf record -j any,u -e cycles:u -c 40000` with `CARC_NO_HUGE_TEXT=1` (run time; otherwise the remap hides the text) gives 16 taken branches per sample, i.e. the
**executed byte ranges** of the text exactly (sampling the instruction pointer saturates at 26 k samples/s and misses most lines). With a line-tables build (`-C debuginfo=line-tables-only`, same code)
`llvm-symbolizer --inlines` maps every executed instruction and every taken branch to its inlined construct (`kinds.py` is the classifier of v9-xdcx weighted by bytes or by taken branches).

1. **The hot lines are already dense.** Executed text of the base: 885 KB (Verilator two-state: 208 KB; lines touched 1117 KB against 250 KB). In `dwN` (the dirty walk with the clusters inlined, 1.12 MB of text)
   365 KB are executed, in 411 KB of touched lines: density 0.89 (0.96 under PGO); the cold arms (the X guard's failing side, the epilogue clears, the slow-sequence calls) are already laid out at the tails of the
   `dw` functions by the `xl` hints + ext-tsp. Of the instruction bytes inside the lines with at least 64 hits in `dw`/`dc`, 91 % were executed and only 36 KB (9 %) never were (marks 15 KB, glue 9 KB, walk 5 KB, clears 3 KB).
   Outlining the clears (item 1 of the brief) would shrink `dw` text, not the hot lines: the clears are `if xbc(..) { xflip(..); ..}`, one cold call each, and 5 KB of executed bytes.
2. **Executed bytes of `dw`+`dc` (446 KB) by construct:** units' fast work and glue 262 KB (59 %), epilogue marks 71 KB (16 %), dirty walk 41 KB (9 %), guard 31 KB (7 %), output snapshot + diff 29 KB (6.5 %),
   clears 5 KB. Slow path: `dcN_x` 142 KB, `uN_N_s` 170 KB (1234 distinct `_s` functions are touched; frequency-weighted, lines with 64+ hits: 604 KB in all, `dw` 335 KB). Nothing is above 16 %, as v9-xdcx found.
3. **What PGO changes is not the byte count but the taken branches.** Base -> PGO per 1000 instructions: taken branches 39.1 -> 18.6 (Verilator 79), decoder redirects 0.65 -> 0.20, `ic_cache_fill_sys` 4.91 -> 1.81
   (Verilator 0.02), `ic_cache_fill_l2` 82.6 -> 72.7, mispredicts 0.99 -> 0.64, instructions only -2.3 %, IPC 2.49 -> 2.79, front-end bound slots 43.4 -> 39.5 %. Executed bytes are equal (878 against 885 KB).
   Where the 176 M taken branches of the base go (LBR share x total, base -> PGO): epilogue any-changed test of `dw` 18.6 M -> 4.2 M, `dcN_x` conditional/back jumps 19 M -> about 3 M, `dw` unit glue 12.5 -> 5.4 M,
   clocked group runners 6.7 -> about 2 M; the dirty walk's per-bit test (14 % of the taken branches, about 25 M) is unchanged by PGO.
4. **Why the two hint experiments lose.** The any-changed branch is taken (marks skipped) 2.5x as often as not in PGO's profile, so "rare marks" is the right direction, but both `xl(..)` and `xh(..)` on it cost +4.5 %
   (+42 M instructions, +1.3 M branch misses): turning `a || b` into a hinted value or moving the marks block out of line changes how LLVM merges the condition with the neighbours' branches and the cluster's register
   allocation. A per-construct static rule would need the layout (not the weights) to be chosen per cluster; with 50/50 weights ext-tsp already picks a good one for the common-skip case it cannot see.

## What is left

* The remaining lever is the one the user excluded (a profile). With it the base reaches 0.998x here (0.875 of its own cycles).
* A static candidate not tried (needs generator work, the 3-experiment budget is spent): restructure the *marks* so that no conditional exists in the common path (store the flags as one word, `dm[w] |= table_mask(f)`,
  unconditionally); 18.6 M taken branches (10 % of all) and 71 KB of executed bytes are in the any-changed test and its marks. v9-xdcx's "branch-free marks" variant was neutral at 12 steps; this one removes the
  test rather than the branch inside it.
* The dirty walk's per-bit test is 25 M taken branches (14 %), untouched by PGO; a find-first-set loop over `dm` words (one taken branch per dirty cluster, none per clean one) is the static form; the dispatch
  (indirect jump per dirty cluster) must be cheaper than the 64-way bit test: v8-xlayout measured table dispatch neutral.

## Verification

No generator, runtime or test change is committed: the generated crate of EL2 default, x0, `--two-state` and E902 is the base's by construction, so the acceptance gates (reducers in `tests/xspec.rs`, fmt, clippy,
`CARC_XB_CHECK=1`, crate tests) were **not run** (nothing to gate). Builds: 1 carcilator binary build, 0 harness builds, 17 free rebuilds of the EL2 crate (about 1.5 min each at 4 jobs; the crate build cost of the
base is unchanged). Scratch under `/mnt/ssd/carc-lanes/v9-xsplit` (generator output `gen/defbase`, scripts, `runs/*` raw cycle tables).
