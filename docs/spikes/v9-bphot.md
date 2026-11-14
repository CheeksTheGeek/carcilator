# v9-bphot: BlackParrot 1x1 cmark 3.17x -> 3.07x Verilator's cycles (the size rule of the shared bodies)

Base 5a2cb5a7 (main + v9-c906hot). BlackParrot 1x1 cmark `+init_mem=prog.mem +iterations=1`, LRM default (four-state), `--comb-nba-blocking`, the harness command line of
`BlackParrot/1x1` (`tools/bench/v9hot/gen.py BP`, then the crate build it does). Cycles are `cycles:u`, **min / median of 11 interleaved runs on CPU 5** (21 idle), Verilator 5.053 in the
same set; instructions exact. stdout md5 (without the `$finish` line) is equal in every Carcilator row. CPUs 4-7,20-23. Scratch `/mnt/ssd/carc-lanes/v9-bphot` (deleted at hand-back).
(The 17.35 G cycles / 21.27 G instructions of v9-xfgate are not this workload: its Verilator row was 4.885 G cycles / 14.1 G instructions; the run here is 13.8 G / 40.6 G for Verilator,
the v9-xfield workload. The ratio shape is the same: 3.2x the cycles at 1.53x the instructions.)

## 1. The numbers

| | cycles G min / med | instructions G | cycles / Verilator | instr / Verilator |
|---|---|---:|---:|---:|
| Verilator | 13.74-13.81 / 13.85-13.97 | 40.586 | 1 | 1 |
| base (5a2cb5a7) | 43.64-43.91 / 44.00-44.22 | 62.116 | **3.17-3.20x** | 1.530x |
| **size rule 56 MB (this lane)** | **42.37 / 42.54** | 71.632 | **3.07x** (med 3.06x) | 1.765x |

Top-down (`tools/bench/v9cyc/td.py`, 3 runs per counter group, per 1 000 instructions):

| | Verilator | base |
|---|---:|---:|
| IPC | 2.93 | 1.39 |
| slots: retiring / bad-spec / frontend / backend % | 49.8 / 1.3 / 34.7 / 14.0 | 23.1 / 4.6 / **67.9** / 4.3 |
| L1i fills from beyond L2 (`ic_cache_fill_sys`) | 0.33 | **34.2** |
| L1i fills from L2 | 76.2 | 76.5 |
| L1i misses | 96.2 | 126.7 |
| branch mispredicts | 0.42 | **6.47** |
| `bp_de_redirect` | 0.13 | 7.44 |
| L1d load misses | 2.15 | 13.2 |

The L2 hits are the same; what differs is the fills from beyond the L2: Verilator's code fits the 1 MB L2, ours does not (the same picture as C906 before v9-c906hot).
Cycles come from the front end (68 % of the slots), the data side is 4 % of the slots.

Events by symbol class (`perf record` at 1 000 003 instructions, 1 009 L1i sys fills, 20 011 mispredicts; % of samples): `dw<w>` (dirty walk with the inlined `dc` clusters) is 42 % of
the instructions, 39 % of the L1i fills beyond L2, 36 % of the mispredicts and 31 % of the L1d misses; `u_s` 11 / 12 / 15 %; `crun` 7 / 13 / 17 %; `dc_x` 6 / 8 / 8 %; `dc` 9 / 7 / 5 %;
`cra` 2 / 4 / 3 %. Cycles by class: dw 38.8, `u_s` 12.2, `crun` 12.0, `dc_x` 7.0, `dc` 7.0, `cra` 3.3, `_f` 2.5.

## 2. Executed footprint (`ss.c` single-step census, 5 windows of 8 M instructions = 58 simulated cycles each, from 6 s into the run; `fpx.py`)

