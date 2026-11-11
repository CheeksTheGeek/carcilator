# v8-l1d: the L1d and code-size gap on BlackParrot (two-state)

Lane v8-l1d, 2026-11-10, branch `lane/v8-l1d` from `lane/v8-bpperf4` 2186397f. CPUs 16-23, everything under
`/mnt/ssd/carc-lanes/v8-l1d`.

## 1. Census (before any change)

### 1.1 Method (what is exact and what is not)

I used **static analysis of the generated code** (`tools/census/l1d_census.py`), not a counted build:

* Field offsets and sizes come from the `#[repr(C)]` struct text of the generated `main.rs` (natural alignment, `u128` = 16,
  `D0` assumed 64-byte aligned): exact up to the unknown base alignment of `D0`.
* Which fields a cluster body names, read or written, comes from the text of every `dc<N>` comb cluster function and every
  clocked arm (`crun<w>` arm `b`, `ccm<w>` arm `b`), following the callee closure (`u0_N(s)`): exact. A field access touches the
  whole field, except `w_get/w_put(&s.gN.vM, W, LSB, N)` (bytes LSB/8 ..), a constant `s.dm[3]` (that element) and a
  data-dependent array index `s.gN.vM[i]` (one element, one unknown line per field: counted as `idx` accesses, not as lines).
  `track::snap(&s.gN.vM)` of N bytes (the change-detection snapshot) is a read of N bytes from the field. This is an upper bound
  where LLVM narrows a wide load that the text writes as a whole-field copy.
* How often a cluster runs: the per-cluster run counts of the **v8-bpperf4 counted run** (`prof/bp.counts`, 731 M runs on 7x the
  iterations of the perf workload; the plan is the same: 1 655 comb clusters, same function sizes). A clocked arm is assumed to
  run once per simulated cycle (BlackParrot has one clock; 2.78 M cycles for the 7x workload, so about 397 k per perf run).
* Calibration against the hardware counters: the model says 881 distinct lines per cycle in the fixed-offset part of the state
  plus 475 data-dependent array element accesses; `perf stat` measures 410 M L1d load misses per 397 k cycles = about 1 000 per
  cycle (Verilator: 405 per cycle). The state does not fit the 32 KB L1d (187 KB), so **nearly every line touched in a cycle
  misses once per cycle**: the distinct lines touched per cycle is the metric to minimise, and it is what `tools/census` +
  `lay.py` (scratch) evaluate for a layout.

### 1.2 Totals (BlackParrot 1x1, base 2186397f)

State `D0` = 187 136 bytes (2 924 lines) against Verilator's `Vsim___024root` of about 107 KB (5 449 members; 4 316 of them one
byte, ours 21 057 variables of which 17 572 one byte).

| bytes of `D0` | |
|---|---:|
| design variables `v<i>` | 162 970 (21 057 fields) |
| of which arrays above 64 bytes | 98 816 |
| `n<i>` NBA shadows | 179 (170 fields) |
| trigger previous values `np`/`tp` | 522 |
| NBA queue headers `q<i>` (Vec, 24 B each) | 6 576 (274) |
| dirty/clock words `dm cm rn om` | 424 |
| region padding `re<k>` (explicit arrays after each cluster output block) | **16 123** (1 389 blocks) |

Distinct lines touched, by kind (a line is counted for the kind of the bytes touched on it):

| | lines ever touched (all clusters) | expected distinct lines per simulated cycle |
|---|---:|---:|
| design variables (comb clusters `dc`) | 1 314 read, 1 260 written | 770 (with the arms) |
| design variables (clocked arms) | 546 read, 214 written | (in the 770) |
| NBA shadows `n<i>` | 30 | 3 |
| queue headers `q<i>` | 104 | **104** |
| dirty / clock words | 6 | 3 |
| snapshot spans `track::snap` beyond the cluster's own fields | 0 | 0 |
| data-dependent array element accesses (one unknown line each) | 328 (dc) + 696 (arms) sites | 475 |
| **total fixed-offset lines** | 1 435 | **881** |

