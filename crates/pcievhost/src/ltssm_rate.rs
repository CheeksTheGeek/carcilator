// SPDX-License-Identifier: GPL-3.0-or-later
//! C: ltssm_rate.h (header-only C). Port: group A3 (PORTING.md).
//!
//! Pure helpers for the Gen3+ LTSSM rate path: the TS data-rate identifier symbol, rate negotiation (the slower of two
//! ends), and the pack/unpack of the Recovery.Equalization TS payload into the TS symbol positions.
//!
//! Also hosts the `pci_express.h` generation enumeration and its two wire-encoding maps (`GenToTsRate`/`TsRateToGen`) and the
//! `TS_RATE_ID`/`IS_GEN*_PLUS` macros, which this header and `gen6_nego`/`skp_sched` all depend on.
//!
//! EQ TS payload symbol layout: a TS1/TS2 is 16 symbols. Symbols 0-5 carry COM / link / lane / N_FTS / data-rate / control.
//! For a non-EQ TS, symbols 6-15 all repeat the TS identifier. For a Gen3+ Recovery.Equalization TS the identifier stays in
//! symbol 6 (so RX TS recognition is unchanged) and the EQ payload overlays symbols 7-13, leaving 14-15 as the identifier.
//! The layout is a documented self-consistent one (one field per symbol, trivially round-trippable), not spec-pinned.

use crate::consts;

// ---- pci_express.h helpers --------------------------------------------------------------------------------------------

/// `TS_DATA_RATE_GEN1` (2.5 GT/s wire encoding).
pub const TS_DATA_RATE_GEN1: i32 = consts::TS_DATA_RATE_GEN1 as i32;
/// `TS_DATA_RATE_GEN2` (5.0 GT/s).
pub const TS_DATA_RATE_GEN2: i32 = consts::TS_DATA_RATE_GEN2 as i32;
/// `TS_DATA_RATE_GEN3` (8.0 GT/s).
pub const TS_DATA_RATE_GEN3: i32 = consts::TS_DATA_RATE_GEN3 as i32;
/// `TS_DATA_RATE_GEN4` (16.0 GT/s).
pub const TS_DATA_RATE_GEN4: i32 = consts::TS_DATA_RATE_GEN4 as i32;
/// `TS_DATA_RATE_GEN5` (32.0 GT/s).
pub const TS_DATA_RATE_GEN5: i32 = consts::TS_DATA_RATE_GEN5 as i32;
/// `TS_DATA_RATE_GEN6` (64.0 GT/s).
pub const TS_DATA_RATE_GEN6: i32 = consts::TS_DATA_RATE_GEN6 as i32;
/// `TS_DATA_RATE_GEN7` (beyond spec 6.0).
pub const TS_DATA_RATE_GEN7: i32 = consts::TS_DATA_RATE_GEN7 as i32;
/// `TS_DATA_RATE_GEN8` (256 GT/s; defined by this model, see gen8.rs).
pub const TS_DATA_RATE_GEN8: i32 = crate::gen8::TS_DATA_RATE_GEN8;
/// `TS_DATA_RATE_MASK`.
pub const TS_DATA_RATE_MASK: i32 = consts::TS_DATA_RATE_MASK as i32;
/// `TS_DATA_RATE_CHANGE_AUTO`.
pub const TS_DATA_RATE_CHANGE_AUTO: i32 = consts::TS_DATA_RATE_CHANGE_AUTO as i32;
/// `TS_DATA_RATE_CHANGE_SPEED`.
pub const TS_DATA_RATE_CHANGE_SPEED: i32 = consts::TS_DATA_RATE_CHANGE_SPEED as i32;

/// `TS_RATE_ID(g)`: the rate-identifier bits of a TS data-rate symbol.
pub const fn ts_rate_id(g: i32) -> i32 {
    g & TS_DATA_RATE_MASK
}

