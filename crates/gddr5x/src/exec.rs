// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command execution and the command-sequencing / timing checks (JESD232A.01 clause 7, Tables 17, 32-35).

use crate::command::{Cmd, Half, Mask, WHalf};
use crate::device::{Device, DmWait, Power};
use crate::mr;
use crate::rules::Rule;

fn ru(ps: i64, tck: i64) -> i64 {
    (ps + tck - 1) / tck
}

impl Device {
    /// Execute `cmd`, registered at the CK_t rising edge `tcmd`.
    pub(crate) fn exec(&mut self, tcmd: u64, cmd: Cmd, f: Half, s: Half, _raw_first: u16) {
        let saved = self.t;
        self.t = tcmd;
        self.exec_inner(cmd, f, s);
        self.t = saved;
    }

    fn all_idle(&self) -> bool {
        self.banks.iter().all(|b| b.row.is_none())
    }

    fn check_geometry(&mut self, bank: usize, row: Option<u32>, col: Option<u32>) -> bool {
        let d = self.cfg.density;
        let mut ok = true;
        if bank >= d.banks() {
            self.report(Rule::addr_range, format!("bank {bank} does not exist in this density"));
            ok = false;
        }
        let rb = d.row_bits(self.cfg.width);
        if let Some(r) = row
            && (r >> rb != 0 || (d.has_hole() && (r >> (rb - 2)) & 3 == 3))
        {
            self.report(Rule::addr_range, format!("row {r:#x} outside the {rb} row address bits of this density (Table 3 note 2)"));
            ok = false;
        }
        if let Some(c) = col
            && c >> d.col_bits(self.cfg.width) != 0
        {
            self.report(Rule::addr_range, format!("column {c:#x} exceeds {} column address bits", d.col_bits(self.cfg.width)));
            ok = false;
        }
        ok
    }

    fn exec_inner(&mut self, cmd: Cmd, f: Half, s: Half) {
        let t = self.t;
        let tck = self.tck();
        if matches!(cmd, Cmd::Des | Cmd::Nop) {
            return;
        }
        if cmd == Cmd::Reserved {
            self.report(Rule::cmd_reserved, "command pin / address combination not defined by Table 17".into());
            return;
        }
        // ---- address training mode: only the special READ, MRS and NOP are allowed
        if self.mr.adt() && !matches!(cmd, Cmd::Mrs { .. } | Cmd::Rd { .. }) {
            self.report(Rule::adt_cmd, format!("{cmd:?} during address training mode"));
            return;
        }
        // ---- initialization order
        if !self.first_cmd_done {
            self.first_cmd_done = true;
            let lim = self.init_ready_t as i64 + self.mut_ps(Rule::tINIT2);
            if (t as i64) < lim {
                self.report(Rule::tINIT2, format!("first command {} ps before the end of the power-up wait", lim - t as i64));
            }
            let i3 = self.tp("tINIT3");
            self.chk(Rule::tINIT3, self.cke_low_after_reset_t, i3, "first command after CKE_n low");
            if cmd != Cmd::PreAll {
                self.report(Rule::init_cmd, format!("the first command after RESET_n must be PRECHARGE ALL, got {cmd:?}"));
            }
        }
        // ---- exits
        let txs = self.tp("tXS");
        let txp = self.tp("tXP");
        self.chk(Rule::tXS, self.t_srx, txs, "command after self refresh exit");
        self.chk(Rule::tXP, self.t_pdx, txp, "command after power-down exit");
        let tmrd = self.tp("tMRD");
        self.chk(Rule::tMRD, self.t_mrs, tmrd, "command after a MODE REGISTER SET");
        // ---- refresh in progress: every command but the training commands waits tRFC (Table 33 note 6)
        let training = matches!(cmd, Cmd::Rdtr | Cmd::Wrtr | Cmd::Ldff { .. });
        if !training {
            let rfc = self.tp("tRFC");
            self.chk(Rule::tRFC, self.t_ref, rfc, "command after REFRESH");
        }
        match cmd {
            Cmd::Mrs { mr, op } => self.do_mrs(mr, op, f),
            Cmd::Act { bank, row } => self.do_act(bank, row),
            Cmd::Rd { bank, col, ap } => self.do_rd(bank, col, ap),
            Cmd::Wr { bank, col, ap, mask, half } => self.do_wr(bank, col, ap, mask, half),
            Cmd::Pre { bank } => self.do_pre(Some(bank)),
            Cmd::PreAll => self.do_pre(None),
            Cmd::Ref => self.do_ref(),
            Cmd::RefPb { bank } => self.do_refpb(bank),
            Cmd::Ldff { pos, dq, dbi, edc } => self.do_ldff(pos, dq, dbi, edc),
            Cmd::Rdtr => self.do_rdtr(),
            Cmd::Wrtr => self.do_wrtr(),
            Cmd::Des | Cmd::Nop | Cmd::Reserved => {}
        }
        let _ = (s, tck);
    }

