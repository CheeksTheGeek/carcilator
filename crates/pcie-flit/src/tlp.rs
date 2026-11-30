// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Flit Mode TLP encode / decode: PCIe 6.0 section 2.2.1.2 (grammar, DW0 = Figure 2-6), 2.2.7.2 (request bases, Figures
//! 2-39..2-42), 2.2.8 (message base, Figure 2-44), 2.2.9.2 (completion base, Figure 2-76), 2.2.10.3 (Flit Mode Local TLP
//! Prefix, Figure 2-77), 2.7.1 (ECRC).
//!
//! Wire order is byte 0 first; a TLP is `prefixes* | DW0 | rest of Header Base | OHC (A,B,C,E order) | payload | trailer |
//! suffixes*`. The length is always recoverable from DW0 alone ([`crate::typetab::tlp_len_dw`]), which is what the flit
//! deframer relies on (4.2.3.4.1).

use crate::ohc::{OhcA, OhcB, OhcC, OhcE};
use crate::typetab::{BaseKind, a_kind, base_kind, ohc_dw, trailer_dw, ty, type_info};

/// Errors from [`FmTlp::encode`] / [`FmTlp::decode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TlpError {
    /// Fewer bytes than the header announces (`need` DW from the start of the TLP).
    Truncated {
        /// DW needed.
        need: usize,
        /// DW available.
        have: usize,
    },
    /// The typed Header Base does not have the size Table 2-5 gives the Type.
    HeaderSize {
        /// Type[7:0].
        typ: u8,
        /// Size in DW the table requires.
        want: usize,
        /// Size in DW supplied.
        got: usize,
    },
    /// Payload is not a multiple of 4 bytes, or its DW count differs from Length for a Type with data.
    PayloadLength,
    /// Trailer byte count differs from TS[2:0].
    TrailerSize,
    /// OHC DW count differs from OHC[4:0] (e.g. OHC-E with 3 DW).
    OhcShape,
    /// Prefix with no following TLP (grammar).
    PrefixWithoutHeader,
    /// Length value out of range (0 or above 1024 DW).
    Length,
}

/// A Local TLP Prefix (1 DW, Type 136..=143). Only the Flit Mode prefix and the vendor-defined prefixes have a defined layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalPrefix {
    /// Flit Mode Local TLP Prefix (Type 141): byte 1 bit 7 = TLP Uses Dedicated Credits (Figure 2-77, 2.2.10.3).
    FlitMode {
        /// TLP Uses Dedicated Credits.
        dedicated: bool,
    },
    /// Vendor Defined Local prefix 0 or 1 (Type 142 / 143): bytes 1..3 vendor defined.
    Vendor {
        /// 0 = VendPrefixL0, 1 = VendPrefixL1.
        which: u8,
        /// Vendor bytes.
        bytes: [u8; 3],
    },
    /// Reserved Local prefix (Type 136..=140): terminated at the Flit Mode ingress port.
    Other {
        /// Type[7:0].
        typ: u8,
        /// Bytes 1..3.
        bytes: [u8; 3],
    },
}

impl LocalPrefix {
    /// Encode one DW.
    pub fn to_bytes(&self) -> [u8; 4] {
        match *self {
            LocalPrefix::FlitMode { dedicated } => [ty::FLIT_PREFIX, (dedicated as u8) << 7, 0, 0],
            LocalPrefix::Vendor { which, bytes } => [ty::VEND_PREFIX_L0 + (which & 1), bytes[0], bytes[1], bytes[2]],
            LocalPrefix::Other { typ, bytes } => [typ, bytes[0], bytes[1], bytes[2]],
        }
    }
    /// Decode one DW whose Type byte is 136..=143.
    pub fn from_bytes(b: [u8; 4]) -> LocalPrefix {
        match b[0] {
            ty::FLIT_PREFIX => LocalPrefix::FlitMode { dedicated: b[1] >> 7 != 0 },
            ty::VEND_PREFIX_L0 | ty::VEND_PREFIX_L1 => LocalPrefix::Vendor { which: b[0] & 1, bytes: [b[1], b[2], b[3]] },
            t => LocalPrefix::Other { typ: t, bytes: [b[1], b[2], b[3]] },
        }
    }
}

