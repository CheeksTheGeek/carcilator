// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Management Port Gateway (MPG) of UCIe 4.0 8.1 / 8.2: the Management Port Messages (MPM) of the sideband (7.1.2.4, 7.1.2.5, Figures 7-5 .. 7-10) and of the mainband
//! (8.2.2.2, Figures 8-37 .. 8-42, the Credit Return DWORD of Figure 8-54), and a transport independent engine: initialization phase (Capabilities, credit returns, Init Done; 8.2.3),
//! flow control with credits (8.2.4.1) and a stub traffic source and sink of Encapsulated Management Transport Packets (MTP). The same engine runs over the sideband (the Adapter /
//! Physical Layer send the MPMs as sideband packets) and over the mainband (the Adapter packs them into Management flits).
//!
//! Defined here (the text leaves it open or ambiguous): the credits of an Encapsulated MTP are its MPM payload QWORDs (the MPM header QWORD is not stored in the receive queue); the stub
//! MTP is `mtp_qword(k, j)`; the receive queue frees an entry `drain` ticks after it arrived; segmentation (the s / p bits) is not modelled.

use std::collections::VecDeque;

/// MPM opcodes (Table 7-1, Table 8-34): 10111b without data, 11000b with data.
pub const OP_NODATA: u8 = 0b10111;
pub const OP_DATA: u8 = 0b11000;
/// msgcode of the Management Port Gateway Capabilities message, without data (Tables 7-16, 8-39: 01h).
pub const MC_CAP: u8 = 0x01;
/// msgcode of the Credit Return message, without data, sideband only (Table 7-16: 02h).
pub const MC_CREDIT: u8 = 0x02;
/// msgcode of the Init Done message, without data (Tables 7-16, 8-39: 03h).
pub const MC_INIT_DONE: u8 = 0x03;
/// msgcode of the Encapsulated MTP message, with data (Tables 7-12, 8-35: 01h).
pub const MC_MTP: u8 = 0x01;
/// "3FFh value is legal only on credit returns that happen during VC initialization" and means infinite credits (Table 7-19).
pub const CREDIT_INFINITE: u16 = 0x3ff;
/// Maximum length field value of an MPM with data on the sideband: seven (8 QWORDs, 8.2.5.1.2).
pub const SB_MAX_LEN: usize = 7;
/// srcid of a Management Port Message on the sideband (7.1.2.4.1: 011b, Management Port Gateway as source).
pub const SRCID_MPG: u64 = 0b011;
/// dstid of a Management Port Message on the sideband (7.1.2.4.1: 111b, Management Port Gateway as target).
pub const DSTID_MPG: u64 = 0b111;

/// One credit return field (cr_ret_a / cr_ret_b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ret {
    pub vc: u8,
    pub resp: bool,
    pub cr: u16,
}

/// A Management Port Message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mpm {
    /// Management Port Gateway Capabilities: the number of VCs minus one and the Port ID.
    Cap { num_vc: u8, port_id: u16 },
    /// Credit Return (a sideband message; on the mainband the credits travel in the CRD DWORD of a Management flit): at most two credit types of one RxQ.
    Credit { rxq: u8, a: Option<Ret>, b: Option<Ret> },
    InitDone { rxq: u8 },
    /// Encapsulated MTP: `payload` QWORDs (the MTP padded to a QWORD multiple).
    Mtp { rxq: u8, vc: u8, resp: bool, payload: Vec<u64> },
}

/// Why a received MPM could not be decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bad {
    Opcode,
    Msgcode,
    Reserved,
    Length,
}

fn field(v: u64, lo: u32, n: u32) -> u64 {
    (v >> lo) & ((1u64 << n) - 1)
}

