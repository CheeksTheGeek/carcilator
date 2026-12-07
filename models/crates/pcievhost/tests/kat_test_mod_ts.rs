// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_mod_ts.c`: Modified TS1/TS2 Ordered Set and Alternate Protocol Negotiation KAT. Same vectors, same
//! expected values; the `ok &=` accumulations of the C become one assertion per condition.

use pcievhost::consts;
use pcievhost::mod_ts::*;

const COM: i32 = consts::COM as i32;
const TS1_ID: i32 = consts::TS1_ID as i32;

// Literal spec-derived constants, written out independently of the constants under test (Table 4-27 pp.421-423, Table 4-30
// p.430, pp.414-415).
const SPEC_S4_FLIT_MODE_SUP: i32 = 0x01;
const SPEC_S4_RATES_SUPPORTED: i32 = 0x3E;
const SPEC_S4_UPCONFIG_L0P: i32 = 0x40;
const SPEC_S4_RESERVED: i32 = 0x80;

const SPEC_S5_EQ_BYPASS_NRZ: i32 = 0x01;
const SPEC_S5_NO_EQ_NEEDED: i32 = 0x02;
const SPEC_S5_RESERVED_3_2: i32 = 0x0C;
const SPEC_S5_RETIMER_PRESENT: i32 = 0x10;
const SPEC_S5_TWO_RETIMERS: i32 = 0x20;
const SPEC_S5_MARKER_11B: i32 = 0xC0;

const SPEC_W89_USAGE_MASK: u32 = 0x0007;
const SPEC_W89_INFO1_MASK: u32 = 0xFFF8;
const SPEC_W89_APSTATUS_MASK: u32 = 0x0018;
const SPEC_W89_APDETAILS_MASK: u32 = 0xFFE0;

const SPEC_USAGE_PCIE_ONLY: u32 = 0x0; // "000b  PCIe protocol only"
const SPEC_USAGE_TS_MESSAGE: u32 = 0x1; // "001b  ... vendor defined Training Set Messages"
const SPEC_USAGE_ALT_PROTOCOL: u32 = 0x2; // "010b  Alternate Protocol Negotiation"

const SPEC_APSTATUS_NO_ANSWER: u32 = 0x0; // "00b ... does not have an answer ... yet"
const SPEC_APSTATUS_UNSUP: u32 = 0x1; // "01b ... does not support the requested protocol"
const SPEC_APSTATUS_SUPPORTED: u32 = 0x2; // "10b ... supports the requested protocol"

const SPEC_ELBC_11B: u32 = 0x3; // "11b  Modified TS1/TS2 Ordered Sets supported"

fn zeroed() -> ModTs {
    ModTs::default()
}

