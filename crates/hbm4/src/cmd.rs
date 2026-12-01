// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command decode and execution: row and column buses (JESD270-4A §6.3.1-§6.3.4), bank timing, refresh, RFM/DRFM, mode registers, power modes.

use crate::device::{ActInfo, Device, Mode, RSlot, RowSt};
use crate::pins::{Bits, PinsIn};
use crate::rules::Rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Rnop,
    Act { pc: usize, sid: u32, ba: u32 },
    Prepb { pc: usize, sid: u32, ba: u32 },
    Preab { pc: usize },
    Refpb { pc: usize, sid: u32, ba: u32 },
    Rfmpb { pc: usize, sid: u32, ba: u32 },
    Refab { pc: usize, ecs: bool },
    Rfmab { pc: usize },
    Pde,
    Sre { ecs: bool },
    Reserved,
}

fn b(v: u64, i: u32) -> bool {
    (v >> i) & 1 == 1
}

/// Decode the first (rising) slot of the row bus (Table 33). `r` is R[9:0].
pub fn decode_row(r: u64) -> Row {
    let (r0, r1, r2, r3) = (b(r, 0), b(r, 1), b(r, 2), b(r, 3));
    let pc = r3 as usize;
    let (sid, ba) = (((b(r, 5) as u32) << 1) | b(r, 4) as u32, (r >> 6 & 0xf) as u32);
    match (r0, r1, r2) {
        (true, true, true) => {
            if r3 {
                Row::Rnop
            } else {
                Row::Reserved
            }
        }
        (true, true, false) => {
            if b(r, 8) {
                Row::Rfmab { pc }
            } else {
                Row::Refab { pc, ecs: !b(r, 4) }
            }
        }
        (true, false, false) => Row::Prepb { pc, sid, ba },
        (true, false, true) => Row::Preab { pc },
        (false, true, true) => Row::Act { pc, sid, ba },
        (false, true, false) => {
            if r3 {
                Row::Pde
            } else {
                Row::Sre { ecs: !b(r, 4) }
            }
        }
        (false, false, false) => Row::Refpb { pc, sid, ba },
        (false, false, true) => Row::Rfmpb { pc, sid, ba },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Col {
    Cnop,
    Rd { pc: usize, sid: u32, ba: u32, col: u32, ap: bool },
    Wr { pc: usize, sid: u32, ba: u32, col: u32, ap: bool },
    Mrs { ma: u8, op: u8 },
    Reserved,
}

/// Decode a column command from its rising (`r`) and falling (`f`) slots (Table 34).
pub fn decode_col(r: u64, f: u64) -> Col {
    let (c0, c1, c2, c3) = (b(r, 0), b(r, 1), b(r, 2), b(r, 3));
    let pc = b(r, 4) as usize;
    let sid = ((b(r, 6) as u32) << 1) | b(r, 5) as u32;
    let ba = (b(r, 7) as u32) | (((f & 7) as u32) << 1);
    let col = ((f >> 3) & 0x1f) as u32;
    match (c0, c1, c2) {
        (true, true, true) => Col::Cnop,
        (true, false, true) => Col::Rd { pc, sid, ba, col, ap: c3 },
        (true, false, false) => Col::Wr { pc, sid, ba, col, ap: c3 },
        (false, false, false) => {
            let ma = (c3 as u8) << 4 | (b(r, 7) as u8) | (((f & 7) as u8) << 1);
            let op = (((f >> 3) & 0x1f) as u8) | ((b(r, 4) as u8) << 5) | ((b(r, 5) as u8) << 6) | ((b(r, 6) as u8) << 7);
            Col::Mrs { ma, op }
        }
        _ => Col::Reserved,
    }
}

impl Device {
    /// bank index of (SID, BA) or None when invalid (Table 4 notes 5, 6, 8).
    pub(crate) fn bank_of(&self, sid: u32, ba: u32) -> Option<u32> {
        let h = self.cfg.stack.height();
        let sid = match h {
            4 => {
                if sid & 1 == 1 {
                    return None;
                }
                0
            }
            8 => sid & 1,
            12 => {
                if sid == 3 {
                    return None;
                }
                sid
            }
            _ => sid,
        };
        Some(sid << 4 | ba)
    }

    pub(crate) fn bg_of(&self, bank: u32) -> usize {
        (bank / 8) as usize
    }

    pub(crate) fn bank_or_report(&mut self, cmd: &'static str, sid: u32, ba: u32) -> Option<u32> {
        let r = self.bank_of(sid, ba);
        if r.is_none() {
            self.report_cmd(Rule::sid_invalid, Some(cmd), None, format!("SID {sid} invalid for a {}-High stack", self.cfg.stack.height()));
        }
        r
    }

    // ---------------------------------------------------------------- pin sampling
    pub(crate) fn track_ca(&mut self, p: &PinsIn) {
        let now = self.now;
        let cur = [p.r, p.c, p.apar, p.arfu];
        let prev = [self.ca_prev.0, self.ca_prev.1, self.ca_prev.2, self.ca_prev.3];
        let widths = [10u32, 8, 1, 1];
        let mut idx = 0usize;
        let mut changed = false;
        for k in 0..4 {
            let d = cur[k].diff(&prev[k], (1u64 << widths[k]) - 1);
            for i in 0..widths[k] {
                if (d >> i) & 1 == 1 {
                    changed = true;
                    let last = self.ca_pulse_t[idx + i as usize];
                    if self.mode == Mode::Normal && last != 0 && now - last < self.t.tcipw_fs {
                        let w = self.t.tcipw_fs;
                        self.report(Rule::tCIPW, None, format!("pin {} pulse {} fs < tCIPW {w} fs", idx + i as usize, now - last));
                    }
                    self.ca_pulse_t[idx + i as usize] = now;
                }
            }
            idx += widths[k] as usize;
        }
        if changed {
            if self.mode == Mode::Normal {
                // hold: a change within tIH after a sampling edge
                let tih = self.t.tih_fs;
                let tih = (tih as i64 + 1000 * self.mut_fs("tIH")).max(0) as u64;
                let bad = self.ca_samples.iter().any(|(s, _)| now > *s && now - *s < tih || now == *s && false);
                if bad {
                    self.report(Rule::tIH, None, format!("command/address pin changed < tIH ({tih} fs) after a CK edge"));
                }
            }
            self.ca_change_t = now;
        }
        while self.ca_samples.front().is_some_and(|(s, _)| now.saturating_sub(*s) > 4 * self.tck()) {
            self.ca_samples.pop_front();
        }
        self.ca_prev = (p.r, p.c, p.apar, p.arfu);
    }

    #[cfg(feature = "mutation")]
    pub(crate) fn mut_fs(&self, rule: &str) -> i64 {
        crate::mutation::rule_delta(rule)
    }

    #[cfg(not(feature = "mutation"))]
    pub(crate) fn mut_fs(&self, _rule: &str) -> i64 {
        0
    }

    pub(crate) fn sample_slot(&mut self, rising: bool, p: &PinsIn) {
        let now = self.now;
        match self.mode {
            Mode::Reset => return,
            Mode::InitPd => return self.init_slot(rising, p),
            _ => {}
        }
        let in_pd = matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh);
        let shallow = in_pd && self.hc >= self.pd_cmds_until_hc;
        self.pd_clock_edges += 1;
        // the AWORD MISR modes turn the command decode off (§6.8.2 d)
        if in_pd && self.lb.aw_en {
            return self.lb_aword_edge(rising, p);
        }
        // clock restart after a stop inside power-down / self refresh: valid clocks needed (tCKPDE / tCKSRE checked at stop, tCKPDX / tCKSRX at exit)
        if self.mode == Mode::Normal || !shallow {
            // setup
            let need = (self.t.tis_fs as i64 + 1000 * self.mut_fs("tIS")).max(0) as u64;
            if now - self.ca_change_t < need && self.ca_change_t != 0 {
                self.report(Rule::tIS, None, format!("command/address changed {} fs before the CK edge < tIS {need} fs", now - self.ca_change_t));
            }
            self.ca_samples.push_back((now, self.hc));
        }
        if self.mode == Mode::Normal || !shallow {
            if !p.r.is_known(0x3ff) || !p.c.is_known(0xff) || !p.apar.is_known(1) || !p.arfu.is_known(1) {
                self.report(Rule::x_cmd, None, "R, C, APAR or ARFU is X/Z".into());
            }
            self.check_ca_parity(rising, p);
        }
        if shallow {
            // only R0 matters: LOW holds the mode, HIGH exits
            let mut exited = false;
            if rising {
                match p.r.get(0) {
                    Some(true) => {
                        self.exit_pd(p);
                        exited = true;
                    }
                    Some(false) => {}
                    None => self.report(Rule::x_cmd, None, "R0 is X/Z in power-down / self refresh".into()),
                }
            }
            // the DWORD loopback modes read the column bus here (§6.8.2 c): RD, WR, CNOP and a few MRS
            if self.lb_dword() && !exited {
                if !p.c.is_known(0xff) {
                    self.report(Rule::x_cmd, None, "column bus unknown at a CK edge in a DWORD loopback mode".into());
                    self.col_r = None;
                } else if rising {
                    self.col_r = Some((now, p.c.val, 0, 0));
                    self.col_hc = self.hc;
                } else if let Some((t_r, c_r, _, _)) = self.col_r.take() {
                    let col_hc = self.col_hc;
                    self.lb_col_slot(t_r, col_hc, c_r, p.c.val);
                }
            }
            return;
        }
        let rr = if p.r.unk != 0 { p.r.val & !p.r.unk } else { p.r.val };
        let cc = if p.c.unk != 0 { p.c.val & !p.c.unk } else { p.c.val };
        // ---- row bus
        self.row_slot(rising, rr, p);
        // ---- column bus
        if rising {
            self.col_r = Some((now, cc, 0, 0));
            self.col_hc = self.hc;
        } else if let Some((t_r, c_r, _, _)) = self.col_r.take() {
            let col_hc = self.col_hc;
            self.col_slot(t_r, col_hc, c_r, cc);
        }
        if rising {
            self.maintenance();
        }
    }

    pub(crate) fn check_ca_parity(&mut self, rising: bool, p: &PinsIn) {
        if !self.parity_active() || p.r.unk != 0 || p.c.unk != 0 || p.apar.unk != 0 || p.arfu.unk != 0 {
            return;
        }
        let ones = p.r.val.count_ones() + p.c.val.count_ones() + p.apar.val.count_ones() + p.arfu.val.count_ones();
        if ones % 2 == 1 {
            self.report(Rule::ca_parity, None, format!("odd parity on the {} edge", if rising { "rising" } else { "falling" }));
            let cyc_t = if rising { self.now } else { self.last_rise_t.unwrap_or(self.now) };
            let start = cyc_t + self.t.tparac / 2 * self.tck();
            let end = start + self.tck();
            match self.aerr_win.back_mut() {
                Some(w) if w.0 == start => {}
                Some(w) if w.1 >= start => w.1 = end,
                _ => self.aerr_win.push_back((start, end)),
            }
        }
    }

    pub(crate) fn parity_active(&self) -> bool {
        self.mr.capar() || self.parity_off_at_hc.is_some_and(|h| self.hc < h)
    }

    // ---------------------------------------------------------------- initialization slots (§4.1)
    fn init_slot(&mut self, rising: bool, p: &PinsIn) {
        let now = self.now;
        if self.init_edge_check {
            self.init_edge_check = false;
            // first CK edge after RESET_n HIGH: R[3:0] = PDE, C[2:0] = CNOP for tINIT7 before the clock toggles
            let pde = p.r.field(0, 4);
            let cnop = p.c.field(0, 3);
            let held = now.saturating_sub(self.ca_change_t) >= self.lit("tINIT7", g_tinit7()) * self.tck();
            if !(pde == Bits::known(0b1010) && cnop == Bits::known(0b111)) || !held {
                self.report(Rule::tINIT7, None, format!("R[3:0]/C[2:0] not at PDE/CNOP for 2 nCK before CK toggles (held {} fs)", now.saturating_sub(self.ca_change_t)));
            }
            self.rise_run = 0;
        }
        if !rising {
            return;
        }
        if p.r.get(0) == Some(true) && p.r.field(0, 4) == Bits::known(0b1111) {
            // PDX: the end of the initialization power-down
            let init3 = self.lit_fs("tINIT3", self.cfg.options.fast_init.map_or(crate::generated::TINIT3_MS as u64 * 1_000_000_000_000, |f| f.1));
            let since = now - self.init_t0_fs;
            if since < init3 {
                self.report(Rule::tINIT3, None, format!("PDX {since} fs after RESET_n HIGH < tINIT3 {init3} fs"));
            }
            if self.rise_run < self.lit("tINIT4", crate::generated::TINIT4_NCK as u64) {
                self.report(Rule::tINIT4, None, format!("only {} stable CK clocks before R[3:0] HIGH < tINIT4", self.rise_run));
            }
            self.mode = Mode::Normal;
            self.init_pdx_t = Some(now);
            self.xp_until_hc = self.hc + self.t.txp;
            self.init_t0_fs = now;
            self.reset_refresh_clock();
        }
    }

    fn reset_refresh_clock(&mut self) {
        let now = self.now;
        for pc in 0..2 {
            for bk in self.pcs[pc].banks.iter_mut() {
                bk.last_ref_fs = now;
            }
        }
    }

    // ---------------------------------------------------------------- row bus
    fn row_slot(&mut self, rising: bool, r: u64, p: &PinsIn) {
        let _hc = self.hc;
        if matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh) && r & 0xf == 0b1010 {
            self.row_st = RowSt::Idle;
            return;
        }
        let st = self.row_st;
        self.row_st = RowSt::Idle;
        let reserved = |s: &mut Device, why: &str| s.report(Rule::cmd_reserved, None, format!("row bus: {why} (R = {:#05x})", r));
        if rising {
            self.rslot = RSlot::Rnop;
        }
        match st {
            RowSt::ActP3(info) if rising => {
                if r & 3 != 3 {
                    self.report_cmd(Rule::act_second, Some("ACT"), None, format!("third ACT slot must carry R0 = R1 = HIGH (R = {r:#05x})"));
                }
                let row = (r >> 2 & 0xff) as u32 | info.row_hi;
                self.rslot = RSlot::Act(info.pc, info.bank);
                self.exec_act(info, row & 0x3fff);
                return;
            }
            RowSt::ActP2(info) if !rising => {
                if r & 3 != 3 {
                    self.report_cmd(Rule::act_second, Some("ACT"), None, format!("second ACT slot must carry R0 = R1 = HIGH (R = {r:#05x})"));
                }
                let hi = (r >> 2 & 0x3f) as u32;
                
                if (hi >> 4) & 3 == 3 {
                    self.report_cmd(Rule::sid_invalid, Some("ACT"), None, "RA[13:12] = 11 invalid".into());
                }
                let drfm = b(r, 9);
                self.row_st = RowSt::ActP3(ActInfo { row_hi: hi << 8, drfm, ..info });
                return;
            }
            RowSt::PdeP2 if !rising => {
                if r & 0xf != 0b1010 {
                    reserved(self, "second PDE slot differs from the first");
                }
                return self.enter_pd();
            }
            RowSt::SreP2(ecs) if !rising => {
                if r & 0xf != 0b0010 {
                    reserved(self, "second SRE slot differs from the first");
                }
                return self.enter_sr(ecs);
            }
            RowSt::ActP3(_) | RowSt::ActP2(_) => {
                self.report_cmd(Rule::act_second, None, None, format!("ACT continuation slot missing or wrong (R = {r:#05x})"));
            }
            RowSt::PdeP2 | RowSt::SreP2(_) => {
                reserved(self, "multi-slot command interrupted");
            }
            RowSt::Idle => {}
        }
        let cmd = decode_row(r);
        if !rising {
            // falling slot: only RNOP, PREpb, PREab (the other commands are latched with the rising edge)
            match cmd {
                Row::Rnop => {}
                Row::Prepb { pc, sid, ba } => {
                    self.row_gate("PREpb");
                    if let Some(bank) = self.bank_or_report("PREpb", sid, ba) {
                        self.check_pairing(true, pc, bank);
                        self.exec_prepb(pc, bank, false);
                    }
                }
                Row::Preab { pc } => {
                    self.row_gate("PREab");
                    self.check_pairing(false, pc, 0);
                    self.exec_preab(pc);
                }
                _ => self.report_cmd(Rule::pre_pair, None, None, format!("only RNOP / PRE may use the falling edge (R = {r:#05x})")),
            }
            return;
        }
        match cmd {
            Row::Rnop => {}
            Row::Reserved => reserved(self, "reserved encoding"),
            Row::Act { pc, sid, ba } => {
                self.row_gate("ACT");
                if let Some(bank) = self.bank_or_report("ACT", sid, ba) {
                    self.row_st = RowSt::ActP2(ActInfo { pc, bank, row_hi: 0, drfm: false });
                } else {
                    self.row_st = RowSt::ActP2(ActInfo { pc, bank: 0, row_hi: 0, drfm: false });
                }
            }
            Row::Prepb { pc, sid, ba } => {
                self.row_gate("PREpb");
                if let Some(bank) = self.bank_or_report("PREpb", sid, ba) {
                    self.rslot = RSlot::Prepb(pc, bank);
                    self.exec_prepb(pc, bank, true);
                }
            }
            Row::Preab { pc } => {
                self.row_gate("PREab");
                self.rslot = RSlot::Preab(pc);
                self.exec_preab(pc);
            }
            Row::Refpb { pc, sid, ba } => {
                self.row_gate("REFpb");
                if let Some(bank) = self.bank_or_report("REFpb", sid, ba) {
                    self.rslot = RSlot::Refpb(pc, bank);
                    self.exec_refpb(pc, bank, false);
                }
            }
            Row::Rfmpb { pc, sid, ba } => {
                self.row_gate("RFMpb");
                if let Some(bank) = self.bank_or_report("RFMpb", sid, ba) {
                    self.rslot = RSlot::Refpb(pc, bank);
                    self.exec_refpb(pc, bank, true);
                }
            }
            Row::Refab { pc, ecs } => {
                self.row_gate("REFab");
                self.rslot = RSlot::Refab(pc);
                self.exec_refab(pc, false, ecs);
            }
            Row::Rfmab { pc } => {
                self.row_gate("RFMab");
                self.rslot = RSlot::Refab(pc);
                self.exec_refab(pc, true, true);
            }
            Row::Pde => {
                self.row_gate("PDE");
                self.rslot = RSlot::Pwr;
                self.row_st = RowSt::PdeP2;
            }
            Row::Sre { ecs } => {
                self.row_gate("SRE");
                self.rslot = RSlot::Pwr;
                self.row_st = RowSt::SreP2(ecs);
            }
        }
        let _ = p;
    }

    /// Table 35: PRE on the falling edge paired with the rising-edge command of the same cycle.
    fn check_pairing(&mut self, pb: bool, pc: usize, bank: u32) {
        use RSlot::*;
        let ok = match self.rslot {
            Rnop => true,
            Act(p2, b2) | Prepb(p2, b2) | Refpb(p2, b2) => {
                if pc != p2 {
                    true
                } else {
                    pb && bank != b2
                }
            }
            Preab(p2) => pc != p2,
            Refab(p2) => pc != p2,
            Pwr => false,
        };
        if !ok {
            self.report_cmd(Rule::pre_pair, Some(if pb { "PREpb" } else { "PREab" }), None, format!("not allowed on the falling edge after {:?}", self.rslot));
        }
    }

    /// Commands other than RNOP / CNOP are legal only in the modes and windows of §4.1 and §6.3.
    fn row_gate(&mut self, cmd: &'static str) {
        let hc = self.hc;
        if matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh) && cmd != "PDE" {
            self.report_cmd(Rule::tCPDED, Some(cmd), None, "only PDE / CNOP are allowed during tCPDED after PDE / SRE".into());
            return;
        }
        if self.mode == Mode::InitPd {
            return;
        }
        if hc < self.xp_until_hc {
            self.report_cmd(Rule::tXP, Some(cmd), None, "command inside tXP after power-down exit".into());
        } else if hc < self.xs_until_hc {
            self.report_cmd(Rule::tXS, Some(cmd), None, "command inside tXS after self refresh exit".into());
        } else if hc < self.mod_until_hc {
            self.report_cmd(Rule::tMOD, Some(cmd), None, "command inside tMOD after an MRS".into());
        }
        if !self.init_first_mrs_done && !matches!(cmd, "PDE") {
            // commands before the first MRS (§4.1 step 6) are not forbidden by the text except by tINIT5; only flag access commands
            if matches!(cmd, "ACT" | "REFab" | "REFpb" | "RFMab" | "RFMpb") {
                self.report_cmd(Rule::init_incomplete, Some(cmd), None, "access command before the mode registers are programmed".into());
            }
        }
        self.mode_cmd_gate(cmd);
    }

    fn mode_cmd_gate(&mut self, cmd: &'static str) {
        let refresh = matches!(cmd, "REFab" | "REFpb" | "RFMab" | "RFMpb");
        if self.mr.wdqs2ck() && !refresh {
            self.report_cmd(Rule::mode_cmd, Some(cmd), None, "not allowed in WDQS-to-CK alignment training".into());
        } else if self.mr.dcm() && !refresh {
            self.report_cmd(Rule::mode_cmd, Some(cmd), None, "not allowed with the duty cycle monitor enabled".into());
        } else if self.mr.ecctm() {
            self.report_cmd(Rule::mode_cmd, Some(cmd), None, "not allowed in ECC engine test mode".into());
        } else if self.rxoff_since.is_some() {
            self.report_cmd(Rule::tOSCAL, Some(cmd), None, "command during Rx offset calibration".into());
        }
    }

    // ---------------------------------------------------------------- column bus
    fn col_slot(&mut self, t_r: u64, hc_r: u64, r: u64, f: u64) {
        let cmd = decode_col(r, f);
        if matches!(self.mode, Mode::PowerDown | Mode::SelfRefresh) && cmd != Col::Cnop {
            self.report_cmd(Rule::tCPDED, None, None, "only PDE / CNOP are allowed during tCPDED after PDE / SRE".into());
            return;
        }
        let _hc = self.hc;
        match cmd {
            Col::Cnop => {}
            Col::Reserved => self.report_cmd(Rule::cmd_reserved, None, None, format!("column bus: reserved encoding (C = {r:#04x}/{f:#04x})")),
            Col::Mrs { ma, op } => self.exec_mrs(hc_r, ma, op),
            Col::Rd { pc, sid, ba, col, ap } => {
                if self.col_gate("RD", hc_r, true)
                    && let Some(bank) = self.bank_or_report(if ap { "RDA" } else { "RD" }, sid, ba) {
                        self.exec_rd(t_r, hc_r, pc, bank, col, ap);
                    }
            }
            Col::Wr { pc, sid, ba, col, ap } => {
                if self.col_gate("WR", hc_r, false)
                    && let Some(bank) = self.bank_or_report(if ap { "WRA" } else { "WR" }, sid, ba) {
                        self.exec_wr(t_r, hc_r, pc, bank, col, ap);
                    }
            }
        }
    }

    pub(crate) fn col_gate(&mut self, cmd: &'static str, hc_r: u64, _rd: bool) -> bool {
        if self.mode == Mode::InitPd {
            self.report_cmd(Rule::init_incomplete, Some(cmd), None, "command during initialization power-down".into());
            return false;
        }
        if hc_r < self.xp_until_hc {
            self.report_cmd(Rule::tXP, Some(cmd), None, "command inside tXP".into());
        } else if hc_r < self.xs_until_hc {
            self.report_cmd(Rule::tXS, Some(cmd), None, "command inside tXS".into());
        } else if hc_r < self.mod_until_hc {
            self.report_cmd(Rule::tMOD, Some(cmd), None, "command inside tMOD".into());
        }
        if !self.init_first_mrs_done {
            self.report_cmd(Rule::init_incomplete, Some(cmd), None, "access command before the mode registers are programmed".into());
        }
        if self.mr.wdqs2ck() || self.mr.dcm() || self.rxoff_since.is_some() {
            self.report_cmd(Rule::mode_cmd, Some(cmd), None, "column access during a training mode".into());
            return false;
        }
        true
    }

    // ---------------------------------------------------------------- ACT
    fn exec_act(&mut self, info: ActInfo, row: u32) {
        let (pc, bank) = (info.pc, info.bank);
        self.tr(|| format!("ACT pc{pc} bank{bank} row{row} drfm{}", info.drfm));
        let hc = self.hc;
        let b = Some((pc as u32, bank));
        self.last_act_any_hc = Some(hc);
        if row >> 12 == 3 {
            self.report_cmd(Rule::sid_invalid, Some("ACT"), b, "RA[13:12] = 11".into());
        }
        let bg = self.bg_of(bank);
        let (is_open, open_row, act_hc) = {
            let bk = &self.pcs[pc].banks[bank as usize];
            (bk.open, bk.row, bk.act_hc)
        };
        if is_open {
            // ACT to an open bank: legal only as a DRFM capture of the open row (§6.3.2.5.5)
            if info.drfm && self.mr.drfm() && open_row == row {
                self.need_hc(Rule::tRRDL, act_hc, self.t.trrdl, b, "DRFM capture ACT after the opening ACT");
                let bk = &mut self.pcs[pc].banks[bank as usize];
                bk.drfm = Some(row);
                bk.drfm_cap_hc = Some(hc);
            } else if info.drfm {
                self.report_cmd(Rule::drfm_row, Some("ACT"), b, format!("DRFM ACT to an open bank must name the open row {open_row} with DRFM enabled"));
            } else {
                self.report_cmd(Rule::state, Some("ACT"), b, "ACT to an open bank".into());
            }
            return;
        }
        if info.drfm && !self.mr.drfm() {
            self.report_cmd(Rule::drfm_row, Some("ACT"), b, "DRFM bit set with MR0 OP3 = 0".into());
        }
        // refresh in progress
        let refab_end = self.pcs[pc].refab_end_hc;
        if hc < refab_end {
            self.report_cmd(Rule::tRFCab, Some("ACT"), b, format!("ACT {} half-clocks before tRFCab expires", refab_end - hc));
        }
        let (ref_end, idle_hc, pre_wra, pre_hc, ap, last_act) = {
            let bk = &self.pcs[pc].banks[bank as usize];
            (bk.ref_end_hc, bk.idle_hc, bk.pre_from_wra, bk.pre_hc, bk.ap, bk.act_hc)
        };
        if hc < ref_end {
            let rule = if self.pcs[pc].banks[bank as usize].drfm_busy { Rule::tDRFM } else { Rule::tRFCpb };
            self.report_cmd(rule, Some("ACT"), b, format!("ACT {} half-clocks before the bank refresh / DRFM time expires", ref_end - hc));
        }
        if pre_hc.is_some() || ap {
            let rule = if pre_wra { Rule::tDAL } else { Rule::tRP };
            if hc < idle_hc {
                let need = self.t.trp;
                self.report_cmd(rule, Some("ACT"), b, format!("ACT {} half-clocks before the bank is idle (tRP {need} hc)", idle_hc - hc));
            }
        }
        self.need_hc(Rule::tRC, last_act, self.t.trc, b, "ACT to ACT same bank");
        // tRRD: ACT or REFpb to ACT / REFpb, same bank group tRRDL else tRRDS
        let (la_bg, la_any) = {
            let p = &self.pcs[pc];
            (p.last_act_bg[bg], p.last_act_hc)
        };
        let (rrdl, rrds) = (self.t.trrdl, self.t.trrds);
        self.need_hc(Rule::tRRDL, la_bg, rrdl, b, "ACT/REFpb to ACT same bank group");
        // different bank group: tRRDS since the latest ACT/REFpb in the PC
        if let Some(h) = la_any {
            let same_bg_latest = la_bg == Some(h);
            if !same_bg_latest {
                self.need_hc(Rule::tRRDS, Some(h), rrds, b, "ACT/REFpb to ACT different bank group");
            }
        }
        // tRREFD after a REFpb / RFMpb to another bank
        if let Some((rh, rb)) = self.pcs[pc].last_refpb
            && rb != bank {
                let t = self.t.trrefd;
                self.need_hc(Rule::tRREFD, Some(rh), t, b, "REFpb to ACT different bank");
            }
        self.faw_check(pc, b, "ACT");
        // RAA
        let (_, raammt, _) = self.raa_params();
        let rfm_on = self.rfm_active();
        let raa = self.pcs[pc].banks[bank as usize].raa;
        if rfm_on && raa >= raammt {
            self.report_cmd(Rule::raa_mmt, Some("ACT"), b, format!("RAA {raa} >= RAAMMT {raammt}"));
        }
        let rl = self.mr.written[2];
        let _ = rl;
        let p = &mut self.pcs[pc];
        p.last_act_hc = Some(hc);
        p.last_act_bg[bg] = Some(hc);
        p.act_hist.push_back(hc);
        while p.act_hist.len() > 8 {
            p.act_hist.pop_front();
        }
        let bk = &mut p.banks[bank as usize];
        bk.open = true;
        bk.row = row;
        bk.act_hc = Some(hc);
        bk.pre_hc = None;
        self.ras_next_hc = 0;
        bk.ap = false;
        bk.last_rd_hc = None;
        bk.wr_end_hc = None;
        bk.raa += 1;
        bk.open_reported = false;
        if info.drfm && self.mr.drfm() {
            bk.drfm = Some(row);
            bk.drfm_cap_hc = Some(hc);
        }
    }

    pub(crate) fn faw_check(&mut self, pc: usize, b: Option<(u32, u32)>, what: &str) {
        let hc = self.hc;
        let hist = &self.pcs[pc].act_hist;
        if hist.len() >= 4 {
            let from = hist[hist.len() - 4];
            let need = self.t.tfaw;
            self.need_hc(Rule::tFAW, Some(from), need, b, &format!("fifth {what} within tFAW"));
        }
        let _ = hc;
    }

    pub(crate) fn raa_params(&self) -> (u32, u32, u32) {
        self.cfg.options.dev_id.raa(self.mr.rfml())
    }

    pub(crate) fn rfm_active(&self) -> bool {
        let id = &self.cfg.options.dev_id;
        id.rfm || (id.arfm && self.mr.rfml() != 0)
    }

    // ---------------------------------------------------------------- PRE
    fn exec_prepb(&mut self, pc: usize, bank: u32, rising: bool) {
        let _ = rising;
        self.tr(|| format!("PREpb pc{pc} bank{bank}"));
        let b = Some((pc as u32, bank));
        self.close_bank(pc, bank, false, b);
        self.pre_common(pc, rising);
    }

    fn exec_preab(&mut self, pc: usize) {
        self.tr(|| format!("PREab pc{pc}"));
        let n = self.pcs[pc].banks.len() as u32;
        for bank in 0..n {
            if self.pcs[pc].banks[bank as usize].open || self.pcs[pc].banks[bank as usize].ap {
                self.close_bank(pc, bank, true, Some((pc as u32, bank)));
            }
        }
        self.pre_common(pc, true);
    }

    fn pre_common(&mut self, pc: usize, _rising: bool) {
        let hc = self.hc;
        let last = self.pcs[pc].last_pre_hc;
        let t = self.t.tppd;
        self.need_hc(Rule::tPPD, last, t, None, "PRE to PRE same PC");
        self.pcs[pc].last_pre_hc = Some(hc);
        self.last_pre_any_hc = Some((hc, hc & 1 == 1));
    }

    /// Precharge `bank` now (explicit PRE). A bank that is idle just keeps its (latest) precharge time (Table 36 note 3).
    fn close_bank(&mut self, pc: usize, bank: u32, all: bool, b: Option<(u32, u32)>) {
        let hc = self.hc;
        let (open, act_hc, last_rd, wr_end, drfm_cap) = {
            let bk = &self.pcs[pc].banks[bank as usize];
            (bk.open, bk.act_hc, bk.last_rd_hc, bk.wr_end_hc, bk.drfm_cap_hc)
        };
        let cmd = if all { "PREab" } else { "PREpb" };
        if open {
            let (tras, trtp, twr, d2p) = (self.t.tras, self.t.trtp, self.t.twr, self.t.tdrfm2pre);
            self.need_hc_c(Rule::tRAS, cmd, act_hc, tras, b, "ACT to PRE");
            self.need_hc_c(Rule::tRTP, cmd, last_rd, trtp, b, "RD to PRE");
            self.need_hc_c(Rule::tWR, cmd, wr_end, twr, b, "write data end to PRE");
            if drfm_cap.is_some_and(|c| Some(c) != act_hc) {
                self.need_hc_c(Rule::tDRFM2PRE, cmd, drfm_cap, d2p, b, "DRFM capture ACT to PRE");
            }
            // tRAS(max): the lazy scan on rising edges cannot see a PRE on the falling edge right after the limit
            let tras_max = self.lit("tRAS_max", self.t.tras_max);
            if act_hc.is_some_and(|a| hc > a + tras_max) && !self.pcs[pc].banks[bank as usize].open_reported {
                self.pcs[pc].banks[bank as usize].open_reported = true;
                self.report_cmd(Rule::tRAS_max, Some(cmd), b, "row open longer than 9 x tREFI".into());
            }
        } else if !self.pcs[pc].banks[bank as usize].ap && !all {
            // precharging an idle bank is allowed (Table 36 note 3)
        }
        let trp = self.t.trp;
        let bk = &mut self.pcs[pc].banks[bank as usize];
        if bk.ap {
            // already closing by auto precharge
            return;
        }
        bk.open = false;
        bk.pre_hc = Some(hc);
        bk.pre_from_wra = false;
        let mut idle = hc + trp;
        if idle & 1 == 1 {
            idle += 1;
        }
        bk.idle_hc = bk.idle_hc.max(idle);
        let _ = open;
    }

    pub(crate) fn need_hc_c(&mut self, rule: Rule, cmd: &'static str, from: Option<u64>, need: u64, b: Option<(u32, u32)>, what: &str) -> bool {
        let n = self.viol.len();
        let ok = self.need_hc(rule, from, need, b, what);
        if !ok
            && let Some(v) = self.viol.get_mut(n) {
                v.command = Some(cmd);
            }
        ok
    }
}

fn g_tinit7() -> u64 {
    crate::generated::TINIT7_NCK as u64
}
