// SPDX-License-Identifier: GPL-3.0-or-later
//! Port of `test/kat/test_ts_retimer.c`: Retimer presence awareness (TS2 Symbol 5 bits 4/5, the eight-consecutive-TS2 latch,
//! Link Status 2 gating on Link Capabilities 2). Same vectors, same expected values.

use pcievhost::consts;
use pcievhost::ltssm_rate::{TS_DATA_RATE_GEN1, TS_DATA_RATE_GEN2, TS_DATA_RATE_GEN3};
use pcievhost::ts_retimer::*;

// Literal spec-derived constants, written out independently of the constants under test.
//   p.419  TS2 Symbol 5 "Bit 4  Retimer Present bit"      -> 1 << 4 == 0x10
//   p.419  TS2 Symbol 5 "Bit 5  Two Retimers Present bit" -> 1 << 5 == 0x20
//   p.1006 Link Status 2 "6  Retimer Presence Detected"        -> 0x0040
//   p.1006 Link Status 2 "7  Two Retimers Presence Detected"   -> 0x0080
//   p.999  Link Cap 2  "23  Retimer Presence Detect Supported" -> 0x00800000
//   p.1000 Link Cap 2  "24  Two Retimers Presence Detect Sup." -> 0x01000000
const SPEC_TS2_SYM5_RETIMER_PRESENT: u32 = 0x10;
const SPEC_TS2_SYM5_TWO_RETIMERS: u32 = 0x20;
const SPEC_LNKSTA2_RETIMER_DET: u16 = 0x0040;
const SPEC_LNKSTA2_TWO_RETIMERS_DET: u16 = 0x0080;
const SPEC_LNKCAP2_RETIMER_DET_SUP: u32 = 0x0080_0000;
const SPEC_LNKCAP2_TWO_RET_DET_SUP: u32 = 0x0100_0000;

#[test]
fn bit_positions_match_literal_spec_values() {
    assert_eq!(TS2_CNTL_RETIMER_PRESENT, SPEC_TS2_SYM5_RETIMER_PRESENT as i32);
    assert_eq!(TS2_CNTL_TWO_RETIMERS, SPEC_TS2_SYM5_TWO_RETIMERS as i32);
    assert_eq!(TS2_CNTL_RETIMER_MASK, (SPEC_TS2_SYM5_RETIMER_PRESENT | SPEC_TS2_SYM5_TWO_RETIMERS) as i32);

    assert_eq!(LNKSTA2_RETIMER_DETECTED, SPEC_LNKSTA2_RETIMER_DET);
    assert_eq!(LNKSTA2_TWO_RETIMERS_DETECTED, SPEC_LNKSTA2_TWO_RETIMERS_DET);

    assert_eq!(LNKCAP2_RETIMER_DET_SUP, SPEC_LNKCAP2_RETIMER_DET_SUP);
    assert_eq!(LNKCAP2_TWO_RETIMERS_DET_SUP, SPEC_LNKCAP2_TWO_RET_DET_SUP);

    // p.475/p.477: "the eight consecutive TS2 Ordered Sets"
    assert_eq!(TS_RETIMER_CONSECUTIVE_TS2, 8);

    // The TS1 meaning of bit 4 (Compliance Receive, p.414) occupies the same POSITION as the TS2 Retimer Present bit.
    assert_eq!(consts::TS_CNTL_COMPLIANCE_RX, TS2_CNTL_RETIMER_PRESENT as i64);

    // A control byte carrying bit 5 must be within SendTs()'s legal range.
    assert!(TS2_CNTL_TWO_RETIMERS as i64 <= consts::TS_CNTL_MAX_VALUE);
}

