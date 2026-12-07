// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command execution: gating by power / initialization state, ACT / PRE / RD / WR / MWR / CAS / MPC and the core timing rules of
//! JESD209-5C §8.2 Tables 340-346 (as primitive parameters), tRTW (Tables 347-349), WCK2CK sync (§7.2, Tables 360-363).

use crate::command::{CasOps, Cmd};
use crate::device::{lim, lit, BankState, ColCmd, Device, Pm, WsNext};
use crate::pins::Bits;
use crate::rules::Rule;
use crate::timing::{bl_n, ru, Org};

const ACT2_WINDOW: u64 = 8;

impl Device {
    pub(crate) fn same_bg(&self, a: u8, b: u8) -> bool {
        self.mode.org == Org::Bg && (a >> 2) == (b >> 2)
    }

    pub(crate) fn bln(&self, bl32: bool, same_bg: bool) -> (u64, u64, u64) {
        bl_n(self.mode.org, self.mode.ckr, bl32, same_bg)
    }

    /// tWCKPST in nCK (RD(tWCKPST / tCK), MR10 OP[3:2]).
    pub(crate) fn wckpst_nck(&self) -> u64 {
        let x2 = self.mr.wck_pst_x2() as u64;
        // x2 / 2 tWCK, tWCK = tCK / ckr
        x2.div_ceil(2 * self.mode.ckr as u64)
    }

    pub(crate) fn execute(&mut self, c: Cmd, t: u64, r1: u8, f1: u8) {
        let cy = self.cycle;
        let name = c.abbr();
        self.tr(|| format!("{cy} {name} {c:?}"));
        // ---- power / initialization gating
        match self.pm {
            Pm::Reset => return,
            Pm::Init => {
                if !matches!(c, Cmd::Nop | Cmd::Mrw1(_) | Cmd::Mrw2(_) | Cmd::Mrr(_) | Cmd::Mpc(_) | Cmd::Cas(_) | Cmd::Wff | Cmd::Rff | Cmd::Rdc) {
                    self.v(Rule::INIT_cmd, Some(name), None, "only NOP, MRW, MRR (and the training commands) are legal before initialization has finished".into());
                    return;
                }
                self.init_cmd(&c, t);
            }
            Pm::PowerDown | Pm::DeepSleep | Pm::SelfRefreshPd => {
                if !matches!(c, Cmd::Nop) {
                    self.v(Rule::PM_state, Some(name), None, format!("{name} while in {:?}", self.pm));
                }
                return;
            }
            Pm::SelfRefresh => {
                if !matches!(c, Cmd::Nop | Cmd::Srx | Cmd::Pde) {
                    self.v(Rule::PM_state, Some(name), None, "only SRX / PDE / NOP are legal in self refresh".into());
                    return;
                }
            }
            Pm::Normal => {}
        }
        if matches!(c, Cmd::Nop) {
            self.check_ws_gap(c, cy);
            return;
        }
        // ---- the MRW pair
        if let Some((_, c1)) = self.mrw1 {
            if !matches!(c, Cmd::Mrw2(_)) {
                self.v(Rule::MRW_seq, Some(name), None, "MRW-1 must be followed by MRW-2 consecutively".into());
                self.mrw1 = None;
            } else if cy != c1 + 1 {
                self.v(Rule::MRW_seq, Some(name), None, "MRW-2 not in the cycle after MRW-1".into());
            }
        } else if matches!(c, Cmd::Mrw2(_)) {
            self.v(Rule::MRW_seq, Some(name), None, "MRW-2 without a preceding MRW-1".into());
            return;
        }
        // ---- WCK2CK leveling: only DES and the exit MRW
        if self.mr.leveling() && !matches!(c, Cmd::Mrw1(_) | Cmd::Mrw2(_)) {
            self.v(Rule::WL_mode, Some(name), None, "only DES and the exit MRW are legal during WCK2CK leveling".into());
            return;
        }
        // ---- WS_next: CAS(WS_WR / WS_RD) must be followed immediately by the matching command
        if let Some(w) = self.ws_next.take() {
            let ok = cy == w.cy + 1
                && if w.wr { matches!(c, Cmd::Wr { .. } | Cmd::Mwr { .. } | Cmd::Wff) } else { matches!(c, Cmd::Rd { .. } | Cmd::Mrr(_) | Cmd::Rff | Cmd::Rdc) };
            if !ok {
                self.v(Rule::WS_next, Some(name), None, format!("CAS(WS_{}) at cycle {} must be followed by a {} command in the next cycle", if w.wr { "WR" } else { "RD" }, w.cy, if w.wr { "write" } else { "read" }));
            }
        }
        // ---- ACT-1 .. ACT-2 sequence
        if let Some((bank, _, c1)) = self.pend_act {
            let allowed = matches!(c, Cmd::Act2 { .. } | Cmd::Cas(_) | Cmd::Wr { .. } | Cmd::Mwr { .. } | Cmd::Rd { .. })
                || matches!(c, Cmd::Pre { bank: Some(b) } if b != bank);
            if !allowed {
                self.v(Rule::ACT_seq, Some(name), Some(bank as u32), "only CAS / WR / MWR / RD / PRE to another bank may sit between ACT-1 and ACT-2".into());
                self.cancel_act();
            } else if cy > c1 + lit("ACT2_WINDOW", ACT2_WINDOW) {
                self.v(Rule::ACT_seq, Some(name), Some(bank as u32), format!("ACT-2 {} nCK after ACT-1, window is {ACT2_WINDOW}", cy - c1));
                self.cancel_act();
            }
        }
        // ---- commands busy windows
        self.common_gates(&c, name);
        self.prev_cmd_cy = self.last_cmd_cy;
        self.last_cmd_cy = Some(cy);
        self.prev_cmd = self.last_cmd;
        self.last_cmd = Some((c, cy));
        self.wcksus_next(&c, cy, name);
        match c {
            Cmd::Des | Cmd::Nop => {}
            Cmd::Pde => {}
            Cmd::Act1 { bank, row_hi } => self.act1(bank, row_hi as u32, name),
            Cmd::Act2 { row_lo } => self.act2(row_lo as u32, name),
            Cmd::Pre { bank } => self.pre(bank, name),
            Cmd::Ref { bank } => self.refresh(bank, false, name),
            Cmd::Rfm { bank, .. } => self.refresh(bank, true, name),
            Cmd::Drfm { bank } => self.drfm(bank, name),
            Cmd::Mwr { bank, c, ap } => self.col(bank, c, ap, false, true, true, name),
            Cmd::Wr { bank, c, ap, bl32 } => self.col(bank, c, ap, bl32, true, false, name),
            Cmd::Rd { bank, c, ap, bl32, b4 } => {
                let c2 = if b4 { c | 0x40 } else { c };
                self.col(bank, c2, ap, bl32, false, false, name)
            }
            Cmd::Cas(o) => self.cas(o, name),
            Cmd::Mpc(op) => self.mpc(op, name),
            Cmd::Sre { pd, dsm } => self.sre(pd, dsm, name),
            Cmd::Srx => self.srx(name),
            Cmd::Mrw1(ma) => self.mrw1(ma, name),
            Cmd::Mrw2(op) => self.mrw2(op, r1, f1, name),
            Cmd::Mrr(ma) => self.mrr(ma, name),
            Cmd::Wff => self.wff(name),
            Cmd::Rff => self.rff(name),
            Cmd::Rdc => self.rdc(name),
        }
        if matches!(c, Cmd::Pde) {
            // PDE needs CS low at the next rising edge (R2): resolved there
            self.pde_wait = Some(cy);
            self.pde_checks(name);
        }
    }