/// Test 1: every constant in `mod_ts` agrees with the literal spec value.
#[test]
fn symbol_bit_positions_match_literal_table_4_27_and_4_30_values() {
    // Symbol indices -- Table 4-27 left column.
    assert_eq!(MODTS_SYM_COM, 0);
    assert_eq!(MODTS_SYM_LINK_NUM, 1);
    assert_eq!(MODTS_SYM_LANE_NUM, 2);
    assert_eq!(MODTS_SYM_N_FTS, 3);
    assert_eq!(MODTS_SYM_RATE_ID, 4);
    assert_eq!(MODTS_SYM_TRAIN_EQ_CTL, 5);
    assert_eq!(MODTS_SYM_ID_LO, 6);
    assert_eq!(MODTS_SYM_ID_HI, 7);
    assert_eq!(MODTS_SYM_INFO1_LO, 8);
    assert_eq!(MODTS_SYM_INFO1_HI, 9);
    assert_eq!(MODTS_SYM_VENDOR_LO, 10);
    assert_eq!(MODTS_SYM_VENDOR_HI, 11);
    assert_eq!(MODTS_SYM_INFO2_0, 12);
    assert_eq!(MODTS_SYM_INFO2_1, 13);
    assert_eq!(MODTS_SYM_INFO2_2, 14);
    assert_eq!(MODTS_SYM_PARITY, 15);
    assert_eq!(MODTS_SYM_COUNT, 16);

    // "Bit-wise even parity of Symbols 4 through 14" (p.423).
    assert_eq!(MODTS_PARITY_FIRST, 4);
    assert_eq!(MODTS_PARITY_LAST, 14);

    // Symbol 4 -- p.421.
    assert_eq!(MODTS_RATE_FLIT_MODE_SUP, SPEC_S4_FLIT_MODE_SUP);
    assert_eq!(MODTS_RATE_SUPPORTED_MASK, SPEC_S4_RATES_SUPPORTED);
    assert_eq!(MODTS_RATE_UPCONFIG_L0P, SPEC_S4_UPCONFIG_L0P);
    assert_eq!(MODTS_RATE_RSVD_MASK, SPEC_S4_RESERVED);

    // Symbol 5 -- p.422.
    assert_eq!(MODTS_CTL_EQ_BYPASS_NRZ, SPEC_S5_EQ_BYPASS_NRZ);
    assert_eq!(MODTS_CTL_NO_EQ_NEEDED, SPEC_S5_NO_EQ_NEEDED);
    assert_eq!(MODTS_CTL_RSVD_MASK, SPEC_S5_RESERVED_3_2);
    assert_eq!(MODTS_CTL_RETIMER_PRESENT, SPEC_S5_RETIMER_PRESENT);
    assert_eq!(MODTS_CTL_TWO_RETIMERS, SPEC_S5_TWO_RETIMERS);
    assert_eq!(MODTS_CTL_MARKER, SPEC_S5_MARKER_11B);

    // The eight Symbol 5 bit definitions must tile the byte exactly once.
    assert_eq!(
        SPEC_S5_EQ_BYPASS_NRZ | SPEC_S5_NO_EQ_NEEDED | SPEC_S5_RESERVED_3_2 | SPEC_S5_RETIMER_PRESENT | SPEC_S5_TWO_RETIMERS | SPEC_S5_MARKER_11B,
        0xFF
    );

    // Symbol 8-9 word -- p.422 / Table 4-30 p.430.
    assert_eq!(MODTS_USAGE_MASK, SPEC_W89_USAGE_MASK);
    assert_eq!(MODTS_INFO1_MASK, SPEC_W89_INFO1_MASK);
    assert_eq!(MODTS_APSTATUS_MASK, SPEC_W89_APSTATUS_MASK);
    assert_eq!(MODTS_APDETAILS_MASK, SPEC_W89_APDETAILS_MASK);
    assert_eq!(MODTS_INFO1_WIDTH, 13); // bits 15:3
    assert_eq!(MODTS_APDETAILS_WIDTH, 11); // bits 15:5
    assert_eq!(MODTS_INFO2_WIDTH, 24); // Symbols 12,13,14

    // Usage and Status encodings -- p.422, p.430.
    assert_eq!(MODTS_USAGE_PCIE_ONLY, SPEC_USAGE_PCIE_ONLY);
    assert_eq!(MODTS_USAGE_TS_MESSAGE, SPEC_USAGE_TS_MESSAGE);
    assert_eq!(MODTS_USAGE_ALT_PROTOCOL, SPEC_USAGE_ALT_PROTOCOL);
    assert_eq!(MODTS_APSTATUS_TS1_UP_NO_ANSWER, SPEC_APSTATUS_NO_ANSWER);
    assert_eq!(MODTS_APSTATUS_TS1_UP_UNSUPPORTED, SPEC_APSTATUS_UNSUP);
    assert_eq!(MODTS_APSTATUS_TS1_UP_SUPPORTED, SPEC_APSTATUS_SUPPORTED);
    assert_eq!(MODTS_APSTATUS_TS2_CONFIRM, 0x0); // "00b ... protocol confirmation"

    // Enhanced Link Behavior Control -- pp.414-415.
    assert_eq!(TS_ELBC_MODIFIED_TS_SUPPORTED, SPEC_ELBC_11B);
    assert_eq!(TS_ELBC_MASK, 0xC0);
    assert_eq!(TS_ELBC_SHIFT, 6);

    // "it has not received two consecutive Modified TS1s" (p.430).
    assert_eq!(MODTS_UP_EVAL_CONSECUTIVE_TS1, 2);

    // Identifiers: D10.2 == 4Ah and D5.2 == 45h (pp.414-415, 421).
    assert_eq!(consts::TS1_ID, 0x4a);
    assert_eq!(consts::TS2_ID, 0x45);
}

