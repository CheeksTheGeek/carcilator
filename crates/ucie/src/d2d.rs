// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Die-to-Die Adapter (UCIe 4.0 chapter 3): the Standard 256B End Header flit (Format 3, Figures 3-14, 3-15, Tables 3-4, 3-5), the flit CRC (3.7), retry (3.8), parameter
//! exchange (3.2.1.2: {AdvCap.Adapter} / {FinCap.Adapter}), the Adapter link state machine (RDI Active, FDI bring-up) and a protocol layer stub that supplies payload.
//!
//! Scope (README section 8): Format 3 with Retry for Streaming and PCIe Flit Mode, one stack, no Sequence Number Handshake Phase (both sides start at sequence number 1), Ack / Nak
//! carried by NOP flits, payload flits carry an Explicit Sequence Number. Raw Format, 68B Flit Format, Start Header and Latency-Optimized formats are decoded by the checker only
//! as far as `FlitFormat` names them (not generated).

use crate::ifc;
use crate::phy::{Phy, RDI_ACTIVE};
use crate::sb;
use std::collections::VecDeque;

/// Bytes of a flit.
pub const FLIT: usize = 256;
/// Payload bytes of Format 3 the Protocol Layer supplies: 3 chunks of 64B and 44B of chunk 3 (bytes 0..235).
pub const PAYLOAD: usize = 236;
/// Flit header bytes of Format 3 (End Header): FH B0 at 236, FH B1 at 237; DLP B2..B5 at 238..241; 10 reserved bytes; CRC0 at 252, 253, CRC1 at 254, 255.
pub const OFF_FH: usize = 236;
pub const OFF_DLP: usize = 238;
pub const OFF_RSVD: usize = 242;
pub const OFF_CRC: usize = 252;

/// Protocol identifiers (Flit Header byte 0 bits 7:6) in PCIe Flit Mode / Streaming (Table 3-4).
pub const PID_NOP: u8 = 0;
pub const PID_PCIE: u8 = 1;
pub const PID_STREAM: u8 = 1;
/// Flit type (byte 1 bits 7:6).
pub const FT_PAYLOAD: u8 = 0;
pub const FT_TEST: u8 = 1;
pub const FT_MGMT: u8 = 2;
/// Ack / Nak information (byte 1 bits 5:4).
pub const AN_EXPLICIT: u8 = 0;
pub const AN_ACK: u8 = 1;
pub const AN_NAK: u8 = 2;

/// The CRC of 3.7: polynomial x^16 + x^15 + x^2 + 1, initial value 0, message bit 0 of byte 0 first, message zero-extended to 128 bytes (`crc_gen.vs` is the golden reference;
/// `tools/ucie/crc_kat.py` fits this algorithm to it).
pub fn crc16(msg: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for i in 0..128 {
        let b = msg.get(i).copied().unwrap_or(0);
        for k in 0..8 {
            let bit = u16::from((b >> k) & 1);
            let fb = ((crc >> 15) & 1) ^ bit;
            crc <<= 1;
            if fb != 0 {
                crc ^= 0x8005;
            }
        }
    }
    crc
}

/// A decoded Format 3 flit header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hdr {
    pub pid: u8,
    pub stack: bool,
    pub dlp_kind: bool,
    pub ftype: u8,
    pub an: u8,
    pub seq: u8,
}

impl Hdr {
    pub fn parse(f: &[u8; FLIT]) -> Hdr {
        let (b0, b1) = (f[OFF_FH], f[OFF_FH + 1]);
        Hdr { pid: b0 >> 6, stack: b0 & 0x20 != 0, dlp_kind: b0 & 0x10 != 0, ftype: b1 >> 6, an: (b1 >> 4) & 3, seq: (b0 & 0xf) << 4 | (b1 & 0xf) }
    }

    pub fn is_nop(&self) -> bool {
        self.pid == PID_NOP && self.ftype == FT_PAYLOAD
    }
}

/// Assemble a flit: `payload` (up to 236 bytes, the rest zero), the header and the CRC bytes.
pub fn build(payload: &[u8], h: Hdr) -> [u8; FLIT] {
    let mut f = [0u8; FLIT];
    let n = payload.len().min(PAYLOAD);
    f[..n].copy_from_slice(&payload[..n]);
    f[OFF_FH] = h.pid << 6 | u8::from(h.stack) << 5 | u8::from(h.dlp_kind) << 4 | (h.seq >> 4);
    f[OFF_FH + 1] = h.ftype << 6 | h.an << 4 | (h.seq & 0xf);
    seal(&mut f);
    f
}