#[test]
fn encode_control_exact_bytes_and_reserved_at_other_rates() {
    // 2.5 GT/s: bits defined. Base control 0x00.
    assert_eq!(ts_retimer_encode_control(0x00, 0, 0, 1), 0x00);
    assert_eq!(ts_retimer_encode_control(0x00, 1, 0, 1), 0x10); // Retimer Present only
    assert_eq!(ts_retimer_encode_control(0x00, 0, 1, 1), 0x20); // Two Retimers only
    assert_eq!(ts_retimer_encode_control(0x00, 1, 1, 1), 0x30); // both

    // Other Training Control bits pass through untouched.
    assert_eq!(ts_retimer_encode_control(0x0f, 0, 0, 1), 0x0f);
    assert_eq!(ts_retimer_encode_control(0x0f, 1, 0, 1), 0x1f);
    assert_eq!(ts_retimer_encode_control(0x0f, 1, 1, 1), 0x3f);

    // Bits 7:6 (Enhanced Link Behavior Control) preserved too.
    assert_eq!(ts_retimer_encode_control(0xc0, 1, 1, 1), 0xf0);

    // Stale bits in the base are cleared before the new value is applied, so encode is idempotent rather than sticky.
    assert_eq!(ts_retimer_encode_control(0x30, 0, 0, 1), 0x00);
    assert_eq!(ts_retimer_encode_control(0x3f, 0, 0, 1), 0x0f);

    // p.419: "Reserved in other data rates" -- at any non-2.5 GT/s rate both bits must be transmitted as 0b.
    assert_eq!(ts_retimer_encode_control(0x00, 1, 1, 0), 0x00);
    assert_eq!(ts_retimer_encode_control(0x0f, 1, 1, 0), 0x0f);

    // Rate classification: only the Gen1 (2.5 GT/s) identifier qualifies.
    assert_eq!(ts_retimer_is_rate_2p5(TS_DATA_RATE_GEN1), 1);
    assert_eq!(ts_retimer_is_rate_2p5(TS_DATA_RATE_GEN2), 0);
    assert_eq!(ts_retimer_is_rate_2p5(TS_DATA_RATE_GEN3), 0);
    // change-speed/auto signalling bits must not defeat the classification
    assert_eq!(ts_retimer_is_rate_2p5(TS_DATA_RATE_GEN1 | 0x80), 1);
}

#[test]
fn decode_of_symbol5_bits_4_and_5() {
    assert_eq!(ts_retimer_present_from_control(0x10, 1), 1);
    assert_eq!(ts_retimer_present_from_control(0x20, 1), 0); // bit 5 is not bit 4
    assert_eq!(ts_retimer_present_from_control(0x30, 1), 1);
    assert_eq!(ts_retimer_present_from_control(0x0f, 1), 0);

    assert_eq!(ts_two_retimers_from_control(0x20, 1), 1);
    assert_eq!(ts_two_retimers_from_control(0x10, 1), 0); // bit 4 is not bit 5
    assert_eq!(ts_two_retimers_from_control(0x30, 1), 1);

    // Reserved at other data rates -- a receiver must not interpret them.
    assert_eq!(ts_retimer_present_from_control(0x30, 0), 0);
    assert_eq!(ts_two_retimers_from_control(0x30, 0), 0);
}

/// Feed `n` TS2s with the given control byte on one lane.
fn feed(l: &mut TsRetimerLatch, lane: i32, control: i32, n: i32, rate2p5: i32) {
    for _ in 0..n {
        ts_retimer_latch_observe_ts2(l, lane, control, rate2p5);
    }
}

#[test]
fn latch_run_length_semantics() {
    let mut l = TsRetimerLatch::default();
    let caps = LNKCAP2_RETIMER_DET_SUP | LNKCAP2_TWO_RETIMERS_DET_SUP;

    // --- 7 consecutive is NOT enough; the 8th qualifies. ---
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, 0, 0x10, 7, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), 0x0000);
    ts_retimer_latch_observe_ts2(&mut l, 0, 0x10, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), SPEC_LNKSTA2_RETIMER_DET);

    // --- A broken run restarts the count. 7 set, one clear, 7 set = no latch. ---
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, 0, 0x10, 7, 1);
    ts_retimer_latch_observe_ts2(&mut l, 0, 0x00, 1);
    feed(&mut l, 0, 0x10, 7, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), 0x0000);
    ts_retimer_latch_observe_ts2(&mut l, 0, 0x10, 1); // now 8 in a row
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), SPEC_LNKSTA2_RETIMER_DET);

    // --- Eight consecutive ZEROES must NOT set the bit. p.475: the condition is "received the Retimer Present bit SET TO
    //     1b" in those eight. ---
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, 0, 0x00, 20, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), 0x0000);

    // --- Two Retimers: 8 consecutive with bits[5:4] == 11b sets BOTH bits, since bit 4 is also held set across the same
    //     eight. ---
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, 0, 0x30, 8, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), SPEC_LNKSTA2_RETIMER_DET | SPEC_LNKSTA2_TWO_RETIMERS_DET);

    // --- Independent run tracking. Bit 4 held set for 16 TS2s while bit 5 toggles every TS2: the bits[5:4] run never
    //     reaches 8, so Two Retimers must NOT latch, but the bit-4 run does reach 8, so Retimer Presence Detected MUST latch.
    //     A single shared counter would wrongly report 0x0000 here. ---
    ts_retimer_latch_reset(&mut l);
    for i in 0..16 {
        ts_retimer_latch_observe_ts2(&mut l, 0, if i & 1 != 0 { 0x30 } else { 0x10 }, 1);
    }
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), SPEC_LNKSTA2_RETIMER_DET);

    // --- Not at 2.5 GT/s: the bits are Reserved, so nothing latches. ---
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, 0, 0x30, 16, 0);
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), 0x0000);
}