/// The 64-bit sideband header (opcode 10111b / 11000b) of `m` without parity, and its payload QWORDs. DW0 is bits 31:0: opcode [4:0], length [13:6], msgcode [21:14], vc [24:22], resp
/// [25], srcid [31:29]; DW1 is bits 63:32: rxqid [32], dstid [58:56] (Figures 7-5, 7-8, 7-9, 7-10).
pub fn sb_encode(m: &Mpm) -> (u64, Vec<u64>) {
    let top = SRCID_MPG << 29 | DSTID_MPG << 56;
    match m {
        Mpm::Cap { num_vc, port_id } => (top | u64::from(OP_NODATA) | u64::from(MC_CAP) << 14 | u64::from(*num_vc & 7) << 11 | u64::from(*port_id) << 40, Vec::new()),
        Mpm::Credit { rxq, a, b } => {
            let mut h = top | u64::from(OP_NODATA) | u64::from(MC_CREDIT) << 14 | u64::from(*rxq & 1) << 32;
            if let Some(r) = a {
                h |= u64::from(r.resp) << 13 | u64::from(r.vc & 7) << 10 | u64::from(r.cr & 0x3ff) << 46;
            }
            if let Some(r) = b {
                h |= u64::from(r.resp) << 9 | u64::from(r.vc & 7) << 6 | u64::from(r.cr & 0x3ff) << 36;
            }
            (h, Vec::new())
        }
        Mpm::InitDone { rxq } => (top | u64::from(OP_NODATA) | u64::from(MC_INIT_DONE) << 14 | u64::from(*rxq & 1) << 32, Vec::new()),
        Mpm::Mtp { rxq, vc, resp, payload } => {
            let len = payload.len().saturating_sub(1) as u64;
            (top | u64::from(OP_DATA) | len << 6 | u64::from(MC_MTP) << 14 | u64::from(*vc & 7) << 22 | u64::from(*resp) << 25 | u64::from(*rxq & 1) << 32, payload.clone())
        }
    }
}

/// Number of payload QWORDs that follow a sideband MPM header (0 without data), `None` when the header is not an MPM.
pub fn sb_payload_len(h: u64) -> Option<usize> {
    match (h & 0x1f) as u8 {
        OP_NODATA => Some(0),
        OP_DATA => Some(field(h, 6, 8) as usize + 1),
        _ => None,
    }
}

/// Bits `lo ..= hi`.
const fn mask(lo: u32, hi: u32) -> u64 {
    ((1u64 << (hi - lo + 1)) - 1) << lo
}

/// Decode a sideband MPM. The reserved bits of each header (Figures 7-5, 7-8, 7-9, 7-10) must be zero; the segmentation bits of an Encapsulated MTP are not modelled (zero).
pub fn sb_decode(h: u64, payload: &[u64]) -> Result<Mpm, Bad> {
    let rxq = field(h, 32, 1) as u8;
    let common = mask(59, 61);
    match (h & 0x1f) as u8 {
        OP_NODATA => match field(h, 14, 8) as u8 {
            MC_CAP => {
                if h & (mask(5, 10) | mask(22, 28) | mask(32, 39) | common) != 0 {
                    return Err(Bad::Reserved);
                }
                Ok(Mpm::Cap { num_vc: field(h, 11, 3) as u8, port_id: field(h, 40, 16) as u16 })
            }
            MC_CREDIT => {
                if h & (mask(5, 5) | mask(22, 28) | mask(33, 35) | common) != 0 {
                    return Err(Bad::Reserved);
                }
                let ra = Ret { resp: field(h, 13, 1) != 0, vc: field(h, 10, 3) as u8, cr: field(h, 46, 10) as u16 };
                let rb = Ret { resp: field(h, 9, 1) != 0, vc: field(h, 6, 3) as u8, cr: field(h, 36, 10) as u16 };
                Ok(Mpm::Credit { rxq, a: if ra.cr != 0 { Some(ra) } else { None }, b: if rb.cr != 0 { Some(rb) } else { None } })
            }
            MC_INIT_DONE => {
                if h & (mask(5, 13) | mask(22, 28) | mask(33, 55) | common) != 0 {
                    return Err(Bad::Reserved);
                }
                Ok(Mpm::InitDone { rxq })
            }
            _ => Err(Bad::Msgcode),
        },
        OP_DATA => {
            if h & (mask(5, 5) | mask(26, 28) | mask(33, 55) | common) != 0 {
                return Err(Bad::Reserved);
            }
            if field(h, 14, 8) as u8 != MC_MTP {
                return Err(Bad::Msgcode);
            }
            if payload.len() != field(h, 6, 8) as usize + 1 {
                return Err(Bad::Length);
            }
            Ok(Mpm::Mtp { rxq, vc: field(h, 22, 3) as u8, resp: field(h, 25, 1) != 0, payload: payload.to_vec() })
        }
        _ => Err(Bad::Opcode),
    }
}

