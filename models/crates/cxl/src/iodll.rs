// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io in 68B Flit mode: the PCIe non-Flit-Mode data link layer and framing that CXL 4.0 4.1 and 6.2.2 require, written from the PCI Express Base 6.0 text
//! (3.5 DLLPs, 3.6 Ack / Nak, LCRC, sequence numbers and replay, 4.2.2.3.1 framing tokens; no code from the GPL crates).
//!
//! A CXL.io 68B flit carries 512 bits of the PCIe x16 128b/130b framed stream (Protocol ID FFFFh, the 16 bits after the payload are unused, CXL 6.2.2.2). The stream is a
//! sequence of 4-byte aligned items: STP token + TLP (TLP Sequence Number, header, data, LCRC; the token's TLP Length counts DWs including token and LCRC), SDP token +
//! 6 byte DLLP (type, 3 bytes of information, CRC-16), IDL (00h) and the EDB token of a nullified TLP. A TLP may cross a flit boundary; a TLP that ends exactly at the end
//! of a flit is followed by a further CXL.io flit (CXL 4.1, 6.2.2.7).
//!
//! "Defined here" (the specification leaves the numbers to the implementation or to tables that depend on the link speed): the AckNak_LATENCY_TIMER (`ACK_LATENCY_PS`),
//! the REPLAY_TIMER limit (`REPLAY_PS`), the DLL_Init handshake advertises infinite credits (HdrFC = DataFC = 0) for VC0 posted / non-posted / completion, the 2 byte
//! alignment of IDL filling (whole DWs of IDL) and the 4-bit Tag[9:8] extension of the non-Flit TLP header (tags below 1024 only). The bit mapping of CRC register to field
//! (Tables 3-6, 3-7) is the one of PCIe ECRC; `pcie_flit::tlp::ecrc_of` computes the same 32-bit CRC.

use std::collections::VecDeque;

use pcie_flit::ohc::{OhcA, OhcA5};
use pcie_flit::tlp::{Base, FmTlp};
use periph::Ps;

/// AckNak_LATENCY_TIMER: an Ack is scheduled this long after the first unacknowledged TLP was delivered (defined here).
pub const ACK_LATENCY_PS: Ps = 1_000_000;
/// REPLAY_TIMER limit: a replay is initiated when no Ack or Nak arrived for this long while TLPs are outstanding (defined here).
pub const REPLAY_PS: Ps = 12_000_000;
/// Maximum number of unacknowledged TLPs kept in the retry buffer (defined here; the sequence space is 4096).
pub const RETRY_TLPS: usize = 32;

// ---------------------------------------------------------------------------------------------------------------------------------
// CRCs and tokens
// ---------------------------------------------------------------------------------------------------------------------------------

/// The 32-bit LCRC of a TLP with sequence number `seq` (3.6.2.1): polynomial 04C11DB7h, seed FFFFFFFFh, over the four reserved bits, the 12-bit sequence number and the
/// TLP starting with bit 0 of byte 0, complemented and mapped into the field of Table 3-7. A nullified TLP carries the value without the complement (`!`).
pub fn lcrc(seq: u16, tlp: &[u8]) -> [u8; 4] {
    let mut v = Vec::with_capacity(tlp.len() + 2);
    v.push((seq >> 8) as u8 & 0x0F);
    v.push(seq as u8);
    v.extend_from_slice(tlp);
    pcie_flit::tlp::ecrc_of(&v)
}

/// The 16-bit CRC of a DLLP (3.6.1): polynomial 100Bh, seed FFFFh, bit 0 of byte 0 first, complemented, mapped as Table 3-6.
pub fn dllp_crc(d: &[u8; 4]) -> [u8; 2] {
    let mut crc: u16 = 0xFFFF;
    for &b in d {
        for i in 0..8 {
            let fb = (crc >> 15 & 1) ^ (b as u16 >> i & 1);
            crc = (crc << 1) ^ if fb != 0 { 0x100B } else { 0 };
        }
    }
    [((crc >> 8) as u8).reverse_bits() ^ 0xFF, (crc as u8).reverse_bits() ^ 0xFF]
}

