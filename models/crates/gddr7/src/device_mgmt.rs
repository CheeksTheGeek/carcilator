// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device side of the background management functions (`mgmt.rs`): hard post package repair (hPPR, JESD239F §7.7). A child module of
//! `device`, so it works on the device's private state.

use super::*;
use crate::mgmt::{HPPR_KEYS, HpprPhase};

impl Device {
    /// hPPR: one frame's commands (called before they execute). `row` / `col` are the decoded commands of the frame.
    pub(super) fn hppr_observe(&mut self, row: Option<RowCmd>, col: Option<ColCmd>, c: i64) {
        let row_cmd = row.filter(|r| !matches!(r, RowCmd::Nop));
        let col_cmd = col.filter(|x| !matches!(x, ColCmd::Cnop { .. }));
        if row_cmd.is_none() && col_cmd.is_none() {
            return;
        }
        let t = self.t;
        let mr31 = |r: &Option<RowCmd>| if let Some(RowCmd::Mrs { mr: 31, op }) = r { Some(*op) } else { None };
        let key_op = mr31(&row_cmd);
        let name = row_cmd.map(|r| r.name()).or(col_cmd.map(|_| "column command")).unwrap_or("");
        match self.hppr.phase {
            HpprPhase::Idle => {}
            HpprPhase::Key(k) => {
                // an MR31 write is judged by the MRS (the next key, a wrong key, the reset of the sequence); anything else interrupts the sequence
                if col_cmd.is_some() || key_op.is_none() {
                    self.viol(Rule::hppr_guard, Some(name), None, format!("{name} inside the hPPR guard key sequence after key {k}: only the next MR31 key (or MR31 OP11 = 0) and RNOP2 / CNOP2 are legal"));
                    self.hppr.phase = HpprPhase::Idle;
                }
            }
            HpprPhase::Armed => {
                let ok = matches!(row_cmd, Some(RowCmd::Act { .. })) && col_cmd.is_none() || key_op.is_some();
                if !ok {
                    self.viol(Rule::hppr_seq, Some(name), None, format!("{name} after the hPPR guard key: only the ACT with the failing address follows"));
                }
            }
            HpprPhase::Prog { act_t, bank, row: r } => {
                let is_pre = matches!(row_cmd, Some(RowCmd::Preab) | Some(RowCmd::Prepb { .. })) && col_cmd.is_none();
                if is_pre {
                    let lim = self.tm.tpgm_ps as i64 + crate::mutation::lit("tpgm_add", 0);
                    let ok = (t - act_t) as i64 >= lim;
                    if !ok {
                        self.viol(Rule::tPGM, Some(name), None, format!("PRE {} ps after the hPPR ACT, tPGM = {lim} ps", t - act_t));
                    }
                    self.hppr.phase = HpprPhase::Recog { bank, row: r, pre_t: t, ok };
                } else if key_op.is_none() {
                    self.viol(Rule::hppr_seq, Some(name), None, format!("{name} while the hPPR repair runs: only the PRE after tPGM follows"));
                }
            }
            HpprPhase::Recog { .. } => {
                if key_op.is_none_or(|o| o & 0x800 != 0) || col_cmd.is_some() {
                    self.viol(Rule::hppr_seq, Some(name), None, format!("{name} after the hPPR PRE: only the exit MR31 OP11 = 0 follows"));
                }
            }
            HpprPhase::Post { exit_t } => {
                let lim = self.tm.tpgmpst_ps + crate::mutation::lit("tpgmpst_add", 0) as u64;
                if t - exit_t < lim {
                    self.viol(Rule::tPGMPST, Some(name), None, format!("{name} {} ps after the hPPR exit, tPGMPST = {lim} ps", t - exit_t));
                } else if key_op.is_none_or(|o| o & 0x800 == 0) {
                    self.viol(Rule::hppr_reset, Some(name), None, format!("{name} after an hPPR procedure without RESET_n (only a further guard key may follow)"));
                }
                let _ = c;
            }
        }
        // the hPPR ACT: the failing address, with the resource of its bank, WCK in range
        if matches!(self.hppr.phase, HpprPhase::Armed) {
            if let Some(RowCmd::Act { bank, row: r }) = row_cmd {
                if self.hppr.avail >> bank & 1 == 0 {
                    self.viol(Rule::hppr_resource, Some(name), Some(bank), format!("hPPR for bank {bank}: the hPPR resource (IRA 25 / 26) is not available"));
                }
                // memory is not refreshed during hPPR and may be lost (defined here: the whole array becomes unknown)
                self.mem.clear();
                self.hppr.phase = HpprPhase::Prog { bank, row: r, act_t: t };
            }
        }
    }