    // ------------------------------------------------------------------------------------------------ mode register set
    fn do_mrs(&mut self, mr: usize, op_full: u16, f: Half) {
        let t = self.t;
        let mut op = op_full;
        if mr == 15 {
            // MR15 is SDR: only the first (CK_t) half counts (clause 6.11).
            op = crate::command::mrs_opcode(f, Half(0)) & 0xF00;
        } else if !self.mr.mre(self.mf_latched) {
            // MRS to MR0..MR14 ignored while disabled by MR15 (clause 6.11); the controller still waits tMRD.
            self.t_mrs = Some(t);
            return;
        }
        // all banks idle, no burst in progress
        if !self.all_idle() || self.busy(t) {
            self.report(Rule::state_mrs_busy, "MODE REGISTER SET with a row open or a burst in progress".into());
        }
        let trp = self.tp("tRP");
        self.chk(Rule::tRP, self.t_last_pre, trp, "MODE REGISTER SET after PRECHARGE");
        if let Some(p) = mr::check_opcode(mr, op, &self.cfg.opts) {
            self.report(Rule::mr_reserved, p);
        }
        if mr == 0 {
            let wr = 4 + ((op >> 8) & 0xF) as i64 + 16 * self.mr.bit(8, 1) as i64;
            let need = ru(self.tp("tWR"), self.tck());
            if wr < need {
                self.report(Rule::mr_reserved, format!("MR0 WR = {wr} is below RU(tWR/tCK) = {need}"));
            }
        }
        let old = self.mr.reg[mr];
        self.mr.reg[mr] = op;
        self.mr.written[mr] = true;
        self.t_mrs = Some(t);
        self.mr_effects(mr, old, op);
    }

    fn mr_effects(&mut self, mr: usize, old: u16, new: u16) {
        let t = self.t;
        let ch = |a: u32| ((old ^ new) >> a) & 1 == 1;
        match mr {
            0 => {
                if (old ^ new) & 0x7F != 0 || ch(8) || ch(9) || ch(10) || ch(11) {
                    // WLmrs / CLmrs: the standard requires WCK2CK training after any latency change (clause 5.3)
                    if (old ^ new) & 0x7F != 0 {
                        self.trained = false;
                    }
                }
            }
            1 => {
                if ch(7) {
                    self.trained = false;
                    if new & 0x80 != 0 {
                        self.pll_reset_t = Some(t);
                    }
                }
                if new & 0x800 != 0 {
                    // PLL/DLL reset: self-clearing
                    self.pll_reset_t = Some(t);
                    self.mr.reg[1] &= !0x800;
                    self.trained = false;
                }
            }
            3 => {
                if ch(4) {
                    if new & 0x10 != 0 {
                        self.enter_wck_training();
                    } else {
                        self.exit_wck_training();
                    }
                }
                if ch(2) || ch(3) {
                    self.wck_inversion_changed();
                }
                if ch(5) && new & 0x20 != 0 && self.mr.qdr() {
                    self.report(Rule::qdr_rdqs, "RDQS mode enabled (MR3 A5) while the QDR operating mode (MR8 A9) is selected".into());
                }
            }
            4 => {
                if (old ^ new) & 0x1F0 != 0 {
                    self.trained = false;
                }
            }
            6 => {
                if ch(0) {
                    self.trained = false;
                }
                // Auto VREFD training (A2) is self-clearing.
                self.mr.reg[6] &= !0x4;
            }
            7 => {
                if ch(2) {
                    self.trained = false;
                }
            }
            8 => {
                if ch(9) {
                    // QDR <-> DDR: WCK2CK training is required (clause 6.3); the FIFO stages hold bursts of the other length
                    self.trained = false;
                    self.eng.fifo_set.fill(false);
                    if new & 0x200 != 0 && self.mr.rdqs() {
                        self.report(Rule::qdr_rdqs, "QDR operating mode selected (MR8 A9) while RDQS mode (MR3 A5) is enabled".into());
                    }
                }
                if ch(0) || ch(1) {
                    // CLEHF / WREHF extend the MR0 fields: a latency change
                    if ch(0) {
                        self.trained = false;
                    }
                }
            }
            15 => {
                if ch(10) && new & 0x400 != 0 {
                    self.enter_adt();
                } else if ch(10) {
                    self.exit_adt();
                }
            }
            _ => {}
        }
        self.info_changed();
    }

