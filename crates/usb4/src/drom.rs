// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB4 Device ROM (USB4 DROM Specification Revision 1.2, November 2025): header with CRC32 and length, Unused Adapter and DP Adapter Entries, Generic Entries.
//! `Drom::encode` produces a valid image, `check` returns every way an image violates the specification (each is a rule of the catalogue, `rules.rs`).

use crate::codec::crc32c;

/// Offset of the Version field, where the CRC32 and the Length start (Table 5-1).
pub const OFF_VERSION: usize = 13;
pub const HEADER_LEN: usize = 16;

/// Generic Entry types (Table 7-1).
pub mod gtype {
    pub const VENDOR_NAME: u8 = 0x1;
    pub const MODEL_NAME: u8 = 0x2;
    pub const TMU_MODE: u8 = 0x8;
    pub const PRODUCT: u8 = 0x9;
    pub const SERIAL: u8 = 0xa;
    pub const USB_PORT_MAP: u8 = 0xb;
    pub const UTF16_VENDOR: u8 = 0xc;
    pub const UTF16_MODEL: u8 = 0xd;
    pub const SINGLE_PATH: u8 = 0xe;
    pub const DPTX_RANK: u8 = 0xf;
    pub const EMBEDDED_LINK: u8 = 0x10;
}

/// What a DROM describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drom {
    /// Adapter Numbers of the Unused Adapters.
    pub unused: Vec<u8>,
    /// DP Adapter Entries: (Adapter Number, Preferred Lane Adapter if valid).
    pub dp: Vec<(u8, Option<u8>)>,
    pub vendor: String,
    pub model: String,
    /// TMU Mode (0 off, 1 unidirectional, 2 bidirectional) and Refresh Rate (1 HiFi, 2 LowRes).
    pub tmu_mode: u8,
    pub tmu_rate: u8,
    pub bcd_usb: u16,
    pub id_vendor: u16,
    pub id_product: u16,
    pub fw_rev: u16,
    pub tid: u32,
    pub hw_rev: u8,
    pub serial: Option<Vec<u8>>,
    pub port_map: Option<Vec<u8>>,
    /// Other Generic Entries: (type, data).
    pub extra: Vec<(u8, Vec<u8>)>,
}

impl Drom {
    pub fn sample() -> Drom {
        Drom {
            unused: vec![],
            dp: vec![],
            vendor: "CARC".into(),
            model: "usb4-ref".into(),
            tmu_mode: 1,
            tmu_rate: 1,
            bcd_usb: 0x0420,
            id_vendor: 0x1d6b,
            id_product: 0x0004,
            fw_rev: 0x0100,
            tid: 0,
            hw_rev: 1,
            serial: None,
            port_map: Some(vec![0, 0]),
            extra: vec![],
        }
    }

    fn generic(t: u8, data: &[u8]) -> Vec<u8> {
        let mut v = vec![(data.len() + 2) as u8, t & 0x3f];
        v.extend_from_slice(data);
        v
    }

    fn cstr(s: &str) -> Vec<u8> {
        let mut v = s.as_bytes().to_vec();
        v.push(0);
        v
    }

