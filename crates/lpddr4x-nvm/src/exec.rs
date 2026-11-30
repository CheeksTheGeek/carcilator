// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Command sampling, positional second commands and command execution of the LPDDR4X port (JESD326-4A §4.1-4.18, §4.26).

use crate::command::{self, Cycle, Fields, First};
use crate::device::*;
use crate::memory::{self, Beat};
use crate::mr::{self, MR1, MR2, MR3, MR10, MR11, MR12, MR13, MR22, VrefClass};
use crate::nvm::INT_BAR;
use crate::pins::PinsIn;
use crate::rules::Rule;
use crate::spec::{CmdRow, Formula, Proto};
use crate::timing::{Limit, Resolved};

fn lim(rule: Rule, l: Limit) -> Limit {
    crate::lim(rule, l)
}

fn class_of(abbr: &str) -> u32 {
    match abbr {
        "PRE" | "ACT1" | "NVR1" => C_ACT,
        "RD1" => C_RD,
        "MRR1" => C_MRR,
        "MRW1" => C_MRW,
        "MPC" => C_MPC,
        _ => 0,
    }
}

impl Device {
    fn cmd_set(&self) -> Proto {
        self.cfg.proto.cmd_set(self.mr.bl())
    }

    /// One CK rising edge with CKE high: sample CS / CA.
    pub(crate) fn sample_command(&mut self, t: u64, p: &PinsIn) {
        let k = self.cycle;
        let Some(cs) = p.cs.level() else {
            self.report(Rule::X_cmd, None, None, "CS unknown at a rising CK edge".into());
            self.pend = None;
            self.expect = None;
            return;
        };
        if cs {
            self.cs_rise_sampled = true;
        }
        let ca_unk = p.ca.unk & 0x3F;
        let c: Cycle = command::cycle(cs, p.ca.val as u8);
        // ---- the second cycle of a two-cycle command
        if let Some(pend) = self.pend.take() {
            if cs {
                self.report(Rule::CMD_cs, Some(pend.row.abbr), None, "CS high on the second cycle of a two-cycle command".into());
            } else {
                let need = command::needed(pend.row, true);
                if (0..6).any(|i| need[i + 1] && (ca_unk >> i) & 1 == 1) {
                    self.report(Rule::X_cmd, Some(pend.row.abbr), None, format!("CA unknown on the second cycle of {}", pend.row.abbr));
                    self.expect = None;
                    return;
                }
                self.complete(pend, c, t);
                return;
            }
        }
        if !cs {
            // Deselect
            if self.expect.take().is_some() {
                self.report(Rule::CMD_seq, None, None, "the second command of the pair is missing (Deselect)".into());
            }
            return;
        }
        // ---- first cycle of a command
        let set = self.cmd_set();
        let need_one = |row: &CmdRow| command::needed(row, false);
        if let Some(done) = self.expect.take() {
            let cands = command::second_row(set, done.row);
            match cands.into_iter().find(|r| command::second_matches(r, &c)) {
                Some(r) => {
                    let need = need_one(r);
                    if (0..6).any(|i| need[i + 1] && (ca_unk >> i) & 1 == 1) {
                        self.report(Rule::X_cmd, Some(r.abbr), None, format!("CA unknown on the first cycle of {}", r.abbr));
                        return;
                    }
                    self.pend = Some(Pend { row: r, c1: c, t1: t, k1: k, prior: Some(done) });
                    return;
                }
                None => {
                    self.report(Rule::CMD_seq, Some(done.row.abbr), None, format!("{} is not followed by its second command", done.row.abbr));
                }
            }
        }
        match command::decode_first(set, &c) {
            First::Des => {}
            First::Rfu => {
                let other = [Proto::Legacy16, Proto::Modified, Proto::ModifiedPre, Proto::Nvr]
                    .into_iter()
                    .filter(|s| *s != set && !(set == Proto::ModifiedPre && *s == Proto::Modified))
                    .any(|s| command::first_rows(s).any(|r| !matches!(r.proto, Proto::Common) && r.c1.iter().zip(c.iter()).all(|(tk, &v)| match tk {
                        crate::spec::Tok::H => v,
                        crate::spec::Tok::L => !v,
                        _ => true,
                    })));
                if other {
                    self.report(Rule::CMD_proto, None, None, "command of a read transaction this part does not implement".into());
                } else {
                    self.report(Rule::CMD_rfu, None, None, format!("first cycle pattern CA = {:06b} is RFU", p.ca.val & 0x3F));
                }
                self.last_cmd_end = Some(self.mark());
            }
            First::Row(r) => {
                let need = need_one(r);
                if (0..6).any(|i| need[i + 1] && (ca_unk >> i) & 1 == 1) {
                    self.report(Rule::X_cmd, Some(r.abbr), None, format!("CA unknown on the first cycle of {}", r.abbr));
                    return;
                }
                self.pend = Some(Pend { row: r, c1: c, t1: t, k1: k, prior: None });
            }
        }
    }

