// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command execution and the core timing checker (JESD250D §7; docs/design/gddr6.md G5, G6).

use crate::command::{Cmd, Ctx, WKind, decode};
use crate::device::{Device, Frame, Mode, lit};
use crate::lane::{RdReq, WrReq};
use crate::rules::Rule;

/// The address fields of a column command.
#[derive(Clone, Copy)]
pub(crate) struct Col {
    pub bank: u8,
    pub col: u16,
    pub ap: bool,
    pub ce: bool,
}

fn bg_of(bank: u8) -> usize {
    (bank >> 2) as usize & 3
}

impl Device {
    /// One CK cycle of channel `c`: rising-edge frame `r` and falling-edge frame `f`.
    pub(crate) fn process_cycle(&mut self, c: usize, r: Frame, f: Frame) {
        let cycle = self.cycle;
        self.settle_auto_precharge(c);
        let cke_cur = r.cke;
        let cke_prev = self.ch[c].cke_prev;
        // CKE_n unknown
        let Some(cke_hi) = cke_cur else {
            self.viol(c, Rule::x_cmd, "CKE_n is X/Z");
            return;
        };
        self.ch[c].cke_prev = cke_hi;
        let cadt = self.ch[c].cadt != 0;
        let mode = self.ch[c].mode;
        // CA after command address bus inversion (§4.2)
        let cabi_on = self.ch[c].mr.cabi();
        let inv = |fr: &Frame| -> u16 {
            if cabi_on && fr.cabi_n == Some(false) { !fr.ca & 0x7FF } else { fr.ca }
        };
        let (rca, fca) = (inv(&r), inv(&f));
        // mask cycles of WDM / WSM carry data on CA, not a command
        if cycle < self.ch[c].ca_busy_until {
            self.capture_mask(c, rca, fca, r.ca_unk | f.ca_unk);
            // the mask cycles are not decoded; a CKE_n high (power down) here is a violation of CKE(access)
            if cke_hi {
                self.viol(c, Rule::CKE_access, "CKE_n HIGH during the mask cycles of a masked WRITE");
            }
            return;
        }
        // power-down / self refresh states: the CA are don't care except the NOP window after entry
        if let Mode::PowerDown { .. } | Mode::SelfRefresh { .. } = mode {
            self.in_low_power(c, cke_hi, rca, fca, &r, &f);
            return;
        }
        // X on the command / address pins
        let mask = if self.cfg.density.has_ca10() { 0x7FF } else { 0x3FF };
        if !cadt && (r.ca_unk | f.ca_unk) & mask != 0 && !(cke_hi && cke_prev) {
            if self.cfg.options.strict_x && self.cycle > self.ch[c].first_ck_cycle.unwrap_or(0) + self.tim.nck("tINIT3") as u64 {
                self.viol(c, Rule::x_cmd, "X/Z on CA[9:0] at a CK edge");
            }
            return;
        }
        if cabi_on && (r.cabi_n.is_none() || f.cabi_n.is_none()) && !cadt && self.cycle > 200 {
            self.viol(c, Rule::x_cmd, "CABI_n is X/Z while CABI is enabled");
        }
        let ctx = Ctx { cke_prev, cke: cke_hi, cadt, rfm_required: false };
        let cmd = if cadt { self.decode_cadt(c, rca, fca, ctx) } else { decode(rca, fca, ctx) };
        if !matches!(cmd, Cmd::Nop) {
            self.tr(format!("ch{c} {} ({:?})", cmd.abbr(), cmd));
        }
        self.ch[c].raw = Some((r, f));
        self.dispatch(c, cmd, r.t, rca, fca);
    }

    /// An auto precharge (RDA / WRA) that has started by now closes its bank (Table 51: the bank is idle again once tRP has run, tracked by `idle_at`).
    fn settle_auto_precharge(&mut self, c: usize) {
        let cycle = self.cycle;
        for bk in self.ch[c].banks.iter_mut() {
            if bk.open
                && let Some(a) = bk.ap_at
                && cycle >= a
            {
                bk.open = false;
                bk.last_pre = Some(a);
                bk.ap_at = None;
            }
        }
    }

    fn decode_cadt(&mut self, _c: usize, r: u16, f: u16, ctx: Ctx) -> Cmd {
        // second CKE_n HIGH cycle of CA training: an MR15 MRS (R-edge evaluated only: §6.15)
        if ctx.cke_prev && ctx.cke {
            if (r >> 8) & 3 == 3 && (r >> 4) & 0xF == 15 {
                return Cmd::Mrs { mr: 15, op: r & 0xF };
            }
            return Cmd::Nop;
        }
        decode(r, f, ctx)
    }

    pub(crate) fn dispatch(&mut self, c: usize, cmd: Cmd, t_r: u64, rca: u16, fca: u16) {
        let cycle = self.cycle;
        if self.ch[c].cadt != 0 {
            match cmd {
                Cmd::Cat => self.cat_capture(c, rca, fca),
                Cmd::Mrs { mr: 15, op } => self.mrs(c, 15, op),
                _ => {}
            }
            return;
        }
        match cmd {
            Cmd::Nop => return,
            Cmd::Cat => {
                self.viol(c, Rule::cat_cmd, "CAT command outside CA training mode");
                return;
            }
            Cmd::Illegal => {
                self.viol(c, Rule::cmd_illegal, format!("CA pattern {rca:011b} / {fca:011b} is not in the truth table"));
                return;
            }
            _ => {}
        }
        // --- checks common to every command
        self.common_checks(c, &cmd);
        match cmd {
            Cmd::Mrs { mr, op } => self.mrs(c, mr, op),
            Cmd::Act { bank, row } => self.act(c, bank, row),
            Cmd::Rd { bank, col, ap, ce } => self.rd(c, Col { bank, col, ap, ce }, t_r),
            Cmd::Wr { kind, bank, col, ap, ce } => self.wr(c, kind, Col { bank, col, ap, ce }, t_r),
            Cmd::Rdtr { ce } => self.rdtr(c, ce, t_r),
            Cmd::Wrtr { ce } => self.wrtr(c, ce, t_r),
            Cmd::Ldff { burst, d } => self.ldff(c, burst, d),
            Cmd::Pre { bank } => self.pre(c, bank),
            Cmd::Ref { bank, rfm: _ } => self.refresh(c, bank),
            Cmd::Pde => self.pde(c),
            Cmd::Sre => self.sre(c),
            Cmd::CkeExit => {
                // outside power-down / self refresh (the CKE_n pull low of initialization)
            }
            _ => {}
        }
        self.ch[c].last_cmd_nonnop = Some(cycle);
    }

