// SPDX-License-Identifier: GPL-3.0-or-later
//! C: mod_ts.h (Modified TS1/TS2, header-only C). Port: group A3 (PORTING.md).
//!
//! Encode/decode of the PCIe Modified TS1 / Modified TS2 Ordered Set (8b/10b encoding, PCIe 6.0 Table 4-27 pp.421-423) and the
//! Alternate Protocol Negotiation state machine (4.2.5.2 pp.428-431, Table 4-30 p.430) that rides in its Symbol 8-14 payload.
//! This is the spec-true, on-the-wire replacement for the out-of-band AND of `gen6_nego::gen6_alt_proto_negotiate`.
//!
//! CAUTION: Symbol 5 of a Modified TS is NOT the Symbol 5 of an ordinary TS (p.414): the low two bits are Equalization Bypass /
//! No Equalization Needed, bits 3:2 are Reserved and bits 7:6 are hardwired 1b. So the `TS_CNTL_*` constants are not reused.
//! Likewise Symbol 4 bit 6 is Link Upconfigure / L0p Capability and bit 7 is Reserved (never `TS_DATA_RATE_CHANGE_SPEED`).
//!
//! Multi-symbol fields are little endian over the symbols (p.423): Symbols 8-9 form a 16-bit word with Modified TS Usage in
//! bits 2:0 and Modified TS Information 1 in bits 15:3.
//!
//! Symbol buffers are `&[i32]`/`&mut [i32]` of at least 16 entries (the C `int *sym`); symbol 0 is the model's COM code
//! (0x1bc), symbols 1-15 data bytes (symbols 1 and 2 may carry PAD, 0x1f7).

use crate::consts;

/// `MODTS_SYM_COUNT`.
pub const MODTS_SYM_COUNT: usize = 16;

/// `MODTS_SYM_COM`.
pub const MODTS_SYM_COM: usize = 0;
/// `MODTS_SYM_LINK_NUM`.
pub const MODTS_SYM_LINK_NUM: usize = 1;
/// `MODTS_SYM_LANE_NUM`.
pub const MODTS_SYM_LANE_NUM: usize = 2;
/// `MODTS_SYM_N_FTS`.
pub const MODTS_SYM_N_FTS: usize = 3;
/// `MODTS_SYM_RATE_ID`.
pub const MODTS_SYM_RATE_ID: usize = 4;
/// `MODTS_SYM_TRAIN_EQ_CTL`.
pub const MODTS_SYM_TRAIN_EQ_CTL: usize = 5;
/// `MODTS_SYM_ID_LO`.
pub const MODTS_SYM_ID_LO: usize = 6;
/// `MODTS_SYM_ID_HI`.
pub const MODTS_SYM_ID_HI: usize = 7;
/// `MODTS_SYM_INFO1_LO`: Modified TS Usage + Info 1 (LSB).
pub const MODTS_SYM_INFO1_LO: usize = 8;
/// `MODTS_SYM_INFO1_HI`.
pub const MODTS_SYM_INFO1_HI: usize = 9;
/// `MODTS_SYM_VENDOR_LO`: Alternate Protocol Vendor ID (LSB).
pub const MODTS_SYM_VENDOR_LO: usize = 10;
/// `MODTS_SYM_VENDOR_HI`.
pub const MODTS_SYM_VENDOR_HI: usize = 11;
/// `MODTS_SYM_INFO2_0`: Modified TS Information 2 (LSB).
pub const MODTS_SYM_INFO2_0: usize = 12;
/// `MODTS_SYM_INFO2_1`.
pub const MODTS_SYM_INFO2_1: usize = 13;
/// `MODTS_SYM_INFO2_2`.
pub const MODTS_SYM_INFO2_2: usize = 14;
/// `MODTS_SYM_PARITY`.
pub const MODTS_SYM_PARITY: usize = 15;

/// `MODTS_PARITY_FIRST`: parity covers Symbols 4 through 14 inclusive (p.423).
pub const MODTS_PARITY_FIRST: usize = 4;
/// `MODTS_PARITY_LAST`.
pub const MODTS_PARITY_LAST: usize = 14;

/// `MODTS_RATE_FLIT_MODE_SUP`: Symbol 4 bit 0.
pub const MODTS_RATE_FLIT_MODE_SUP: i32 = 0x01;
/// `MODTS_RATE_SUPPORTED_MASK`: Symbol 4 bits 5:1.
pub const MODTS_RATE_SUPPORTED_MASK: i32 = 0x3E;
/// `MODTS_RATE_UPCONFIG_L0P`: Symbol 4 bit 6.
pub const MODTS_RATE_UPCONFIG_L0P: i32 = 0x40;
/// `MODTS_RATE_RSVD_MASK`: Symbol 4 bit 7, Reserved, must be 0.
pub const MODTS_RATE_RSVD_MASK: i32 = 0x80;