/// Test 2: golden Ordered Set. The expected array is typed out from the spec tables; nothing in it is produced by the code
/// under test.
#[test]
fn encode_golden_modified_ts1_matches_hand_typed_table_4_27_bytes() {
    let mut ts = zeroed();
    let mut sym = [0i32; MODTS_SYM_COUNT];
    let mut expect = [0i32; MODTS_SYM_COUNT];

    ts.is_ts2 = 0; // Modified TS1
    ts.link_num = 0x03;
    ts.lane_num = 0x01;
    ts.n_fts = 0xFF;
    // Symbol 4: Flit Mode Supported (bit 0) + "1 1111b" Data Rates Supported in bits 5:1 -> 0x3F. Plus Link Upconfigure bit 6.
    ts.rate_id = 0x01 | (0x1F << 1) | 0x40;
    // Symbol 5: No Equalization Needed (bit 1) + Retimer Present (bit 4). Bits 7:6 are added by the encoder.
    ts.train_ctl = 0x02 | 0x10;
    ts.usage = 0x2; // 010b Alternate Protocol Negotiation
    // Symbol 8-9: Status 10b at bits 4:3, Details 0x2A5 at bits 15:5. Word = (0x2<<3) | (0x2A5<<5) = 0x54B0.
    ts.info1 = 0x54B0 >> 3;
    ts.vendor_id = 0xBEEF;
    ts.info2 = 0x123456;

    mod_ts_encode(&ts, &mut sym);

    expect[0] = COM; // "COM (K28.5) for Symbol alignment."
    expect[1] = 0x03; // Link Number
    expect[2] = 0x01; // Lane Number within Link
    expect[3] = 0xFF; // N_FTS
    expect[4] = 0x7F; // 0x3F rates+flit | 0x40 upconfigure; bit 7 Reserved -> 0
    expect[5] = 0xD2; // 0x02 No-EQ | 0x10 Retimer | 0xC0 bits 7:6 = 11b
    expect[6] = 0x4a; // TS1 Identifier D10.2
    expect[7] = 0x4a;
    expect[8] = 0xB2; // word 0x54B0 | usage 0x2 -> 0x54B2, low byte
    expect[9] = 0x54; // high byte
    expect[10] = 0xEF; // Alternate Protocol Vendor ID 0xBEEF, little endian
    expect[11] = 0xBE;
    expect[12] = 0x56; // Modified TS Information 2 0x123456, little endian
    expect[13] = 0x34;
    expect[14] = 0x12;

    // Symbol 15 = Symbol 4 ^ ... ^ Symbol 14, computed here from the hand-written expected bytes.
    let mut parity = 0;
    for e in &expect[4..=14] {
        parity ^= e;
    }
    expect[15] = parity;

    assert_eq!(sym, expect);

    // Independent hand-computed constant: 0x7F^0xD2^0x4a^0x4a^0xB2^0x54^0xEF^0xBE^0x56^0x34^0x12 = 0x6A
    assert_eq!(expect[15], 0x6A);
    assert_eq!(sym[15], 0x6A);
}

/// Test 3: the p.423 little-endian worked example, verbatim.
#[test]
fn multi_symbol_fields_use_the_p423_little_endian_placement() {
    let mut sym = [0i32; MODTS_SYM_COUNT];

    // --- Usage bit 0 must land in Symbol 8 bit 0 ---
    let mut ts = zeroed();
    ts.usage = 0x1;
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8] & 0x01, 0x01);
    assert_eq!(sym[8] & 0xFE, 0x00);
    assert_eq!(sym[9], 0x00);

    // --- Usage bit 2 must land in Symbol 8 bit 2 ---
    let mut ts = zeroed();
    ts.usage = 0x4;
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8] & 0x04, 0x04);
    assert_eq!(sym[9], 0x00);

    // --- Info 1 bit 0 must land in Symbol 8 bit 3 ---
    let mut ts = zeroed();
    ts.usage = 0x2; // Alt Protocol, so Sym 10-14 are live
    ts.info1 = 0x0001;
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8] & 0x08, 0x08);
    assert_eq!(sym[9], 0x00);

    // --- Info 1 bit 12 must land in Symbol 9 bit 7 ---
    let mut ts = zeroed();
    ts.usage = 0x2;
    ts.info1 = 1u32 << 12;
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[9] & 0x80, 0x80);
    assert_eq!(sym[9] & 0x7F, 0x00);
    assert_eq!(sym[8] & 0xF8, 0x00);

    // --- 16-bit Vendor ID and 24-bit Info 2 are little endian too ---
    let mut ts = zeroed();
    ts.usage = 0x2;
    ts.vendor_id = 0x1234;
    ts.info2 = 0xABCDEF;
    mod_ts_encode(&ts, &mut sym);
    assert!(sym[10] == 0x34 && sym[11] == 0x12);
    assert!(sym[12] == 0xEF && sym[13] == 0xCD && sym[14] == 0xAB);
}