    fn check_ws_gap(&mut self, _c: Cmd, cy: u64) {
        if let Some(w) = self.ws_next {
            if cy > w.cy {
                self.v(Rule::WS_next, Some("NOP"), None, "a NOP / DES cycle sits between CAS(WS_*) and its command".into());
                self.ws_next = None;
            }
        }
    }

    /// DES cycles also break a CAS(WS_WR / WS_RD) pairing.
    pub(crate) fn des_cycle(&mut self) {
        let cy = self.cycle;
        if let Some(w) = self.ws_next {
            if cy > w.cy {
                self.v(Rule::WS_next, Some("DES"), None, "a DES cycle sits between CAS(WS_*) and its command".into());
                self.ws_next = None;
            }
        }
        if let Some((bank, _, c1)) = self.pend_act {
            if cy > c1 + ACT2_WINDOW {
                self.v(Rule::ACT_seq, Some("DES"), Some(bank as u32), "ACT-2 did not follow ACT-1 within 8 clocks".into());
                self.cancel_act();
            }
        }
    }

    fn cancel_act(&mut self) {
        if let Some((b, _, _)) = self.pend_act.take() {
            self.banks[b as usize].st = BankState::Idle;
        }
    }

    /// Gates every command shares: tFC, tMRW / tMRD, tMRR, tZQLAT, tZQRESET, tXSR, tXP, REFab / RFMab busy.
    fn common_gates(&mut self, c: &Cmd, name: &'static str) {
        let cy = self.cycle;
        if cy < self.fsp_busy_until {
            self.v(Rule::tFC, Some(name), None, format!("{name} {} nCK before the FSP switch finished", self.fsp_busy_until - cy));
        }
        if let Some(m) = self.mrw_done_cy.filter(|_| !matches!(c, Cmd::Mrw2(_))) {
            let (rule, base) = if matches!(c, Cmd::Mrw1(_)) { (Rule::tMRD, self.nck("tMRD")) } else { (Rule::tMRW, self.nck("tMRW")) };
            if cy.saturating_sub(m) < lim(rule, base) {
                self.v(rule, Some(name), None, format!("{name} {} nCK after MRW-2, need {}", cy - m, lim(rule, base)));
            }
        }
        if let Some(m) = self.mrr_cy {
            let need = self.nck("tMRR");
            if cy.saturating_sub(m) < lim(Rule::tMRR, need) && !matches!(c, Cmd::Mrr(_)) {
                self.v(Rule::tMRR, Some(name), None, format!("{name} {} nCK after MRR, need {need}", cy - m));
            }
        }
        if let Some(l) = self.zq_latch_done {
            let need = self.nck("tZQLAT");
            if cy.saturating_sub(l) < lim(Rule::tZQLAT, need) {
                self.v(Rule::tZQLAT, Some(name), None, format!("{name} {} nCK after ZQ latch, need {need}", cy - l));
            }
        }
        if let Some(l) = self.zq_reset_cy {
            let need = self.nck("tZQRESET");
            if cy.saturating_sub(l) < lim(Rule::tZQRESET, need) {
                self.v(Rule::tZQRESET, Some(name), None, format!("{name} {} nCK after ZQ reset, need {need}", cy - l));
            }
        }
        if let Some(x) = self.cbt_exit_cy {
            let need = self.nck("tXCBT");
            if cy.saturating_sub(x) < lim(Rule::tXCBT, need) {
                self.v(Rule::tXCBT, Some(name), None, format!("{name} {} nCK after the CBT exit MRW, need {need}", cy - x));
            }
        }
        if let Some(x) = self.sr_exit_cy {
            let need = self.nck("tXSR");
            let early_ok = matches!(c, Cmd::Mrr(_) | Cmd::Mrw1(_) | Cmd::Mrw2(_) | Cmd::Rff | Cmd::Wff | Cmd::Rdc | Cmd::Mpc(_) | Cmd::Cas(_) | Cmd::Srx);
            if cy.saturating_sub(x) < lim(Rule::tXSR, need) && !early_ok {
                self.v(Rule::tXSR, Some(name), None, format!("{name} {} nCK after SRX, need {need}", cy - x));
            }
        }
        if let Some(xt) = self.pd_exit_t {
            let need_ps = lim(Rule::tXP, self.nck("tXP")) * self.tck_meas;
            let at = self.t_rise.unwrap_or(self.now);
            if at < xt + need_ps {
                self.v(Rule::tXP, Some(name), None, format!("{name} {} ps after power-down exit, need {need_ps} ps", at - xt));
            }
            if matches!(c, Cmd::Mrr(_) | Cmd::Rdc) {
                let need2 = self.nck("tMRRI") * self.tck_meas;
                if at < xt + need_ps + need2 {
                    self.v(Rule::tMRRI, Some(name), None, format!("{name} {} ps after power-down exit, need tXP + tMRRI = {} ps", at - xt, need_ps + need2));
                }
            }
        }
        if self.all_busy_until > cy && matches!(c, Cmd::Act1 { .. } | Cmd::Ref { .. } | Cmd::Rfm { .. } | Cmd::Drfm { .. } | Cmd::Pre { .. } | Cmd::Rd { .. } | Cmd::Wr { .. } | Cmd::Mwr { .. } | Cmd::Act2 { .. }) {
            let r = self.all_busy_rule;
            // PRE of idle banks during a refresh is legal; every command that would use a bank is not
            if !matches!(c, Cmd::Pre { .. }) {
                self.v(r, Some(name), None, format!("{name} {} nCK before the all-bank refresh finished", self.all_busy_until - cy));
            }
        }
    }

