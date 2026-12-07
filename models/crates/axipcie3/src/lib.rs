// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! AXI Bridge for PCI Express Gen3 (PG194 v3.0, `axi_pcie3`) behaviour as pure Rust: the rule catalogue (`rules`), the register file
//! (`regs`), address translation (`xlate`), responses to abnormal conditions and link down (`resp`), PCIe ordering (`order`), the
//! PCIe -> AXI planner (`master`), the interrupt handshakes (`msi`), reset / clock behaviour (`shell`), the port monitor (`chk`),
//! fault injection (`fault`) and the conformance suite that proves each rule is caught by exactly its own fault (`conformance`).
//! `crates/xdma-carc` (the engine on the PCIe core) and `crates/axipcie3-carc` (the Carcilator foreign module) use these functions.

pub mod chk;
pub mod conformance;
pub mod fault;
pub mod master;
pub mod msi;
pub mod order;
pub mod regs;
pub mod resp;
pub mod rules;
pub mod shell;
pub mod xlate;
