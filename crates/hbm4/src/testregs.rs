// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The remaining IEEE 1500 instructions of JESD270-4A §13.5 (Table 120): EXTEST_RX / EXTEST_TX (Wrapper Boundary Register, Table 122), MBIST,
//! SOFT_REPAIR, HARD_REPAIR, CHANNEL_ID, CHANNEL_DISABLE, CHANNEL_TEMPERATURE, WOSC_RUN / WOSC_COUNT, ECS_ERROR_LOG, HS_REP_CAP, SELF_REP /
//! SELF_REP_RESULTS. Everything the text fixes (lengths, bit positions, capture / update effects, reset values) is exact; what the text leaves to the vendor
//! (the MBIST register, the oscillator period, the self-test duration, the repair resources per bank) is **defined here** and named in the comments.

use crate::bscan::WBR;
use crate::device::Device;
use crate::memory::Severity;
use crate::pins::{Bits, PinsIn, PinsOut};
use crate::port1500::op;
use crate::rules::Rule;

/// WDQS oscillator period (fs): vendor specific (§13.5.18), defined here.
pub const T_WOSC_FS: u64 = 1_000_000;
/// Duration of the self-test and of the auto-repair of SELF_REP (fs): vendor specific (§13.5.21), defined here.
pub const T_SELF_STEP_FS: u64 = 10_000_000_000;
/// Hard / soft repair resources per bank (§13.5.20: vendor specific), defined here: 2 (HS_REP_CAP code 11b = "2 or more").
pub const REPAIR_RES_PER_BANK: u8 = 2;
/// Length of the vendor specific MBIST register (Table 113): defined here.
pub const MBIST_LEN: usize = 32;

/// One repair record (Tables 114 / 115).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepairRec {
    pub pc: u8,
    pub sid: u8,
    pub bank: u8,
    pub row: u32,
    pub locked: bool,
}

/// State of the test registers of one channel.
#[derive(Clone, Debug, Default)]
pub struct TestRegs {
    /// WDQS interval oscillator: start time (running) and the count frozen at the stop (§13.5.18).
    pub wosc_start: Option<u64>,
    pub wosc_frozen: u32,
    pub wosc_ever: bool,
    /// CHANNEL_ID ENABLE (drives every TX IO high).
    pub chan_id: bool,
    /// MBIST (vendor register, defined here): bit 0 START (W), bit 1 DONE (R), bit 2 FAIL (R), bits 31:3 R/W scratch.
    pub mbist: u32,
    pub soft: Vec<RepairRec>,
    pub hard: Vec<RepairRec>,
    /// SELF_REP: the update stage (`SHARED_OVERRIDE2`, `SELFR_REP_RATE`, `SID_SELECT`, `REP_TYPE`), start time of the run, results per SID.
    pub self_upd: u16,
    pub self_start: Option<u64>,
    pub self_type: u8,
    pub self_sid: u8,
    pub self_results: [u8; 4],
    /// Test hook: the SELF_REP_RESULTS code a finished self-test reports per SID (0 = no fail).
    pub self_fail: [u8; 4],
    /// An instruction other than BYPASS / DEVICE_ID was loaded since reset (CHANNEL_DISABLE precondition, §13.5.16).
    pub other_instr: bool,
    /// The boundary register drives the outputs (EXTEST_TX is the current instruction on a selected channel).
    pub bscan_tx: bool,
    pub bscan_rx: bool,
}

impl TestRegs {
    /// RESET_n low: soft repairs revert (§13.5.5), the oscillator and the self repair stop, hard repairs stay.
    pub fn reset_by_resetn(&mut self) {
        self.soft.clear();
        self.wosc_start = None;
        self.self_start = None;
        self.self_type = 0;
        self.self_results = [0; 4];
    }
}

fn bits_u64(v: u64, n: usize) -> Vec<bool> {
    (0..n).map(|i| i < 64 && v >> i & 1 == 1).collect()
}

fn put(b: &mut [bool], lo: usize, n: usize, v: u64) {
    for i in 0..n {
        b[lo + i] = v >> i & 1 == 1;
    }
}

