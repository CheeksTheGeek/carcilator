// SPDX-License-Identifier: GPL-3.0-or-later
//! C: gen6_nego.c/.h (Gen6 width/alt-protocol negotiation). Port: group A3 (PORTING.md).
//!
//! Movement V, Phases V + Y -- Gen6 link negotiation:
//!
//! * V: lane reversal + degradation: logical<->physical lane reversal mapping, and the fallback policy that downshifts WIDTH
//!   (failed lanes) and/or RATE (an unsustainable speed) to the best still-valid link configuration.
//! * Y: CXL alternate-protocol negotiation: both ends advertise a protocol bitmap (PCIe / CXL.io / CXL.cache / CXL.mem), the
//!   common set is selected, falling back to plain PCIe when there is no CXL overlap.
//!
//! Plus the Gen6 data-rate negotiation helper (min of the two ends' max rates; flit mode iff the result is Gen6+).

use crate::ltssm_rate::{gen_to_ts_rate, is_gen6_plus, ts_rate_to_gen, PcieGen};

/// `ALTP_PCIE`.
pub const ALTP_PCIE: u8 = 0x01;
/// `ALTP_CXL_IO`.
pub const ALTP_CXL_IO: u8 = 0x02;
/// `ALTP_CXL_CACHE`.
pub const ALTP_CXL_CACHE: u8 = 0x04;
/// `ALTP_CXL_MEM`.
pub const ALTP_CXL_MEM: u8 = 0x08;
/// `ALTP_CXL_ALL`.
pub const ALTP_CXL_ALL: u8 = ALTP_CXL_IO | ALTP_CXL_CACHE | ALTP_CXL_MEM;

/// `Gen6LinkConfig_t`: a negotiated link configuration.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gen6LinkConfig {
    /// `width`: negotiated lane count.
    pub width: i32,
    /// `tsRate`: negotiated TS data-rate encoding.
    pub ts_rate: i32,
}

// C: gen6_nego.c:Gen6NegotiateRate
/// Negotiated TS data rate = the slower of the two ends' advertised max rates.
pub fn gen6_negotiate_rate(local_max_ts_rate: i32, remote_max_ts_rate: i32) -> i32 {
    let a = ts_rate_to_gen(local_max_ts_rate);
    let b = ts_rate_to_gen(remote_max_ts_rate);
    let g = if a < b { a } else { b }; // slower of the two
    gen_to_ts_rate(g)
}

// C: gen6_nego.c:Gen6IsFlitMode
/// 1 if a negotiated TS rate runs in flit mode (Gen6+).
pub fn gen6_is_flit_mode(ts_rate: i32) -> i32 {
    if is_gen6_plus(ts_rate) {
        1
    } else {
        0
    }
}

// C: gen6_nego.c:Gen6LaneReverseMap
/// Physical lane carrying logical lane `logical` on a `width`-lane link when the far end is wired in reverse order:
/// `width - 1 - logical`.
pub fn gen6_lane_reverse_map(logical: i32, width: i32) -> i32 {
    let width = if width < 1 { 1 } else { width };
    width.wrapping_sub(1).wrapping_sub(logical)
}

// C: gen6_nego.c:Gen6LaneDeskew
/// Re-order `width` per-lane bytes from physical to logical order (or identity when `reversed` is 0). `in_` and `out` must
/// not alias (they cannot in Rust).
pub fn gen6_lane_deskew(in_: &[u8], out: &mut [u8], width: i32, reversed: i32) {
    for l in 0..width {
        out[l as usize] = if reversed != 0 { in_[(width - 1 - l) as usize] } else { in_[l as usize] };
    }
}

/// `kValidWidths`.
const K_VALID_WIDTHS: [i32; 6] = [16, 12, 8, 4, 2, 1];

// C: gen6_nego.c:Gen6BestWidth
/// Largest valid PCIe width (16/12/8/4/2/1) <= the count of usable contiguous low lanes implied by `lane_ok_mask` (bit i set
/// => lane i usable) and <= `desired_width`; 1 if none.
pub fn gen6_best_width(lane_ok_mask: u32, desired_width: i32) -> i32 {
    // count contiguous usable lanes from lane 0
    let mut contig = 0;
    for i in 0..32 {
        if lane_ok_mask & (1u32 << i) != 0 {
            contig += 1;
        } else {
            break;
        }
    }
    for &w in K_VALID_WIDTHS.iter() {
        if w <= contig && w <= desired_width {
            return w;
        }
    }
    1
}

// C: gen6_nego.c:Gen6RateDownshift
/// Next slower TS rate (Gen6->Gen5->...->Gen1), or the same at Gen1.
pub fn gen6_rate_downshift(ts_rate: i32) -> i32 {
    let g = match ts_rate_to_gen(ts_rate) {
        PcieGen::Gen1 => PcieGen::Gen1,
        PcieGen::Gen2 => PcieGen::Gen1,
        PcieGen::Gen3 => PcieGen::Gen2,
        PcieGen::Gen4 => PcieGen::Gen3,
        PcieGen::Gen5 => PcieGen::Gen4,
        PcieGen::Gen6 => PcieGen::Gen5,
        PcieGen::Gen7 => PcieGen::Gen6,
        PcieGen::Gen8 => PcieGen::Gen7,
    };
    gen_to_ts_rate(g)
}

// C: gen6_nego.c:Gen6Degrade
/// Compute the fallback config from a desired one: drop width to the usable lane count, and drop the rate one step if
/// `rate_sustainable` is 0. Never returns an invalid (zero-width) config.
pub fn gen6_degrade(desired: Gen6LinkConfig, lane_ok_mask: u32, rate_sustainable: i32) -> Gen6LinkConfig {
    let mut width = gen6_best_width(lane_ok_mask, desired.width);
    if width < 1 {
        width = 1;
    }
    let ts_rate = if rate_sustainable != 0 { desired.ts_rate } else { gen6_rate_downshift(desired.ts_rate) };
    Gen6LinkConfig { width, ts_rate }
}

// C: gen6_nego.c:Gen6AltProtoNegotiate
/// NON-CONFORMANT BY CONSTRUCTION -- a MODEL ARTEFACT, not PCIe. ANDs two advertisement bitmaps; the PCIe 6.0 spec has no such
/// operation (4.2.5.2, Table 4-30 p.430 is a request/answer exchange in Modified TS1/TS2, see `mod_ts`). Retained as the
/// default so existing simulations stay byte-identical; `test/kat/test_altproto_semantics.c` pins the observable difference.
pub fn gen6_alt_proto_negotiate(local_adv: u8, remote_adv: u8) -> u8 {
    let common = local_adv & remote_adv;
    if common & ALTP_CXL_ALL != 0 {
        return (common & ALTP_CXL_ALL) | ALTP_CXL_IO; // CXL.io implied
    }
    ALTP_PCIE // fall back to PCIe
}

// C: gen6_nego.c:Gen6CxlEnabled
/// 1 if the negotiated bitmap selects CXL (any CXL bit set).
pub fn gen6_cxl_enabled(negotiated: u8) -> i32 {
    if negotiated & ALTP_CXL_ALL != 0 {
        1
    } else {
        0
    }
}
