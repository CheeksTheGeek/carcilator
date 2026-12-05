// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The UFSHCI checker: host software rules (`HCI-H*`: what the driver writes to registers and descriptors) and host controller rules
//! (`HCI-X*`: what the controller does with them), observed at the register interface, the descriptors in host memory and the UPIUs the
//! controller exchanges with the device. It keeps its own model of the interrupt aggregation logic of 5.3.11 / 7.2.3 and compares the
//! controller with it picosecond by picosecond.

use crate::chk::{lim, Rep};
use crate::hci::{hcsb, isb, ocs, reg, uic, Hci, UTMRD_BYTES, UTRD_BYTES};
use crate::mem::Mem;
use crate::rules::Rule;
use crate::upiu::{tc, Upiu};
use periph::Ps;
use std::collections::BTreeMap;

#[path = "hchk_mcq.rs"]
mod hchk_mcq;

pub const HCE_MAX_PS: i64 = 1_000_000_000;
pub const IA_UNIT_PS: i64 = 40_000_000;
/// Auto-hibernate (defined here): the link is in Hibernate within `AH8_LATE_PS` after the idle timer ran out and out of it within `AH8_WAKE_PS` of a request.
pub const AH8_LATE_PS: Ps = 1_000_000;
pub const AH8_WAKE_PS: Ps = 100_000_000;

#[derive(Clone, Debug, Default)]
struct Slot {
    tag: u8,
    code: u8,
    interrupt: bool,
    valid: bool,
    prdt: Vec<(u64, u32)>,
    ucd: u64,
    ruo: u32,
    data_in: Vec<(u32, Vec<u8>)>,
    order: u32,
}

pub struct HciChk {
    pub rep: Rep,
    hce_seen: bool,
    hce_w_at: Option<Ps>,
    prev_db: u32,
    prev_tm: u32,
    prev_is: u32,
    prev_ucrdy: bool,
    uic_cmd: Option<u8>,
    slots: BTreeMap<u32, Slot>,
    tm_slots: BTreeMap<u32, u8>,
    last_resp: BTreeMap<u8, Vec<u8>>,
    last_tm_resp: BTreeMap<u8, Vec<u8>>,
    sw_cleared: u32,
    ia_en: bool,
    ia_thr: u32,
    ia_val: u32,
    ia_counter: u32,
    timer_at: Option<i64>,
    batch: Vec<u32>,
    batch_pos: usize,
    /// auto-hibernate: the AHIT value written, the time the idle period started (last register access or the moment the controller became idle),
    /// whether the controller was idle at the last look, the entries already judged, whether a late entry was reported for this idle period,
    /// the time of the request that must wake the link
    ahit: u32,
    ah_last: Ps,
    ah_was_idle: bool,
    ah_seen: usize,
    ah_late: bool,
    ah_wake: Option<Ps>,
    ah_wake_t: Option<Ps>,
    ah_seen_x: usize,
    mq: hchk_mcq::MqShadow,
    pub counts: HciCounts,
}

#[derive(Clone, Debug, Default)]
pub struct HciCounts {
    pub doorbells: u64,
    pub completions: u64,
    pub ia_count_checks: u64,
    pub ia_timer_checks: u64,
    pub interrupt_cmds: u64,
    pub uic: u64,
    pub tm: u64,
    pub data_out: u64,
    pub batches: u64,
}

impl HciChk {
    pub fn new() -> HciChk {
        HciChk {
            rep: Rep::default(),
            hce_seen: false,
            hce_w_at: None,
            prev_db: 0,
            prev_tm: 0,
            prev_is: 0,
            prev_ucrdy: false,
            uic_cmd: None,
            slots: BTreeMap::new(),
            tm_slots: BTreeMap::new(),
            last_resp: BTreeMap::new(),
            last_tm_resp: BTreeMap::new(),
            sw_cleared: 0,
            ia_en: false,
            ia_thr: 0,
            ia_val: 0,
            ia_counter: 0,
            timer_at: None,
            batch: Vec::new(),
            batch_pos: 0,
            ahit: 0,
            ah_last: 0,
            ah_was_idle: false,
            ah_seen: 0,
            ah_late: false,
            ah_wake: None,
            ah_wake_t: None,
            ah_seen_x: 0,
            mq: hchk_mcq::MqShadow::default(),
            counts: HciCounts::default(),
        }
    }

