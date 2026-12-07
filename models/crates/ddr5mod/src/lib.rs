// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! DDR5 module ecosystem: RCD (JESD82-511..516), data buffer, SPD hub / contents, sideband bus, PMIC, thermal sensor, CKD and the module
//! integration. Rule tables with their clause sources: `docs/ref/ddr5mod/rules.md`.

pub mod catalogue;
pub mod ckd;
pub mod db;
pub mod db_tb;
pub mod i3c;
pub mod module;
pub mod mrdimm;
pub mod mutation;
pub mod pmic;
pub mod pmic_tb;
pub mod rcd;
pub mod rule;
pub mod sb;
pub mod spd5;
pub mod spd5118;
pub mod spd_tb;
pub mod ts5111;
