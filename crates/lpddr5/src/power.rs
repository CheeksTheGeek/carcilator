// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Initialization (§4.1), refresh and RFM (§7.5.1, §7.5.2, §7.7.5), self refresh (§7.5.4), power down (§7.5.7), deep sleep (§7.5.8).

use crate::command::Cmd;
use crate::device::{lim, lit, BankState, Device, Pm};
use crate::pins::PinsIn;
use crate::rules::Rule;
use crate::timing::{ru, Org};

impl Device {
    fn div(&self) -> u64 {
        self.cfg.options.init_div.max(1)
    }

    /// First CS-high edge after RESET_n: tINIT3 (RESET_n high to the first CS toggle) and tINIT4 (clock cycles before it).
    pub(crate) fn on_first_cs(&mut self, t: u64) {
        if self.pm != Pm::Init {
            return;
        }
        let need = lit("tINIT3", self.tm_ps("tINIT3") / self.div());
        let since = t.saturating_sub(self.t_reset_rise);
        if since < need {
            self.v(Rule::tINIT3, None, None, format!("first CS high {since} ps after RESET_n high, need {need} ps"));
        }
        let n4 = lit("tINIT4", self.tm.pristine("tINIT4").max(5));
        if self.clk_edges_since_reset.saturating_sub(1) < n4 {
            self.v(Rule::tINIT4, None, None, format!("only {} clock cycles before the first CS high, need {n4}", self.clk_edges_since_reset.saturating_sub(1)));
        }
    }

    /// A command that is legal during initialization: the first MRW / MRR / MPC / CAS ends it (after tINIT5).
    pub(crate) fn init_cmd(&mut self, c: &Cmd, t: u64) {
        if matches!(c, Cmd::Nop) {
            return;
        }
        if let Some((t0, _)) = self.first_cs_hi {
            let need = lit("tINIT5", self.tm_ps("tINIT5") / self.div());
            let since = self.t_rise.unwrap_or(t).saturating_sub(t0);
            if since < need {
                self.v(Rule::tINIT5, Some(c.abbr()), None, format!("{} {since} ps after the first CS high, need {need} ps", c.abbr()));
            }
        }
        self.pm = Pm::Normal;
        self.init_done = true;
        self.ref_start_t = t;
        self.ref_units = 0;
    }

    // ------------------------------------------------------------------ CS in the power-down states
    pub(crate) fn cs_async(&mut self, t: u64, p: &PinsIn) {
        let cs = p.cs.level();
        let prev = self.cs_prev;
        if cs == prev {
            return;
        }
        let in_pd = matches!(self.pm, Pm::PowerDown | Pm::SelfRefreshPd | Pm::DeepSleep);
        if cs == Some(true) {
            if let Some(x) = self.pd_exit_t {
                // tCSL: CS low time after the exit pulse
                let need = lim(Rule::tCSL, self.tm_ps("tCSL"));
                if !in_pd && t.saturating_sub(x) < need {
                    self.v(Rule::tCSL, None, None, format!("CS high {} ps after the power-down exit, tCSL = {need} ps", t - x));
                }
            }
            if in_pd && self.cfg.options.clock_stop && self.init_done {
                // the clock must be valid for 2 nCK before CS goes high (tCKCSH): after a stop it has to be running again, for 2 tCK
                let tck = self.tck_meas.max(1);
                let need = lim(Rule::tCKCSH, 2 * tck);
                let stopped = self.t_rise.is_none_or(|r| t.saturating_sub(r) > 4 * self.cfg.tck_ps);
                if stopped {
                    self.v(Rule::tCKCSH, None, None, "CS high while the clock is stopped".into());
                } else if let Some(r) = self.clk_restart_t.filter(|&r| r > self.pd_entry_t) {
                    if t.saturating_sub(r) < need {
                        self.v(Rule::tCKCSH, None, None, format!("CS high {} ps after the clock restart, tCKCSH = {need} ps", t.saturating_sub(r)));
                    }
                }
            }
            if in_pd {
                self.pd_cs_hi_t = Some(t);
                let lowfor = t.saturating_sub(self.pd_entry_t);
                if self.pm == Pm::DeepSleep {
                    let need = lim(Rule::tPDN, self.nck("tPDN") * self.tck_meas);
                    if lowfor < need {
                        self.v(Rule::tPDN, Some("SRE"), None, format!("CS high {lowfor} ps after deep sleep entry, tPDN = {need} ps"));
                    }
                } else {
                    let need = lim(Rule::tCSPD, self.nck("tCSPD") * self.tck_meas);
                    if lowfor < need {
                        self.v(Rule::tCSPD, Some("PDE"), None, format!("CS high {lowfor} ps after PDE, tCSPD = {need} ps"));
                    }
                }
            }
        } else if cs == Some(false) && in_pd {
            if let Some(h) = self.pd_cs_hi_t.take() {
                let w = t - h;
                let need = lim(Rule::tCSH, self.tm_ps("tCSH"));
                if w < need {
                    self.v(Rule::tCSH, None, None, format!("CS high pulse {w} ps, tCSH = {need} ps"));
                } else {
                    self.pd_exit(t);
                }
            }
        }
    }

