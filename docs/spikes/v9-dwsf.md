# v9-dwsf: store-to-load forwarding failures of the dirty walk: small output blocks compared per variable (E902 cmark -4.2 %, EL2 dhry -4.4 %, BlackParrot 1x1 neutral)

Lane v9-dwsf (2026-11-16), branch `lane/v9-dwsf` from main bca689c1. CPUs 0-3,16-19 (measurements on CPU 3, 19 idle), scratch `/mnt/ssd/carc-lanes/v9-dwsf` (deleted at hand-back).
Workloads: E902 cmark `+iterations=2`, VeeR-EL2 dhry `+iterations=300` (`EL2_tb_top.sv`), BlackParrot 1x1 `cmark +iterations=1` and `dhry +iterations=400` (`+verilator+quiet +init_mem=prog.mem`), LRM default (four-state), harness command line (`tools/bench/v9hot/gen.py`
for E902/EL2, `rtlmeter_carc.py BlackParrot:1x1` with `COMB_NBA_BLOCKING=blackparrot` for BlackParrot). Numbers are `perf stat` `cycles:u` / `instructions:u` / `ls_bad_status2.stli_other`, min / median of N interleaved runs on CPU 3.
Stdout is **identical to Verilator's RTLMeter `Vsim`** in every row (md5 of the normalised output equal for base, new and Vsim). Harness builds of BlackParrot 1x1: **2** (base, new); E902 / EL2: 7 each (variants of the threshold, section 3).

## 0. Result

| | base bca689c1 | this lane | change |
|---|---:|---:|---:|
| E902 cmark 2: cycles G, min / median of 9 | 10.281 / 10.312 | **9.848 / 9.880** | **-4.2 % / -4.2 %** |
| E902: instructions G / `stli_other` M | 27.658 / 319 | 27.854 / 241 | +0.7 % / -25 % |
| EL2 dhry 300: cycles G, min / median of 9 | 3.165 / 3.208 | **3.027 / 3.043** | **-4.4 % / -5.2 %** |
| EL2: instructions G / `stli_other` M | 8.663 / 116 | 8.700 / 87 | +0.4 % / -25 % |
| BlackParrot cmark 1: cycles G, min / median of 7, then of 9 (order swapped) | 33.943 / 34.241, 34.113 / 34.379 | 34.258 / 35.225, 33.669 / 34.035 | **+0.9 % / +2.9 %, -1.3 % / -1.0 %: noise** |
| BlackParrot cmark 1: instructions G / `stli_other` M | 60.040 / 833 | 59.911 / 678 | -0.2 % / -19 % |
| BlackParrot dhry 400: cycles G, min / median of 7, then of 9 (swapped) | 19.395 / 19.480, 19.514 / 19.596 | 19.533 / 19.571, 19.347 / 19.484 | **+0.7 % / +0.5 %, -0.9 % / -0.6 %: noise** |
| BlackParrot dhry: instructions G / `stli_other` M | 30.424 / 392 | 30.371 / 325 | -0.2 % / -17 % |
| BlackParrot text bytes | 16 581 545 | 16 603 801 | +0.13 % |

