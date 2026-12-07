<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr1-carc

The `lpddr1` device model (`docs/design/lpddr1.md`) as a Carcilator foreign module, `lpddr1_carc::Lpddr1Device`: one value per component (x16 or x32),
COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `lpddr1::PinsIn`, `Device::eval(t_ps, &PinsIn)` runs, every violation is printed as
  `LPDDR1 VIOLATION [<instance>] <rule text>`, the outputs and output enables are packed into `po_dq` (DQ value and unknown) and `po_oe` (DQ enable, DQS value,
  unknown and enable, TQ). At the end each rule's count is printed as `LPDDR1 RULE-COUNT [<instance>] <rule>: <n>`, then `LPDDR1 VIOLATIONS: <total>`.
  `config_from` builds the `lpddr1::Config` from the foreign parameters (shared with the parameter generator).
* `src/bin/lpddr1_params.rs`: the reference controller's parameter include (resolved limits in ps and clocks, geometry, legal CAS latencies, optional features).
* Shell: `tools/lpddr1/gen_shell.py <width> <density Mb> <grade> [--bin 3-3-3|3-4-4] [--tck PS] [--org-b]` (the JEDEC pins, inout split, `TEMP_C` simulation input).
  Reference controller + testbench: `rtl/lpddr1_ref_ctrl/`. Build: `tools/lpddr1/build.sh`; gate: `tools/lpddr1/run_all.sh <scratch dir>`.

## Parameters of the generated component

`TCK_PS`, `TIME_UNIT_FS` (the design's time precision in fs; 1000 for a `1ps/1ps` design), `INIT_WAIT_PS` (the 200 us power-up wait, 0 = 200 us), `tDQSCK_PS`
(transport delay of every read output; the model ignores the delayed reflection of its own outputs), `FEATURES` (bit mask of the optional features the part has,
`lpddr1_carc::FEATURE_BITS`), `SLOW_SLEW`, `IO_1V2` (JESD209A-1 drive-strength codes), `SRR_MFR`, `SRR_REV`. Plusargs: `+LPDDR1_STRICT`, `+LPDDR1_QUIET`,
`+LPDDR1_UNINIT=x|zero|<hex>`, `+LPDDR1_STATS`.
