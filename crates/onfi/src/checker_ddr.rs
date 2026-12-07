// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR2 / NV-DDR3 rules of the checker (ONFI 5.2 Section 4.18.4, 4.19.3, 4.20.3). NV-DDR rules are in `checker_nvddr.rs`.
//!
//! Command / address cycles reuse the WE_n latch rules of the SDR path with the names tCALS / tCALH / tCAS / tCAH. The data input
//! burst is judged on the host's DQS edges, the data output burst on the host's RE_n edges and the target's DQS edges.
//! Defined here: odd-length bursts, the complementary pins, warm-up cycles, ODT and the training windows are not checked.

use crate::Ps;
use crate::checker::{Checker, Dl, Rule};
use crate::pins::{PinsIn, PinsOut};
use crate::spec::Iface;
use std::collections::VecDeque;

#[derive(Default, Clone, Debug)]
pub struct DdrChk {
    /// data input: 0 idle, 1 preamble, 2 active
    pub din: u8,
    pub t_fall0: Option<Ps>,
    pub t_rise: Option<Ps>,
    pub t_fall: Option<Ps>,
    pub t_last_in: Option<Ps>,
    pub dqs_hi_since: Option<Ps>,
    pub dout: bool,
    /// at least one data RE_n edge after the preamble fall (the burst-end timeout applies only then)
    pub re_data: bool,
    pub re_q: VecDeque<Ps>,
    pub t_re_first: Option<Ps>,
    pub dqs_oe_seen: bool,
    pub t_dqs_edge: Option<Ps>,
    /// ONFI-D10: (time of the last data-latching DQS edge, the last DQ change before it) until the next DQ change judges the window
    pub win: Option<(Ps, Option<Ps>)>,
    /// NV-DDR state (checker_nvddr.rs)
    pub nv: crate::checker_nvddr::NvChk,
}

