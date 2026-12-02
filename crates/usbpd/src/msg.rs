// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB PD message formats (R3.3 chapter 6): the Message Header (Table 6.2), control / data / extended message types (Tables 6.4, 6.5, 6.56), the Extended Message Header
//! (Table 6.57) and chunking, the Power Data Objects (Tables 6.8 .. 6.17), Request Data Objects (Tables 6.19 .. 6.22), the EPR Mode Data Object (Table 6.28) and the Structured
//! VDM Header (Table 6.33).

use crate::bmc::Sop;

pub mod ctl {
    pub const GOOD_CRC: u8 = 1;
    pub const GOTO_MIN: u8 = 2;
    pub const ACCEPT: u8 = 3;
    pub const REJECT: u8 = 4;
    pub const PING: u8 = 5;
    pub const PS_RDY: u8 = 6;
    pub const GET_SOURCE_CAP: u8 = 7;
    pub const GET_SINK_CAP: u8 = 8;
    pub const DR_SWAP: u8 = 9;
    pub const PR_SWAP: u8 = 10;
    pub const VCONN_SWAP: u8 = 11;
    pub const WAIT: u8 = 12;
    pub const SOFT_RESET: u8 = 13;
    pub const DATA_RESET: u8 = 14;
    pub const DATA_RESET_COMPLETE: u8 = 15;
    pub const NOT_SUPPORTED: u8 = 16;
    pub const GET_SOURCE_CAP_EXT: u8 = 17;
    pub const GET_STATUS: u8 = 18;
    pub const FR_SWAP: u8 = 19;
    pub const GET_PPS_STATUS: u8 = 20;
    pub const GET_COUNTRY_CODES: u8 = 21;
    pub const GET_SINK_CAP_EXT: u8 = 22;
    pub const GET_SOURCE_INFO: u8 = 23;
    pub const GET_REVISION: u8 = 24;
}

pub mod dat {
    pub const SOURCE_CAP: u8 = 1;
    pub const REQUEST: u8 = 2;
    pub const BIST: u8 = 3;
    pub const SINK_CAP: u8 = 4;
    pub const BATTERY_STATUS: u8 = 5;
    pub const ALERT: u8 = 6;
    pub const GET_COUNTRY_INFO: u8 = 7;
    pub const ENTER_USB: u8 = 8;
    pub const EPR_REQUEST: u8 = 9;
    pub const EPR_MODE: u8 = 10;
    pub const SOURCE_INFO: u8 = 11;
    pub const REVISION: u8 = 12;
    pub const VENDOR_DEFINED: u8 = 15;
}

pub mod ext {
    pub const SOURCE_CAP_EXT: u8 = 1;
    pub const STATUS: u8 = 2;
    pub const GET_BATTERY_CAP: u8 = 3;
    pub const GET_BATTERY_STATUS: u8 = 4;
    pub const BATTERY_CAP: u8 = 5;
    pub const GET_MANUFACTURER_INFO: u8 = 6;
    pub const MANUFACTURER_INFO: u8 = 7;
    pub const PPS_STATUS: u8 = 12;
    pub const SINK_CAP_EXT: u8 = 15;
    pub const EXTENDED_CONTROL: u8 = 16;
    pub const EPR_SOURCE_CAP: u8 = 17;
    pub const EPR_SINK_CAP: u8 = 18;
    pub const VENDOR_DEFINED_EXT: u8 = 30;
}

/// MaxExtendedMsgLen, MaxExtendedMsgChunkLen, MaxExtendedMsgLegacyLen (Table 6.74).
pub const MAX_EXT_LEN: usize = 260;
pub const MAX_CHUNK_LEN: usize = 26;
pub const MAX_LEGACY_LEN: usize = 26;

/// The Message Header (Table 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Hdr {
    pub ext: bool,
    pub ndo: u8,
    pub id: u8,
    /// Port Power Role (SOP) / Cable Plug (SOP', SOP'') : bit 8.
    pub b8: bool,
    pub rev: u8,
    /// Port Data Role (SOP): bit 5.
    pub drole: bool,
    pub mtype: u8,
}

