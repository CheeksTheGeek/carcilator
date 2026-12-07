// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MAC frame of IEEE 802.3-2022 Clause 3 (3.1.1 frame, 3.2 fields) with the VLAN tags of IEEE 802.1Q-2022 clause 9 (Q-tagged and envelope frames, 3.2.7).
//!
//! `octets()` is DA .. FCS (what the receiving MAC sees after the SFD); `wire()` prepends the 7-octet preamble and the SFD.

use crate::crc;

/// Preamble octet: 10101010 sent LSB first (3.2.1, 22.2.3.2.1).
pub const PREAMBLE: u8 = 0x55;
/// Start frame delimiter octet: 10101011 sent LSB first (3.2.2).
pub const SFD: u8 = 0xD5;
/// Preamble length in octets (3.2.1).
pub const PREAMBLE_LEN: usize = 7;
/// minFrameSize, 4.4.2 Table 4-2: 512 bits.
pub const MIN_FRAME: usize = 64;
/// maxBasicFrameSize, 4.4.2 (3.2.7 a).
pub const MAX_BASIC: usize = 1518;
/// maxBasicFrameSize + qTagPrefixSize (3.2.7 b).
pub const MAX_QTAGGED: usize = 1522;
/// maxEnvelopeFrameSize, 4.4.2 (3.2.7 c: 1982 octets of client data).
pub const MAX_ENVELOPE: usize = 2000;
/// Largest value of the Length/Type field read as a length (3.2.6 a).
pub const MAX_LENGTH_FIELD: u16 = 1500;
/// Smallest value of the Length/Type field read as an EtherType (3.2.6 b).
pub const MIN_TYPE: u16 = 1536;
/// MAC Control EtherType (31.4.1.3).
pub const TYPE_MAC_CONTROL: u16 = 0x8808;
/// IEEE 802.1Q customer VLAN tag TPID (802.1Q Table 9-1).
pub const TPID_C: u16 = 0x8100;
/// IEEE 802.1Q service VLAN tag TPID (802.1Q Table 9-1).
pub const TPID_S: u16 = 0x88A8;
/// The reserved multicast address of PAUSE and PFC frames (31B.1, 31D.1).
pub const PAUSE_DA: [u8; 6] = [0x01, 0x80, 0xC2, 0x00, 0x00, 0x01];
/// MAC Control opcodes (Annex 31A): PAUSE (Annex 31B) and PFC (Annex 31D).
pub const OP_PAUSE: u16 = 0x0001;
pub const OP_PFC: u16 = 0x0101;

/// One VLAN tag: TPID and the TCI (PCP 3 bits, DEI 1 bit, VID 12 bits; 802.1Q 9.6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tag {
    pub tpid: u16,
    pub pcp: u8,
    pub dei: bool,
    pub vid: u16,
}

impl Tag {
    pub fn c(pcp: u8, vid: u16) -> Tag {
        Tag { tpid: TPID_C, pcp, dei: false, vid }
    }
    pub fn s(pcp: u8, vid: u16) -> Tag {
        Tag { tpid: TPID_S, pcp, dei: false, vid }
    }
    pub fn tci(&self) -> u16 {
        (u16::from(self.pcp & 7) << 13) | (u16::from(self.dei) << 12) | (self.vid & 0xFFF)
    }
    pub fn octets(&self) -> [u8; 4] {
        let (t, c) = (self.tpid.to_be_bytes(), self.tci().to_be_bytes());
        [t[0], t[1], c[0], c[1]]
    }
}

/// A MAC frame before padding and FCS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub da: [u8; 6],
    pub sa: [u8; 6],
    pub tags: Vec<Tag>,
    /// Length/Type field (3.2.6).
    pub ltype: u16,
    /// MAC client data (without pad).
    pub payload: Vec<u8>,
}

impl Frame {
    pub fn new(da: [u8; 6], sa: [u8; 6], ltype: u16, payload: Vec<u8>) -> Frame {
        Frame { da, sa, tags: Vec::new(), ltype, payload }
    }

