# v8-codesz: shrink the code that is ever executed (BlackParrot, Vortex)

Lane v8-codesz, 2026-11-10, branch `lane/v8-codesz` from `lane/v8-front` 80f0d54f (two-state default). CPUs 16-23 (SMT siblings of busy
CPUs 0-7: every A/B is on counts, cycles are min of interleaved runs), everything under `/mnt/ssd/carc-lanes/v8-codesz`. Tools (copied into
`tools/census/`): `acct.py` (LBR -> per-byte execution estimate), `a2l.py` (executed bytes -> inline chain + line:column with
`llvm-symbolizer`), `a4.py` (origin classes), `a6.py` (unit templates), `units.py` (repeated units per cluster).

## 1. Accounting of the executed code by origin (BlackParrot 1x1, dhrystone 1000 iterations, base 80f0d54f)

### 1.1 Method

* One BlackParrot build of the base with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` (debug info does not change the text: same 5 927 344
  byte `.text`, same instruction count 32.96 G as the v8-front final, 32.94 G). `perf record -j any,u -e ex_ret_brn_tkn:u -c 10007` (same LBR
  method as v8-front section 1.1): 119 996 samples, 1.05 MB of executed bytes (v8-front: 1.2 MB by cache lines; bytes are the tighter measure).
  Rates are normalised to the entries of `crun1` (once per simulated cycle).
* Every executed byte at a 16-byte stride (65 722 of them) goes through `llvm-symbolizer --inlines`: innermost source line and column, and
  the chain of inlined functions. The generated `main.rs` of the build (kept in the workspace) gives the text of the line; the class comes
  from the text of that line (and, for the long cluster-tail lines, from the column inside the line), from the enclosing function and
  from whether the line sits in a cluster step ("unit") whose shape occurs at least 4 times in the same cluster (`units.py`).
* "rate <= 0.5" = the byte is executed in at most half of the simulated cycles (79 % of the executed bytes).

### 1.2 Result: executed bytes by what generated them

| origin (class) | executed bytes | share | share of rate <= 0.5 | what it is |
|---|---:|---:|---:|---|
| change detection, wake masks | 116 880 | 11.1 % | 12.2 % | the tail of every cluster: `let cI = (fI as u64).wrapping_neg(); s.dm[w] \|= (cA & M) \| (cB & M2) ..` (one `movabs` + and + or per (reader set, dirty word) pair; 10 147 pairs in 1 793 tails, 7 213 of them in the 390 tails with 8 or more) |
| change detection, snapshot / diff / reader flags | 126 448 | 12.0 % | 11.8 % | `let rb = snap(..)` at entry (1 061 blocks of 16 B, 150 of 32, 66 of 48, 108 of 64), SSE `diff` and `f |= rm & M != 0` at the end; `ne_range` compares of wide outputs (1 424 sites) |
| packed-field insert | 150 128 | 14.3 % | 15.2 % | `s.gN.vM = (s.gN.vM & !MASK) \| ((x as uK) << n)`: one read-modify-write per field of a packed struct / per bit of a vector (`movabs` mask, and, shl, or, store) |
| wide-op helper bodies | 109 344 | 10.4 % | 10.1 % | inlined `w_get` / `w_put` / `w_sel` / shift helpers (`let nw = (cur & !win) \| ..`, `dst[q+1]` tests) |
| dirty-word dispatch / marks | 63 264 | 6.0 % | 6.4 % | `dw` functions (`if s.dm[w] & bit != 0 { s.dm[w] &= !bit; dcN(s, k) }`) and the marks of `ccm` arms |
| dynamic index / bit select | 57 936 | 5.5 % | 6.5 % | `match Some(i as i64).and_then(\|i\| { i.checked_sub(..)?.checked_mul(..)?; (0..N).contains(&d).then_some(d) }) { Some(p) => arr[p as usize], None => 0 }` (the checked chain, then the array bounds check again) |
| control flow of case / if chains | 42 640 | 4.1 % | 4.3 % | `if v != 0 { break 'l } else { break 'l }`, `casez` compare chains |
| plain load / store / copy | 87 792 | 8.3 % | 7.9 % | `let v: u8 = s.gN.vM;`, `s.gN.vM = v;` |
| other ALU / expressions | 213 792 | 20.3 % | 17.9 % | the work itself (and/or/shift/compare, u128 concatenations) |
| no line info | 43 696 | 4.2 % | 4.3 % | prologue / epilogue (6 pushes, `sub rsp`, 6 pops), jump tables |
| runtime, std generics (copy / compare), cluster headers | 25 440 | 2.4 % | 2.5 % | inlined `track.rs`, `ptr::copy`, `kernel.rs` |

By the brief's origins:

| origin | executed bytes | share | note |
|---|---:|---:|---|
| unrolled loops by LLVM (v8-unroll) | about 3 000 | 0.3 % | `for i in N..N { r[i] = .. }` of the wide helpers: the unroll threshold is not where the bytes are |
| per-element code that Verilator keeps as a loop or as word operations | 123 696 (units whose shape repeats >= 4x in a cluster) + part of the rest | 11.8 % | the front end gives every iteration / every bit of a generate loop or a struct unpack its own step: 20 130 steps of the shape `w_get(&v, W, K, 1)` + insert into a bit of a scalar (7.0 % of the executed bytes, 3 B each on average because most never run, about 500 KB of text), 6 537 of `(x != 0)` into one bit |
| inlined function / task bodies at several call sites | 79 600 (inlined `u0_N`) | 7.6 % | none of the 55 `u0` functions is inlined into more than one cluster: no duplication to remove |
| wide-value ops expanded inline | 109 344 | 10.4 % | wide-op helper bodies above |
| per-variable change compares and snapshots, wake masks | 243 328 | 23.1 % | the two change-detection rows: this is code Verilator does not have at all for combinational logic |
| bounds / X / assert checks | within 5.5 % (dynamic index) | | no X checks in two-state; the redundant array bounds check after the checked arithmetic is 2 of about 12 instructions of a step |
| cluster fusion (fused copies of the same expression) | not separable | | `plain load / store / copy` 8.3 % is the upper bound |
| monomorphised runtime generics | 6 096 + 6 000 | 1.1 % | negligible |

Shape of the largest rarely-run clusters (the executed bytes of one cluster are at most 7.8 KB, 1 655 clusters in all: the 1.2 MB is
a long tail, not a few big functions): `dc872` (7.8 KB, 0.002 entries per cycle) is a chain of one-bit steps; `dc570` and `dc183` (4.6-4.7 KB,
entries 0.015 per cycle) are bit gathers out of a 512-bit vector (`w_get(&v, 512, 384, 1)`, `w_get(&v, 512, 256, 1)`, .. each its own step with its own
insert into a 4-bit local / field); `dc1025` (3.9 KB) is 64 steps of the same byte select (`arr[511 - idx]`, a mux of two bytes, an insert into a u64).

### 1.3 What Verilator emits for the same RTL

Names of the three largest rarely-run clusters (`CARC_CELL_NAMES`): `dc570` = `core_coh_socket.routers[2].router.out_ch[1].data_mux` (`data_masked`, 512 bits, gathered
into `reduce[0].gather`, 4 bits), `dc183` = the same in `io_coh_socket.routers[1]`, `dc1025` = `dcache.d[3].data_mem` byte select of 8 x 64-bit data words out of the
512-entry bank memories. Verilator keeps no variable for `reduce[..].gather` or `data_mem.data_o` (V3Gate inlines them: 0 references in `Vsim___024root*.cpp`); it keeps
`data_masked` and consumes it as word expressions, e.g. `__Vdfg_Regularize_94978 = 0x7f & (data_masked[0][0U] | data_masked[1][0U])` (one OR of two words for the whole
reduction). The same applies to the D-cache pipeline struct unpack (`dcache.ld_data_tv_n[i] = (src[i+5] << 14) | (src[i+4] >> 18)`, `Vsim___024root__0.cpp` lines 2380-2412): 16-24 word
statements, one shift/or per 32-bit word, no per-field step. Verilator also has no change flags for combinational logic (it evaluates everything every cycle, which is why all its
lines have rate 1). We emit for the same logic one step per bit or field (a byte load of the source, an insert, a store) and then the snapshot compare and wake masks at the end of
the cluster. I did not find a Verilator statement-for-statement counterpart of `dc1025` (its inlined form is not named); the claim is limited to the two router clusters and the
D-cache unpack above.

### 1.4 What the accounting says to do

1. The two change-detection rows are a quarter of the executed bytes and exist only because of event-driven evaluation: the wake masks are the cheapest to
   turn into data (a table read only for the flags that are set); the snapshot/diff blocks are small (1 061 of the 1 385 blocks are one 16-byte chunk).
2. The packed-field inserts and the dynamic-index chains are the cheapest to shrink in the emitter (one store per variable instead of one per field; one range test).
3. Per-bit / per-field steps (12-20 %) need a merge of adjacent steps into word operations, which is a front-end rewrite (a gather/scatter generalisation of `bitfold`).

## 2. What changed

| commit | change | switch |
|---|---|---|
| 81486683 | `setb` (variable-offset bit/part write into a 65..128-bit vector) had no in-range path: a loop of `w` single-bit steps, which LLVM (unroll threshold 1000) fully unrolled: Vortex has 31 sites, e.g. a 31-bit window at a variable offset of a 124-bit register = about 460 instructions per site, in the hot path (3.6 % of Vortex's executed instruction bytes, 5.8 % of its executed code bytes). Now a window inside the vector is one masked insert (as `setb64` already was); the bit-by-bit loops of `selb`, `setb`, `selb64`, `setb64` are out-of-line `#[cold] #[inline(never)]` functions (`*_slow`). | none (prelude text) |