/// Set CRC0 (bytes 0..127) and CRC1 (bytes 128..241).
pub fn seal(f: &mut [u8; FLIT]) {
    let (c0, c1) = (crc16(&f[0..128]), crc16(&f[128..242]));
    f[OFF_CRC] = c0 as u8;
    f[OFF_CRC + 1] = (c0 >> 8) as u8;
    f[OFF_CRC + 2] = c1 as u8;
    f[OFF_CRC + 3] = (c1 >> 8) as u8;
}

pub fn crc_ok(f: &[u8; FLIT]) -> bool {
    let (c0, c1) = (crc16(&f[0..128]), crc16(&f[128..242]));
    f[OFF_CRC] == c0 as u8 && f[OFF_CRC + 1] == (c0 >> 8) as u8 && f[OFF_CRC + 2] == c1 as u8 && f[OFF_CRC + 3] == (c1 >> 8) as u8
}

/// The payload byte pattern of the protocol layer stub: byte `j` of the payload of the flit with sequence number `s`.
pub fn stub_byte(s: u8, j: usize) -> u8 {
    s.wrapping_add(j as u8)
}

pub fn stub_payload(s: u8) -> Vec<u8> {
    (0..PAYLOAD).map(|j| stub_byte(s, j)).collect()
}

/// Next sequence number: 1..255, 0 is reserved (Table 3-5).
pub fn next_seq(s: u8) -> u8 {
    if s == 255 { 1 } else { s + 1 }
}

pub fn prev_seq(s: u8) -> u8 {
    if s <= 1 { 255 } else { s - 1 }
}

/// Distance from `a` to `b` going forward through 1..255.
pub fn seq_dist(a: u8, b: u8) -> u32 {
    let (a, b) = (u32::from(a) - 1, u32::from(b) - 1);
    (b + 255 - a) % 255
}

// ---- parameter exchange (3.2.1.2) -------------------------------------------------------------------------------------------------

/// {AdvCap.Adapter} data bits (Table 7-10).
pub const ADV_RAW: u64 = 1 << 0;
pub const ADV_68B: u64 = 1 << 1;
pub const ADV_CXL256: u64 = 1 << 2;
pub const ADV_PCIE: u64 = 1 << 3;
pub const ADV_STREAM: u64 = 1 << 4;
pub const ADV_RETRY: u64 = 1 << 5;
pub const ADV_STACK0: u64 = 1 << 7;
/// {FinCap.Adapter} data bits: the protocol bits and Retry as in AdvCap, the flit format at [23:27], Management Transport at [31].
pub const FIN_68B: u64 = 1 << 23;
pub const FIN_STD_END: u64 = 1 << 24;
pub const FIN_STD_START: u64 = 1 << 25;
pub const FIN_LATOPT_NO: u64 = 1 << 26;
pub const FIN_LATOPT_OPT: u64 = 1 << 27;
pub const FIN_MGMT: u64 = 1 << 31;

/// What both modules resolve from the two {AdvCap.Adapter}: the protocol (Streaming preferred over PCIe Flit Mode), Retry when both advertise it, the Standard 256B End Header
/// Flit Format (the format of this model), Stack 0.
pub fn resolve(a: u64, b: u64) -> u64 {
    let c = a & b;
    let proto = if c & ADV_STREAM != 0 { ADV_STREAM } else if c & ADV_PCIE != 0 { ADV_PCIE } else { 0 };
    proto | (c & ADV_RETRY) | (c & ADV_STACK0) | FIN_STD_END
}

/// The protocol identifier the Protocol Layer stub puts in the flit header for a resolved FinCap.
pub fn pid_of(fin: u64) -> u8 {
    if fin & ADV_STREAM != 0 { PID_STREAM } else { PID_PCIE }
}

/// Link state of the Adapter (the Adapter LSM towards the Protocol Layer, 10.2, 3.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lsm {
    Reset,
    /// Parameter exchange (Part 2).
    Param,
    /// FDI bring-up (Part 3): `{LinkMgmt.Adapter0.Req.Active}` sent, waiting.
    Bringup,
    Active,
}

