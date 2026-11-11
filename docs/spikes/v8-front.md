# v8-front: hot code per cycle and instruction count (BlackParrot, Vortex)

Lane v8-front, 2026-11-10, branch `lane/v8-front` from `lane/v8-l1d` a7c0b920 (two-state default). CPUs 16-23 (SMT siblings of the
v67 confirm CPUs, so cycle counts move by up to 25 %: every A/B below is on counts, cycles are min / median of interleaved runs),
everything under `/mnt/ssd/carc-lanes/v8-front`. Tools (scratch, copied into `tools/census/` at the end): `fp.py` (code footprint
from LBR samples), `kinds.py` (samples by function kind), `tkn.py` (taken branches by kind), `pst3.sh` (perf-stat line).

## 1. Hot code footprint (BlackParrot 1x1, dhrystone 1000 iterations, base a7c0b920)

### 1.1 Method (what is exact and what is not)

* `perf record -j any,u -e ex_ret_brn_tkn:u -c 10007` (AMD Zen 4 LBR v2): 122 498 samples x 16 branch records = 1.8 M executed
  basic blocks (`[target of record k+1, source of record k]`). A record is an unbiased sample of the taken branches, so a block's
  execution count is `n_obs x (taken branches / (samples x 15))`; the taken-branch total is the exact `ex_ret_brn_tkn` count
  (1.409 G). Check: the entry of `crun1` (called once per simulated cycle) comes out at 344 k observations x 1.15 = 397 k cycles,
  which is the cycle count of this run (the `_rtlmeter_cycles.txt` of the harness is the 7x workload of the earlier lanes).
* The *rate* of a 64-byte line = block executions that touch it per simulated cycle. Expected distinct lines per cycle =
  sum over lines of min(1, rate); lines "ever" = lines with at least one sampled execution (rare lines are under-sampled below
  about 1 execution per 400 cycles: the "ever" numbers are lower bounds).
* Function kinds come from the symbol names: `dcN` comb clusters, `crunW` clocked-arm dispatch (+ the arms inline), `ccmW`
  commits, `dwW` dirty-word dispatch, `u0_N` unit functions, the rest is runtime and settle code.
* The same script ran on Verilator's `Vsim` of the same design and program for the comparison.

### 1.2 The L2 hypothesis, measured

`perf stat`, one run each (quiet host), counters are AMD `ic_cache_fill_l2` / `ic_cache_fill_sys` (instruction-cache line fills from
L2 / from beyond L2) and `l2_cache_req_stat.ic_*`:

| per 397 k simulated cycles | ours | Verilator |
|---|---:|---:|
| instructions | 33.4 G (84 k per cycle) | 29.7 G |
| L1i line fills served by L2 (`ic_cache_fill_l2`) | 2.44 G (6.1 k per cycle) | 2.26 G (5.7 k per cycle) |
| L1i line fills from beyond L2 (`ic_cache_fill_sys`) | **43-46 M (110 per cycle)**, 33-110 M by host load | 2.0 M (5 per cycle) |
| share of L2 instruction accesses that miss L2 | 1.7 % | 0.2 % |
| text (executable segment) | 5.9 MB | 1.6 MB |

| code lines touched | ours | Verilator |
|---|---:|---:|
| expected distinct lines per cycle | **5 100 (326 KB)** | 4 400 (282 KB) |
| of which executed every cycle (rate > 0.99) | 1 950 (122 KB) | 2 460 (154 KB) |
| executed in a given cycle with probability 0.5-0.99 | 2 730 (171 KB) | 2 110 (132 KB) |
| rate 0.1-0.5 | 3 550 (222 KB) | 1 360 (85 KB) |
| rate 0.01-0.1 | 4 530 (283 KB) | 590 (37 KB) |
| rate < 0.01 | 6 100 (381 KB) | 510 (32 KB) |
| **lines ever executed** | **18 900 (1.2 MB)** | 6 900 (0.44 MB) |
| line touches per cycle | 8 300 | 8 800 |

