// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CDC Ethernet Control Model (ECM 1.2, `ECM120.txt`) and Network Control Model (NCM 1.1, `NCM11_20260205.txt`): descriptor builders and
//! validators, the NTB16 / NTB32 codec with a bounded parser, the checker (descriptors, class requests, notifications, NTB headers,
//! NDPs, alignment, sequence numbers, sizes), device-side ECM / NCM functions (an Ethernet loopback) and the host drivers.
//!
//! Every parser here is bounded: at most [`MAX_DATAGRAMS`] datagram entries per NDP and one NDP chain step, offsets are checked
//! against the block length with `u64` arithmetic before they are used.

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::cdc::{CLS_COMM, CLS_DATA, ep_desc, fds, fsub, func, header_fd, iface_desc, ss_companion, union_fd};
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::Cfg;
use crate::xfer::{Ev, Pipe, R, Rate, XErr, class_if_in, class_if_out};
use periph::Violation;
use std::collections::VecDeque;
use usb::desc::Setup;

pub const SUB_ECM: u8 = 0x06;
pub const SUB_NCM: u8 = 0x0D;
pub const MAX_DATAGRAMS: usize = 1024;
pub const NTH16_SIG: u32 = 0x484D_434E;
pub const NTH32_SIG: u32 = 0x686D_636E;
pub const NDP16_SIG: u32 = 0x304D_434E;
pub const NDP32_SIG: u32 = 0x306D_636E;

pub mod nreq {
    pub const SET_ETHERNET_PACKET_FILTER: u8 = 0x43;
    pub const GET_NTB_PARAMETERS: u8 = 0x80;
    pub const GET_NTB_FORMAT: u8 = 0x83;
    pub const SET_NTB_FORMAT: u8 = 0x84;
    pub const GET_NTB_INPUT_SIZE: u8 = 0x85;
    pub const SET_NTB_INPUT_SIZE: u8 = 0x86;
}

/// The NTB Parameter Structure (NCM 1.1 Table 7-3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NtbParams {
    pub formats: u16,
    pub in_max: u32,
    pub in_div: u16,
    pub in_rem: u16,
    pub in_align: u16,
    pub out_max: u32,
    pub out_div: u16,
    pub out_rem: u16,
    pub out_align: u16,
    pub out_max_dgrams: u16,
}