Test (`crates/carc-codegen-native/tests/codesz.rs`): `wide_variable_offset_writes_are_word_operations`: a 124-bit, a 100-bit and two 128-bit registers written and read at variable
offsets (31, 1, 40, 128-bit windows; inside, across either end, outside), native equals the interpreter, the source has the in-range path and the out-of-line slow function and calls `setb(`/`selb(` at least 4 times.

Tried and dropped (measured or ruled out on a reducer, not kept):

* single-limb fast path for `w_get`/`w_put` windows of <= 64 bits at a variable offset (Vortex `crun0` is 12.6 % of cycles and a third of its instruction bytes are `w_put`/`w_get` bodies): Vortex build c2
  has the same instruction count as c1 (1.293e11) and cycles inside the noise (min 56.35 vs 56.58 G): reverted (3681f3c0).
* checked-arithmetic index chain (`checked_sub/checked_mul/contains`, 5.5 % of executed bytes): on a reducer (`exp/`: 8 byte-selects into one u64) the three forms (old chain, plain range test,
  `get_unchecked`) all compile to 737 bytes: LLVM already folds the chain.
* accumulate packed-field inserts in a local (zero-initialised, no masks): 792 bytes against 737 for the per-field read-modify-write; byte-aligned inserts are 0.3 % of the inserts (most
  are single-bit gathers); merged single-expression bit gather: 154 against 152 bytes (LLVM already merges the stores when nothing aliases).
