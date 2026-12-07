// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The `sdx` models as Carcilator foreign modules: [`bus::SdxHost`] (a host program of `sdx::scen` / `sdx::sdio_scen` / ... run on a
//! thread against the pin-level host engine), [`bus::SdxCard`] (the card model of the scenario), [`bus::SdxMon`] (the rule checker of the
//! scenario) on the SD bus pins; [`sxm`] for the SD Express sideband; [`spim`] for SDIO in SPI mode (bit level SPI pins).
//!
//! Every module is combinational (no `carc_clock`); the testbench connects a `wake` clock (an evaluation at least every `WAKE_PS`).
//! Output conventions as in `periph-carc`: `<PROTO> VIOLATION [<instance>] <rule id> <Name> t=<ps> ps: <message>`,
//! `SDX VIOLATIONS: <n>` from the last live monitor, `SDX E2E PASS ...` / `SDX E2E FAIL ...` from the host.
//! Scenario selection: `+SDX_SC=<name>`, `+SDX_FAULT=<name>`, `+SDX_REV=<revision>`.

pub mod bus;
pub mod common;
pub mod hcm;
pub mod nbdd;
pub mod spim;
pub mod sxm;
pub mod uhsm;

pub use bus::{SdxCard, SdxHost, SdxMon};
pub use hcm::SdhciSys;
pub use nbdd::NbddBridge;
pub use spim::{SpiCardM, SpiHostM, SpiMonM};
pub use sxm::{SxCardM, SxHostM, SxMonM};
pub use uhsm::{UhsDevM, UhsHostM, UhsMonM};
