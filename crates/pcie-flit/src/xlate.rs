// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Non-Flit Mode <-> Flit Mode TLP translation (PCIe 6.0 Table 2-5 "Translation Rule" column, section 2.2.1.2 pp.122-130,
//! 2.2.11 prefix replacement, 2.2.9.2 completions). A Switch between an NFM and an FM Link translates; a TLP that cannot be
//! translated yields a TLP Translation Egress Blocked error (p.123), here [`XlateError`].
//!
//! Covered: Memory (MRd, MRdLk, MWr, FetchAdd, Swap, CAS, DMWr), I/O, Configuration, Message (all routings, with and without
//! data), Completion (Cpl, CplD, locked forms), vendor-defined local prefixes (kept), End-End prefixes E[3:0] = 0011b..1111b
//! <-> OHC-E (2.2.11). NOT covered (returned as [`XlateError::Unsupported`]): TPH / PASID / IDE prefixes <-> OHC-B / A1 / C
//! (their field maps live in sections 6.17, 6.20, 6.33, which this crate does not model), the MR-IOV prefix, and the NFM
//! Fmt/Type encodings outside the table above. See README KNOWN_GAPS.

use crate::ohc::{OhcA, OhcA1, OhcA2, OhcA3, OhcA5, OhcE};
use crate::tlp::{Base, FmTlp, LocalPrefix};
use crate::typetab::ty;