    fn pd_exit(&mut self, t: u64) {
        self.pd_exit_t = Some(t);
        match self.pm {
            Pm::PowerDown => self.pm = Pm::Normal,
            Pm::SelfRefreshPd => {
                self.pm = Pm::SelfRefresh;
                if let Some(d) = self.dsm_exit_t {
                    let need = lit("tXDSM_XP", self.tm_ps("tXDSM_XP") / self.div());
                    if t.saturating_sub(d) < need {
                        self.v(Rule::tXDSM_XP, Some("PDX"), None, format!("power-down exit {} ps after deep sleep exit, tXDSM_XP = {need} ps", t - d));
                    }
                }
            }
            Pm::DeepSleep => {
                let need = lit("tPDN_DSM", self.tm_ps("tPDN_DSM") / self.div());
                if t.saturating_sub(self.dsm_entry_t) < need {
                    self.v(Rule::tPDN_DSM, Some("SRE"), None, format!("deep sleep lasted {} ps, minimum {need} ps (defined here as reported)", t - self.dsm_entry_t));
                }
                self.pm = Pm::SelfRefreshPd;
                self.dsm_exit_t = Some(t);
            }
            _ => {}
        }
        self.synced = false;
    }

    // ------------------------------------------------------------------ PDE
    pub(crate) fn pde_checks(&mut self, name: &'static str) {
        let cy = self.cycle;
        self.pd_entry_t = self.t_rise.unwrap_or(self.now);
        let prev = self.prev_cmd_cy;
        if let Some(p) = prev.filter(|_| self.pm != Pm::SelfRefresh) {
            let need = self.nck("tCMDPD");
            self.chk(Rule::tCMDPD, Some(p), need, name, None, "valid command to PDE");
        }
        if !self.rd.is_empty() || !self.wr.is_empty() || self.mrr_busy() {
            self.v(Rule::PM_state, Some(name), None, "PDE while a read / write / MRR burst is in progress".into());
        }
        if self.cbt_active() || self.mr.leveling() {
            self.v(Rule::PM_state, Some(name), None, "PDE during CBT / WCK2CK leveling".into());
        }
        if let Some(m) = self.mrw_done_cy {
            let need = self.nck("tMRWPD");
            self.chk(Rule::tMRWPD, Some(m), need, name, None, "MRW to PDE");
        }
        if let Some(z) = self.last_zq_cy {
            let need = self.nck("tZQPD");
            self.chk(Rule::tZQPD, Some(z), need, name, None, "ZQ start / latch to PDE");
        }
        if let Some(o) = self.last_osc_cy {
            let need = self.nck("tOSCPD");
            self.chk(Rule::tOSCPD, Some(o), need, name, None, "oscillator MPC to PDE");
        }
        if self.pm == Pm::SelfRefresh {
            let need = self.nck("tESPD");
            self.chk(Rule::tESPD, Some(self.sr_entry_cy), need, name, None, "SRE to PDE");
        }
        let _ = cy;
    }

    pub(crate) fn mrr_busy(&self) -> bool {
        self.mrr_cy.is_some_and(|m| self.cycle < m + 1)
    }

    pub(crate) fn enter_pd(&mut self, t: u64, _c: u64) {
        self.pd_from = self.pm;
        self.pm = if self.pm == Pm::SelfRefresh { Pm::SelfRefreshPd } else { Pm::PowerDown };
        self.pd_exit_t = None;
        self.pd_cs_hi_t = None;
        self.synced = false;
        self.sync_until = None;
        self.ws_next = None;
        self.dsm_exit_t = None;
        let _ = t;
    }

