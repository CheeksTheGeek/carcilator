// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! E-EDID as far as HDMI 1.4 constrains it (8.3): an EDID 1.3 base block, a CEA Extension version 3 with the HDMI Vendor-Specific Data Block (Table 8-15), a
//! builder, a parser and the [`EdidRule`] checker. The base block layout (VESA E-EDID) and the CEA extension / data block framing (CEA-861-D 7.5) are not in the
//! HDMI text: they are written from the public structure of those standards and marked "defined here" in the README; only the VSDB fields are HDMI's.

use crate::mutation::{enabled, lim};
use crate::rules::EdidRule;
use crate::{Ps, Violation};

pub const HEADER: [u8; 8] = [0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x00];

/// The HDMI Vendor-Specific Data Block (8.3.2, Table 8-15).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Vsdb {
    /// Source physical address A.B.C.D (nibbles).
    pub phys: [u8; 4],
    pub supports_ai: bool,
    pub dc_48: bool,
    pub dc_36: bool,
    pub dc_30: bool,
    pub dc_y444: bool,
    pub dvi_dual: bool,
    /// Max_TMDS_Clock in units of 5 MHz (0 = not indicated).
    pub max_tmds: u8,
    pub cnc: u8,
    /// (Video_Latency, Audio_Latency) and, with `i_latency`, the interlaced pair.
    pub latency: Option<(u8, u8)>,
    pub i_latency: Option<(u8, u8)>,
    /// HDMI_Video_present: `(3D_present, HDMI_VIC list)`.
    pub video: Option<(bool, Vec<u8>)>,
    /// Extra bytes appended after the defined fields (reserved, must be zero by 8.3.2; for tests).
    pub tail: Vec<u8>,
}

impl Vsdb {
    /// The block's payload (without the tag / length byte): bytes 1..=N of Table 8-15.
    pub fn payload(&self) -> Vec<u8> {
        let mut b = vec![0x03, 0x0C, 0x00, self.phys[0] << 4 | self.phys[1] & 0xF, self.phys[2] << 4 | self.phys[3] & 0xF];
        let any_ext = self.supports_ai || self.dc_48 || self.dc_36 || self.dc_30 || self.dc_y444 || self.dvi_dual || self.max_tmds != 0 || self.cnc != 0 || self.latency.is_some() || self.video.is_some();
        if any_ext || !self.tail.is_empty() {
            b.push(u8::from(self.supports_ai) << 7 | u8::from(self.dc_48) << 6 | u8::from(self.dc_36) << 5 | u8::from(self.dc_30) << 4 | u8::from(self.dc_y444) << 3 | u8::from(self.dvi_dual));
            b.push(self.max_tmds);
            b.push(u8::from(self.latency.is_some()) << 7 | u8::from(self.i_latency.is_some()) << 6 | u8::from(self.video.is_some()) << 5 | (self.cnc & 0xF));
            if let Some((v, a)) = self.latency {
                b.extend([v, a]);
                if let Some((iv, ia)) = self.i_latency {
                    b.extend([iv, ia]);
                }
            }
            if let Some((d3, vics)) = &self.video {
                b.push(u8::from(*d3) << 7);
                b.push(((vics.len() as u8) & 7) << 5);
                b.extend(vics);
            }
        }
        b.extend(&self.tail);
        b
    }

    /// The data block with its tag / length byte.
    pub fn block(&self) -> Vec<u8> {
        let p = self.payload();
        let mut b = vec![3 << 5 | (p.len() as u8 & 0x1F)];
        b.extend(p);
        b
    }

