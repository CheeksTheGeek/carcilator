// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Refresh (REFab / REFpb), refresh management (RFM / ARFM / DRFM), mode register set, power-down and self refresh, periodic maintenance.

use crate::device::{Device, Mode};
use crate::mr;
use crate::rules::Rule;
use crate::timing::ru;

impl Device {
    // ---------------------------------------------------------------- REFab / RFMab
    pub(crate) fn exec_refab(&mut self, pc: usize, rfm: bool, ecs: bool) {
        let hc = self.hc;
        let cmd: &'static str = if rfm { "RFMab" } else { "REFab" };
        self.tr(|| format!("{cmd} pc{pc}"));
        let b = Some((pc as u32, 0));
        if rfm && !self.rfm_active() {
            return; // RNOP (Table 40)
        }
        self.last_ref_any_hc = Some((hc, false));
        let n = self.pcs[pc].banks.len();
        // every bank must be precharged with tRP and tRC satisfied
        for bank in 0..n {
            let (open, ap, idle_hc, act_hc, ref_end) = {
                let bk = &self.pcs[pc].banks[bank];
                (bk.open, bk.ap, bk.idle_hc, bk.act_hc, bk.ref_end_hc)
            };
            if open || ap && hc < idle_hc {
                self.report_cmd(Rule::state, Some(cmd), Some((pc as u32, bank as u32)), "all banks must be precharged for an all-bank refresh".into());
                break;
            }
            if hc < idle_hc {
                self.report_cmd(Rule::tRP, Some(cmd), Some((pc as u32, bank as u32)), "tRP not satisfied before an all-bank refresh".into());
                break;
            }
            let trc = self.t.trc;
            if !self.need_hc_c(Rule::tRC, cmd, act_hc, trc, Some((pc as u32, bank as u32)), "ACT to all-bank refresh") {
                break;
            }
            if hc < ref_end {
                self.report_cmd(Rule::tRFCpb, Some(cmd), Some((pc as u32, bank as u32)), "per-bank refresh still running".into());
                break;
            }
        }
        // Table 38: after REFab/RFMab tRFCab; after REFpb/RFMpb tRFCpb
        let end = self.pcs[pc].refab_end_hc;
        if hc < end {
            self.report_cmd(Rule::tRFCab, Some(cmd), b, format!("{} half-clocks before tRFCab expires", end - hc));
        }
        if let Some((h, _)) = self.pcs[pc].last_refpb {
            let t = self.t.trfcpb;
            self.need_hc_c(Rule::tRFCpb, cmd, Some(h), t, b, "REFpb to all-bank refresh");
        }
        let (raaimt, _, raadec) = self.raa_params();
        let dec = if rfm { raaimt } else { raadec };
        let t_fs = self.now;
        if !rfm {
            // burst: at most 9 REFab within tREFI per PC
            let trefi = self.t.trefi_fs;
            let q = &mut self.pcs[pc].refab_times;
            q.push_back(t_fs);
            while q.front().is_some_and(|f| t_fs - f >= trefi) {
                q.pop_front();
            }
            let n9 = q.len();
            let lim = self.lit("burst9", 9) as usize;
            if n9 > lim {
                self.report_cmd(Rule::tREFI_burst, Some(cmd), b, format!("{n9} REFab within tREFI (max 9)"));
            }
        }
        let p = &mut self.pcs[pc];
        p.refab_end_hc = hc + self.t.trfcab;
        p.sid_done = [0; 4];
        p.set_end_hc = None;
        p.last_refpb = None;
        for bk in p.banks.iter_mut() {
            bk.raa = bk.raa.saturating_sub(dec);
            if !rfm {
                bk.last_ref_fs = t_fs;
                bk.refresh_reported = false;
            }
        }
        if !rfm && ecs {
            self.ecs_operation(false);
        }
        if !rfm {
            self.last_ecs_refab_t = Some(t_fs);
        }
        self.pcs[pc].d.dbi_reset_note = false;
    }

