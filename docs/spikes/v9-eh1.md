# v9-eh1: VeeR-EH1 at the LRM default, where the instructions and cycles go, and what the dense round spends per trigger

Base e2ba8262 (= v9-chgst: integ/v79 + v9-e902 rules + one-plane four-state edge samples). EH1 asic dhry `+iterations=1500`, `--x-initial 0` / `--two-state` builds of the same carcilator,
the TRST-fixed testbench (`work3`) for ours, the stock two-state Vsim for Verilator. `instructions:u` is exact; cycles and branch misses are min of N interleaved runs on CPU 1 with other lanes
running (noisy); `perf record -c 1000003` on `+iterations=300`. stdout is identical (path of the `$finish` line aside) between base, new and Verilator in every build.

## 1. Attribution (base)

| EH1 asic dhry | LRM default | `--x-initial 0` | `--two-state` | Verilator |
|---|---:|---:|---:|---:|
| instructions | 71.389 G | 68.719 G | 47.426 G | 39.069 G |
| cycles (min of 11 / 3, noisy) | 27.62 G | 23.73 G | 15.31 G | 11.56 G |
| branch misses (min) | 68.1 M | 30.2 M | 20.9 M | 5.8 M |
| of instructions: `static_eval` (trigger sampling, groups, `fw`, dispatch) | 23.6 % | 26.1 % | 20.0 % | `eval_triggers_vec__act` 31.1 % |
| `crun*`/`ccm*` (clocked units) | 11.7 % | 12.4 % | 6.1 % | `eval_body__nba` 19.9 % (the NBA bodies) |
| `dw*` (dirty-word dispatch) | 24.5 % | 1.8 % | 3.7 % | |
| `dc*` fast (comb clusters) | 12.1 % | 38.3 % | 54.9 % | `nba_comb_*`/`nba_sequent_*` the rest |
| slow four-state `*_s` / `dc*_x` | 11.7 % | 1.5 % | 0 | |
| `u*_f` fast units | 7.0 % | 10.1 % | | |
| `rmv*` (round-moved checks) | 6.5 % | 7.1 % | 2.9 % | |
| runtime (kernel, `dirty_scan`, `xflip`) | 1.9 % | 2.2 % | 2.9 % | |

(`dw` and `dc` trade places between the default and `x0`/two-state because of inlining; `dw + dc + slow + u_f` is 55 % / 52 % / 59 %.)

Splitting the gap to Verilator (instructions): the four-state tax is default vs two-state, 71.4 -> 47.4 G (-34 %), of which `x0` vs two-state is 21.3 G (45 %: `static_eval` +8.4 G, `crun` +5.6 G, `u_f` +7 G, `rmv` +3.5 G; the
`dc` bodies cost the same 26 G in both) and default vs `x0` is 2.7 G (X present at run time: the slow paths, 7 G, against a fast path that is not inlined). The codegen gap is two-state vs Verilator: 47.4 vs 39.1 G, 1.21x. In
cycles the two-state build is 1.32x Verilator (noisy), the default 2.39x.

Where the cycles are not the instructions (`perf stat -e`, 500 iterations, default vs Verilator): IPC 2.5 vs 3.3; L1d load misses 139 M vs 3.7 M (38x; by class `rmv` 17 %, `static_eval` 17 %, `crun` 16 %, `dw` 16 %,
slow 12 %: diffuse, every class reads a few hundred scattered lines per round); L1i misses 17.8 M vs 31.1 M (ours is lower); branches 2.32 G vs 0.63 G; front-end stalls 1.71 G of 10.2 G cycles vs 0.37 G of 4.2 G.

### Branch misses (default, 300 iterations: 3 421 samples at one per 10 007)

