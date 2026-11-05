# RTLMeter results: Carcilator native vs Verilator

Date: 2026-11-04. Commits: carcilator 0d213c6 (base) + harness commit 558cec2 (rtlmeter_carc NATIVE_ONLY mode).
Data: 424 JSONL records from three harness runners (rm/A, rm/B, rm/C; PIDs 1054676/7/8). Configs: 39 across 15 designs.

## Config-level summary

- Configs passing and faster than Verilator on every case (stdout identical): 8
- Configs passing and slower than Verilator on every case (stdout identical): 8
- Configs mixed (some cases faster, some slower, all identical): 4
- Configs failing (build failed/killed, or a run timed out, or stdout differs): 19

Per case, 111 table rows (one per config x test, plus one row per config whose build failed): 42 passing and faster, 39 passing and slower, 30 not passing (of which 19 are build-failure rows, 8 timeouts, 3 stdout differs).

Ratio = our CPU s / Verilator CPU s (below 1.00 is faster). Census = final static schedule from the native build record. Build peak MB is the build process peak memory.

## NATIVE_ONLY table (per config, per test)

| config | test | build | stdout = Verilator | our CPU s | Verilator CPU s | ratio | run status | build wall s | build peak MB | census | cause |
|---|---|---|---|---|---|---|---|---|---|---|---|
| BlackParrot:1x1 | cmark | pass | no | 131.25 | 21.79 | 6.02 | pass | 489.5 | 6564 | schedule has 60678 static units (ico 0, comb 55687, clocked groups 315), 52 of 62803 dynamic, 28 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:1x1 | dhry | pass | no | 137.96 | 22.78 | 6.06 | pass | 489.5 | 6564 | schedule has 60678 static units (ico 0, comb 55687, clocked groups 315), 52 of 62803 dynamic, 28 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:1x1 | hello | pass | no | 0.17 | 0.04 | 4.25 | pass | 489.5 | 6564 | schedule has 60678 static units (ico 0, comb 55687, clocked groups 315), 52 of 62803 dynamic, 28 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:2x2 | cmark | pass | no | 160.90 | 54.56 | 2.95 | pass | 714.6 | 6333 | schedule has 214902 static units (ico 0, comb 195723, clocked groups 1239), 196 of 222384 dynamic, 112 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:2x2 | dhry | pass | no | 98.03 | 51.94 | 1.89 | pass | 714.6 | 6333 | schedule has 214902 static units (ico 0, comb 195723, clocked groups 1239), 196 of 222384 dynamic, 112 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:2x2 | hello | pass | no | 2.18 | 0.78 | 2.79 | pass | 714.6 | 6333 | schedule has 214902 static units (ico 0, comb 195723, clocked groups 1239), 196 of 222384 dynamic, 112 forced dynamic | post-hook ok; stdout differs from Verilator |
| BlackParrot:4x4 | - | rc=137 | - |  |  |  | build rc=137 | 506.4 | 23336 | schedule has 777406 static units (ico 0, comb 705601, clocked groups 3847), 676 of 802772 dynamic, 432 forced dynamic | rc=137: carc-native: no per-Definition static schedule (a unit of a child instance runs dynamically); flatten: 777406 static units |
| Caliptra:default | - | diagnostic | - |  |  |  | build diagnostic | 237.4 | 8373 | schedule has 82284 static units (ico 0, comb 61467, clocked groups 2984), 3778 of 90490 dynamic, 234 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| Example:kind | friend | pass | yes | 0.25 | 0.21 | 1.19 | pass | 6.9 | 388 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic |
| Example:kind | hello | pass | yes | 0.24 | 0.21 | 1.14 | pass | 6.9 | 388 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic |
| Example:kind | user | pass | yes | 0.25 | 0.21 | 1.19 | pass | 6.9 | 388 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 2 of 7 dynamic, 1 forced dynamic |
| Example:loud | hello | pass | yes | 0.28 | 0.21 | 1.33 | pass | 2.5 | 207 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 3 of 7 dynamic, 0 forced dynamic | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 3 of 7 dynamic, 0 forced dynamic |
| Example:loud | user | pass | yes | 0.25 | 0.21 | 1.19 | pass | 2.5 | 207 | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 3 of 7 dynamic, 0 forced dynamic | schedule has 2 static units (ico 0, comb 0, clocked groups 2), 3 of 7 dynamic, 0 forced dynamic |
| HammerBlade:16x8 | - | rc=137 | - |  |  |  | build rc=137 | 204.3 | 38423 | schedule has 1687878 static units (ico 0, comb 1555425, clocked groups 26472), 5231 of 1750322 dynamic, 0 forced dynamic | rc=137: carc-native: static plan failed: unsupported by the native generator: a unit of a child instance runs dynamically |
| HammerBlade:2x1 | amoadd | pass | no | 259.41 | 40.67 | 6.38 | pass | 225.7 | 4760 | schedule has 45970 static units (ico 0, comb 42857, clocked groups 193), 135 of 47587 dynamic, 26 forced dynamic | post-hook ok; stdout differs from Verilator |
| HammerBlade:2x1 | hello | pass | no | 7.13 | 0.04 | 178.25 | pass | 225.7 | 4760 | schedule has 45970 static units (ico 0, comb 42857, clocked groups 193), 135 of 47587 dynamic, 26 forced dynamic | post-hook ok; stdout differs from Verilator |
| HummingbirdV2-E203:default | cmark | pass | yes | 142.75 | 59.82 | 2.39 | pass | 101.7 | 2029 | schedule has 18232 static units (ico 0, comb 17223, clocked groups 136), 540 of 21499 dynamic, 1 forced dynamic | schedule has 18232 static units (ico 0, comb 17223, clocked groups 136), 540 of 21499 dynamic, 1 forced dynamic |
| HummingbirdV2-E203:default | dhry | pass | yes | 148.89 | 61.70 | 2.41 | pass | 101.7 | 2029 | schedule has 18232 static units (ico 0, comb 17223, clocked groups 136), 540 of 21499 dynamic, 1 forced dynamic | schedule has 18232 static units (ico 0, comb 17223, clocked groups 136), 540 of 21499 dynamic, 1 forced dynamic |
| HummingbirdV2-E203:default | hello | pass | yes | 0.10 | 0.06 | 1.67 | pass | 101.7 | 2029 | schedule has 18232 static units (ico 0, comb 17223, clocked groups 136), 540 of 21499 dynamic, 1 forced dynamic | schedule has 18232 static units (ico 0, comb 17223, clocked groups 136), 540 of 21499 dynamic, 1 forced dynamic |
| HummingbirdV2-E203:nodelay | cmark | pass | yes | 63.55 | 47.71 | 1.33 | pass | 101.7 | 1820 | schedule has 18766 static units (ico 0, comb 17237, clocked groups 154), 6 of 21499 dynamic, 1 forced dynamic | schedule has 18766 static units (ico 0, comb 17237, clocked groups 154), 6 of 21499 dynamic, 1 forced dynamic |
| HummingbirdV2-E203:nodelay | dhry | pass | yes | 67.40 | 47.42 | 1.42 | pass | 101.7 | 1820 | schedule has 18766 static units (ico 0, comb 17237, clocked groups 154), 6 of 21499 dynamic, 1 forced dynamic | schedule has 18766 static units (ico 0, comb 17237, clocked groups 154), 6 of 21499 dynamic, 1 forced dynamic |
| HummingbirdV2-E203:nodelay | hello | pass | yes | 0.00 | 0.00 |  | pass | 101.7 | 1820 | schedule has 18766 static units (ico 0, comb 17237, clocked groups 154), 6 of 21499 dynamic, 1 forced dynamic | schedule has 18766 static units (ico 0, comb 17237, clocked groups 154), 6 of 21499 dynamic, 1 forced dynamic |
| NVDLA:default | - | diagnostic | - |  |  |  | build diagnostic | 599.1 | 12739 | schedule has 609526 static units (ico 0, comb 518531, clocked groups 10062), 5669 of 663016 dynamic, 20 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| OpenPiton:16x16 | - | rc=137 | - |  |  |  | build rc=137 | 4327.4 | 40876 |  | rc=137:  |
| OpenPiton:1x1 | dhry | pass | - | 0.00 | 34.18 |  | timeout | 152.8 | 3488 | schedule has 24942 static units (ico 0, comb 17348, clocked groups 357), 525 of 25568 dynamic, 213 forced dynamic | timeout (run_timeout 346.2 s) |
| OpenPiton:1x1 | fib | pass | - | 0.00 | 35.09 |  | timeout | 152.8 | 3488 | schedule has 24942 static units (ico 0, comb 17348, clocked groups 357), 525 of 25568 dynamic, 213 forced dynamic | timeout (run_timeout 364.3 s) |
| OpenPiton:1x1 | hello | pass | - | 0.00 | 0.10 |  | timeout | 152.8 | 3488 | schedule has 24942 static units (ico 0, comb 17348, clocked groups 357), 525 of 25568 dynamic, 213 forced dynamic | timeout (run_timeout 120 s) |
| OpenPiton:1x1 | token | pass | - | 0.00 | 34.78 |  | timeout | 152.8 | 3488 | schedule has 24942 static units (ico 0, comb 17348, clocked groups 357), 525 of 25568 dynamic, 213 forced dynamic | timeout (run_timeout 358.29999999999995 s) |
| OpenPiton:2x2 | dhry | pass | - | 0.00 | 52.32 |  | timeout | 1353.7 | 11556 | schedule has 90870 static units (ico 0, comb 61988, clocked groups 825), 2040 of 93287 dynamic, 849 forced dynamic | timeout (run_timeout 518.6 s) |
| OpenPiton:2x2 | fib | pass | - | 0.00 | 55.82 |  | timeout | 1353.7 | 11556 | schedule has 90870 static units (ico 0, comb 61988, clocked groups 825), 2040 of 93287 dynamic, 849 forced dynamic | timeout (run_timeout 541.7 s) |
| OpenPiton:2x2 | hello | pass | - | 0.00 | 0.77 |  | timeout | 1353.7 | 11556 | schedule has 90870 static units (ico 0, comb 61988, clocked groups 825), 2040 of 93287 dynamic, 849 forced dynamic | timeout (run_timeout 120 s) |
| OpenPiton:2x2 | token | pass | - | 0.00 | 52.56 |  | timeout | 1353.7 | 11556 | schedule has 90870 static units (ico 0, comb 61988, clocked groups 825), 2040 of 93287 dynamic, 849 forced dynamic | timeout (run_timeout 536.1 s) |
| OpenPiton:4x4 | - | diagnostic | - |  |  |  | build diagnostic | 3638.3 | 34144 | schedule has 355434 static units (ico 0, comb 241400, clocked groups 2697), 8100 of 365015 dynamic, 3393 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| OpenPiton:8x8 | - | rc=137 | - |  |  |  | build rc=137 | 1543.3 | 28585 | schedule has 1425434 static units (ico 0, comb 970856, clocked groups 10185), 32340 of 1463671 dynamic, 13569 forced dynamic | rc=137: carc-native: copy forwarding: 35203 variables |
| OpenTitan:default | aes | pass | yes | 39.61 | 78.07 | 0.51 | pass | 476.6 | 7254 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic |
| OpenTitan:default | cmark | pass | yes | 53.01 | 97.68 | 0.54 | pass | 476.6 | 7254 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic |
| OpenTitan:default | hello | pass | yes | 3.18 | 11.27 | 0.28 | pass | 476.6 | 7254 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic |
| OpenTitan:default | rsa | pass | yes | 54.12 | 79.10 | 0.68 | pass | 476.6 | 7254 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic |
| OpenTitan:default | sha | pass | yes | 43.00 | 76.05 | 0.57 | pass | 476.6 | 7254 | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic | schedule has 175993 static units (ico 0, comb 136729, clocked groups 402), 94 of 208634 dynamic, 82 forced dynamic |
| Servant:qerv | cmark | pass | yes | 46.94 | 41.73 | 1.12 | pass | 2.0 | 252 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic |
| Servant:qerv | dhry | pass | yes | 47.37 | 41.98 | 1.13 | pass | 2.0 | 252 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic |
| Servant:qerv | hello | pass | yes | 0.00 | 0.00 |  | pass | 2.0 | 252 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic |
| Servant:qerv | phil | pass | yes | 52.76 | 46.26 | 1.14 | pass | 2.0 | 252 | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic | schedule has 258 static units (ico 0, comb 231, clocked groups 2), 3 of 272 dynamic, 0 forced dynamic |
| Servant:serv | cmark | pass | yes | 43.54 | 39.42 | 1.10 | pass | 1.4 | 273 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic |
| Servant:serv | dhry | pass | yes | 47.95 | 43.19 | 1.11 | pass | 1.4 | 273 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic |
| Servant:serv | hello | pass | yes | 0.02 | 0.02 | 1.00 | pass | 1.4 | 273 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic |
| Servant:serv | phil | pass | yes | 51.37 | 46.00 | 1.12 | pass | 1.4 | 273 | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic | schedule has 245 static units (ico 0, comb 218, clocked groups 2), 3 of 259 dynamic, 0 forced dynamic |
| VeeR-EH1:asic | cmark | pass | yes | 54.97 | 44.30 | 1.24 | pass | 57.3 | 1840 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic |
| VeeR-EH1:asic | cmark_iccm | pass | yes | 67.51 | 48.48 | 1.39 | pass | 57.3 | 1840 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic |
| VeeR-EH1:asic | dhry | pass | yes | 69.95 | 48.55 | 1.44 | pass | 57.3 | 1840 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic |
| VeeR-EH1:asic | hello | pass | yes | 0.01 | 0.00 |  | pass | 57.3 | 1840 | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic | schedule has 12808 static units (ico 0, comb 10794, clocked groups 872), 1 of 13517 dynamic, 0 forced dynamic |
| VeeR-EH1:default | cmark | pass | yes | 49.66 | 59.36 | 0.84 | pass | 49.4 | 1796 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic |
| VeeR-EH1:default | cmark_iccm | pass | yes | 68.72 | 60.87 | 1.13 | pass | 49.4 | 1796 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic |
| VeeR-EH1:default | dhry | pass | yes | 73.92 | 60.75 | 1.22 | pass | 49.4 | 1796 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic |
| VeeR-EH1:default | hello | pass | yes | 0.01 | 0.00 |  | pass | 49.4 | 1796 | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic | schedule has 12267 static units (ico 0, comb 10689, clocked groups 79), 1 of 12862 dynamic, 0 forced dynamic |
| VeeR-EH1:hiperf | cmark | pass | yes | 43.85 | 63.15 | 0.69 | pass | 308.5 | 4366 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic |
| VeeR-EH1:hiperf | cmark_iccm | pass | yes | 68.56 | 54.12 | 1.27 | pass | 308.5 | 4366 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic |
| VeeR-EH1:hiperf | dhry | pass | yes | 76.93 | 57.06 | 1.35 | pass | 308.5 | 4366 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic |
| VeeR-EH1:hiperf | hello | pass | yes | 0.02 | 0.01 | 2.00 | pass | 308.5 | 4366 | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic | schedule has 33659 static units (ico 0, comb 29361, clocked groups 79), 1 of 36414 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | cmark | pass | yes | 25.42 | 53.96 | 0.47 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | cmark_iccm | pass | yes | 19.05 | 35.14 | 0.54 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | cmark_iccm_mt | pass | yes | 31.42 | 52.07 | 0.60 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | cmark_mt | pass | yes | 38.27 | 66.26 | 0.58 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | dhry | pass | yes | 21.95 | 37.82 | 0.58 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | dhry_mt | pass | yes | 24.04 | 36.73 | 0.65 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:asic | hello | pass | yes | 0.08 | 0.12 | 0.67 | pass | 375.7 | 4277 | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic | schedule has 38125 static units (ico 0, comb 32317, clocked groups 2594), 1 of 39839 dynamic, 0 forced dynamic |
| VeeR-EH2:default | cmark | pass | yes | 23.66 | 36.20 | 0.65 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:default | cmark_iccm | pass | yes | 29.23 | 34.98 | 0.84 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:default | cmark_iccm_mt | pass | yes | 35.48 | 33.84 | 1.05 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:default | cmark_mt | pass | yes | 42.27 | 41.42 | 1.02 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:default | dhry | pass | yes | 35.44 | 35.00 | 1.01 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:default | dhry_mt | pass | yes | 45.49 | 35.70 | 1.27 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:default | hello | pass | yes | 0.05 | 0.04 | 1.25 | pass | 329.3 | 4123 | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic | schedule has 35851 static units (ico 0, comb 30180, clocked groups 83), 1 of 37106 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | cmark | pass | yes | 18.26 | 58.69 | 0.31 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | cmark_iccm | pass | yes | 29.38 | 62.91 | 0.47 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | cmark_iccm_mt | pass | yes | 42.09 | 74.24 | 0.57 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | cmark_mt | pass | yes | 34.96 | 65.05 | 0.54 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | dhry | pass | yes | 34.76 | 54.28 | 0.64 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | dhry_mt | pass | yes | 53.68 | 54.69 | 0.98 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EH2:hiperf | hello | pass | yes | 0.12 | 0.14 | 0.86 | pass | 944.0 | 7079 | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic | schedule has 64747 static units (ico 0, comb 55492, clocked groups 83), 1 of 66002 dynamic, 0 forced dynamic |
| VeeR-EL2:asic | cmark | pass | yes | 61.96 | 36.72 | 1.69 | pass | 108.2 | 2508 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic |
| VeeR-EL2:asic | cmark_iccm | pass | yes | 64.01 | 37.34 | 1.71 | pass | 108.2 | 2508 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic |
| VeeR-EL2:asic | dhry | pass | yes | 64.71 | 36.49 | 1.77 | pass | 108.2 | 2508 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic |
| VeeR-EL2:asic | hello | pass | yes | 0.06 | 0.03 | 2.00 | pass | 108.2 | 2508 | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic | schedule has 18656 static units (ico 0, comb 15703, clocked groups 1777), 3 of 19490 dynamic, 0 forced dynamic |
| VeeR-EL2:default | cmark | pass | yes | 32.30 | 46.62 | 0.69 | pass | 99.8 | 2412 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic |
| VeeR-EL2:default | cmark_iccm | pass | yes | 36.02 | 50.38 | 0.71 | pass | 99.8 | 2412 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic |
| VeeR-EL2:default | dhry | pass | yes | 40.31 | 49.57 | 0.81 | pass | 99.8 | 2412 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic |
| VeeR-EL2:default | hello | pass | yes | 0.01 | 0.02 | 0.50 | pass | 99.8 | 2412 | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic | schedule has 16941 static units (ico 0, comb 14009, clocked groups 41), 3 of 17757 dynamic, 0 forced dynamic |
| VeeR-EL2:hiperf | cmark | pass | yes | 28.93 | 51.88 | 0.56 | pass | 184.2 | 3354 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic |
| VeeR-EL2:hiperf | cmark_iccm | pass | yes | 31.52 | 52.31 | 0.60 | pass | 184.2 | 3354 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic |
| VeeR-EL2:hiperf | dhry | pass | yes | 37.91 | 54.90 | 0.69 | pass | 184.2 | 3354 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic |
| VeeR-EL2:hiperf | hello | pass | yes | 0.03 | 0.02 | 1.50 | pass | 184.2 | 3354 | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic | schedule has 26157 static units (ico 0, comb 21689, clocked groups 41), 3 of 27069 dynamic, 0 forced dynamic |
| Vortex:huge | - | rc=137 | - |  |  |  | build rc=137 | 4906.1 | 34230 | schedule has 1779155 static units (ico 0, comb 1285636, clocked groups 514), 187379 of 1973704 dynamic, 157168 forced dynamic | rc=137: carc-native: copy forwarding: 74806 variables |
| Vortex:mini | - | diagnostic | - |  |  |  | build diagnostic | 75.7 | 2224 | schedule has 19236 static units (ico 0, comb 14935, clocked groups 6), 1489 of 20783 dynamic, 1250 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| Vortex:sane | - | diagnostic | - |  |  |  | build diagnostic | 1178.6 | 31909 | schedule has 218975 static units (ico 0, comb 157859, clocked groups 66), 23361 of 243234 dynamic, 19582 forced dynamic | diagnostic: carcilator: cargo build of the generated crates failed |
| XiangShan:default-chisel3 | - | diagnostic | - |  |  |  | build diagnostic | 65.2 | 6729 |  | diagnostic: compiling /mnt/bulk/carc-bench/rtlmeter/work/XiangShan/default-chisel3/compile-0/cppSourceFiles/flash.cpp failed: (record ends here; no further error text in the record) |
| XiangShan:default-chisel6 | - | diagnostic | - |  |  |  | build diagnostic | 40.6 | 3880 |  | diagnostic: compiling /mnt/bulk/carc-bench/rtlmeter/work/XiangShan/default-chisel6/compile-0/cppSourceFiles/flash.cpp failed: (record ends here; no further error text in the record) |
| XiangShan:mini-chisel3 | - | diagnostic | - |  |  |  | build diagnostic | 25.4 | 2987 |  | diagnostic: compiling /mnt/bulk/carc-bench/rtlmeter/work/XiangShan/mini-chisel3/compile-0/cppSourceFiles/flash.cpp failed: (record ends here; no further error text in the record) |
| XiangShan:mini-chisel6 | - | diagnostic | - |  |  |  | build diagnostic | 16.4 | 1795 |  | diagnostic: compiling /mnt/bulk/carc-bench/rtlmeter/work/XiangShan/mini-chisel6/compile-0/cppSourceFiles/flash.cpp failed: (record ends here; no further error text in the record) |
| XuanTie-C906:default | cmark | pass | yes | 23.67 | 37.90 | 0.62 | pass | 295.2 | 4166 | schedule has 42704 static units (ico 0, comb 35750, clocked groups 811), 33 of 45720 dynamic, 20 forced dynamic | schedule has 42704 static units (ico 0, comb 35750, clocked groups 811), 33 of 45720 dynamic, 20 forced dynamic |
| XuanTie-C906:default | hello | pass | yes | 0.02 | 0.06 | 0.33 | pass | 295.2 | 4166 | schedule has 42704 static units (ico 0, comb 35750, clocked groups 811), 33 of 45720 dynamic, 20 forced dynamic | schedule has 42704 static units (ico 0, comb 35750, clocked groups 811), 33 of 45720 dynamic, 20 forced dynamic |
| XuanTie-C906:default | memcpy | pass | yes | 31.06 | 37.91 | 0.82 | pass | 295.2 | 4166 | schedule has 42704 static units (ico 0, comb 35750, clocked groups 811), 33 of 45720 dynamic, 20 forced dynamic | schedule has 42704 static units (ico 0, comb 35750, clocked groups 811), 33 of 45720 dynamic, 20 forced dynamic |
| XuanTie-C910:default | cmark | pass | yes | 44.39 | 61.55 | 0.72 | pass | 336.2 | 4747 | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic |
| XuanTie-C910:default | hello | pass | yes | 0.18 | 1.38 | 0.13 | pass | 336.2 | 4747 | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic |
| XuanTie-C910:default | memcpy | pass | yes | 55.54 | 71.93 | 0.77 | pass | 336.2 | 4747 | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic | schedule has 237676 static units (ico 0, comb 216526, clocked groups 5154), 34 of 279415 dynamic, 18 forced dynamic |
| XuanTie-E902:default | cmark | pass | yes | 126.38 | 165.81 | 0.76 | pass | 33.2 | 1449 | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic |
| XuanTie-E902:default | hello | pass | yes | 0.01 | 0.02 | 0.50 | pass | 33.2 | 1449 | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic |
| XuanTie-E902:default | memcpy | pass | yes | 136.19 | 172.92 | 0.79 | pass | 33.2 | 1449 | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic | schedule has 12792 static units (ico 0, comb 11550, clocked groups 95), 31 of 13782 dynamic, 18 forced dynamic |
| XuanTie-E906:default | cmark | pass | yes | 85.82 | 99.49 | 0.86 | pass | 129.2 | 3064 | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic |
| XuanTie-E906:default | hello | pass | yes | 0.04 | 0.07 | 0.57 | pass | 129.2 | 3064 | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic |
| XuanTie-E906:default | memcpy | pass | yes | 94.43 | 105.70 | 0.89 | pass | 129.2 | 3064 | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic | schedule has 30880 static units (ico 0, comb 28471, clocked groups 636), 32 of 33057 dynamic, 18 forced dynamic |

