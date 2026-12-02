// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command beats: parity, row and column decode, the bank state machines and every sequencing rule (JESD238B.01 §6.3).

use crate::command::{Reserved, BankAddr, ColCmd, RowCmd, decode_col, decode_col_first, decode_row, ColKind};
use crate::config::RfmLevel;
use crate::device::{ActSeq, BankState, Channel, Ctx};
use crate::mr;
use crate::pins::PinsIn;
use crate::rules::Rule;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Gate {
    Row,
    Col,
    Mrs,
}

impl Channel {
    // ------------------------------------------------------------------------------------------------------ helpers
    /// Apply pending internal precharges (RDA/WRA) up to half cycle `h`.
    pub(crate) fn settle_to(&mut self, h: u64) {
        for pc in self.pcs.iter_mut() {
            for b in pc.banks.iter_mut() {
                if let Some(a) = b.ap_hc
                    && a <= h
                {
                    b.state = BankState::Idle;
                    b.pre_hc = Some(a);
                    b.pre_explicit = false;
                    b.ap_hc = None;
                }
            }
        }
    }
    pub(crate) fn settle(&mut self) {
        let h = self.hc;
        self.settle_to(h);
    }

    pub(crate) fn rfm_level(&self) -> RfmLevel {
        self.cfg.opts.rfm_levels[self.mr.rfml()]
    }
    /// RFM counting and RFM commands are active (Table 37).
    pub(crate) fn rfm_active(&self) -> bool {
        if self.mr.rfml() == 0 { self.cfg.opts.rfm_required } else { self.cfg.opts.arfm }
    }

    /// The PC-qualified bank id for violation reports.
    fn bid(b: BankAddr) -> Option<(u8, u16)> {
        Some((b.pc, b.index() as u16))
    }

    pub(crate) fn dbi_reset(&mut self) {
        for d in self.dp.iter_mut() {
            d.dbi_reset();
        }
    }

    /// Mode and sequencing checks common to every command (everything but RNOP/CNOP).
    pub(crate) fn gate(&mut self, name: &'static str, g: Gate, hc: u64) {
        let t = self.now;
        self.gate_t(name, g, hc, t);
    }

    /// `t` = time of the command's first beat.
    pub(crate) fn gate_t(&mut self, name: &'static str, g: Gate, hc: u64, t: u64) {
        if let Some(rt) = self.pow.ready_t
            && t < rt
        {
            self.report(Rule::tINIT5, Some(name), None, format!("{name} {} ps after R[3:0] HIGH, minimum 200000 ps", t.saturating_sub(rt.saturating_sub(self.lit("tinit5_ps", 200_000)))));
            self.pow.ready_t = None;
        }
        if let Some(u) = self.pow.xp_until_hc
            && hc < u
        {
            self.report(Rule::tXP, Some(name), None, format!("{name} {} half cycles after power-down exit, tXP {}", hc - (u - self.lim(Rule::tXP)), self.lim(Rule::tXP)));
        }
        if g == Gate::Mrs {
            if let Some(u) = self.pow.xsmrs_until_hc
                && hc < u
            {
                let r = if self.pow.xsmrs_is_f { Rule::tXSMRSF } else { Rule::tXSMRS };
                self.report(r, Some(name), None, format!("MRS before {} half cycles after self refresh exit", u - self.pow.last_sr_exit_hc.unwrap_or(0)));
            }
        } else if let Some(u) = self.pow.xs_until_hc
            && hc < u
        {
            self.report(Rule::tXS, Some(name), None, format!("{name} before tXS after self refresh exit ({} half cycles)", self.lim(Rule::tXS)));
        }
        if let Some(m) = self.mrs_hc {
            if g == Gate::Mrs {
                let l = self.lim(Rule::tMRD);
                self.gap(Rule::tMRD, Some(m), hc, l, name, None);
            } else {
                let l = self.lim(Rule::tMOD);
                self.gap(Rule::tMOD, Some(m), hc, l, name, None);
            }
        }
        if self.mr.wdqs2ck() && !matches!(name, "REFab" | "REFpb" | "RFMab" | "RFMpb" | "MRS") {
            self.report(Rule::wdqs2ck_mode, Some(name), None, format!("{name} in WDQS-to-CK alignment training"));
        }
        if self.mr.dcm() && !matches!(name, "REFab" | "REFpb" | "RFMab" | "RFMpb" | "MRS") {
            self.report(Rule::dcm_mode, Some(name), None, format!("{name} while the duty cycle monitor is on"));
        }
        if self.mr.ecctm() && !matches!(name, "WR" | "RD" | "MRS") {
            self.report(Rule::ecctm_mode, Some(name), None, format!("{name} in ECC engine test mode"));
        }
        if matches!(name, "ACT" | "RD" | "RDA" | "WR" | "WRA" | "REFab" | "REFpb" | "RFMab" | "RFMpb") && self.mr.written & 0b11_1110 != 0b11_1110 {
            self.report(Rule::init_incomplete, Some(name), None, format!("{name} before MR1-MR5 were written (written mask {:#06x})", self.mr.written));
        }
    }