* wake masks as a table walked by a shared helper (390 tails with >= 8 reader-set pairs hold 7 213 of 10 147 pairs, about 8 % of the executed bytes): not built: a loop over the set flags adds
  data-dependent taken branches (the BlackParrot run has 3 650 taken branches per simulated cycle; v8-front's `opt-level=s` row shows what +67 % taken branches cost), the expected fill saving (about 1 %
  of cycles) does not pay for it.
* out-of-line `diff` for the 324 snapshot blocks of 32-64 bytes: about 20 KB of 5.9 MB, not worth a build.
* hot-first function order, `opt-level=s`, sharing equal bodies: refuted by v8-front.

## 3. Measurements

Pinned to CPU 17 (SMT sibling of a busy CPU), interleaved runs, `perf stat` user mode, min / median. BlackParrot dhry 1000 iterations (5 runs), Vortex:mini sgemm +iterations=2 (5 runs), VeeR-EL2 dhry
(5), OpenTitan hello (7). Base = 80f0d54f built here (BlackParrot, Vortex); VeeR-EL2 and OpenTitan have one build each (cap), so their "before" is the v8-front final (same code as 80f0d54f), measured
by v8-front on another day: compare ratios to Verilator, not absolute cycles. Final = HEAD (generator output identical to the measured c1 builds: `git diff 81486683 HEAD -- crates` is empty).
stdout of the four designs identical to base (BlackParrot: only the Verilator cpu-seconds line differs; Vortex, VeeR-EL2, OpenTitan: identical to Verilator).

