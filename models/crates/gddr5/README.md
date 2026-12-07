<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr5

JESD212C.01 GDDR5 SGRAM device model at the pins (design: `docs/design/gddr5.md`, reference data: `docs/ref/gddr5/`). Pure Rust, no simulator dependency,
four-state pins. `gddr5-carc` wraps it as a Carcilator foreign module.

## API

```rust
let cfg = gddr5::Config::new(Width::X32, /*mf*/ false, Density::Gb4, /*grade*/ 2);
let mut dev = gddr5::Device::new(cfg);
let out: PinsOut = dev.eval(t_ps, &pins_in);   // call on every input change, time never goes backwards
let v = dev.take_violations();                 // Vec<Violation> { rule, t_ps, detail }
```

* `PinsIn` / `PinsOut`: `Bits { val, unk }` per pin group (X/Z = `unk`). The nine multiplexed address pins are one `ad` group
  (`command::FIRST` / `command::SECOND` give the pin order). `PinsOut` carries output enables.
* Commands are sampled at CK_t rising (first address half) and the next CK_c rising (second half). Data are sampled / driven at WCK_t / WCK_c rising
  crossings of the two WCK pairs (UI = tCK / 4), ideal WCK2CK alignment.
* Every check is a named `Rule` (`rules.rs`, 85 rules, each with a citation); every `timing.toml` row names its rule (or `output` / `info`).
* Timings per speed bin G4..G8 and density come from `generated.rs` (written by `tools/gddr5/gen_timing.py` from `docs/ref/gddr5/timing.toml`). The standard
  prints almost no numbers: rows are `spec`, `formula` or `defined` (DEFINED HERE), see `docs/ref/gddr5/README.md`.
* Cargo feature `mutation` (tests only, `tools/gddr5/mutate.sh`) offsets one named limit through `GDDR5_MUTATE`.

## Modelled

x32 / x16 (clamshell, MF mirror, MR15 MRE), bank groups (tCCDL / tRRDL), CK / WCK, ABI, DBI, EDC CRC and hold pattern, address training, WCK2CK training
(phase detector on EDC0 / EDC2, inversion bits, WCK stop), read training (LDFF / RDTR), write training (WRTR), MR0..MR15 including vendor ID and temperature
readout, ODT register state, refresh and per-bank refresh, self refresh, power-down, reset / initialization.

## Not modelled

Analog quantities (impedance, VREF, PLL bandwidth, boundary scan) are register state only; the model has no skew between WCK and DQ (tWCK2DQI = tWCK2DQO = 0).

## Tests

`tests/kat.rs` (tables), `tests/chk.rs` (one negative and one at-limit positive per rule, catalogue gate), `tests/scenario.rs` and `tests/clamshell.rs`
(functional). Run with `cargo test --release -p gddr5`.