One change, default on (`CARC_NO_BLKSCALAR=1` at generation time restores the old form; `CARC_BLKSCALAR_MAX=n`, default 4, sets the largest block that gets it): a contiguous output block of **at most four variables** (`region::Block`, the cluster outputs of `dc<N>` and the outputs of a clocked unit's wrapper)
is snapshotted and compared **variable by variable with loads of the variable's own width**, instead of one 16-byte vector snapshot and one 16-byte `pcmpeqb` compare of the block. The rest keeps the vector form.

## 1. Where the failures are (E902 cmark, base)

`ls_bad_status2.stli_other` is 319 M per run (3.2 % of the instructions; BlackParrot 811 M). `perf record -e ls_bad_status2.stli_other -c 20011` (16 008 samples, symbolised by symbol and offset, `perf annotate` segfaults on this binary): 25.7 % `dw11`, 13.2 % `dw10`, 12.2 % `dw12`,
8.8 % `dw9`, 7.3 % `dw0`, 6.1 % `Kernel::subscribe`, 3.8 % `dc142a7`; the dirty walks `dw<w>` with the clusters inlined are about 70 %. The hot instructions (top 8 of `dw11`) are all one pattern:

```
mov  BYTE PTR [r14+0xe24],al          ; the cluster stores an output (1, 2, 4 or 8 bytes, the variable's width)
...
pcmpeqb xmm0, XMMWORD PTR [r14+0xe20] ; the block compare loads 16 bytes spanning that store and its neighbours
pmovmskb edi, xmm0
```

It is **not** the dirty mask: `s.dm[w]` is a `u64` word read-modify-written as a `u64` everywhere (`s.dm[11] &= !bit`, tests `& mask`), so those loads forward. The failing pairs are the **output blocks of a cluster** (`track::snap` at entry, `track::diff` at the end,
`stat.rs` `rb<k>` / `rm<k>`; the same for the unit blocks `ub<k>` / `ua<k>` of the clocked wrappers): the cluster body stores each output with a store of the variable's width, a few instructions later the compare loads 16 bytes spanning several of those stores, and a load that
is wider than, or spans, the stores in the store buffer cannot be forwarded: it waits until they commit (about 12 cycles, `ls_bad_status2.stli_other`). The entry snapshot loads 16 bytes that other clusters stored a moment ago in the same way. Dirty-flag width, field re-reads of a
just-stored narrow field and partial limb writes are not what the dirty walk fails on in these designs.

## 2. The change

`region.rs` (`Block::scalar`, `snap_scalar`, `mask_scalar`), emitted by `stat.rs` at the three sites (cluster snapshot, cluster compare, unit wrapper snapshot and compare):

* snapshot: `let rb<k>_<v> = s.v<v>;` per variable (the field's own type, `plane_val(v)`: the value plane of a split two-plane variable);
* compare: `rm<k> = (((rb<k>_<v> != s.v<v>) as u64) * <bytes of v at its offset in the block>) | ...`, the same byte mask the vector compare produced, at the granularity every consumer tests (`f<g> |= (rm<k> & bits) != 0`, `rm<k> != 0`; `bits` are whole variables), so the marks are unchanged.

Values are unchanged by construction; verified by the reducer below (native == interpreter with `CARC_XB_CHECK=1`).

## 3. What was measured on the way

All variants share the sources; only the generation-time threshold differs (instructions G / cycles G min of 5-7 runs, noisy host while measuring, so only the trend counts; the table in section 0 is the clean interleaved run of the chosen one):

| blocks of at most n variables get the per-variable form | E902 cycles G | E902 instructions G | E902 `stli` M | EL2 cycles G | EL2 `stli` M |
|---|---:|---:|---:|---:|---:|
| 0 (base) | 10.36 | 27.658 | 318 | 3.198 | 116 |
| 1 | 10.27 | 27.633 | 320 | 3.172 | 113 |
| 2 | 10.28 | 27.632 | 307 | 3.141 | 102 |
| 3 | 10.19 / 10.35 (interleaved) | 27.672 | 278 | 2.978 / 3.011 | 96 |
| **4 (landed)** | **9.91 / 10.11 (interleaved)** | 27.854 | 243 | 3.049 / 3.027 | 89 |
| 6 | 9.99 / 10.35 (interleaved) | 28.262 | 212 | 3.067 / 3.057 | 78 |
| 8 | 10.23 | 28.752 | 205 | 3.113 | 74 |
| all (first form) | 11.22 | 31.290 | 132 | 3.260 | 62 |

Every variable of a block costs about 5 instructions in the per-variable form (two loads, compare, set, shift-or) against about 7 for the whole vector compare: the forwarding failures it removes are paid for by the instructions it adds from about four variables on. Cycles are best at 3-6 variables; 4 chosen.
(An unmeasured side effect of the first, unthresholded form: instructions +7.5 % EL2 / +13 % E902, cycles +1.9 % / +8.3 %: the forwarding failures cost less than the instruction count.)

## 4. Why BlackParrot does not move (and what is left)

On BlackParrot the same change removes **19 % of the failures** (833 M -> 678 M cmark, 392 M -> 325 M dhry) and **instructions fall 0.2 %**, but cycles are within the +-1 % run-to-run noise of the loaded host (two sets of each, run order swapped: +0.9 % / -1.3 % cmark, +0.7 % / -0.9 % dhry). The processor is **front-end bound there** (59.5 % of the slots, v9-bp1:
section 1), so a load that waits 12 cycles has the ROB's other work to hide behind (the front end, not the back end, is the limit); on E902 / EL2 (IPC 2.7, the whole model fits the L2) the waits are exposed and the change is 4-5 %. Most of BlackParrot's blocks hold more than four variables and keep the vector compare:
the remaining failures are those (hot `dw` addresses are still `pcmpeqb` of blocks of 5+ variables). A form that keeps the vector compare but avoids the failure (compare the values in registers at the last store of each output instead of re-loading memory: needs the last-writer analysis of the cluster) is the next experiment; the
cycle effect on BlackParrot is bounded by what this lane saw (19 % of the failures = 0 %).

## 5. Tests

`tests/xspec.rs::small_output_blocks_are_compared_per_variable_and_equal_the_interpreter` (`tests/sv/xspec_region_x.sv`: the cluster whose only change is X becoming 0): native equals the interpreter with `CARC_XB_CHECK=1` with the change and with `CARC_NO_BLKSCALAR=1`; the source holds `let rb0_` snapshots only with the change
and `track::snap(` only with the switch. The existing block reducers (`contiguous_output_blocks_wake_readers_when_only_an_unknown_plane_changes`, the 238-test `xspec` binary under `CARC_XB_CHECK=1`) pass.

## 6. Gates

`cargo fmt --all` clean; `cargo clippy --release -p carc-codegen-native --all-targets -- -D warnings` clean; `CARC_XB_CHECK=1 cargo test --release -p carc-codegen-native --test xspec`: 236 passed, 0 failed, 2 ignored (1 767 s). Not run (speed override): regressions, the scheduling filter.
