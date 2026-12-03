// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Physical Layer 9.10 rule checker ([`PhysChecker`]): the SDUC, extension register, command queue and cache rules of
//! [`crate::rules::Rule`] over the decoded bus events. It reports only these rules; the framing, CRC and base timing of the SD bus are the
//! business of `periph::sd::Checker` (the sdx decoder reports what it saw and nothing else).

use crate::dec::{Decoder, Dir, Ev};
use crate::link::Mon;
use crate::mutation::{lim, rule_off};
use crate::rules::Rule;
use crate::wire::*;
use periph::Violation;
use std::collections::BTreeMap;

pub const ERR_MASK: u32 = 0xFDF8_0000;
const ST_OUT_OF_RANGE: u32 = 1 << 31;
const ST_ADDRESS_ERROR: u32 = 1 << 30;
const ST_ILLEGAL: u32 = 1 << 22;
const ST_ERROR: u32 = 1 << 19;

/// Function number of the Performance Enhancement function (see `phys::PEF_FNO`).
const PEF: u8 = crate::phys::PEF_FNO;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cq {
    Tran,
    Rdt,
    Wdt,
    Bsy,
}

#[derive(Clone, Copy, Debug)]
struct CmdCtx {
    idx: u8,
    app: bool,
    arg: u32,
    t: Ps,
    /// The rules decided at the command that the card must not answer it (Q1, Q2, Q3, Q4, Q5).
    no_resp: Option<Rule>,
    /// CMD44 that is valid: commit on its response.
    q44: Option<(u8, bool, u32)>,
    q45: Option<(u8, bool, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BusySrc {
    Other,
    Ext49,
    CqWr,
    Cmd20(u8),
}

pub struct PhysChecker {
    /// The Physical Layer revision the bus is held to (rules introduced later are not applied).
    pub rev: crate::rev::SdRev,
    pub dec: Decoder,
    pub v: Vec<Violation<Rule>>,
    cur: Option<CmdCtx>,
    last: Option<CmdCtx>,
    // ---- SDUC
    hcs_ho2t: Option<(bool, bool)>,
    ext_seen: Option<u8>,
    blkcnt: Option<u32>,
    capacity: Option<u64>,
    expect_addr_err: Option<u8>,
    expect_ill_next: bool,
    oor: Option<(Ps, bool)>,
    await_busy22: bool,
    expect12: bool,
    last_state: Option<u32>,
    // ---- extension registers / cache
    pef: [u8; 512],
    pef_known: bool,
    wr_pending_cmd49: Option<(u32, Ps)>,
    rd_deadline: Option<(Ps, Ps, Rule)>,
    flush_since: Option<Ps>,
    wr260: Option<u8>,
    wr262: Option<u8>,
    // ---- command queue
    cq_en: bool,
    cq: Cq,
    pend44: Option<(u8, bool, u32)>,
    tasks: BTreeMap<u8, (bool, u32, Ps)>,
    ready_seen: [bool; 32],
    seq_next: u8,
    blocks_left: u32,
    first_submit: Option<Ps>,
    busy_src: BusySrc,
    busy_reported: bool,
    last_resp_end: Ps,
    pub n_events: u64,
    trace: bool,
}

impl Default for PhysChecker {
    fn default() -> PhysChecker {
        PhysChecker::new()
    }
}

fn bit(v: u32, n: u32) -> bool {
    v >> n & 1 != 0
}

impl PhysChecker {
    pub fn new() -> PhysChecker {
        PhysChecker {
            rev: crate::rev::SdRev::LATEST,
            dec: Decoder::new(),
            v: Vec::new(),
            cur: None,
            last: None,
            hcs_ho2t: None,
            ext_seen: None,
            blkcnt: None,
            capacity: None,
            expect_addr_err: None,
            expect_ill_next: false,
            oor: None,
            await_busy22: false,
            expect12: false,
            last_state: None,
            pef: [0; 512],
            pef_known: false,
            wr_pending_cmd49: None,
            rd_deadline: None,
            flush_since: None,
            wr260: None,
            wr262: None,
            cq_en: false,
            cq: Cq::Tran,
            pend44: None,
            tasks: BTreeMap::new(),
            ready_seen: [false; 32],
            seq_next: 0,
            blocks_left: 0,
            first_submit: None,
            busy_src: BusySrc::Other,
            busy_reported: false,
            last_resp_end: 0,
            n_events: 0,
            trace: std::env::var_os("SDX_TRACE_EV").is_some(),
        }
    }

    fn viol(&mut self, rule: Rule, t: Ps, msg: String) {
        if rule_off(rule.id()) || rule.since() > self.rev {
            return;
        }
        self.v.push(Violation { rule, t, msg });
    }

    pub fn take(&mut self) -> Vec<Violation<Rule>> {
        std::mem::take(&mut self.v)
    }

    pub fn ids(&self) -> Vec<&'static str> {
        let mut v: Vec<&'static str> = self.v.iter().map(|x| x.rule.id()).collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    fn depth(&self) -> u8 {
        if self.pef_known && self.pef[6] != 0 { self.pef[6] + 1 } else { 32 }
    }

    /// Time based rules: called at every evaluation.
    pub fn tick(&mut self, t: Ps) {
        if let Some((since, limit, rule)) = self.rd_deadline
            && t.saturating_sub(since) > limit {
                self.rd_deadline = None;
                self.viol(rule, t, format!("no data {} ps after the command / response", t - since));
            }
        if let Some(b) = self.dec.busy_since {
            let limit = self.busy_limit();
            if !self.busy_reported && let Some((rule, lim_ps)) = limit && t.saturating_sub(b) > lim_ps {
                self.busy_reported = true;
                self.viol(rule, t, format!("busy for more than {lim_ps} ps"));
            }
        }
    }

    fn busy_limit(&self) -> Option<(Rule, Ps)> {
        match self.busy_src {
            BusySrc::Ext49 => Some((Rule::ExtWriteBusy, lim("ext_busy", 1_000_000_000_000))),
            BusySrc::CqWr => {
                let big = self.dec.ctx.sduc || self.capacity.is_some_and(|c| c > 64 << 20);
                Some((Rule::QWriteBusy, lim("cq_busy", if big { 500_000_000_000 } else { 250_000_000_000 })))
            }
            BusySrc::Cmd20(scc) => {
                let l = match scc {
                    0 => 1_000_000_000_000,
                    7 => 250_000_000_000,
                    8 => 50_000_000_000,
                    _ => return None,
                };
                Some((Rule::Cmd20Busy, lim("cmd20_busy", l)))
            }
            BusySrc::Other => None,
        }
    }

    pub fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        let mut out = Vec::new();
        self.dec.eval(t, bus, h, c, &mut out);
        for ev in out {
            self.n_events += 1;
            self.on(ev);
        }
        self.tick(t);
    }