/// Test 3b: Table 4-30 field placement pinned to LITERAL Symbol bytes (a pack/unpack pair is self-consistent under a wrong
/// shift, so the packed result is driven out through the encoder).
#[test]
fn table_4_30_status_and_details_pinned_to_literal_symbol_bytes() {
    let mut sym = [0i32; MODTS_SYM_COUNT];
    let alt = SPEC_USAGE_ALT_PROTOCOL;

    // --- Alternate Protocol Negotiation Status occupies word bits 4:3 ---
    let mut ts = zeroed();
    ts.usage = alt;
    ts.info1 = mod_ts_info1_from_alt_proto(0x1, 0);
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8], alt as i32 | 0x08);
    assert_eq!(sym[9], 0x00);

    let mut ts = zeroed();
    ts.usage = alt;
    ts.info1 = mod_ts_info1_from_alt_proto(0x2, 0);
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8], alt as i32 | 0x10);
    assert_eq!(sym[9], 0x00);

    // --- Alternate Protocol Details occupies word bits 15:5 ---
    let mut ts = zeroed();
    ts.usage = alt;
    ts.info1 = mod_ts_info1_from_alt_proto(0, 0x001);
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8], alt as i32 | 0x20);
    assert_eq!(sym[9], 0x00);

    // Details bit 10 (the top of the 11-bit field) -> word bit 15 -> Symbol 9 bit 7.
    let mut ts = zeroed();
    ts.usage = alt;
    ts.info1 = mod_ts_info1_from_alt_proto(0, 1u32 << 10);
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8], alt as i32);
    assert_eq!(sym[9], 0x80);

    // --- combined: Usage 010b, Status 10b, Details 0x2A5 -> word 0x54B2 ---
    let mut ts = zeroed();
    ts.usage = alt;
    ts.info1 = mod_ts_info1_from_alt_proto(0x2, 0x2A5);
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8], 0xB2);
    assert_eq!(sym[9], 0x54);

    // --- an 11-bit Details of all ones must fill word bits 15:5 exactly: word = 0xFFE2 ---
    let mut ts = zeroed();
    ts.usage = alt;
    ts.info1 = mod_ts_info1_from_alt_proto(0, 0x7FF);
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[8], 0xE2);
    assert_eq!(sym[9], 0xFF);

    // --- and the decode direction, pinned from literal Symbol bytes in ---
    let mut src = zeroed();
    src.usage = alt;
    let mut raw = [0i32; MODTS_SYM_COUNT];
    mod_ts_encode(&src, &mut raw);

    // Hand-place word 0x54B2 into Symbols 8 and 9, then re-parity.
    raw[8] = 0xB2;
    raw[9] = 0x54;
    raw[15] = mod_ts_parity(&raw);

    let mut got = zeroed();
    assert_eq!(mod_ts_decode(&raw, &mut got), 1);
    assert_eq!(got.usage, alt);
    assert_eq!(mod_ts_ap_status(got.info1), 0x2); // bits 4:3
    assert_eq!(mod_ts_ap_details(got.info1), 0x2A5); // bits 15:5
}

