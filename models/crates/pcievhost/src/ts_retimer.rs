// SPDX-License-Identifier: GPL-3.0-or-later
//! C: ts_retimer.h (header-only C). Port: group A3 (PORTING.md).
//!
//! Helpers for PCIe Retimer presence awareness: the Retimer Present / Two Retimers Present bits in TS2 Ordered Set Symbol 5
//! (Training Control, PCIe 6.0 p.419), and the Configuration.Complete "eight consecutive TS2 with identical Retimer Present"
//! latch (pp.475, 477) that drives the Retimer Presence Detected / Two Retimers Presence Detected bits of the Link Status 2
//! Register (p.1006), gated by the Link Capabilities 2 Supported bits (pp.999-1000).
//!
//! CAUTION: these bit positions are TS2-only. In a TS1 (p.414) bit 4 is Compliance Receive and bit 5 is Transmit Modified
//! Compliance Pattern in Loopback, so `TS_CNTL_COMPLIANCE_RX` must not be reused here; callers select by TS type.

use crate::types::MAX_LINK_WIDTH;
use crate::ltssm_rate::{ts_rate_id, TS_DATA_RATE_GEN1};

/// `TS2_CNTL_RETIMER_PRESENT`: Symbol 5 bit 4 (TS2 only).
pub const TS2_CNTL_RETIMER_PRESENT: i32 = 0x10;
/// `TS2_CNTL_TWO_RETIMERS`: Symbol 5 bit 5 (TS2 only).
pub const TS2_CNTL_TWO_RETIMERS: i32 = 0x20;
/// `TS2_CNTL_RETIMER_MASK`: Symbol 5 bits 5:4.
pub const TS2_CNTL_RETIMER_MASK: i32 = 0x30;

/// `LNKSTA2_RETIMER_DETECTED`: Link Status 2 bit 6 (default 0).
pub const LNKSTA2_RETIMER_DETECTED: u16 = 0x0040;
/// `LNKSTA2_TWO_RETIMERS_DETECTED`: Link Status 2 bit 7 (default 0).
pub const LNKSTA2_TWO_RETIMERS_DETECTED: u16 = 0x0080;

/// `LNKCAP2_RETIMER_DET_SUP`: Link Capabilities 2 bit 23.
pub const LNKCAP2_RETIMER_DET_SUP: u32 = 1u32 << 23;
/// `LNKCAP2_TWO_RETIMERS_DET_SUP`: Link Capabilities 2 bit 24.
pub const LNKCAP2_TWO_RETIMERS_DET_SUP: u32 = 1u32 << 24;

/// `TS_RETIMER_CONSECUTIVE_TS2`: the eight consecutive TS2 Ordered Sets of Configuration.Complete.
pub const TS_RETIMER_CONSECUTIVE_TS2: u8 = 8;

/// `TS_RETIMER_MAX_LANES` (the C header tracks `MAX_LINK_WIDTH`).
pub const TS_RETIMER_MAX_LANES: usize = MAX_LINK_WIDTH;

/// `TsRetimerLatch_t`: per-link latch state, one run-length tracker per lane (the spec qualifies on "any configured Lane").
/// Two independent runs are tracked: `rp_*` (Symbol 5 bit 4 alone) and `two_*` (bits 5:4 together); one shared counter would
/// be wrong because bit 5 toggling while bit 4 holds must break only the bits-5:4 run. The `Default` is all zero (C static
/// zero initial values / `TsRetimerLatchReset`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TsRetimerLatch {
    /// `rp_last`: last observed bit-4 value (0/1).
    pub rp_last: [u8; TS_RETIMER_MAX_LANES],
    /// `rp_run`: consecutive TS2 with that value.
    pub rp_run: [u8; TS_RETIMER_MAX_LANES],
    /// `rp_qual`: 1 = eight consecutive identical seen, value 1b.
    pub rp_qual: [u8; TS_RETIMER_MAX_LANES],
    /// `two_last`: last observed bits[5:4] value (0..3).
    pub two_last: [u8; TS_RETIMER_MAX_LANES],
    /// `two_run`.
    pub two_run: [u8; TS_RETIMER_MAX_LANES],
    /// `two_qual`: 1 = eight consecutive identical bits[5:4] seen, bit 5 set.
    pub two_qual: [u8; TS_RETIMER_MAX_LANES],
}

// C: ts_retimer.h:TsRetimerEncodeControl
/// Overlay the Retimer Present / Two Retimers Present bits onto a TS2 Symbol 5 Training Control byte. `rate_2p5` must be
/// non-zero only at 2.5 GT/s; both bits are Reserved at other rates (p.419), so the control byte is then left with them 0.
/// Only bits 5:4 are ever modified.
pub fn ts_retimer_encode_control(base_control: i32, retimer_present: i32, two_retimers: i32, rate_2p5: i32) -> i32 {
    let mut ctl = base_control & !TS2_CNTL_RETIMER_MASK;

    if rate_2p5 == 0 {
        // Reserved at every rate other than 2.5 GT/s -- transmit as 0b.
        return ctl;
    }

    if retimer_present != 0 {
        ctl |= TS2_CNTL_RETIMER_PRESENT;
    }
    if two_retimers != 0 {
        ctl |= TS2_CNTL_TWO_RETIMERS;
    }

    ctl
}

