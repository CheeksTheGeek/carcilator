// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Row and column command execution: bank state machine, every command-to-command timing of JESD235D §3.2.1 Table 6, §6.3.2 (ACT, imPRE, PRE,
//! PREALL, REF, REFSB, Tables 33 and 35), §6.3.3 (RD, WR, MRS) and §6.6 (TRR).

use crate::command::{ColCmd, RowCmd, Target, act_row};
use crate::config::{Mode, Variant};
use crate::device::{ActPend, Channel, ColHist};
use crate::mr;
use crate::pins::Bits;
use crate::rules::Rule;

/// Target Row Refresh mode state (§6.6).
#[derive(Clone, Copy, Debug)]
pub struct Trr {
    pub pc: usize,
    pub bank: u32,
    /// Number of ACTs and PREs to the target bank so far.
    pub acts: u32,
    pub pres: u32,
    pub last_act: u64,
    pub last_pre: u64,
    /// Cycle of the third PRE (self-clearing tRP + tMOD later).
    pub done_at: Option<u64>,
}

impl Channel {
    /// Gates every non-NOP command has to pass (power-up, tXP, tXS, tMOD / tMRD).
    pub(crate) fn gate(&mut self, what: &str, is_mrs: bool) {
        let n = self.cyc;
        if n < self.gate_init {
            self.viol(Rule::tINIT5, format!("{what} at cycle {n}, the first command is allowed from cycle {}", self.gate_init));
        }
        let g = self.need(Rule::tXP, self.gate_xp as i64);
        if (n as i64) < g {
            self.viol(Rule::tXP, format!("{what} {} nCK after power-down exit (tXP)", n as i64 - g + self.c.txp));
        }
        let g = self.need(Rule::tXS, self.gate_xs as i64);
        if (n as i64) < g && !(is_mrs && n >= self.gate_xsmrs) {
            self.viol(Rule::tXS, format!("{what} {} nCK after self refresh exit (tXS)", n as i64 - g + self.c.txs));
        }
        let g = self.need(Rule::tUPDMRS, self.gate_upd as i64);
        if (n as i64) < g {
            self.viol(Rule::tUPDMRS, format!("{what} too soon after the MODE_REGISTER_DUMP_SET update"));
        }
        if is_mrs {
            let g = self.need(Rule::tXSMRS, self.gate_xsmrs as i64);
            if (n as i64) < g {
                self.viol(Rule::tXSMRS, "MRS too soon after self refresh exit (tXSMRS)");
            }
        } else {
            let g = self.need(Rule::tMOD, self.gate_mod as i64);
            if (n as i64) < g {
                self.viol(Rule::tMOD, format!("{what} {} nCK after MRS (tMOD)", n as i64 - g + self.c.tmod));
            }
        }
    }

    /// No command to a pseudo channel while its REF is in progress (Figure 27 note 1).
    fn gate_pc(&mut self, pc: usize, what: &str) {
        let n = self.cyc;
        let until = self.need(Rule::tRFC, self.pcs[pc].ref_until as i64);
        if (n as i64) < until {
            self.viol(Rule::tRFC, format!("{what} {} nCK after REFRESH (tRFC {})", n as i64 - until + self.c.trfc, self.c.trfc));
        }
    }

    pub(crate) fn exec_row(&mut self, row: RowCmd, _rr: &Bits, _fr: &Bits) {
        match row {
            RowCmd::Rnop | RowCmd::Pde | RowCmd::Sre | RowCmd::Exit => {}
            RowCmd::Act1 { t, ra_hi } => {
                self.gate("ACT", false);
                self.act_pend = Some(ActPend { t, ra_hi });
            }
            RowCmd::Pre { t } => {
                self.gate("PRE", false);
                self.gate_pc(t.pc, "PRE");
                self.do_pre(t);
            }
            RowCmd::Prea { pc } => {
                self.gate("PREALL", false);
                let pcs: Vec<usize> = if self.cfg.mode == Mode::PseudoChannel { vec![pc] } else { vec![0] };
                for p in pcs {
                    self.gate_pc(p, "PREALL");
                    self.do_prea(p);
                }
            }
            RowCmd::Refsb { t } => {
                self.gate("REFSB", false);
                self.gate_pc(t.pc, "REFSB");
                self.do_refsb(t);
            }
            RowCmd::Ref { pc } => {
                self.gate("REF", false);
                let pcs: Vec<usize> = if self.cfg.mode == Mode::PseudoChannel { vec![pc] } else { vec![0] };
                for p in pcs {
                    self.gate_pc(p, "REF");
                    self.do_ref(p);
                }
            }
            RowCmd::Reserved(c) => {
                self.viol(Rule::reserved_cmd, format!("row command encoding R[2:0] = {c:#05b}"));
            }
        }
    }

