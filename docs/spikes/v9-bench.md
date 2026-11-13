# v9-bench: LRM-default four-state vs Verilator two-state, every major bench

Lane `v9-bench` (2026-11-12), worktree base 9454911e (= integ/v79 + the two v9-e902 default-on four-state rules). Goal (user): find the
tricks that beat Verilator while Carcilator runs four-state and fully LRM 1800-2023 compliant and Verilator runs two-state.
Data: `docs/bench/rtlmeter-lrm.tsv` (per config, test, variant). Scripts: `tools/bench/v9/` (`runall.py`, `rec.sh`, `cls2.py`,
`agg2.py`, `class_tab.py`, `xcsum.py`, `cen.sh`; the three TRST testbench copies). Probes: `crates/carc-codegen-native/tests/sv/v9b_*.sv`.
Paper pass consulted first: `/mnt/bulk/carc-scratch-ia/lanes-v8/paper-pass.md` (cited below as PP-A1..., PP-3.n = its section 3 rank n).

## 0. Method and caveats (read first)

* **Cycles are noise**: the host ran at load 25-75 during this lane (integration gate and other lanes on the SMT siblings), so up to 9 jobs
  shared 8 CPUs. Every ratio below is **count based** (`instructions:u`, `branch-misses:u`, `de_src_op_disp.decoder/op_cache:u`,
  `ic_cache_fill_sys:u`); cycles columns are single runs and labelled noisy (IPC = instructions/cycles of the same run, so it is noisy too).
* Per config, per test: ours at the LRM default (four-state, no flag), ours `--two-state` (the only flag; the fresh baseline, the 11-07
  table is stale), and the reference Verilator `Vsim` of `work/` run back to back in the same directory, each under `perf stat`;
  stdout compared with the live Verilator run and the stored reference (lines starting `- ` dropped, as the harness does).
  `perf record -F 999 -e instructions:u` (8-12 s) of the counter test (the shortest test with Verilator elapsed > 5 s) on ours-default,
  ours-two-state and Verilator, classified by symbol (`tools/bench/v9/cls2.py`).
* **LRM-default variants** (policy of the coordinator): `def` = stock harness command. **`trst`** = the VeeR testbench copies with the TRST pulse
  (`tools/bench/v9/{EL2,EH1,EH2}_tb_top.sv`, RTLMeter sources untouched, built through the new `FILE_SUBST=tb_top.sv=<copy>` harness switch): the stock
  VeeR testbenches (EL2, **and EH1 and EH2 too**, which have the same `1'b0` TRST wire) never finish at the LRM default (JTAG TAP X, v8-xchain); with the
  pulse copy every EL2/EH1/EH2 test is stdout-identical to Verilator (counts in the table). The known EL2 work2 cycle ratio is 1.143x; this lane's
  trst cycle column agrees within noise (1.04-1.14). **`x0`** = `--x-initial 0` (XiangShan only: the LRM-correct stuck-X loop,
  v8-xthru). Vortex and HammerBlade finish at the LRM default but print reset-time X assertion errors (stdout differs by construction, section 3);
  their counters are taken anyway.
* Tier 1 = 20 configs. Tier 2 measured: Caliptra, HammerBlade 2x1, OpenPiton 2x2, NVDLA, Vortex sane, XiangShan mini-chisel3/6 (what could be built, section 7).
* The census (`CARC_XCENSUS=1`, generation-time instrument, +iterations=1 run) was taken on every config whose tax exceeds 1.15 that could be built with it.

## 1. Per-config summary