    fn common_checks(&mut self, c: usize, cmd: &Cmd) {
        let cycle = self.cycle;
        if matches!(cmd, Cmd::CkeExit) {
            return;
        }
        // tINIT3: 100 stable clocks before the first command
        if let Some(fc) = self.ch[c].first_ck_cycle {
            let n = self.tim.nck("tINIT3");
            if self.ch[c].first_cmd_cycle.is_none() {
                self.ch[c].first_cmd_cycle = Some(cycle);
                self.need(c, Rule::tINIT3, Some(fc), n, "first command");
            }
        }
        // tMOD after MRS (any non-MRS command), tMRD between MRS
        if let Some(m) = self.ch[c].last_mrs {
            let is_mrs = matches!(cmd, Cmd::Mrs { .. });
            if is_mrs {
                let n = self.tim.nck("tMRD");
                let n = if matches!(self.ch[c].last_mrs_reg, 1 | 8 | 15) { self.tim.nck("tMOD") } else { n };
                self.need(c, Rule::tMRD, Some(m), n, "MRS to MRS");
            } else {
                let n = self.tim.nck("tMOD");
                self.need(c, Rule::tMOD, Some(m), n, "MRS to command");
            }
        }
        // exits
        if let Some((ec, sr)) = self.ch[c].exit_cycle {
            if sr {
                let n = self.tim.nck("tXS");
                self.need(c, Rule::tXS, Some(ec), n, "self refresh exit to command");
            } else {
                let n = self.tim.nck("tXP");
                self.need(c, Rule::tXP, Some(ec), n, "power-down exit to command");
            }
        }
        // refresh in progress. PDE / SRE are NOP encodings with CKE_n pulled low (Table 30), not commands: after REFab they are limited by tREFPDE
        // (low_power_entry_checks), not by tKO / tRFC.
        let nop_encoding = matches!(cmd, Cmd::Nop | Cmd::Pde | Cmd::Sre);
        // the tKO window is the first part of the tRFCab window: a command inside it is reported once, as tKO (the more specific rule)
        // The training commands are the exception the standard names for REFab (§6.2: allowed at tREFTR, MR5 OP2 = 0): tREFTR governs them.
        let training = matches!(cmd, Cmd::Ldff { .. } | Cmd::Rdtr { .. } | Cmd::Wrtr { .. });
        let train_ok = training && !self.ch[c].mr.lp3();
        let in_ko = self.ch[c].ko_until.is_some_and(|k| cycle < k) && !nop_encoding && !train_ok;
        if in_ko {
            self.viol(c, Rule::tKO, format!("{} within tKO of REFab (only NOP allowed)", cmd.abbr()));
        }
        if let Some(b) = self.ch[c].ref_busy_until
            && cycle < b
            && !nop_encoding
            && !in_ko
        {
            let lp3 = self.ch[c].mr.lp3();
            if training && !lp3 {
                let n = self.tim.nck("tREFTR");
                let since = self.ch[c].last_refab;
                self.need(c, Rule::tREFTR, since, n, "REFab to training command");
            } else if matches!(cmd, Cmd::Mrs { mr: 3, .. }) && !lp3 {
                // temperature readout during REFab is vendor specific (MR5 OP2 = 0)
            } else {
                self.viol(c, Rule::tRFC, format!("{} during REFab (tRFCab)", cmd.abbr()));
            }
        }
        // initialization: array and refresh commands before MRS / two REFab
        if self.ch[c].n_refab_init < 2 && matches!(cmd, Cmd::Act { .. } | Cmd::Rd { .. } | Cmd::Wr { .. } | Cmd::Pre { .. }) {
            self.viol(c, Rule::init_order, format!("{} before the initialization sequence (MRS, two REFab) is complete", cmd.abbr()));
        }
    }