/// `MODTS_CTL_EQ_BYPASS_NRZ`: Symbol 5 bit 0.
pub const MODTS_CTL_EQ_BYPASS_NRZ: i32 = 0x01;
/// `MODTS_CTL_NO_EQ_NEEDED`: Symbol 5 bit 1.
pub const MODTS_CTL_NO_EQ_NEEDED: i32 = 0x02;
/// `MODTS_CTL_RSVD_MASK`: Symbol 5 bits 3:2, Reserved, must be 0.
pub const MODTS_CTL_RSVD_MASK: i32 = 0x0C;
/// `MODTS_CTL_RETIMER_PRESENT`: Symbol 5 bit 4.
pub const MODTS_CTL_RETIMER_PRESENT: i32 = 0x10;
/// `MODTS_CTL_TWO_RETIMERS`: Symbol 5 bit 5.
pub const MODTS_CTL_TWO_RETIMERS: i32 = 0x20;
/// `MODTS_CTL_MARKER`: Symbol 5 bits 7:6, both specified as "1b".
pub const MODTS_CTL_MARKER: i32 = 0xC0;

/// `TS_ELBC_SHIFT`: Enhanced Link Behavior Control, TS1/TS2 Symbol 5 bits 7:6 (pp.414-415).
pub const TS_ELBC_SHIFT: u32 = 6;
/// `TS_ELBC_MASK`.
pub const TS_ELBC_MASK: i32 = 0xC0;
/// `TS_ELBC_FULL_EQ_REQUIRED` (00b).
pub const TS_ELBC_FULL_EQ_REQUIRED: u32 = 0x0;
/// `TS_ELBC_EQ_BYPASS_HIGHEST_NRZ` (01b).
pub const TS_ELBC_EQ_BYPASS_HIGHEST_NRZ: u32 = 0x1;
/// `TS_ELBC_NO_EQ_NEEDED` (10b).
pub const TS_ELBC_NO_EQ_NEEDED: u32 = 0x2;
/// `TS_ELBC_MODIFIED_TS_SUPPORTED` (11b).
pub const TS_ELBC_MODIFIED_TS_SUPPORTED: u32 = 0x3;

/// `MODTS_USAGE_SHIFT`.
pub const MODTS_USAGE_SHIFT: u32 = 0;
/// `MODTS_USAGE_MASK`: Symbol 8-9 word bits 2:0.
pub const MODTS_USAGE_MASK: u32 = 0x0007;
/// `MODTS_INFO1_SHIFT`.
pub const MODTS_INFO1_SHIFT: u32 = 3;
/// `MODTS_INFO1_MASK`: word bits 15:3 (13 bits).
pub const MODTS_INFO1_MASK: u32 = 0xFFF8;
/// `MODTS_INFO1_WIDTH`.
pub const MODTS_INFO1_WIDTH: u32 = 13;

/// `MODTS_APSTATUS_SHIFT`: Alternate Protocol view of the same word (Table 4-30), valid when Usage == 010b.
pub const MODTS_APSTATUS_SHIFT: u32 = 3;
/// `MODTS_APSTATUS_MASK`: word bits 4:3.
pub const MODTS_APSTATUS_MASK: u32 = 0x0018;
/// `MODTS_APDETAILS_SHIFT`.
pub const MODTS_APDETAILS_SHIFT: u32 = 5;
/// `MODTS_APDETAILS_MASK`: word bits 15:5 (11 bits).
pub const MODTS_APDETAILS_MASK: u32 = 0xFFE0;
/// `MODTS_APDETAILS_WIDTH`.
pub const MODTS_APDETAILS_WIDTH: u32 = 11;

/// `MODTS_USAGE_PCIE_ONLY` (000b).
pub const MODTS_USAGE_PCIE_ONLY: u32 = 0x0;
/// `MODTS_USAGE_TS_MESSAGE` (001b).
pub const MODTS_USAGE_TS_MESSAGE: u32 = 0x1;
/// `MODTS_USAGE_ALT_PROTOCOL` (010b).
pub const MODTS_USAGE_ALT_PROTOCOL: u32 = 0x2;