/// Frame CRC (4 bits) and Frame Parity of the 11-bit TLP Length (4.2.2.3.1).
pub fn frame_crc_parity(l: u16) -> (u8, u8) {
    let b = |i: u32| ((l >> i) & 1) as u8;
    let c0 = b(10) ^ b(7) ^ b(6) ^ b(4) ^ b(2) ^ b(1) ^ b(0);
    let c1 = b(10) ^ b(9) ^ b(7) ^ b(5) ^ b(4) ^ b(3) ^ b(2);
    let c2 = b(9) ^ b(8) ^ b(6) ^ b(4) ^ b(3) ^ b(2) ^ b(1);
    let c3 = b(8) ^ b(7) ^ b(5) ^ b(3) ^ b(2) ^ b(1) ^ b(0);
    let p = (0..11).fold(0u8, |a, i| a ^ b(i)) ^ c0 ^ c1 ^ c2 ^ c3;
    (c3 << 3 | c2 << 2 | c1 << 1 | c0, p)
}

/// The 4-byte STP token (Figure 4-13): byte 0 = Length[3:0] | 1111b, byte 1 = P | Length[10:4], byte 2 = FCRC | Seq[11:8], byte 3 = Seq[7:0].
pub fn stp(len_dw: u16, seq: u16) -> [u8; 4] {
    let (c, p) = frame_crc_parity(len_dw);
    [((len_dw & 0xF) as u8) << 4 | 0xF, p << 7 | ((len_dw >> 4) & 0x7F) as u8, c << 4 | ((seq >> 8) & 0xF) as u8, seq as u8]
}

pub const SDP: [u8; 2] = [0xF0, 0xAC];
pub const EDS: [u8; 4] = [0x1F, 0x80, 0x90, 0x00];
pub const EDB: [u8; 4] = [0xC0; 4];
pub const IDL: u8 = 0x00;

/// A decoded STP token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stp {
    pub len: u16,
    pub seq: u16,
    pub crc_ok: bool,
}

pub fn parse_stp(b: &[u8]) -> Option<Stp> {
    if b.len() < 4 || b[0] & 0xF != 0xF {
        return None;
    }
    let len = (b[0] >> 4) as u16 | ((b[1] & 0x7F) as u16) << 4;
    let (c, p) = frame_crc_parity(len);
    Some(Stp { len, seq: ((b[2] & 0xF) as u16) << 8 | b[3] as u16, crc_ok: b[2] >> 4 == c && b[1] >> 7 == p })
}

// ---------------------------------------------------------------------------------------------------------------------------------
// DLLPs (3.5)
// ---------------------------------------------------------------------------------------------------------------------------------

/// The DLLPs of a CXL.io 68B link: Ack / Nak and the VC0 flow control initialisation (InitFC1 / InitFC2 for P, NP, Cpl).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dllp {
    Ack(u16),
    Nak(u16),
    /// InitFC1 (second = false) / InitFC2 (true) for P (0), NP (1) or Cpl (2) of VC 0: HdrFC and DataFC (0 = infinite).
    InitFc(bool, u8, u8, u16),
    /// A type this model does not interpret (type byte, 3 information bytes).
    Other(u8, [u8; 3]),
}

impl Dllp {
    pub fn bytes(&self) -> [u8; 4] {
        match *self {
            Dllp::Ack(s) => [0x00, 0, (s >> 8) as u8 & 0xF, s as u8],
            Dllp::Nak(s) => [0x10, 0, (s >> 8) as u8 & 0xF, s as u8],
            Dllp::InitFc(two, k, hdr, data) => [(if two { 0xC0 } else { 0x40 }) | k << 4, hdr >> 2 & 0x3F, (hdr & 3) << 6 | ((data >> 8) as u8 & 0xF), data as u8],
            Dllp::Other(t, i) => [t, i[0], i[1], i[2]],
        }
    }

    /// Parse the 4 bytes; `None`: the type encoding is reserved or the reserved bits are not 0.
    pub fn parse(b: &[u8; 4]) -> Option<Dllp> {
        match b[0] {
            0x00 if b[1] == 0 && b[2] & 0xF0 == 0 => Some(Dllp::Ack((b[2] as u16 & 0xF) << 8 | b[3] as u16)),
            0x10 if b[1] == 0 && b[2] & 0xF0 == 0 => Some(Dllp::Nak((b[2] as u16 & 0xF) << 8 | b[3] as u16)),
            t if matches!(t, 0x40 | 0x50 | 0x60 | 0xC0 | 0xD0 | 0xE0) => {
                if b[1] & 0xC0 != 0 || b[2] & 0x30 != 0 {
                    return None;
                }
                Some(Dllp::InitFc(t & 0x80 != 0, (t >> 4) & 3, (b[1] & 0x3F) << 2 | b[2] >> 6, (b[2] as u16 & 0xF) << 8 | b[3] as u16))
            }
            _ => None,
        }
    }

