// SPDX-License-Identifier: GPL-3.0-or-later
//! C: skp_sched.h (header-only C). Port: group A3 (PORTING.md).
//!
//! SKP Ordered Set SCHEDULING helpers: which kind of SKP OS is due at a given data rate (PCIe 6.0 Table 4-2, p.308; the
//! alternation phase of 4.2.3.4.5 p.391 and 4.2.8.4 p.540), and at what interval it must be scheduled (4.2.8.4, pp.540-541;
//! Table 4-21, p.392, inside a Flit-Mode Data Stream).
//!
//! Self-consistent choice (not spec-pinned): for non-Flit Mode at 16.0/32.0 GT/s the alternation starts with the Standard SKP
//! OS at index 0. Flit Mode starts with Control at index 0, which is spec-pinned (4.2.3.4.5).

use crate::ltssm_rate::{
    ts_rate_id, TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN3, TS_DATA_RATE_GEN4, TS_DATA_RATE_GEN5,
    TS_DATA_RATE_GEN6, TS_DATA_RATE_GEN7, TS_DATA_RATE_GEN8,
};

/// `SkpEncoding_e`: physical-layer encoding selected by a data rate (Table 4-1 / 4-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SkpEncoding {
    /// `SKP_ENC_8B10B`: 2.5 / 5.0 GT/s.
    Enc8b10b = 0,
    /// `SKP_ENC_128B130B`: 8.0 / 16.0 / 32.0 GT/s.
    Enc128b130b = 1,
    /// `SKP_ENC_1B1B`: 64.0 GT/s (PAM4).
    Enc1b1b = 2,
}

/// `SkpOsKind_e`: which SKP Ordered Set is due. `Skp8b10b` is distinct from `Standard`: at 2.5/5.0 GT/s there is a single
/// "SKP Ordered Set for 8b/10b Encoding" (4.2.8.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SkpOsKind {
    /// `SKP_OS_8B10B`.
    Skp8b10b = 0,
    /// `SKP_OS_STANDARD`.
    Standard = 1,
    /// `SKP_OS_CONTROL`.
    Control = 2,
}

/// `SKP_SYMBOLS_PER_BLOCK`: a 128b/130b or 1b/1b Block carries 16 Symbols.
pub const SKP_SYMBOLS_PER_BLOCK: i32 = 16;

/// `SKP_INT_8B10B_MIN_SYM`: "between 1180 and 1538 Symbol Times".
pub const SKP_INT_8B10B_MIN_SYM: i32 = 1180;
/// `SKP_INT_8B10B_MAX_SYM`.
pub const SKP_INT_8B10B_MAX_SYM: i32 = 1538;
/// `SKP_INT_8B10B_SRIS_LT_SYM`: "less than 154 Symbol Times".
pub const SKP_INT_8B10B_SRIS_LT_SYM: i32 = 154;
/// `SKP_INT_128B130B_MIN_BLK`: "between 370 and 375 Blocks".
pub const SKP_INT_128B130B_MIN_BLK: i32 = 370;
/// `SKP_INT_128B130B_MAX_BLK`.
pub const SKP_INT_128B130B_MAX_BLK: i32 = 375;
/// `SKP_INT_128B130B_SRIS_LT_BLK`: "less than 38 Blocks".
pub const SKP_INT_128B130B_SRIS_LT_BLK: i32 = 38;
/// `SKP_INT_1B1B_MIN_BLK`: "740 to 750 Blocks".
pub const SKP_INT_1B1B_MIN_BLK: i32 = 740;
/// `SKP_INT_1B1B_MAX_BLK`.
pub const SKP_INT_1B1B_MAX_BLK: i32 = 750;
/// `SKP_INT_1B1B_SRIS_LT_BLK`: "less than 76 Blocks".
pub const SKP_INT_1B1B_SRIS_LT_BLK: i32 = 76;

/// `SkpClockMode_e`: Table 4-21 row selector (clocking mode x encoding).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum SkpClockMode {
    /// `SKP_CLK_CC_1B1B`: Common Clock/SRNS Mode with 1b/1b encoding.
    CcSrns1b1b = 0,
    /// `SKP_CLK_CC_128B130B`: Common Clock/SRNS Mode with 128b/130b encoding.
    CcSrns128b130b = 1,
    /// `SKP_CLK_SRIS_1B1B`: SRIS Mode with 1b/1b encoding.
    Sris1b1b = 2,
    /// `SKP_CLK_SRIS_128B130B`: SRIS Mode with 128b/130b encoding.
    Sris128b130b = 3,
}