    // ------------------------------------------------------------------ ACT / PRE
    fn act1(&mut self, bank: u8, row_hi: u32, name: &'static str) {
        let cy = self.cycle;
        self.settle_banks();
        let bk = self.banks[bank as usize];
        let b = Some(bank as u32);
        if bk.st != BankState::Idle {
            self.v(Rule::STATE, Some(name), b, format!("ACT-1 to bank {bank} which is {:?}", bk.st));
            return;
        }
        if self.pend_act.is_some() {
            self.v(Rule::ACT_seq, Some(name), b, "ACT-1 while an ACT-2 is pending".into());
            self.cancel_act();
        }
        if let Some(p) = bk.pre_cy {
            let (rule, need) = if bk.pre_ab { (Rule::tRPab, self.nck("tRPab")) } else { (Rule::tRPpb, self.nck("tRPpb")) };
            let ok = cy >= p && self.chk(rule, Some(p), need, name, b, "ACT-1 after precharge");
            if cy < p {
                self.v(rule, Some(name), b, "ACT-1 before the auto-precharge point".into());
            }
            let _ = ok;
        }
        if bk.busy_until > cy {
            self.v(bk.busy_rule, Some(name), b, format!("ACT-1 {} nCK before the per-bank refresh of this bank finished", bk.busy_until - cy));
        }
        if let Some((c0, ob)) = self.last_act1 {
            if ob != bank {
                let need = self.nck("tRRD");
                self.chk(Rule::tRRD, Some(c0), need, name, b, "ACT-1 to ACT-1 of another bank");
            }
        }
        // tFAW: the fifth activate / per-bank refresh inside the window
        if self.act_hist.len() >= 4 {
            let need = self.nck("tFAW");
            let first = self.act_hist[self.act_hist.len() - 4];
            self.chk(Rule::tFAW, Some(first), need, name, b, "fifth activate in the tFAW window");
        }
        // tpbR2act
        if let Some((rc, rb)) = self.pbr_last {
            if rb != (bank & 7) {
                let need = self.nck("tpbR2act");
                self.chk(Rule::tpbR2act, Some(rc), need, name, b, "ACT-1 after a per-bank refresh of another bank");
            }
        }
        // RAA
        if let Some((imt, mult)) = self.cfg.options.rfm {
            let mmt = lit("RAAMMT", (imt * (2 + 2 * mult)) as u64) as u32;
            if bk.raa >= mmt {
                self.v(Rule::RFM_RAAMMT, Some(name), b, format!("RAA counter {} reached RAAMMT = {mmt} without an RFM", bk.raa));
            }
        }
        let bk = &mut self.banks[bank as usize];
        bk.st = BankState::Activating;
        bk.act1 = cy;
        bk.act1_t = self.t_rise.unwrap_or(self.now);
        bk.row = row_hi << 11;
        bk.ap = None;
        bk.last_rd = None;
        bk.last_wr = None;
        bk.ras_max_reported = false;
        bk.raa += 1;
        self.pend_act = Some((bank, row_hi, cy));
        self.last_act1 = Some((cy, bank));
        self.act_hist.push_back(cy);
        if self.act_hist.len() > 8 {
            self.act_hist.pop_front();
        }
    }

