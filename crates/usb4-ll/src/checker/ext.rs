// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Checker rules of the second lane (README sections 12 .. 16): lane-to-lane skew (U4L-D1), unprompted Training restarts (U4L-D2), tTrainingAbort1 / 2 (U4L-D3) and
//! tTrainingError (U4L-D4) at Gen 2 / Gen 3. The state is kept apart from the first lane's checker; `Checker` calls the `ext_*` hooks.

use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct Ext {
    // ---- D1 lane skew
    pub(super) sk_start: [[u64; 3]; 2],
    pub(super) sk_act: [[bool; 3]; 2],
    pub(super) sk_dsk: [[u64; 3]; 2],
    /// A de-skew Ordered Set of this lane was compared already: the copies that follow (a Gen 3 pair, a second block) are ignored until another item arrives.
    pub(super) sk_skip: [[bool; 3]; 2],
    // ---- D2 .. D4 Gen 2 / Gen 3 training
    /// Time of the last line anomaly of direction `d` (an SLOS, an illegal sync, an unknown Ordered Set, an RS-FEC block that needed correction): the cause of a Training
    /// restart of the other direction's Port.
    pub(super) anom_t: [u64; 2],
    /// First SLOS1 of this Training (tTrainingAbort counts from here), 0 outside Training.
    pub(super) tr_enter: [u64; 2],
    /// First SLOS1 since the last Training.LOCK1 restart (tTrainingError counts from here).
    pub(super) tr_start: [u64; 2],
    pub(super) cl0_ever: [bool; 2],
    pub(super) asym: super::asym::AsymChk,
    pub(super) rxc: super::rxc::RxcChk,
    /// Time of the last uncorrectable RS-FEC block of direction `d` (0: none pending).
    pub(super) unc_t: [u64; 2],
    /// A Gen 4 Link Recovery that started because of an error: the Port that started it and the time of the first bit of its ELT_Recovery.
    pub(super) rec_err: Option<(usize, u64)>,
    pub(super) lp: super::lp4::Lp4,
    pub(super) arr: [super::arr::Arr; 2],
    pub(super) d3_late: [bool; 2],
    pub(super) d4_late: [bool; 2],
}

/// A restart of Training is caused by a line anomaly of the other direction within this time (defined here: the Port reacts in the unit of the anomaly; 20 us is far more
/// than the 800 ns tCLxResponse "time from detection of a Link error to sending the first SLOS" of Table 4-73 and covers a transmit queue of one RS-FEC block).
pub const RESTART_CAUSE_WINDOW: u64 = 20 * US;
/// A Port that has not disconnected this long after the minimum of tTrainingAbort1 / 2 is late (defined here: the specification gives a minimum only; the CTS waits for the
/// minimum, TD 4.033, and the Port of this model disconnects at the minimum).
pub const ABORT_LATE_FACTOR_NUM: u64 = 3;
pub const ABORT_LATE_FACTOR_DEN: u64 = 2;

impl Checker {
    // ---- D1 --------------------------------------------------------------------------------------------------------------------------------------

    /// Called for every lane unit: the first active unit of a lane after electrical idle or LFPS is a lane start.
    pub(super) fn ext_unit(&mut self, d: usize, l: usize, t: u64, w: &Word) {
        let active = matches!(w.kind, Kind::Blk | Kind::Fec | Kind::Set) || (w.kind == Kind::Raw && self.cfg.comp.is_none());
        if !active {
            self.ext.sk_act[d][l] = false;
            self.ext.sk_dsk[d][l] = 0;
            return;
        }
        if self.ext.sk_act[d][l] {
            return;
        }
        self.ext.sk_act[d][l] = true;
        self.ext.sk_start[d][l] = t;
        for k in 0..3 {
            if k != l && self.ext.sk_act[d][k] {
                let dt = t - self.ext.sk_start[d][k].min(t);
                // lanes that start more than 1 us apart start independently (the Lane Adapters of two lanes train separately)
                if dt <= US {
                    self.ext_skew_check(d, t, dt, "start of the lanes");
                }
            }
        }
    }

    fn ext_skew_check(&mut self, d: usize, t: u64, skew: u64, what: &str) {
        if skew > LANE_TO_LANE_SKEW_TX_MAX + self.cfg.tol {
            self.flag(Rule::TxSkew, t, format!("dir {d}: {what} differ by {skew} ps (max {LANE_TO_LANE_SKEW_TX_MAX} ps)"));
        }
    }