    // ------------------------------------------------------------------------------------------------------ beat
    pub(crate) fn sample_beat(&mut self, t: u64, rising: bool, p: &PinsIn) {
        let hc = self.hc;
        let tis = self.lit("tis_ps", self.cfg.rate.tis_ps as u64);
        let mut worst: Option<(usize, u64)> = None;
        for i in 0..20 {
            if let Some(tc) = self.ca_changed[i]
                && t >= tc
                && t - tc < tis
                && worst.is_none_or(|w| t - tc < w.1)
            {
                worst = Some((i, t - tc));
            }
        }
        if let Some((i, d)) = worst {
            self.report(Rule::tIS, None, None, format!("CA pin {i} changed {d} ps before the CK edge, tIS {tis} ps"));
        }
        let known = p.r.is_known(0x3ff) && p.c.is_known(0xff) && p.apar.is_known(1) && p.arfu.is_known(1);
        if !known {
            self.report(Rule::x_cmd, None, None, format!("R = {:#05x}/{:#05x}, C = {:#04x}/{:#04x}, APAR/ARFU X: unknown at a CK edge", p.r.val, p.r.unk, p.c.val, p.c.unk));
            self.act = None;
            self.col_first = None;
            self.rctx = Ctx::None;
            return;
        }
        // CA parity (Table 42): every beat, including RNOP/CNOP, while enabled (and until tMOD after the disabling MRS)
        let active = self.mr.capar() || self.parity_until_hc.is_some_and(|u| hc < u);
        if active {
            let sum = p.r.val.count_ones() + p.c.val.count_ones() + p.apar.val.count_ones() + p.arfu.val.count_ones();
            if sum % 2 == 1 {
                self.report(Rule::ca_parity_error, None, None, format!("odd parity on R/C/ARFU/APAR at hc {hc}"));
                let d = (2 * self.cfg.vendor.tparac_ps).div_ceil(self.cfg.tck_ps as u64);
                self.aerr_win.push((hc + d, hc + d + 2));
            }
        }
        self.row_beat(t, rising, p);
        self.col_beat(t, rising, p);
    }

