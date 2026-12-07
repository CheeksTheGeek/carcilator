<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# hbm3-carc

The `hbm3` channel model (`docs/design/hbm3.md`) as a Carcilator foreign module, `hbm3_carc::Hbm3Channel`: one value per HBM3 channel, COMBINATIONAL
(no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `hbm3::PinsIn`, `Channel::eval(t_ps, &PinsIn)` runs, every violation is
  printed as `HBM3 VIOLATION [<instance>] HBM3 <rule> violated at ...`, the outputs are set every evaluation (value, unknown, output enable of DQ; a
  packed `misc` word for DBI, ECC, SEV, DPAR, RDQS, AERR, DERR, TEMP, CATTRIP). The last instance to finish prints `HBM3 DEVICE-DETECTED: CA_PARITY <a>
  DATA_PARITY <b>` (errors the DRAM is meant to detect) and `HBM3 VIOLATIONS: <total>`.
* `src/bin/hbm3_params.rs`: the reference controller's parameter include (every limit in half cycles from `Channel::limit_hc`, latencies, MR opcodes).
* Shell: `tools/hbm3/gen_shell.py <rate x10> <tck_ps> <die Gb> <stack high>` (the JEDEC pin names; the inout pins are split as in the DDR4 shell). Reference
  controller + testbench: `rtl/hbm3_ref_ctrl/`. Build: `tools/hbm3/build.sh <rate x10> <out dir>`; gate: `tools/hbm3/run_all.sh <scratch dir>`.

## Parameters of the generated channel (forwarded to `hbm3_core`)

`RATE_X10` (48 .. 80), `TCK_PS`, `DIE_GB`, `STACK_HIGH`, `CHANNEL`, `TIME_UNIT_FS` (the design's time precision, default 1000 = 1 ps; the first CK period
is compared with `TCK_PS`), `FAST_RESET_PS` / `FAST_TINIT3_PS` (shortened power-up waits for simulation, DEFINED HERE; 0 = the Table 7 values), `RFM`, `ARFM`, `ERR_TH`.

## Plusargs

`+HBM3_STRICT` (first violation fatal), `+HBM3_QUIET`, `+HBM3_UNINIT=x|zero|<hex>`, `+HBM3_STATS`, `+HBM3_TRACE=<from_ps>,<to_ps>` (every report with its time), `+HBM3_FAST_INIT=<reset_ps>,<tinit3_ps>`,
`+HBM3_PRINT_PER_RULE=<n>`. The reference testbench takes `+NEG=<n>` (one deliberate one-clock violation, `tools/hbm3/run_all.sh`).

## Facts learned here

* A foreign module's outputs must be set on every evaluation; the shell turns value / unknown / output enable into `1'bx` / `1'bz`.
* The testbench initialises its pins in an `initial` block, so the first evaluation at time 0 sees X on RESET_n: the model ignores X on RESET_n until the first known level.
* The reference controller runs on a UI tick (tCK/4); command / address pins change one tick before the edge (tIS = 157 ps at 6.4 Gb/s), write DQ changes UI/2 before the WDQS edge.