    fn act2(&mut self, row_lo: u32, name: &'static str) {
        let cy = self.cycle;
        let Some((bank, row_hi, _)) = self.pend_act.take() else {
            self.v(Rule::ACT_seq, Some(name), None, "ACT-2 without an ACT-1".into());
            return;
        };
        let bk = &mut self.banks[bank as usize];
        bk.st = BankState::Active;
        bk.act2 = cy;
        bk.row = (row_hi << 11) | row_lo;
    }

    /// Apply auto-precharge points that have passed.
    pub(crate) fn settle_banks(&mut self) {
        let cy = self.cycle;
        for b in self.banks.iter_mut() {
            if let (BankState::Active, Some(p)) = (b.st, b.ap) {
                if cy >= p {
                    b.st = BankState::Idle;
                    b.pre_cy = Some(p);
                    b.pre_ab = false;
                    b.ap = None;
                }
            }
        }
    }

    fn pre(&mut self, bank: Option<u8>, name: &'static str) {
        let cy = self.cycle;
        self.settle_banks();
        let b = bank.map(|x| x as u32);
        let need = self.nck("tPPD");
        let last = self.last_pre;
        self.chk(Rule::tPPD, last, need, name, b, "PRE to PRE");
        let list: Vec<u8> = match bank {
            Some(x) => vec![x],
            None => (0..self.mode.org.banks() as u8).collect(),
        };
        for x in list {
            let bk = self.banks[x as usize];
            let bb = Some(x as u32);
            if bk.st == BankState::Activating {
                self.v(Rule::STATE, Some(name), bb, "PRE to a bank whose ACT-2 is pending".into());
                continue;
            }
            if bk.st == BankState::Active {
                let tras = self.nck("tRAS");
                self.chk(Rule::tRAS, Some(bk.act1), tras, name, bb, "ACT-1 to PRE");
                if let Some((rc, blmin)) = bk.last_rd {
                    let need = blmin + self.lat.nrbtp_ck(&self.tm);
                    self.chk(Rule::tRBTP, Some(rc), need, name, bb, "RD to PRE");
                }
                if let Some((wc, wl, blmin)) = bk.last_wr {
                    let need = wl + blmin + 1 + self.nck("tWR");
                    self.chk(Rule::tWR, Some(wc), need, name, bb, "WR to PRE");
                }
                let tmax = self.tras_max_nck();
                if cy.saturating_sub(bk.act1) > tmax && !bk.ras_max_reported {
                    self.v(Rule::tRAS_max, Some(name), bb, format!("row open for {} nCK, tRAS(max) = {tmax}", cy - bk.act1));
                }
            }
            let bk = &mut self.banks[x as usize];
            if bk.st == BankState::Active || bk.st == BankState::Idle {
                bk.st = BankState::Idle;
                bk.pre_cy = Some(cy);
                bk.pre_ab = bank.is_none();
                bk.ap = None;
            }
        }
        self.last_pre = Some(cy);
    }

    /// tRAS(max) in nCK of the current clock: min(9 x tREFI, 70.2 us).
    pub fn tras_max_nck(&self) -> u64 {
        lit("tRAS_max", self.tras_max_pristine())
    }

    /// The unmutated tRAS(max) (the test oracle).
    pub fn tras_max_pristine(&self) -> u64 {
        let ps = 9 * self.tm_ps("tREFI").min(70_200_000 / 9);
        let ps = ps.min(70_200_000);
        ru(ps as i64, self.tck_meas)
    }