Columns: ratios of `instructions:u` (counter test), def = the LRM-default variant named in column 3 (`trst`/`x0` as above), tax = def/ts,
IPC = instructions/cycles of the same single run (noisy), decoder share = `de_src_op_disp.decoder/(decoder+op_cache)`,
L1i fills = `ic_cache_fill_sys` (fills from beyond L2) of the counter test, ours/Verilator (a 6-event multiplexed group: treat as an order of magnitude; Verilator's value moved 5x between two repeats of EH1 asic). `-` = not measurable (reason in sections 3 and 7).

| config | counter test | LRM-default variant | stdout ok def/ts (of n) | instr def/Ver | instr ts/Ver | tax def/ts | cyc def/Ver (noisy) | cyc ts/Ver (noisy) | IPC def/ts/Ver | decoder share def/Ver | L1i fills beyond L2 def/Ver |
|---|---|---|---|---|---|---|---|---|---|---|---|
| BlackParrot:1x1 | cmark | def | 2/3 of 3 | 2.829 | 1.091 | 2.593 | 10.46 | 1.55 | 0.64/1.66/2.35 | 0.81/0.82 | 58347623364/278631256 |
| Caliptra:default | hmac | none | 0/0 of 5 | - | 1.052 | - | - | 0.66 | -/1.50/0.94 | -/0.55 | None/9142824709 |
| Example:kind | hello | def | 3/3 of 3 | 1.289 | 1.289 | 1.000 | 1.67 | 1.16 | 2.20/3.18/2.85 | 0.07/0.00 | None/None |
| HammerBlade:2x1 | amoadd | def | 0/2 of 2 | 1.824 | 0.837 | 2.178 | 2.53 | 0.69 | 1.49/2.51/2.06 | 0.67/0.86 | 13060235682/156074089 |
| HummingbirdV2-E203:nodelay | cmark | none | 1/2 of 3 | - | 15.726 | - | - | 10.44 | -/2.74/1.82 | -/0.74 | None/84520691 |
| NVDLA:default | gnet | none | 0/3 of 3 | - | 0.277 | - | - | 0.29 | -/0.53/0.56 | -/0.84 | None/12828002860 |
| OpenPiton:1x1 | dhry | none | 0/4 of 4 | - | 0.888 | - | - | 0.87 | -/2.55/2.49 | -/0.93 | None/357992577 |
| OpenPiton:2x2 | dhry | none | 0/4 of 4 | - | 1.162 | - | - | 0.91 | -/1.37/1.07 | -/0.91 | None/9108952462 |
| OpenTitan:default | hello | none | 0/5 of 5 | - | 0.189 | - | - | 0.15 | -/2.37/1.83 | -/0.75 | None/3618616966 |
| Servant:qerv | dhry | def | 3/4 of 4 | 1.860 | 0.996 | 1.868 | 2.02 | 0.88 | 2.28/2.80/2.48 | 0.57/0.09 | None/None |
| Servant:serv | dhry | def | 3/4 of 4 | 1.595 | 0.929 | 1.718 | 1.40 | 0.54 | 2.34/3.54/2.05 | 0.49/0.13 | 44533355/15164543 |
| VeeR-EH1:asic | cmark | trst | 3/4 of 4 | 1.764 | 0.957 | 1.843 | 3.53 | 1.38 | 1.65/2.28/3.30 | 0.94/0.81 | 12278272579/38110174 |
| VeeR-EH1:default | dhry | trst | 3/4 of 4 | 1.943 | 1.258 | 1.545 | 3.31 | 1.27 | 1.54/2.60/2.63 | 0.91/0.93 | 19141515896/146021007 |
| VeeR-EH1:hiperf | cmark_iccm | trst | 4/4 of 4 | 1.931 | 0.824 | 2.344 | 3.95 | 1.21 | 1.38/1.93/2.83 | 0.84/0.93 | 48345820884/2886084979 |
| VeeR-EH2:asic | cmark_iccm | trst | 7/7 of 7 | 0.540 | 0.391 | 1.380 | 1.09 | 0.41 | 0.87/1.67/1.76 | 0.79/0.96 | 10404498694/4593978083 |
| VeeR-EH2:default | cmark_iccm_mt | trst | 2/2 of 2 | 1.656 | 1.076 | 1.540 | 1.35 | 0.58 | 1.71/2.59/1.40 | 0.83/0.90 | 25871974891/6333040489 |
| VeeR-EH2:hiperf | dhry | trst | 7/7 of 7 | 1.574 | 0.851 | 1.850 | 1.45 | 0.53 | 1.08/1.61/1.00 | 0.80/0.92 | 28679049651/19451512066 |
| VeeR-EL2:asic | cmark | trst | 4/4 of 4 | 0.795 | 0.913 | 0.871 | 1.04 | 0.58 | 1.42/2.95/1.86 | 0.88/0.95 | 4594462097/332703215 |
| VeeR-EL2:default | cmark | trst | 4/4 of 4 | 0.874 | 0.705 | 1.241 | 1.14 | 0.41 | 1.45/3.29/1.90 | 0.92/0.86 | 5263044401/306079741 |
| VeeR-EL2:hiperf | dhry | trst | 4/4 of 4 | 0.894 | 0.697 | 1.282 | 1.14 | 0.82 | 1.84/1.98/2.34 | 0.96/0.85 | 5642061727/81328615 |
| Vortex:mini | saxpy | def | 0/3 of 3 | 1.694 | 0.700 | 2.419 | 4.48 | 0.79 | 0.77/1.80/2.03 | 0.81/0.86 | 26477810327/84143274 |
| Vortex:sane | hello | none | 0/2 of 2 | - | 0.122 | - | - | 0.04 | -/1.14/0.33 | -/0.90 | None/5807623635 |
| XiangShan:mini-chisel3 | cmark | none | 0/2 of 2 | - | 1.129 | - | - | 0.95 | -/0.69/0.58 | -/0.93 | None/21527612207 |
| XiangShan:mini-chisel6 | cmark | x0 | 3/3 of 3 | 1.297 | 0.731 | 1.774 | 1.84 | 0.31 | 0.24/0.80/0.35 | 0.89/0.87 | 39332400471/21716379894 |
| XuanTie-C906:default | memcpy | def | 3/3 of 3 | 1.748 | 0.659 | 2.651 | 4.33 | 0.58 | 0.86/2.44/2.12 | 0.84/0.87 | 41453029828/1909953033 |
| XuanTie-E902:default | cmark | def | 3/3 of 3 | 1.117 | 0.795 | 1.404 | 1.08 | 0.85 | 2.25/2.04/2.19 | 0.86/0.79 | 1957103578/192433659 |
| XuanTie-E906:default | memcpy | def | 2/3 of 3 | 1.508 | 0.802 | 1.881 | 3.06 | 0.48 | 0.77/2.61/1.56 | 0.83/0.84 | None/None |


**E203 row.** The ts figure is complete: cmark finished with stdout identical to Verilator after 8.02e12 instructions against Verilator's 5.10e11 = **15.7x** (a first run at 8x the Verilator elapsed had been killed at 4.46e12; the `hello` test gives 5.6x). The def (LRM-default) E203 runs were killed by the 30x bound at 2.28e12 (cmark) and 1.55e12 (dhry): truncated, unusable as ratios. Same for the def columns of BlackParrot dhry, OpenTitan, Caliptra: a test killed by the bound has truncated counts and is marked `DIFF` + `timeout: Killed` in the tsv and is not used in a def ratio.

**Reading the table.** The two-state column is the codegen gap: below 1.0 on 19 of 27 configs; above it on E203 (15.7, assertions, section 4.4), Example (1.29, startup/kernel timers), EH1 default (1.26), EH2 default (1.08),
OpenPiton 2x2 (1.16), XiangShan mini-chisel3 (1.13), BlackParrot (1.09) and Caliptra (1.05). The four-state tax is the whole story elsewhere: 1.24-2.6x on instructions (counter tests), and where the front end
collapses (C906, BlackParrot, Vortex, EH1) the cycle loss is 2-4x worse than the instruction loss.

### 1.1 Class of each config

| class | configs (instr def/Ver, ts/Ver, tax) |
|---|---|
| **X-dominated** (two-state already wins, tax is the loss) | E902 (1.12 / 0.80 / 1.40), E906 (1.51 / 0.80 / 1.88), C906 (1.75 / 0.66 / 2.65), Vortex mini (1.69 / 0.70 / 2.42), HammerBlade 2x1 (1.82 / 0.84 / 2.18), Servant serv (1.60 / 0.93 / 1.72), Servant qerv (1.86 / 1.00 / 1.87), EH1 asic (1.76 / 0.96 / 1.84), EH1 hiperf (1.93 / 0.82 / 2.34), EH2 hiperf (1.57 / 0.85 / 1.85), BlackParrot (2.83 / 1.09 / 2.59, also codegen), XiangShan mini-chisel6 x0 (1.30 / 0.73 / 1.77, cycles 1.84x) |
| **codegen-dominated** (two-state already loses) | E203 nodelay (ts 15.7x: 481 `Timed` assertion units in the event kernel, section 4.4), EH1 default (1.26 ts, then 1.55 tax: mixed), EH2 default (1.66 / 1.08 / 1.54: mixed), OpenPiton 2x2 (ts 1.16, def not buildable), XiangShan mini-chisel3 (ts 1.13), Caliptra (ts 1.05, def unfinished), Example kind (1.29 both: startup + kernel timer queue) |
| **front-end-dominated** (instructions <= Verilator, cycles lose) | EL2 default/asic/hiperf (def 0.87/0.80/0.89 instr, cycles ~1.04-1.14, work2 1.143x), EH2 asic (0.54 instr, cycles 1.09). Also the cycle excess of every X-dominated config with IPC < 1.7 |
| unmeasurable at the LRM default | OpenTitan (hello: no output in 1651 s), Vortex sane, OpenPiton 1x1/2x2, NVDLA (builds fail or are killed, section 3) |

Symbol-class split (percent of `instructions:u`, counter test, ours-default / ours-two-state; Verilator top symbols in 1.3):

| config | test | variant | symbol-class share of instructions (%) |
|---|---|---|---|
| BlackParrot:1x1 | cmark | def | dc 35 dc_x 20 _s 15 crun 7 other 6 rt 4 kernel 3 _f 2 dw 2 |
| BlackParrot:1x1 | cmark | ts | dc 71 crun 10 _s 5 kernel 4 dw 3 other 3 rt 1 libc 1 static_eval 1 |
| Caliptra:default | hmac | def | _s 52 libc 21 other 11 rt 11 std 2 kernel 1 crun 1 dc 0 dc_x 0 |
| Caliptra:default | hmac | ts | libc 22 crun 21 kernel 14 rt 14 other 12 dc 7 _s 5 std 5 static_eval 0 |
| Example:kind | friend | def | kernel 64 other 16 libc 7 dscan 7 std 4 static_eval 3 crun 0 |
| Example:kind | friend | ts | kernel 60 other 16 dscan 11 libc 8 static_eval 3 std 2 crun 0 |
| HammerBlade:2x1 | amoadd | def | dc 24 kernel 18 crun 11 other 11 dc_x 8 _s 7 std 5 rt 4 libc 4 |
| HammerBlade:2x1 | amoadd | ts | dc 45 kernel 23 crun 12 other 11 dscan 3 _s 2 static_eval 2 std 1 dw 1 |
| HummingbirdV2-E203:nodelay | cmark | def | other 62 kernel 22 dw 6 rt 2 static_eval 2 crun 1 libc 1 _s 1 std 0 |
| HummingbirdV2-E203:nodelay | cmark | ts | kernel 85 other 5 dc 4 std 2 libc 2 static_eval 1 dw 0 crun 0 dscan 0 |
| NVDLA:default | gnet | ts | dc 50 crun 19 _s 11 other 10 libc 5 dw 2 rt 2 dscan 1 kernel 1 |
| OpenPiton:1x1 | dhry | ts | dc 55 static_eval 18 crun 6 kernel 5 other 5 _s 4 libc 3 dw 2 dscan 1 |
| OpenPiton:2x2 | dhry | ts | dc 69 _s 8 crun 7 kernel 5 libc 4 other 3 dw 2 std 1 dscan 0 |
| OpenTitan:default | hello | def | _s 22 static_eval 15 other 14 dc_x 10 dc 9 kernel 7 rt 7 std 4 xl 4 |
| OpenTitan:default | hello | ts | dc 47 static_eval 16 crun 9 _s 6 other 5 libc 4 kernel 4 dw 4 dscan 2 |
| Servant:qerv | phil | def | kernel 23 _s 18 dw 16 crun 12 static_eval 8 dc_x 8 other 7 std 3 libc 2 |
| Servant:qerv | phil | ts | dc 33 kernel 32 crun 17 dscan 4 std 3 _s 3 other 2 static_eval 2 libc 2 |
| Servant:serv | dhry | def | dw 29 crun 22 kernel 21 dc_x 6 _s 5 static_eval 4 libc 4 other 4 dscan 3 |
| Servant:serv | dhry | ts | kernel 34 dc 31 crun 17 dscan 5 std 4 other 3 static_eval 2 libc 2 dw 1 |
| VeeR-EH1:asic | cmark | trst | static_eval 38 dw 18 dc 8 crun 8 other 8 _s 7 _f 5 dc_x 4 rt 2 |
| VeeR-EH1:asic | cmark | ts | dc 47 static_eval 27 _s 8 crun 5 other 4 rt 3 dw 3 kernel 2 dscan 1 |
| VeeR-EH1:default | dhry | trst | dw 30 crun 28 dc 16 _f 11 dc_x 6 static_eval 4 other 2 _s 2 kernel 1 |
| VeeR-EH1:default | dhry | ts | dc 77 _s 10 crun 7 dw 2 kernel 1 dscan 1 static_eval 1 rt 0 other 0 |
| VeeR-EH1:hiperf | cmark_iccm | trst | libc 31 crun 26 dw 17 dc 13 _f 5 static_eval 2 dc_x 2 other 1 rt 1 |
| VeeR-EH1:hiperf | cmark_iccm | ts | dc 54 crun 26 _s 14 dw 2 rt 1 static_eval 1 kernel 1 dscan 1 other 0 |
| VeeR-EH2:asic | cmark_iccm | trst | dw 35 _s 16 dc 15 other 14 _f 7 crun 4 dc_x 3 kernel 2 libc 2 |
| VeeR-EH2:asic | cmark_iccm | ts | dc 61 _s 16 other 13 crun 3 dw 3 kernel 1 rt 1 dscan 0 libc 0 |
| VeeR-EH2:default | cmark_iccm_mt | trst | dw 29 crun 21 dc 16 _s 13 _f 8 other 3 kernel 3 dc_x 3 libc 2 |
| VeeR-EH2:default | cmark_iccm_mt | ts | dc 64 _s 18 crun 13 dw 2 kernel 2 rt 1 other 0 static_eval 0 dscan 0 |
| VeeR-EH2:hiperf | dhry | trst | dc 33 crun 32 _s 13 _f 6 other 4 dc_x 4 libc 3 dw 2 kernel 1 |
| VeeR-EH2:hiperf | dhry | ts | dc 50 crun 32 _s 14 dw 2 kernel 1 other 0 static_eval 0 dscan 0 rt 0 |
| VeeR-EL2:asic | cmark | trst | dw 53 other 14 dc 9 _f 7 dc_x 6 _s 3 rt 3 crun 2 kernel 1 |
| VeeR-EL2:asic | cmark | ts | dc 52 static_eval 30 other 5 _s 4 dw 3 rt 3 crun 2 kernel 1 dscan 0 |
| VeeR-EL2:default | cmark | trst | dw 41 dc 15 dc_x 9 crun 8 _f 6 _s 6 rt 5 other 3 static_eval 3 |
| VeeR-EL2:default | cmark | ts | dc 74 rt 7 _s 5 crun 4 dw 3 static_eval 3 kernel 2 dscan 1 other 1 |
| VeeR-EL2:hiperf | dhry | trst | dw 50 dc 14 dc_x 9 _s 7 crun 7 _f 5 other 3 static_eval 2 kernel 1 |
| VeeR-EL2:hiperf | dhry | ts | dc 84 _s 4 crun 4 dw 3 static_eval 2 kernel 1 dscan 1 other 1 rt 0 |
| Vortex:mini | saxpy | def | _s 23 dc_x 18 dw 17 crun 16 other 11 dc 4 static_eval 4 libc 3 kernel 2 |
| Vortex:mini | saxpy | ts | dc 59 crun 21 kernel 6 static_eval 3 dscan 3 libc 2 other 2 rt 1 dw 1 |
| Vortex:sane | hello | ts | dc 44 crun 17 static_eval 17 libc 7 kernel 6 other 3 dscan 2 rt 1 std 1 |
| XiangShan:mini-chisel3 | cmark | ts | dc 45 _s 22 crun 17 other 8 dw 4 kernel 1 dscan 1 static_eval 1 libc 1 |
| XiangShan:mini-chisel6 | cmark | def | other 43 dc 20 crun 16 _f 14 _s 2 static_eval 1 libc 1 kernel 1 rt 1 |
| XiangShan:mini-chisel6 | cmark | ts | dc 42 _s 31 crun 14 other 9 kernel 1 libc 1 dw 1 static_eval 1 dscan 0 |
| XuanTie-C906:default | memcpy | def | dc 26 static_eval 24 crun 15 other 11 _s 9 kernel 4 std 2 rt 2 dc_x 2 |
| XuanTie-C906:default | memcpy | ts | dc 60 crun 26 _s 6 static_eval 2 dscan 2 kernel 2 dw 2 other 1 std 0 |
| XuanTie-E902:default | cmark | def | dw 46 crun 17 kernel 8 rt 5 dc 4 static_eval 4 _s 4 other 3 dscan 2 |
| XuanTie-E902:default | cmark | ts | dc 63 crun 17 kernel 5 dscan 4 _s 3 dw 3 static_eval 3 dc_x 1 other 1 |
| XuanTie-E906:default | cmark | def | dc 44 crun 20 kernel 7 other 7 _s 7 static_eval 5 libc 2 rt 2 std 1 |
| XuanTie-E906:default | cmark | ts | dc 61 crun 22 static_eval 6 _s 4 kernel 3 dscan 2 other 1 dw 1 std 0 |
| XuanTie-E906:default | memcpy | def | dc 40 crun 21 other 9 _s 8 kernel 7 static_eval 5 libc 2 rt 2 std 1 |
| XuanTie-E906:default | memcpy | ts | dc 62 crun 23 static_eval 5 kernel 3 dscan 2 _s 2 dw 1 other 1 std 0 |

### 1.2 Instructions by symbol class (G, counter test), ours-default / ours-two-state

body = `dw`+`dc`+`_f` (cluster bodies, `dc` is inlined into `dw` at the LRM default), xslow = `dc_x`+`_s`+`xl/xflip`+BitVec/`from_planes`
helpers, crun = clocked wrappers, seval = `static_eval` (trigger sampling and the evaluation driver), kern = event kernel, `dirty_scan`, alloc, libc.

| config | variant | body def/ts | xslow def/ts | crun def/ts | static_eval def/ts | kernel+std def/ts | other def/ts | total def/ts/Ver (G instr) |
|---|---|---|---|---|---|---|---|---|
| BlackParrot:1x1 | def | 265.7/193.7 | 268.5/15.0 | 46.1/25.8 | 8.4/2.4 | 43.1/15.7 | 42.0/7.2 | 673.7/259.9/238.1 |
| HammerBlade:2x1 | def | 193.1/157.6 | 141.3/7.0 | 80.3/40.2 | 23.5/5.6 | 229.2/95.0 | 79.9/37.9 | 747.5/343.1/409.8 |
| Servant:serv | def | 253.5/163.5 | 106.5/0.1 | 190.9/89.5 | 37.4/12.3 | 266.0/234.2 | 31.1/15.8 | 885.3/515.3/555.0 |
| VeeR-EH1:asic | trst | 303.9/257.8 | 123.1/60.7 | 79.9/26.8 | 361.2/137.6 | 13.3/13.2 | 74.4/22.6 | 955.6/518.6/541.9 |
| VeeR-EH1:default | trst | 728.6/654.7 | 99.0/87.0 | 353.7/57.7 | 47.5/5.2 | 18.1/16.5 | 26.0/2.6 | 1272.7/823.6/654.8 |
| VeeR-EH1:hiperf | trst | 397.6/272.0 | 41.5/71.5 | 292.5/124.9 | 23.4/4.4 | 362.7/8.4 | 13.8/1.5 | 1131.4/482.7/586.0 |
| VeeR-EH2:asic | trst | 102.1/83.0 | 35.0/21.9 | 6.9/4.5 | 0.1/0.2 | 9.4/2.6 | 24.5/16.8 | 178.0/129.0/329.6 |
| VeeR-EH2:default | trst | 279.4/223.9 | 86.1/61.5 | 109.0/43.9 | 6.0/1.1 | 27.5/7.5 | 14.6/1.5 | 522.5/339.3/315.5 |
| VeeR-EH2:hiperf | trst | 173.4/116.4 | 72.3/31.0 | 130.5/71.2 | 2.9/0.8 | 18.2/3.4 | 16.5/0.9 | 413.7/223.7/262.9 |
| VeeR-EL2:asic | trst | 219.0/200.4 | 38.4/26.1 | 7.8/5.7 | 1.3/107.0 | 5.3/5.4 | 43.8/17.6 | 315.5/362.2/396.9 |
| VeeR-EL2:default | trst | 241.1/240.2 | 78.7/38.0 | 30.2/13.5 | 12.1/8.0 | 10.4/9.3 | 12.9/1.7 | 385.4/310.6/440.8 |
| VeeR-EL2:hiperf | trst | 298.8/291.9 | 72.8/14.4 | 28.7/13.0 | 8.7/6.2 | 9.2/7.8 | 11.9/2.1 | 430.1/335.3/481.3 |
| Vortex:mini | def | 79.9/96.5 | 163.6/2.7 | 63.0/32.9 | 13.8/5.2 | 24.6/19.9 | 42.7/3.0 | 387.5/160.2/228.7 |
| XuanTie-C906:default | def | 136.8/113.5 | 63.4/10.7 | 75.4/47.5 | 118.4/4.1 | 42.6/6.9 | 54.0/2.4 | 490.5/185.0/280.6 |
| XuanTie-E902:default | def | 974.3/895.9 | 253.1/50.8 | 334.1/236.5 | 79.6/35.7 | 217.2/135.8 | 55.1/7.5 | 1913.4/1362.3/1713.3 |
| XuanTie-E906:default | def | 613.7/498.5 | 172.7/14.6 | 305.5/182.1 | 72.3/37.3 | 175.9/46.7 | 133.2/4.2 | 1473.2/783.3/976.9 |


Excess over two-state (G instr, tier-1 counter tests; each is a lower bound for what a trick in that class can remove):
body +595, xslow +986, crun +890, static_eval +386 (+492 without EL2 asic, whose two-state build itself spends 107 G in `static_eval`), kernel/libc/alloc +561 (354 of it EH1 hiperf libc, section 4.5), other generated code +347 (13 configs with both builds; HammerBlade excluded).

### 1.3 Verilator top symbols

| config | test | Verilator top-5 symbols (% of instructions) |
|---|---|---|
| BlackParrot:1x1 | cmark | Vsim___024root___nba_comb__TOP__2 12.3%; Vsim___024root___nba_comb__TOP__3 12.2%; Vsim___024root___nba_sequent__TOP__2 10.1%; Vsim___024root___nba_sequent__TOP__5 8.2%; Vsim___024root___nba_sequent__TOP__3 7.2% |
| Caliptra:default | hmac | Vsim___024root___act_comb__TOP__19 13.9%; Vsim___024root___nba_comb__TOP__479 13.3%; _vl_insert_WI 11.4%; Vsim___024root___nba_comb__TOP__478 4.3%; Vsim___024root___act_comb__TOP__18 3.8% |
| Example:kind | friend | Vsim___024root___eval_act 8.6%; void VerilatedEvalLoop::evalImpl<false> 8.0%; std::__shared_count< 6.2%; cfree 6.2%; VlDelayScheduler::delay 5.0% |
| HammerBlade:2x1 | amoadd | Vsim___024root___nba_comb__TOP__0 22.9%; Vsim___024root___nba_sequent__TOP__5 15.3%; Vsim___024root___nba_comb__TOP__1 12.3%; Vsim___024root___nba_sequent__TOP__4 9.6%; Vsim___024root___nba_sequent__TOP__3 7.1% |
| HummingbirdV2-E203:nodelay | cmark | Vsim___024root___nba_sequent__TOP__13 17.1%; Vsim___024root___nba_sequent__TOP__12 10.4%; Vsim___024root___eval_body__nba 9.6%; Vsim___024root___nba_comb__TOP__54 9.3%; Vsim___024root___nba_sequent__TOP__67 7.0% |
| NVDLA:default | gnet | Vsim___024root___act_comb__TOP__0 8.0%; Vsim___024root___eval_triggers_vec__act__0 7.4%; Vsim___024root___eval_triggers_vec__act__4 6.7%; Vsim___024root___eval_triggers_vec__act__2 6.3%; Vsim___024root___eval_triggers_vec__act__1 6.1% |
| OpenPiton:1x1 | dhry | Vsim___024root___eval_triggers_vec__act 60.6%; Vsim___024root___eval_body__nba 5.8%; Vsim___024root___nba_sequent__TOP__133 4.2%; Vsim___024root___nba_comb__TOP__3 3.2%; Vsim___024root___nba_comb__TOP__2 3.1% |
| OpenPiton:2x2 | dhry | Vsim___024root___eval_triggers_vec__act 48.4%; Vsim___024root___eval_body__nba 5.4%; Vsim_tile___nba_sequent__TOP__cmp_top__DOT__sy 4.2%; Vsim_tile___nba_comb__TOP__cmp_top__DOT__syste 2.5%; Vsim_tile___nba_sequent__TOP__cmp_top__DOT__sy 2.5% |
| OpenTitan:default | hello | Vsim___024root___nba_comb__TOP__8 17.8%; Vsim___024root___nba_comb__TOP__3 6.1%; Vsim___024root___nba_sequent__TOP__40 5.1%; Vsim___024root___nba_comb__TOP__9 4.5%; Vsim___024root___nba_sequent__TOP__43 3.8% |
| Servant:qerv | phil | Vsim_servant__pidbb19f5e___nba_sequent__TOP__s 21.0%; Vsim_servant__pidbb19f5e___nba_comb__TOP__serv 11.2%; Vsim___024root___eval_act 7.4%; Vsim_servant__pidbb19f5e___act_comb__TOP__serv 6.2%; void VerilatedEvalLoop::evalImpl<false> 5.1% |
| Servant:serv | dhry | Vsim_servant__pi5c03ee77___nba_sequent__TOP__s 23.4%; Vsim___024root___eval_act 8.5%; Vsim_servant__pi5c03ee77___nba_comb__TOP__serv 7.9%; void VerilatedEvalLoop::evalImpl<false> 5.6%; std::__shared_count< 4.0% |
| VeeR-EH1:asic | cmark | Vsim___024root___eval_triggers_vec__act 33.0%; Vsim___024root___eval_body__nba 20.9%; Vsim___024root___nba_sequent__TOP__42 2.9%; Vsim___024root___nba_comb__TOP__91 2.5%; Vsim___024root___nba_sequent__TOP__0 1.5% |
| VeeR-EH1:default | dhry | Vsim___024root___nba_sequent__TOP__7 20.7%; Vsim___024root___nba_comb__TOP__0 19.9%; Vsim___024root___nba_comb__TOP__1 13.8%; Vsim___024root___nba_sequent__TOP__6 13.0%; Vsim___024root___nba_sequent__TOP__5 11.2% |
| VeeR-EH1:hiperf | cmark_iccm | Vsim___024root___nba_sequent__TOP__11 15.0%; Vsim___024root___nba_comb__TOP__3 10.5%; Vsim___024root___nba_comb__TOP__0 8.3%; Vsim___024root___nba_comb__TOP__2 8.1%; Vsim___024root___nba_sequent__TOP__7 7.2% |
| VeeR-EH2:asic | cmark_iccm | Vsim___024root___eval_triggers_vec__act 38.5%; Vsim___024root___eval_body__nba 33.9%; Vsim___024root___act_comb__TOP__0 2.8%; Vsim___024root___nba_comb__TOP__251 1.1%; Vsim___024root___nba_comb__TOP__1591 1.0% |
| VeeR-EH2:default | cmark_iccm_mt | Vsim___024root___nba_comb__TOP__0 12.2%; Vsim___024root___nba_comb__TOP__1 8.7%; Vsim___024root___nba_comb__TOP__6 8.7%; Vsim___024root___nba_comb__TOP__4 8.6%; Vsim___024root___nba_comb__TOP__5 7.3% |
| VeeR-EH2:hiperf | dhry | Vsim___024root___nba_comb__TOP__0 7.0%; Vsim___024root___nba_sequent__TOP__19 6.8%; Vsim___024root___nba_comb__TOP__7 6.0%; Vsim___024root___nba_comb__TOP__16 5.9%; Vsim___024root___nba_comb__TOP__9 5.7% |
| VeeR-EL2:asic | cmark | Vsim___024root___eval_triggers_vec__act 46.2%; Vsim___024root___eval_body__nba 21.1%; Vsim___024root___act_comb__TOP__0 5.6%; Vsim___024root___nba_comb__TOP__518 1.1%; Vsim___024root___nba_comb__TOP__232 1.1% |
| VeeR-EL2:default | cmark | Vsim___024root___nba_comb__TOP__0 24.4%; Vsim___024root___nba_sequent__TOP__7 14.6%; Vsim___024root___nba_comb__TOP__19 13.4%; Vsim___024root___nba_sequent__TOP__6 8.0%; Vsim___024root___nba_sequent__TOP__5 7.3% |
| VeeR-EL2:hiperf | dhry | Vsim___024root___nba_sequent__TOP__9 28.1%; Vsim___024root___nba_comb__TOP__19 11.3%; Vsim___024root___nba_comb__TOP__0 10.0%; Vsim___024root___nba_sequent__TOP__6 7.6%; Vsim___024root___nba_sequent__TOP__7 7.3% |
| Vortex:mini | saxpy | Vsim___024root___nba_sequent__TOP__2 22.1%; Vsim_fpnew_top__picdc77760___nba_sequent__TOP_ 10.5%; Vsim_fpnew_top__picdc77760___nba_sequent__TOP_ 10.4%; Vsim___024root___nba_sequent__TOP__1 10.4%; Vsim_fpnew_top__picdc77760___nba_sequent__TOP_ 10.3% |
| Vortex:sane | hello | Vsim___024root___nba_sequent__TOP__9 2.4%; Vsim___024root___nba_sequent__TOP__12 2.3%; Vsim___024root___nba_sequent__TOP__13 2.2%; Vsim___024root___nba_sequent__TOP__8 2.2%; Vsim___024root___nba_comb__TOP__0 2.2% |
| XiangShan:mini-chisel3 | cmark | Vsim___024root___nba_sequent__TOP__31 2.3%; Vsim___024root___nba_comb__TOP__24 2.2%; Vsim___024root___nba_sequent__TOP__3 2.1%; Vsim___024root___nba_comb__TOP__25 1.9%; Vsim___024root___nba_comb__TOP__32 1.8% |
| XiangShan:mini-chisel6 | cmark | __popcountdi2 5.8%; Vsim___024root___nba_sequent__TOP__1 3.3%; Vsim___024root___nba_comb__TOP__24 2.1%; Vsim___024root___nba_sequent__TOP__71 1.9%; Vsim___024root___nba_comb__TOP__27 1.9% |
| XuanTie-C906:default | memcpy | Vsim___024root___nba_sequent__TOP__22 10.6%; Vsim___024root___nba_sequent__TOP__11 9.1%; Vsim___024root___nba_sequent__TOP__3 9.0%; Vsim___024root___nba_comb__TOP__3 8.6%; Vsim___024root___nba_sequent__TOP__9 6.5% |
| XuanTie-E902:default | cmark | Vsim___024root___nba_sequent__TOP__13 29.9%; Vsim___024root___nba_hybrid__TOP__0 10.1%; Vsim___024root___nba_comb__TOP__20 8.5%; Vsim___024root___act_hybrid__TOP__0 4.5%; Vsim___024root___eval_body__nba 4.5% |
| XuanTie-E906:default | cmark | Vsim___024root___nba_sequent__TOP__25 17.2%; Vsim___024root___nba_comb__TOP__0 11.6%; Vsim___024root___nba_sequent__TOP__12 11.0%; Vsim___024root___nba_sequent__TOP__13 7.4%; Vsim___024root___nba_comb__TOP__5 6.5% |
| XuanTie-E906:default | memcpy | Vsim___024root___nba_sequent__TOP__25 17.0%; Vsim___024root___nba_sequent__TOP__12 11.7%; Vsim___024root___nba_comb__TOP__0 11.6%; Vsim___024root___nba_sequent__TOP__13 7.5%; Vsim___024root___nba_comb__TOP__5 6.6% |

Verilator's profile is flat per module function (`nba_sequent`, `nba_comb`, `act`), 80-97% in generated functions; there is nothing in its profile
that Carcilator cannot match on instructions in two-state (ts/Ver < 1 on 19 of 27 configs).

## 2. Census (persistent X), configs with tax > 1.15

| config | evaluations sampled | mean X-present variables | variables ever X | persistent (X in >= 95% of samples, <= 2 flips) | flipping (> 2 turns) | what holds the X |
|---|---|---|---|---|---|---|
| E902 | 1 283 144 | 1 926 | 5 644 | 1 908 | 347 | `x_soc...x_cpu_sub_system_ahb.x_e902` debug unit (1 894 persistent); flipping: `x_cr_had_bkpt*.data_bkpt_*` 122 k turns |
| C906 | 1 431 619 | 7 987 | 28 928 | 7 199 | 2 224 | `x_soc...x_c906_wrapper` (7 194); flipping `x_aq_rtu_rbus.rbus_ex1_*` 117 k turns |
| EH1 default (trst) | 27 985 | 6 386 | 10 605 | 6 382 | 73 | `rvtop` (6 170); flipping: I-cache data way `wb_dout_way` 8.8 k turns |
| EL2 default (trst) | 38 543 | 4 787 | 14 979 | 4 745 | 229 | `rvtop_wrapper` (4 363); I/D-cache bypass/ECC nodes 5-6 k turns |
| EH2 hiperf (trst) | 25 768 | 40 371 | 59 399 | 40 320 | 122 | `rvtop` (40 111) |
| BlackParrot 1x1 | 316 005 | 9 445 | 26 121 | 9 124 | 3 105 | `wrapper` (9 054); flipping `bht_mem/btb_mem.r_addr_r` 59 k turns |

Every config holds 2 k-40 k variables X for the whole run (no sample has an empty bitmap). In E902/C906 the persistent set sits inside one
sub-tree whose roots are undriven or never-written inputs (JTAG pins, debug registers); in the VeeR cores it is the RAM-macro/regfile cones (PP-A1).

## 3. Correctness findings (not speed results)

1. **LRM-default build failures in generated Rust (four; two fixed in this lane, committed separately):**
   * XuanTie E906 and C906 (fixed, `fast.rs trigger_read`): a level-sensitive unit whose event term is an element of a four-state unpacked array
     compared the packed `u64` element against a `u32` memo field (E0308 x32). The sample is now the packed element (`qf_phys` bits).
   * OpenTitan (fixed, `fast.rs` aggregate-constant store): `l0[0..2].fill(0x0u64)` into a local `[u128; 2]`; the literals are cast to the local's element type.
   * **OpenPiton 1x1 and 2x2 (NOT fixed)**: `dc2021` in `n_c13` (2x2: `n_c38`): `fv20 = q.v` with `fv20: u16` and `q: Qn<u8, 8>` (the value-plane local `fv20` is declared 16 bits wide while the constant stored into it is `Qn<u8, 8>::raw(0xff, 0xff)`; hypothesis: the split-plane width table and the store disagree about variable 20). One error per build.
   * **Vortex sane (NOT fixed)**: 117 805 rustc errors, `unresolved imports n_c0::D0g100..` and `struct D0g0 has no field named rs135`: the group struct list
     and the crate split disagree (Vortex mini builds). NVDLA default: the four-state build was killed twice after the generator finished (no error message, memory-capped scope, OOM presumed); the two-state build is fine.
2. **Stock VeeR testbenches never finish at the LRM default**: EL2 (known), **EH1 and EH2 too** (same `1'b0`/`assign trstn = 0` TRST wire; TAP state X, `x pc`).
   With the pulse copy every EL2 test (4 per config), every EH1 test except the two killed by the time bound (item 7) and every EH2 asic/hiperf test (7 per config) is identical to Verilator.
3. **Stdout differs by construction at the LRM default** (counters taken anyway): Vortex mini prints `[n] %Error: VX_cache_bank.sv:397: Assertion failed` (reset-time X);
   HammerBlade 2x1: `## bsg_tag_master transitioning to error state` (X at reset).
4. **Caliptra stdout differs from Verilator in both modes** at line 36 (`SoC: Polling Flow Status...` vs `Breakpoint not set; skipping BOOTFSM_GO step`),
   the known `$urandom` draw order (PP section 0.4).
5. **OpenTitan hello at the LRM default does not finish**: 1651 s bound (TMULT 100), 8.2e12 instructions against Verilator's 7.8e10, no output line at all
   (the first Verilator line is at 765125 ps). Where it is stuck (a 12 s `perf record`): `_s` slow units 19.7%, `static_eval` 14.8%, `dc_x` 10.6%, `dc` 9.5%, kernel 7.3%,
   BitVec helpers 6.1%, `xflip` 3.6%. The build log explains it: 7 921 of 228 280 units are dynamic (383 *forced* dynamic, 7 214 `FeedsDynamic`, 315 `ReadsDynamic`)
   against 16 dynamic in the two-state build, because **383 units have no four-state body** (`cannot leave its fast body`: `writes a place that is not a variable or a local`,
   `op Call { callee: Pkg(..) }`, `may read ... prim_onehot_check.or_tree/err_tree before it stores it`, `prim_max_tree`).
   The two-state build finishes hello in 3.3 s wall, 14.8 G instructions (0.19x Verilator).
6. **E203 nodelay at two-state is 15.7x Verilator's instructions** (8.02e12 against 5.10e11, stdout identical): caused by the LRM concurrent-assertion lowering (4.4), not by the generator: the same two-state model built with `--legacy-assertions` runs cmark in **5.75e11 instructions = 1.13x Verilator** (measured). The 11-07 table value (1.07-1.14x) was a `--verilator-compat` build, which implies legacy assertions.
   Other dynamic-unit censuses (`dynamic by first reason`): Caliptra def 549 Timed + 2 425 Forces + 744 LatchGlitch; BlackParrot 9 Timed; EH/EL 1 Timed.
7. **Pathological workloads at the LRM default** (the test finishes under two-state, not at the LRM default within the bound): E906 `cmark` was killed at 30x Verilator's elapsed with 6.3e12 instructions executed
   (Verilator needs 9.3e11 for the whole test; the sibling test `memcpy` of the same model finishes at 1.51x instructions), EH1 default `cmark_iccm` likewise (rows in the tsv).
   The cause was not investigated; the counter test of E906 is therefore `memcpy`.

## 4. Cross-design mechanisms

Each excerpt is real generated code of a v9-bench model (`/mnt/bulk/carc-bench/v9-bench/{def,trst,ts}/<D>/<c>/nat/.Vsim_rsn/c/*/src/`).

### 4.1 Four-state clocked-unit wrapper (`crun`/`ccm`): crun +890 G over two-state (13 configs)

E902 `crun3` arm (before/after every unit that writes a variable others read): save the value plane, test the X-present bit **twice**, load the
unknown plane under the guard, run the unit, recompute the change flag from both planes.

```rust
match b {
  0 => { { let bq654 = s.g3.qv654;
           let bg654 = carcilator_rt::native::quad::xl((s.xb[80] & 0x4) != 0);
           let bx654 = if bg654 { carcilator_rt::native::quad::xld(&s.g5.qx654) } else { 0 };
           u0_194(s);
           { let ch = ((((s.g3.qv654 != bq654)
                 | ((bg654 | carcilator_rt::native::quad::xl((s.xb[80] & 0x4) != 0))
                    && carcilator_rt::native::quad::xld(&s.g5.qx654) != bx654))) as u64).wrapping_neg();
             s.dm[12] |= ch & 0x400300000000000u64; s.dm[14] |= ch & 0x4000u64; s.cm[2] |= ch & 0x8000000000000000u64; ... } } ...
```

Probe `v9b_crun_x.sv` (300 X-free enable flops in a design that holds one X register elsewhere): **9.76 G instructions at the LRM default, 3.85 G `--two-state`**
(2.53x; the units never see X). `crun0`+`ccm0` are 78% of the default profile. Already known pieces: PP-A5, PP-3.8, PP-3.10 (cold `xflip` flag, predicted `if bit` chain),
`CARC_XFREE` (PP-A17: whole-design proof only, refuses more than one instance). The new fact: **the cost is paid by units that are provably X-free.**

### 4.2 Persistent X cones (`dc_x`, `_s`, `xl`): xslow +986 G

E902 `dc768` (a branching cluster of the debug unit): prologue snapshot of the previous output block (`track::snap`), `xl(cx[552] != 0)` guard, `dc768_x` slow path
when any input carries X, else the fast body that writes value planes only:

```rust
pub(crate) fn dc768(s: &mut D0, k: &mut Kernel<World>) { let rb236: [u8; 16] = carcilator_rt::native::track::snap(&s.g1.qv12494);
  let mut f0 = false; ... let mut xf = false;
  if carcilator_rt::native::quad::xl(((s.cx[552] as u64)) != 0) { let fx = dc768_x(s, k); f0 |= (fx >> 0) & 1 != 0; ... xf |= fx != 0; } else { 'u9216: {
    let v0: u32 = s.g1.qv3479 as u32; ... s.g1.qv12607 = (v2) as u8; break 'u9216; } ...
```

With the census above (1.9 k-40 k persistent X variables) the `cx` counter of such a cluster is non-zero on **every** evaluation. Probe `v9b_xconst_cone.sv`
(a 64x32-bit shift register fed only by undriven pins, never written value): **3.64 G vs 1.50 G two-state (2.43x)** for a design whose X cone never changes.
Known: PP-A1 (XLIVE profile split, `#[cold]` dc_x, counters) and v8-xlive (c1) static X-live cone from RAM-macro seeds: wrong set on EL2 (recall 0.53, precision 0.04).
Different here: the roots are **constants** (undriven inputs, never-written debug registers), not live X.

### 4.3 Trigger sampling (`static_eval`, `trig_pre/trig_post`): +386 G (+492 G without the EL2 asic anomaly)

C906 `trig_post` (about 300 entries, run by every `static_eval`):

```rust
{ let c = (s.g0.qv159 as u8) | ((s.g23.qx159 as u8) << 1); s.g22.tp3 = ((c & 1) | (((c >> 1) & 1) << 1)) as u8; }
{ let c = (s.g12.qv385 as u8) | ((s.g23.qx385 as u8) << 1); s.g22.tp6 = ((c & 1) | (((c >> 1) & 1) << 1)) as u8; }
...
```

`static_eval` is 24% of C906's default profile (118.4 G vs 4.1 G two-state: 0.42x Verilator's whole instruction count), 38% on EH1 asic (361 vs 138 G).
Probe `v9b_trig_pack.sv` (256 slow derived clocks, one X register): **13.40 G vs 7.96 G**, `static_eval` 8.1 G vs 4.2 G: two-state pays about 33 instructions per trigger
per evaluation, four-state about 65. Known: PP-B10b (`CARC_TG` mark-driven sampling: C906 +16% cycles, negative), PP-3.12 (`tf` word sampling, 1-3% on EH1 asic).