The change-detection snapshots are not a footprint problem: the snapshot of a cluster is a stack copy of its own contiguous output
block (`rb<k>`), the lines are the ones the cluster writes anyway. The `n<i>` shadows are 30 lines.
Expected bytes touched per cycle (a field counted with its probability of being touched) are 36.3 KB = 568 lines if packed
perfectly, against 881 lines now: **the layout wastes 35 %, the number of bytes touched is the other part** (Verilator misses 405
lines per cycle, about 26 KB).

### 1.3 The 30 comb clusters with the most line touches (runs x lines), per 1 000-iteration run

(runs in M; lines = fixed-offset lines read or written per run; idx = data-dependent array accesses per run;
touches = runs x (lines + idx); total over all clusters 1 064 M, i.e. 2 680 per cycle)

```
cluster  runs  lines idx fields touches share
dc1377   0.92    53    0    73    48.8   4.6%     dc1252   0.52    31    0   107    16.2   1.5%
dc1343   0.79    43    0    92    33.9   3.2%     dc1318   0.67    24    0    71    16.1   1.5%
dc1320   0.96    34    0    90    32.6   3.1%     dc1100   0.70    20    0    41    14.0   1.3%
dc1346   1.06    26    0   113    27.7   2.6%     dc1323   0.55    25    0    59    13.7   1.3%
dc1345   0.96    22    0    43    21.2   2.0%     dc1319   0.59    21    0    62    12.3   1.2%
dc1110   0.78    24    0    72    18.7   1.8%     dc1315   0.59    20    0    42    11.7   1.1%
dc1325   0.69    25    0    51    17.2   1.6%     dc1376   0.57    20    0    68    11.5   1.1%
dc1374   0.57    29    0    75    16.7   1.6%     dc1324   0.47    20    0    59     9.4   0.9%
dc1241   0.78    21    0    57    16.4   1.5%     dc1334   0.71    13    0    40     9.3   0.9%
dc1423   0.41    22    0    44     9.1   0.9%     dc1178   0.55    16    0    29     8.9   0.8%
dc1280   0.30    20    8    59     8.4   0.8%     dc1311   0.34    23    1    54     8.2   0.8%
dc1375   0.55    14    1    51     8.2   0.8%     dc1023   0.48    14    3    47     8.2   0.8%
dc1333   0.71    11    0    20     7.8   0.7%     dc1027   0.60    12    1    41     7.8   0.7%
dc1426   0.30    26    0    69     7.8   0.7%     dc1136   0.39    19    0    44     7.5   0.7%
dc1219   0.57    13    0    37     7.4   0.7%     dc1332   0.49    14    1    40     7.4   0.7%
```

The top 30 hold 41.7 % of all touches; the rest are thousands of clusters of 5-15 lines. There is no single hot structure
(consistent with the diffuse L1d-miss samples of v8-bpperf4); what the top clusters have in common:

* **dc1377, dc1343, dc1320, dc1346, dc1345, dc1374, dc1252 (the BlackParrot back-end pipeline, clusters 1311-1377)**: 40-110 fields
  each, 60-90 % of them 8 bytes or less (single bits and bytes of control signals), spread over 20-53 lines: a cluster
  reads/writes one field in each of its inputs' and outputs' places. The fields of one cluster are far apart because the old
  layout sorted by size class first (all `u128`, then all `u64`, ..., then all bytes) and only then by cluster, so a cluster's
  fields of five different sizes sit in five different places.
* **dc1377, dc1110, dc1241, dc1343**: wide values of 56-72 bytes (`[u64; 7..9]`, 448-576 bit struct fields of the pipeline
  registers) read AND written whole (old copy for the change compare, new value stored): 2-3 lines per field, and the whole field
  is read even where the cluster uses one member (a narrow read is only done through `w_get`).
* **dc1280, dc1025, dc1024 (large reads in the base census, 529/271/266 lines before narrowing)**: reads of unpacked arrays by a
  data-dependent index (`s.g6.v16943[p]`), i.e. one 8-byte element per read; counted as `idx`.
* **dirty words**: every comb cluster reads and writes `dm[w]`/`cm[w]` (6 lines in all, always in L1, 160 M touches per run).