    // ------------------------------------------------------------------ RD / WR / MWR
    #[allow(clippy::too_many_arguments)]
    fn col(&mut self, bank: u8, c: u8, ap: bool, bl32: bool, is_wr: bool, is_mwr: bool, name: &'static str) {
        let cy = self.cycle;
        self.settle_banks();
        let b = Some(bank as u32);
        let bk = self.banks[bank as usize];
        // the DC / write X operands of the CAS before this command (Tables 309 / 311): they apply to a plain write only
        let mut pend = self.pending_dc.take();
        if pend.is_some() && (!is_wr || is_mwr) {
            self.v(Rule::DC_seq, Some(name), b, format!("{name} follows a CAS with write data copy / write X operands (they apply to the following WRITE)"));
            pend = None;
        }
        let wx = pend.filter(|p| p.1).map(|p| (p.2, p.3));
        // combination / latency band check once per mode
        self.mode_data_check(name);
        if bk.st != BankState::Active {
            self.v(Rule::STATE, Some(name), b, format!("{name} to bank {bank} which is {:?}", bk.st));
            return;
        }
        if bk.ap.is_some() {
            self.v(Rule::STATE, Some(name), b, "column command to a bank that is auto-precharging".into());
            return;
        }
        // write X needs no WCK2CK synchronization and no data (§7.7.3)
        if wx.is_none() && !self.sync_ok_dir(name, !is_wr) {
            return;
        }
        let trcd = self.nck(if is_wr && !is_mwr { "tRCD_WR" } else { "tRCD" });
        let trcd_rule = if is_wr && !is_mwr { Rule::tRCD_WR } else { Rule::tRCD };
        self.chk(trcd_rule, Some(bk.act2), trcd, name, b, "ACT-2 to column command");
        // ---- column spacing
        let org = self.mode.org;
        let wecc = self.mode.wecc as u64;
        if !is_wr {
            if let Some(p) = self.last_rd {
                let (n, _, _) = self.bln(p.bl32, self.same_bg(p.bank, bank));
                self.chk(Rule::tCCD, Some(p.cy), n, name, b, "RD to RD");
            }
            if let Some(p) = self.last_wr {
                let sg = self.same_bg(p.bank, bank);
                let (n, nmin, nmax) = self.bln(p.bl32, sg);
                let (rule, tw, bl) = match org {
                    Org::Bg if sg => (Rule::tWTR_L, self.nck("tWTR_L"), nmax),
                    Org::Bg => (Rule::tWTR_S, self.nck("tWTR_S"), nmin),
                    _ => (Rule::tWTR, self.nck("tWTR"), n),
                };
                let need = self.lat.wl as u64 + bl + tw;
                self.chk(rule, Some(p.cy), need, name, b, "WR to RD");
            }
        } else {
            if let Some(p) = self.last_rd {
                let sg = self.same_bg(p.bank, bank);
                let (n, nmin, nmax) = self.bln(p.bl32, sg);
                let bl = match org {
                    Org::Bg if sg => nmax,
                    Org::Bg => nmin,
                    _ => n,
                };
                let need = (self.lat.rl as u64 + bl + self.nck(if self.mr.wck_fm_hf() { "tWCK2DQO_HF" } else { "tWCK2DQO_LF" }) + wecc).saturating_sub(self.lat.wl as u64);
                self.chk(Rule::tRTW, Some(p.cy), need, name, b, "RD to WR");
            }
            if let Some(p) = self.last_wr {
                let sg = self.same_bg(p.bank, bank);
                let (n, _, nmax) = self.bln(p.bl32, sg);
                if is_mwr || p.mwr {
                    let same_bank = p.bank == bank;
                    let need = if same_bank {
                        if p.bl32 && !p.mwr { (5 * nmax).div_ceil(2) } else { 4 * nmax }
                    } else if sg {
                        nmax
                    } else {
                        n
                    };
                    self.chk(Rule::tCCDMW, Some(p.cy), need, name, b, "MWR spacing");
                } else {
                    self.chk(Rule::tCCD, Some(p.cy), n, name, b, "WR to WR");
                }
            }
        }
        // ---- data burst (the 8-bank architecture has BL32 only: RD / WR are the 32-beat commands there, Table 339)
        let bl32 = bl32 || org == Org::B8;
        let wl = self.lat.wl as u64;
        let rl = self.lat.rl as u64;
        let (_, blmin, blmax) = self.bln(bl32, true);
        let t0 = self.t_rise.unwrap_or(self.now);
        let tck = self.tck_meas;
        let col = ColCmd { cy, bank, mwr: is_mwr, bl32 };
        let blk = self.block_of(c, bl32);
        let row = bk.row;
        if is_wr {
            self.last_wr = Some(col);
            self.banks[bank as usize].last_wr = Some((cy, wl, blmin));
            if let Some((sa, sb)) = wx {
                // write X: the die writes the constant itself, with the timing of a write, without DQ / WCK activity and without changing the WCK2CK state
                let lm = self.lane_mask();
                let n = if bl32 { 32 } else { 16 };
                for u in 0..n {
                    let mut v = 0u32;
                    for l in 0..self.lanes() {
                        if if l == 0 { sa } else { sb } {
                            v |= 0xff << (8 * l);
                        }
                    }
                    self.mem.write(bank, row, blk + (u / 16) as u32, u % 16, Bits::known(v), lm);
                }
                self.st_copy[1] += 1;
            } else {
                self.start_write(t0 + wl * tck, bank, row, blk, is_mwr, bl32);
                if let Some((dc, _, _, _)) = pend {
                    if let Some(w) = self.wr.last_mut() {
                        w.dc = dc;
                    }
                }
                self.odt_on_write(t0, bl32);
                self.sync_until = Some(cy + wl + blmax + lit("wckpst", self.wckpst_nck()));
                self.sync_wr = true;
            }
        } else {
            self.last_rd = Some(col);
            self.banks[bank as usize].last_rd = Some((cy, blmin));
            let start = self.read_start(c, bl32);
            self.start_read(t0 + rl * tck, bank, row, blk, bl32, start);
            self.odt_on_read(t0, bl32);
            self.sync_until = Some(cy + rl + blmax + lit("wckpst", self.wckpst_nck()));
            self.sync_wr = false;
        }
        if ap {
            let tras = self.nck("tRAS");
            let mut pt = bk.act1 + tras;
            if is_wr {
                pt = pt.max(cy + wl + blmin + 1 + self.nck("tWR"));
            } else {
                pt = pt.max(cy + blmin + self.lat.nrbtp_ck(&self.tm));
            }
            self.banks[bank as usize].ap = Some(pt);
        }
    }

