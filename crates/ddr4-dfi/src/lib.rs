// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The DFI layer for DDR4 (docs/ref/dfi): DFI types and timing, the DFI PHY model that turns DFI cycles into DRAM pin events
//! for `crates/ddr4`, the DFI-level fast memory, the DFI protocol checker, and the test benches both paths run under.

pub mod checker;
pub mod dfi;
pub mod fastmem;
#[cfg(feature = "mutation")]
pub mod mutation;
pub mod params;
pub mod phy;
pub mod rules;
pub mod status;
pub mod tb;
pub mod traffic;
pub mod train;

pub use checker::DfiChecker;
pub use dfi::{Cmd, CtlCycle, Data, DfiCfg, DfiTiming, DramCmd, PhaseCtl, PhaseRsp, PhyCycle};
pub use fastmem::DfiMem;
pub use params::DramParams;
pub use train::{TrainCfg, TrainReport, Trainer};
pub use phy::{DfiPhy, Edge, PinDrive};
pub use rules::{RULES, Violation};
