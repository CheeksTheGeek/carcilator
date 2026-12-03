// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Gen 4 asymmetric transition rules (README section 14): U4L-A1 (the UNBOND block), U4L-A2 (CL_OFF of the switching lane), U4L-A3 (LT_SwitchRx2Tx / LT_SwitchAck and
//! tSwitchAck), U4L-A4 (the new transmitter's LFPS, tActivateNewTx, tStopLFPS1), U4L-A5 (the De-skew Block over all lanes), U4L-A6 (Link Configuration register 12 after
//! the transition), U4L-A7 (tTrainingAbort1 from UNBOND to the De-skew Block). The training of the new lane is checked with the rules of the CL0s exit (U4L-H5, H6, H9): it is
//! the same flow on one lane (4.2.2.5.1 steps 4 .. 10, 4.2.2.5.2 step 7).

use super::*;

#[derive(Clone, Debug, Default)]
pub(super) struct AsymChk {
    /// Lanes that carry data per direction (0: not known yet).
    pub width: [u8; 2],
    pub active: bool,
    /// Direction of the initiator (it sent UNBOND), the time of that block, its switching lane.
    pub init: usize,
    pub t_unbond: u64,
    pub k: usize,
    /// 1 UNBOND, 2 the CL_OFF run of lane k ended, 3 LT_SwitchRx2Tx, 4 LT_SwitchAck, 5 LFPS on the new lane, 6 TS4(Fh) of the new lane (De-skew Block due).
    pub stage: u8,
    pub t_switch: u64,
    pub t_ack: u64,
    /// The new transmit lane of the responder.
    pub new_lane: usize,
    pub abort_flagged: bool,
    /// The first Set of a De-skew Block was seen after TS4(Fh) of the new lane.
    pub deskew_seen: bool,
}

impl AsymChk {
    /// `l` of direction `d` is the new transmitter of a running transition.
    pub(super) fn is_new_lane(&self, d: usize, l: usize) -> bool {
        self.active && self.stage >= 4 && d == 1 - self.init && l == self.new_lane
    }
}

impl Checker {
    fn width_of(&self, d: usize) -> usize {
        let w = self.ext.asym.width[d] as usize;
        if w == 0 { self.lanes_in_use4(d).clamp(1, 3) } else { w }
    }

    /// The first Set of a block of direction `d`, lane `l`, is the Ordered Set UNBOND.
    pub(super) fn asym_unbond_first(&mut self, d: usize, l: usize, t: u64) {
        let w = self.width_of(d);
        self.ext.asym.width[d] = w as u8;
        if l == 0 {
            self.ext.asym = AsymChk { width: self.ext.asym.width, active: true, init: d, t_unbond: t, k: w.saturating_sub(1), stage: 1, ..AsymChk::default() };
        }
        // the blocks that follow are distributed over one lane less
        self.l4[d][l].rx.set_next_lanes(w.saturating_sub(1).max(1));
    }

    /// A merged block of direction `d` led by `n_ub` UNBOND Ordered Sets.
    pub(super) fn asym_unbond_block(&mut self, d: usize, t: u64, n_ub: usize, n_lanes: usize) {
        if n_ub != gen4::BLOCK_PAYLOAD_SETS {
            self.flag(Rule::AsymUnbond, t, format!("dir {d}: UNBOND block with {n_ub} UNBOND Ordered Sets (120 required)"));
        }
        if self.ext.asym.active && self.ext.asym.init == d {
            self.ext.asym.width[d] = (n_lanes - 1) as u8;
        }
    }

    /// The switching lane `l` of direction `d` finished a CL_OFF run of `n` Ordered Sets (`want` required, `bad`: inconsistent fields) with CLx State `st`.
    pub(super) fn asym_cl_off(&mut self, d: usize, l: usize, t: u64, st: u8, n: u32, want: u32, bad: bool) {
        self.ext.asym.stage = 2;
        if st != 1 || n != want || bad {
            self.flag(Rule::AsymClOff, t, format!("dir {d} lane {l}: CL_OFF run of an asymmetric transition has {n} Ordered Sets ({want} required), CLx State {st}t (1t required), consistent: {}", !bad));
        }
    }