impl NtbParams {
    pub fn model() -> NtbParams {
        NtbParams { formats: 3, in_max: 4096, in_div: 4, in_rem: 2, in_align: 4, out_max: 4096, out_div: 4, out_rem: 2, out_align: 4, out_max_dgrams: 8 }
    }
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = 28u16.to_le_bytes().to_vec();
        v.extend_from_slice(&self.formats.to_le_bytes());
        v.extend_from_slice(&self.in_max.to_le_bytes());
        v.extend_from_slice(&self.in_div.to_le_bytes());
        v.extend_from_slice(&self.in_rem.to_le_bytes());
        v.extend_from_slice(&self.in_align.to_le_bytes());
        v.extend_from_slice(&[0, 0]);
        v.extend_from_slice(&self.out_max.to_le_bytes());
        v.extend_from_slice(&self.out_div.to_le_bytes());
        v.extend_from_slice(&self.out_rem.to_le_bytes());
        v.extend_from_slice(&self.out_align.to_le_bytes());
        v.extend_from_slice(&self.out_max_dgrams.to_le_bytes());
        v
    }
    pub fn parse(d: &[u8]) -> NtbParams {
        let b = B(d);
        NtbParams { formats: b.u16(2), in_max: b.u32(4), in_div: b.u16(8), in_rem: b.u16(10), in_align: b.u16(12), out_max: b.u32(16), out_div: b.u16(20), out_rem: b.u16(22), out_align: b.u16(24), out_max_dgrams: b.u16(26) }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the NTB codec
// ---------------------------------------------------------------------------------------------------------------------------------

/// Build an NTB (NCM 3.2, 3.3): NTH, then the NDP at the first aligned offset, then the datagrams each placed so that the offset of its
/// payload (after the 14-byte Ethernet header) is `rem` modulo `div`.
pub fn build_ntb(fmt32: bool, seq: u16, datagrams: &[Vec<u8>], div: u16, rem: u16, ndp_align: u16, crc: bool) -> Vec<u8> {
    let hl: usize = if fmt32 { 16 } else { 12 };
    let es: usize = if fmt32 { 8 } else { 4 };
    let ndp_len = (if fmt32 { 16 } else { 8 }) + es * (datagrams.len() + 1);
    let al = usize::from(ndp_align.max(4));
    let ndp_at = hl.div_ceil(al) * al;
    let mut v = vec![0u8; ndp_at + ndp_len];
    let mut entries: Vec<(usize, usize)> = Vec::new();
    for d in datagrams {
        let mut at = v.len();
        if div > 1 {
            let (dv, rm) = (usize::from(div), usize::from(rem) % usize::from(div));
            at += (rm + dv - (at + 14) % dv) % dv;
        }
        v.resize(at, 0);
        v.extend_from_slice(d);
        entries.push((at, d.len()));
    }
    let total = v.len();
    let put16 = |v: &mut Vec<u8>, at: usize, x: u16| v.splice(at..at + 2, x.to_le_bytes()).for_each(drop);
    let put32 = |v: &mut Vec<u8>, at: usize, x: u32| v.splice(at..at + 4, x.to_le_bytes()).for_each(drop);
    if fmt32 {
        put32(&mut v, 0, NTH32_SIG);
        put16(&mut v, 4, 16);
        put16(&mut v, 6, seq);
        put32(&mut v, 8, total as u32);
        put32(&mut v, 12, ndp_at as u32);
        put32(&mut v, ndp_at, if crc { 0x316D_636E } else { NDP32_SIG });
        put16(&mut v, ndp_at + 4, ndp_len as u16);
        for (k, (i, l)) in entries.iter().enumerate() {
            put32(&mut v, ndp_at + 16 + 8 * k, *i as u32);
            put32(&mut v, ndp_at + 20 + 8 * k, *l as u32);
        }
    } else {
        put32(&mut v, 0, NTH16_SIG);
        put16(&mut v, 4, 12);
        put16(&mut v, 6, seq);
        put16(&mut v, 8, total as u16);
        put16(&mut v, 10, ndp_at as u16);
        put32(&mut v, ndp_at, if crc { 0x314D_434E } else { NDP16_SIG });
        put16(&mut v, ndp_at + 4, ndp_len as u16);
        for (k, (i, l)) in entries.iter().enumerate() {
            put16(&mut v, ndp_at + 8 + 4 * k, *i as u16);
            put16(&mut v, ndp_at + 10 + 4 * k, *l as u16);
        }
    }
    v
}

/// What the parser found in an NTB.
#[derive(Clone, Debug, Default)]
pub struct Ntb {
    pub fmt32: bool,
    pub seq: u16,
    pub block_len: u32,
    pub ndp_index: u32,
    pub ndp_len: u16,
    pub crc: bool,
    /// (index, length) of every datagram.
    pub datagrams: Vec<(u32, u32)>,
    /// Rule and message of each problem found.
    pub issues: Vec<(Rule, String)>,
}

/// The datagram at `i` of `l` bytes, empty when it does not lie inside `d` (no arithmetic on the device's numbers can overflow).
fn dg(d: &[u8], i: u32, l: u32) -> Vec<u8> {
    d.get(i as usize..).and_then(|s| s.get(..l as usize)).unwrap_or(&[]).to_vec()
}

fn ok_range(i: u64, l: u64, total: usize) -> bool {
    i.checked_add(l).is_some_and(|e| e <= total as u64)
}

/// Parse and judge an NTB (NCM 3.2 .. 3.4). `max` is the size limit in force, `params` the alignment constraints of the pipe.
pub fn parse_ntb(d: &[u8], max: u32, div: u16, rem: u16, ndp_align: u16) -> Ntb {
    let b = B(d);
    let mut n = Ntb::default();
    let sig = b.u32(0);
    n.fmt32 = sig == NTH32_SIG;
    if sig != NTH16_SIG && sig != NTH32_SIG {
        n.issues.push((Rule::NtbHeader, format!("NTH signature {sig:#x}")));
        return n;
    }
    let hl = if n.fmt32 { 16 } else { 12 };
    if usize::from(b.u16(4)) != hl {
        n.issues.push((Rule::NtbHeader, format!("wHeaderLength {}", b.u16(4))));
    }
    n.seq = b.u16(6);
    n.block_len = if n.fmt32 { b.u32(8) } else { u32::from(b.u16(8)) };
    n.ndp_index = if n.fmt32 { b.u32(12) } else { u32::from(b.u16(10)) };
    if n.block_len != 0 && n.block_len as usize != d.len() {
        n.issues.push((Rule::NtbHeader, format!("block length {} for a transfer of {} bytes", n.block_len, d.len())));
    }
    if d.len() as u64 > u64::from(max) {
        n.issues.push((Rule::NtbSize, format!("NTB of {} bytes, the limit is {max}", d.len())));
    }
    if n.ndp_index % 4 != 0 || (n.ndp_index as usize) < hl {
        n.issues.push((Rule::NtbHeader, format!("wNdpIndex {}", n.ndp_index)));
        return n;
    }
    if ndp_align > 1 && n.ndp_index % u32::from(ndp_align) != 0 {
        n.issues.push((Rule::NtbAlign, format!("NDP at {} is not aligned to {ndp_align}", n.ndp_index)));
    }
    let at = n.ndp_index as usize;
    let (hdr, es) = if n.fmt32 { (16usize, 8usize) } else { (8, 4) };
    if !ok_range(at as u64, hdr as u64, d.len()) {
        n.issues.push((Rule::NtbNdp, "the NDP starts outside the NTB".into()));
        return n;
    }
    let nsig = b.u32(at);
    let (s0, s1) = if n.fmt32 { (NDP32_SIG, 0x316D_636E) } else { (NDP16_SIG, 0x314D_434E) };
    n.crc = nsig == s1;
    if nsig != s0 && nsig != s1 {
        n.issues.push((Rule::NtbNdp, format!("NDP signature {nsig:#x}")));
        return n;
    }
    n.ndp_len = b.u16(at + 4);
    let nl = usize::from(n.ndp_len);
    if nl % es != 0 || nl < 2 * hdr || !ok_range(at as u64, nl as u64, d.len()) {
        n.issues.push((Rule::NtbNdp, format!("NDP wLength {nl}")));
        return n;
    }
    let entries = ((nl - hdr) / es).min(MAX_DATAGRAMS + 1);
    let mut terminated = false;
    for k in 0..entries {
        let p = at + hdr + k * es;
        let (i, l) = if n.fmt32 { (u64::from(b.u32(p)), u64::from(b.u32(p + 4))) } else { (u64::from(b.u16(p)), u64::from(b.u16(p + 2))) };
        if i == 0 && l == 0 {
            terminated = true;
            break;
        }
        if i < hl as u64 || !ok_range(i, l, d.len()) {
            n.issues.push((Rule::NtbNdp, format!("datagram {k} at {i} length {l} in an NTB of {} bytes", d.len())));
        }
        if l < 14 {
            n.issues.push((Rule::NtbNdp, format!("datagram {k} of {l} bytes is shorter than an Ethernet header")));
        }
        if div > 1 && (i + 14) % u64::from(div) != u64::from(rem) {
            n.issues.push((Rule::NtbAlign, format!("datagram {k} payload at {} is not {rem} mod {div}", i + 14)));
        }
        n.datagrams.push((i as u32, l as u32));
    }
    if !terminated && entries < MAX_DATAGRAMS + 1 {
        n.issues.push((Rule::NtbNdp, "the NDP has no terminating zero entry".into()));
    }
    n
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptors
// ---------------------------------------------------------------------------------------------------------------------------------

pub fn ethernet_fd(mac_str: u8, max_seg: u16) -> Vec<u8> {
    let mut p = vec![mac_str];
    p.extend_from_slice(&0u32.to_le_bytes());
    p.extend_from_slice(&max_seg.to_le_bytes());
    p.extend_from_slice(&[0, 0, 0]);
    func(fsub::ETHERNET, &p)
}

pub fn ncm_fd(caps: u8) -> Vec<u8> {
    func(fsub::NCM, &[0x00, 0x01, caps])
}

pub fn net_ifaces(cfg: &Cfg) -> Vec<(u8, u8)> {
    cfg.ifaces.iter().filter(|f| f.class == CLS_COMM && f.alt == 0 && matches!(f.sub, SUB_ECM | SUB_NCM)).map(|f| (f.num, f.sub)).collect()
}

pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_COMM && matches!(f.sub, SUB_ECM | SUB_NCM)) {
        let eth = fds(f, fsub::ETHERNET);
        if eth.len() != 1 {
            vs.viol(Rule::EcmDesc, format!("interface {}: {} Ethernet Networking descriptors", f.num, eth.len()));
        }
        for d in eth {
            let x = B(d);
            if x.len() != 13 {
                vs.viol(Rule::EcmDesc, format!("interface {}: Ethernet Networking descriptor of {} bytes", f.num, x.len()));
            }
            if x.u8(3) == 0 {
                vs.viol(Rule::EcmDesc, format!("interface {}: iMACAddress is zero", f.num));
            }
            if x.u16(8) < 64 {
                vs.viol(Rule::EcmDesc, format!("interface {}: wMaxSegmentSize {}", f.num, x.u16(8)));
            }
        }
        if f.sub == SUB_NCM {
            let n = fds(f, fsub::NCM);
            if n.len() != 1 {
                vs.viol(Rule::NcmDesc, format!("interface {}: {} NCM Functional Descriptors", f.num, n.len()));
            }
            for d in n {
                if B(d).len() != 6 {
                    vs.viol(Rule::NcmDesc, format!("interface {}: NCM Functional Descriptor of {} bytes", f.num, B(d).len()));
                }
                if !matches!(B(d).u16(3), 0x0100 | 0x0110) {
                    vs.viol(Rule::NcmDesc, format!("interface {}: bcdNCMVersion {:#06x}", f.num, B(d).u16(3)));
                }
            }
            if !f.eps.iter().any(|e| e.is_in() && e.ty() == 3) {
                vs.viol(Rule::NcmDesc, format!("interface {}: no interrupt IN endpoint for the notifications", f.num));
            }
        }
        // the data interface: alternate setting 0 without endpoints, an alternate setting with a bulk IN and a bulk OUT
        let Some(u) = fds(f, fsub::UNION).first().map(|d| B(d).u8(4)) else { continue };
        let alts: Vec<_> = cfg.alts(u).collect();
        let a0 = alts.iter().find(|a| a.alt == 0);
        if a0.is_none_or(|a| !a.eps.is_empty()) {
            vs.viol(Rule::EcmData, format!("data interface {u}: alternate setting 0 has endpoints"));
        }
        if alts.iter().any(|a| a.eps.iter().any(|e| e.ty() == 2 && e.mps & 0x7FF == 0)) {
            vs.viol(Rule::EcmData, format!("data interface {u}: a bulk endpoint with wMaxPacketSize 0"));
        }
        let ok1 = alts.iter().any(|a| a.alt != 0 && a.eps.iter().any(|e| e.ty() == 2 && e.is_in()) && a.eps.iter().any(|e| e.ty() == 2 && !e.is_in()));
        if !ok1 {
            vs.viol(Rule::EcmData, format!("data interface {u}: no alternate setting with a bulk IN and a bulk OUT endpoint"));
        }
        if f.sub == SUB_NCM && alts.iter().any(|a| a.alt != 0 && a.proto != 0x01) {
            vs.viol(Rule::NcmDesc, format!("data interface {u}: bInterfaceProtocol is not 01h (Network Transfer Block)"));
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the checker
// ---------------------------------------------------------------------------------------------------------------------------------

pub struct NetCheck {
    vs: Vs,
    comm: u8,
    ncm: bool,
    data: u8,
    in_ep: u8,
    out_ep: u8,
    notif_ep: u8,
    params: Option<NtbParams>,
    fmt32: bool,
    in_size: Option<u32>,
    alt: u8,
    seq_in: Option<u16>,
    seq_out: Option<u16>,
    last_notif: Option<u8>,
}

impl NetCheck {
    pub fn new(cfg: &Cfg, comm: u8, sub: u8) -> NetCheck {
        let f = cfg.iface(comm, 0);
        let data = f.and_then(|f| fds(f, fsub::UNION).first().map(|d| B(d).u8(4))).unwrap_or(0);
        let d1 = cfg.alts(data).find(|a| a.alt != 0);
        NetCheck {
            vs: Vs::default(),
            comm,
            ncm: sub == SUB_NCM,
            data,
            in_ep: d1.and_then(|a| a.eps.iter().find(|e| e.is_in() && e.ty() == 2)).map_or(0, |e| e.number()),
            out_ep: d1.and_then(|a| a.eps.iter().find(|e| !e.is_in() && e.ty() == 2)).map_or(0, |e| e.number()),
            notif_ep: f.and_then(|f| f.eps.iter().find(|e| e.is_in() && e.ty() == 3)).map_or(0, |e| e.number()),
            params: None,
            fmt32: false,
            in_size: None,
            alt: 0,
            seq_in: None,
            seq_out: None,
            last_notif: None,
        }
    }

    fn ctl(&mut self, s: &Setup, out: &[u8], res: &R<Vec<u8>>) {
        if s.bm_request_type & 0x60 != 0x20 || s.w_index as u8 != self.comm {
            return;
        }
        match s.b_request {
            nreq::SET_ETHERNET_PACKET_FILTER => {
                if s.bm_request_type != 0x21 || s.w_length != 0 || s.w_value & 0xFFE0 != 0 {
                    self.vs.viol(Rule::EcmFilter, format!("SET_ETHERNET_PACKET_FILTER wValue {:#x} wLength {}", s.w_value, s.w_length));
                }
            }
            nreq::GET_NTB_PARAMETERS if self.ncm => {
                if s.bm_request_type != 0xA1 || s.w_value != 0 {
                    self.vs.viol(Rule::NcmRequest, format!("GET_NTB_PARAMETERS bmRequestType {:#x} wValue {}", s.bm_request_type, s.w_value));
                }
                match res {
                    Ok(d) => {
                        let p = NtbParams::parse(d);
                        let bad = d.len() != 28 || B(d).u16(0) != 28 || p.formats & 1 == 0 || p.in_max < 2048 || p.out_max < 2048 || !p.in_align.is_power_of_two() || p.in_align < 4 || !p.out_align.is_power_of_two() || p.out_align < 4 || B(d).u16(14) != 0 || (p.in_div != 0 && p.in_rem >= p.in_div) || (p.out_div != 0 && p.out_rem >= p.out_div);
                        if bad {
                            self.vs.viol(Rule::NcmParams, format!("NTB Parameter Structure {d:02x?}"));
                        }
                        self.params = Some(p);
                    }
                    Err(XErr::Stall) => self.vs.viol(Rule::NcmParams, "GET_NTB_PARAMETERS STALLed".into()),
                    Err(_) => {}
                }
            }
            nreq::SET_NTB_FORMAT if self.ncm => {
                if s.bm_request_type != 0x21 || s.w_value > 1 || s.w_length != 0 {
                    self.vs.viol(Rule::NcmRequest, format!("SET_NTB_FORMAT wValue {} wLength {}", s.w_value, s.w_length));
                } else if res.is_ok() {
                    self.fmt32 = s.w_value == 1;
                }
            }
            nreq::GET_NTB_FORMAT if self.ncm => {
                if s.bm_request_type != 0xA1 || s.w_length != 2 {
                    self.vs.viol(Rule::NcmRequest, format!("GET_NTB_FORMAT wLength {}", s.w_length));
                }
            }
            nreq::SET_NTB_INPUT_SIZE if self.ncm => {
                if s.bm_request_type != 0x21 || (s.w_length != 4 && s.w_length != 8) || out.len() != usize::from(s.w_length) {
                    self.vs.viol(Rule::NcmRequest, format!("SET_NTB_INPUT_SIZE wLength {} with {} data bytes", s.w_length, out.len()));
                } else if res.is_ok() {
                    self.in_size = Some(B(out).u32(0));
                }
            }
            nreq::GET_NTB_INPUT_SIZE if self.ncm => {
                if s.bm_request_type != 0xA1 || s.w_length < 4 {
                    self.vs.viol(Rule::NcmRequest, format!("GET_NTB_INPUT_SIZE wLength {}", s.w_length));
                }
                if let (Ok(d), Some(sz)) = (res, self.in_size)
                    && B(d).u32(0) != sz
                {
                    self.vs.viol(Rule::NtbSize, format!("GET_NTB_INPUT_SIZE returned {}, SET_NTB_INPUT_SIZE had set {sz}", B(d).u32(0)));
                }
            }
            _ => {}
        }
    }

    fn notif(&mut self, d: &[u8]) {
        let x = B(d);
        if x.len() < 8 {
            return;
        }
        let code = x.u8(1);
        if let Some(prev) = self.last_notif
            && prev == 0x00
            && code != 0x2A
        {
            self.vs.viol(Rule::NcmNotify, "NetworkConnection not followed by ConnectionSpeedChange".into());
        }
        if code == 0x2A && (x.u16(6) != 8 || x.len() != 16) {
            self.vs.viol(Rule::NcmNotify, format!("ConnectionSpeedChange of {} bytes (wLength {})", x.len(), x.u16(6)));
        }
        self.last_notif = Some(code);
    }

    fn ntb(&mut self, d: &[u8], is_in: bool) {
        let p = self.params.unwrap_or(NtbParams::model());
        let (max, div, rem, al) = if is_in { (self.in_size.unwrap_or(p.in_max), p.in_div, p.in_rem, p.in_align) } else { (p.out_max, p.out_div, p.out_rem, p.out_align) };
        let n = parse_ntb(d, max, div, rem, al);
        for (r, m) in &n.issues {
            self.vs.viol(*r, m.clone());
        }
        if n.fmt32 != self.fmt32 && n.issues.iter().all(|(r, _)| *r != Rule::NtbHeader) {
            self.vs.viol(Rule::NtbHeader, format!("an NTB{} in the {} format", if n.fmt32 { 32 } else { 16 }, if self.fmt32 { "NTB-32" } else { "NTB-16" }));
        }
        let last = if is_in { &mut self.seq_in } else { &mut self.seq_out };
        match *last {
            None => {
                if n.seq != 0 {
                    self.vs.viol(Rule::NtbSequence, format!("the first NTB has wSequence {}", n.seq));
                }
            }
            Some(s) => {
                if n.seq != s.wrapping_add(1) {
                    self.vs.viol(Rule::NtbSequence, format!("wSequence {} after {s}", n.seq));
                }
            }
        }
        *last = Some(n.seq);
    }
}

impl ClassCheck for NetCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res } => self.ctl(s, out, res),
            Ev::SetIf { iface, alt, res: Ok(()) } if *iface == self.data => {
                self.alt = *alt;
                self.seq_in = None;
                self.seq_out = None;
            }
            Ev::IntIn { ep, res: Ok(d) } if *ep & 0xF == self.notif_ep => self.notif(d),
            Ev::IntIn { ep, res: Err(XErr::Nak) } if self.ncm && *ep & 0xF == self.notif_ep && self.last_notif == Some(0x00) => {
                self.vs.viol(Rule::NcmNotify, "NetworkConnection was not followed by ConnectionSpeedChange".into());
                self.last_notif = None;
            }
            Ev::BulkIn { ep, res: Ok(d), .. } if self.ncm && self.alt != 0 && *ep & 0xF == self.in_ep => self.ntb(d, true),
            Ev::BulkOut { ep, data, .. } if self.ncm && self.alt != 0 && *ep & 0xF == self.out_ep => self.ntb(data, false),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the device-side functions
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NetFault {
    #[default]
    None,
    /// The first IN NTB has wSequence 1 (NCM-6).
    SeqStart,
    /// wBlockLength is one more than the transfer (NCM-3).
    BlockLength,
    /// The NDP has no terminating zero entry (NCM-4).
    NoTerminator,
    /// A datagram payload misaligned against the advertised divisor / remainder (NCM-5).
    Misaligned,
    /// The NTB is larger than the NTB input size set (NCM-9).
    TooBig,
    /// NetworkConnection without the ConnectionSpeedChange (NCM-8).
    NoSpeedChange,
    /// GET_NTB_PARAMETERS with bmNtbFormatsSupported bit 0 clear (NCM-2).
    NoNtb16,
    /// SET_ETHERNET_PACKET_FILTER STALLs is fine; a filter with a reserved bit is accepted (ECM-3 is a host rule): unused.
    GetInputSizeWrong,
}

pub struct NetFn {
    pub ncm: bool,
    pub fault: NetFault,
    pub params: NtbParams,
    pub in_size: u32,
    pub fmt32: bool,
    pub alt: u8,
    pub filter: u16,
    seq: u16,
    frames: VecDeque<Vec<u8>>,
    notifs: VecDeque<Vec<u8>>,
}

impl NetFn {
    pub fn new(ncm: bool) -> NetFn {
        let params = NtbParams::model();
        NetFn { ncm, fault: NetFault::None, params, in_size: params.in_max, fmt32: false, alt: 0, filter: 0, seq: 0, frames: VecDeque::new(), notifs: VecDeque::new() }
    }

    pub fn body_for(rate: Rate, ncm: bool) -> Vec<u8> {
        let mut v = iface_desc(0, 0, 1, CLS_COMM, if ncm { SUB_NCM } else { SUB_ECM }, 0);
        v.extend(header_fd(0x0110));
        v.extend(union_fd(0, &[1]));
        if ncm {
            v.extend(ncm_fd(0x00));
        }
        v.extend(ethernet_fd(4, 1514));
        v.extend(ep_desc(0x83, 3, 16, if rate == Rate::Fs { 16 } else { 8 }));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 16));
        }
        v.extend(iface_desc(1, 0, 0, CLS_DATA, 0, if ncm { 1 } else { 0 }));
        v.extend(iface_desc(1, 1, 2, CLS_DATA, 0, if ncm { 1 } else { 0 }));
        let m = crate::cdc::bulk_mps(rate);
        v.extend(ep_desc(0x82, 2, m, 0));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v.extend(ep_desc(0x02, 2, m, 0));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v
    }

    fn connect_notifs(&mut self) {
        self.notifs.push_back(vec![0xA1, 0x00, 1, 0, 0, 0, 0, 0]);
        if self.fault != NetFault::NoSpeedChange {
            let mut n = vec![0xA1, 0x2A, 0, 0, 0, 0, 8, 0];
            n.extend_from_slice(&1_000_000_000u32.to_le_bytes());
            n.extend_from_slice(&1_000_000_000u32.to_le_bytes());
            self.notifs.push_back(n);
        }
    }

    fn mac_string() -> String {
        "0123456789AB".into()
    }
}