impl Hdr {
    pub fn to_u16(self) -> u16 {
        (u16::from(self.ext) << 15) | (u16::from(self.ndo & 7) << 12) | (u16::from(self.id & 7) << 9) | (u16::from(self.b8) << 8) | (u16::from(self.rev & 3) << 6) | (u16::from(self.drole) << 5) | u16::from(self.mtype & 31)
    }
    pub fn from_u16(v: u16) -> Hdr {
        Hdr { ext: v >> 15 != 0, ndo: ((v >> 12) & 7) as u8, id: ((v >> 9) & 7) as u8, b8: (v >> 8) & 1 != 0, rev: ((v >> 6) & 3) as u8, drole: (v >> 5) & 1 != 0, mtype: (v & 31) as u8 }
    }
    pub fn is_control(&self) -> bool {
        !self.ext && self.ndo == 0
    }
    pub fn is_data(&self) -> bool {
        !self.ext && self.ndo > 0
    }
}

/// The Extended Message Header (Table 6.57).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct ExtHdr {
    pub chunked: bool,
    pub chunk_no: u8,
    pub req_chunk: bool,
    pub data_size: u16,
}

impl ExtHdr {
    pub fn to_u16(self) -> u16 {
        (u16::from(self.chunked) << 15) | (u16::from(self.chunk_no & 15) << 11) | (u16::from(self.req_chunk) << 10) | (self.data_size & 0x1ff)
    }
    pub fn from_u16(v: u16) -> ExtHdr {
        ExtHdr { chunked: v >> 15 != 0, chunk_no: ((v >> 11) & 15) as u8, req_chunk: (v >> 10) & 1 != 0, data_size: v & 0x1ff }
    }
}

/// A message as it travels in one packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub sop: Sop,
    pub hdr: Hdr,
    pub ext: Option<ExtHdr>,
    /// Data objects (a data message) or the bytes after the extended header (an extended message).
    pub objs: Vec<u32>,
    pub bytes: Vec<u8>,
}

impl Msg {
    pub fn control(sop: Sop, hdr: Hdr) -> Msg {
        Msg { sop, hdr: Hdr { ndo: 0, ext: false, ..hdr }, ext: None, objs: vec![], bytes: vec![] }
    }
    pub fn data(sop: Sop, hdr: Hdr, objs: Vec<u32>) -> Msg {
        Msg { sop, hdr: Hdr { ndo: objs.len() as u8, ext: false, ..hdr }, ext: None, objs, bytes: vec![] }
    }
    /// One packet of an extended message: `bytes` are the data bytes of this packet (a whole chunk when chunked).
    pub fn extended(sop: Sop, hdr: Hdr, eh: ExtHdr, bytes: Vec<u8>) -> Msg {
        let ndo = (bytes.len() + 2).div_ceil(4) as u8;
        Msg { sop, hdr: Hdr { ext: true, ndo, ..hdr }, ext: Some(eh), objs: vec![], bytes }
    }
    pub fn payload(&self) -> Vec<u8> {
        let mut v = self.hdr.to_u16().to_le_bytes().to_vec();
        if let Some(eh) = self.ext {
            v.extend_from_slice(&eh.to_u16().to_le_bytes());
            v.extend_from_slice(&self.bytes);
            while !(v.len() - 2).is_multiple_of(4) {
                v.push(0);
            }
        } else {
            for o in &self.objs {
                v.extend_from_slice(&o.to_le_bytes());
            }
        }
        v
    }
    /// Parse a received payload (without CRC). `None` when it is too short for what its header claims.
    pub fn parse(sop: Sop, p: &[u8]) -> Option<Msg> {
        if p.len() < 2 {
            return None;
        }
        let hdr = Hdr::from_u16(u16::from_le_bytes([p[0], p[1]]));
        if hdr.ext {
            if p.len() < 4 {
                return None;
            }
            let eh = ExtHdr::from_u16(u16::from_le_bytes([p[2], p[3]]));
            Some(Msg { sop, hdr, ext: Some(eh), objs: vec![], bytes: p[4..].to_vec() })
        } else {
            let n = hdr.ndo as usize;
            if p.len() != 2 + 4 * n {
                return None;
            }
            let objs = p[2..].chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
            Some(Msg { sop, hdr, ext: None, objs, bytes: vec![] })
        }
    }
    /// The extended header's chunk fits its message: size and number of data objects (Table 6.3).
    pub fn ext_consistent(&self) -> bool {
        match self.ext {
            None => true,
            Some(eh) => {
                !eh.chunked || self.hdr.ndo as usize == (self.bytes.len() + 2).div_ceil(4) || eh.req_chunk
            }
        }
    }
}