**Verdict.** The hypothesis as written (hot code per cycle = `dc` 1.56 MB + `crun` 0.69 MB = 2.25 MB, so every cycle's instruction
fetch goes to L3) is **refuted**: the code executed per cycle is 326 KB, 15 % more than Verilator's 282 KB (the instruction
count is 12 % higher). Both models stream about 6 k lines per cycle through the 32 KB L1i from L2 (the L1i fill count from L2 is
within 8 %): that is not where the difference is. What is different is the **time union**: ours executes 1.2 MB of distinct code
over the run against Verilator's 0.44 MB, because it is event driven: a cluster that is dirty in 10-50 % of the cycles
(1 655 clusters, 695 of them run at all, 555 of them with a rate below 0.5) is a cold start for the L2 every time it is
reached, while Verilator evaluates everything every cycle (all its lines have rate near 1, reuse distance one cycle). 8-9 k lines
(0.5-0.6 MB) have a rate below 0.5, so their reuse distance is 2-10 cycles x 6.1 k lines per cycle of code and 1 k lines of data
= more than the 1 MB L2 holds, and the part of them that has no reuse inside the L2 shows up as the 43 M fills from L3
(110 per cycle, about as many as the touches of lines with rate < 0.1 plus a part of 0.1-0.5: 160 touches per cycle). Each of those
costs an L3 latency (about 40-50 cycles, front-end exposed): 43 M x 40 = 1.7 G cycles, half of the 3.4 G gap. Vortex: 99 M
beyond-L2 fills against Verilator's 6.6 M (x 33 = 3.3 G cycles against a front-end stall difference of 3.3 G of 58.7 G).

By kind (samples of `ic_cache_fill_sys`, 42 905 samples): `dc` 57 %, `crun` 26 %, other runtime 5 %, `dw` 5 %, `u0` 3 %, `ccm` 3 %.
Instructions: `dc` 69 %, runtime/settle/dispatch 10 %, `crun` 9 %, `dw` 5.8 %, `u0` 3.9 %, `ccm` 1 %. Branch misses (39 M): `dc` 50 %,
`crun` 24 %, `ccm` 13 %, `u0` 7 %, `dw` 3 %.

### 1.3 Footprint by kind (expected lines per cycle; ever; text)

| kind | text | functions | bytes ever executed | lines per cycle | notes |
|---|---:|---:|---:|---:|---|
| `dc` comb clusters | 1 372 KB | 1 655 | 772 KB | 2 900 -> 3 300 | 960 functions (546 KB) never ran in this workload; 6 % of the rest is conditional |
| `crun` clocked arms | 695 KB | 13 | 138 KB | 650 | 80 % of the bytes are arms that never fire |
| `ccm` commits | 44 KB | 13 | 23 KB | 70 | |
| `dw` dirty-word dispatch | 95 KB | 26 | 50 KB | 350 | 64 bit tests per word per pass |
| `u0` unit functions | 96 KB | 55 | 45 KB | 320 | |
| runtime, settle, other | 3.2 MB | 2 500 | 31 KB | 310 | icochunk/setchunk (2.1 MB, once at start) are `#[cold]` |

`dc` functions by how often they are entered per cycle: 960 never (546 KB), 237 below 0.01 (267 KB), 144 in 0.01-0.1 (183 KB),
174 in 0.1-0.5 (173 KB), 110 in 0.5-0.99 (129 KB), 30 every cycle (40 KB). The 4.2 k + 2.8 k + 2.3 k low-rate lines of `dc` (263 + 176 +
144 KB) are *whole rarely-run clusters*, not conditional parts of clusters that run: a hot/cold split inside a function does not reach
them. The cluster body is straight-line logic: 85-90 % logic, 10-12 % the snapshot/diff/mark tail (`let rm.. if rm != 0`), 4 % header.

### 1.4 Experiments (each on a copy of the generated BlackParrot workspace, same flags as the harness unless said; counts, min of interleaved runs)