    /// The image: header (reserved bytes 0, CRC32 over the Version field onward, Version 3, Length), entries.
    pub fn encode(&self) -> Vec<u8> {
        let mut body = vec![];
        for a in &self.unused {
            body.extend_from_slice(&[2, 0xc0 | (a & 0x3f)]);
        }
        for (a, pref) in &self.dp {
            body.extend_from_slice(&[5, 0x80 | (a & 0x3f), 0, 0, pref.map_or(0, |p| 0x40 | (p & 0x3f))]);
        }
        body.extend(Drom::generic(gtype::VENDOR_NAME, &Drom::cstr(&self.vendor)));
        body.extend(Drom::generic(gtype::MODEL_NAME, &Drom::cstr(&self.model)));
        body.extend(Drom::generic(gtype::TMU_MODE, &[(self.tmu_mode & 3) | ((self.tmu_rate & 3) << 2)]));
        let mut p = vec![];
        p.extend_from_slice(&self.bcd_usb.to_le_bytes());
        p.extend_from_slice(&self.id_vendor.to_le_bytes());
        p.extend_from_slice(&self.id_product.to_le_bytes());
        p.extend_from_slice(&self.fw_rev.to_le_bytes());
        p.extend_from_slice(&self.tid.to_le_bytes());
        p.push(self.hw_rev);
        body.extend(Drom::generic(gtype::PRODUCT, &p));
        if let Some(s) = &self.serial {
            body.extend(Drom::generic(gtype::SERIAL, s));
        }
        if let Some(m) = &self.port_map {
            body.extend(Drom::generic(gtype::USB_PORT_MAP, m));
        }
        for (t, d) in &self.extra {
            body.extend(Drom::generic(*t, d));
        }
        let mut img = vec![0u8; HEADER_LEN];
        img[OFF_VERSION] = 3;
        let len = (body.len() + 3) as u16; // Version (1) + Length (2) + entries
        img[14..16].copy_from_slice(&(len & 0x0fff).to_le_bytes());
        img.extend(body);
        let crc = crc32c(&img[OFF_VERSION..]);
        img[9..13].copy_from_slice(&crc.to_le_bytes());
        img
    }
}

/// A way a DROM image violates the specification; `chk` maps each to a rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Defect {
    /// Header shorter than 16 bytes, or fewer bytes than the Length field says.
    Truncated,
    /// Reserved header bytes (0..9) not zero.
    HeaderReserved,
    /// CRC32 over Version..end does not match.
    Crc,
    /// Version is not 3.
    Version,
    /// Length reserved bits [15:12] not zero.
    LengthReserved,
    /// An entry's Entry Length is 0, or runs past the end.
    EntryLength,
    /// An Unused Adapter Entry does not have length 2 / AD = 1 / AE = 1, or a DP Adapter Entry length 5 / AD = 0 / AE = 1 / reserved bits zero.
    AdapterEntry,
    /// A Generic Entry has AE = 1 or its reserved bit set.
    GenericBits,
    /// A mandatory Generic Entry is missing (ASCII Vendor Name, ASCII Model Name, TMU Minimum Requested Mode, Product Descriptor).
    MissingRequired,
    /// A fixed-size Generic Entry has the wrong Entry Length (TMU Mode 3, Product Descriptor 15).
    FixedLength,
    /// A name entry is not NUL terminated.
    NotTerminated,
    /// The TMU Mode / Refresh Rate holds a reserved value.
    TmuValue,
    /// Adapter Entries after a Generic Entry (the Adapter Entries Section precedes the Generic Entries Section, Figure 4-1).
    Order,
}

