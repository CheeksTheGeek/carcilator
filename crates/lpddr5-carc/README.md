<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# lpddr5-carc

The `lpddr5` device model (`docs/design/lpddr5.md`) as a Carcilator foreign module, `lpddr5_carc::Lpddr5Device`: one value per LPDDR5 / LPDDR5X component,
COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue (inputs read as four-state planes into `lpddr5::PinsIn`, outputs packed into the 64-bit port `po`). Every violation is printed as
  `LPDDR5 VIOLATION [<instance>] LPDDR5 <rule> violated at ...`; the last instance prints `LPDDR5 DEVICE-DETECTED: ECC-SBE <n> ECC-DBE <m>` and `LPDDR5 VIOLATIONS: <total>`.
* `src/bin/lpddr5_params.rs`: the reference controller's parameter include (timings in nCK, latencies, MR opcodes, the link ECC matrices) for two operating points.
* Shell: `tools/lpddr5/gen_shell.py <width> <density> <L5|L5X> <grade>` (JEDEC pins; inout pins split: `assign DQ = oe ? v : 'z`, read skew `tRDQ_PS` as a transport delay).
  Controller + testbench: `rtl/lpddr5_ref_ctrl/tb_lpddr5.sv`. Build: `tools/lpddr5/build.sh`; gate: `tools/lpddr5/run_all.sh <scratch dir>`.

Parameters: `WIDTH` 8 / 16, `DENSITY_GB`, `KIND` (0 LPDDR5, 1 LPDDR5X), `GRADE_MBPS`, `TCK_PS` (the slowest clock of the run), `TIME_UNIT_FS`, `INIT_DIV` (divides the long
initialization waits and the deep sleep minimum: simulation only), `RFM_IMT` / `RFM_MULT` (MR27). Plusargs: `+LPDDR5_STRICT`, `+LPDDR5_QUIET`, `+LPDDR5_UNINIT=x|zero|<hex>`,
`+LPDDR5_STATS`, `+LPDDR5_TRACE=<from_ps>,<to_ps>`.

Foreign-module facts learned in the DDR4 build apply unchanged: every output is set on every evaluation; the shell delays enable and value with non-blocking assignments, never
`assign #d`; Carcilator's front end is Verilator, so a delay expression in a non-blocking assignment cannot use an automatic variable.
