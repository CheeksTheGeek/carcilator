<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr3-carc

The `ddr3` device model (JESD79-3F) as a Carcilator foreign module: `Ddr3Device` (`src/lib.rs`), one instance per component. Not a member of the carc-models workspace: `Cargo.toml` is generated from `Cargo.toml.in` by `tools/ddr3/build.sh` (it names the carcilator-rt of the Carcilator source tree the carcilator binary was built from).

* `tools/ddr3/gen_shell.py <width> <density Mb> <bin>` emits the component module with exactly the JEDEC pins (`ddr3_x8_2048Mb`, or `--name`); DQ / DQS / TDQS are split inouts (DD3), DM is an input.
* Parameters and plusargs: see the header of `src/lib.rs` (`+DDR3_STRICT`, `+DDR3_FAST_INIT=<reset_ps>,<cke_ps>`, `+DDR3_UNINIT`, `+DDR3_LOAD` / `+DDR3_DUMP`, `+DDR3_TRACE`, ...). Every violation prints `DDR3 VIOLATION [<instance>] DDR3 <rule> violated ...`; the last instance prints `DDR3 VIOLATIONS: <n>`.
* `src/bin/ddr3_params.rs` emits `ddr3_params.svh` (timings in nCK, latencies, MR0..MR3 opcodes) for the reference controller `rtl/ddr3_ref_ctrl`.
* E2E: `tools/ddr3/build.sh <width> <bin> <dir>` builds the testbench under Carcilator; `tools/ddr3/run_all.sh <scratch dir>` runs the width x speed-bin matrix (every run must print `DDR3: PASS` and `DDR3 VIOLATIONS: 0`) and the negative runs (`+NEG=<n>`: one deliberate one-clock violation per rule, which the device must name exactly).

The controller (`rtl/ddr3_ref_ctrl/ddr3_ref_ctrl.sv`) does: reset + initialization (§3.3.1), write leveling against a fly-by clock (the testbench delays CK and the command pins by 3/16 tCK), an MPR read, random BL8 / BC4-on-the-fly traffic with a scoreboard (sequential burst order, DM, auto precharge, page hits and misses, static + dynamic ODT), refresh with ZQCS, precharge and active power down, self refresh with the extra REF. Reads are captured on the device's DQS delayed a quarter clock.