    pub(crate) fn exec_col(&mut self, col: ColCmd, _rc: &Bits, _fc: &Bits) {
        match col {
            ColCmd::Cnop => {}
            ColCmd::Rd { t, col, ap } => {
                self.gate("READ", false);
                self.gate_pc(t.pc, "READ");
                self.do_rdwr(t, col, ap, true);
            }
            ColCmd::Wr { t, col, ap } => {
                self.gate("WRITE", false);
                self.gate_pc(t.pc, "WRITE");
                self.do_rdwr(t, col, ap, false);
            }
            ColCmd::Mrs { mr, op } => {
                self.gate("MRS", true);
                self.do_mrs(mr, op);
            }
            ColCmd::Reserved(c) => {
                self.viol(Rule::reserved_cmd, format!("column command encoding C[2:0] = {c:#05b}"));
            }
        }
    }

    fn rtp_rule(&self) -> Rule {
        if self.mr.bank_groups() { Rule::tRTPL } else { Rule::tRTPS }
    }

    fn rtp_ck(&self) -> i64 {
        let i = (self.bl() == 4) as usize;
        if self.mr.bank_groups() { self.c.trtpl[i] } else { self.c.trtps[i] }
    }

    /// Checks shared by an explicit PRE / PREALL / imPRE of an open bank.
    fn precharge_checks(&mut self, pc: usize, b: usize, what: &str) {
        let bk = self.pcs[pc].banks[b];
        if let Some(a) = bk.act_cyc {
            self.gap(Rule::tRAS, a, self.c.tras, &format!("{what} bank {b}: ACT to PRE"));
            let lim = self.need(Rule::tRAS_max, 9 * self.c.trefi_ps);
            let el = self.now as i64 - bk.act_ps as i64;
            if el > lim {
                self.viol(Rule::tRAS_max, format!("{what} bank {b}: row open {el} ps > 9 x tREFI"));
            }
        }
        if let Some(r) = bk.last_rd {
            let (rule, ck) = (self.rtp_rule(), self.rtp_ck());
            if self.cfg.variant == Variant::Hbm1 {
                // HBM1 Table 29: READ to PRECHARGE is tRTP as well
            }
            self.gap(rule, r, ck, &format!("{what} bank {b}: READ to PRE"));
        }
        if let Some(w) = bk.wr_end {
            self.gap(Rule::tWR, w, self.c.twr, &format!("{what} bank {b}: write recovery"));
        }
    }

    fn close_bank(&mut self, pc: usize, b: usize) {
        let n = self.cyc;
        let trp = self.c.trp;
        let bk = &mut self.pcs[pc].banks[b];
        bk.row = None;
        bk.closing = false;
        bk.impre = false;
        bk.idle_ready = n + trp as u64;
        bk.idle_rule = Rule::tRP;
        bk.last_rd = None;
        bk.wr_end = None;
    }

    fn do_pre(&mut self, t: Target) {
        let (pc, b) = (t.pc, t.bank as usize);
        if b >= self.pcs[pc].banks.len() {
            self.viol(Rule::reserved_cmd, format!("PRE to bank {b} (organisation has {})", self.pcs[pc].banks.len()));
            return;
        }
        if let Some(tr) = self.trr
            && tr.pc == pc
            && tr.bank == t.bank
        {
            self.trr_pre();
        } else if self.trr.is_some() {
            self.trr_other("PRE", t);
        }
        if self.pcs[pc].banks[b].row.is_none() {
            return; // NOP: no open row or already precharging
        }
        self.precharge_checks(pc, b, "PRE");
        let taint = self.cur_taint;
        self.close_bank(pc, b);
        self.pcs[pc].banks[b].taint = taint;
        self.last_pre_cyc = Some(self.cyc);
        self.tr(|| format!("PRE pc {pc} bank {b}"));
    }