/// Test 4: Modified TS Symbol 5 is NOT an ordinary TS Symbol 5.
#[test]
fn modified_ts_symbol5_vs_ts1_symbol5_do_not_share_meaning() {
    let byte: i32 = 0xC3;

    // Modified TS reading (p.422).
    assert_ne!(byte & MODTS_CTL_EQ_BYPASS_NRZ, 0); // bit 0 set
    assert_ne!(byte & MODTS_CTL_NO_EQ_NEEDED, 0); // bit 1 set
    assert_eq!(byte & MODTS_CTL_MARKER, MODTS_CTL_MARKER);

    // Ordinary TS reading of the SAME byte (p.414).
    assert_ne!(byte as i64 & consts::TS_CNTL_HOT_RESET, 0); // bit 0 = Hot Reset
    assert_ne!(byte as i64 & consts::TS_CNTL_DISABLE_LINK, 0); // bit 1 = Disable Link

    // The positions genuinely collide.
    assert_eq!(MODTS_CTL_EQ_BYPASS_NRZ as i64, consts::TS_CNTL_HOT_RESET);
    assert_eq!(MODTS_CTL_NO_EQ_NEEDED as i64, consts::TS_CNTL_DISABLE_LINK);

    // Compliance Receive (TS1 bit 4, p.414) sits exactly where the Modified TS puts Retimer Present (p.422).
    assert_eq!(MODTS_CTL_RETIMER_PRESENT as i64, consts::TS_CNTL_COMPLIANCE_RX);

    // Enhanced Link Behavior Control round-trip on an ordinary TS byte.
    assert_eq!(ts_elbc_field(0xC0), SPEC_ELBC_11B);
    assert_eq!(ts_elbc_modified_ts_supported(0xC0), 1);
    assert_eq!(ts_elbc_modified_ts_supported(0x80), 0); // 10b, "not supported"
    assert_eq!(ts_elbc_modified_ts_supported(0x40), 0); // 01b, "not supported"
    assert_eq!(ts_elbc_modified_ts_supported(0x00), 0); // 00b, "not supported"

    // TsElbcEncode() must not disturb bits 5:0 -- and with 00b it is a byte-identical no-op.
    assert_eq!(ts_elbc_encode(0x15, TS_ELBC_MODIFIED_TS_SUPPORTED), 0xD5);
    assert_eq!(ts_elbc_encode(0x15, TS_ELBC_FULL_EQ_REQUIRED), 0x15);
}

/// Test 5: encode/decode round-trip and decode rejection rules.
#[test]
fn decode_round_trip_rejection_rules_and_reserved_bit_handling() {
    let mut ts = zeroed();
    let mut got = zeroed();
    let mut sym = [0i32; MODTS_SYM_COUNT];

    ts.is_ts2 = 1; // Modified TS2
    ts.link_num = 0x11;
    ts.lane_num = 0x07;
    ts.n_fts = 0x40;
    ts.rate_id = 0x3F;
    ts.train_ctl = MODTS_CTL_TWO_RETIMERS;
    ts.usage = MODTS_USAGE_ALT_PROTOCOL;
    ts.info1 = 0x0155;
    ts.vendor_id = 0xCAFE;
    ts.info2 = 0x00FF01;

    mod_ts_encode(&ts, &mut sym);

    assert_eq!(mod_ts_decode(&sym, &mut got), 1);
    assert_eq!(got.is_ts2, 1);
    assert_eq!(got.link_num, 0x11);
    assert_eq!(got.lane_num, 0x07);
    assert_eq!(got.n_fts, 0x40);
    assert_eq!(got.rate_id, 0x3F);
    assert_eq!(got.usage, MODTS_USAGE_ALT_PROTOCOL);
    assert_eq!(got.info1, 0x0155);
    assert_eq!(got.vendor_id, 0xCAFE);
    assert_eq!(got.info2, 0x00FF01);
    // The 11b marker must survive into the decoded control byte.
    assert_eq!(got.train_ctl & 0xC0, 0xC0);
    // Modified TS2 Symbols 6 and 7 both carry D5.2 == 45h (p.422).
    assert!(sym[6] == 0x45 && sym[7] == 0x45);

    // --- rejection: Symbol 0 is not COM ---
    mod_ts_encode(&ts, &mut sym);
    sym[0] = 0x00;
    assert_eq!(mod_ts_decode(&sym, &mut got), 0);

    // --- rejection: Symbol 5 bits 7:6 are not 11b (not a Modified TS) ---
    mod_ts_encode(&ts, &mut sym);
    sym[5] &= !0xC0;
    sym[15] = mod_ts_parity(&sym); // keep parity valid so ONLY the marker fails
    assert_eq!(mod_ts_decode(&sym, &mut got), 0);

    // --- rejection: Symbols 6 and 7 disagree ---
    mod_ts_encode(&ts, &mut sym);
    sym[7] = TS1_ID; // 6 says TS2, 7 says TS1
    sym[15] = mod_ts_parity(&sym);
    assert_eq!(mod_ts_decode(&sym, &mut got), 0);

    // --- rejection: bad parity (p.409) ---
    mod_ts_encode(&ts, &mut sym);
    sym[15] ^= 0x01;
    assert_eq!(mod_ts_decode(&sym, &mut got), 0);

    // --- acceptance: Reserved bits set must NOT invalidate the OS (p.410) ---
    mod_ts_encode(&ts, &mut sym);
    sym[4] |= SPEC_S4_RESERVED; // Symbol 4 bit 7, Reserved
    sym[5] |= SPEC_S5_RESERVED_3_2; // Symbol 5 bits 3:2, Reserved
    sym[15] = mod_ts_parity(&sym);
    assert_eq!(mod_ts_decode(&sym, &mut got), 1);

    // --- the encoder must nevertheless transmit 0s for those Reserved bits (p.410) ---
    ts.rate_id = 0xFF; // caller sets Reserved bit 7 too
    ts.train_ctl = 0xFF; // caller sets Reserved bits 3:2 too
    mod_ts_encode(&ts, &mut sym);
    assert_eq!(sym[4] & SPEC_S4_RESERVED, 0);
    assert_eq!(sym[5] & SPEC_S5_RESERVED_3_2, 0);

    // --- Symbols 10-14 are Reserved when Usage is 000b (p.423) ---
    let mut ts = zeroed();
    ts.usage = MODTS_USAGE_PCIE_ONLY;
    ts.vendor_id = 0xFFFF; // caller supplies junk
    ts.info2 = 0xFFFFFF;
    mod_ts_encode(&ts, &mut sym);
    assert!(sym[10] == 0 && sym[11] == 0);
    assert!(sym[12] == 0 && sym[13] == 0 && sym[14] == 0);
}