impl Function for NetFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(CLS_COMM, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (NetFn::body_for(rate, self.ncm), 2)
    }
    fn strings(&self) -> Vec<String> {
        vec!["carc-models".into(), "usb class model".into(), "0123456789AB".into(), NetFn::mac_string()]
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        if s.w_index as u8 != 0 {
            return Ctl::Stall;
        }
        match (s.bm_request_type, s.b_request) {
            (0x21, nreq::SET_ETHERNET_PACKET_FILTER) if s.w_length == 0 => {
                self.filter = s.w_value;
                Ctl::Data(Vec::new())
            }
            (0xA1, nreq::GET_NTB_PARAMETERS) if self.ncm => {
                let mut p = self.params;
                if self.fault == NetFault::NoNtb16 {
                    p.formats = 2;
                }
                Ctl::Data(p.bytes())
            }
            (0xA1, nreq::GET_NTB_FORMAT) if self.ncm => Ctl::Data(vec![u8::from(self.fmt32), 0]),
            (0x21, nreq::SET_NTB_FORMAT) if self.ncm && s.w_value <= 1 => {
                self.fmt32 = s.w_value == 1;
                Ctl::Data(Vec::new())
            }
            (0x21, nreq::SET_NTB_INPUT_SIZE) if self.ncm && out.len() >= 4 => {
                self.in_size = B(out).u32(0).clamp(2048, self.params.in_max);
                Ctl::Data(Vec::new())
            }
            (0xA1, nreq::GET_NTB_INPUT_SIZE) if self.ncm => {
                let v = if self.fault == NetFault::GetInputSizeWrong { self.in_size + 4 } else { self.in_size };
                Ctl::Data(v.to_le_bytes().to_vec())
            }
            _ => Ctl::Stall,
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
        self.seq = 0;
        if alt == 1 {
            self.connect_notifs();
        } else {
            self.frames.clear();
        }
        true
    }
    fn bulk_out(&mut self, ep: u8, _sid: u16, data: &[u8]) -> Out {
        if ep & 0xF != 2 || self.alt == 0 {
            return Out::Stall;
        }
        if self.ncm {
            let n = parse_ntb(data, self.params.out_max, 0, 0, 0);
            if !n.issues.is_empty() {
                return Out::Stall;
            }
            for (i, l) in n.datagrams {
                self.frames.push_back(dg(data, i, l));
            }
        } else {
            self.frames.push_back(data.to_vec());
        }
        Out::Ack
    }
    fn in_term(&self, _ep: u8) -> bool {
        true
    }
    fn bulk_in(&mut self, ep: u8, _sid: u16, max: usize) -> In {
        if ep & 0xF != 2 || self.alt == 0 {
            return In::Stall;
        }
        if self.frames.is_empty() {
            return In::Nak;
        }
        if !self.ncm {
            return self.frames.pop_front().map_or(In::Nak, |f| In::Data(f.into_iter().take(max).collect()));
        }
        // pack as many frames as fit the NTB input size
        let mut pack: Vec<Vec<u8>> = Vec::new();
        while let Some(f) = self.frames.front() {
            let mut trial = pack.clone();
            trial.push(f.clone());
            let t = build_ntb(self.fmt32, 0, &trial, self.params.in_div, self.params.in_rem, self.params.in_align, false);
            if t.len() as u32 > self.in_size && !pack.is_empty() {
                break;
            }
            pack = trial;
            self.frames.pop_front();
            if pack.len() >= 3 {
                break;
            }
        }
        let rem = if self.fault == NetFault::Misaligned { self.params.in_rem + 1 } else { self.params.in_rem };
        let seq = if self.fault == NetFault::SeqStart && self.seq == 0 { 1 } else { self.seq };
        let mut ntb = build_ntb(self.fmt32, seq, &pack, self.params.in_div, rem, self.params.in_align, false);
        self.seq = seq.wrapping_add(1);
        match self.fault {
            NetFault::BlockLength => {
                let l = u16::from_le_bytes([ntb.get(8).copied().unwrap_or(0), ntb.get(9).copied().unwrap_or(0)]) + 1;
                ntb.splice(8..10, l.to_le_bytes()).for_each(drop);
            }
            NetFault::NoTerminator => {
                // the NDP is one entry shorter: the zero entry that ends the sequence is outside it
                let at = usize::from(u16::from_le_bytes([ntb.get(10).copied().unwrap_or(0), ntb.get(11).copied().unwrap_or(0)]));
                let l = u16::from_le_bytes([ntb.get(at + 4).copied().unwrap_or(0), ntb.get(at + 5).copied().unwrap_or(0)]).saturating_sub(4);
                ntb.splice(at + 4..at + 6, l.to_le_bytes()).for_each(drop);
            }
            NetFault::TooBig => {
                ntb.resize(self.in_size as usize + 8, 0);
                let l = ntb.len() as u16;
                ntb.splice(8..10, l.to_le_bytes()).for_each(drop);
            }
            _ => {}
        }
        In::Data(ntb.into_iter().take(max).collect())
    }
    fn int_in(&mut self, ep: u8) -> In {
        if ep & 0xF != 3 {
            return In::Stall;
        }
        self.notifs.pop_front().map_or(In::Nak, In::Data)
    }
    fn reset(&mut self) {
        self.alt = 0;
        self.seq = 0;
        self.frames.clear();
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host-side drivers
// ---------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct NetRun {
    pub seed: u64,
    /// Host defect: 1 SET_ETHERNET_PACKET_FILTER with a reserved bit (ECM-3), 2 SET_NTB_FORMAT 2 (NCM-7), 3 an OUT NTB with a
    /// datagram misaligned (NCM-5), 4 an OUT NTB whose wSequence does not start at 0 (NCM-6), 5 SET_NTB_INPUT_SIZE with 5 data bytes
    /// (NCM-7), 6 an OUT NTB whose NDP has no terminator (NCM-4).
    pub hfault: u32,
}

/// An Ethernet frame with a recognisable pattern (destination, source, type 0x0800).
fn frame(rng: &mut Prng, len: usize) -> Vec<u8> {
    let mut f = vec![0x02, 0, 0, 0, 0, 1, 0x02, 0, 0, 0, 0, 2, 8, 0];
    f.extend(rng.bytes(len.saturating_sub(14)));
    f
}

async fn read_frames<P: Pipe>(p: &mut P, ep: u8, want: usize, ncm: bool, params: &NtbParams) -> Result<Vec<Vec<u8>>, String> {
    let mut got: Vec<Vec<u8>> = Vec::new();
    let mut idle = 0;
    while got.len() < want && idle < 30 {
        match p.bulk_in(ep, 0, params.in_max as usize + 64).await {
            Ok(d) => {
                idle = 0;
                if ncm {
                    let n = parse_ntb(&d, params.in_max, 0, 0, 0);
                    for (i, l) in n.datagrams {
                        got.push(dg(&d, i, l));
                    }
                } else {
                    got.push(d);
                }
            }
            Err(XErr::Nak) => {
                idle += 1;
                p.wait(1_000_000_000).await;
            }
            Err(e) => return Err(format!("bulk IN: {e:?}")),
        }
    }
    Ok(got)
}

/// ECM / NCM session: parameters, alternate setting, notifications, Ethernet frames out and back.
pub async fn net_session<P: Pipe>(p: &mut P, o: &NetRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let (comm, sub) = *net_ifaces(&cfg).first().ok_or("no CDC ECM / NCM function in the configuration")?;
    let ncm = sub == SUB_NCM;
    let f = cfg.iface(comm, 0).ok_or("no comm interface")?;
    let data = fds(f, fsub::UNION).first().map(|d| B(d).u8(4)).ok_or("no union descriptor")?;
    let d1 = cfg.alts(data).find(|a| a.alt != 0).ok_or("no data alternate setting")?;
    let out_ep = d1.eps.iter().find(|e| !e.is_in() && e.ty() == 2).map_or(2, |e| e.number());
    let in_ep = d1.eps.iter().find(|e| e.is_in() && e.ty() == 2).map_or(2, |e| e.number());
    let mps = usize::from(d1.eps.iter().find(|e| e.ty() == 2).map_or(64, |e| e.mps & 0x7FF));
    if mps == 0 {
        return Err("a bulk endpoint of the data interface has wMaxPacketSize 0 (rule ECM-2)".into());
    }
    let notif = f.eps.iter().find(|e| e.is_in() && e.ty() == 3).map_or(3, |e| e.number());
    let ifc = u16::from(comm);
    let mut rng = Prng::new(o.seed);
    let filt = if o.hfault == 1 { 0x0021 } else { 0x000F };
    p.control(class_if_out(nreq::SET_ETHERNET_PACKET_FILTER, filt, ifc, 0), &[]).await.map_err(|e| format!("SET_ETHERNET_PACKET_FILTER: {e:?}"))?;
    let mut params = NtbParams::model();
    if ncm {
        let d = p.control(class_if_in(nreq::GET_NTB_PARAMETERS, 0, ifc, 28), &[]).await.map_err(|e| format!("GET_NTB_PARAMETERS: {e:?}"))?;
        params = NtbParams::parse(&d);
        if o.hfault == 2 {
            let _ = p.control(class_if_out(nreq::SET_NTB_FORMAT, 2, ifc, 0), &[]).await;
        }
        if o.hfault == 5 {
            let _ = p.control(class_if_out(nreq::SET_NTB_INPUT_SIZE, 0, ifc, 4), &[0; 5]).await;
        }
        let sz = params.in_max.min(2048 + 512 * rng.below(4) as u32);
        p.control(class_if_out(nreq::SET_NTB_INPUT_SIZE, 0, ifc, 4), &sz.to_le_bytes()).await.map_err(|e| format!("SET_NTB_INPUT_SIZE: {e:?}"))?;
        let g = p.control(class_if_in(nreq::GET_NTB_INPUT_SIZE, 0, ifc, 4), &[]).await.map_err(|e| format!("GET_NTB_INPUT_SIZE: {e:?}"))?;
        if B(&g).u32(0) != sz {
            return Err(format!("GET_NTB_INPUT_SIZE returned {g:02x?}"));
        }
        params.in_max = sz;
    }
    p.set_interface(data, d1.alt).await.map_err(|e| format!("SET_INTERFACE: {e:?}"))?;
    let mut notifs = 0;
    for _ in 0..4 {
        match p.int_in(notif).await {
            Ok(_) => notifs += 1,
            Err(XErr::Nak) => break,
            Err(e) => return Err(format!("notification: {e:?}")),
        }
    }
    let mut sent = 0usize;
    let mut seq = if o.hfault == 4 { 7 } else { 0 };
    for _ in 0..3 {
        let n = rng.range(1, 3) as usize;
        let mut frames = Vec::new();
        for _ in 0..n {
            let mut l = rng.range(60, 400) as usize;
            if l.is_multiple_of(mps) {
                l += 1;
            }
            frames.push(frame(&mut rng, l));
        }
        let out = if ncm {
            let rem = if o.hfault == 3 { params.out_rem + 1 } else { params.out_rem };
            let mut ntb = build_ntb(false, seq, &frames, params.out_div, rem, params.out_align, false);
            if ntb.len().is_multiple_of(mps) {
                // one padding byte on the last datagram makes the NTB end in a short packet
                if let Some(f) = frames.last_mut() {
                    f.push(0);
                }
                ntb = build_ntb(false, seq, &frames, params.out_div, rem, params.out_align, false);
                if ntb.len().is_multiple_of(mps) {
                    return Err(format!("an NTB of {} bytes is a multiple of the packet size {mps} even after padding", ntb.len()));
                }
            }
            seq = seq.wrapping_add(1);
            if o.hfault == 6 {
                let at = usize::from(B(&ntb).u16(10));
                let l = B(&ntb).u16(at + 4).saturating_sub(4);
                ntb.splice(at + 4..at + 6, l.to_le_bytes()).for_each(drop);
            }
            ntb
        } else {
            frames.first().cloned().unwrap_or_default()
        };
        let sendn = if ncm { 1 } else { frames.len().min(1) };
        let _ = sendn;
        if ncm && out.len().is_multiple_of(mps) {
            return Err("an NTB that is a multiple of the packet size needs a zero-length packet the host model cannot send".into());
        }
        p.bulk_out(out_ep, 0, &out, true).await.map_err(|e| format!("bulk OUT: {e:?}"))?;
        let want = if ncm { frames.len() } else { 1 };
        let back = read_frames(p, in_ep, want, ncm, &params).await?;
        let expect: Vec<Vec<u8>> = if ncm { frames.clone() } else { frames.iter().take(1).cloned().collect() };
        if o.hfault == 0 && back != expect {
            return Err(format!("{} frames came back differently", expect.len()));
        }
        sent += expect.len();
    }
    Ok(format!("{} frames={sent} notifs={notifs}", if ncm { "ncm" } else { "ecm" }))
}
