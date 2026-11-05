# v8-wmark: change marks at the write site (and a straight-line `crun` dispatch)

Lane v8-wmark, 2026-11-05, base lane/v8-codeq d8cedaf. Same machine, other lanes running (SMT siblings of the pinned CPU 20 were
busy part of the time, so cycle columns carry about +-1.5 % noise; instruction columns are exact).

## 1. What was built

`crates/carc-codegen-native/src/stat.rs` (cluster emission, after the output groups are known) and `fuse.rs::mark_store`.

For a cluster in which **every output** (a variable written in the cluster that something reads elsewhere) is a whole non-array variable of at most 128 bits,
is stored by **exactly one** fused unit of the cluster, and that unit's text has exactly one store of it, in the form `s.v<N> = E;` on a line of its own (no indexed, compound,
nested or referenced store: `mark_store` returns `None` otherwise), the store becomes

    let wn<N> = E; f<g> |= wn<N> != s.v<N>; s.v<N> = wn<N>;

`f<g>` is the existing per-mark-group flag (`late` path), so the group arithmetic and the `any`-skip afterwards are unchanged. The cluster then has no `track::snap`
at entry and no `track::diff` at exit. A single store under a branch or after an early `return;` is still correct (an unexecuted store is no change). Self-remark outputs, loop
arrays, other arrays, outputs over 128 bits, outputs with several writer steps, outputs written by a non-fused unit and any other store shape keep the old path.
`CARC_NO_WRITE_MARK=1` (generation time) keeps the block compare everywhere.

Cost rule: the block compare costs one snapshot and one diff per 16 bytes of block, the write site a load, compare and flag update per output. A cluster takes the write
site only when `outputs <= CARC_WMARK_OPC * (16-byte chunks of its blocks)` (default `CARC_WMARK_OPC=1`; `CARC_WMARK_OPC=1000` lifts the rule). A cluster with no block takes it.
`CARC_WMARK_LOG=1` prints one `WMARK c <cluster> steps .. outs .. block_bytes .. <taken|reason>` line per cluster.
`CARC_WMARK_BR=1` is the branchy form `if wn != cur { cur = wn; f = true }` (experiment).

Census, EH1 asic (308 clusters, gen only):

| rule | taken | rejected |
|---|---:|---|
| no cost rule (`CARC_WMARK_OPC=1000`) | 107 | 124 several writers, 48 wide/array, 14 non-fused writer, 14 store shape, 1 no outputs |
| default (`OPC=1`) | 2 | 243 cost, 48 wide/array, 14 several writers, 1 no outputs |

Most of EH1's clusters carry many 1-byte outputs (a median of 8 outputs per 16-byte chunk), which is why the rule leaves them on the block compare (below).

## 2. Tests

* `tests/static_path.rs::single_writer_outputs_are_marked_at_the_store` (design `tests/sv/wmark.sv`: six outputs of 1 to 100 bits in one cluster; `tests/sv/wmark_wide.sv`: three 128-bit outputs).
  Native equals the interpreter in every variant; `wmark.sv` has `track::snap`/`track::diff` by default (cost rule) and with `CARC_NO_WRITE_MARK=1`, none with `CARC_WMARK_OPC=1000`;
  `wmark_wide.sv` has none by default and has them with `CARC_NO_WRITE_MARK=1`. Red first: before the change the assertion "no snap/diff" failed with 3 calls in the cluster function.
* `cluster_outputs_are_compared_as_blocks` now pins `CARC_NO_WRITE_MARK=1` (it asserts the block code is present; with the full rule `region_blocks.sv` has none).
* `fuse::tests::marks_the_single_whole_store_of_a_variable`: the rewrite, and every shape it must refuse.
* Whole crate (`cargo test --release -p carc-codegen-native -- --test-threads 1`): 423 pass, 0 fail (`static_path` also passes 93/94 with `CARC_CRUN_CHAIN=1`; the one failure asserts the text of the `match` arms).
* Scheduling-filter regress (401 tests), same binary, before = `CARC_NO_WRITE_MARK=1`, after = `CARC_WMARK_OPC=1000` (the full rule, the stress case): interp 268 pass; native 284 pass in both runs, 0 pass->fail against `docs/regress-status-v2.tsv` / `regress-status-native.tsv`, the two native runs identical test by test.

## 3. Same-run measurements

Method: one carcilator binary (v5), three streams generated from it with different generation-time env (XA `CARC_NO_WRITE_MARK=1`, XD default, XC `CARC_WMARK_OPC=1000`), a fourth
(CH, `CARC_NO_WRITE_MARK=1 CARC_CRUN_CHAIN=1`, binary v6 = v5 + the chain switch); Verilator and the four streams interleaved in random order, 11 rounds, `taskset -c 20 perf stat`, min and median
of `cycles:u`. Every stream's stdout was identical to Verilator's (harness `post-hook ok`). Ratios are against XA.

