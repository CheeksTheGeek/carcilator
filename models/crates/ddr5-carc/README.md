<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr5-carc

The `ddr5` device model (`docs/design/ddr5.md`) as a Carcilator foreign module, `ddr5_carc::Ddr5Device`: one value per DDR5 component,
COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `ddr5::PinsIn`, `Device::eval(t_ps, &PinsIn)` runs, every
  violation is printed through `io.print` as `DDR5 VIOLATION [<instance>] DDR5 violation [<rule>] ...`, the outputs and output enables are
  packed into `po` / `po1`. Write CRC errors (the device is meant to detect the ones a test injects) are counted apart
  (`DDR5 DEVICE-DETECTED: CRC(error) <n>`) and are not violations. The last instance to finish prints `DDR5 VIOLATIONS: <total>`;
  per-rule counts as `DDR5 RULE-COUNT [<instance>] <rule>: <n>`.
* `src/bin/ddr5_params.rs`: the reference controller's parameter include (resolved nCK timings, RL/WL, geometry, MR0/MR6/MR13 opcodes).
* Shell: `tools/ddr5/gen_shell.py <width> <density> <grade> <bin>` (the JEDEC pins, inout split). Reference controller + testbench:
  `rtl/ddr5_ref_ctrl/`. Build: `tools/ddr5/build.sh`; gate: `tools/ddr5/run_all.sh <scratch dir>`; mutation: `tools/ddr5/mutate.py`.

## Parameters (of the generated component, forwarded to `ddr5_core`)

`WIDTH` 4/8/16, `DENSITY_GB`, `GRADE` (3200..6400), `BIN` (the character code of A/B/C), `TCK_PS` (0 = the grade's tCK(avg) minimum),
`TIME_UNIT_FS` (1000 for a `1ps/1ps` design), `INIT_DIV` (divides tINIT1 / tINIT3 / tINIT4 / tPW_RESET for simulation speed; the shell is
generated with 1000, "defined here"). Plusargs: `+DDR5_STRICT`, `+DDR5_QUIET`, `+DDR5_STATS`.

Not provided (gaps): memory image load/dump, ODT state output, multi-rank shells (one component per testbench).