    fn do_prea(&mut self, pc: usize) {
        // PREALL cannot be issued with ongoing imPRE commands (§6.3.2.3)
        let n = self.cyc;
        let imprp = self.mr.impre_trp() as u64;
        if self.pcs[pc].impre_hist.iter().any(|&h| n < h + imprp) {
            self.viol(Rule::prea_impre, "PREALL while an imPRE is in progress");
        }
        if self.trr.is_some() {
            self.trr_prea(pc);
        }
        for b in 0..self.pcs[pc].banks.len() {
            if self.pcs[pc].banks[b].row.is_none() {
                continue;
            }
            self.precharge_checks(pc, b, "PREALL");
            self.close_bank(pc, b);
        }
        self.last_pre_cyc = Some(n);
        self.tr(|| format!("PREALL pc {pc}"));
    }

    fn rrd(&self, a: u32, b: u32) -> (Rule, i64) {
        if self.same_bg(a, b) { (Rule::tRRDL, self.c.trrdl) } else { (Rule::tRRDS, self.c.trrds) }
    }

    fn faw_check(&mut self, pc: usize, what: &str) {
        let n = self.cyc;
        let q = &self.pcs[pc].faw;
        if q.len() >= 4 {
            let since = q[q.len() - 4];
            self.gap(Rule::tFAW, since, self.c.tfaw, &format!("{what}: fifth ACTIVATE / REFSB inside tFAW"));
        }
        let q = &mut self.pcs[pc].faw;
        q.push_back(n);
        while q.len() > 4 {
            q.pop_front();
        }
    }

