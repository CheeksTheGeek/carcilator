# RTLMeter results: Carcilator native vs Verilator

Date: 2026-11-07. Commit: carcilator 16453e5 (main). Previous run: 2026-11-05 (commit 68bbbf1).
Data: runners A and B (rm/A.jsonl, rm/B.jsonl; stream A 16 GB cap, stream B 40 GB cap), 424 JSONL records. Configs: 39 across 18 designs.

Verilator baseline sections below are carried unchanged from the 2026-11-05 run; they were not re-measured. The Carcilator status and Blockers sections are also carried from 2026-11-05 (this run was native-only, so it does not refresh lint or interp status).

## Config-level summary

- Configs passing and faster on every test (stdout identical): 10
- Configs passing and slower on every test (stdout identical): 9
- Configs mixed (some cases faster, some slower, all identical): 13
- Configs failing (build failed/killed, run timed out, or stdout differs): 7

Per case, 151 table rows (one per config x test, plus one row per config whose build failed): 71 passing and faster, 60 passing and slower, 20 not passing, not identical, or with an undefined ratio.

Ratio = our CPU s / Verilator CPU s (below 1.00 is faster). A ratio of n/a means Verilator's CPU time rounds to 0.00 s. Change = new ratio minus 2026-11-05 ratio.
Census = final static schedule from the native build record. Build peak MB is the build process peak memory.

The 2026-11-05 config counts as recomputed from its own NATIVE table are {'faster': 8, 'slower': 9, 'mixed': 9, 'failing': 13}. The numbers match the 8 / 9 / 9 / 13 stated in that run's header.

## Config-level changes since 2026-11-05

| config | category 2026-11-05 | category 2026-11-07 | build 2026-11-05 | build 2026-11-07 |
|---|---|---|---|---|
| XuanTie-E902:default | slower | faster | pass | pass |
| BlackParrot:1x1 | slower | failing | pass | pass |
| BlackParrot:2x2 | mixed | failing | pass | pass |
| OpenPiton:2x2 | failing | mixed | diagnostic | pass |
| Caliptra:default | slower | failing | pass | pass |
| XiangShan:mini-chisel6 | failing | slower | diagnostic | pass |
| XiangShan:mini-chisel3 | failing | mixed | diagnostic | pass |
| NVDLA:default | failing | mixed | timeout | pass |
| OpenPiton:4x4 | failing | mixed | diagnostic | pass |
| Vortex:sane | failing | mixed | diagnostic | pass |
| BlackParrot:4x4 | failing | failing | rc=137 | pass |
| XiangShan:default-chisel6 | failing | slower | diagnostic | pass |
| XiangShan:default-chisel3 | failing | slower | rc=137 | pass |
| HammerBlade:16x8 | failing | failing | rc=137 | pass |
| Vortex:huge | failing | faster | rc=137 | pass |
| OpenPiton:8x8 | failing | failing | rc=137 | pass |

## NATIVE_ONLY table (per config, per test)

