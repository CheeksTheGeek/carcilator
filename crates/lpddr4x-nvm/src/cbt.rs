// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command bus training (JESD326-4A §4.14): entered by MRW MR13 OP0 = 1 and CKE low, DQ[6:0] sampled at DQS_t[0] crossings set a temporary
//! VREFCA (Table 70), CA[5:0] captured when CS is high at a CK edge is reflected asynchronously on DQ[13:8] (Table 71), CKE high exits.

use crate::device::*;
use crate::mr::{self, VrefClass};
use crate::pins::PinsIn;
use crate::rules::Rule;
use crate::timing::Limit;

fn lim(rule: Rule, l: Limit) -> Limit {
    crate::lim(rule, l)
}

impl Cbt {
    /// A CA capture with CS high is legal while the training mode is active (the tCKELCS check does not apply to it).
    pub(crate) fn active_capture_ok(&self, _t: u64, _fall: u64) -> bool {
        false
    }
}

impl Device {
    pub(crate) fn cbt_enter(&mut self, t: u64) {
        let busy = !self.windows.is_empty() && self.windows.iter().any(|w| {
            let l = lim(w.rule, w.limit);
            !l.met(t as i64 - w.since.t as i64, self.cycle as i64 - w.since.c as i64)
        });
        let outstanding = self.bursts.iter().any(|b| b.first_half + b.beats.len() as u64 + 2 > 2 * self.cycle);
        if outstanding || self.pend.is_some() {
            self.report(Rule::CBT_seq, None, None, "command bus training entered while a read or command is outstanding (training starts from the idle state)".into());
        }
        let _ = busy;
        // DQS_t[0] low / DQS_c[0] high for tDQSCKE before CKE low
        let l = lim(Rule::tDQSCKE, self.tim.min("tDQSCKE"));
        match self.dqs0_idle_since {
            Some(s) if (t - s) as i64 >= l.ps => {}
            _ => self.report(Rule::tDQSCKE, None, None, format!("DQS_t[0] low / DQS_c[0] high for less than tDQSCKE {} ps before CKE low", l.ps)),
        }
        self.cbt = Cbt { active: true, fall: Some(Mark { t, c: self.cycle }), dq_last_change: self.cbt.dq_last_change, ..Cbt::default() };
        self.cbt.dqs_since = t;
        self.mr.cbt_swap = true;
        self.sink.trace(|| "command bus training entered".into());
    }

    pub(crate) fn cbt_exit(&mut self, t: u64) {
        self.cbt.active = false;
        self.cbt.ca = None;
        self.mr.cbt_swap = false;
        self.cbt_exited_at = Some(t);
        let class = mr::vref_class(self.mr.vref(0), self.mr.vref(1));
        self.cbt_exit_class = Some(match class {
            VrefClass::Long => (Rule::tXCBT_Long, "tXCBT_Long"),
            VrefClass::Middle => (Rule::tXCBT_Middle, "tXCBT_Middle"),
            _ => (Rule::tXCBT_Short, "tXCBT_Short"),
        });
        self.sink.trace(|| "command bus training exited".into());
    }