    pub(crate) fn exec_act2(&mut self, a: ActPend, rr: &Bits, fr: &Bits) {
        let n = self.cyc;
        // the second ACT cycle carries RA[10:0]; the first one RA[14:11]
        let row = act_row(rr, fr, a.ra_hi);
        let (pc, b) = (a.t.pc, a.t.bank as usize);
        if b >= self.pcs[pc].banks.len() {
            self.viol(Rule::reserved_cmd, format!("ACT to bank {b} (organisation has {})", self.pcs[pc].banks.len()));
            return;
        }
        if row >> self.cfg.org.row_bits != 0 {
            self.viol(Rule::reserved_cmd, format!("ACT row {row:#x} beyond RA[{}:0]", self.cfg.org.row_bits - 1));
        }
        self.gate_pc(pc, "ACT");
        let bk = self.pcs[pc].banks[b];
        let pc_mode = self.cfg.mode == Mode::PseudoChannel;
        let imprp = self.mr.impre_trp() as u64;
        let mut impre = false;
        if let Some(tr) = self.trr
            && !(tr.pc == pc && tr.bank == a.t.bank)
        {
            self.trr_other("ACT", a.t);
        }
        if let Some(open_row) = bk.row {
            if pc_mode && self.trr.is_none_or(|tr| !(tr.pc == pc && tr.bank == a.t.bank)) {
                impre = true;
                self.precharge_checks(pc, b, "imPRE");
            } else if pc_mode {
                self.viol(Rule::trr_seq, "implicit precharge is not supported in TRR mode");
            } else {
                self.viol(Rule::act_open, format!("ACT to bank {b} with row {:#x} open (legacy mode has no implicit precharge)", open_row));
            }
        } else if (n as i64) < self.need(bk.idle_rule, bk.idle_ready as i64) {
            let (r, ready) = (bk.idle_rule, bk.idle_ready);
            self.viol(r, format!("ACT to bank {b} at cycle {n}, the bank is idle from cycle {ready}"));
        }
        if let Some(c) = bk.act_cyc {
            self.gap(Rule::tRC, c, self.c.trc, &format!("ACT to bank {b}: ACT to ACT"));
        }
        // refresh interplay
        if (n as i64) < self.need(Rule::tRFCSB, bk.ref_until as i64) {
            self.viol(Rule::tRFCSB, format!("ACT to bank {b} {} nCK after its REFSB", n as i64 - bk.ref_until as i64 + self.c.trfcsb));
        }
        if let Some((rc, rb)) = self.pcs[pc].last_refsb
            && rb as usize != b
        {
            let hbm1 = self.cfg.variant == Variant::Hbm1;
            let (rule, need) = if hbm1 { (Rule::tRRDS, self.c.trrds) } else { (Rule::tRREFD, self.c.trrefd) };
            let need = if impre && !hbm1 { (need - imprp as i64).max(4) } else { need };
            self.gap(rule, rc, need, &format!("ACT to bank {b} after REFSB to bank {rb}"));
        }
        // tRRD / imPRE interplay with the previous ACT
        if let Some((pcyc, pb, pimpre)) = self.pcs[pc].last_act
            && pb as usize != b
        {
            let (rule, base) = self.rrd(pb, b as u32);
            if impre {
                // Fig 23: ACT then ACT with imPRE: MAX(tRRD - tRP, 4 tCK)
                let need = (base - imprp as i64).max(4);
                self.gap(Rule::tRRD_toImPRE, pcyc, need, "ACT to ACT (with imPRE)");
            } else if pimpre {
                // Fig 22: ACT with imPRE then ACT to an idle bank: tRRD + tRP
                self.gap(Rule::tRRD_imPRE, pcyc, base + imprp as i64, "ACT (imPRE) to ACT");
            } else {
                self.gap(rule, pcyc, base, "ACT to ACT");
            }
        }
        if impre {
            // at most four concurrent imPRE: the 1st and 5th consecutive imPRE are tRP + tRRD apart
            let hist: Vec<u64> = self.pcs[pc].impre_hist.iter().copied().collect();
            if hist.len() >= 4 {
                let first = hist[hist.len() - 4];
                self.gap(Rule::imPRE_conc, first, imprp as i64 + self.c.trrds, "fifth concurrent imPRE");
            }
        }
        self.faw_check(pc, "ACT");
        // state
        let taint = self.cur_taint;
        let bkm = &mut self.pcs[pc].banks[b];
        bkm.row = Some(row);
        bkm.act_cyc = Some(n);
        bkm.act_ps = self.now;
        bkm.impre = impre;
        bkm.act_eff = if impre { n + imprp } else { n };
        bkm.closing = false;
        bkm.last_rd = None;
        bkm.wr_end = None;
        bkm.taint = taint;
        self.pcs[pc].last_act = Some((n, b as u32, impre));
        if impre {
            let h = &mut self.pcs[pc].impre_hist;
            h.push_back(n);
            while h.len() > 8 {
                h.pop_front();
            }
            self.last_impre_cyc = Some(n);
        }
        self.last_act_cyc = Some(n);
        if self.trr.is_some() {
            self.trr_act(pc, a.t.bank);
        }
        self.tr(|| format!("ACT pc {pc} bank {b} row {row:#x}{}", if impre { " (imPRE)" } else { "" }));
    }