fn field(b: &[bool], lo: usize, n: usize) -> u64 {
    (0..n).fold(0u64, |a, i| a | (b[lo + i] as u64) << i)
}

/// Number of SIDs of a stack (4 dies per SID, defined here: 4-high = 1 SID ... 16-high = 4).
fn sids(stack_high: u32) -> usize {
    ((stack_high / 4) as usize).clamp(1, 4)
}

impl Device {
    /// WDR length of an instruction of this module (None: not one of them).
    pub fn ext_len(&self, instr: u8) -> Option<usize> {
        Some(match instr {
            op::EXTEST_RX | op::EXTEST_TX => crate::bscan::WBR_LEN,
            op::MBIST => MBIST_LEN,
            op::SOFT_REPAIR | op::HARD_REPAIR => 25,
            op::CHANNEL_ID | op::CHANNEL_DISABLE | op::WOSC_RUN => 1,
            op::CHANNEL_TEMPERATURE => 36,
            op::WOSC_COUNT => 25,
            op::ECS_ERROR_LOG => 216,
            op::HS_REP_CAP => 256,
            op::SELF_REP => 9,
            op::SELF_REP_RESULTS => 8,
            _ => return None,
        })
    }

    fn pin_level(p: &PinsIn, name: &str) -> bool {
        let num = |pre: &str| name.strip_prefix(pre).and_then(|r| r.parse::<u32>().ok());
        let bit = |b: Bits, i: u32| b.get(i).unwrap_or(false);
        if let Some(n) = num("DQ") {
            return bit(p.dq, n);
        }
        if let Some(n) = num("DBI") {
            return bit(p.dbi, n);
        }
        if let Some(n) = num("ECC") {
            return bit(p.ecc, n);
        }
        if let Some(n) = num("DPAR") {
            return bit(p.dpar, n);
        }
        if let Some(n) = num("RD") {
            return bit(p.rd, n);
        }
        if let Some(n) = num("R") {
            return bit(p.r, n);
        }
        if let Some(n) = num("C") {
            return bit(p.c, n);
        }
        match name {
            "CK_t" => bit(p.ck_t, 0),
            "CK_c" => bit(p.ck_c, 0),
            "RA" => bit(p.ra, 0),
            "ARFU" => bit(p.arfu, 0),
            "APAR" => bit(p.apar, 0),
            "WDQS0_t" => bit(p.wdqs_t, 0),
            "WDQS1_t" => bit(p.wdqs_t, 1),
            "WDQS0_c" => bit(p.wdqs_c, 0),
            "WDQS1_c" => bit(p.wdqs_c, 1),
            // output-only signals (AERR, DERR, SEV, RDQS, TEMP, CATTRIP): the pin model has no input net for them
            _ => false,
        }
    }

    /// EXTEST_RX capture (Table 122): the level at every micro bump (unknown reads 0), bit `i` of the register = row `i` of the table; the MIDSTACK
    /// cells are 0 except TEMP / CATTRIP of the channels that own them (outputs: nothing to sample).
    fn bscan_capture(&self, p: &PinsIn) -> Vec<bool> {
        let mut b = vec![false; crate::bscan::WBR_LEN];
        for (i, (n, _)) in WBR.iter().enumerate() {
            b[i] = Self::pin_level(p, n);
        }
        b
    }

