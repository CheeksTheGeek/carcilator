# v9-hpreg: EH1 hiperf +17 % cycles between 46720d3a and 5e628f7a

Base 5e628f7a (integ/v90). CPU 29 (31 idle), CPUs 28-31 for builds. EH1 hiperf dhry `+iterations=1500`, LRM default (four-state), TRST testbench (`v9-eh1c/work`).
Models: `CARC_GEN_ONLY=1` generator output, then `cargo build -p n_top` with the harness flags (free generated-crate rebuilds; the split crate is 90 MB of
source, so function alignment is not applied and `sshare` is). Cycles are min / median of interleaved runs with Verilator in the same set; instructions are exact.
stdout md5 of every Carcilator build is identical (`2cfce01d`).

## 1. Confirmed
| | instructions | cycles min (med), 11 runs | branch misses | Verilator cycles min |
|---|---:|---:|---:|---:|
| 5e628f7a default | 58.654 G | 28.38 (29.76) | 75 M | 14.79 |
| v9-gatebud final (46720d3a) | 57.450 G | 24.54 | 36 M | 15.20 |

## 2. Culprit: the gate pass is silently off (v87 dlayout rule 1, `cx` narrowing)
The off-switch scan (same generated tree, one switch each, instructions G / cycles min of 5, gate census on):

| switch | instr | cycles | branch misses | text MB |
|---|---:|---:|---:|---:|
| default | 58.654 | 29.21 | 81 M | 21.7 |
| `CARC_NO_ALIGN_FN` (not applied: >64 MB source) | 58.653 | 28.76 | 75 M | 21.7 |
| `CARC_NO_CX_NARROW` | 57.862 | **25.83** | 56 M | 20.9 |
| `CARC_NO_QX_ORDER` | 58.654 | 28.41 | 77 M | |
| `CARC_NO_XCHG` | 58.645 | 28.08 | 69 M | |
| `CARC_NO_POW_DEFINED` + `CARC_NO_POW2` | 58.653 | 28.42 | 73 M | |
| `CARC_NO_XFIELD` | 59.203 | 26.78 | 35 M | 21.5 |
| `CARC_NO_TBQ` | 58.654 | 28.96 | 80 M | |
| `CARC_NO_SSHARE` | 58.287 | 28.60 | 84 M | 25.2 |

The generated trees differ in more than the counter type: with the narrowing the log has two plan passes, without it three (a `gate round`), 4 746 against 3 909
X-present sets, 91.4 MB against 87.2 MB of source, 2 788 clusters. `gate::decide` picks `Mode::Big` from `state_bytes` of the first emission
(`BIG_STATE_BYTES` = 64 KB, calibrated with `u32` counters). The narrowing shrank the hiperf state from 75 878 to **61 640 bytes**, under the threshold: the
pass switched off and the design fell back to the cap-0-like plan (v9-eh1c: 2 743 clusters, 36 G cycles then; here 2 788 clusters). `ls_bad_status2.stli_other`
418 M against 309 M and `ic_tag_hit_miss` follow the plan, not the counter width. (v9-dlayout measured the narrowing on EL2/E902/EH2 only, whose gate state is far
from the threshold.)

## 3. Fix (e40e2f94)
`gate::state_bytes` counts the `cx` field as 4 bytes per entry however narrow it is, so the mode decision keeps the calibration it was made with. The narrowing itself
stays. EH1 asic is Big before and after (census 72 402 and 94 418 B in its two emissions) and its generated source is byte-identical before and after (md5 of all crates).
Not re-checked in this lane: EL2, E902, EH2 (a design whose state lies between the old and the new size is the only one whose mode can change; the narrowing is 3 bytes per set). Unit test `the_state_size_counts_scalars_and_arrays` (red before: the narrow `cx` changed the size).
Hiperf census after: `state 75878 bytes, mode Big`.

| EH1 dhry 1500 | instr | cycles min (med), 11 interleaved | Verilator min (med) | cycles / Verilator |
|---|---:|---:|---:|---:|
| hiperf default before | 58.654 G | 30.39 (33.07) | 15.85 (17.27) | 1.917 |
| hiperf after the fix | 57.862 G | 27.95 (30.02) | 15.85 (17.27) | 1.763 |
| hiperf, fix + `CARC_NO_XFIELD` | 58.485 G | 26.31 (29.06) | 15.85 (17.27) | 1.660 |
| asic (identical source before/after) | 49.459 G | 22.14 (22.41) | 12.55 (13.00) | 1.764 |

(The host was noisier than in v9-gatebud's set: Verilator min 14.8-15.9 G on hiperf against 15.20; compare ratios.) Instructions 58.654 -> 57.862 G (-1.3 %), cycles -8.0 % (min) / -9.2 % (median), branch misses 92 -> 73 M.

## 4. Not done: the remaining gap is `xfield` (v89), about 6 % of hiperf cycles
With the gate back on, `CARC_NO_XFIELD=1` takes hiperf from 27.95 to 26.31 (min of 11) and from 73 M to 37 M branch misses, at +0.6 G instructions: the field-grain guard
(`if cx != 0 { plane tests } else { 0 }`) adds a second, data-dependent branch to each of the 2 435 guarded clusters. Its wins (BlackParrot -22 % cycles, Vortex/OpenPiton -1 to -2 %)
are on designs with partially X outputs of wide variables; no static criterion that separates those from EH1 was measured in this lane (it would need a BlackParrot rebuild per
experiment), so the rule is left as it is. Candidate for a follow-up: gate the refinement per cluster on the width of the refined variables.