    pub fn framed(&self) -> [u8; 8] {
        let d = self.bytes();
        let c = dllp_crc(&d);
        [SDP[0], SDP[1], d[0], d[1], d[2], d[3], c[0], c[1]]
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// Non-Flit TLP headers <-> the Flex Bus flit-mode TLP (`FmTlp`) the host programs build
// ---------------------------------------------------------------------------------------------------------------------------------

/// Encode a TLP in the PCIe non-Flit-Mode format (2.2.1: Fmt / Type, TC, Attr, Length, 8-bit tag plus T9 / T8). Only the TLP types of CXL.io enumeration, BAR access and
/// the PM VDMs are supported (memory, configuration, completion, message).
pub fn nf_encode(t: &FmTlp) -> Option<Vec<u8>> {
    let len = t.len_field & 0x3FF;
    let (tag, ep) = match &t.base {
        Base::Mem { tag, ep, .. } | Base::Cfg { tag, ep, .. } | Base::Cpl { tag, ep, .. } => (*tag, *ep),
        Base::Msg { ep, .. } => (0, *ep),
        _ => return None,
    };
    // Flit Mode numbers the 32-bit Memory Read 03h; the non-Flit Fmt / Type is 00h
    let typ = if t.typ == pcie_flit::typetab::ty::MRD32 { 0x00 } else { t.typ };
    let mut v = vec![typ, ((tag >> 9 & 1) as u8) << 7 | (t.tc & 7) << 4 | ((tag >> 8 & 1) as u8) << 3 | ((t.attr >> 2) & 1) << 2, (ep as u8) << 6 | (t.attr & 3) << 4 | (len >> 8) as u8 & 3, len as u8];
    let (fbe, lbe) = match t.ohc_a {
        Some(OhcA::A1(a)) => (a.first_be, a.last_be),
        Some(OhcA::A3(a)) => (a.first_be, a.last_be),
        _ => (0xF, if len >= 2 || len == 0 { 0xF } else { 0 }),
    };
    match &t.base {
        Base::Mem { rid, addr, wide, .. } => {
            v.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, tag as u8, lbe << 4 | fbe]);
            if *wide {
                v.extend_from_slice(&((addr >> 32) as u32).to_be_bytes());
            }
            v.extend_from_slice(&((*addr as u32) & !3).to_be_bytes());
        }
        Base::Cfg { rid, dest, reg, .. } => {
            v.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, tag as u8, fbe]);
            v.extend_from_slice(&[(dest >> 8) as u8, *dest as u8, ((reg >> 6) & 0xF) as u8, ((reg & 0x3F) as u8) << 2]);
        }
        Base::Cpl { cid, la_hi, dest, byte_count, .. } => {
            let (status, la) = match t.ohc_a {
                Some(OhcA::A5(a)) => (a.status, a.la),
                _ => (0, 0),
            };
            v.extend_from_slice(&[(cid >> 8) as u8, *cid as u8, status << 5 | ((byte_count >> 8) as u8 & 0xF), *byte_count as u8]);
            v.extend_from_slice(&[(dest >> 8) as u8, *dest as u8, tag as u8, (*la_hi & 0x1F) << 2 | (la & 3)]);
        }
        Base::Msg { rid, code, dw2, dw3, .. } => {
            v.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, 0, *code]);
            v.extend_from_slice(&dw2.to_be_bytes());
            v.extend_from_slice(&dw3.to_be_bytes());
        }
        _ => return None,
    }
    v.extend_from_slice(&t.payload);
    Some(v)
}

/// Header length in bytes of a non-Flit TLP of Fmt / Type byte `t` (4 DW: 64-bit memory requests and messages).
pub fn nf_hdr_len(t: u8) -> usize {
    if matches!(t, 0x20 | 0x60 | 0x30..=0x37 | 0x70..=0x77) { 16 } else { 12 }
}

