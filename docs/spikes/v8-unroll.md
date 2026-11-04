# v8-unroll: bit loops as word operations, arrays as inline fields

Lane v8-unroll on lane/v8-unroll (from integ/v35 = main + v8-layout).

## 1. Bit loops (`crates/carc-codegen-native/src/bitfold.rs`)

What Verilator does (read first): `V3Unroll.cpp` unrolls a loop with a constant trip count up to
`--unroll-count` (and `--unroll-stmts` statements in all), then `V3Const` joins adjacent one-bit
selects (`ifAdjacentSel`, `replaceConcatSel`, ~4585) into word operations.

What this lane does: the loop is recognised as a whole and the words are produced directly, without
the `count x body` unrolled intermediate. A counted loop `for (i = K; i < B; i++)` whose body is one
single-bit store `dst[..][a + i] = f(src1[b1 + i], .., invariant bits)` with `f` bitwise
(`& | ^ ~^ ~`) and every offset affine with unit stride becomes one `N`-bit store (`N` = trip count).
It is a CIR rewrite between `carc_opt::optimize` and code generation (`fold_bit_loops`, called from
`rust_run.rs` when `CARCILATOR_CODEGEN` selects the native generator, and from `libcreate.rs`),
because the new `N`-bit types need the type table; the interpreter oracle runs the loop as written.

```text
P: .. write iv, K; jump H     becomes   P: ..; jump G
G: offsets at iv = K, guard: every slice/extract is in range;  br guard, F, H
F: dst[..][a(K) +: N] = f(extract(S, b(K) +: N), ..);  write iv, K+N;  jump H
```

* H and B stay: they are the original loop and the slow path whenever a select would leave its
  parent (the guard makes every select in range, so the word store equals the `N` bit stores
  whatever clipping a partly out-of-range select follows). F jumps back to H, whose test then
  fails, so values H defines stay defined for the code after the loop.
* The iterations are cut where an offset select changes its arm (`z == 0 ? W-1 : z-1`, Keccak
  theta's rotation): each piece has unit-stride offsets, a one-iteration piece any offset.
  OpenTitan's theta loop is two pieces.
* Destination root: a local, or a variable if the loop reads no variable (ports can alias storage);
  no operand of the lane reads the destination root. Two-state values only; offsets are at least
  32 bits wide (no wrap).
* `--unroll-count` (default 64) bounds the trip count, `--unroll-stmts` trip count times body ops.
* `CARC_NO_BITFOLD=1` at generation time keeps every loop as written.

OpenTitan: `bitarray_to_box`/`box_to_bitarray` (`f0_67`, 1 600 bit stores, 5.4 % of cycles) and
`theta`'s `D[x][z]` loop (`f0_66`, 2.0 %) both fold; they leave the profile.

Not done: plain unrolling of loops that are not bit maps (an 8-iteration byte loop calling a
function, `f16777226_17`, 2 % of what is left): LLVM keeps it rolled, and unrolling every small loop
of a 228 k-unit design costs rustc time for an unmeasured gain. Bit selects written as
`Place::Index` on a plain vector, non-bitwise lanes (`+`, a lane-varying `?:`) and non-blocking
stores are not matched (no OpenTitan hot loop needs them).

## 2. Arrays as inline fields

A native unpacked array of at most 4 KiB is `pub vN: [T; N]` in the state struct (it was `Vec<T>`:
pointer + length load and a dynamic bound at every access); larger arrays (memories) stay `Vec`.
Indexes are bounds-checked by rustc against the constant length, so a check disappears wherever the
index is provably in range (`% N`, a masked or loop-bounded index). `CARC_ARR_VEC=1` at generation
time keeps `Vec`. OpenTitan: 1 708 inline arrays, 14 `Vec`s left (the memories).

## Measurements (one CPU, `perf stat`, interleaved; machine shared, so cycles carry a few % noise, instructions do not)
OpenTitan hello, stdout identical to Verilator (0 differing lines, ignoring `- ` lines) in every row:

| build | instructions | cycles | L1d misses |
|---|---|---|---|
| integ/v35 base | 38.15 G | 16.2-16.4 G | 0.302 G |
| + bit-loop folding only (`CARC_ARR_VEC=1`) | 29.98 G | 14.4-14.6 G | 0.309 G |
| + inline arrays (both, default) | 25.95 G | 12.3-12.4 G | 0.263 G |
| Verilator (v8-layout table) | 78.3 G | 41.9-43.1 G | 0.48 G |

Wall (taskset one CPU, loaded box): 4.4-4.7 s -> 3.5 s. Full build+gen of the model 465-510 s (v35: 416 s;
the box was loaded by other lanes, so not a regression signal).

Small designs, base (integ/v35) vs both changes, instructions / cycles (3 interleaved rounds), outputs identical
(md5 of stdout ignoring `- ` lines):

| design | base | new |
|---|---|---|
| EL2 dhry | 4.480 G / 1.44 G | 4.157 G / 1.382 G (-7 % / -4 %) |
| E902 cmark | 13.102 G / 4.55 G | 13.094 G / 4.50-4.64 G (neutral) |
| E906 cmark | 37.762 G / 14.6-15.0 G | 37.826 G / 14.9-15.3 G (+0.17 % instr; cycles within noise, a small loss if anything) |
| C906 memcpy | 11.275 G / 5.52-5.58 G | 11.038 G / 5.38-5.55 G (-2 % / -1 %) |

Profile after both (OpenTitan, `perf record -c 400000`): `f0_67`/`f0_66` gone; the top is `static_eval`
9.3 % (dirty scan and cluster dispatch, not loops or arrays), then a flat tail (`crun*`, `ccm*`, `dc*`
each below 2 %). The next hot loop is a per-byte function loop (`f16777226_17`, 2 %).

## Tests (`tests/unroll.rs`, 7)
Each is native == interpreter, static, nothing forced dynamic, and asserts the number of loops
folded (written together with the code; the count is 0 with `CARC_NO_BITFOLD=1`): the Keccak transposition (2 loops), bitwise lanes with
invariant bits / `<=` / start above 0 / the induction variable read after the loop, a window that
leaves its parent for some calls (guard fails, loop runs as written), loops that must not fold
(bit reversal, `a[i+1] = a[i]`, a module-variable loop, and `--unroll-count` below the trip count), the theta rotation (one
loop, two pieces), and the inline array fields (small ones `[T; N]`, a 1 M-entry one `Vec`).
