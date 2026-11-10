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
