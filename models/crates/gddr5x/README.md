<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr5x

JESD232A.01 GDDR5X SGRAM device model at the pins (design: `docs/design/gddr5x.md`, reference data: `docs/ref/gddr5x/`). Pure Rust, no simulator dependency,
four-state pins. `gddr5x-carc` wraps it as a Carcilator foreign module.

## API

```rust
let cfg = gddr5x::Config::new(Width::X32, /*mf*/ false, Density::Gb4, /*grade*/ 2);
let mut dev = gddr5x::Device::new(cfg);
let out: PinsOut = dev.eval(t_ps, &pins_in);   // call on every input change, time never goes backwards
let v = dev.take_violations();                 // Vec<Violation> { rule, t_ps, detail }
```

* `PinsIn` / `PinsOut`: `Bits { val, unk }` per pin group (X/Z = `unk`). The nine multiplexed address pins are one `ad` group
  (`command::FIRST` / `command::SECOND` give the pin order). `PinsOut` carries output enables.
* Commands are sampled at CK_t rising (first address half) and the next CK_c rising (second half). Data are sampled / driven at the WCK crossings of the two WCK pairs, ideal WCK2CK alignment: DDR mode UI = tCK / 4 (WCK_t / WCK_c rising),
  QDR mode (MR8 A9) UI = tCK / 8 with the four crossings of a WCK cycle, the quarter-phase ones from the simulation inputs `wck01_q` / `wck23_q` (WCK delayed by tCK / 8). The EDC always runs at tCK / 4.
* Every check is a named `Rule` (`rules.rs`, 97 rules, each with a citation naming the table row and printed page); every `timing.toml` row names its rule (or `output` / `info`).
* Timings per speed bin G4..G8 and density come from `generated.rs` (written by `tools/gddr5x/gen_timing.py` from `docs/ref/gddr5x/timing.toml`). The standard
  prints almost no numbers: rows are `spec`, `formula` or `defined` (DEFINED HERE), see `docs/ref/gddr5x/README.md`.
* Cargo feature `mutation` (tests only, `tools/gddr5x/mutate.sh`) offsets one named limit through `GDDR5X_MUTATE`.

## Modelled

x32 / x16 (clamshell, MF mirror, MR15 MRE), DDR and QDR operating modes, address compatibility mode, bank groups (tCCDL / tRRDL), CK / WCK, ABI, DBI, EDC CRC and hold pattern, address training, WCK2CK training
(phase detector on EDC0 / EDC2, inversion bits, WCK stop), read training (LDFF / RDTR), write training (WRTR), MR0..MR15 including vendor ID and temperature
readout, ODT register state, refresh and per-bank refresh, self refresh, power-down, reset / initialization.

## Not modelled

Analog quantities (impedance, VREF, PLL bandwidth, boundary scan) are register state only; the model has no skew between WCK and DQ (tWCK2DQI = tWCK2DQO = 0).

## Tests

`tests/kat.rs` (tables), `tests/chk.rs` (one negative and one at-limit positive per rule, catalogue gate), `tests/qdr.rs` (QDR mode, CRC step 1 against Figure 12, masks against Tables 25 / 26, address compatibility), `tests/cites.rs` (citation gate), `tests/scenario.rs` and `tests/clamshell.rs`
(functional). Run with `cargo test --release -p gddr5x`.
