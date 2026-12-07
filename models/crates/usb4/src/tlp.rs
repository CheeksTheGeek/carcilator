// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Transport Layer Packets (USB4 5.1): the 4-byte header (PDF, SuppID, HopID, Length, HEC), payload padding, Idle, Credit Grant, Credit Sync and PM packets, and the
//! classification of a packet by its (HopID, SuppID, PDF) as the routing rules of 5.2.4 see it.

use crate::codec::{self, Fix};

/// Maximum payload of a Transport Layer Packet in bytes (5.1.2).
pub const MAX_PAYLOAD: usize = 256;
/// The Control Adapter HopID and the Link Management HopIDs (5.2.4.1, 5.2.4.2).
pub const HOP_CTRL: u8 = 0;
pub const HOP_CREDIT: u8 = 1;
pub const HOP_TMU: u8 = 3;
/// First HopID of a Tunneled Packet at a Lane / Protocol Adapter (5.2.4.3).
pub const HOP_FIRST_TUNNEL: u8 = 8;
/// Largest HopID (7 bits).
pub const HOP_MAX: u8 = 127;

/// A Transport Layer Packet: the header fields and the payload without padding. An Idle Packet is `Tlp::idle()`: no payload, Length 00h.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tlp {
    pub pdf: u8,
    pub supp: bool,
    /// Header bits 26:23, reserved: an originator sets them to 0 (5.1.1.2).
    pub rsvd: u8,
    pub hop: u8,
    pub payload: Vec<u8>,
}

/// What the routing rules (5.2.4) make of a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// HopID 0: a Control Packet, to the Control Adapter.
    Control,
    /// HopID 1, SuppID 0, PDF 1: Credit Grant.
    CreditGrant,
    /// HopID 1, SuppID 0, PDF 2: Shared Buffers Credit Sync.
    SharedSync,
    /// HopID > 7 (or any), SuppID 1, PDF 0: Path Credit Sync.
    PathSync,
    /// HopID 1, SuppID 1, PDF 0, Length 0: Idle.
    Idle,
    /// HopID 3: forwarded to the TMU (Follow-Up, Inter-Domain Time Stamp).
    Tmu,
    /// HopID 2 and 4..7 (SuppID 0): dropped.
    Dropped,
    /// HopID >= 8, SuppID 0: a Tunneled Packet routed by the Path Configuration Space.
    Tunneled,
    /// A combination 5.2.4 does not define (e.g. SuppID 1 with PDF other than 0 on a Credit Sync HopID).
    Undefined,
}

impl Tlp {
    pub fn new(pdf: u8, supp: bool, hop: u8, payload: Vec<u8>) -> Tlp {
        Tlp { pdf, supp, rsvd: 0, hop, payload }
    }

    /// A Tunneled Packet (SuppID 0).
    pub fn tunneled(pdf: u8, hop: u8, payload: &[u8]) -> Tlp {
        Tlp::new(pdf, false, hop, payload.to_vec())
    }

    /// The Idle Packet of Figure 5-5: `08 01 00 11`.
    pub fn idle() -> Tlp {
        Tlp::new(0, true, HOP_CREDIT, vec![])
    }

    pub fn is_idle(&self) -> bool {
        self.hop == HOP_CREDIT && self.supp && self.pdf == 0 && self.payload.is_empty()
    }

    /// The Length field of the header: the payload size, 00h for 256 bytes (5.1.2.1).
    pub fn len_field(&self) -> u8 {
        (self.payload.len() & 0xff) as u8
    }

    /// The header DW without HEC.
    pub fn hdr_no_hec(&self) -> u32 {
        ((self.pdf as u32 & 0xf) << 28) | ((self.supp as u32) << 27) | ((self.rsvd as u32 & 0xf) << 23) | ((self.hop as u32 & 0x7f) << 16) | ((self.len_field() as u32) << 8)
    }

    /// The header DW with a correct HEC.
    pub fn header(&self) -> u32 {
        codec::with_hec(self.hdr_no_hec())
    }

    /// The packet as DWs: header, then the payload zero-padded to a DW multiple (5.1.2.2; the content of padding is implementation specific, zero is recommended).
    pub fn to_dws(&self) -> Vec<u32> {
        let mut v = vec![self.header()];
        for ch in self.payload.chunks(4) {
            let mut b = [0u8; 4];
            b[..ch.len()].copy_from_slice(ch);
            v.push(u32::from_le_bytes(b));
        }
        v
    }