    // ------------------------------------------------------------------------------------------------ row commands
    fn do_act(&mut self, bank: usize, row: u32) {
        let t = self.t;
        if !self.check_geometry(bank, Some(row), None) {
            return;
        }
        if !self.mr.written[0] {
            self.report(Rule::mr_unset, "ACTIVE before MR0 was programmed".into());
        }
        let bg_on = self.mr.bank_groups();
        // ---- the bank itself
        let (row_open, ap, t_act, t_pre) = {
            let b = &self.banks[bank];
            (b.row.is_some(), b.ap, b.t_act, b.t_pre)
        };
        if let Some((pre_at, wr)) = ap {
            let trp = self.tp("tRP");
            let rule = if wr { Rule::tDAL } else { Rule::tRP };
            self.chk(rule, Some(pre_at), trp, "ACTIVE during auto precharge");
        } else if row_open {
            self.report(Rule::state_act_open, format!("ACTIVE to bank {bank} with row {:#x} still open", self.banks[bank].row.unwrap()));
        } else {
            let trp = self.tp("tRP");
            self.chk(Rule::tRP, t_pre, trp, "ACTIVE after PRECHARGE");
        }
        let trc = self.tp("tRC");
        self.chk(Rule::tRC, t_act, trc, "ACTIVE to ACTIVE of the same bank");
        let trfcpb = self.tp("tRFCPB");
        let tb = self.banks[bank].t_refpb;
        self.chk(Rule::tRFCPB, tb, trfcpb, "ACTIVE after PER-BANK REFRESH of the bank");
        // ---- other banks
        if let Some((ta, ob)) = self.t_last_act {
            let same = bg_on && self.group(ob) == self.group(bank);
            let (rule, name) = if same { (Rule::tRRDL, "tRRDL") } else { (Rule::tRRDS, "tRRDS") };
            let lim = self.tp(name);
            self.chk(rule, Some(ta), lim, "ACTIVE to ACTIVE of another bank");
        }
        let trref = self.tp("tRREFD");
        self.chk(Rule::tRREFD, self.t_refpb_any, trref, "ACTIVE after PER-BANK REFRESH of another bank");
        // rolling windows
        let faw = self.tp("tFAW");
        let w32 = self.tp("t32AW");
        let n = self.act_hist.len();
        if n >= 4 {
            let s = Some(self.act_hist[n - 4]);
            self.chk(Rule::tFAW, s, faw, "fifth ACTIVE within tFAW");
        }
        if n >= 32 {
            let s = Some(self.act_hist[n - 32]);
            self.chk(Rule::t32AW, s, w32, "33rd ACTIVE within t32AW");
        }
        self.act_hist.push_back(t);
        while self.act_hist.len() > 32 {
            self.act_hist.pop_front();
        }
        self.t_last_act = Some((t, bank));
        let b = &mut self.banks[bank];
        b.row = Some(row);
        b.t_act = Some(t);
        b.ap = None;
        b.t_rd = None;
        b.t_wr_end = None;
        b.reported_ras_max = false;
    }