    // ------------------------------------------------------------------ self refresh / deep sleep
    pub(crate) fn sre(&mut self, pd: bool, dsm: bool, name: &'static str) {
        let cy = self.cycle;
        self.settle_banks();
        if self.banks.iter().any(|b| b.st != BankState::Idle) || self.pend_act.is_some() {
            self.v(Rule::STATE, Some(name), None, "SRE with a bank open or an ACT pending".into());
        }
        if !self.rd.is_empty() || !self.wr.is_empty() {
            self.v(Rule::PM_state, Some(name), None, "SRE while a read / write burst is in progress".into());
        }
        if self.sr_needs_ref {
            self.v(Rule::SRX_ref, Some(name), None, "SRE without a REFRESH after the previous SRX".into());
        }
        if let Some(p) = self.prev_cmd_cy {
            let _ = p;
        }
        if let Some(l) = self.last_cmd_busy() {
            self.v(Rule::tRFCab, Some(name), None, format!("SRE {l} nCK before a refresh finished"));
        }
        self.sr_entry_cy = cy;
        self.sre_t = self.t_rise.unwrap_or(self.now);
        self.clk_restart_t = None;
        self.synced = false;
        self.sync_until = None;
        self.ws_next = None;
        self.sr_exit_cy = None;
        self.dsm_exit_t = None;
        self.pd_entry_t = self.t_rise.unwrap_or(self.now);
        self.pd_exit_t = None;
        self.pd_cs_hi_t = None;
        if dsm {
            self.pm = Pm::DeepSleep;
            self.dsm_entry_t = self.pd_entry_t;
        } else if pd {
            self.pm = Pm::SelfRefreshPd;
        } else {
            self.pm = Pm::SelfRefresh;
        }
    }

    fn last_cmd_busy(&self) -> Option<u64> {
        let cy = self.cycle;
        if self.all_busy_until > cy {
            return Some(self.all_busy_until - cy);
        }
        self.banks.iter().filter(|b| b.busy_until > cy).map(|b| b.busy_until - cy).max()
    }

    pub(crate) fn srx(&mut self, name: &'static str) {
        let cy = self.cycle;
        if self.pm != Pm::SelfRefresh {
            self.v(Rule::PM_state, Some(name), None, "SRX outside self refresh".into());
            return;
        }
        // time based: the clock may have been stopped in self refresh
        let need = lim(Rule::tSR, self.nck("tSR")) * self.tck_meas;
        let at = self.t_rise.unwrap_or(self.now);
        if at.saturating_sub(self.pd_entry_t) < need {
            self.v(Rule::tSR, Some(name), None, format!("SRX {} ps after SRE, tSR = {need} ps", at - self.pd_entry_t));
        }
        if self.cfg.options.clock_stop {
            if let Some(r) = self.clk_restart_t.take().filter(|&r| r > self.sre_t) {
                let tck = self.tck_meas.max(1);
                let need = lim(Rule::tCKSSR, 2 * tck + self.tm_ps("tXP").max(3 * tck));
                if at.saturating_sub(r) < need {
                    self.v(Rule::tCKSSR, Some(name), None, format!("SRX {} ps after the clock restart, tCKSSR = {need} ps", at.saturating_sub(r)));
                }
            }
        }
        if let Some(d) = self.dsm_exit_t.take() {
            let need = lit("tXSR_DSM", self.tm_ps("tXSR_DSM") / self.div());
            let at = self.t_rise.unwrap_or(self.now);
            if at.saturating_sub(d) < need {
                self.v(Rule::tXSR_DSM, Some(name), None, format!("SRX {} ps after deep sleep exit, tXSR_DSM = {need} ps", at - d));
            }
        }
        self.pm = Pm::Normal;
        self.sr_exit_cy = Some(cy);
        self.sr_needs_ref = true;
        self.pd_exit_t = None;
        self.ref_start_t = self.t_rise.unwrap_or(self.now);
        self.ref_units = 0;
        for b in self.banks.iter_mut() {
            b.pre_cy = b.pre_cy.map(|_| 0);
        }
    }

