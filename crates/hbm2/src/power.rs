// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Reset and initialization (JESD235D §4, Table 7), power-down and self refresh (§6.3.4), refresh bookkeeping (§6.3.2.5, Figures 27-29, §6.7).

use crate::command::{self, ColCmd, RowCmd};
use crate::config::Mode;
use crate::device::{Channel, Life, PcState, Pwr};
use crate::mr::{MR_RESET, ModeRegisters};
use crate::pins::{Bits, PinsIn};
use crate::remap::Remap;
use crate::rules::Rule;
use crate::timing::{nck_ru, temp_code, temp_factor_x100};

impl Channel {
    /// Clear all dynamic state (RESET_n LOW or HBM_RESET): mode registers to their reset values, banks idle, no bursts. The memory array
    /// content is kept (defined here: a simulation convenience; JESD235D does not define it after reset). The lane repair shadow register is
    /// loaded from the hard lane repair register (§13.2.3.19).
    pub(crate) fn reset_state(&mut self) {
        let banks = self.cfg.org.banks() as usize;
        self.mr = ModeRegisters { v: MR_RESET, written: 0 };
        self.pcs = (0..self.cfg.pcs()).map(|_| PcState::new_pub(banks)).collect();
        self.rd.clear();
        self.wr.clear();
        self.lb = crate::loopback::Loopback::default();
        self.act_pend = None;
        self.trr = None;
        self.aerr.clear();
        self.derr = Default::default();
        self.aerr_level = false;
        self.derr_level = 0;
        self.par_start_cyc = u64::MAX;
        self.gate_xp = 0;
        self.gate_xs = 0;
        self.gate_xsmrs = 0;
        self.gate_mod = 0;
        self.gate_init = 0;
        self.gate_upd = 0;
        self.last_mrs_cyc = None;
        self.pwr = Pwr::PowerDown;
        self.cke_prev = false;
        self.reset_dbi_state();
        self.rd_out = Default::default();
        self.remap = Remap::new(self.lane_hard);
        self.overdue = vec![false; self.cfg.pcs()];
        self.prev_col_was_write = false;
    }

    pub(crate) fn set_hbm_reset(&mut self, on: bool) {
        // internally ORed with RESET_n (Figure 96, Table 90)
        let was = self.hbm_reset;
        self.hbm_reset = on;
        if on && !was {
            self.hbm_reset_ps = self.now;
            self.enter_reset();
        } else if !on && was {
            let w = self.now as i64 - self.hbm_reset_ps as i64;
            let lim = self.t.ps("tPW_RESET");
            if w < self.need(Rule::tRES, lim) {
                self.viol(Rule::tRES, format!("HBM_RESET active {w} ps (tRES = tPW_RESET = {lim} ps)"));
            }
            if self.ext_reset_high {
                self.release_reset(true);
            }
        }
    }

    fn enter_reset(&mut self) {
        if self.life != Life::Reset {
            self.life = Life::Reset;
            self.reset_state();
            self.tr.reset_by_resetn();
        }
    }

    pub(crate) fn watch_reset(&mut self, p: &PinsIn) {
        let now = self.now;
        let Some(lvl) = p.reset_n.level() else { return };
        let prev = self.ext_reset_prev;
        self.ext_reset_prev = Some(lvl);
        self.ext_reset_high = lvl;
        match (prev, lvl) {
            (Some(true), false) | (None, false) => {
                if prev.is_some() || self.reset_low_since.is_none() {
                    self.reset_low_since = Some(now);
                }
                if prev == Some(true) {
                    self.enter_reset();
                }
            }
            (Some(false), true) | (None, true) if !self.hbm_reset && self.life == Life::Reset => {
                self.release_reset(prev.is_some());
            }
            _ => {}
        }
    }

    /// RESET_n (and HBM_RESET) deasserted: check the pulse and the CKE history, enter the precharge power-down state of §4.1 step 3.
    fn release_reset(&mut self, measured: bool) {
        let now = self.now as i64;
        if measured && let Some(low) = self.reset_low_since {
            let w = now - low as i64;
            let first = !self.first_reset_done;
            let (rule, lim) = if first {
                (Rule::tINIT1, if self.cfg.opts.fast_init.0 > 0 { self.cfg.opts.fast_init.0 as i64 } else { self.t.ps("tINIT1") })
            } else {
                (Rule::tPW_RESET, if self.cfg.opts.fast_init.0 > 0 { self.cfg.opts.fast_init.0 as i64 } else { self.t.ps("tPW_RESET") })
            };
            if w < self.need(rule, lim) {
                self.viol(rule, format!("RESET_n low {w} ps (need {lim} ps)"));
            }
            // CKE must have been LOW tINIT2 before RESET_n went HIGH
            let lim2 = self.t.ps("tINIT2");
            let cke_low_for = self.cke_low_ps.map_or(0, |t| now - t as i64);
            if self.cke_prev_level || cke_low_for < self.need(Rule::tINIT2, lim2) {
                self.viol(Rule::tINIT2, format!("CKE low {cke_low_for} ps before RESET_n HIGH (tINIT2 {lim2} ps, CKE high = {})", self.cke_prev_level));
            }
        }
        self.first_reset_done = true;
        self.life = Life::Init;
        self.pwr = Pwr::PowerDown;
        self.reset_release_ps = self.now;
        self.reset_low_since = None;
        self.cke_prev = false;
        self.good_edges = 0;
        self.ck_epoch_ps = self.now;
        self.reset_state();
    }