    fn do_pre(&mut self, bank: Option<usize>) {
        let t = self.t;
        let tppd = self.tp("tPPD");
        self.chk(Rule::tPPD, self.t_last_pre, tppd, "PRECHARGE to PRECHARGE");
        let bg_on = self.mr.bank_groups();
        let list: Vec<usize> = match bank {
            Some(b) => {
                if b >= self.banks.len() {
                    self.report(Rule::addr_range, format!("bank {b} does not exist in this density"));
                    return;
                }
                vec![b]
            }
            None => (0..self.banks.len()).collect(),
        };
        for b in list {
            let bk = self.banks[b].clone();
            if bk.row.is_none() || bk.ap.is_some() {
                continue;
            }
            let tras = self.tp("tRAS");
            self.chk(Rule::tRAS, bk.t_act, tras, "PRECHARGE after ACTIVE");
            let (rule, name) = if bg_on { (Rule::tRTPL, "tRTPL") } else { (Rule::tRTPS, "tRTPS") };
            let rtp = self.tp(name);
            self.chk(rule, bk.t_rd, rtp, "PRECHARGE after READ");
            let twr = self.tp("tWR");
            self.chk(Rule::tWR, bk.t_wr_end, twr, "PRECHARGE after WRITE data");
            let max = self.tim.max_ps("tRASmax") + self.mut_ps(Rule::tRAS_max);
            if let Some(a) = bk.t_act
                && (t as i64 - a as i64) > max
                && !bk.reported_ras_max
            {
                self.report(Rule::tRAS_max, format!("bank {b} open for {} ps, tRAS(max) = {max} ps", t as i64 - a as i64));
            }
            let m = &mut self.banks[b];
            m.row = None;
            m.t_pre = Some(t);
            m.ap = None;
        }
        self.t_last_pre = Some(t);
    }

    // ------------------------------------------------------------------------------------------------ column commands
    fn rd_wr_common(&mut self, bank: usize, col: u32, is_wr: bool) -> bool {
        if !self.check_geometry(bank, None, Some(col)) {
            return false;
        }
        if !self.mr.written[0] {
            self.report(Rule::mr_unset, "READ / WRITE before MR0 was programmed".into());
        }
        if self.banks[bank].row.is_none() || self.banks[bank].ap.is_some() {
            self.report(Rule::state_rw_closed, format!("{} to bank {bank} with no open row", if is_wr { "WRITE" } else { "READ" }));
            return false;
        }
        let name = if is_wr { "tRCDWR" } else { "tRCDRD" };
        let lim = self.tp(name);
        self.chk(if is_wr { Rule::tRCDWR } else { Rule::tRCDRD }, self.banks[bank].t_act, lim, "column command after ACTIVE");
        self.data_prechecks();
        self.fifo_balance_check();
        true
    }

    pub(crate) fn data_prechecks(&mut self) {
        let t = self.t;
        if self.cfg.opts.require_training && !self.trained {
            self.report(Rule::wck2ck_untrained, "data command before WCK2CK training (or after a change that requires retraining)".into());
        }
        if self.mr.pll_on() {
            let lk = if self.mr.fast_lock() { self.tp("tFLK") } else { self.tp("tLK") };
            let lim = lk + self.mut_ps(Rule::pll_unlocked);
            match self.pll_reset_t {
                Some(r) if (t as i64 - r as i64) >= lim => {}
                _ => self.report(Rule::pll_unlocked, "data command before the PLL/DLL locked".into()),
            }
        }
        self.wck_drift_check();
        // ---- the operating mode
        if self.qdr() {
            if !self.mr.pll_on() {
                self.report(Rule::qdr_pll, "data command in QDR mode with the PLL/DLL off (MR1 A7 = 0)".into());
            }
            let idle = (0..2).any(|pair| self.q_idle(pair, t));
            if idle {
                self.report(Rule::wck_q_missing, "data command in QDR mode without a quarter-phase WCK crossing (wck01_q / wck23_q) in the last tCK".into());
            }
        } else if self.mr.dq_preamble() {
            self.report(Rule::preamble_ddr, "data command with the DQ preamble enabled (MR7 A5) in DDR mode".into());
        }
    }

