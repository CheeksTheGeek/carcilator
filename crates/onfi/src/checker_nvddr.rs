// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! NV-DDR rules of the checker (ONFI 5.2 Section 4.18.3, 4.19.2, 4.20.2).
//!
//! Pin meaning: `we_n` is CLK, `re_n` is W/R_n. Every CLK rising edge with CE_n low samples (CLE, ALE, W/R_n) = a bus state
//! (Table 4-5): 01x1 command, 10x1 address, 1111 data input, 1110 data output, 00xx idle / bus driving.
//!
//! Data input: each data-input bus state grants two data latches, one per DQS edge (a DQS edge with no grant outstanding is the
//! preamble fall or the postamble return, not data). Data output: every CLK edge of a data-output bus state (the rising edge that
//! samples it, then the falling edge that follows) must be answered by a DQS edge tDQSCK later.
//!
//! Defined here (the spec leaves them open): tCAD is measured rising edge to rising edge from the previous non-idle cycle
//! (Figure 4-31 note 1); tQH uses the lower bound of tHP, 0.43 tCK; the CLK-stopped data input of Figure 4-34 / 4-35 (tDPZ) is
//! not supported (parameter page byte 143 bit 2 = 0, the host keeps CLK running); tAC is not checked (DQ is judged against DQS by
//! tDQSQ / tQH); the average tCK over 200 cycles is not checked (each cycle is judged against tCK(abs)).

use crate::Ps;
use crate::checker::{Checker, Cyc, Dl, Rule};
use crate::pins::{PinsIn, PinsOut};
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Bus {
    #[default]
    Idle,
    Ca,
    DIn,
    DOut,
}

#[derive(Default, Clone, Debug)]
pub struct NvChk {
    pub t_last: Ps,
    pub t_rise: Option<Ps>,
    pub t_fall: Option<Ps>,
    pub t_cle: Option<Ps>,
    pub t_ale: Option<Ps>,
    pub t_wr: Option<Ps>,
    pub prev: Bus,
    pub t_prev_active: Option<Ps>,
    pub t_ca: Option<Ps>,
    pub ca_hold: bool,
    pub quota: u32,
    pub first_edge: bool,
    pub t_s0: Option<Ps>,
    pub t_pre_fall: Option<Ps>,
    pub t_dqs_rise: Option<Ps>,
    pub t_dqs_fall: Option<Ps>,
    pub t_last_dfall: Option<Ps>,
    pub hold_pending: Option<Ps>,
    pub dss_pend: Option<Ps>,
    pub wr_fall: Option<Ps>,
    pub wr_rise: Option<Ps>,
    pub wr_out: bool,
    pub dqs_oe_seen: bool,
    pub out_q: VecDeque<Ps>,
    pub out_cyc: bool,
    pub out_pending_wr: bool,
    pub t_dqs_out: Option<Ps>,
}