    /// A de-skew Ordered Set arrived on lane `l` (Gen 2 / Gen 3): when both lanes have one, their times are compared.
    pub(super) fn ext_deskew23(&mut self, d: usize, l: usize, t: u64) {
        if self.ext.sk_skip[d][l] {
            return;
        }
        if self.ext.sk_dsk[d][l] == 0 {
            self.ext.sk_dsk[d][l] = t.max(1);
        }
        let (a, b) = (self.ext.sk_dsk[d][0], self.ext.sk_dsk[d][1]);
        if a != 0 && b != 0 {
            self.ext.sk_dsk[d][0] = 0;
            self.ext.sk_dsk[d][1] = 0;
            self.ext.sk_skip[d][0] = true;
            self.ext.sk_skip[d][1] = true;
            self.ext_skew_check(d, t, a.abs_diff(b), "de-skew Ordered Sets of the lanes");
        }
    }

    /// The shares of the De-skew Block of `n` lanes completed at `times` (Gen 4).
    pub(super) fn ext_deskew4(&mut self, d: usize, n: usize, t: u64, times: [u64; 3]) {
        let (mn, mx) = (0..n).fold((u64::MAX, 0), |(a, b), k| (a.min(times[k]), b.max(times[k])));
        self.ext_skew_check(d, t, mx - mn, "De-skew Block shares of the lanes");
    }

    /// An ELT_Recovery of direction `d` at `t` while no recovery is expected: it needs a cause (a line anomaly of the other direction, or the other Port's ELT_Recovery).
    pub(super) fn ext_rec_elt(&mut self, d: usize, t: u64) {
        let o = 1 - d;
        if self.rc.active || self.ext.unc_t[o] == 0 {
            return;
        }
        // the first ELT_Recovery after an uncorrectable block of the other direction: the Port detected a link error (4.4.7)
        let te = self.ext.unc_t[o];
        self.ext.unc_t[o] = 0;
        if t > te + T_RECOVERY_RX_ERR_MAX + self.cfg.tol {
            self.flag(Rule::RecoveryRxErr, t, format!("dir {d}: last bit of the ELT_Recovery {} ps after the uncorrectable block (tRecoveryRxErr {} ps)", t - te, T_RECOVERY_RX_ERR_MAX));
        }
        // the Transaction is three Symbols (30 UI) long: its first bit is that much earlier
        self.ext.rec_err = Some((d, t.saturating_sub(30 * SB_UI_NOM)));
    }

    /// A merged RS-FEC block of direction `d` that started at `t_start` carries `all`: after a Link Recovery the Port started for an error its Transport Layer scheduling must have
    /// stopped within tRecoveryTLPause (only Idle Packets follow; the model's Transport Layer sends 4-byte packets, defined here).
    pub(super) fn ext_tl_check(&mut self, d: usize, t_start: u64, all: &[(u16, bool)]) {
        let Some((init, t_init)) = self.ext.rec_err else { return };
        if init != d || t_start <= t_init + T_RECOVERY_TL_PAUSE_MAX + self.cfg.tol {
            return;
        }
        let mut bits: Vec<u8> = Vec::new();
        for s in all.iter().take(480).filter(|s| !s.1) {
            for b in (0..11).rev() {
                bits.push(((s.0 >> b) & 1) as u8);
            }
        }
        let bytes: Vec<u8> = bits.chunks_exact(8).map(|c| c.iter().fold(0u8, |a, &b| (a << 1) | b)).collect();
        if bytes.chunks_exact(4).any(|g| g != IDLE_PACKET) {
            self.flag(Rule::RecoveryTlPause, t_start, format!("dir {d}: Transport Layer data {} ps after the Link Recovery started (tRecoveryTLPause {} ps)", t_start - t_init, T_RECOVERY_TL_PAUSE_MAX));
        }
    }

    pub(super) fn ext_recovery_cause(&mut self, d: usize, t: u64) {
        let o = 1 - d;
        let cause = (self.ext.anom_t[o] != 0 && t <= self.ext.anom_t[o] + RESTART_CAUSE_WINDOW) || self.rc.elt[o].is_some();
        if !cause {
            self.flag(Rule::SpuriousTraining, t, format!("dir {d}: Gen 4 Link Recovery with no error of the other direction in the last {RESTART_CAUSE_WINDOW} ps"));
        }
    }