    /// Parse a VSDB payload (bytes after the tag / length byte). Fields beyond the length are absent.
    pub fn parse(p: &[u8]) -> Option<Vsdb> {
        if p.len() < 5 || p[..3] != [0x03, 0x0C, 0x00] {
            return None;
        }
        let mut v = Vsdb { phys: [p[3] >> 4, p[3] & 0xF, p[4] >> 4, p[4] & 0xF], ..Default::default() };
        if p.len() > 5 {
            v.supports_ai = p[5] & 0x80 != 0;
            v.dc_48 = p[5] & 0x40 != 0;
            v.dc_36 = p[5] & 0x20 != 0;
            v.dc_30 = p[5] & 0x10 != 0;
            v.dc_y444 = p[5] & 0x08 != 0;
            v.dvi_dual = p[5] & 0x01 != 0;
        }
        if p.len() > 6 {
            v.max_tmds = p[6];
        }
        if p.len() > 7 {
            let f = p[7];
            v.cnc = f & 0xF;
            let mut i = 8;
            if f & 0x80 != 0 && p.len() >= i + 2 {
                v.latency = Some((p[i], p[i + 1]));
                i += 2;
                if f & 0x40 != 0 && p.len() >= i + 2 {
                    v.i_latency = Some((p[i], p[i + 1]));
                    i += 2;
                }
            }
            if f & 0x20 != 0 && p.len() >= i + 2 {
                let n = (p[i + 1] >> 5) as usize;
                let vics = p.get(i + 2..i + 2 + n).map(|s| s.to_vec()).unwrap_or_default();
                v.video = Some((p[i] & 0x80 != 0, vics));
            }
        }
        Some(v)
    }

    /// The payload length the announced fields require (the minimum legal N).
    pub fn required_len(p: &[u8]) -> usize {
        let mut n = 5;
        if p.len() > 7 {
            n = 8;
            let f = p[7];
            if f & 0x80 != 0 {
                n += 2;
                if f & 0x40 != 0 {
                    n += 2;
                }
            }
            if f & 0x20 != 0 {
                n += 2;
                if p.len() > n - 1 {
                    n += (p[n - 1] >> 5) as usize;
                }
            }
        } else if p.len() > 6 {
            n = 7;
        } else if p.len() > 5 {
            n = 6;
        }
        n
    }
}

/// A CEA Extension version 3 (CEA-861-D 7.5, as HDMI 8.3.1 requires).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CeaExt {
    pub revision: u8,
    pub underscan: bool,
    pub basic_audio: bool,
    pub ycbcr444: bool,
    pub ycbcr422: bool,
    /// Short video descriptors (VIC, bit 7 = native).
    pub svds: Vec<u8>,
    pub vsdb: Option<Vsdb>,
    /// Raw data blocks to add verbatim (tag / length byte included).
    pub extra_blocks: Vec<Vec<u8>>,
}

impl Default for CeaExt {
    fn default() -> CeaExt {
        CeaExt { revision: 3, underscan: false, basic_audio: true, ycbcr444: false, ycbcr422: false, svds: vec![1], vsdb: None, extra_blocks: vec![] }
    }
}

pub fn checksum_fix(block: &mut [u8; 128]) {
    let sum = block[..127].iter().fold(0u8, |a, b| a.wrapping_add(*b));
    block[127] = 0u8.wrapping_sub(sum);
}

impl CeaExt {
    pub fn block(&self) -> [u8; 128] {
        let mut db: Vec<u8> = Vec::new();
        if !self.svds.is_empty() {
            db.push(2 << 5 | self.svds.len() as u8);
            db.extend(&self.svds);
        }
        if let Some(v) = &self.vsdb {
            db.extend(v.block());
        }
        for e in &self.extra_blocks {
            db.extend(e);
        }
        let mut b = [0u8; 128];
        b[0] = 0x02;
        b[1] = self.revision;
        b[2] = (4 + db.len()) as u8;
        b[3] = u8::from(self.underscan) << 7 | u8::from(self.basic_audio) << 6 | u8::from(self.ycbcr444) << 5 | u8::from(self.ycbcr422) << 4;
        b[4..4 + db.len()].copy_from_slice(&db);
        checksum_fix(&mut b);
        b
    }
}

/// Builder of a 256 byte (or longer) E-EDID.
#[derive(Clone, Debug)]
pub struct EdidBuilder {
    pub manufacturer: [u8; 3],
    pub product: u16,
    pub name: String,
    pub version: (u8, u8),
    pub cea: Option<CeaExt>,
    /// Further 128-byte extension blocks appended verbatim (checksums fixed).
    pub more: Vec<[u8; 128]>,
}

impl Default for EdidBuilder {
    fn default() -> EdidBuilder {
        EdidBuilder { manufacturer: *b"CMD", product: 0x1234, name: "CARC HDMI".into(), version: (1, 3), cea: None, more: vec![] }
    }
}