| config (test, iterations) | XA instr | XD instr | XD cyc min / med | XC (full rule) instr | XC cyc min / med |
|---|---:|---:|---|---:|---|
| EH1 asic (dhry, 500) | 19.430 G | 1.0000 | 1.0082 / 0.9874 | 1.0398 | 1.0408 / 1.0527 |
| EH1 hiperf (dhry, 500) | 19.272 G | 1.0000 | 0.9751 / 0.9935 | 1.0716 | 1.0637 / 1.0747 |
| EH1 default (dhry, 600) | 14.616 G | 1.0000 | 1.0058 / 1.0034 | 1.0493 | 1.0180 / 1.0178 |
| EL2 asic (dhry, 400) | 25.669 G | 0.9999 | 0.9943 / 0.9838 | 1.0360 | 1.0358 / 1.0236 |
| EH2 default (dhry, 400) | 21.976 G | 0.9999 | 0.9868 / 0.9907 | 1.0458 | 1.0431 / 1.0434 |
| C906 default (memcpy, 500) | 15.917 G | 0.9951 | 0.9959 / 1.0118 | 1.0369 | 1.0502 / 1.0498 |
| E902 default (cmark, 2) | 32.992 G | 1.0000 | 0.9942 / 0.9993 | 1.0242 | 1.0221 / 1.0164 |
| OpenTitan default (hello, full run, 5 rounds) | 17.634 G | 1.0000 | 0.9983 / 1.0032 | not built | |

Reading: the write site for every qualifying cluster (XC) costs **+2.4 to +7.2 % instructions and +1.6 to +6.4 % cycles on every design**: the per-output
load/compare/flag work is more than a 16-byte vector compare when outputs are narrow, and the store-forwarding stall the block diff was suspected of is not what limits the
cluster (cycles follow instructions). The default cost rule takes 2 EH1 clusters and gives XD = XA to within noise everywhere (no config loses more than the run-to-run
spread; instruction counts equal to 4 digits except C906 -0.5 %). So the change is correct, switchable, and **neutral by default; it is not a speed-up**.

EH1 asic rule sweep (an earlier binary, same run, 25 interleaved rounds, 300 iterations, ratios vs off):

| variant | instr | cyc min / med |
|---|---:|---|
| `OPC=1` | 0.9999 | 0.9990 / 0.9990 (21 rounds) |
| `OPC=4` | 1.0063 | 0.9932 / 0.9970 |
| `OPC=8` | 1.0206 | 1.0146 / 1.0201 |
| every cluster (no rule) | 1.0395 | 1.0399 / 1.0403 |
| every cluster, branchy `if wn != cur` (`CARC_WMARK_BR=1`) | 1.0377 | 1.0862 / 1.0864 |
| `OPC=4`, branchy | 1.0068 | 1.0108 / 1.0117 |

The branchy form is worse than the branch-free one (+8.6 % cycles): the changed/unchanged outcome is not predictable.

## 4. `crun` as a chain of bit tests (`CARC_CRUN_CHAIN=1`, off by default)

`crun<w>` becomes `let mut m = cm[w] & fw; if m & BIT != 0 { cm &= !BIT; <arm>; m = cm[w] & fw; } ...` for the bits that have an arm (the dirty word is reloaded after an arm,
which may set a later bit), then clears the armless bits of `fw`. Same semantics as the `trailing_zeros` loop (the whole `static_path` suite passes with it on, except the test that
reads the `match` text).

| config | instr vs XA | cyc min / med |
|---|---:|---|
| EH1 asic | 0.9982 | 0.9863 / 0.9621 |
| EH1 hiperf | 1.0124 | 1.0299 / 1.0883 |
| EH1 default | 1.0015 | 0.9829 / 0.9832 |
| EL2 asic | 1.0036 | 1.0051 / 0.9920 |
| EH2 default | 1.0075 | 1.0043 / 1.0228 |
| C906 memcpy | 0.9957 | 0.9896 / 0.9813 |
| E902 cmark | 0.9966 | 0.9851 / 0.9797 |
| OpenTitan hello | 1.0298 | **1.1408 / 1.1349** |

Mixed (EH1 asic/default, C906, E902 -1 to -2 %; EH1 hiperf +3 %, OpenTitan +14 %), so it stays off. A chain over 64 bits per word pays a test per armed bit even
when few are set; the mispredicted indirect jump it replaces is cheaper on the big, sparse words of OpenTitan.

## 5. Not done / leads

* The cluster output tracking is still where the gap is. The write site does not remove it: moving the compare from a vector over the block to a scalar per output
  costs more than it saves. Fewer cluster runs that change nothing (47 % on EH1 asic) is the remaining lever, i.e. activity, not the compare code.
* Mixed clusters (some outputs write-site, the rest in a block) were not built: the measured loss is per output, so it cannot win on narrow outputs.

> **Status (2026-11-05):** the write-site code is NOT on main. It was neutral at best (default rule touches 2 of 308 clusters) and costs 2-7% when applied broadly, so it is kept only on tag `archive/lane/v8-wmark` (commits dce280d..30e4ed7) for reference.