    pub(crate) fn watch_cke_change(&mut self, p: &PinsIn) {
        let Some(l) = p.cke.level() else { return };
        if l == self.cke_prev_level {
            return;
        }
        let now = self.now;
        self.cke_prev_level = l;
        // CKE is a data signal while the AWORD MISR modes are on (§6.9.2 d, e)
        if self.life != Life::Reset
            && !self.lb.aw_en
            && let Some(prev) = self.cke_change_ps
        {
            let lim = self.c.tcke_ps;
            let w = now as i64 - prev as i64;
            if w < self.need(Rule::tCKE, lim) {
                self.viol(Rule::tCKE, format!("CKE pulse {w} ps (tCKE {lim} ps)"));
            }
        }
        self.cke_change_ps = Some(now);
        if l {
            self.cke_high_ps = Some(now);
        } else {
            self.cke_low_ps = Some(now);
        }
    }

    // ================================================================== power-down / self refresh
    pub(crate) fn enter_power_down(&mut self) {
        let n = self.cyc;
        let pl = if self.mr.dq_parity_read() || self.mr.dq_parity_write() { self.mr.pl() as i64 } else { 0 };
        let bl2 = (self.bl() / 2) as i64;
        let (rl, wl) = (self.rl() as i64, self.wl() as i64);
        if let Some(r) = self.last_rd_cyc {
            self.gap(Rule::tRDPDE, r, rl + pl + bl2 + 1, "READ to power-down entry");
        }
        if let Some(w) = self.last_wr_cyc {
            if self.last_wra_cyc == Some(w) {
                let wr = self.mr.wr().unwrap_or(self.c.twr as u32) as i64;
                self.gap(Rule::tWRAPDE, w, wl + pl + bl2 + 1 + wr, "WRITE with AP to power-down entry");
            } else {
                let tw = nck_ru(self.t.ps("tWR"), self.t.tck);
                self.gap(Rule::tWRPDE, w, wl + pl + bl2 + 1 + tw, "WRITE to power-down entry");
            }
        }
        if let Some(a) = self.last_act_cyc {
            self.gap(Rule::tACTPDE, a, 1, "ACTIVATE to power-down entry");
        }
        if let Some(a) = self.last_impre_cyc {
            let need = self.mr.impre_trp() as i64 + 1;
            self.gap(Rule::tIMPREPDE, a, need, "imPRE to power-down entry");
        }
        if let Some(a) = self.last_pre_cyc {
            self.gap(Rule::tPRPDE, a, 1, "PRECHARGE to power-down entry");
        }
        if let Some(a) = self.last_ref_cyc {
            self.gap(Rule::tREFPDE, a, 1, "REFRESH to power-down entry");
        }
        if let Some(a) = self.last_refsb_cyc {
            self.gap(Rule::tREFSBPDE, a, 1, "REFSB to power-down entry");
        }
        if let Some(a) = self.last_mrs_cyc {
            self.gap(Rule::tMRSPDE, a, self.c.tmod, "MRS to power-down entry");
        }
        self.pwr = Pwr::PowerDown;
        self.pd_entry_cyc = n;
        self.pd_entry_ps = self.now;
        self.pd_clock_edges = 0;
        self.pd_clock_gap_seen = false;
        self.pd_edges_at_gap = 0;
        self.tr(|| "power-down entry".into());
    }