/// Retry transmitter.
#[derive(Debug)]
struct RetryTx {
    next: u8,
    window: VecDeque<(u8, Vec<u8>)>,
    replay: Option<usize>,
}

/// A register access the Adapter originates.
#[derive(Clone, Copy, Debug)]
pub struct RegOp {
    pub write: bool,
    pub cfg: bool,
    pub addr: u32,
    pub data: u32,
}

/// Register file of the model (UCIe 7.1.2.1): 16 dwords at register locator 0, offsets 0x00..0x3C; everything else is an Unsupported Request.
pub const REG_DWORDS: usize = 16;

/// Counters of the adapter.
#[derive(Clone, Debug, Default)]
pub struct Counters {
    pub flits_tx: u64,
    pub payload_tx: u64,
    pub payload_rx_ok: u64,
    pub payload_bad: u64,
    pub crc_err: u64,
    pub naks_tx: u64,
    pub naks_rx: u64,
    pub acks_tx: u64,
    pub replays: u64,
    pub discards: u64,
}

/// The Adapter of one die with its protocol layer stub: sends `total` payload flits and checks what it receives.
pub struct Adapter {
    pub adv: u64,
    pub fin: u64,
    pub lsm: Lsm,
    pub total: u64,
    pub cnt: Counters,
    peer_adv: Option<u64>,
    peer_fin: Option<u64>,
    adv_sent: bool,
    fin_sent: bool,
    req_sent: bool,
    rsp_rx: bool,
    peer_req: bool,
    rsp_sent: bool,
    tx: RetryTx,
    cur: Option<(Vec<u8>, usize)>,
    rx_cur: Vec<u8>,
    rx_exp: u8,
    rx_last_good: u8,
    nak_pending: Option<u8>,
    nak_sched: bool,
    rx_since_ack: u32,
    ack_pending: bool,
    idle_ticks: u64,
    replay_timer: u64,
    pub mismatch: bool,
    /// Defects of the Adapter for the negative tests: corrupt the CRC of the n-th flit sent, skip a sequence number.
    pub flt_crc_at: Option<u64>,
    pub flt_skip_seq_at: Option<u64>,
    /// Reserved byte set in the n-th flit sent / wrong sequence number in the n-th payload flit / an Ack for flits never sent / a replay that skips its first flit / payload in a
    /// NOP flit / wrong FinCap / protocol identifier 2 / Stack Identifier 1 / an extra Management flit, each with a valid CRC.
    pub flt_rsvd_at: Option<u64>,
    pub flt_seq_at: Option<u64>,
    pub flt_badack: bool,
    pub flt_replay_skip: bool,
    pub flt_nop_payload: bool,
    pub flt_fin: Option<u64>,
    pub flt_pid_at: Option<u64>,
    pub flt_stack_at: Option<u64>,
    pub flt_mgmt_at: Option<u64>,
    mgmt_done: bool,
    /// Register file served to the partner's register access requests.
    pub regs: [u32; REG_DWORDS],
    reg_q: VecDeque<RegOp>,
    reg_out: Vec<(u8, RegOp)>,
    next_tag: u8,
    /// Results of the register accesses this die originated: (op, completion status, data).
    pub reg_results: Vec<(RegOp, u8, Option<u32>)>,
    /// Defect: reuse tag 3 for every request / drop the completions / answer reads without data / send an unrequested completion.
    pub flt_tag_reuse: bool,
    pub flt_no_cpl: bool,
    pub flt_cpl_nodata: bool,
    pub flt_orphan_cpl: bool,
    tk: u64,
    peer_req_tk: u64,
    pushed: bool,
}

impl Adapter {
    pub fn new(total: u64) -> Adapter {
        Adapter {
            adv: ADV_STREAM | ADV_PCIE | ADV_RETRY | ADV_STACK0,
            fin: 0,
            lsm: Lsm::Reset,
            total,
            cnt: Counters::default(),
            peer_adv: None,
            peer_fin: None,
            adv_sent: false,
            fin_sent: false,
            req_sent: false,
            rsp_rx: false,
            peer_req: false,
            rsp_sent: false,
            tx: RetryTx { next: 1, window: VecDeque::new(), replay: None },
            cur: None,
            rx_cur: Vec::new(),
            rx_exp: 1,
            rx_last_good: 0,
            nak_pending: None,
            nak_sched: false,
            rx_since_ack: 0,
            ack_pending: false,
            idle_ticks: 0,
            replay_timer: 0,
            mismatch: false,
            flt_crc_at: None,
            flt_skip_seq_at: None,
            flt_rsvd_at: None,
            flt_seq_at: None,
            flt_badack: false,
            flt_replay_skip: false,
            flt_nop_payload: false,
            flt_fin: None,
            flt_pid_at: None,
            flt_stack_at: None,
            flt_mgmt_at: None,
            mgmt_done: false,
            regs: std::array::from_fn(|i| 0x1000_0000 + i as u32),
            reg_q: VecDeque::new(),
            reg_out: Vec::new(),
            next_tag: 1,
            reg_results: Vec::new(),
            flt_tag_reuse: false,
            flt_no_cpl: false,
            flt_cpl_nodata: false,
            flt_orphan_cpl: false,
            tk: 0,
            peer_req_tk: 0,
            pushed: false,
        }
    }