/// Total length in bytes (header and data) of a non-Flit TLP from its first DWORD.
pub fn nf_len(dw0: &[u8]) -> usize {
    let len = (dw0[2] as usize & 3) << 8 | dw0[3] as usize;
    let dw = if len == 0 { 1024 } else { len };
    nf_hdr_len(dw0[0]) + if dw0[0] & 0x40 != 0 { 4 * dw } else { 0 }
}

/// Decode a non-Flit TLP back to the `FmTlp` builders.
pub fn nf_decode(b: &[u8]) -> Option<FmTlp> {
    if b.len() < 12 {
        return None;
    }
    let t = b[0];
    let tag9 = (b[1] >> 7 & 1) as u16;
    let tag8 = (b[1] >> 3 & 1) as u16;
    let tc = b[1] >> 4 & 7;
    let attr = (b[1] >> 2 & 1) << 2 | (b[2] >> 4 & 3);
    let ep = b[2] & 0x40 != 0;
    let len = (b[2] as u16 & 3) << 8 | b[3] as u16;
    let rid = (b[4] as u16) << 8 | b[5] as u16;
    let tag = tag9 << 9 | tag8 << 8 | b[6] as u16;
    let fbe = b[7] & 0xF;
    let lbe = b[7] >> 4;
    let dw = if len == 0 { 1024 } else { len as usize };
    let total = nf_len(b);
    if b.len() < total {
        return None;
    }
    let hdr_len = nf_hdr_len(t);
    let payload = if t & 0x40 != 0 { b[hdr_len..hdr_len + 4 * dw].to_vec() } else { vec![] };
    let mut f = match t {
        0x00 | 0x20 | 0x40 | 0x60 => {
            let addr = if hdr_len == 16 { (u32::from_be_bytes([b[8], b[9], b[10], b[11]]) as u64) << 32 | u32::from_be_bytes([b[12], b[13], b[14], b[15]]) as u64 } else { u32::from_be_bytes([b[8], b[9], b[10], b[11]]) as u64 };
            if t & 0x40 != 0 { FmTlp::mem_write(rid, tag, addr & !3, &payload, fbe, lbe) } else { FmTlp::mem_read(rid, tag, addr & !3, dw, fbe, lbe) }
        }
        0x04 | 0x44 | 0x05 | 0x45 => {
            let dest = (b[8] as u16) << 8 | b[9] as u16;
            let reg = ((b[10] & 0xF) as u16) << 6 | (b[11] >> 2) as u16;
            let wr = if t & 0x40 != 0 { Some(0u32) } else { None };
            let mut x = FmTlp::cfg_request(rid, tag, dest, reg, t & 1 != 0, wr, fbe, None);
            x.payload = payload.clone();
            x
        }
        0x0A | 0x4A => {
            let cid = rid;
            let st = b[6] >> 5;
            let bc = (b[6] as u16 & 0xF) << 8 | b[7] as u16;
            let dest = (b[8] as u16) << 8 | b[9] as u16;
            let ctag = tag9 << 9 | tag8 << 8 | b[10] as u16;
            let la = b[11] & 0x7F;
            let mut x = FmTlp::completion(cid, dest, ctag, st, la, bc, &payload);
            if let Base::Cpl { la_hi, .. } = &mut x.base {
                *la_hi = la >> 2;
            }
            x.ohc_a = if st != 0 || la & 3 != 0 { Some(OhcA::A5(OhcA5 { la: la & 3, status: st, ..Default::default() })) } else { None };
            x
        }
        0x30..=0x37 | 0x70..=0x77 => {
            let code = b[7];
            let dw2 = u32::from_be_bytes([b[8], b[9], b[10], b[11]]);
            let dw3 = u32::from_be_bytes([b[12], b[13], b[14], b[15]]);
            FmTlp::message(rid, code, t & 7, &payload, dw2, dw3)
        }
        _ => return None,
    };
    f.tc = tc;
    f.attr = attr;
    if t & 0x40 == 0 && !matches!(t, 0x0A | 0x4A) && !matches!(t, 0x30..=0x37) {
        f.len_field = len & 0x3FF;
    }
    if ep {
        match &mut f.base {
            Base::Mem { ep, .. } | Base::Cfg { ep, .. } | Base::Cpl { ep, .. } | Base::Msg { ep, .. } => *ep = true,
            _ => {}
        }
    }
    Some(f)
}

// ---------------------------------------------------------------------------------------------------------------------------------
// The data link layer
// ---------------------------------------------------------------------------------------------------------------------------------