    fn complete(&mut self, pend: Pend, c2: Cycle, t: u64) {
        let f2 = command::extract(pend.row, &pend.c1, &c2);
        let abbr = pend.row.abbr;
        self.last_cmd_end = Some(self.mark());
        self.sink.trace(|| format!("{abbr} {f2:?}"));
        // ZQ: two DES / NOP after the start / latch
        if let Some((m, n)) = self.zq_des
            && pend.k1 <= m.c + n as u64 + 1
            && !(abbr == "MPC" && f2.op & 0x40 == 0)
            && pend.prior.is_none()
        {
            self.report(Rule::MPC_des, Some(abbr), None, "command within two clocks after ZQCal Start / Latch (only DES or NOP allowed)".into());
        }
        match pend.prior {
            None => {
                let class = if abbr == "MPC" && f2.op & 0x7F == 0b100_0011 { C_DQCAL } else { class_of(abbr) };
                if self.mr.rpt() && !(class == C_DQCAL || class == C_MRW) {
                    self.report(Rule::RD_mode, Some(abbr), None, "only MPC RD DQ CAL (and the MRW that leaves the mode) in read preamble training".into());
                }
                // a PRE-ACTIVATE not followed by ACT-1 to the same bank
                if let Some((b, _, m)) = self.pre
                    && abbr != "ACT1"
                    && m.c + 2 <= pend.k1
                {
                    self.pre = None;
                    self.report(Rule::PRE_seq, Some(abbr), Some(b), "PRE-ACTIVATE is not followed by ACT-1".into());
                }
                if class != 0 {
                    self.check_windows(class, abbr, pend.t1, pend.k1);
                }
                self.first_done(pend, f2, t);
            }
            Some(prior) => self.second_done(pend, prior, f2, t),
        }
    }

    fn done(row: &'static CmdRow, f: Fields, t1: u64, k1: u64, dqcal: bool) -> Done {
        Done { row, f, t1, k1, dqcal }
    }

    fn first_done(&mut self, pend: Pend, f: Fields, t: u64) {
        let (t1, k1) = (pend.t1, pend.k1);
        match pend.row.abbr {
            "PRE" => {
                self.pre = Some((f.bank as u32, f.row, Mark { t: t1, c: k1 }));
            }
            "ACT1" => self.act1(pend.row, f, t1, k1),
            "RD1" => self.rd1(pend.row, f, t1, k1),
            "NVR1" => self.expect = Some(Self::done(pend.row, f, t1, k1, false)),
            "MRR1" => self.mrr1(pend.row, f, t1, k1),
            "MRW1" => self.mrw1(pend.row, f, t1, k1),
            "MPC" => self.mpc(pend.row, f, t1, k1, t),
            _ => {}
        }
    }