/// Split `data` into the chunks of an extended message of `mtype` (every chunk but the last MaxExtendedMsgChunkLen bytes, the last padded to a data object).
pub fn chunks(sop: Sop, hdr: Hdr, data: &[u8]) -> Vec<Msg> {
    let n = data.len().div_ceil(MAX_CHUNK_LEN).max(1);
    (0..n)
        .map(|i| {
            let c = &data[i * MAX_CHUNK_LEN..((i + 1) * MAX_CHUNK_LEN).min(data.len())];
            let mut b = c.to_vec();
            while !(b.len() + 2).is_multiple_of(4) {
                b.push(0);
            }
            Msg::extended(sop, hdr, ExtHdr { chunked: true, chunk_no: i as u8, req_chunk: false, data_size: data.len() as u16 }, b)
        })
        .collect()
}

/// The chunk request for chunk `n` of a message of `mtype`.
pub fn chunk_request(sop: Sop, hdr: Hdr, n: u8) -> Msg {
    Msg::extended(sop, hdr, ExtHdr { chunked: true, chunk_no: n, req_chunk: true, data_size: 0 }, vec![0, 0])
}

// ---- power data objects ------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pdo {
    /// Fixed supply: flags (bits 29..22 for the vSafe5V PDO), peak current, voltage in 50 mV, current in 10 mA.
    Fixed { flags: u8, peak: u8, mv50: u16, ma10: u16 },
    Battery { max_mv50: u16, min_mv50: u16, mw250: u16 },
    Variable { max_mv50: u16, min_mv50: u16, ma10: u16 },
    /// SPR PPS: PPS power limited, max / min voltage in 100 mV, current in 50 mA.
    Pps { limited: bool, max_mv100: u8, min_mv100: u8, ma50: u8 },
    /// SPR AVS: peak current, max current 9..15 V and 15..20 V in 10 mA.
    SprAvs { peak: u8, ma10_15v: u16, ma10_20v: u16 },
    /// EPR AVS: peak current, max / min voltage in 100 mV, PDP in W.
    EprAvs { peak: u8, max_mv100: u16, min_mv100: u8, pdp_w: u8 },
}

pub const PDO_FLAG_DRP: u8 = 1 << 7;
pub const PDO_FLAG_SUSPEND: u8 = 1 << 6;
pub const PDO_FLAG_UNCONSTRAINED: u8 = 1 << 5;
pub const PDO_FLAG_USB_COMMS: u8 = 1 << 4;
pub const PDO_FLAG_DRD: u8 = 1 << 3;
pub const PDO_FLAG_UNCHUNKED: u8 = 1 << 2;
pub const PDO_FLAG_EPR: u8 = 1 << 1;