/// DL_Inactive .. DL_Active (3.3): the flow control initialisation of VC0 (3.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DlSt {
    Inactive,
    FcInit1,
    FcInit2,
    Active,
}

/// Faults of a transmitter (used by the Carcilator fault runs of the Rust model).
#[derive(Clone, Debug, Default)]
pub struct DllFaults {
    /// Send the n-th TLP (0 based) with a wrong LCRC bit (DL2).
    pub bad_lcrc: Option<u64>,
    /// Skip a sequence number on the n-th TLP (DL3).
    pub skip_seq: Option<u64>,
    /// Corrupt the CRC of the n-th DLLP (DL4).
    pub bad_dllp_crc: Option<u64>,
    /// Send an Ack with a sequence number beyond the last TLP received (DL5).
    pub ack_ahead: bool,
    /// After a Nak, retransmit the newest instead of the oldest unacknowledged TLP first (DL6).
    pub replay_wrong_order: bool,
    /// Never answer a bad TLP with a Nak (DL7).
    pub no_nak: bool,
    /// Never acknowledge TLPs (replay timer runs out at the peer: DL8).
    pub no_ack: bool,
    /// A STP token with a wrong Frame CRC on the n-th TLP (DL1).
    pub bad_frame_crc: Option<u64>,
    /// End a TLP exactly on the flit boundary and send nothing afterwards (DL9).
    pub no_flit_after_tlp_end: bool,
}

/// One end of a CXL.io 68B link layer.
#[derive(Clone, Debug)]
pub struct Dll {
    pub st: DlSt,
    pub f: DllFaults,
    fi1: [bool; 3],
    fc_send: usize,
    fc2_seen: bool,
    fc2_reply: u8,
    // transmit
    pub next_tx_seq: u16,
    pub ackd_seq: u16,
    pub replay_num: u8,
    replay_since: Option<Ps>,
    retry: VecDeque<(u16, Vec<u8>)>,
    replay_q: VecDeque<(u16, Vec<u8>)>,
    txq: VecDeque<Vec<u8>>,
    out: VecDeque<u8>,
    tlps_sent: u64,
    dllps_sent: u64,
    last_item_tlp: bool,
    // receive
    pub next_rcv_seq: u16,
    pub nak_scheduled: bool,
    nak_due: bool,
    ack_due_since: Option<Ps>,
    ack_now: bool,
    acked_through: u16,
    inbuf: Vec<u8>,
    cur: Option<(Stp, Vec<u8>)>,
    pub tlp_rx: VecDeque<Vec<u8>>,
    // statistics
    pub n_tlp_tx: u64,
    pub n_tlp_rx: u64,
    pub n_replays: u64,
    pub n_naks_tx: u64,
    pub n_bad: u64,
    pub link_retrains: u64,
    pub framing_errors: u64,
}

fn seq_lt_or_eq(a: u16, b: u16) -> bool {
    // a is not after b in the 12-bit sequence space (the distance b - a is below 2048)
    (b.wrapping_sub(a)) & 0xFFF < 2048
}

impl Dll {
    pub fn new() -> Dll {
        Dll {
            st: DlSt::Inactive,
            f: DllFaults::default(),
            fi1: [false; 3],
            fc_send: 0,
            fc2_seen: false,
            fc2_reply: 0,
            next_tx_seq: 0,
            ackd_seq: 0xFFF,
            replay_num: 0,
            replay_since: None,
            retry: VecDeque::new(),
            replay_q: VecDeque::new(),
            txq: VecDeque::new(),
            out: VecDeque::new(),
            tlps_sent: 0,
            dllps_sent: 0,
            last_item_tlp: false,
            next_rcv_seq: 0,
            nak_scheduled: false,
            nak_due: false,
            ack_due_since: None,
            ack_now: false,
            acked_through: 0xFFF,
            inbuf: vec![],
            cur: None,
            tlp_rx: VecDeque::new(),
            n_tlp_tx: 0,
            n_tlp_rx: 0,
            n_replays: 0,
            n_naks_tx: 0,
            n_bad: 0,
            link_retrains: 0,
            framing_errors: 0,
        }
    }

    /// The reference receiver of the checker starts in DL_Active.
    pub fn force_active(&mut self) {
        self.st = DlSt::Active;
    }

    pub fn nak_wanted(&self) -> bool {
        self.nak_due
    }