    fn second_done(&mut self, pend: Pend, prior: Done, f2: Fields, t: u64) {
        match pend.row.abbr {
            "ACT2" => self.act2(prior, f2),
            "RD2" => self.rd2(prior, f2, t),
            "NVR2" => self.nvr2(prior, f2, t),
            "CAS2" => self.cas2(prior, f2, t),
            "MRW2" => self.mrw2(prior, f2, t),
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- activate
    fn act1(&mut self, row: &'static CmdRow, f: Fields, t1: u64, k1: u64) {
        let bank = f.bank as u32;
        let name = Some("ACT1");
        let trc = self.tim.min("tRC");
        self.need(Rule::tRC, self.last_act1[bank as usize], trc, t1, k1, name, Some(bank), "ACT-1 to ACT-1, same bank");
        let trrd = self.tim.min("tRRD");
        for b in 0..8usize {
            if b != bank as usize {
                let m = self.last_act1[b];
                self.need(Rule::tRRD, m, trrd, t1, k1, name, Some(bank), "ACT-1 to ACT-1, other bank");
            }
        }
        let m = Mark { t: t1, c: k1 };
        self.last_act1[bank as usize] = Some(m);
        self.last_act_any = Some(m);
        let mut f = f;
        if let Some((pb, hi, _)) = self.pre.take() {
            if pb != bank {
                self.report(Rule::PRE_seq, name, Some(bank), format!("PRE-ACTIVATE to bank {pb}, ACT-1 to bank {bank}"));
            }
            f.row |= hi;
        }
        self.expect = Some(Self::done(row, f, t1, k1, false));
    }

    fn act2(&mut self, prior: Done, f2: Fields) {
        let bank = prior.f.bank as usize;
        let row = prior.f.row | f2.row;
        self.rows[bank] = Some(RowSt { row, act: Mark { t: prior.t1, c: prior.k1 } });
    }

    // ---------------------------------------------------------------------------------------------------------------- read (JEDEC)
    fn rl_band(&mut self, name: &'static str) {
        // the band of the clock: the first (slowest) grade whose tCK(avg)min is not above the clock period
        let tck = self.tck_cur;
        let want = crate::generated::GRADES.iter().position(|g| tck >= g.tck_min_ps as i64).unwrap_or(7);
        let have = self.mr.rl_code();
        if have != want {
            self.report(Rule::RL_band, Some(name), None, format!("RL code {have} (RL = {}) programmed, the clock {tck} ps belongs to RL = {}", self.mr.rl(), mr::RL_BY_CODE[want]));
        }
    }

    fn rd1(&mut self, row: &'static CmdRow, f: Fields, t1: u64, k1: u64) {
        let bank = f.bank as u32;
        let name = Some("RD1");
        match self.rows[bank as usize] {
            None => self.report(Rule::STATE_row, name, Some(bank), "RD-1 to a bank without an activated row".into()),
            Some(r) => {
                let l = self.tim.min("tRCD");
                self.need(Rule::tRCD, Some(r.act), l, t1, k1, name, Some(bank), "ACT-1 to RD-1");
            }
        }
        let bl = self.mr.bl() as i64;
        let l = self.tim.eval(Formula::BlHalf, &self.ctx(bl));
        self.need(Rule::tCCD, self.last_rd1, l, t1, k1, name, Some(bank), "RD-1 to RD-1");
        let trt = self.tim.eval(Formula::Trtrrd, &self.ctx(bl));
        self.need(Rule::tRTRRD, self.last_mpc_rd, trt, t1, k1, name, Some(bank), "MPC RD DQ CAL to RD-1");
        let tmrr = self.tim.min("tMRR");
        self.need(Rule::tMRR, self.last_mrr1, tmrr, t1, k1, name, Some(bank), "MRR to RD-1");
        self.rl_band("RD1");
        self.last_rd1 = Some(Mark { t: t1, c: k1 });
        self.last_bl = bl;
        self.expect = Some(Self::done(row, f, t1, k1, false));
    }

    fn rd2(&mut self, prior: Done, f2: Fields, t: u64) {
        let bank = prior.f.bank as u32;
        let bl = self.mr.bl();
        let geo = self.geometry(bl);
        let Some(r) = self.rows[bank as usize] else {
            // RD-1 already reported the missing row
            return;
        };
        // Legacy: the low row bits arrive with the read command
        let row = r.row | prior.f.row | f2.row;
        let start = (((f2.col >> 2) & 1) * 4 + ((f2.col >> 3) & 1) * 8 + ((f2.col >> 4) & 1) * 16) % 32;
        let ok = geo.row_in_range(row);
        if !ok {
            self.report(Rule::ADDR_range, Some("RD2"), Some(bank), format!("row {row:#x} beyond the density"));
        }
        let addr = geo.row_addr(bank, row);
        self.schedule_array_read(bank, addr, start, bl, ok, "RD2");
        if self.cfg.proto == crate::config::ReadProto::Legacy {
            self.rows[bank as usize] = None;
        }
        let _ = t;
    }

    fn nvr2(&mut self, prior: Done, f2: Fields, t: u64) {
        let (t1, k1) = (prior.t1, prior.k1);
        let bl = self.mr.bl();
        let geo = self.geometry(bl);
        let rbits = prior.f.row | f2.row;
        let n = geo.addr_bits - geo.row_shift;
        let bank = (rbits >> (n - 3)) & 7;
        let name = Some("NVR2");
        let ok = (rbits as u64) < (1u64 << n);
        if !ok {
            self.report(Rule::ADDR_range, name, Some(bank), format!("row {rbits:#x} beyond the density"));
        }
        let trcn = self.tim.min("tRCN");
        self.need(Rule::tRCN, self.last_nvr1[bank as usize], trcn, t1, k1, name, Some(bank), "NVR-1 to NVR-1, same bank");
        let trrdn = self.tim.eval(Formula::BlHalf, &self.ctx(bl as i64));
        for b in 0..8usize {
            if b != bank as usize {
                let m = self.last_nvr1[b];
                self.need(Rule::tRRDN, m, trrdn, t1, k1, name, Some(bank), "NVR-1 to NVR-1, other bank");
            }
        }
        let tmrr = self.tim.min("tMRR");
        self.need(Rule::tMRR, self.last_mrr1, tmrr, t1, k1, name, Some(bank), "MRR to NVR-1");
        let trt = self.tim.eval(Formula::Trtrrd, &self.ctx(bl as i64));
        self.need(Rule::tRTRRD, self.last_mpc_rd, trt, t1, k1, name, Some(bank), "MPC RD DQ CAL to NVR-1");
        self.rl_band("NVR2");
        let m = Mark { t: t1, c: k1 };
        self.last_nvr1[bank as usize] = Some(m);
        self.last_nvr_any = Some(m);
        self.last_rd1 = Some(m);
        self.last_bl = bl as i64;
        let addr = geo.nvr_row_addr(rbits);
        self.schedule_array_read(bank, addr, 0, bl, ok, "NVR2");
        let _ = t;
    }

    /// Queue the burst of an array read.
    fn schedule_array_read(&mut self, bank: u32, row_addr: u64, start: u32, bl: u32, in_range: bool, _name: &'static str) {
        let rl = self.mr.rl() as u64;
        let first_half = 2 * (self.cycle + rl);
        let mut beats: Vec<Beat>;
        if !in_range || !self.nvm.bank_is_lpddr(bank) {
            if in_range {
                // BAR violation: the bank belongs to the SPI port (§11)
                self.nvm.event(INT_BAR, self.t);
            }
            beats = vec![Beat { dq: 0, dq_unk: 0xFFFF, ecco: 0, ecco_unk: 3 }; bl as usize];
        } else {
            beats = memory::read_burst(&self.nvm.array, row_addr, bl, start);
        }
        let post = if self.mr.rpst15() { 3 } else { 1 };
        let ecco = self.mr.ecco_rd();
        if !ecco {
            for b in &mut beats {
                b.ecco = 0;
                b.ecco_unk = 0;
            }
        }
        self.last_rd_end = Some(self.mark());
        self.last_rd_post15 = self.mr.rpst15();
        self.bursts.push(Burst { first_half, beats, toggle: self.mr.rd_pre_toggle(), post_halves: post, ecco_on: ecco, ecco_known_zero: false });
    }

    // ---------------------------------------------------------------------------------------------------------------- MRR / MRW
    fn mrr1(&mut self, row: &'static CmdRow, f: Fields, t1: u64, k1: u64) {
        let name = Some("MRR1");
        let tmrr = self.tim.min("tMRR");
        self.need(Rule::tMRR, self.last_mrr1, tmrr, t1, k1, name, None, "MRR to MRR");
        let bl2 = self.tim.eval(Formula::BlHalf, &self.ctx(self.last_bl.max(16)));
        self.need(Rule::RD_to_MRR, self.last_rd1, bl2, t1, k1, name, None, "READ to MRR");
        let trt = self.tim.eval(Formula::Trtrrd, &self.ctx(16));
        self.need(Rule::tRTRRD, self.last_mpc_rd, trt, t1, k1, name, None, "MPC RD DQ CAL to MRR");
        self.rl_band("MRR1");
        self.last_mrr1 = Some(Mark { t: t1, c: k1 });
        self.expect = Some(Self::done(row, f, t1, k1, false));
    }

    fn mrw1(&mut self, row: &'static CmdRow, f: Fields, t1: u64, k1: u64) {
        let name = Some("MRW1");
        let ma = f.ma as usize;
        // Table 67: MRR / READ / RD DQ CAL to MRW
        let m2m = self.tim.eval(Formula::MrrToMrw, &self.ctx(16));
        self.need(Rule::MRR_to_MRW, self.last_mrr1, m2m, t1, k1, name, None, "MRR to MRW");
        let r2m = self.tim.eval(Formula::Trtrrd, &self.ctx(self.last_bl.max(16)));
        self.need(Rule::RD_to_MRW, self.last_rd1, r2m, t1, k1, name, None, "RD to MRW");
        self.need(Rule::RD_to_MRW, self.last_mpc_rd, r2m, t1, k1, name, None, "RD DQ CAL to MRW");
        // VREFCA settling between two VREF writes
        if ma == MR12
            && let Some((m, class)) = self.vref_wait
        {
            let (rule, n) = match class {
                VrefClass::Long => (Rule::VREF_time_Long, "VREF_time-Long"),
                VrefClass::Middle => (Rule::VREF_time_Middle, "VREF_time_Middle"),
                _ => (Rule::VREF_time_Short, "VREF_time-Short"),
            };
            let l = self.tim.max(n);
            self.need(rule, Some(m), l, t1, k1, name, None, "VREFCA setting to the next VREFCA setting");
        }
        // PU-Cal, PDDS, CA ODT cannot change while a ZQ calibration runs
        if (ma == MR3 || ma == MR11)
            && let Some(m) = self.last_zq_start
            && self.zq_started
        {
            let l = lim(Rule::tZQCAL, self.tim.min("tZQCAL"));
            if !l.met(t1 as i64 - m.t as i64, 0) {
                self.report(Rule::MR_zq_busy, name, None, format!("MR{ma} written {} ps after ZQCal Start < tZQCAL {} ps", t1 - m.t, l.ps));
            }
        }
        let m = Mark { t: t1, c: k1 };
        self.last_mrw1 = Some(m);
        let tmrd = self.tim.min("tMRD");
        self.add_window(Window { rule: Rule::tMRD, since: m, limit: tmrd, mask: C_ALL & !C_MRW, what: "MRW to the next command" });
        let tmrw = self.tim.min("tMRW");
        self.add_window(Window { rule: Rule::tMRW, since: m, limit: tmrw, mask: C_MRW, what: "MRW to the next MRW" });
        self.mrw1_ctx = Some(f);
        self.expect = Some(Self::done(row, f, t1, k1, false));
    }

    fn mrw2(&mut self, prior: Done, f2: Fields, t: u64) {
        let ma = prior.f.ma as usize;
        let val = (prior.f.op & 0x80) | (f2.op & 0x7F);
        let m = Mark { t: prior.t1, c: prior.k1 };
        let name = Some("MRW2");
        match self.mr.check_write(ma, val, &self.cfg) {
            Ok(false) => {}
            Ok(true) => self.apply_mrw(ma, val, m),
            Err(e) => {
                use crate::mr::WriteIssue::*;
                let rule = if e == BlUnsupported { Rule::BL_unsupported } else { Rule::MR_reserved };
                self.report(rule, name, None, format!("MRW MR{ma} = {val:#04x}: {e:?}"));
            }
        }
        let _ = t;
    }

    fn apply_mrw(&mut self, ma: usize, val: u8, m: Mark) {
        let fsp_wr = self.mr.fsp_wr();
        let old13 = self.mr.raw(MR13, 0);
        let old_vref = self.mr.vref(fsp_wr);
        self.mr.set_raw(ma, fsp_wr, val);
        // MR22 SoC ODT vs MR3 PU-CAL (Table 48 / 89)
        if ma == MR22 || ma == MR3 {
            let soc = self.mr.raw(MR22, fsp_wr) & 7;
            let pu_half = self.mr.raw(MR3, fsp_wr) & 1 == 1;
            if !pu_half && matches!(soc, 1 | 3 | 5 | 6) {
                self.report(Rule::MR_combination, Some("MRW2"), None, format!("SoC ODT code {soc:03b} is illegal with MR3 OP0 = 0 (VOH = 0.6 VDDQ)"));
            }
        }
        match ma {
            MR12 => {
                let new = self.mr.vref(fsp_wr);
                let class = mr::vref_class(old_vref, new);
                if fsp_wr == self.mr.fsp_op() && class != VrefClass::None {
                    self.vref_wait = Some((m, class));
                }
            }
            MR10 if val & 1 == 1 => {
                self.zq_started = false;
                self.mr.rzqi_done = false;
                let l = self.tim.min("tZQRESET");
                self.add_window(Window { rule: Rule::tZQRESET, since: m, limit: l, mask: C_ALL, what: "ZQ reset" });
            }
            MR13 => {
                let (old, new) = (old13, val);
                if (old ^ new) & 8 != 0 {
                    let (rule, n) = if new & 8 != 0 { (Rule::tVRCG_ENABLE, "tVRCG_ENABLE") } else { (Rule::tVRCG_DISABLE, "tVRCG_DISABLE") };
                    let l = self.tim.max(n);
                    self.add_window(Window { rule, since: m, limit: l, mask: C_ALL, what: "VRCG mode change" });
                }
                if (old ^ new) & 0x80 != 0 {
                    // FSP-OP change: tFC by the VREFCA step class between the two set points (Table 76)
                    let (a, b) = (self.mr.vref(0), self.mr.vref(1));
                    let class = mr::vref_class(a, b);
                    let (rule, n) = match class {
                        VrefClass::Long => (Rule::tFC_Long, "tFC_Long"),
                        VrefClass::Middle => (Rule::tFC_Middle, "tFC_Middle"),
                        _ => (Rule::tFC_Short, "tFC_Short"),
                    };
                    let l = self.tim.min(n);
                    self.add_window(Window { rule, since: m, limit: l, mask: C_ALL, what: "frequency set point change" });
                    self.fsp_mark = Some(m);
                }
                if (old ^ new) & 2 != 0 {
                    let tsdo = lim(Rule::tSDO, self.tim.min("tSDO"));
                    let at = self.t + tsdo.ps as u64;
                    if new & 2 != 0 {
                        self.rpt_mark = Some(Mark { t: self.t, c: self.cycle });
                        self.rpt_since = Some(at);
                        self.rpt_until = None;
                    } else {
                        self.rpt_until = Some(at);
                    }
                }
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------------------------------- MPC
    fn mpc(&mut self, row: &'static CmdRow, f: Fields, t1: u64, k1: u64, _t: u64) {
        let op = f.op & 0x7F;
        let name = Some("MPC");
        let m = Mark { t: t1, c: k1 };
        if op & 0x40 == 0 {
            return;
        }
        match op {
            0b100_0011 => {
                let bl2 = self.tim.eval(Formula::BlHalf, &self.ctx(16));
                self.need(Rule::tCCD_MPC, self.last_mpc_rd, bl2, t1, k1, name, None, "RD DQ CAL to RD DQ CAL");
                let trt = self.tim.eval(Formula::Trtrrd, &self.ctx(16));
                self.need(Rule::tRTRRD, self.last_rd1, trt, t1, k1, name, None, "READ to RD DQ CAL");
                self.need(Rule::tRTRRD, self.last_mrr1, trt, t1, k1, name, None, "MRR to RD DQ CAL");
                if self.mr.rpt() {
                    let tsdo = self.tim.min("tSDO");
                    self.need(Rule::tSDO, self.rpt_mark, tsdo, t1, k1, name, None, "RD DQ CAL after the read preamble training MRW, DQS is driven only after tSDO");
                }
                self.rl_band("MPC");
                self.last_mpc_rd = Some(m);
                self.expect = Some(Self::done(row, f, t1, k1, true));
            }
            0b100_1111 => {
                self.zq_started = true;
                self.last_zq_start = Some(m);
                self.zq_des = Some((m, 2));
            }
            0b101_0001 => {
                if !self.zq_started {
                    self.report(Rule::ZQ_seq, name, None, "ZQCal Latch without a ZQCal Start".into());
                } else {
                    let l = self.tim.min("tZQCAL");
                    self.need(Rule::tZQCAL, self.last_zq_start, l, t1, k1, name, None, "ZQCal Start to ZQCal Latch");
                }
                self.zq_started = false;
                self.mr.rzqi_done = true;
                let l = self.tim.min("tZQLAT");
                self.add_window(Window { rule: Rule::tZQLAT, since: m, limit: l, mask: C_ALL, what: "ZQCal Latch" });
                self.zq_des = Some((m, 2));
            }
            _ => self.report(Rule::MPC_reserved, name, None, format!("MPC OP[6:0] = {op:07b} is RFU or reserved")),
        }
        let _ = t1;
    }

    /// CAS-2 of an MRR or an MPC RD DQ CAL.
    fn cas2(&mut self, prior: Done, f2: Fields, _t: u64) {
        let rl = self.mr.rl() as u64;
        let first_half = 2 * (self.cycle + rl);
        let post = if self.mr.rpst15() { 3 } else { 1 };
        let ecco = self.mr.ecco_rd();
        self.last_rd_end = Some(self.mark());
        self.last_rd_post15 = self.mr.rpst15();
        self.last_bl = 16;
        let mut beats = Vec::with_capacity(16);
        if prior.dqcal {
            if f2.col != 0 || prior.f.col != 0 {
                self.report(Rule::CMD_seq, Some("CAS2"), None, "the operands of the CAS-2 after RD DQ CAL must be driven low".into());
            }
            let (pa, pb) = (self.mr.pattern_a(), self.mr.pattern_b());
            let (il, ih) = (self.mr.invert_lo(), self.mr.invert_hi());
            for k in 0..16u32 {
                let bit = if k < 8 { (pa >> k) & 1 } else { (pb >> (k - 8)) & 1 } as u16;
                let mut dq = 0u16;
                for i in 0..8 {
                    dq |= (bit ^ ((il >> i) & 1) as u16) << i;
                    dq |= (bit ^ ((ih >> i) & 1) as u16) << (8 + i);
                }
                beats.push(Beat { dq, dq_unk: 0, ecco: (bit as u8) * 3, ecco_unk: 0 });
            }
        } else {
            let ma = prior.f.ma as usize;
            let busy = ma == mr::MR4 && self.nvm.temp_busy(self.t);
            if busy {
                self.report(Rule::MR_temp_busy, Some("MRR"), None, "MR4 read while the temperature measurement is BUSY".into());
            }
            let v = self.mr.read(ma);
            for k in 0..16u32 {
                let b = if k < 4 { v } else { 0 };
                let unk = if busy && k < 4 { 0xFF } else { 0 };
                beats.push(Beat { dq: b as u16, dq_unk: unk as u16, ecco: 0, ecco_unk: 0 });
            }
        }
        self.bursts.push(Burst { first_half, beats, toggle: self.mr.rd_pre_toggle(), post_halves: post, ecco_on: ecco, ecco_known_zero: !prior.dqcal });
        let _ = Resolved::Frac(0);
    }
}