/// `IS_GEN6_PLUS(g)`: does a TS data rate select Gen6 or faster (flit-mode rates)?
pub const fn is_gen6_plus(g: i32) -> bool {
    ts_rate_id(g) == TS_DATA_RATE_GEN6 || ts_rate_id(g) == TS_DATA_RATE_GEN7 || ts_rate_id(g) == TS_DATA_RATE_GEN8
}

/// `PcieGen_t`: the canonical internal PCIe generation (ordered by speed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(i32)]
pub enum PcieGen {
    /// `PCIE_GEN1`.
    Gen1 = 1,
    /// `PCIE_GEN2`.
    Gen2,
    /// `PCIE_GEN3`.
    Gen3,
    /// `PCIE_GEN4`.
    Gen4,
    /// `PCIE_GEN5`.
    Gen5,
    /// `PCIE_GEN6`.
    Gen6,
    /// `PCIE_GEN7`.
    Gen7,
    /// `PCIE_GEN8` (256 GT/s; defined by this model).
    Gen8,
}

// C: pci_express.h:GenToTsRate
/// Map a canonical generation to its TS wire data-rate encoding.
pub const fn gen_to_ts_rate(g: PcieGen) -> i32 {
    match g {
        PcieGen::Gen1 => TS_DATA_RATE_GEN1,
        PcieGen::Gen2 => TS_DATA_RATE_GEN2,
        PcieGen::Gen3 => TS_DATA_RATE_GEN3,
        PcieGen::Gen4 => TS_DATA_RATE_GEN4,
        PcieGen::Gen5 => TS_DATA_RATE_GEN5,
        PcieGen::Gen6 => TS_DATA_RATE_GEN6,
        PcieGen::Gen7 => TS_DATA_RATE_GEN7,
        PcieGen::Gen8 => TS_DATA_RATE_GEN8,
    }
}

// C: pci_express.h:TsRateToGen
/// Map a TS wire data-rate encoding (change-auto/change-speed flag bits masked off) back to a generation; unknown encodings
/// map to Gen1.
pub const fn ts_rate_to_gen(rate: i32) -> PcieGen {
    match rate & TS_DATA_RATE_MASK {
        TS_DATA_RATE_GEN1 => PcieGen::Gen1,
        TS_DATA_RATE_GEN2 => PcieGen::Gen2,
        TS_DATA_RATE_GEN3 => PcieGen::Gen3,
        TS_DATA_RATE_GEN4 => PcieGen::Gen4,
        TS_DATA_RATE_GEN5 => PcieGen::Gen5,
        TS_DATA_RATE_GEN6 => PcieGen::Gen6,
        TS_DATA_RATE_GEN7 => PcieGen::Gen7,
        TS_DATA_RATE_GEN8 => PcieGen::Gen8,
        _ => PcieGen::Gen1,
    }
}

/// Display name of a generation ("Gen1".."Gen8").
pub const fn pcie_gen_name(g: PcieGen) -> &'static str {
    match g {
        PcieGen::Gen1 => "Gen1",
        PcieGen::Gen2 => "Gen2",
        PcieGen::Gen3 => "Gen3",
        PcieGen::Gen4 => "Gen4",
        PcieGen::Gen5 => "Gen5",
        PcieGen::Gen6 => "Gen6",
        PcieGen::Gen7 => "Gen7",
        PcieGen::Gen8 => "Gen8",
    }
}

/// Line rate of a generation as text ("2.5 GT/s" .. "256 GT/s").
pub const fn pcie_gen_rate_str(g: PcieGen) -> &'static str {
    match g {
        PcieGen::Gen1 => "2.5 GT/s",
        PcieGen::Gen2 => "5 GT/s",
        PcieGen::Gen3 => "8 GT/s",
        PcieGen::Gen4 => "16 GT/s",
        PcieGen::Gen5 => "32 GT/s",
        PcieGen::Gen6 => "64 GT/s",
        PcieGen::Gen7 => "128 GT/s",
        PcieGen::Gen8 => "256 GT/s",
    }
}

// ---- EQ TS payload layout ---------------------------------------------------------------------------------------------