/// Translation failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum XlateError {
    /// TLP Translation Egress Blocked: the TLP has no counterpart in the other mode (reserved Type, BCM set, 14-bit Tag in an
    /// NFM egress, Flit Mode Local Prefix applied to an NFM TLP, ...). The string says which.
    Blocked(&'static str),
    /// Not modelled by this crate (see module docs).
    Unsupported(&'static str),
    /// The NFM bytes are too short or malformed.
    Malformed(&'static str),
}

fn nfm_type_to_fm(fmt: u8, ty5: u8) -> Option<u8> {
    let wide = fmt & 1 != 0; // Fmt[0] = 4DW header
    let data = fmt & 2 != 0;
    Some(match (ty5, data) {
        (0b00000, false) => if wide { ty::MRD64 } else { ty::MRD32 },
        (0b00001, false) => if wide { ty::MRDLK64 } else { ty::MRDLK32 },
        (0b00000, true) => if wide { ty::MWR64 } else { ty::MWR32 },
        (0b00010, false) => ty::IORD,
        (0b00010, true) => ty::IOWR,
        (0b00100, false) => ty::CFGRD0,
        (0b00100, true) => ty::CFGWR0,
        (0b00101, false) => ty::CFGRD1,
        (0b00101, true) => ty::CFGWR1,
        (0b01010, false) => ty::CPL,
        (0b01010, true) => ty::CPLD,
        (0b01011, false) => ty::CPLLK,
        (0b01011, true) => ty::CPLDLK,
        (0b01100, true) => if wide { ty::FETCHADD64 } else { ty::FETCHADD32 },
        (0b01101, true) => if wide { ty::SWAP64 } else { ty::SWAP32 },
        (0b01110, true) => if wide { ty::CAS64 } else { ty::CAS32 },
        (0b11011, true) => if wide { ty::DMWR64 } else { ty::DMWR32 },
        (t, d) if t & 0x18 == 0x10 && t & 7 <= 5 => (if d { ty::MSGD_BASE } else { ty::MSG_BASE }) + (t & 7),
        _ => return None,
    })
}

/// (Fmt, Type[4:0]) of the NFM header for an FM Type, if it has a 1:1 or type-changing counterpart.
fn fm_type_to_nfm(t: u8) -> Option<(u8, u8)> {
    Some(match t {
        ty::MRD32 => (0b000, 0b00000),
        ty::MRD64 => (0b001, 0b00000),
        ty::MRDLK32 => (0b000, 0b00001),
        ty::MRDLK64 => (0b001, 0b00001),
        ty::MWR32 => (0b010, 0b00000),
        ty::MWR64 => (0b011, 0b00000),
        ty::IORD => (0b000, 0b00010),
        ty::IOWR => (0b010, 0b00010),
        ty::CFGRD0 => (0b000, 0b00100),
        ty::CFGWR0 => (0b010, 0b00100),
        ty::CFGRD1 => (0b000, 0b00101),
        ty::CFGWR1 => (0b010, 0b00101),
        ty::CPL => (0b000, 0b01010),
        ty::CPLD => (0b010, 0b01010),
        ty::CPLLK => (0b000, 0b01011),
        ty::CPLDLK => (0b010, 0b01011),
        ty::FETCHADD32 => (0b010, 0b01100),
        ty::FETCHADD64 => (0b011, 0b01100),
        ty::SWAP32 => (0b010, 0b01101),
        ty::SWAP64 => (0b011, 0b01101),
        ty::CAS32 => (0b010, 0b01110),
        ty::CAS64 => (0b011, 0b01110),
        ty::DMWR32 => (0b010, 0b11011),
        ty::DMWR64 => (0b011, 0b11011),
        48..=53 => (0b001, 0b10000 | (t - 48)),
        112..=117 => (0b011, 0b10000 | (t - 112)),
        _ => return None,
    })
}

impl FmTlp {
    /// Translate a Non-Flit Mode TLP (prefixes, header, data, optional TLP Digest) to Flit Mode. The ECRC, if the NFM TLP had a
    /// digest, is recomputed over the Flit Mode TLP (2.7.1: the translating Switch applies ECRC to the translated TLP).
    pub fn from_nfm(b: &[u8]) -> Result<FmTlp, XlateError> {
        let mut p = 0;
        let mut prefixes = Vec::new();
        let mut ee: Vec<OhcE> = Vec::new();
        while b.get(p).is_some_and(|x| x >> 5 == 0b100) {
            let w = b.get(p..p + 4).ok_or(XlateError::Malformed("short prefix"))?;
            if w[0] & 0x10 == 0 {
                match w[0] & 0xf {
                    0b1101 => return Err(XlateError::Blocked("Flit Mode Local Prefix on an NFM TLP is Malformed (2.2.10.3)")),
                    l @ (0b1110 | 0b1111) => prefixes.push(LocalPrefix::Vendor { which: l & 1, bytes: [w[1], w[2], w[3]] }),
                    _ => return Err(XlateError::Unsupported("local prefix type (MR-IOV or Reserved)")),
                }
            } else {
                let e = w[0] & 0xf;
                if e <= 2 {
                    return Err(XlateError::Unsupported("TPH / PASID / IDE End-End prefix to OHC-B / A / C"));
                }
                ee.push(OhcE { present: true, e, bytes: [w[1], w[2], w[3]], reserved_code: false });
            }
            p += 4;
        }
        if p > 0 && b.get(p).is_none() {
            return Err(XlateError::Malformed("prefix without a header (Malformed TLP, 2.2.10.1)"));
        }
        if ee.len() > 4 {
            return Err(XlateError::Malformed("more than 4 End-End prefixes"));
        }
        let h = b.get(p..).filter(|h| h.len() >= 12).ok_or(XlateError::Malformed("short header"))?;
        let fmt = h[0] >> 5;
        let t5 = h[0] & 0x1f;
        let typ = nfm_type_to_fm(fmt, t5).ok_or(XlateError::Blocked("NFM Fmt/Type has no Flit Mode encoding"))?;
        let wide = fmt & 1 != 0;
        let hdr_len = if wide { 16 } else { 12 };
        if h.len() < hdr_len {
            return Err(XlateError::Malformed("short header"));
        }
        let td = h[2] >> 7 != 0;
        let ep = h[2] >> 6 & 1 != 0;
        let th = h[1] & 1 != 0;
        if th {
            return Err(XlateError::Unsupported("TH (TPH) to OHC-B"));
        }
        let tc = h[1] >> 4 & 7;
        let attr = (h[1] >> 2 & 1) << 2 | (h[2] >> 4 & 3);
        let len_field = ((h[2] & 3) as u16) << 8 | h[3] as u16;
        let tag10 = ((h[1] >> 7 & 1) as u16) << 9 | ((h[1] >> 3 & 1) as u16) << 8 | h[6] as u16;
        let rid = (h[4] as u16) << 8 | h[5] as u16;
        let be = h[7];
        let mut t = FmTlp::new(typ, Base::Nop);
        t.tc = tc;
        t.attr = attr;
        t.len_field = len_field;
        t.prefixes = prefixes;
        let has_data = crate::typetab::type_info(typ).data;
        let dw = if len_field == 0 { 1024 } else { len_field as usize };
        let kind = crate::typetab::base_kind(typ);
        use crate::typetab::BaseKind as K;
        match kind {
            K::Mem32 | K::Mem64 => {
                let at = h[2] >> 2 & 3;
                let addr = if wide { (u32::from_be_bytes([h[8], h[9], h[10], h[11]]) as u64) << 32 | (u32::from_be_bytes([h[12], h[13], h[14], h[15]]) & !3) as u64 } else { (u32::from_be_bytes([h[8], h[9], h[10], h[11]]) & !3) as u64 };
                t.base = Base::Mem { rid, ep, tag: tag10, addr, at, wide };
                let (last, first) = (be >> 4, be & 0xf);
                let default_last = if dw >= 2 { 0xf } else { 0 };
                if first != 0xf || last != default_last {
                    t.ohc_a = Some(OhcA::A1(OhcA1 { first_be: first, last_be: last, ..Default::default() }));
                }
            }
            K::Io => {
                t.base = Base::Io { rid, ep, tag: tag10, addr: u32::from_be_bytes([h[8], h[9], h[10], h[11]]) & !3 };
                t.ohc_a = Some(OhcA::A2(OhcA2 { last_be: be >> 4, first_be: be & 0xf }));
            }
            K::Cfg => {
                t.base = Base::Cfg { rid, ep, tag: tag10, dest: (h[8] as u16) << 8 | h[9] as u16, reg: ((h[10] & 0xf) as u16) << 6 | (h[11] >> 2) as u16 };
                t.ohc_a = Some(OhcA::A3(OhcA3 { dest_seg: 0, dsv: false, last_be: be >> 4, first_be: be & 0xf }));
            }
            K::Msg => {
                t.base = Base::Msg { rid, ep, code: h[7], dw2: u32::from_be_bytes([h[8], h[9], h[10], h[11]]), dw3: if wide { u32::from_be_bytes([h[12], h[13], h[14], h[15]]) } else { 0 } };
            }
            K::Cpl => {
                // NFM DW1 = Completer ID | Status[7:5] BCM[4] ByteCount[11:0]; DW2 = Requester ID | Tag[7:0] | R LA[6:0].
                let cid = rid;
                let status = h[6] >> 5;
                let bcm = h[6] >> 4 & 1;
                if bcm != 0 {
                    return Err(XlateError::Blocked("BCM set: not supported in Flit Mode (2.2.9.2, footnote 31)"));
                }
                let byte_count = ((h[6] & 0xf) as u16) << 8 | h[7] as u16;
                let dest = (h[8] as u16) << 8 | h[9] as u16;
                let tag = ((h[1] >> 7 & 1) as u16) << 9 | ((h[1] >> 3 & 1) as u16) << 8 | h[10] as u16;
                let la = h[11] & 0x7f;
                t.base = Base::Cpl { cid, ep, la_hi: la >> 2, tag, dest, byte_count };
                if status != 0 || la & 3 != 0 {
                    t.ohc_a = Some(OhcA::A5(OhcA5 { la: la & 3, status, ..Default::default() }));
                }
            }
            _ => return Err(XlateError::Blocked("no base layout")),
        }
        if !ee.is_empty() {
            let n = if ee.len() == 1 { 1 } else if ee.len() == 2 { 2 } else { 4 };
            while ee.len() < n {
                ee.push(OhcE::NONE);
            }
            t.ohc_e = ee;
        }
        let body = &h[hdr_len..];
        if has_data {
            let n = 4 * dw;
            let pl = body.get(..n).ok_or(XlateError::Malformed("short payload"))?;
            t.payload = pl.to_vec();
            if td && body.len() < n + 4 {
                return Err(XlateError::Malformed("digest missing"));
            }
        } else if td && body.len() < 4 {
            return Err(XlateError::Malformed("digest missing"));
        }
        if td {
            t = t.with_ecrc();
        }
        Ok(t)
    }

    /// Translate to a Non-Flit Mode TLP (prefixes, header, data, TLP Digest when TS = 001b, recomputed as an NFM ECRC over the
    /// End-End prefixes, header and payload, 2.7.1).
    pub fn to_nfm(&self) -> Result<Vec<u8>, XlateError> {
        let (fmt, t5) = fm_type_to_nfm(self.typ).ok_or(XlateError::Blocked("Reserved / non-translatable Flit Mode Type (Table 2-5)"))?;
        if self.ohc_b.is_some() || self.ohc_c.is_some() {
            return Err(XlateError::Unsupported("OHC-B / OHC-C to TPH / IDE prefix"));
        }
        let mut out = Vec::new();
        for p in &self.prefixes {
            match p {
                LocalPrefix::FlitMode { .. } => {} // FM-only: dropped at the NFM egress
                LocalPrefix::Vendor { which, bytes } => out.extend_from_slice(&[0x80 | 0xe | (which & 1), bytes[0], bytes[1], bytes[2]]),
                LocalPrefix::Other { .. } => return Err(XlateError::Blocked("reserved local prefix")),
            }
        }
        for e in self.ohc_e.iter().filter(|e| e.present) {
            out.extend_from_slice(&[0x80 | 0x10 | (e.e & 0xf), e.bytes[0], e.bytes[1], e.bytes[2]]);
        }
        let td = self.ts == 1;
        if self.ts != 0 && !td {
            return Err(XlateError::Blocked("Trailer other than ECRC has no NFM form"));
        }
        let (tag, ep) = match &self.base {
            Base::Mem { tag, ep, .. } | Base::Io { tag, ep, .. } | Base::Cfg { tag, ep, .. } | Base::Cpl { tag, ep, .. } => (*tag, *ep),
            Base::Msg { ep, .. } => (0, *ep),
            _ => return Err(XlateError::Blocked("no base layout")),
        };
        if tag > 0x3ff {
            return Err(XlateError::Blocked("14-bit Tag above 10 bits has no NFM form"));
        }
        let at = if let Base::Mem { at, .. } = &self.base { *at } else { 0 };
        let mut h = vec![0u8; 4];
        h[0] = fmt << 5 | t5;
        h[1] = ((tag >> 9) as u8 & 1) << 7 | (self.tc & 7) << 4 | ((tag >> 8) as u8 & 1) << 3 | (self.attr >> 2 & 1) << 2;
        h[2] = (td as u8) << 7 | (ep as u8) << 6 | (self.attr & 3) << 4 | at << 2 | (self.len_field >> 8) as u8 & 3;
        h[3] = self.len_field as u8;
        let be = self.ohc_a.and_then(|a| a.byte_enables());
        let dw = self.length_dw();
        let default_last = if dw >= 2 { 0xf } else { 0 };
        let (last, first) = be.unwrap_or((default_last, 0xf));
        match &self.base {
            Base::Mem { rid, addr, wide, .. } => {
                h.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, tag as u8, last << 4 | first]);
                if *wide {
                    h.extend_from_slice(&((addr >> 32) as u32).to_be_bytes());
                }
                h.extend_from_slice(&((*addr as u32) & !3).to_be_bytes());
            }
            Base::Io { rid, addr, .. } => {
                h.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, tag as u8, last << 4 | first]);
                h.extend_from_slice(&addr.to_be_bytes());
            }
            Base::Cfg { rid, dest, reg, .. } => {
                h.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, tag as u8, last << 4 | first]);
                h.extend_from_slice(&[(dest >> 8) as u8, *dest as u8, ((reg >> 6) & 0xf) as u8, ((reg & 0x3f) << 2) as u8]);
            }
            Base::Msg { rid, code, dw2, dw3, .. } => {
                h.extend_from_slice(&[(rid >> 8) as u8, *rid as u8, 0, *code]);
                h.extend_from_slice(&dw2.to_be_bytes());
                h.extend_from_slice(&dw3.to_be_bytes());
            }
            Base::Cpl { cid, la_hi, dest, byte_count, .. } => {
                let (status, la_lo) = match self.ohc_a {
                    Some(OhcA::A5(a)) => (a.status, a.la),
                    _ => (0, 0),
                };
                h.extend_from_slice(&[(cid >> 8) as u8, *cid as u8, status << 5 | ((byte_count >> 8) & 0xf) as u8, *byte_count as u8]);
                h.extend_from_slice(&[(dest >> 8) as u8, *dest as u8, tag as u8, la_hi << 2 | la_lo]);
            }
            _ => return Err(XlateError::Blocked("no base layout")),
        }
        let ee_len = 4 * self.ohc_e.iter().filter(|e| e.present).count();
        let ee_start = out.len() - ee_len;
        out.extend_from_slice(&h);
        out.extend_from_slice(&self.payload);
        if td {
            // NFM ECRC (2.7.1): End-End prefixes, header and payload; Type bit 0 and EP are Variant (treated as Set).
            let mut cov = out[ee_start..].to_vec();
            cov[ee_len] |= 1;
            cov[ee_len + 2] |= 0x40;
            out.extend_from_slice(&crate::tlp::ecrc_of(&cov));
        }
        Ok(out)
    }
}