By class: `crun/ccm` 32.2 %, `dw` 26.5 %, slow `_s`/`dc_x` 18.7 %, `dc` 8.5 %, `static_eval` 8.1 %, `u_f` 4.1 %, `xflip` 0.9 %. There is no hot site: the top 20 sites hold 4.7 % of the samples (the largest, one
`crun15` arm test, 0.7 %). The top sites are the bit tests of the dispatch words, `if s.cm[w] & fw & bit != 0 { .. }` in `crun12`, `crun15`, `crun11`, `crun6`, `crun1` and `if s.dm[w] & mask != 0 { .. }` in `dw0`/`dw1`
(`dw1` has five of the top 20), one in `static_eval` (an `xg` test), `xflip`, and `dc504`/`dc427`/`dc414`/`dc305` (the `xl(cx != 0)` slow-path entry). Which unit of a word runs is data, every test is a data-dependent branch.
Per branch-miss site no single guard or hint can win; v8-bpperf* measured the same.

### The dense round (what `static_eval` is)

880 triggers (all edges), 878 groups (861 dispatching through `fw`, 17 straight-line). Counters added by hand to a copy of the generated crate: 0.88 M rounds for 1500 iterations (one per half cycle), **73 triggers and
73 groups fire per round** (8 % of 880), no round fires nothing. Per round the base spends about 19 k instructions in `static_eval`: 880 samples at 12-14 instructions each (59 % of the function by address), 878 group flags
`g = tA | tB`, 861 `fw[w] |= (g as u64).wrapping_neg() & mask` statements and one 878-term `any` OR (41 %). The sample of one trigger in the base:
`movzbl qv; and 1; movzbl tp; testb qx; je; cmp; setne; and dfr; mov to stack; test dfr; jne; mov tp` (the `dfr`, `xie` terms and the `if !dfr` store are never taken in steady state).

## 2. Experiments

| # | change | EH1 instr | EH1 cycles (min 11) | E902 / EL2 instr | verdict |
|---|---|---:|---:|---|---|
| 0 | base | 71.389 G | 27.62 G | 34.080 / 30.177 G | |
| 1 | sparse round forced on (`CARC_SPARSE_MIN=1000`; 1758 triggers+groups, default needs 3000) | 64.301 G (-9.9 %) | 27.94 G (-1 %) | | negative: branch misses 71 -> 132 M (a `match` jump per fired trigger), cycles flat |
| 2 | by hand on the generated source: drop `dfr`/`xie` from every sample | 68.159 G (-4.5 %) | 25.76 G (-7 %) | | pointed at rule A |
| 3 | by hand on top of 2: trigger-keyed `fw` words, no group flags, no `any` chain | 66.622 G (-6.7 %) | 25.38 G (-8.6 %) | | pointed at rule B |
| 4 | **rules A + B in the generator** (default on) | **67.597 G (-5.3 %)** | **25.16 G (-8.9 %)** | 33.825 G (-0.75 %) / 30.130 G (-0.16 %) | **landed** |
| 5 | one-plane form of the `round_moved` checks (`rmv`, `xg` then one plane, like the sample) | 67.597 G (no change) | | | negative: LLVM already compiled the two-plane form to six instructions per source (`movzbl; add; or; and; cmp; jne` against `movzbl; and; testb; jne; cmp; jne`); reverted |
| 6 | `CARC_TG=1` (sample only marked sources) on this base | 68.181 G (+0.9 %) | 33.03 G (+30 %) | | negative: branch misses 63 -> 106 M, as documented in v8-codeq; stays off |

### Rule A: the dense round samples by the bare edge terms (`trigsplit`)