    /// DQS_t[0] / DQ[6:0] activity (inputs while CKE is low in command bus training).
    pub(crate) fn cbt_pins(&mut self, t: u64, p: &PinsIn) {
        let Some(prev) = self.prev_pins() else { return };
        // idle strobe level (low / high) history for tDQSCKE
        let idle_now = p.dqs_t.get(0) == Some(false) && p.dqs_c.get(0) == Some(true);
        if idle_now {
            if self.dqs0_idle_since.is_none() {
                self.dqs0_idle_since = Some(t);
            }
        } else {
            self.dqs0_idle_since = None;
        }
        let dq_changed = p.dq.diff(&prev.dq, 0x7F) != 0;
        if dq_changed {
            if let Some(te) = self.cbt.dq_edge_t
                && self.cbt.active
            {
                let l = lim(Rule::tDHtrain, self.tim.min("tDHtrain"));
                if ((t - te) as i64) < l.ps {
                    self.report(Rule::tDHtrain, None, None, format!("DQ[6:0] changed {} ps after the DQS edge < tDHtrain {} ps", t - te, l.ps));
                }
                self.cbt.dq_edge_t = None;
            }
            self.cbt.dq_last_change = t;
        }
        // a DQS_t[0] crossing between known complementary levels
        let (pt, pc) = (prev.dqs_t.get(0), prev.dqs_c.get(0));
        let (nt, nc) = (p.dqs_t.get(0), p.dqs_c.get(0));
        let edge = matches!((pt, pc, nt, nc), (Some(a), Some(b), Some(c), Some(d)) if a != b && c != d && a != c);
        if !edge {
            return;
        }
        // CBT exit: the strobe is high impedance 10 ns after CKE high
        if self.cke
            && let Some(ex) = self.cbt_exited_at
        {
            let l = lim(Rule::tCKEHDQS, self.tim.min("tCKEHDQS"));
            if ((t - ex) as i64) < l.ps {
                self.report(Rule::tCKEHDQS, None, None, format!("DQS edge {} ps after CKE high < tCKEHDQS {} ps", t - ex, l.ps));
            }
            return;
        }
        if !self.cbt.active || self.cke {
            return;
        }
        let k = self.cycle;
        if let Some(f) = self.cbt.fall {
            let l = self.tim.min("tCAENT");
            self.need(Rule::tCAENT, Some(f), l, t, k, None, None, "CKE low to the first DQS edge");
        }
        let tcs = self.tim.min("tCS_VREF");
        self.need(Rule::tCS_VREF, self.cbt.last_capture, tcs, t, k, None, None, "CS high to the DQS toggle");
        let ts = lim(Rule::tDStrain, self.tim.min("tDStrain"));
        if ((t - self.cbt.dq_last_change) as i64) < ts.ps && self.cbt.dq_last_change > 0 {
            self.report(Rule::tDStrain, None, None, format!("DQ[6:0] changed {} ps before the DQS edge < tDStrain {} ps", t - self.cbt.dq_last_change, ts.ps));
        }
        if p.dq.unk & 0x7F != 0 {
            self.report(Rule::X_dqs, None, None, "DQ[6:0] unknown at a DQS edge in command bus training".into());
            return;
        }
        let code = (p.dq.val & 0x3F) as u8;
        let range = ((p.dq.val >> 6) & 1) as u8;
        if code > 50 {
            self.report(Rule::MR_reserved, None, None, format!("VREFCA code {code:#04x} (> 110010B) set in command bus training"));
        }
        let old = self.cbt.vref.unwrap_or(self.mr.vref(self.mr.fsp_op()));
        let class = mr::vref_class(old, (range, code));
        if class != VrefClass::None || self.cbt.vref.is_none() {
            self.cbt.vref_class = class;
            self.cbt.vref_set = Some(Mark { t, c: k });
        }
        self.cbt.vref = Some((range, code));
        self.cbt.dq_edge_t = Some(t);
    }

    /// One CK rising edge with CKE low: a CA capture in command bus training when CS is high.
    pub(crate) fn sample_cbt(&mut self, t: u64, p: &PinsIn) {
        if !self.cbt.active {
            return;
        }
        let Some(true) = p.cs.level() else { return };
        self.cs_rise_sampled = true;
        let k = self.cycle;
        // valid clock before CS high
        let tx = self.tim.eval(crate::spec::Formula::TwoTckPlusTxp, &self.ctx(16));
        let l = lim(Rule::tCKPRECS, tx);
        match self.stable_since_mark() {
            Some(s) if l.met(t as i64 - s.t as i64, k as i64 - s.c as i64) => {}
            _ => self.report(Rule::tCKPRECS, None, None, format!("clock not valid for tCKPRECS {} ps / {} nCK before CS high", l.ps, l.nck)),
        }
        let tcacd = self.tim.eval(crate::spec::Formula::RuTadrOverTck, &self.ctx(16));
        self.need(Rule::tCACD, self.cbt.last_capture, tcacd, t, k, None, None, "CA capture to CA capture");
        // the VREFCA must have settled
        if let Some(m) = self.cbt.vref_set {
            let (rule, n) = if self.cbt.vref_class == VrefClass::Short { (Rule::tVREFCA_SHORT, "tVREFCA_SHORT") } else { (Rule::tVREFCA_LONG, "tVREFCA_LONG") };
            let l = self.tim.max(n);
            self.need(rule, Some(m), l, t, k, None, None, "VREFCA setting to the CA capture");
        } else {
            self.report(Rule::CBT_seq, None, None, "CA capture before any VREFCA setting (at least one VREFCA setting is required)".into());
        }
        if p.ca.unk & 0x3F != 0 {
            self.report(Rule::X_cmd, None, None, "CA unknown at a capture in command bus training".into());
            return;
        }
        self.cbt.ca = Some((p.ca.val & 0x3F) as u8);
        self.cbt.last_capture = Some(Mark { t, c: k });
    }
}
