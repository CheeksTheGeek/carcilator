// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The I2C timing parameter sets: UM10204 rev 7.0 Table 11 (Standard-mode, Fast-mode, Fast-mode Plus, section 6.1) and Table 13
//! (Hs-mode, section 6.2). All values are minimums unless the name says `max`, in picoseconds. Rise and fall times are not
//! simulated: the bus is an ideal wired-AND of the pull-low outputs, edges are instantaneous.

use crate::{NS, Ps, US};

/// Speed mode (and for Hs-mode the bus capacitance column of Table 13).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Standard,
    Fast,
    FastPlus,
    /// Hs-mode, Cb = 100 pF column of Table 13.
    Hs100,
    /// Hs-mode, Cb = 400 pF column of Table 13.
    Hs400,
}

/// One column of the timing tables (names as in UM10204).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub mode: Mode,
    /// fSCL max (Hz).
    pub f_scl_max_hz: u64,
    /// tHD;STA: hold time (repeated) START, from the SDA fall to the SCL fall.
    pub thd_sta: Ps,
    /// tLOW: LOW period of SCL.
    pub tlow: Ps,
    /// tHIGH: HIGH period of SCL.
    pub thigh: Ps,
    /// tSU;STA: set-up time for a repeated START, from the SCL rise to the SDA fall.
    pub tsu_sta: Ps,
    /// tSU;DAT: data set-up time, from the SDA change to the SCL rise.
    pub tsu_dat: Ps,
    /// Hs-mode only: tHD;DAT max (Table 13: 70 ns at 100 pF, 150 ns at 400 pF). Table 11's tHD;DAT minimum is 0 and cannot fail.
    pub thd_dat_max: Option<Ps>,
    /// F/S/Fm+ only: tVD;DAT max, from the SCL fall to the SDA data change (Table 11, with its note 3).
    pub tvd_dat_max: Option<Ps>,
    /// F/S/Fm+ only: tVD;ACK max, the same for the acknowledge bit.
    pub tvd_ack_max: Option<Ps>,
    /// tSU;STO: set-up time for STOP, from the SCL rise to the SDA rise.
    pub tsu_sto: Ps,
    /// tBUF: bus free time between a STOP and a START. Table 13 has no such row (0 here: not checked in Hs-mode).
    pub tbuf: Ps,
}

impl Timing {
    pub fn for_mode(mode: Mode) -> Timing {
        match mode {
            Mode::Standard => Timing {
                mode,
                f_scl_max_hz: 100_000,
                thd_sta: 4_000 * NS,
                tlow: 4_700 * NS,
                thigh: 4_000 * NS,
                tsu_sta: 4_700 * NS,
                tsu_dat: 250 * NS,
                thd_dat_max: None,
                tvd_dat_max: Some(3_450 * NS),
                tvd_ack_max: Some(3_450 * NS),
                tsu_sto: 4_000 * NS,
                tbuf: 4_700 * NS,
            },
            Mode::Fast => Timing {
                mode,
                f_scl_max_hz: 400_000,
                thd_sta: 600 * NS,
                tlow: 1_300 * NS,
                thigh: 600 * NS,
                tsu_sta: 600 * NS,
                tsu_dat: 100 * NS,
                thd_dat_max: None,
                tvd_dat_max: Some(900 * NS),
                tvd_ack_max: Some(900 * NS),
                tsu_sto: 600 * NS,
                tbuf: 1_300 * NS,
            },
            Mode::FastPlus => Timing {
                mode,
                f_scl_max_hz: 1_000_000,
                thd_sta: 260 * NS,
                tlow: 500 * NS,
                thigh: 260 * NS,
                tsu_sta: 260 * NS,
                tsu_dat: 50 * NS,
                thd_dat_max: None,
                tvd_dat_max: Some(450 * NS),
                tvd_ack_max: Some(450 * NS),
                tsu_sto: 260 * NS,
                tbuf: 500 * NS,
            },
            Mode::Hs100 => Timing {
                mode,
                f_scl_max_hz: 3_400_000,
                thd_sta: 160 * NS,
                tlow: 160 * NS,
                thigh: 60 * NS,
                tsu_sta: 160 * NS,
                tsu_dat: 10 * NS,
                thd_dat_max: Some(70 * NS),
                tvd_dat_max: None,
                tvd_ack_max: None,
                tsu_sto: 160 * NS,
                tbuf: 0,
            },
            Mode::Hs400 => Timing {
                mode,
                f_scl_max_hz: 1_700_000,
                thd_sta: 160 * NS,
                tlow: 320 * NS,
                thigh: 120 * NS,
                tsu_sta: 160 * NS,
                tsu_dat: 10 * NS,
                thd_dat_max: Some(150 * NS),
                tvd_dat_max: None,
                tvd_ack_max: None,
                tsu_sto: 160 * NS,
                tbuf: 0,
            },
        }
    }

    /// The shortest SCL period the mode allows (1 / fSCL max), rounded up to a ps.
    pub fn min_period(&self) -> Ps {
        1_000_000_000_000u64.div_ceil(self.f_scl_max_hz)
    }

    /// A conventional SCL pulse train at `hz` (at most fSCL max): LOW = tLOW min, HIGH = the rest of the period (at least tHIGH min).
    pub fn scl_at(&self, hz: u64) -> (Ps, Ps) {
        let period = 1_000_000_000_000u64 / hz.min(self.f_scl_max_hz).max(1);
        let low = self.tlow;
        (low, period.saturating_sub(low).max(self.thigh))
    }
}

/// Convenience: 1 us.
pub const fn us(n: u64) -> Ps {
    n * US
}