    fn do_refsb(&mut self, t: Target) {
        let n = self.cyc;
        let (pc, b) = (t.pc, t.bank as usize);
        if b >= self.pcs[pc].banks.len() {
            self.viol(Rule::reserved_cmd, format!("REFSB to bank {b}"));
            return;
        }
        let hbm1 = self.cfg.variant == Variant::Hbm1;
        if self.trr.is_some_and(|tr| tr.pc == pc && tr.bank == t.bank) {
            self.viol(Rule::trr_seq, "REFSB to the TRR target bank");
        }
        let bk = self.pcs[pc].banks[b];
        if bk.row.is_some() {
            self.viol(Rule::refsb_not_idle, format!("REFSB to bank {b} with an open row"));
        } else if (n as i64) < self.need(bk.idle_rule, bk.idle_ready as i64) {
            self.viol(bk.idle_rule, format!("REFSB to bank {b} before the precharge completed"));
        }
        if let Some(c) = bk.act_cyc {
            self.gap(Rule::tRC, c, self.c.trc, &format!("REFSB to bank {b}: ACT to REFSB"));
        }
        if (n as i64) < self.need(Rule::tRFCSB, bk.ref_until as i64) {
            self.viol(Rule::tRFCSB, format!("REFSB to bank {b} inside its previous REFSB (tRFCSB)"));
        }
        if let Some((pcyc, pb, pimpre)) = self.pcs[pc].last_act
            && pb as usize != b
        {
            let (_, base) = self.rrd(pb, b as u32);
            let need = if pimpre { base + self.mr.impre_trp() as i64 } else { base };
            let rule = if pimpre { Rule::tRRD_imPRE } else if self.same_bg(pb, b as u32) { Rule::tRRDL } else { Rule::tRRDS };
            self.gap(rule, pcyc, need, "ACT to REFSB (different bank)");
        }
        if let Some((rc, rb)) = self.pcs[pc].last_refsb {
            if rb as usize == b {
                // same bank twice: tRFCSB (HBM1: tRC)
                self.gap(if hbm1 { Rule::tRC } else { Rule::tRFCSB }, rc, self.c.trfcsb, "REFSB to REFSB (same bank)");
            } else if self.pcs[pc].refsb_set_end == Some(rc) {
                self.gap(if hbm1 { Rule::tRC } else { Rule::tRFCSB }, rc, self.c.trfcsb, "REFSB starting the next set (tRFCSB)");
            } else {
                self.gap(if hbm1 { Rule::tRRDS } else { Rule::tRREFD }, rc, self.c.trrefd, "REFSB to REFSB (different bank)");
            }
        }
        self.faw_check(pc, "REFSB");
        if !hbm1 {
            // bank counter (Table 34): a bank refreshed twice within one set is illegal
            if self.pcs[pc].refsb_done[b] {
                self.viol(Rule::refsb_cycle, format!("REFSB to bank {b} again before all banks of the set were refreshed"));
            } else {
                self.pcs[pc].refsb_done[b] = true;
                self.pcs[pc].refsb_count += 1;
                if self.pcs[pc].refsb_count as usize == self.pcs[pc].banks.len() {
                    self.pcs[pc].refsb_count = 0;
                    self.pcs[pc].refsb_done.iter_mut().for_each(|d| *d = false);
                    self.pcs[pc].refsb_set_end = Some(n);
                }
            }
        }
        let busy = self.c.trfcsb as u64;
        self.pcs[pc].banks[b].ref_until = n + busy;
        self.pcs[pc].last_refsb = Some((n, b as u32));
        self.last_refsb_cyc = Some(n);
        self.tr(|| format!("REFSB pc {pc} bank {b}"));
    }

    fn do_ref(&mut self, pc: usize) {
        let n = self.cyc;
        if self.trr.is_some() {
            self.viol(Rule::trr_ref, "REFRESH while TRR mode is enabled");
        }
        for b in 0..self.pcs[pc].banks.len() {
            let bk = self.pcs[pc].banks[b];
            if bk.row.is_some() {
                self.viol(Rule::ref_not_idle, format!("REF with bank {b} active"));
            } else if (n as i64) < self.need(bk.idle_rule, bk.idle_ready as i64) {
                self.viol(bk.idle_rule, format!("REF before the precharge of bank {b} completed"));
            }
            if let Some(c) = bk.act_cyc {
                self.gap(Rule::tRC, c, self.c.trc, &format!("REF: ACT to bank {b} to REF"));
            }
            if (n as i64) < self.need(Rule::tRFCSB, bk.ref_until as i64) {
                self.viol(Rule::tRFCSB, format!("REF inside the REFSB of bank {b} (tRFCSB)"));
            }
        }
        self.note_ref(pc);
        let u = n + self.c.trfc as u64;
        self.pcs[pc].ref_until = u;
        self.pcs[pc].refsb_count = 0;
        self.pcs[pc].refsb_done.iter_mut().for_each(|d| *d = false);
        self.pcs[pc].last_refsb = None;
        self.last_ref_cyc = Some(n);
        self.tr(|| format!("REF pc {pc}"));
    }