    /// hPPR: an MRS to MR31 (the guard keys, the exit).
    pub(super) fn hppr_mr31(&mut self, op: u16) {
        let t = self.t;
        let name = "MRS";
        if op & 0x800 == 0 {
            // MR31 OP11 = 0: reset of the entry sequence, or the exit of hPPR mode
            match self.hppr.phase {
                HpprPhase::Recog { bank, row, pre_t, ok } => {
                    let lim = (self.tm.trp_ps as i64 + crate::mutation::lit("tpgm_exit_add", 0) * self.tm.tck4_ps as i64) as u64;
                    let good = t - pre_t >= lim;
                    if !good {
                        self.viol(Rule::tPGM_Exit, Some(name), None, format!("hPPR exit {} ps after the PRE, tPGM_Exit = tRP = {lim} ps", t - pre_t));
                    }
                    if ok && good {
                        // the repair completed: the e-fuse of the bank is used (permanent), the row is recorded
                        self.hppr.avail &= !(1 << bank);
                        self.hppr.repaired.push((bank, row));
                    }
                    self.hppr.phase = HpprPhase::Post { exit_t: t };
                }
                HpprPhase::Prog { .. } => {
                    self.viol(Rule::hppr_seq, Some(name), None, "hPPR exit before the PRE: the repair is not completed".into());
                    self.hppr.phase = HpprPhase::Post { exit_t: t };
                }
                HpprPhase::Post { .. } => {}
                _ => self.hppr.phase = HpprPhase::Idle,
            }
            return;
        }
        // a guard key
        let k = match self.hppr.phase {
            HpprPhase::Idle | HpprPhase::Post { .. } => 0,
            HpprPhase::Key(k) => k as usize,
            _ => {
                self.viol(Rule::hppr_seq, Some(name), None, "MR31 guard key after the guard key sequence completed".into());
                return;
            }
        };
        if op != HPPR_KEYS[k] {
            self.viol(Rule::hppr_guard, Some(name), None, format!("MR31 = {op:#05x} is not guard key {} of Table 126 ({:#05x})", k + 1, HPPR_KEYS[k]));
            self.hppr.phase = HpprPhase::Idle;
            return;
        }
        if k == 0 {
            if self.banks.iter().any(|b| b.row.is_some() || b.ap_at.is_some()) {
                self.viol(Rule::hppr_state, Some(name), None, "hPPR entry needs all banks precharged and idle".into());
            }
            if self.rck_run || self.mr.rckmode() == 3 {
                self.viol(Rule::hppr_state, Some(name), None, "hPPR entry needs RCK stopped".into());
            }
            let p = self.wck_period_ps;
            if p != 0 && (p < 500 || p > 5000) {
                self.viol(Rule::fWCKPGM, Some(name), None, format!("hPPR with WCK period {p} ps outside 500 - 5000 ps (2000 - 200 MHz)"));
            }
        }
        self.hppr.phase = if k == 3 { HpprPhase::Armed } else { HpprPhase::Key(k as u8 + 1) };
    }

    /// Info Read IRA 25 / 26: the hPPR resources of banks 0-7 / 8-15 (bit n = bank n).
    pub(super) fn hppr_ird(&self, ira: u8) -> u8 {
        if ira == 25 { (self.hppr.avail & 0xff) as u8 } else { (self.hppr.avail >> 8) as u8 }
    }

    /// tCPDED in ps (the time before the supply may change in a sleep).
    pub fn cpded_ps(&self) -> i64 {
        self.cpded() * self.tck4() as i64
    }

    /// The RAA count the host is held to, per bank (§6.13).
    pub fn raa(&self) -> &[u32; 16] {
        &self.raa
    }

