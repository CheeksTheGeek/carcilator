// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The qdma (QDMA Subsystem for PCI Express, PG302)-shaped queue DMA engines (`docs/design/qdma-shell.md`). Simulator independent:
//! [`dev::Qdma`] is driven through `mmio_read` / `mmio_write` (the register spaces of the PFs and VFs), the user-side methods in
//! `engine.rs` and `run(host, user)`.

pub mod ctx;
pub mod dev;
pub mod driver;
pub mod engine;
pub mod env;

pub use dev::{Qdma, QdmaCfg};
