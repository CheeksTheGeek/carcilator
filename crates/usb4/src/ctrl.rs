// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Control Packets of the configuration layer (USB4 6.4.2): Read / Write Request and Response, Notification, Notification Acknowledgement (plain and enhanced), Hot Plug Event,
//! Inter-Domain Request / Response. All are Transport Layer Packets with HopID 0 and SuppID 0; the PDF gives the type (a Request and its Response share the PDF and differ
//! in the CM bit of the Route String). The Route String and the CRC are in the payload (Table 6-1).

use crate::codec;
use crate::tlp::{HOP_CTRL, Tlp};

pub const PDF_READ: u8 = 1;
pub const PDF_WRITE: u8 = 2;
pub const PDF_NOTIF: u8 = 3;
pub const PDF_NOTIF_ACK: u8 = 4;
pub const PDF_HOTPLUG: u8 = 5;
pub const PDF_ID_REQ: u8 = 6;
pub const PDF_ID_RESP: u8 = 7;
pub const PDF_ENH_ACK: u8 = 8;

/// Configuration Space selector (CS field, Table 6-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cs {
    Path = 0,
    Adapter = 1,
    Router = 2,
    Counters = 3,
}

impl Cs {
    pub fn from_bits(b: u32) -> Cs {
        match b & 3 {
            0 => Cs::Path,
            1 => Cs::Adapter,
            2 => Cs::Router,
            _ => Cs::Counters,
        }
    }
}

/// Maximum number of DWs a Read or Write Request addresses (Table 6-2, 6-4).
pub const MAX_RW_DWS: u32 = 60;

/// The Route String (Figure 6-5): bit 63 CM, bits 62:56 reserved, 55:0 TopologyID (seven levels of 8 bits: reserved bits 7:6, Adapter Number bits 5:0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Route {
    pub cm: bool,
    pub rsvd: u8,
    pub topo: u64,
}

impl Route {
    pub fn high(&self) -> u32 {
        ((self.cm as u32) << 31) | ((self.rsvd as u32 & 0x7f) << 24) | ((self.topo >> 32) as u32 & 0x00ff_ffff)
    }

    pub fn low(&self) -> u32 {
        self.topo as u32
    }

    pub fn from_dws(h: u32, l: u32) -> Route {
        Route { cm: h >> 31 == 1, rsvd: ((h >> 24) & 0x7f) as u8, topo: (((h & 0x00ff_ffff) as u64) << 32) | l as u64 }
    }

    /// The TopologyID of the Router reached through the Lane 0 Adapters `path` (level 0 first): `[]` is the Host Router.
    pub fn to_router(path: &[u8]) -> Route {
        let mut t = 0u64;
        for (i, a) in path.iter().enumerate() {
            t |= (*a as u64 & 0x3f) << (8 * i);
        }
        Route { cm: false, rsvd: 0, topo: t }
    }

    /// The Adapter Number at `level` (0..=6).
    pub fn level(&self, level: usize) -> u8 {
        ((self.topo >> (8 * level)) & 0xff) as u8
    }

    /// Reserved bits of the 7 levels (bits 7:6 of every level byte) are zero.
    pub fn levels_clean(&self) -> bool {
        (0..7).all(|l| self.level(l) & 0xc0 == 0)
    }

    pub fn response(&self) -> Route {
        Route { cm: true, ..*self }
    }

    pub fn request(&self) -> Route {
        Route { cm: false, ..*self }
    }
}

/// Event codes of Notification Packets (Table 6-12).
pub mod ev {
    pub const ERR_CONN: u8 = 0;
    pub const ERR_LINK: u8 = 1;
    pub const ERR_ADDR: u8 = 2;
    pub const ERR_ADP: u8 = 4;
    pub const HP_ACK: u8 = 7;
    pub const ERR_ENUM: u8 = 8;
    pub const ERR_NUA: u8 = 9;
    pub const ERR_LEN: u8 = 11;
    pub const ERR_HEC: u8 = 12;
    pub const ERR_FC: u8 = 13;
    pub const ERR_PLUG: u8 = 14;
    pub const ERR_LOCK: u8 = 15;
    pub const DP_BW: u8 = 32;
    pub const ROP_CMPLT: u8 = 33;
    pub const POP_CMPLT: u8 = 34;
    pub const PCIE_WAKE: u8 = 35;
    pub const DP_CON_CHANGE: u8 = 36;
    pub const DPTX_DISCOVERY: u8 = 37;
    pub const LINK_RECOVERY: u8 = 38;
    pub const ASYM_LINK: u8 = 39;

    /// All defined event codes.
    pub const ALL: [u8; 20] = [0, 1, 2, 4, 7, 8, 9, 11, 12, 13, 14, 15, 32, 33, 34, 35, 36, 37, 38, 39];