/// The Credit Return DWORD of a Management flit (Figure 8-54): rxqid [0], cr_ret_b [11:2], cr_ret_vc_b [14:12], cr_ret_resp_b [15], cr_ret_a [27:18], cr_ret_vc_a [30:28], cr_ret_resp_a [31].
pub fn crd_encode(rxq: u8, a: Option<Ret>, b: Option<Ret>) -> u32 {
    let mut d = u32::from(rxq & 1);
    if let Some(r) = a {
        d |= u32::from(r.resp) << 31 | u32::from(r.vc & 7) << 28 | u32::from(r.cr & 0x3ff) << 18;
    }
    if let Some(r) = b {
        d |= u32::from(r.resp) << 15 | u32::from(r.vc & 7) << 12 | u32::from(r.cr & 0x3ff) << 2;
    }
    d
}

/// Decode a CRD DWORD: (rxqid, a, b, reserved bits clear).
pub fn crd_decode(d: u32) -> (u8, Option<Ret>, Option<Ret>, bool) {
    let ra = Ret { resp: d >> 31 != 0, vc: ((d >> 28) & 7) as u8, cr: ((d >> 18) & 0x3ff) as u16 };
    let rb = Ret { resp: (d >> 15) & 1 != 0, vc: ((d >> 12) & 7) as u8, cr: ((d >> 2) & 0x3ff) as u16 };
    let rsvd_ok = (d >> 16) & 3 == 0 && (d >> 1) & 1 == 0;
    ((d & 1) as u8, if ra.cr != 0 { Some(ra) } else { None }, if rb.cr != 0 { Some(rb) } else { None }, rsvd_ok)
}

/// The QWORDs of a mainband MPM: the 2-DWORD MPM header and the payload (Figures 8-37 .. 8-42). A Credit MPM does not exist on the mainband.
pub fn mb_encode(m: &Mpm) -> Vec<u64> {
    let mut v = Vec::new();
    match m {
        Mpm::Cap { num_vc, port_id } => v.push(u64::from(OP_NODATA) | u64::from(MC_CAP) << 14 | u64::from(*num_vc & 7) << 11 | u64::from(*port_id) << 40),
        Mpm::InitDone { rxq } => v.push(u64::from(OP_NODATA) | u64::from(MC_INIT_DONE) << 14 | u64::from(*rxq & 1) << 32),
        Mpm::Mtp { rxq, vc, resp, payload } => {
            v.push(u64::from(OP_DATA) | (payload.len().saturating_sub(1) as u64) << 6 | u64::from(MC_MTP) << 14 | u64::from(*vc & 7) << 22 | u64::from(*resp) << 25 | u64::from(*rxq & 1) << 32);
            v.extend_from_slice(payload);
        }
        Mpm::Credit { .. } => {}
    }
    v
}

/// Decode the MPM that starts at QWORD `q[0]` of a Management flit; returns the MPM and the QWORDs it used. `Ok(None)` is a NOP QWORD (Figure 8-53).
pub fn mb_decode(q: &[u64]) -> Result<Option<(Mpm, usize)>, Bad> {
    let h = q[0];
    if h == 0 {
        return Ok(None);
    }
    match (h & 0x1f) as u8 {
        OP_NODATA => match field(h, 14, 8) as u8 {
            MC_CAP => {
                if h & (mask(5, 10) | mask(22, 39) | mask(56, 63)) != 0 {
                    return Err(Bad::Reserved);
                }
                Ok(Some((Mpm::Cap { num_vc: field(h, 11, 3) as u8, port_id: field(h, 40, 16) as u16 }, 1)))
            }
            MC_INIT_DONE => {
                if h & (mask(5, 13) | mask(22, 31) | mask(33, 63)) != 0 {
                    return Err(Bad::Reserved);
                }
                Ok(Some((Mpm::InitDone { rxq: field(h, 32, 1) as u8 }, 1)))
            }
            _ => Err(Bad::Msgcode),
        },
        OP_DATA => {
            if h & (mask(5, 5) | mask(26, 31) | mask(33, 63)) != 0 {
                return Err(Bad::Reserved);
            }
            if field(h, 14, 8) as u8 != MC_MTP {
                return Err(Bad::Msgcode);
            }
            let n = field(h, 6, 8) as usize + 1;
            if q.len() < 1 + n {
                return Err(Bad::Length);
            }
            Ok(Some((Mpm::Mtp { rxq: field(h, 32, 1) as u8, vc: field(h, 22, 3) as u8, resp: field(h, 25, 1) != 0, payload: q[1..1 + n].to_vec() }, 1 + n)))
        }
        _ => Err(Bad::Opcode),
    }
}

