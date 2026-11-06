# RTLMeter results: Carcilator native vs Verilator

Date: 2026-11-05. Commit: carcilator 68bbbf1 (main). Previous run: 2026-11-04 (commits 0d213c6 + 558cec2).
Data: 424 JSONL records from runners A, B, C (rm/A, rm/B, rm/C) plus the NVDLA rerun D (rm/D.jsonl, 45 GB cap).
D's NVDLA rows replace A's NVDLA rows (A's build was OOM-killed under the 18 GB cap). Configs: 39 across 18 designs.

Verilator baseline sections below are carried unchanged from the 2026-11-04 run; they were not re-measured.

## Config-level summary

- Configs passing and faster on every test (stdout identical): 8
- Configs passing and slower on every test (stdout identical): 9
- Configs mixed (some cases faster, some slower, all identical): 9
- Configs failing (build failed/killed, run timed out, or stdout differs): 13

Per case, 114 table rows (one per config x test, plus one row per config whose build failed): 52 passing and faster, 45 passing and slower, 17 not passing or with an undefined ratio.

Ratio = our CPU s / Verilator CPU s (below 1.00 is faster). A ratio of n/a means Verilator's CPU time rounds to 0.00 s.
Census = final static schedule from the native build record. Build peak MB is the build process peak memory.

The 2026-11-04 config counts recomputed from its own NATIVE table are 8 faster / 5 slower / 7 mixed / 19 failing. The stated 8 / 8 / 4 / 19 in that doc does not match its own rows.

## Config-level changes since 2026-11-04

| config | category 2026-11-04 | category 2026-11-05 | build 2026-11-04 | build 2026-11-05 |
|---|---|---|---|---|
| BlackParrot:1x1 | failing | slower | pass | pass |
| BlackParrot:2x2 | failing | mixed | pass | pass |
| Caliptra:default | failing | slower | diagnostic | pass |
| HammerBlade:2x1 | failing | mixed | pass | pass |
| HummingbirdV2-E203:default | slower | faster | pass | pass |
| HummingbirdV2-E203:nodelay | mixed | slower | pass | pass |
| NVDLA:default | failing | failing | diagnostic | timeout |
| OpenPiton:1x1 | failing | mixed | pass | pass |
| OpenPiton:2x2 | failing | failing | pass | diagnostic |
| Servant:qerv | mixed | slower | pass | pass |
| Servant:serv | slower | mixed | pass | pass |
| VeeR-EH1:asic | mixed | slower | pass | pass |
| VeeR-EL2:asic | slower | mixed | pass | pass |
| Vortex:mini | failing | slower | diagnostic | pass |
| XiangShan:default-chisel3 | failing | failing | diagnostic | rc=137 |
| XuanTie-E902:default | faster | slower | pass | pass |

## NATIVE_ONLY table (per config, per test)

| config | test | build | stdout = Verilator | our CPU s | Verilator CPU s | ratio | ratio 2026-11-04 | run status | build wall s | build peak MB | census | cause |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| BlackParrot:1x1 | cmark | pass | yes | 55.89 | 29.44 | 1.90 | 6.02 | pass | 119.0 | 6906 | schedule has 60706 static units (ico 0, comb 55706, clocked groups 315), 24 of 62803 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:1x1 | dhry | pass | yes | 56.66 | 38.37 | 1.48 | 6.06 | pass | 119.0 | 6906 | schedule has 60706 static units (ico 0, comb 55706, clocked groups 315), 24 of 62803 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:1x1 | hello | pass | yes | 0.17 | 0.08 | 2.12 | 4.25 | pass | 119.0 | 6906 | schedule has 60706 static units (ico 0, comb 55706, clocked groups 315), 24 of 62803 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:2x2 | cmark | pass | yes | 106.84 | 56.44 | 1.89 | 2.95 | pass | 440.6 | 6563 | schedule has 215014 static units (ico 0, comb 195799, clocked groups 1239), 84 of 222384 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:2x2 | dhry | pass | yes | 44.51 | 54.05 | 0.82 | 1.89 | pass | 440.6 | 6563 | schedule has 215014 static units (ico 0, comb 195799, clocked groups 1239), 84 of 222384 dynamic, 0 forced dynamic | - |
| BlackParrot:2x2 | hello | pass | yes | 1.11 | 0.80 | 1.39 | 2.79 | pass | 440.6 | 6563 | schedule has 215014 static units (ico 0, comb 195799, clocked groups 1239), 84 of 222384 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| BlackParrot:4x4 | - | rc=137 | - |  |  |  |  | build rc=137 | 171.5 | 15695 | schedule has 777838 static units (ico 0, comb 705905, clocked groups 3847), 244 of 802772 dynamic, 0 forced dynamic | OOM under the runner's 18 GB cap |
| Caliptra:default | hello | pass | yes | 26.62 | 3.27 | 8.14 | - | pass | 1166.4 | 8054 | schedule has 84928 static units (ico 0, comb 62845, clocked groups 4224), 1134 of 90490 dynamic, 239 forced dynamic | slower than Verilator; no failure |
| Caliptra:default | hmac | pass | yes | 410.27 | 49.65 | 8.26 | - | pass | 1166.4 | 8054 | schedule has 84928 static units (ico 0, comb 62845, clocked groups 4224), 1134 of 90490 dynamic, 239 forced dynamic | slower than Verilator; no failure |
| Caliptra:default | mlkem | pass | yes | 1669.59 | 198.89 | 8.39 | - | pass | 1166.4 | 8054 | schedule has 84928 static units (ico 0, comb 62845, clocked groups 4224), 1134 of 90490 dynamic, 239 forced dynamic | slower than Verilator; no failure |
| Caliptra:default | sha3 | pass | yes | 524.11 | 62.15 | 8.43 | - | pass | 1166.4 | 8054 | schedule has 84928 static units (ico 0, comb 62845, clocked groups 4224), 1134 of 90490 dynamic, 239 forced dynamic | slower than Verilator; no failure |
| Caliptra:default | trng | pass | yes | 667.22 | 80.71 | 8.27 | - | pass | 1166.4 | 8054 | schedule has 84928 static units (ico 0, comb 62845, clocked groups 4224), 1134 of 90490 dynamic, 239 forced dynamic | slower than Verilator; no failure |
| Example:kind | friend | pass | yes | 0.28 | 0.20 | 1.40 | 1.19 | pass | 5.6 | 394 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic | slower than Verilator; no failure |
| Example:kind | hello | pass | yes | 0.28 | 0.21 | 1.33 | 1.14 | pass | 5.6 | 394 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic | slower than Verilator; no failure |
| Example:kind | user | pass | yes | 0.28 | 0.21 | 1.33 | 1.19 | pass | 5.6 | 394 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic | slower than Verilator; no failure |
| Example:loud | hello | pass | yes | 0.29 | 0.21 | 1.38 | 1.33 | pass | 2.1 | 211 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 3 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Example:loud | user | pass | yes | 0.30 | 0.22 | 1.36 | 1.19 | pass | 2.1 | 211 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 3 of 7 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HammerBlade:16x8 | - | rc=137 | - |  |  |  |  | build rc=137 | 148.6 | 18416 | schedule has 1687878 static units (ico 0, comb 1555425, clocked groups 26472), 5231 of 1750322 dynamic, 0 forced dynamic | OOM under the runner's 18 GB cap |
| HammerBlade:2x1 | amoadd | pass | yes | 72.69 | 41.90 | 1.73 | 6.38 | pass | 94.0 | 5012 | schedule has 45993 static units (ico 0, comb 42871, clocked groups 193), 112 of 47587 dynamic, 3 forced dynamic | slower than Verilator; no failure |
| HammerBlade:2x1 | hello | pass | yes | 0.02 | 0.04 | 0.50 | 178.25 | pass | 94.0 | 5012 | schedule has 45993 static units (ico 0, comb 42871, clocked groups 193), 112 of 47587 dynamic, 3 forced dynamic | - |
| HummingbirdV2-E203:default | cmark | pass | yes | 4.71 | 69.53 | 0.07 | 2.39 | pass | 158.3 | 1889 | schedule has 18767 static units (ico 0, comb 17237, clocked groups 154), 5 of 21499 dynamic, 0 forced dynamic | - |
| HummingbirdV2-E203:default | dhry | pass | yes | 5.77 | 66.92 | 0.09 | 2.41 | pass | 158.3 | 1889 | schedule has 18767 static units (ico 0, comb 17237, clocked groups 154), 5 of 21499 dynamic, 0 forced dynamic | - |
| HummingbirdV2-E203:default | hello | pass | yes | 0.01 | 0.06 | 0.17 | 1.67 | pass | 158.3 | 1889 | schedule has 18767 static units (ico 0, comb 17237, clocked groups 154), 5 of 21499 dynamic, 0 forced dynamic | - |
| HummingbirdV2-E203:nodelay | cmark | pass | yes | 53.70 | 49.36 | 1.09 | 1.33 | pass | 122.5 | 1887 | schedule has 18767 static units (ico 0, comb 17237, clocked groups 154), 5 of 21499 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HummingbirdV2-E203:nodelay | dhry | pass | yes | 63.29 | 56.81 | 1.11 | 1.42 | pass | 122.5 | 1887 | schedule has 18767 static units (ico 0, comb 17237, clocked groups 154), 5 of 21499 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| HummingbirdV2-E203:nodelay | hello | pass | yes | 0.00 | 0.00 | n/a |  | pass | 122.5 | 1887 | schedule has 18767 static units (ico 0, comb 17237, clocked groups 154), 5 of 21499 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| NVDLA:default | - | timeout | - |  |  |  |  | build timeout | 10801.0 |  | schedule has 615182 static units (ico 0, comb 518551, clocked groups 15698), 13 of 663016 dynamic, 0 forced dynamic | rerun with 45 GB cap; build timeout at 10801 s |
| OpenPiton:16x16 | - | rc=137 | - |  |  |  |  | build rc=137 | 48.3 | 18410 | - | OOM under the runner's 18 GB cap |
| OpenPiton:1x1 | dhry | pass | yes | 37.48 | 34.32 | 1.09 |  | pass | 55.3 | 3449 | schedule has 25440 static units (ico 0, comb 17439, clocked groups 357), 27 of 25568 dynamic, 5 forced dynamic | slower than Verilator; no failure |
| OpenPiton:1x1 | fib | pass | yes | 30.84 | 35.98 | 0.86 |  | pass | 55.3 | 3449 | schedule has 25440 static units (ico 0, comb 17439, clocked groups 357), 27 of 25568 dynamic, 5 forced dynamic | - |
| OpenPiton:1x1 | hello | pass | yes | 0.09 | 0.10 | 0.90 |  | pass | 55.3 | 3449 | schedule has 25440 static units (ico 0, comb 17439, clocked groups 357), 27 of 25568 dynamic, 5 forced dynamic | - |
| OpenPiton:1x1 | token | pass | yes | 30.44 | 35.32 | 0.86 |  | pass | 55.3 | 3449 | schedule has 25440 static units (ico 0, comb 17439, clocked groups 357), 27 of 25568 dynamic, 5 forced dynamic | - |
| OpenPiton:2x2 | - | diagnostic | - |  |  |  | - | build diagnostic | 1063.8 | 9792 | schedule has 92862 static units (ico 0, comb 62352, clocked groups 825), 48 of 93287 dynamic, 17 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| OpenPiton:4x4 | - | diagnostic | - |  |  |  |  | build diagnostic | 247.9 | 14296 | schedule has 363402 static units (ico 0, comb 242856, clocked groups 2697), 132 of 365015 dynamic, 65 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| OpenPiton:8x8 | - | rc=137 | - |  |  |  |  | build rc=137 | 2927.0 | 18418 | schedule has 1457306 static units (ico 0, comb 976680, clocked groups 10185), 468 of 1463671 dynamic, 257 forced dynamic | rc=137: carc-native: function f0 of Def (instance 0) is not called typed from event-driven code: unsupported by the native generator: system task in a function called f |
| OpenTitan:default | aes | pass | yes | 21.71 | 77.22 | 0.28 | 0.51 | pass | 325.4 | 5817 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | - |
| OpenTitan:default | cmark | pass | yes | 28.75 | 101.84 | 0.28 | 0.54 | pass | 325.4 | 5817 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | - |
| OpenTitan:default | hello | pass | yes | 2.13 | 11.73 | 0.18 | 0.28 | pass | 325.4 | 5817 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | - |
| OpenTitan:default | rsa | pass | yes | 28.74 | 81.93 | 0.35 | 0.68 | pass | 325.4 | 5817 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | - |
| OpenTitan:default | sha | pass | yes | 23.31 | 80.05 | 0.29 | 0.57 | pass | 325.4 | 5817 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | - |
| Servant:qerv | cmark | pass | yes | 43.47 | 41.05 | 1.06 | 1.12 | pass | 1.4 | 263 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:qerv | dhry | pass | yes | 44.15 | 41.52 | 1.06 | 1.13 | pass | 1.4 | 263 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:qerv | hello | pass | yes | 0.00 | 0.00 | n/a |  | pass | 1.4 | 263 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| Servant:qerv | phil | pass | yes | 48.67 | 46.07 | 1.06 | 1.14 | pass | 1.4 | 263 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | cmark | pass | yes | 40.16 | 39.57 | 1.01 | 1.10 | pass | 1.3 | 268 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | dhry | pass | yes | 43.51 | 43.69 | 1.00 | 1.11 | pass | 1.3 | 268 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | hello | pass | yes | 0.02 | 0.02 | 1.00 | 1.00 | pass | 1.3 | 268 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Servant:serv | phil | pass | yes | 46.31 | 46.68 | 0.99 | 1.12 | pass | 1.3 | 268 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | - |
| VeeR-EH1:asic | cmark | pass | yes | 56.34 | 43.86 | 1.28 | 1.24 | pass | 22.6 | 1819 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | cmark_iccm | pass | yes | 68.32 | 45.22 | 1.51 | 1.39 | pass | 22.6 | 1819 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | dhry | pass | yes | 70.30 | 43.87 | 1.60 | 1.44 | pass | 22.6 | 1819 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:asic | hello | pass | yes | 0.01 | 0.00 | n/a |  | pass | 22.6 | 1819 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| VeeR-EH1:default | cmark | pass | yes | 48.88 | 58.76 | 0.83 | 0.84 | pass | 21.6 | 1805 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | - |
| VeeR-EH1:default | cmark_iccm | pass | yes | 68.04 | 60.19 | 1.13 | 1.13 | pass | 21.6 | 1805 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:default | dhry | pass | yes | 73.58 | 60.50 | 1.22 | 1.22 | pass | 21.6 | 1805 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:default | hello | pass | yes | 0.00 | 0.00 | n/a |  | pass | 21.6 | 1805 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | Verilator CPU 0.00 s (below timer resolution); ratio undefined |
| VeeR-EH1:hiperf | cmark | pass | yes | 43.06 | 56.69 | 0.76 | 0.69 | pass | 47.2 | 4621 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | - |
| VeeR-EH1:hiperf | cmark_iccm | pass | yes | 66.74 | 57.11 | 1.17 | 1.27 | pass | 47.2 | 4621 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:hiperf | dhry | pass | yes | 75.01 | 55.18 | 1.36 | 1.35 | pass | 47.2 | 4621 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH1:hiperf | hello | pass | yes | 0.01 | 0.01 | 1.00 | 2.00 | pass | 47.2 | 4621 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:asic | cmark | pass | yes | 22.37 | 53.74 | 0.42 | 0.47 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | cmark_iccm | pass | yes | 17.23 | 34.46 | 0.50 | 0.54 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | cmark_iccm_mt | pass | yes | 28.58 | 54.21 | 0.53 | 0.60 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | cmark_mt | pass | yes | 34.15 | 70.42 | 0.48 | 0.58 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | dhry | pass | yes | 20.04 | 35.94 | 0.56 | 0.58 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | dhry_mt | pass | yes | 22.82 | 42.34 | 0.54 | 0.65 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:asic | hello | pass | yes | 0.07 | 0.14 | 0.50 | 0.67 | pass | 54.0 | 4524 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark | pass | yes | 23.27 | 37.42 | 0.62 | 0.65 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark_iccm | pass | yes | 28.27 | 36.04 | 0.78 | 0.84 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark_iccm_mt | pass | yes | 33.58 | 35.38 | 0.95 | 1.05 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | cmark_mt | pass | yes | 42.49 | 42.10 | 1.01 | 1.02 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:default | dhry | pass | yes | 35.24 | 36.47 | 0.97 | 1.01 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | - |
| VeeR-EH2:default | dhry_mt | pass | yes | 41.55 | 35.74 | 1.16 | 1.27 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:default | hello | pass | yes | 0.05 | 0.04 | 1.25 | 1.25 | pass | 50.4 | 4345 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EH2:hiperf | cmark | pass | yes | 15.97 | 56.64 | 0.28 | 0.31 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | cmark_iccm | pass | yes | 23.52 | 60.95 | 0.39 | 0.47 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | cmark_iccm_mt | pass | yes | 33.89 | 74.04 | 0.46 | 0.57 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | cmark_mt | pass | yes | 29.27 | 66.21 | 0.44 | 0.54 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | dhry | pass | yes | 26.82 | 55.76 | 0.48 | 0.64 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | dhry_mt | pass | yes | 42.23 | 57.37 | 0.74 | 0.98 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EH2:hiperf | hello | pass | yes | 0.09 | 0.13 | 0.69 | 0.86 | pass | 82.4 | 7446 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | cmark | pass | yes | 35.36 | 36.78 | 0.96 | 1.69 | pass | 36.8 | 2434 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | cmark_iccm | pass | yes | 35.82 | 37.47 | 0.96 | 1.71 | pass | 36.8 | 2434 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | - |
| VeeR-EL2:asic | dhry | pass | yes | 36.29 | 36.35 | 1.00 | 1.77 | pass | 36.8 | 2434 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EL2:asic | hello | pass | yes | 0.03 | 0.03 | 1.00 | 2.00 | pass | 36.8 | 2434 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| VeeR-EL2:default | cmark | pass | yes | 29.41 | 45.56 | 0.65 | 0.69 | pass | 34.4 | 2396 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:default | cmark_iccm | pass | yes | 32.18 | 50.15 | 0.64 | 0.71 | pass | 34.4 | 2396 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:default | dhry | pass | yes | 35.85 | 49.27 | 0.73 | 0.81 | pass | 34.4 | 2396 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:default | hello | pass | yes | 0.01 | 0.02 | 0.50 | 0.50 | pass | 34.4 | 2396 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | cmark | pass | yes | 24.82 | 52.12 | 0.48 | 0.56 | pass | 41.6 | 3563 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | cmark_iccm | pass | yes | 25.66 | 52.79 | 0.49 | 0.60 | pass | 41.6 | 3563 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | dhry | pass | yes | 31.34 | 54.82 | 0.57 | 0.69 | pass | 41.6 | 3563 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | - |
| VeeR-EL2:hiperf | hello | pass | yes | 0.02 | 0.02 | 1.00 | 1.50 | pass | 41.6 | 3563 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | slower than Verilator; no failure |
| Vortex:huge | - | rc=137 | - |  |  |  |  | build rc=137 | 4714.3 | 18417 | schedule has 1963475 static units (ico 0, comb 1331204, clocked groups 514), 3059 of 1973704 dynamic, 2032 forced dynamic | rc=137: carc-native: copy forwarding: 74806 variables |
| Vortex:mini | hello | pass | yes | 0.55 | 0.23 | 2.39 | - | pass | 51.9 | 2509 | schedule has 20676 static units (ico 0, comb 15291, clocked groups 6), 49 of 20783 dynamic, 38 forced dynamic | slower than Verilator; no failure |
| Vortex:mini | saxpy | pass | yes | 70.24 | 27.29 | 2.57 | - | pass | 51.9 | 2509 | schedule has 20676 static units (ico 0, comb 15291, clocked groups 6), 49 of 20783 dynamic, 38 forced dynamic | slower than Verilator; no failure |
| Vortex:mini | sgemm | pass | yes | 106.32 | 24.26 | 4.38 | - | pass | 51.9 | 2509 | schedule has 20676 static units (ico 0, comb 15291, clocked groups 6), 49 of 20783 dynamic, 38 forced dynamic | slower than Verilator; no failure |
| Vortex:sane | - | diagnostic | - |  |  |  |  | build diagnostic | 232.0 | 15806 | schedule has 242015 static units (ico 0, comb 163555, clocked groups 66), 321 of 243234 dynamic, 190 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:default-chisel3 | - | rc=137 | - |  |  |  |  | build rc=137 | 704.5 | 18417 | schedule has 1649925 static units (ico 0, comb 1565319, clocked groups 3616), 550 of 1652770 dynamic, 544 forced dynamic | rc=137: carc-native: copy forwarding: 216361 variables |
| XiangShan:default-chisel6 | - | diagnostic | - |  |  |  |  | build diagnostic | 230.5 | 12294 | schedule has 346970 static units (ico 0, comb 342185, clocked groups 362), 565 of 350175 dynamic, 559 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:mini-chisel3 | - | diagnostic | - |  |  |  |  | build diagnostic | 247.0 | 12383 | schedule has 560224 static units (ico 0, comb 526135, clocked groups 2218), 332 of 562052 dynamic, 326 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:mini-chisel6 | - | diagnostic | - |  |  |  |  | build diagnostic | 173.6 | 15951 | schedule has 128517 static units (ico 0, comb 125642, clocked groups 36), 337 of 130603 dynamic, 331 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| XuanTie-C906:default | cmark | pass | yes | 31.82 | 64.38 | 0.49 | 0.62 | pass | 69.1 | 4477 | schedule has 42706 static units (ico 0, comb 35751, clocked groups 811), 31 of 45720 dynamic, 18 forced dynamic | - |
| XuanTie-C906:default | hello | pass | yes | 0.02 | 0.12 | 0.17 | 0.33 | pass | 69.1 | 4477 | schedule has 42706 static units (ico 0, comb 35751, clocked groups 811), 31 of 45720 dynamic, 18 forced dynamic | - |
| XuanTie-C906:default | memcpy | pass | yes | 43.02 | 69.77 | 0.62 | 0.82 | pass | 69.1 | 4477 | schedule has 42706 static units (ico 0, comb 35751, clocked groups 811), 31 of 45720 dynamic, 18 forced dynamic | - |
| XuanTie-C910:default | cmark | pass | yes | 42.52 | 75.38 | 0.56 | 0.72 | pass | 521.1 | 3920 | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic | - |
| XuanTie-C910:default | hello | pass | yes | 0.22 | 1.74 | 0.13 | 0.13 | pass | 521.1 | 3920 | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic | - |
| XuanTie-C910:default | memcpy | pass | yes | 55.12 | 87.75 | 0.63 | 0.77 | pass | 521.1 | 3920 | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic | - |
| XuanTie-E902:default | cmark | pass | yes | 274.30 | 254.48 | 1.08 | 0.76 | pass | 37.6 | 1406 | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic | slower than Verilator; no failure |
| XuanTie-E902:default | hello | pass | yes | 0.03 | 0.03 | 1.00 | 0.50 | pass | 37.6 | 1406 | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic | slower than Verilator; no failure |
| XuanTie-E902:default | memcpy | pass | yes | 277.91 | 258.00 | 1.08 | 0.79 | pass | 37.6 | 1406 | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic | slower than Verilator; no failure |
| XuanTie-E906:default | cmark | pass | yes | 76.63 | 103.12 | 0.74 | 0.86 | pass | 54.6 | 3262 | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic | - |
| XuanTie-E906:default | hello | pass | yes | 0.05 | 0.08 | 0.62 | 0.57 | pass | 54.6 | 3262 | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic | - |
| XuanTie-E906:default | memcpy | pass | yes | 81.32 | 102.25 | 0.80 | 0.89 | pass | 54.6 | 3262 | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic | - |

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
