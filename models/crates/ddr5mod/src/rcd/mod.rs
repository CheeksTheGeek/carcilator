// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 registering clock driver (JESD82-511..516).

pub mod cw;
pub mod bench;
pub mod generation;
pub mod host;
pub mod model;
pub mod mon;
pub mod rules;
pub mod scen;

pub use generation::Gen;
pub use model::{ChIn, ChOut, Rcd, RcdCfg, RcdFault, RcdIn, RcdOut};
pub use rules::RcdRule;
