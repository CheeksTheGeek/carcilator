<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr4-carc

The `ddr4` device model (`docs/design/ddr4.md`, DD1-DD3, DD8) as a Carcilator foreign module, `ddr4_carc::Ddr4Device`: one value per
DDR4 component, COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change and `io.time()` is the simulation time.

* `src/lib.rs`: the `Foreign` glue. Inputs are read as four-state planes into `ddr4::PinsIn`, `Device::eval(t_ps, &PinsIn)` runs, every
  violation is printed through `io.print` as `DDR4 VIOLATION [<instance>] DDR4 <rule> violated at ...`, the outputs and output
  enables are set with `set_output_planes`. The last instance to finish prints `DDR4 VIOLATIONS: <total>`.
* `src/image.rs`: per-component memory image (`+DDR4_LOAD` / `+DDR4_DUMP`).
* `src/bin/ddr4_params.rs`: the reference controller's parameter include (resolved nCK timings, latencies, MR0-MR6 opcodes).
* Shell: `tools/ddr4/gen_shell.py <width> <density> <grade>` (the JEDEC pins, inout split as DD3). Reference controller + PHY + testbench:
  `rtl/ddr4_ref_ctrl/`. Build: `tools/ddr4/build.sh`; gate: `tools/ddr4/run_all.sh <scratch dir>`.

## Parameters (of the generated component, forwarded to `ddr4_core`)

`WIDTH` 4/8/16, `DENSITY_GB`, `GRADE` (a speed bin as printed in section 10, `DDR4-2400R`), `TCK_PS`, `TIME_UNIT_FS`, `FAST_RESET_PS` /
`FAST_CKE_PS` (shortened power-up waits for simulation, 0 = 200 us / 500 us), `HOT`, `OPTIONAL_BIN`, `DBI_ADDS_TDBI`, `TRFC_OPTION`. The shell
adds `tDQSCK_PS` / `tDQSQ_PS`, `#` delays on the read outputs (DQS and DQ from the clock edge; DQ/DM further from DQS).

## Time unit

`Io::time()` is in the design's global time precision, which the foreign API does not expose. `TIME_UNIT_FS` (default 1000: a `1ps/1ps`
design) states it; the first CK period seen is compared with `TCK_PS` and a mismatch is fatal ("TIME_UNIT_FS ... is not the design's
time precision"). Verified: the same design under `1ns/1fs` reports times 1000x larger.

## Plusargs

`+DDR4_STRICT` (first violation fatal), `+DDR4_FAST_INIT=<reset_ps>,<cke_ps>` (overrides the parameters), `+DDR4_UNINIT=x|zero|<hex>`,
`+DDR4_LOAD=<file>` / `+DDR4_DUMP=<file>` (the instance name is appended as `<file>.<instance>`, or replaces `%m` in the argument),
`+DDR4_STATS` (evaluation counters), `+DDR4_QUIET` (count violations, do not print each; at most 40 per instance are printed anyway).

## Foreign-module facts learned here

* Every output must be set on EVERY evaluation. An output left unset reads X in the generated model (contrary to the "keeps its previous
  value" wording of `foreign.rs`): the first version set only changed outputs and every DQ/DQS/enable stayed X.
* `inout` port connections must be a whole net or a constant part select written `[hi:lo]` (not `+:`) of constants (a `localparam`
  derived from the generate variable is fine); unconnected `inout` ports are refused, so the testbench ties them to dummy nets.
* `Drop` of the instances runs at `$finish` (the summary lines and `+DDR4_DUMP` rely on it).

## E2E-DDR4 (`tools/ddr4/run_all.sh <scratch>`)

`rtl/ddr4_ref_ctrl/`: `ddr4_ref_ctrl.sv` (power-up per 3.3.1, MRS MR3,6,5,4,2,1,0, ZQCL, a 4-entry command queue with per-bank / per-bank-group
ready times, BL8 / BC4 / OTF, auto precharge, refresh, power-down and self-refresh excursions, a scoreboard that compares every read burst
with `!==`), `ddr4_phy.sv` (1N command timing launched on the CK falling edge, DQS generated from CK with the 1 tCK preamble and 0.5 tCK
postamble, DQ centre-aligned through a tCK/4 delayed clock, reads captured on the device's DQS delayed by tCK/4 inside a window opened at RL),
`tb_ddr4.sv` (eight x8 or four x16 components = a 64-bit channel). `tools/ddr4/build.sh <8|16> <grade> <out>` builds one configuration
(about 10 minutes of rustc: the generated model is big; `-G NEG=<n>` selects a deliberate one-clock violation: 1 tRCD, 2 tRP, 3 tRAS,
4 tRRD_L, 5 tCCD_L, 6 tWTR_L, 7 tRFC, 8 tFAW, 9 tWR, 10 tRTP). The timing numbers and MR opcodes of the controller are generated from the
`ddr4` crate's own resolved tables (`ddr4_params`), so a misreading in those tables is shared by the controller; the independent third
party controller (LiteDRAM) is the check against that.

Not covered: write leveling and MPR read training (the device crate has no feature module for either yet, only the rank states), DM/DBI,
CRC, CA parity, ODT, gear-down, 3DS.

Findings: a model rule fixed by this run (SRX extra REF applied to PDE; JESD79-4C 4.27 only requires it before the next SRE); the foreign
output rule above; a PRE/PREA before a pending auto precharge begins is a `STATE` violation in the model (4.23 allows a PRE to a bank that
is already precharging; the controller simply waits).