### 1.4 Findings that drive the fixes

1. **9 883 variables (17.8 KB, 9.5 % of the state) are touched by exactly one comb cluster and by nothing else** (`CARC_STATE_CENSUS`:
   scalar, not blocked, no clocked access, one cluster, not a fusion local). They are bit-sliced temporaries (`x[i] = ...` units
   that assemble a vector, then a unit that reads it: 3-8 partial writes and one read). Cluster fusion turned only the 1 923
   variables with a single whole-variable writer into locals; the partial writers made the rest ineligible
   (`fuse::defined_vars`). Each remaining one is a byte of state, a load and a store per use, and a hot slot between the fields of
   its cluster. In the 1 923 that **were** fusion locals the field was still in the struct at its cluster's rank. Model: dropping
   all of them with compaction and the region padding removed takes the 881 lines to 617 (-30 %).
2. **Half of the cluster-output region is padding** (16 123 of 31 984 bytes: `re<k>` pads each block to a multiple of 16). The
   padding is not needed for the compare (the extra bytes are the next block, nobody writes them during the run, the mask is
   only read at the cluster's own bits).
3. **The clocked arms touch the same fields every cycle but are not placed together**: 2 223 fields (13.2 KB) outside the region
   spread over 399 lines (density 51 %); arms alone: 654 lines, the same fields packed in arm order: 354.
4. **The NBA queue headers**: every `ccm` arm tests `s.q<i>.is_empty()` each cycle, 274 headers of 24 bytes = 104 lines
   touched per cycle for an 8-byte length each (12 % of the per-cycle lines).
5. Text: 7.8 MB; `dc*` 1.56 MB, **the initial-settle functions `icochunk_*`/`setchunk_*`/`icoloop`/`setloop`/`init*`/`wi*_init` 2.9 MB
   (38 % of the text) run once**, `crun*` 0.69 MB; the hot functions (dc/crun/ccm/dw/u0) are 2.5 MB = 606 pages of 4 KB, in runs of
   hundreds of KB between cold ones (622 pages touched): the iTLB (512 L2 entries) cannot hold them; Verilator's 1.7 MB fits.

## 2. What changed (all on by default, each with a generation-time switch)

Commits on `lane/v8-l1d` (base 2186397f):

| commit | change | switch to turn it off |
|---|---|---|
| 1c8c3358 | **Region padding**: the cluster-output blocks were padded to a multiple of 16 bytes with an explicit `re<k>` array (half of the 32 KB region). Now only the next block's alignment is padded (`region::pads`); the snapshot of N bytes reads into the next block, which nobody writes during the run, and the mask is only read at the cluster's own bits. The last block keeps its padding so its snapshot stays inside the struct. | `CARC_REGION_PAD=1` |
| 20a9d9c7 | **Layout**: fusion locals no longer get a hot slot in their cluster's neighbourhood (the fuse analysis moved before the field layout; a local is cold); the variables a clocked unit reads or writes (touched on every cycle) form the first class of the non-block fields, then the rest, each by size class and cluster rank as before (`fieldorder::sort_fields(.., hot)`). | `CARC_LAYOUT_ARMS=0` (class), `CARC_LAYOUT=old` (everything) |
| c0a31b7e | **Coverage locals**: a variable the cluster assembles from constant-position part writes (bit selects `assign x[i] = ..`, `Slice` with a constant lsb) and reads only after the last bit is written is a local like the whole-write ones (`fuse::part_io` + the coverage walk in `stat.rs`). BlackParrot: +9 356 locals (9 883 candidates). Every writer and every reader is an inlined unit of the one cluster, every writer a straight-line body, every reader after the unit that completes the coverage; a part write through a variable index, a member, an unpacked element or a non-blocking write disqualifies. | `CARC_NO_COVER_LOCALS=1` |
| a82564ba | **NBA queue pending bits**: `s.qp` (5 words on BlackParrot): a push (`fast::qpend`, six emit sites) sets the bit of its queue, the `ccm` commit tests it instead of `s.q<v>.is_empty()` and clears it. Only for the top Definition's `s` (another Definition's `q<v>` numbering is its own); a push through another prefix after the field was sized is a generation-time assertion. | `CARC_NO_QPEND=1` |
| a82564ba | `#[cold]` on the once-run settle functions (`icochunk_*`, `setchunk_*`, `icoloop*`, `setloop*`): 504 functions into `.text.unlikely`. | `CARC_NO_COLD=1` |
| 69ef4e9a | **Bug found on the way (also in the base)**: a module variable that a class or package body names by an upward path was still a fusion local when its writer was a whole `assign` (`class` task printed `z=111 bad 111` for `assign z = {..}`): the variable never reached the storage the task reads. Variables in `carc_opt::deadstore::externally_referenced` are blocked. Found because the coverage pass turned the old test `class_method_reads_module_variable_driven_by_static_logic` red; the whole-write form got its own test. | none (a fix) |