    /// The Nak the receiver owed was sent.
    pub fn nak_sent(&mut self) {
        self.nak_due = false;
        self.ack_due_since = None;
        self.ack_now = false;
        self.acked_through = self.next_rcv_seq.wrapping_sub(1) & 0xFFF;
    }

    /// An Ack was sent.
    pub fn ack_sent(&mut self) {
        self.ack_due_since = None;
        self.ack_now = false;
        self.acked_through = self.next_rcv_seq.wrapping_sub(1) & 0xFFF;
    }

    /// The sequence number acknowledged most recently by this receiver.
    pub fn acked_thru(&self) -> u16 {
        self.acked_through
    }

    /// Enter DL_Init (the CXL.io virtual link state machine reached Active): flow control initialisation starts.
    pub fn start(&mut self) {
        if self.st == DlSt::Inactive {
            self.st = DlSt::FcInit1;
        }
    }

    pub fn active(&self) -> bool {
        self.st == DlSt::Active
    }

    /// Queue a TLP of the transaction layer (non-Flit format, no sequence number / LCRC).
    pub fn send(&mut self, tlp: Vec<u8>) {
        self.txq.push_back(tlp);
    }

    fn stall(&self) -> bool {
        // Equation 3-1: (NEXT_TRANSMIT_SEQ - ACKD_SEQ) mod 4096 >= 2048; plus the retry buffer size defined here
        (self.next_tx_seq.wrapping_sub(self.ackd_seq) & 0xFFF) >= 2048 || self.retry.len() >= RETRY_TLPS
    }

    /// Anything to put on the link in the next flit?
    pub fn has_work(&self, now: Ps) -> bool {
        !self.out.is_empty()
            || self.nak_due
            || self.ack_now
            || self.fc2_reply > 0
            || self.st == DlSt::FcInit1
            || self.st == DlSt::FcInit2
            || !self.replay_q.is_empty()
            || (self.st == DlSt::Active && !self.txq.is_empty() && !self.stall())
            || self.ack_due_since.is_some_and(|t| now >= t + ACK_LATENCY_PS)
            || self.replay_due(now)
            || (self.last_item_tlp && !self.f.no_flit_after_tlp_end)
    }

    fn replay_due(&self, now: Ps) -> bool {
        !self.retry.is_empty() && self.replay_q.is_empty() && self.replay_since.is_some_and(|t| now >= t + REPLAY_PS)
    }

    fn push_tlp(&mut self, seq: u16, tlp: &[u8], replay: bool) {
        let n = self.tlps_sent;
        self.tlps_sent += 1;
        let len_dw = (tlp.len() / 4 + 2) as u16;
        let mut tok = stp(len_dw, seq);
        if self.f.bad_frame_crc == Some(n) && !replay {
            tok[2] ^= 0x10;
        }
        self.out.extend(tok);
        self.out.extend(tlp);
        let mut l = lcrc(seq, tlp);
        if self.f.bad_lcrc == Some(n) && !replay {
            l[0] ^= 0x01;
        }
        self.out.extend(l);
        self.last_item_tlp = true;
    }

    fn push_dllp(&mut self, d: Dllp) {
        let mut b = d.framed();
        if self.f.bad_dllp_crc == Some(self.dllps_sent) {
            b[6] ^= 0x01;
        }
        self.dllps_sent += 1;
        self.out.extend(b);
        self.last_item_tlp = false;
    }

    /// Fill `out` with items until at least 64 bytes are queued, then return the next 64 bytes of the stream (one CXL.io flit payload).
    pub fn tx_flit(&mut self, now: Ps) -> [u8; 64] {
        let mut guard = 0;
        while self.out.len() < 64 && guard < 64 {
            guard += 1;
            self.next_item(now);
        }
        let mut fl = [0u8; 64];
        for b in fl.iter_mut() {
            *b = self.out.pop_front().unwrap_or(IDL);
        }
        fl
    }