/// QWORD `j` of the stub MTP number `k` of a VC / response type (defined here): the first QWORD is an MTP header-like word (the length in QWORDs), the others a counter pattern.
pub fn mtp_qword(k: u64, vc: u8, resp: bool, j: usize, len: usize) -> u64 {
    if j == 0 {
        (len as u64) << 48 | k << 8 | u64::from(vc) << 4 | u64::from(resp)
    } else {
        k.wrapping_mul(0x0101_0101_0101_0101) ^ (j as u64) << 16 ^ u64::from(vc) << 4 ^ u64::from(resp)
    }
}

/// Defects of the gateway for the negative tests and fault runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MpgFlt {
    /// Init Done is sent before the Capabilities message (UC-MG2).
    InitFirst,
    /// An Encapsulated MTP is sent without credits (UC-MG3).
    Overdraw,
    /// An Encapsulated MTP is sent on a VC that was not negotiated (UC-MG4).
    BadVc,
    /// A reserved bit of the MPM header is set (UC-MG1).
    Reserved,
    /// A credit return of 3FFh (infinite credits) after Init Done, which is legal only during initialization (UC-MG3).
    InfiniteLate,
    /// No heartbeat: the gateway sends no Management Port Message when it has nothing else to send (UC-MG5; the partner's receiver times out at 8 ms).
    NoHeartbeat,
    /// The gateway keeps scheduling Management Port Messages after its Heartbeat / Init Done timeout (UC-MG6 / UC-MG7).
    KeepSending,
    /// The gateway never sends its Init Done (the partner's 16 ms 'Init Done' timeout flow runs; not a defect of a rule by itself).
    NoInitDone,
}

/// Configuration of a gateway.
#[derive(Clone, Copy, Debug)]
pub struct MpgCfg {
    /// Number of VCs supported (1 ..= 8).
    pub vcs: u8,
    pub port_id: u16,
    /// Credits (QWORDs) advertised for every VC / response type (at least 3, "minimum three credits are required for each credit type when nonzero credits are advertised").
    pub credits: u16,
    /// Ticks an MTP stays in the receive queue before its credits are returned (defined here).
    pub drain: u64,
    /// MTPs the stub sends per VC and response type.
    pub per_type: u64,
}

/// A Management Port Message is sent at least every 3 ms when nothing else is scheduled (UCIe 4.0 8.2.5.1.3 allows 4 ms: "the MPG must guarantee an MPM transmission of no more than 4 ms
/// apart"; the margin of 1 ms, defined here, covers the sideband word time and the queue).
pub const HB_SEND_MS: u64 = 3;
/// The receiver's Heartbeat timer (8.2.5.1.3) in ms: 8 ms without a Management Port Message.
pub const HB_RX_MS: u64 = 8;
/// The 'Init Done' timeout (8.2.4.4) in ms: 16 ms from the start of initialization.
pub const INIT_DONE_MS: u64 = 16;
/// The Management Port Gateway de-asserts `mp_mgmt_up` this many ms after a Heartbeat timeout (8.2.5.1.3).
pub const MGMT_UP_CLEAR_MS: u64 = 16;

impl MpgCfg {
    pub fn new(vcs: u8) -> MpgCfg {
        MpgCfg { vcs, port_id: 0x4a5, credits: 12, drain: 300, per_type: 6 }
    }
}