/// True if Type[7:0] is a 1 DW Local TLP Prefix (136..=143).
pub fn is_prefix_type(t: u8) -> bool {
    (136..=143).contains(&t)
}

/// True if Type[7:0] is a (reserved) Local Suffix (128..=135, Table 2-5, "Error if follows NOP").
pub fn is_suffix_type(t: u8) -> bool {
    (128..=135).contains(&t)
}

/// The typed Header Base after DW0. Request, Message and Completion formats follow Figures 2-39..2-44 and 2-76.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Base {
    /// NOP: no bytes beyond DW0.
    Nop,
    /// Memory-class request (Mem32 Figure 2-40 / Mem64 Figure 2-39): MRd, MRdLk, MWr, AtomicOps, DMWr.
    Mem {
        /// Requester ID.
        rid: u16,
        /// EP (poisoned data).
        ep: bool,
        /// Tag[13:0].
        tag: u16,
        /// Address in bytes; bits 1:0 are not on the wire (Address[63:2]).
        addr: u64,
        /// AT[1:0].
        at: u8,
        /// 64-bit address format (4 DW) rather than 32-bit (3 DW).
        wide: bool,
    },
    /// I/O request (Figure 2-41).
    Io {
        /// Requester ID.
        rid: u16,
        /// EP.
        ep: bool,
        /// Tag[13:0].
        tag: u16,
        /// Address[31:2] << 2.
        addr: u32,
    },
    /// Configuration request (Figure 2-42).
    Cfg {
        /// Requester ID.
        rid: u16,
        /// EP.
        ep: bool,
        /// Tag[13:0].
        tag: u16,
        /// Destination BDF / BF (ARI).
        dest: u16,
        /// Register Number (10 bits: Extended Register Number[3:0] then Register Number[5:0]).
        reg: u16,
    },
    /// Message (Figure 2-44); bytes 8..15 are Reserved unless the message defines them.
    Msg {
        /// Requester ID.
        rid: u16,
        /// EP (messages with data only).
        ep: bool,
        /// Message Code.
        code: u8,
        /// Bytes 8..11.
        dw2: u32,
        /// Bytes 12..15.
        dw3: u32,
    },
    /// Completion (Figure 2-76).
    Cpl {
        /// Completer ID.
        cid: u16,
        /// EP.
        ep: bool,
        /// Lower Address[6:2] (LA[6] in DW1 bit 14, LA[5:2] in DW2 bits 15:12); LA[1:0] live in OHC-A5.
        la_hi: u8,
        /// Tag[13:0].
        tag: u16,
        /// Destination BDF / BF (ARI).
        dest: u16,
        /// Byte Count[11:0].
        byte_count: u16,
    },
    /// Reserved / prefix / suffix Types: the bytes after DW0, as received.
    Raw(Vec<u8>),
}

impl Base {
    fn dw1(rid: u16, ep: bool, mid: u8, lo: u8) -> [u8; 4] {
        [(rid >> 8) as u8, rid as u8, (ep as u8) << 7 | mid, lo]
    }