    /// Events a Router expects a Notification Acknowledgment for (6.6).
    pub fn needs_ack(code: u8) -> bool {
        matches!(code, ERR_LINK | ERR_HEC | ERR_FC | ERR_PLUG | DP_BW | PCIE_WAKE | DP_CON_CHANGE | DPTX_DISCOVERY)
    }
}

/// A Control Packet body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    ReadReq { addr: u16, size: u8, adp: u8, cs: Cs, sn: u8 },
    ReadResp { addr: u16, size: u8, adp: u8, cs: Cs, sn: u8, data: Vec<u32> },
    WriteReq { addr: u16, size: u8, adp: u8, cs: Cs, sn: u8, data: Vec<u32> },
    WriteResp { addr: u16, size: u8, adp: u8, cs: Cs, sn: u8 },
    Notif { code: u8, info: u8, sq: bool, pg: u8 },
    NotifAck,
    EnhNotifAck { sq: bool },
    HotPlug { adp: u8, unplug: bool },
    IdReq { data: Vec<u32> },
    IdResp { data: Vec<u32> },
}

/// A Control Packet: Route String and body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ctrl {
    pub route: Route,
    pub body: Body,
}

fn dw3(addr: u16, size: u8, adp: u8, cs: Cs, sn: u8) -> u32 {
    (addr as u32 & 0x1fff) | ((size as u32 & 0x3f) << 13) | ((adp as u32 & 0x3f) << 19) | ((cs as u32) << 25) | ((sn as u32 & 3) << 27)
}

impl Ctrl {
    /// The PDF of the packet.
    pub fn pdf(&self) -> u8 {
        match self.body {
            Body::ReadReq { .. } | Body::ReadResp { .. } => PDF_READ,
            Body::WriteReq { .. } | Body::WriteResp { .. } => PDF_WRITE,
            Body::Notif { .. } => PDF_NOTIF,
            Body::NotifAck => PDF_NOTIF_ACK,
            Body::HotPlug { .. } => PDF_HOTPLUG,
            Body::IdReq { .. } => PDF_ID_REQ,
            Body::IdResp { .. } => PDF_ID_RESP,
            Body::EnhNotifAck { .. } => PDF_ENH_ACK,
        }
    }

    /// Payload DWs without the CRC.
    pub fn dws_no_crc(&self) -> Vec<u32> {
        let mut v = vec![self.route.high(), self.route.low()];
        match &self.body {
            Body::ReadReq { addr, size, adp, cs, sn } | Body::WriteResp { addr, size, adp, cs, sn } => v.push(dw3(*addr, *size, *adp, *cs, *sn)),
            Body::ReadResp { addr, size, adp, cs, sn, data } | Body::WriteReq { addr, size, adp, cs, sn, data } => {
                v.push(dw3(*addr, *size, *adp, *cs, *sn));
                v.extend_from_slice(data);
            }
            Body::Notif { code, info, sq, pg } => v.push(*code as u32 | ((*info as u32 & 0x3f) << 8) | ((*sq as u32) << 14) | ((*pg as u32 & 3) << 30)),
            Body::NotifAck => {}
            Body::EnhNotifAck { sq } => v.push(*sq as u32),
            Body::HotPlug { adp, unplug } => v.push((*adp as u32 & 0x3f) | ((*unplug as u32) << 31)),
            Body::IdReq { data } | Body::IdResp { data } => v.extend_from_slice(data),
        }
        v
    }

    /// The Transport Layer Packet (HopID 0, SuppID 0, the PDF of the type, payload with CRC).
    pub fn to_tlp(&self) -> Tlp {
        let mut v = self.dws_no_crc();
        v.push(codec::ctrl_crc(&v));
        let mut b = Vec::with_capacity(v.len() * 4);
        for w in v {
            b.extend_from_slice(&w.to_le_bytes());
        }
        Tlp::new(self.pdf(), false, HOP_CTRL, b)
    }

    /// The Length field a correct packet of this type has.
    pub fn expected_len(&self) -> usize {
        self.dws_no_crc().len() * 4 + 4
    }
}

/// A Control Packet decoded from a Transport Layer Packet, with what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decoded {
    pub ctrl: Option<Ctrl>,
    pub crc_ok: bool,
    /// The Length field matches the size the type and its size field imply (6.4.3.3 for a Write Request).
    pub len_ok: bool,
    /// Reserved fields are zero.
    pub rsvd_ok: bool,
    /// The payload DWs including the CRC.
    pub dws: Vec<u32>,
}