    fn row_beat(&mut self, t: u64, rising: bool, p: &PinsIn) {
        let r = p.r.val as u16;
        let hc = self.hc;
        if let Some(mut a) = self.act {
            if a.stage == 1 {
                if rising {
                    self.report(Rule::cmd_illegal, Some("ACT"), None, "ACT second beat on a rising edge (Table 30: falling)".into());
                }
                a.row |= (((r >> 2) & 0x7f) as u32) << 8;
                a.stage = 2;
                self.act = Some(a);
                return;
            }
            if !rising {
                self.report(Rule::cmd_illegal, Some("ACT"), None, "ACT third beat on a falling edge (Table 30: rising)".into());
            }
            a.row |= ((r >> 2) & 0xff) as u32;
            self.act = None;
            self.exec_act(a.bank, a.row, hc, t);
            self.rctx = Ctx::Bank(a.bank);
            return;
        }
        let cmd = match decode_row(r, rising) {
            Ok(c) => c,
            Err(Reserved) => {
                self.report(Rule::cmd_illegal, None, None, format!("row encoding R[9:0] = {:#05x} on a {} edge is reserved (Table 30 note 4)", r, if rising { "rising" } else { "falling" }));
                self.rctx = Ctx::Rnop;
                return;
            }
        };
        let name = cmd.abbr();
        if let RowCmd::Pde | RowCmd::Sre = cmd {
            // both beats must carry the entry command (one cycle); the second beat completes it
            if rising {
                self.gate(name, Gate::Row, hc);
                self.pde_pending = Some((hc, t, cmd == RowCmd::Sre));
                self.pde_checks(cmd == RowCmd::Sre, hc);
            } else if let Some((h0, t0, sr)) = self.pde_pending.take() {
                if (cmd == RowCmd::Sre) != sr {
                    self.report(Rule::cmd_illegal, Some(name), None, "PDE/SRE falling beat differs from the rising beat".into());
                }
                self.enter_power(t, sr, h0, t0);
            } else {
                self.report(Rule::cmd_illegal, Some(name), None, "PDE/SRE on a falling beat without the rising beat".into());
            }
            self.rctx = Ctx::None;
            return;
        }
        if self.pde_pending.take().is_some() {
            self.report(Rule::cmd_illegal, Some(name), None, "PDE/SRE requires the same command on the falling beat".into());
        }
        match cmd {
            RowCmd::Rnop => {
                if rising {
                    self.rctx = Ctx::Rnop;
                }
            }
            RowCmd::Act(b) => {
                self.gate("ACT", Gate::Row, hc);
                self.act = Some(ActSeq { bank: b, row: 0, stage: 1 });
                self.rctx = Ctx::None;
            }
            RowCmd::PrePb(b) => {
                self.gate(name, Gate::Row, hc);
                if !rising {
                    self.slot_check(cmd, b.pc, Some(b));
                }
                self.exec_pre(Some(b), b.pc, hc);
                if rising {
                    self.rctx = Ctx::Bank(b);
                }
            }
            RowCmd::PreAb { pc } => {
                self.gate(name, Gate::Row, hc);
                if !rising {
                    self.slot_check(cmd, pc, None);
                }
                self.exec_pre(None, pc, hc);
                if rising {
                    self.rctx = Ctx::Pc(pc);
                }
            }
            RowCmd::RefPb(b) => {
                self.gate(name, Gate::Row, hc);
                self.exec_refpb(b, hc, t, false);
                self.rctx = Ctx::Bank(b);
            }
            RowCmd::RfmPb(b) => {
                self.gate(name, Gate::Row, hc);
                if self.rfm_active() {
                    self.exec_refpb(b, hc, t, true);
                } else if self.mr.rfml() != 0 {
                    self.report(Rule::rfm_level, Some(name), Self::bid(b), "RFMpb with an ARFM level on a part without ARFM".into());
                }
                self.rctx = Ctx::Bank(b);
            }
            RowCmd::RefAb { pc } => {
                self.gate(name, Gate::Row, hc);
                self.exec_refab(pc, hc, t, false);
                self.rctx = Ctx::Pc(pc);
            }
            RowCmd::RfmAb { pc } => {
                self.gate(name, Gate::Row, hc);
                if self.rfm_active() {
                    self.exec_refab(pc, hc, t, true);
                } else if self.mr.rfml() != 0 {
                    self.report(Rule::rfm_level, Some(name), None, "RFMab with an ARFM level on a part without ARFM".into());
                }
                self.rctx = Ctx::Pc(pc);
            }
            RowCmd::Pde | RowCmd::Sre => unreachable!(),
        }
    }

    /// Table 32: the PRECHARGE on a falling edge against the command of the rising edge of the same cycle.
    fn slot_check(&mut self, cmd: RowCmd, pc: u8, bank: Option<BankAddr>) {
        let name = cmd.abbr();
        let ok = match self.rctx {
            Ctx::None | Ctx::Rnop => true,
            Ctx::Bank(b) => {
                if pc != b.pc {
                    true
                } else {
                    // same pseudo channel: only PREpb to a different bank
                    matches!(cmd, RowCmd::PrePb(_)) && bank.is_some_and(|x| x.index() != b.index())
                }
            }
            Ctx::Pc(q) => pc != q,
        };
        if !ok {
            self.report(Rule::act_slot, Some(name), bank.map(|b| (b.pc, b.index() as u16)), format!("{name} on the falling edge after {:?} (Table 32)", self.rctx));
        }
    }