/// Test 6: consecutiveness rules (p.409).
#[test]
fn consecutive_os_and_cross_lane_symbol_8_14_identity_rules() {
    let mut ts = zeroed();
    let mut a = [0i32; MODTS_SYM_COUNT];
    let mut b = [0i32; MODTS_SYM_COUNT];

    ts.usage = MODTS_USAGE_ALT_PROTOCOL;
    ts.vendor_id = 0x1111;
    ts.info1 = 0x0055;
    ts.link_num = 4;
    ts.lane_num = 2;

    mod_ts_encode(&ts, &mut a);
    mod_ts_encode(&ts, &mut b);
    assert_eq!(mod_ts_consecutive(&a, &b), 1);

    // A difference in ANY Symbol breaks it, including Symbol 1 (Link Number).
    mod_ts_encode(&ts, &mut b);
    b[1] = 5;
    b[15] = mod_ts_parity(&b);
    assert_eq!(mod_ts_consecutive(&a, &b), 0);

    // "and the parity in Symbol 15 matches with the expected value"
    mod_ts_encode(&ts, &mut b);
    b[15] ^= 0xFF;
    assert_eq!(mod_ts_consecutive(&a, &b), 0);

    // "Symbols 8-14 must be identical ... across all Lanes of a Link."
    mod_ts_encode(&ts, &mut b);
    b[2] = 3; // different Lane Number is expected...
    b[15] = mod_ts_parity(&b);
    assert_eq!(mod_ts_symbols8_to14_identical(&a, &b), 1); // ...but the payload matches
    b[12] ^= 0x01; // now the payload differs
    assert_eq!(mod_ts_symbols8_to14_identical(&a, &b), 0);
}