/// Decode the payload of a Transport Layer Packet with HopID 0. `from_cm` is the direction: a Request / the Hot Plug acknowledgement travel with CM = 0, Responses and Notifications with CM = 1,
/// which is how a Request and a Response of the same PDF are told apart.
pub fn decode(t: &Tlp) -> Decoded {
    let mut dws = vec![];
    for c in t.payload.chunks(4) {
        let mut b = [0u8; 4];
        b[..c.len()].copy_from_slice(c);
        dws.push(u32::from_le_bytes(b));
    }
    let bad = Decoded { ctrl: None, crc_ok: false, len_ok: false, rsvd_ok: true, dws: dws.clone() };
    if dws.len() < 3 || !t.payload.len().is_multiple_of(4) {
        return bad;
    }
    let n = dws.len();
    let crc_ok = codec::ctrl_crc(&dws[..n - 1]) == dws[n - 1];
    let route = Route::from_dws(dws[0], dws[1]);
    let mut rsvd_ok = route.rsvd == 0 && route.levels_clean();
    let body_dws = &dws[2..n - 1];
    let rw = |d: u32| ((d & 0x1fff) as u16, ((d >> 13) & 0x3f) as u8, ((d >> 19) & 0x3f) as u8, Cs::from_bits(d >> 25), ((d >> 27) & 3) as u8, d >> 29);
    let (body, len_ok) = match t.pdf {
        PDF_READ if !route.cm => match body_dws {
            [d] => {
                let (a, s, p, c, sn, r) = rw(*d);
                rsvd_ok &= r == 0;
                (Some(Body::ReadReq { addr: a, size: s, adp: p, cs: c, sn }), n == 4)
            }
            _ => (None, false),
        },
        PDF_READ => match body_dws.split_first() {
            Some((d, data)) => {
                let (a, s, p, c, sn, r) = rw(*d);
                rsvd_ok &= r == 0;
                (Some(Body::ReadResp { addr: a, size: s, adp: p, cs: c, sn, data: data.to_vec() }), data.len() == s as usize)
            }
            None => (None, false),
        },
        PDF_WRITE if !route.cm => match body_dws.split_first() {
            Some((d, data)) => {
                let (a, s, p, c, sn, r) = rw(*d);
                rsvd_ok &= r == 0;
                (Some(Body::WriteReq { addr: a, size: s, adp: p, cs: c, sn, data: data.to_vec() }), data.len() == s as usize)
            }
            None => (None, false),
        },
        PDF_WRITE => match body_dws {
            [d] => {
                let (a, s, p, c, sn, r) = rw(*d);
                rsvd_ok &= r == 0;
                (Some(Body::WriteResp { addr: a, size: s, adp: p, cs: c, sn }), n == 4)
            }
            _ => (None, false),
        },
        PDF_NOTIF => match body_dws {
            [d] => {
                rsvd_ok &= (d >> 15) & 0x7fff == 0;
                (Some(Body::Notif { code: (*d & 0xff) as u8, info: ((d >> 8) & 0x3f) as u8, sq: (d >> 14) & 1 == 1, pg: (d >> 30) as u8 }), n == 4)
            }
            _ => (None, false),
        },
        PDF_NOTIF_ACK => (if body_dws.is_empty() { Some(Body::NotifAck) } else { None }, n == 3),
        PDF_ENH_ACK => match body_dws {
            [d] => {
                rsvd_ok &= d >> 1 == 0;
                (Some(Body::EnhNotifAck { sq: d & 1 == 1 }), n == 4)
            }
            _ => (None, false),
        },
        PDF_HOTPLUG => match body_dws {
            [d] => {
                rsvd_ok &= (d >> 6) & 0x01ff_ffff == 0;
                (Some(Body::HotPlug { adp: (d & 0x3f) as u8, unplug: d >> 31 == 1 }), n == 4)
            }
            _ => (None, false),
        },
        PDF_ID_REQ => (Some(Body::IdReq { data: body_dws.to_vec() }), true),
        PDF_ID_RESP => (Some(Body::IdResp { data: body_dws.to_vec() }), true),
        _ => (None, false),
    };
    let ctrl = body.map(|b| Ctrl { route, body: b });
    let len_ok = len_ok && ctrl.as_ref().is_some_and(|c| c.expected_len() == t.payload.len());
    Decoded { ctrl, crc_ok, len_ok, rsvd_ok, dws }
}

/// A Hot Plug Acknowledgment Packet: a Notification with Event Code HP_ACK, Event Info the Adapter Number and PG = 10b (Hot Plug) or 11b (Hot Unplug) (Tables 6-6, 6-12).
pub fn hot_plug_ack(route: Route, adp: u8, unplug: bool) -> Ctrl {
    Ctrl { route: route.request(), body: Body::Notif { code: ev::HP_ACK, info: adp & 0x3f, sq: false, pg: if unplug { 3 } else { 2 } } }
}