    // ------------------------------------------------------------------ column commands
    fn do_rdwr(&mut self, t: Target, col: u32, ap: bool, is_rd: bool) {
        let n = self.cyc;
        let (pc, b) = (t.pc, t.bank as usize);
        let what = if is_rd { "READ" } else { "WRITE" };
        self.prev_col_was_write = self.pcs[pc].last_col.is_some_and(|c| !c.rd);
        if b >= self.pcs[pc].banks.len() {
            self.viol(Rule::reserved_cmd, format!("{what} to bank {b}"));
            return;
        }
        if self.trr.is_some_and(|tr| tr.pc == pc && tr.bank == t.bank) {
            self.viol(Rule::trr_seq, format!("{what} to the TRR target bank"));
        } else if self.trr.is_some() {
            self.trr_other(what, t);
        }
        let bk = self.pcs[pc].banks[b];
        // the DWORD loopback modes need no row activation (Table 18)
        let lbm = self.lb_dword();
        let Some(row) = bk.row.or(if lbm { Some(0) } else { None }) else {
            self.viol(Rule::rdwr_idle, format!("{what} to bank {b} with no open row{}", if bk.closing { " (auto precharge in progress)" } else { "" }));
            self.record_col(pc, is_rd, t.bank);
            // the access has no defined result
            self.cur_taint = true;
            self.start_burst(t, 0, col, ap, is_rd, true);
            return;
        };
        let bl = self.bl();
        // tRCD (imPRE: tRP + tRCD)
        let (rcd_rule, rcd) = if is_rd { (Rule::tRCDRD, self.c.trcdrd) } else { (Rule::tRCDWR, self.c.trcdwr) };
        if lbm {
        } else if bk.impre {
            let need = self.mr.impre_trp() as i64 + rcd;
            self.gap(Rule::tRP_imPRE, bk.act_cyc.unwrap_or(0), need, &format!("{what} after imPRE: tRP + tRCD"));
        } else if let Some(a) = bk.act_cyc {
            self.gap(rcd_rule, a, rcd, &format!("{what} to bank {b}: ACT to {what}"));
        }
        // column-to-column spacing within the pseudo channel
        let bi = (bl == 4) as usize;
        let ps = self.pcs[pc].clone_cols();
        if let Some(prev) = ps.last_col {
            let same_bg = self.same_bg(prev.bank, t.bank);
            let sid_diff = self.cfg.org.sid_bits > 0 && prev.bank >> 4 != t.bank >> 4;
            match (prev.rd, is_rd) {
                (true, true) | (false, false) => {
                    let (rule, base) = if same_bg { (Rule::tCCDL, self.c.tccdl[bi]) } else { (Rule::tCCDS, self.c.tccds[bi]) };
                    if is_rd && sid_diff && self.cfg.variant == Variant::Hbm2 && self.cfg.org.stack_height >= 8 {
                        self.gap(Rule::tCCDR, prev.cyc, self.c.tccdr.max(base), "READ to READ, different SID");
                    } else {
                        self.gap(rule, prev.cyc, base, &format!("{what} to {what}"));
                    }
                }
                (true, false) => {
                    // read to write: the bus turnaround of Table 68 note 23 (tRTW)
                    let rl = self.rl() as i64;
                    let wl = self.wl() as i64;
                    let tck = self.t.tck;
                    let ps_need = (rl + (bl / 2) as i64 - wl) * tck + self.c.tdqss_min + tck / 2 + self.c.tdqsck_max + self.c.tdqsq_max;
                    let need = crate::timing::nck_ru(ps_need, tck);
                    self.gap(Rule::tRTW, prev.cyc, need, "READ to WRITE bus turnaround");
                }
                (false, true) => {
                    let wl = self.wl() as i64;
                    let (rule, twtr) = if same_bg { (Rule::tWTRL, self.c.twtrl) } else { (Rule::tWTRS, self.c.twtrs) };
                    self.gap(rule, prev.cyc, wl + (bl / 2) as i64 + twtr, "WRITE to READ");
                }
            }
        }
        self.record_col(pc, is_rd, t.bank);
        // bank bookkeeping
        let wl = self.wl() as u64;
        let tainted = self.cur_taint || bk.taint;
        if is_rd {
            self.pcs[pc].banks[b].last_rd = Some(n);
            self.last_rd_cyc = Some(n);
        } else {
            self.pcs[pc].banks[b].wr_end = Some(n + wl + (bl / 2) as u64);
            self.last_wr_cyc = Some(n);
        }
        if ap {
            self.auto_precharge(pc, b, is_rd);
        }
        self.start_burst(t, row, col, ap, is_rd, tainted);
        self.tr(|| format!("{what} pc {pc} bank {b} col {col:#x}{}", if ap { " AP" } else { "" }));
    }