/// Test 7: Alternate Protocol Negotiation -- the successful path.
#[test]
fn alt_proto_negotiation_request_10b_ts2_confirm_selected() {
    let mut dp = ModTsApCtx::default();
    let mut up = ModTsApCtx::default();
    let mut dp_ts1 = zeroed();
    let mut up_ts1 = zeroed();
    let mut dp_ts2 = zeroed();
    let mut up_ts2 = zeroed();

    const VENDOR: u32 = 0x8086;
    const DETAILS: u32 = 0x2A5; // 11 bits

    mod_ts_ap_init(&mut dp, 1, 1, VENDOR, DETAILS);
    mod_ts_ap_init(&mut up, 0, 1, VENDOR, DETAILS);

    // --- DP starts negotiation: Usage 010b, Status 00b (p.430) ---
    mod_ts_ap_build_ts1(&dp, &mut dp_ts1);
    assert_eq!(dp_ts1.is_ts2, 0);
    assert_eq!(dp_ts1.usage, SPEC_USAGE_ALT_PROTOCOL);
    assert_eq!(mod_ts_ap_status(dp_ts1.info1), SPEC_APSTATUS_NO_ANSWER); // DP request 00b
    assert_eq!(mod_ts_ap_details(dp_ts1.info1), DETAILS);
    assert_eq!(dp_ts1.vendor_id, VENDOR);

    // --- FIRST Modified TS1 arrives at the UP: not yet two consecutive, so 00b with all 3 fields 0 (Table 4-30). ---
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    assert_eq!(up.consecutive_ts1, 1);
    mod_ts_ap_build_ts1(&up, &mut up_ts1);
    assert_eq!(mod_ts_ap_status(up_ts1.info1), SPEC_APSTATUS_NO_ANSWER);
    assert_eq!(up_ts1.vendor_id, 0);
    assert_eq!(mod_ts_ap_details(up_ts1.info1), 0);
    assert_eq!(up_ts1.info2, 0);
    assert_eq!(up.up_answered_supported, 0);
    // The UP must NOT be allowed to confirm yet.
    assert_eq!(mod_ts_ap_may_confirm(&up), 0);

    // --- SECOND consecutive Modified TS1: now it can evaluate and answers 10b reflecting what it received. ---
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    assert_eq!(up.consecutive_ts1, 2);
    mod_ts_ap_build_ts1(&up, &mut up_ts1);
    assert_eq!(up_ts1.usage, SPEC_USAGE_ALT_PROTOCOL);
    assert_eq!(mod_ts_ap_status(up_ts1.info1), SPEC_APSTATUS_SUPPORTED); // 10b
    assert_eq!(up_ts1.vendor_id, VENDOR);
    assert_eq!(mod_ts_ap_details(up_ts1.info1), DETAILS);
    assert_eq!(up.up_answered_supported, 1);
    assert_eq!(mod_ts_ap_may_confirm(&up), 1);

    // --- DP sees the 10b answer ---
    mod_ts_ap_observe_ts1(&mut dp, &up_ts1);
    assert_eq!(dp.dp_saw_supported, 1);
    assert_eq!(mod_ts_ap_may_confirm(&dp), 1);

    // --- Modified TS2 confirmation both ways (p.430) ---
    assert_eq!(mod_ts_ap_build_ts2(&mut dp, &mut dp_ts2), 1);
    assert_eq!(dp_ts2.is_ts2, 1);
    assert_eq!(dp_ts2.usage, SPEC_USAGE_ALT_PROTOCOL);
    assert_eq!(mod_ts_ap_status(dp_ts2.info1), 0x0); // "00b ... protocol confirmation"

    assert_eq!(mod_ts_ap_build_ts2(&mut up, &mut up_ts2), 1);
    assert_eq!(up_ts2.usage, SPEC_USAGE_ALT_PROTOCOL);

    mod_ts_ap_observe_ts2(&mut dp, &up_ts2);
    mod_ts_ap_observe_ts2(&mut up, &dp_ts2);

    // "No protocol is selected unless the Downstream Port sends and receives a protocol confirmation."
    assert_eq!(mod_ts_ap_resolve(&mut dp), ModTsApOutcome::Selected);
    assert_eq!(mod_ts_ap_resolve(&mut up), ModTsApOutcome::Selected);
}

