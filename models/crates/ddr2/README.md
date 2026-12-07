<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr2

JESD79-2F (November 2009) DDR2 SDRAM device model at the pins; design in `docs/design/ddr2.md`, data in `docs/ref/ddr2/`. Built like `ddr3` (same structure, no code shared).

## API
`Device::new(Config)`; `Device::eval(t_ps, &PinsIn) -> PinsOut` on every input change (idempotent per (t, pins); the bidirectional DQ / DQS pins are the resolved nets). `violations()`, `take_violations()`, `fatal()` (CheckMode), `timings()` (pristine), `latency()`,
`mode_registers()`, `memory()` / `memory_mut()` (backdoor), `init_complete()`, `bank_state()`, `rank_state()`, `odt_on()`. `Config::new(width, density, "DDR2-800E", tck_ps)`.

## Rules
`rules.rs`: every check is a named `Rule` with its JESD79-2F citation. `Owner::Core` rules are checked on the controller's pins (`tests/chk.rs`: a negative test one nCK / ps inside the limit that reports exactly that rule plus its listed shadow rules, an at-limit positive that reports
nothing, and the catalogue gate `chk_covers_every_core_rule`), `Owner::Produced` rules (tAOND, tAOFD, tAON, tAOF, tAONPD, tAOFPD, tOIT, tRPRE, tRPST) are device outputs produced inside their printed windows (`tests/feat.rs`).

### Shadowed rules (listed per case in `tests/chk.rs`)
* tRC always fires with tRP (nRC = nRAS + nRP in every bin: `trc_equals_tras_plus_trp_for_every_bin_and_clock`).
* tRTW (a write inside the read data) also reports tWPRE because the device drives DQS during the write preamble.
* tXSRD (READ inside 200 clocks of a self-refresh exit) also reports tDLLK.
* tCH(abs) / tCL(abs) fire together (the pulses add up to the period), and at DDR2-667/800 tCK(abs) cannot be violated without them (`tests/edge.rs`).

## Gaps (not modelled)
* tIS / tIH / tDS / tDH use the base value at the reference slew rate (Tables 44-48 and tVAC cannot be checked on a digital pin).
* The frequency change during precharge power down (§3.13) and spread-spectrum clocking (§3.14) are not checked; the model keeps the configured tCK.
* The OCD adjust burst code (Table 9) is not decoded: adjust mode only needs BL = 4 and the exit.
