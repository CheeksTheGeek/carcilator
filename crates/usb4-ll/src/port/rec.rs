// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 Link Recovery (USB4 4.4.7, ECN "Gen4 Link Recovery Timing Constraints"): ELT_Recovery exchange, transmitters off, Lane Initialization restarted from
//! Phase 4 with the last TxFFE parameters and no tLTPhase4 wait, tRecoveryAbort.

use super::*;

/// Where this Port is in a Gen 4 Link Recovery.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rec {
    /// This Port sent its ELT_Recovery (queued at `sent_q`, on the wire when `sent_done`).
    pub sent_q: Option<u64>,
    pub sent_done: Option<u64>,
    /// The last bit of the partner's ELT_Recovery arrived at.
    pub got: Option<u64>,
    /// When the transmitters are turned off, and the ELT_Recovery response is due.
    pub tx_off_at: Option<u64>,
    pub resp_at: Option<u64>,
    pub tx_off: bool,
    /// Both ELT_Recovery done and both transmitters off: Phase 4 restarted at this time.
    pub restarted: Option<u64>,
}

impl Port {
    /// Start a Gen 4 Link Recovery (error case of 4.4.2, `Initiate Gen 4 Link Recovery`); with `Enable Gen 4 Link Recovery` = 0 a Disconnect results (4.4.7).
    pub fn initiate_recovery(&mut self) {
        if self.gn != Gen::G4 || self.phase != Phase::Lanes || self.rec.is_some() || self.lane[0].st != AdapterState::Cl0 {
            return;
        }
        if !self.cfg.ll.enable_gen4_recovery {
            self.note("recovery disabled: disconnect");
            self.disconnect();
            return;
        }
        self.begin_recovery("Link Recovery initiated");
    }

    /// A Gen 4 Link error that needs Link Recovery (RDE, OSE, DBE; Table 4-67): log it, report it and initiate the recovery (4.4.7); the recovery of an error is started at once,
    /// Transport Layer Packet scheduling stops within tRecoveryTLPause, the receivers go off within tRecoveryRxErr and the last bit of the ELT_Recovery follows within it.
    pub(super) fn link_error4(&mut self, e: LlErr) {
        self.err_log.push(e);
        self.events.push_back(LlEvent::ErrLink(e));
        if self.gn != Gen::G4 || self.rec.is_some() || self.cfg.fault == fault::REC_ERR_IGNORED {
            return;
        }
        if self.cfg.fault == fault::REC_ERR_SLOW {
            self.rec_err_at = Some(self.t_now + 200 * US);
            return;
        }
        self.initiate_recovery();
    }

    fn begin_recovery(&mut self, why: &str) {
        self.note(why);
        // the Router stops scheduling Transport Layer Packets other than Idle Packets (4.4.7 step 2)
        self.tl_pause_at = self.t_now.max(1) + if self.cfg.fault == fault::REC_TL_KEEPS { 100 * US } else { 0 };
        self.rec = Some(Rec::default());
        self.rec_shut_rx();
        self.sb.send(&Txn::elt(EltKind::Recovery));
        if let Some(r) = self.rec.as_mut() {
            r.sent_q = Some(self.t_now);
        }
    }

    /// Gen 4 Link Recovery from a Port that is in Training (a CLx exit that did not reach CL0 within tTrainingError, 4.2.1.6.5.4).
    pub(super) fn start_recovery_from_training(&mut self) {
        if self.gn != Gen::G4 || self.phase != Phase::Lanes || self.rec.is_some() {
            return;
        }
        self.begin_recovery("Link Recovery initiated (exit timeout)");
    }

    fn rec_shut_rx(&mut self) {
        for l in 0..self.lane.len() {
            self.lane[l].rx_on = false;
        }
        self.events.push_back(LlEvent::LinkRecovery);
    }

    pub(super) fn on_elt_recovery(&mut self) {
        if self.gn != Gen::G4 || self.phase != Phase::Lanes {
            return;
        }
        let now = self.t_now;
        if self.rec.is_none() {
            self.note("ELT_Recovery rx: Link Recovery");
            self.tl_pause_at = now.max(1);
            self.rec = Some(Rec::default());
            self.rec_shut_rx();
            let d = if self.cfg.fault == fault::REC_SLOW_RESP { 2 * T_RECOVERY_RESPONSE_MAX } else { 10 * US };
            if let Some(r) = self.rec.as_mut() {
                r.resp_at = Some(now + d);
            }
        }
        let off = if self.cfg.fault == fault::REC_TXOFF_LATE { 2 * T_RECOVERY_TX_OFF_MAX } else { 20 * US };
        if let Some(r) = self.rec.as_mut() {
            if r.got.is_none() {
                r.got = Some(now);
                r.tx_off_at = Some(now + off);
            }
        }
    }