#[test]
fn any_configured_lane_qualification() {
    let mut l = TsRetimerLatch::default();
    let caps = LNKCAP2_RETIMER_DET_SUP | LNKCAP2_TWO_RETIMERS_DET_SUP;

    // Lane 0 never qualifies (run broken every other TS2); lane 3 does. p.475: "any configured Lane received the Retimer
    // Present bit set to 1b".
    ts_retimer_latch_reset(&mut l);
    for i in 0..16 {
        ts_retimer_latch_observe_ts2(&mut l, 0, if i & 1 != 0 { 0x10 } else { 0x00 }, 1);
    }
    feed(&mut l, 3, 0x10, 8, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, 4), SPEC_LNKSTA2_RETIMER_DET);

    // ...but only if that lane is CONFIGURED. With a x1 link, lane 3 is not part of the configured Link.
    assert_eq!(ts_retimer_link_status2(&l, caps, 1), 0x0000);

    // Out-of-range lane indices are ignored rather than corrupting state.
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, TS_RETIMER_MAX_LANES as i32, 0x10, 8, 1);
    feed(&mut l, -1, 0x10, 8, 1);
    assert_eq!(ts_retimer_link_status2(&l, caps, TS_RETIMER_MAX_LANES as i32), 0x0000);
}

#[test]
fn link_capabilities2_supported_bit_gating() {
    let mut l = TsRetimerLatch::default();

    // Both conditions genuinely met on the wire...
    ts_retimer_latch_reset(&mut l);
    feed(&mut l, 0, 0x30, 8, 1);

    // ...but with LinkCaps2 == 0 (the model default) BOTH bits read 0b (p.1006): the default-OFF guarantee.
    assert_eq!(ts_retimer_link_status2(&l, 0, 4), 0x0000);

    // Only Retimer Presence Detect Supported -> only bit 6.
    assert_eq!(ts_retimer_link_status2(&l, LNKCAP2_RETIMER_DET_SUP, 4), SPEC_LNKSTA2_RETIMER_DET);

    // Only Two Retimers Presence Detect Supported -> only bit 7.
    assert_eq!(ts_retimer_link_status2(&l, LNKCAP2_TWO_RETIMERS_DET_SUP, 4), SPEC_LNKSTA2_TWO_RETIMERS_DET);

    // Both -> both.
    assert_eq!(
        ts_retimer_link_status2(&l, LNKCAP2_RETIMER_DET_SUP | LNKCAP2_TWO_RETIMERS_DET_SUP, 4),
        SPEC_LNKSTA2_RETIMER_DET | SPEC_LNKSTA2_TWO_RETIMERS_DET
    );

    // Unrelated LinkCaps2 bits must not enable anything.
    assert_eq!(ts_retimer_link_status2(&l, 0xfe7f_ffff, 4), 0x0000);

    // Reset clears the latch -- Link Status 2 reports "the most recent Link negotiation" (p.1006), not an older one.
    ts_retimer_latch_reset(&mut l);
    assert_eq!(ts_retimer_link_status2(&l, LNKCAP2_RETIMER_DET_SUP | LNKCAP2_TWO_RETIMERS_DET_SUP, 4), 0x0000);
}