    /// WR / RD column number to a BL16 block index (C0 is not part of a BL32 address).
    pub(crate) fn block_of(&self, c: u8, bl32: bool) -> u32 {
        let c = (c & 0x3f) as u32;
        match (self.mode.org, bl32) {
            (Org::B8, _) => c << 1,
            (_, true) => c & !1,
            (_, false) => c,
        }
    }

    /// Burst start position: for RD the CAS(B3) bit rotates the burst by a half (BL16) / by the quarter selected by B3 (BL32), defined here.
    fn read_start(&mut self, c: u8, bl32: bool) -> u32 {
        let b3 = std::mem::take(&mut self.pending_b3);
        let b4 = c & 0x40 != 0;
        if bl32 || self.mode.org == Org::B8 {
            ((b4 as u32) << 1 | b3 as u32) * 8
        } else if b3 {
            8
        } else {
            0
        }
    }

    // ------------------------------------------------------------------ sync
    pub(crate) fn sync_ok(&mut self, name: &'static str) -> bool {
        self.sync_ok_dir(name, false)
    }

    /// `rd`: the command is read family (RD, MRR, RFF, RDC); after a write-family command those need a new CAS (Table 211).
    pub(crate) fn sync_ok_dir(&mut self, name: &'static str, rd: bool) -> bool {
        let cy = self.cycle;
        let alive = self.synced && self.sync_until.is_none_or(|u| cy <= u) && !(rd && self.sync_wr && self.sync_until.is_some());
        if !alive {
            self.synced = false;
            self.v(Rule::WS_state, Some(name), None, format!("{name} issued without WCK2CK synchronization (no CAS(WS_*), or the sync-off time of §7.2.2 has passed)"));
            return false;
        }
        true
    }

    fn cas(&mut self, o: CasOps, name: &'static str) {
        let cy = self.cycle;
        let ws = (o.ws_wr, o.ws_rd, o.ws_fs);
        match ws {
            (true, true, true) => {
                // CAS(WS_OFF)
                if let Some(f) = self.cas_fs_cy {
                    let need = 6.max(self.fs_lat());
                    if cy.saturating_sub(f) < lim(Rule::tWCKSTOP, need) && self.synced && self.sync_until.is_none() {
                        self.v(Rule::tWCKSTOP, Some(name), None, "CAS(WS_OFF) too soon after CAS(WS_FS)".into());
                    }
                }
                self.synced = false;
                self.sync_until = None;
                self.wsoff_cy = Some(cy);
            }
            (true, false, true) => self.wcksus_cas(cy, name),
            (false, false, false) => {
                self.pending_b3 = o.wxsb_b3 && !o.wrx;
                if o.dc != 0 || o.wrx {
                    self.dc_cas(o, name);
                }
            }
            _ => {
                // WS_WR / WS_RD / WS_FS start a synchronization
                let alive = self.synced && self.sync_until.is_none_or(|u| cy <= u) && !(o.ws_rd && self.sync_wr && self.sync_until.is_some());
                if alive {
                    self.v(Rule::WS_dup, Some(name), None, "duplicated CAS(WS_*) while WCK2CK synchronization is still valid".into());
                }
                self.synced = true;
                self.sync_until = None;
                if o.ws_wr {
                    // Table 361 note 2: the DC0-3 / WRX operands ride on the CAS(WS_WR)
                    if o.wrx || o.dc != 0 {
                        self.dc_cas(o, name);
                    }
                    self.ws_next = Some(WsNext { cy, wr: true });
                } else if o.ws_rd {
                    self.ws_next = Some(WsNext { cy, wr: false });
                    self.pending_b3 = o.wxsb_b3;
                } else {
                    self.cas_fs_cy = Some(cy);
                }
            }
        }
    }