    pub fn rules(&self) -> Vec<Rule> {
        self.rep.rules()
    }

    fn inspect_utrd(&mut self, t: Ps, s: u32, mem: &Mem, hci: &Hci) -> Slot {
        let b = hci.utrlba + UTRD_BYTES * u64::from(s);
        let dw0 = mem.r32(b);
        let ct = dw0 >> 28;
        let dd = (dw0 >> 25) & 3;
        let dw4 = mem.r32(b + 16);
        let ucd = u64::from(mem.r32(b + 20)) << 32 | u64::from(dw4 & !0x7f);
        let ruo = mem.r32(b + 24) >> 16;
        let rul = mem.r32(b + 24) & 0xffff;
        let prdto = mem.r32(b + 28) >> 16;
        let prdtl = mem.r32(b + 28) & 0xffff;
        let mut valid = true;
        let mut fl = |rep: &mut Rep, r: Rule, m: String| {
            rep.flag(t, r, m);
            valid = false;
        };
        if dw4 & 0x7f != 0 {
            fl(&mut self.rep, Rule::UcdbaAlign, format!("UCDBA {dw4:08x}"));
        }
        if ct != 1 {
            fl(&mut self.rep, Rule::UtrdCt, format!("CT {ct}"));
        }
        if mem.r32(b + 8) & 0xff != u32::from(ocs::INVALID) {
            fl(&mut self.rep, Rule::UtrdOcsInit, format!("OCS {:02x} at doorbell", mem.r32(b + 8) & 0xff));
        }
        if (dd == 0) != (prdtl == 0) || dd == 3 {
            fl(&mut self.rep, Rule::PrdtDirection, format!("DD {dd} PRDTL {prdtl}"));
        }
        let hdr = mem.vec(ucd, 32);
        let (code, tag, usz) = match Upiu::parse(&hdr) {
            Some(u) => (u.code(), u.tag, 32 + u.ehs_len as usize * 32 + crate::upiu::pad4(u.dsl as usize)),
            None => (0, 0, 32),
        };
        if ruo % 2 != 0 || prdto % 2 != 0 || (ruo as usize) * 4 < usz || (prdtl > 0 && (prdto as u64) * 4 < (u64::from(ruo) + u64::from(rul)) * 4) {
            fl(&mut self.rep, Rule::RespOffset, format!("RUO {ruo} RUL {rul} PRDTO {prdto} command UPIU {usz} bytes"));
        }
        let mut prdt = Vec::new();
        for i in 0..prdtl {
            let e = ucd + u64::from(prdto) * 4 + 16 * u64::from(i);
            let lo = mem.r32(e);
            let dbc = mem.r32(e + 12) & 0x3_ffff;
            if lo & 3 != 0 || dbc & 3 != 3 || mem.r32(e + 12) >> 18 != 0 {
                fl(&mut self.rep, Rule::PrdtEntry, format!("PRDT entry {i}: DBA {lo:08x} DBC {:08x}", mem.r32(e + 12)));
            }
            prdt.push((u64::from(mem.r32(e + 4)) << 32 | u64::from(lo & !3), dbc + 1));
        }
        Slot { tag, code, interrupt: dw0 >> 24 & 1 != 0, valid, prdt, ucd, ruo, data_in: Vec::new(), order: 0 }
    }