## Collector output (rtlmeter_collect.py)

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

| config | lint carc / verilator | interp (cases pass/total) | native (cases pass/total) | first failure |
|---|---|---|---|---|
| BlackParrot:1x1 | ok / ok | 0/3 | 3/3 (build pass) | none |
| BlackParrot:2x2 | ok / ok | 0/3 | 3/3 (build pass) | none |
| BlackParrot:4x4 | ok / ok | 0/3 | 0/3 (build rc=137) | none |
| Caliptra:default | ok / ok | 0/5 | 0/5 (build diagnostic) | none |
| Example:kind | ok / ok | 0/3 | 3/3 (build pass) | none |
| Example:loud | ok / ok | 0/2 | 2/2 (build pass) | none |
| HammerBlade:16x8 | ok / ok | 0/2 | 0/2 (build rc=137) | none |
| HammerBlade:2x1 | ok / ok | 0/2 | 2/2 (build pass) | none |
| HummingbirdV2-E203:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| HummingbirdV2-E203:nodelay | ok / ok | 0/3 | 3/3 (build pass) | none |
| NVDLA:default | ok / ok | 0/6 | 0/6 (build diagnostic) | none |
| OpenPiton:16x16 | ok / ok | 0/3 | 0/3 (build rc=137) | none |
| OpenPiton:1x1 | ok / ok | 0/4 | 0/4 (build pass) | none |
| OpenPiton:2x2 | ok / ok | 0/4 | 0/4 (build pass) | none |
| OpenPiton:4x4 | ok / ok | 0/4 | 0/4 (build diagnostic) | none |
| OpenPiton:8x8 | ok / ok | 0/4 | 0/4 (build rc=137) | none |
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
| Vortex:huge | ok / ok | 0/3 | 0/3 (build rc=137) | none |
| Vortex:mini | ok / ok | 0/3 | 0/3 (build diagnostic) | none |
| Vortex:sane | ok / ok | 0/3 | 0/3 (build diagnostic) | none |
| XiangShan:default-chisel3 | ok / ok | 0/5 | 0/5 (build diagnostic) | none |
| XiangShan:default-chisel6 | ok / ok | 0/5 | 0/5 (build diagnostic) | none |
| XiangShan:mini-chisel3 | ok / ok | 0/5 | 0/5 (build diagnostic) | none |
| XiangShan:mini-chisel6 | ok / ok | 0/5 | 0/5 (build diagnostic) | none |
| XuanTie-C906:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| XuanTie-C910:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| XuanTie-E902:default | ok / ok | 0/3 | 3/3 (build pass) | none |
| XuanTie-E906:default | ok / ok | 0/3 | 3/3 (build pass) | none |

## Blockers ranked by configurations blocked

| # | construct / cause | designs | configs |
|---|---|---|---|