/// `MODTS_APSTATUS_TS1_DP_REQUEST`: 00b, from the Downstream Port.
pub const MODTS_APSTATUS_TS1_DP_REQUEST: u32 = 0x0;
/// `MODTS_APSTATUS_TS1_UP_NO_ANSWER`: 00b, from the Upstream Port.
pub const MODTS_APSTATUS_TS1_UP_NO_ANSWER: u32 = 0x0;
/// `MODTS_APSTATUS_TS1_UP_UNSUPPORTED`: 01b.
pub const MODTS_APSTATUS_TS1_UP_UNSUPPORTED: u32 = 0x1;
/// `MODTS_APSTATUS_TS1_UP_SUPPORTED`: 10b.
pub const MODTS_APSTATUS_TS1_UP_SUPPORTED: u32 = 0x2;
/// `MODTS_APSTATUS_TS1_RESERVED`: 11b.
pub const MODTS_APSTATUS_TS1_RESERVED: u32 = 0x3;
/// `MODTS_APSTATUS_TS2_CONFIRM`: 00b.
pub const MODTS_APSTATUS_TS2_CONFIRM: u32 = 0x0;

/// `MODTS_UP_EVAL_CONSECUTIVE_TS1`: "it has not received two consecutive Modified TS1s to perform the evaluation" (p.430).
pub const MODTS_UP_EVAL_CONSECUTIVE_TS1: i32 = 2;

/// `MODTS_INFO2_WIDTH`: Modified TS Information 2, Symbols 12-14, 24 bits little-endian.
pub const MODTS_INFO2_WIDTH: u32 = 24;
/// `MODTS_INFO2_MASK`.
pub const MODTS_INFO2_MASK: u32 = 0x00FF_FFFF;

const COM: i32 = consts::COM as i32;
const TS1_ID: i32 = consts::TS1_ID as i32;
const TS2_ID: i32 = consts::TS2_ID as i32;

/// `ModTs_t`: a decoded / to-be-encoded Modified TS Ordered Set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModTs {
    /// `is_ts2`: 0 = Modified TS1 (Sym 6,7 = TS1_ID), 1 = Modified TS2.
    pub is_ts2: i32,
    /// `link_num`: Symbol 1 (PAD permitted).
    pub link_num: i32,
    /// `lane_num`: Symbol 2 (PAD permitted).
    pub lane_num: i32,
    /// `n_fts`: Symbol 3.
    pub n_fts: i32,
    /// `rate_id`: Symbol 4.
    pub rate_id: i32,
    /// `train_ctl`: Symbol 5 (bits 7:6 are forced to 11b on encode).
    pub train_ctl: i32,
    /// `usage`: Symbol 8-9 bits 2:0.
    pub usage: u32,
    /// `info1`: Symbol 8-9 bits 15:3 (13 bits).
    pub info1: u32,
    /// `vendor_id`: Symbol 10-11 (16 bits).
    pub vendor_id: u32,
    /// `info2`: Symbol 12-14 (24 bits).
    pub info2: u32,
}

// C: mod_ts.h:ModTsInfo1FromAltProto
/// Pack the Alternate Protocol view (Table 4-30) of the Symbol 8-9 word into the 13-bit `info1` field (already shifted down
/// by `MODTS_INFO1_SHIFT`, so the Table 4-30 bit numbers, which index the full 16-bit word, are re-based by 3).
pub fn mod_ts_info1_from_alt_proto(status: u32, details: u32) -> u32 {
    let word = ((status << MODTS_APSTATUS_SHIFT) & MODTS_APSTATUS_MASK) | ((details << MODTS_APDETAILS_SHIFT) & MODTS_APDETAILS_MASK);

    (word & MODTS_INFO1_MASK) >> MODTS_INFO1_SHIFT
}

// C: mod_ts.h:ModTsApStatus
/// Alternate Protocol Negotiation Status (word bits 4:3) of a 13-bit `info1`.
pub fn mod_ts_ap_status(info1: u32) -> u32 {
    let word = (info1 << MODTS_INFO1_SHIFT) & MODTS_INFO1_MASK;

    (word & MODTS_APSTATUS_MASK) >> MODTS_APSTATUS_SHIFT
}

// C: mod_ts.h:ModTsApDetails
/// Alternate Protocol Details (word bits 15:5) of a 13-bit `info1`.
pub fn mod_ts_ap_details(info1: u32) -> u32 {
    let word = (info1 << MODTS_INFO1_SHIFT) & MODTS_INFO1_MASK;

    (word & MODTS_APDETAILS_MASK) >> MODTS_APDETAILS_SHIFT
}