    /// Event interface of U4L-R4 / U4L-R5 (ps-exact tests without a Port): the last bit of an ELT_Recovery of direction `d` ended at `t` (the checker was told about the
    /// uncorrectable block of the other direction with `note_line_unc`).
    pub fn rec_hook_elt(&mut self, d: usize, t: u64) {
        self.ext_rec_elt(d, t);
    }

    /// A merged block of direction `d` that started at `t_start` carries the bytes `bytes` as Data Sets (480 Symbols of 11 bits).
    pub fn rec_hook_block(&mut self, d: usize, t_start: u64, bytes: &[u8]) {
        let mut bits: Vec<u8> = Vec::new();
        for &x in bytes {
            for k in (0..8).rev() {
                bits.push((x >> k) & 1);
            }
        }
        bits.resize(480 * 11, 0);
        let all: Vec<(u16, bool)> = bits.chunks(11).map(|c| (c.iter().fold(0u16, |a, &b| (a << 1) | b as u16), false)).collect();
        self.ext_tl_check(d, t_start, &all);
    }

    /// Event interface of U4L-D3 (ps-exact tests without a Port): SBTX of direction `d` fell for a Disconnect at `t_fall`.
    pub fn disconnect_hook(&mut self, d: usize, t_fall: u64) {
        self.ext_disconnect(d, t_fall);
    }

    /// Event interface of U4L-D2 for a Gen 4 Link Recovery: the Port that drives direction `d` starts a restart at `t`; `rc_elt` tells whether the other Port's ELT_Recovery came first.
    pub fn restart_hook(&mut self, d: usize, t: u64, other_elt: bool) {
        self.rc.elt[1 - d] = other_elt.then_some(t);
        self.ext_recovery_cause(d, t);
    }

    /// A line error injected downstream of the observation point (the checker looks at the transmitter): the other Port's restart has a cause.
    pub fn note_line_error(&mut self, d: usize, t: u64) {
        self.ext.anom_t[d] = t.max(1);
        self.ext.lp.ex.err_t = t.max(1);
    }

    /// What the line injected at `t` into direction `d` was an uncorrectable RS-FEC block: the receiving Port owes a Link Recovery within tRecoveryRxErr (U4L-R4).
    pub fn note_line_unc(&mut self, d: usize, t: u64) {
        self.ext.unc_t[d] = t.max(1);
    }

    // ---- D2 .. D4 --------------------------------------------------------------------------------------------------------------------------------

    /// An item of lane `l` of direction `d` at Gen 2 / Gen 3, before the lane state is updated.
    pub(super) fn ext_item23(&mut self, d: usize, l: usize, t: u64, it: &Rx23) {
        if matches!(it, Rx23::Os(Os::Deskew)) {
            self.ext_deskew23(d, l, t);
        } else {
            self.ext.sk_skip[d][l] = false;
        }
        if l != 0 {
            return;
        }
        match it {
            Rx23::BadSync | Rx23::BadOs | Rx23::FecUncorrectable | Rx23::FecCorrected(_) => self.ext.anom_t[d] = t,
            Rx23::Slos { two, n } => {
                if *n == 0 {
                    self.ext.anom_t[d] = t;
                }
                if *two || *n != 0 {
                    return;
                }
                let prev = self.l23[d][0].mode;
                match prev {
                    5 | 6 => {
                        // SLOS1 straight out of CL0 (data or an Ordered Set): the Adapter leaves CL0 for Training
                        let o = 1 - d;
                        let cause = self.ext.anom_t[o] != 0 && t <= self.ext.anom_t[o] + RESTART_CAUSE_WINDOW;
                        if !cause {
                            self.flag(Rule::SpuriousTraining, t, format!("dir {d}: Training restarted out of CL0 with no error or SLOS from the other direction in the last {RESTART_CAUSE_WINDOW} ps"));
                        }
                        self.ext.tr_enter[d] = t.max(1);
                        self.ext.tr_start[d] = t.max(1);
                        self.ext.d3_late[d] = false;
                        self.ext.d4_late[d] = false;
                    }
                    0 => {
                        if self.ext.tr_enter[d] == 0 {
                            self.ext.tr_enter[d] = t.max(1);
                        }
                        self.ext.tr_start[d] = t.max(1);
                        self.ext.d4_late[d] = false;
                    }
                    3 | 4 => {
                        // Training.LOCK1 again from TS1 / TS2
                        self.ext.tr_start[d] = t.max(1);
                        self.ext.d4_late[d] = false;
                    }
                    _ => {}
                }
            }
            Rx23::Data(_) => {
                self.ext.cl0_ever[d] = true;
                self.ext.tr_enter[d] = 0;
                self.ext.tr_start[d] = 0;
                self.ext.d3_late[d] = false;
                self.ext.d4_late[d] = false;
            }
            _ => {}
        }
    }

