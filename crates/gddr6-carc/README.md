<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr6-carc

The `gddr6` device model as a Carcilator foreign module, `gddr6_carc::Gddr6Device`: one value per GDDR6 component (two channels), COMBINATIONAL (no
`carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue (inputs read as four-state planes into `gddr6::PinsIn`, violations printed as `GDDR6 VIOLATION [<instance>] ...`, per-rule counts
  `GDDR6 RULE-COUNT [<instance>] <rule>: <n>`, the last instance prints `GDDR6 VIOLATIONS: <total>`).
* `src/bin/gddr6_params.rs`: the reference controller's parameter include (resolved nCK timings, latencies, MR opcodes).
* Shell: `tools/gddr6/gen_shell.py <density> <grade>` (JEDEC pins of both channels; inout split as DD3; simulation-only `WCK90_*` quarter-phase WCK inputs).
* Reference controller + testbench: `rtl/gddr6_ref_ctrl/tb_gddr6.sv`. Build: `tools/gddr6/build.sh <density> <grade> <out>`; gate: `tools/gddr6/run_all.sh <scratch dir>`.

Parameters of the generated component: `DENSITY_GB`, `GRADE` (G12..G20, defined here), `TCK_PS`, `TIME_UNIT_FS`, `FAST_INIT1_PS` / `FAST_INIT2_PS` (shortened power-up
waits), `WCK2DQI_PS`, `WCK2CKPIN_PS`. Plusargs: `+GDDR6_STRICT`, `+GDDR6_QUIET`, `+GDDR6_UNINIT=x|zero|<hex>`.
