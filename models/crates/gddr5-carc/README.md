<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr5-carc

The `gddr5` device model as a Carcilator foreign module, `gddr5_carc::Gddr5Device`: one value per GDDR5 component, COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input
change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue (inputs read as four-state planes into `gddr5::PinsIn`, violations printed as `GDDR5 VIOLATION [<instance>] ...`, per-rule counts
  `GDDR5 RULE-COUNT [<instance>] <rule>: <n>`, the last instance prints `GDDR5 VIOLATIONS: <total>`).
* `src/bin/gddr5_params.rs`: the reference controller's parameter include (resolved nCK timings, latencies, MR opcodes).
* Shell: `tools/gddr5/gen_shell.py <width> <mf> <density idx> <grade idx>` (JEDEC pins; inout DQ / DBI_n / EDC split; the x16 / MF strap is the EDC1 / EDC2 net).
* Reference controller + testbench: `rtl/gddr5_ref_ctrl/tb_gddr5.sv`. Build: `tools/gddr5/build.sh <width> <mf> <density idx> <grade idx> <out>`; gate: `tools/gddr5/run_all.sh <scratch dir>`.

Parameters of the generated component: `WIDTH` (32 / 16), `MF`, `DENS_IDX` (0..4 = 512 Mb .. 8 Gb), `GRADE_IDX` (G4..G8, defined here), `TCK_PS`, `TIME_UNIT_FS`, `FAST_INIT_PS`
(shortened power-up waits), `REQUIRE_TRAINING`. Plusargs: `+GDDR5_STRICT`, `+GDDR5_QUIET`, `+GDDR5_UNINIT=x|zero|<hex>`.
Not a workspace member: `Cargo.toml` is generated from `Cargo.toml.in` by `build.sh` (it names the Carcilator runtime of the carcilator binary in use).