    pub fn is_active(&self) -> bool {
        self.lsm == Lsm::Active
    }

    pub fn done(&self) -> bool {
        self.is_active() && self.cnt.payload_tx >= self.total && self.tx.window.is_empty() && self.cnt.payload_rx_ok >= self.total
    }

    fn send_msg(phy: &mut Phy, name: &str, info: u16, data: Option<u64>) {
        let m = crate::msg::by_name(name);
        let d = if m.data { Some(data.unwrap_or(0)) } else { None };
        let h = sb::msg_hdr(sb::SRC_ADAPTER, sb::DST_REMOTE | 1, m.code, m.sub, info, d);
        phy.push_sideband(h, d);
    }

    /// Process adapter messages and the Adapter LSM. Called every tick.
    pub fn msgs(&mut self, phy: &mut Phy) {
        self.tk += 1;
        // the Adapter asks the Physical Layer for Active once it reports the Link trained (RDI bring-up: NOP, then Active)
        phy.rdi_req = if phy.inband_pres { RDI_ACTIVE } else { 0 };
        while let Some(r) = phy.adapter_in.pop_front() {
            match r.m.name {
                "AdvCap.Adapter" => self.peer_adv = Some(r.data),
                "FinCap.Adapter" => self.peer_fin = Some(r.data),
                "LinkMgmt.Adapter0.Req.Active" => {
                    self.peer_req = true;
                    self.peer_req_tk = self.tk;
                }
                "LinkMgmt.Adapter0.Rsp.Active" => self.rsp_rx = true,
                _ => {}
            }
        }
        while let Some((h, d)) = phy.adapter_pkts.pop_front() {
            if sb::is_reg_req(sb::opcode(h)) {
                self.reg_serve(phy, h, d);
            } else {
                self.reg_cpl(h, d);
            }
        }
        if self.lsm == Lsm::Active {
            self.reg_issue(phy);
            if self.flt_orphan_cpl {
                self.flt_orphan_cpl = false;
                phy.push_sideband(sb::cpl_hdr(sb::OP_CPL, 17, 0xf, sb::ST_SC, None), None);
            }
        }
        match self.lsm {
            Lsm::Reset => {
                if phy.rdi_sts == RDI_ACTIVE {
                    self.lsm = Lsm::Param;
                }
            }
            Lsm::Param => {
                if !self.adv_sent {
                    Self::send_msg(phy, "AdvCap.Adapter", 0, Some(self.adv));
                    self.adv_sent = true;
                }
                if let Some(pa) = self.peer_adv
                    && !self.fin_sent
                {
                    self.fin = resolve(self.adv, pa);
                    Self::send_msg(phy, "FinCap.Adapter", 0, Some(self.flt_fin.unwrap_or(self.fin)));
                    self.fin_sent = true;
                }
                if let (Some(pf), true) = (self.peer_fin, self.fin_sent) {
                    if pf != self.fin {
                        self.mismatch = true;
                    }
                    // FDI bring-up: the Protocol Layer stub requests Active at once
                    Self::send_msg(phy, "LinkMgmt.Adapter0.Req.Active", 0, None);
                    self.req_sent = true;
                    self.lsm = Lsm::Bringup;
                }
            }
            Lsm::Bringup => {
                if self.peer_req && !self.rsp_sent && self.tk > self.peer_req_tk {
                    Self::send_msg(phy, "LinkMgmt.Adapter0.Rsp.Active", 0, None);
                    self.rsp_sent = true;
                }
                if self.rsp_sent && self.rsp_rx && self.req_sent {
                    self.lsm = Lsm::Active;
                }
            }
            Lsm::Active => {}
        }
    }