| | base 80f0d54f | final | Verilator |
|---|---:|---:|---:|
| **BlackParrot dhry** instructions | 32.93 G | 32.89 G (-0.1 %) | 29.67 G |
| cycles min / median | 12.92 / 13.01 G | 12.78 / 13.05 G | 10.21 / 10.41 G |
| cycles / Verilator (min, median) | 1.265, 1.250 | **1.252, 1.254** | |
| `ic_cache_fill_sys` min / median | 44.3 / 50.1 M | 35.2 / 43.9 M | 0.83 / 1.27 M |
| **Vortex sgemm** instructions | 136.8 G | 129.3 G (-5.5 %) | 166.9 G |
| cycles min / median | 57.75 / 58.23 G | **55.21 / 55.85 G (-4.4 % / -4.1 %)** | 58.53 / 59.81 G |
| cycles / Verilator (min, median) | 0.987, 0.974 | **0.943, 0.934** | |
| `ic_cache_fill_sys` min / median | 157 / 179 M | 46 / 56 M | 3.5 / 8.3 M |
| branch misses | 212 / 215 M | 207 / 213 M | 107 / 112 M |
| VeeR-EL2 dhry instructions | 44.22 G (v8-front) | 44.39 G | 58.17 G |
| cycles min (ratio to Verilator) | 13.39 G (0.632) | 13.81 G (**0.620**) | 22.27 G |
| OpenTitan hello cycles min / instructions | 6.073 G / (v8-front) | 6.065 G / 14.78 G | |

Builds: BlackParrot 3 of 4 (base, a copy-equivalent debug-line build for the accounting, c1 = final), Vortex 3 of 3 (base with line tables, c1 = final, c2 = the dropped variant),
VeeR-EL2 1, OpenTitan 1. The base BlackParrot/Vortex binaries were built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` for Vortex (identical code).

## 4. Targets and what is left

* BlackParrot <= 1.0x Verilator cycles: **not reached** (1.25x, unchanged within noise). Vortex sgemm <= 0.9x: **not reached** (0.943x min, 0.987x before). VeeR-EL2 and OpenTitan: no worse (VeeR ratio to Verilator 0.632 -> 0.620; instructions +0.4 %).
* The accounting (section 1) says the BlackParrot code is not fat because of a helper that generic rules can shrink: its executed bytes are many small per-bit / per-field steps (12-20 %) that Verilator turns into
  word operations in its front end (V3Const word joins, V3Gate inlining) plus change detection (23 %) that Verilator does not have. LLVM already compiles each step near-minimally (reducers above), so the remaining lever is a
  front-end rewrite (gather/scatter generalisation of `bitfold`, merging adjacent one-bit steps of a cluster into word operations), not emission rules. That is not started.
* Not done: the front-end merge above; a static predictor of rarely-run clusters (cluster size, flag count and unit count do not separate the rate classes: median 32 units in every class), without which size-for-speed
  trades (out-of-line wake tables, out-of-line diff) cannot be applied only where they are cheap.