    /// The column address as the array sees it: in address compatibility mode (MR8 A8) CAU is the CAL received on A[5:0] (clause 3.4.1; A6 is
    /// shared in DDR mode anyway and ignored in QDR mode).
    fn col_eff(&self, col: u32) -> u32 {
        if self.mr.addr_compat() { (col & 0x7F) | (col & 0x3F) << 7 } else { col }
    }

    /// READ FIFO command counts (clauses 6.4.1, 6.4.2, 6.5.1): the number of LDFF15 / WRTR commands modulo 6 must equal the number of RDTR
    /// commands modulo 6. DEFINED HERE: it is observed at the first READ / WRITE after the training commands.
    fn fifo_balance_check(&mut self) {
        if self.train_since_ld {
            return; // a READ / WRITE between LDFF / WRTR and RDTR is `train_seq`
        }
        #[cfg(feature = "mutation")]
        let modulus = 6 + crate::mutation::lit_delta("fifo_mod");
        #[cfg(not(feature = "mutation"))]
        let modulus = 6;
        if (self.fifo_loads as i64 - self.fifo_reads as i64).rem_euclid(modulus) != 0 {
            let rule = if self.last_loader_wrtr { Rule::wrtr_rdtr_count } else { Rule::ldff_rdtr_count };
            self.report(rule, format!("{} FIFO loads (LDFF15 / WRTR) against {} RDTR commands: not equal modulo 6", self.fifo_loads, self.fifo_reads));
            self.fifo_reads = self.fifo_loads;
        }
    }

    fn ccd(&mut self, last: Option<(u64, Option<usize>)>, bank: Option<usize>, what: &str) {
        let Some((lt, lb)) = last else { return };
        let same = match (lb, bank) {
            (Some(a), Some(b)) => self.mr.bank_groups() && self.group(a) == self.group(b),
            _ => false,
        };
        if same {
            let n = if self.mr.tccdl_is_3() { "tCCDL3" } else { "tCCDL4" };
            let lim = self.tp(n);
            self.chk(Rule::tCCDL, Some(lt), lim, what);
        } else {
            let lim = self.tp("tCCDS");
            self.chk(Rule::tCCDS, Some(lt), lim, what);
        }
    }

    fn do_rd(&mut self, bank: usize, col: u32, ap: bool) {
        let t = self.t;
        if self.mr.adt() {
            self.adt_read();
            return;
        }
        let col = self.col_eff(col);
        if !self.rd_wr_common(bank, col, false) {
            return;
        }
        self.ccd(self.last_rdlike, Some(bank), "READ after READ");
        // internal WRITE to READ
        if let Some((we, wb)) = self.last_wr_end {
            let same = self.mr.bank_groups() && self.group(wb) == self.group(bank);
            let (rule, name) = if same { (Rule::tWTRL, "tWTRL") } else { (Rule::tWTRS, "tWTRS") };
            let lim = self.tp(name);
            self.chk(rule, Some(we), lim, "READ after WRITE data");
        }
        let lim = self.tp("tRDTLT");
        let _ = lim;
        self.check_train_seq_rw();
        self.last_rdlike = Some((t, Some(bank)));
        self.last_rd_cmd = Some(t);
        let b = &mut self.banks[bank];
        b.t_rd = Some(t);
        if ap {
            let rtp = if self.mr.bank_groups() { self.tp("tRTPL") } else { self.tp("tRTPS") };
            let pre_at = (self.banks[bank].t_act.unwrap_or(t) as i64 + self.tp("tRAS")).max(t as i64 + rtp);
            self.banks[bank].ap = Some((pre_at as u64, false));
        }
        self.start_read(bank, col);
    }