/// `TS_EQ_SYM_PRESET`: requested/advertised TX preset (0..15).
pub const TS_EQ_SYM_PRESET: i32 = 7;
/// `TS_EQ_SYM_CM1`: C-1 (pre-cursor) coefficient request (0..63).
pub const TS_EQ_SYM_CM1: i32 = 8;
/// `TS_EQ_SYM_C0`: C0 (main-cursor) coefficient request (0..63).
pub const TS_EQ_SYM_C0: i32 = 9;
/// `TS_EQ_SYM_CP1`: C+1 (post-cursor) coefficient request (0..63).
pub const TS_EQ_SYM_CP1: i32 = 10;
/// `TS_EQ_SYM_FS`: Full Swing (0..63).
pub const TS_EQ_SYM_FS: i32 = 11;
/// `TS_EQ_SYM_LF`: Low Frequency (0..63).
pub const TS_EQ_SYM_LF: i32 = 12;
/// `TS_EQ_SYM_PHASE`: EQ phase / EC field (0..3).
pub const TS_EQ_SYM_PHASE: i32 = 13;
/// `TS_EQ_SYM_FIRST`.
pub const TS_EQ_SYM_FIRST: i32 = TS_EQ_SYM_PRESET;
/// `TS_EQ_SYM_LAST`.
pub const TS_EQ_SYM_LAST: i32 = TS_EQ_SYM_PHASE;
/// `TS_EQ_COEFF_MASK`: 6-bit coefficient / FS / LF fields.
pub const TS_EQ_COEFF_MASK: i32 = 0x3f;
/// `TS_EQ_PRESET_MASK`: 4-bit preset.
pub const TS_EQ_PRESET_MASK: i32 = 0x0f;
/// `TS_EQ_PHASE_MASK`: 2-bit phase.
pub const TS_EQ_PHASE_MASK: i32 = 0x03;
/// `TS_EQ_PRECODE_BIT`: precoding-request bit, overlaid in the PHASE symbol (bit 2).
pub const TS_EQ_PRECODE_BIT: i32 = 0x04;

/// `TsEqPayload_t`: the EQ payload of a Gen3+ Recovery.Equalization TS. Behavioural model: the values are exchanged but not
/// computed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TsEqPayload {
    /// `preset`.
    pub preset: i32,
    /// `coeff_cm1`.
    pub coeff_cm1: i32,
    /// `coeff_c0`.
    pub coeff_c0: i32,
    /// `coeff_cp1`.
    pub coeff_cp1: i32,
    /// `fs`.
    pub fs: i32,
    /// `lf`.
    pub lf: i32,
    /// `eq_phase`.
    pub eq_phase: i32,
    /// `precode`: Gen4/Gen5 precoding request (1 = this end requests precoding).
    pub precode: i32,
}

// C: ltssm_rate.h:TsRateSymbol
/// Build the TS data-rate identifier symbol for the negotiated rate `g` (a `TS_DATA_RATE_GENx` wire encoding), optionally
/// setting the change-speed / change-auto bits. Gen1/Gen2 with no change bits give exactly 0x02 / 0x06.
pub fn ts_rate_symbol(g: i32, change_speed: i32, change_auto: i32) -> i32 {
    let mut sym = g & TS_DATA_RATE_MASK; // rate-id bits only

    if change_speed != 0 {
        sym |= TS_DATA_RATE_CHANGE_SPEED;
    }
    if change_auto != 0 {
        sym |= TS_DATA_RATE_CHANGE_AUTO;
    }

    sym
}

// C: ltssm_rate.h:NegotiateRate
/// Commit the slower (min) of the local target rate and the remote-advertised rate. Inputs and output are TS wire encodings;
/// the change-speed/auto flag bits on the inputs are ignored.
pub fn negotiate_rate(local_rate: i32, remote_rate: i32) -> i32 {
    let lg = ts_rate_to_gen(local_rate);
    let rg = ts_rate_to_gen(remote_rate);
    let cg = if lg < rg { lg } else { rg };

    gen_to_ts_rate(cg)
}

