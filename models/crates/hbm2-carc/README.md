<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# hbm2-carc

The `hbm2` channel model (`docs/design/hbm2.md`) as a Carcilator foreign module, `hbm2_carc::Hbm2Channel`: one value per HBM2 channel, COMBINATIONAL
(no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes (up to 128 bits) into `hbm2::PinsIn`, `Channel::eval(t_ps, &PinsIn)` runs,
  every violation is printed as `HBM2 VIOLATION [<instance>] HBM2 <rule> violated at ...`, the outputs are set every evaluation (DQ value / unknown /
  output enable; packed words for DM, DBI, PAR, RD, the strobes, AERR, DERR, TEMP, CATTRIP, WSO). The last instance to finish prints
  `HBM2 DEVICE-DETECTED: CA_PARITY <a> DATA_PARITY <b>` and `HBM2 VIOLATIONS: <total>`.
* `src/bin/hbm2_params.rs`: the reference controller's parameter include (every limit in clocks from `Channel::cks()`, latencies, MR opcodes).
* Shell: `tools/hbm2/gen_shell.py <variant> <pcmode> <org idx> <grade x10> <tck_ps>` (the JEDEC pin names; the inout pins are split as in the DDR4
  shell). Reference controller + testbench: `rtl/hbm2_ref_ctrl/`. Build: `tools/hbm2/build.sh <grade x10> <out dir>`; gate: `tools/hbm2/run_all.sh <scratch dir>`;
  mutation: `tools/hbm2/mutate.sh`.

Parameters of the generated channel (forwarded to `hbm2_core`): `VARIANT` (2 HBM2, 1 HBM1), `PCMODE`, `ORG_IDX` (index into `hbm2::ORGS`), `GRADE_X10`,
`TCK_PS` (a multiple of 4 ps), `CHANNEL`, `TIME_UNIT_FS`, `FAST_RESET_PS` / `FAST_TINIT3_PS` (shortened power-up waits, defined here), `OVERRIDES`
(`name=value;...` defined-here timing overrides).

Plusargs: `+HBM2_STRICT`, `+HBM2_QUIET`, `+HBM2_UNINIT=x|zero|<hex byte>`, `+HBM2_STATS`, `+HBM2_TRACE=<from_ps>,<to_ps>`, `+HBM2_FAST_INIT=<reset_ps>,<tinit3_ps>`,
`+HBM2_PRINT_PER_RULE=<n>`. The testbench takes `+NEG=<n>` (one directed one-clock violation, `tools/hbm2/negs.py list`), `+NTXN=<n>`, `+DBG=<cycle>`.