// C: mod_ts.h:ModTsParity
/// "Bit-wise even parity of Symbols 4 through 14. Symbol 15 = Symbol 4 ^ Symbol 5 ^ ... Symbol 14" (p.423): a bit-wise XOR
/// producing a whole byte, not a single parity bit. Symbols 0-3 are excluded.
pub fn mod_ts_parity(sym: &[i32]) -> i32 {
    let mut p = 0;

    for s in &sym[MODTS_PARITY_FIRST..=MODTS_PARITY_LAST] {
        p ^= s & 0xFF;
    }

    p & 0xFF
}

// C: mod_ts.h:ModTsEncode
/// Render a [`ModTs`] into the 16 Symbols of Table 4-27. Symbol 0 is the model's COM code; Symbols 1 and 2 pass through
/// verbatim so a caller may place PAD there. Reserved fields are forced to 0 ("The Transmitter must transmit 0s for Reserved
/// bits", p.410): Symbol 4 bit 7, Symbol 5 bits 3:2, and Symbols 10-14 when the Usage is neither 001b nor 010b. Symbol 5 bits
/// 7:6 are forced to 11b (Table 4-27 specifies them as literal "1b").
pub fn mod_ts_encode(ts: &ModTs, sym: &mut [i32]) {
    sym[MODTS_SYM_COM] = COM;
    sym[MODTS_SYM_LINK_NUM] = ts.link_num;
    sym[MODTS_SYM_LANE_NUM] = ts.lane_num;
    sym[MODTS_SYM_N_FTS] = ts.n_fts & 0xFF;

    // Symbol 4: bit 7 Reserved -> 0.
    sym[MODTS_SYM_RATE_ID] = ts.rate_id & !MODTS_RATE_RSVD_MASK & 0xFF;

    // Symbol 5: bits 3:2 Reserved -> 0; bits 7:6 -> 11b.
    sym[MODTS_SYM_TRAIN_EQ_CTL] = ((ts.train_ctl & !MODTS_CTL_RSVD_MASK) | MODTS_CTL_MARKER) & 0xFF;

    // Symbols 6 and 7 both carry the identifier (p.422).
    sym[MODTS_SYM_ID_LO] = if ts.is_ts2 != 0 { TS2_ID } else { TS1_ID };
    sym[MODTS_SYM_ID_HI] = if ts.is_ts2 != 0 { TS2_ID } else { TS1_ID };

    // Symbols 8-9, little endian across the 16-bit word (p.423).
    let info1_word = ((ts.usage << MODTS_USAGE_SHIFT) & MODTS_USAGE_MASK) | ((ts.info1 << MODTS_INFO1_SHIFT) & MODTS_INFO1_MASK);

    // Symbols 10-14 are Reserved unless the Usage is 001b or 010b (p.423).
    let (vendor, info2) = if ts.usage == MODTS_USAGE_TS_MESSAGE || ts.usage == MODTS_USAGE_ALT_PROTOCOL {
        (ts.vendor_id & 0xFFFF, ts.info2 & MODTS_INFO2_MASK)
    } else {
        (0, 0)
    };

    sym[MODTS_SYM_INFO1_LO] = (info1_word & 0xFF) as i32;
    sym[MODTS_SYM_INFO1_HI] = ((info1_word >> 8) & 0xFF) as i32;
    sym[MODTS_SYM_VENDOR_LO] = (vendor & 0xFF) as i32;
    sym[MODTS_SYM_VENDOR_HI] = ((vendor >> 8) & 0xFF) as i32;
    sym[MODTS_SYM_INFO2_0] = (info2 & 0xFF) as i32;
    sym[MODTS_SYM_INFO2_1] = ((info2 >> 8) & 0xFF) as i32;
    sym[MODTS_SYM_INFO2_2] = ((info2 >> 16) & 0xFF) as i32;

    sym[MODTS_SYM_PARITY] = mod_ts_parity(sym);
}