| config | test | build | stdout = Verilator | our CPU s | Verilator CPU s | ratio | ratio 2026-11-05 | change since 2026-11-05 | run status | build wall s | build peak MB | census | cause |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| XuanTie-C906:default | cmark | pass | yes | 20.94 | 37.99 | 0.55 | 0.49 | +0.06 | pass | 59.9 | 4519 | schedule has 42732 static units (ico 0, comb 35777, clocked groups 811), 5 of 45720 dynamic, 0 forced dynamic | - |
| XuanTie-C906:default | hello | pass | yes | 0.02 | 0.06 | 0.33 | 0.17 | +0.16 | pass | 59.9 | 4519 | schedule has 42732 static units (ico 0, comb 35777, clocked groups 811), 5 of 45720 dynamic, 0 forced dynamic | - |
| XuanTie-C906:default | memcpy | pass | yes | 25.51 | 38.63 | 0.66 | 0.62 | +0.04 | pass | 59.9 | 4519 | schedule has 42732 static units (ico 0, comb 35777, clocked groups 811), 5 of 45720 dynamic, 0 forced dynamic | - |
| XuanTie-C910:default | cmark | pass | yes | 37.74 | 61.39 | 0.61 | 0.56 | +0.05 | pass | 327.0 | 3852 | schedule has 237702 static units (ico 0, comb 216552, clocked groups 5154), 8 of 279415 dynamic, 0 forced dynamic | - |
| XuanTie-C910:default | hello | pass | yes | 0.16 | 1.38 | 0.12 | 0.13 | -0.01 | pass | 327.0 | 3852 | schedule has 237702 static units (ico 0, comb 216552, clocked groups 5154), 8 of 279415 dynamic, 0 forced dynamic | - |
| XuanTie-C910:default | memcpy | pass | yes | 46.57 | 70.99 | 0.66 | 0.63 | +0.03 | pass | 327.0 | 3852 | schedule has 237702 static units (ico 0, comb 216552, clocked groups 5154), 8 of 279415 dynamic, 0 forced dynamic | - |
| XuanTie-E902:default | cmark | pass | yes | 123.80 | 164.78 | 0.75 | 1.08 | -0.33 | pass | 23.3 | 1441 | schedule has 12818 static units (ico 0, comb 11576, clocked groups 95), 5 of 13782 dynamic, 0 forced dynamic | - |
| XuanTie-E902:default | hello | pass | yes | 0.01 | 0.02 | 0.50 | 1.00 | -0.50 | pass | 23.3 | 1441 | schedule has 12818 static units (ico 0, comb 11576, clocked groups 95), 5 of 13782 dynamic, 0 forced dynamic | - |
| XuanTie-E902:default | memcpy | pass | yes | 130.16 | 171.54 | 0.76 | 1.08 | -0.32 | pass | 23.3 | 1441 | schedule has 12818 static units (ico 0, comb 11576, clocked groups 95), 5 of 13782 dynamic, 0 forced dynamic | - |
| XuanTie-E906:default | cmark | pass | yes | 81.71 | 98.98 | 0.83 | 0.74 | +0.09 | pass | 33.9 | 3314 | schedule has 30906 static units (ico 0, comb 28497, clocked groups 636), 6 of 33057 dynamic, 0 forced dynamic | - |
| XuanTie-E906:default | hello | pass | yes | 0.04 | 0.07 | 0.57 | 0.62 | -0.05 | pass | 33.9 | 3314 | schedule has 30906 static units (ico 0, comb 28497, clocked groups 636), 6 of 33057 dynamic, 0 forced dynamic | - |
| XuanTie-E906:default | memcpy | pass | yes | 88.77 | 102.78 | 0.86 | 0.80 | +0.06 | pass | 33.9 | 3314 | schedule has 30906 static units (ico 0, comb 28497, clocked groups 636), 6 of 33057 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | cmark | pass | yes | 35.56 | 37.52 | 0.95 | 0.96 | -0.01 | pass | 35.4 | 2449 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | cmark_iccm | pass | yes | 36.02 | 37.18 | 0.97 | 0.96 | +0.01 | pass | 35.4 | 2449 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | dhry | pass | yes | 36.35 | 36.39 | 1.00 | 1.00 | -0.00 | pass | 35.4 | 2449 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | hello | pass | yes | 0.03 | 0.03 | 1.00 | 1.00 | +0.00 | pass | 35.4 | 2449 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EL2:default | cmark | pass | yes | 29.24 | 45.70 | 0.64 | 0.65 | -0.01 | pass | 33.5 | 2403 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:default | cmark_iccm | pass | yes | 32.36 | 50.64 | 0.64 | 0.64 | -0.00 | pass | 33.5 | 2403 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:default | dhry | pass | yes | 36.55 | 48.98 | 0.75 | 0.73 | +0.02 | pass | 33.5 | 2403 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:default | hello | pass | yes | 0.01 | 0.02 | 0.50 | 0.50 | +0.00 | pass | 33.5 | 2403 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | cmark | pass | yes | 25.29 | 50.03 | 0.51 | 0.48 | +0.03 | pass | 40.1 | 3552 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | cmark_iccm | pass | yes | 25.72 | 53.41 | 0.48 | 0.49 | -0.01 | pass | 40.1 | 3552 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | dhry | pass | yes | 31.48 | 55.03 | 0.57 | 0.57 | +0.00 | pass | 40.1 | 3552 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | hello | pass | yes | 0.02 | 0.02 | 1.00 | 1.00 | +0.00 | pass | 40.1 | 3552 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | cmark | pass | yes | 56.19 | 44.03 | 1.28 | 1.28 | -0.00 | pass | 22.1 | 1821 | schedule has 29481 static units (ico 0, comb 27447, clocked groups 1925), 3 of 31944 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | cmark_iccm | pass | yes | 68.01 | 45.28 | 1.50 | 1.51 | -0.01 | pass | 22.1 | 1821 | schedule has 29481 static units (ico 0, comb 27447, clocked groups 1925), 3 of 31944 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | dhry | pass | yes | 70.12 | 44.46 | 1.58 | 1.60 | -0.02 | pass | 22.1 | 1821 | schedule has 29481 static units (ico 0, comb 27447, clocked groups 1925), 3 of 31944 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | hello | pass | yes | 0.01 | 0.00 | n/a | n/a | - | pass | 22.1 | 1821 | schedule has 29481 static units (ico 0, comb 27447, clocked groups 1925), 3 of 31944 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| VeeR-EH1:default | cmark | pass | yes | 48.93 | 58.74 | 0.83 | 0.83 | +0.00 | pass | 22.5 | 1804 | schedule has 26552 static units (ico 0, comb 24954, clocked groups 1489), 3 of 29199 dynamic, 0 forced dynamic | - |
| VeeR-EH1:default | cmark_iccm | pass | yes | 67.90 | 60.60 | 1.12 | 1.13 | -0.01 | pass | 22.5 | 1804 | schedule has 26552 static units (ico 0, comb 24954, clocked groups 1489), 3 of 29199 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:default | dhry | pass | yes | 74.45 | 60.64 | 1.23 | 1.22 | +0.01 | pass | 22.5 | 1804 | schedule has 26552 static units (ico 0, comb 24954, clocked groups 1489), 3 of 29199 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:default | hello | pass | yes | 0.00 | 0.00 | n/a | n/a | - | pass | 22.5 | 1804 | schedule has 26552 static units (ico 0, comb 24954, clocked groups 1489), 3 of 29199 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| VeeR-EH1:hiperf | cmark | pass | yes | 43.52 | 56.81 | 0.77 | 0.76 | +0.01 | pass | 47.7 | 4688 | schedule has 73448 static units (ico 0, comb 69130, clocked groups 4209), 3 of 81295 dynamic, 0 forced dynamic | - |
| VeeR-EH1:hiperf | cmark_iccm | pass | yes | 68.44 | 54.28 | 1.26 | 1.17 | +0.09 | pass | 47.7 | 4688 | schedule has 73448 static units (ico 0, comb 69130, clocked groups 4209), 3 of 81295 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:hiperf | dhry | pass | yes | 76.16 | 55.08 | 1.38 | 1.36 | +0.02 | pass | 47.7 | 4688 | schedule has 73448 static units (ico 0, comb 69130, clocked groups 4209), 3 of 81295 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:hiperf | hello | pass | yes | 0.01 | 0.01 | 1.00 | 1.00 | +0.00 | pass | 47.7 | 4688 | schedule has 73448 static units (ico 0, comb 69130, clocked groups 4209), 3 of 81295 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:asic | cmark | pass | yes | 22.82 | 52.94 | 0.43 | 0.42 | +0.01 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | cmark_iccm | pass | yes | 16.94 | 34.52 | 0.49 | 0.50 | -0.01 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | cmark_iccm_mt | pass | yes | 27.96 | 51.46 | 0.54 | 0.53 | +0.01 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | cmark_mt | pass | yes | 35.28 | 62.74 | 0.56 | 0.48 | +0.08 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | dhry | pass | yes | 19.55 | 37.14 | 0.53 | 0.56 | -0.03 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | dhry_mt | pass | yes | 22.23 | 38.49 | 0.58 | 0.54 | +0.04 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | hello | pass | yes | 0.07 | 0.14 | 0.50 | 0.50 | +0.00 | pass | 48.6 | 4538 | schedule has 86722 static units (ico 0, comb 80562, clocked groups 4446), 3 of 94954 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark | pass | yes | 22.86 | 36.93 | 0.62 | 0.62 | -0.00 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark_iccm | pass | yes | 27.83 | 36.62 | 0.76 | 0.78 | -0.02 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark_iccm_mt | pass | yes | 31.97 | 35.11 | 0.91 | 0.95 | -0.04 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark_mt | pass | yes | 41.16 | 42.48 | 0.97 | 1.01 | -0.04 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | dhry | pass | yes | 34.32 | 36.70 | 0.94 | 0.97 | -0.03 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | dhry_mt | pass | yes | 41.18 | 35.85 | 1.15 | 1.16 | -0.01 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:default | hello | pass | yes | 0.04 | 0.04 | 1.00 | 1.25 | -0.25 | pass | 51.1 | 4387 | schedule has 76738 static units (ico 0, comb 70715, clocked groups 4309), 3 of 81594 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:hiperf | cmark | pass | yes | 16.00 | 59.78 | 0.27 | 0.28 | -0.01 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | cmark_iccm | pass | yes | 23.92 | 61.31 | 0.39 | 0.39 | +0.00 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | cmark_iccm_mt | pass | yes | 33.98 | 70.07 | 0.48 | 0.46 | +0.02 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | cmark_mt | pass | yes | 29.97 | 62.92 | 0.48 | 0.44 | +0.04 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | dhry | pass | yes | 27.03 | 56.14 | 0.48 | 0.48 | +0.00 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | dhry_mt | pass | yes | 43.02 | 55.80 | 0.77 | 0.74 | +0.03 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | hello | pass | yes | 0.10 | 0.13 | 0.77 | 0.69 | +0.08 | pass | 82.0 | 7476 | schedule has 141474 static units (ico 0, comb 131867, clocked groups 7893), 3 of 149914 dynamic, 0 forced dynamic | - |
| Servant:qerv | cmark | pass | yes | 43.52 | 41.23 | 1.06 | 1.06 | -0.00 | pass | 1.4 | 264 | schedule has 660 static units (ico 0, comb 635, clocked groups 17), 5 of 705 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:qerv | dhry | pass | yes | 43.92 | 41.72 | 1.05 | 1.06 | -0.01 | pass | 1.4 | 264 | schedule has 660 static units (ico 0, comb 635, clocked groups 17), 5 of 705 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:qerv | hello | pass | yes | 0.00 | 0.00 | n/a | n/a | - | pass | 1.4 | 264 | schedule has 660 static units (ico 0, comb 635, clocked groups 17), 5 of 705 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| Servant:qerv | phil | pass | yes | 48.64 | 46.08 | 1.06 | 1.06 | -0.00 | pass | 1.4 | 264 | schedule has 660 static units (ico 0, comb 635, clocked groups 17), 5 of 705 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | cmark | pass | yes | 39.65 | 39.04 | 1.02 | 1.01 | +0.01 | pass | 1.4 | 271 | schedule has 648 static units (ico 0, comb 623, clocked groups 17), 5 of 691 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | dhry | pass | yes | 43.52 | 43.30 | 1.01 | 1.00 | +0.01 | pass | 1.4 | 271 | schedule has 648 static units (ico 0, comb 623, clocked groups 17), 5 of 691 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | hello | pass | yes | 0.01 | 0.02 | 0.50 | 1.00 | -0.50 | pass | 1.4 | 271 | schedule has 648 static units (ico 0, comb 623, clocked groups 17), 5 of 691 dynamic, 0 forced dynamic | - |
| Servant:serv | phil | pass | yes | 46.28 | 45.85 | 1.01 | 0.99 | +0.02 | pass | 1.4 | 271 | schedule has 648 static units (ico 0, comb 623, clocked groups 17), 5 of 691 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Example:kind | friend | pass | yes | 0.29 | 0.21 | 1.38 | 1.40 | -0.02 | pass | 0.7 | 207 | schedule has 1 static units (ico 0, comb 0, clocked groups 1), 3 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Example:kind | hello | pass | yes | 0.28 | 0.20 | 1.40 | 1.33 | +0.07 | pass | 0.7 | 207 | schedule has 1 static units (ico 0, comb 0, clocked groups 1), 3 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Example:kind | user | pass | yes | 0.28 | 0.21 | 1.33 | 1.33 | +0.00 | pass | 0.7 | 207 | schedule has 1 static units (ico 0, comb 0, clocked groups 1), 3 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Example:loud | hello | pass | yes | 0.29 | 0.21 | 1.38 | 1.38 | +0.00 | pass | 2.1 | 209 | schedule has 0 static units (ico 0, comb 0, clocked groups 0), 5 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Example:loud | user | pass | yes | 0.30 | 0.22 | 1.36 | 1.36 | +0.00 | pass | 2.1 | 209 | schedule has 0 static units (ico 0, comb 0, clocked groups 0), 5 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HummingbirdV2-E203:default | cmark | pass | yes | 3.19 | 58.78 | 0.05 | 0.07 | -0.02 | pass | 114.9 | 1869 | schedule has 30193 static units (ico 0, comb 28524, clocked groups 1191), 7 of 34805 dynamic, 0 forced dynamic | - |
| HummingbirdV2-E203:default | dhry | pass | yes | 3.58 | 61.54 | 0.06 | 0.09 | -0.03 | pass | 114.9 | 1869 | schedule has 30193 static units (ico 0, comb 28524, clocked groups 1191), 7 of 34805 dynamic, 0 forced dynamic | - |
| HummingbirdV2-E203:default | hello | pass | yes | 0.00 | 0.06 | 0.00 | 0.17 | -0.17 | pass | 114.9 | 1869 | schedule has 30193 static units (ico 0, comb 28524, clocked groups 1191), 7 of 34805 dynamic, 0 forced dynamic | - |
| HummingbirdV2-E203:nodelay | cmark | pass | yes | 51.04 | 47.62 | 1.07 | 1.09 | -0.02 | pass | 113.2 | 1915 | schedule has 30193 static units (ico 0, comb 28524, clocked groups 1191), 7 of 34805 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HummingbirdV2-E203:nodelay | dhry | pass | yes | 55.05 | 48.24 | 1.14 | 1.11 | +0.03 | pass | 113.2 | 1915 | schedule has 30193 static units (ico 0, comb 28524, clocked groups 1191), 7 of 34805 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HummingbirdV2-E203:nodelay | hello | pass | yes | 0.00 | 0.00 | n/a | n/a | - | pass | 113.2 | 1915 | schedule has 30193 static units (ico 0, comb 28524, clocked groups 1191), 7 of 34805 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| BlackParrot:1x1 | cmark | pass | no | 40.67 | 21.86 | 1.86 | 1.90 | -0.04 | pass (stdout differs) | 100.1 | 6977 | schedule has 74718 static units (ico 330, comb 68942, clocked groups 1841), 14 of 77775 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:1x1 | dhry | pass | no | 43.61 | 22.56 | 1.93 | 1.48 | +0.45 | pass (stdout differs) | 100.1 | 6977 | schedule has 74718 static units (ico 330, comb 68942, clocked groups 1841), 14 of 77775 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:1x1 | hello | pass | yes | 0.09 | 0.05 | 1.80 | 2.12 | -0.32 | pass | 100.1 | 6977 | schedule has 74718 static units (ico 330, comb 68942, clocked groups 1841), 14 of 77775 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:2x2 | cmark | pass | no | 71.23 | 53.51 | 1.33 | 1.89 | -0.56 | pass (stdout differs) | 309.0 | 6761 | schedule has 265888 static units (ico 909, comb 244126, clocked groups 6732), 38 of 276541 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:2x2 | dhry | pass | no | 28.13 | 52.94 | 0.53 | 0.82 | -0.29 | pass (stdout differs) | 309.0 | 6761 | schedule has 265888 static units (ico 909, comb 244126, clocked groups 6732), 38 of 276541 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:2x2 | hello | pass | yes | 0.95 | 0.76 | 1.25 | 1.39 | -0.14 | pass | 309.0 | 6761 | schedule has 265888 static units (ico 909, comb 244126, clocked groups 6732), 38 of 276541 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HammerBlade:2x1 | amoadd | pass | yes | 46.27 | 40.61 | 1.14 | 1.73 | -0.59 | pass | 65.7 | 5021 | schedule has 56553 static units (ico 0, comb 53153, clocked groups 1144), 170 of 58886 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HammerBlade:2x1 | hello | pass | yes | 0.02 | 0.04 | 0.50 | 0.50 | +0.00 | pass | 65.7 | 5021 | schedule has 56553 static units (ico 0, comb 53153, clocked groups 1144), 170 of 58886 dynamic, 0 forced dynamic | - |
| Vortex:mini | hello | pass | yes | 0.29 | 0.22 | 1.32 | 2.39 | -1.07 | pass | 37.3 | 2466 | schedule has 20714 static units (ico 0, comb 15302, clocked groups 6), 11 of 20783 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Vortex:mini | saxpy | pass | yes | 40.73 | 21.54 | 1.89 | 2.57 | -0.68 | pass | 37.3 | 2466 | schedule has 20714 static units (ico 0, comb 15302, clocked groups 6), 11 of 20783 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Vortex:mini | sgemm | pass | yes | 45.00 | 23.72 | 1.90 | 4.38 | -2.48 | pass | 37.3 | 2466 | schedule has 20714 static units (ico 0, comb 15302, clocked groups 6), 11 of 20783 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| OpenPiton:1x1 | dhry | pass | yes | 37.75 | 34.51 | 1.09 | 1.09 | +0.00 | pass | 44.0 | 3569 | schedule has 25445 static units (ico 0, comb 17443, clocked groups 357), 22 of 25568 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| OpenPiton:1x1 | fib | pass | yes | 30.66 | 35.99 | 0.85 | 0.86 | -0.01 | pass | 44.0 | 3569 | schedule has 25445 static units (ico 0, comb 17443, clocked groups 357), 22 of 25568 dynamic, 0 forced dynamic | - |
| OpenPiton:1x1 | hello | pass | yes | 0.09 | 0.10 | 0.90 | 0.90 | -0.00 | pass | 44.0 | 3569 | schedule has 25445 static units (ico 0, comb 17443, clocked groups 357), 22 of 25568 dynamic, 0 forced dynamic | - |
| OpenPiton:1x1 | token | pass | yes | 30.63 | 35.62 | 0.86 | 0.86 | -0.00 | pass | 44.0 | 3569 | schedule has 25445 static units (ico 0, comb 17443, clocked groups 357), 22 of 25568 dynamic, 0 forced dynamic | - |
| OpenPiton:2x2 | dhry | pass | yes | 72.87 | 49.40 | 1.48 | - | new | pass | 147.2 | 2415 | schedule has 92879 static units (ico 0, comb 62365, clocked groups 825), 31 of 93287 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| OpenPiton:2x2 | fib | pass | yes | 44.20 | 56.25 | 0.79 | - | new | pass | 147.2 | 2415 | schedule has 92879 static units (ico 0, comb 62365, clocked groups 825), 31 of 93287 dynamic, 0 forced dynamic | - |
| OpenPiton:2x2 | hello | pass | yes | 0.44 | 0.72 | 0.61 | - | new | pass | 147.2 | 2415 | schedule has 92879 static units (ico 0, comb 62365, clocked groups 825), 31 of 93287 dynamic, 0 forced dynamic | - |
| OpenPiton:2x2 | token | pass | yes | 49.68 | 54.04 | 0.92 | - | new | pass | 147.2 | 2415 | schedule has 92879 static units (ico 0, comb 62365, clocked groups 825), 31 of 93287 dynamic, 0 forced dynamic | - |
| OpenTitan:default | aes | pass | yes | 22.24 | 75.44 | 0.29 | 0.28 | +0.01 | pass | 231.6 | 3921 | schedule has 176075 static units (ico 0, comb 136811, clocked groups 402), 12 of 208634 dynamic, 0 forced dynamic | - |
| OpenTitan:default | cmark | pass | yes | 27.48 | 98.71 | 0.28 | 0.28 | -0.00 | pass | 231.6 | 3921 | schedule has 176075 static units (ico 0, comb 136811, clocked groups 402), 12 of 208634 dynamic, 0 forced dynamic | - |
| OpenTitan:default | hello | pass | yes | 2.12 | 11.38 | 0.19 | 0.18 | +0.01 | pass | 231.6 | 3921 | schedule has 176075 static units (ico 0, comb 136811, clocked groups 402), 12 of 208634 dynamic, 0 forced dynamic | - |
| OpenTitan:default | rsa | pass | yes | 27.70 | 79.42 | 0.35 | 0.35 | -0.00 | pass | 231.6 | 3921 | schedule has 176075 static units (ico 0, comb 136811, clocked groups 402), 12 of 208634 dynamic, 0 forced dynamic | - |
| OpenTitan:default | sha | pass | yes | 22.20 | 76.44 | 0.29 | 0.29 | +0.00 | pass | 231.6 | 3921 | schedule has 176075 static units (ico 0, comb 136811, clocked groups 402), 12 of 208634 dynamic, 0 forced dynamic | - |
| Caliptra:default | hello | pass | - | 0.00 | 3.23 | - | 8.14 | - | timeout | 488.7 | 3402 | schedule has 85798 static units (ico 0, comb 62931, clocked groups 4224), 264 of 90490 dynamic, 0 forced dynamic | timeout at run limit 120 s (record detail: timeout) |
| Caliptra:default | hmac | pass | no | 100.47 | 49.32 | 2.04 | 8.26 | -6.22 | pass (stdout differs) | 488.7 | 3402 | schedule has 85798 static units (ico 0, comb 62931, clocked groups 4224), 264 of 90490 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| Caliptra:default | mlkem | pass | no | 407.75 | 198.14 | 2.06 | 8.39 | -6.33 | pass (stdout differs) | 488.7 | 3402 | schedule has 85798 static units (ico 0, comb 62931, clocked groups 4224), 264 of 90490 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| Caliptra:default | sha3 | pass | no | 126.33 | 62.28 | 2.03 | 8.43 | -6.40 | pass (stdout differs) | 488.7 | 3402 | schedule has 85798 static units (ico 0, comb 62931, clocked groups 4224), 264 of 90490 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| Caliptra:default | trng | pass | no | 162.56 | 80.40 | 2.02 | 8.27 | -6.25 | pass (stdout differs) | 488.7 | 3402 | schedule has 85798 static units (ico 0, comb 62931, clocked groups 4224), 264 of 90490 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| XiangShan:mini-chisel6 | cmark | pass | yes | 214.33 | 98.06 | 2.19 | - | new | pass | 283.5 | 3021 | schedule has 128848 static units (ico 0, comb 125648, clocked groups 36), 6 of 130603 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel6 | dhry | pass | yes | 264.93 | 113.75 | 2.33 | - | new | pass | 283.5 | 3021 | schedule has 128848 static units (ico 0, comb 125648, clocked groups 36), 6 of 130603 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel6 | hello | pass | yes | 2.43 | 1.59 | 1.53 | - | new | pass | 283.5 | 3021 | schedule has 128848 static units (ico 0, comb 125648, clocked groups 36), 6 of 130603 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel6 | linux | pass | yes | 4062.57 | 2074.28 | 1.96 | - | new | pass | 283.5 | 3021 | schedule has 128848 static units (ico 0, comb 125648, clocked groups 36), 6 of 130603 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel6 | microbench | pass | yes | 257.11 | 117.03 | 2.20 | - | new | pass | 283.5 | 3021 | schedule has 128848 static units (ico 0, comb 125648, clocked groups 36), 6 of 130603 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel3 | cmark | pass | yes | 118.60 | 90.25 | 1.31 | - | new | pass | 693.5 | 8065 | schedule has 560550 static units (ico 0, comb 526135, clocked groups 2544), 6 of 562052 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel3 | dhry | pass | yes | 144.13 | 105.57 | 1.37 | - | new | pass | 693.5 | 8065 | schedule has 560550 static units (ico 0, comb 526135, clocked groups 2544), 6 of 562052 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel3 | hello | pass | yes | 1.41 | 1.47 | 0.96 | - | new | pass | 693.5 | 8065 | schedule has 560550 static units (ico 0, comb 526135, clocked groups 2544), 6 of 562052 dynamic, 0 forced dynamic | - |
| XiangShan:mini-chisel3 | linux | pass | yes | 2123.78 | 1917.27 | 1.11 | - | new | pass | 693.5 | 8065 | schedule has 560550 static units (ico 0, comb 526135, clocked groups 2544), 6 of 562052 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:mini-chisel3 | microbench | pass | yes | 137.37 | 107.78 | 1.27 | - | new | pass | 693.5 | 8065 | schedule has 560550 static units (ico 0, comb 526135, clocked groups 2544), 6 of 562052 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| NVDLA:default | anet | pass | yes | 676.41 | 224.14 | 3.02 | - | new | pass | 855.3 | 9545 | schedule has 771228 static units (ico 0, comb 674114, clocked groups 61132), 151615 of 966749 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| NVDLA:default | conv | pass | yes | 67.15 | 72.06 | 0.93 | - | new | pass | 855.3 | 9545 | schedule has 771228 static units (ico 0, comb 674114, clocked groups 61132), 151615 of 966749 dynamic, 0 forced dynamic | - |
| NVDLA:default | gnet | pass | yes | 152.58 | 63.80 | 2.39 | - | new | pass | 855.3 | 9545 | schedule has 771228 static units (ico 0, comb 674114, clocked groups 61132), 151615 of 966749 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| NVDLA:default | hello | pass | yes | 2.60 | 3.09 | 0.84 | - | new | pass | 855.3 | 9545 | schedule has 771228 static units (ico 0, comb 674114, clocked groups 61132), 151615 of 966749 dynamic, 0 forced dynamic | - |
| NVDLA:default | pool | pass | yes | 82.25 | 82.12 | 1.00 | - | new | pass | 855.3 | 9545 | schedule has 771228 static units (ico 0, comb 674114, clocked groups 61132), 151615 of 966749 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| NVDLA:default | relu | pass | yes | 81.52 | 82.92 | 0.98 | - | new | pass | 855.3 | 9545 | schedule has 771228 static units (ico 0, comb 674114, clocked groups 61132), 151615 of 966749 dynamic, 0 forced dynamic | - |
| OpenPiton:4x4 | dhry | pass | yes | 37.22 | 50.68 | 0.73 | - | new | pass | 520.7 | 4977 | schedule has 363467 static units (ico 0, comb 242905, clocked groups 2697), 67 of 365015 dynamic, 0 forced dynamic | - |
| OpenPiton:4x4 | fib | pass | yes | 38.96 | 46.11 | 0.84 | - | new | pass | 520.7 | 4977 | schedule has 363467 static units (ico 0, comb 242905, clocked groups 2697), 67 of 365015 dynamic, 0 forced dynamic | - |
| OpenPiton:4x4 | hello | pass | yes | 6.42 | 8.34 | 0.77 | - | new | pass | 520.7 | 4977 | schedule has 363467 static units (ico 0, comb 242905, clocked groups 2697), 67 of 365015 dynamic, 0 forced dynamic | - |
| OpenPiton:4x4 | token | pass | yes | 45.18 | 43.65 | 1.04 | - | new | pass | 520.7 | 4977 | schedule has 363467 static units (ico 0, comb 242905, clocked groups 2697), 67 of 365015 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Vortex:sane | hello | pass | yes | 17.03 | 24.26 | 0.70 | - | new | pass | 291.4 | 3527 | schedule has 242205 static units (ico 0, comb 163619, clocked groups 66), 131 of 243234 dynamic, 0 forced dynamic | - |
| Vortex:sane | saxpy | pass | yes | 51.53 | 51.77 | 1.00 | - | new | pass | 291.4 | 3527 | schedule has 242205 static units (ico 0, comb 163619, clocked groups 66), 131 of 243234 dynamic, 0 forced dynamic | - |
| Vortex:sane | sgemm | pass | yes | 53.25 | 50.30 | 1.06 | - | new | pass | 291.4 | 3527 | schedule has 242205 static units (ico 0, comb 163619, clocked groups 66), 131 of 243234 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:4x4 | cmark | pass | no | 712.34 | 307.86 | 2.31 | - | new | pass (stdout differs) | 1187.5 | 22078 | schedule has 950034 static units (ico 2423, comb 869922, clocked groups 22466), 70 of 986123 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:4x4 | dhry | pass | no | 71.92 | 79.03 | 0.91 | - | new | pass (stdout differs) | 1187.5 | 22078 | schedule has 950034 static units (ico 2423, comb 869922, clocked groups 22466), 70 of 986123 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:4x4 | hello | pass | no | 9.80 | 7.97 | 1.23 | - | new | pass (stdout differs) | 1187.5 | 22078 | schedule has 950034 static units (ico 2423, comb 869922, clocked groups 22466), 70 of 986123 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| XiangShan:default-chisel6 | cmark | pass | yes | 1061.86 | 320.97 | 3.31 | - | new | pass | 982.6 | 8292 | schedule has 347529 static units (ico 0, comb 342204, clocked groups 362), 6 of 350175 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel6 | dhry | pass | yes | 883.33 | 252.55 | 3.50 | - | new | pass | 982.6 | 8292 | schedule has 347529 static units (ico 0, comb 342204, clocked groups 362), 6 of 350175 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel6 | hello | pass | yes | 42.27 | 17.72 | 2.39 | - | new | pass | 982.6 | 8292 | schedule has 347529 static units (ico 0, comb 342204, clocked groups 362), 6 of 350175 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel6 | linux | pass | yes | 16153.61 | 5046.42 | 3.20 | - | new | pass | 982.6 | 8292 | schedule has 347529 static units (ico 0, comb 342204, clocked groups 362), 6 of 350175 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel6 | microbench | pass | yes | 1314.41 | 396.51 | 3.31 | - | new | pass | 982.6 | 8292 | schedule has 347529 static units (ico 0, comb 342204, clocked groups 362), 6 of 350175 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel3 | cmark | pass | yes | 672.07 | 300.04 | 2.24 | - | new | pass | 2409.4 | 21689 | schedule has 1650469 static units (ico 0, comb 1565319, clocked groups 4160), 6 of 1652770 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel3 | dhry | pass | yes | 584.70 | 237.92 | 2.46 | - | new | pass | 2409.4 | 21689 | schedule has 1650469 static units (ico 0, comb 1565319, clocked groups 4160), 6 of 1652770 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel3 | hello | pass | yes | 20.12 | 16.09 | 1.25 | - | new | pass | 2409.4 | 21689 | schedule has 1650469 static units (ico 0, comb 1565319, clocked groups 4160), 6 of 1652770 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel3 | linux | pass | yes | 10308.94 | 4774.00 | 2.16 | - | new | pass | 2409.4 | 21689 | schedule has 1650469 static units (ico 0, comb 1565319, clocked groups 4160), 6 of 1652770 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| XiangShan:default-chisel3 | microbench | pass | yes | 844.37 | 376.56 | 2.24 | - | new | pass | 2409.4 | 21689 | schedule has 1650469 static units (ico 0, comb 1565319, clocked groups 4160), 6 of 1652770 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HammerBlade:16x8 | amoadd | pass | no | 401.75 | 200.08 | 2.01 | - | new | pass (stdout differs) | 2009.5 | 22934 | schedule has 1687878 static units (ico 0, comb 1555425, clocked groups 26472), 5070 of 1750322 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| HammerBlade:16x8 | hello | pass | no | 45.94 | 24.32 | 1.89 | - | new | pass (stdout differs) | 2009.5 | 22934 | schedule has 1687878 static units (ico 0, comb 1555425, clocked groups 26472), 5070 of 1750322 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| Vortex:huge | hello | pass | yes | 944.86 | 1233.72 | 0.77 | - | new | pass | 2542.8 | 23841 | schedule has 1965507 static units (ico 0, comb 1331716, clocked groups 514), 1027 of 1973704 dynamic, 0 forced dynamic | - |
| Vortex:huge | saxpy | pass | yes | 1655.89 | 2031.77 | 0.81 | - | new | pass | 2542.8 | 23841 | schedule has 1965507 static units (ico 0, comb 1331716, clocked groups 514), 1027 of 1973704 dynamic, 0 forced dynamic | - |
| Vortex:huge | sgemm | pass | yes | 1243.15 | 1481.46 | 0.84 | - | new | pass | 2542.8 | 23841 | schedule has 1965507 static units (ico 0, comb 1331716, clocked groups 514), 1027 of 1973704 dynamic, 0 forced dynamic | - |
| OpenPiton:8x8 | dhry | pass | no | 228.02 | 188.17 | 1.21 | - | new | pass (stdout differs) | 2419.3 | 18890 | schedule has 1457563 static units (ico 0, comb 976873, clocked groups 10185), 211 of 1463671 dynamic, 0 forced dynamic | post-hook ok; stdout differs from Verilator |
| OpenPiton:8x8 | fib | pass | yes | 194.28 | 129.92 | 1.50 | - | new | pass | 2419.3 | 18890 | schedule has 1457563 static units (ico 0, comb 976873, clocked groups 10185), 211 of 1463671 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| OpenPiton:8x8 | hello | pass | yes | 79.15 | 62.42 | 1.27 | - | new | pass | 2419.3 | 18890 | schedule has 1457563 static units (ico 0, comb 976873, clocked groups 10185), 211 of 1463671 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| OpenPiton:8x8 | token | pass | yes | 660.52 | 398.81 | 1.66 | - | new | pass | 2419.3 | 18890 | schedule has 1457563 static units (ico 0, comb 976873, clocked groups 10185), 211 of 1463671 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| OpenPiton:16x16 | - | rc=137 | - |  |  |  | - | - | build rc=137 | 104.8 | 40885 | - | rc=137:; harness-error FileNotFoundError(2, 'No such file or directory') |