/// `SKP_CLK_NUM_MODES`.
pub const SKP_CLK_NUM_MODES: usize = 4;
/// `SKP_FLIT_TBL_WIDTHS`: the columns x16, x8, x4, x2, x1.
pub const SKP_FLIT_TBL_WIDTHS: usize = 5;

/// `kSkpFlitInterval`: Table 4-21 "Ordered Set insertion interval once Data Stream starts in terms of number of Flits"
/// (spec p.392), columns x16, x8, x4, x2, x1; rows by [`SkpClockMode`].
pub const K_SKP_FLIT_INTERVAL: [[i32; SKP_FLIT_TBL_WIDTHS]; SKP_CLK_NUM_MODES] = [
    /* CC/SRNS 1b/1b      */ [748, 374, 187, 93, 46],
    /* CC/SRNS 128b/130b  */ [374, 187, 93, 46, 23],
    /* SRIS    1b/1b      */ [74, 37, 18, 9, 4],
    /* SRIS    128b/130b  */ [37, 18, 9, 4, 2],
];

// C: skp_sched.h:SkpEncodingForRate
/// Map a TS wire data-rate identifier onto its physical-layer encoding. Set-membership, not magnitude (the encodings are
/// cumulative speed vectors). GEN7 and GEN8 are beyond-spec extensions treated as 1b/1b.
pub fn skp_encoding_for_rate(rate: i32) -> SkpEncoding {
    let id = ts_rate_id(rate);

    if id == TS_DATA_RATE_GEN1 || id == TS_DATA_RATE_GEN2 {
        return SkpEncoding::Enc8b10b;
    }

    if id == TS_DATA_RATE_GEN6 || id == TS_DATA_RATE_GEN7 || id == TS_DATA_RATE_GEN8 {
        return SkpEncoding::Enc1b1b;
    }

    // GEN3 (8.0), GEN4 (16.0), GEN5 (32.0)
    SkpEncoding::Enc128b130b
}

// C: skp_sched.h:SkpOsAlternates
/// True iff this (rate, flit-mode) combination alternates Standard/Control per Table 4-2: 8.0 GT/s is Standard-only without
/// Flit Mode but alternates with it; 16.0/32.0 GT/s alternate either way; 64.0 GT/s never alternates (Control only).
pub fn skp_os_alternates(rate: i32, flit_mode: i32) -> i32 {
    let id = ts_rate_id(rate);

    if id == TS_DATA_RATE_GEN4 || id == TS_DATA_RATE_GEN5 {
        return 1; // 16.0 / 32.0 GT/s: alternates in both modes
    }

    if id == TS_DATA_RATE_GEN3 {
        return if flit_mode != 0 { 1 } else { 0 }; // 8.0 GT/s: Standard-only unless Flit Mode
    }

    0 // 2.5/5.0 (single 8b/10b OS), 64.0 (Control only)
}

// C: skp_sched.h:SkpOsKind
/// Which SKP Ordered Set is due for the `index`-th SKP OS of a Data Stream (index 0 = the first), per Table 4-2 + 4.2.8.4 +
/// 4.2.3.4.5. `flit_mode` is Flit_Mode_Enabled. Flit Mode starts at Control, non-Flit Mode at Standard.
pub fn skp_os_kind(rate: i32, flit_mode: i32, index: i32) -> SkpOsKind {
    let enc = skp_encoding_for_rate(rate);

    if enc == SkpEncoding::Enc8b10b {
        return SkpOsKind::Skp8b10b; // Table 4-2 row 1: one OS, both modes
    }

    if enc == SkpEncoding::Enc1b1b {
        return SkpOsKind::Control; // Table 4-2 row 5: "Only Control SKP OS sent"
    }

    if skp_os_alternates(rate, flit_mode) == 0 {
        return SkpOsKind::Standard; // Table 4-2 row 2: 8.0 GT/s, no Flit Mode
    }

    // Alternating rows. Guard against a negative index folding the parity.
    let i = if index < 0 { 0 } else { index };

    if flit_mode != 0 {
        return if i & 1 != 0 { SkpOsKind::Standard } else { SkpOsKind::Control };
    }

    if i & 1 != 0 {
        SkpOsKind::Control
    } else {
        SkpOsKind::Standard
    }
}

