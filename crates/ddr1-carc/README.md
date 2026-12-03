<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr1-carc

The `ddr1` device model (JESD79F) as a Carcilator foreign module: `Ddr1Device` (`src/lib.rs`), one instance per component. Not a member of the carc-models workspace: `Cargo.toml` is generated from `Cargo.toml.in` by `tools/ddr1/build.sh` (it names the carcilator-rt of the Carcilator source tree the carcilator binary was built from; the generated file is ignored by git).

* `tools/ddr1/gen_shell.py <width> <density Mb> <bin>` emits the component module with exactly the JEDEC pins (`ddr1_x8_1024Mb`, or `--name`); DQ / DQS are split inouts (DD3), DM is an input; no ODT pin, no DQS#.
* Parameters and plusargs: see the header of `src/lib.rs` (`+DDR1_STRICT`, `+DDR1_FAST_INIT=<clock_ps>`, `+DDR1_UNINIT`, `+DDR1_LOAD` / `+DDR1_DUMP`, `+DDR1_TRACE`, ...). Every violation prints `DDR1 VIOLATION [<instance>] DDR1 <rule> violated ...`; the last instance prints `DDR1 VIOLATIONS: <n>`.
* `src/bin/ddr1_params.rs` emits `ddr1_params.svh` (timings in nCK, latencies, MR / EMR opcodes) for the reference controller `rtl/ddr1_ref_ctrl`.
* E2E: `tools/ddr1/build.sh <width> <bin> <dir>` builds the testbench under Carcilator; `tools/ddr1/run_all.sh <scratch dir>` runs the matrix (every run `DDR1: PASS` and `DDR1 VIOLATIONS: 0`) and the 23 negative runs (`+NEG=<n>`).

The controller (`rtl/ddr1_ref_ctrl/ddr1_ref_ctrl.sv`) does: the initialization (PRECHARGE ALL, EMRS DLL enable, MRS DLL reset, 200 clocks, PRECHARGE ALL, 2 REF, MRS), random BL2 / BL4 / BL8 traffic with a scoreboard (sequential or interleaved order, DM, auto precharge, CL 2 / 2.5 / 3,
read bursts truncated by a following READ or a BURST TERMINATE), refresh, precharge and active power down, self refresh with the extra REF. Reads are captured on the device's DQS delayed a quarter clock.