## Reference Verilator baseline (compile, per configuration)

| config | verilate s | verilate MB | cppbuild s (elapsed) | cppbuild CPU s | cppbuild MB | code MB | status |
|---|---|---|---|---|---|---|---|
| BlackParrot:1x1 | 12.07 | 572 | 8.59 | 48.63 | 414 | 0.66 | ok |
| BlackParrot:2x2 | 38.61 | 1313 | 26.79 | 235.05 | 395 | 2.13 | ok |
| BlackParrot:4x4 | 85.40 | 4052 | 37.39 | 418.73 | 392 | 5.62 | ok |
| Caliptra:default | 95.30 | 2875 | 278.74 | 3032.10 | 684 | 7.84 | ok |
| Example:kind | 0.07 | 18 | 4.17 | 12.72 | 312 | 0.09 | ok |
| Example:loud | 0.08 | 19 | 5.44 | 15.69 | 313 | 0.10 | ok |
| HammerBlade:16x8 | 124.86 | 6896 | 78.50 | 737.78 | 674 | 10.48 | ok |
| HammerBlade:2x1 | 5.78 | 361 | 15.91 | 43.41 | 462 | 0.50 | ok |
| HummingbirdV2-E203:default | 4.97 | 201 | 14.91 | 51.14 | 355 | 0.97 | ok |
| HummingbirdV2-E203:nodelay | 3.55 | 200 | 3.91 | 16.70 | 313 | 0.23 | ok |
| NVDLA:default | 228.22 | 6855 | 375.77 | 3198.10 | 1436 | 15.84 | ok |
| OpenPiton:16x16 | 5126.42 | 43529 | 401.18 | 4690.28 | 625 | 59.39 | ok |
| OpenPiton:1x1 | 23.27 | 386 | 7.16 | 56.39 | 342 | 0.70 | ok |
| OpenPiton:2x2 | 19.34 | 900 | 13.17 | 136.13 | 410 | 1.69 | ok |
| OpenPiton:32x32 |  |  |  |  |  |  | verilate=failure cppbuild=None |
| OpenPiton:4x4 | 74.22 | 2885 | 36.43 | 405.02 | 418 | 4.67 | ok |
| OpenPiton:8x8 | 392.21 | 10891 | 121.18 | 1378.27 | 450 | 16.71 | ok |
| OpenTitan:default | 61.69 | 2468 | 67.94 | 307.06 | 2086 | 3.12 | ok |
| Servant:qerv | 0.14 | 26 | 4.13 | 18.17 | 313 | 0.11 | ok |
| Servant:serv | 0.26 | 25 | 4.44 | 19.38 | 313 | 0.11 | ok |
| VeeR-EH1:asic | 4.73 | 165 | 6.65 | 31.29 | 322 | 0.40 | ok |
| VeeR-EH1:default | 3.62 | 161 | 8.23 | 34.34 | 366 | 0.39 | ok |
| VeeR-EH1:hiperf | 10.93 | 366 | 14.45 | 93.44 | 401 | 0.70 | ok |
| VeeR-EH2:asic | 16.30 | 437 | 14.88 | 69.85 | 503 | 1.17 | ok |
| VeeR-EH2:default | 11.54 | 418 | 16.41 | 96.94 | 446 | 0.90 | ok |
| VeeR-EH2:hiperf | 26.68 | 668 | 40.20 | 251.46 | 426 | 1.55 | ok |
| VeeR-EL2:asic | 5.86 | 231 | 6.55 | 30.51 | 418 | 0.55 | ok |
| VeeR-EL2:default | 5.16 | 219 | 7.58 | 33.65 | 351 | 0.42 | ok |
| VeeR-EL2:hiperf | 7.09 | 311 | 9.94 | 38.59 | 387 | 0.50 | ok |
| Vortex:huge | 622.60 | 20379 | 919.93 | 9326.63 | 3419 | 42.64 | ok |
| Vortex:mini | 5.95 | 631 | 7.86 | 50.22 | 365 | 0.53 | ok |
| Vortex:sane | 55.83 | 2551 | 143.22 | 827.39 | 681 | 5.36 | ok |
| XiangShan:default-chisel3 | 302.52 | 11782 | 421.55 | 3918.36 | 1535 | 17.89 | ok |
| XiangShan:default-chisel6 | 175.40 | 5144 | 229.93 | 2653.08 | 5276 | 16.94 | ok |
| XiangShan:mini-chisel3 | 109.27 | 4377 | 295.75 | 1103.06 | 1511 | 5.29 | ok |
| XiangShan:mini-chisel6 | 63.88 | 2023 | 365.10 | 1104.74 | 1254 | 5.06 | ok |
| XuanTie-C906:default | 11.69 | 777 | 34.88 | 122.43 | 442 | 0.83 | ok |
| XuanTie-C910:default | 75.88 | 2810 | 134.49 | 900.22 | 758 | 4.74 | ok |
| XuanTie-E902:default | 2.39 | 135 | 5.44 | 18.30 | 338 | 0.26 | ok |
| XuanTie-E906:default | 8.33 | 350 | 12.26 | 55.94 | 353 | 0.52 | ok |

