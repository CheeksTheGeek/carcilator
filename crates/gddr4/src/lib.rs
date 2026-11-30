// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! JEDEC 3.11.5.8 R16.01 GDDR4 SGRAM device model at the pins (docs/design/gddr4.md). `Device::eval(t_ps, &PinsIn) -> PinsOut` is the
//! whole interface: call it on every input change with the simulation time in ps. Every limit the checker enforces is a named [`Rule`]
//! with its citation and basis (`Spec` / `Formula` / `Defined`: the standard prints almost no AC numbers, see docs/ref/gddr4/README.md).

pub mod command;
pub mod config;
pub mod device;
#[rustfmt::skip]
pub mod generated;
pub mod memory;
pub mod mr;
pub mod mutation;
pub mod pins;
pub mod rules;
pub mod spec;
pub mod timing;

pub use command::{CaFrame, Cmd, Cycle1};
pub use config::{CheckMode, Config, ConfigError, Density, Geometry, Options, Page, Uninit};
pub use device::{BankState, Device};
pub use memory::Addr;
pub use mr::{ModeRegisters, Reg};
pub use pins::{Bits, PinsIn, PinsOut};
pub use rules::{Basis, Class, Rule, Violation, classify_param};
pub use timing::Timings;
