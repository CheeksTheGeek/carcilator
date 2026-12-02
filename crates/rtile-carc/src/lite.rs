// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The R-tile's Lite PCIe Configuration Space in TL Bypass mode: `ptile_carc::bp::LiteCfg` at the R-tile's register addresses (guide 683501 Tbl 43 / 44: TLPBYPASS_ERR_EN 0x1314,
//! TLPBYPASS_ERR_STATUS 0x1310; Tbl 45 lists what the application writes back). The parity error status register 0x1319 is the shell's (`core::PAR_STATUS_ADDR`).

pub use ptile_carc::bp::{LiteCfg, ERR_EN, ERR_STATUS};