impl Pdo {
    pub fn fixed(mv: u32, ma: u32) -> Pdo {
        Pdo::Fixed { flags: 0, peak: 0, mv50: (mv / 50) as u16, ma10: (ma / 10) as u16 }
    }
    pub fn to_u32(self) -> u32 {
        match self {
            Pdo::Fixed { flags, peak, mv50, ma10 } => (u32::from(flags) << 22) | (u32::from(peak & 3) << 20) | (u32::from(mv50 & 0x3ff) << 10) | u32::from(ma10 & 0x3ff),
            Pdo::Battery { max_mv50, min_mv50, mw250 } => (1 << 30) | (u32::from(max_mv50 & 0x3ff) << 20) | (u32::from(min_mv50 & 0x3ff) << 10) | u32::from(mw250 & 0x3ff),
            Pdo::Variable { max_mv50, min_mv50, ma10 } => (2 << 30) | (u32::from(max_mv50 & 0x3ff) << 20) | (u32::from(min_mv50 & 0x3ff) << 10) | u32::from(ma10 & 0x3ff),
            Pdo::Pps { limited, max_mv100, min_mv100, ma50 } => (3 << 30) | (u32::from(limited) << 27) | (u32::from(max_mv100) << 17) | (u32::from(min_mv100) << 8) | u32::from(ma50 & 0x7f),
            Pdo::SprAvs { peak, ma10_15v, ma10_20v } => (3 << 30) | (2 << 28) | (u32::from(peak & 3) << 26) | (u32::from(ma10_15v & 0x3ff) << 10) | u32::from(ma10_20v & 0x3ff),
            Pdo::EprAvs { peak, max_mv100, min_mv100, pdp_w } => (3 << 30) | (1 << 28) | (u32::from(peak & 3) << 26) | (u32::from(max_mv100 & 0x1ff) << 17) | (u32::from(min_mv100) << 8) | u32::from(pdp_w),
        }
    }
    pub fn from_u32(v: u32) -> Pdo {
        match v >> 30 {
            0 => Pdo::Fixed { flags: ((v >> 22) & 0xff) as u8, peak: ((v >> 20) & 3) as u8, mv50: ((v >> 10) & 0x3ff) as u16, ma10: (v & 0x3ff) as u16 },
            1 => Pdo::Battery { max_mv50: ((v >> 20) & 0x3ff) as u16, min_mv50: ((v >> 10) & 0x3ff) as u16, mw250: (v & 0x3ff) as u16 },
            2 => Pdo::Variable { max_mv50: ((v >> 20) & 0x3ff) as u16, min_mv50: ((v >> 10) & 0x3ff) as u16, ma10: (v & 0x3ff) as u16 },
            _ => match (v >> 28) & 3 {
                0 => Pdo::Pps { limited: (v >> 27) & 1 != 0, max_mv100: ((v >> 17) & 0xff) as u8, min_mv100: ((v >> 8) & 0xff) as u8, ma50: (v & 0x7f) as u8 },
                1 => Pdo::EprAvs { peak: ((v >> 26) & 3) as u8, max_mv100: ((v >> 17) & 0x1ff) as u16, min_mv100: ((v >> 8) & 0xff) as u8, pdp_w: (v & 0xff) as u8 },
                _ => Pdo::SprAvs { peak: ((v >> 26) & 3) as u8, ma10_15v: ((v >> 10) & 0x3ff) as u16, ma10_20v: (v & 0x3ff) as u16 },
            },
        }
    }
    pub fn is_apdo(self) -> bool {
        matches!(self, Pdo::Pps { .. } | Pdo::SprAvs { .. } | Pdo::EprAvs { .. })
    }
    /// The voltage of a fixed PDO in mV.
    pub fn fixed_mv(self) -> Option<u32> {
        if let Pdo::Fixed { mv50, .. } = self { Some(u32::from(mv50) * 50) } else { None }
    }
    /// Is the value of every field one the specification allows (Tables 6.10, 6.11, 6.12, 6.13, 6.15, 6.16)? `Err` names the first violated field.
    pub fn valid(self) -> Result<(), &'static str> {
        match self {
            Pdo::Fixed { mv50, ma10, .. } => {
                if ma10 > 500 {
                    return Err("fixed PDO current above 5 A (500 x 10 mA)");
                }
                if mv50 == 0 {
                    return Err("fixed PDO voltage 0");
                }
                Ok(())
            }
            Pdo::Battery { max_mv50, min_mv50, .. } | Pdo::Variable { max_mv50, min_mv50, .. } => {
                if min_mv50 > max_mv50 {
                    Err("minimum voltage above maximum voltage")
                } else {
                    Ok(())
                }
            }
            Pdo::Pps { max_mv100, min_mv100, ma50, .. } => {
                if !matches!(max_mv100, 110 | 160 | 210) {
                    Err("PPS maximum voltage not 11, 16 or 21 V")
                } else if !matches!(min_mv100, 33 | 50) {
                    Err("PPS minimum voltage not 3.3 or 5 V")
                } else if ma50 > 100 {
                    Err("PPS current above 5 A (100 x 50 mA)")
                } else {
                    Ok(())
                }
            }
            Pdo::SprAvs { ma10_15v, ma10_20v, .. } => {
                if ma10_15v > 500 || ma10_20v > 500 {
                    Err("SPR AVS current above 5 A")
                } else {
                    Ok(())
                }
            }
            Pdo::EprAvs { max_mv100, min_mv100, pdp_w, .. } => {
                if !matches!(max_mv100, 280 | 360 | 480) {
                    Err("EPR AVS maximum voltage not 28, 36 or 48 V")
                } else if min_mv100 != 150 {
                    Err("EPR AVS minimum voltage not 15 V")
                } else if pdp_w > 240 {
                    Err("EPR AVS PDP above 240 W")
                } else {
                    Ok(())
                }
            }
        }
    }
}