/// The gateway engine.
#[derive(Debug)]
pub struct Mpg {
    pub cfg: MpgCfg,
    pub flt: Option<MpgFlt>,
    flt_done: bool,
    started: bool,
    cap_sent: bool,
    /// VCs enabled (MIN{NumVC}+1) once the partner's Capabilities message arrived.
    pub enabled: Option<u8>,
    pub remote_port: Option<u16>,
    credits_queued: bool,
    init_done_sent: bool,
    pub init_done_rx: bool,
    /// Credits available for MTPs towards the partner and the maximum the partner advertised.
    avail: [[u32; 2]; 8],
    maxc: [[u32; 2]; 8],
    /// Receive queue usage, queue entries (vc, resp, QWORDs, due tick) and credits waiting to be returned.
    used: [[u32; 2]; 8],
    fifo: VecDeque<(u8, bool, u32, u64)>,
    pending: [[u32; 2]; 8],
    sent_k: [[u64; 2]; 8],
    out: VecDeque<Mpm>,
    pub mtp_tx: u64,
    pub mtp_rx: u64,
    pub mtp_bad: u64,
    pub overflow: u64,
    /// QWORDs received per VC / response type with the stub pattern intact: (ok, bad).
    pub pat_ok: u64,
    pub pat_bad: u64,
    /// Sideband path with the Heartbeat mechanism (8.2.5.1.3), ticks in one ms (set by the Adapter from the Physical Layer's scaled timers), the tick of the last step, of the last
    /// message handed to the line and of the last one received, the start of initialization, and the tick at which the path went down (Heartbeat or 'Init Done' timeout, or a control
    /// parity error on a received message): the gateway then schedules nothing and discards what it receives.
    pub hb: bool,
    pub ms: u64,
    now: u64,
    last_out: u64,
    last_rx: u64,
    init_t0: Option<u64>,
    pub down: Option<u64>,
    pub down_init: bool,
    pub hb_sent: u64,
}

impl Mpg {
    pub fn new(cfg: MpgCfg) -> Mpg {
        Mpg {
            cfg,
            flt: None,
            flt_done: false,
            started: false,
            cap_sent: false,
            enabled: None,
            remote_port: None,
            credits_queued: false,
            init_done_sent: false,
            init_done_rx: false,
            avail: [[0; 2]; 8],
            maxc: [[0; 2]; 8],
            used: [[0; 2]; 8],
            fifo: VecDeque::new(),
            pending: [[0; 2]; 8],
            sent_k: [[0; 2]; 8],
            out: VecDeque::new(),
            mtp_tx: 0,
            mtp_rx: 0,
            mtp_bad: 0,
            overflow: 0,
            pat_ok: 0,
            pat_bad: 0,
            hb: false,
            ms: 20_000,
            now: 0,
            last_out: 0,
            last_rx: 0,
            init_t0: None,
            down: None,
            down_init: false,
            hb_sent: 0,
        }
    }

    /// The path is up (FDI Active on the mainband, the negotiated sideband): the initialization phase starts.
    pub fn start(&mut self) {
        self.started = true;
    }

    /// The initialization phase is complete in both directions: MTPs may flow.
    pub fn running(&self) -> bool {
        self.init_done_sent && self.init_done_rx
    }

    /// Everything the stub wanted to send was sent, everything received was drained and the credits returned.
    pub fn idle(&self) -> bool {
        if self.down.is_some() || self.flt == Some(MpgFlt::NoInitDone) {
            return true;
        }
        let want = u64::from(self.enabled.unwrap_or(0)) * 2 * self.cfg.per_type;
        self.running() && self.mtp_tx >= want && self.fifo.is_empty() && self.pending.iter().all(|p| p.iter().all(|c| *c == 0)) && self.out.is_empty()
    }

    /// This gateway never sends its Init Done (the fault `NoInitDone`).
    pub fn flt_is_noinit(&self) -> bool {
        self.flt == Some(MpgFlt::NoInitDone)
    }

    /// The next message to transmit, if any.
    pub fn take(&mut self) -> Option<Mpm> {
        let m = self.out.pop_front();
        if m.is_some() {
            self.last_out = self.now;
        }
        m
    }

