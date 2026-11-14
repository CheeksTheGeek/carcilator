# v9-xfgate: the gate mode switch by state size, and where xfield's guard pays

Base b1ee5536 (main 00a0c8fb + lane/v9-hpreg, which carries e40e2f94). CPU 29 (31 idle), builds on CPUs 28-31. LRM default (four-state) with the TRST testbench copies
(`tools/bench/v9/*_tb_top.sv`) unless marked `2s` (`--two-state`). Cycles are min of 11 interleaved runs with Verilator 5.053 two-state in the same set (medians in the
raw files), instructions exact; stdout md5 of every Carcilator build in a set is identical. Models: `CARC_GEN_ONLY=1` generator output of the harness's command line
(`/mnt/bulk/carc-bench/rtlmeter/work/<design>/compile-0/_verilate/cmd`; EH2 asic with the TRST `tb_top.sv` substituted into the file list), then a free
`cargo build -p n_top` of the generated crate. No harness build was needed.

## 1. The mode switch (`gate::decide`)

### 1.1 Did e40e2f94 (cx counted as u32) change the mode of EL2 or EH2 asic? No.

First emission, `CARC_GATE_CENSUS=1`, the same generator with and without the count of `cx` as 4 bytes per entry:

| design | state bytes with the fix | without | mode (both) |
|---|---:|---:|---|
| EL2 default | 47 594 | 40 367 | Off |
| EH2 asic | 102 801 (second emission 96 803) | 84 858 (83 099) | Big |
| EH1 hiperf (v9-hpreg) | 75 878 | 61 640 | Big with the fix, **Off** without |
| EH1 asic (v9-hpreg) | 72 402 / 94 418 | same mode | Big |
| E902 default | 21 669 | | Off |

(The dlayout doc's 74 256 -> 64 288 bytes for EL2 included the unknown planes, which `state_bytes` never counts: EL2's decision size is 47.6 KB, far from 64 KB.)
So neither design changed mode in v87 and none changes back: the generated source of EL2 with and without the fix differs only in paths.

### 1.2 Is 64 KB the right threshold? Measured: Big against Off, same generator, same binary (`CARC_GATE=big` / `CARC_NO_GATE=1` against the default)

| design (state bytes) | default mode | Off cycles G | Big cycles G | Big / Off | instructions Off -> Big G |
|---|---|---:|---:|---:|---|
| E902 cmark 2 (21.7 KB) | Off | 10.805 | 10.990 | **+1.7 %** | 28.690 -> 28.849 |
| EL2 dhry 300 (47.6 KB) | Off | 3.620 | 3.543 | **-2.1 %** | 9.020 -> 9.007 |
| EL2 dhry 300 2s (32.3 KB) | Off | 2.152 | 2.094 | -2.7 % | 6.744 -> 6.728 |
| EH1 asic dhry 1500 2s (55.6 KB) | Off | 21.787 | 22.476 | **+3.2 %** | 42.684 -> 42.438 |
| EH2 asic dhry 300 (96.8 KB) | Big | 17.192 | 13.758 | **-20 %** | 27.796 -> 22.509 |
| EH1 hiperf (75.9 KB), v9-eh1c / v9-gatebud | Big | | | clearly better (62.15 -> 57.45 G instructions) | |