## Reference Verilator baseline (execute, per case; median of runs)

| case | exec s | runs | exec MB | cycles | kcycles/s | status |
|---|---|---|---|---|---|---|
| BlackParrot:1x1:cmark | 30.04 | 3 | 11.6 | 2725467 | 90.7 | pass |
| BlackParrot:1x1:dhry | 28.20 | 3 | 11.7 | 2783395 | 98.7 | pass |
| BlackParrot:1x1:hello | 0.05 | 3 | 6.8 | 5422 | 108.4 | pass |
| BlackParrot:2x2:cmark | 57.24 | 3 | 15.1 | 548109 | 9.6 | pass |
| BlackParrot:2x2:dhry | 52.38 | 3 | 15.0 | 547877 | 10.5 | pass |
| BlackParrot:2x2:hello | 0.78 | 3 | 10.4 | 7853 | 10.1 | pass |
| BlackParrot:4x4:cmark | 307.72 | 3 | 25.5 | 873831 | 2.8 | pass |
| BlackParrot:4x4:dhry | 78.17 | 3 | 25.5 | 225368 | 2.9 | pass |
| BlackParrot:4x4:hello | 8.02 | 3 | 20.6 | 22793 | 2.8 | pass |
| Caliptra:default:hello | 3.37 | 3 | 26.0 | 4870 | 1.4 | pass |
| Caliptra:default:hmac | 51.83 | 3 | 26.0 | 74529 | 1.4 | pass |
| Caliptra:default:mlkem | 221.90 | 3 | 26.0 | 299403 | 1.3 | pass |
| Caliptra:default:sha3 | 64.14 | 3 | 26.0 | 94259 | 1.5 | pass |
| Caliptra:default:trng | 82.19 | 3 | 26.0 | 121296 | 1.5 | pass |
| Example:kind:friend | 0.31 | 1 | 3.7 | 1000000 | 3225.8 | FAIL(success/None) |
| Example:kind:hello | 0.25 | 1 | 3.7 | 1000000 | 4000.0 | FAIL(success/None) |
| Example:kind:user | 0.25 | 1 | 3.7 | 1000000 | 4000.0 | FAIL(success/None) |
| Example:loud:hello | 0.27 | 1 | 3.7 | 1000000 | 3703.7 | FAIL(success/None) |
| Example:loud:user | 0.26 | 1 | 3.7 | 1000000 | 3846.2 | FAIL(success/None) |
| HammerBlade:16x8:amoadd | 188.21 | 3 | 2129.6 | 260664 | 1.4 | pass |
| HammerBlade:16x8:hello | 23.07 | 3 | 2129.6 | 36402 | 1.6 | pass |
| HammerBlade:2x1:amoadd | 41.24 | 3 | 74.1 | 7801052 | 189.2 | pass |
| HammerBlade:2x1:hello | 0.05 | 3 | 74.1 | 1182 | 23.6 | pass |
| HummingbirdV2-E203:default:cmark | 77.44 | 3 | 5.3 | 1052628 | 13.6 | pass |
| HummingbirdV2-E203:default:dhry | 59.81 | 3 | 5.3 | 1038170 | 17.4 | pass |
| HummingbirdV2-E203:default:hello | 0.06 | 3 | 5.5 | 5080 | 84.7 | pass |
| HummingbirdV2-E203:nodelay:cmark | 47.44 | 3 | 4.2 | 23034498 | 485.6 | pass |
| HummingbirdV2-E203:nodelay:dhry | 48.03 | 3 | 4.3 | 22845855 | 475.7 | pass |
| HummingbirdV2-E203:nodelay:hello | 0.01 | 3 | 4.5 | 5080 | 508.0 | pass |
| NVDLA:default:anet | 227.67 | 3 | 1195.9 | 157951 | 0.7 | pass |
| NVDLA:default:conv | 73.28 | 3 | 1195.9 | 68672 | 0.9 | pass |
| NVDLA:default:gnet | 64.55 | 3 | 1195.8 | 48409 | 0.7 | pass |
| NVDLA:default:hello | 3.14 | 3 | 1195.9 | 2400 | 0.8 | pass |
| NVDLA:default:pool | 82.08 | 3 | 1195.9 | 81724 | 1.0 | pass |
| NVDLA:default:relu | 82.90 | 3 | 1195.9 | 80940 | 1.0 | pass |
| OpenPiton:16x16:dhry | 2168.33 | 1 | 339.8 | 144980 | 0.1 | pass |
| OpenPiton:16x16:fib | 2687.55 | 1 | 341.0 | 173026 | 0.1 | pass |
| OpenPiton:16x16:hello |  | 0 |  |  |  | FAIL(failure/None) |
| OpenPiton:16x16:token |  | 0 |  |  |  | FAIL(failure/None) |
| OpenPiton:1x1:dhry | 34.62 | 3 | 6.6 | 1609277 | 46.5 | pass |
| OpenPiton:1x1:fib | 36.43 | 3 | 6.6 | 1704395 | 46.8 | pass |
| OpenPiton:1x1:hello | 0.11 | 3 | 6.5 | 4753 | 43.2 | pass |
| OpenPiton:1x1:token | 42.26 | 3 | 6.6 | 1689951 | 40.0 | pass |
| OpenPiton:2x2:dhry | 48.90 | 3 | 10.8 | 448568 | 9.2 | pass |
| OpenPiton:2x2:fib | 54.74 | 3 | 11.7 | 470015 | 8.6 | pass |
| OpenPiton:2x2:hello | 0.71 | 3 | 10.6 | 6598 | 9.3 | pass |
| OpenPiton:2x2:token | 53.61 | 3 | 10.6 | 480150 | 9.0 | pass |
| OpenPiton:4x4:dhry | 51.84 | 3 | 28.3 | 111764 | 2.2 | pass |
| OpenPiton:4x4:fib | 45.40 | 3 | 29.0 | 100186 | 2.2 | pass |
| OpenPiton:4x4:hello | 8.24 | 3 | 28.2 | 18511 | 2.2 | pass |
| OpenPiton:4x4:token | 45.82 | 3 | 28.3 | 98171 | 2.1 | pass |
| OpenPiton:8x8:dhry | 174.20 | 3 | 99.4 | 60148 | 0.3 | pass |
| OpenPiton:8x8:fib | 121.99 | 3 | 100.5 | 42893 | 0.4 | pass |
| OpenPiton:8x8:hello | 59.43 | 3 | 99.5 | 20692 | 0.3 | pass |
| OpenPiton:8x8:token | 364.94 | 3 | 99.4 | 135886 | 0.4 | pass |
| OpenTitan:default:aes | 79.00 | 3 | 15.5 | 665044 | 8.4 | pass |
| OpenTitan:default:cmark | 106.30 | 3 | 15.5 | 865439 | 8.1 | pass |
| OpenTitan:default:hello | 16.51 | 3 | 15.5 | 102709 | 6.2 | pass |
| OpenTitan:default:rsa | 79.64 | 3 | 15.5 | 700037 | 8.8 | pass |
| OpenTitan:default:sha | 76.63 | 3 | 15.5 | 679627 | 8.9 | pass |
| Servant:qerv:cmark | 41.82 | 3 | 4.0 | 107456741 | 2569.5 | pass |
| Servant:qerv:dhry | 42.52 | 3 | 4.0 | 108534965 | 2552.6 | pass |
| Servant:qerv:hello | 0.01 | 3 | 4.0 | 16560 | 1656.0 | pass |
| Servant:qerv:phil | 46.50 | 3 | 3.9 | 119962620 | 2579.8 | pass |
| Servant:serv:cmark | 39.88 | 3 | 3.9 | 104636599 | 2623.8 | pass |
| Servant:serv:dhry | 44.05 | 3 | 3.7 | 115529887 | 2622.7 | pass |
| Servant:serv:hello | 0.02 | 3 | 3.9 | 53738 | 2686.9 | pass |
| Servant:serv:phil | 47.88 | 3 | 4.0 | 122144087 | 2551.0 | pass |
| VeeR-EH1:asic:cmark | 45.18 | 3 | 9.1 | 6658715 | 147.4 | pass |
| VeeR-EH1:asic:cmark_iccm | 45.73 | 3 | 9.1 | 6541157 | 143.0 | pass |
| VeeR-EH1:asic:dhry | 56.85 | 3 | 7.0 | 6570725 | 115.6 | pass |
| VeeR-EH1:asic:hello | 0.01 | 3 | 5.5 | 1044 | 104.4 | pass |
| VeeR-EH1:default:cmark | 72.65 | 3 | 9.1 | 11077032 | 152.5 | pass |
| VeeR-EH1:default:cmark_iccm | 63.67 | 3 | 9.0 | 11267521 | 177.0 | pass |
| VeeR-EH1:default:dhry | 75.31 | 3 | 7.0 | 11338857 | 150.6 | pass |
| VeeR-EH1:default:hello | 0.01 | 3 | 5.5 | 1044 | 104.4 | pass |
| VeeR-EH1:hiperf:cmark | 57.72 | 3 | 10.0 | 5385241 | 93.3 | pass |
| VeeR-EH1:hiperf:cmark_iccm | 54.16 | 3 | 9.8 | 5127964 | 94.7 | pass |
| VeeR-EH1:hiperf:dhry | 66.35 | 3 | 7.8 | 5257309 | 79.2 | pass |
| VeeR-EH1:hiperf:hello | 0.01 | 3 | 6.2 | 1068 | 106.8 | pass |
| VeeR-EH2:asic:cmark | 55.80 | 3 | 10.2 | 1002875 | 18.0 | pass |
| VeeR-EH2:asic:cmark_iccm | 34.94 | 3 | 10.1 | 653417 | 18.7 | pass |
| VeeR-EH2:asic:cmark_iccm_mt | 72.25 | 3 | 10.4 | 944538 | 13.1 | pass |
| VeeR-EH2:asic:cmark_mt | 81.42 | 3 | 10.1 | 1118081 | 13.7 | pass |
| VeeR-EH2:asic:dhry | 48.25 | 3 | 7.3 | 665528 | 13.8 | pass |
| VeeR-EH2:asic:dhry_mt | 49.73 | 3 | 7.2 | 633216 | 12.7 | pass |
| VeeR-EH2:asic:hello | 0.16 | 3 | 7.1 | 2325 | 14.5 | pass |
| VeeR-EH2:default:cmark | 44.94 | 3 | 10.1 | 1977460 | 44.0 | pass |
| VeeR-EH2:default:cmark_iccm | 49.47 | 3 | 9.9 | 1931665 | 39.0 | pass |
| VeeR-EH2:default:cmark_iccm_mt | 36.31 | 3 | 9.9 | 1870617 | 51.5 | pass |
| VeeR-EH2:default:cmark_mt | 44.22 | 3 | 10.1 | 2205574 | 49.9 | pass |
| VeeR-EH2:default:dhry | 35.08 | 3 | 6.8 | 1945683 | 55.5 | pass |
| VeeR-EH2:default:dhry_mt | 45.31 | 3 | 6.8 | 1872247 | 41.3 | pass |
| VeeR-EH2:default:hello | 0.10 | 3 | 6.5 | 2325 | 23.2 | pass |
| VeeR-EH2:hiperf:cmark | 60.10 | 3 | 11.6 | 995619 | 16.6 | pass |
| VeeR-EH2:hiperf:cmark_iccm | 62.10 | 3 | 11.3 | 1062861 | 17.1 | pass |
| VeeR-EH2:hiperf:cmark_iccm_mt | 71.13 | 3 | 11.4 | 1240092 | 17.4 | pass |
| VeeR-EH2:hiperf:cmark_mt | 65.84 | 3 | 11.7 | 1108560 | 16.8 | pass |
| VeeR-EH2:hiperf:dhry | 55.59 | 3 | 8.4 | 966863 | 17.4 | pass |
| VeeR-EH2:hiperf:dhry_mt | 56.09 | 3 | 8.4 | 947773 | 16.9 | pass |
| VeeR-EH2:hiperf:hello | 0.15 | 3 | 8.1 | 2348 | 15.7 | pass |
| VeeR-EL2:asic:cmark | 37.21 | 3 | 11.7 | 2276050 | 61.2 | pass |
| VeeR-EL2:asic:cmark_iccm | 38.01 | 3 | 8.6 | 2476047 | 65.1 | pass |
| VeeR-EL2:asic:dhry | 39.39 | 3 | 5.8 | 2403723 | 61.0 | pass |
| VeeR-EL2:asic:hello | 0.04 | 3 | 5.5 | 2229 | 55.7 | pass |
| VeeR-EL2:default:cmark | 51.27 | 3 | 11.4 | 5277908 | 102.9 | pass |
| VeeR-EL2:default:cmark_iccm | 52.09 | 3 | 8.3 | 6025629 | 115.7 | pass |
| VeeR-EL2:default:dhry | 49.89 | 3 | 5.0 | 5984259 | 119.9 | pass |
| VeeR-EL2:default:hello | 0.02 | 3 | 5.2 | 2229 | 111.5 | pass |
| VeeR-EL2:hiperf:cmark | 56.63 | 3 | 11.9 | 4142321 | 73.1 | pass |
| VeeR-EL2:hiperf:cmark_iccm | 53.75 | 3 | 7.8 | 4375757 | 81.4 | pass |
| VeeR-EL2:hiperf:dhry | 55.07 | 3 | 5.2 | 4654380 | 84.5 | pass |
| VeeR-EL2:hiperf:hello | 0.02 | 3 | 5.3 | 2231 | 111.5 | pass |
| Vortex:huge:hello | 1275.87 | 1 | 181.4 | 201001 | 0.2 | pass |
| Vortex:huge:saxpy | 2046.50 | 1 | 181.7 | 327804 | 0.2 | pass |
| Vortex:huge:sgemm | 1487.33 | 1 | 181.7 | 244999 | 0.2 | pass |
| Vortex:mini:hello | 0.22 | 3 | 5.6 | 40897 | 185.9 | pass |
| Vortex:mini:saxpy | 21.81 | 3 | 5.7 | 3846786 | 176.4 | pass |
| Vortex:mini:sgemm | 23.96 | 3 | 5.8 | 4186488 | 174.7 | pass |
| Vortex:sane:hello | 24.93 | 3 | 24.4 | 77398 | 3.1 | pass |
| Vortex:sane:saxpy | 55.02 | 3 | 24.7 | 166501 | 3.0 | pass |
| Vortex:sane:sgemm | 54.90 | 3 | 24.5 | 161875 | 2.9 | pass |
| XiangShan:default-chisel3:cmark | 274.80 | 1 | 79.9 | 186696 | 0.7 | pass |
| XiangShan:default-chisel3:dhry | 218.98 | 1 | 79.7 | 144938 | 0.7 | pass |
| XiangShan:default-chisel3:hello | 14.45 | 1 | 79.7 | 10389 | 0.7 | pass |
| XiangShan:default-chisel3:linux | 4319.14 | 1 | 82.8 | 2965394 | 0.7 | pass |
| XiangShan:default-chisel3:microbench | 340.16 | 1 | 80.0 | 232920 | 0.7 | pass |
| XiangShan:default-chisel6:cmark | 276.75 | 1 | 73.1 | 186696 | 0.7 | pass |
| XiangShan:default-chisel6:dhry | 221.01 | 1 | 73.1 | 144938 | 0.7 | pass |
| XiangShan:default-chisel6:hello | 15.06 | 1 | 73.1 | 10389 | 0.7 | pass |
| XiangShan:default-chisel6:linux | 4606.70 | 1 | 76.2 | 2967880 | 0.6 | pass |
| XiangShan:default-chisel6:microbench | 377.90 | 1 | 72.8 | 230766 | 0.6 | pass |
| XiangShan:mini-chisel3:cmark | 99.09 | 2 | 20.6 | 293571 | 3.0 | FAIL(success/success,success/success,failure/None) |
| XiangShan:mini-chisel3:dhry | 111.84 | 2 | 20.8 | 341981 | 3.1 | FAIL(success/success,success/success,failure/None) |
| XiangShan:mini-chisel3:hello | 1.85 | 2 | 20.6 | 4804 | 2.7 | FAIL(success/success,success/success,failure/None) |
| XiangShan:mini-chisel3:linux | 2012.04 | 1 | 24.2 | 6265922 | 3.1 | FAIL(success/success,failure/None,failure/None) |
| XiangShan:mini-chisel3:microbench | 122.64 | 1 | 20.9 | 349526 | 2.9 | FAIL(success/success,failure/None,failure/None) |
| XiangShan:mini-chisel6:cmark | 105.56 | 2 | 18.8 | 293571 | 2.8 | FAIL(success/success,success/success,failure/None) |
| XiangShan:mini-chisel6:dhry | 124.29 | 2 | 19.1 | 341981 | 2.8 | FAIL(success/success,success/success,failure/None) |
| XiangShan:mini-chisel6:hello | 1.64 | 2 | 19.1 | 4804 | 2.9 | FAIL(success/success,success/success,failure/None) |
| XiangShan:mini-chisel6:linux | 2146.11 | 1 | 22.4 | 6271466 | 2.9 | FAIL(success/success,failure/None,failure/None) |
| XiangShan:mini-chisel6:microbench | 119.88 | 1 | 19.1 | 352165 | 2.9 | FAIL(success/success,failure/None,failure/None) |
| XuanTie-C906:default:cmark | 35.11 | 3 | 39.2 | 2578397 | 73.4 | pass |
| XuanTie-C906:default:hello | 0.07 | 3 | 39.3 | 3326 | 47.5 | pass |
| XuanTie-C906:default:memcpy | 34.86 | 3 | 39.2 | 2694375 | 77.3 | pass |
| XuanTie-C910:default:cmark | 65.48 | 3 | 51.4 | 200737 | 3.1 | pass |
| XuanTie-C910:default:hello | 1.60 | 3 | 51.7 | 4470 | 2.8 | pass |
| XuanTie-C910:default:memcpy | 81.85 | 3 | 51.6 | 232771 | 2.8 | pass |
| XuanTie-E902:default:cmark | 166.71 | 3 | 5.1 | 55492726 | 332.9 | pass |
| XuanTie-E902:default:hello | 0.02 | 3 | 5.0 | 5393 | 269.6 | pass |
| XuanTie-E902:default:memcpy | 173.50 | 3 | 5.0 | 54683189 | 315.2 | pass |
| XuanTie-E906:default:cmark | 99.90 | 3 | 6.3 | 14795618 | 148.1 | pass |
| XuanTie-E906:default:hello | 0.07 | 3 | 6.3 | 9817 | 140.2 | pass |
| XuanTie-E906:default:memcpy | 102.84 | 3 | 6.4 | 15445464 | 150.2 | pass |