    fn pde_checks(&mut self, sr: bool, hc: u64) {
        let name = if sr { "SRE" } else { "PDE" };
        let h = self.hist.clone();
        let (rule_act, rule_ref, rule_refpb, rule_mrs) = (Rule::tACTPDE, Rule::tREFPDE, Rule::tREFPBPDE, Rule::tMRSPDE);
        if !sr {
            let l = self.lim(rule_act);
            self.gap(rule_act, h.act, hc, l, name, None);
            let l = self.lim(rule_ref);
            self.gap(rule_ref, h.refab, hc, l, name, None);
            let l = self.lim(rule_refpb);
            self.gap(rule_refpb, h.refpb, hc, l, name, None);
            let l = self.lim(rule_mrs);
            self.gap(rule_mrs, h.mrs, hc, l, name, None);
            if let Some((ph, rising)) = h.pre {
                let r = if rising { Rule::tPRPDER } else { Rule::tPRPDEF };
                let l = self.lim(r);
                self.gap(r, Some(ph), hc, l, name, None);
            }
            let l = self.lim(Rule::tRDPDE);
            self.gap(Rule::tRDPDE, h.rd, hc, l, name, None);
            if let Some((wh, ap)) = h.wr {
                let r = if ap { Rule::tWRAPDE } else { Rule::tWRPDE };
                let l = self.lim(r);
                self.gap(r, Some(wh), hc, l, name, None);
            }
        } else {
            // self refresh entry: all banks of both pseudo channels precharged with tRP satisfied; reads completed (tRDSRE)
            let l = self.lim(Rule::tRDSRE);
            self.gap(Rule::tRDSRE, h.rd, hc, l, name, None);
            let l = self.lim(Rule::tMOD);
            self.gap(Rule::tMOD, h.mrs, hc, l, name, None);
            self.settle_to(hc);
            for pc in 0..2u8 {
                for bi in 0..self.pcs[pc as usize].banks.len() {
                    let b = BankAddr { pc, sid: (bi / 16) as u8, ba: (bi % 16) as u8 };
                    let bk = self.pcs[pc as usize].banks[bi].clone();
                    if bk.state == BankState::Active || bk.ap_hc.is_some() {
                        self.report(Rule::pd_entry, Some(name), Self::bid(b), "SRE with a bank not precharged".into());
                    } else if bk.pre_explicit
                        && let Some(ph) = bk.pre_hc
                    {
                        let l = self.lim(Rule::tRP);
                        self.gap(Rule::tRP, Some(ph), hc, l, name, Self::bid(b));
                    }
                }
            }
        }
        // a read or write in progress (data window not finished) forbids entry
        if self.dp.iter().any(|d| d.busy(self.now)) {
            self.report(Rule::pd_entry, Some(name), None, format!("{name} while a read or write burst is in progress"));
        }
    }