/// The ordering of the objects of a Source_Capabilities message (6.4.1.1): vSafe5V fixed first, fixed by voltage, battery by minimum voltage, variable by minimum voltage,
/// SPR AVS, PPS by maximum voltage; no two PDOs of the same type and voltage. `Err` names the violation.
pub fn source_cap_order(p: &[Pdo]) -> Result<(), &'static str> {
    if p.is_empty() || p.len() > 7 {
        return Err("a Source_Capabilities message carries 1 to 7 PDOs");
    }
    if p[0].fixed_mv() != Some(5000) {
        return Err("the first PDO is not the vSafe5V fixed supply");
    }
    let rank = |x: &Pdo| match x {
        Pdo::Fixed { .. } => 0,
        Pdo::Battery { .. } => 1,
        Pdo::Variable { .. } => 2,
        Pdo::SprAvs { .. } => 3,
        Pdo::Pps { .. } => 4,
        Pdo::EprAvs { .. } => 5,
    };
    let key = |x: &Pdo| match x {
        Pdo::Fixed { mv50, .. } => u32::from(*mv50),
        Pdo::Battery { min_mv50, .. } | Pdo::Variable { min_mv50, .. } => u32::from(*min_mv50),
        Pdo::Pps { max_mv100, .. } => u32::from(*max_mv100),
        _ => 0,
    };
    for w in p.windows(2) {
        if rank(&w[0]) > rank(&w[1]) {
            return Err("PDO types are not in the order fixed, battery, variable, AVS, PPS");
        }
        if rank(&w[0]) == rank(&w[1]) && key(&w[0]) >= key(&w[1]) {
            return Err("PDOs of one type are not in increasing voltage order or repeat a voltage");
        }
    }
    Ok(())
}

/// The ECN rules of a Source_Capabilities message (R3.3 Table 3-1 notes, 6.4.1.3.10): an SPR AVS APDO is offered whenever a PPS APDO is, only together with the 15 V fixed PDO, and
/// its Maximum Current fields equal the Maximum Current of the 15 V and 20 V fixed PDOs (the 20 V field is 0 when the Source has no 20 V fixed PDO). `Err` names the violation.
pub fn source_cap_ecn(p: &[Pdo]) -> Result<(), &'static str> {
    let fixed = |mv: u32| p.iter().find_map(|x| if let Pdo::Fixed { mv50, ma10, .. } = x { (u32::from(*mv50) * 50 == mv).then_some(*ma10) } else { None });
    let has_pps = p.iter().any(|x| matches!(x, Pdo::Pps { .. }));
    let avs = p.iter().find_map(|x| if let Pdo::SprAvs { ma10_15v, ma10_20v, .. } = x { Some((*ma10_15v, *ma10_20v)) } else { None });
    if has_pps && avs.is_none() {
        return Err("a PPS APDO without the SPR AVS APDO (required for a non-EPS Source that supports PPS)");
    }
    if let Some((a15, a20)) = avs {
        let Some(f15) = fixed(15000) else { return Err("an SPR AVS APDO without the 15 V fixed PDO") };
        if a15 != f15 {
            return Err("SPR AVS Maximum Current 15 V differs from the 15 V fixed PDO");
        }
        let want20 = fixed(20000).unwrap_or(0);
        if a20 != want20 {
            return Err("SPR AVS Maximum Current 20 V differs from the 20 V fixed PDO (0 without one)");
        }
    }
    Ok(())
}

