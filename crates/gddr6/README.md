<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# gddr6

JESD250D GDDR6 SGRAM device model at the pins (`docs/design/gddr6.md`; data in `docs/ref/gddr6/`). Pure Rust, no simulator.

## API

```rust
let cfg = gddr6::Config::new(gddr6::Density::Gb16, "G16", None)?;   // grades G12..G20 are DEFINED HERE (JESD250D Table 73 gives no numbers)
let mut dev = gddr6::Device::new(cfg);
let out: gddr6::PinsOut = dev.eval(t_ps, &pins);                    // call on every input change (CK, WCK, CA, DQ, ...)
for v in dev.take_violations() { println!("{v}"); }                // named rule + JESD250D citation
```

* `PinsIn` / `PinsOut`: four-state pin groups (`Bits { val, unk }`) per channel; bidirectional pins are the resolved net on input and value + output enable on output.
* `Options`: `check` (Report / Strict / Panic), `uninit`, `wck2dqi_ps` (WCK crossing to the DQ sample point), `wck2ckpin_ps`, `eye` (tDIVW), `temp_c`, `fast_init`.
* Modules: `command` (Table 30 decode / encode), `mr` (MR0-MR15 decode), `exec` (command execution and the spacing checker), `lane` (WCK crossings, phase
  detector, write sampling, read / EDC drive, CA training, info readout), `train` (LDFF / RDTR / WRTR), `crc` (CRC-8), `rules` (the registry), `gen_*` (generated
  from `docs/ref/gddr6` by `tools/gddr6/gen_*.py`).
* Timing contract: one UI = tCK / 8; WCK crossings (and WCK90 crossings in QDR mode) define the data grid; reads, EDC and training outputs are a pure function of
  the evaluation time, so the caller must evaluate at least once per UI while a burst is on the bus.

## Rules

126 named rules (`Rule::ALL`), each with a citation and the origin of its number (`Basis`: Spec / Formula / Defined here / Protocol). `tests/rules.rs` and
`tests/common/neg.rs` cover 101 of them with a negative scenario (one clock, or one picosecond for the pin-level and long-wait rules, past the limit, reported
with exactly that rule) and a positive one at the limit; the other 25 have no checker code and are declared with a precise reason in `declared_unchecked()`
(not observable at the pins, folded into another rule, or register state only). The catalogue gate fails when a rule is neither covered nor declared.

## Tests

`cargo test -p gddr6`: unit tests (CRC, MR decode, command encode / decode round trip), `tests/func.rs` (KATs, EDC / CRC, DBI, masks, QDR, training, CA training,
info readout, x8 / PC straps), `tests/rules.rs` (CHK-GDDR6 rule matrix and the catalogue gate). Mutation: `--features mutation`, `tools/gddr6/mutate.sh`.
