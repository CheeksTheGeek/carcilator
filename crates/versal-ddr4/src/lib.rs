// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Versal Soft DDR4 Memory Controller shell (PG353 v1.0, 2025-06-25) on top of the MIG-shaped controller of `ddr4-mig`:
//!  * the AXI4 slave of Table 32 ("Only INCR/WRAP supported"; an unsupported awburst / arburst "defaults to an INCR burst type"),
//!  * ECC with fault injection (Chapter 5, "Fault Injection": XOR after the encoding, first data beat of the next write only) and
//!    SLVERR on uncorrectable read errors,
//!  * the AXI4-Lite control port of Table 34 with the ECC register file of `versal-ddr4-ecc`, wired to the controller's `ecc_single` /
//!    `ecc_multiple` / `ecc_err_addr` and `correct_en`.
//!
//! Rules `V4-*` (this crate) and `V4-ECC-*` (the register file) are listed in `docs/ref/memshell/versal-ddr4-rules.md`.

pub mod bench;
pub mod chk;
pub mod core;
pub mod fault;
pub mod rules;
pub mod scenario;

pub use crate::core::{LiteIn, LiteOut, VersalCfg, VersalCore};
pub use fault::Fault;
pub use rules::Rule;