    // ---------------------------------------------------------------- REFpb / RFMpb
    pub(crate) fn exec_refpb(&mut self, pc: usize, bank: u32, rfm: bool) {
        let hc = self.hc;
        let cmd: &'static str = if rfm { "RFMpb" } else { "REFpb" };
        self.tr(|| format!("{cmd} pc{pc} bank{bank}"));
        let b = Some((pc as u32, bank));
        if rfm && !self.rfm_active() {
            return;
        }
        let bg = self.bg_of(bank);
        let (open, ap, idle_hc, act_hc, ref_end, drfm) = {
            let bk = &self.pcs[pc].banks[bank as usize];
            (bk.open, bk.ap, bk.idle_hc, bk.act_hc, bk.ref_end_hc, bk.drfm)
        };
        if open {
            self.report_cmd(Rule::state, Some(cmd), b, "bank must be precharged".into());
        } else if hc < idle_hc && (ap || self.pcs[pc].banks[bank as usize].pre_hc.is_some()) {
            self.report_cmd(Rule::tRP, Some(cmd), b, "tRP not satisfied before a per-bank refresh".into());
        }
        let trc = self.t.trc;
        self.need_hc_c(Rule::tRC, cmd, act_hc, trc, b, "ACT to per-bank refresh same bank");
        let end = self.pcs[pc].refab_end_hc;
        if hc < end {
            self.report_cmd(Rule::tRFCab, Some(cmd), b, "REFab/RFMab still running".into());
        }
        let trfcpb_same = self.t.trfcpb;
        if hc < ref_end {
            let _ = trfcpb_same;
            self.report_cmd(Rule::tRFCpb, Some(cmd), b, format!("{} half-clocks before tRFCpb of this bank expires", ref_end - hc));
        }
        // refresh to refresh of another bank: tRREFD; after the last REFpb of a set: tRFCpb
        if let Some((h, ob)) = self.pcs[pc].last_refpb
            && ob != bank {
                let t = self.t.trrefd;
                self.need_hc_c(Rule::tRREFD, cmd, Some(h), t, b, "REFpb/RFMpb to REFpb/RFMpb different bank");
            }
        if let Some(h) = self.pcs[pc].set_end_hc {
            let t = self.t.trfcpb;
            self.need_hc_c(Rule::tRFCpb, cmd, Some(h), t, b, "last REFpb of a set to the next refresh");
        }
        // ACT -> REFpb different bank: tRRD
        let (la_bg, la_any) = (self.pcs[pc].last_act_bg[bg], self.pcs[pc].last_act_hc);
        let (rrdl, rrds) = (self.t.trrdl, self.t.trrds);
        self.need_hc_c(Rule::tRRDL, cmd, la_bg, rrdl, b, "ACT/REFpb to REFpb same bank group");
        if let Some(h) = la_any
            && la_bg != Some(h) {
                self.need_hc_c(Rule::tRRDS, cmd, Some(h), rrds, b, "ACT/REFpb to REFpb different bank group");
            }
        self.faw_check(pc, b, cmd);
        let sid = (bank / 16) as usize;
        let bit = 1u32 << (bank % 16);
        let t_fs = self.now;
        let dr = rfm && drfm.is_some();
        if !rfm {
            if self.pcs[pc].sid_done[sid] & bit != 0 {
                self.report_cmd(Rule::refpb_set, Some(cmd), b, "bank already refreshed in the current REFpb set".into());
            }
            let trefi = self.t.trefi_fs;
            let q = &mut self.pcs[pc].banks[bank as usize].ref_times;
            q.push_back(t_fs);
            while q.front().is_some_and(|f| t_fs - f >= trefi) {
                q.pop_front();
            }
            let n = q.len();
            let lim = self.lit("burst9pb", 9) as usize;
            if n > lim {
                self.report_cmd(Rule::tREFI_burst, Some(cmd), b, format!("{n} REFpb to one bank within tREFI (max 9)"));
            }
        }
        let (raaimt, _, raadec) = self.raa_params();
        let busy = if dr { self.drfm_hc() } else { self.t.trfcpb };
        let p = &mut self.pcs[pc];
        p.last_act_hc = Some(hc);
        p.last_act_bg[bg] = Some(hc);
        p.act_hist.push_back(hc);
        while p.act_hist.len() > 8 {
            p.act_hist.pop_front();
        }
        p.last_refpb = Some((hc, bank));
        let mut set_done = false;
        if !rfm {
            p.sid_done[sid] |= bit;
            let banks_in_sid = 16;
            if p.sid_done[sid].count_ones() == banks_in_sid {
                p.sid_done[sid] = 0;
                set_done = true;
            }
        }
        p.set_end_hc = if set_done { Some(hc) } else { None };
        let bk = &mut p.banks[bank as usize];
        bk.ref_end_hc = hc + busy;
        bk.drfm_busy = dr;
        if !rfm {
            bk.last_ref_fs = t_fs;
            bk.refresh_reported = false;
            bk.raa = bk.raa.saturating_sub(raadec);
        } else if dr {
            bk.drfm = None; // the captured address is serviced and cleared; no RAA credit (§6.3.2.5.5)
            bk.drfm_cap_hc = None;
        } else {
            bk.raa = bk.raa.saturating_sub(raaimt);
        }
        self.last_ref_any_hc = Some((hc, true));
    }

