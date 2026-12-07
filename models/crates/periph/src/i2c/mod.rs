// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! I2C (NXP UM10204 rev 7.0): controller, target, devices, bus checker and a wired-AND bench.

pub mod bench;
pub mod checker;
pub mod controller;
pub mod devices;
pub mod target;
pub mod timing;

pub use bench::{Bench, Dev};
pub use checker::{Checker, Event, Rule};
pub use controller::{Bus, Cmd, Controller, ControllerCfg, Drive, HsParams, Txn, TxnResult};
pub use devices::{Eeprom, RegBlock};
pub use target::{Behavior, Target, TargetCfg};
pub use timing::{Mode, Timing};
