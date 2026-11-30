<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# hbm3

JESD238B.01 HBM3 DRAM channel at the pins (design: `docs/design/hbm3.md`, data: `docs/ref/hbm3`). One `Channel` = one of the up to 16
independent channels of a stack: two pseudo channels, separate row bus R[9:0] and column bus C[7:0] (both latched on both CK edges), WDQS/RDQS,
DQ/DBI/ECC/DPAR/SEV, AERR/DERR, TEMP/CATTRIP.

```rust
let mut ch = hbm3::Channel::new(hbm3::Config::new(64, 628, 16, 8)?);   // 6.4 Gb/s, tCK 628 ps, 16 Gb dies, 8-high
let out = ch.eval(t_ps, &pins_in);                                       // idempotent for equal inputs
for v in ch.take_violations() { println!("{v}"); }                       // named rules with the JESD238B.01 citation
```

* `Channel::eval(t_ps, &PinsIn) -> PinsOut`: the device detects CK and WDQS crossings itself (HD2). Outputs (read DQ/DBI/ECC/SEV/DPAR, RDQS) change at
  WDQS crossings; AERR/DERR/TEMP/CATTRIP are levels.
* `Config::new(rate_x10, tck_ps, die_gb, stack_high)`: speed bin 4.8-8.0 Gb/s (Table 92), tCK a multiple of 4 ps >= the bin's tCK(min), 8/16/24/32 Gb
  dies, 4/8/12/16 high. `Options`: check mode (report / strict), uninitialised cell value, RFM / ARFM levels, ERRTH, ECS steps per refresh,
  temperature trip points, shortened power-up waits, `Vendor` (the Table 93 cells the standard leaves to the datasheet: DEFINED HERE).
* `rules.rs`: the catalogue (98 rules, 2 of them device-detected errors); `Channel::limit_hc(rule)` is the single source of every gap limit
  (in half cycles) and the boundary every CHK test is derived from.
* Backdoor: `memory_mut()` (cells, fault injection for the on-die ECC), `set_mode_register`, `set_temperature_c`, `ecs_log`.
* `mutation` feature (OFF by default): `HBM3_MUTATE=rule:<name>:<+1|-1>` / `lit:<key>:<+1|-1>` offsets one limit of the checker
  (`tools/hbm3/mutate.sh`).

Tests: `tests/kat.rs` (tables), `tests/chk_a.rs` / `chk_b.rs` (every rule negative + at-limit), `tests/catalogue.rs` (gate), `tests/features.rs`,
`tests/scenario.rs`. The pin-level bench is `tests/common/mod.rs`.

## Not modelled (gaps)

Lane repair, self repair, hard/soft repair, MBIST, boundary scan and the IEEE 1500 data registers beyond the listing in `docs/ref/hbm3/ieee1500.md`,
DWORD/AWORD MISR and loopback, DCA/DCM, WOSC, the ECC engine test mode data path, the temperature-compensated self-refresh rate inside self refresh,
RFM execution beyond RAA counting (RFM commands are accepted and reduce the counters), direct access (DA) pins, electrical levels, the microbump map.
