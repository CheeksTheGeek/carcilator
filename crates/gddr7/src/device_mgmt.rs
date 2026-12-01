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
                    let lim = self.tm.trp_ps + crate::mutation::lit("tpgm_exit_add", 0) as u64;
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

    /// Backdoor access to the repair state.
    pub fn hppr(&self) -> &crate::mgmt::Hppr {
        &self.hppr
    }
}
