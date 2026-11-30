// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The case tables of chk.rs, one file per area.
pub use crate::common::*;
pub use ddr5::bench::Bench;
pub use ddr5::{Rule, Width};

pub type Cases = Vec<Case>;

pub fn n(b: &Bench, name: &str) -> i64 {
    b.dev.nck(name)
}

pub mod core;
pub mod data;
pub mod dfe;
pub mod ecc;
pub mod init;
pub mod feat;
pub mod mode;
pub mod protocol;
pub mod power;
pub mod ppr;
pub mod mpsm;
pub mod odt;
pub mod refresh;
pub mod rfm;