    /// Queue a register access of the partner's register file (it is issued once the Adapter is Active).
    pub fn reg_access(&mut self, op: RegOp) {
        self.reg_q.push_back(op);
    }

    fn reg_serve(&mut self, phy: &mut Phy, h: u64, d: Option<u64>) {
        let op = sb::opcode(h);
        let (tag, be, addr) = (sb::tag(h), sb::be(h), sb::addr(h));
        let write = matches!(op, sb::OP_MEM_WR32 | sb::OP_CFG_WR32);
        let read = matches!(op, sb::OP_MEM_RD32 | sb::OP_CFG_RD32);
        let cfg = matches!(op, sb::OP_CFG_RD32 | sb::OP_CFG_WR32);
        let rl = addr >> 20;
        let off = if cfg { addr & 0xfff } else { addr & 0xf_ffff };
        let ok = (read || write) && rl == 0 && (off as usize) < REG_DWORDS * 4 && off % 4 == 0 && (!cfg || (addr >> 12) & 0xff == 0);
        if self.flt_no_cpl {
            return;
        }
        let ch = if !ok {
            // Unsupported Request: a completion with 64-bit data that carries the request header
            sb::cpl_hdr(sb::OP_CPL64, tag, be, sb::ST_UR, Some(h))
        } else if read {
            let v = self.regs[(off / 4) as usize];
            if self.flt_cpl_nodata {
                sb::cpl_hdr(sb::OP_CPL, tag, be, sb::ST_SC, None)
            } else {
                sb::cpl_hdr(sb::OP_CPL32, tag, be, sb::ST_SC, Some(u64::from(v)))
            }
        } else {
            let v = d.unwrap_or(0) as u32;
            let r = &mut self.regs[(off / 4) as usize];
            for b in 0..4 {
                if be >> b & 1 != 0 {
                    *r = (*r & !(0xff << (8 * b))) | (v & (0xff << (8 * b)));
                }
            }
            sb::cpl_hdr(sb::OP_CPL, tag, be, sb::ST_SC, None)
        };
        let data = if sb::has_data(sb::opcode(ch)) == Some(true) { Some(if !ok { h } else { u64::from(self.regs[(off / 4) as usize]) }) } else { None };
        let data = if ok && read && !self.flt_cpl_nodata { Some(u64::from(self.regs[(off / 4) as usize])) } else { data };
        phy.push_sideband(ch, data);
    }

    fn reg_cpl(&mut self, h: u64, d: Option<u64>) {
        let tag = sb::tag(h);
        if let Some(i) = self.reg_out.iter().position(|(t, _)| *t == tag) {
            let (_, op) = self.reg_out.remove(i);
            self.reg_results.push((op, sb::status(h), d.map(|x| x as u32)));
        }
    }

    fn reg_issue(&mut self, phy: &mut Phy) {
        if self.reg_out.len() >= 4 {
            return;
        }
        let Some(op) = self.reg_q.pop_front() else { return };
        let tag = if self.flt_tag_reuse { 3 } else { self.next_tag };
        self.next_tag = if self.next_tag >= 31 { 1 } else { self.next_tag + 1 };
        let code = match (op.cfg, op.write) {
            (true, true) => sb::OP_CFG_WR32,
            (true, false) => sb::OP_CFG_RD32,
            (false, true) => sb::OP_MEM_WR32,
            (false, false) => sb::OP_MEM_RD32,
        };
        let data = op.write.then_some(u64::from(op.data));
        let h = sb::reg_req_hdr(code, sb::SRC_ADAPTER, tag, 0xf, op.addr, data);
        phy.push_sideband(h, data);
        self.reg_out.push((tag, op));
    }

    /// Register accesses issued and completed.
    pub fn reg_done(&self) -> bool {
        self.reg_q.is_empty() && self.reg_out.is_empty()
    }

    fn ctl_flit(&self, an: u8, s: u8) -> [u8; FLIT] {
        build(&[], Hdr { pid: PID_NOP, stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an, seq: s })
    }

