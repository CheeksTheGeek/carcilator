## Reference Verilator baseline (compile, per configuration)

| config | verilate s | verilate MB | cppbuild s (elapsed) | cppbuild CPU s | cppbuild MB | code MB | status |
|---|---|---|---|---|---|---|---|
| BlackParrot:1x1 | 12.07 | 572 | 8.59 | 48.63 | 414 | 0.66 | ok |
| Caliptra:default | 95.30 | 2875 | 278.74 | 3032.10 | 684 | 7.84 | ok |
| Example:kind | 0.07 | 18 | 4.17 | 12.72 | 312 | 0.09 | ok |
| Example:loud | 0.08 | 19 | 5.44 | 15.69 | 313 | 0.10 | ok |
| HummingbirdV2-E203:default | 4.97 | 201 | 14.91 | 51.14 | 355 | 0.97 | ok |
| HummingbirdV2-E203:nodelay | 3.55 | 200 | 3.91 | 16.70 | 313 | 0.23 | ok |
| NVDLA:default | 228.22 | 6855 | 375.77 | 3198.10 | 1436 | 15.84 | ok |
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
| Vortex:mini | 5.95 | 631 | 7.86 | 50.22 | 365 | 0.53 | ok |
| Vortex:sane | 55.83 | 2551 | 143.22 | 827.39 | 681 | 5.36 | ok |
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
| HummingbirdV2-E203:default:cmark | 77.44 | 3 | 5.3 | 1052628 | 13.6 | pass |
| HummingbirdV2-E203:default:dhry | 59.81 | 3 | 5.3 | 1038170 | 17.4 | pass |
| HummingbirdV2-E203:default:hello | 0.06 | 3 | 5.5 | 5080 | 84.7 | pass |
| HummingbirdV2-E203:nodelay:cmark | 47.44 | 3 | 4.2 | 23034498 | 485.6 | pass |
| HummingbirdV2-E203:nodelay:dhry | 48.03 | 3 | 4.3 | 22845855 | 475.7 | pass |
| HummingbirdV2-E203:nodelay:hello | 0.01 | 3 | 4.5 | 5080 | 508.0 | pass |
| NVDLA:default:anet | 239.18 | 2 | 1195.9 | 157951 | 0.7 | pass |
| NVDLA:default:conv | 72.53 | 2 | 1195.9 | 68672 | 0.9 | pass |
| NVDLA:default:gnet | 64.55 | 1 | 1195.6 | 48409 | 0.7 | FAIL(success/success,None/None) |
| NVDLA:default:hello | 3.14 | 1 | 1195.9 | 2400 | 0.8 | pass |
| NVDLA:default:pool | 81.95 | 1 | 1195.9 | 81724 | 1.0 | pass |
| NVDLA:default:relu | 81.82 | 1 | 1195.9 | 80940 | 1.0 | pass |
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
| Vortex:mini:hello | 0.22 | 3 | 5.6 | 40897 | 185.9 | pass |
| Vortex:mini:saxpy | 21.81 | 3 | 5.7 | 3846786 | 176.4 | pass |
| Vortex:mini:sgemm | 23.96 | 3 | 5.8 | 4186488 | 174.7 | pass |
| Vortex:sane:hello | 24.93 | 3 | 24.4 | 77398 | 3.1 | pass |
| Vortex:sane:saxpy | 55.02 | 3 | 24.7 | 166501 | 3.0 | pass |
| Vortex:sane:sgemm | 54.90 | 3 | 24.5 | 161875 | 2.9 | pass |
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
| BlackParrot:1x1 | ok / ok | 0/3 | 0/3 | diagnostic: Invalid option: +init_mem=prog.mem |
| Caliptra:default | FAIL / ok | 0/5 | 0/5 | diagnostic: unknown macro or compiler directive '`CALIPTRA_AXI_DMA_ADDR_WIDTH' |
| Example:kind | ok / ok | - | - | none |
| Example:loud | ok / ok | - | - | none |
| HummingbirdV2-E203:default | ok / ok | 0/3 | 0/3 | unsupported: Unsupported in carcilator: system call $readmemh |
| HummingbirdV2-E203:nodelay | FAIL / ok | 0/3 | 0/3 | diagnostic: expected ';' |
| NVDLA:default | ok / ok | - | - | none |
| OpenTitan:default | FAIL / ok | 0/5 | 0/5 | diagnostic: unknown macro or compiler directive '`ASSERT' |
| Servant:qerv | ok / ok | 0/4 | 0/4 | unsupported: Unsupported in carcilator: system call $fflush |
| Servant:serv | ok / ok | 0/4 | 0/4 | unsupported: Unsupported in carcilator: system call $fflush |
| VeeR-EH1:asic | FAIL / ok | 0/4 | 0/4 | diagnostic: unknown macro or compiler directive '`RV_PIC_TOTAL_INT' |
| VeeR-EH1:default | FAIL / ok | 0/4 | 0/4 | diagnostic: unknown macro or compiler directive '`RV_PIC_TOTAL_INT' |
| VeeR-EH1:hiperf | FAIL / ok | 0/4 | 0/4 | diagnostic: unknown macro or compiler directive '`RV_PIC_TOTAL_INT' |
| VeeR-EH2:asic | FAIL / ok | 0/7 | 0/7 | diagnostic: could not find connection for implicit named port 'lsu_axi_awvalid' |
| VeeR-EH2:default | FAIL / ok | 0/7 | 0/7 | diagnostic: could not find connection for implicit named port 'lsu_axi_awvalid' |
| VeeR-EH2:hiperf | FAIL / ok | 0/7 | 0/7 | diagnostic: could not find connection for implicit named port 'lsu_axi_awvalid' |
| VeeR-EL2:asic | FAIL / ok | 0/4 | 0/4 | diagnostic: could not find connection for implicit named port 'lsu_axi_awvalid' |
| VeeR-EL2:default | FAIL / ok | 0/4 | 0/4 | diagnostic: could not find connection for implicit named port 'lsu_axi_awvalid' |
| VeeR-EL2:hiperf | FAIL / ok | 0/4 | 0/4 | diagnostic: could not find connection for implicit named port 'lsu_axi_awvalid' |
| Vortex:mini | ok / ok | 0/3 | 0/3 | unsupported: Unsupported in carcilator: system call $value$plusargs |
| Vortex:sane | ok / ok | 0/3 | 0/3 | unsupported: Unsupported in carcilator: system call $value$plusargs |
| XuanTie-C906:default | FAIL / ok | 0/3 | 0/3 | diagnostic: unknown macro or compiler directive '`REVISION' |
| XuanTie-C910:default | FAIL / ok | 0/3 | 0/3 | diagnostic: unknown macro or compiler directive '`PA_WIDTH' |
| XuanTie-E902:default | FAIL / ok | 0/3 | 0/3 | diagnostic: unknown macro or compiler directive '`CLIC_INTNUM' |
| XuanTie-E906:default | FAIL / ok | 0/3 | 0/3 | diagnostic: unknown macro or compiler directive '`CLIC_INTNUM' |

## Blockers ranked by configurations blocked

| # | construct / cause | designs | configs |
|---|---|---|---|
| 1 | system call $fclose | 3 (HummingbirdV2-E203, Servant, Vortex) | 5 |
| 2 | system call $fopen | 3 (HummingbirdV2-E203, Servant, Vortex) | 5 |
| 3 | system call $value$plusargs | 3 (HummingbirdV2-E203, Servant, Vortex) | 5 |
| 4 | system call $readmemh | 2 (HummingbirdV2-E203, Servant) | 3 |
| 5 | concatenation of non-integral operands | 2 (HummingbirdV2-E203, Servant) | 2 |
| 6 | replication with this count or operand | 2 (HummingbirdV2-E203, Servant) | 2 |
| 7 | member access of this type | 1 (Vortex) | 2 |
| 8 | system call $fflush | 1 (Servant) | 2 |
| 9 | system call $fread | 1 (Vortex) | 2 |
| 10 | concurrent assertion outside a module-level `assert property` | 1 (HummingbirdV2-E203) | 1 |