    fn capture_mask(&mut self, c: usize, rca: u16, fca: u16, _unk: u16) {
        let Some(id) = self.ch[c].mask_pending else { return };
        let cycle = self.cycle;
        let busy_end = self.ch[c].ca_busy_until;
        if let Some(b) = self.ch[c].wr_bursts.iter_mut().find(|b| b.id == id) {
            let got = b.mask_got;
            let bst = (rca & 0xFF) | ((fca & 0xFF) << 8); // BST[7:0] at the rising edge, BST[15:8] at the falling edge
            match b.kind {
                WKind::Wdm => {
                    b.mask = [bst, bst];
                }
                WKind::Wsm => {
                    let byte = got as usize;
                    if byte < 2 {
                        b.mask[byte] = bst;
                    }
                }
                WKind::Wom => {}
            }
            b.mask_got += 1;
            b.mask_cycles_left = b.mask_cycles_left.saturating_sub(1);
        }
        if cycle + 1 >= busy_end {
            self.ch[c].mask_pending = None;
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- MRS

    pub(crate) fn mrs(&mut self, c: usize, mr: u8, op: u16) {
        let cycle = self.cycle;
        // all banks idle
        for b in 0..16 {
            let bk = self.ch[c].banks[b];
            if bk.open || bk.idle_at.is_some_and(|i| i > cycle) {
                self.viol(c, Rule::state, format!("MRS with bank {b} not idle"));
                break;
            }
        }
        if self.ch[c].wr_bursts.iter().any(|b| !b.lanes.iter().all(|l| !l.active || l.done)) || cycle < self.ch[c].rd_end {
            self.viol(c, Rule::state, "MRS while a burst is in progress");
        }
        self.ch[c].last_mrs = Some(cycle);
        self.ch[c].last_mrs_reg = mr;
        let mr_us = mr as usize;
        // MRE: MRS to MR0-MR14 blocked for a channel (MR15 OP0 = channel A, OP1 = channel B)
        if mr != 15 && self.ch[c].mr.bit(15, c as u32) {
            self.tr(format!("MRS MR{mr} blocked by MR15 MRE{}", if c == 0 { "A" } else { "B" }));
            return;
        }
        if mr == 13 || mr == 14 {
            self.viol(c, Rule::MR_reserved, format!("MRS to vendor register MR{mr}"));
            return;
        }
        let old = self.ch[c].mr.op[mr_us];
        let mut op = op & 0xFFF;
        self.ch[c].mrs_since_reset += 1;
        // self-clearing bits
        let pll_reset = mr == 1 && (op >> 11) & 1 == 1;
        if mr == 1 {
            op &= !(1 << 11);
        }
        self.ch[c].mr.op[mr_us] = op;
        self.ch[c].mr.written[mr_us] = true;
        self.mrs_checks(c, mr, old, op);
        // side effects
        match mr {
            1 => {
                if pll_reset || (old ^ op) & (1 << 7) != 0 {
                    self.ch[c].pll_toggle_cycle = Some(cycle);
                    if self.ch[c].wck2ck_in {
                        self.ch[c].train_pll_reset_cycle = Some(cycle);
                    }
                }
            }
            3 => self.info_readout(c, old, op),
            4 => {
                if (old ^ op) & 0xE0F != 0 {
                    self.ch[c].vref_edc_undef_until_ps = self.t_now + self.tim.ps("tMOD");
                }
            }
            6 | 9 => {
                let n = self.tim.ps("tVREFD");
                self.ch[c].vref_until_ps = self.t_now + n;
            }
            7 => {
                if (old ^ op) & (1 << 6) != 0 {
                    self.ch[c].vref_until_ps = self.t_now + self.tim.ps("tVREFC2");
                }
                if (old ^ op) & (1 << 7) != 0 {
                    self.ch[c].vref_until_ps = self.t_now + self.tim.ps("tVREFD2");
                }
            }
            10 => {
                if (old ^ op) & 0xF == 0xF {
                    // VREFC offset change
                }
                if (old ^ op) & 0xF != 0 {
                    self.ch[c].vref_until_ps = self.t_now + self.tim.ps("tVREFC");
                }
                if (old ^ op) & (1 << 8) != 0 {
                    self.wck2ck_change(c, op & (1 << 8) != 0);
                }
            }
            15 => self.mr15(c, old, op),
            _ => {}
        }
        // a change of the WCK related registers invalidates the WCK2CK training
        let retrain = match mr {
            0 => (old ^ op) & 0x7F != 0 || false,
            8 => (old ^ op) & (1 << 8) != 0,
            12 => (old ^ op) & (1 << 3) != 0,
            4 => (old ^ op) & 0x1F0 != 0 && false,
            10 => (old ^ op) & (1 << 9) != 0,
            7 => (old ^ op) & 1 != 0 || (old ^ op) & (1 << 2) != 0,
            _ => false,
        } || (mr == 1 && (old ^ op) & (1 << 7) != 0);
        if retrain && mr != 10 {
            // WCK2CK training must be redone (§5.3): reads and writes are not allowed until then
            if self.ch[c].synced {
                self.tr(format!("MR{mr} change invalidates WCK2CK training"));
            }
            self.ch[c].synced = false;
        } else if mr == 10 && (old ^ op) & (1 << 9) != 0 {
            self.ch[c].synced = false;
        }
    }

    fn mrs_checks(&mut self, c: usize, mr: u8, old: u16, op: u16) {
        let fck = 1e6 / self.cfg.tck_ps as f64;
        let m = self.ch[c].mr.clone();
        match mr {
            0 => {
                if (op >> 7) & 1 == 1 {
                    self.viol(c, Rule::MR_reserved, "MR0 OP7 test mode");
                }
                if let Some(wr) = m.wr() {
                    let need = self.tim.nck("tWR");
                    if wr < need {
                        self.viol(c, Rule::MR_WR, format!("WR = {wr} < RU(tWR/tCK) = {need}"));
                    }
                }
            }
            3 => {
                if m.wr_scale().is_none() {
                    self.viol(c, Rule::MR_reserved, "MR3 OP[9:8] = 11 (RFU)");
                }
                let (en, ccdl) = m.bank_groups();
                if en && ccdl == 3 && fck > self.tim.fmax_mhz("fCKBG3") {
                    self.viol(c, Rule::tCCDL3_fmax, format!("tCCDL = 3 tCK at {fck:.0} MHz > fCKBG3"));
                }
                if let Some(wr) = m.wr()
                    && wr < self.tim.nck("tWR")
                {
                    self.viol(c, Rule::MR_WR, format!("WR = {wr} < RU(tWR/tCK)"));
                }
            }
            5 => {
                if m.lp1() && fck > self.tim.fmax_mhz("fCKLP1") {
                    self.viol(c, Rule::fCKLP1, format!("LP1 at {fck:.0} MHz"));
                }
                let ras = m.ras();
                if ras != 0 && ras < self.tim.nck("tRAS") {
                    self.viol(c, Rule::MR_combination, format!("MR5 RAS = {ras} < RU(tRAS/tCK)"));
                }
            }
            2 => {
                if m.rdqs() && fck > self.tim.fmax_mhz("fCKRDQS") {
                    self.viol(c, Rule::fCKRDQS, format!("RDQS mode at {fck:.0} MHz"));
                }
            }
            7 => {
                if m.wck_ap_balls() && fck > self.tim.fmax_mhz("fCKPIN") {
                    self.viol(c, Rule::fCKPIN, format!("WCK2CK alignment at the balls at {fck:.0} MHz"));
                }
                if m.half_vrefc() && fck > self.tim.fmax_mhz("fCKVREFC2") {
                    self.viol(c, Rule::fCKVREFC2, format!("half VREFC at {fck:.0} MHz"));
                }
                if m.half_vrefd() && fck > self.tim.fmax_mhz("fCKVREFD2") {
                    self.viol(c, Rule::fCKVREFD2, format!("half VREFD at {fck:.0} MHz"));
                }
                if m.autosync() && fck > self.tim.fmax_mhz("fCKAUTOSYNC") {
                    self.viol(c, Rule::fCKAUTOSYNC, format!("WCK2CK auto synchronization at {fck:.0} MHz"));
                }
                if m.lf_mode() && fck > self.tim.fmax_mhz("fCKLF") {
                    self.viol(c, Rule::fCKLF, format!("low frequency mode at {fck:.0} MHz"));
                }
            }
            8 if (old ^ op) & (1 << 7) != 0 && self.ch[c].pb_mask != 0 => {
                self.viol(c, Rule::REFpb_mr8, "MR8 OP7 changed in the middle of a REFpb / REFp2b set");
            }
            4 | 12 if m.crcwl().is_none() => self.viol(c, Rule::MR_CRCWL, "CRCWL code is RFU"),
            _ => {}
        }
    }

    // ----------------------------------------------------------------------------------------------------------- ACT / PRE

    fn rows_ok(&self, row: u32) -> bool {
        let x8 = self.rst.straps.x8;
        let max = self.cfg.density.rows_x16() * if x8 && self.cfg.density != crate::config::Density::Gb8 { 2 } else { 1 };
        row < max
    }

    pub(crate) fn act(&mut self, c: usize, bank: u8, row: u32) {
        let cycle = self.cycle;
        let b = bank as usize;
        let bk = self.ch[c].banks[b];
        if !self.rows_ok(row) {
            self.viol(c, Rule::state, format!("ACTIVATE row {row} is not present at this density"));
        }
        if bk.open {
            if let Some(a) = bk.ap_at {
                if cycle < a {
                    self.viol(c, Rule::state, format!("ACTIVATE bank {b} while an auto precharge is pending"));
                }
            } else {
                self.viol(c, Rule::state, format!("ACTIVATE bank {b} with a row already active"));
            }
        }
        if let Some(i) = bk.idle_at
            && cycle < i
        {
            let n = self.tim.nck("tRP");
            self.viol(c, Rule::tRP, format!("ACTIVATE bank {b} {} clocks before the precharge completes (tRP = {n})", i - cycle));
        }
        let trc = self.tim.nck("tRC");
        self.need(c, Rule::tRC, bk.last_act, trc, "ACTIVATE to ACTIVATE same bank");
        // tRRD / tFAW
        let (bg_en, _) = self.ch[c].mr.bank_groups();
        let g = bg_of(bank);
        let (rl, rs) = (self.tim.nck("tRRDL"), self.tim.nck("tRRDS"));
        if bg_en {
            let same = self.ch[c].last_act_bg[g];
            self.need(c, Rule::tRRDL, same, rl, "ACTIVATE to ACTIVATE same bank group");
            for og in 0..4 {
                if og != g {
                    let o = self.ch[c].last_act_bg[og];
                    self.need(c, Rule::tRRDS, o, rs, "ACTIVATE to ACTIVATE different bank group");
                }
            }
        } else {
            let any = self.ch[c].last_act_any;
            self.need(c, Rule::tRRDS, any, rs, "ACTIVATE to ACTIVATE");
        }
        let faw = self.tim.nck("tFAW");
        #[cfg(feature = "mutation")]
        let faw = ((faw as i64) + crate::mutation::rule_delta("tFAW")).max(0) as u32;
        let hist = &self.ch[c].act_hist;
        if hist.len() >= 4 {
            let first = hist[hist.len() - 4];
            if cycle < first + faw as u64 {
                self.viol(c, Rule::tFAW, format!("5th ACTIVATE within tFAW ({faw} clocks): {} clocks after the 1st", cycle - first));
            }
        }
        // refresh interplay
        if let Some(rb) = self.ch[c].ref_busy_until
            && cycle < rb
            && !self.ch[c].ko_until.is_some_and(|k| cycle < k)
        {
            // (inside tKO the command is already reported as tKO)
            self.viol(c, Rule::tRFC, "ACTIVATE during REFab (tRFCab)");
        }
        if let Some(rb) = bk.ref_until
            && cycle < rb
        {
            self.viol(c, Rule::tRFC, format!("ACTIVATE bank {b} during its per-bank refresh (tRFCpb)"));
        }
        let rr = self.tim.nck("tRREFD");
        self.need(c, Rule::tRREFD, self.ch[c].last_pb, rr, "REFpb/REFp2b to ACTIVATE");
        // state update
        let bk = &mut self.ch[c].banks[b];
        bk.open = true;
        bk.row = row;
        bk.last_act = Some(cycle);
        bk.tainted = false;
        bk.ap_at = None;
        bk.idle_at = None;
        bk.last_rd = None;
        bk.last_wr = None;
        let ch = &mut self.ch[c];
        ch.last_act_any = Some(cycle);
        ch.last_act_bg[g] = Some(cycle);
        ch.act_hist.push_back(cycle);
        while ch.act_hist.len() > 4 {
            ch.act_hist.pop_front();
        }
    }

    pub(crate) fn pre(&mut self, c: usize, bank: Option<u8>) {
        let cycle = self.cycle;
        let targets: Vec<usize> = match bank {
            Some(b) => vec![b as usize],
            None => (0..16).collect(),
        };
        let ppd = self.tim.nck("tPPD");
        self.need(c, Rule::tPPD, self.ch[c].last_pre_any, ppd, "PRECHARGE to PRECHARGE");
        let (bg_en, _) = self.ch[c].mr.bank_groups();
        let wl = self.ch[c].mr.wl() as u64;
        let wr_nck = self.wr_nck(c) as u64;
        for b in targets {
            let bk = self.ch[c].banks[b];
            if !bk.open && bank.is_some() && bk.idle_at.is_none_or(|i| i <= cycle) {
                // PREpb to an idle bank is a NOP for that bank (Table 53 note 7); nothing to check
                continue;
            }
            if !bk.open {
                continue;
            }
            let tras = self.tim.nck("tRAS");
            self.need(c, Rule::tRAS, bk.last_act, tras, "ACTIVATE to PRECHARGE");
            let rtp = if bg_en { self.tim.nck("tRTPL") } else { self.tim.nck("tRTPS") };
            self.need(c, Rule::tRTP, bk.last_rd, rtp, "READ to PRECHARGE");
            if let Some(w) = bk.last_wr {
                let n = (wl + 2 + wr_nck) as u32;
                #[cfg(feature = "mutation")]
                let n = ((n as i64) + crate::mutation::rule_delta("tWR")).max(0) as u32;
                if cycle < w + n as u64 {
                    self.viol(c, Rule::tWR, format!("PRECHARGE {} clocks after WRITE, WL + BL/8 + tWR = {n}", cycle - w));
                }
            }
            let trp = self.tim.nck("tRP");
            let bk = &mut self.ch[c].banks[b];
            bk.open = false;
            bk.last_pre = Some(cycle);
            bk.idle_at = Some(cycle + trp as u64);
            bk.ap_at = None;
        }
        self.ch[c].last_pre_any = Some(cycle);
    }

    /// tWR in clocks as the device honours it: the programmed WR (scaled), at least RU(tWR/tCK).
    pub(crate) fn wr_nck(&self, c: usize) -> u32 {
        let need = self.tim.nck("tWR");
        self.ch[c].mr.wr().map_or(need, |w| w.max(need)).min(255).max(need)
    }

    // ------------------------------------------------------------------------------------------------------ refresh / power

    pub(crate) fn refresh(&mut self, c: usize, bank: Option<u8>) {
        let cycle = self.cycle;
        let t = self.t_now;
        match bank {
            None => {
                // REFab: all banks idle
                for b in 0..16 {
                    let bk = self.ch[c].banks[b];
                    if bk.open {
                        self.viol(c, Rule::state, format!("REFab with bank {b} active"));
                        break;
                    }
                    if let Some(i) = bk.idle_at
                        && cycle < i
                    {
                        self.viol(c, Rule::tRP, format!("REFab {} clocks before bank {b} finishes its precharge", i - cycle));
                        break;
                    }
                    if let Some(r) = bk.ref_until
                        && cycle < r
                    {
                        self.viol(c, Rule::tRFC, format!("REFab during the per-bank refresh of bank {b}"));
                        break;
                    }
                }
                let rfc = self.tim.row("tRFCab").and_then(|r| r.min).map_or(1, |x| x.nck);
                self.need(c, Rule::tRFC, self.ch[c].last_refab, rfc, "REFab to REFab");
                let rr = self.tim.nck("tRREFD");
                self.need(c, Rule::tRREFD, self.ch[c].last_pb, rr, "REFpb to REFab");
                // postponement accounting
                let trefi = self.tim.max("tREFI").ps;
                let hist = &mut self.ch[c].refab_hist;
                hist.push_back(t);
                while hist.len() > 10 {
                    hist.pop_front();
                }
                if hist.len() >= 10 && t - hist[hist.len() - 10] < trefi {
                    self.viol(c, Rule::tREFI_burst, "more than 9 REFab within tREFI");
                }
                let postpone_limit = lit("refi_postpone_mult", 9) as u64 * trefi;
                let postpone_gap = self.ch[c].last_refab_ps.map(|s| t.saturating_sub(s));
                if let Some(g) = postpone_gap
                    && g > postpone_limit
                    && !self.ch[c].used_pb
                {
                    self.viol(c, Rule::tREFI_postpone, format!("{g} ps between REFab, 9 x tREFI = {postpone_limit} ps"));
                }
                let ch = &mut self.ch[c];
                ch.last_refab = Some(cycle);
                ch.last_refab_ps = Some(t);
                ch.ref_busy_until = Some(cycle + rfc as u64);
                ch.ko_until = Some(cycle + self.tim0.nck("tKO") as u64);
                ch.pb_mask = 0;
                ch.n_refab_init += 1;
                for b in ch.banks.iter_mut() {
                    b.last_ref_ps = Some(t);
                }
                let ko = self.tim.nck("tKO");
                self.ch[c].ko_until = Some(cycle + ko as u64);
            }
            Some(bk0) => {
                self.ch[c].used_pb = true;
                let p2b = self.ch[c].mr.refp2b();
                let mut targets = vec![bk0 as usize];
                if p2b {
                    let partner = if self.ch[c].mr.p2br_msb() { bk0 ^ 8 } else { bk0 ^ 1 } as usize;
                    targets.push(partner);
                }
                let rfc = self.tim.row("tRFCpb").and_then(|r| r.min).map_or(1, |x| x.nck);
                for &b in &targets {
                    let bk = self.ch[c].banks[b];
                    if bk.open {
                        self.viol(c, Rule::state, format!("REFpb with bank {b} active"));
                    }
                    if let Some(i) = bk.idle_at
                        && cycle < i
                    {
                        self.viol(c, Rule::tRP, format!("REFpb {} clocks before bank {b} finishes its precharge", i - cycle));
                    }
                    if let Some(r) = bk.ref_until
                        && cycle < r
                    {
                        self.viol(c, Rule::tRFC, format!("REFpb bank {b} during its previous refresh"));
                    }
                    if (self.ch[c].pb_mask >> b) & 1 == 1 {
                        self.viol(c, Rule::REFpb_set, format!("bank {b} refreshed twice in one set"));
                    }
                }
                if let Some(rb) = self.ch[c].ref_busy_until
                    && cycle < rb
                {
                    self.viol(c, Rule::tRFC, "REFpb during REFab (tRFCab)");
                }
                let rr = self.tim.nck("tRREFD");
                self.need(c, Rule::tRREFD, self.ch[c].last_pb, rr, "REFpb to REFpb");
                // ACTIVATE to REFpb of a different bank: tRRD
                let (bg_en, _) = self.ch[c].mr.bank_groups();
                let g = bg_of(bk0);
                let lim = if bg_en && self.ch[c].last_act_bg[g] == self.ch[c].last_act_any { self.tim.nck("tRRDL") } else { self.tim.nck("tRRDS") };
                self.need(c, Rule::tRRDS, self.ch[c].last_act_any, lim, "ACTIVATE to REFpb");
                for &b in &targets {
                    let bkm = &mut self.ch[c].banks[b];
                    bkm.ref_until = Some(cycle + rfc as u64);
                    bkm.last_ref_ps = Some(t);
                    self.ch[c].pb_mask |= 1 << b;
                }
                self.ch[c].last_pb = Some(cycle);
                if self.ch[c].pb_mask == 0xFFFF {
                    self.ch[c].pb_mask = 0;
                    self.ch[c].pb_sets += 1;
                }
            }
        }
    }

    fn low_power_entry_checks(&mut self, c: usize, what: &str) {
        let cycle = self.cycle;
        let rd_end = self.ch[c].rd_end;
        let wr_end = self.ch[c].wr_end;
        if cycle < rd_end {
            self.viol(c, Rule::tRDSRE, format!("{what} {} clocks before read data and CRC are out", rd_end - cycle));
        }
        if cycle < wr_end {
            self.viol(c, Rule::tWRSRE, format!("{what} {} clocks before write data is in the array and CRC is out", wr_end - cycle));
        }
        let (a, p, r, m) = (self.tim.nck("tACTPDE"), self.tim.nck("tPREPDE"), self.tim.nck("tREFPDE"), self.tim.nck("tMOD"));
        let tref = self.tim.ps("tREFPDE").max(4 * self.tck());
        let rn = self.tim.ru(tref).max(r);
        self.need(c, Rule::tACTPDE, self.ch[c].last_act_any, a, "ACTIVATE to PDE/SRE");
        self.need(c, Rule::tPREPDE, self.ch[c].last_pre_any, p, "PRECHARGE to PDE/SRE");
        let lr = self.ch[c].last_refab.into_iter().chain(self.ch[c].last_pb).max();
        self.need(c, Rule::tREFPDE, lr, rn, "REF to PDE/SRE");
        let tmod = self.tim.nck("tMOD").max(m);
        self.need(c, Rule::tMRSPDE, self.ch[c].last_mrs, tmod, "MRS to PDE/SRE");
        // CKE_n low pulse width before entry
        let low = self.ch[c].cke_level_since[0];
        let tcke = self.tim.ps("tCKE");
        self.need_ps(c, Rule::tCKE, Some(low), tcke, "CKE_n LOW pulse before entry");
    }

    pub(crate) fn pde(&mut self, c: usize) {
        self.low_power_entry_checks(c, "PDE");
        let active = self.ch[c].banks.iter().any(|b| b.open);
        self.ch[c].mode = Mode::PowerDown { active };
        self.ch[c].pde_cycle = Some(self.cycle);
        self.ch[c].pde_ps = self.t_now;
        self.ch[c].cke_level_since[1] = self.t_now;
    }

    pub(crate) fn sre(&mut self, c: usize) {
        self.low_power_entry_checks(c, "SRE");
        let cycle = self.cycle;
        for b in 0..16 {
            let bk = self.ch[c].banks[b];
            if bk.open || bk.idle_at.is_some_and(|i| i > cycle) {
                self.viol(c, Rule::state, format!("SRE with bank {b} not idle"));
                break;
            }
        }
        let hib = self.ch[c].mr.hibernate();
        if hib {
            self.ch[c].mr.op[7] &= !2;
        }
        self.ch[c].mode = Mode::SelfRefresh { hib };
        self.ch[c].sre_cycle = Some(cycle);
        self.ch[c].sre_ps = self.t_now;
        self.ch[c].pb_mask = 0;
        self.ch[c].cke_level_since[1] = self.t_now;
        for l in 0..2 {
            self.lanes[c][l].force_out = false;
        }
    }

    /// Cycles in power-down / self refresh: the CA are don't care except the tCPDED NOP window; CKE_n low exits.
    fn in_low_power(&mut self, c: usize, cke_hi: bool, rca: u16, fca: u16, r: &Frame, f: &Frame) {
        let cycle = self.cycle;
        let mode = self.ch[c].mode;
        let entry = match mode {
            Mode::PowerDown { .. } => self.ch[c].pde_cycle.unwrap_or(0),
            _ => self.ch[c].sre_cycle.unwrap_or(0),
        };
        if cke_hi {
            let n = self.tim.nck("tCPDED");
            if cycle > entry && cycle <= entry + n as u64 {
                // NOP (1) and CABI_n HIGH required for tCPDED
                let nop = (rca >> 8) & 3 == 3 && (fca >> 8) & 3 == 3;
                let cabi_hi = r.cabi_n != Some(false) && f.cabi_n != Some(false);
                if !(nop && cabi_hi) || (r.ca_unk | f.ca_unk) & 0x300 != 0 {
                    self.viol(c, Rule::tCPDED, format!("not NOP(1) / CABI_n HIGH {} clocks after entry (tCPDED = {n})", cycle - entry));
                }
            }
            if self.ch[c].hib_low {
                // CKE_n is HIGH again after the LOW pulse that started the hibernate exit: the channel is in plain self refresh from here
                let (lo, hi) = (self.ch[c].cke_level_since[0], self.ch[c].cke_level_since[1]);
                let xhp = self.tim.ps("tXHP");
                if hi < lo + xhp {
                    self.viol(c, Rule::tXHP, format!("CKE_n LOW for {} ps to exit hibernate self refresh, tXHP = {xhp} ps", hi.saturating_sub(lo)));
                }
                self.ch[c].hib_low = false;
                self.ch[c].hib_rehigh_ps = Some(hi);
                self.ch[c].hib_exit_ps = Some(self.t_now);
                self.ch[c].mode = Mode::SelfRefresh { hib: false };
            }
            return;
        }
        // CKE_n low: exit (the NOP command with it)
        match mode {
            Mode::PowerDown { .. } => {
                let tcke = self.tim.ps("tCKE");
                self.need_ps(c, Rule::tCKE, Some(self.ch[c].cke_level_since[1]), tcke, "CKE_n HIGH pulse of power-down");
                let pde_ps = self.ch[c].pde_ps;
                let lim = self.tim.max("tPD").ps;
                if self.t_now > pde_ps + lim {
                    self.viol(c, Rule::tPD_max, format!("power-down lasted {} ps", self.t_now - pde_ps));
                }
                self.ch[c].mode = Mode::Normal;
                self.ch[c].exit_cycle = Some((cycle, false));
                if self.ch[c].mr.lp2() {
                    self.ch[c].synced = false;
                }
                self.ch[c].pde_cycle = None;
            }
            Mode::SelfRefresh { hib } => {
                let sre = self.ch[c].sre_cycle.unwrap_or(0);
                let sre_ps = self.ch[c].sre_ps;
                if hib {
                    // §7.20 Figure 100: the first CKE_n LOW starts the exit sequence (CKE_n HIGH again after tXHP, then at least tXSH in self refresh)
                    if !self.ch[c].hib_low {
                        let h = self.tim.ps("tHSRF");
                        self.need_ps(c, Rule::tHSRF, Some(sre_ps), h, "hibernate self refresh entry to exit");
                        self.ch[c].hib_low = true;
                    }
                    return;
                }
                let srx_min = self.tim.nck("tCKSRE") + self.tim.nck("tCKSRX");
                self.need(c, Rule::tCKESR, Some(sre), srx_min, "SRE to SRX (tCKSRE + tCKSRX)");
                if let Some(rh) = self.ch[c].hib_rehigh_ps.take() {
                    // after a hibernate exit tXSH supersedes tCKESR as the minimum time in self refresh
                    let xsh = self.tim.ps("tXSH");
                    self.need_ps(c, Rule::tXSH, Some(rh), xsh, "hibernate exit to self refresh exit");
                } else {
                    let esr = self.tim.ps("tCKESR");
                    if self.t_now < sre_ps + esr {
                        self.viol(c, Rule::tCKESR, format!("self refresh lasted {} ps, tCKESR = {esr} ps", self.t_now - sre_ps));
                    }
                }
                if self.ck_run < self.tim.nck("tCKSRX") as u64 && self.ck_run != 0 {
                    self.viol(c, Rule::tCKSRX, format!("CK stable for {} clocks before SRX, tCKSRX = {}", self.ck_run, self.tim.nck("tCKSRX")));
                }
                self.ch[c].mode = Mode::Normal;
                self.ch[c].exit_cycle = Some((cycle, true));
                self.ch[c].synced = false;
                self.ch[c].last_refab_ps = Some(self.t_now);
                for b in self.ch[c].banks.iter_mut() {
                    b.last_ref_ps = Some(self.t_now);
                }
                self.ch[c].sre_cycle = None;
            }
            Mode::Normal => {}
        }
    }

    // ---------------------------------------------------------------------------------------------------- column commands

    /// Common column-command checks: bank state, tRCD, tCCD, tWTR, bank-group rule, WCK2CK.
    fn col_checks(&mut self, c: usize, bank: u8, is_read: bool, masked: bool) -> bool {
        let cycle = self.cycle;
        let b = bank as usize;
        let bk = self.ch[c].banks[b];
        let mut tainted = false;
        if !bk.open {
            self.viol(c, Rule::state, format!("{} to bank {b} which is not active", if is_read { "READ" } else { "WRITE" }));
            tainted = true;
        } else if bk.ap_at.is_some() {
            self.viol(c, Rule::state, format!("{} to bank {b} during its auto precharge", if is_read { "READ" } else { "WRITE" }));
            tainted = true;
        }
        let (rule, name) = if is_read { (Rule::tRCDRD, "tRCDRD") } else { (Rule::tRCDWR, "tRCDWR") };
        let rcd = self.tim.nck(name);
        let before = self.viol_count();
        self.need(c, rule, bk.last_act, rcd, "ACTIVATE to column command");
        if self.viol_count() != before {
            tainted = true;
        }
        if let Some(rb) = bk.ref_until
            && cycle < rb
        {
            self.viol(c, Rule::tRFC, format!("column command to bank {b} during its per-bank refresh"));
        }
        let (bg_en, ccdl) = self.ch[c].mr.bank_groups();
        let tck_mhz = 1e6 / self.cfg.tck_ps as f64;
        if !bg_en && tck_mhz > self.tim.fmax_mhz("fCKBG") {
            self.viol(c, Rule::BG_required, format!("bank groups disabled at {tck_mhz:.0} MHz > fCKBG"));
        }
        let same_bg = bg_en && self.ch[c].last_col.is_some_and(|(_, lb, _, _)| bg_of(lb) == bg_of(bank));
        let ccd = if same_bg { ccdl } else { self.tim.nck("tCCDS") };
        let last = self.ch[c].last_col;
        // READ-READ and WRITE-WRITE (WRITE after READ: bus checked at the data; READ after WRITE: tWTR)
        if let Some((lc, _, lread, _)) = last
            && lread == is_read
        {
            self.need(c, Rule::tCCD, Some(lc), ccd, "column to column");
        }
        // internal WRITE to READ: WLmrs + BL/8 + RU(tWTR/tCK)
        if is_read && let Some((wc, wb)) = self.ch[c].last_wr {
            let same = bg_en && bg_of(wb) == bg_of(bank);
            let twtr = if same { self.tim.nck("tWTRL") } else { self.tim.nck("tWTRS") };
            let n = self.ch[c].mr.wl() + 2 + twtr;
            self.need(c, Rule::tWTR, Some(wc), n, "WRITE to READ");
        }
        // masked write after a write to the same bank: tCCDMW
        if !is_read && masked && let Some((wc, wb)) = self.ch[c].last_wr
            && wb == bank
        {
            let n = self.tim.nck("tCCDMW").max(ccd);
            self.need(c, Rule::tCCDMW, Some(wc), n, "masked WRITE after a WRITE to the same bank");
        }
        // WCK2CK trained and within the drift window
        self.wck_ready_check(c, if is_read { "READ" } else { "WRITE" });
        if self.ch[c].fifo.wptr != self.ch[c].fifo.rptr {
            self.viol(c, Rule::train_fifo, "READ/WRITE between LDFF/WRTR and the RDTR that reads the FIFO");
            self.ch[c].fifo.rptr = self.ch[c].fifo.wptr;
        }
        tainted
    }

    pub(crate) fn viol_count(&self) -> usize {
        self.viols.len()
    }

    pub(crate) fn rd(&mut self, c: usize, a: Col, t_r: u64) {
        let Col { bank, col, ap, ce } = a;
        let cycle = self.cycle;
        let tainted = self.col_checks(c, bank, true, false);
        if !ce && !self.rst.straps.pc_mode {
            self.viol(c, Rule::ce_2ch, "CE = L in two channel mode");
        }
        let b = bank as usize;
        if self.ch[c].mr.rl().is_none() {
            let code = self.ch[c].mr.rl_code();
            self.viol(c, Rule::MR_RL, format!("READ with RL code {code} (RFU)"));
        }
        let rl = self.ch[c].mr.rl().unwrap_or(9) as u64;
        let crcrl = self.ch[c].mr.crcrl() as u64;
        let crc = self.ch[c].mr.rdcrc() && !self.ch[c].mr.rdqs();
        let bk = self.ch[c].banks[b];
        let tainted = tainted || bk.tainted;
        if ce {
            self.sched_read(c, RdReq { bank, row: bk.row, col, crc_on: crc, crcrl, tainted, training: false }, t_r, rl);
            let end = cycle + rl + if crc { crcrl } else { 0 } + 2;
            self.ch[c].rd_end = self.ch[c].rd_end.max(end);
            self.read_bus_note(c, cycle + rl, cycle + rl + 2);
        }
        // state
        let (bg_en, _) = self.ch[c].mr.bank_groups();
        let rtp = if bg_en { self.tim.nck("tRTPL") } else { self.tim.nck("tRTPS") };
        let tras = self.tim.nck("tRAS");
        let trp = self.tim.nck("tRP");
        let bkm = &mut self.ch[c].banks[b];
        bkm.last_rd = Some(cycle);
        if ap && bkm.open {
            let start = (cycle + rtp as u64).max(bkm.last_act.unwrap_or(0) + tras as u64);
            bkm.ap_at = Some(start);
            bkm.idle_at = Some(start + trp as u64);
        }
        self.ch[c].last_col = Some((cycle, bank, true, false));
        self.ch[c].last_rd = Some(cycle);
    }

    pub(crate) fn wr(&mut self, c: usize, kind: WKind, a: Col, t_r: u64) {
        let Col { bank, col, ap, ce } = a;
        let cycle = self.cycle;
        let masked = kind != WKind::Wom;
        let tainted = self.col_checks(c, bank, false, masked);
        if !ce && !self.rst.straps.pc_mode {
            self.viol(c, Rule::ce_2ch, "CE = L in two channel mode");
        }
        let b = bank as usize;
        if self.ch[c].mr.wr().is_none() {
            let code = self.ch[c].mr.wr_code();
            self.viol(c, Rule::MR_WR, format!("WRITE with WR code {code} (RFU)"));
        }
        let wl = self.ch[c].mr.wl() as u64;
        let crcwl = self.ch[c].mr.crcwl().unwrap_or(10) as u64;
        let wrnck = self.wr_nck(c) as u64;
        let row = self.ch[c].banks[b].row;
        // bus: write data must not start while read data is still on the bus
        self.write_bus_check(c, cycle + wl);
        if ce {
            self.sched_write(c, WrReq { kind, bank, row, col, ap, tainted, training: false }, t_r, wl);
        }
        if kind.mask_cycles() > 0 {
            self.ch[c].ca_busy_until = cycle + 1 + kind.mask_cycles() as u64;
            self.ch[c].mask_pending = self.ch[c].wr_bursts.last().map(|b| b.id);
        }
        let end = cycle + wl + 2;
        self.ch[c].wr_data_end = self.ch[c].wr_data_end.max(end);
        let crc = self.ch[c].mr.wrcrc();
        let sre_end = (end + wrnck).max(if crc { cycle + wl + crcwl + 2 } else { 0 });
        self.ch[c].wr_end = self.ch[c].wr_end.max(sre_end);
        let tras = self.tim.nck("tRAS");
        let trp = self.tim.nck("tRP");
        let bkm = &mut self.ch[c].banks[b];
        bkm.last_wr = Some(cycle);
        bkm.last_wr_masked = masked;
        if ap && bkm.open {
            let start = (cycle + wl + 2 + wrnck).max(bkm.last_act.unwrap_or(0) + tras as u64);
            bkm.ap_at = Some(start);
            bkm.idle_at = Some(start + trp as u64);
        }
        self.ch[c].last_col = Some((cycle, bank, false, masked));
        self.ch[c].last_wr = Some((cycle, bank));
    }
}
