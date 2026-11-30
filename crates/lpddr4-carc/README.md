<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr4-carc

The `lpddr4` device model (`docs/design/lpddr4.md`) as a Carcilator foreign module, `lpddr4_carc::Lpddr4Device`: one value per die (one or two channels),
COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `lpddr4::PinsIn`, `Device::eval(t_ps, &PinsIn)` runs, every violation is printed as
  `LPDDR4 VIOLATION [<instance>] <rule text>`, the outputs and output enables are packed into `po_a/po_b` (value, unknown, enable per DQ/DQS/DMI) and `po2_*`
  (terminations). At the end each rule's count is printed as `LPDDR4 RULE-COUNT [<instance>] <rule>: <n>`, then `LPDDR4 WL-SWEEP-EDGES: <n>` (tWLS/tWLH inside a
  write leveling DQS sweep are not violations) and `LPDDR4 VIOLATIONS: <total>`.
* `src/bin/lpddr4_params.rs`: the reference controller's parameter include (resolved nCK timings, latencies, MR1/MR2 opcodes).
* Shell: `tools/lpddr4/gen_shell.py <density> <rate> [--channels 1|2] [--byte] [--x]` (the JEDEC pins, inout split; extras `TEMP_C` and `ODT_STATE_*`).
  Reference controller + testbench: `rtl/lpddr4_ref_ctrl/`. Build: `tools/lpddr4/build.sh`; gate: `tools/lpddr4/run_all.sh <scratch dir>`.

## Parameters of the generated die

`RATE`, `TCK_PS`, `TIME_UNIT_FS` (the design's time precision in fs; 1000 for a `1ps/1ps` design), `T_INIT1_PS` / `T_INIT3_PS` (shortened power-up waits for
simulation, 0 = 200 us / 2 ms), `BYTE_MODE`, `VARIANT` (0 LPDDR4, 1 LPDDR4X), `tDQSCK_PS` (transport delay of every read output). Plusargs: `+LPDDR4_STRICT`,
`+LPDDR4_QUIET`, `+LPDDR4_UNINIT=x|zero|<hex>`, `+LPDDR4_STATS`.