    /// tDRFM = 2 x tRRF x BRC in half clocks.
    pub(crate) fn drfm_hc(&self) -> u64 {
        self.t.tdrfm_per_row * self.mr.brc() as u64
    }

    // ---------------------------------------------------------------- MRS
    pub(crate) fn exec_mrs(&mut self, hc_r: u64, ma: u8, op: u8) {
        let hc = hc_r;
        let cmd: &'static str = "MRS";
        self.tr(|| format!("MRS MR{ma} = {op:#04x}"));
        let b = None;
        if self.mode == Mode::InitPd {
            self.report_cmd(Rule::init_incomplete, Some(cmd), b, "MRS before the end of the initialization power-down".into());
            return;
        }
        if hc < self.xp_until_hc {
            self.report_cmd(Rule::tXP, Some(cmd), b, "MRS inside tXP".into());
        }
        if hc < self.xs_until_hc {
            let lim = if self.sr_freq_changed { self.xs_until_hc.max(self.xsmrs_until_hc) } else { self.xsmrs_until_hc };
            if hc < lim {
                self.report_cmd(Rule::tXSMRS, Some(cmd), b, "MRS before tXSMRS after self refresh exit".into());
            }
        }
        if !self.init_first_mrs_done {
            if let Some(p) = self.init_pdx_t {
                let need = crate::generated::TINIT5_NS as u64 * 1_000_000;
                self.need_fs_c(Rule::tINIT5, cmd, Some(p), self.lit_fs("tINIT5", need), "PDX to the first MRS");
            }
            self.init_first_mrs_done = true;
        }
        // all banks idle in both PCs with tRP satisfied, no refresh running
        'banks: for pc in 0..2 {
            let (end, n) = (self.pcs[pc].refab_end_hc, self.pcs[pc].banks.len());
            if hc < end {
                self.report_cmd(Rule::tRFCab, Some(cmd), b, "MRS during an all-bank refresh".into());
            }
            for bank in 0..n {
                let bk = &self.pcs[pc].banks[bank];
                if bk.open || hc < bk.idle_hc || hc < bk.ref_end_hc {
                    self.report_cmd(Rule::mrs_banks, Some(cmd), Some((pc as u32, bank as u32)), "MRS needs all banks idle with tRP and refresh done".into());
                    break 'banks;
                }
            }
        }
        // tRDMRS / tWRMRS
        if let Some(h) = self.last_rd_any {
            let need = 2 * (self.mr.rl() as u64 + self.mr.pl() as u64 + 2) + 2 * ru(self.t.tdqss_fs + self.t.wdqs2dq_o_max_fs, self.tck());
            self.need_hc_c(Rule::tRDMRS, cmd, Some(h), need, b, "READ to MRS");
        }
        if let Some(h) = self.last_wr_any {
            let need = self.twrmrs_hc();
            self.need_hc_c(Rule::tWRMRS, cmd, Some(h), need, b, "WRITE to MRS");
        }
        // tMRD
        if let Some(h) = self.last_mrs_hc {
            let t = self.t.tmrd;
            self.need_hc_c(Rule::tMRD, cmd, Some(h), t, b, "MRS to MRS");
        }
        // legality
        let t = self.t.clone();
        let old = self.mr.clone();
        let bad = mr::check_write(&self.cfg, &self.cfg.options.dev_id, &t, &old, ma, op);
        if let Some((rule, why)) = bad {
            self.report_cmd(rule, Some(cmd), b, format!("MR{ma} = {op:#04x}: {why}"));
        } else {
            self.apply_mr(ma, op, old);
            if ma == 7 {
                self.lb_mr7_written();
            }
        }
        self.last_mrs_hc = Some(hc);
        self.mod_until_hc = hc + self.t.tmod;
        self.mrd_until_hc = hc + self.t.tmrd;
        // MRS resets the DBIac state (§6.2.1.1)
        for pc in 0..2 {
            self.pcs[pc].d.dbi_reset();
        }
    }

    pub(crate) fn twrmrs_hc(&self) -> u64 {
        let tck = self.tck();
        let a = ru(self.t.twr_fs + self.t.trp_fs, tck);
        let c = self.mr.pl() as u64 + self.t.tpardq / 2;
        // measured from the end of the write data (WL + 2), defined here (README UNRESOLVED 14)
        2 * (a.max(c).max(6) + self.mr.wl() as u64 + 2)
    }

    pub(crate) fn need_fs_c(&mut self, rule: Rule, cmd: &'static str, from: Option<u64>, need: u64, what: &str) -> bool {
        let n = self.viol.len();
        let ok = self.need_fs(rule, from, need, None, what);
        if !ok
            && let Some(v) = self.viol.get_mut(n) {
                v.command = Some(cmd);
            }
        ok
    }

    fn apply_mr(&mut self, ma: u8, op: u8, old: mr::ModeRegisters) {
        let hc = self.hc;
        let m = ma as usize;
        // RFM level change needs RAA = 0 (§6.3.2.5.4)
        if ma == 8 && (op >> 4) & 3 != old.rfml() {
            let any = self.pcs.iter().any(|p| p.banks.iter().any(|b| b.raa != 0));
            if any {
                self.report_cmd(Rule::rfm_level, Some("MRS"), None, "RFM level changed while RAA counts are not 0".into());
            }
        }
        // ECSCEM must be programmed before or with ECSREF / ECSSRF and not changed after the first ECS operation (§6.9.4)
        if ma == 9 && self.ecs_started && (op >> 6) & 1 != old.raw[9] >> 6 & 1 {
            self.report_cmd(Rule::ecs_order, Some("MRS"), None, "ECSCEM changed after the first ECS operation".into());
        }
        self.mr.raw[m] = op;
        self.mr.written[m] = true;
        match ma {
            0 => {
                // CA parity: checking starts with the next cycle; ends tMOD after the disabling MRS (§6.4.1)
                if old.capar() && !self.mr.capar() {
                    self.parity_off_at_hc = Some(hc + self.t.tmod);
                }
                if !old.capar() && self.mr.capar() {
                    self.parity_off_at_hc = None;
                }
            }
            6 => {
                if self.mr.dcm() && !old.dcm() {
                    self.dcm_since = Some(self.now);
                    for pc in 0..2 {
                        let d = &mut self.pcs[pc].d;
                        d.duty_hi = 0;
                        d.duty_lo = 0;
                        d.duty_n = 0;
                    }
                }
                if !self.mr.dcm() {
                    if let Some(s) = self.dcm_since {
                        let need = self.t.tdcmm_fs;
                        self.need_fs(Rule::tDCMM, Some(s), need, None, "DCM enable to disable");
                    }
                    self.dcm_since = None;
                }
            }
            8 => {
                if self.mr.rxoffc() && !old.rxoffc() {
                    self.rxoff_since = Some(self.now);
                } else if !self.mr.rxoffc() && old.rxoffc()
                    && let Some(s) = self.rxoff_since.take() {
                        let _ = s; // tOSCAL is an upper bound on the device's calibration time: nothing to wait for
                    }
                if self.mr.wdqs2ck() != old.wdqs2ck() {
                    for pc in 0..2 {
                        self.pcs[pc].d.div_reset();
                    }
                }
            }
            9 => {
                if self.mr.ecsres() {
                    self.ecs_log = [[None; 4]; 2];
                    self.mr.raw[9] &= 0x7f; // self clearing
                }
                if !self.mr.ecctm() {
                    self.ecc_test_vec = [None, None];
                }
            }
            _ => {}
        }
        if ma == 8 {
            self.raa_level = self.mr.rfml();
        }
    }

    // ---------------------------------------------------------------- power-down / self refresh entry
    pub(crate) fn enter_pd(&mut self) {
        let hc = self.hc;
        let cmd: &'static str = "PDE";
        let tck = self.tck();
        // bursts in progress
        if let Some(h) = self.last_rd_any {
            let need = 2 * (self.mr.rl() as u64 + self.mr.pl() as u64 + 2 + ru(self.t.tdqss_fs + self.t.wdqs2dq_o_max_fs, tck));
            self.need_hc_c(Rule::tRDPDE, cmd, Some(h), need, None, "READ to PDE");
        }
        if let Some(h) = self.last_wr_any {
            if self.last_wr_ap {
                let need = 2 * (self.mr.wl() as u64 + self.mr.pl() as u64 + 3 + self.mr.wr() as u64);
                self.need_hc_c(Rule::tWRAPDE, cmd, Some(h), need, None, "WRITE with AP to PDE");
            } else {
                let need = 2 * (self.mr.wl() as u64 + self.mr.pl() as u64 + 3) + self.t.twr;
                self.need_hc_c(Rule::tWRPDE, cmd, Some(h), need, None, "WRITE to PDE");
            }
        }
        self.pd_entry_checks(cmd);
        self.pd_enter_hc = hc;
        self.pd_enter_t = self.now;
        self.pd_cmds_until_hc = hc + self.t.tcpded;
        self.pd_clock_edges = 0;
        self.pd_stop_checked = false;
        self.edges_since_entry = 0;
        self.mode = Mode::PowerDown;
    }

    fn pd_entry_checks(&mut self, cmd: &'static str) {
        let hc = self.hc;
        let t = self.t.clone();
        if let Some(h) = self.last_act_any_hc {
            self.need_hc_c(Rule::tACTPDE, cmd, Some(h), 2, None, "ACT to power-down entry");
        }
        if let Some((h, f)) = self.last_pre_any_hc {
            let (r, need) = if f { (Rule::tPRPDEF, 3) } else { (Rule::tPRPDER, 2) };
            self.need_hc_c(r, cmd, Some(h), need, None, "PRE to power-down entry");
        }
        if let Some((h, pb)) = self.last_ref_any_hc {
            self.need_hc_c(if pb { Rule::tREFPBPDE } else { Rule::tREFPDE }, cmd, Some(h), 2, None, "REF to power-down entry");
        }
        if let Some(h) = self.last_mrs_hc {
            self.need_hc_c(Rule::tMRSPDE, cmd, Some(h), t.tmod, None, "MRS to power-down entry");
        }
        let _ = hc;
    }

    pub(crate) fn enter_sr(&mut self, ecs: bool) {
        let hc = self.hc;
        let cmd: &'static str = "SRE";
        let tck = self.tck();
        let b = None;
        for pc in 0..2 {
            let n = self.pcs[pc].banks.len();
            for bank in 0..n {
                let bk = &self.pcs[pc].banks[bank];
                if bk.open || hc < bk.idle_hc || hc < bk.ref_end_hc || hc < self.pcs[pc].refab_end_hc {
                    self.report_cmd(Rule::pd_state, Some(cmd), Some((pc as u32, bank as u32)), "SRE needs all banks of both PCs precharged with tRP and no refresh running".into());
                    break;
                }
            }
        }
        if let Some(h) = self.last_rd_any {
            let need = 2 * (self.mr.rl() as u64 + self.mr.pl() as u64 + 3);
            self.need_hc_c(Rule::tRDSRE, cmd, Some(h), need, b, "READ to SRE");
        }
        if let Some(h) = self.last_wr_any {
            if self.last_wr_ap {
                let a = 2 * (self.mr.wl() as u64 + self.mr.pl() as u64 + 3 + self.mr.wr() as u64) + self.t.trp;
                self.need_hc_c(Rule::tWRASRE, cmd, Some(h), a, b, "WRITE with AP to SRE");
            } else {
                let a = 2 * (self.mr.wl() as u64 + self.mr.pl() as u64 + 3) + self.t.twr + self.t.trp;
                self.need_hc_c(Rule::tWRSRE, cmd, Some(h), a, b, "WRITE to SRE");
            }
        }
        self.pd_entry_checks(cmd);
        if let Some(h) = self.last_mrs_hc {
            let need = self.t.tmod;
            self.need_hc_c(Rule::tMOD, cmd, Some(h), need, b, "MRS to SRE");
        }
        // the bank count of REFpb is synchronized by SRE (§6.3.2.5.2)
        for pc in 0..2 {
            self.pcs[pc].sid_done = [0; 4];
            self.pcs[pc].set_end_hc = None;
        }
        if self.mr.ecssrf() && (ecs || !self.cfg.options.dev_id.sre_ecs_flag) {
            self.ecs_operation(true);
        }
        self.pd_enter_hc = hc;
        self.pd_enter_t = self.now;
        self.sr_enter_t = self.now;
        self.sr_freq_changed = false;
        self.pd_cmds_until_hc = hc + self.t.tcpded;
        self.pd_clock_edges = 0;
        self.pd_stop_checked = false;
        self.edges_since_entry = 0;
        let _ = tck;
        self.mode = Mode::SelfRefresh;
    }

    /// R0 registered HIGH: PDX / SRX.
    pub(crate) fn exit_pd(&mut self, p: &crate::pins::PinsIn) {
        let hc = self.hc;
        let was = self.mode;
        let cmd: &'static str = if was == Mode::PowerDown { "PDX" } else { "SRX" };
        // valid clocks before the exit
        let need_clk = if was == Mode::PowerDown { self.t.tckpdx } else { self.t.tcksrx } / 2;
        let (rule_x, rule_e) = if was == Mode::PowerDown { (Rule::tCKPDX, Rule::tCKPDE) } else { (Rule::tCKSRX, Rule::tCKSRE) };
        if self.rise_run < self.lit("ckx", need_clk) {
            self.report_cmd(rule_x, Some(cmd), None, format!("only {} valid CK clocks before exit (< {need_clk})", self.rise_run));
        }
        if p.r.field(0, 4) != crate::pins::Bits::known(0xf) {
            self.report_cmd(Rule::cmd_reserved, Some(cmd), None, "exit command must be R[3:0] = HHHH".into());
        }
        let inpd = self.now - self.pd_enter_t;
        let tck = self.tck();
        if was == Mode::PowerDown {
            let min = self.t.tpd * tck / 2;
            self.need_fs_c(Rule::tPD, cmd, Some(self.pd_enter_t), min, "PDE to PDX");
            let maxfs = 9 * self.t.trefi_fs;
            if inpd > maxfs {
                self.report_cmd(Rule::tPD_max, Some(cmd), None, format!("{inpd} fs in power-down > 9 x tREFI"));
            }
            self.xp_until_hc = hc + self.t.txp;
        } else {
            let min = self.t.tcksr * tck / 2;
            self.need_fs_c(Rule::tCKSR, cmd, Some(self.pd_enter_t), min, "SRE to SRX");
            self.xs_until_hc = hc + self.t.txs;
            self.xsmrs_until_hc = hc + self.t.txsmrs;
            // the frequency may have changed: re-measure the period over the next clocks
            self.adopt_measured_period();
            if self.now - self.sr_enter_t >= self.t.trraasrf * self.tck() / 2 {
                for pc in 0..2 {
                    for bk in self.pcs[pc].banks.iter_mut() {
                        bk.raa = 0;
                    }
                }
            }
            for pc in 0..2 {
                self.pcs[pc].d.dbi_reset();
            }
            // refresh was done by the device during self refresh
            let t_fs = self.now;
            for pc in 0..2 {
                for bk in self.pcs[pc].banks.iter_mut() {
                    bk.last_ref_fs = t_fs;
                    bk.refresh_reported = false;
                }
            }
        }
        for pc in 0..2 {
            self.pcs[pc].d.div_reset();
        }
        let _ = rule_e;
        self.ref_next_fs = 0;
        self.pd_stop_checked = false;
        self.mode = Mode::Normal;
        self.pd_cmds_until_hc = 0;
    }

    // ---------------------------------------------------------------- maintenance (each rising edge; scans only when a deadline passed)
    pub(crate) fn maintenance(&mut self) {
        let now = self.now;
        let hc = self.hc;
        if self.ref_seen != self.last_ref_any_hc {
            self.ref_seen = self.last_ref_any_hc;
            self.ref_next_fs = 0;
        }
        let scan_ras = hc >= self.ras_next_hc;
        let scan_ref = self.mode == Mode::Normal && self.cfg.options.refresh_gap_check && now >= self.ref_next_fs;
        if !scan_ras && !scan_ref {
            return;
        }
        let tras_max = self.lit("tRAS_max", self.t.tras_max);
        let max_gap = 9 * self.t.trefi_fs;
        let (mut nr, mut nf) = (u64::MAX, u64::MAX);
        for pc in 0..2 {
            for bank in 0..self.pcs[pc].banks.len() {
                let bk = &self.pcs[pc].banks[bank];
                if scan_ras && bk.open && !bk.open_reported {
                    let dl = bk.act_hc.unwrap_or(hc) + tras_max;
                    if hc > dl {
                        self.pcs[pc].banks[bank].open_reported = true;
                        self.report(Rule::tRAS_max, Some((pc as u32, bank as u32)), "row open longer than 9 x tREFI".into());
                    } else {
                        nr = nr.min(dl + 1);
                    }
                }
                let bk = &self.pcs[pc].banks[bank];
                if scan_ref && !bk.refresh_reported && bk.last_ref_fs != 0 {
                    let dl = bk.last_ref_fs + max_gap;
                    if now > dl {
                        self.pcs[pc].banks[bank].refresh_reported = true;
                        self.report(Rule::tREFI_post, Some((pc as u32, bank as u32)), "no refresh for 9 x tREFI (more than 8 REFab postponed)".into());
                    } else {
                        nf = nf.min(dl + 1);
                    }
                }
            }
        }
        if scan_ras {
            self.ras_next_hc = nr;
        }
        if scan_ref {
            self.ref_next_fs = nf;
        }
    }
}