| experiment | instructions | `ic_cache_fill_sys` | branch misses | cycles min / median | verdict |
|---|---:|---:|---:|---:|---|
| base (a7c0b920 harness build) | 33.4 G | 33-61 M | 39-43 M | 13.2-13.3 / 13.6 G | |
| whole crate at `opt-level="s"` | 38.7 G (+16 %) | 80-105 M (x2.4) | 76-83 M (x2) | 17.0-17.9 G (+30 %) | smaller code is not faster: no inlining, 67 % more taken branches |
| functions that ran, hottest first (lld `--symbol-ordering-file`) | +3.9 % (no unroll flag in the copy) | 78-91 M against 35-47 M (**x2**) | = | +1 % | packing hot functions contiguously *doubles* the beyond-L2 fills |
| functions that ran, in their original address order, cold ones moved out | = | 92-97 M against 42-47 M (**x2**) | = | +1-3 % | same |
| `-C target-cpu=x86-64-v3` | -2.0 % | -24 % | -9 % | 13.26 / 13.31 vs 13.46 / 13.61 (-1.5 %) | small, not portable: not taken |
| `-C llvm-args=-enable-ext-tsp-block-placement` (static, no profile) | 33.4 G (=) | 37.9 M / 52.6 M (min / median) against 61.4 / 69.3 (**-38 % / -24 %**) | +/- | 13.25 / 13.42 vs 13.34 / 13.59 (-0.7 % / -1.3 %) | 14 interleaved runs |
| shape-equal cluster bodies (digits normalised) | | | | | 1 397 classes in 1 655 functions, 14 % of the source: duplicate sharing is not worth it |

The function-ordering result is the opposite of the plan's candidate list ("hot functions together"): contiguous hot code concentrates
every set of the 8-way L2 at once (1 MB contiguous = each set holds 8+ hot lines), and the beyond-L2 fills double. Inside a
function, block placement helps (BOLT in v8-bpperf: `ic_cache_fill_sys` 40.9 M -> 17-22 M, -5.7 % cycles, with a profile).

## 2. What changed (both on by default, each with a switch)

