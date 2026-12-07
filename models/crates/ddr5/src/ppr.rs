// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Post package repair (JESD79-5 2020 Jul 4.29): the guard key, the repair state machine's types and the repair map.
//!
//! hPPR (permanent, MR23 OP[0]) and sPPR (volatile, MR23 OP[1]) are entered by an MRW to MR23, four MRWs to MR24 with the guard key
//! (Table 340), an ACT to the fail row, a WRA (hPPR) / WR (sPPR) whose data selects the device (all DQ low for 8 tCK = repair, all high
//! = not this device), a wait of tPGM, a PRE, tPGM_Exit, and the MRW that clears MR23. The repair takes effect at that exit.

/// MR24 guard key sequence, Table 340 (OP[7:0] of Seq1..Seq4).
pub const GUARD_KEYS: [u8; 4] = [0xcf, 0x73, 0xbb, 0x3b];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hard,
    Soft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// No PPR mode enabled (MR23 OP[1:0] = 0).
    Off,
    /// MR23 enabled: `n` correct guard keys received.
    Keys(u8),
    /// Guard key complete: the next command must be the ACT to the fail row.
    Armed,
    /// ACT issued to (`bank`, `row`): the next command must be the WR / WRA.
    Target { bank: usize, row: u32 },
    /// WR / WRA issued at `t_wr`; `exec` = the data selected this device (all DQ low); the PRE may follow after tPGM.
    Wrote { bank: usize, row: u32, t_wr: i64, exec: bool },
    /// PRE issued at `t_pre`: the repair is recognised after tPGM_Exit and the MRW that clears MR23.
    Closed { bank: usize, row: u32, t_pre: i64, exec: bool },
    /// The sequence was interrupted or out of order: the mode will not execute, commands are normal (4.29).
    Failed,
}

/// The repair state of one device.
#[derive(Clone, Debug)]
pub struct Ppr {
    pub kind: Option<Kind>,
    pub phase: Phase,
    /// hPPR (permanent, survives RESET_n): the repaired row of each flat bank (one resource per bank, MR54-MR57).
    pub hard: Vec<Option<u32>>,
    /// sPPR (volatile): the repaired (bank address, row) per bank group, replaced by a newer repair of the same group.
    pub soft: Vec<Option<(u32, u32)>>,
    /// When the PPR mode was left (MR23 -> 0) and which kind it was: the next valid command owes tPGMPST.
    pub t_exit: i64,
    pub exit_kind: Option<Kind>,
}

impl Ppr {
    pub fn new(banks: usize, bank_groups: usize) -> Ppr {
        Ppr { kind: None, phase: Phase::Off, hard: vec![None; banks], soft: vec![None; bank_groups], t_exit: i64::MIN / 4, exit_kind: None }
    }

    /// The physical row behind logical (`flat_bank`, `row`): a repaired row is served by a spare row of the same bank, modelled as a
    /// separate page (bit 31 / bit 30 of the row index; the spare rows start unknown).
    pub fn phys_row(&self, flat_bank: usize, bank_per_group: u32, row: u32) -> u32 {
        if self.hard[flat_bank] == Some(row) {
            return row | 1 << 31;
        }
        let (bg, ba) = (flat_bank as u32 / bank_per_group, flat_bank as u32 % bank_per_group);
        if self.soft[bg as usize] == Some((ba, row)) {
            return row | 1 << 30;
        }
        row
    }

    /// MR54..MR57 (Tables 127-130): bit k of MR(54 + n) is the hPPR resource of bank group 2n + k / 4, bank k % 4, 1 = available.
    pub fn resource_register(&self, n: u32, bank_groups: u32, bank_per_group: u32) -> u8 {
        let mut r = 0u8;
        for k in 0..8u32 {
            let (bg, ba) = (2 * n + k / 4, k % 4);
            if bg < bank_groups && ba < bank_per_group && self.hard[(bg * bank_per_group + ba) as usize].is_none() {
                r |= 1 << k;
            }
        }
        r
    }
}
