// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `periph` models as Carcilator foreign modules.
//!
//! Every module here is COMBINATIONAL (no `carc_clock`): Carcilator evaluates it on every input change, `io.time()` is the
//! simulation time, and the model is the time-driven `eval(t, pins)` of the `periph` crate. Models with internal timers (all
//! drivers, clock stretching, UART bit timing) also take a `wake` input that the testbench connects to a free-running clock; it
//! only guarantees an evaluation at least every `WAKE_PS`, so a model runs at most one wake period late, never early.
//!
//! Facts inherited from `ddr4-carc` (docs/ref/carcilator-findings.md 6, 7): every output is set on EVERY evaluation (an unset output
//! reads X); open-drain buses are modelled as `*_lo` pull-low outputs that the testbench wire-ANDs (no tri-state, no `inout`).
//!
//! Output conventions: a line `<PROTO> VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>` per checker violation (at most
//! 40 printed per instance, all counted), `<PROTO> VIOLATIONS: <n>` from the last live monitor at the end of the run, and
//! `<PROTO> E2E PASS ...` / `<PROTO> E2E FAIL: ...` from the scripted drivers.

pub mod common;
pub mod i2c;
pub mod jtag;
pub mod sd;
pub mod spi;
pub mod u16550;
pub mod uart;

pub use i2c::{I2cController, I2cMonitor, I2cTarget};
pub use jtag::{JtagDriver, JtagMonitor, JtagTap};
pub use sd::{SdCard, SdHost, SdMonitor};
pub use spi::{SpiController, SpiFlash, SpiMonitor};
pub use u16550::U16550Host;
pub use uart::{UartLink, UartMonitor};