| class | exec KB / window | 64 B-line KB | functions | % dyn instr | text KB |
|---|---:|---:|---:|---:|---:|
| `dw` (31 `dc` inlined) | 283.6 | 325.4 | 14 | 38.1 | 1 574 |
| `dc_x` | 126.8 | 170.7 | 129 | 6.6 | 3 990 |
| `u_s` | 138.2 | 167.2 | 654 | 12.9 | 3 614 |
| `crun` | 68.1 | 97.0 | 14 | 7.1 | 799 |
| `dc` (not inlined) | 70.6 | 76.9 | 91 | 8.9 | 231 |
| `cra` | 25.9 | 36.6 | 53 | 2.8 | 182 |
| `_f` | 21.6 | 29.3 | 19 | 4.4 | 201 |
| other (`static_eval`, `ccm`, `xat`, `u`, runtime) | ~47 | ~68 | | | |
| **total** | **782** | **971** | | | |

Iterations are alike (146 k of 188 k instruction addresses run in every window; the sweep covers the footprint every simulated cycle: 0.7 executions per address per cycle).
971 KB of lines is the C906 number after v9-c906hot (985 KB), 1.2x the L2 with the data: a cyclic sweep. 50 % of the dynamic instructions are in 145 KB, 90 % in 436 KB.

Source census (`census.py`, classes up to digits): 62.9 MB of generated source before sharing (the decision size; the crates total 61.6 MB), `_s` 19 978 bodies / 13.1 MB / **1 238 distinct
up to digits**, `_f` 19 978 / 9.9 MB / 1 388, `dc` 1 620 / 7.2 MB / 1 151, queue units 33 912 / 5.7 MB / 304, `u` 20 966 / 5.5 MB / 293, `dc_x` 1 488 / 2.3 MB / 981, `crun` 14 / 1.3 MB,
`cra` 132 / 0.9 MB / 120. The generated source is **62 857 990 bytes against the 64 MiB (67 108 864) of the sharing rule of v9-sshare / v9-c906hot**: BlackParrot was the one design 2 MB under it.

## 3. Size rule forced (`CARC_SSHARE_MIN=0`: the v9-c906hot passes, `_s` bodies, queues, clocked arms, on every design)

| design (source) | shared units | base cycles min G | forced | forced / base | instr base -> forced G |
|---|---|---:|---:|---:|---|
| E902 cmark (32.1 MB), v9-sshare | | 11.320 | 11.528 | +1.9 % | +1.2 % |
| EH1 asic dhry 1500 (37.6 MB) | 7 042 of 13 058 | 17.290 | 18.178 | **+5.1 %** | 42.86 -> 44.85 |
| EL2 dhry 300 (48.1 MB) | 11 971 of 17 706 | 3.504 | 3.744 | **+6.9 %** | 9.013 -> 9.582 |
| **BlackParrot 1x1 cmark (62.9 MB)** | 10 655 of 19 972 | 43.64 / 43.91 (two sets) | **42.37 / 42.19** | **-3.5 % / -3.2 %** (med -3.1 % / -3.4 %) | 62.12 -> 71.63 (+15 %) |
| EH2 asic (98 MB), EH1 hiperf (97 MB), C906 (114 MB) | | already on (v9-c906hot: -3 to -31 %) | | | |

The pass pays from a footprint over the L2 and costs 5-15 % instructions and the table loads below it. Footprint with the pass forced on BlackParrot: 971 -> 929 KB of lines (`u_s`
167 -> 65 KB + the shared bodies `shs` 51 KB, 654 -> 154 + 88 functions; total exec 782 -> 747 KB); the executed code is dominated by `dw`/`dc`/`dc_x` (480 KB of 782), which are
unique logic (only 15 % copies in v9-c906hot) and which no sharing shrinks, which is why a 4 % smaller footprint gives 3.5 % and not C906's 31 %.

## 4. What landed (commit "sshare: size rule 56 MB")

