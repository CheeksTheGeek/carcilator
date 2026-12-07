// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A MIG-shaped DDR4 memory controller (native application interface and AXI4 slave) that emits DFI, in Rust:
//! docs/ref/mig_ddr4_ports.md for the ports and PG150 behaviour, `crates/ddr4-dfi` for the DFI layer below it.

pub mod app;
pub mod axi;
pub mod bfm;
pub mod ctrl;
pub mod ecc;

pub use app::{AppIn, AppOut};
pub use ctrl::{Controller, MigCfg};