## Carcilator status (per configuration; first failure cause)

Lint and interp columns are carried from 2026-11-04 (this run is native only). Native column is 2026-11-05.

| config | lint carc / verilator | interp (carried, cases pass/total) | native (cases pass/total) | first failure |
|---|---|---|---|---|
| BlackParrot:1x1 | ok / ok | 0/3 | 3/3 (build pass) | none |
| BlackParrot:2x2 | ok / ok | 0/3 | 3/3 (build pass) | none |
| BlackParrot:4x4 | ok / ok | 0/3 | 0/3 (build rc=137) | OOM under the runner's 18 GB cap |
| Caliptra:default | ok / ok | 0/5 | 5/5 (build pass) | none |
| Example:kind | ok / ok | 0/3 | 3/3 (build pass) | none |
| Example:loud | ok / ok | 0/2 | 2/2 (build pass) | none |
| HammerBlade:16x8 | ok / ok | 0/2 | 0/2 (build rc=137) | OOM under the runner's 18 GB cap |
| HammerBlade:2x1 | ok / ok | 0/2 | 2/2 (build pass) | none |
| HummingbirdV2-E203:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| HummingbirdV2-E203:nodelay | ok / ok | 0/3 | 3/3 (build pass) | none |
| NVDLA:default | ok / ok | 0/6 | 0/6 (build timeout) | rerun with 45 GB cap; build timeout at 10800 s |
| OpenPiton:16x16 | ok / ok | 0/3 | 0/3 (build rc=137) | OOM under the runner's 18 GB cap |
| OpenPiton:1x1 | ok / ok | 0/4 | 4/4 (build pass) | none |
| OpenPiton:2x2 | ok / ok | 0/4 | 0/4 (build diagnostic) | diagnostic: carcilator: cargo build of the generated crates failed |
| OpenPiton:4x4 | ok / ok | 0/4 | 0/4 (build diagnostic) | diagnostic: carcilator: cargo build of the generated crates failed |
| OpenPiton:8x8 | ok / ok | 0/4 | 0/4 (build rc=137) | rc=137: carc-native: function f0 of Def (instance 0) is not called typed from event-driven code: unsupported by the nati |
| OpenTitan:default | ok / ok | 0/5 | 5/5 (build pass) | none |
| Servant:qerv | ok / ok | 0/4 | 4/4 (build pass) | none |
| Servant:serv | ok / ok | 0/4 | 4/4 (build pass) | none |
| VeeR-EH1:asic | ok / ok | 0/4 | 4/4 (build pass) | none |
| VeeR-EH1:default | ok / ok | 0/4 | 4/4 (build pass) | none |
| VeeR-EH1:hiperf | ok / ok | 0/4 | 4/4 (build pass) | none |
| VeeR-EH2:asic | ok / ok | 0/7 | 7/7 (build pass) | none |
| VeeR-EH2:default | ok / ok | 0/7 | 7/7 (build pass) | none |
| VeeR-EH2:hiperf | ok / ok | 0/7 | 7/7 (build pass) | none |
| VeeR-EL2:asic | ok / ok | 0/4 | 4/4 (build pass) | none |
| VeeR-EL2:default | ok / ok | 0/4 | 4/4 (build pass) | none |
| VeeR-EL2:hiperf | ok / ok | 0/4 | 4/4 (build pass) | none |
| Vortex:huge | ok / ok | 0/3 | 0/3 (build rc=137) | rc=137: carc-native: copy forwarding: 74806 variables |
| Vortex:mini | ok / ok | 0/3 | 3/3 (build pass) | none |
| Vortex:sane | ok / ok | 0/3 | 0/3 (build diagnostic) | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:default-chisel3 | ok / ok | 0/5 | 0/5 (build rc=137) | rc=137: carc-native: copy forwarding: 216361 variables |
| XiangShan:default-chisel6 | ok / ok | 0/5 | 0/5 (build diagnostic) | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:mini-chisel3 | ok / ok | 0/5 | 0/5 (build diagnostic) | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:mini-chisel6 | ok / ok | 0/5 | 0/5 (build diagnostic) | diagnostic: carcilator: cargo build of the generated crates failed |
| XuanTie-C906:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| XuanTie-C910:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| XuanTie-E902:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| XuanTie-E906:default | ok / ok | 0/3 | 3/3 (build pass) | none |

## Blockers ranked by configurations blocked

| # | construct / cause | designs | configs |
|---|---|---|---|