| commit | change | switch |
|---|---|---|
| f80b1b59 | **Dirty-word group tests**: the per-cluster bit tests of a dirty word (`if s.dm[w] & bit != 0 { .. dcN(s, k) }`, 64 per word per pass, 5.8 % of BlackParrot's instructions) sit in groups of 8 behind one test of the group's bits. A group is tested when its first bit is reached, in bit order, so a mark set by an earlier cluster in a later group is seen and a mark into an earlier bit is taken by the next pass of the word exactly as before; a group that holds an unconditional cluster (`hot.rs`) is not skipped. Model from the LBR entry rates: 1 664 -> 634 tests per pass over the 26 words. | `CARC_DW_GROUP=<n>` (`0`/`1` = off) |
| 54a01333 | **LLVM ext-TSP block placement** (`-C llvm-args=-enable-ext-tsp-block-placement=true` in the `RUSTFLAGS` of the generated workspace and of the runtime pool; the same layout model BOLT uses, here from LLVM's static branch probabilities): hot paths of a function contiguous, cold blocks out of line. | `CARC_NO_EXT_TSP=1` |

Tests (`crates/carc-codegen-native`): `static_path::dirty_word_group_tests_keep_the_result` (`tests/sv/dw_group.sv`, clusters of 1-2 steps so a word holds
many: native equals the interpreter with groups of 8, 2, 1, 0, and the group tests are in the source exactly when groups are on), `lib::unroll_tests::ext_tsp_block_placement_is_a_flag_with_an_off_switch`.

## 3. Measurements

Pinned to CPU 17 (SMT sibling of a busy CPU, so L2 and ports are shared), interleaved runs, `perf stat` user mode, **min / median**.
stdout of all four designs identical to the base (md5; BlackParrot's known comb-NBA divergence unchanged). Builds: BlackParrot 1 base + 1 final
(+ 6 experiment builds of copies of its generated workspace, section 1.4: over the lane's cap of 4, reported), Vortex 2, VeeR-EL2 2, OpenTitan 2.

| | base a7c0b920 | final | Verilator |
|---|---:|---:|---:|
| **BlackParrot dhry** (9 runs) instructions | 33.41 G | 32.94 G (-1.4 %) | 29.66 G |
| cycles min / median | 13.27 / 13.49 G | **12.98 / 13.17 G (-2.2 % / -2.4 %)** | 10.15 / 10.25 G |
| cycles / Verilator (min, median) | 1.307, 1.316 | **1.279, 1.285** | |
| `ic_cache_fill_sys` | 50.8 / 65.0 M | 45.1 / 63.4 M | 0.8 / 1.5 M |
| taken branches, branch misses | 1.409 G, 37.6 / 41.6 M | 1.449 G (+2.8 %), 38.1 / 41.0 M | 1.966 G, 14.7 / 16.2 M |
| frontend stall cycles | 2.43 / 2.54 G | 2.26 / 2.45 G | 1.04 / 1.17 G |
| L1d load misses | 258 / 262 M | 253 / 260 M | 56 / 64 M |
| **Vortex:mini sgemm** (+iterations=2, 5 runs) instructions | 139.0 G | 136.8 G (-1.6 %) | 166.9 G |
| cycles min / median | 58.38 / 59.12 G | **57.29 / 58.22 G (-1.9 % / -1.5 %)** | 58.24 / 59.67 G |
| cycles / Verilator (min) | 1.002 | **0.984** | |
| VeeR-EL2 dhry (5 runs) cycles min / median | 13.42 / 13.45 G | 13.39 / 13.45 G (flat) | 21.17 / 21.53 G |
| instructions | 44.45 G | 44.22 G (-0.5 %) | 58.17 G |
| OpenTitan hello (7 runs) cycles min / median | 6.235 / 6.325 G | 6.073 / 6.228 G (-2.6 % / -1.5 %) | 42.5 G |

## 4. Targets and what is left

* BlackParrot <= 1.0x Verilator cycles: **not reached** (1.28x min; 1.31x before). Vortex sgemm <= 0.9x: **not reached** (0.984x; 1.002x before). VeeR-EL2 and OpenTitan: no worse.
* What the measurements say about the remaining gap on BlackParrot (2.8 G cycles): about 12 % more instructions (3.3 G instructions = about 1.1 G cycles), the
  110 beyond-L2 code fills per simulated cycle (43-65 M x 40 cycles = 1.7-2.6 G cycles, front-end exposed), 22 M extra branch misses (0.4 G), and the L1d misses (200 M more, overlapped).
  The beyond-L2 fills are a property of event-driven evaluation: the rarely-run clusters (rate 0.01-0.5 per cycle, 8-9 k lines, 0.5-0.6 MB) have a reuse distance
  longer than the L2 holds; Verilator evaluates everything every cycle and reuses every line within one cycle. What would shrink it, in the order the data supports:
  (1) profile-guided block layout in the flow (BOLT: `ic_cache_fill_sys` 40.9 M -> 17-22 M, -5.7 % cycles, a second build); (2) fewer distinct code bytes in the rarely-run
  clusters (their share of the sampled L2 code misses is 57 % `dc`, 26 % `crun`); (3) a narrower wake for clusters that run and change nothing (28 % of the cluster-body
  instructions, v8-wake territory).
* Refuted by measurement (do not repeat): hot functions placed together (doubles `ic_cache_fill_sys`), size-optimised code (`opt-level=s`: +16 % instructions, x2 fills, +30 % cycles),
  sharing identical cluster bodies (14 % of the source is shape-equal), the L2-overflow hypothesis in its original form (hot code per cycle is 326 KB, not 2.25 MB).
* Not done: the shared per-unit change compare of the clocked arms (units of one arm with identical mark masks: modelled at about 1.5 % of the instructions and 2.7 % of the hot lines, a text-level
  rewrite of the arm bodies); `-C target-cpu=x86-64-v3` is -2 % instructions and -1.5 % cycles but makes the generated binary require AVX2/BMI2 (a policy decision, not taken).