    /// The row sampled for DRFM in `bank` (§6.13.2).
    pub fn drfm_sample(&self, bank: u8) -> Option<u32> {
        self.drfm_row[bank as usize]
    }

    /// Backdoor access to the repair state.
    pub fn hppr(&self) -> &crate::mgmt::Hppr {
        &self.hppr
    }

    // ------------------------------------------------------------------------------------------------------------------ refresh management (§6.13)

    /// (RAAIMT, RAAMMT, RAADEC) in activates of the active ARFM level; None when this device ignores RFM (§6.13, Table 100: RFM not required and the default level -> RNOP;
    /// a level on a device without ARFM is illegal and also ignored).
    pub(super) fn rfm_params(&self) -> Option<(u32, u32, u32)> {
        let f = &self.cfg.options.feat;
        match self.mr.arfm_level() {
            0 => f.rfm_required.then(|| crate::mgmt::raa_values(f.raa)),
            l => f.arfm.map(|a| crate::mgmt::raa_values(a[l as usize - 1])),
        }
    }

    /// An ACT to `bank`: the RAA count rises; it may not pass RAAMMT.
    pub(super) fn raa_act(&mut self, bank: u8, name: &'static str) {
        if let Some((_, mmt, _)) = self.rfm_params() {
            let n = self.raa[bank as usize];
            if n >= mmt {
                self.viol(Rule::RAAMMT, Some(name), Some(bank), format!("ACT to bank {bank} with RAA count {n} = RAAMMT {mmt}: REF or RFM first"));
            } else {
                self.raa[bank as usize] = n + 1;
            }
        }
    }

    /// REF / RFM decrements the RAA count of the refreshed bank(s) (to a minimum of 0). A bank holding a DRFM sample gets no credit (§6.13.2). Returns true when a
    /// DRFMpb serviced a sampled address (it gives no RAA credit and runs tDRFM).
    pub(super) fn raa_refresh(&mut self, rfm: bool, bank: Option<u8>, directed: bool, c: i64) -> bool {
        let mut serviced = false;
        if rfm && directed {
            if let Some(b) = bank {
                if let Some(r) = self.drfm_row[b as usize].take() {
                    serviced = true;
                    self.drfm_until_c = c + self.tm.tdrfm_per_brc * self.mr.brc() as i64;
                    let w = crate::mgmt::TREF_WINDOW_PS;
                    let t = self.t;
                    let h = self.drfm_hist.entry((b, r)).or_default();
                    while h.front().is_some_and(|&x| t.saturating_sub(x) > w) {
                        h.pop_front();
                    }
                    h.push_back(t);
                    let n = h.len();
                    if n > crate::mgmt::DRFM_PER_ROW_MAX {
                        self.viol(Rule::DRFM_rate, Some("RFMpb"), Some(b), format!("{n} DRFMpb commands to bank {b} row {r:#x} within tREF, at most {}", crate::mgmt::DRFM_PER_ROW_MAX));
                    }
                }
            }
        }
        if serviced {
            return true;
        }
        if let Some((imt, _, dec)) = self.rfm_params() {
            let d = if rfm { imt } else { dec };
            let banks: Vec<usize> = match bank {
                Some(b) => vec![b as usize],
                None => (0..16).collect(),
            };
            for b in banks {
                if self.drfm_row[b].is_none() {
                    self.raa[b] = self.raa[b].saturating_sub(d);
                }
            }
        }
        false
    }

    /// No ACT / REF / RFM command while a DRFMpb runs (tDRFM).
    pub(super) fn drfm_busy_check(&mut self, c: i64, name: &'static str) {
        if c < self.drfm_until_c {
            self.viol(Rule::tDRFM, Some(name), None, format!("{name} {} nCK4 before the DRFMpb in progress ends (tDRFM)", self.drfm_until_c - c));
        }
    }

    /// The RAA counts may be reset when the channel was held in self refresh (sleep) for at least tRAASRF (§6.13); entering / leaving gives no decrement.
    pub(super) fn raa_sr_exit(&mut self, end: u64) {
        if let Some(s) = self.sr_raa_t.take() {
            if end.saturating_sub(s) >= (self.cfg.profile.traasrf * 1000.0) as u64 {
                self.raa = [0; 16];
            }
        }
    }