/// Test 8: negotiation failure paths and PCIe fallback.
#[test]
fn alt_proto_negotiation_01b_usage_000b_response_and_fallback() {
    let mut dp = ModTsApCtx::default();
    let mut up = ModTsApCtx::default();
    let mut dp_ts1 = zeroed();
    let mut up_ts1 = zeroed();
    let mut ts2 = zeroed();

    const VENDOR: u32 = 0x8086;

    // --- UP does not support the requested protocol -> 01b (p.430) ---
    mod_ts_ap_init(&mut dp, 1, 1, VENDOR, 0x2A5);
    mod_ts_ap_init(&mut up, 0, 1, 0x1D9F, 0x2A5); // different Vendor ID

    mod_ts_ap_build_ts1(&dp, &mut dp_ts1);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1); // two consecutive -> can evaluate
    mod_ts_ap_build_ts1(&up, &mut up_ts1);
    assert_eq!(mod_ts_ap_status(up_ts1.info1), SPEC_APSTATUS_UNSUP); // 01b
    // "Alternate Protocol Vendor ID and Alternate Protocol Details reflect what it received. Modified TS Information 2 must
    //  be all 0s."
    assert_eq!(up_ts1.vendor_id, VENDOR);
    assert_eq!(up_ts1.info2, 0);
    assert_eq!(mod_ts_ap_may_confirm(&up), 0);

    // DP sees 01b -> cannot reach consensus -> falls back to PCIe (p.431).
    mod_ts_ap_observe_ts1(&mut dp, &up_ts1);
    assert_eq!(dp.dp_saw_supported, 0);
    assert_eq!(mod_ts_ap_may_confirm(&dp), 0);
    // A declining Modified TS2 must carry Usage 000b, not 010b.
    assert_eq!(mod_ts_ap_build_ts2(&mut dp, &mut ts2), 0);
    assert_eq!(ts2.usage, SPEC_USAGE_PCIE_ONLY);
    assert_eq!(ts2.vendor_id, 0);
    assert_eq!(mod_ts_ap_resolve(&mut dp), ModTsApOutcome::FallbackPcie);

    // --- Upstream Port answers unsupported Usage with 000b (p.429) ---
    mod_ts_ap_init(&mut up, 0, 0, 0, 0); // UP does not support alt protocol
    assert_eq!(mod_ts_ap_respond_usage(&up, SPEC_USAGE_ALT_PROTOCOL), SPEC_USAGE_PCIE_ONLY);
    assert_eq!(mod_ts_ap_respond_usage(&up, 0x5), SPEC_USAGE_PCIE_ONLY); // Reserved value
    assert_eq!(mod_ts_ap_respond_usage(&up, 0x7), SPEC_USAGE_PCIE_ONLY); // Reserved value
    mod_ts_ap_init(&mut up, 0, 1, VENDOR, 0x2A5); // UP does support it
    assert_eq!(mod_ts_ap_respond_usage(&up, SPEC_USAGE_ALT_PROTOCOL), SPEC_USAGE_ALT_PROTOCOL);
    assert_eq!(mod_ts_ap_respond_usage(&up, 0x6), SPEC_USAGE_PCIE_ONLY); // Reserved value

    // --- a non-consecutive run resets the evaluation counter ---
    mod_ts_ap_init(&mut dp, 1, 1, VENDOR, 0x2A5);
    mod_ts_ap_init(&mut up, 0, 1, VENDOR, 0x2A5);
    mod_ts_ap_build_ts1(&dp, &mut dp_ts1);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    assert_eq!(up.consecutive_ts1, 1);
    {
        let mut other = dp_ts1;
        other.vendor_id = 0x0001; // a DIFFERENT request arrives
        mod_ts_ap_observe_ts1(&mut up, &other);
        assert_eq!(up.consecutive_ts1, 1); // run restarted, not extended
        mod_ts_ap_build_ts1(&up, &mut up_ts1);
        assert_eq!(mod_ts_ap_status(up_ts1.info1), SPEC_APSTATUS_NO_ANSWER);
    }

    // --- a Modified TS1 that is not an Alternate Protocol OS breaks the run ---
    mod_ts_ap_init(&mut up, 0, 1, VENDOR, 0x2A5);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    assert_eq!(up.consecutive_ts1, 2);
    {
        let mut plain = dp_ts1;
        plain.usage = SPEC_USAGE_PCIE_ONLY;
        mod_ts_ap_observe_ts1(&mut up, &plain);
        assert_eq!(up.consecutive_ts1, 0);
    }

    // --- peer declines in Modified TS2 -> fallback even after a 10b answer ---
    mod_ts_ap_init(&mut dp, 1, 1, VENDOR, 0x2A5);
    mod_ts_ap_init(&mut up, 0, 1, VENDOR, 0x2A5);
    mod_ts_ap_build_ts1(&dp, &mut dp_ts1);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    mod_ts_ap_observe_ts1(&mut up, &dp_ts1);
    mod_ts_ap_build_ts1(&up, &mut up_ts1);
    mod_ts_ap_observe_ts1(&mut dp, &up_ts1);
    assert_eq!(mod_ts_ap_build_ts2(&mut dp, &mut ts2), 1); // DP is willing to confirm
    {
        let mut decline = zeroed();
        decline.is_ts2 = 1;
        decline.usage = SPEC_USAGE_PCIE_ONLY; // peer declines
        mod_ts_ap_observe_ts2(&mut dp, &decline);
    }
    assert_eq!(dp.confirm_rx, 0);
    assert_eq!(mod_ts_ap_resolve(&mut dp), ModTsApOutcome::FallbackPcie);
}
