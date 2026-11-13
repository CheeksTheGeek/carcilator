# v9-gatebud: wire folding under a code-size budget

Base 46720d3a. CPUs 4-7,20-23, cycles on CPU 5. EH1 dhry `+iterations=1500`.

## 1. The cliff (found)
Hiperf, four-state default, `CARC_GATE_SINGLE=0` (cap 0) against the shipped cap 1 (same binary, generation-time switch):

| | cap 1 | cap 0 |
|---|---:|---:|
| static units after the gate pass (flattened plan) | 19 093 | 33 453 |
| clusters (mincut) | 1 319 | 2 743 |
| `dc` functions inlined (`always`) / outlined | 998 / 321 | 2 392 / 351 |
| `dc_x` (slow path) source | 1.66 MB | 3.70 MB |
| text | 19.7 MB | 24.9 MB |
| instructions | 61.36 G | 61.80 G |
| cycles | 26.2 G | 36.0 G |
| `ex_ret_brn_misp` | 66 M | 206 M |
| `ex_ret_brn_ind_misp` (indirect) | 14 M | 189 M |

The extra branch misses are all indirect: `stat.rs::dispatch_seq_dw` uses the bit-test dirty-walk words (a direct call behind each
bit test, groups of 8) only up to `DW_SEQ_MAX = 2048` clusters; above it each dirty word dispatches through a table of function
pointers indexed by the first set bit (data dependent: mispredicted). Cap 1 has 1 319 clusters (bit tests), cap 0 has 2 743 (table).
Not the crate split, not the huge-text remap (both remap fine: 20.9 / 23.1 MB), not inlining of `dc` (more are inlined at cap 0).