    /// MR8 written: the ARFM level changes only with all RAA counts at 0 (§6.13.1); disabling DRFM drops the samples (§6.13.2: not guaranteed to be serviced).
    pub(super) fn rfm_mr8(&mut self, old: u16, op: u16, name: &'static str) {
        if (old ^ op) & 3 != 0 && self.raa.iter().any(|&n| n != 0) {
            self.viol(Rule::RAA_arfm, Some(name), None, "MR8 OP[1:0] (ARFM level) changed while an RAA count is not 0".into());
        }
        if (op & 3) != 0 && self.cfg.options.feat.arfm.is_none() {
            self.viol(Rule::mr_combination, Some(name), None, "ARFM level selected on a device without ARFM support (MR8 OP[1:0] must be 00B)".into());
        }
        if old & 4 != 0 && op & 4 == 0 {
            self.drfm_row = [None; 16];
        }
        if (old ^ op) & 3 != 0 {
            self.raa = [0; 16];
        }
    }

    /// Info Read IRA 4 (RFM: ARFM, RFM required, RAADEC, RAAMMT, RAAIMT) and IRA 5 - 7 (the levels A - C).
    pub(super) fn rfm_ird(&self, ira: u8) -> u8 {
        let f = &self.cfg.options.feat;
        let enc = |c: (u8, u8, bool)| (c.2 as u8) << 5 | (c.1 & 3) << 3 | (c.0 & 7);
        if ira == 4 {
            (f.arfm.is_some() as u8) << 7 | (f.rfm_required as u8) << 6 | enc(f.raa)
        } else {
            0b1100_0000 | f.arfm.map_or(0, |a| enc(a[ira as usize - 5]))
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ ERR users, SEV2ERR, DQE_HZ, CSP feedback

    /// Does a feature use the ERR pin (Table 14): CAPAR, WRCRC, SEV2ERR, DPP, CSP feedback.
    pub(super) fn err_features(&self) -> bool {
        self.mr.capar() || self.mr.wrcrc() || self.mr.sev2err() || self.mr.csp_fb() || self.mr.dpp()
    }

    /// An MRS that can change the ERR users or their legal combinations (§2.11, MR5 notes 5 and 7).
    pub(super) fn err_mr(&mut self, c: i64, mr: u8, name: &'static str) {
        let now = self.err_features();
        if self.err_prev_feat && !now {
            // ERR is High-Z tMOD after the last feature that requires it is disabled
            self.err_until_h = self.h_start(c + self.tm.tmod);
        }
        self.err_prev_feat = now;
        if matches!(mr, 0 | 5 | 8) {
            let nrz = !self.mr.pam3();
            let plain = !self.mr.rdcrc() && !self.mr.wrcrc() && !self.mr.poison();
            if self.mr.sev2err() && !(nrz && plain && self.mr.severity() && !self.mr.dpp()) {
                self.viol(Rule::mr_combination, Some(name), None, "SEV2ERR needs NRZ mode, RDCRC / WRCRC / Poison / DPP off and Severity on (MR5 note 5)".into());
            }
            if self.mr.dqe_hz() && !(nrz && plain && (!self.mr.severity() || self.mr.sev2err())) {
                self.viol(Rule::mr_combination, Some(name), None, "DQE_HZ needs NRZ mode, RDCRC / WRCRC / Poison off and Severity off or SEV2ERR on (MR5 note 7)".into());
            }
        }
    }

    /// CATX / sleep exit with CA training done: with CSP feedback ERR goes to 0 tCSP_ACK_PRE later and stays there until the CSP is acknowledged.
    pub(super) fn csp_fb_start(&mut self, t: u64) {
        if self.mr.csp_fb() {
            self.csp_fb_from = Some(t + self.tm.tcsp_ack_pre_ps as u64);
            self.csp_fb_until = None;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ ECC engine test mode (§7.3)

    /// Entry / exit by MR30 OP0 and the prerequisites: Severity on, Poison and DPP off.
    pub(super) fn ecctm_mr30(&mut self, old: u16, op: u16, name: &'static str) {
        if op & 1 != 0 && !(self.mr.severity() && !self.mr.poison() && !self.mr.dpp()) {
            self.viol(Rule::mr_combination, Some(name), None, "ECC engine test mode needs Severity on and Poison and DPP off (§7.3 step 1)".into());
        }
        if old & 1 != 0 && op & 1 == 0 {
            self.ecc_pend = None;
        }
    }

    /// Only WR, RD and the MRS (to leave the mode) are legal in the ECC engine test mode.
    pub(super) fn ecctm_observe(&mut self, row: Option<RowCmd>, col: Option<ColCmd>) {
        if !self.mr.ecc_tm() {
            return;
        }
        if let Some(r) = row.filter(|r| !matches!(r, RowCmd::Nop | RowCmd::Mrs { .. })) {
            self.viol(Rule::ecctm_cmd, Some(r.name()), None, format!("{} in the ECC engine test mode: only WR, RD and MRS are allowed", r.name()));
        }
        if let Some(x) = col.filter(|x| !matches!(x, ColCmd::Cnop { .. } | ColCmd::Rd { ap: false, .. } | ColCmd::Wr { ap: false, .. })) {
            self.viol(Rule::ecctm_cmd, Some(x.name()), None, format!("{} in the ECC engine test mode: only WR, RD and MRS are allowed", x.name()));
        }
    }

    /// The RD of the ECC engine test mode: the outcome of the engine for the error vector of the preceding WR (Tables 114-117). One error (a data bit different
    /// from the code word, or the injected parity bit) is corrected (NE data, CE severity), more are uncorrectable (the input pattern, UE).
    pub(super) fn ecctm_read(&mut self, bank: u8, col: u8, n: usize) -> Vec<[Level; 11]> {
        let Some((wb, wc, vec)) = self.ecc_pend.take() else {
            self.viol(Rule::ecctm_seq, Some("RD"), Some(bank), "RD in the ECC engine test mode without a preceding WR".into());
            return self.x_burst(n);
        };
        if (wb, wc) != (bank, col) {
            self.viol(Rule::ecctm_addr, Some("RD"), Some(bank), format!("RD of bank {bank} column {col} after the WR of bank {wb} column {wc}: the addresses must be the same"));
            return self.x_burst(n);
        }
        let cw1 = self.mr.ecc_cw1();
        let word = if cw1 { u32::MAX } else { 0 };
        let mut errs: u32 = vec.iter().map(|&l| (l ^ word).count_ones()).sum();
        if self.mr.ecc_par_sel() >> 4 == 0b01 {
            errs += 1;
        }
        let mut md = Md::default();
        let out = match errs {
            0 => [word; 8],
            1 => {
                md.psn = self.cfg.options.feat.ecc_eng_ce; // CE: trit 0 (optional), otherwise +1 like NE (Table 115)
                [word; 8]
            }
            _ => {
                md.sev = true;
                vec
            }
        };
        let mut d = out;
        scramble(&mut d, u32::from_le_bytes(self.scr));
        let crc = self.mr.rdcrc();
        if self.mr.pam3() {
            let w = encode_pam3(&d, md, crc);
            (0..PAM3_UI).map(|u| std::array::from_fn(|p| w[p][u])).collect()
        } else {
            let w = encode_nrz(&d, md, crc);
            (0..NRZ_BEATS)
                .map(|u| {
                    let mut r = [Level::X; 11];
                    for p in 0..8 {
                        r[p] = w.dq[p][u];
                    }
                    r[8] = Level::P1;
                    r[9] = Level::P1;
                    r[10] = w.dqe[u];
                    r
                })
                .collect()
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ CA interval oscillator (§5.5.2)

    /// MR23 OP6: Start CAOSC resets the count and runs the oscillator; Stop CAOSC latches the count (the elapsed time in oscillator periods, saturating at 23 bits: the
    /// count is vendor specific, defined here).
    pub(super) fn caosc_mr23(&mut self, old: u16, op: u16, name: &'static str) {
        let t = self.t;
        match (old >> 6 & 1, op >> 6 & 1) {
            (0, 1) => {
                if let Some((stop_t, _)) = self.caosc_stop {
                    let lim = (self.tm.tcaosc_ps + crate::mutation::lit("tcaosc_add", 0) * self.tm.tck4_ps as i64) as u64;
                    if t - stop_t < lim {
                        self.viol(Rule::tCAOSCINT, Some(name), None, format!("Start CAOSC {} ps after the Stop CAOSC MRS, tCAOSCINT = {lim} ps", t - stop_t));
                    }
                }
                self.caosc_start = Some(t);
                self.caosc_stop = None;
            }
            (1, 0) => {
                if let Some(s) = self.caosc_start.take() {
                    let n = ((t - s) / self.tm.caosc_period_ps).min((1 << 23) - 1) as u32;
                    self.caosc_stop = Some((t, n));
                }
            }
            _ => {}
        }
    }

    /// IRA 40 - 42: CAOSC_COUNT_VALUE[7:0], [15:8], {VALID, [22:16]}. Not valid while the oscillator runs or before a run; read too early after the Stop MRS: tCAOSCO.
    pub(super) fn caosc_ird(&mut self, ira: u8) -> u8 {
        let Some((stop_t, n)) = self.caosc_stop else {
            return 0;
        };
        let lim = (self.tm.tcaosc_ps + crate::mutation::lit("tcaosco_add", 0) * self.tm.tck4_ps as i64) as u64;
        if self.t - stop_t < lim {
            self.viol(Rule::tCAOSCO, Some("IRD"), None, format!("IRD of the CAOSC count {} ps after the Stop CAOSC MRS, tCAOSCO = {lim} ps", self.t - stop_t));
            return 0;
        }
        match ira {
            40 => n as u8,
            41 => (n >> 8) as u8,
            _ => 0x80 | (n >> 16) as u8,
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ hibernate, sleep exit refinements, DVS, frequency change (§6.15, §6.18)

    /// Sleep entry: remember the WCK frequency code and the supply range for the exit rules; MR8 OP11 (self clearing) makes a Self Refresh Sleep entry a Hibernate entry.
    pub(super) fn sleep_entry_state(&mut self, srse: bool) {
        self.hib = if srse && self.mr.hibernate() { 1 } else { 0 };
        self.mr.r[8] &= !(1 << 11);
        self.freq_changed = false;
        self.retune_pending = false;
    }

    /// The CA0 low pulse [s, t] of a Hibernate Self Refresh Sleep: the exit to Self Refresh Sleep (tHSLEEP, tXHP), then tXSH before the Self Refresh Sleep exit pulse. Returns true
    /// when the pulse was a hibernate exit pulse (the channel stays in Self Refresh Sleep).
    pub(super) fn hibernate_exit_pulse(&mut self, s: u64, t: u64) -> bool {
        match self.hib {
            1 => {
                let hs = self.tm.thsleep_ps as u64;
                if s - self.sleep_enter_t < hs {
                    self.viol(Rule::tHSLEEP, None, None, format!("hibernate exit {} ps after the entry, tHSLEEP = {hs} ps", s - self.sleep_enter_t));
                }
                let xhp = self.tm.txhp_ps as u64 + crate::mutation::lit("txhp_add", 0) as u64;
                if t - s < xhp {
                    self.viol(Rule::tXHP, None, None, format!("CA0 low for {} ps to exit Hibernate Self Refresh Sleep, tXHP = {xhp} ps", t - s));
                }
                self.hib = 2;
                self.hib_t = t;
                true
            }
            2 => {
                let xsh = self.tm.txsh_ps as u64 + crate::mutation::lit("txsh_add", 0) as u64;
                if s - self.hib_t < xsh {
                    self.viol(Rule::tXSH, None, None, format!("Self Refresh Sleep exit {} ps after the hibernate exit, tXSH = {xsh} ps", s - self.hib_t));
                }
                self.hib = 0;
                false
            }
            _ => false,
        }
    }

    /// The WCK monitor of §3.1 step 7 / §6.17 (rule WCK(fchange)): a measured period (two consecutive rising edges) outside sleep may differ from the reference period (the first one
    /// after the clock started or restarted in sleep, or the one that was last reported) by at most 1/32 of it (defined here: the specification prints no tolerance). A gap longer than
    /// the slowest WCK period of the device (fWCK(min) = 200 MHz = 5000 ps) is not a frequency: a testbench may skip simulated time with a static WCK, so a WCK stop outside sleep is
    /// NOT detected (listed in docs/design/gddr7.md); the reference restarts after it.
    pub(super) fn wck_monitor(&mut self, period: u64) {
        if period > 5000 {
            self.fc_prev = 0;
            return;
        }
        if self.fc_prev == 0 {
            self.fc_prev = period;
            return;
        }
        let tol = self.fc_prev / crate::mutation::lit("fchange_div", 32) as u64;
        if period.abs_diff(self.fc_prev) > tol {
            self.viol(Rule::WCK_fchange, None, None, format!("WCK period {} ps against {} ps outside sleep (tolerance {tol} ps): the frequency changes only in Sleep / Self Refresh Sleep (§3.1 step 7, §6.17)", period, self.fc_prev));
            self.fc_prev = period;
        }
    }

    /// Apply the postponed FDMR codes (MR10 - MR15, FD_FLAG = 0B) at a sleep exit (§4 p.39, §6.17 steps 2 and 5).
    pub(super) fn fd_apply(&mut self) {
        let c = self.cyc();
        for i in 0..6 {
            if let Some(op) = self.fd_pend[i].take() {
                let mr = 10 + i as u8;
                self.mr.r[mr as usize] = op & 0xfff;
                if mr == 15 {
                    self.err_mr(c, 15, "MRS");
                }
            }
        }
    }

    /// The exit pulse [s, t] of a (Self Refresh) Sleep: the postponed FDMR codes take effect, the frequency change (tSLXFC, a retune to the measured WCK period) and DVS (tVS).
    pub(super) fn sleep_exit_state(&mut self, s: u64, t: u64) {
        self.fd_apply();
        let code = self.mr.wck_freq_code();
        let changed = code != self.run_code;
        self.run_code = code;
        self.freq_changed = changed;
        self.last_rise_t = None;
        self.fc_prev = 0;
        self.wck_period_ps = 0;
        if changed {
            let lim = self.tm.tslxfc_ps;
            self.cat_ready_ext = lim as u64;
            self.retune_pending = true;
            let (nom, chk) = (self.tm_pub.aon_slx_ps + lim, self.tm.aon_slx_ps + lim);
            self.rck.set_aon_slx(nom, chk);
        } else {
            self.cat_ready_ext = 0;
            self.rck.set_aon_slx(self.tm_pub.aon_slx_ps, self.tm.aon_slx_ps);
        }
        let now = self.mr.r[12] & 0xf;
        if now != self.vrange_ref {
            // the supply changed during the sleep: the transition starts tCPDED after the entry and tVS must pass before the exit
            let lim = self.cpded() as u64 * self.tck4() + self.tm.tvs_ps as u64 + crate::mutation::lit("tvs_add", 0) as u64;
            if s - self.sleep_enter_t < lim {
                self.viol(Rule::tVS, None, None, format!("sleep exit {} ps after the entry with a VDD / VDDQ range change, tCPDED + tVS = {lim} ps", s - self.sleep_enter_t));
            }
        }
        let _ = t;
    }

    /// The WCK frequency changed in the sleep: the timings of the new rate apply from the first measured period (the device cannot know it before the clock runs again).
    pub(super) fn retune(&mut self, period: u64) {
        self.retune_pending = false;
        // a period within 1/32 of the configured one (the tolerance of the WCK monitor) is the configured rate: the wave is not a perfect multiple of the nominal period
        let cur = self.cfg.twck_ps as u64;
        if !(100..=5000).contains(&period) || period.abs_diff(cur) <= cur / crate::mutation::lit("fchange_div", 32) as u64 {
            return;
        }
        self.cfg.twck_ps = period as u32;
        self.tm_pub = Timings::resolve(&self.cfg);
        let mut tm = self.tm_pub.clone();
        crate::mutation::timings(&mut tm);
        self.tm = tm;
        let lim = self.tm.tslxfc_ps;
        let (nom, chk) = (self.tm_pub.aon_slx_ps + lim, self.tm.aon_slx_ps + lim);
        self.rck.set_limits(crate::device::rck_lim_pub(&self.tm_pub), crate::device::rck_lim_pub(&self.tm));
        self.rck.set_aon_slx(nom, chk);
    }
}