    /// CAS(WCKSUS) (§7.7.10 Table 336): legal only with the enhanced WCK always on mode supported (MR0 OP[2]) and enabled (MR18 OP[4]); not while a WCK2CK synchronization
    /// is still running or being set up, and not right after the commands Table 370 lists as illegal. The next RD / WR / MWR / MRR / WFF / RFF / RDC wakes the WCK itself.
    fn wcksus_cas(&mut self, cy: u64, name: &'static str) {
        if !(self.cfg.options.wck_always_on_support && self.mr.wck_always_on()) {
            self.v(Rule::WCKSUS_mode, Some(name), None, "CAS(WCKSUS) needs the enhanced WCK always on mode supported (MR0 OP[2]) and enabled (MR18 OP[4])".into());
            return;
        }
        if let Some((pc, _)) = self.prev_cmd {
            let bad = match pc {
                Cmd::Pde | Cmd::Wff | Cmd::Mrw1(_) => true,
                Cmd::Sre { dsm, .. } => dsm,
                Cmd::Cas(o) => !(o.ws_fs && !o.ws_rd),
                _ => false,
            };
            if bad {
                self.v(Rule::WCKSUS_seq, Some(name), None, format!("CAS(WCKSUS) directly after {} (Table 370: illegal)", pc.abbr()));
            }
        }
        if self.synced {
            match (self.sync_until, self.cas_fs_cy) {
                (Some(u), _) => {
                    let need = lim(Rule::WCKSUS_sync, u + 1);
                    if cy < need {
                        self.v(Rule::WCKSUS_sync, Some(name), None, format!("CAS(WCKSUS) at cycle {cy} interrupts the WCK2CK synchronization that lasts until cycle {u} (Table 370: RL / WL + BL/n_max + RD(tWCKPST/tCK) + 1)"));
                    }
                }
                (None, Some(f)) => {
                    let need = lim(Rule::WCKSUS_sync, f + self.fs_lat() + 2);
                    if cy < need {
                        self.v(Rule::WCKSUS_sync, Some(name), None, format!("CAS(WCKSUS) at cycle {cy} after the CAS(WS_FS) of cycle {f} (Table 370: tWCKENL_FS + tWCKPRE_static + 2)"));
                    }
                }
                _ => {}
            }
        }
        self.synced = false;
        self.sync_until = None;
        self.cas_fs_cy = None;
        self.wcksus = Some(cy);
    }

    /// The command after a CAS(WCKSUS) (Table 369, tWCKSUS of Table 337): a data command wakes the WCK2CK state itself (Figure 289), a CAS(WS_WR / WS_RD / WS_FS) would be a
    /// duplicated synchronization (illegal), CAS(WS_OFF) ends the state, SRE drops it.
    fn wcksus_next(&mut self, c: &Cmd, cy: u64, name: &'static str) {
        let Some(s) = self.wcksus else { return };
        let since = cy.saturating_sub(s);
        match c {
            Cmd::Wr { .. } | Cmd::Mwr { .. } | Cmd::Rd { .. } | Cmd::Mrr(_) | Cmd::Wff | Cmd::Rff | Cmd::Rdc => {
                let need = lim(Rule::tWCKSUS, self.nck("tWCKSUS"));
                if since < need {
                    self.v(Rule::tWCKSUS, Some(name), None, format!("{name} {since} nCK after CAS(WCKSUS), tWCKSUS = {need} nCK"));
                }
                self.synced = true;
                self.sync_until = None;
                self.sync_wr = matches!(c, Cmd::Wr { .. } | Cmd::Mwr { .. } | Cmd::Wff);
                self.wcksus = None;
            }
            Cmd::Cas(o) if o.ws_wr || o.ws_rd || o.ws_fs => {
                if o.ws_wr && o.ws_rd && o.ws_fs {
                    self.wcksus = None;
                } else {
                    self.v(Rule::WCKSUS_seq, Some(name), None, "CAS(WS_WR / WS_RD / WS_FS / WCKSUS) after CAS(WCKSUS): a duplicated WCK2CK SYNC initiation is illegal (Table 369 note 2)".into());
                }
            }
            Cmd::Cas(_) => {
                let need = lim(Rule::tWCKSUS, 3);
                if since < need {
                    self.v(Rule::tWCKSUS, Some(name), None, format!("CAS operand command {since} nCK after CAS(WCKSUS), minimum {need} nCK (Table 369)"));
                }
            }
            Cmd::Sre { .. } => self.wcksus = None,
            _ => {}
        }
    }

    /// CAS(DC0-3) write data copy hit flags (Table 309) or CAS(WRX) write X (Table 311): checked against MR21 and kept for the next column command.
    fn dc_cas(&mut self, o: CasOps, name: &'static str) {
        if o.wrx {
            if !self.mr.wx_enable() {
                self.v(Rule::WRX_mode, Some(name), None, "CAS(WRX) while write X is not enabled (MR21 OP[6]) or not supported (OP[2])".into());
                return;
            }
            let wxsb = o.wxsb_b3;
            if (o.wxsa || wxsb) && !self.mr.wx_ones() {
                self.v(Rule::WRX_mode, Some(name), None, "WXSA / WXSB high while MR21 OP[7] = 0 (data to be written is 0 only)".into());
            }
            self.pending_dc = Some((0, true, o.wxsa, wxsb));
        } else {
            if !self.mr.wr_dc_enable() {
                self.v(Rule::WDC_mode, Some(name), None, "CAS(DC0-3) while write data copy is not enabled (MR21 OP[4]) or not supported (OP[0])".into());
                return;
            }
            self.pending_dc = Some((o.dc, false, false, false));
        }
    }

