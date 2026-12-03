// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Training timers and lane skew of the Lane Adapter (USB4 4.2.1.3.3, 4.4.2 Table 4-67, 4.4.4): tTrainingAbort1 / tTrainingAbort2 (Disconnect), tTrainingError
//! (Timeout Error, Training.LOCK1 again), the De-skew Buffer Error and the transmit skew fault.

use super::*;

impl Port {
    /// Gen 2 / Gen 3 Training timers, called every step in the Lanes phase.
    pub(super) fn train_timers(&mut self) {
        if self.cfg.comp.is_some() || self.gn == Gen::G4 || self.train_timeouts_off() {
            return;
        }
        let n = self.lanes_en();
        let now = self.t_now;
        if (0..n).all(|l| self.lane[l].st == AdapterState::Cl0) {
            self.train_t_enter = 0;
            self.train_t_slos1 = 0;
            return;
        }
        if self.lane[0].st != AdapterState::Training || self.train_t_enter == 0 || self.clx.x0s != 0 {
            return;
        }
        // tTrainingAbort1 (from CLd) / tTrainingAbort2 (any other transition to Training): the Router drives SBTX low (4.2.1.3.3)
        let abort = if self.train_from_cld { T_TRAINING_ABORT1_MIN } else { T_TRAINING_ABORT2_MIN };
        let abort = if self.cfg.fault == fault::ABORT_EARLY { abort / 4 } else { abort };
        if now - self.train_t_enter >= self.cfg.scaled(abort) && self.cfg.fault != fault::NO_ABORT {
            self.note("tTrainingAbort expired");
            self.disconnect();
            return;
        }
        // tTrainingError (only from CL0 / CL1 / CL2): a Timeout Error, back to Training.LOCK1 (Table 4-67)
        if !self.train_from_cld && self.train_t_slos1 != 0 && now - self.train_t_slos1 >= self.cfg.t_training_error && self.cfg.fault != fault::TE_NEVER && self.cfg.fault != fault::STALL_NO_TE {
            self.note("tTrainingError expired: Timeout Error");
            self.te_count += 1;
            self.err_log.push(LlErr::Te);
            self.events.push_back(LlEvent::ErrLink(LlErr::Te));
            self.train_t_slos1 = 0;
            for l in 0..n {
                self.go_lock1(l);
            }
        }
    }

    /// A De-skew Ordered Set / Block arrived on lane `l` of a Symmetric Link at the current time: when every enabled lane has one, the lane-to-lane skew is known and
    /// a skew larger than the de-skew buffer is a De-skew Buffer Error (Table 4-67).
    pub(super) fn deskew_note(&mut self, l: usize, n: usize) {
        self.dsk_t[l] = self.t_now.max(1);
        if (0..n).any(|k| self.dsk_t[k] == 0) {
            return;
        }
        let (mn, mx) = (0..n).fold((u64::MAX, 0), |(a, b), k| (a.min(self.dsk_t[k]), b.max(self.dsk_t[k])));
        self.dsk_t = [0; 3];
        self.dsk_skip = [true; 3];
        self.max_skew_ps = self.max_skew_ps.max(mx - mn);
        let buf = if self.cfg.fault == fault::DESKEW_SMALL { 20 * NS } else { self.cfg.deskew_buf_ps };
        if mx - mn > buf {
            self.note(&format!("De-skew Buffer Error: skew {} ps", mx - mn));
            self.dbe_count += 1;
            self.err_log.push(LlErr::Dbe);
            self.events.push_back(LlEvent::ErrLink(LlErr::Dbe));
            if self.gn == Gen::G4 {
                self.initiate_recovery();
            } else {
                for k in 0..n {
                    self.go_lock1(k);
                }
            }
        }
    }

    /// Fault `TX_SKEW`: lanes 1 and 2 are sent 33 ns late.
    pub(super) fn tx_skew(&mut self, out: &mut Pins) {
        let d = (33 * NS).div_ceil(self.tick_ps()) as usize;
        for l in 1..3 {
            self.skew_q[l].push_back(out.lane[l]);
            out.lane[l] = if self.skew_q[l].len() > d { self.skew_q[l].pop_front().unwrap_or(Word::EI) } else { Word::EI };
        }
    }
}

impl Port {
    /// Test hook: set the Training timer state (entered Training at `enter`, SLOS1 seen at `slos1`, `from_cld`) and run the timers once at the current time.
    #[doc(hidden)]
    pub fn test_train_timers(&mut self, enter: u64, slos1: u64, from_cld: bool) {
        self.train_t_enter = enter;
        self.train_t_slos1 = slos1;
        self.train_from_cld = from_cld;
        self.train_timers();
    }

    /// Test hook: a De-skew Ordered Set arrived on lane `l` of an `n` lane Link at the current time.
    #[doc(hidden)]
    pub fn test_deskew_note(&mut self, l: usize, n: usize) {
        self.deskew_note(l, n);
    }
}