// C: mod_ts.h:ModTsDecode
/// Parse 16 Symbols into a [`ModTs`]. Returns 1 on success, 0 (leaving `ts` untouched) if this is not a well-formed Modified
/// TS Ordered Set: Symbol 0 is not COM; Symbol 5 bits 7:6 are not 11b; Symbols 6 and 7 are not both TS1_ID or both TS2_ID; or
/// Symbol 15 does not match the computed parity. Reserved bits are not a rejection criterion (p.410).
pub fn mod_ts_decode(sym: &[i32], ts: &mut ModTs) -> i32 {
    let id_lo = sym[MODTS_SYM_ID_LO] & 0xFF;
    let id_hi = sym[MODTS_SYM_ID_HI] & 0xFF;

    if sym[MODTS_SYM_COM] != COM {
        return 0;
    }

    if (sym[MODTS_SYM_TRAIN_EQ_CTL] & MODTS_CTL_MARKER) != MODTS_CTL_MARKER {
        return 0;
    }

    if id_lo != id_hi || (id_lo != TS1_ID && id_lo != TS2_ID) {
        return 0;
    }

    if (sym[MODTS_SYM_PARITY] & 0xFF) != mod_ts_parity(sym) {
        return 0;
    }

    ts.is_ts2 = if id_lo == TS2_ID { 1 } else { 0 };
    ts.link_num = sym[MODTS_SYM_LINK_NUM];
    ts.lane_num = sym[MODTS_SYM_LANE_NUM];
    ts.n_fts = sym[MODTS_SYM_N_FTS] & 0xFF;
    ts.rate_id = sym[MODTS_SYM_RATE_ID] & 0xFF;
    ts.train_ctl = sym[MODTS_SYM_TRAIN_EQ_CTL] & 0xFF;

    let info1_word = ((sym[MODTS_SYM_INFO1_LO] & 0xFF) | ((sym[MODTS_SYM_INFO1_HI] & 0xFF) << 8)) as u32;

    ts.usage = (info1_word & MODTS_USAGE_MASK) >> MODTS_USAGE_SHIFT;
    ts.info1 = (info1_word & MODTS_INFO1_MASK) >> MODTS_INFO1_SHIFT;

    ts.vendor_id = ((sym[MODTS_SYM_VENDOR_LO] & 0xFF) | ((sym[MODTS_SYM_VENDOR_HI] & 0xFF) << 8)) as u32;

    ts.info2 = ((sym[MODTS_SYM_INFO2_0] & 0xFF) | ((sym[MODTS_SYM_INFO2_1] & 0xFF) << 8) | ((sym[MODTS_SYM_INFO2_2] & 0xFF) << 16)) as u32;

    1
}

// C: mod_ts.h:ModTsConsecutive
/// "When using 8b/10b encoding, modified TS1 or modified TS2 Ordered Sets are considered consecutive only if all Symbols
/// matches the corresponding Symbols of the previous modified TS1 or modified TS2 Ordered Sets and the parity in Symbol 15
/// matches with the expected value." (p.409). All sixteen Symbols, and both sets must carry correct parity.
pub fn mod_ts_consecutive(prev: &[i32], curr: &[i32]) -> i32 {
    if (prev[MODTS_SYM_PARITY] & 0xFF) != mod_ts_parity(prev) {
        return 0;
    }
    if (curr[MODTS_SYM_PARITY] & 0xFF) != mod_ts_parity(curr) {
        return 0;
    }

    for i in 0..MODTS_SYM_COUNT {
        if prev[i] != curr[i] {
            return 0;
        }
    }

    1
}

// C: mod_ts.h:ModTsSymbols8To14Identical
/// "Symbols 8-14 must be identical in each Modified TS1/TS2 Ordered Sets across all Lanes of a Link." (p.409): compares the
/// payload Symbols received on one Lane against a reference Lane.
pub fn mod_ts_symbols8_to14_identical(a: &[i32], b: &[i32]) -> i32 {
    for i in MODTS_SYM_INFO1_LO..=MODTS_SYM_INFO2_2 {
        if (a[i] & 0xFF) != (b[i] & 0xFF) {
            return 0;
        }
    }

    1
}

// C: mod_ts.h:TsElbcEncode
/// Overlay the Enhanced Link Behavior Control field (TS1/TS2 Symbol 5 bits 7:6, pp.414-415) onto an existing Training Control
/// byte, leaving bits 5:0 untouched. A component must advertise 11b to be eligible to send Modified TS at all (p.409).
pub fn ts_elbc_encode(base_control: i32, elbc: u32) -> i32 {
    (base_control & !TS_ELBC_MASK) | ((elbc << TS_ELBC_SHIFT) as i32 & TS_ELBC_MASK)
}

// C: mod_ts.h:TsElbcField
/// The Enhanced Link Behavior Control field of an ordinary TS1/TS2 Symbol 5.
pub fn ts_elbc_field(control: i32) -> u32 {
    ((control as u32) & TS_ELBC_MASK as u32) >> TS_ELBC_SHIFT
}

// C: mod_ts.h:TsElbcModifiedTsSupported
/// 1 if the Enhanced Link Behavior Control field is 11b (Modified TS1/TS2 supported).
pub fn ts_elbc_modified_ts_supported(control: i32) -> i32 {
    if ts_elbc_field(control) == TS_ELBC_MODIFIED_TS_SUPPORTED {
        1
    } else {
        0
    }
}

