// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! MRDIMM (JESD82-542 / 543 DDR5MRCD02 / 03, JESD82-552 / 553 DDR5MDB02 / 03): the part of the digital behaviour that is specified as
//! configuration limits, validated here; the rest is documented as not modelled (docs/ref/ddr5mod/README.md "MRDIMM").
//!
//! Provided: the operating-mode / fCLOCK matrix of the two MRCD generations (rank mode, mux mode 1N, mux mode 2N; the 543 high-speed
//! column), the module-type check against SPD key byte 3 (MRDIMM = 0111) and the SPD-derived rate. Not modelled, with reasons:
//! * the MRCD's own control words and CA / CS forwarding: the MRCD specs (542 / 543) are derivatives of the RCD02 / RCD03 text (the RCD model
//!   of `crate::rcd` covers that shared behaviour); the multiplexed-rank CA path (mux 2N) needs a two-rank interleaved CA model the specs
//!   describe only as timing diagrams;
//! * the MDB (552 / 553) data path: 2:1 rank multiplexing of the data bits and its strobe timing are defined as analog timing parameters
//!   (tPDM_RD / WR with PS0 / PS1 selects) without a digital state machine beyond the DB01 BCOM command set that `crate::db` implements.

use crate::rules;

rules! { MrRule;
    I1 => ("MRDIMM-I1", "DCK frequency outside the MRCD generation's range for the selected mode (rank mode 2400~3248 MHz; mux mode 1N 3800~6496 MHz (543: also 6600~8120 MHz); mux mode 2N 1900~3248 MHz (543: also 3300~4060 MHz))", "JESD82-542 / 543 Table (Input Timing requirements, fCLOCK)"),
    I2 => ("MRDIMM-I2", "mux mode 2N selected in rank mode (N/A in the table), or the 543-only high-speed column on an MRCD02", "JESD82-542 / 543 Table (fCLOCK: N/A cells)"),
    I3 => ("MRDIMM-I3", "SPD key byte 3 bits 3~0 is not MRDIMM (0111) although an MRCD / MDB is configured", "JESD400-5D 8.1.4 Table 21"),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mrcd {
    R02,
    R03,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Rank1N,
    Mux1N,
    Mux2N,
}

/// fCLOCK ranges (MHz) allowed: the standard column and, on the 543, the high-speed column.
pub fn ranges(g: Mrcd, m: Mode) -> Vec<(i64, i64)> {
    match (g, m) {
        (_, Mode::Rank1N) => vec![(2400, 3248)],
        (Mrcd::R02, Mode::Mux1N) => vec![(3800, 6496)],
        (Mrcd::R03, Mode::Mux1N) => vec![(3800, 6496), (6600, 8120)],
        (Mrcd::R02, Mode::Mux2N) => vec![(1900, 3248)],
        (Mrcd::R03, Mode::Mux2N) => vec![(1900, 3248), (3300, 4060)],
    }
}

/// The rules a configuration breaks (each once). `f_mhz` is the DCK frequency, `high_speed` selects the 543's second column, `spd_type`
/// is key byte 3.
pub fn check(g: Mrcd, m: Mode, f_mhz: i64, high_speed: bool, spd_type: u8) -> Vec<MrRule> {
    let mut v = Vec::new();
    if m == Mode::Rank1N && high_speed || g == Mrcd::R02 && high_speed {
        v.push(MrRule::I2);
    }
    if !ranges(g, m).iter().any(|&(lo, hi)| f_mhz >= lo && f_mhz <= hi) {
        v.push(MrRule::I1);
    }
    if spd_type & 0xf != 7 {
        v.push(MrRule::I3);
    }
    v
}