    fn do_wr(&mut self, bank: usize, col: u32, ap: bool, mask: Mask, half: WHalf) {
        let t = self.t;
        let col = self.col_eff(col);
        if !self.rd_wr_common(bank, col, true) {
            return;
        }
        self.ccd(self.last_wrlike, Some(bank), "WRITE after WRITE");
        self.check_train_seq_rw();
        let wl = self.mr.wlmrs() as i64;
        let end = t + ((wl + 2) * self.tck()) as u64;
        self.last_wrlike = Some((t, Some(bank)));
        self.last_wr_cmd = Some(t);
        self.last_wr_end = Some((end, bank));
        self.banks[bank].t_wr_end = Some(end);
        if ap {
            let wr_eff = self.tp("tWR").max(self.mr.wr() as i64 * self.tck());
            let pre_at = (self.banks[bank].t_act.unwrap_or(t) as i64 + self.tp("tRAS")).max(end as i64 + wr_eff);
            self.banks[bank].ap = Some((pre_at as u64, true));
        }
        let n = match mask {
            Mask::None => 0,
            Mask::Double => 1,
            Mask::Single => 2,
        };
        if n > 0 {
            self.dm = Some(DmWait { left: n, total: n, cycle: 0 });
        }
        self.start_write(bank, col, mask, half);
    }

    fn check_train_seq_rw(&mut self) {
        if self.train_since_ld {
            self.report(Rule::train_seq, "READ / WRITE between LDFF / WRTR and RDTR".into());
        }
    }

    // ------------------------------------------------------------------------------------------------ refresh
    fn do_ref(&mut self) {
        let t = self.t;
        if !self.all_idle() {
            self.report(Rule::state_ref_open, "REFRESH with a row open".into());
        }
        let trp = self.tp("tRP");
        self.chk(Rule::tRP, self.t_last_pre, trp, "REFRESH after PRECHARGE");
        if let Some(a) = self.t_last_act {
            let trc = self.tp("tRC");
            self.chk(Rule::tRC, Some(a.0), trc, "REFRESH after ACTIVE");
        }
        let rfcpb = self.tp("tRFCPB");
        self.chk(Rule::tRFCPB, self.t_refpb_any, rfcpb, "REFRESH after PER-BANK REFRESH");
        self.t_ref = Some(t);
        self.t_refab = Some(t);
        self.t_abref = Some(t);
        self.reported_refi = false;
        self.reported_abref = false;
        self.ref_clock_start.get_or_insert(t);
        self.refpb_done = 0;
    }

    fn do_refpb(&mut self, bank: usize) {
        let t = self.t;
        if bank >= self.banks.len() {
            self.report(Rule::addr_range, format!("bank {bank} does not exist in this density"));
            return;
        }
        if self.banks[bank].row.is_some() {
            self.report(Rule::state_ref_open, format!("PER-BANK REFRESH of bank {bank} with a row open"));
        }
        let trp = self.tp("tRP");
        self.chk(Rule::tRP, self.banks[bank].t_pre, trp, "PER-BANK REFRESH after PRECHARGE");
        let trc = self.tp("tRC");
        self.chk(Rule::tRC, self.banks[bank].t_act, trc, "PER-BANK REFRESH after ACTIVE");
        let rr = self.tp("tRREFD");
        self.chk(Rule::tRREFD, self.t_refpb_any, rr, "PER-BANK REFRESH after PER-BANK REFRESH");
        if let Some((ta, _)) = self.t_last_act {
            self.chk(Rule::tRREFD, Some(ta), rr, "PER-BANK REFRESH after ACTIVE of another bank");
        }
        let nb = self.banks.len();
        let all = if nb >= 16 { 0xFFFFu16 } else { (1u16 << nb) - 1 };
        if self.refpb_done & (1 << bank) != 0 && self.refpb_done != all {
            self.report(Rule::refpb_cycle, format!("bank {bank} refreshed again before all {nb} banks were"));
        }
        if self.refpb_done & (1 << bank) != 0 {
            self.refpb_done = 0;
        }
        self.refpb_done |= 1 << bank;
        let tfaw = self.tp("tFAW");
        let _ = tfaw;
        self.banks[bank].t_refpb = Some(t);
        self.t_refpb_any = Some(t);
        self.ref_clock_start.get_or_insert(t);
        if self.refpb_done == all {
            self.t_refab = Some(t);
            self.reported_refi = false;
            self.reported_abref = false;
        }
    }