// C: ts_retimer.h:TsRetimerIsRate2p5
/// True when a TS data-rate identifier symbol denotes 2.5 GT/s (change-speed / change-auto bits masked off first).
pub fn ts_retimer_is_rate_2p5(rate_sym: i32) -> i32 {
    if ts_rate_id(rate_sym) == TS_DATA_RATE_GEN1 {
        1
    } else {
        0
    }
}

// C: ts_retimer.h:TsRetimerPresentFromControl
/// Decode Retimer Present from a received TS2 Symbol 5; 0 when the rate is not 2.5 GT/s (Reserved there).
pub fn ts_retimer_present_from_control(control: i32, rate_2p5: i32) -> i32 {
    if rate_2p5 != 0 && (control & TS2_CNTL_RETIMER_PRESENT) != 0 {
        1
    } else {
        0
    }
}

// C: ts_retimer.h:TsTwoRetimersFromControl
/// Decode Two Retimers Present from a received TS2 Symbol 5; 0 when the rate is not 2.5 GT/s (Reserved there).
pub fn ts_two_retimers_from_control(control: i32, rate_2p5: i32) -> i32 {
    if rate_2p5 != 0 && (control & TS2_CNTL_TWO_RETIMERS) != 0 {
        1
    } else {
        0
    }
}

// C: ts_retimer.h:TsRetimerLatchReset
/// Clear all run/qualification state. Called on entry to Configuration.Complete so Link Status 2 reflects "the most recent
/// Link negotiation" (p.1006).
pub fn ts_retimer_latch_reset(latch: &mut TsRetimerLatch) {
    for i in 0..TS_RETIMER_MAX_LANES {
        latch.rp_last[i] = 0;
        latch.rp_run[i] = 0;
        latch.rp_qual[i] = 0;
        latch.two_last[i] = 0;
        latch.two_run[i] = 0;
        latch.two_qual[i] = 0;
    }
}

// C: ts_retimer.h:TsRetimerLatchObserveTs2
/// Feed one received TS2 Symbol 5 control byte for one lane into the latch. A run is extended when the tracked field matches
/// the previous TS2 on that lane and restarted (at 1) otherwise. Once a run reaches eight AND the tracked value has the
/// relevant bit set, that lane is permanently qualified for this negotiation. A no-op when `rate_2p5` is 0 (Reserved bits) or
/// the lane is out of range.
pub fn ts_retimer_latch_observe_ts2(latch: &mut TsRetimerLatch, lane: i32, control: i32, rate_2p5: i32) {
    if lane < 0 || lane >= TS_RETIMER_MAX_LANES as i32 || rate_2p5 == 0 {
        return;
    }
    let lane = lane as usize;

    // --- Retimer Present, Symbol 5 bit 4 alone ---
    let rp: u8 = if control & TS2_CNTL_RETIMER_PRESENT != 0 { 1 } else { 0 };

    if latch.rp_run[lane] != 0 && latch.rp_last[lane] == rp {
        latch.rp_run[lane] = latch.rp_run[lane].saturating_add(1); // C: if (< 255) ++
    } else {
        latch.rp_last[lane] = rp;
        latch.rp_run[lane] = 1;
    }

    if latch.rp_run[lane] >= TS_RETIMER_CONSECUTIVE_TS2 && rp != 0 {
        latch.rp_qual[lane] = 1;
    }

    // --- Two Retimers Present, Symbol 5 bits 5:4 together ---
    let two: u8 = ((control & TS2_CNTL_RETIMER_MASK) >> 4) as u8;

    if latch.two_run[lane] != 0 && latch.two_last[lane] == two {
        latch.two_run[lane] = latch.two_run[lane].saturating_add(1); // C: if (< 255) ++
    } else {
        latch.two_last[lane] = two;
        latch.two_run[lane] = 1;
    }

    if latch.two_run[lane] >= TS_RETIMER_CONSECUTIVE_TS2 && (two as i32 & (TS2_CNTL_TWO_RETIMERS >> 4)) != 0 {
        latch.two_qual[lane] = 1;
    }
}

// C: ts_retimer.h:TsRetimerLinkStatus2
/// The Retimer Presence Detected (bit 6) / Two Retimers Presence Detected (bit 7) contribution to Link Status 2 from the
/// latch, given the Link Capabilities 2 Supported bits and the number of configured lanes. Returns only bits 6 and 7; both
/// are 0 when the corresponding Supported bit is clear (which keeps the feature off for every default simulation).
pub fn ts_retimer_link_status2(latch: &TsRetimerLatch, link_caps2: u32, configured_lanes: i32) -> u16 {
    let mut sta2: u16 = 0;
    let mut lanes = configured_lanes;

    if lanes > TS_RETIMER_MAX_LANES as i32 {
        lanes = TS_RETIMER_MAX_LANES as i32;
    }

    for i in 0..lanes {
        let i = i as usize;
        if (link_caps2 & LNKCAP2_RETIMER_DET_SUP) != 0 && latch.rp_qual[i] != 0 {
            sta2 |= LNKSTA2_RETIMER_DETECTED;
        }

        if (link_caps2 & LNKCAP2_TWO_RETIMERS_DET_SUP) != 0 && latch.two_qual[i] != 0 {
            sta2 |= LNKSTA2_TWO_RETIMERS_DETECTED;
        }
    }

    sta2
}