    // ------------------------------------------------------------------ REF / RFM
    pub(crate) fn refresh(&mut self, bank: Option<u8>, rfm: bool, name: &'static str) {
        let cy = self.cycle;
        self.settle_banks();
        // MR27 OP[0] = 0: CA3 of F1 is ignored, the command is a REF
        let rfm = rfm && self.mr.get(27) & 1 == 1;
        let name = if rfm { "RFM" } else { name };
        let org = self.mode.org;
        let list: Vec<u8> = match bank {
            None => (0..org.banks() as u8).collect(),
            Some(n) if org == Org::B8 => vec![n & 7],
            Some(n) => vec![n & 7, (n & 7) + 8],
        };
        let b = bank.map(|n| n as u32);
        if self.pend_act.is_some() {
            self.v(Rule::ACT_seq, Some(name), b, "refresh between ACT-1 and ACT-2".into());
            self.pend_act = None;
        }
        for &x in &list {
            let bk = self.banks[x as usize];
            if bk.st != BankState::Idle {
                self.v(Rule::REF_state, Some(name), Some(x as u32), format!("{name} to bank {x} which is {:?}", bk.st));
            } else if let Some(p) = bk.pre_cy {
                let (rule, need) = if bk.pre_ab { (Rule::tRPab, self.nck("tRPab")) } else { (Rule::tRPpb, self.nck("tRPpb")) };
                self.chk(rule, Some(p), need, name, Some(x as u32), "precharge to refresh");
            }
            if bk.busy_until > cy {
                self.v(bk.busy_rule, Some(name), Some(x as u32), format!("{name} {} nCK before the refresh of this bank finished", bk.busy_until - cy));
            }
        }
        let (rule_ab, rule_pb, n_ab, n_pb) = if rfm {
            (Rule::tRFMab, Rule::tRFMpb, self.nck("tRFMab"), self.nck("tRFMpb"))
        } else {
            (Rule::tRFCab, Rule::tRFCpb, self.nck("tRFCab"), self.nck("tRFCpb"))
        };
        match bank {
            None => {
                self.all_busy_until = cy + lim(rule_ab, n_ab);
                self.all_busy_rule = rule_ab;
            }
            Some(n) => {
                if let Some((pc, pn)) = self.pbr_last {
                    if pn != (n & 7) {
                        let need = self.nck("tpbR2pbR");
                        self.chk(Rule::tpbR2pbR, Some(pc), need, name, b, "per-bank refresh to per-bank refresh of another bank");
                    }
                }
                if self.act_hist.len() >= 4 {
                    let first = self.act_hist[self.act_hist.len() - 4];
                    let need = self.nck("tFAW");
                    self.chk(Rule::tFAW, Some(first), need, name, b, "per-bank refresh counts in the tFAW window");
                }
                for &x in &list {
                    let bk = &mut self.banks[x as usize];
                    bk.busy_until = cy + lim(rule_pb, n_pb);
                    bk.busy_rule = rule_pb;
                }
                self.pbr_last = Some((cy, n & 7));
                self.act_hist.push_back(cy);
                if self.act_hist.len() > 8 {
                    self.act_hist.pop_front();
                }
            }
        }
        // RAA decrement (RAADEC = 1, defined here: MR57 is not modelled)
        let dec = self.cfg.options.rfm.map_or(0, |(imt, _)| imt);
        for &x in &list {
            let bk = &mut self.banks[x as usize];
            bk.raa = bk.raa.saturating_sub(dec);
        }
        if !rfm {
            self.sr_needs_ref = false;
            self.ref_units += if bank.is_none() { 8 } else { 1 };
        }
    }

    pub(crate) fn drfm(&mut self, bank: u8, name: &'static str) {
        let cy = self.cycle;
        self.settle_banks();
        let bk = self.banks[bank as usize];
        let b = Some(bank as u32);
        if bk.st != BankState::Idle {
            self.v(Rule::REF_state, Some(name), b, format!("DRFMpb to bank {bank} which is {:?}", bk.st));
        }
        if bk.busy_until > cy {
            self.v(bk.busy_rule, Some(name), b, "DRFMpb during a refresh of this bank".into());
        }
        let n = self.nck("tRFMpb");
        let bk = &mut self.banks[bank as usize];
        bk.busy_until = cy + lim(Rule::tRFMpb, n);
        bk.busy_rule = Rule::tRFMpb;
        let dec = self.cfg.options.rfm.map_or(0, |(imt, _)| imt);
        bk.raa = bk.raa.saturating_sub(dec);
    }

    // ------------------------------------------------------------------ per-rising-edge housekeeping
    pub(crate) fn rising_housekeeping(&mut self, t: u64) {
        self.settle_banks();
        if !self.init_done || self.pm != Pm::Normal {
            return;
        }
        let cy = self.cycle;
        let tmax = self.tras_max_nck();
        for i in 0..16 {
            let b = self.banks[i];
            if b.st == BankState::Active && b.ap.is_none() && !b.ras_max_reported && cy.saturating_sub(b.act1) > tmax {
                self.banks[i].ras_max_reported = true;
                self.v(Rule::tRAS_max, Some("ACT-1"), Some(i as u32), format!("row open for more than tRAS(max) = {tmax} nCK"));
            }
        }
        // refresh debt: at most 8 postponed or pulled-in REFab (Table 239), counted in 1/8 REFab units
        let unit = (self.tm_ps("tREFI") / 8).max(1);
        let due = (t.saturating_sub(self.ref_start_t) / unit) as i64;
        let lim8 = lit("REF_postpone", 8) as i64 * 8;
        if due - self.ref_units > lim8 + 8 {
            self.v(Rule::tREFI_postpone, Some("REF"), None, format!("{} refresh units due, {} issued: more than 8 REFab postponed", due, self.ref_units));
            self.ref_units = due;
        } else if self.ref_units - due > lim8 {
            self.v(Rule::tREFI_postpone, Some("REF"), None, format!("{} refresh units issued, {} due: more than 8 REFab pulled in", self.ref_units, due));
            self.ref_units = due;
        }
        let _ = ru(0, 1);
    }
}