    /// Encode the bytes after DW0.
    pub fn to_bytes(&self) -> Vec<u8> {
        match self {
            Base::Nop => vec![],
            Base::Mem { rid, ep, tag, addr, at, wide } => {
                let mut v = Self::dw1(*rid, *ep, ((tag >> 8) & 0x3f) as u8, *tag as u8).to_vec();
                if *wide {
                    v.extend_from_slice(&((addr >> 32) as u32).to_be_bytes());
                }
                v.extend_from_slice(&(((*addr as u32) & !3) | (*at as u32 & 3)).to_be_bytes());
                v
            }
            Base::Io { rid, ep, tag, addr } => {
                let mut v = Self::dw1(*rid, *ep, ((tag >> 8) & 0x3f) as u8, *tag as u8).to_vec();
                v.extend_from_slice(&(addr & !3).to_be_bytes());
                v
            }
            Base::Cfg { rid, ep, tag, dest, reg } => {
                let mut v = Self::dw1(*rid, *ep, ((tag >> 8) & 0x3f) as u8, *tag as u8).to_vec();
                v.extend_from_slice(&[(dest >> 8) as u8, *dest as u8, ((reg >> 6) & 0xf) as u8, ((reg & 0x3f) << 2) as u8]);
                v
            }
            Base::Msg { rid, ep, code, dw2, dw3 } => {
                let mut v = Self::dw1(*rid, *ep, 0, *code).to_vec();
                v.extend_from_slice(&dw2.to_be_bytes());
                v.extend_from_slice(&dw3.to_be_bytes());
                v
            }
            Base::Cpl { cid, ep, la_hi, tag, dest, byte_count } => {
                let la6 = (la_hi >> 4) & 1;
                let mut v = Self::dw1(*cid, *ep, la6 << 6 | ((tag >> 8) & 0x3f) as u8, *tag as u8).to_vec();
                v.extend_from_slice(&[(dest >> 8) as u8, *dest as u8, (la_hi & 0xf) << 4 | ((byte_count >> 8) & 0xf) as u8, *byte_count as u8]);
                v
            }
            Base::Raw(b) => b.clone(),
        }
    }

    /// Decode the bytes after DW0 for Type `typ`; `b.len()` must be `4 * (hdr_dw - 1)`.
    pub fn from_bytes(typ: u8, b: &[u8]) -> Base {
        let rid = || (b[0] as u16) << 8 | b[1] as u16;
        let ep = || b[2] >> 7 != 0;
        let tag = || ((b[2] & 0x3f) as u16) << 8 | b[3] as u16;
        let be32 = |o: usize| u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
        match base_kind(typ) {
            BaseKind::Nop => Base::Nop,
            BaseKind::Mem32 => Base::Mem { rid: rid(), ep: ep(), tag: tag(), addr: (be32(4) & !3) as u64, at: (be32(4) & 3) as u8, wide: false },
            BaseKind::Mem64 => {
                Base::Mem { rid: rid(), ep: ep(), tag: tag(), addr: (be32(4) as u64) << 32 | (be32(8) & !3) as u64, at: (be32(8) & 3) as u8, wide: true }
            }
            BaseKind::Io => Base::Io { rid: rid(), ep: ep(), tag: tag(), addr: be32(4) & !3 },
            BaseKind::Cfg => {
                Base::Cfg { rid: rid(), ep: ep(), tag: tag(), dest: (b[4] as u16) << 8 | b[5] as u16, reg: ((b[6] & 0xf) as u16) << 6 | (b[7] >> 2) as u16 }
            }
            BaseKind::Msg => Base::Msg { rid: rid(), ep: ep(), code: b[3], dw2: be32(4), dw3: be32(8) },
            BaseKind::Cpl => Base::Cpl {
                cid: rid(),
                ep: ep(),
                la_hi: (b[2] >> 6 & 1) << 4 | b[6] >> 4,
                tag: tag(),
                dest: (b[4] as u16) << 8 | b[5] as u16,
                byte_count: ((b[6] & 0xf) as u16) << 8 | b[7] as u16,
            },
            BaseKind::Raw => Base::Raw(b.to_vec()),
        }
    }

    /// The EP bit, if the base has one.
    pub fn ep(&self) -> Option<bool> {
        match self {
            Base::Mem { ep, .. } | Base::Io { ep, .. } | Base::Cfg { ep, .. } | Base::Msg { ep, .. } | Base::Cpl { ep, .. } => Some(*ep),
            _ => None,
        }
    }
}