impl EdidBuilder {
    pub fn base_block(&self, ext_count: u8) -> [u8; 128] {
        let mut b = [0u8; 128];
        b[..8].copy_from_slice(&HEADER);
        let m = self.manufacturer.map(|c| (c.to_ascii_uppercase() - b'A' + 1) as u16 & 0x1F);
        let id = m[0] << 10 | m[1] << 5 | m[2];
        b[8] = (id >> 8) as u8;
        b[9] = id as u8;
        b[10] = self.product as u8;
        b[11] = (self.product >> 8) as u8;
        b[16] = 1;
        b[17] = 30; // 2020
        b[18] = self.version.0;
        b[19] = self.version.1;
        b[20] = 0x80; // digital input
        b[21] = 0x20;
        b[22] = 0x1A;
        b[24] = 0x0A;
        b[35] = 0x20; // established timing: 640x480 at 60 Hz
        for i in 0..8 {
            b[38 + 2 * i] = 0x01;
            b[39 + 2 * i] = 0x01;
        }
        // descriptor 1: monitor name (tag 0xFC)
        b[54 + 3] = 0xFC;
        let mut name = self.name.clone().into_bytes();
        name.truncate(13);
        name.push(0x0A);
        while name.len() < 13 {
            name.push(0x20);
        }
        b[54 + 5..54 + 18].copy_from_slice(&name);
        b[126] = ext_count;
        checksum_fix(&mut b);
        b
    }

    pub fn build(&self) -> Vec<u8> {
        let mut ext: Vec<[u8; 128]> = Vec::new();
        if let Some(c) = &self.cea {
            ext.push(c.block());
        }
        for m in &self.more {
            let mut m = *m;
            checksum_fix(&mut m);
            ext.push(m);
        }
        let mut v = self.base_block(ext.len() as u8).to_vec();
        for e in ext {
            v.extend(e);
        }
        v
    }

    /// An HDMI sink at physical address `phys` with the given VSDB.
    pub fn hdmi(vsdb: Vsdb) -> EdidBuilder {
        EdidBuilder { cea: Some(CeaExt { vsdb: Some(vsdb), ..Default::default() }), ..Default::default() }
    }

    /// A DVI sink: no CEA extension (8.3.5).
    pub fn dvi() -> EdidBuilder {
        EdidBuilder::default()
    }
}

/// What a source learns from an E-EDID (8.3.5, 8.7.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EdidInfo {
    pub blocks: usize,
    pub vsdb: Option<Vsdb>,
    pub cea_revision: Option<u8>,
}

impl EdidInfo {
    pub fn is_hdmi(&self) -> bool {
        self.vsdb.is_some()
    }
    pub fn phys(&self) -> Option<[u8; 4]> {
        self.vsdb.as_ref().map(|v| v.phys)
    }
}

/// The data block collection of a CEA extension: `(tag, payload)` pairs.
pub fn data_blocks(cea: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let d = cea[2] as usize;
    let mut v = Vec::new();
    let mut i = 4;
    while i < d.min(127) {
        let tag = cea[i] >> 5;
        let len = (cea[i] & 0x1F) as usize;
        if i + 1 + len > 127 {
            break;
        }
        v.push((tag, cea[i + 1..i + 1 + len].to_vec()));
        i += 1 + len;
    }
    v
}

/// Parse an E-EDID as an HDMI source does (8.3.5): the VSDB of the first CEA extension decides HDMI vs DVI.
pub fn parse(e: &[u8]) -> EdidInfo {
    let blocks = e.len() / 128;
    let mut info = EdidInfo { blocks, vsdb: None, cea_revision: None };
    if blocks >= 2 && e[128] == 0x02 {
        info.cea_revision = Some(e[129]);
        for (tag, p) in data_blocks(&e[128..256]) {
            if tag == 3
                && let Some(v) = Vsdb::parse(&p)
            {
                info.vsdb = Some(v);
                break;
            }
        }
    }
    info
}

