// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Write burst descriptors of the data path (JESD79-3F §4.14).

use crate::pins::Bits;

/// One captured write beat of one strobe lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub dq: Bits,
    pub dm: Bits,
    /// Time of the DQS crossing that captured it.
    pub t_ps: u64,
    /// DQ/DM changed at the capturing DQS edge (setup/hold, stored X).
    pub setup_hold: bool,
    /// DQ bits (lane bit positions as in `PinsIn::dq`) that violated tDS / tDH / tDIPW at this beat (stored X, `crate::eye`).
    pub x_dq: u32,
    /// DM violated the eye at this beat.
    pub x_dm: bool,
}

/// A write burst being captured (and, at completion, committed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteBurst {
    pub cmd_cycle: u64,
    pub ba: u32,
    pub row: u32,
    pub col: u32,
    /// Beats expected (8 = BL8, 4 = BC4).
    pub nbeats: u32,
    /// MR0 BC4 fixed (internal write 2 clocks after WL instead of 4).
    pub bc4_fixed: bool,
    /// CK rising-edge index at which beat 0's DQS rising edge is due (command + WL).
    pub first_cycle: u64,
    /// Captured beats per strobe lane (x16: lane 0 = DQSL/DQL, lane 1 = DQSU/DQU).
    pub beats: Vec<Vec<Option<Beat>>>,
    /// The access itself violated a rule (tRCD, state, ...): the burst stores X.
    pub poisoned: bool,
    /// Strobe timing was violated (tDQSS, tDSS, ...): the burst stores X (§4.14.2.3).
    pub strobe_bad: bool,
    /// Extra DQS edges mapped to an already-captured beat.
    pub duplicate: bool,
}

impl WriteBurst {
    /// Index of the CK rising edge at which the burst is finalized (one clock after the postamble).
    pub fn finalize_cycle(&self) -> u64 {
        self.first_cycle + (self.nbeats as u64).div_ceil(2) + 1
    }
    /// End of the burst for tWR/tWTR (Table 3 note 1 / Table 68 note 18: WL + 4 for BL8 and BC4 on the fly, WL + 2 for BC4 fixed).
    pub fn internal_end_cycle(&self) -> u64 {
        self.first_cycle + if self.bc4_fixed { 2 } else { 4 }
    }
}