/// A Flit Mode TLP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FmTlp {
    /// Local prefixes (Flit Mode prefix, vendor), in wire order.
    pub prefixes: Vec<LocalPrefix>,
    /// Type[7:0].
    pub typ: u8,
    /// Traffic Class.
    pub tc: u8,
    /// Attr[2:0] (contiguous in Flit Mode).
    pub attr: u8,
    /// The 10-bit Length field as on the wire (0 means 1024 DW, Table 2-4).
    pub len_field: u16,
    /// Header Base after DW0.
    pub base: Base,
    /// OHC-A.
    pub ohc_a: Option<OhcA>,
    /// OHC-B.
    pub ohc_b: Option<OhcB>,
    /// OHC-C.
    pub ohc_c: Option<OhcC>,
    /// OHC-E entries: 0, 1, 2 or 4 DW.
    pub ohc_e: Vec<OhcE>,
    /// Data payload (multiple of 4 bytes).
    pub payload: Vec<u8>,
    /// TS[2:0].
    pub ts: u8,
    /// Trailer bytes (`4 * trailer_dw(ts)`).
    pub trailer: Vec<u8>,
    /// 1 DW suffixes.
    pub suffixes: Vec<[u8; 4]>,
}

/// Length field value for a DW count (1..=1024; 1024 -> 0).
pub fn len_field_of_dw(dw: usize) -> u16 {
    (dw & 0x3ff) as u16
}

impl FmTlp {
    /// A 1 DW NOP TLP.
    pub fn nop() -> FmTlp {
        FmTlp {
            prefixes: vec![],
            typ: ty::NOP,
            tc: 0,
            attr: 0,
            len_field: 0,
            base: Base::Nop,
            ohc_a: None,
            ohc_b: None,
            ohc_c: None,
            ohc_e: vec![],
            payload: vec![],
            ts: 0,
            trailer: vec![],
            suffixes: vec![],
        }
    }

    /// A TLP of Type `typ` with the given base, everything else empty/zero.
    pub fn new(typ: u8, base: Base) -> FmTlp {
        FmTlp { typ, base, ..FmTlp::nop() }
    }

    /// Length in DW (Table 2-4: field 0 = 1024).
    pub fn length_dw(&self) -> usize {
        if self.len_field == 0 { 1024 } else { self.len_field as usize }
    }

    /// OHC[4:0] as encoded in DW0.
    pub fn ohc_field(&self) -> u8 {
        let e = match self.ohc_e.len() {
            0 => 0,
            1 => 1,
            2 => 2,
            _ => 3,
        };
        self.ohc_a.is_some() as u8 | (self.ohc_b.is_some() as u8) << 1 | (self.ohc_c.is_some() as u8) << 2 | e << 3
    }

    /// The first DW (without prefixes).
    pub fn dw0(&self) -> [u8; 4] {
        if self.typ == ty::NOP {
            return [0; 4];
        }
        [
            self.typ,
            (self.tc & 7) << 5 | self.ohc_field(),
            (self.ts & 7) << 5 | (self.attr & 7) << 2 | (self.len_field >> 8) as u8 & 3,
            self.len_field as u8,
        ]
    }

    /// True if this TLP uses dedicated credits (Flit Mode Local TLP Prefix with the bit Set).
    pub fn uses_dedicated_credits(&self) -> bool {
        self.prefixes.iter().any(|p| matches!(p, LocalPrefix::FlitMode { dedicated: true }))
    }