    fn fs_lat(&self) -> u64 {
        let rate = crate::timing::rate_mbps(self.tck_meas, self.mode.ckr);
        let rl_code = self.mr.get(2) & 0xf;
        crate::generated::SYNC_FS
            .iter()
            .find(|r| r.0 == self.mode.ckr && rate >= r.1 && rate <= r.2 && r.3 == rl_code)
            .map(|r| (r.4 + r.5) as u64)
            .unwrap_or(6)
    }

    /// RD / WR need the programmed WL / RL / nWR codes to lie in the data rate band and the combination of Tables 12 / 13 to exist.
    fn mode_data_check(&mut self, name: &'static str) {
        if self.combo_checked {
            return;
        }
        self.combo_checked = true;
        let rate = crate::timing::rate_mbps(self.tck_meas, self.mode.ckr);
        let mut cfg = self.cfg.clone();
        cfg.tck_ps = self.tck_meas;
        if let Err(e) = crate::mr::combination_ok(&cfg, &self.mode, rate) {
            self.v(Rule::MR_combination, Some(name), None, e);
        }
        let ckr = self.mode.ckr;
        let band_ok = crate::generated::SYNC_WR.iter().any(|r| r.0 == ckr && rate >= r.1 && rate <= r.2 && (r.3 as u32 == self.lat.wl || r.4 as u32 == self.lat.wl));
        if !band_ok {
            self.v(Rule::MR_latency, Some(name), None, format!("WL = {} is not a legal write latency at {rate} Mbps, WCK:CK {ckr}:1 (Table 204)", self.lat.wl));
        }
        let variant = match (self.mode.recc, self.mode.dvfsc) {
            (_, 1) => 1,
            (_, 2) => 2,
            (true, _) => 3,
            _ => 0,
        };
        let rl = self.lat.rl as i16;
        let rd_ok = crate::generated::SYNC_RD.iter().any(|r| r.0 == variant && r.1 == ckr && rate >= r.2 && rate <= r.3 && (r.4 == rl || r.5 == rl || r.6 == rl));
        if !rd_ok {
            self.v(Rule::MR_latency, Some(name), None, format!("RL = {} is not a legal read latency at {rate} Mbps, WCK:CK {ckr}:1 (Tables 205-208)", self.lat.rl));
        }
        let wr_code = self.mr.get(2) >> 4;
        let nwr_ok = crate::generated::NWR.iter().any(|r| r.0 == ckr && r.1 == wr_code && rate >= r.2 && rate <= r.3);
        if !nwr_ok {
            self.v(Rule::MR_latency, Some(name), None, format!("nWR code {wr_code:04b} is not legal at {rate} Mbps, WCK:CK {ckr}:1 (Table 66)"));
        }
    }

    // ------------------------------------------------------------------ MPC
    fn mpc(&mut self, op: u8, name: &'static str) {
        let cy = self.cycle;
        match op {
            0x81..=0x84 => {
                self.last_osc_cy = Some(cy);
            }
            0x85 => {
                if !self.mr.zq_cmd_mode() {
                    self.v(Rule::ZQ_seq, Some(name), None, "ZQ CAL Start in background mode (MR28 OP[5] = 0) is ignored".into());
                } else {
                    self.zq_started = Some(cy);
                    self.last_zq_cy = Some(cy);
                }
            }
            0x86 => {
                match self.zq_started.take() {
                    // §4.2.1.1.2: in background calibration mode (MR28 OP[5] = 0) the latch loads the most recent background result and needs no start
                    None if !self.mr.zq_cmd_mode() => {
                        self.zq_latch_done = Some(cy);
                        self.last_zq_cy = Some(cy);
                    }
                    None => self.v(Rule::ZQ_seq, Some(name), None, "ZQ CAL Latch without a preceding ZQ CAL Start in command-based mode (MR28 OP[5] = 1)".into()),
                    Some(s) => {
                        let need = ru(self.tm_ps("tZQCAL4") as i64, self.tck_meas);
                        self.chk(Rule::tZQCAL, Some(s), need, name, None, "ZQ start to latch");
                        self.zq_latch_done = Some(cy);
                        self.last_zq_cy = Some(cy);
                    }
                }
            }
            _ => self.v(Rule::MR_reserved, Some(name), None, format!("MPC OP[7:0] = {op:08b} is reserved")),
        }
    }
}

impl crate::mr::Latency {
    /// nRBTP is already in the resolved timing table (tRBTP in nCK of the current clock).
    pub(crate) fn nrbtp_ck(&self, tm: &crate::timing::Timings) -> u64 {
        tm.nck("tRBTP")
    }
}
