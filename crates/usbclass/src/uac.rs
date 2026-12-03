// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Audio Class: version 1.0 (`audio10.txt`, `frmts10.txt`), 2.0 (`Audio20_final.txt`) and 3.0 (the descriptor lengths and field
//! rules of `usbcts/UAC3-ComplianceTestSpec-v1.10.txt` 3.2.9, 3.2.10, 3.2.20, 3.2.24; the Audio 3.0 class text itself is not in the
//! specification set, so every 3.0 rule cites the compliance test that states it). A speaker function (AudioControl interface, one
//! AudioStreaming interface with an isochronous OUT endpoint and an asynchronous feedback endpoint), the descriptor validators, the
//! request / sample-rate / feedback checker and the host driver that sets the clock and streams a tone.
//!
//! Feedback value formats: USB 2.0 5.12.4.2 (`usb_20.txt`: 10.14 in three bytes at full speed, 16.16 in four bytes at high speed).

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::cdc::iface_desc;
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::{Cfg, Iface, T_CS_ENDPOINT, T_CS_INTERFACE};
use crate::xfer::{Ev, Pipe, R, Rate};
use periph::Violation;
use usb::desc::Setup;

pub const CLS_AUDIO: u8 = 1;
pub const SUB_AC: u8 = 1;
pub const SUB_AS: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ver {
    V1,
    V2,
    V3,
}

impl Ver {
    /// bInterfaceProtocol of the audio interfaces (IP_VERSION_02_00 = 20h, IP_VERSION_03_00 = 30h).
    pub fn proto(self) -> u8 {
        match self {
            Ver::V1 => 0,
            Ver::V2 => 0x20,
            Ver::V3 => 0x30,
        }
    }
    pub fn from_proto(p: u8) -> Option<Ver> {
        match p {
            0 => Some(Ver::V1),
            0x20 => Some(Ver::V2),
            0x30 => Some(Ver::V3),
            _ => None,
        }
    }
}

/// AudioControl descriptor subtypes.
pub mod ac {
    pub const HEADER: u8 = 1;
    pub const INPUT_TERMINAL: u8 = 2;
    pub const OUTPUT_TERMINAL: u8 = 3;
    pub const CLOCK_SOURCE_V2: u8 = 0x0A;
    pub const CLOCK_SOURCE_V3: u8 = 0x0B;
}

fn cs(sub: u8, p: &[u8]) -> Vec<u8> {
    let mut v = vec![(3 + p.len()) as u8, T_CS_INTERFACE, sub];
    v.extend_from_slice(p);
    v
}

pub fn uac_ifaces(cfg: &Cfg) -> Vec<&Iface> {
    cfg.ifaces.iter().filter(|f| f.class == CLS_AUDIO).collect()
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptor validation
// ---------------------------------------------------------------------------------------------------------------------------------

/// Entities of an AudioControl interface: (id, subtype, descriptor).
fn entities(f: &Iface) -> Vec<(u8, u8, &Vec<u8>)> {
    f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) != ac::HEADER).map(|d| (B(d).u8(3), B(d).u8(2), d)).collect()
}

fn expected_len(ver: Ver, sub: u8) -> Option<usize> {
    match (ver, sub) {
        (Ver::V1, ac::INPUT_TERMINAL) => Some(12),
        (Ver::V1, ac::OUTPUT_TERMINAL) => Some(9),
        (Ver::V2, ac::INPUT_TERMINAL) => Some(17),
        (Ver::V2, ac::OUTPUT_TERMINAL) => Some(12),
        (Ver::V2, ac::CLOCK_SOURCE_V2) => Some(8),
        (Ver::V3, ac::INPUT_TERMINAL) => Some(20),
        (Ver::V3, ac::OUTPUT_TERMINAL) => Some(19),
        (Ver::V3, ac::CLOCK_SOURCE_V3) => Some(12),
        _ => None,
    }
}

pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in uac_ifaces(cfg).into_iter().filter(|f| f.sub == SUB_AC && f.alt == 0) {
        let Some(ver) = Ver::from_proto(f.proto) else {
            vs.viol(Rule::UacHeader, format!("interface {}: bInterfaceProtocol {:#x}", f.num, f.proto));
            continue;
        };
        let hdrs: Vec<&Vec<u8>> = f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == ac::HEADER).collect();
        let Some(h) = hdrs.first() else {
            vs.viol(Rule::UacHeader, format!("interface {}: no AudioControl header descriptor", f.num));
            continue;
        };
        let x = B(h);
        let want_bcd = match ver {
            Ver::V1 => 0x0100,
            Ver::V2 => 0x0200,
            Ver::V3 => 0x0300,
        };
        match ver {
            Ver::V1 => {
                let n = usize::from(x.u8(7));
                if x.len() != 8 + n || x.u16(3) != want_bcd {
                    vs.viol(Rule::UacHeader, format!("interface {}: AudioControl header of {} bytes, bcdADC {:#06x}, {n} streaming interfaces", f.num, x.len(), x.u16(3)));
                }
            }
            Ver::V2 => {
                if x.len() != 9 || x.u16(3) != want_bcd {
                    vs.viol(Rule::UacHeader, format!("interface {}: AudioControl header of {} bytes, bcdADC {:#06x}", f.num, x.len(), x.u16(3)));
                }
            }
            Ver::V3 => {
                if x.len() != 10 {
                    vs.viol(Rule::UacHeader, format!("interface {}: AudioControl header of {} bytes (UAC3 CTS: wTotalLength ... bmControls)", f.num, x.len()));
                }
            }
        }
        // wTotalLength covers the header and every descriptor of the AudioControl interface that follows it
        let total: usize = f.extra.iter().map(|d| d.len()).sum();
        let wt = match ver {
            Ver::V1 => x.u16(5),
            Ver::V2 => x.u16(6),
            Ver::V3 => x.u16(4),
        };
        if usize::from(wt) != total {
            vs.viol(Rule::UacHeader, format!("interface {}: wTotalLength {wt}, the AudioControl descriptors are {total} bytes", f.num));
        }
        let ents = entities(f);
        let mut ids: Vec<u8> = ents.iter().map(|e| e.0).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        if ids.len() != n {
            vs.viol(Rule::UacEntity, format!("interface {}: entity IDs are not unique", f.num));
        }
        for (id, sub, d) in &ents {
            if let Some(l) = expected_len(ver, *sub)
                && d.len() != l
            {
                vs.viol(Rule::UacEntity, format!("entity {id} (subtype {sub:#x}) of {} bytes, {l} expected", d.len()));
            }
            if matches!((ver, *sub), (Ver::V2, ac::CLOCK_SOURCE_V2) | (Ver::V3, ac::CLOCK_SOURCE_V3)) {
                let (attr, ctl) = (B(d).u8(4), B(d).u8(5));
                if attr & 0xF8 != 0 && ver == Ver::V2 || attr & 0xFC != 0 && ver == Ver::V3 {
                    vs.viol(Rule::UacEntity, format!("clock source {id}: bmAttributes {attr:#x} has reserved bits set"));
                }
                if ver == Ver::V2 && ctl & 0xF0 != 0 {
                    vs.viol(Rule::UacEntity, format!("clock source {id}: bmControls {ctl:#x} has reserved bits set"));
                }
                if ver == Ver::V3 && attr & 1 == 0 && attr & 2 != 0 {
                    vs.viol(Rule::UacEntity, format!("clock source {id}: D1 set while D0 is clear (UAC3 CTS 3.2.20)"));
                }
            }
            // a terminal's clock and a unit's source refer to entities of the interface (v2: Output Terminal bSourceID at 7, bCSourceID at 8)
            if ver == Ver::V2 && *sub == ac::OUTPUT_TERMINAL {
                for r in [B(d).u8(7), B(d).u8(8)] {
                    if !ids.contains(&r) {
                        vs.viol(Rule::UacEntity, format!("output terminal {id}: refers to entity {r}, which does not exist"));
                    }
                }
            }
            if ver == Ver::V2 && *sub == ac::INPUT_TERMINAL && !ids.contains(&B(d).u8(7)) {
                vs.viol(Rule::UacEntity, format!("input terminal {id}: refers to clock {}, which does not exist", B(d).u8(7)));
            }
        }
    }
    // AudioStreaming interfaces
    for f in uac_ifaces(cfg).into_iter().filter(|f| f.sub == SUB_AS) {
        let Some(ver) = Ver::from_proto(f.proto) else {
            vs.viol(Rule::UacStream, format!("AudioStreaming interface {}: bInterfaceProtocol {:#x}", f.num, f.proto));
            continue;
        };
        if f.alt == 0 && !f.eps.is_empty() {
            vs.viol(Rule::UacStream, format!("AudioStreaming interface {}: alternate setting 0 has endpoints", f.num));
        }
        if f.alt == 0 {
            continue;
        }
        let Some(g) = f.extra.iter().find(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == 1) else {
            vs.viol(Rule::UacStream, format!("AudioStreaming interface {} alt {}: no AS_GENERAL descriptor", f.num, f.alt));
            continue;
        };
        let want = match ver {
            Ver::V1 => 7,
            Ver::V2 => 16,
            Ver::V3 => 23,
        };
        if g.len() != want {
            vs.viol(Rule::UacStream, format!("AudioStreaming interface {} alt {}: AS_GENERAL of {} bytes, {want} expected", f.num, f.alt, g.len()));
        }
        if ver == Ver::V3 && B(g).u32(4) & !0x3F != 0 {
            vs.viol(Rule::UacStream, "AS_GENERAL bmControls bits 31..6 are reserved (UAC3 CTS 3.2.24)".into());
        }
        // the terminal the stream is linked to, and the direction of the endpoint
        let link = B(g).u8(3);
        let ac_if = cfg.ifaces.iter().find(|a| a.class == CLS_AUDIO && a.sub == SUB_AC && a.alt == 0);
        if let (Some(a), Some(e)) = (ac_if, f.eps.iter().find(|e| e.ty() == 1 && (e.attr >> 4) & 3 != 1)) {
            let want_sub = if e.is_in() { ac::OUTPUT_TERMINAL } else { ac::INPUT_TERMINAL };
            let ok = entities(a).iter().any(|(id, s, _)| *id == link && *s == want_sub);
            if !ok {
                vs.viol(Rule::UacStream, format!("AudioStreaming interface {}: bTerminalLink {link} is not {} terminal", f.num, if e.is_in() { "an output" } else { "an input" }));
            }
        }
        // format type I
        let Some(ft) = f.extra.iter().find(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == 2) else {
            if ver != Ver::V3 {
                vs.viol(Rule::UacFormat, format!("AudioStreaming interface {} alt {}: no FORMAT_TYPE descriptor", f.num, f.alt));
            }
            continue;
        };
        let x = B(ft);
        match ver {
            Ver::V1 => {
                let n = usize::from(x.u8(7));
                let (sub, res) = (x.u8(5), x.u8(6));
                let want_len = if n == 0 { 14 } else { 8 + 3 * n };
                if x.len() != want_len || x.u8(3) != 1 || sub == 0 || u16::from(res) > u16::from(sub) * 8 {
                    vs.viol(Rule::UacFormat, format!("Format Type I descriptor {ft:02x?}"));
                }
            }
            Ver::V2 => {
                let (sub, res) = (x.u8(4), x.u8(5));
                if x.len() != 6 || x.u8(3) != 1 || sub == 0 || u16::from(res) > u16::from(sub) * 8 {
                    vs.viol(Rule::UacFormat, format!("Format Type I descriptor {ft:02x?}"));
                }
            }
            Ver::V3 => {}
        }
    }
    // isochronous audio endpoints: asynchronous data endpoints have a feedback endpoint (USB 2.0 5.12.4.2, UAC2 4.10.2.1)
    for f in uac_ifaces(cfg).into_iter().filter(|f| f.sub == SUB_AS && f.alt != 0) {
        let data = f.eps.iter().find(|e| e.ty() == 1 && (e.attr >> 4) & 3 == 0);
        let fb = f.eps.iter().find(|e| e.ty() == 1 && (e.attr >> 4) & 3 == 1);
        if let Some(d) = data {
            let asynchronous = (d.attr >> 2) & 3 == 1;
            if asynchronous && !d.is_in() && fb.is_none() {
                vs.viol(Rule::UacEndpoint, format!("AudioStreaming interface {}: asynchronous OUT endpoint without a feedback endpoint", f.num));
            }
            if d.extra_of(T_CS_ENDPOINT).count() != 1 {
                vs.viol(Rule::UacEndpoint, format!("AudioStreaming interface {}: {} class-specific endpoint descriptors", f.num, d.extra_of(T_CS_ENDPOINT).count()));
            }
        }
        if let Some(e) = fb
            && (!e.is_in() || (e.attr >> 2) & 3 != 0 || e.attr & 0xC0 != 0 || ![3, 4].contains(&(e.mps & 0x7FF)))
        {
            vs.viol(Rule::UacEndpoint, format!("AudioStreaming interface {}: feedback endpoint {:#x} attributes {:#x} wMaxPacketSize {}", f.num, e.addr, e.attr, e.mps));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the speaker function
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UacFault {
    #[default]
    None,
    /// GET_CUR of the sample rate returns something else than SET_CUR set (UAC-7).
    RateNotKept,
    /// The sample rate set is outside the GET_RANGE (UAC-7).
    OutOfRange,
    /// GET_RANGE with a wNumSubRanges that does not match its length (UAC-6).
    BadRange,
    /// The feedback value is a factor 2 off (UAC-8).
    FeedbackWrong,
    /// The feedback endpoint answers with the wrong number of bytes (UAC-8).
    FeedbackLength,
    /// Clock Valid returns 2 (UAC-6).
    ClockValidBad,
}

pub struct UacFn {
    pub ver: Ver,
    pub fault: UacFault,
    pub rate_hz: u32,
    pub alt: u8,
    pub hs: bool,
    pub rx_bytes: u64,
    pub packets: u64,
    pub rates: Vec<u32>,
    /// The class-specific data endpoint descriptor has bmAttributes D7 (MaxPacketsOnly) set (rule PKT-4).
    pub max_only: bool,
    /// At high speed the data endpoint has bInterval 1: a packet every microframe (rule PKT-5).
    pub uframe: bool,
    /// A high-bandwidth speaker (UAC2, high speed): one sampling frequency of 3.072 MHz, 384 audio frames (1536 bytes) per microframe on an
    /// endpoint with wMaxPacketSize 0C00h (two transactions of at most 1024 bytes).
    pub hb: bool,
}

impl UacFn {
    pub fn new(ver: Ver) -> UacFn {
        UacFn { ver, fault: UacFault::None, rate_hz: 48_000, alt: 0, hs: false, rx_bytes: 0, packets: 0, rates: vec![44_100, 48_000, 96_000], max_only: false, uframe: false, hb: false }
    }

    /// The high-bandwidth variant (see [`UacFn::hb`]).
    pub fn new_hb() -> UacFn {
        UacFn { rate_hz: 3_072_000, rates: vec![3_072_000], uframe: true, hb: true, hs: true, ..UacFn::new(Ver::V2) }
    }

    /// The configuration body with the variants of the function applied (MaxPacketsOnly, per-microframe service interval).
    fn body_variant(&self, rate: Rate) -> Vec<u8> {
        let mut v = UacFn::body_for(self.ver, rate, &self.rates);
        let hs = matches!(rate, Rate::Hs | Rate::Ss);
        let mut i = 0usize;
        while i + 2 <= v.len() {
            let l = usize::from(B(&v).u8(i));
            if l < 2 {
                break;
            }
            if B(&v).u8(i + 1) == 5 && B(&v).u8(i + 2) == 0x01 && self.uframe && hs && let Some(b) = v.get_mut(i + 6) {
                *b = 1;
            }
            if B(&v).u8(i + 1) == 5 && B(&v).u8(i + 2) == 0x01 && self.hb && hs && let Some(b) = v.get_mut(i + 5) {
                // wMaxPacketSize 0C00h: 1024 bytes and one additional transaction
                *b = 0x0C;
            }
            if B(&v).u8(i + 1) == 5 && B(&v).u8(i + 2) == 0x01 && self.hb && hs && let Some(b) = v.get_mut(i + 4) {
                *b = 0x00;
            }
            if B(&v).u8(i + 1) == T_CS_ENDPOINT && B(&v).u8(i + 2) == 1 && self.max_only && let Some(b) = v.get_mut(i + 3) {
                *b |= 0x80;
            }
            i += l;
        }
        v
    }

    /// Bytes of one audio frame (2 channels, 16 bit).
    pub const FRAME: usize = 4;

    pub fn body_for(ver: Ver, rate: Rate, rates: &[u32]) -> Vec<u8> {
        let hs = matches!(rate, Rate::Hs | Rate::Ss);
        let mut ac_body: Vec<u8> = Vec::new();
        let mut v = Vec::new();
        let mps_data = 4 * 98;
        match ver {
            Ver::V1 => {
                ac_body.extend(cs(ac::INPUT_TERMINAL, &[1, 1, 1, 0, 2, 3, 0, 0, 0]));
                ac_body.extend(cs(ac::OUTPUT_TERMINAL, &[2, 1, 3, 0, 1, 0]));
                let total = 8 + 1 + ac_body.len();
                v.extend(iface_desc(0, 0, 0, CLS_AUDIO, SUB_AC, 0));
                v.extend(cs(ac::HEADER, &[0, 1, total as u8, (total >> 8) as u8, 1, 1]));
                v.extend(ac_body);
                v.extend(iface_desc(1, 0, 0, CLS_AUDIO, SUB_AS, 0));
                v.extend(iface_desc(1, 1, 2, CLS_AUDIO, SUB_AS, 0));
                v.extend(cs(1, &[1, 1, 1, 0]));
                let mut ft = vec![1, 2, 2, 16, rates.len() as u8];
                for r in rates {
                    ft.extend_from_slice(&r.to_le_bytes()[..3]);
                }
                v.extend(cs(2, &ft));
                v.extend(vec![9, 5, 0x01, 0x05, mps_data as u8, (mps_data >> 8) as u8, 1, 0, 0x82]);
                v.extend(cs(1, &[0, 0, 0, 0]).into_iter().enumerate().map(|(i, b)| if i == 1 { T_CS_ENDPOINT } else { b }));
                v.extend(vec![9, 5, 0x82, 0x11, if hs { 4 } else { 3 }, 0, 1, if hs { 4 } else { 2 }, 0]);
            }
            Ver::V2 => {
                ac_body.extend(cs(ac::CLOCK_SOURCE_V2, &[4, 0x01, 0x03, 0, 0]));
                ac_body.extend(cs(ac::INPUT_TERMINAL, &[1, 1, 1, 0, 4, 2, 3, 0, 0, 0, 0, 0, 0, 0]));
                ac_body.extend(cs(ac::OUTPUT_TERMINAL, &[2, 1, 3, 0, 1, 4, 0, 0, 0]));
                let total = 9 + ac_body.len();
                v.extend(iface_desc(0, 0, 0, CLS_AUDIO, SUB_AC, 0x20));
                v.extend(cs(ac::HEADER, &[0, 2, 8, total as u8, (total >> 8) as u8, 0]));
                v.extend(ac_body);
                v.extend(iface_desc(1, 0, 0, CLS_AUDIO, SUB_AS, 0x20));
                v.extend(iface_desc(1, 1, 2, CLS_AUDIO, SUB_AS, 0x20));
                v.extend(cs(1, &[1, 0, 1, 1, 0, 0, 0, 2, 3, 0, 0, 0, 0]));
                v.extend(cs(2, &[1, 2, 16]));
                v.extend(vec![7, 5, 0x01, 0x05, mps_data as u8, (mps_data >> 8) as u8, if hs { 4 } else { 1 }]);
                v.extend(vec![8, T_CS_ENDPOINT, 1, 0, 0, 0, 0, 0]);
                v.extend(vec![7, 5, 0x82, 0x11, 4, 0, if hs { 4 } else { 1 }]);
            }
            Ver::V3 => {
                ac_body.extend(cs(ac::CLOCK_SOURCE_V3, &[4, 0x01, 0x01, 0, 0, 0, 0, 0, 0]));
                ac_body.extend(cs(ac::INPUT_TERMINAL, &[1, 1, 1, 0, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
                ac_body.extend(cs(ac::OUTPUT_TERMINAL, &[2, 1, 3, 0, 1, 4, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
                let total = 10 + ac_body.len();
                v.extend(iface_desc(0, 0, 0, CLS_AUDIO, SUB_AC, 0x30));
                v.extend(cs(ac::HEADER, &[1, total as u8, (total >> 8) as u8, 0, 0, 0, 0]));
                v.extend(ac_body);
                v.extend(iface_desc(1, 0, 0, CLS_AUDIO, SUB_AS, 0x30));
                v.extend(iface_desc(1, 1, 2, CLS_AUDIO, SUB_AS, 0x30));
                v.extend(cs(1, &[1, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 2, 16, 0, 0, 0]));
                v.extend(vec![7, 5, 0x01, 0x05, mps_data as u8, (mps_data >> 8) as u8, if hs { 4 } else { 1 }]);
                v.extend(vec![8, T_CS_ENDPOINT, 1, 0, 0, 0, 0, 0]);
                v.extend(vec![7, 5, 0x82, 0x11, 4, 0, if hs { 4 } else { 1 }]);
            }
        }
        v
    }

    /// The feedback value for the current rate: samples per frame in 10.14 (3 bytes, full speed) or 16.16 (4 bytes, high speed).
    fn feedback(&self) -> Vec<u8> {
        let spf = u64::from(self.rate_hz);
        if self.hs {
            let per_uframe = (spf << 16) / 8000;
            let v = if self.fault == UacFault::FeedbackWrong { per_uframe * 2 } else { per_uframe } as u32;
            let mut b = v.to_le_bytes().to_vec();
            if self.fault == UacFault::FeedbackLength {
                b.pop();
            }
            b
        } else {
            let v = ((spf << 14) / 1000) as u32;
            let v = if self.fault == UacFault::FeedbackWrong { v * 2 } else { v };
            let mut b = v.to_le_bytes()[..3].to_vec();
            if self.fault == UacFault::FeedbackLength {
                b.push(0);
            }
            b
        }
    }

    fn range_bytes(&self) -> Vec<u8> {
        let n = self.rates.len() as u16;
        let mut v = n.to_le_bytes().to_vec();
        for r in &self.rates {
            v.extend_from_slice(&r.to_le_bytes());
            v.extend_from_slice(&r.to_le_bytes());
            v.extend_from_slice(&0u32.to_le_bytes());
        }
        if self.fault == UacFault::BadRange {
            v.truncate(v.len() - 4);
        }
        v
    }
}

impl Function for UacFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (self.body_variant(rate), 2)
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        let entity = (s.w_index >> 8) as u8;
        let cn = (s.w_value >> 8) as u8;
        match self.ver {
            Ver::V1 => {
                // sampling frequency control of the isochronous endpoint (audio10 5.2.3.2.3.1): SET_CUR / GET_CUR, 3 bytes
                if s.bm_request_type & 0x1F == 2 && cn == 1 {
                    return match s.b_request {
                        0x01 if out.len() == 3 => {
                            let r = u32::from(B(out).u8(0)) | u32::from(B(out).u8(1)) << 8 | u32::from(B(out).u8(2)) << 16;
                            if self.rates.contains(&r) || self.fault == UacFault::OutOfRange {
                                self.rate_hz = r;
                                Ctl::Data(Vec::new())
                            } else {
                                Ctl::Stall
                            }
                        }
                        0x81 => {
                            let r = if self.fault == UacFault::RateNotKept { self.rate_hz + 1 } else { self.rate_hz };
                            Ctl::Data(r.to_le_bytes()[..3].to_vec())
                        }
                        _ => Ctl::Stall,
                    };
                }
                Ctl::Stall
            }
            Ver::V2 | Ver::V3 => {
                if s.bm_request_type & 0x1F != 1 || entity != 4 {
                    return Ctl::Stall;
                }
                match (s.b_request, cn) {
                    (0x01, 1) if out.len() == 4 => {
                        let r = B(out).u32(0);
                        if self.rates.contains(&r) || self.fault == UacFault::OutOfRange {
                            self.rate_hz = r;
                            Ctl::Data(Vec::new())
                        } else {
                            Ctl::Stall
                        }
                    }
                    (0x81, 1) => Ctl::Data((if self.fault == UacFault::RateNotKept { self.rate_hz + 1 } else { self.rate_hz }).to_le_bytes().to_vec()),
                    (0x82, 1) => Ctl::Data(self.range_bytes()),
                    (0x81, 2) => Ctl::Data(vec![if self.fault == UacFault::ClockValidBad { 2 } else { 1 }]),
                    _ => Ctl::Stall,
                }
            }
        }
    }
    fn set_alt(&mut self, iface: u8, alt: u8) -> bool {
        if iface == 0 {
            return alt == 0;
        }
        if alt > 1 {
            return false;
        }
        self.alt = alt;
        true
    }
    fn iso_out(&mut self, ep: u8, data: &[u8]) {
        if ep & 0xF == 1 && self.alt == 1 {
            self.rx_bytes += data.len() as u64;
            self.packets += 1;
        }
    }
    fn iso_in(&mut self, ep: u8) -> Option<Vec<u8>> {
        (ep & 0xF == 2 && self.alt == 1).then(|| self.feedback())
    }
    fn bulk_out(&mut self, _ep: u8, _sid: u16, _data: &[u8]) -> Out {
        Out::Stall
    }
    fn int_in(&mut self, _ep: u8) -> In {
        In::Stall
    }
    fn tick(&mut self, _ps: Ps) {}
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker
// ---------------------------------------------------------------------------------------------------------------------------------

pub struct UacCheck {
    vs: Vs,
    ver: Ver,
    clock: u8,
    as_if: u8,
    data_ep: u8,
    fb_ep: u8,
    mps: usize,
    hs: bool,
    alt: u8,
    range: Vec<(u32, u32, u32)>,
    set_rate: Option<u32>,
    cur: Option<u32>,
}

impl UacCheck {
    pub fn new(cfg: &Cfg, ver: Ver, hs: bool) -> UacCheck {
        UacCheck::new_for(cfg, ver, hs, None)
    }

    /// The checker of the AudioStreaming interface `num` (the first one with alternate setting 1 when `None`): a device with a speaker and a
    /// microphone has two.
    pub fn new_for(cfg: &Cfg, ver: Ver, hs: bool, num: Option<u8>) -> UacCheck {
        let a = cfg.ifaces.iter().find(|f| f.class == CLS_AUDIO && f.sub == SUB_AS && f.alt == 1 && num.is_none_or(|n| f.num == n));
        let clock = cfg
            .ifaces
            .iter()
            .filter(|f| f.class == CLS_AUDIO && f.sub == SUB_AC)
            .flat_map(|f| f.extra.iter())
            .find(|d| B(d).u8(1) == T_CS_INTERFACE && matches!(B(d).u8(2), ac::CLOCK_SOURCE_V2 | ac::CLOCK_SOURCE_V3) && ver != Ver::V1)
            .map_or(0, |d| B(d).u8(3));
        UacCheck {
            vs: Vs::default(),
            ver,
            clock,
            as_if: a.map_or(0, |f| f.num),
            data_ep: a.and_then(|f| f.eps.iter().find(|e| (e.attr >> 4) & 3 == 0)).map_or(0, |e| e.number()),
            fb_ep: a.and_then(|f| f.eps.iter().find(|e| (e.attr >> 4) & 3 == 1)).map_or(0, |e| e.number()),
            mps: a.and_then(|f| f.eps.iter().find(|e| (e.attr >> 4) & 3 == 0)).map_or(0, |e| usize::from(e.mps & 0x7FF) * (1 + if hs { usize::from((e.mps >> 11) & 3) } else { 0 })),
            hs,
            alt: 0,
            range: Vec::new(),
            set_rate: None,
            cur: None,
        }
    }

    fn ctl(&mut self, s: &Setup, out: &[u8], res: &R<Vec<u8>>) {
        let cn = (s.w_value >> 8) as u8;
        let entity = (s.w_index >> 8) as u8;
        if self.ver == Ver::V1 {
            if s.bm_request_type & 0x1F == 2 && cn == 1 && matches!(s.b_request, 0x01 | 0x81) {
                let set = s.b_request == 0x01;
                if s.w_length != 3 || (set && out.len() != 3) {
                    self.vs.viol(Rule::UacRequest, format!("sampling frequency control request with wLength {}", s.w_length));
                }
                if let Ok(d) = res
                    && !set
                {
                    let r = u32::from(B(d).u8(0)) | u32::from(B(d).u8(1)) << 8 | u32::from(B(d).u8(2)) << 16;
                    if d.len() != 3 {
                        self.vs.viol(Rule::UacRequest, format!("GET_CUR of the sampling frequency returned {} bytes", d.len()));
                    }
                    if let Some(w) = self.set_rate
                        && w != r
                    {
                        self.vs.viol(Rule::UacRate, format!("GET_CUR returned {r}, SET_CUR set {w}"));
                    }
                } else if set && res.is_ok() {
                    self.set_rate = Some(u32::from(B(out).u8(0)) | u32::from(B(out).u8(1)) << 8 | u32::from(B(out).u8(2)) << 16);
                }
            }
            return;
        }
        if s.bm_request_type & 0x1F != 1 || entity != self.clock {
            return;
        }
        match (s.b_request, cn) {
            (0x01, 1) => {
                if s.w_length != 4 || out.len() != 4 {
                    self.vs.viol(Rule::UacRequest, format!("SET_CUR of the clock frequency with wLength {}", s.w_length));
                } else if res.is_ok() {
                    let r = B(out).u32(0);
                    self.set_rate = Some(r);
                    if !self.range.is_empty() && !self.range.iter().any(|&(lo, hi, st)| r >= lo && r <= hi && (st == 0 || (r - lo) % st == 0)) {
                        self.vs.viol(Rule::UacRate, format!("SET_CUR accepted {r} Hz, which is outside the GET_RANGE subranges"));
                    }
                }
            }
            (0x81, 1) => {
                if let Ok(d) = res {
                    if d.len() != 4 {
                        self.vs.viol(Rule::UacRequest, format!("GET_CUR of the clock frequency returned {} bytes", d.len()));
                    }
                    let r = B(d).u32(0);
                    self.cur = Some(r);
                    if let Some(w) = self.set_rate
                        && w != r
                    {
                        self.vs.viol(Rule::UacRate, format!("GET_CUR returned {r}, SET_CUR set {w}"));
                    }
                }
            }
            (0x82, 1) => {
                if let Ok(d) = res {
                    let n = usize::from(B(d).u16(0));
                    if d.len() != 2 + 12 * n {
                        self.vs.viol(Rule::UacRequest, format!("GET_RANGE of {} bytes for wNumSubRanges {n}", d.len()));
                    } else {
                        self.range = (0..n).map(|k| (B(d).u32(2 + 12 * k), B(d).u32(6 + 12 * k), B(d).u32(10 + 12 * k))).collect();
                    }
                }
            }
            (0x81, 2) => {
                if let Ok(d) = res
                    && (d.len() != 1 || B(d).u8(0) > 1)
                {
                    self.vs.viol(Rule::UacRequest, format!("clock validity control returned {d:02x?}"));
                }
            }
            _ => {}
        }
    }

    fn feedback(&mut self, d: &[u8]) {
        let want_len = if self.hs { 4 } else { 3 };
        if d.len() != want_len {
            self.vs.viol(Rule::UacFeedback, format!("feedback value of {} bytes at {}", d.len(), if self.hs { "high speed (16.16)" } else { "full speed (10.14)" }));
            return;
        }
        let rate = u64::from(self.set_rate.or(self.cur).unwrap_or(48_000));
        let b = B(d);
        let (v, nominal) = if self.hs { (u64::from(b.u32(0)), (rate << 16) / 8000) } else { (u64::from(b.u16(0)) | u64::from(b.u8(2)) << 16, (rate << 14) / 1000) };
        // defined here: the value is the nominal samples per (micro)frame within 10%
        if v * 10 < nominal * 9 || v * 10 > nominal * 11 {
            self.vs.viol(Rule::UacFeedback, format!("feedback {v} for a nominal {nominal} at {rate} Hz"));
        }
    }
}

impl ClassCheck for UacCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res } => self.ctl(s, out, res),
            Ev::SetIf { iface, alt, res: Ok(()) } if *iface == self.as_if => self.alt = *alt,
            Ev::IsoIn { ep, res: Some(d) } if *ep & 0xF == self.fb_ep && self.alt != 0 => self.feedback(d),
            Ev::IsoOut { ep, data } if *ep & 0xF == self.data_ep && self.alt != 0 && (data.len() > self.mps || !data.len().is_multiple_of(UacFn::FRAME)) => {
                self.vs.viol(Rule::UacData, format!("isochronous packet of {} bytes (frame {} bytes, wMaxPacketSize {})", data.len(), UacFn::FRAME, self.mps));
            }
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host driver
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct UacRun {
    pub seed: u64,
    /// Host defect: 1 an isochronous packet that is not a whole number of frames (UAC-9), 2 a packet longer than wMaxPacketSize (UAC-9),
    /// 3 SET_CUR of the clock frequency with 3 data bytes (UAC-6), 4 SET_CUR of a rate outside the GET_RANGE (UAC-7 when the device accepts it),
    /// 5 a packet that is not padded to wMaxPacketSize on a MaxPacketsOnly endpoint (PKT-4), 6 a packet two frames too long for the
    /// service interval (PKT-5).
    pub hfault: u32,
    /// Drive the microphone (the AudioStreaming interface whose data endpoint is IN) instead of the speaker.
    pub capture: bool,
}

/// Stream a tone: choose a rate from GET_RANGE, SET_CUR, read it back, select the streaming alternate setting, send isochronous packets
/// whose size follows the rate (the fraction carried over), read the feedback value.
pub async fn uac_session<P: Pipe>(p: &mut P, o: &UacRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let a = cfg
        .ifaces
        .iter()
        .find(|f| f.class == CLS_AUDIO && f.sub == SUB_AS && f.alt == 1 && (o.capture == f.eps.iter().any(|e| (e.attr >> 4) & 3 == 0 && e.is_in()) || !f.eps.iter().any(|e| (e.attr >> 4) & 3 == 0)))
        .ok_or("no AudioStreaming interface")?;
    let ver = Ver::from_proto(a.proto).ok_or("unknown audio class version")?;
    let ep = a.eps.iter().find(|e| (e.attr >> 4) & 3 == 0).ok_or("no data endpoint")?;
    let fb = a.eps.iter().find(|e| (e.attr >> 4) & 3 == 1).map(|e| e.number());
    let mps = usize::from(ep.mps & 0x7FF) * (1 + if matches!(p.rate(), Rate::Hs | Rate::Ss) { usize::from((ep.mps >> 11) & 3) } else { 0 });
    let mut rng = Prng::new(o.seed);
    let rate;
    // a Type I format with exactly one discrete sampling frequency has nothing to select
    let fixed = a.extra_of(T_CS_INTERFACE).find(|d| B(d).u8(2) == 2 && B(d).u8(7) == 1).map(|d| B(d).u32(8) & 0xFF_FFFF);
    if ver == Ver::V1 && fixed.is_some() {
        rate = fixed.unwrap_or(48_000);
    } else if ver == Ver::V1 {
        let r = rng.pick(&[44_100u32, 48_000, 96_000]);
        let d = r.to_le_bytes()[..3].to_vec();
        p.control(Setup::new(0x22, 0x01, 0x0100, u16::from(ep.addr), 3), &d).await.map_err(|e| format!("SET_CUR sampling frequency: {e:?}"))?;
        let g = p.control(Setup::new(0xA2, 0x81, 0x0100, u16::from(ep.addr), 3), &[]).await.map_err(|e| format!("GET_CUR sampling frequency: {e:?}"))?;
        rate = u32::from(B(&g).u8(0)) | u32::from(B(&g).u8(1)) << 8 | u32::from(B(&g).u8(2)) << 16;
    } else {
        let clk: u16 = 4 << 8;
        let rg = p.control(Setup::new(0xA1, 0x82, 0x0100, clk, 2 + 12 * 8), &[]).await.map_err(|e| format!("GET_RANGE: {e:?}"))?;
        let n = usize::from(B(&rg).u16(0)).min(8);
        let r = if o.hfault == 4 { 12_345 } else if n > 0 { B(&rg).u32(2 + 12 * rng.below(n as u64) as usize) } else { 48_000 };
        let (len, data) = if o.hfault == 3 { (4, r.to_le_bytes()[..3].to_vec()) } else { (4, r.to_le_bytes().to_vec()) };
        p.control(Setup::new(0x21, 0x01, 0x0100, clk, len), &data).await.map_err(|e| format!("SET_CUR clock: {e:?}"))?;
        let g = p.control(Setup::new(0xA1, 0x81, 0x0100, clk, 4), &[]).await.map_err(|e| format!("GET_CUR clock: {e:?}"))?;
        rate = B(&g).u32(0);
        let v = p.control(Setup::new(0xA1, 0x81, 0x0200, clk, 1), &[]).await.map_err(|e| format!("clock valid: {e:?}"))?;
        if B(&v).u8(0) != 1 && o.hfault == 0 {
            return Err(format!("clock not valid: {v:02x?}"));
        }
    }
    p.set_interface(a.num, a.alt).await.map_err(|e| format!("SET_INTERFACE: {e:?}"))?;
    if o.capture {
        // the microphone: one isochronous IN transaction per service interval; the data is whatever the device captured
        let (mut got, mut bytes) = (0u32, 0u64);
        let per_s: u64 = (if matches!(p.rate(), Rate::Hs | Rate::Ss) { 8000u64 } else { 1000 }) >> (u32::from(ep.interval.clamp(1, 16)) - 1).min(20);
        for _ in 0..24u32 {
            // one transaction per service interval (the endpoint has one packet per interval; a second token in the same one gets nothing)
            p.wait(1_000_000_000_000 / per_s.max(1)).await;
            if let Some(d) = p.iso_in(ep.number()).await.map_err(|e| format!("iso IN: {e:?}"))? {
                got += u32::from(!d.is_empty());
                bytes += d.len() as u64;
            }
        }
        p.set_interface(a.num, 0).await.map_err(|e| format!("SET_INTERFACE 0: {e:?}"))?;
        if got == 0 {
            return Err("the microphone endpoint returned no data".into());
        }
        return Ok(format!("uac{} capture rate={rate} packets={got} bytes={bytes}", match ver { Ver::V1 => 1, Ver::V2 => 2, Ver::V3 => 3 }));
    }
    let (mut acc, mut sent, mut fbs) = (0u64, 0u64, 0u32);
    // packets per second: one per 2^(bInterval-1) (micro)frames
    let per_s: u64 = (if matches!(p.rate(), Rate::Hs | Rate::Ss) { 8000u64 } else { 1000 }) >> (u32::from(ep.interval.clamp(1, 16)) - 1).min(20);
    let per_s = per_s.max(1);
    let max_only = ep.extra_of(T_CS_ENDPOINT).next().is_some_and(|d| B(d).u8(3) & 0x80 != 0);
    for k in 0..24u32 {
        acc += u64::from(rate);
        let n = (acc / per_s) as usize;
        acc %= per_s;
        let cap = mps / UacFn::FRAME * UacFn::FRAME;
        let mut len = (n * UacFn::FRAME).min(cap);
        if max_only && o.hfault != 5 {
            len = cap;
        }
        if k == 5 && o.hfault == 6 {
            len = ((n + 2) * UacFn::FRAME).min(cap);
        }
        if k == 5 && o.hfault == 1 {
            len -= 1;
        }
        if k == 5 && o.hfault == 2 {
            len = mps + UacFn::FRAME;
        }
        let pkt: Vec<u8> = (0..len).map(|i| ((i as f64 * 0.05 + f64::from(k)).sin() * 100.0) as i8 as u8).collect();
        p.iso_out(ep.number(), &pkt).await.map_err(|e| format!("iso OUT: {e:?}"))?;
        sent += len as u64;
        if k % 4 == 3
            && let Some(f) = fb
            && let Ok(Some(_)) = p.iso_in(f).await
        {
            fbs += 1;
        }
    }
    Ok(format!("uac{} rate={rate} bytes={sent} feedback={fbs}", match ver { Ver::V1 => 1, Ver::V2 => 2, Ver::V3 => 3 }))
}

