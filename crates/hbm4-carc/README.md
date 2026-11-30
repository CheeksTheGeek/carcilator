<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# hbm4-carc

The `hbm4` channel model (`docs/design/hbm4.md`) as a Carcilator foreign module, `hbm4_carc::Hbm4Device`: one value per HBM4 channel (two pseudo channels),
COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time (the designs use `timescale 1fs/1fs`).

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `hbm4::PinsIn`, `Device::eval(t_fs, &PinsIn)` runs, every violation is printed
  as `HBM4 VIOLATION [<instance>] HBM4 <rule> violated at ...`, the outputs are set every evaluation. The last instance to finish prints `HBM4 RULE-COUNT`
  lines, `HBM4 DEVICE-DETECTED: CAPAR(error) <a> DQPAR(error) <b> ECC(CE) <c> ECC(UE) <d>` (errors the DRAM is meant to detect) and `HBM4 VIOLATIONS: <total>`.
* `src/bin/hbm4_params.rs`: the reference controller's parameter include (`hbm4_params.svh`): every limit in half cycles from `hbm4::Timings`, latencies, MR opcodes.
* Shell: `tools/hbm4/gen_shell.py <density Gb> <height> <rate> [--sphbm4]` (the JEDEC pin names; the inout pins are split as in the DDR4 shell).
  Reference controller + testbench: `rtl/hbm4_ref_ctrl/`. Build one model: `tools/hbm4/build.sh <die Gb> <height> <rate> <out dir>`; gate: `tools/hbm4/run_all.sh <scratch dir>`.

## Parameters of the generated channel (forwarded to `hbm4_core`)

`DIE_GB` (24 / 32), `HEIGHT` (4 / 8 / 12 / 16), `RATE_MBPS`, `TCK_FS`, `TIME_UNIT_FS`, `FAST_RESET_FS` / `FAST_INIT3_FS` (shortened power-up waits for simulation,
DEFINED HERE; 0 = the Table 7 values), `SPHBM4` (1: the HBI channel of JESD330-4, no DBI / DPAR pins), `WDQS2DQ_I_PS`, `ERRTH`.

## Plusargs

`+HBM4_STRICT` (first violation fatal), `+HBM4_QUIET`, `+HBM4_UNINIT=x|zero|<hex16>`, `+HBM4_STATS`, `+HBM4_FAST_INIT=<reset_fs>,<init3_fs>`, `+HBM4_PRINT_PER_RULE=<n>`.
The reference testbench takes `+NTXN=<n>` and `+NEG=<id>` (one deliberate one-clock violation of exactly one controller rule; an id the controller does not
define is rejected with `HBM4: FAIL (unknown NEG id ...)`, `tools/hbm4/run_all.sh` checks that).

## Facts learned here

* A foreign module's outputs must be set on every evaluation; the shell turns value / unknown / output enable into `1'bx` / `1'bz`.
* The reference controller drives WDQS around a read as well as a write (the strobe is the read timing source, §6.3.3.2), so a controller that forgets it gets
  `tWPRE2` / `tWPST2` and stale read data.
* A negative run that violates a data-bus spacing (tCCDS) also corrupts the data it reads back: its `HBM4: FAIL` line is expected, the gate checks the set of
  rules the device reported and that the deliberate shift was applied (`neg-applied > 0`).