    /// A register access seen by the checker before the controller reacts to it.
    pub fn mmio(&mut self, t: Ps, write: bool, off: u32, v: u32, hci: &Hci, mem: &Mem) {
        // 5.2.7: every register access of software stops the idle timer
        self.ah_last = t;
        self.ah_late = false;
        if write && hci.hce {
            self.mq_mmio(t, off, v, hci, mem);
        }
        if write && hci.ah8_in && (matches!(off, reg::UTRLDBR | reg::UTMRLDBR) && v != 0 || off == reg::UICCMD || (0..crate::mcq::MAXQ).any(|y| off == crate::mcq::sqdao(y) + 4)) {
            self.ah_wake = Some(t);
            self.ah_wake_t = Some(t);
        }
        if !write {
            if off == reg::HCE && v & 1 == 1 {
                self.hce_seen = true;
            }
            return;
        }
        if off != reg::HCE && !self.hce_seen {
            self.rep.flag(t, Rule::HceFirst, format!("write to {off:#x} before HCE read 1"));
        }
        match off {
            reg::HCE => {
                if v & 1 == 0 {
                    self.hce_seen = false;
                } else if !hci.hce {
                    self.hce_w_at = Some(t);
                }
            }
            reg::UICCMD => {
                if hci.hcs & hcsb::UCRDY == 0 {
                    self.rep.flag(t, Rule::UicReady, "UICCMD written while UCRDY = 0".into());
                }
                self.uic_cmd = Some((v & 0xff) as u8);
                self.prev_ucrdy = false;
            }
            reg::UTRLRSR if v & 1 == 1 && hci.hcs & hcsb::UTRLRDY == 0 => self.rep.flag(t, Rule::RunStopReady, "UTRLRSR set while UTRLRDY = 0".into()),
            reg::UTMRLRSR if v & 1 == 1 && hci.hcs & hcsb::UTMRLRDY == 0 => self.rep.flag(t, Rule::RunStopReady, "UTMRLRSR set while UTMRLRDY = 0".into()),
            reg::AHIT => {
                if v >> 10 & 7 > 5 || v >> 13 != 0 {
                    self.rep.flag(t, Rule::Ah8Write, format!("AHIT {v:08x}: reserved timer scale or reserved bits"));
                }
                self.ahit = v & 0x1fff;
            }
            reg::UTRLBA | reg::UTMRLBA if v & 0x3ff != 0 => self.rep.flag(t, Rule::ListBaseAlign, format!("list base {v:08x}")),
            reg::UTRLDBR if v != 0 => {
                if !hci.utrlrsr {
                    self.rep.flag(t, Rule::DoorbellRunning, "UTRLDBR written while UTRLRSR = 0".into());
                    return;
                }
                if v & hci.utrldbr != 0 {
                    self.rep.flag(t, Rule::DoorbellSlot, format!("UTRLDBR {v:08x} rings busy slots {:08x}", hci.utrldbr));
                }
                let new = v & !hci.utrldbr;
                self.prev_db |= new;
                self.counts.batches += u64::from(new.count_ones() > 1);
                self.batch.clear();
                self.batch_pos = 0;
                for s in 0..32 {
                    if new >> s & 1 != 0 {
                        self.counts.doorbells += 1;
                        let mut sl = self.inspect_utrd(t, s, mem, hci);
                        sl.order = self.batch.len() as u32;
                        self.batch.push(sl.tag as u32);
                        self.slots.insert(s, sl);
                    }
                }
            }
            reg::UTMRLDBR if v != 0 => {
                if !hci.utmrlrsr {
                    self.rep.flag(t, Rule::DoorbellRunning, "UTMRLDBR written while UTMRLRSR = 0".into());
                }
                self.prev_tm |= v & 0xff;
                for s in 0..8 {
                    if v >> s & 1 != 0 && hci.utmrldbr >> s & 1 == 0 {
                        let b = hci.utmrlba + UTMRD_BYTES * u64::from(s);
                        let u = Upiu::parse(&mem.vec(b + 16, 32));
                        self.tm_slots.insert(s, u.map_or(0, |u| u.tag));
                    }
                }
            }
            reg::UTRLCLR => {
                for s in 0..32 {
                    if v >> s & 1 == 0 && hci.utrldbr >> s & 1 != 0 {
                        self.sw_cleared |= 1 << s;
                    }
                }
            }
            reg::UTRIACR => {
                if v & (1 << 24) != 0 && hci.utrldbr != 0 {
                    self.rep.flag(t, Rule::IaWrite, "IACTH / IATOVAL written with requests outstanding".into());
                }
                self.ia_en = v >> 31 != 0;
                if v & (1 << 24) != 0 {
                    self.ia_thr = (v >> 8) & 0x1f;
                    self.ia_val = v & 0xff;
                }
                if v & (1 << 16) != 0 {
                    self.ia_counter = 0;
                    self.timer_at = None;
                }
            }
            _ => {}
        }
    }