    /// Encode to wire bytes.
    pub fn encode(&self) -> Result<Vec<u8>, TlpError> {
        let info = type_info(self.typ);
        let mut out = Vec::new();
        for p in &self.prefixes {
            out.extend_from_slice(&p.to_bytes());
        }
        out.extend_from_slice(&self.dw0());
        if self.typ == ty::NOP {
            return Ok(out);
        }
        let hb = self.base.to_bytes();
        if hb.len() != 4 * (info.hdr_dw as usize - 1) {
            return Err(TlpError::HeaderSize { typ: self.typ, want: info.hdr_dw as usize - 1, got: hb.len() / 4 });
        }
        out.extend_from_slice(&hb);
        if let Some(a) = &self.ohc_a {
            out.extend_from_slice(&a.to_bytes());
        }
        if let Some(b) = &self.ohc_b {
            out.extend_from_slice(&b.to_bytes());
        }
        if let Some(c) = &self.ohc_c {
            out.extend_from_slice(&c.to_bytes());
        }
        if ![0, 1, 2, 4].contains(&self.ohc_e.len()) {
            return Err(TlpError::OhcShape);
        }
        for e in &self.ohc_e {
            out.extend_from_slice(&e.to_bytes());
        }
        if !self.payload.len().is_multiple_of(4) {
            return Err(TlpError::PayloadLength);
        }
        if info.data && self.payload.len() / 4 != self.length_dw() {
            return Err(TlpError::PayloadLength);
        }
        if !info.data && !self.payload.is_empty() {
            return Err(TlpError::PayloadLength);
        }
        out.extend_from_slice(&self.payload);
        if self.trailer.len() != 4 * trailer_dw(self.ts) {
            return Err(TlpError::TrailerSize);
        }
        out.extend_from_slice(&self.trailer);
        for s in &self.suffixes {
            out.extend_from_slice(s);
        }
        Ok(out)
    }

    /// Decode one TLP (with its prefixes and suffixes) from the start of `b`; returns the TLP and the bytes consumed.
    pub fn decode(b: &[u8]) -> Result<(FmTlp, usize), TlpError> {
        let dw = |i: usize| -> Option<[u8; 4]> { b.get(4 * i..4 * i + 4).map(|s| [s[0], s[1], s[2], s[3]]) };
        let mut i = 0;
        let mut prefixes = Vec::new();
        loop {
            let Some(w) = dw(i) else { return Err(if prefixes.is_empty() { TlpError::Truncated { need: 1, have: 0 } } else { TlpError::PrefixWithoutHeader }) };
            if is_prefix_type(w[0]) {
                prefixes.push(LocalPrefix::from_bytes(w));
                i += 1;
            } else {
                break;
            }
        }
        let w0 = dw(i).ok_or(TlpError::PrefixWithoutHeader)?;
        let total = crate::typetab::tlp_len_dw(w0);
        let have = b.len() / 4 - i;
        if have < total {
            return Err(TlpError::Truncated { need: total, have });
        }
        let typ = w0[0];
        let mut t = FmTlp::nop();
        t.prefixes = prefixes;
        t.typ = typ;
        if typ == ty::NOP {
            return Ok((t, 4 * (i + 1)));
        }
        let info = type_info(typ);
        let ohc = w0[1] & 0x1f;
        t.tc = w0[1] >> 5;
        t.ts = w0[2] >> 5;
        t.attr = w0[2] >> 2 & 7;
        t.len_field = ((w0[2] & 3) as u16) << 8 | w0[3] as u16;
        let mut p = 4 * (i + 1);
        let hbytes = 4 * (info.hdr_dw as usize - 1);
        t.base = Base::from_bytes(typ, &b[p..p + hbytes]);
        p += hbytes;
        let take = |p: &mut usize| -> [u8; 4] {
            let w = [b[*p], b[*p + 1], b[*p + 2], b[*p + 3]];
            *p += 4;
            w
        };
        if ohc & 1 != 0 {
            t.ohc_a = Some(OhcA::from_bytes(a_kind(typ), take(&mut p)));
        }
        if ohc & 2 != 0 {
            t.ohc_b = Some(OhcB::from_bytes(take(&mut p)));
        }
        if ohc & 4 != 0 {
            t.ohc_c = Some(OhcC::from_bytes(take(&mut p)));
        }
        let ne = ohc_dw(ohc) - (ohc & 7).count_ones() as usize;
        for _ in 0..ne {
            t.ohc_e.push(OhcE::from_bytes(take(&mut p)));
        }
        if info.data {
            let n = 4 * t.length_dw();
            t.payload = b[p..p + n].to_vec();
            p += n;
        }
        let tb = 4 * trailer_dw(t.ts);
        t.trailer = b[p..p + tb].to_vec();
        p += tb;
        while let Some(w) = b.get(p..p + 4) {
            if is_suffix_type(w[0]) {
                t.suffixes.push([w[0], w[1], w[2], w[3]]);
                p += 4;
            } else {
                break;
            }
        }
        Ok((t, p))
    }