    /// Feed one event (tests feed synthetic events).
    pub fn on(&mut self, ev: Ev) {
        if self.trace {
            eprintln!("EV {ev:?}");
        }
        match ev {
            Ev::Cmd { t, idx, arg, app, crc_ok, .. } => {
                if crc_ok {
                    self.on_cmd(t, idx, arg, app);
                }
            }
            Ev::Resp { t0, t1, kind, arg, r2, .. } => self.on_resp(t0, t1, kind, arg, r2),
            Ev::NoResp { t, .. } => self.on_noresp(t),
            Ev::Block { t0, t1, dir, data, crc_ok, se_ok, .. } => self.on_block(t0, t1, dir, &data, crc_ok, se_ok),
            Ev::CrcSt { t1, status, .. } => self.on_crcst(t1, status),
            Ev::NoCrcSt { .. } => {}
            Ev::Irq { .. } => {}
            Ev::BusyStart { t } => {
                if self.await_busy22 {
                    self.await_busy22 = false;
                    self.viol(Rule::Cmd22Busy, t, "DAT0 held low after the response to CMD22".into());
                }
            }
            Ev::Busy { t0, t1 } => self.on_busy(t0, t1),
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ commands

    fn on_cmd(&mut self, t: Ps, idx: u8, arg: u32, app: bool) {
        let mut c = CmdCtx { idx, app, arg, t, no_resp: None, q44: None, q45: None };
        self.await_busy22 = false;
        if !app {
            self.sduc_cmd(&mut c);
            self.ext_cmd(&mut c);
            self.cq_cmd(&mut c);
        } else if idx == 41 {
            let (hcs, ho2t) = (bit(arg, 30), bit(arg, 27));
            self.hcs_ho2t = Some((hcs, ho2t));
            if ho2t && !hcs {
                self.viol(Rule::Ho2tHcs, t, "ACMD41 with HO2T = 1 and HCS = 0".into());
            }
        } else if idx == 23 && self.dec.ctx.sduc {
            self.expect_ill_next = false;
        }
        if idx == 8 && !app && arg >> 14 != 0 {
            self.viol(Rule::Cmd8Rsvd, t, format!("CMD8 argument {arg:#x} has reserved bits set"));
        }
        self.cur = Some(c);
    }

    fn sduc_cmd(&mut self, c: &mut CmdCtx) {
        let (idx, arg, t) = (c.idx, c.arg, c.t);
        let sduc = self.dec.ctx.sduc;
        match idx {
            22 => {
                if arg & !(lim("cmd22_mask", 0x3f) as u32) != 0 {
                    self.viol(Rule::Cmd22Arg, t, format!("CMD22 argument {arg:#x} has bits 31:6 set"));
                }
                self.ext_seen = Some((arg & 0x3f) as u8);
            }
            17 | 18 | 24 | 25 | 32 | 33 => {
                if sduc && self.ext_seen.is_none() {
                    self.viol(Rule::Cmd22Missing, t, format!("CMD{idx} without a preceding CMD22"));
                }
                let ext = u64::from(self.ext_seen.take().unwrap_or(0));
                let addr = if sduc { ext << 32 | u64::from(arg) } else { u64::from(arg) };
                if matches!(idx, 17 | 18 | 24 | 25) {
                    let n = if idx == 18 || idx == 25 { u64::from(self.blkcnt.take().unwrap_or(1)) } else { 1 };
                    if let Some(cap) = self.capacity
                        && addr.saturating_add(n) > cap {
                            self.oor = Some((t, false));
                        }
                }
            }
            23 => {
                if self.ext_seen.is_some() {
                    self.viol(Rule::Cmd22Order, t, "CMD23 after CMD22 (CMD23 shall precede CMD22)".into());
                }
                self.blkcnt = Some(arg & 0xffff);
            }
            20 => {
                let (scc, vsc) = (arg >> 28, bit(arg, 27));
                if vsc && (arg & (3 << 22) != 0 || !matches!(scc, 0 | 1 | 4..=8)) {
                    self.viol(Rule::Cmd20Fields, t, format!("CMD20 argument {arg:#x}: reserved bits or SCC {scc} not defined"));
                }
                if vsc && scc == 7 && sduc && self.ext_seen.is_none() {
                    self.viol(Rule::Cmd22Missing, t, "CMD20 Set Free AU without a preceding CMD22".into());
                }
                if vsc && scc == 7 {
                    self.ext_seen = None;
                }
                if vsc {
                    self.busy_src = BusySrc::Cmd20(scc as u8);
                }
            }
            12 | 13 => {
                if idx == 12 {
                    self.ext_seen = None;
                    self.blkcnt = None;
                    if sduc && self.last_state == Some(4) && !self.cq_en {
                        self.expect12 = true;
                    }
                }
            }
            0 => {
                self.ext_seen = None;
                self.blkcnt = None;
            }
            _ => {
                if self.ext_seen.is_some() && sduc {
                    self.expect_addr_err = Some(idx);
                    self.ext_seen = None;
                }
            }
        }
    }

    fn ext_cmd(&mut self, c: &mut CmdCtx) {
        let (idx, arg, t) = (c.idx, c.arg, c.t);
        if !matches!(idx, 48 | 49 | 58 | 59) {
            return;
        }
        if idx == 48 && bit(arg, 26) {
            self.viol(Rule::ExtRsvd, t, "CMD48 argument bit 26 set".into());
        }
        if bit(arg, 31) && bit(arg, 27) {
            self.viol(Rule::ExtIoFno, t, format!("MIO = 1 with FNO bit 3 set (argument {arg:#x})"));
        }
        let off = (arg >> 9) & 0x1ff;
        let len = arg & 0x1ff;
        let mw = idx == 49 && bit(arg, 26);
        if (idx == 48 || (idx == 49 && !mw)) && off + len + 1 > lim("page", 512) as u32 {
            self.viol(Rule::ExtPage, t, format!("page offset {off} + length {len} + 1 exceeds 512"));
        }
        if mw && bit(arg, 16) {
            self.viol(Rule::ExtMask, t, "CMD49 with MW = 1 has argument bit 16 set".into());
        }
        if idx == 48 {
            self.rd_deadline = Some((t, lim("ext_rd", 1_000_000_000_000), Rule::ExtReadTime));
        }
        if idx == 49 {
            self.wr_pending_cmd49 = Some((arg, t));
        }
    }

    fn cq_cmd(&mut self, c: &mut CmdCtx) {
        let (idx, arg, t) = (c.idx, c.arg, c.t);
        if !self.cq_en {
            if (43..=47).contains(&idx) {
                c.no_resp = Some(Rule::QDisabled);
            }
            return;
        }
        let legal = matches!(idx, 0 | 6 | 12 | 13 | 19 | 22 | 23 | 32 | 33 | 38 | 39 | 43..=49 | 55 | 58 | 59);
        if !legal {
            c.no_resp = Some(Rule::QEnabledIllegal);
            return;
        }
        let id = ((arg >> 16) & 0x1f) as u8;
        match idx {
            44 => {
                let blocks = arg & 0xffff;
                let bad = self.tasks.contains_key(&id) || id >= self.depth() || blocks == 0;
                if bad {
                    c.no_resp = Some(Rule::Q44Invalid);
                    self.pend44 = None;
                } else {
                    c.q44 = Some((id, bit(arg, 30), blocks));
                }
                return;
            }
            45 => {
                match self.pend44.take() {
                    Some(p) => c.q45 = Some(p),
                    None => c.no_resp = Some(Rule::Q45NotImmediate),
                }
                return;
            }
            46 | 47 => {
                let rd = idx == 46;
                let seq = self.pef[262] & 2 != 0;
                let ok = self.tasks.get(&id).is_some_and(|k| k.0 == rd) && (if seq { id == self.seq_next } else { self.ready_seen[id as usize] });
                if !ok {
                    c.no_resp = Some(Rule::Q4647Invalid);
                }
            }
            43 => {}
            _ => {}
        }
        let _ = t;
        // any command other than CMD44 / CMD45 invalidates a pending CMD44
        self.pend44 = None;
    }

    // ------------------------------------------------------------------------------------------------------------------ responses

    fn on_noresp(&mut self, t: Ps) {
        let Some(c) = self.cur.take() else { return };
        if !c.app && matches!(c.idx, 17 | 18 | 24 | 25) {
            // an unanswered memory command (illegal in the card's state) cannot report OUT_OF_RANGE
            self.oor = None;
        }
        if c.app && c.idx == 23 && self.dec.ctx.sduc {
            self.expect_ill_next = true;
        }
        if c.idx == 12 && !c.app && self.expect12 {
            self.expect12 = false;
            self.viol(Rule::Cmd12Tran, t, "no response to CMD12 in the transfer state".into());
        }
        self.last = Some(c);
    }

    fn state_check(&mut self, c: &CmdCtx, status: u32, t: Ps) {
        if !self.cq_en {
            return;
        }
        let st = (status >> 9) & 0xf;
        let ok = match self.cq {
            Cq::Tran => st == 4,
            Cq::Rdt => st == 5,
            Cq::Wdt => st == 6,
            Cq::Bsy => st == 4 || st == 7,
        };
        if !ok && !(c.idx == 49 && !c.app) {
            self.viol(Rule::QState, t, format!("CURRENT_STATE {st} while the queue mode state is {:?}", self.cq));
        }
    }

    fn on_resp(&mut self, t0: Ps, t1: Ps, kind: RespKind, arg: u32, r2: u128) {
        self.last_resp_end = t1;
        let Some(c) = self.cur.take() else { return };
        // rules that say the card shall not respond
        if let Some(r) = c.no_resp {
            self.viol(r, t0, format!("CMD{}{} answered", c.idx, if c.app { "(app)" } else { "" }));
        }
        let status = arg;
        let r1 = matches!(kind, RespKind::R1 | RespKind::R1b);
        if r1 {
            if self.expect_ill_next {
                self.expect_ill_next = false;
                if status & ST_ILLEGAL == 0 {
                    self.viol(Rule::Acmd23Sduc, t0, "the R1 after the unanswered ACMD23 has no ILLEGAL_COMMAND".into());
                }
            }
            if self.expect_addr_err == Some(c.idx) {
                self.expect_addr_err = None;
                if status & ST_ADDRESS_ERROR == 0 {
                    self.viol(Rule::AddrErrAfter22, t0, format!("CMD{} after CMD22 without ADDRESS_ERROR", c.idx));
                }
            }
            if !(c.idx == 13 && bit(c.arg, 15) && self.cq_en) {
                self.state_check(&c, status, t0);
                self.last_state = Some((status >> 9) & 0xf);
            }
            if c.idx == 12 && !c.app {
                self.expect12 = false;
            }
            if self.oor.is_some() && matches!(c.idx, 17 | 18 | 24 | 25 | 12 | 13) {
                let (t, seen_first) = self.oor.expect("oor");
                if status & ST_OUT_OF_RANGE != 0 {
                    self.oor = None;
                } else if seen_first || c.idx == 12 || c.idx == 13 {
                    self.oor = None;
                    self.viol(Rule::OutOfRange, t0, format!("the command at {t} ps beyond the capacity never reported OUT_OF_RANGE"));
                } else {
                    self.oor = Some((t, true));
                }
            }
        }
        match (c.idx, c.app, kind) {
            (8, false, RespKind::R7) => {
                if arg & 0xfff != c.arg & 0xfff {
                    self.viol(Rule::Cmd8Echo, t0, format!("R7 {:#x} does not echo {:#x}", arg & 0xfff, c.arg & 0xfff));
                }
            }
            (41, true, RespKind::R3) => self.on_r3(t0, arg),
            (9, false, RespKind::R2) => self.on_csd(t0, r2),
            (6, true, _) => self.dec.ctx.wide = c.arg & 3 == 2,
            (23, true, _) if self.dec.ctx.sduc => {
                if status & ERR_MASK != 0 {
                    self.viol(Rule::Acmd23Sduc, t0, format!("ACMD23 answered with error bits {:#x}", status & ERR_MASK));
                }
            }
            (22, false, _) => {
                if self.dec.ctx.sduc {
                    self.await_busy22 = true;
                    self.cur_after22(t1);
                }
            }
            (43, false, _) if self.cq_en => {
                let op = c.arg & 0xf;
                let id = ((c.arg >> 16) & 0x1f) as u8;
                if !(op == 1 || op == 2) && status & ST_ERROR == 0 {
                    self.viol(Rule::QAbortOp, t0, format!("CMD43 with operation code {op} without ERROR"));
                } else if (op == 1 && self.tasks.is_empty() || op == 2 && !self.tasks.contains_key(&id)) && status & ST_ERROR != 0 {
                    self.viol(Rule::QAbortOp, t0, "CMD43 on an empty queue / unknown task reports ERROR".into());
                }
                if op == 1 {
                    self.tasks.clear();
                    self.ready_seen = [false; 32];
                    self.seq_next = 0;
                    self.first_submit = None;
                } else if op == 2 {
                    self.tasks.remove(&id);
                    self.ready_seen[id as usize] = false;
                }
            }
            (44, false, _) => {
                if let Some(p) = c.q44 {
                    self.pend44 = Some(p);
                }
            }
            (45, false, _) => {
                if let Some((id, rd, blocks)) = c.q45 {
                    self.tasks.insert(id, (rd, blocks, t1));
                    if self.first_submit.is_none() {
                        self.first_submit = Some(t1);
                    }
                    self.ready_seen[id as usize] = false;
                }
            }
            (13, false, _) if self.cq_en && bit(c.arg, 15) => {
                for i in 0..32 {
                    self.ready_seen[i] = bit(status, i as u32);
                }
                if status == 0 {
                    if let Some(f) = self.first_submit
                        && t0.saturating_sub(f) > lim("q_ready", 250_000_000_000) && !self.tasks.is_empty() {
                            self.first_submit = None;
                            self.viol(Rule::QReady, t0, format!("no task ready {} ps after the submission", t0 - f));
                        }
                } else {
                    self.first_submit = None;
                }
            }
            (46 | 47, false, _) if self.cq_en => {
                let id = ((c.arg >> 16) & 0x1f) as u8;
                if c.no_resp.is_none()
                    && let Some((_, blocks, _)) = self.tasks.remove(&id) {
                        self.ready_seen[id as usize] = false;
                        self.seq_next = self.seq_next.wrapping_add(1);
                        self.blocks_left = blocks;
                        if c.idx == 46 {
                            self.cq = Cq::Rdt;
                            self.rd_deadline = Some((t1, lim("q_rd", 100_000_000_000), Rule::QReadStart));
                        } else {
                            self.cq = Cq::Wdt;
                            self.busy_src = BusySrc::CqWr;
                        }
                    }
            }
            _ => {}
        }
        self.last = Some(c);
        if r1 && !(c.idx == 13) {
            self.busy_src = if c.idx == 49 && !c.app {
                BusySrc::Ext49
            } else if c.idx == 20 && !c.app {
                self.busy_src
            } else if self.busy_src == BusySrc::CqWr && c.idx == 47 {
                BusySrc::CqWr
            } else {
                BusySrc::Other
            };
        }
    }

    fn cur_after22(&mut self, _t: Ps) {}

    fn on_r3(&mut self, t0: Ps, ocr: u32) {
        let ready = bit(ocr, 31);
        if !ready {
            return;
        }
        let (ccs, co2t) = (bit(ocr, 30), bit(ocr, 27));
        if co2t {
            self.dec.ctx.sduc = true;
            if !ccs {
                self.viol(Rule::Co2tCcs, t0, "CO2T = 1 with CCS = 0".into());
            }
            if let Some((hcs, ho2t)) = self.hcs_ho2t
                && !(hcs && ho2t) {
                    self.viol(Rule::AcmdSducReady, t0, format!("SDUC card completed ACMD41 for HCS = {hcs}, HO2T = {ho2t}"));
                }
        }
    }

    fn on_csd(&mut self, t0: Ps, csd: u128) {
        let structure = (csd >> 126) as u8 & 3;
        let c_size = match structure {
            1 => (csd >> 48) as u64 & 0x3f_ffff,
            2 => (csd >> 48) as u64 & 0x0fff_ffff,
            _ => 0,
        };
        if structure >= 1 {
            self.capacity = Some((c_size + 1) * 1024);
        }
        if self.dec.ctx.sduc && (structure != 2 || !reg_crc_ok(csd | 1)) {
            self.capacity = None;
            self.viol(Rule::CsdV3, t0, format!("SDUC CSD has CSD_STRUCTURE {structure} / bad CRC7"));
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ data

    fn on_block(&mut self, t0: Ps, t1: Ps, dir: Dir, data: &[u8], crc_ok: bool, se_ok: bool) {
        let Some(c) = self.last else { return };
        if dir == Dir::Rd {
            if let Some((since, limit, rule)) = self.rd_deadline.take()
                && t0.saturating_sub(since) > limit {
                    self.viol(rule, t0, format!("data started {} ps after the command / response", t0 - since));
                }
            if self.oor.is_some() && matches!(c.idx, 17 | 18) {
                self.oor = None;
                self.viol(Rule::OutOfRange, t0, "data moved for an address beyond the capacity".into());
            }
            if c.app && c.idx == 22 && self.dec.ctx.sduc && (!crc_ok || !se_ok) {
                self.viol(Rule::Acmd22Block, t0, "ACMD22 block of an SDUC card is not 64 bits + CRC16".into());
            }
            if c.idx == 48 && !c.app {
                self.on_ext_read(&c, t0, data);
            }
            if c.idx == 13 && c.app && data.len() == 64 {
                let width_ok = (data[0] >> 6) == if self.dec.ctx.wide { 2 } else { 0 };
                if !width_ok || data[8] > 4 {
                    self.viol(Rule::SdStatus, t0, format!("SD Status DAT_BUS_WIDTH {} SPEED_CLASS {}", data[0] >> 6, data[8]));
                }
            }
            if c.idx == 46 && self.cq == Cq::Rdt {
                self.blocks_left = self.blocks_left.saturating_sub(1);
                if self.blocks_left == 0 {
                    self.cq = Cq::Tran;
                } else {
                    self.rd_deadline = None;
                }
            }
        } else if c.idx == 49 && !c.app {
            if let Some((arg, _)) = self.wr_pending_cmd49.take() {
                self.on_ext_write(arg, data, t1);
            }
        } else if c.idx == 47 && self.cq == Cq::Wdt {
            self.blocks_left = self.blocks_left.saturating_sub(1);
        }
    }

    fn on_crcst(&mut self, _t: Ps, _status: u8) {
        if self.cq == Cq::Wdt && self.blocks_left == 0 {
            self.cq = Cq::Bsy;
        }
    }

    fn on_busy(&mut self, t0: Ps, t1: Ps) {
        if let Some((rule, limit)) = self.busy_limit()
            && !self.busy_reported && t1.saturating_sub(t0) > limit {
                self.viol(rule, t1, format!("busy for {} ps", t1 - t0));
            }
        self.busy_reported = false;
        if self.cq == Cq::Bsy {
            self.cq = Cq::Tran;
        }
        if self.cq == Cq::Wdt && self.blocks_left == 0 {
            self.cq = Cq::Tran;
        }
    }

    // ------------------------------------------------------------------------------------------------------------------ extension registers

    fn on_ext_read(&mut self, c: &CmdCtx, t0: Ps, data: &[u8]) {
        let (mio, fno) = (bit(c.arg, 31), ((c.arg >> 27) & 0xf) as u8);
        if mio || fno != PEF {
            return;
        }
        let page = ((c.arg >> 18) & 0xff) as usize;
        if page != 0 {
            return;
        }
        let off = ((c.arg >> 9) & 0x1ff) as usize;
        let len = (c.arg & 0x1ff) as usize;
        let n = (len + 1).min(512 - off);
        // P2: the R/W bits read back as written
        for (i, &b) in data.iter().take(n).enumerate() {
            let o = off + i;
            if o == 260 && self.pef_known && self.pef[4] & 1 != 0
                && let Some(w) = self.wr260
                    && b & 1 != w & 1 {
                        self.viol(Rule::CfgReadback, t0, format!("Cache Enable reads {} after writing {}", b & 1, w & 1));
                    }
            if o == 262 && self.pef_known && self.pef[6] != 0
                && let Some(w) = self.wr262
                    && b & 3 != w & 3 {
                        self.viol(Rule::CfgReadback, t0, format!("Enable CQ / mode read {} after writing {}", b & 3, w & 3));
                    }
            if o == 261 && b & 1 != 0
                && let Some(s) = self.flush_since
                    && t0.saturating_sub(s) > lim("flush", 1_000_000_000_000) {
                        self.flush_since = None;
                        self.viol(Rule::FlushTime, t0, format!("Flush Cache still set {} ps after it was set", t0 - s));
                    }
            if o == 261 && b & 1 == 0 {
                self.flush_since = None;
            }
            if !(8..257).contains(&o) {
                self.pef[o] = b;
            }
            if o < 8 {
                self.pef_known = true;
            }
        }
    }

    fn on_ext_write(&mut self, arg: u32, data: &[u8], t_end: Ps) {
        let (mio, fno) = (bit(arg, 31), ((arg >> 27) & 0xf) as u8);
        if mio || fno != PEF || ((arg >> 18) & 0xff) != 0 {
            return;
        }
        let off = ((arg >> 9) & 0x1ff) as usize;
        let mw = bit(arg, 26);
        let len = (arg & 0x1ff) as usize;
        let mut writes: Vec<(usize, u8)> = Vec::new();
        if mw {
            let m = (arg >> 8) as u8;
            writes.push((off, (self.pef[off] & !m) | (data[0] & m)));
        } else {
            for (i, &b) in data.iter().take(len.min(511) + 1).enumerate() {
                if off + i < 512 {
                    writes.push((off + i, b));
                }
            }
        }
        for (o, b) in writes {
            match o {
                260 => self.wr260 = Some(b),
                262 => {
                    self.wr262 = Some(b);
                    let en = b & 1 != 0;
                    if en && self.pef[260] & 1 == 0 && self.wr260.is_none_or(|w| w & 1 == 0) {
                        self.viol(Rule::QNeedsCache, t_end, "command queue enabled while the cache is disabled".into());
                    }
                    if en != self.cq_en {
                        self.cq_en = en;
                        self.tasks.clear();
                        self.pend44 = None;
                        self.ready_seen = [false; 32];
                        self.seq_next = 0;
                        self.first_submit = None;
                        self.cq = Cq::Tran;
                    }
                }
                261 if b & 1 != 0 => self.flush_since = Some(t_end),
                _ => {}
            }
            if o >= 257 {
                self.pef[o] = b;
            }
        }
    }
}

impl Mon for PhysChecker {
    fn eval(&mut self, t: Ps, bus: &Bus, h: &Drive, c: &Drive) {
        PhysChecker::eval(self, t, bus, h, c);
    }
}