    pub(crate) fn enter_self_refresh(&mut self) {
        let n = self.cyc;
        let pl = if self.mr.dq_parity_read() { self.mr.pl() as i64 } else { 0 };
        let bl2 = (self.bl() / 2) as i64;
        let rl = self.rl() as i64;
        for pc in 0..self.pcs.len() {
            let busy = self.pcs[pc].banks.iter().any(|b| b.row.is_some() || n < b.idle_ready || n < b.ref_until) || n < self.pcs[pc].ref_until;
            if busy {
                self.viol(Rule::sre_not_idle, "self refresh entry with a bank active or not yet precharged (tRP)");
            }
            if self.pcs[pc].needs_ref_before_sre {
                self.viol(Rule::srx_extra_ref, "self refresh entered again without the extra REFRESH after the previous exit");
            }
        }
        if self.trr.is_some() {
            self.viol(Rule::trr_ref, "self refresh entry while TRR mode is enabled");
        }
        if let Some(r) = self.last_rd_cyc {
            self.gap(Rule::tRDSRE, r, rl + pl + bl2 + 1, "READ to self refresh entry");
        }
        if let Some(m) = self.last_mrs_cyc {
            self.gap(Rule::tMOD, m, self.c.tmod, "MRS to self refresh entry");
        }
        // SRE synchronizes the REFSB bank counter like REF
        for pc in 0..self.pcs.len() {
            self.pcs[pc].refsb_count = 0;
            self.pcs[pc].refsb_done.iter_mut().for_each(|d| *d = false);
            self.pcs[pc].last_refsb = None;
        }
        self.pwr = Pwr::SelfRefresh;
        self.pd_entry_cyc = n;
        self.pd_entry_ps = self.now;
        self.pd_clock_edges = 0;
        self.pd_clock_gap_seen = false;
        self.pd_edges_at_gap = 0;
        self.tr(|| "self refresh entry".into());
    }

    /// RNOP / CNOP are required for tCPDED after power-down / self refresh entry.
    pub(crate) fn tcpded_window(&mut self, rr: &Bits, rc: &Bits, fr: &Bits, fc: &Bits) {
        let (nr, nc) = self.bus_widths();
        let (rr, fr) = (rr.masked((1 << nr) - 1), fr.masked((1 << nr) - 1));
        let (rc, fc) = (rc.masked((1 << nc) - 1), fc.masked((1 << nc) - 1));
        let row = command::decode_row(&self.cfg, &rr, &fr, false, false);
        let col = command::decode_col(&self.cfg, &rc, &fc);
        if row != RowCmd::Rnop || col != ColCmd::Cnop {
            self.viol(Rule::tCPDED, format!("{row:?} / {col:?} within tCPDED after power-down / self refresh entry"));
        }
        self.check_parity_pub(&rr, &fr, &rc, &fc);
    }

    pub(crate) fn exit_power(&mut self, rr: &Bits, rc: &Bits, fr: &Bits, fc: &Bits) {
        let n = self.cyc;
        let was = self.pwr;
        let (nr, nc) = self.bus_widths();
        let (rr, fr) = (rr.masked((1 << nr) - 1), fr.masked((1 << nr) - 1));
        let (rc, fc) = (rc.masked((1 << nc) - 1), fc.masked((1 << nc) - 1));
        let row = command::decode_row(&self.cfg, &rr, &fr, false, true);
        let col = command::decode_col(&self.cfg, &rc, &fc);
        if row != RowCmd::Exit {
            self.viol(Rule::reserved_cmd, format!("{row:?} on the row bus at power-down / self refresh exit (needs RNOP)"));
        }
        if col != ColCmd::Cnop {
            self.viol(Rule::cke_cnop, format!("{col:?} on the column bus at the CKE LOW -> HIGH transition (needs CNOP)"));
        }
        if self.life == Life::Init {
            // first CKE HIGH after reset (§4.1 steps 3, 4)
            let since = self.t_rise as i64 - self.reset_release_ps as i64;
            if since < self.need(Rule::tINIT3, self.c.tinit3_ps) {
                self.viol(Rule::tINIT3, format!("CKE HIGH {since} ps after RESET_n HIGH (tINIT3 {} ps)", self.c.tinit3_ps));
            }
            let stable = self.good_edges as i64 - 1;
            if stable < self.need(Rule::tINIT4, self.c.tinit4) {
                self.viol(Rule::tINIT4, format!("CKE HIGH after {stable} stable clocks (tINIT4 {} nCK)", self.c.tinit4));
            }
            self.life = Life::Run;
            self.pwr = Pwr::Active;
            self.gate_init = n + self.need(Rule::tINIT5, self.c.tinit5).max(0) as u64;
            for pc in 0..self.pcs.len() {
                self.pcs[pc].last_ref_ps = Some(self.now);
            }
            self.tr(|| "initialization: CKE HIGH".into());
            return;
        }
        let entry_ps = self.pd_entry_ps as i64;
        let el = self.now as i64 - entry_ps;
        match was {
            Pwr::PowerDown => {
                self.gap_ps(Rule::tPD, entry_ps, self.c.tpd_ps, "power-down duration");
                let maxv = self.need(Rule::tPD_max, 9 * self.c.trefi_ps);
                if el > maxv {
                    self.viol(Rule::tPD_max, format!("power-down lasted {el} ps (max 9 x tREFI)"));
                }
                self.gate_xp = n + self.c.txp as u64;
            }
            _ => {
                self.gap(Rule::tCKESR, self.pd_entry_cyc, self.c.tckesr, "self refresh duration");
                self.gate_xs = n + self.c.txs as u64;
                self.gate_xsmrs = n + self.c.txsmrs as u64;
                for pc in 0..self.pcs.len() {
                    self.pcs[pc].needs_ref_before_sre = true;
                    // the postponed / pulled-in REFRESH count does not change during self refresh
                    if let Some(l) = self.pcs[pc].last_ref_ps {
                        self.pcs[pc].last_ref_ps = Some(l + el.max(0) as u64);
                    }
                    for h in self.pcs[pc].ref_hist.iter_mut() {
                        *h += el.max(0) as u64;
                    }
                }
                // self refresh exit resets the DBIac state (§6.2.5)
                self.reset_dbi_state();
            }
        }
        // the clock: valid for tCKSRE after entry and stable tCKSRX before exit
        if self.pd_clock_gap_seen && (self.pd_edges_at_gap as i64) < self.need(Rule::tCKSRE, self.c.tcksre) {
            self.viol(Rule::tCKSRE, format!("clock stopped after {} edges (tCKSRE {} nCK)", self.pd_edges_at_gap, self.c.tcksre));
        }
        if (self.good_edges as i64 - 1) < self.need(Rule::tCKSRX, self.c.tcksrx) {
            self.viol(Rule::tCKSRX, format!("{} stable clocks before the exit (tCKSRX {} nCK)", self.good_edges as i64 - 1, self.c.tcksrx));
        }
        self.pwr = Pwr::Active;
        self.tr(|| format!("exit from {was:?}"));
    }