Tests (`crates/carc-codegen-native`): `region::only_the_alignment_of_the_next_block_is_padded`, `fieldorder::hot_variables_come_before_the_others_of_any_size`,
`static_path::bit_assembled_wires_are_locals_once_covered` (native equals the interpreter, one wire more is a local than with the switch off; `tests/sv/fuse_cover.sv`
has a wire with an undriven bit and one a flop reads, which stay stored), `static_path::array_queues_have_pending_bits` (equal to the interpreter with and without; no bit with the switch),
`parity::class_method_reads_module_variable_written_whole_by_static_logic` (red on the base: `z=111`).

### Census after the changes (same method, gen-only, same 1 655 clusters)

| | base | after |
|---|---:|---:|
| `D0` bytes | 187 136 | 172 880 |
| region padding bytes | 16 123 | about 2 000 |
| fusion locals | 1 923 | 11 279 (+9 356) |
| expected distinct fixed-offset lines per cycle (model, 1.2) | 880.7 | 673 (-23.6 %) |
| of which queue headers | 104 | 103 in the static model: the commit test is now conditional, so the model no longer sees the saving; measured below |

## 3. Measurements

Pinned to CPU 17 (the SMT sibling of CPU 1, which runs the v67 integration gates: the host is loaded and L1d, L2 and the execution
ports are shared, so single runs vary by 25 %: the rule of v8-bpperf4 holds, differences under 4 % are not claimed), `perf stat` user-mode, interleaved
runs, **min / median** over the runs. Builds: BlackParrot 3 (base, s2 = the first four rows of the table above, s3 = all), Vortex 2, VeeR-EL2 2, OpenTitan 2 (the base and the final of
each; the lane's cap counted the final ones). stdout of every design identical to the base (and to Verilator where it was before: BlackParrot's known comb-NBA divergence unchanged).

BlackParrot dhry, 9 interleaved runs (`ab-s3b.txt`):

| | base | final (s3) | Verilator |
|---|---:|---:|---:|
| instructions | 33.67 G | 33.41 G (-0.8 %) | 29.65 G |
| cycles, min / median | 13.78 / 16.91 G | 13.97 / 14.59 G | 10.37 / 11.87 G |
| cycles / Verilator (min, median) | 1.33, 1.43 | 1.35, 1.23 | |
| L1d load misses | 339 / 438 M | **265 / 315 M (-22 % / -28 %)** | 62 / 199 M |
| L2 data accesses | 392 / 496 M | 311 / 369 M | 71 / 223 M |
| iTLB misses | 1.9 / 7.2 M | 1.2 / 4.0 M | 0.0 M |
| frontend stall cycles | 2.77 / 5.12 G | 2.88 / 3.34 G | 1.20 / 2.20 G |
| branch misses | 38 / 50 M | 39 / 45 M | 17 / 18 M |
| text | 7 787 652 B | 7 596 868 B (-2.5 %) | |

Per step (3 interleaved runs each, `ab-s2.txt`, `ab-s3.txt`, min): base 372 M L1d / 15.76 G cycles; s2 (region padding, layout, coverage locals) 296 M / 15.21 G; s3 (+ queue bits, cold) 283 M / 14.56 G.
The first four changes take 21 % of the L1d misses (the model said 22 % of the lines); the queue bits and the cold attribute 4 % more; text 7.79 -> 7.58 MB for the locals and the padding (the cold attribute does not change the size).

