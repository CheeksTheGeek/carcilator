// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma (QDMA Subsystem for PCI Express, PG302)-shaped queue DMA subsystem (`docs/design/qdma-shell.md`).
//! * [`dev::Qdma`]: the engines, simulator independent, driven through `mmio_read` / `mmio_write` (the register spaces of the PFs and
//!   VFs), the user-side methods in `engine.rs` and `run(host, user)`; transaction level, an access completes within the call.
//! * `sched` / `jobs`: the engines as concurrent cooperative jobs (one per queue and direction, one per C2H packet) with an ordered
//!   outbox of effects and requests, so host reads and AXI accesses take as many cycles as the wires need and queues overlap.
//! * [`shell::QdmaDev`]: the shell on the endpoint core's CQ/CC/RQ/RC interfaces and the user ports (`UserIn` / `UserOut`).
//! * `core` (below): the Carcilator foreign module `qdma_carc::QdmaCore` with the Vivado port names.

pub mod axi;
pub mod cfg;
pub mod ctx;
pub mod dev;
pub mod driver;
pub mod engine;
pub mod env;
pub mod foreign;
pub mod jobs;
pub mod oss_open_nic;
pub mod ports;
pub mod programs;
pub mod programs_sriov;
pub mod req;
pub mod sched;
pub mod shell;

pub use dev::{Qdma, QdmaCfg};
pub use foreign::QdmaCore;