    /// ECRC over the TLP (section 2.7.1): header base, OHC and payload; not the local prefixes, not the trailer; Type bit 0 and EP
    /// are Variant and treated as Set. Returns the 4 trailer bytes. Not defined for NOP.
    pub fn ecrc(&self) -> [u8; 4] {
        let mut bytes = Vec::new();
        let mut dw0 = self.dw0();
        dw0[0] |= 1;
        bytes.extend_from_slice(&dw0);
        let mut hb = self.base.to_bytes();
        if self.base.ep().is_some() && hb.len() >= 4 {
            hb[2] |= 0x80;
        }
        bytes.extend_from_slice(&hb);
        if let Some(a) = &self.ohc_a {
            bytes.extend_from_slice(&a.to_bytes());
        }
        if let Some(b) = &self.ohc_b {
            bytes.extend_from_slice(&b.to_bytes());
        }
        if let Some(c) = &self.ohc_c {
            bytes.extend_from_slice(&c.to_bytes());
        }
        for e in &self.ohc_e {
            bytes.extend_from_slice(&e.to_bytes());
        }
        bytes.extend_from_slice(&self.payload);
        ecrc_of(&bytes)
    }

    /// Set TS = 001b and append the ECRC trailer.
    pub fn with_ecrc(mut self) -> FmTlp {
        self.ts = 1;
        self.trailer = vec![0; 4];
        self.trailer = self.ecrc().to_vec();
        self
    }

    /// True if TS = 001b and the trailer holds the correct ECRC.
    pub fn ecrc_ok(&self) -> bool {
        self.ts == 1 && self.trailer.as_slice() == self.ecrc()
    }

    /// Total encoded size in DW (prefixes + header + OHC + payload + trailer + suffixes).
    pub fn dw_len(&self) -> usize {
        self.encode().map(|v| v.len() / 4).unwrap_or(0)
    }

    // ---- builders -------------------------------------------------------------------------------------------------

    /// Memory Read (32- or 64-bit by `addr`) of `dw` DW. Byte enables go in OHC-A1 only when not both 1111b (2.2.5.2).
    pub fn mem_read(rid: u16, tag: u16, addr: u64, dw: usize, first_be: u8, last_be: u8) -> FmTlp {
        let wide = addr > u32::MAX as u64;
        let mut t = FmTlp::new(if wide { ty::MRD64 } else { ty::MRD32 }, Base::Mem { rid, ep: false, tag, addr, at: 0, wide });
        t.len_field = len_field_of_dw(dw);
        t.set_mem_be(first_be, last_be, dw);
        t
    }

    /// Memory Write of `data` (DW multiple).
    pub fn mem_write(rid: u16, tag: u16, addr: u64, data: &[u8], first_be: u8, last_be: u8) -> FmTlp {
        let wide = addr > u32::MAX as u64;
        let mut t = FmTlp::new(if wide { ty::MWR64 } else { ty::MWR32 }, Base::Mem { rid, ep: false, tag, addr, at: 0, wide });
        t.len_field = len_field_of_dw(data.len() / 4);
        t.payload = data.to_vec();
        t.set_mem_be(first_be, last_be, data.len() / 4);
        t
    }

    fn set_mem_be(&mut self, first_be: u8, last_be: u8, dw: usize) {
        // 2.2.5.2: absent OHC-A1 means 1st DW BE = 1111b and (Length >= 2 DW) Last DW BE = 1111b.
        let default_last = if dw >= 2 { 0xf } else { 0 };
        if first_be != 0xf || last_be != default_last {
            self.ohc_a = Some(OhcA::A1(crate::ohc::OhcA1 { first_be, last_be, ..Default::default() }));
        }
    }