    // ------------------------------------------------------------------------------------------------ training commands
    fn train_common(&mut self, rcd: &str, rule: Rule, ref_ok: bool) -> bool {
        let t = self.t;
        let any_open = self.banks.iter().any(|b| b.row.is_some());
        let in_ref = self.t_ref.is_some_and(|r| (t as i64 - r as i64) <= self.tp("tRFC"));
        if !any_open && !in_ref {
            self.report(Rule::train_nobank, "training command with no bank open and no refresh in progress".into());
        }
        if in_ref && !any_open {
            if self.mr.lp3() {
                self.report(Rule::train_lp3, "training command during REFRESH with LP3 (MR5 A2) set".into());
            } else {
                let lim = self.tp("tREFTR");
                self.chk(Rule::tREFTR, self.t_ref, lim, "training command after REFRESH");
            }
        }
        if any_open {
            let lim = self.tp(rcd);
            let a = self.banks.iter().filter_map(|b| if b.row.is_some() { b.t_act } else { None }).max();
            self.chk(rule, a, lim, "training command after ACTIVE");
        }
        let _ = ref_ok;
        self.data_prechecks();
        true
    }

    fn do_ldff(&mut self, pos: u8, dq: u8, dbi: bool, edc: bool) {
        let t = self.t;
        // burst positions 0..15 (A12, BA2-BA0) in QDR mode, 0..7 (BA2-BA0, A12 don't care) in DDR mode
        let last = self.nui() as u8 - 1;
        let pos = pos & last;
        self.train_common("tRCDLTR", Rule::tRCDLTR, true);
        let l = self.tp("tLTLTR");
        self.chk(Rule::tLTLTR, self.last_ldff, l, "LDFF after LDFF");
        let l7 = self.tp("tLTLFTR");
        self.chk(Rule::tLTLFTR, self.last_ldff7, l7, "LDFF after LDFF to the last burst position");
        let rdt = self.tp("tRDTLT");
        self.chk(Rule::tRDTLT, self.last_rdlike.map(|x| x.0), rdt, "LDFF after READ / RDTR");
        let wrt = self.tp("tWRTLT");
        self.chk(Rule::tWRTLT, self.last_wr_cmd, wrt, "LDFF after WRITE");
        self.last_ldff = Some(t);
        self.ldff_seen |= 1 << pos;
        if pos == last {
            let missing = ((1u32 << last) - 1) as u16 & !self.ldff_seen;
            if missing != 0 {
                self.report(Rule::ldff_incomplete, format!("LDFF to burst position {last} with the burst positions {missing:#06x} (bit mask) never loaded"));
            }
            self.ldff_seen = 0;
            self.last_ldff7 = Some(t);
            self.fifo_loads += 1;
            self.last_loader_wrtr = false;
            self.train_since_ld = true;
        }
        self.ldff(pos, dq, dbi, edc);
    }

    fn do_rdtr(&mut self) {
        let t = self.t;
        self.train_common("tRCDRTR", Rule::tRCDRTR, true);
        self.ccd(self.last_rdlike.map(|(a, _)| (a, None)), None, "RDTR after READ / RDTR");
        let l = self.tp("tLTRTR");
        self.chk(Rule::tLTRTR, self.last_ldff7, l, "RDTR after LDFF to burst position 7");
        let w = self.tp("tWTRTR");
        self.chk(Rule::tWTRTR, self.last_wrtr, w, "RDTR after WRTR");
        self.last_rdlike = Some((t, None));
        self.last_rdtr = Some(t);
        self.train_since_ld = false;
        self.fifo_reads += 1;
        self.start_rdtr();
    }

    fn do_wrtr(&mut self) {
        let t = self.t;
        self.train_common("tRCDWTR", Rule::tRCDWTR, true);
        self.ccd(self.last_wrlike.map(|(a, _)| (a, None)), None, "WRTR after WRITE / WRTR");
        let w = self.tp("tWRWTR");
        self.chk(Rule::tWRWTR, self.last_wr_cmd, w, "WRTR after WRITE");
        self.last_wrlike = Some((t, None));
        self.last_wrtr = Some(t);
        self.train_since_ld = true;
        self.fifo_loads += 1;
        self.last_loader_wrtr = true;
        self.start_wrtr();
    }