// ---- request data objects ----------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Rdo {
    pub pos: u8,
    pub mismatch: bool,
    pub usb_comms: bool,
    pub no_suspend: bool,
    pub unchunked: bool,
    pub epr_capable: bool,
    /// Operating current (10 mA units) / operating power (250 mW) for fixed, variable, battery; for the APDOs the output voltage (`out_raw`: 20 mV units for a PPS, 25 mV units
    /// for an AVS) and the current (50 mA).
    pub op: u16,
    pub max_op: u16,
    pub out_raw: u16,
}

impl Rdo {
    pub fn fixed(pos: u8, ma10: u16) -> Rdo {
        Rdo { pos, op: ma10, max_op: ma10, ..Default::default() }
    }
    pub fn apdo(pos: u8, out_raw: u16, ma50: u16) -> Rdo {
        Rdo { pos, out_raw, op: ma50, ..Default::default() }
    }
    pub fn flags(&self) -> u32 {
        (u32::from(self.pos & 15) << 28)
            | (u32::from(self.mismatch) << 26)
            | (u32::from(self.usb_comms) << 25)
            | (u32::from(self.no_suspend) << 24)
            | (u32::from(self.unchunked) << 23)
            | (u32::from(self.epr_capable) << 22)
    }
    pub fn to_u32_fixed(&self) -> u32 {
        self.flags() | (u32::from(self.op & 0x3ff) << 10) | u32::from(self.max_op & 0x3ff)
    }
    pub fn to_u32_apdo(&self) -> u32 {
        self.flags() | (u32::from(self.out_raw & 0xfff) << 9) | u32::from(self.op & 0x7f)
    }
    pub fn from_u32(v: u32, apdo: bool) -> Rdo {
        let mut r = Rdo {
            pos: (v >> 28) as u8,
            mismatch: (v >> 26) & 1 != 0,
            usb_comms: (v >> 25) & 1 != 0,
            no_suspend: (v >> 24) & 1 != 0,
            unchunked: (v >> 23) & 1 != 0,
            epr_capable: (v >> 22) & 1 != 0,
            ..Default::default()
        };
        if apdo {
            r.out_raw = ((v >> 9) & 0xfff) as u16;
            r.op = (v & 0x7f) as u16;
        } else {
            r.op = ((v >> 10) & 0x3ff) as u16;
            r.max_op = (v & 0x3ff) as u16;
        }
        r
    }
}