    /// The outputs while EXTEST_RX (all functional pins High-Z) or EXTEST_TX (the shift stage drives the outputs and bidirectional pins) is current.
    pub(crate) fn bscan_outputs(&self) -> Option<PinsOut> {
        if !(self.tr.bscan_rx || self.tr.bscan_tx) {
            return None;
        }
        let mut o = PinsOut::default();
        if self.tr.bscan_tx {
            let w = &self.wsp.wdr;
            let (mut dq, mut dbi, mut ecc, mut sev, mut dpar, mut rd) = (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
            let (mut derr, mut rt, mut rc) = (0u64, 0u64, 0u64);
            let mut aerr = false;
            for (i, (n, t)) in WBR.iter().enumerate() {
                if *t == "I" {
                    continue;
                }
                let v = w.get(i).copied().unwrap_or(false) as u64;
                let num = |pre: &str| n.strip_prefix(pre).and_then(|r| r.parse::<u32>().ok());
                if let Some(k) = num("DQ") {
                    dq |= v << k;
                } else if let Some(k) = num("DBI") {
                    dbi |= v << k;
                } else if let Some(k) = num("ECC") {
                    ecc |= v << k;
                } else if let Some(k) = num("SEV") {
                    sev |= v << k;
                } else if let Some(k) = num("DPAR") {
                    dpar |= v << k;
                } else if let Some(k) = num("RD") {
                    rd |= v << k;
                } else if let Some(k) = num("DERR") {
                    derr |= v << k;
                } else if *n == "RDQS0_t" || *n == "RDQS1_t" {
                    rt |= v << (n.as_bytes()[4] - b'0');
                } else if *n == "RDQS0_c" || *n == "RDQS1_c" {
                    rc |= v << (n.as_bytes()[4] - b'0');
                } else if *n == "AERR" {
                    aerr = v == 1;
                }
            }
            o.dq = Bits::known(dq);
            o.dq_oe = u64::MAX;
            o.dbi = Bits::known(dbi);
            o.dbi_oe = 0xff;
            o.ecc = Bits::known(ecc);
            o.ecc_oe = 0xf;
            o.sev = Bits::known(sev);
            o.sev_oe = 0xf;
            o.dpar = Bits::known(dpar);
            o.dpar_oe = 3;
            o.rd = Bits::known(rd);
            o.rd_oe = 0xf;
            o.derr = Bits::known(derr);
            o.rdqs_t = Bits::known(rt);
            o.rdqs_c = Bits::known(rc);
            o.aerr = Bits::bit(aerr);
            o.ctl_drv = true;
        }
        Some(o)
    }

    /// CHANNEL_ID: every TX IO drives a logical high (§13.5.9); the pattern replaces the functional outputs.
    pub(crate) fn chan_id_outputs(&self) -> PinsOut {
        PinsOut {
            ctl_drv: true,
            dq: Bits::known(u64::MAX),
            dq_oe: u64::MAX,
            dbi: Bits::known(0xff),
            dbi_oe: 0xff,
            ecc: Bits::known(0xf),
            ecc_oe: 0xf,
            sev: Bits::known(0xf),
            sev_oe: 0xf,
            dpar: Bits::known(3),
            dpar_oe: 3,
            rd: Bits::known(0xf),
            rd_oe: 0xf,
            rdqs_t: Bits::known(3),
            rdqs_c: Bits::known(3),
            derr: Bits::known(3),
            aerr: Bits::known(1),
            ..PinsOut::default()
        }
    }

    /// The registers a CaptureWR event loads (None: the instruction has no capture effect of this module).
    pub(crate) fn capture_ext(&mut self, instr: u8, p: &PinsIn) -> Option<Vec<bool>> {
        let now = self.now;
        let n = self.ext_len(instr)?;
        Some(match instr {
            op::EXTEST_RX => self.bscan_capture(p),
            op::MBIST => {
                // R / R/W fields: DONE, FAIL and the scratch bits
                bits_u64(self.tr.mbist as u64 & !1, n)
            }
            op::CHANNEL_TEMPERATURE => {
                let mut b = vec![false; 36];
                let t = ((self.temperature_c.clamp(-40, 215) + 40) as u64) & 0xff;
                for s in 0..sids(self.cfg.stack.height()) {
                    put(&mut b, 9 * s + 1, 8, t);
                    b[9 * s] = true;
                }
                b
            }
            op::WOSC_COUNT => {
                let count = match self.tr.wosc_start {
                    Some(s) => (((now - s) / T_WOSC_FS).min((1 << 24) - 1)) as u32,
                    None => self.tr.wosc_frozen,
                };
                let mut b = vec![false; 25];
                b[0] = self.tr.wosc_ever;
                put(&mut b, 1, 24, count as u64);
                b
            }
            op::ECS_ERROR_LOG => {
                let mut b = vec![false; 216];
                for sid in 0..4usize {
                    for pc in 0..2usize {
                        let base = 54 * sid + 27 * pc;
                        if let Some(e) = self.ecs_log[pc][sid] {
                            b[base] = true;
                            let ty = match e.sev {
                                Severity::Ne => 0u64,
                                Severity::Ces => 1,
                                Severity::Ue => 2,
                                Severity::Cem => 3,
                            };
                            put(&mut b, base + 1, 2, ty);
                            put(&mut b, base + 3, 5, e.col as u64 & 0x1f);
                            put(&mut b, base + 8, 15, e.row as u64 & 0x7fff);
                            put(&mut b, base + 23, 4, e.bank as u64 & 0xf);
                        }
                    }
                }
                b
            }
            op::HS_REP_CAP => {
                let mut b = vec![false; 256];
                for sid in 0..sids(self.cfg.stack.height()) {
                    for pc in 0..2usize {
                        for bk in 0..16usize {
                            let used = self.tr.hard.iter().filter(|r| r.sid as usize == sid && r.pc as usize == pc && r.bank as usize == bk).count() as u8;
                            let left = REPAIR_RES_PER_BANK.saturating_sub(used);
                            let code = match left {
                                0 => 0u64,
                                1 => 1,
                                _ => 3,
                            };
                            put(&mut b, 64 * sid + 32 * pc + 2 * bk, 2, code);
                        }
                    }
                }
                b
            }
            op::SELF_REP => {
                self.self_rep_advance();
                let mut b = bits_u64(self.tr.self_upd as u64 & !3, 9);
                let prog = self.self_progress();
                put(&mut b, 0, 2, prog as u64);
                b
            }
            op::SELF_REP_RESULTS => {
                self.self_rep_advance();
                let mut b = vec![false; 8];
                for s in 0..sids(self.cfg.stack.height()) {
                    put(&mut b, 2 * s, 2, self.tr.self_results[s] as u64);
                }
                b
            }
            _ => return None,
        })
    }

    /// SR_PROGRESS (Table 131): 0 not running, 1 self-test, 2 auto-repair, 3 complete.
    fn self_progress(&self) -> u8 {
        let Some(s) = self.tr.self_start else { return if self.tr.self_results != [0; 4] || self.tr.self_type != 0 { 3 } else { 0 } };
        let el = self.now - s;
        match self.tr.self_type {
            0b01 => if el < T_SELF_STEP_FS { 1 } else { 3 },
            0b10 => if el < T_SELF_STEP_FS { 2 } else { 3 },
            0b11 => if el < T_SELF_STEP_FS { 1 } else if el < 2 * T_SELF_STEP_FS { 2 } else { 3 },
            _ => 0,
        }
    }

    /// Finish a self repair run whose time has passed: record the result of its SID.
    fn self_rep_advance(&mut self) {
        if self.tr.self_start.is_some() && self.self_progress() == 3 {
            let sid = self.tr.self_sid as usize;
            self.tr.self_results[sid] = self.tr.self_fail[sid];
            self.tr.self_start = None;
            self.tr.self_type = 3; // "complete" stays until the next run
        }
    }

    /// The registers an UpdateWR event applies (BYPASS-like instructions are not listed).
    pub(crate) fn update_ext(&mut self, instr: u8) {
        let now = self.now;
        let w = self.wsp.wdr.clone();
        match instr {
            op::MBIST => {
                let v = field(&w, 0, 32) as u32;
                // W and R/W fields: START and the scratch bits; START = 1 runs the (instantaneous, defined here) self test: DONE, no FAIL
                self.tr.mbist = (v & !0b111) | if v & 1 == 1 { 0b10 } else { self.tr.mbist & 0b10 };
            }
            op::CHANNEL_ID => self.tr.chan_id = w[0],
            op::CHANNEL_DISABLE => {
                if w[0] {
                    if !matches!(self.mode, crate::device::Mode::InitPd | crate::device::Mode::Reset) || self.tr.other_instr {
                        self.report(Rule::wsp_protocol, None, "CHANNEL_DISABLE after the initialisation power-down state was left (CK clock started) or after an instruction other than BYPASS / DEVICE_ID (§13.5.16)".into());
                    }
                    self.disabled = true;
                }
            }
            op::WOSC_RUN => {
                if w[0] && self.tr.wosc_start.is_none() {
                    self.tr.wosc_start = Some(now);
                    self.tr.wosc_ever = true;
                    self.tr.wosc_frozen = 0;
                } else if !w[0] {
                    if let Some(s) = self.tr.wosc_start.take() {
                        self.tr.wosc_frozen = (((now - s) / T_WOSC_FS).min((1 << 24) - 1)) as u32;
                    }
                }
            }
            op::SOFT_REPAIR => {
                if w[0] {
                    let rec = RepairRec { pc: w[22] as u8, sid: field(&w, 20, 2) as u8, bank: field(&w, 16, 4) as u8, row: field(&w, 1, 15) as u32 & 0x7fff, locked: false };
                    let (undo, lock) = (w[23], w[24]);
                    let pos = self.tr.soft.iter().position(|r| (r.pc, r.sid, r.bank, r.row) == (rec.pc, rec.sid, rec.bank, rec.row));
                    if undo && !lock {
                        if let Some(i) = pos.filter(|&i| !self.tr.soft[i].locked) {
                            self.tr.soft.remove(i);
                            self.drop_row(rec);
                        }
                    } else if lock && !undo {
                        if let Some(i) = pos {
                            self.tr.soft[i].locked = true;
                        }
                    } else if !undo && !lock {
                        let used = self.tr.soft.iter().filter(|r| (r.pc, r.sid, r.bank) == (rec.pc, rec.sid, rec.bank)).count() as u8 + self.tr.hard.iter().filter(|r| (r.pc, r.sid, r.bank) == (rec.pc, rec.sid, rec.bank)).count() as u8;
                        if used < REPAIR_RES_PER_BANK && (rec.sid as usize) < sids(self.cfg.stack.height()) {
                            self.tr.soft.push(rec);
                            self.drop_row(rec);
                        }
                    }
                }
            }
            op::HARD_REPAIR => {
                if w[0] {
                    let rec = RepairRec { pc: w[22] as u8, sid: field(&w, 20, 2) as u8, bank: field(&w, 16, 4) as u8, row: field(&w, 1, 15) as u32 & 0x7fff, locked: false };
                    let used = self.tr.hard.iter().filter(|r| (r.pc, r.sid, r.bank) == (rec.pc, rec.sid, rec.bank)).count() as u8;
                    if used < REPAIR_RES_PER_BANK && (rec.sid as usize) < sids(self.cfg.stack.height()) {
                        self.tr.hard.push(rec);
                        self.drop_row(rec);
                    }
                }
            }
            op::SELF_REP => {
                self.tr.self_upd = (field(&w, 2, 7) as u16) << 2;
                let ty = field(&w, 2, 2) as u8;
                let sid = field(&w, 4, 2) as u8;
                let progress = self.self_progress();
                if ty == 0 {
                    // cancel only while the self-test is in progress
                    if progress == 1 {
                        self.tr.self_start = None;
                        self.tr.self_type = 0;
                    }
                } else {
                    self.tr.self_start = Some(now);
                    self.tr.self_type = ty;
                    self.tr.self_sid = sid;
                }
            }
            _ => {}
        }
    }

    /// The row a repair replaces holds nothing of the old data (the spare row is empty).
    fn drop_row(&mut self, r: RepairRec) {
        let bank = ((r.sid as u32) << 4) | r.bank as u32;
        self.mem.erase_row(r.pc as u32, bank, r.row);
    }

    #[allow(dead_code)]

    /// Test hook: log an ECS error as the scrub would (Table 141).
    pub fn log_ecs_error(&mut self, pc: usize, sid: usize, bank: u32, row: u32, col: u32, sev: Severity) {
        let slot = &mut self.ecs_log[pc][sid];
        if slot.is_none_or(|e| sev >= e.sev) {
            *slot = Some(crate::data::EcsEntry { bank, row, col, sev });
        }
    }
}
