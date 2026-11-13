# v9-eh1c: EH1 asic and hiperf at the LRM default, wire folding in big mode

Base 6f125f0e (+ rule 3164176b). CPUs 4-7,20-23 for builds, cycles on CPU 5 (21 idle), min and mean of interleaved runs, Verilator re-measured in the same set.
Instructions:u are exact (deterministic); cycles are noisy (about 1 %). EH1 dhry `+iterations=1500`, TRST testbench `v9-eh1/work3`.

## 1. Attribution at the base (instructions:u, G)
| EH1 dhry | default (4-state) | `--x-initial 0` | `--two-state` | Verilator |
|---|---:|---:|---:|---:|
| asic | 53.730 | 48.294 | 42.733 | 39.069 |
| hiperf | 65.623 | 56.193 | 36.294 | 41.767 |

Cycles (min of 11, default): asic 19.57 G against Verilator 11.47 G; hiperf 26.96 G against 15.62 G.
Finding: the gate (wire-folding) pass in `Mode::Big` (state struct above the big threshold; default, no profile) folded a wire with one read site and any
expression (`max_single = usize::MAX`). The reader then wakes on every input of the expression instead of on the wire, and the expression is
recomputed in the reader. Pass-off and copy-only builds (`CARC_NO_GATE=1`, `CARC_GATE=copy`) were cheaper than the pass itself.

## 2. Scan (default, instructions G; asic / hiperf)
`cap n` = a one-site wire folds when its expression has at most n operations (`CARC_GATE_SINGLE=n`).
| variant | asic | hiperf | hiperf cycles (min of 3-7) | hiperf text |
|---|---:|---:|---:|---:|
| old Big (cap infinite) | 53.73 | 65.62 | 27.0 | 18.7 MB |
| pass off | 53.01 | 62.15 | 36.9 | 25.0 MB |
| copy only | 49.75 | 61.80 | 36.2 | |
| cap 0 (commit 3164176b) | 49.75 | 61.80 | 36.0 | 24.9 MB |
| cap 1 | 52.57 | 61.36 | 25.6 | 19.7 MB |
| cap 2 | 53.37 | 61.69 | 28.5 | |
| cap 4 | 53.68 | 61.81 | 24.8 | 19.1 MB |

Two-state hiperf: 36.29 G with the pass, 27.06 G with it off; `--x-initial 0` hiperf: 67.3 G with the pass forced on, 56.2 G off (the pass is not active there by default).

**Cliff.** Cap 0 (and pass off, copy only) is the instruction minimum on asic (-7.4 %) and -5.8 % on hiperf, but hiperf cycles go up 31 %
(27.3 -> 36.0 G min of 11; branch misses 52 M -> 203 M, spread flat over 268 `dc` units; the generated crate has 2743 `dc` functions instead of 266 and
6 MB more text: the executed footprint leaves the cache/BTB). Instructions alone would have shipped a 31 % cycle regression, so the committed default is cap 1.
Caps 1 and 4 keep the footprint (hiperf -6.5 % instructions, -4 % min / -6.5 % mean cycles); cap 1 also gains 2.2 % instructions on asic (cap 4: 0 %).

## 3. Final rules
1. Four-state big mode: one-site wire folds with at most one operation (cap 1); `CARC_GATE_BIGSINGLE=1` restores the old behaviour. Reducer
   `big_mode_wire_folding_keeps_one_site_arithmetic_wires` (xspec, `CARC_XB_CHECK=1`; red with `CARC_GATE_BIGSINGLE=1`, verified).
2. Two-state design (every definition two-state): cap 0; `CARC_GATE_TS_CAP1=1` gives the four-state cap. Reducer
   `big_mode_two_state_keeps_every_one_site_arithmetic_wire` (red with `CARC_GATE_TS_CAP1=1`, verified). Keeping a wire is always sound: no unsafe variant.

## 4. Per-change table (final binary 67a406e9, instructions G; cycles = min of 11 interleaved, CPU 5; stdout md5 identical to base in every run)
| design / mode | base instr | new instr | change | base cycles | new cycles | Verilator instr / cycles | base / Ver (instr, cyc) | new / Ver (instr, cyc) |
|---|---:|---:|---:|---:|---:|---:|---|---|
| EH1 asic default | 53.730 | 52.574 | -2.2 % | 19.68 | 19.71 | 39.069 / 11.73 | 1.375, 1.677 | 1.346, 1.679 |
| EH1 hiperf default | 65.623 | 61.360 | -6.5 % | 26.97 | 25.87 | 41.767 / 15.76 | 1.571, 1.711 | 1.469, 1.641 |
| EH1 hiperf two-state | 36.294 | 27.182 | -25.1 % | 11.12 | 8.77 | | 0.869 | 0.651 |
| EH1 asic x0 / two-state | 48.294 / 42.733 | unchanged | 0 | | | | | |
| EH1 hiperf x0 | 56.193 | unchanged | 0 | | | | | |
| E902 cmark default (`+iterations=2`) | 30.416 | 30.416 | 0 | 11.6 | 11.5 | | | |
| E902 two-state | 22.243 | 22.243 | 0 | | | | | |
| EL2 dhry default (+iterations=300) | 9.055 | 9.055 | 0 | 3.62 | 3.55 | | | |
| EL2 two-state | 6.759 | 6.759 | 0 | | | | | |

EH1 asic cycles are unchanged by the rule within noise (19.55-19.77 over runs); the gap to Verilator on EH1 asic is not closed by this lane (cycle ratio 1.68,
IPC-bound front end, see v9-cyc). Hiperf improves 4-6.5 % in cycles. The one-site cap-0 fold is the better asic instruction rule (-7.4 %) but cannot be made
default without the hiperf footprint cliff; a rule that sizes the footprint (code-size budget of the gate pass) is the follow-up.

## 5. Gates
fmt, clippy -D warnings (workspace minus carc-passes/ast/emit/sched, all targets, release) clean; `carc-opt` tests pass; `CARC_XB_CHECK=1 cargo test -p carc-codegen-native --no-fail-fast`: 174 pass, 2 fail
(`an_empty_compare_range_fails_the_wide_split_reducer`, `readers_of_four_state_copies_read_the_source_and_the_copies_leave_the_schedule`). Both fail identically with
`CARC_GATE_BIGSINGLE=1` and neither runs a big-mode design (the rule is inert there); not checked on a build of 6f125f0e. `lazyread::assertion_selects...` failed once in
a concurrent first run and passed in four reruns (flake).