    pub(super) fn asym_txn(&mut self, d: usize, t: u64, x: &Txn) {
        let Txn::Lt { lse } = x else { return };
        let kind = LtKind::from_bits(lse & 7);
        let tol = self.cfg.tol;
        match kind {
            Some(LtKind::SwitchRx2Tx) => {
                if !self.ext.asym.active {
                    self.flag(Rule::AsymUnbond, t, format!("dir {d}: LT_SwitchRx2Tx without a preceding UNBOND block"));
                    return;
                }
                if self.ext.asym.init != d || self.ext.asym.stage != 2 {
                    self.flag(Rule::AsymSwitch, t, format!("dir {d}: LT_SwitchRx2Tx before the CL_OFF run of the switching lane ended"));
                    return;
                }
                self.ext.asym.stage = 3;
                self.ext.asym.t_switch = t;
            }
            Some(LtKind::SwitchAck) => {
                let a = self.ext.asym.clone();
                if !a.active || a.stage != 3 || a.init == d {
                    self.flag(Rule::AsymSwitch, t, format!("dir {d}: LT_SwitchAck without a LT_SwitchRx2Tx"));
                    return;
                }
                let (lo, hi) = (self.cfg.scaled(T_SWITCH_ACK_MIN), self.cfg.scaled(T_SWITCH_ACK_MAX));
                // both Transactions have the same length: the distance of their ends is the distance of their starts
                let dt = t.wrapping_sub(a.t_switch);
                if dt + tol < lo || dt > hi + tol {
                    self.flag(Rule::AsymSwitch, t, format!("dir {d}: LT_SwitchAck {dt} ps after LT_SwitchRx2Tx (tSwitchAck {lo} .. {hi} ps)"));
                }
                self.ext.asym.stage = 4;
                self.ext.asym.t_ack = t;
            }
            _ => {}
        }
    }

    /// First LFPS cycle on lane `l` of direction `d` while a transition runs: the new transmitter of the responder.
    pub(super) fn asym_lfps(&mut self, d: usize, l: usize, t: u64) -> bool {
        let a = self.ext.asym.clone();
        if !a.active || a.stage != 4 || d == a.init || l == 0 {
            return false;
        }
        let w = self.width_of(d);
        self.ext.asym.width[d] = w as u8;
        self.ext.asym.width[1 - d] = self.width_of(1 - d) as u8;
        let lo = self.cfg.scaled(T_ACTIVATE_NEW_TX_MIN);
        if t + self.cfg.tol < a.t_ack + lo {
            self.flag(Rule::AsymNewTx, t, format!("dir {d} lane {l}: first LFPS {} ps after LT_SwitchAck (tActivateNewTx min {lo} ps)", t - a.t_ack));
        }
        self.ext.asym.stage = 5;
        self.ext.asym.new_lane = l;
        // the training of the new lane is checked as a CL0s exit of one lane (already open when an LFPS reached the initiating Port first, `asym_arrival`)
        if !(self.ext.lp.ex.active && self.ext.lp.ex.asym && self.ext.lp.ex.init == d) {
            self.ext.lp.ex = lp4::Exit { active: true, init: d, t0: t, cl0s: true, asym: true, ..lp4::Exit::default() };
            self.ext.lp.ex.trig[0] = t;
        }
        self.ext.lp.d[d].off_t = a.t_ack;
        self.ext.lp.d[d].lfps_rise.clear();
        self.ext.lp.d[d].in_burst = true;
        self.ext.lp.d[d].lfps_rise.push(t);
        true
    }

    /// An LFPS reached Port `p` on lane `l` (arrival view, `feed_arrival`) after the LT_SwitchAck of the transition that Port initiated. The CL0s exit of the new lane starts with the
    /// first LFPS the answering Port receives, wherever it comes from: with a Re-timer on the Link that LFPS can come before the responder's own (a Re-timer that activates the new
    /// lane early, Re-Timer Specification 4.4.1, is the Re-timer observer's U4L-X10), and the Port answers it with CL0s_EXIT Ordered Sets at once.
    pub(super) fn asym_arrival(&mut self, p: usize, l: usize, t: u64) {
        let a = &self.ext.asym;
        if l == 0 || !a.active || a.stage != 4 || p != a.init || self.ext.lp.ex.active {
            return;
        }
        self.ext.lp.ex = lp4::Exit { active: true, init: 1 - p, t0: t, cl0s: true, asym: true, ..lp4::Exit::default() };
        self.ext.lp.ex.trig[0] = t;
    }

    /// TS4 with Counter Fh on the new lane: the next merged block is the De-skew Block over all lanes.
    pub(super) fn asym_ts4_f(&mut self, d: usize, l: usize) {
        if self.ext.asym.is_new_lane(d, l) {
            self.ext.asym.stage = 6;
            let n = self.width_of(d) + 1;
            self.l4[d][l].rx.activate_at_block(n);
        }
    }

    /// The first Set of a block of direction `d`, lane `l`, is DESKEW.0: when the new lane is waiting for it, the block is distributed over one lane more.
    pub(super) fn asym_deskew_first(&mut self, d: usize, l: usize) {
        if self.ext.asym.active && self.ext.asym.stage == 6 && d == 1 - self.ext.asym.init && l != self.ext.asym.new_lane {
            let n = self.width_of(d) + 1;
            self.l4[d][l].rx.set_lanes_now(n);
            self.ext.asym.deskew_seen = true;
        }
    }