// ---- Alternate Protocol Negotiation state machine -- Section 4.2.5.2 pp.428-431 ---------------------------------------

/// `ModTsApOutcome_t`: negotiation outcome, as seen by either Port.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModTsApOutcome {
    /// `MODTS_AP_IN_PROGRESS`: no consensus yet.
    #[default]
    InProgress = 0,
    /// `MODTS_AP_SELECTED`: confirmed in Modified TS2, the alternate protocol is in force.
    Selected,
    /// `MODTS_AP_FALLBACK_PCIE`: "permitted to fall back to PCIe protocol" (p.431).
    FallbackPcie,
}

/// `ModTsApCtx_t`: per-Port negotiation context. `is_downstream` selects the Downstream Port role (the Port that starts the
/// negotiation and owns the consensus decision, p.430) from the Upstream Port role. The `Default` is the C zero state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModTsApCtx {
    /// `is_downstream`.
    pub is_downstream: i32,
    /// `local_vendor_id`: the Alternate Protocol Vendor ID this Port supports (a DP transmits it; a UP compares against it).
    pub local_vendor_id: u32,
    /// `local_details`: the Details value this Port will request/accept.
    pub local_details: u32,
    /// `supports_alt_proto`.
    pub supports_alt_proto: i32,
    /// `usage_selected`: the Modified TS Usage this Port drives (the "Modified TS Usage Mode Selected field", p.429).
    pub usage_selected: u32,
    /// `consecutive_ts1`: rolling count of consecutive Modified TS1s carrying the same request; a UP may not answer until
    /// this reaches `MODTS_UP_EVAL_CONSECUTIVE_TS1` (Table 4-30, p.430).
    pub consecutive_ts1: i32,
    /// `last_rx_vendor_id`.
    pub last_rx_vendor_id: u32,
    /// `last_rx_details`.
    pub last_rx_details: u32,
    /// `last_rx_status`.
    pub last_rx_status: u32,
    /// `have_last_rx`.
    pub have_last_rx: i32,
    /// `tx_status`: the Alternate Protocol Negotiation Status this Port transmits.
    pub tx_status: u32,
    /// `up_answered_supported`: UP transmitted 10b at some point.
    pub up_answered_supported: i32,
    /// `dp_saw_supported`: DP received 10b at some point.
    pub dp_saw_supported: i32,
    /// `confirm_tx`: this Port sent a Modified TS2 confirmation.
    pub confirm_tx: i32,
    /// `confirm_rx`: this Port received a Modified TS2 confirmation.
    pub confirm_rx: i32,
    /// `outcome`.
    pub outcome: ModTsApOutcome,
}

// C: mod_ts.h:ModTsApInit
/// Reset a negotiation context. Called on entry to Configuration.Lanenum.Wait with LinkUp=0 (p.430); each entry is a fresh
/// "instance of protocol negotiation".
pub fn mod_ts_ap_init(ctx: &mut ModTsApCtx, is_downstream: i32, supports_alt_proto: i32, vendor_id: u32, details: u32) {
    ctx.is_downstream = if is_downstream != 0 { 1 } else { 0 };
    ctx.local_vendor_id = vendor_id & 0xFFFF;
    ctx.local_details = details & ((1u32 << MODTS_APDETAILS_WIDTH) - 1);
    ctx.supports_alt_proto = if supports_alt_proto != 0 { 1 } else { 0 };
    ctx.usage_selected = if supports_alt_proto != 0 { MODTS_USAGE_ALT_PROTOCOL } else { MODTS_USAGE_PCIE_ONLY };
    ctx.consecutive_ts1 = 0;
    ctx.last_rx_vendor_id = 0;
    ctx.last_rx_details = 0;
    ctx.last_rx_status = 0;
    ctx.have_last_rx = 0;
    ctx.tx_status = MODTS_APSTATUS_TS1_DP_REQUEST; // 00b for both roles initially
    ctx.up_answered_supported = 0;
    ctx.dp_saw_supported = 0;
    ctx.confirm_tx = 0;
    ctx.confirm_rx = 0;
    ctx.outcome = ModTsApOutcome::InProgress;
}