    /// A PAUSE frame (31B.3.1): reserved multicast DA, EtherType 88-08, opcode 0001, pause_time, zero reserved field.
    pub fn pause(sa: [u8; 6], quanta: u16) -> Frame {
        let mut p = OP_PAUSE.to_be_bytes().to_vec();
        p.extend_from_slice(&quanta.to_be_bytes());
        Frame::new(PAUSE_DA, sa, TYPE_MAC_CONTROL, p)
    }

    /// A PFC frame (31D.3, Figure 31D-1): opcode 0101, priority_enable_vector, eight time fields.
    pub fn pfc(sa: [u8; 6], enable: u8, time: [u16; 8]) -> Frame {
        let mut p = OP_PFC.to_be_bytes().to_vec();
        p.extend_from_slice(&[0, enable]);
        for t in time {
            p.extend_from_slice(&t.to_be_bytes());
        }
        Frame::new(PAUSE_DA, sa, TYPE_MAC_CONTROL, p)
    }

    /// DA .. client data, tags included, before padding: the protected fields without the pad.
    fn head(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(18 + self.payload.len());
        v.extend_from_slice(&self.da);
        v.extend_from_slice(&self.sa);
        for t in &self.tags {
            v.extend_from_slice(&t.octets());
        }
        v.extend_from_slice(&self.ltype.to_be_bytes());
        v.extend_from_slice(&self.payload);
        v
    }

    /// DA .. FCS: padded with zeros to minFrameSize (3.2.8: pad = max[0, minFrameSize - (clientDataSize + 2 addressSize + 48)] bits, the tags being part of
    /// the client data), FCS appended (3.2.9).
    pub fn octets(&self) -> Vec<u8> {
        let mut v = self.head();
        if v.len() + 4 < MIN_FRAME {
            v.resize(MIN_FRAME - 4, 0);
        }
        let f = crc::fcs_octets(&v);
        v.extend_from_slice(&f);
        v
    }

    /// Preamble, SFD, then [`Frame::octets`].
    pub fn wire(&self) -> Vec<u8> {
        let mut w = vec![PREAMBLE; PREAMBLE_LEN];
        w.push(SFD);
        w.extend(self.octets());
        w
    }
}

/// Why `parse` refused a frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseErr {
    TooShort(usize),
    BadTag,
}

/// A received frame, DA .. FCS split into fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parsed {
    pub da: [u8; 6],
    pub sa: [u8; 6],
    pub tags: Vec<Tag>,
    pub ltype: u16,
    /// Client data and pad (everything between the Length/Type field and the FCS).
    pub data: Vec<u8>,
    pub fcs_ok: bool,
    /// Octets of the whole frame, DA .. FCS.
    pub len: usize,
}

/// Split DA .. FCS into fields. VLAN tags are the TPIDs 8100 / 88A8 directly after the SA; at most 8 are taken (a bound, not a spec value).
pub fn parse(o: &[u8]) -> Result<Parsed, ParseErr> {
    if o.len() < 18 {
        return Err(ParseErr::TooShort(o.len()));
    }
    let take6 = |a: usize| -> [u8; 6] {
        let mut x = [0u8; 6];
        x.copy_from_slice(&o[a..a + 6]);
        x
    };
    let (da, sa) = (take6(0), take6(6));
    let mut pos = 12;
    let mut tags = Vec::new();
    loop {
        let tp = u16::from_be_bytes([o[pos], o[pos + 1]]);
        if (tp == TPID_C || tp == TPID_S) && tags.len() < 8 {
            let Some(t) = o.get(pos + 2..pos + 4) else { return Err(ParseErr::BadTag) };
            let tci = u16::from_be_bytes([t[0], t[1]]);
            tags.push(Tag { tpid: tp, pcp: (tci >> 13) as u8, dei: tci & 0x1000 != 0, vid: tci & 0xFFF });
            pos += 4;
            if pos + 2 > o.len().saturating_sub(4) {
                return Err(ParseErr::BadTag);
            }
        } else {
            break;
        }
    }
    let ltype = u16::from_be_bytes([o[pos], o[pos + 1]]);
    let end = o.len() - 4;
    let data = o.get(pos + 2..end).map(<[u8]>::to_vec).unwrap_or_default();
    Ok(Parsed { da, sa, tags, ltype, data, fcs_ok: crc::fcs_ok(o), len: o.len() })
}