    /// I/O Read / Write of one DW (OHC-A2 is required, 2.2.5.2).
    pub fn io_request(rid: u16, tag: u16, addr: u32, write: Option<u32>, first_be: u8) -> FmTlp {
        let mut t = FmTlp::new(if write.is_some() { ty::IOWR } else { ty::IORD }, Base::Io { rid, ep: false, tag, addr });
        t.len_field = 1;
        t.ohc_a = Some(OhcA::A2(crate::ohc::OhcA2 { last_be: 0, first_be }));
        if let Some(w) = write {
            t.payload = w.to_be_bytes().to_vec();
        }
        t
    }

    /// Configuration Read / Write (type 0 or 1) of one DW (OHC-A3 is required, 2.2.5.2; Length is 1, TC is 0).
    #[allow(clippy::too_many_arguments)]
    pub fn cfg_request(rid: u16, tag: u16, dest: u16, reg: u16, type1: bool, write: Option<u32>, first_be: u8, dest_seg: Option<u8>) -> FmTlp {
        let typ = match (type1, write.is_some()) {
            (false, false) => ty::CFGRD0,
            (true, false) => ty::CFGRD1,
            (false, true) => ty::CFGWR0,
            (true, true) => ty::CFGWR1,
        };
        let mut t = FmTlp::new(typ, Base::Cfg { rid, ep: false, tag, dest, reg });
        t.len_field = 1;
        t.ohc_a = Some(OhcA::A3(crate::ohc::OhcA3 { dest_seg: dest_seg.unwrap_or(0), dsv: dest_seg.is_some(), last_be: 0, first_be }));
        if let Some(w) = write {
            t.payload = w.to_be_bytes().to_vec();
        }
        t
    }

    /// A message with routing `r` (0..=5, Table 2-20) and optional data.
    pub fn message(rid: u16, code: u8, r: u8, data: &[u8], dw2: u32, dw3: u32) -> FmTlp {
        let typ = if data.is_empty() { ty::MSG_BASE + r } else { ty::MSGD_BASE + r };
        let mut t = FmTlp::new(typ, Base::Msg { rid, ep: false, code, dw2, dw3 });
        if !data.is_empty() {
            t.len_field = len_field_of_dw(data.len() / 4);
            t.payload = data.to_vec();
        }
        t
    }

    /// Completion with or without data. OHC-A5 is attached when required (unsuccessful status or LA[1:0] != 0, 2.2.9.2).
    pub fn completion(cid: u16, dest: u16, tag: u16, status: u8, lower_addr: u8, byte_count: u16, data: &[u8]) -> FmTlp {
        let typ = if data.is_empty() { ty::CPL } else { ty::CPLD };
        let mut t = FmTlp::new(typ, Base::Cpl { cid, ep: false, la_hi: (lower_addr >> 2) & 0x1f, tag, dest, byte_count });
        if !data.is_empty() {
            t.len_field = len_field_of_dw(data.len() / 4);
            t.payload = data.to_vec();
        }
        if status != 0 || lower_addr & 3 != 0 {
            t.ohc_a = Some(OhcA::A5(crate::ohc::OhcA5 { la: lower_addr & 3, status, ..Default::default() }));
        }
        t
    }
}

/// The 32-bit CRC of 2.7.1 over `bytes`, complemented and bit-mapped into the Trailer (Table 2-51). The register shifts LSB first
/// with polynomial 04C11DB7h from FFFFFFFFh; wire byte `k` = bit-reverse(byte `k` of the register, MSB byte first) XOR FFh, the
/// mapping pcieVhost's `CalcEcrc` uses for the same table.
pub fn ecrc_of(bytes: &[u8]) -> [u8; 4] {
    let mut crc: u32 = 0xffff_ffff;
    for &b in bytes {
        for i in 0..8 {
            let fb = (crc >> 31 & 1) ^ (b as u32 >> i & 1);
            crc = (crc << 1) ^ if fb != 0 { 0x04c1_1db7 } else { 0 };
        }
    }
    let mut out = [0u8; 4];
    for (k, o) in out.iter_mut().enumerate() {
        *o = ((crc >> (24 - 8 * k)) as u8).reverse_bits() ^ 0xff;
    }
    out
}