    /// Choose the next flit to send, if any.
    fn pick(&mut self) -> Option<[u8; FLIT]> {
        let fin = self.fin;
        if let Some(n) = self.nak_pending.take() {
            self.cnt.naks_tx += 1;
            return Some(self.ctl_flit(AN_NAK, prev_seq(n)));
        }
        if let Some(mut i) = self.tx.replay {
            if self.flt_replay_skip && i == 0 {
                i = 1;
                self.flt_replay_skip = false;
            }
            if let Some((s, p)) = self.tx.window.get(i).cloned() {
                self.tx.replay = Some(i + 1);
                self.cnt.replays += 1;
                return Some(build(&p, Hdr { pid: pid_of(fin), stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an: AN_EXPLICIT, seq: s }));
            }
            self.tx.replay = None;
        }
        if self.ack_pending {
            self.ack_pending = false;
            self.rx_since_ack = 0;
            self.cnt.acks_tx += 1;
            let mut s = self.rx_last_good;
            if self.flt_badack {
                for _ in 0..100 {
                    s = next_seq(s);
                }
            }
            return Some(self.ctl_flit(AN_ACK, s));
        }
        if self.cnt.payload_tx < self.total && self.tx.window.len() < 64 {
            let mut s = self.tx.next;
            if self.flt_skip_seq_at == Some(self.cnt.payload_tx) {
                s = next_seq(s);
                self.tx.next = s;
            }
            self.tx.next = next_seq(s);
            let p = stub_payload(s);
            self.tx.window.push_back((s, p.clone()));
            self.cnt.payload_tx += 1;
            return Some(build(&p, Hdr { pid: pid_of(fin), stack: false, dlp_kind: false, ftype: FT_PAYLOAD, an: AN_EXPLICIT, seq: s }));
        }
        None
    }

    /// Free the retry buffer up to and including sequence number `upto`.
    fn release(&mut self, upto: u8) {
        let mut n = 0;
        while let Some((s, _)) = self.tx.window.front() {
            if seq_dist(*s, upto) >= 128 {
                break;
            }
            let hit = *s == upto;
            self.tx.window.pop_front();
            n += 1;
            if hit {
                break;
            }
        }
        // a replay in progress keeps pointing at the same flit
        if let Some(r) = self.tx.replay.as_mut() {
            *r = r.saturating_sub(n);
        }
    }

    fn on_flit(&mut self, f: &[u8; FLIT]) {
        if !crc_ok(f) {
            self.cnt.crc_err += 1;
            self.cnt.discards += 1;
            if !self.nak_sched {
                self.nak_pending = Some(self.rx_exp);
                self.nak_sched = true;
            }
            return;
        }
        let h = Hdr::parse(f);
        if h.is_nop() {
            match h.an {
                AN_ACK => {
                    self.release(h.seq);
                    self.replay_timer = 0;
                }
                AN_NAK => {
                    self.cnt.naks_rx += 1;
                    // S = N - 1: everything up to S is acknowledged, replay from N
                    self.release(h.seq);
                    if !self.tx.window.is_empty() {
                        self.tx.replay = Some(0);
                    }
                    self.replay_timer = 0;
                }
                _ => {}
            }
            return;
        }
        if h.an != AN_EXPLICIT {
            return;
        }
        if h.seq == self.rx_exp {
            let ok = (0..PAYLOAD).all(|j| f[j] == stub_byte(h.seq, j));
            if ok {
                self.cnt.payload_rx_ok += 1;
            } else {
                self.cnt.payload_bad += 1;
            }
            self.rx_last_good = h.seq;
            self.rx_exp = next_seq(h.seq);
            self.nak_sched = false;
            self.rx_since_ack += 1;
            if self.rx_since_ack >= 4 {
                self.ack_pending = true;
            }
        } else {
            // not the expected one: discard; a duplicate (replay overlap) is acknowledged, a gap is Naked
            self.cnt.discards += 1;
            if seq_dist(h.seq, self.rx_exp) < 128 {
                self.ack_pending = true;
            } else if !self.nak_sched {
                self.nak_pending = Some(self.rx_exp);
                self.nak_sched = true;
            }
        }
    }

    /// One tick of the adapter data path: feed chunks to the Physical Layer and gather the received chunks.
    /// The RDI signals of this die in this tick (the interface checker's view).
    pub fn rdi_sample(&self, phy: &Phy) -> ifc::Sample {
        ifc::Sample { req: phy.rdi_req, sts: phy.rdi_sts, irdy: self.pushed, trdy: phy.tx_ready(), rx_req: false, rx_sts: false, stallreq: false, stallack: false }
    }