    // ------------------------------------------------------------------------------------------------------ column bus
    fn col_beat(&mut self, t: u64, rising: bool, p: &PinsIn) {
        let c = p.c.val as u16;
        let hc = self.hc;
        if rising {
            if self.col_first.take().is_some() {
                self.report(Rule::cmd_illegal, None, None, "column command not completed on the falling beat".into());
            }
            match decode_col_first(c) {
                Err(Reserved) => {
                    self.report(Rule::cmd_illegal, None, None, format!("column encoding C[7:0] = {c:#04x} is reserved (Table 31 note 4)"));
                }
                Ok(ColKind::Cnop) => {}
                Ok(_) => {
                    self.col_first = Some((c, hc, t, true));
                }
            }
            if self.pde_pending.is_some() && !matches!(decode_col_first(c), Ok(ColKind::Cnop)) {
                self.report(Rule::pd_command, None, None, "PDE/SRE requires a CNOP on the column bus".into());
            }
        } else if let Some((first, h0, t0, _)) = self.col_first.take() {
            match decode_col(first, c) {
                Ok(ColCmd::Rd { bank, col, ap }) => self.exec_rd(bank, col, ap, h0, t0),
                Ok(ColCmd::Wr { bank, col, ap }) => self.exec_wr(bank, col, ap, h0, t0),
                Ok(ColCmd::Mrs { ma, op }) => self.exec_mrs(ma, op, h0, t0),
                _ => {}
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------ row commands
    fn exec_act(&mut self, b: BankAddr, row: u32, hc: u64, t: u64) {
        let name = "ACT";
        let bid = Self::bid(b);
        let (pc, bi, g) = (b.pc as usize, b.index(), b.group());
        if (b.sid as u32) >= self.cfg.n_sid() || row >= self.cfg.rows() || (self.cfg.rows() > 16384 && (row >> 13) & 3 == 3) {
            self.report(Rule::addr_range, Some(name), bid, format!("SID {} row {row} outside the {} Gb channel (rows {})", b.sid, self.cfg.ch_gb(), self.cfg.rows()));
            return;
        }
        self.settle_to(hc);
        let bk = self.pcs[pc].banks[bi].clone();
        if bk.state == BankState::Active {
            self.report(Rule::state, Some(name), bid, format!("ACT to a bank with row {} open", bk.row));
        } else {
            if bk.pre_explicit
                && let Some(ph) = bk.pre_hc
            {
                let l = self.lim(Rule::tRP);
                self.gap(Rule::tRP, Some(ph), hc, l, name, bid);
            }
            if let Some(d) = bk.dal_hc
                && hc < d
            {
                self.report(Rule::tDAL, Some(name), bid, format!("ACT {} half cycles before the auto precharge completes (earliest hc {d})", d - hc));
            }
        }
        let l = self.lim(Rule::tRC);
        self.gap(Rule::tRC, bk.act_hc, hc, l, name, bid);
        if let Some(rp) = bk.refpb_hc {
            let l = self.lim(Rule::tRFCpb);
            self.gap(Rule::tRFCpb, Some(rp), hc, l, name, bid);
        }
        let (refab, last_pb, last_g, last_any, faw0) = {
            let p = &self.pcs[pc];
            (p.refab_hc, p.refpb_last, p.last_act_group[g], p.last_act_any, if p.faw.len() >= 4 { p.faw.front().copied() } else { None })
        };
        let l = self.lim(Rule::tRFCab);
        self.gap(Rule::tRFCab, refab, hc, l, name, bid);
        if let Some((h, bi2)) = last_pb
            && bi2 != bi
        {
            let l = self.lim(Rule::tRREFD);
            self.gap(Rule::tRREFD, Some(h), hc, l, name, bid);
        }
        let l = self.lim(Rule::tRRDL);
        self.gap(Rule::tRRDL, last_g, hc, l, name, bid);
        if let Some((h, g2)) = last_any
            && g2 != g
        {
            let l = self.lim(Rule::tRRDS);
            self.gap(Rule::tRRDS, Some(h), hc, l, name, bid);
        }
        let l = self.lim(Rule::tFAW);
        self.gap(Rule::tFAW, faw0, hc, l, name, bid);
        if self.rfm_active() {
            let lv = self.rfm_level();
            if bk.raa >= lv.raammt {
                self.report(Rule::rfm_raammt, Some(name), bid, format!("ACT with RAA count {} at RAAMMT {}", bk.raa, lv.raammt));
            }
        }
        let p = &mut self.pcs[pc];
        p.last_act_group[g] = Some(hc);
        p.last_act_any = Some((hc, g));
        p.faw.push_back(hc);
        while p.faw.len() > 4 {
            p.faw.pop_front();
        }
        let k = &mut p.banks[bi];
        k.state = BankState::Active;
        k.row = row;
        k.act_hc = Some(hc);
        k.act_t = t;
        k.ap_hc = None;
        k.dal_hc = None;
        k.rd_hc = None;
        k.wr_hc = None;
        if self.cfg.opts.rfm_required || self.cfg.opts.arfm {
            k.raa += 1;
        }
        self.hist.act = Some(hc);
        let _ = t;
    }

    fn close_bank_checks(&mut self, b: BankAddr, hc: u64, name: &'static str) {
        let bid = Self::bid(b);
        let bk = self.pcs[b.pc as usize].banks[b.index()].clone();
        if bk.state == BankState::Active {
            let l = self.lim(Rule::tRAS);
            self.gap(Rule::tRAS, bk.act_hc, hc, l, name, bid);
            let l = self.lim(Rule::tRTP);
            self.gap(Rule::tRTP, bk.rd_hc, hc, l, name, bid);
            let l = self.lim(Rule::tWR);
            self.gap(Rule::tWR, bk.wr_hc, hc, l, name, bid);
            if bk.act_hc.is_some() {
                let max = self.lit("tras_max_ps", 9 * self.cfg.trefi_ps() * self.rate_q / 4);
                let el = self.now.saturating_sub(bk.act_t);
                if el > max {
                    self.report(Rule::tRAS_max, Some(name), bid, format!("row open {el} ps, maximum {max} ps"));
                }
            }
        }
    }

    fn exec_pre(&mut self, bank: Option<BankAddr>, pc: u8, hc: u64) {
        let name = if bank.is_some() { "PREpb" } else { "PREab" };
        self.settle_to(hc);
        if let Some(b) = bank
            && (b.sid as u32) >= self.cfg.n_sid()
        {
            self.report(Rule::addr_range, Some(name), Self::bid(b), format!("SID {} outside the stack", b.sid));
            return;
        }
        let l = self.lim(Rule::tPPD);
        let last = self.pcs[pc as usize].last_pre_hc;
        self.gap(Rule::tPPD, last, hc, l, name, None);
        let targets: Vec<usize> = match bank {
            Some(b) => vec![b.index()],
            None => (0..self.pcs[pc as usize].banks.len()).collect(),
        };
        for bi in targets {
            let b = BankAddr { pc, sid: (bi / 16) as u8, ba: (bi % 16) as u8 };
            self.close_bank_checks(b, hc, name);
            let k = &mut self.pcs[pc as usize].banks[bi];
            if k.state == BankState::Active || bank.is_some() {
                k.state = BankState::Idle;
                k.pre_hc = Some(hc);
                k.pre_explicit = true;
                k.ap_hc = None;
                k.dal_hc = None;
            }
        }
        self.pcs[pc as usize].last_pre_hc = Some(hc);
        self.hist.pre = Some((hc, self.ck_level == Some(true)));
    }

    /// Common refresh-type checks of a bank (REFpb/RFMpb): idle, tRP, tRC.
    fn refresh_bank_idle(&mut self, b: BankAddr, hc: u64, name: &'static str) {
        let bid = Self::bid(b);
        let bk = self.pcs[b.pc as usize].banks[b.index()].clone();
        if bk.state == BankState::Active || bk.ap_hc.is_some() {
            self.report(Rule::state, Some(name), bid, "refresh of a bank that is not precharged".into());
        } else if bk.pre_explicit
            && let Some(ph) = bk.pre_hc
        {
            let l = self.lim(Rule::tRP);
            self.gap(Rule::tRP, Some(ph), hc, l, name, bid);
        }
        let l = self.lim(Rule::tRC);
        self.gap(Rule::tRC, bk.act_hc, hc, l, name, bid);
        if let Some(d) = bk.dal_hc
            && hc < d
        {
            self.report(Rule::tDAL, Some(name), bid, "refresh before the auto precharge completes".into());
        }
    }

    fn exec_refpb(&mut self, b: BankAddr, hc: u64, t: u64, rfm: bool) {
        let name = if rfm { "RFMpb" } else { "REFpb" };
        let bid = Self::bid(b);
        let (pc, bi, g, sid) = (b.pc as usize, b.index(), b.group(), b.sid as usize);
        if sid >= self.cfg.n_sid() as usize {
            self.report(Rule::addr_range, Some(name), bid, format!("SID {sid} outside the stack"));
            return;
        }
        self.settle_to(hc);
        self.refresh_bank_idle(b, hc, name);
        let (refab, last_pb, last_g, last_any, faw0, complete) = {
            let p = &self.pcs[pc];
            (p.refab_hc, p.refpb_last, p.last_act_group[g], p.last_act_any, if p.faw.len() >= 4 { p.faw.front().copied() } else { None }, p.refpb_complete_hc[sid])
        };
        let l = self.lim(Rule::tRFCab);
        self.gap(Rule::tRFCab, refab, hc, l, name, bid);
        let own = self.pcs[pc].banks[bi].refpb_hc;
        let l = self.lim(Rule::tRFCpb);
        self.gap(Rule::tRFCpb, own, hc, l, name, bid);
        if let Some((h, bi2)) = last_pb
            && bi2 != bi
        {
            let l = self.lim(Rule::tRREFD);
            self.gap(Rule::tRREFD, Some(h), hc, l, name, bid);
        }
        // no REFpb / RFM within tRFCpb after the last REFpb of a set
        let l = self.lim(Rule::tRFCpb);
        self.gap(Rule::tRFCpb, complete, hc, l, name, bid);
        let l = self.lim(Rule::tRRDL);
        self.gap(Rule::tRRDL, last_g, hc, l, name, bid);
        if let Some((h, g2)) = last_any
            && g2 != g
        {
            let l = self.lim(Rule::tRRDS);
            self.gap(Rule::tRRDS, Some(h), hc, l, name, bid);
        }
        let l = self.lim(Rule::tFAW);
        self.gap(Rule::tFAW, faw0, hc, l, name, bid);
        if !rfm {
            let bit = 1u16 << b.ba;
            if self.pcs[pc].refpb_done[sid] & bit != 0 {
                self.report(Rule::refpb_order, Some(name), bid, format!("bank {} refreshed again before all banks of SID {sid} were refreshed", b.ba));
            }
        }
        let dec = if rfm { self.rfm_level().raaimt } else { self.rfm_level().decrement_per_ref() };
        let p = &mut self.pcs[pc];
        p.last_act_group[g] = Some(hc);
        p.last_act_any = Some((hc, g));
        p.faw.push_back(hc);
        while p.faw.len() > 4 {
            p.faw.pop_front();
        }
        p.refpb_last = Some((hc, bi));
        let k = &mut p.banks[bi];
        k.refpb_hc = Some(hc);
        k.raa = k.raa.saturating_sub(dec);
        if !rfm {
            k.last_ref_t = t;
            p.refpb_regime = true;
            p.refpb_done[sid] |= 1 << b.ba;
            if p.refpb_done[sid] == 0xffff {
                p.refpb_done[sid] = 0;
                p.refpb_complete_hc[sid] = Some(hc);
            }
            self.hist.refpb = Some(hc);
        } else {
            self.hist.refpb = Some(hc);
        }
    }

    fn exec_refab(&mut self, pc: u8, hc: u64, t: u64, rfm: bool) {
        let name = if rfm { "RFMab" } else { "REFab" };
        self.settle_to(hc);
        let pcn = pc as usize;
        for bi in 0..self.pcs[pcn].banks.len() {
            let b = BankAddr { pc, sid: (bi / 16) as u8, ba: (bi % 16) as u8 };
            self.refresh_bank_idle(b, hc, name);
            let rp = self.pcs[pcn].banks[bi].refpb_hc;
            let l = self.lim(Rule::tRFCpb);
            self.gap(Rule::tRFCpb, rp, hc, l, name, Self::bid(b));
        }
        let refab = self.pcs[pcn].refab_hc;
        let l = self.lim(Rule::tRFCab);
        self.gap(Rule::tRFCab, refab, hc, l, name, None);
        let burst_n = self.lit("refi_burst_n", 9);
        let dec = if rfm { self.rfm_level().raaimt } else { self.rfm_level().decrement_per_ref() };
        let rfm_counts = self.cfg.opts.rfm_required || self.cfg.opts.arfm;
        let p = &mut self.pcs[pcn];
        p.refab_hc = Some(hc);
        for k in p.banks.iter_mut() {
            if rfm_counts {
                k.raa = k.raa.saturating_sub(dec);
            }
            if !rfm {
                k.last_ref_t = t;
            }
        }
        if !rfm {
            p.refpb_done.iter_mut().for_each(|m| *m = 0);
            p.refpb_complete_hc.iter_mut().for_each(|m| *m = None);
            p.refpb_regime = false;
            p.refab_t.push_back(t);
            let win = self.cfg.trefi_ps() * self.rate_q / 4;
            while p.refab_t.front().is_some_and(|f| t - *f > win) {
                p.refab_t.pop_front();
            }
            if p.refab_t.len() as u64 > burst_n {
                let n = p.refab_t.len();
                self.report(Rule::tREFI_burst, Some(name), None, format!("{n} REFab commands within tREFI"));
            }
            self.hist.refab = Some(hc);
            if self.mr.ecsref() {
                self.ecs_step(pc);
            }
        } else {
            self.hist.refab = Some(hc);
        }
    }

    // ------------------------------------------------------------------------------------------------------ refresh bookkeeping
    pub(crate) fn fresh_refresh_epoch(&mut self, t: u64) {
        for pc in self.pcs.iter_mut() {
            pc.ref_epoch_t = t;
            pc.overdue_reported = false;
            for b in pc.banks.iter_mut() {
                b.last_ref_t = t;
            }
        }
    }
    pub(crate) fn shift_refresh_epoch(&mut self, d: u64) {
        for pc in self.pcs.iter_mut() {
            pc.ref_epoch_t += d;
            for b in pc.banks.iter_mut() {
                b.last_ref_t += d;
            }
            for x in pc.refab_t.iter_mut() {
                *x += d;
            }
        }
    }
    /// Maximum interval between refreshes of a bank: 9 x tREFI scaled by the TEMP rate (§6.3.2.5, Table 44).
    pub(crate) fn check_refresh_due(&mut self, t: u64) {
        let max = self.lit("refresh_max_ps", 9 * self.cfg.trefi_ps() * self.rate_q / 4);
        for pc in 0..2usize {
            if self.pcs[pc].overdue_reported {
                continue;
            }
            let oldest = self.pcs[pc].banks.iter().map(|b| b.last_ref_t).min().unwrap_or(t);
            if t.saturating_sub(oldest) > max {
                self.pcs[pc].overdue_reported = true;
                let rule = if self.pcs[pc].refpb_regime { Rule::tREFIpb_max } else { Rule::tREFI_postpone };
                self.report(rule, None, None, format!("PC{pc}: {} ps since the oldest refresh, maximum {max} ps", t - oldest));
            }
        }
    }

    // ------------------------------------------------------------------------------------------------------ MRS
    pub(crate) fn exec_mrs(&mut self, ma: u8, op: u8, hc: u64, t: u64) {
        let name = "MRS";
        self.gate_t(name, Gate::Mrs, hc, t);
        self.settle_to(hc);
        for pc in 0..2usize {
            for bi in 0..self.pcs[pc].banks.len() {
                if self.pcs[pc].banks[bi].state == BankState::Active {
                    let b = BankAddr { pc: pc as u8, sid: (bi / 16) as u8, ba: (bi % 16) as u8 };
                    self.report(Rule::state, Some(name), Self::bid(b), "MRS with a bank open (all banks must be idle)".into());
                    break;
                }
            }
        }
        let l = self.lim(Rule::tRDMRS);
        self.gap(Rule::tRDMRS, self.hist.rd, hc, l, name, None);
        let l = self.lim(Rule::tWRMRS);
        self.gap(Rule::tWRMRS, self.hist.wr.map(|w| w.0), hc, l, name, None);
        let problems = mr::reserved_problems(ma, op, self.cfg.opts.channel);
        for pr in &problems {
            self.report(Rule::mr_reserved, Some(name), None, pr.clone());
        }
        if ma > 15 {
            return;
        }
        let tck = self.cfg.tck_ps as u64;
        let _ = tck;
        let v = self.cfg.vendor.clone();
        let nck = |ps: u64| self.lim_nck(ps);
        match ma {
            3 if (op as u64) < nck(v.twr_ps) => {
                self.report(Rule::mr_wr, Some(name), None, format!("WR = {op} nCK < RU(tWR/tCK) = {}", nck(v.twr_ps)));
            }
            4 if (op as u64) < nck(v.tras_ps) => {
                self.report(Rule::mr_ras, Some(name), None, format!("RAS = {op} nCK < RU(tRAS/tCK) = {}", nck(v.tras_ps)));
            }
            5 if ((op & 0xf) as u64) < v.trtp_nck => {
                self.report(Rule::mr_rtp, Some(name), None, format!("RTP = {} nCK < tRTP = {}", op & 0xf, v.trtp_nck));
            }
            8 if (op >> 4) & 3 != 0 && !self.cfg.opts.arfm => {
                self.report(Rule::rfm_level, Some(name), None, "RFM level A-C selected on a part without ARFM (Table 37 note 1)".into());
            }
            9 if op & 0b100 != 0 && op & 0b10 == 0 => {
                self.report(Rule::mr_combination, Some(name), None, "ECC engine test mode without severity reporting (§6.9.6 step 1)".into());
            }
            _ => {}
        }
        let old = self.mr.clone();
        // MR9 OP7 (ECS error log reset) is self clearing
        let mut val = op;
        if ma == 9 && op & 0x80 != 0 {
            self.ecc.reset_log();
            val &= !0x80;
        }
        let old_v = self.mr.r[ma as usize];
        self.mr.r[ma as usize] = val;
        self.mr.written |= 1 << ma;
        if ma == 7 {
            self.lb_mr7_written();
        }
        if matches!(ma, 8 | 11) {
            self.dcm_mrs(ma, old_v, t);
        }
        if ma == 1 || ma == 2 {
            let wl = self.mr.wl();
            let rl = self.mr.rl();
            if self.mr.written & 0b110 == 0b110 && rl < wl {
                self.report(Rule::mr_latency, Some(name), None, format!("RL {rl} < WL {wl}"));
            }
        }
        if ma == 0 && old.capar() && !self.mr.capar() {
            // parity must stay correct until tMOD after the disabling MRS
            self.parity_until_hc = Some(hc + self.lim(Rule::tMOD));
        }
        if ma == 8 && !old.wdqs2ck() && self.mr.wdqs2ck() {
            for d in self.dp.iter_mut() {
                d.wdqs_div = false;
            }
        }
        self.dbi_reset();
        self.mrs_hc = Some(hc);
        self.hist.mrs = Some(hc);
        self.hist.any_cmd = Some(hc);
        let _ = t;
    }

    pub(crate) fn lim_nck(&self, ps: u64) -> u64 {
        self.lim.nck_up(ps)
    }
}