// C: mod_ts.h:ModTsApRespondUsage
/// "Upstream Ports must respond to unsupported Modified TS Usage values by transmitting Modified TS Usage 000b." (p.429).
/// Returns the Usage this Port must place in Symbols 8-9 given the Usage it received. A Downstream Port drives its own
/// selected Usage and is unaffected.
pub fn mod_ts_ap_respond_usage(ctx: &ModTsApCtx, rx_usage: u32) -> u32 {
    if ctx.is_downstream != 0 {
        return ctx.usage_selected;
    }

    // Upstream Port. Anything it cannot support -- including the Reserved encodings 011b..111b -- is answered with 000b.
    if rx_usage == MODTS_USAGE_ALT_PROTOCOL && ctx.supports_alt_proto != 0 {
        return MODTS_USAGE_ALT_PROTOCOL;
    }

    MODTS_USAGE_PCIE_ONLY
}

// C: mod_ts.h:ModTsApObserveTs1
/// Feed one received Modified TS1 into the negotiation. Upstream Port (Table 4-30, p.430): until two consecutive identical
/// Modified TS1s have arrived it answers 00b with all three fields 0; once it can evaluate it answers 10b if it supports the
/// requested protocol (matching Vendor ID and Details) or 01b if not, Vendor ID and Details reflecting what it received.
/// Downstream Port: latches whether it has ever seen 10b (the precondition for a Modified TS2 confirmation), and a 01b is a
/// definite "no" (fall back to PCIe, p.431).
pub fn mod_ts_ap_observe_ts1(ctx: &mut ModTsApCtx, ts: &ModTs) {
    if ts.is_ts2 != 0 || ts.usage != MODTS_USAGE_ALT_PROTOCOL {
        // Not part of an Alternate Protocol exchange -- the run of consecutive Modified TS1s is broken.
        ctx.consecutive_ts1 = 0;
        ctx.have_last_rx = 0;
        return;
    }

    let status = mod_ts_ap_status(ts.info1);
    let details = mod_ts_ap_details(ts.info1);

    if ctx.have_last_rx != 0 && ctx.last_rx_vendor_id == ts.vendor_id && ctx.last_rx_details == details && ctx.last_rx_status == status
    {
        if ctx.consecutive_ts1 < 255 {
            ctx.consecutive_ts1 += 1;
        }
    } else {
        ctx.consecutive_ts1 = 1;
    }

    ctx.last_rx_vendor_id = ts.vendor_id;
    ctx.last_rx_details = details;
    ctx.last_rx_status = status;
    ctx.have_last_rx = 1;

    if ctx.is_downstream != 0 {
        if status == MODTS_APSTATUS_TS1_UP_SUPPORTED {
            ctx.dp_saw_supported = 1;
        } else if status == MODTS_APSTATUS_TS1_UP_UNSUPPORTED {
            // A definite "no" -- the negotiation cannot reach consensus on this protocol. p.431 permits falling back to PCIe.
            ctx.outcome = ModTsApOutcome::FallbackPcie;
        }
        return;
    }

    // --- Upstream Port evaluation ---
    if ctx.consecutive_ts1 < MODTS_UP_EVAL_CONSECUTIVE_TS1 {
        ctx.tx_status = MODTS_APSTATUS_TS1_UP_NO_ANSWER; // 00b
        return;
    }

    if ctx.supports_alt_proto != 0 && ts.vendor_id == ctx.local_vendor_id && details == ctx.local_details {
        ctx.tx_status = MODTS_APSTATUS_TS1_UP_SUPPORTED; // 10b
        ctx.up_answered_supported = 1;
    } else {
        ctx.tx_status = MODTS_APSTATUS_TS1_UP_UNSUPPORTED; // 01b
    }
}

// C: mod_ts.h:ModTsApBuildTs1
/// Build the Modified TS1 this Port should transmit. Downstream Port: the request (Usage 010b, Status 00b, its own Vendor ID
/// and Details). Upstream Port: while it cannot yet evaluate it answers 00b with all three fields 0; once it can, Vendor ID
/// and Details reflect what it received. Modified TS Information 2 is left 0 in every case (deliberate omission, see
/// SPEC_CONFORMANCE.md). Fields of `ts` other than the ones set here are left as the caller had them.
pub fn mod_ts_ap_build_ts1(ctx: &ModTsApCtx, ts: &mut ModTs) {
    ts.is_ts2 = 0;
    ts.info2 = 0;

    if ctx.is_downstream != 0 {
        ts.usage = ctx.usage_selected;
        ts.vendor_id = ctx.local_vendor_id;
        ts.info1 = mod_ts_info1_from_alt_proto(MODTS_APSTATUS_TS1_DP_REQUEST, ctx.local_details);

        if ts.usage != MODTS_USAGE_ALT_PROTOCOL {
            ts.vendor_id = 0;
            ts.info1 = 0;
        }
        return;
    }

    // Upstream Port.
    ts.usage = mod_ts_ap_respond_usage(ctx, MODTS_USAGE_ALT_PROTOCOL);

    if ts.usage != MODTS_USAGE_ALT_PROTOCOL || ctx.consecutive_ts1 < MODTS_UP_EVAL_CONSECUTIVE_TS1 {
        // "In the latter case, all 3 fields must be 0."
        ts.vendor_id = 0;
        ts.info1 = mod_ts_info1_from_alt_proto(MODTS_APSTATUS_TS1_UP_NO_ANSWER, 0);
        return;
    }

    // "Alternate Protocol Vendor ID and Alternate Protocol Details reflect what it received."
    ts.vendor_id = ctx.last_rx_vendor_id;
    ts.info1 = mod_ts_info1_from_alt_proto(ctx.tx_status, ctx.last_rx_details);
}