/// Check an image; every defect found, once.
pub fn check(img: &[u8]) -> Vec<Defect> {
    let mut d = vec![];
    if img.len() < HEADER_LEN {
        return vec![Defect::Truncated];
    }
    if img[..9].iter().any(|b| *b != 0) {
        d.push(Defect::HeaderReserved);
    }
    if img[OFF_VERSION] != 3 {
        d.push(Defect::Version);
    }
    let l = u16::from_le_bytes([img[14], img[15]]);
    if l >> 12 != 0 {
        d.push(Defect::LengthReserved);
    }
    let len = (l & 0x0fff) as usize;
    let end = OFF_VERSION + len;
    if end > img.len() || len < 3 {
        d.push(Defect::Truncated);
        return d;
    }
    let crc = u32::from_le_bytes([img[9], img[10], img[11], img[12]]);
    if crc != crc32c(&img[OFF_VERSION..end]) {
        d.push(Defect::Crc);
    }
    let mut i = HEADER_LEN;
    let mut seen = [false; 64];
    let mut generic_started = false;
    while i < end {
        let el = img[i] as usize;
        if el < 2 || i + el > end {
            d.push(Defect::EntryLength);
            break;
        }
        let e = &img[i..i + el];
        let ae = e[1] & 0x80 != 0;
        if ae {
            if generic_started {
                d.push(Defect::Order);
            }
            let ad = e[1] & 0x40 != 0;
            if ad {
                if el != 2 {
                    d.push(Defect::AdapterEntry);
                }
            } else if el != 5 || e[2] != 0 || e[3] != 0 || e[4] & 0x80 != 0 {
                d.push(Defect::AdapterEntry);
            }
        } else {
            generic_started = true;
            if e[1] & 0x40 != 0 {
                d.push(Defect::GenericBits);
            }
            let t = (e[1] & 0x3f) as usize;
            seen[t] = true;
            match t as u8 {
                gtype::VENDOR_NAME | gtype::MODEL_NAME => {
                    if e.last() != Some(&0) {
                        d.push(Defect::NotTerminated);
                    }
                }
                gtype::TMU_MODE => {
                    if el != 3 {
                        d.push(Defect::FixedLength);
                    } else {
                        let (m, r) = (e[2] & 3, (e[2] >> 2) & 3);
                        if m == 3 || (m != 0 && (r == 0 || r == 3)) || e[2] >> 4 != 0 {
                            d.push(Defect::TmuValue);
                        }
                    }
                }
                gtype::PRODUCT => {
                    if el != 15 {
                        d.push(Defect::FixedLength);
                    }
                }
                _ => {}
            }
        }
        i += el;
    }
    if !(seen[gtype::VENDOR_NAME as usize] && seen[gtype::MODEL_NAME as usize] && seen[gtype::TMU_MODE as usize] && seen[gtype::PRODUCT as usize]) {
        d.push(Defect::MissingRequired);
    }
    d.sort();
    d.dedup();
    d
}

/// Parse a valid image back into a `Drom` (returns `None` when `check` finds a defect).
pub fn parse(img: &[u8]) -> Option<Drom> {
    if !check(img).is_empty() {
        return None;
    }
    let end = OFF_VERSION + (u16::from_le_bytes([img[14], img[15]]) & 0x0fff) as usize;
    let mut r = Drom::sample();
    r.serial = None;
    r.port_map = None;
    let mut i = HEADER_LEN;
    while i < end {
        let el = img[i] as usize;
        let e = &img[i..i + el];
        if e[1] & 0x80 != 0 {
            if e[1] & 0x40 != 0 {
                r.unused.push(e[1] & 0x3f);
            } else {
                r.dp.push((e[1] & 0x3f, if e[4] & 0x40 != 0 { Some(e[4] & 0x3f) } else { None }));
            }
        } else {
            let data = &e[2..];
            let s = |d: &[u8]| String::from_utf8_lossy(&d[..d.len().saturating_sub(1)]).to_string();
            match e[1] & 0x3f {
                gtype::VENDOR_NAME => r.vendor = s(data),
                gtype::MODEL_NAME => r.model = s(data),
                gtype::TMU_MODE => {
                    r.tmu_mode = data[0] & 3;
                    r.tmu_rate = (data[0] >> 2) & 3;
                }
                gtype::PRODUCT => {
                    r.bcd_usb = u16::from_le_bytes([data[0], data[1]]);
                    r.id_vendor = u16::from_le_bytes([data[2], data[3]]);
                    r.id_product = u16::from_le_bytes([data[4], data[5]]);
                    r.fw_rev = u16::from_le_bytes([data[6], data[7]]);
                    r.tid = u32::from_le_bytes([data[8], data[9], data[10], data[11]]);
                    r.hw_rev = data[12];
                }
                gtype::SERIAL => r.serial = Some(data.to_vec()),
                gtype::USB_PORT_MAP => r.port_map = Some(data.to_vec()),
                t => r.extra.push((t, data.to_vec())),
            }
        }
        i += el;
    }
    Some(r)
}