impl Checker {
    fn nv_cad_name(&self) -> &'static str {
        if self.cfg.cad_slow { "tCADs" } else { "tCADf" }
    }

    /// tCKWR in femtoseconds: RoundUp{(tDQSCK(max) + tCK) / tCK} clocks of the host period.
    fn nv_tckwr_fs(&self) -> i64 {
        let p = self.tim.period as i64;
        let n = (self.tim.max("tDQSCK") as i64 + p + p - 1) / p;
        n * p * 1000
    }

    /// tQH (fs): tHP lower bound (tCKH(abs) minimum) minus tQHS maximum.
    pub(crate) fn nv_tqh_fs(&self) -> i64 {
        self.tim.min_fs("tCKH(abs)").unwrap_or(0) - self.tim.max_fs("tQHS").unwrap_or(0)
    }

    pub(crate) fn nvddr_edges(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, qo: &PinsOut, o: &PinsOut) {
        let sel = !p.ce_n;
        if q.ce_n && !p.ce_n {
            // a clock that ran while CE_n was high is not judged: pulses are measured inside one selection
            self.ddr.nv.t_rise = None;
            self.ddr.nv.t_fall = None;
        }
        if !q.ce_n && p.ce_n {
            let keep = self.ddr.nv.t_dqs_out;
            self.ddr.nv = NvChk { t_dqs_out: keep, wr_out: self.ddr.nv.wr_out, wr_rise: self.ddr.nv.wr_rise, ..Default::default() };
            self.s.we_fall = None;
        }
        // last-change stamps of the control pins
        if q.cle != p.cle {
            self.ddr.nv.t_cle = Some(t);
        }
        if q.ale != p.ale {
            self.ddr.nv.t_ale = Some(t);
        }
        if q.re_n != p.re_n {
            self.ddr.nv.t_wr = Some(t);
        }
        // ---- CLK falling edge
        if q.we_n && !p.we_n {
            if sel {
                if let Some(r) = self.ddr.nv.t_rise {
                    let d = t - r;
                    if self.tim.below_min("tCKH(abs)", d) || self.tim.above_max("tCKH(abs)", d) {
                        self.report(Rule::Tckh, t, format!("CLK high {d} ps outside tCKH(abs)"));
                    }
                }
                if self.ddr.nv.out_cyc {
                    self.ddr.nv.out_cyc = false;
                    // The falling-edge item of a data output cycle is owed only while W/R_n is still low at that CLK edge (defined here, like
                    // the target model): a host that raised W/R_n before it (ONFI-N11, W/R_n high earlier than tCKWR clocks) ended the data
                    // output itself, and the checker must not also blame the target for the DQS edge it was told to stop (one defect, one rule).
                    // A conforming host raises W/R_n at least one clock after the last data output cycle, so this never excuses a conforming run.
                    if !p.re_n {
                        self.ddr.nv.out_q.push_back(t);
                        let d = self.tim.max("tDQSCK");
                        self.arm_dqsre(t + d, t);
                    }
                }
            }
            self.ddr.nv.t_fall = Some(t);
        }
        // ---- CLK rising edge
        if !q.we_n && p.we_n {
            if sel {
                if let Some(f) = self.ddr.nv.dss_pend.take() {
                    self.chk_min(Rule::Tdss, "tDSS", t, Some(f), "DQS fall to the next CLK rise");
                }
                if let Some(r) = self.ddr.nv.t_rise {
                    let d = (t - r) as i64 * 1000;
                    let pf = self.tim.period as i64 * 1000;
                    let lo = pf + self.tim.min_fs("tJIT(per)").unwrap_or(0);
                    let hi = pf + self.tim.max_fs("tJIT(per)").unwrap_or(0);
                    if d < lo || d > hi {
                        self.report(Rule::Tck, t, format!("CLK period {} ps outside tCK(abs) {lo}..{hi} fs", t - r));
                    }
                }
                if let Some(f) = self.ddr.nv.t_fall {
                    let d = t - f;
                    if self.tim.below_min("tCKL(abs)", d) || self.tim.above_max("tCKL(abs)", d) {
                        self.report(Rule::Tckl, t, format!("CLK low {d} ps outside tCKL(abs)"));
                    }
                }
                self.s.we_rise = Some(t);
                self.nv_sample(t, p, o);
            }
            self.ddr.nv.t_rise = Some(t);
        }
        // ---- W/R_n edges
        if sel && q.re_n && !p.re_n {
            self.ddr.nv.wr_fall = Some(t);
            self.ddr.nv.dqs_oe_seen = false;
            self.ddr.nv.wr_out = true;
            let d = self.tim.max("tDQSD");
            self.arm_dqsd(t + d, t);
        }
        if sel && !q.re_n && p.re_n && self.ddr.nv.wr_out {
            self.ddr.nv.wr_rise = Some(t);
            let d = self.tim.max("tDQSHZ");
            self.dls.push((t + d, Dl::Dqshz(t)));
        }
        // ---- DQS driven by the host: data input edges
        if sel && p.re_n && q.dqs != p.dqs && p.host_dqs_oe {
            self.nv_dqs_in(t, p);
        }
        // ---- the target's DQS / DQ
        if !qo.dqs_oe && o.dqs_oe {
            self.ddr.nv.dqs_oe_seen = true;
            if let Some(f) = self.ddr.nv.wr_fall {
                let d = t - f;
                if self.tim.below_min("tDQSD", d) || self.tim.above_max("tDQSD", d) {
                    self.report(Rule::Tdqsd, t, format!("DQS driven {d} ps after W/R_n fell"));
                }
            }
        } else if o.dqs_oe && qo.dqs != o.dqs {
            if let Some(e) = self.ddr.nv.out_q.pop_front() {
                let d = t - e;
                if self.tim.below_min("tDQSCK", d) || self.tim.above_max("tDQSCK", d) {
                    self.report(Rule::Tdqsck, t, format!("DQS edge {d} ps after its CLK edge"));
                }
            }
            self.ddr.nv.t_dqs_out = Some(t);
            let d = self.tim.max("tDQSQ");
            self.dls.push((t + d, Dl::Dqsq(t)));
        }
        if o.dq_oe && qo.dq_x == 0 && o.dq_x != 0 && qo.dq_oe {
            let tqh = self.nv_tqh_fs();
            if let Some(e) = self.ddr.nv.t_dqs_out
                && t >= e
                && ((t - e) as i64) * 1000 < tqh
            {
                self.report(Rule::Tqh, t, format!("DQ unknown {} ps after the DQS edge (tQH {tqh} fs)", t - e));
            }
        }
    }

    /// One CLK rising edge with CE_n low: classify the bus state and check the cycle.
    fn nv_sample(&mut self, t: Ps, p: &PinsIn, o: &PinsOut) {
        let (cle, ale, wr) = (p.cle, p.ale, p.re_n);
        if cle != ale && !wr {
            self.report(Rule::NvRes, t, "reserved bus state (one of CLE / ALE high, W/R_n low)".into());
        }
        // setup of the sampled control pins
        let (tc, ta, tw) = (self.ddr.nv.t_cle, self.ddr.nv.t_ale, self.ddr.nv.t_wr);
        self.chk_min(Rule::Tcls, "tCALS", t, tc, "CLE setup");
        self.chk_min(Rule::Tals, "tCALS", t, ta, "ALE setup");
        self.chk_min(Rule::WrS, "tCALS", t, tw, "W/R_n setup");
        let kind = match (cle, ale, wr) {
            (true, false, true) => Bus::Ca,
            (false, true, true) => Bus::Ca,
            (true, true, true) => Bus::DIn,
            (true, true, false) => Bus::DOut,
            _ => Bus::Idle,
        };
        // W/R_n sampled high after a data output burst
        if wr && self.ddr.nv.out_pending_wr {
            self.ddr.nv.out_pending_wr = false;
            let lim = self.nv_tckwr_fs();
            self.chk_min_v(Rule::Tckwr, "tCKWR", lim, t, self.s.last_re_cycle, "last data output cycle to W/R_n high");
        }
        let start = kind != Bus::Idle && kind != self.ddr.nv.prev;
        if start || (kind == Bus::Ca) {
            self.chk_min(Rule::Tcs, "tCS", t, self.s.ce_fall, "CE_n setup");
            let n = self.nv_cad_name();
            self.chk_min(Rule::Tcad, n, t, self.ddr.nv.t_prev_active, "previous non-idle cycle to this cycle");
            if matches!(kind, Bus::Ca | Bus::DIn) {
                self.chk_min(Rule::Trhw, "tRHW", t, self.s.last_re_cycle, "data out to this cycle");
                self.chk_min(Rule::Tww, "tWW", t, self.s.wp_chg, "WP_n to cycle");
                if let Some(c) = self.s.confirm_rise {
                    let l = self.tim.max_fs("tWB").unwrap_or(0);
                    self.chk_min_v(Rule::Twb, "tWB", l, t, Some(c), "after confirm");
                }
                if let Some(i) = self.s.itc_start {
                    let l = self.tim.max_fs("tITC").unwrap_or(0);
                    self.chk_min_v(Rule::Titc, "tITC", l, t, Some(i), "after interface change");
                }
            }
        }
        match kind {
            Bus::Ca => {
                self.chk_min(Rule::Tds, "tCAS", t, self.s.dq_chg, "DQ setup");
                if p.dq_x != 0 {
                    self.report(Rule::DqX, t, "DQ unknown at a command / address latch".into());
                }
                let cmd = cle;
                let latched_busy = !o.rb_n && !matches!((cmd, p.dq), (true, 0x70 | 0x78 | 0xFF | 0xFC | 0xFA));
                if latched_busy {
                    self.report(Rule::BusyCmd, t, format!("cycle {:#04x} while R/B_n low", p.dq));
                }
                self.note_cycle(t, if cmd { Cyc::Cmd } else { Cyc::Addr }, p.dq);
                self.ddr.nv.quota = 0;
                self.ddr.nv.t_ca = Some(t);
                self.ddr.nv.ca_hold = true;
            }
            Bus::DIn => {
                if start {
                    if !o.rb_n {
                        self.report(Rule::BusyCmd, t, "data input cycle while R/B_n low".into());
                    }
                    if self.ce_high_long {
                        self.chk_min(Rule::Tcs3, "tCS3", t, self.s.ce_fall, "CE_n setup (data input)");
                    }
                    if self.last_cyc == Some(Cyc::Addr) {
                        self.chk_min(Rule::Tadl, "tADL", t, self.s.addr_rise, "address to data");
                    }
                    self.ddr.nv.first_edge = true;
                    self.ddr.nv.t_s0 = Some(t);
                    self.ddr.nv.quota = 0;
                }
                self.ddr.nv.quota += 2;
            }
            Bus::DOut => {
                if start {
                    self.chk_min(Rule::Twrck, "tWRCK", t, self.ddr.nv.wr_fall, "W/R_n fall to data output");
                    self.chk_min(Rule::Trr, "tRR", t, self.s.rb_rise, "R/B_n to data output");
                    let ca = self.ddr.nv.t_ca;
                    match self.last_op {
                        0x70 | 0x78 | 0x90 if self.last_cyc != Some(Cyc::Din) => {
                            self.chk_min(Rule::Twhr, "tWHR", t, ca, "command to data output");
                        }
                        0xE0 => {
                            let l = self.cfg.tccs as i64 * 1000;
                            self.chk_min_v(Rule::Tccs, "tCCS", l, t, ca, "command to data output");
                        }
                        _ => {}
                    }
                }
                self.s.last_re_cycle = Some(t);
                self.ddr.nv.out_cyc = true;
                self.ddr.nv.out_pending_wr = true;
                self.ddr.nv.out_q.push_back(t);
                let d = self.tim.max("tDQSCK");
                self.arm_dqsre(t + d, t);
            }
            Bus::Idle => {}
        }
        if kind != Bus::Idle {
            self.ddr.nv.t_prev_active = Some(t);
        }
        if kind != Bus::Ca {
            self.ddr.nv.ca_hold = false;
        }
        self.ddr.nv.prev = kind;
    }

    /// A DQS edge driven by the host.
    fn nv_dqs_in(&mut self, t: Ps, p: &PinsIn) {
        if self.ddr.nv.quota > 0 && self.ddr.nv.t_s0.is_some() {
            self.ddr.nv.quota -= 1;
            if p.dqs {
                if self.ddr.nv.first_edge {
                    self.ddr.nv.first_edge = false;
                    if let Some(s0) = self.ddr.nv.t_s0 {
                        let d = t - s0;
                        if self.tim.below_min("tDQSS", d) || self.tim.above_max("tDQSS", d) {
                            self.report(Rule::Tdqss, t, format!("first DQS rise {d} ps after its CLK edge"));
                        }
                    }
                    self.chk_min(Rule::Twpre, "tWPRE", t, self.ddr.nv.t_pre_fall, "DQS preamble");
                } else {
                    let l = self.tim.min_fs("tDSC").unwrap_or(0);
                    self.chk_min_v(Rule::Tdsc, "tDSC", l, t, self.ddr.nv.t_dqs_rise, "DQS period");
                    if let Some(f) = self.ddr.nv.t_dqs_fall {
                        let d = t - f;
                        if self.tim.below_min("tDQSL", d) || self.tim.above_max("tDQSL", d) {
                            self.report(Rule::Tdqsl, t, format!("DQS low {d} ps outside tDQSL"));
                        }
                    }
                }
                self.ddr.nv.t_dqs_rise = Some(t);
            } else {
                if let Some(r) = self.ddr.nv.t_dqs_rise {
                    let d = t - r;
                    if self.tim.below_min("tDQSH", d) || self.tim.above_max("tDQSH", d) {
                        self.report(Rule::Tdqsh, t, format!("DQS high {d} ps outside tDQSH"));
                    }
                }
                self.chk_min(Rule::Tdsh, "tDSH", t, self.ddr.nv.t_rise, "CLK rise to DQS fall");
                self.ddr.nv.dss_pend = Some(t);
                self.ddr.nv.t_dqs_fall = Some(t);
                self.ddr.nv.t_last_dfall = Some(t);
            }
            if let Some(n) = self.tim.ds_name() {
                self.chk_min(Rule::TdsDq, n, t, self.s.dq_chg, "DQ setup before DQS");
            }
            self.ddr.nv.hold_pending = Some(t);
            self.note_cycle(t, Cyc::Din, p.dq);
        } else if !p.dqs {
            self.ddr.nv.t_pre_fall = Some(t);
        } else if let Some(f) = self.ddr.nv.t_last_dfall.take() {
            self.chk_min(Rule::Twpst, "tWPST", t, Some(f), "DQS postamble");
        }
    }

    /// Deadlines of the NV-DDR rules.
    pub(crate) fn nv_deadline(&mut self, t: Ps, d: Dl, o: &PinsOut) {
        match d {
            Dl::Dqsd(f) => {
                if self.ddr.nv.wr_fall == Some(f) && !self.ddr.nv.dqs_oe_seen && !o.dqs_oe {
                    self.report(Rule::Tdqsd, t, "DQS not driven within tDQSD of W/R_n falling".into());
                }
            }
            Dl::Dqsre(e) => {
                // an edge arriving at this very instant is at the limit: the arrival check judges it
                let arriving = o.dqs_oe && self.prev.is_some_and(|(_, po)| po.dqs != o.dqs);
                if !arriving && self.ddr.nv.out_q.front() == Some(&e) {
                    // Excused (defined here): the host raised W/R_n after this CLK edge early enough that the target was entitled to have released
                    // DQS (tDQSHZ after the rise) before the edge was due. That is a host that broke tCKWR (ONFI-N11 reports it); a conforming host
                    // raises W/R_n at least tCKWR clocks after the last data output cycle, which keeps every owed edge inside the release window.
                    let released = self.ddr.nv.wr_rise.is_some_and(|w| w > e && w + self.tim.max("tDQSHZ") <= t);
                    if !released {
                        self.report(Rule::Tdqsck, t, "no DQS edge within tDQSCK of the CLK edge".into());
                    }
                    self.ddr.nv.out_q.pop_front();
                }
            }
            Dl::Dqsq(e) => {
                if o.dqs_oe && !(o.dq_oe && o.dq_x == 0) && self.ddr.nv.t_dqs_out.is_some_and(|x| x >= e) {
                    self.report(Rule::Tdqsq, t, format!("DQ not valid tDQSQ after the DQS edge at {e}"));
                }
            }
            Dl::Dqshz(w) => {
                if self.ddr.nv.wr_rise == Some(w) && (o.dq_oe || o.dqs_oe) {
                    self.report(Rule::Tdqshz, t, "DQ / DQS still driven tDQSHZ after W/R_n rose".into());
                }
            }
            _ => {}
        }
    }

    pub(crate) fn nvddr_hold(&mut self, t: Ps, q: &PinsIn, p: &PinsIn, dq_changed: bool) {
        if !p.ce_n {
            let r = self.ddr.nv.t_rise;
            if q.cle != p.cle {
                self.chk_min(Rule::Tclh, "tCALH", t, r, "CLE hold");
            }
            if q.ale != p.ale {
                self.chk_min(Rule::Talh, "tCALH", t, r, "ALE hold");
            }
            if q.re_n != p.re_n {
                self.chk_min(Rule::WrH, "tCALH", t, r, "W/R_n hold");
            }
        }
        if dq_changed {
            if let Some(e) = self.ddr.nv.hold_pending.take() {
                if let Some(n) = self.tim.dh_name() {
                    self.chk_min(Rule::TdhDq, n, t, Some(e), "DQ hold after DQS edge");
                }
            } else if self.ddr.nv.ca_hold {
                let r = self.ddr.nv.t_rise;
                self.chk_min(Rule::Tdh, "tCAH", t, r, "DQ hold");
                self.ddr.nv.ca_hold = false;
            }
        }
    }
}