/// Is `r` a legal request for `p`? `pdp_w` is the PDP of the EPR AVS PDO's source when it matters. `Err` names the violation.
pub fn rdo_valid(r: &Rdo, p: &Pdo) -> Result<(), &'static str> {
    match *p {
        Pdo::Fixed { ma10, .. } | Pdo::Variable { ma10, .. } => {
            if r.op > ma10 {
                Err("operating current above the maximum current of the PDO")
            } else if r.max_op != r.op {
                Err("maximum operating current is deprecated and has to equal the operating current")
            } else {
                Ok(())
            }
        }
        Pdo::Battery { mw250, .. } => {
            if r.op > mw250 {
                Err("operating power above the maximum power of the PDO")
            } else {
                Ok(())
            }
        }
        Pdo::Pps { max_mv100, min_mv100, ma50, .. } => {
            let mv = u32::from(r.out_raw) * 20;
            if mv < u32::from(min_mv100) * 100 || mv > u32::from(max_mv100) * 100 {
                Err("output voltage outside the PPS range")
            } else if r.op > u16::from(ma50) {
                Err("operating current above the PPS maximum current")
            } else {
                Ok(())
            }
        }
        Pdo::SprAvs { ma10_15v, ma10_20v, .. } => {
            let mv = u32::from(r.out_raw) * 25;
            if !(9000..=20000).contains(&mv) {
                return Err("output voltage outside 9 .. 20 V of the SPR AVS");
            }
            if r.out_raw & 3 != 0 {
                return Err("AVS output voltage not a multiple of 100 mV (bits 10..9 of the field are zero)");
            }
            let max = if mv <= 15000 { ma10_15v } else { ma10_20v };
            if u32::from(r.op) * 50 > u32::from(max) * 10 {
                Err("operating current above the SPR AVS maximum current")
            } else {
                Ok(())
            }
        }
        Pdo::EprAvs { max_mv100, min_mv100, pdp_w, .. } => {
            let mv = u32::from(r.out_raw) * 25;
            if mv < u32::from(min_mv100) * 100 || mv > u32::from(max_mv100) * 100 {
                return Err("output voltage outside the EPR AVS range");
            }
            if r.out_raw & 3 != 0 {
                return Err("AVS output voltage not a multiple of 100 mV (bits 10..9 of the field are zero)");
            }
            // Operating Current shall not exceed RoundDown(PDP / voltage) to 50 mA
            let max_ma = (u32::from(pdp_w) * 1_000_000 / mv.max(1)) / 50 * 50;
            if u32::from(r.op) * 50 > max_ma {
                Err("operating current above PDP / voltage of the EPR AVS")
            } else {
                Ok(())
            }
        }
    }
}

// ---- EPR mode, VDM ---------------------------------------------------------------------------------------------------------------

/// Extended_Control message types (Table 6.72).
pub mod ectl {
    pub const EPR_GET_SOURCE_CAP: u8 = 1;
    pub const EPR_GET_SINK_CAP: u8 = 2;
    pub const EPR_KEEP_ALIVE: u8 = 3;
    pub const EPR_KEEP_ALIVE_ACK: u8 = 4;
}

pub mod epr {
    pub const ENTER: u8 = 1;
    pub const ENTER_ACK: u8 = 2;
    pub const ENTER_SUCCEEDED: u8 = 3;
    pub const ENTER_FAILED: u8 = 4;
    pub const EXIT: u8 = 5;
}

pub fn eprmdo(action: u8, data: u8) -> u32 {
    (u32::from(action) << 24) | (u32::from(data) << 16)
}

pub mod svdm {
    pub const DISCOVER_IDENTITY: u8 = 1;
    pub const DISCOVER_SVIDS: u8 = 2;
    pub const DISCOVER_MODES: u8 = 3;
    pub const ENTER_MODE: u8 = 4;
    pub const EXIT_MODE: u8 = 5;
    pub const ATTENTION: u8 = 6;
    pub const REQ: u8 = 0;
    pub const ACK: u8 = 1;
    pub const NAK: u8 = 2;
    pub const BUSY: u8 = 3;
    pub const PD_SID: u16 = 0xFF00;
}

/// The Structured VDM Header (Table 6.33): SVID, version major (01b = 2.x) and minor (01b = 2.1), object position, command type, command.
pub fn svdm_hdr(svid: u16, major: u8, minor: u8, pos: u8, ctype: u8, cmd: u8) -> u32 {
    (u32::from(svid) << 16) | (1 << 15) | (u32::from(major & 3) << 13) | (u32::from(minor & 3) << 11) | (u32::from(pos & 7) << 8) | (u32::from(ctype & 3) << 6) | u32::from(cmd & 31)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Svdm {
    pub svid: u16,
    pub structured: bool,
    pub major: u8,
    pub minor: u8,
    pub pos: u8,
    pub ctype: u8,
    pub cmd: u8,
}

pub fn svdm_parse(h: u32) -> Svdm {
    Svdm { svid: (h >> 16) as u16, structured: (h >> 15) & 1 != 0, major: ((h >> 13) & 3) as u8, minor: ((h >> 11) & 3) as u8, pos: ((h >> 8) & 7) as u8, ctype: ((h >> 6) & 3) as u8, cmd: (h & 31) as u8 }
}