    /// The UPIUs the controller exchanges with the device (`mem`: host memory at that moment).
    pub fn link(&mut self, t: Ps, to_dev: bool, b: &[u8], mem: &Mem, hci: &Hci) {
        let Some(u) = Upiu::parse(b) else { return };
        if to_dev {
            self.mq_tx(t, &u, hci);
        }
        if !to_dev {
            match u.code() {
                tc::NOP_IN | tc::RESPONSE | tc::QUERY_RESP | tc::REJECT => {
                    self.last_resp.insert(u.tag, b.to_vec());
                }
                tc::TM_RESP => {
                    self.last_tm_resp.insert(u.tag, b.to_vec());
                }
                tc::DATA_IN => {
                    if let Some(s) = self.slots.values_mut().find(|s| s.tag == u.tag) {
                        s.data_in.push((u.buf_offset(), u.data[..(u.xfer_count() as usize).min(u.data.len())].to_vec()));
                    }
                }
                _ => {}
            }
            return;
        }
        if matches!(u.code(), tc::COMMAND | tc::NOP_OUT | tc::QUERY_REQ) && self.batch.len() > 1 {
            // DispatchOrder (X7): the UPIUs of one doorbell write leave in slot order
            if let Some(p) = self.batch.iter().position(|&x| x == u32::from(u.tag)) {
                if p < self.batch_pos {
                    self.rep.flag(t, Rule::DispatchOrder, format!("request with tag {} sent after a request of a higher slot", u.tag));
                }
                self.batch_pos = self.batch_pos.max(p);
            }
        }
        if u.code() == tc::DATA_OUT {
            self.counts.data_out += 1;
            // the payload comes from the memory the PRDT describes, at the offset the DATA OUT UPIU states (7.2.2.2 Table 2)
            if let Some(s) = self.slots.values().find(|s| s.tag == u.tag) {
                let (off, cnt) = (u.buf_offset(), u.xfer_count().min(u.data.len() as u32));
                let mut exp = vec![0u8; cnt as usize];
                let mut base = 0u32;
                for &(a, l) in &s.prdt {
                    for k in 0..cnt {
                        let p = off + k;
                        if p >= base && p < base + l {
                            exp[k as usize] = mem.vec(a + u64::from(p - base), 1)[0];
                        }
                    }
                    base += l;
                }
                if exp[..] != u.data[..cnt as usize] {
                    self.rep.flag(t, Rule::DataOutBuilt, format!("DATA OUT offset {off} count {cnt} differs from the PRDT memory"));
                }
            }
        }
    }

    /// The idle timer in ps for the AHIT value the host wrote (None: disabled).
    fn ah8_timer(&self) -> Option<Ps> {
        let (itv, ts) = (u64::from(self.ahit & 0x3ff), (self.ahit >> 10 & 7) as usize);
        (itv != 0 && ts < crate::hci::AH8_SCALE_PS.len()).then(|| itv * crate::hci::AH8_SCALE_PS[ts])
    }

    /// Auto-hibernate rules (5.2.7): not before the idle timer ran out (X14), in time after it (X15), the link up again after a request (X16).
    pub fn ah8_check(&mut self, t: Ps, hci: &Hci) {
        let idle = hci.ah8_idle() && hci.link_up && !hci.hibernated;
        if idle && !self.ah_was_idle {
            self.ah_last = t;
            self.ah_late = false;
        }
        self.ah_was_idle = idle;
        let timer = self.ah8_timer();
        for &e in &hci.ah8_enters[self.ah_seen.min(hci.ah8_enters.len())..] {
            match timer {
                Some(d) if e >= self.ah_last + d => {
                    if e > self.ah_last + d + lim("ah8_late", AH8_LATE_PS as i64) as Ps {
                        self.rep.flag(e, Rule::Ah8Late, format!("auto-hibernate entered {} ps after the idle timer ran out", e - self.ah_last - d));
                    }
                }
                _ => self.rep.flag(e, Rule::Ah8Enter, format!("auto-hibernate entered {} ps after the idle period started, timer {timer:?}", e as i64 - self.ah_last as i64)),
            }
        }
        self.ah_seen = hci.ah8_enters.len();
        if let Some(d) = timer {
            if idle && !hci.ah8_in && !self.ah_late && t > self.ah_last + d + lim("ah8_late", AH8_LATE_PS as i64) as Ps {
                self.ah_late = true;
                self.rep.flag(t, Rule::Ah8Late, format!("idle for {} ps, timer {d} ps, the link is still up", t - self.ah_last));
            }
        }
        for &e in &hci.ah8_exits[self.ah_seen_x.min(hci.ah8_exits.len())..] {
            if let Some(w) = self.ah_wake_t.take() {
                if e > w + lim("ah8_wake", AH8_WAKE_PS as i64) as Ps {
                    self.rep.flag(t, Rule::Ah8Exit, format!("the link came up {} ps after a request", e - w));
                }
            }
        }
        self.ah_seen_x = hci.ah8_exits.len();
        if let Some(w) = self.ah_wake {
            if !hci.ah8_in {
                self.ah_wake = None;
            } else if t > w + lim("ah8_wake", AH8_WAKE_PS as i64) as Ps {
                self.ah_wake = None;
                self.rep.flag(t, Rule::Ah8Exit, format!("the link was not brought up {} ps after a request", t - w));
            }
        }
    }