    pub(crate) fn check_parity_pub(&mut self, rr: &Bits, fr: &Bits, rc: &Bits, fc: &Bits) {
        let (nr, nc) = self.bus_widths();
        self.check_parity_inner(rr, fr, rc, fc, nr, nc);
    }

    // ================================================================== refresh bookkeeping
    /// A REFRESH command to pseudo channel `pc`: postponement and burst rules, TEMP-derated interval.
    pub(crate) fn note_ref(&mut self, pc: usize) {
        let now = self.now;
        let trefi = self.c.trefi_ps;
        let f = temp_factor_x100(temp_code(self.temp_c));
        let (limit, rule) = if f < 100 { (9 * trefi * f / 100, Rule::tREFI_temp) } else { (9 * trefi * f / 100, Rule::tREFI_postpone) };
        let limit = self.need(rule, limit);
        if let Some(last) = self.pcs[pc].last_ref_ps {
            let iv = now as i64 - last as i64;
            if iv > limit {
                self.viol(rule, format!("REFRESH {iv} ps after the previous one (max {limit} ps: 9 x tREFI, at most 8 postponed)"));
            }
        }
        // at most 16 REFRESH within 2 x tREFI
        let two = self.need(Rule::tREFI_burst, 2 * trefi);
        let hist = &self.pcs[pc].ref_hist;
        if hist.len() >= 16 {
            let first = hist[hist.len() - 16];
            let span = now as i64 - first as i64;
            if span < two {
                self.viol(Rule::tREFI_burst, format!("17 REFRESH within {span} ps (max 16 in 2 x tREFI = {two} ps)"));
            }
        }
        let st = &mut self.pcs[pc];
        st.ref_hist.push_back(now);
        while st.ref_hist.len() > 16 {
            st.ref_hist.pop_front();
        }
        st.last_ref_ps = Some(now);
        st.needs_ref_before_sre = false;
        self.overdue[pc] = false;
    }

    /// Called at the end of every cycle: TRR self-clearing, an overdue refresh (no REFRESH within 9 x tREFI).
    pub(crate) fn end_of_cycle_housekeeping(&mut self) {
        self.trr_housekeeping();
        if self.life == Life::Run && self.pwr == Pwr::Active {
            let trefi = self.c.trefi_ps;
            let f = temp_factor_x100(temp_code(self.temp_c));
            let (limit, rule) = if f < 100 { (9 * trefi * f / 100, Rule::tREFI_temp) } else { (9 * trefi * f / 100, Rule::tREFI_postpone) };
            let limit = self.need(rule, limit);
            for pc in 0..self.pcs.len() {
                if let Some(last) = self.pcs[pc].last_ref_ps
                    && !self.overdue[pc]
                    && (self.now as i64 - last as i64) > limit
                {
                    self.overdue[pc] = true;
                    let iv = self.now as i64 - last as i64;
                    self.viol(rule, format!("no REFRESH for {iv} ps (max {limit} ps)"));
                }
            }
        }
        let _ = Mode::Legacy;
    }
}