// C: ltssm_rate.h:TsEqPack
/// Pack the EQ payload into the EQ symbol positions of a 16-byte TS symbol buffer. Only the EQ positions are touched.
pub fn ts_eq_pack(eq: &TsEqPayload, sym: &mut [u8]) {
    sym[TS_EQ_SYM_PRESET as usize] = (eq.preset & TS_EQ_PRESET_MASK) as u8;
    sym[TS_EQ_SYM_CM1 as usize] = (eq.coeff_cm1 & TS_EQ_COEFF_MASK) as u8;
    sym[TS_EQ_SYM_C0 as usize] = (eq.coeff_c0 & TS_EQ_COEFF_MASK) as u8;
    sym[TS_EQ_SYM_CP1 as usize] = (eq.coeff_cp1 & TS_EQ_COEFF_MASK) as u8;
    sym[TS_EQ_SYM_FS as usize] = (eq.fs & TS_EQ_COEFF_MASK) as u8;
    sym[TS_EQ_SYM_LF as usize] = (eq.lf & TS_EQ_COEFF_MASK) as u8;
    sym[TS_EQ_SYM_PHASE as usize] =
        ((eq.eq_phase & TS_EQ_PHASE_MASK) | (if eq.precode != 0 { TS_EQ_PRECODE_BIT } else { 0 })) as u8;
}

// C: ltssm_rate.h:TsEqUnpack
/// Parse the EQ payload out of the EQ symbol positions of a 16-byte TS symbol buffer.
pub fn ts_eq_unpack(sym: &[u8], eq: &mut TsEqPayload) {
    eq.preset = sym[TS_EQ_SYM_PRESET as usize] as i32 & TS_EQ_PRESET_MASK;
    eq.coeff_cm1 = sym[TS_EQ_SYM_CM1 as usize] as i32 & TS_EQ_COEFF_MASK;
    eq.coeff_c0 = sym[TS_EQ_SYM_C0 as usize] as i32 & TS_EQ_COEFF_MASK;
    eq.coeff_cp1 = sym[TS_EQ_SYM_CP1 as usize] as i32 & TS_EQ_COEFF_MASK;
    eq.fs = sym[TS_EQ_SYM_FS as usize] as i32 & TS_EQ_COEFF_MASK;
    eq.lf = sym[TS_EQ_SYM_LF as usize] as i32 & TS_EQ_COEFF_MASK;
    eq.eq_phase = sym[TS_EQ_SYM_PHASE as usize] as i32 & TS_EQ_PHASE_MASK;
    eq.precode = if sym[TS_EQ_SYM_PHASE as usize] as i32 & TS_EQ_PRECODE_BIT != 0 { 1 } else { 0 };
}

// C: ltssm_rate.h:TsEqSymbolValue
/// The EQ symbol value for a TS symbol index (the count position 7..13), given an EQ payload; 0 for any other index. Used by
/// the TX path to overlay EQ bytes onto the per-symbol TS emission loop without building a whole buffer.
pub fn ts_eq_symbol_value(eq: &TsEqPayload, sym_index: i32) -> i32 {
    match sym_index {
        TS_EQ_SYM_PRESET => eq.preset & TS_EQ_PRESET_MASK,
        TS_EQ_SYM_CM1 => eq.coeff_cm1 & TS_EQ_COEFF_MASK,
        TS_EQ_SYM_C0 => eq.coeff_c0 & TS_EQ_COEFF_MASK,
        TS_EQ_SYM_CP1 => eq.coeff_cp1 & TS_EQ_COEFF_MASK,
        TS_EQ_SYM_FS => eq.fs & TS_EQ_COEFF_MASK,
        TS_EQ_SYM_LF => eq.lf & TS_EQ_COEFF_MASK,
        TS_EQ_SYM_PHASE => (eq.eq_phase & TS_EQ_PHASE_MASK) | (if eq.precode != 0 { TS_EQ_PRECODE_BIT } else { 0 }),
        _ => 0,
    }
}