    fn next_item(&mut self, now: Ps) {
        // DLLPs: Nak first, then Ack, flow control initialisation
        if self.nak_due {
            self.nak_due = false;
            self.n_naks_tx += 1;
            let s = self.next_rcv_seq.wrapping_sub(1) & 0xFFF;
            self.push_dllp(Dllp::Nak(s));
            self.ack_due_since = None;
            self.ack_now = false;
            self.acked_through = s;
            return;
        }
        if (self.ack_now || self.ack_due_since.is_some_and(|t| now >= t + ACK_LATENCY_PS)) && !self.f.no_ack {
            self.ack_now = false;
            self.ack_due_since = None;
            let s = if self.f.ack_ahead { self.next_rcv_seq.wrapping_add(5) & 0xFFF } else { self.next_rcv_seq.wrapping_sub(1) & 0xFFF };
            self.acked_through = s;
            self.push_dllp(Dllp::Ack(s));
            return;
        }
        if self.fc2_reply > 0 {
            let k = 3 - self.fc2_reply;
            self.fc2_reply -= 1;
            self.push_dllp(Dllp::InitFc(true, k, 0, 0));
            return;
        }
        if matches!(self.st, DlSt::FcInit1 | DlSt::FcInit2) {
            let k = (self.fc_send % 3) as u8;
            self.fc_send += 1;
            self.push_dllp(Dllp::InitFc(self.st == DlSt::FcInit2, k, 0, 0));
            if self.out.len() < 64 {
                // keep the stream busy with IDL rather than flooding the link with InitFC
                self.out.extend([IDL; 4]);
            }
            return;
        }
        // replay
        if self.replay_q.is_empty() && self.replay_due(now) {
            self.start_replay(now, false);
        }
        if let Some((s, t)) = self.replay_q.pop_front() {
            self.push_tlp(s, &t, true);
            return;
        }
        if self.st == DlSt::Active && !self.stall() {
            if let Some(t) = self.txq.pop_front() {
                let mut seq = self.next_tx_seq;
                if self.f.skip_seq == Some(self.n_tlp_tx) {
                    seq = seq.wrapping_add(1) & 0xFFF;
                    self.next_tx_seq = seq;
                }
                self.n_tlp_tx += 1;
                self.next_tx_seq = seq.wrapping_add(1) & 0xFFF;
                self.retry.push_back((seq, t.clone()));
                if self.replay_since.is_none() {
                    self.replay_since = Some(now);
                }
                self.push_tlp(seq, &t, false);
                return;
            }
        }
        // a TLP that ended exactly on the flit boundary is followed by a flit of IDL (CXL 6.2.2.7)
        self.out.extend([IDL; 4]);
        self.last_item_tlp = false;
    }

    fn start_replay(&mut self, now: Ps, by_nak: bool) {
        if self.retry.is_empty() {
            return;
        }
        if !by_nak {
            self.replay_num = (self.replay_num + 2) & 7;
            if self.replay_num < 2 {
                self.link_retrains += 1;
            }
        }
        self.n_replays += 1;
        self.replay_q = self.retry.clone();
        if self.f.replay_wrong_order {
            let last = self.replay_q.pop_back().expect("non-empty");
            self.replay_q.push_front(last);
        }
        self.replay_since = Some(now);
    }

    fn ack_upto(&mut self, s: u16, now: Ps) -> bool {
        // acknowledge every TLP up to and including `s`; false when `s` names no outstanding TLP
        if s != self.ackd_seq && !self.retry.iter().any(|(q, _)| *q == s) {
            return false;
        }
        let mut progress = false;
        while let Some((q, _)) = self.retry.front() {
            let q = *q;
            if seq_lt_or_eq(q, s) && (s.wrapping_sub(q) & 0xFFF) < 2048 && self.retry.iter().any(|(x, _)| *x == s) {
                self.retry.pop_front();
                progress = true;
                if q == s {
                    break;
                }
            } else {
                break;
            }
        }
        self.ackd_seq = s;
        if progress {
            self.replay_num = 0;
            self.replay_since = if self.retry.is_empty() { None } else { Some(now) };
        }
        progress
    }