`sshare::MIN_BYTES` 64 MiB -> **56 MiB** (`CARC_SSHARE_MIN=<bytes>` unchanged, `CARC_NO_SSHARE=1` off switch). The crossover measured above lies between EL2 (48.1 MB, +6.9 %) and BlackParrot
(62.9 MB, -3.5 %); 56 MiB is the middle of the gap. The size is the proxy for the executed footprint; a footprint-based rule would need a measurement the generator does not have.
Only BlackParrot 1x1 changes mode (the other designs of the set are below 48 MB or above 64 MB): **BlackParrot 3.174x -> 3.073x cycles (min), 3.183x -> 3.063x (median)**, instructions +15 %.
Tests: `sshare::tests::the_size_rule_follows_the_measured_designs` (the seven measured sizes against the rule); the correctness reducers of the passes are unchanged and green with
`CARC_XB_CHECK=1` (`the_four_state_bodies_of_instances_of_one_module_are_one_function`, `the_queues_of_indexed_writes_are_places_of_the_shared_four_state_bodies`,
`the_clocked_arms_of_instances_of_one_module_are_one_function`: native == interpreter, structural `shs`/`shc` counts, unsafe variants differ); they force the size with `CARC_SSHARE_MIN=0`.
Also: `CARC_NATIVE_LOG=1` prints `generated source N bytes before the shared bodies` (the decision size), `tools/bench/v9hot/gen.py` knows `BP`, `EH1`, `EH1A`.

## 5. Negative experiments (BlackParrot cmark, builds of the generated crate of the base, 11 interleaved unless noted)

| variant | cycles min / med G | instr G | verdict |
|---|---|---:|---|
| base (function alignment 128 B) | 43.64 / 44.00 | 62.116 | |
| no function alignment (the 64 MB align rule: BP is 62.9 MB, so it is aligned) | 44.06 / 45.21 (+1.0 % / +2.7 %) | 62.116 | negative: alignment pays |
| alignment 64 B | 44.11 / 44.36 (+1.1 % / +0.8 %) | 62.116 | negative |
| `n_top` (dw/dc/crun) at opt-level 1 (7 runs) | 53.82 / 54.23 (+23 %) | 64.142 | negative |
| `n_top` at opt-level `s` (7 runs) | 61.02 / 62.13 (+39 %) | 67.542 | negative: code size is not the problem, code quality is |
| size rule forced, bodies >= 1 000 bytes only (`CARC_SSHARE_S_MIN=1000`) | 44.45 / 45.21 (+2.0 % / +2.9 %) | 63.591 | negative: less footprint saved, the call cost stays; the default 400 is better |

## 6. Per-change table (min / median of 11 interleaved, Verilator in the same set)

| workload | cycles G min / med | instr G | cycles / Verilator min / med | instr / Verilator | stdout |
|---|---|---:|---|---:|---|
| BlackParrot 1x1 cmark 1: Verilator | 13.790 / 13.888 | 40.586 | | | |
| BlackParrot base | 43.767 / 44.206 | 62.116 | 3.174x / 3.183x | 1.530x | equal |
| **BlackParrot this lane** | **42.372 / 42.542** | 71.632 | **3.073x / 3.063x** | 1.765x | equal |
| EH1 hiperf dhry 1500 (97 MB: unchanged by construction, same generator output) | 24.868 / 25.012 vs Verilator 15.788 / 16.135 | 57.850 vs 41.766 | 1.575x / 1.550x | 1.385x | equal |
| EH1 asic dhry 1500 (37.6 MB: unchanged) | 17.290 / 17.334 vs 11.343 / 11.432 | 42.860 vs 39.069 | 1.524x / 1.516x | 1.097x | equal |
| EL2 dhry 300 (48.1 MB: unchanged) | 3.504 / 3.522 vs 3.654 / 3.677 | 9.013 vs 9.927 | 0.959x / 0.958x | 0.908x | equal |
| E902 cmark 2 (32.1 MB: unchanged) | 10.617 / 10.632 vs 10.665 / 10.859 | 28.474 vs 30.209 | 0.995x / 0.979x | 0.943x | equal |

EH2 asic dhry and C906 (both above 64 MB) are not touched by the change. EL2 and EH1 asic are the "base" rows of section 3 (their generated crates are the same under the rule).

## 7. What is left

BlackParrot is at 3.07x with its footprint dominated by the unique `dw`/`dc` code (480 KB of 782 KB executed, 42 % of the instructions, 39 % of the L1i sys fills); `crun`'s `match` dispatch
carries 17 % of the mispredicts at 7 % of the instructions. The remaining gap needs a smaller code shape per cluster (lower opt-level is much worse: the code that exists is already
needed), not more sharing.