    /// The FDI signals: the Protocol Layer stub asks for Active when the parameters are exchanged; the Rx_active handshake follows the partner's request.
    pub fn fdi_sample(&self) -> ifc::Sample {
        let up = matches!(self.lsm, Lsm::Bringup | Lsm::Active);
        ifc::Sample { req: if up { ifc::ACTIVE } else { ifc::RESET }, sts: if self.lsm == Lsm::Active { ifc::ACTIVE } else { ifc::RESET }, irdy: false, trdy: false, rx_req: self.peer_req, rx_sts: self.rsp_sent , stallreq: false, stallack: false }
    }

    pub fn data(&mut self, phy: &mut Phy) {
        self.pushed = false;
        if self.lsm != Lsm::Active || !phy.is_active() {
            return;
        }
        let cb = phy.chunk_bytes();
        let nchunks = FLIT / cb;
        // receive
        while let Some(c) = phy.rx_chunk() {
            self.rx_cur.extend_from_slice(&c);
            if self.rx_cur.len() >= FLIT {
                let mut f = [0u8; FLIT];
                f.copy_from_slice(&self.rx_cur[..FLIT]);
                self.rx_cur.clear();
                self.on_flit(&f);
            }
        }
        // transmit
        if self.cur.is_none() && phy.tx_ready() {
            if let Some(mut f) = self.pick() {
                self.cnt.flits_tx += 1;
                let n = self.cnt.flits_tx;
                let h = Hdr::parse(&f);
                let mut reseal = false;
                if self.flt_rsvd_at == Some(n) {
                    f[245] = 1;
                    reseal = true;
                }
                if self.flt_seq_at.is_some_and(|k| n >= k) && !h.is_nop() {
                    self.flt_seq_at = None;
                    // the flit goes out with a sequence number 7 ahead (header only: the retry buffer keeps the right one, the partner Naks the gap and the flit is replayed)
                    let s = (0..7).fold(h.seq, |s, _| next_seq(s));
                    f[OFF_FH] = (f[OFF_FH] & 0xf0) | (s >> 4);
                    f[OFF_FH + 1] = (f[OFF_FH + 1] & 0xf0) | (s & 0xf);
                    reseal = true;
                }
                if self.flt_nop_payload && h.is_nop() && n > 40 {
                    f[10] = 0x55;
                    reseal = true;
                    self.flt_nop_payload = false;
                }
                if self.flt_pid_at.is_some_and(|k| n >= k) && !h.is_nop() {
                    self.flt_pid_at = None;
                    f[OFF_FH] = (f[OFF_FH] & 0x3f) | (2 << 6);
                    reseal = true;
                }
                if self.flt_stack_at.is_some_and(|k| n >= k) && !h.is_nop() {
                    self.flt_stack_at = None;
                    f[OFF_FH] |= 0x20;
                    reseal = true;
                }
                if reseal {
                    seal(&mut f);
                }
                if self.flt_crc_at == Some(n) {
                    f[OFF_CRC] ^= 1;
                }
                self.cur = Some((f.to_vec(), 0));
                self.idle_ticks = 0;
            } else if self.flt_mgmt_at.is_some_and(|m| self.cnt.flits_tx >= m) && !self.mgmt_done {
                // an extra flit of type Management (Ack information so that the partner ignores it)
                self.mgmt_done = true;
                self.cnt.flits_tx += 1;
                let f = build(&[], Hdr { pid: 1, stack: false, dlp_kind: false, ftype: FT_MGMT, an: AN_ACK, seq: 0 });
                self.cur = Some((f.to_vec(), 0));
            } else {
                self.idle_ticks += 1;
                // acknowledge after a pause so the partner's window drains
                if self.rx_since_ack > 0 && self.idle_ticks > 20 {
                    self.ack_pending = true;
                }
                if !self.tx.window.is_empty() {
                    self.replay_timer += 1;
                    if self.replay_timer > 20_000 / 8 && self.tx.replay.is_none() {
                        self.tx.replay = Some(0);
                        self.replay_timer = 0;
                    }
                }
            }
        }
        if let Some((f, k)) = self.cur.as_mut()
            && phy.tx_ready()
        {
            phy.tx_chunk(f[*k * cb..(*k + 1) * cb].to_vec());
            self.pushed = true;
            *k += 1;
            if *k == nchunks {
                self.cur = None;
            }
        }
    }
}