    /// The path went down: no new message is scheduled, the credit counters and the queues are reset (8.2.4.4).
    fn go_down(&mut self, now: u64, init: bool) {
        if self.down.is_none() {
            self.down = Some(now);
            self.down_init = init;
            self.out.clear();
            self.avail = [[0; 2]; 8];
            self.fifo.clear();
            self.pending = [[0; 2]; 8];
        }
    }

    /// A control parity error on a received message invokes the Heartbeat timeout flow (8.2.5.1.3).
    pub fn parity_error(&mut self, now: u64) {
        if self.hb {
            self.go_down(now, false);
        }
    }

    /// `mp_mgmt_up`: the path is up until 16 ms after its timeout.
    pub fn mgmt_up(&self, now: u64) -> bool {
        self.down.is_none_or(|t| now - t < MGMT_UP_CLEAR_MS * self.ms)
    }

    /// The next message without removing it.
    pub fn peek(&self) -> Option<&Mpm> {
        self.out.front()
    }

    pub fn has_out(&self) -> bool {
        !self.out.is_empty()
    }

    /// One tick: queue what the protocol wants to send.
    pub fn step(&mut self, now: u64) {
        self.now = now;
        if !self.started {
            return;
        }
        let t0 = *self.init_t0.get_or_insert(now);
        if self.hb {
            if self.down.is_none() {
                // 8.2.4.4: no Init Done within 16 ms of the start of initialization; 8.2.5.1.3: no message for 8 ms once the path is initialized
                if !self.init_done_rx && now - t0 >= INIT_DONE_MS * self.ms {
                    self.go_down(now, true);
                } else if self.running() && now - self.last_rx >= HB_RX_MS * self.ms {
                    self.go_down(now, false);
                }
            }
            if self.down.is_some() && self.flt != Some(MpgFlt::KeepSending) {
                return;
            }
            // 8.2.5.1.3: after Init Done "an MPM transmission of no more than 4 ms apart": a credit return of VC0, response 0 with cr_ret 0 when nothing else is scheduled
            if self.init_done_sent && self.out.is_empty() && self.flt != Some(MpgFlt::NoHeartbeat) && now - self.last_out >= HB_SEND_MS * self.ms {
                self.out.push_back(Mpm::Credit { rxq: 0, a: None, b: None });
                self.hb_sent += 1;
                self.last_out = now;
            }
        }
        if !self.cap_sent {
            self.cap_sent = true;
            if self.flt == Some(MpgFlt::InitFirst) && !self.flt_done {
                self.flt_done = true;
                self.out.push_back(Mpm::InitDone { rxq: 0 });
                self.init_done_sent = true;
            }
            self.out.push_back(Mpm::Cap { num_vc: self.cfg.vcs - 1, port_id: self.cfg.port_id });
        }
        // initialization: credit returns for every enabled VC and response type, then Init Done (8.2.3.1.2 step 2 and 3)
        if let Some(n) = self.enabled
            && !self.credits_queued
        {
            self.credits_queued = true;
            let mut rets: Vec<Ret> = Vec::new();
            for vc in 0..n {
                for resp in [false, true] {
                    rets.push(Ret { vc, resp, cr: self.cfg.credits });
                }
            }
            for pair in rets.chunks(2) {
                self.out.push_back(Mpm::Credit { rxq: 0, a: Some(pair[0]), b: pair.get(1).copied() });
            }
            if !self.init_done_sent && self.flt != Some(MpgFlt::NoInitDone) {
                self.out.push_back(Mpm::InitDone { rxq: 0 });
                self.init_done_sent = true;
            }
        }
        // the receive queue frees its entries: credits are returned (two types per message)
        while let Some(&(vc, resp, q, due)) = self.fifo.front() {
            if due > now {
                break;
            }
            self.fifo.pop_front();
            self.used[usize::from(vc)][usize::from(resp)] -= q;
            self.pending[usize::from(vc)][usize::from(resp)] += q;
        }
        if self.init_done_sent {
            let mut slots: Vec<Ret> = Vec::new();
            for vc in 0..8u8 {
                for resp in [false, true] {
                    let p = &mut self.pending[usize::from(vc)][usize::from(resp)];
                    if *p > 0 && slots.len() < 2 {
                        let mut cr = (*p).min(0x3fe) as u16;
                        *p -= u32::from(cr);
                        if self.flt == Some(MpgFlt::InfiniteLate) && !self.flt_done {
                            self.flt_done = true;
                            cr = CREDIT_INFINITE;
                        }
                        slots.push(Ret { vc, resp, cr });
                    }
                }
            }
            if !slots.is_empty() {
                self.out.push_back(Mpm::Credit { rxq: 0, a: Some(slots[0]), b: slots.get(1).copied() });
            }
        }
        // traffic: the stub's MTPs, round robin over the VC / response types that have credits
        if self.running() && self.out.is_empty() {
            let n = self.enabled.unwrap_or(0);
            'find: for vc in 0..n {
                for resp in [false, true] {
                    let (v, r) = (usize::from(vc), usize::from(resp));
                    let k = self.sent_k[v][r];
                    if k >= self.cfg.per_type {
                        continue;
                    }
                    let mut len = 2 + (k as usize % 4) + v;
                    let overdraw = self.flt == Some(MpgFlt::Overdraw) && !self.flt_done && self.mtp_tx >= 4;
                    if overdraw {
                        // one QWORD more than the credits of the type ever cover (the advertised maximum)
                        len = self.maxc[v][r] as usize + 1;
                    }
                    if self.avail[v][r] >= len as u32 || overdraw {
                        if overdraw {
                            self.flt_done = true;
                        } else if self.maxc[v][r] != u32::from(CREDIT_INFINITE) {
                            self.avail[v][r] -= len as u32;
                        }
                        self.sent_k[v][r] += 1;
                        self.mtp_tx += 1;
                        let payload: Vec<u64> = (0..len).map(|j| mtp_qword(k, vc, resp, j, len)).collect();
                        let bad_vc = self.flt == Some(MpgFlt::BadVc) && !self.flt_done && self.mtp_tx >= 3;
                        let vcx = if bad_vc { 7 } else { vc };
                        if bad_vc {
                            self.flt_done = true;
                        }
                        self.out.push_back(Mpm::Mtp { rxq: 0, vc: vcx, resp, payload });
                        break 'find;
                    }
                }
            }
        }
    }

    /// A Management Port Message arrived.
    pub fn on_mpm(&mut self, m: &Mpm, now: u64) {
        if self.down.is_some() && self.hb {
            // "silently discards any MPMs received"
            return;
        }
        self.last_rx = now;
        match m {
            Mpm::Cap { num_vc, port_id } => {
                self.remote_port = Some(*port_id);
                self.enabled = Some((*num_vc).min(self.cfg.vcs - 1) + 1);
            }
            Mpm::Credit { a, b, .. } => {
                for r in [a, b].into_iter().flatten() {
                    let (v, rs) = (usize::from(r.vc), usize::from(r.resp));
                    if self.init_done_rx {
                        // runtime: the credits add up, "the credit counter saturates at the maximum number of credits"; infinite credits are ignored
                        if r.cr != CREDIT_INFINITE && self.maxc[v][rs] != u32::from(CREDIT_INFINITE) {
                            self.avail[v][rs] = (self.avail[v][rs] + u32::from(r.cr)).min(self.maxc[v][rs]);
                        }
                    } else {
                        // initialization: the latest credit return overwrites
                        self.maxc[v][rs] = u32::from(r.cr);
                        self.avail[v][rs] = u32::from(r.cr);
                    }
                }
            }
            Mpm::InitDone { .. } => self.init_done_rx = true,
            Mpm::Mtp { vc, resp, payload, .. } => {
                let (v, r) = (usize::from(*vc & 7), usize::from(*resp));
                let q = payload.len() as u32;
                self.used[v][r] += q;
                if self.used[v][r] > u32::from(self.cfg.credits) {
                    self.overflow += 1;
                }
                self.fifo.push_back((*vc & 7, *resp, q, now + self.cfg.drain));
                self.mtp_rx += 1;
                let k = payload[0] >> 8 & 0xff_ffff_ffff;
                if (0..payload.len()).all(|j| payload[j] == mtp_qword(k, *vc, *resp, j, payload.len())) {
                    self.pat_ok += 1;
                } else {
                    self.pat_bad += 1;
                    self.mtp_bad += 1;
                }
            }
        }
    }
}
