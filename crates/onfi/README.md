<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# onfi

ONFI 5.2 NAND flash target at the pins, with a picosecond-exact timing checker. Data and decisions: `docs/ref/onfi/` (README, `rules.md`,
`history.md`, `mutation-report.md`, `wip/STATE.md`). Pure Rust, simulator independent. Carcilator wrappers: `crates/onfi-carc`.

## API
* `Device::new(Cfg)`; `Device::eval(t_ps, &PinsIn) -> PinsOut` on every input change and at `wake()`. Pins: `we_n` is WE_n (SDR, NV-DDR2/3) or CLK (NV-DDR),
  `re_n` is RE_n or W/R_n; DQ carries four-state values (`dq_x`), the target's access window is X.
* `Checker::new(ChkCfg { iface, mode, host_period, tccs })`; `eval(t, &PinsIn, &PinsOut)`, `take_violations()`, `wake(t)` (deadline rules are judged at
  their deadline: call `eval` at `wake`). It decodes Set Features of address 01h and Reset itself, so it follows interface and timing-mode changes.
* `Timing::new(iface, mode)`: the generated limits in femtoseconds (`min`, `max`, `below_min`, `above_max`), `at_period` for relative limits.
* `Host` / `Sim` (`host.rs`, `host_ddr.rs`): a pin-level host for tests and E2E stimulus; `Knobs` moves exactly one gap of the host by N ps.

## Through the bar
SDR data interface (modes 0..5), the command set of `nand.rs` (reset, Read ID, parameter page with CRC-16, get / set features, status, read, cache read,
change read column, program, multi-plane, cache program, copyback, erase), busy timing (tWB, tFEAT, tRST by operation), 39 rules, `tests/sdr_*.rs`.
NV-DDR2 / NV-DDR3 and NV-DDR are work in progress: `docs/ref/onfi/wip/STATE.md`.

## Tests
`cargo test --release -p onfi` (`tests/sdr_rules.rs` runs every rule in every mode at limit - 1 ps, limit, limit + 1 ps; `tests/sdr_extra.rs`; `tests/tables.rs`;
`tests/catalogue.rs` gates `docs/ref/onfi/rules.md`; `tests/limit_probe.rs` helps the mutation driver). End to end: `tools/onfi/run_all.sh`.

### Shadowed rules (listed per case in `tests/sdr_rules.rs`)
* tAR is always accompanied by tWHR (RE_n cannot fall tAR after ALE without also being inside tWHR of the last address cycle).
