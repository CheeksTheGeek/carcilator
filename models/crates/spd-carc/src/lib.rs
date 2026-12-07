// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `spd` models as Carcilator foreign modules.
//!
//! * [`SpdDevice`] (`spd_dev`): the SPD memory (1024 bytes, block-protected) on an I2C bus, from `spd::hub` on `periph`'s target engine.
//! * [`SpdHost`] (`spd_host`): a host that reads the image over the bus (twice, with different access patterns), judges it with every rule of
//!   `spd::check`, probes the write protection (`spd::hub::device_check`) and checks a write to the end-user area.
//!
//! Both are COMBINATIONAL foreign modules in the style of `periph-carc` (evaluated on every input change, a `wake` input on a free-running
//! clock for the timers, open-drain lines as `*_lo` pull-low outputs that the testbench wire-ANDs, every output set on every evaluation).
//! The I2C bus checker is `periph-carc`'s `I2cMonitor`.
//!
//! Output lines: `SPD VIOLATION [<instance>] <rule id> <Name> byte=<n>: <message>` per finding, `SPD HOST PASS ...` / `SPD HOST FAIL ...`
//! from the host (the testbench prints the final `SPD E2E PASS` / `SPD E2E FAIL`), `SPD DEVICE ...` once from the device.

pub mod device;
pub mod host;

pub use device::SpdDevice;
pub use host::SpdHost;