Each dense Pos/Neg sample carried `&& !dfr`, `|| xie` and `if !dfr { tp = c }` for the two kinds of round that are not steady state (`dfr`: the deferred time-0 evaluation, `xie`: the X -> 0 initial edge). They are mutually exclusive.
Now `if xl(dfr || xie) { general text } else { tN = edge terms; s.tpN = c }`: both branches assign the same `let tN;` locals, the general text is the old one verbatim. Exact for every round: the terms differ only
when `dfr || xie`. Eleven of the 14 instructions a sample used to cost remain (the reload of the state pointer from the stack and the spill of the flag are LLVM's, 880 live flags).
Generator: `stat.rs` (`trigsplit`, `slow_s`/`fast_s`/`alias_s`). Off: `CARC_NO_TRIGSPLIT=1` at generation time. Not engaged for the sparse and marked-source samplers or when `evalsplit` splits
the round (3000 groups+triggers).

### Rule B: dispatch words raised by trigger flags (`fwfuse`)

A dispatching group's flag only fed `fw[w] |= (g as u64).wrapping_neg() & mask` and the `any` test. The mask statements are now per flag token (the leader trigger of an alias, or the time-0 `cl` flag) with the union of the masks of every
group it belongs to (`t9` is in most of the 878 groups: one statement per word), emitted right after the sample, and `any` tests the used `fw` words OR the flags of the groups that do not dispatch (the group flags `let gN = ..` stay for the copy-in and the
straight-line groups; unused ones are dead code). A dispatching group with no mask bits keeps its flag in `any`. `fw` is now declared before the `any` test instead of at the start of `run`; all the flags were already final there, so the
dispatch order is unchanged. Off: `CARC_NO_FWFUSE=1`.

## 3. Measured against Verilator (EH1 asic dhry, min of 11 interleaved on CPU 1, noisy; Verilator re-measured in the same set)

| | base | now | Verilator | now / Verilator (base) |
|---|---:|---:|---:|---|
| LRM default: cycles | 27.621 G | 25.156 G | 11.563 G | **2.175x** (2.389x) |
| LRM default: instructions | 71.389 G | 67.597 G | 39.069 G | 1.73x (1.83x) |
| LRM default: branch misses | 68.1 M | 63.5 M | 5.8 M | |
| `--x-initial 0` (3 runs): cycles / instructions | 23.73 / 68.719 G | 20.52 / 63.226 G | | 1.77x cycles (2.05x) |
| `--two-state` (3 runs): cycles / instructions | 15.31 / 47.426 G | 13.85 / 43.413 G | | 1.20x cycles (1.32x), 1.11x instr (1.21x) |
| E902 cmark: instructions | 34.080 G | 33.825 G | 30.209 G | |
| EL2 dhry: instructions | 30.177 G | 30.130 G | 29.796 G | |

Not below 1.0x. The goal (< 1.0x at the default) is not reached by this lane; two-state EH1 is now 1.2x.

## 4. What is left (EH1)

* `static_eval` is still 19 % of the instructions (about 15 k per round): 880 samples at 11 instructions plus 880 mask statements at 3. Only 73 of 880 fire. Skipping the idle ones needs the writers' change
  information, which is exactly what the marked-source and sparse rounds use and what lost twice here (rows 1 and 6): a `match` jump per fired source (branch misses doubled) and, in `CARC_TG`, the marked variables leave the
  fused locals of their clusters (`blocked.extend(tg_bit.keys())`, not separately measured). A table-driven sampler for the 1-bit gated clocks (source offset, sample offset, group masks as data, one loop over the marked
  words, no per-source `match`) is the form that could remove ~10 G instructions without the jump per source; not attempted.
* `rmv*` is 6.5 % of the instructions and 17 % of the L1d misses: every round compares ~220 trigger sources the post-evaluation can move with their samples. Only the sources a unit that ran can have moved
  need it (commit by `ccm` arms); that is per-unit change information again.
* The comb dispatch (`dw`+`dc`+`_s`+`u_f`, 52-59 %) is cluster activity: 208 cluster runs per round, 52 % of them change nothing. The BHT write-port guard (v8-wake2 (c)) was not tried: it is hiperf's masking (72-87 %), asic masks 9 %.
* The slow four-state clusters (11.7 % of instructions, 18.7 % of branch misses at the default, 1.5 % at `x0`) are the persistent-X lane's.

## 5. Verification

* `tests/xspec.rs::dense_round_splits_the_general_sample_and_fuses_the_dispatch_words` (design `xtrigfast`, a clock walking 0, 1, X, Z through every table 9-2 transition): native equals the interpreter with
  `CARC_XB_CHECK=1`, in both forms; the generated source has `xl(dfr || xie)` and `] |= (t` fused words with the rules and neither with the off switches (red with them).
* stdout of E902, EL2 and EH1 equal to the base's (md5, path normalised).
* Builds: 1 carcilator binary (+5 incremental); generated crates (free): EH1 6 default + 1 x0 + 1 two-state + 3 experiments, E902 1, EL2 1.
