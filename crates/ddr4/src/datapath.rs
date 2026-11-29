// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Burst descriptors of the data path. Features (CRC, MPR, write leveling, PDA, ...) receive these before the core
//! schedules a read or commits a write and may rewrite them.

use crate::pins::Bits;

/// A read burst about to be scheduled on DQ/DQS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadBurst {
    /// CK rising-edge index of the RD command.
    pub cmd_cycle: u64,
    pub bg: u32,
    pub ba: u32,
    pub row: u32,
    /// Starting column (A9..A0).
    pub col: u32,
    /// Half-cycle index of beat 0 (2 x CK rising-edge index of RL; odd = falling edge).
    pub start_half: u64,
    /// DQ per beat (4 beats for BC4, 8 for BL8; a feature may lengthen it).
    pub dq: Vec<Bits>,
    /// DBI_n per beat and byte lane (driven only when `drive_dbi`).
    pub dbi_n: Vec<Bits>,
    pub drive_dbi: bool,
    /// Read preamble in clocks (1 or 2, MR4 A11).
    pub preamble: u32,
}

/// One captured write beat of one strobe lane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Beat {
    pub dq: Bits,
    pub dm_n: Bits,
    /// Time of the DQS crossing that captured it.
    pub t_ps: u64,
    /// DQ/DM changed at the capturing DQS edge (setup/hold, stored X).
    pub setup_hold: bool,
    /// DQ bits (lane bit positions as in `PinsIn::dq`) that violated the Rx mask / TdIPW at this beat (stored X, `crate::eye`).
    pub x_dq: u32,
    /// DM_n / DBI_n violated the Rx mask at this beat.
    pub x_dm: bool,
}

/// A write burst being captured (and, at completion, committed).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteBurst {
    pub cmd_cycle: u64,
    pub bg: u32,
    pub ba: u32,
    pub row: u32,
    pub col: u32,
    /// Beats expected (8 = BL8, 4 = BC4; a feature may change it in `Feature::on_write_command`, e.g. CRC).
    pub nbeats: u32,
    /// MR0 BC4 fixed (internal write 2 clocks after WL instead of 4).
    pub bc4_fixed: bool,
    /// CK rising-edge index at which beat 0's DQS rising edge is due (command + WL).
    pub first_cycle: u64,
    /// Captured beats per strobe lane (x16: lane 0 = DQSL/DQL, lane 1 = DQSU/DQU).
    pub beats: Vec<Vec<Option<Beat>>>,
    /// The access itself violated a rule (tRCD, state, ...): the burst stores X.
    pub poisoned: bool,
    /// Strobe timing was violated (tDQSS, tDSS, ...): the burst stores X (§4.25.7).
    pub strobe_bad: bool,
    /// Extra DQS edges mapped to an already-captured beat.
    pub duplicate: bool,
}

impl WriteBurst {
    /// Index of the CK rising edge at which the burst is finalized (one clock after the postamble).
    pub fn finalize_cycle(&self) -> u64 {
        self.first_cycle + (self.nbeats as u64).div_ceil(2) + 1
    }
    /// End of the burst for tWR/tWTR (Table 170 note 1: WL + 4 for BL8/BC4 OTF, WL + 2 for BC4 fixed).
    pub fn internal_end_cycle(&self) -> u64 {
        self.first_cycle + if self.bc4_fixed { 2 } else { 4 }
    }
}