impl Checker {
    pub(crate) fn ddr_edges(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, qo: &PinsOut, o: &PinsOut) {
        if self.cfg.iface == Iface::NvDdr {
            return self.nvddr_edges(t, q, p, qo, o);
        }
        let sel = !p.ce_n;
        // DQS bookkeeping (both drivers)
        if !q.dqs && p.dqs {
            self.ddr.dqs_hi_since = Some(t);
        }
        if q.dqs && !p.dqs {
            self.ddr.dqs_hi_since = None;
        }
        // start of an idle (burst-capable) state: DQS and RE_n must have been high for tDBS
        let was_not_idle = q.cle || q.ale || q.ce_n;
        if sel && was_not_idle && !p.cle && !p.ale {
            if !p.dqs {
                self.report(Rule::Tdbs, t, "DQS low at the start of a data burst".into());
            } else {
                self.chk_min(Rule::Tdbs, "tDBS", t, self.ddr.dqs_hi_since, "DQS high before the burst");
            }
            self.chk_min(Rule::Tdbs, "tDBS", t, self.s.re_rise, "RE_n high before the burst");
        }
        // a confirm command after a data input burst: WE_n may fall only tWPSTH after the last DQS edge
        if q.we_n && !p.we_n && sel && p.cle {
            self.chk_min(Rule::Twpsth, "tWPSTH", t, self.ddr.t_last_in, "last DQS edge to WE_n");
        }
        self.we_edges(t, q, p, o);
        let ca = p.cle || p.ale;
        if ca || !sel {
            if self.ddr.din == 2 && ((!q.cle && p.cle) || (!q.ale && p.ale) || (!q.ce_n && p.ce_n)) {
                // burst exit: the postamble is the time DQS stayed low after the last data edge
                self.chk_min(Rule::Twpst, "tWPST", t, self.ddr.t_fall, "DQS postamble");
            }
            if self.ddr.dout && (q.we_n && !p.we_n || (!q.cle && p.cle) || (!q.ale && p.ale)) {
                self.ddr.dout = false;
                self.ddr.re_q.clear();
            }
            self.ddr.din = 0;
            return;
        }
        // ---- data input burst (host drives DQS) ----
        if p.we_n && q.dqs != p.dqs && p.host_dqs_oe && self.last_op != 0 {
            let ds = self.tim.ds_name();
            if !p.dqs {
                if self.ddr.din == 0 {
                    self.ddr.din = 1;
                    self.ddr.t_fall0 = Some(t);
                } else if self.ddr.din == 2 {
                    if let Some(n) = ds {
                        self.chk_min(Rule::TdsDq, n, t, self.s.dq_chg, "DQ setup before DQS fall");
                    }
                    self.chk_min(Rule::Tdqsh, "tDQSH (abs)", t, self.ddr.t_rise, "DQS high pulse");
                    self.chk_max(Rule::Tdqsh, "tDQSH (abs)", t, self.ddr.t_rise, "DQS high pulse");
                    self.note_cycle(t, crate::checker::Cyc::Din, p.dq);
                }
                self.ddr.t_fall = Some(t);
            } else {
                match self.ddr.din {
                    1 => {
                        self.chk_min(Rule::Twpre, "tWPRE", t, self.ddr.t_fall0, "DQS preamble");
                        if self.last_cyc == Some(crate::checker::Cyc::Addr) {
                            // tADL to the first data-latching DQS edge (defined here)
                            self.chk_min(Rule::Tadl, "tADL", t, self.s.addr_rise, "address to first DQS edge");
                        }
                        self.ddr.din = 2;
                    }
                    2 => {
                        self.chk_min(Rule::Tdqsl, "tDQSL (abs)", t, self.ddr.t_fall, "DQS low pulse");
                        self.chk_max(Rule::Tdqsl, "tDQSL (abs)", t, self.ddr.t_fall, "DQS low pulse");
                        let lim = self.tim.tdsc_abs_min_fs();
                        self.chk_min_v(Rule::Tdsc, "tDSC(abs)", lim, t, self.ddr.t_rise, "DQS period");
                    }
                    _ => {}
                }
                if self.ddr.din == 2
                    && let Some(n) = ds
                {
                    self.chk_min(Rule::TdsDq, n, t, self.s.dq_chg, "DQ setup before DQS rise");
                }
                if self.ddr.din == 2 {
                    // every data-latching DQS edge is a data cycle (Set Features parameters select the next interface)
                    self.note_cycle(t, crate::checker::Cyc::Din, p.dq);
                }
                self.ddr.t_rise = Some(t);
            }
            self.ddr.t_last_in = Some(t);
            self.ddr.t_dqs_edge = Some(t);
            if self.ddr.din == 2 && self.tim.dq_window_fs().is_some() {
                self.ddr.win = Some((t, self.s.dq_chg));
            }
        }
        // ---- data output burst (host drives RE_n, the target drives DQS) ----
        if self.ddr.dout {
            // the burst is over tRC + tDQSRE(max) after its last edge (the target's release time); a later RE_n edge is idle traffic
            let tail = self.tim.min("tRC(avg) or tRC") + self.tim.max("tDQSRE");
            if self.ddr.re_data && self.s.last_re_cycle.is_some_and(|l| t > l + tail) {
                self.ddr.dout = false;
                self.ddr.re_data = false;
                self.ddr.re_q.clear();
            }
        }
        if q.re_n != p.re_n && (!self.ddr.dout && !p.re_n || self.ddr.dout) {
            if !p.re_n && !self.ddr.dout {
                // preamble: the first RE_n fall of a burst
                self.re_start_checks(t);
                self.ddr.dout = true;
                self.ddr.re_data = false;
                self.ddr.re_q.clear();
                self.ddr.t_re_first = Some(t);
                self.ddr.dqs_oe_seen = false;
                self.s.re_fall = Some(t);
                self.s.re_rise = None;
                let d = self.tim.max("tDQSD");
                self.arm_dqsd(t + d, t);
            } else if self.ddr.dout {
                let lim = self.tim.trc_abs_min_fs();
                let trp = ["tREH/tRP(abs) (no training)", "tRP(abs) (with training)"].into_iter().find(|n| self.tim.has_min(n));
                let treh = ["tREH/tRP(abs) (no training)", "tREH(abs) (with training)"].into_iter().find(|n| self.tim.has_min(n));
                // the first low pulse of a burst is the read preamble: only pulses between two data edges have a maximum
                let between = self.ddr.re_data;
                if p.re_n {
                    if let Some(n) = trp {
                        self.chk_min(Rule::Trp, n, t, self.s.re_fall, "RE_n low pulse");
                        if between {
                            self.chk_max(Rule::Trp, n, t, self.s.re_fall, "RE_n low pulse");
                        }
                    }
                    self.chk_min_v(Rule::Trc, "tRC(abs)", lim, t, self.s.re_rise, "RE_n period (rise to rise)");
                    self.s.re_rise = Some(t);
                } else {
                    if let Some(n) = treh {
                        self.chk_min(Rule::Treh, n, t, self.s.re_rise, "RE_n high pulse");
                        if between {
                            self.chk_max(Rule::Treh, n, t, self.s.re_rise, "RE_n high pulse");
                        }
                    }
                    self.chk_min_v(Rule::Trc, "tRC(abs)", lim, t, self.s.re_fall, "RE_n period (fall to fall)");
                    self.s.re_fall = Some(t);
                }
                self.ddr.re_q.push_back(t);
                self.ddr.re_data = true;
                let d = self.tim.max("tDQSRE");
                self.arm_dqsre(t + d, t);
            }
            self.s.last_re_cycle = Some(t);
        }
        // target's DQS: drive start (tDQSD) and edges (tDQSRE)
        if self.ddr.dout {
            if !qo.dqs_oe && o.dqs_oe {
                self.ddr.dqs_oe_seen = true;
                if let Some(f) = self.ddr.t_re_first {
                    let d = t - f;
                    if self.tim.below_min("tDQSD", d) || self.tim.above_max("tDQSD", d) {
                        self.report(Rule::Tdqsd, t, format!("DQS driven {d} ps after RE_n fell"));
                    }
                }
            } else if o.dqs_oe && qo.dqs != o.dqs {
                if let Some(e) = self.ddr.re_q.pop_front() {
                    let d = t - e;
                    if self.tim.below_min("tDQSRE", d) || self.tim.above_max("tDQSRE", d) {
                        self.report(Rule::Tdqsre, t, format!("DQS edge {d} ps after its RE_n edge"));
                    }
                }
            }
        }
    }

