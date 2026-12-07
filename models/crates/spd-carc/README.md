<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# spd-carc

The `spd` models (`crates/spd`, LPDDR5/5X SPD, JESD406-5D) as Carcilator foreign modules. `Cargo.toml` is generated from `Cargo.toml.in` by
`tools/spd/build.sh` / `tools/spd/test.sh` (the crate is not a workspace member; it depends on `spd`, `periph` and `periph-carc`). Both modules
are combinational (no `carc_clock`) in the style of `periph-carc`: evaluated on every input change, a `wake` clock input for the timers, open-drain
I2C lines as `*_lo` pull-low outputs wire-ANDed in the testbench, every output set on every evaluation.

| Module | Rust type | What it is |
|--------|-----------|------------|
| `spd_dev` | `SpdDevice` | the SPD memory on I2C: 1024 bytes in 16 protect blocks (`spd::hub::SpdHub` on `periph::i2c::Eeprom` and the `Target` engine). `KIND` 0 CAMM2 / 1 SOCAMM2 / 2 solder-down reference image |
| `spd_host` | `SpdHost` | a host that reads the image twice (sequentially, then in shuffled 64-byte blocks: a bus scoreboard), judges it with every rule of `spd::check`, probes the write protection of the 16 blocks (`spd::hub::device_check`) and writes / reads back an end-user page |

The reference RTL host is `rtl/spd_ref_host/spd_ref_host.sv` (an I2C controller that streams the CRC-16 in hardware and implements 33 of the
rules in RTL); the testbench is `rtl/spd_ref_host/tb_spd.sv`; the bus checker is periph's `periph_i2c_mon`.

## Plusargs

| Plusarg | Effect |
|---------|--------|
| `+SPD_KIND=<n>` | overrides `KIND` of the device |
| `+SPD_FAULT=<rule id>` | the device holds the image that breaks exactly that rule (`spd::negative`); the host must print `SPD VIOLATION ... <rule id>` and no other rule |
| `+SPD_PROTECT=<mask>` | the block-protect mask (`0x1FF` = blocks 0~8, the delivered default); another mask is a P1 / P2 fault |
| `+SPD_IMAGE=<file>` | the device holds this image (1024 raw bytes, or hex text) |
| `+SPD_DEVFAULT=glitch:<addr>` | a device defect: that byte reads with bit 0 inverted on every second read of it (only the two-pattern read comparison sees it: `SPD E2E FAIL [scoreboard]`) |
| `+SPD_GOLDEN=<hex file>` | (RTL host) the image the host must read, one hex byte per line (`spdtool hex`) |

Run everything: `tools/spd/run_all.sh` (two builds, about 270 runs; the header of the script defines the PASS / FAIL:<ID> / FAILSB outcomes,
a fault run counts only when its own rule ID appears). Unit tests and clippy: `tools/spd/test.sh`.
