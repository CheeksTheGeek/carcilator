<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr2-carc

The `ddr2` device model (JESD79-2F) as a Carcilator foreign module: `Ddr2Device` (`src/lib.rs`), one instance per component. Not a member of the carc-models workspace: `Cargo.toml` is generated from `Cargo.toml.in` by `tools/ddr2/build.sh` (it names the carcilator-rt of the Carcilator source tree the carcilator binary was built from; the generated file is ignored by git).

* `tools/ddr2/gen_shell.py <width> <density Mb> <bin>` emits the component module with exactly the JEDEC pins (`ddr2_x8_1024Mb`, or `--name`); DQ / DQS / DQS# are split inouts (DD3), DM is an input (x8: DM / RDQS inout with RDQS#).
* Parameters and plusargs: see the header of `src/lib.rs` (`+DDR2_STRICT`, `+DDR2_FAST_INIT=<clock_ps>,<pall_ps>`, `+DDR2_UNINIT`, `+DDR2_LOAD` / `+DDR2_DUMP`, `+DDR2_TRACE`, ...). Every violation prints `DDR2 VIOLATION [<instance>] DDR2 <rule> violated ...`; the last instance prints `DDR2 VIOLATIONS: <n>`.
* `src/bin/ddr2_params.rs` emits `ddr2_params.svh` (timings in nCK, latencies, MR / EMR opcodes) for the reference controller `rtl/ddr2_ref_ctrl`.
* E2E: `tools/ddr2/build.sh <width> <bin> <dir>` builds the testbench under Carcilator; `tools/ddr2/run_all.sh <scratch dir>` runs the matrix (every run `DDR2: PASS` and `DDR2 VIOLATIONS: 0`) and the 34 negative runs (`+NEG=<n>`).

The controller (`rtl/ddr2_ref_ctrl/ddr2_ref_ctrl.sv`) does: the §3.3.1 initialization (PRECHARGE ALL, EMR(2), EMR(3), DLL enable, DLL reset, PRECHARGE ALL, 2 REF, MRS, OCD default / drive(1) / drive(0) / adjust / exit with the outputs checked), random BL4 / BL8 traffic with a scoreboard (sequential or interleaved order,
DM, auto precharge, additive latency, ODT around writes), refresh, precharge and active power down, self refresh with the extra REF. Reads are captured on the device's DQS delayed a quarter clock.
