<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# sphbm4-carc

The `sphbm4` quad-channel model (`docs/design/sphbm4.md`) as a Carcilator foreign module, `sphbm4_carc::Sphbm4Quad`: one value per quad channel
(four HBM channels, eight pseudo channels, one FEC-coded CA bus), COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and
`io.time()` is the simulation time (the designs use `timescale 1fs/1fs`).

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `sphbm4::PinsIn`, `Quad::eval(t_fs, &PinsIn)` runs, every violation is printed
  as `SPHBM4 VIOLATION [<instance>] SPHBM4 <rule> violated at ...`, the outputs are set every evaluation. The last instance to finish prints
  `SPHBM4 RULE-COUNT` lines, `SPHBM4 FEC: CE <a> UE <b>` and `SPHBM4 VIOLATIONS: <total>`.
* `src/bin/sphbm4_params.rs`: the reference controller's parameter include (`sphbm4_params.svh`): every Table 90 limit in half clocks from `sphbm4::Limits`,
  latencies, mode-register opcodes.
* Shell: `tools/sphbm4/gen_shell.py --quad a` (the JEDEC pin names `wck_a_t`, `ca_a`, `dq_a_0..3`, `er_a`, global `RESET_n`, IEEE 1500 pins; the DQ pins are split as in
  the DDR4 / HBM4 shells with a transport delay of one UI = tWCK2DQ_O).
* Testbench: `rtl/sphbm4_ref_ctrl/` = four reference controllers (the scheduler of the E2E-HBM4 controller, written independently of the device model, without
  parity / DBI / WDQS) + `sphbm4_phy.sv` (host PHY: WCK, RS(11,9) CA frames, 18-lane DQ serialisation, read beat re-assembly) + `tb_sphbm4.sv`.
  Build one model: `tools/sphbm4/build.sh <bin> <wck period fs> <height> <die Gb> <out dir> [-a <aw_l>] [-G NAME=VAL ...]`; gate: `tools/sphbm4/run_all.sh <scratch dir>`.

## Parameters of the generated quad

`BIN` (0..4 = the Table 89 example bins), `WCK_PERIOD_FS`, `HEIGHT` (4 / 8 / 12 / 16), `DIE_GB` (24 / 32), `AW_L` (1 / 2), `QUAD` (0..7), `INIT_SCALE_PPM`
(tINIT1 / tINIT3 / tPW_RESET in parts per million of Table 7, DEFINED HERE so simulations do not wait 4 ms; 1000000 = the standard), `TIME_UNIT_FS`.

## Plusargs

`+SPHBM4_STRICT` (first violation fatal), `+SPHBM4_QUIET`, `+SPHBM4_PRINT_PER_RULE=<n>`, `+SPHBM4_STATS`. The testbench takes `+NTXN=<n>` and `+NEG=<id>` (one
deliberate one-step violation of exactly one controller rule; an id the controller does not define is rejected with `SPHBM4: FAIL (unknown NEG id ...)`,
`tools/sphbm4/run_all.sh` checks that), `+SPHBM4_TRACE` (controller command trace), `+PHY_DEBUG`.

## Facts learned here

* The PHY adds exactly one controller tick (= 4 UI) to every path, so the controller's write latency is the programmed WL (+ AW_L - 1) and its read latency
  is RL + AW_L + 2 (P_RL in `sphbm4_params.svh`): external read latency AW_L + RL + DR_L plus the PHY tick and the 8-UI hold that lines the re-assembled beat up
  with the controller's sampling instant.
* The 18 lanes of a channel are shared by both pseudo channels, so a WRITE may not start within tRTW of a READ of EITHER pseudo channel (the HBM4 controller
  only spaces them per pseudo channel), and a PREab restarts the precharge time of every idle bank and cuts a pending auto precharge short (tWR / tRTP / tRAS
  of the precharged banks apply to it).
* `parameter int` is 32 bits: a 3 000 000 000 fs reset silently became a negative delay and the clock never started (the run printed only heartbeats).