    /// Time passes: a Training that neither ends nor restarts at LOCK1 in time is flagged.
    pub(super) fn ext_tick(&mut self, t: u64) {
        self.lp_tick(t);
        self.asym_tick(t);
        for d in 0..2 {
            let u = self.ext.unc_t[d];
            if u != 0 && self.cfg.recovery_enabled && !self.rc.active && t > u + T_RECOVERY_RX_ERR_MAX + self.cfg.tol {
                self.ext.unc_t[d] = 0;
                self.flag(Rule::RecoveryRxErr, t, format!("dir {d}: no Link Recovery {} ps after an uncorrectable RS-FEC block (tRecoveryRxErr {} ps)", t - u, T_RECOVERY_RX_ERR_MAX));
            }
        }
        let tol = self.cfg.tol;
        for d in 0..2 {
            if !matches!(self.gnr[d], Some(Gen::G2) | Some(Gen::G3)) {
                continue;
            }
            if self.rxc_active(d, t) {
                // RX Compliance mode: the Training timeouts are disabled (U4L-K1)
                continue;
            }
            let (enter, start) = (self.ext.tr_enter[d], self.ext.tr_start[d]);
            if start != 0 && self.ext.cl0_ever[d] && !self.ext.d4_late[d] && t > start + T_TRAINING_ERROR_MAX + tol {
                self.ext.d4_late[d] = true;
                self.flag(Rule::TrainTimeout, t, format!("dir {d}: Training from CL0 / CLx not in CL0 {} ps after the first SLOS1 and not restarted at LOCK1 (tTrainingError max {} ps)", t - start, T_TRAINING_ERROR_MAX));
            }
            if enter != 0 && !self.ext.d3_late[d] {
                let min = self.cfg.scaled(if self.ext.cl0_ever[d] { T_TRAINING_ABORT2_MIN } else { T_TRAINING_ABORT1_MIN });
                if t > enter + min * ABORT_LATE_FACTOR_NUM / ABORT_LATE_FACTOR_DEN + tol {
                    self.ext.d3_late[d] = true;
                    self.flag(Rule::TrainAbort, t, format!("dir {d}: still in Training {} ps after it began and no Disconnect (tTrainingAbort {min} ps)", t - enter));
                }
            }
        }
    }

    /// SBTX of direction `d` fell at `t_fall` and stayed low longer than any Symbol: a Disconnect.
    pub(super) fn ext_disconnect(&mut self, d: usize, t_fall: u64) {
        let enter = self.ext.tr_enter[d];
        if enter != 0 && matches!(self.gnr[d], Some(Gen::G2) | Some(Gen::G3)) {
            let min = self.cfg.scaled(if self.ext.cl0_ever[d] { T_TRAINING_ABORT2_MIN } else { T_TRAINING_ABORT1_MIN });
            if t_fall + self.cfg.tol < enter + min {
                self.flag(Rule::TrainAbort, t_fall, format!("dir {d}: Disconnect {} ps after Training began (tTrainingAbort {min} ps)", t_fall - enter));
            }
        }
        self.ext.lp = super::lp4::Lp4::default();
        self.asym_disconnect(t_fall);
        self.rxc_disconnect(d, t_fall);
        self.ext.tr_enter[d] = 0;
        self.ext.tr_start[d] = 0;
        self.ext.cl0_ever[d] = false;
        self.ext.d3_late[d] = false;
        self.ext.d4_late[d] = false;
    }
}