// C: skp_sched.h:SkpSchedIntervalSymbols
/// The scheduling interval in Symbol Times (the model's tick) for a link at `rate` outside a Flit-Mode Data Stream; `sris`
/// selects the SRIS column of 4.2.8.4. Non-SRIS gives the range minimum (1180 for 8b/10b, exactly `DEFAULT_SKIP_INTERVAL`,
/// so per-rate scheduling cannot perturb Gen1/Gen2 output); SRIS gives the strict bound minus one.
pub fn skp_sched_interval_symbols(rate: i32, sris: i32) -> i32 {
    match skp_encoding_for_rate(rate) {
        SkpEncoding::Enc8b10b => {
            if sris != 0 {
                SKP_INT_8B10B_SRIS_LT_SYM - 1
            } else {
                SKP_INT_8B10B_MIN_SYM
            }
        }
        SkpEncoding::Enc1b1b => {
            SKP_SYMBOLS_PER_BLOCK * (if sris != 0 { SKP_INT_1B1B_SRIS_LT_BLK - 1 } else { SKP_INT_1B1B_MIN_BLK })
        }
        SkpEncoding::Enc128b130b => {
            SKP_SYMBOLS_PER_BLOCK * (if sris != 0 { SKP_INT_128B130B_SRIS_LT_BLK - 1 } else { SKP_INT_128B130B_MIN_BLK })
        }
    }
}

// C: skp_sched.h:SkpSchedIntervalLegal
/// Independent checker: is `interval` (in Symbol Times) a legal scheduling interval for this rate/SRIS mode? Written against
/// the spec bounds directly, not via [`skp_sched_interval_symbols`].
pub fn skp_sched_interval_legal(rate: i32, sris: i32, interval: i32) -> i32 {
    let blk = SKP_SYMBOLS_PER_BLOCK;

    let r = match skp_encoding_for_rate(rate) {
        SkpEncoding::Enc8b10b => {
            if sris != 0 {
                interval > 0 && interval < SKP_INT_8B10B_SRIS_LT_SYM
            } else {
                (SKP_INT_8B10B_MIN_SYM..=SKP_INT_8B10B_MAX_SYM).contains(&interval)
            }
        }
        SkpEncoding::Enc1b1b => {
            if sris != 0 {
                interval > 0 && interval < blk * SKP_INT_1B1B_SRIS_LT_BLK
            } else {
                interval >= blk * SKP_INT_1B1B_MIN_BLK && interval <= blk * SKP_INT_1B1B_MAX_BLK
            }
        }
        SkpEncoding::Enc128b130b => {
            if sris != 0 {
                interval > 0 && interval < blk * SKP_INT_128B130B_SRIS_LT_BLK
            } else {
                interval >= blk * SKP_INT_128B130B_MIN_BLK && interval <= blk * SKP_INT_128B130B_MAX_BLK
            }
        }
    };
    r as i32
}

// C: skp_sched.h:SkpFlitIntervalFlits
/// Table 4-21 lookup by link width (16/8/4/2/1). Returns 0 for a width that is not a column of the table. (The C range check
/// of the clocking mode cannot fail here: [`SkpClockMode`] has only the four valid rows.)
pub fn skp_flit_interval_flits(mode: SkpClockMode, link_width: i32) -> i32 {
    let col = match link_width {
        16 => 0,
        8 => 1,
        4 => 2,
        2 => 3,
        1 => 4,
        _ => return 0,
    };

    K_SKP_FLIT_INTERVAL[mode as usize][col]
}

// C: skp_sched.h:SkpClockModeFor
/// Compose the Table 4-21 row selector from a data rate and the SRIS flag. 8b/10b rates have no row (callers must not use the
/// result for Gen1/Gen2); they get the 128b/130b row.
pub fn skp_clock_mode_for(rate: i32, sris: i32) -> SkpClockMode {
    if skp_encoding_for_rate(rate) == SkpEncoding::Enc1b1b {
        return if sris != 0 { SkpClockMode::Sris1b1b } else { SkpClockMode::CcSrns1b1b };
    }

    if sris != 0 {
        SkpClockMode::Sris128b130b
    } else {
        SkpClockMode::CcSrns128b130b
    }
}