    fn record_col(&mut self, pc: usize, is_rd: bool, bank: u32) {
        let h = ColHist { cyc: self.cyc, rd: is_rd, bank };
        let p = &mut self.pcs[pc];
        p.last_col = Some(h);
        if is_rd {
            p.last_rd_col = Some(h);
        } else {
            p.last_wr_col = Some(h);
        }
    }

    /// RDA / WRA: the internal precharge starts tRTP after the READ (HBM1: RL + BL/2) or WL + BL/2 + WR after the WRITE, but not before tRAS
    /// (MR3 RAS clocks) after the ACTIVATE (§6.3.2.4.1, Table 68 note 10); the bank can be activated again tRP later.
    fn auto_precharge(&mut self, pc: usize, b: usize, is_rd: bool) {
        let n = self.cyc;
        let bl = self.bl() as u64;
        let bk = self.pcs[pc].banks[b];
        let ras = self.mr.ras().unwrap_or(self.c.tras as u32) as u64;
        let by_ras = bk.act_cyc.map_or(0, |a| a + ras);
        let start = if is_rd {
            let after = if self.cfg.variant == Variant::Hbm1 { self.rl() as u64 + bl / 2 } else { self.rtp_ck() as u64 };
            (n + after).max(by_ras)
        } else {
            let wr = self.mr.wr().unwrap_or(self.c.twr as u32) as u64;
            (n + self.wl() as u64 + bl / 2 + wr).max(by_ras)
        };
        let bkm = &mut self.pcs[pc].banks[b];
        bkm.row = None;
        bkm.closing = true;
        bkm.idle_ready = start + self.c.trp as u64;
        bkm.idle_rule = Rule::tAPRP;
        bkm.last_rd = None;
        bkm.wr_end = None;
        self.last_wra_cyc = Some(n);
    }

    // ------------------------------------------------------------------ MRS
    fn do_mrs(&mut self, mr: usize, op: u8) {
        let n = self.cyc;
        // all banks idle and no burst in progress
        let mut busy = false;
        for pc in 0..self.pcs.len() {
            if self.pcs[pc].banks.iter().any(|b| b.row.is_some() || n < b.idle_ready || n < b.ref_until) {
                busy = true;
            }
        }
        if !self.rd.is_empty() || !self.wr.is_empty() {
            busy = true;
        }
        if busy && !(mr == 5 && self.trr.is_some()) {
            self.viol(Rule::mrs_state, "MRS with a bank active or a burst in progress");
        }
        if let Some(l) = self.last_mrs_cyc {
            self.gap(Rule::tMRD, l, self.c.tmrd, "MRS to MRS");
        }
        let mut after = self.mr;
        if mr < 16 {
            after.v[mr] = op;
            after.written |= 1 << mr;
        }
        let probs = mr::check_mrs(&self.cfg, &self.t, mr, op, &after);
        for (rule, detail) in probs {
            self.viol(rule, detail);
        }
        self.apply_mr(mr, op, n);
        self.last_mrs_cyc = Some(n);
        self.gate_mod = n + self.need(Rule::tMOD, self.c.tmod).max(0) as u64;
        self.tr(|| format!("MRS MR{mr} = {op:#04x}"));
    }