    /// A merged block of direction `d` of `n` lanes: the De-skew Block that ends the transition.
    pub(super) fn asym_block(&mut self, d: usize, t: u64, n: usize, all: &[(u16, bool)]) {
        let a = self.ext.asym.clone();
        if !a.active || a.stage != 6 || !a.deskew_seen || d != 1 - a.init {
            return;
        }
        let w = self.width_of(d);
        if n != w + 1 || all[..480] != gen4::deskew_payload(n)[..] {
            self.flag(Rule::AsymDeskew, t, format!("dir {d}: the first block after TS4(Fh) of the new lane has {n} lanes and is no De-skew Block over {} lanes", w + 1));
        }
        self.ext.asym.width[d] = (w + 1) as u8;
        self.ext.asym.active = false;
        self.ext.lp.ex = lp4::Exit::default();
    }

    /// Register 12 read from the Port that drives direction `d`: Asymmetric Decision (Tx) / (Rx) follow the Negotiated Link Width (ECN).
    pub(super) fn asym_reg12(&mut self, d: usize, t: u64, b0: u8) {
        let a = &self.ext.asym;
        if a.active || a.width[d] == 0 || a.width[1 - d] == 0 || self.gnr[d] != Some(Gen::G4) {
            return;
        }
        let (tx3, rx3) = (a.width[d] == 3, a.width[1 - d] == 3);
        let (dec_tx, dec_rx) = (b0 & 4 != 0, b0 & 8 != 0);
        if dec_tx != tx3 || dec_rx != rx3 {
            self.flag(Rule::AsymReg12, t, format!("dir {d}: register 12 Asymmetric Decision Tx {dec_tx} Rx {dec_rx}, the Link has {} transmitters and {} receivers", a.width[d], a.width[1 - d]));
        }
    }

    pub(super) fn asym_tick(&mut self, t: u64) {
        let a = self.ext.asym.clone();
        if !a.active || a.abort_flagged {
            return;
        }
        let min = self.cfg.scaled(T_TRAINING_ABORT1_MIN);
        if t > a.t_unbond + min * 3 / 2 + self.cfg.tol {
            self.ext.asym.abort_flagged = true;
            self.flag(Rule::AsymAbort, t, format!("the asymmetric transition is not done {} ps after UNBOND and the Port did not disconnect (tTrainingAbort1 {min} ps)", t - a.t_unbond));
        }
    }

    /// SBTX of direction `d` fell at `t_fall` for a Disconnect.
    pub(super) fn asym_disconnect(&mut self, t_fall: u64) {
        let a = self.ext.asym.clone();
        if a.active {
            let min = self.cfg.scaled(T_TRAINING_ABORT1_MIN);
            if t_fall + self.cfg.tol < a.t_unbond + min {
                self.flag(Rule::AsymAbort, t_fall, format!("Disconnect {} ps after UNBOND (tTrainingAbort1 {min} ps)", t_fall - a.t_unbond));
            }
        }
        self.ext.asym = AsymChk::default();
    }

    // ---- event interface (ps-exact tests without a Port) ----

    /// An UNBOND block of `n_ub` UNBOND Ordered Sets arrived in direction `d` over `n_lanes` lanes at `t`.
    pub fn asym_hook_unbond(&mut self, d: usize, t: u64, n_ub: usize, n_lanes: usize) {
        self.ext.asym.width[d] = n_lanes as u8;
        self.ext.asym = AsymChk { width: self.ext.asym.width, active: true, init: d, t_unbond: t, k: n_lanes - 1, stage: 1, ..AsymChk::default() };
        self.asym_unbond_block(d, t, n_ub, n_lanes);
    }

    /// The CL_OFF run of the switching lane of direction `d` ended at `t`: `n` Ordered Sets with CLx State `st`.
    pub fn asym_hook_cl_off(&mut self, d: usize, t: u64, st: u8, n: u32) {
        let k = self.ext.asym.k;
        self.asym_cl_off(d, k, t, st, n, 126, false);
    }

    /// A Transaction of direction `d` ended at `t`.
    pub fn asym_hook_txn(&mut self, d: usize, t: u64, x: &Txn) {
        self.asym_txn(d, t, x);
    }

    /// The first LFPS cycle of lane `l` of direction `d` began at `t`.
    pub fn asym_hook_lfps(&mut self, d: usize, l: usize, t: u64) {
        self.asym_lfps(d, l, t);
    }

    /// Time passes (the abort timer of U4L-A7).
    pub fn asym_hook_tick(&mut self, t: u64) {
        self.asym_tick(t);
    }

    /// SBTX of a direction fell for a Disconnect at `t`.
    pub fn asym_hook_disconnect(&mut self, t: u64) {
        self.asym_disconnect(t);
    }

    /// A Register 12 read response with data byte 0 `b0` from the Port that drives direction `d`, with the Link of `w` lanes per direction known.
    pub fn asym_hook_reg12(&mut self, d: usize, t: u64, widths: [u8; 2], b0: u8) {
        self.ext.asym.width = widths;
        self.asym_reg12(d, t, b0);
    }
}