    // ------------------------------------------------------------------------------------------------ power
    pub(crate) fn enter_pd(&mut self, t: u64) {
        let active = !self.all_idle();
        self.entry_checks(false);
        self.power = Power::PowerDown { active };
        self.t_pde = Some(t);
        self.reported_pdmax = false;
        self.cpded_left = (ru(self.tp("tCPDED"), self.tck()) + self.lit_ck(Rule::tCPDED)).max(0) as u8;
    }

    pub(crate) fn enter_sr(&mut self, t: u64) {
        if !self.all_idle() {
            self.report(Rule::state_pd_busy, "SELF REFRESH ENTRY with a row open".into());
        }
        self.entry_checks(true);
        let trp = self.tp("tRP");
        self.chk(Rule::tRP, self.t_last_pre, trp, "SELF REFRESH ENTRY after PRECHARGE");
        let rfc = self.tp("tRFC");
        self.chk(Rule::tRFC, self.t_ref, rfc, "SELF REFRESH ENTRY after REFRESH");
        self.power = Power::SelfRefresh;
        self.hib = if self.mr.hibernate() { 1 } else { 0 };
        self.mr.reg[8] &= !8; // MR8 A3 is self clearing
        self.t_sre = Some(t);
        self.sre_edges = 0;
        self.cpded_left = (ru(self.tp("tCPDED"), self.tck()) + self.lit_ck(Rule::tCPDED)).max(0) as u8;
        self.apply_pasr();
        self.t_ref = None;
    }

    fn entry_checks(&mut self, _sr: bool) {
        let t = self.t;
        let c = self.eng.last_read_cmd_t;
        let _ = (t, c);
        let tck = self.tck();
        let crcrl = self.mr.crcrl(&self.cfg.opts) as i64;
        let crcwl = self.mr.crcwl() as i64;
        let rd = self.mr.clmrs() as i64 + crcrl + 4;
        let wr = self.mr.wlmrs() as i64 + crcwl + 4 + ru(self.tp("tWR"), tck);
        self.chk(Rule::tRDSRE, self.last_rdlike.map(|x| x.0), rd * tck, "power-down / self refresh entry after READ");
        self.chk(Rule::tWRSRE, self.last_wr_cmd, wr * tck, "power-down / self refresh entry after WRITE");
        if self.busy(t) {
            self.report(Rule::state_pd_busy, "power-down / self refresh entry with a burst in progress".into());
        }
    }

    pub(crate) fn exit_power(&mut self, t: u64) {
        match self.power {
            Power::PowerDown { .. } => {
                let tpd = self.tp("tPD");
                self.chk(Rule::tPD, self.t_pde, tpd, "power-down duration");
                self.pd_max_check(t);
                self.t_pdx = Some(t);
            }
            Power::SelfRefresh => {
                let tcke = self.tp("tCKE");
                self.chk(Rule::tCKE, self.t_sre, tcke, "self refresh duration");
                let need = self.tp("tCKSRX") / self.tck();
                let stable = self.edges_since_gap.saturating_sub(1) as i64;
                if stable < need + self.lit_ck(Rule::tCKSRX) {
                    self.report(Rule::tCKSRX, format!("only {stable} clocks of stable CK before CKE_n low, tCKSRX = {need}"));
                }
                self.t_srx = Some(t);
                self.trained = false;
                self.ref_clock_start = Some(t);
                self.t_refab = Some(t);
                self.t_abref = Some(t);
                self.reported_refi = false;
                self.reported_abref = false;
                self.t_ref = None;
            }
            Power::On => {}
        }
        self.power = Power::On;
    }

    fn apply_pasr(&mut self) {
        let banks = self.mr.pasr_banks();
        let segs = self.mr.pasr_segments();
        if banks == 0 && segs == 0 {
            return;
        }
        let rb = self.cfg.density.row_bits(self.cfg.width);
        self.mem.forget(|(bank, row, _)| {
            let pair = (bank as u32) / 2;
            let seg = (row >> (rb - 2)) & 3;
            (banks >> pair) & 1 == 1 || (segs >> seg) & 1 == 1
        });
    }
}
