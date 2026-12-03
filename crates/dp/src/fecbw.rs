// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 97.6 % bandwidth cap of a FEC-ready link (rule `DP-F14`; DP2 3.5.1.5, 2.2.1.4.2).
//!
//! DP2 3.5.1.5: "the DPTX shall not use more than 97.6% of the available link bandwidth for transmitting Stream Valid data link symbols and Stream Framing control link symbols after
//! it starts transmitting one or more stream(s) to avoid the link bandwidth oversubscription on FEC_DECODE_EN control link symbol sequence transmission." The text gives no
//! measurement window and no list of the symbols that count, so both are **defined here**:
//!
//! * a *counted* link cycle is every link symbol cycle that carries content: pixel data inside a transfer unit, the framing control symbols BS / BE / SS / SE (with SR and the BF
//!   fillers of an enhanced BS sequence), the VB-ID / Mvid / Maud triple and the payload of MSA packets and SDPs; *stuffing* (FS, FE, the dummy data between them and the dummy data
//!   of the blanking periods) and the FEC code groups (parity, FEC_PM, EN / DIS) are not counted but are link cycles (they take bandwidth);
//! * the measurement window is [`WINDOW`] link cycles, counted from the first BE of the first stream (non-overlapping windows; an incomplete window at the end of a run is not judged);
//! * a window passes when `counted * 1000 <= 976 * link cycles`, in integer arithmetic (the stream may use 7995 of 8192 cycles, not 7996).
//!
//! The rule applies once the DPTX set FEC_READY (00120h bit 0): a link that never prepared the DPRX for FEC has no FEC overhead to leave room for.

use crate::mutation::{lim, limu};

/// The measurement window in link cycles (defined here).
pub const WINDOW: u64 = 8192;
/// The cap in tenths of a percent (DP2 3.5.1.5: 97.6 %).
pub const CAP_PERMILLE: u64 = 976;

/// The largest number of counted cycles a window of `total` link cycles may hold.
pub fn max_counted(total: u64) -> u64 {
    total * lim("F_cap", CAP_PERMILLE as i64) as u64 / 1000
}

/// Window accounting of the stream's link cycles (fed by the main-link receiver).
#[derive(Default)]
pub struct FecBw {
    started: bool,
    total: u64,
    counted: u64,
    /// Complete windows `(counted, total)` the checker has not judged yet.
    pub closed: Vec<(u64, u64)>,
    /// Complete windows so far.
    pub windows: u64,
    /// The highest counted count of any complete window (statistics).
    pub peak: u64,
}

impl FecBw {
    pub fn new() -> FecBw {
        FecBw::default()
    }

    /// The first BE of a stream: the windows start here (the BE cycle is counted by the caller afterwards).
    pub fn start(&mut self) {
        if !self.started {
            self.started = true;
            self.total = 0;
            self.counted = 0;
        }
    }

    pub fn running(&self) -> bool {
        self.started
    }

    /// One link cycle of the Link Layer; `counted` says whether it carries Stream Valid data or Stream Framing control link symbols.
    pub fn cycle(&mut self, counted: bool) {
        if !self.started {
            return;
        }
        self.total += 1;
        self.counted += u64::from(counted);
        if self.total == limu("F_win", WINDOW) {
            self.closed.push((self.counted, self.total));
            self.windows += 1;
            self.peak = self.peak.max(self.counted);
            self.total = 0;
            self.counted = 0;
        }
    }

    /// A link cycle that is not a Link Layer cycle (FEC parity, FEC_PM, the EN / DIS sequences).
    pub fn other(&mut self) {
        self.cycle(false);
    }
}

/// Judge one complete window: `None` when it passes.
pub fn judge(counted: u64, total: u64) -> Option<String> {
    if counted > max_counted(total) {
        Some(format!("{counted} of {total} link cycles ({:.2} %) carry Stream Valid / Stream Framing symbols, at most {} ({} per mille)", counted as f64 * 100.0 / total as f64, max_counted(total), CAP_PERMILLE))
    } else {
        None
    }
}

/// A Rust stream generator of arbitrary fill (the second video generator the 97.6 % rule needs): `valid` valid symbols and `tu - valid` stuffing symbols per transfer unit of `tu`
/// link symbols per lane, every cycle of the stream as its counted flag, for `cycles` link cycles. FS / FE framing of the stuffing follows 2.2.1.4 (one stuffing symbol is FE alone).
/// Used by the unit tests; the SV source of the E2E (`FILLV`) is the same schedule on the wire.
pub fn fill_stream(tu: usize, valid: usize, cycles: usize) -> Vec<bool> {
    assert!((32..=64).contains(&tu) && valid <= tu);
    (0..cycles).map(|i| i % tu < valid).collect()
}

/// The valid symbols per transfer unit of the largest fill the cap allows.
pub fn max_valid_per_tu(tu: u64) -> u64 {
    max_counted(tu)
}