    /// A DLLP arrived (CRC already checked).
    fn rx_dllp(&mut self, d: Dllp, now: Ps) {
        match d {
            Dllp::Ack(s) => {
                self.ack_upto(s, now);
                self.replay_q.retain(|(q, _)| self.retry.iter().any(|(x, _)| x == q));
            }
            Dllp::Nak(s) => {
                let progress = self.ack_upto(s, now);
                let _ = progress;
                if !self.retry.is_empty() {
                    self.start_replay(now, true);
                    if progress {
                        self.replay_num = 0;
                    }
                }
            }
            Dllp::InitFc(two, k, _, _) => {
                // FC_INIT1: InitFC1 and InitFC2 values are recorded (3.4.1); FC_INIT2: any InitFC2 completes the initialisation
                if self.st == DlSt::FcInit1 {
                    self.fi1[(k as usize).min(2)] = true;
                    if self.fi1.iter().all(|x| *x) {
                        self.st = DlSt::FcInit2;
                        self.fc_send = 0;
                    }
                } else if two && self.st == DlSt::FcInit2 {
                    self.st = DlSt::Active;
                } else if two && self.st == DlSt::Active && self.fc2_reply == 0 && !self.fc2_seen {
                    // the peer is still in FC_INIT2 (it has not seen one of our InitFC2 yet): answer with one InitFC2 triple (defined here)
                    self.fc2_reply = 3;
                    self.fc2_seen = true;
                }
            }
            Dllp::Other(..) => {}
        }
    }

    /// One flit payload (64 bytes of the stream) arrived. `now` drives the timers.
    pub fn rx_flit(&mut self, p: &[u8; 64], now: Ps) {
        self.inbuf.extend_from_slice(p);
        let mut at = 0;
        loop {
            if let Some((stp, mut buf)) = self.cur.take() {
                let want = 4 * stp.len as usize - 4;
                let need = want - buf.len();
                let avail = self.inbuf.len() - at;
                let take = need.min(avail);
                buf.extend_from_slice(&self.inbuf[at..at + take]);
                at += take;
                if buf.len() < want {
                    self.cur = Some((stp, buf));
                    break;
                }
                self.rx_tlp(stp, &buf, now);
                continue;
            }
            if self.inbuf.len() - at < 4 {
                break;
            }
            let w = &self.inbuf[at..at + 4];
            if w == [IDL; 4] {
                at += 4;
            } else if w[0] == SDP[0] && w[1] == SDP[1] {
                if self.inbuf.len() - at < 8 {
                    break;
                }
                let d = [self.inbuf[at + 2], self.inbuf[at + 3], self.inbuf[at + 4], self.inbuf[at + 5]];
                let c = [self.inbuf[at + 6], self.inbuf[at + 7]];
                at += 8;
                if c == dllp_crc(&d) {
                    if let Some(dl) = Dllp::parse(&d) {
                        self.rx_dllp(dl, now);
                    }
                }
            } else if w == EDS || w == EDB {
                at += 4;
            } else if let Some(s) = parse_stp(w) {
                at += 4;
                if !s.crc_ok || s.len < 2 || s.len == 1 {
                    // a framing error: the Frame CRC / Parity do not match; the stream is realigned on the next DW
                    self.framing_errors += 1;
                    self.n_bad += 1;
                    self.schedule_nak();
                    continue;
                }
                self.cur = Some((s, Vec::with_capacity(4 * s.len as usize)));
            } else {
                at += 4;
                self.framing_errors += 1;
            }
        }
        self.inbuf.drain(..at);
    }

    fn schedule_nak(&mut self) {
        if !self.nak_scheduled && !self.f.no_nak {
            self.nak_scheduled = true;
            self.nak_due = true;
        }
    }

    fn rx_tlp(&mut self, s: Stp, body: &[u8], now: Ps) {
        let (tlp, l) = body.split_at(body.len() - 4);
        if lcrc(s.seq, tlp) != l {
            self.n_bad += 1;
            self.schedule_nak();
            return;
        }
        if self.st != DlSt::Active && !(self.st == DlSt::FcInit2) {
            return;
        }
        if s.seq != self.next_rcv_seq {
            if (self.next_rcv_seq.wrapping_sub(s.seq) & 0xFFF) <= 2048 {
                self.ack_now = true; // a duplicate
            } else {
                self.n_bad += 1;
                self.schedule_nak();
            }
            return;
        }
        if self.st == DlSt::FcInit2 {
            // any TLP completes FC_INIT2 (3.4.1)
            self.st = DlSt::Active;
        }
        self.n_tlp_rx += 1;
        self.tlp_rx.push_back(tlp.to_vec());
        self.next_rcv_seq = (self.next_rcv_seq + 1) & 0xFFF;
        self.nak_scheduled = false;
        if self.ack_due_since.is_none() {
            self.ack_due_since = Some(now);
        }
    }
}

impl Default for Dll {
    fn default() -> Self {
        Dll::new()
    }
}
