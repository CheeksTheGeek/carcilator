<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# spd

LPDDR5 / LPDDR5X serial presence detect contents, from JEDEC **JESD406-5D** (document release 1.3, March 2026). Pure Rust, simulator independent.
Sources, spec errata and every "defined here" choice: `docs/ref/spd/README.md`; field table `docs/ref/spd/fields.md`; rule catalogue
`docs/ref/spd/rules.md`.

| Module | What |
|--------|------|
| `image` | `Spd`: the typed 1024-byte image. Every field of the generated table (`fieldtab.rs`, `tools/spd/gen_fields.py`) is a named member of one section struct (`Base`, `Common`, one of three annexes, `Tail`); `from_bytes` / `to_bytes` are lossless for ANY bytes (reserved codes are kept, rules judge them); derived timings, capacity, CRC sealing |
| `crc` | the section 7 CRC-16 (polynomial 0x1021, bytes 0~509, stored LSB first in 510 / 511) |
| `rules` | `Rule` (52 image rules, IDs `SPD-S*` structure, `K*` key bytes, `D*` SDRAM, `T*` timing, `C*` common, `A*` annexes, `M*` manufacturing), `check`, `negative(rule, kind)`: the image that breaks exactly that rule |
| `part` | `Part` -> sealed image: MTB / FTB rounding (`mtb = ceil(ps / 125)`, `ftb = ps - 125 mtb`), speed presets from the spec's example tables, JEP-106, BCD, height / thickness / capacitance codes, three reference parts (16 GB CAMM2, SOCAMM2, solder-down) |
| `hub` | `SpdHub`: the SPD memory as an I2C `Behavior` on `periph::i2c::Eeprom` with 16 block-protect bits; `DeviceRule` (`SPD-P1`, `SPD-P2`) and `device_check` |
| `mutation` | test-only hooks (feature `mutation`, never default): `tools/spd/mutate.sh` |

```text
cargo run --release --example spdtool -- ref camm2 /tmp/x.bin     # a reference image
cargo run --release --example spdtool -- check /tmp/x.bin         # judge an image
cargo run --release --example spdtool -- neg SPD-S5 camm2 out.bin # the image that breaks exactly SPD-S5
```

Tests (`tools/spd/test.sh` runs them with clippy): `layout` (every bit of the image owned by exactly one row, per module kind; lossless round trip of
every byte value at every position; every bit visible in the decoded model), `rules` (a clean twin and an exact negative per rule and kind, every
reserved bit, every threshold boundary), `kats` (the spec's MTB / FTB examples, JEP-106 / BCD / ASCII examples, byte 6 / 16 / 235 examples, the
Figure 1 capacity, the CRC against an independent implementation and the XMODEM check value), `part` (random parts build clean images that decode
back), `hub` (the device on a `periph` bench), `catalogue` (rules.md and fields.md match the code).