    /// Called every step.
    pub(super) fn rec_tick(&mut self) {
        if let Some(at) = self.rec_err_at {
            if self.t_now >= at {
                self.rec_err_at = None;
                self.initiate_recovery();
            }
        }
        if self.cfg.ll.initiate_gen4_recovery {
            self.cfg.ll.initiate_gen4_recovery = false;
            self.initiate_recovery();
        }
        let Some(mut r) = self.rec else { return };
        let now = self.t_now;
        if let Some(at) = r.resp_at {
            if now >= at {
                r.resp_at = None;
                self.sb.send(&Txn::elt(EltKind::Recovery));
                r.sent_q = Some(now);
            }
        }
        if r.sent_q.is_some() && r.sent_done.is_none() && !self.sb.busy() {
            r.sent_done = Some(now);
        }
        if let Some(at) = r.tx_off_at {
            if now >= at && !r.tx_off {
                r.tx_off = true;
                for l in 0..self.lane.len() {
                    self.lane[l].tx_on = false;
                }
                self.ssc = false;
                self.note("Link Recovery: transmitters off");
            }
        }
        if r.restarted.is_none() && r.tx_off && r.sent_done.is_some() && r.got.is_some() && self.cfg.fault != fault::REC_STALL {
            r.restarted = Some(now);
            self.rec = Some(r);
            self.rec_restart();
            return;
        }
        // tRecoveryAbort after sending the ELT_Recovery Transaction without reaching CL0: Disconnect
        if let Some(sd) = r.sent_done {
            if now >= sd + self.cfg.scaled(T_RECOVERY_ABORT_MAX) && self.cfg.fault != fault::REC_NO_ABORT {
                self.note("tRecoveryAbort expired");
                self.rec = None;
                self.disconnect();
                return;
            }
        }
        self.rec = Some(r);
    }

    fn rec_restart(&mut self) {
        let now = self.t_now;
        self.note("Link Recovery: Lane Initialization restarts at Phase 4");
        self.c4 = C4St::None;
        self.x0s_os = None;
        self.g4_lfps_hold = 0;
        self.exit_t0 = 0;
        let n = self.lane.len();
        for l in 0..n {
            self.lane[l] = LaneAd::new(l);
        }
        self.g4_flow = [G4Flow { req_sent: true, done_seen: true, complete: true }; 3];
        self.g4_lfps = 0;
        self.g4_lfps_t = 0;
        self.g4_rx_lfps_end = None;
        self.g4_rx_on_at = None;
        self.ssc = false;
        self.ssc_t = 0;
        self.ssc_on_t = 0;
        self.pending_shares = [None, None, None];
        self.bonded = false;
        self.resume_bond = false;
        self.was_bonding = false;
        self.phase = Phase::P4;
        self.lanes_started = false;
        self.bcast_tx = 0;
        self.bcast_rx = 0;
        self.last_bcast = 0;
        self.t_phase2_done = now.saturating_sub(self.cfg.scaled(T_LT_PHASE4_MIN));
        self.rec_restarted = true;
    }

    /// A Link Recovery that reached CL0 again.
    pub(super) fn rec_done(&mut self) {
        if self.rec.is_some() && self.rec_restarted {
            self.rec = None;
            self.rec_restarted = false;
            self.tl_pause_at = 0;
            self.recoveries += 1;
            self.note("Link Recovery complete");
        }
    }
}

impl Port {
    /// Test hook: send an ELT_Recovery without any of the conditions of 4.4.7 (a Port that does so on a Gen 2 / Gen 3 Link breaks U4L-R3).
    /// Test hook: the time from which Transport Layer Packets are no longer sent (0: no pause).
    #[doc(hidden)]
    pub fn test_tl_pause_at(&self) -> u64 {
        self.tl_pause_at
    }

    pub fn send_elt_recovery_unchecked(&mut self) {
        self.sb.send(&Txn::elt(EltKind::Recovery));
    }
}

impl Port {
    #[doc(hidden)]
    pub fn test_rec_tick(&mut self) {
        self.rec_tick();
    }

    #[doc(hidden)]
    pub fn test_set_rec_err_at(&mut self, at: Option<u64>) {
        self.rec_err_at = at;
    }
}

impl Port {
    #[doc(hidden)]
    pub fn test_link_error4(&mut self, e: LlErr) {
        self.link_error4(e);
    }

    #[doc(hidden)]
    pub fn test_rec_err_at(&self) -> Option<u64> {
        self.rec_err_at
    }
}

impl Port {
    #[doc(hidden)]
    pub fn test_start_recovery_from_training(&mut self) {
        self.start_recovery_from_training();
    }
}
