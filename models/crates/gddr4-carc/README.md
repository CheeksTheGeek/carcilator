<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr4-carc

The JEDEC 3.11.5.8 R16.01 GDDR4 SGRAM device model (crate `gddr4`) as a Carcilator foreign module (docs/design/gddr4.md GD1-GD4, GD9).

* `tools/gddr4/gen_shell.py` generates the component shell with the JEDEC pins (one x32 device per density, page option and speed bin).
* `src/bin/gddr4_params.rs` emits the controller parameter include (`gddr4_params.svh`) of a configuration: timings in nCK and ps, geometry, latencies.
* The reference controller and testbench is `rtl/gddr4_ref_ctrl/tb_gddr4.sv`; `tools/gddr4/build.sh` builds it under Carcilator and `tools/gddr4/run_all.sh` is the
  E2E gate (positive runs on nine configurations, mode runs, control runs, init limit runs and one-step negative runs, each caught by exactly its rule).
* `Cargo.toml` is generated from `Cargo.toml.in` by `build.sh` (the path of the Carcilator runtime depends on the Carcilator source tree in use).

Plusargs of the device: `+GDDR4_STRICT`, `+GDDR4_FAST_INIT=<reset_ps>,<cke_ps>`, `+GDDR4_UNINIT=x|zero|<hex>`, `+GDDR4_LOAD=<file>`, `+GDDR4_DUMP=<file>`, `+GDDR4_STATS`,
`+GDDR4_QUIET`, `+GDDR4_TRACE=<from_ps>,<to_ps>`, `+GDDR4_PRINT_PER_RULE=<n>`. Every violation is printed as `GDDR4 VIOLATION [<instance>] <RULE> violated at <t> ps: ...`,
the per-rule counts as `GDDR4 RULE-COUNT [<instance>] <RULE>: <n>` and the total as `GDDR4 VIOLATIONS: <n>`.