    pub(crate) fn arm_dqsd(&mut self, at: Ps, since: Ps) {
        self.dls.push((at, Dl::Dqsd(since)));
    }

    pub(crate) fn arm_dqsre(&mut self, at: Ps, since: Ps) {
        self.dls.push((at, Dl::Dqsre(since)));
    }

    /// Deadlines of the DDR rules (called from `Checker::deadline`).
    pub(crate) fn ddr_deadline(&mut self, t: Ps, d: Dl, o: &PinsOut) {
        if self.cfg.iface == Iface::NvDdr {
            return self.nv_deadline(t, d, o);
        }
        match d {
            Dl::Dqsd(f) => {
                if self.ddr.dout && self.ddr.t_re_first == Some(f) && !self.ddr.dqs_oe_seen && !o.dqs_oe {
                    self.report(Rule::Tdqsd, t, "DQS not driven within tDQSD of RE_n falling".into());
                }
            }
            Dl::Dqsre(e) => {
                // an edge arriving at this very instant is at the limit: the arrival check judges it
                let arriving = o.dqs_oe && self.prev.is_some_and(|(_, po)| po.dqs != o.dqs);
                if !arriving && self.ddr.dout && self.ddr.re_q.front() == Some(&e) {
                    self.report(Rule::Tdqsre, t, "no DQS edge within tDQSRE of the RE_n edge".into());
                    self.ddr.re_q.pop_front();
                }
            }
            _ => {}
        }
    }

    /// Hold checks of level changes against the last DQS edge (data input burst), DDR2/3 and NV-DDR.
    pub(crate) fn ddr_hold(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, dq_changed: bool) {
        if self.cfg.iface == Iface::NvDdr {
            return self.nvddr_hold(t, q, p, dq_changed);
        }
        if dq_changed && self.ddr.din == 2 && !p.cle && !p.ale && self.ddr.t_dqs_edge.is_some_and(|e| e < t || e == t) {
            if let Some(n) = self.tim.dh_name() {
                let e = self.ddr.t_dqs_edge;
                if e != Some(t) {
                    self.chk_min(Rule::TdhDq, n, t, e, "DQ hold after DQS edge");
                }
            }
            // ONFI-D10: modes 13..22 have no tDS / tDH, only the width of the window the DQS edge sits in
            if let (Some(w), Some((e, chg))) = (self.tim.dq_window_fs(), self.ddr.win)
                && e < t
            {
                self.ddr.win = None;
                self.chk_min_v(Rule::DqWin, "DQ window (tDS+tDH / tDIVW1)", w, t, chg, "DQ-stable window around a DQS edge");
            }
        }
        // postamble: DQS rising to idle (or the burst leaving) less than tWPST after the last falling edge
        if self.ddr.din == 2 && !q.dqs && p.dqs && p.host_dqs_oe && self.s.we_rise.is_some() {
            // handled with the data edges: a rising edge here is a data edge
        }
    }
}
