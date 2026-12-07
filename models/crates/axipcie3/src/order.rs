// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PCIe transaction ordering on the bridge's AXI side (PG194 v3.0 "Transaction Ordering for PCIe"). Pure predicates used by the engine.

use crate::fault::{self, Fault};

/// bresp of an AXI write to a remote PCIe device may be issued once its MemWr TLP is guaranteed to be sent before any later TX transfer.
pub fn may_issue_bresp(memwr_guaranteed_sent: bool) -> bool {
    memwr_guaranteed_sent || fault::current() == Fault::BrespEarly
}

/// The AXI read of a PCIe read of AXI may start when no earlier PCIe write to AXI is waiting for its bresp, unless Relaxed Ordering is set.
pub fn may_start_axi_read(unacked_pcie_writes: usize, relaxed_ordering: bool) -> bool {
    relaxed_ordering || unacked_pcie_writes == 0 || fault::current() == Fault::ReadPassesWrite
}

/// Read completion data may be presented on the AXI read data channel after the bresp of every earlier PCIe write to AXI.
pub fn may_present_completion(unacked_pcie_writes: usize) -> bool {
    unacked_pcie_writes == 0 || fault::current() == Fault::CplPassesWrite
}