    /// Apply a mode register write (an MRS or the MODE_REGISTER_DUMP_SET instruction).
    pub(crate) fn apply_mr(&mut self, mr: usize, op: u8, n: u64) {
        if mr >= 16 {
            return;
        }
        let old_par = self.mr.ca_parity();
        self.mr.v[mr] = op;
        self.mr.written |= 1 << mr;
        // an MRS resets the DBIac state (§6.2.5)
        self.dbi_reset = true;
        if mr == 0 {
            let new_par = self.mr.ca_parity();
            if new_par && !old_par {
                // the device guarantees to check parity tMOD after the enabling MRS
                self.par_start_cyc = n + self.c.tmod as u64;
            } else if !new_par {
                self.par_start_cyc = u64::MAX;
            }
        }
        if mr == 7 {
            self.lb_mr7_written();
        }
        if mr == 5 {
            let en = self.mr.trr_enabled();
            if en && self.trr.is_none() {
                self.trr = Some(Trr { pc: self.mr.trr_pc().min(self.pcs.len() - 1), bank: self.mr.trr_bank(), acts: 0, pres: 0, last_act: 0, last_pre: 0, done_at: None });
            } else if !en {
                self.trr = None;
            }
        }
    }

    // ------------------------------------------------------------------ TRR mode (§6.6.1)
    fn trr_act(&mut self, pc: usize, bank: u32) {
        let n = self.cyc;
        let Some(mut tr) = self.trr else { return };
        if !(tr.pc == pc && tr.bank == bank) {
            return;
        }
        let tras = self.c.tras;
        let trp = self.c.trp;
        if tr.acts != tr.pres {
            self.viol(Rule::trr_seq, "ACT to the target bank without the preceding PRE");
        }
        if tr.acts >= 3 {
            self.viol(Rule::trr_seq, "fourth ACT to the target bank in TRR mode");
        }
        if tr.acts >= 1 {
            let _ = (tras, trp);
            self.gap(Rule::trr_seq, tr.last_pre, trp, "TRR: PRE to the next ACT (tRP)");
        }
        tr.acts += 1;
        tr.last_act = n;
        self.trr = Some(tr);
    }

    fn trr_pre(&mut self) {
        let n = self.cyc;
        let Some(mut tr) = self.trr else { return };
        if tr.acts != tr.pres + 1 {
            self.viol(Rule::trr_seq, "PRE to the target bank without a preceding ACT in TRR mode");
            return;
        }
        // 1.5 x tRAS after the first ACT, tRAS after the second and third
        let need = if tr.acts == 1 { (self.c.tras * 3 + 1) / 2 } else { self.c.tras };
        self.gap(Rule::trr_seq, tr.last_act, need, "TRR: ACT to PRE");
        tr.pres += 1;
        tr.last_pre = n;
        if tr.pres == 3 {
            tr.done_at = Some(n + (self.c.trp + self.c.tmod) as u64);
        }
        self.trr = Some(tr);
    }

    fn trr_prea(&mut self, pc: usize) {
        // PREALL counts as a PRE to the target bank
        if let Some(tr) = self.trr
            && tr.pc == pc
            && self.pcs[pc].banks[tr.bank as usize].row.is_some()
        {
            self.trr_pre();
        }
    }

    fn trr_other(&mut self, what: &str, t: Target) {
        let Some(tr) = self.trr else { return };
        // other banks may not be used from the first ACT until the second ACT and after the third PRE
        let window_a = tr.acts == 1 && tr.pres <= 1;
        let window_b = tr.pres >= 3;
        if (window_a || window_b) && tr.pc == t.pc {
            self.viol(Rule::trr_seq, format!("{what} to bank {} while the TRR sequence forbids other activity", t.bank));
        }
    }

    pub(crate) fn trr_housekeeping(&mut self) {
        if let Some(tr) = self.trr
            && let Some(d) = tr.done_at
            && self.cyc >= d
        {
            // self-clearing after the third PRE + tRP + tMOD
            self.trr = None;
            self.mr.v[5] &= 0x7f;
        }
    }

}

impl crate::device::PcState {
    /// Copy of the column history (avoids holding a borrow of the channel).
    pub(crate) fn clone_cols(&self) -> ColsCopy {
        ColsCopy { last_col: self.last_col }
    }
}

/// The column history of a pseudo channel.
pub struct ColsCopy {
    pub last_col: Option<ColHist>,
}