/// The HDMI-relevant rules over the bytes a sink serves. `hdmi_sink`: the sink claims to be an HDMI sink (rule E5 then applies).
pub fn check(e: &[u8], hdmi_sink: bool) -> Vec<Violation<EdidRule>> {
    let mut out: Vec<Violation<EdidRule>> = Vec::new();
    let mut flag = |rule: EdidRule, msg: String| {
        if enabled(rule.id()) {
            out.push(Violation { rule, t: 0 as Ps, msg });
        }
    };
    if e.len() < 128 || e[..8] != HEADER {
        flag(EdidRule::Header, "EDID header".into());
    }
    for (i, b) in e.chunks(128).enumerate() {
        if b.iter().fold(0u8, |a, x| a.wrapping_add(*x)) != 0 {
            flag(EdidRule::Checksum, format!("block {i}"));
        }
    }
    if e.len() >= 20 && !(e[18] == 1 && matches!(e[19], 3 | 4)) {
        flag(EdidRule::Version, format!("EDID {}.{}", e[18], e[19]));
    }
    if e.len() >= 256 && e[128] == 0x02 && e[129] != 3 {
        flag(EdidRule::CeaVersion, format!("CEA extension version {}", e[129]));
    }
    if hdmi_sink {
        let ok = e.len() >= 256 && e[128] == 0x02 && parse(e).is_hdmi();
        if !ok {
            flag(EdidRule::VsdbPresent, "no HDMI VSDB in the first CEA extension".into());
        }
    }
    if e.len() >= 256 && e[128] == 0x02 {
        for (tag, p) in data_blocks(&e[128..256]) {
            if tag != 3 || p.len() < 3 || p[..3] != [0x03, 0x0C, 0x00] {
                continue;
            }
            let n = p.len();
            if (n as i64) < lim("E6.min", 5) || (n as i64) > lim("E6.max", 31) || n < Vsdb::required_len(&p) {
                flag(EdidRule::VsdbLength, format!("VSDB length {n}"));
            }
            if let Some(v) = Vsdb::parse(&p) {
                if (v.dc_30 || v.dc_36 || v.dc_48 || v.dvi_dual) && v.max_tmds == 0 {
                    flag(EdidRule::MaxTmdsClock, "Max_TMDS_Clock is 0 with Deep Color / DVI dual link".into());
                }
                if (v.dc_30 || v.dc_48) && !v.dc_36 {
                    flag(EdidRule::DeepColor36, "DC_36bit missing".into());
                }
                let bad_lat = |x: u8| x as i64 > lim("E9.max_latency", 251) && x != 255;
                let lat_flags = p.len() > 7 && (p[7] & 0x40 != 0) && (p[7] & 0x80 == 0);
                if lat_flags || [v.latency, v.i_latency].iter().flatten().any(|(a, b)| bad_lat(*a) || bad_lat(*b)) {
                    flag(EdidRule::LatencyFlags, "latency flags / values".into());
                }
            }
        }
        if (e[131] >> 5 & 1) != (e[131] >> 4 & 1) {
            flag(EdidRule::YcbcrFlags, format!("CEA byte 3 = {:#04x}", e[131]));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good() -> Vec<u8> {
        EdidBuilder::hdmi(Vsdb { phys: [1, 0, 0, 0], dc_36: true, dc_30: true, max_tmds: 34, ..Default::default() }).build()
    }

    #[test]
    fn built_edid_is_clean_and_parses() {
        let e = good();
        assert_eq!(e.len(), 256);
        assert!(check(&e, true).is_empty(), "{:?}", check(&e, true));
        let i = parse(&e);
        assert!(i.is_hdmi());
        assert_eq!(i.phys(), Some([1, 0, 0, 0]));
        assert_eq!(i.cea_revision, Some(3));
        let d = EdidBuilder::dvi().build();
        assert_eq!(d.len(), 128);
        assert!(!parse(&d).is_hdmi());
        assert!(check(&d, false).is_empty());
    }

    #[test]
    fn vsdb_round_trip_with_every_field() {
        let v = Vsdb {
            phys: [2, 3, 1, 0],
            supports_ai: true,
            dc_48: true,
            dc_36: true,
            dc_30: true,
            dc_y444: true,
            dvi_dual: false,
            max_tmds: 60,
            cnc: 5,
            latency: Some((10, 20)),
            i_latency: Some((30, 40)),
            video: Some((true, vec![1, 3])),
            tail: vec![],
        };
        let p = v.payload();
        assert_eq!(Vsdb::parse(&p), Some(v.clone()));
        assert_eq!(Vsdb::required_len(&p), p.len());
        assert_eq!(v.block()[0], 3 << 5 | p.len() as u8);
        assert_eq!(Vsdb { phys: [1, 0, 0, 0], ..Default::default() }.payload(), vec![3, 0xC, 0, 0x10, 0x00]);
    }
}