EL2 does better in the other mode (both four-state and two-state), but EH1 asic two-state (55.6 KB, between EL2's two sizes) does worse, and E902 does worse:
below 64 KB the sign of Big is not monotone in the size, the gains and losses are +-3 % with instruction counts within 1 %, i.e. inside the code-layout lottery
(v9-e902, v9-dlayout). No size threshold separates the three, so the criterion is not "wrong" in a way a different number fixes: the clear wins (EH2 asic -20 %, hiperf,
BlackParrot) all start above 64 KB and the band below is noise-level either way. The constant stays; `gate.rs` now documents this table
(`mode_for_state_bytes`, the decision as a pure function). A criterion that measured the saving itself (units and stores a fold removes against the cutoffs it
loses) would need the pass's own count, which is only known after running it; not attempted.

Pinned against layout changes: `the_mode_follows_the_logical_state_not_the_field_encoding` (counts a struct with every field kind, `cx` at u8/u16/u32 and `qx`/`nx`
at any width give the same size, and the mode of the six measured sizes). The earlier `the_state_size_counts_scalars_and_arrays` stays.

### 1.3 Other decisions keyed on emitted sizes (grep of the generator)

* `gate::decide` <- `gate::state_bytes(main_rs)` (the D0 struct as emitted; `qx`/`nx` excluded, `cx` counted wide). The only decision on the emitted struct.
* `bitlane::fold_bit_lanes` (`Wires::Auto`) uses `BIG_STATE_BYTES..=HUGE_STATE_BYTES` too, on `bitlane::state_estimate(design)`: the value bytes of the
  design's variables (no X bookkeeping), a different measure with the same constants, immune to encoding changes but not calibrated separately. Left as is.
* Keyed on the *size of the generated source* (they move with every emission change): `coldsec::MIN_BYTES` 4 MB, `sshare::MIN_BYTES` 64 MB (`CARC_SSHARE_MIN`),
  `lib.rs` `SPLIT_MIN_BYTES` 64 MB (crate split), `TEXT_ALIGN_MIN_BYTES` 4 MB (function alignment; v9-hpreg found it not applied above 64 MB), `design.rs`
  `FLAT_KERNEL_MAX_SRC` 4 MB, `CARCILATOR_CRATE_BYTES`.
* Keyed on cluster counts (not sizes): `stat.rs` `DW_SEQ_MAX` 3072 (the v9-gatebud cliff), the gate's unit limit.

## 2. xfield's branch cost: refine only where a bit nobody writes keeps X

`CARC_NO_XFIELD=1` took EH1 hiperf from 27.95 to 26.31 G (v9-hpreg): the narrowed guard `if cx != 0 { plane tests } else { 0 }` added a second, data-dependent branch to
every guarded cluster, and in a design whose X comes from computation (not from storage nobody drives) the plane test says "maybe X" exactly when the whole-variable bit
did, so the second branch only costs. The rule (`stat.rs xf_pays`, default on): a variable is refined in a cluster only if some bit outside the cluster's read and
written ranges is written by **no unit of the design** (union of `writes` and `writes_nba` of every unit): that bit keeps its initial X for the whole run, so the
variable's bitmap bit is set for the whole run while the cluster's own bits are known, which is where the narrowed test turns "always slow" into "always fast".
The criterion only decides profitability; the narrowed test itself is as sound as before (it reads the planes). A variable whose bits are all written is never refined.
`CARC_XFIELD_ALL=1` (generation time) gives the v9-xfield rule, `CARC_NO_XFIELD=1` still switches it off; `CARC_XFIELD_LOG=2` prints each refinement (`XFREF cluster var w=<bits> <test>`).

Refinements (cluster, variable) pairs in the log (both emissions of a design): EH1 hiperf 6 633 -> 54 (4 490 -> 50 clusters), BlackParrot 4 327 -> 320 (2 032 -> 283).

Tests: `field_grain_guards_are_emitted_only_where_a_bit_is_never_written` (`tests/sv/xfield_wr.sv`: `fw` fully written by two blocks, `pw` with bits 31:16 nobody writes;
native = interpreter with `CARC_XB_CHECK`, more plane tests than `CARC_NO_XFIELD=1`, fewer than `CARC_XFIELD_ALL=1`; red against the v9-xfield rule). The v9-xfield reducer
`field_grain_guards_test_the_read_bits_of_the_unknown_plane` (including the `lowbit` unsafe variant) is green unchanged: all its variables have unwritten bits.

## 3. Per-change table (all = v9-xfield rule = main with the gate fix; crit = this lane; Verilator min of the same set)

| workload | all instr G | crit instr G | all cycles G | crit cycles G | crit / all | Verilator instr / cycles G | crit / Verilator (instr, cycles) |
|---|---:|---:|---:|---:|---:|---|---|
| EH1 hiperf dhry 1500 | 57.862 | 57.761 | 25.917 (med 28.55) | **24.801 (27.25)** | **-4.3 %** | 41.767 / 15.004 | 1.383, 1.653 |
| (hiperf, `CARC_NO_XFIELD=1`) | 58.485 | | 25.042 (30.97) | | crit -1.0 % | | |
| BlackParrot 1x1 cmark 1 | 21.358 | 21.271 | 17.274 (17.375) | 17.348 (17.569) | +0.4 % (first set 17.236 -> 17.285, +0.3 %) | 14.124 / 4.885 | 1.506, 3.55 |
| (BlackParrot, `CARC_NO_XFIELD=1`) | 24.775 | | 21.000 | | crit -17.4 % | | |
| EL2 dhry 300 | 9.020 | 9.013 | 3.642 | **3.541** | -2.8 % | 9.928 / 3.633 | 0.908, 0.975 |
| E902 cmark 2 | 28.690 | 28.474 | 10.709 | **10.597** | -1.0 % | 30.209 / 10.702 | 0.943, 0.990 |
| EH1 asic dhry 1500 | 43.145 | 42.861 | 17.610 | **17.378** | -1.3 % | 39.069 / 11.416 | 1.097, 1.522 |
| EH2 asic dhry 300 | 22.509 | 22.825 | 13.933 | **13.560** | -2.7 % | 44.889 / 17.429 | 0.508, 0.778 |

Branch misses (min) all -> crit: hiperf 55.5 -> 34.9 M, EL2 9.3 -> 8.4, E902 18.3 -> 17.6, EH1 asic 83.7 -> 80.6, EH2 asic 83.0 -> 76.3, BlackParrot 170.5 -> 171.2 M.
Nothing is worse than main in cycles except BlackParrot, +0.3-0.4 % in two sets (-0.4 % instructions): the refinements dropped there carried no instruction win,
the cycle difference is below the noise of a 17 G-cycle run on a loaded host (spread of the medians 17.4-22.7 G in the first set).
(BlackParrot's Verilator reference ran at 4.9 G cycles for 14.1 G instructions here; this lane's BlackParrot model, `+init_mem=prog.mem +iterations=1`, is the harness command
line of the base; the ratio to Verilator is not what v9-xfield measured at 64 G instructions: not investigated.)

Builds: no harness build (EL2 / EH1 hiperf / E902 / BlackParrot / EH2 asic all by gen-only + crate rebuild). Raw sets: `/mnt/ssd/carc-lanes/v9-xfgate/runs/`.
