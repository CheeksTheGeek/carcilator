// SPDX-License-Identifier: GPL-3.0-or-later
//! PCIe Gen8 (256 GT/s PAM4) engine constants. Everything here is NEW (no C counterpart, no PCI-SIG specification on the
//! build machine): `consts.rs` mirrors the C headers, so the Gen8 constants live here, like `tl.rs`. Every value is
//! documented, with its reasoning, in `docs/design/pcie-gen8.md`; the numbers are the model's own definitions.

/// `TS_DATA_RATE_GEN8`: the TS data-rate identifier (Symbol 4, low 6 bits) of 256 GT/s. Defined here: bit 0 (Flit Mode
/// Supported, `MODTS_RATE_FLIT_MODE_SUP`) set as for Gen6 (0x2F) and Gen7 (0x3F), the only unused 6-bit value that has it and
/// keeps the Gen6+ "speed vector 2.5/5/16/32 present" bits 1,2,4,5 (0b110111). Decodes as Gen1 on an engine without Gen8.
pub const TS_DATA_RATE_GEN8: i32 = 0x37;

/// `CONFIG_DATA_RATE_GEN8` (`configure_pcie` selector): the target 256 GT/s rate. 202 is the next free value after the
/// transaction-layer constants (`tl.rs`: 200, 201); the C range (consts.rs) ends at 99.
pub const CONFIG_DATA_RATE_GEN8: i32 = 202;

/// `PCIE_GEN8`: the canonical generation number.
pub const PCIE_GEN8: i32 = 8;

/// Gen8 line rate, GT/s.
pub const GEN8_GT_PER_S: f64 = 256.0;