### 4.4 Concurrent assertions lowered as Timed units (E203; also Caliptra 549, HammerBlade 25)

`sirv_gnrl_xchecker` is `assert property (@(posedge clk) ((^(i_dat)) !== 1'bx)) else $fatal(...)`, E203 instantiates 481 of them (plus `assert (lden !== 1'bx)` in `always_comb`).
Build census at the LRM default and `--two-state`: `schedule dynamic by first reason: {"Suspends": 1, "Timed": 481}`; with `--legacy-assertions`: `{"Timed": 4}`. The 481 units run in the event kernel
(85% of E203's profile is `Kernel::run`/`check_waiter`/`VecDeque::push_back`). Probe `v9b_sva_xcheck.sv` (400 of them, 200 k clocks):
**31.45 G (LRM) / 61.55 G (two-state) / 0.26 G (`--two-state --legacy-assertions`): 240x**. It is not in PP (PP-A14 is about threads and typed `Qn` bodies).

### 4.5 Wide values through libc (EH1 hiperf): kernel+libc +354 G

EH1 hiperf profile: libc 34.8% of instructions (two unresolved `libc.so.6` addresses, memcpy/memcmp size classes), 8.4 G in the two-state build.
`u0_14613_f` and the block diff/snapshot code move `[u64; 16]` (1024-bit) values and compare both planes. Probe `v9b_wide_planes.sv`: 3.69 G vs 0.61 G (6.0x; the probe's wide cone is
legitimately X for the whole run, which is the case that makes the planes live). PP-C1, PP-3.5 (wide intermediates as true temporaries), PP-A9.

### 4.6 Front end

IPC (def/ts/Ver, single noisy runs): C906 0.86/2.44/2.12, BlackParrot 0.64/1.66/2.35, Vortex mini 0.77/1.80/2.03, EH1 1.4-1.65/1.9-2.6/2.3-3.3, XiangShan x0 (cmark) 0.24/0.80/0.35.
L1i fills from beyond L2 (counter test, ours/Verilator): BlackParrot 58.3 G / 0.28 G, C906 41.5 G / 1.9 G, EH1 asic 12.3 G / 0.04-0.19 G, EH1 default 19.1 G / 0.15 G, EH1 hiperf 48.3 G / 2.9 G,
EL2 4.6-5.6 G / 0.08-0.35 G. Decoder share of dispatched ops is 0.8-0.96 in both ours and Verilator (the op cache is not the discriminator except Servant: 0.49 vs 0.13).
Branch misses: BlackParrot 11.6 G vs 0.21 G. The four-state hot text is the cost: PP-A2 (3.3x hot code), PP-C4 (BOLT/placement), huge-page text remap (ON, v8-xlive section 4).

## 5. Ranked trick list (top 10)

Rank = estimated instructions removed over the measured tier-1+2 counter tests (G = 1e9). "Beats Verilator" = the config would reach <= 1.0x Verilator instructions
if the estimate is hit (cycles also need the front-end item 7). Each trick keeps the LRM rule quoted.

| # | trick | est. gain | configs | beats Verilator (instr) if estimate hit |
|---|---|---|---|---|
| 1 | Four-state bodies for the 383 OpenTitan units that cannot leave the fast body (package-function calls, non-variable write places, `or_tree/err_tree` read-before-store) | OpenTitan hello: >= 8 100 G (8.2 T measured, unfinished); whole OT set unmeasurable today | OpenTitan, probably Caliptra (239 Incomplete) | OpenTitan: two-state is 0.19x, so yes with any tax below 5x |
| 2 | Concurrent assertions as static clocked checkers (not Timed units) | >= 7 400 G on E203 (ts 8.02e12 -> 5.75e11 with `--legacy-assertions`, both measured: 15.7x -> 1.13x); Caliptra (def: 549 Timed units), HammerBlade (25) | E203, Caliptra, HammerBlade, anything with `assert property` | E203: 15.7x -> 1.13x, not below 1.0 (the remaining 0.13x is codegen, not assertions) |
| 3 | Per-unit/per-variable X-free proof: X-free cones use the two-state wrapper, storage and body | 700-900 G (70% of the 890 G crun excess, half of the 595 G body excess) | E902, C906, Servant serv/qerv, EH1 default/hiperf/asic, EH2 hiperf, Vortex, BP, HammerBlade, E906 | none alone (E902 1.12 -> ~1.05); E902 reaches ~1.0 with 3+4+5 (est. 209 G = 0.12x) |
| 4 | Constant-X cone folding (undriven/never-written roots are constants; fold with the four-state operator tables) | ~400 G (40% of the 986 G xslow excess) | E902 (debug unit), C906, EH1/EH2 debug, BlackParrot, Vortex | with 3+5: C906 1.75 -> ~1.4 (est.; 88 G of its excess is unattributed `other`/kernel), E902 ~1.0 |
| 5 | Plane-direct trigger sampling (no pack, sample on change of either plane, value plane only while `xb` is clear) | ~250 G (half of the 492 G static_eval excess) | C906 (-60 G), EH1 asic (-110 G), E902, Servant, Vortex | EH1 asic 1.76 -> ~1.5 |
| 6 | Wide ([u64; 2K]) values as true temporaries, plane-wise in-place compare instead of memcpy/memcmp | ~300 G (EH1 hiperf libc 363 G vs 8 G) | EH1 hiperf, EH1 default, EH2 hiperf | EH1 hiperf 1.93 -> ~1.35 |
| 7 | Front-end: static hot/cold split of the four-state cluster function (PP-3.1) plus cold `_s`/`dc_x`/epilogue text out of the hot pages; BOLT/PGO as opt-in | cycles, not instructions: BlackParrot 10.5x -> ~4x, C906 4.3x -> ~2x if IPC reaches 1.6 | BlackParrot, C906, Vortex, EH1, EL2 (1.14x), XiangShan x0 | EL2 (instr 0.87 already), EH2 asic |
| 8 | `crun` wrapper without per-output double `xl`: one X-present test per arm, one mask compare (PP-3.8/3.10) | ~200 G (what item 3 does not cover: units that can see X) | E902, EH1 default (296 G excess), serv | EH1 default 1.94 -> ~1.5 |
| 9 | Event-kernel timer path (Example kind: `VecDeque::push_back_mut` 15%, `Kernel::run` 12%, `check_waiter` 9%; startup 0.7 G instructions over Verilator) | ~0.7 G per run (Example 3.06 -> 2.4 G), every short test | Example, E203 hello, all `hello` tests | Example: 1.29 -> ~1.0 |
| 10 | Reset-time X assertion messages (Vortex 633, HammerBlade): not a speed trick; the LRM-correct output differs from Verilator by construction, no work | 0 | - | - |

### 5.1 Trick 2 (SVA) in detail

* LRM kept: 4.4.2.5 "The Observed region is for evaluation of property expressions when they are triggered. During property evaluation, pass/fail code shall be
  scheduled in the Reactive region of the current time slot." and 16.5.1 (sampling: the value of a variable in an assertion expression is its Preponed-region value; the default sampled value of a `logic` variable is 1'bx, so an X check still sees X before the first write). A checker whose property is a Boolean sampled at a clock tick has no state:
  evaluate it in the static clocked unit of its clock (values are the pre-NBA values, as for any clocked read), schedule the `$fatal`/`$error` action through the existing
  reactive-reporting path (the silent-skip rule of v8-bp3 already treats such units).
* Generated construct changed: the `Timed` dynamic unit (event-kernel waiter per assertion attempt, about 390 instructions per attempt four-state, 770 two-state in the probe)
  becomes a static unit of the clock group (3-5 instructions per attempt).
* Probe: `crates/carc-codegen-native/tests/sv/v9b_sva_xcheck.sv`. Instruction goal: probe 31.45 G -> < 1 G; E203 ts 8.02e12 -> 5.75e11 (measured with `--legacy-assertions`, the lower bound available today).
  Measure with `--two-state` and with `--legacy-assertions` as the lower bound already available.

### 5.2 Trick 3 (X-free proof) in detail

* LRM kept: 6.8 Table 6-7 "4-state integral: 'x" (a variable is X until written; the proof must see an initialiser or a reset on every path before the first read, including `initial`
  blocks and non-blocking writes), 6.6 (a net with no driver is z; input ports of the top and tri-state drivers are X-live roots), 11.4 operator tables (an X-free operand set gives an X-free result).
  An X source anywhere in the cone (RAM-macro `'x` on write, undriven port, array element never written, X literal) makes the unit X-live: no change in that case.
* Generated construct: today every output of every clocked unit goes through `bq/bg/bx` + `xl` + `xld` (4.1); X-free units would use the two-state arm of `crun` and drop their
  `xb`/`cx` bookkeeping; storage of X-free variables stays single-plane (the planes exist only for X-live variables). Generalises `CARC_XFREE` (whole design, single instance) to a
  forward may-be-X dataflow over variables and units, run at generation time.
* Probe: `v9b_crun_x.sv` (9.76 G -> 3.85 G target). The census says the X-present set is small next to the design (E902: mean 1 926 X-present variables against 12 818 static units).

### 5.3 Trick 4 (constant-X folding)

* LRM kept: 6.6 "If no driver is connected to a net, its value shall be high-impedance (z) unless the net is a trireg", 6.8 Table 6-7 (an unwritten 4-state variable is x), 11.4 operator results with unknown operands: the folded value is exactly what the runtime would compute each
  evaluation; edge detection on a constant X never fires (9.4.2: "A posedge shall be detected on the transition from 0 to x, z, or 1, and from x or z to 1": a constant has no transition).
* Generated construct: persistent X variables (E902 1 908, C906 7 199, EH2 hiperf 40 320) become constants; `dc_x`/`_s` of clusters whose X inputs are all constants are evaluated once and never woken.
  Not the v8-xlive (c1) static cone: there the seeds were live RAM X, here the seeds are constants.
* Probe: `v9b_xconst_cone.sv` (3.64 G -> 1.50 G target).

### 5.4 Trick 5 (trigger sampling)

* LRM kept: 9.4.2 Table 9-2 edges including x/z transitions; the stored previous sample must keep both planes of any trigger that can be X-live (X-free triggers: value plane only).
* Probe: `v9b_trig_pack.sv` (13.40 G -> ~9 G target; the two-state build itself pays 33 instructions/trigger/evaluation, so sample-on-write for clock-class triggers helps both).

### 5.5 Trick 1 (OpenTitan coverage)

* LRM kept: all of 6.8, 11.4 for the new bodies; no behavioural change: the units already run correctly in the event kernel, only 100x slower.
* Generator gaps to close, by message count in `native.build.log`: writes of a place that is not a variable or a local (11 910 messages), `op Call { callee: Pkg(..) }` (8 680 + 3 508),
  read-before-store of generate-loop reduction arrays (`prim_onehot_check.or_tree/err_tree`, `prim_max_tree`: ~30 000 messages). Reducer: `v9b_onehot_tree.sv` (64 copies of the `prim_onehot_check` tree, one X register elsewhere). It reproduces the message class
  (5 952 `cannot leave its fast body` messages, a first plan of `12 481 Incomplete / 511 forced dynamic` that the replanner then recovers) and costs **21.96 G vs 15.24 G two-state (1.44x)**; it does not reproduce
  OpenTitan's unrecovered cascade (7 214 `FeedsDynamic`), which needs the real hierarchy. Goal: no `Incomplete` in the first plan, then bisect which OT module keeps the cascade alive.

### 5.6 Trick 6, 7, 8, 9 (one-line shapes)

* 6: LRM rule 11.4/7.4 unchanged; probe `v9b_wide_planes.sv` (3.69 G -> ~1.5 G with in-place plane ops). Configs: EH1 hiperf (-300 G), EH2 hiperf.
* 7: no LRM rule involved (layout only). Probe: any config above with `perf stat -e ic_cache_fill_sys`; goal IPC >= 1.6 on BlackParrot/C906/Vortex.
* 8: LRM 4.9.4/10.4 unchanged (the NBA ordering). Probe `v9b_crun_x.sv` with one X-live output per arm.
* 9: LRM 9.4/4.4 unchanged. Probe: `Example:kind friend` (`tools/bench/v9/runall.py`), counters in the tsv.

## 6. What the lane changed in the compiler

Two generator fixes, because they made E906/C906 and OpenTitan unmeasurable at the LRM default (commits on `lane/v9-bench`; touched files `crates/carc-codegen-native/src/fast.rs`):
`trigger_read` samples the packed element of a two-plane array element (E906/C906 now build; C906 matches Verilator on all 3 tests, E906 on hello and memcpy, cmark does not finish, item 7), and the aggregate-constant store into a local array casts its literals
(OpenTitan now builds). No regression gates were run (SPEED OVERRIDE); the integrator's regress covers them. `tools/bench/rtlmeter_carc.py` gained `FILE_SUBST` (testbench copy substitution).

## 7. What was not measured, and why

* OpenPiton 1x1/2x2 (def), Vortex sane (def), NVDLA (def): the LRM-default build fails or is killed (section 3); two-state vs Verilator is in the table.
* XiangShan mini-chisel3 at x0: the build was killed in the cargo stage (OOM); mini-chisel6 x0 is in the table. C910 (`default`), XiangShan default-*, OpenPiton 4x4+, HammerBlade 16x8, BlackParrot 2x2+: out of scope by the brief; C910 four-state was not attempted (237 k units).
* Cycle ratios are single noisy runs (min-of-interleaved was not possible at load 25-75); only count-based metrics are claims.
* `perf record` attribution inside the inlined `dw` functions (clusters inlined into the dirty walk) is by symbol only; construct-level split inside `dw` needs inline-aware `perf --sort srcline`, which was not run.
* EL2 at the stock testbench: not measurable (known); trst numbers used.
* Per-test rows (all tests) are in the tsv; the long tests were bounded at 8x Verilator's elapsed (30x for reruns), so a def test that timed out is recorded as `DIFF` with `first_diff.ours = "timeout: Killed"`.

## 8. Model dirs kept

`/mnt/bulk/carc-bench/v9-bench/{def,ts,trst,x0?}/<Design>/<config>/nat/` (Vsim and the generated crates), generator target dirs `gt-*`; census models in `/mnt/bulk/carc-bench/v9-bench/cen/`;
run outputs in `/mnt/bulk/carc-bench/v9-bench/runs/`. Only the cargo target of the carcilator build itself (`/mnt/bulk/carc-bench/v9-bench/target`) is deleted at the end.