    /// Called after every controller step with the state at time `t`.
    pub fn sync(&mut self, t: Ps, hci: &Hci, mem: &Mem) {
        self.ah8_check(t, hci);
        self.mq_sync(t, hci, mem);
        // HCE (X1)
        if let Some(w) = self.hce_w_at {
            if hci.hce {
                if (t - w) as i64 > lim("hce_max", HCE_MAX_PS) {
                    self.rep.flag(t, Rule::HceReady, format!("HCE read 1 {} ps after it was written", t - w));
                }
                self.hce_w_at = None;
            } else if (t - w) as i64 > lim("hce_max", HCE_MAX_PS) {
                self.rep.flag(t, Rule::HceReady, format!("HCE still 0 {} ps after it was written", t - w));
                self.hce_w_at = None;
            }
        }
        let is_now = hci.is;
        let rose = is_now & !self.prev_is;
        // UIC (X11)
        let ucrdy = hci.hcs & hcsb::UCRDY != 0;
        if ucrdy && !self.prev_ucrdy && self.uic_cmd.is_some() {
            self.counts.uic += 1;
            let op = self.uic_cmd.take().unwrap();
            if is_now & isb::UCCS == 0 || (op == uic::DME_LINKSTARTUP && hci.hcs & hcsb::DP == 0 && hci.ucmdarg[1] & 0xff == 0) {
                self.rep.flag(t, Rule::UicComplete, format!("UIC command {op:02x} completed without UCCS / DP"));
            }
        }
        self.prev_ucrdy = ucrdy;
        // completions of transfer requests (X2, X3, X6, X8, X9, X12, X4, X5)
        let done = self.prev_db & !hci.utrldbr;
        let mut expect_rise: Option<Rule> = None;
        let mut uncounted = false;
        for s in 0..32u32 {
            if done >> s & 1 == 0 {
                continue;
            }
            if self.sw_cleared >> s & 1 != 0 {
                self.sw_cleared &= !(1 << s);
                self.slots.remove(&s);
                continue;
            }
            self.counts.completions += 1;
            let sl = self.slots.remove(&s).unwrap_or_default();
            if hci.utrlcnr >> s & 1 == 0 {
                self.rep.flag(t, Rule::CompletionBits, format!("slot {s} completed without its UTRLCNR bit"));
            }
            let b = hci.utrlba + UTRD_BYTES * u64::from(s);
            let ocs_v = (mem.r32(b + 8) & 0xff) as u8;
            if sl.valid && ocs_v != ocs::SUCCESS {
                self.rep.flag(t, Rule::OcsReport, format!("slot {s} completed with OCS {ocs_v:02x}"));
            }
            if let Some(resp) = self.last_resp.get(&sl.tag) {
                let stored = mem.vec(sl.ucd + u64::from(sl.ruo) * 4, resp.len());
                if stored != *resp && sl.valid {
                    self.rep.flag(t, Rule::ResponseStored, format!("slot {s} Response UPIU in memory differs from the one the device sent"));
                }
            }
            if !sl.data_in.is_empty() && sl.valid {
                let mut ok = true;
                for (off, d) in &sl.data_in {
                    let mut base = 0u32;
                    for &(a, l) in &sl.prdt {
                        for (k, byte) in d.iter().enumerate() {
                            let p = off + k as u32;
                            if p >= base && p < base + l && mem.vec(a + u64::from(p - base), 1)[0] != *byte {
                                ok = false;
                            }
                        }
                        base += l;
                    }
                }
                if !ok {
                    self.rep.flag(t, Rule::DataInPlaced, format!("slot {s} DATA IN payload not in the PRDT memory"));
                }
            }
            // interrupt aggregation model (7.2.3)
            let counted = !matches!(sl.code, tc::NOP_OUT | tc::QUERY_REQ);
            if !counted {
                uncounted = true;
            }
            if sl.interrupt {
                self.counts.interrupt_cmds += 1;
                expect_rise = Some(Rule::InterruptCmd);
            } else if ocs_v != ocs::SUCCESS {
                expect_rise = Some(Rule::OcsReport);
            } else if counted && self.ia_en {
                if self.ia_thr != 0 && self.ia_counter < self.ia_thr {
                    self.ia_counter += 1;
                    if self.ia_counter == self.ia_thr {
                        self.counts.ia_count_checks += 1;
                        expect_rise = Some(Rule::IaCount);
                    }
                } else if self.ia_thr == 0 {
                    self.ia_counter += 1;
                }
                if self.ia_counter == 1 && self.ia_val != 0 && self.timer_at.is_none() {
                    self.timer_at = Some(t as i64 + lim("ia_unit", IA_UNIT_PS) * i64::from(self.ia_val));
                }
            }
        }
        // the status bit: the controller must set it exactly for the causes the model predicts
        let utrcs_rose = rose & isb::UTRCS != 0;
        let timer_due = self.timer_at.is_some_and(|x| x == t as i64);
        if utrcs_rose {
            if let Some(e) = self.timer_at {
                if e == t as i64 {
                    self.counts.ia_timer_checks += 1;
                    self.timer_at = None;
                } else if expect_rise.is_none() && (t as i64) < e {
                    self.rep.flag(t, Rule::IaTimer, format!("IS.UTRCS set {} ps before the timer expiry", e - t as i64));
                    self.timer_at = None;
                } else if expect_rise.is_none() {
                    self.rep.flag(t, Rule::IaTimer, format!("IS.UTRCS set {} ps after the timer expiry", t as i64 - e));
                    self.timer_at = None;
                }
            } else if expect_rise.is_none() {
                let r = if uncounted { Rule::NoCountQuery } else { Rule::IaCount };
                self.rep.flag(t, r, "IS.UTRCS set without a cause".into());
            }
        } else if let Some(e) = expect_rise {
            if is_now & isb::UTRCS == 0 && e != Rule::OcsReport {
                self.rep.flag(t, e, "IS.UTRCS not set at the completion".into());
            }
        }
        if let Some(e) = self.timer_at {
            if (t as i64) > e && !timer_due {
                if is_now & isb::UTRCS == 0 {
                    self.rep.flag(t, Rule::IaTimer, format!("IS.UTRCS not set {} ps after the timer expiry", t as i64 - e));
                }
                self.timer_at = None;
            }
        }
        // task management completions (X13)
        let tdone = self.prev_tm & !hci.utmrldbr;
        for s in 0..8u32 {
            if tdone >> s & 1 == 0 {
                continue;
            }
            self.counts.tm += 1;
            let b = hci.utmrlba + UTMRD_BYTES * u64::from(s);
            let tag = self.tm_slots.remove(&s).unwrap_or(0);
            let o = mem.r32(b + 8) & 0xff;
            let stored = mem.vec(b + 48, 32);
            let ok = o == 0 && self.last_tm_resp.get(&tag).is_none_or(|r| stored == r[..32.min(r.len())]) && (is_now & isb::UTMRCS != 0);
            if !ok {
                self.rep.flag(t, Rule::TmComplete, format!("task management slot {s}: OCS {o:02x}"));
            }
        }
        self.prev_db = hci.utrldbr;
        self.prev_tm = hci.utmrldbr;
        self.prev_is = is_now;
    }
}
