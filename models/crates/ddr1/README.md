<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# ddr1

JESD79F (DDR SDRAM) device model at the pins; design in `docs/design/ddr1.md`, data in `docs/ref/ddr1/`. Built like `ddr3` (same structure, no code shared).

## API
`Device::new(Config)`; `Device::eval(t_ps, &PinsIn) -> PinsOut` on every input change. `violations()`, `take_violations()`, `fatal()`, `timings()` (pristine), `latency()` (CL in half clocks), `mode_registers()`, `memory()` / `memory_mut()`, `init_complete()`, `bank_state()`, `rank_state()`.
`Config::new(width, density, "DDR400B", tck_ps)`.

## Rules
`rules.rs`: every check is a named `Rule` with its JESD79F citation. `Owner::Core` rules are checked on the controller's pins (`tests/chk.rs`: negative one step inside the limit, at-limit positive, catalogue gate `chk_covers_every_core_rule`); `tRPRE` / `tRPST` are produced inside their windows (`tests/feat.rs`).

### Shadowed rules (listed per case in `tests/chk.rs`)
* tRC always fires with tRP at the CHK clock (nRC = nRAS + nRP).
* tRTW (a WRITE inside the read data) also reports tWPRES and tWPRE (the controller drives DQS while the device does).
* tWPRE (0.25 tCK) is implied by tWPRES (DQS low from the command edge) and tDQSS (first edge at least 0.72 tCK later): it fires only together with tWPRES, and no legal waveform sits within 1 ps of it.
* tXP is one clock: the earlier edge is the command itself, there is no negative test (`POSITIVE_ONLY`).

## Gaps (not modelled)
* A write burst truncated by a PRECHARGE or a READ with the remainder masked by DM (Figures 25-30) is reported as a tWR / tWTR violation.
* QFC#, the optional CL 1.5, the weak driver strength (recorded only) and the slew-rate derating of tIS / tIH / tDS / tDH.
