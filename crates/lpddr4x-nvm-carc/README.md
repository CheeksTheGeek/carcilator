<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr4x-nvm-carc

The `lpddr4x-nvm` device model (`docs/design/lpddr4x-nvm.md`) as a Carcilator foreign module, `lpddr4x_nvm_carc::NvmDevice`: one value per die,
COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `lpddr4x_nvm::PinsIn`, `Device::eval(t_ps, &PinsIn)` runs, every violation is printed as
  `LPDDR4X-NVM VIOLATION [<instance>] <rule text>`, the outputs and output enables are packed into `po0` (DQ, DQS, ECCO) and `po1` (SPI_DQ, INT_n, terminations).
  At the end each rule's count is printed as `LPDDR4X-NVM RULE-COUNT [<instance>] <rule id>: <n>`, then `LPDDR4X-NVM VIOLATIONS: <total>`.
* `src/bin/lpddr4x_nvm_params.rs`: the reference controller's parameter include (resolved timings, latencies, geometry, and the command encoder generated from the model's truth table).
* Shell: `tools/lpddr4x-nvm/gen_shell.py <proto> <bl> <density Mbit> <rate>` (the JESD326-4A pins, inout split with the read skew `tDQSCK_PS` and the SPI `tOV_PS` as
  transport delays; extra `TEMP_C`). Reference controller + SPI master + testbench: `rtl/lpddr4x_nvm_ref_ctrl/`. Build: `tools/lpddr4x-nvm/build.sh`; gate: `tools/lpddr4x-nvm/run_all.sh <scratch dir>`.

## Parameters of the generated die

`PROTO` (0 Legacy, 1 Modified, 2 Modified + PRE-ACTIVATE, 3 NVR), `BL` (0 BL16, 1 BL32), `DENSITY_MB`, `RATE`, `TCK_PS`, `MSV_TRCD_NS`, `MSV_TRC_NS`, `MSV_TSPR_US`,
`TIME_UNIT_FS` (1000 for a `1ps/1ps` design), `tDQSCK_PS`, `tOV_PS`. Plusargs: `+NVM_STRICT`, `+NVM_QUIET`, `+NVM_UNINIT=x|zero|ones|<hex byte>`, `+NVM_STATS`.