    /// Payload bytes of a packet whose header is `h`: the byte count including padding, 0 for an Idle Packet.
    pub fn payload_bytes_of(h: u32) -> usize {
        let hop = ((h >> 16) & 0x7f) as u8;
        let supp = (h >> 27) & 1 == 1;
        let pdf = (h >> 28) as u8;
        if hop == HOP_CREDIT && supp && pdf == 0 && (h >> 8) & 0xff == 0 {
            return 0;
        }
        let l = ((h >> 8) & 0xff) as usize;
        let l = if l == 0 { MAX_PAYLOAD } else { l };
        l.div_ceil(4) * 4
    }

    /// Fields of a header, without checking the HEC.
    pub fn parse_header(h: u32) -> (u8, bool, u8, u8, usize) {
        (((h >> 28) & 0xf) as u8, (h >> 27) & 1 == 1, ((h >> 16) & 0x7f) as u8, ((h >> 23) & 0xf) as u8, Tlp::payload_bytes_of(h))
    }

    /// Decode one packet from DWs. `Err` carries the reason. Single-bit header errors are corrected (5.1.2.1.1); `corrected` tells whether that happened.
    pub fn from_dws(d: &[u32]) -> Result<(Tlp, bool), TlpErr> {
        let h0 = *d.first().ok_or(TlpErr::Short)?;
        let (h, corrected) = match codec::fix_hec(h0) {
            Fix::Clean(h) => (h, false),
            Fix::Corrected(h, _) => (h, true),
            Fix::Bad => return Err(TlpErr::Hec),
        };
        let (pdf, supp, hop, rsvd, nbytes) = Tlp::parse_header(h);
        let need = nbytes / 4;
        if d.len() < 1 + need {
            return Err(TlpErr::Short);
        }
        let l = ((h >> 8) & 0xff) as usize;
        let l = if nbytes == 0 { 0 } else if l == 0 { MAX_PAYLOAD } else { l };
        let mut payload = Vec::with_capacity(need * 4);
        for w in &d[1..1 + need] {
            payload.extend_from_slice(&w.to_le_bytes());
        }
        payload.truncate(l);
        Ok((Tlp { pdf, supp, rsvd, hop, payload }, corrected))
    }

    /// The routing class (5.2.4).
    pub fn class(&self) -> Class {
        match (self.hop, self.supp, self.pdf) {
            (HOP_CTRL, false, _) => Class::Control,
            (HOP_CREDIT, true, 0) if self.payload.is_empty() => Class::Idle,
            (HOP_CREDIT, false, 1) => Class::CreditGrant,
            (HOP_CREDIT, false, 2) => Class::SharedSync,
            (h, true, 0) if h > 7 => Class::PathSync,
            (HOP_TMU, false, _) => Class::Tmu,
            (2 | 4..=7, false, _) => Class::Dropped,
            (h, false, _) if h >= HOP_FIRST_TUNNEL => Class::Tunneled,
            _ => Class::Undefined,
        }
    }
}

/// Why a DW stream is not a packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TlpErr {
    Short,
    /// Uncorrectable header error.
    Hec,
}

/// Split a DW stream into packets (each `(DWs, parsed or error)`); stops at the first header that is not correctable or at a truncated packet.
pub fn split(d: &[u32]) -> Vec<Result<Tlp, TlpErr>> {
    let mut out = vec![];
    let mut i = 0;
    while i < d.len() {
        let h = match codec::fix_hec(d[i]) {
            Fix::Clean(h) | Fix::Corrected(h, _) => h,
            Fix::Bad => {
                out.push(Err(TlpErr::Hec));
                break;
            }
        };
        let n = 1 + Tlp::payload_bytes_of(h) / 4;
        match Tlp::from_dws(&d[i..]) {
            Ok((t, _)) => out.push(Ok(t)),
            Err(e) => {
                out.push(Err(e));
                break;
            }
        }
        i += n;
    }
    out
}

// ---- Credit Grant (5.1.3.3.2) -----------------------------------------------------------------------------------------