**The L1d misses were not the cycle gap.** 74 M fewer misses (-22 %) leave the *minimum* cycle count unchanged (13.78 -> 13.97 G, inside the noise) and move the median by -14 %: in the quiet limit the L2-hit misses are overlapped
(the prior lane's "310 M misses x 10 cycles = the 3.3 G gap" was an estimate, not a measurement). What is measurable is that the layout is less sensitive to the loaded host.
The same top-down counters on the final binary (`perf stat -M`, one run each) say where the 3.4 G cycles go:

| share of dispatch slots | ours | Verilator |
|---|---:|---:|
| retiring (ops dispatched) | 44.8 % | 49.8 % |
| frontend, no ops delivered | **45.4 %** (latency 19.2 %, bandwidth 26.5 %) | 36.8 % (11.2 %, 24.2 %) |
| backend stalls | 9.5 % | 13.2 % |
| mispredicted branches | 42 M | 20 M |
| op-cache / i-cache fetch miss ratio | 82 % / 60 % | 77 % / 80 % |

14.5 G more empty frontend slots than Verilator = 2.4 G cycles of the 3.4 G gap; the frontend *latency* part (8 points = 1.1 G cycles) is the one a code-size change would reach (hot code per cycle: `dc` 1.56 MB + `crun` 0.69 MB, against an
L2 of 1 MB, so the instruction misses go to L3; Verilator's 1.7 MB in all: this is a hypothesis the counters here do not prove). The rest is instruction count (+3.8 G instructions = about 1.4 G cycles) and 22 M extra branch misses (about 0.4 G).

Vortex:mini sgemm (`+iterations=2`, 5 runs, `ab-vx.txt`):

| | base | final | Verilator |
|---|---:|---:|---:|
| instructions | 139.9 G | 138.9 G | 166.9 G |
| cycles, min / median | 59.27 / 59.33 G | 57.93 / 58.21 G (-2.3 %) | 58.00 / 58.31 G |
| cycles / Verilator | 1.022 / 1.017 | **0.999 / 0.998** | |
| L1d load misses | 1 928 M | 1 526 M (-21 %) | 160 M |
| text | 2 974 863 B | 2 973 247 B | |

VeeR-EL2 dhry (5 runs, `ab-ve.txt`): cycles 13.84 -> 13.55 G (ratio to Verilator 0.650 -> 0.636), instructions 44.96 -> 44.43 G, L1d misses 80 -> 23 M. No worse.
OpenTitan hello (7 runs, `ab-ot.txt`): cycles 6.21 -> 6.21 G (0.149 -> 0.149 of Verilator), instructions 15.32 -> 15.33 G, L1d misses 192 -> 176 M. No worse (it keeps its dispatch tables; none of the changes reaches it except the layout).

## 4. Targets and what is left

* BlackParrot <= 1.0x Verilator cycles: **not reached** (1.35x min, 1.23x median of the 9 runs; 1.33x before). Vortex sgemm <= 0.9x: **not reached** (0.999x; was 1.022x). VeeR-EL2 and OpenTitan: no worse.
* The L1d hypothesis is refuted as the main cycle gap (above); the frontend is (45 % of the slots empty, 8 points more than Verilator in latency).
* Next (ordered): (1) hot code per cycle: the clocked arms (`crun`, 0.69 MB, every cycle) and the per-unit change compare they carry; hot/cold splitting of the cluster functions by a profile would reach it
  (`CARC_HOT_PROFILE` already reads the counted run); (2) the 1 841 per-unit `ch` compares of the arms for registers nothing reads outside the arm; (3) the data-dependent array reads (475 modelled accesses per cycle) are untouched by any layout;
  (4) the clocked arms' queue headers are now behind a bit, `s.dm`/`s.cm` are 6 lines.
* Not done: the narrow read of a field of a wide packed struct (the census shows the wide values are read whole only where they are copied for the change compare; the reads themselves go through `w_get`), the profile-driven layout order (the static rule gets 673 lines;
  an ideal profile order would get about 590 in the model).
