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

The same struct unpack of the BlackParrot D-cache pipeline (`dcache.ld_data_tv_n`, `load_hit_tv_n`, ..., `Vsim___024root__0.cpp` lines 2380-2412)
is 16-24 word statements: `ld_data_tv_n[i] = (src[i+5] << 14) | (src[i+4] >> 18);`, each field a shift/or of 32-bit words of the packed source, with one
mask for the narrow ones. The front end of Verilator (V3Const word joins, V3Gate inlining of single-use temporaries) turns the per-bit and per-field
assignments into word operations before the C++ is written and it keeps no change flags for combinational logic (it evaluates everything every cycle,
which is also why its lines all have rate 1). We emit, for the same logic, one step per field or per bit: a load of the source (a byte of a 512-bit
vector), an insert (`movabs` mask, and, shl, or) and a store of the destination variable, then at the end of the cluster the snapshot compare and the wake
masks. Where the 3 clusters differ: `dc183` / `dc570`: the strided bit gather is not matched by `bitfold` (stride 1 only), so Verilator's one word expression
is 4 steps + 4 inserts here; `dc1025`: each step of the 64 byte-selects keeps its store to the destination (see 2.1), where Verilator folds the 8 selects of one 64-bit
word into one expression; `dc872`: a chain of 1-bit steps with the snapshot/wake tail.

### 1.4 What the accounting says to do

1. The two change-detection rows are a quarter of the executed bytes and exist only because of event-driven evaluation: the wake masks are the cheapest to
   turn into data (a table read only for the flags that are set); the snapshot/diff blocks are small (1 061 of the 1 385 blocks are one 16-byte chunk).
2. The packed-field inserts and the dynamic-index chains are the cheapest to shrink in the emitter (one store per variable instead of one per field; one range test).
3. Per-bit / per-field steps (12-20 %) need a merge of adjacent steps into word operations, which is a front-end rewrite (a gather/scatter generalisation of `bitfold`).