/// A Credit Grant Record (Table 5-6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GrantRec {
    /// `L` flag: the record is for the Shared Buffer.
    pub shared: bool,
    pub hop: u8,
    pub credits: u8,
    pub rsvd: u8,
}

impl GrantRec {
    pub fn path(hop: u8, credits: u8) -> GrantRec {
        GrantRec { shared: false, hop, credits, rsvd: 0 }
    }

    pub fn shared(credits: u8) -> GrantRec {
        GrantRec { shared: true, hop: 0, credits, rsvd: 0 }
    }

    /// The DW with its ECC.
    pub fn dw(&self) -> u32 {
        codec::with_ecc(((self.shared as u32) << 31) | ((self.rsvd as u32) << 23) | ((self.hop as u32 & 0x7f) << 16) | ((self.credits as u32) << 8))
    }

    /// Decode a record DW after ECC verification; the bool says whether a single-bit error was corrected.
    pub fn from_dw(w: u32) -> Option<(GrantRec, bool)> {
        let (w, c) = match codec::fix_ecc(w) {
            Fix::Clean(w) => (w, false),
            Fix::Corrected(w, _) => (w, true),
            Fix::Bad => return None,
        };
        Some((GrantRec { shared: w >> 31 == 1, hop: ((w >> 16) & 0x7f) as u8, credits: ((w >> 8) & 0xff) as u8, rsvd: ((w >> 23) & 0xff) as u8 & 0x7f }, c))
    }
}

/// A Credit Grant Packet with up to 64 records (Table 5-5): 64 records give Length 00h.
pub fn credit_grant(recs: &[GrantRec]) -> Tlp {
    assert!(!recs.is_empty() && recs.len() <= 64);
    let mut p = vec![];
    for r in recs {
        p.extend_from_slice(&r.dw().to_le_bytes());
    }
    Tlp::new(1, false, HOP_CREDIT, p)
}

/// The records of a Credit Grant payload: `None` for a record whose ECC is not correctable.
pub fn grant_records(p: &Tlp) -> Vec<Option<(GrantRec, bool)>> {
    p.payload.chunks_exact(4).map(|c| GrantRec::from_dw(u32::from_le_bytes([c[0], c[1], c[2], c[3]]))).collect()
}

/// Path Credit Sync Packet (Tables 5-7, 5-8): HopID of the target Path, SuppID 1, PDF 0, payload ECC + PCC.
pub fn path_credit_sync(hop: u8, pcc: u8) -> Tlp {
    let w = codec::with_ecc((pcc as u32) << 8);
    Tlp::new(0, true, hop, w.to_le_bytes().to_vec())
}

/// Shared Buffers Credit Sync Packet (Tables 5-9, 5-10): HopID 1, SuppID 0, PDF 2.
pub fn shared_credit_sync(scc: u8) -> Tlp {
    let w = codec::with_ecc((scc as u32) << 8);
    Tlp::new(2, false, HOP_CREDIT, w.to_le_bytes().to_vec())
}

/// The credit count of a Credit Sync payload (ECC corrected), `None` when uncorrectable, plus the reserved bits 31:16.
pub fn sync_count(p: &Tlp) -> Option<(u8, u16, bool)> {
    if p.payload.len() != 4 {
        return None;
    }
    let w = u32::from_le_bytes([p.payload[0], p.payload[1], p.payload[2], p.payload[3]]);
    match codec::fix_ecc(w) {
        Fix::Clean(w) => Some((((w >> 8) & 0xff) as u8, (w >> 16) as u16, false)),
        Fix::Corrected(w, _) => Some((((w >> 8) & 0xff) as u8, (w >> 16) as u16, true)),
        Fix::Bad => None,
    }
}

/// PM Packet (Tables 5-3, 5-4): PDF Eh, 1 DW, `clx` = CLx State (0: none, 1: CL1, 3: CL1 and CL2).
pub fn pm_packet(hop: u8, clx: u8) -> Tlp {
    Tlp::new(0xe, false, hop, (clx as u32 & 3).to_le_bytes().to_vec())
}

/// `a - b` modulo 256 as the credit window of 5.3.2.2.2: the number of credits available is `limit - consumed` when it is in 1..=127.
pub fn credit_window_open(limit: u8, consumed: u8) -> bool {
    let d = limit.wrapping_sub(consumed);
    d != 0 && d < 128
}