// C: mod_ts.h:ModTsApMayConfirm
/// Table 4-30, Modified TS2, Status 00b: behaviour is undefined if the DP had not earlier received 10b, or the UP had not
/// earlier transmitted 10b. Rather than emit an undefined confirmation, a Port may only confirm once its side of that
/// precondition holds (and has not already fallen back).
pub fn mod_ts_ap_may_confirm(ctx: &ModTsApCtx) -> i32 {
    if ctx.supports_alt_proto == 0 {
        return 0;
    }
    if ctx.outcome == ModTsApOutcome::FallbackPcie {
        return 0;
    }

    if ctx.is_downstream != 0 {
        ctx.dp_saw_supported
    } else {
        ctx.up_answered_supported
    }
}

// C: mod_ts.h:ModTsApBuildTs2
/// Build the Modified TS2 this Port should transmit. "No protocol is selected unless the Downstream Port sends and receives a
/// protocol confirmation in the Modified TS2 Ordered Sets" (p.430): a confirming Modified TS2 carries Usage 010b and Status
/// 00b; a declining one carries Usage 000b. Returns 1 if the Ordered Set built is a confirmation, 0 if it is a decline.
pub fn mod_ts_ap_build_ts2(ctx: &mut ModTsApCtx, ts: &mut ModTs) -> i32 {
    ts.is_ts2 = 1;
    ts.info2 = 0;

    if mod_ts_ap_may_confirm(ctx) == 0 {
        // Decline: fall back to PCIe (p.431).
        ts.usage = MODTS_USAGE_PCIE_ONLY;
        ts.vendor_id = 0;
        ts.info1 = 0;
        ctx.confirm_tx = 0;
        return 0;
    }

    ts.usage = MODTS_USAGE_ALT_PROTOCOL;
    ts.vendor_id = if ctx.is_downstream != 0 { ctx.local_vendor_id } else { ctx.last_rx_vendor_id };
    ts.info1 = mod_ts_info1_from_alt_proto(
        MODTS_APSTATUS_TS2_CONFIRM,
        if ctx.is_downstream != 0 { ctx.local_details } else { ctx.last_rx_details },
    );
    ctx.confirm_tx = 1;
    1
}

// C: mod_ts.h:ModTsApObserveTs2
/// Feed one received Modified TS2 into the negotiation. A confirmation is a Modified TS2 with Usage 010b and Status 00b; any
/// other Usage is the peer declining (p.430). Ignores anything that is not a TS2.
pub fn mod_ts_ap_observe_ts2(ctx: &mut ModTsApCtx, ts: &ModTs) {
    if ts.is_ts2 == 0 {
        return;
    }

    if ts.usage == MODTS_USAGE_ALT_PROTOCOL && mod_ts_ap_status(ts.info1) == MODTS_APSTATUS_TS2_CONFIRM {
        ctx.confirm_rx = 1;
    } else {
        // Peer declined -- Usage 000b or 001b in the Modified TS2.
        ctx.confirm_rx = 0;
        ctx.outcome = ModTsApOutcome::FallbackPcie;
    }
}

// C: mod_ts.h:ModTsApResolve
/// The consensus test, evaluated before the transition to Configuration.Complete (pp.430-431): both `confirm_tx` and
/// `confirm_rx` are required, on either Port, else fall back to PCIe unless already selected.
pub fn mod_ts_ap_resolve(ctx: &mut ModTsApCtx) -> ModTsApOutcome {
    if ctx.confirm_tx != 0 && ctx.confirm_rx != 0 {
        ctx.outcome = ModTsApOutcome::Selected;
    } else if ctx.outcome != ModTsApOutcome::Selected {
        ctx.outcome = ModTsApOutcome::FallbackPcie;
    }

    ctx.outcome
}
