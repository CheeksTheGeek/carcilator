// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The smaller device classes: Billboard (`USB_Billboard_Revision_1.2.2_-_CLEAN.txt`), USBTMC (`USBTMC_1_00.txt`), Still Image Capture /
//! MTP (`usb_still_img10.txt`, `MTPforUSB-IFv1.1.txt`: the PIMA 15740 generic container) and MBIM (`MBIM_v1_0_-_errata-1.txt`): descriptor
//! validators, message / container codecs with bounded parsers, checkers, device functions and host sessions.

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::cdc::{CLS_COMM, CLS_DATA, ep_desc, fds, fsub, func, header_fd, iface_desc, union_fd};
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::Cfg;
use crate::xfer::{Ev, Pipe, R, Rate, XErr};
use periph::Violation;
use std::collections::VecDeque;
use usb::desc::Setup;

// =================================================================================================================================
// Billboard
// =================================================================================================================================

pub const CLS_BB: u8 = 0x11;

/// A Billboard Capability descriptor (Billboard 1.2.2 Table 3-?: 44 + 4n bytes) for `modes` = (wSVID, mode, string index).
pub fn bb_cap(modes: &[(u16, u8, u8)], preferred: u8) -> Vec<u8> {
    let mut v = vec![(44 + 4 * modes.len()) as u8, 0x10, 0x0D, 1, modes.len() as u8, preferred, 0, 0x80];
    let mut cfgd = [0u8; 32];
    for k in 0..modes.len().min(16) {
        if let Some(b) = cfgd.get_mut(k / 4) {
            *b |= 0b01 << (2 * (k % 4));
        }
    }
    v.extend_from_slice(&cfgd);
    v.extend_from_slice(&[0x20, 0x01, 0, 0]);
    for (s, m, i) in modes {
        v.extend_from_slice(&s.to_le_bytes());
        v.extend_from_slice(&[*m, *i]);
    }
    v
}

pub fn bos(caps: &[Vec<u8>]) -> Vec<u8> {
    let total: usize = 5 + caps.iter().map(|c| c.len()).sum::<usize>();
    let mut v = vec![5, 0x0F, total as u8, (total >> 8) as u8, caps.len() as u8];
    for c in caps {
        v.extend_from_slice(c);
    }
    v
}

/// Judge a BOS descriptor for the Billboard capability rules.
pub fn validate_bos(d: &[u8], asked: usize, vs: &mut Vs) {
    let b = B(d);
    if d.len() < usize::from(b.u16(2)) && d.len() == asked && b.u8(1) == 0x0F && b.u8(0) == 5 {
        // a partial read (the host asked for the header only): judged when the whole descriptor has been read
        return;
    }
    if b.u8(0) != 5 || b.u8(1) != 0x0F || usize::from(b.u16(2)) != d.len() {
        vs.viol(Rule::BbBos, format!("BOS header {:02x?} for a descriptor of {} bytes", d.get(..5).unwrap_or(d), d.len()));
        return;
    }
    let mut i = 5;
    let mut seen = 0u8;
    while i < d.len() && seen < b.u8(4) {
        let l = usize::from(b.u8(i));
        if l < 3 || i + l > d.len() {
            vs.viol(Rule::BbBos, format!("device capability descriptor at {i} has bLength {l}"));
            return;
        }
        let c = b.sub(i, l);
        seen += 1;
        if c.u8(1) != 0x10 {
            vs.viol(Rule::BbBos, format!("descriptor type {:#x} in the BOS", c.u8(1)));
        } else if c.u8(2) == 0x0D {
            bb_capability(c.bytes(), vs);
        }
        i += l;
    }
    if seen != b.u8(4) {
        vs.viol(Rule::BbBos, format!("bNumDeviceCaps {} but {seen} capability descriptors", b.u8(4)));
    }
}

fn bb_capability(c: &[u8], vs: &mut Vs) {
    let b = B(c);
    let n = usize::from(b.u8(4));
    if n < 1 || c.len() != 44 + 4 * n {
        vs.viol(Rule::BbCap, format!("Billboard capability of {} bytes for {n} alternate modes", c.len()));
        return;
    }
    if b.u8(5) != 0xFF && usize::from(b.u8(5)) >= n {
        vs.viol(Rule::BbCap, format!("bPreferredAlternateMode {} with {n} modes", b.u8(5)));
    }
    if b.u16(6) & 0x7FF8 != 0 {
        vs.viol(Rule::BbCap, format!("VCONN power {:#06x} has reserved bits set", b.u16(6)));
    }
    for k in n..(n.max(1) + 16).min(128) {
        if (b.u8(8 + k / 4) >> (2 * (k % 4))) & 3 != 0 {
            vs.viol(Rule::BbCap, format!("bmConfigured state of the unused mode {k} is not zero"));
            break;
        }
    }
    if b.u8(41) != 0x01 {
        vs.viol(Rule::BbCap, format!("bcdBBVersion {:#06x}", b.u16(40)));
    }
    for k in 0..n {
        if b.u16(44 + 4 * k) == 0 {
            vs.viol(Rule::BbCap, format!("alternate mode {k} has wSVID 0"));
        }
    }
}

pub fn validate_bb_ifaces(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_BB) {
        if f.sub != 0 || f.proto != 0 || !f.eps.is_empty() {
            vs.viol(Rule::BbIface, format!("interface {}: subclass {} protocol {} with {} endpoints", f.num, f.sub, f.proto, f.eps.len()));
        }
    }
}

pub fn validate_bb_device(d: &[u8], vs: &mut Vs) {
    let b = B(d);
    if b.u8(4) == CLS_BB && (b.u8(5) != 0 || b.u8(6) != 0 || b.u16(2) < 0x0201) {
        vs.viol(Rule::BbIface, format!("Billboard device class with subclass {} protocol {} bcdUSB {:#06x}", b.u8(5), b.u8(6), b.u16(2)));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BbFault {
    #[default]
    None,
    /// Capability length one short (BB-2).
    BadLength,
    /// wTotalLength of the BOS wrong (BB-1).
    BadTotal,
    /// bPreferredAlternateMode beyond the modes (BB-2).
    BadPreferred,
    /// Subclass 1 on the interface (BB-3).
    BadSubclass,
}

pub struct BbFn {
    pub fault: BbFault,
}

impl BbFn {
    pub fn new() -> BbFn {
        BbFn { fault: BbFault::None }
    }
}

impl Default for BbFn {
    fn default() -> Self {
        BbFn::new()
    }
}

impl Function for BbFn {
    fn info(&self) -> DevInfo {
        DevInfo { class: CLS_BB, sub: 0, proto: 0, vid: 0x1209, pid: 0xB111, bcd_usb: 0x0210 }
    }
    fn body(&self, _rate: Rate) -> (Vec<u8>, u8) {
        (iface_desc(0, 0, 0, CLS_BB, if self.fault == BbFault::BadSubclass { 1 } else { 0 }, 0), 1)
    }
    fn bos(&self) -> Option<Vec<u8>> {
        let mut cap = bb_cap(&[(0xFF01, 1, 4), (0x8087, 2, 5)], if self.fault == BbFault::BadPreferred { 7 } else { 0 });
        if self.fault == BbFault::BadLength {
            cap.pop();
            if let Some(l) = cap.first_mut() {
                *l -= 1;
            }
        }
        let mut b = bos(&[cap]);
        if self.fault == BbFault::BadTotal {
            b.splice(2..3, [b.first().map_or(0, |_| 99)]).for_each(drop);
        }
        Some(b)
    }
    fn class_ctl(&mut self, _s: &Setup, _out: &[u8]) -> Ctl {
        Ctl::Stall
    }
}

pub struct BbCheck {
    vs: Vs,
}

impl ClassCheck for BbCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        if let Ev::Ctl { s, res: Ok(d), .. } = e
            && s.bm_request_type == 0x80
            && s.b_request == 6
            && s.w_value >> 8 == 0x0F
        {
            validate_bos(d, usize::from(s.w_length), &mut self.vs);
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

pub fn bb_check() -> BbCheck {
    BbCheck { vs: Vs::default() }
}

pub async fn bb_session<P: Pipe>(p: &mut P) -> Result<String, String> {
    let h = p.control(Setup::new(0x80, 6, 0x0F00, 0, 5), &[]).await.map_err(|e| format!("BOS header: {e:?}"))?;
    let total = B(&h).u16(2);
    let d = p.control(Setup::new(0x80, 6, 0x0F00, 0, total), &[]).await.map_err(|e| format!("BOS: {e:?}"))?;
    Ok(format!("billboard bos={} caps={}", d.len(), B(&d).u8(4)))
}

// =================================================================================================================================
// USBTMC
// =================================================================================================================================

pub const CLS_TMC: u8 = 0xFE;

/// A Bulk-OUT / Bulk-IN header (USBTMC 1.0 Table 1).
pub fn tmc_header(msg: u8, tag: u8, size: u32, attrs: u8, term: u8) -> Vec<u8> {
    let mut v = vec![msg, tag, !tag, 0];
    v.extend_from_slice(&size.to_le_bytes());
    v.extend_from_slice(&[attrs, term, 0, 0]);
    v
}

pub fn tmc_dev_dep_out(tag: u8, data: &[u8], eom: bool) -> Vec<u8> {
    let mut v = tmc_header(1, tag, data.len() as u32, u8::from(eom), 0);
    v.extend_from_slice(data);
    while !v.len().is_multiple_of(4) {
        v.push(0);
    }
    v
}

pub fn validate_tmc(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_TMC) {
        if f.sub != 3 || f.proto > 1 {
            vs.viol(Rule::TmcIface, format!("interface {}: subclass {} protocol {}", f.num, f.sub, f.proto));
        }
        if !f.eps.iter().any(|e| e.ty() == 2 && e.is_in()) || !f.eps.iter().any(|e| e.ty() == 2 && !e.is_in()) {
            vs.viol(Rule::TmcIface, format!("interface {}: needs a Bulk-OUT and a Bulk-IN endpoint", f.num));
        }
        if f.eps.iter().any(|e| e.ty() == 3 && !e.is_in()) || f.eps.len() > 3 {
            vs.viol(Rule::TmcIface, format!("interface {}: {} endpoints", f.num, f.eps.len()));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TmcFault {
    #[default]
    None,
    /// The Bulk-IN header carries another bTag (TMC-3).
    WrongTag,
    /// bTagInverse wrong in the Bulk-IN header (TMC-3).
    WrongInverse,
    /// GET_CAPABILITIES returns 23 bytes (TMC-4).
    ShortCaps,
    /// GET_CAPABILITIES with bcdUSBTMC 0x0200 (TMC-4).
    WrongBcd,
    /// The response is larger than the requested TransferSize (TMC-3).
    TooMuchData,
}

pub struct TmcFn {
    pub fault: TmcFault,
    msg: Vec<u8>,
    reply: Vec<u8>,
    pend: Option<(u8, u32)>,
}

impl TmcFn {
    pub fn new() -> TmcFn {
        TmcFn { fault: TmcFault::None, msg: Vec::new(), reply: Vec::new(), pend: None }
    }
}

impl Default for TmcFn {
    fn default() -> Self {
        TmcFn::new()
    }
}

impl Function for TmcFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        let m = crate::cdc::bulk_mps(rate);
        let mut v = iface_desc(0, 0, 2, CLS_TMC, 3, 0);
        v.extend(ep_desc(0x01, 2, m, 0));
        v.extend(ep_desc(0x81, 2, m, 0));
        (v, 1)
    }
    fn class_ctl(&mut self, s: &Setup, _out: &[u8]) -> Ctl {
        match (s.bm_request_type, s.b_request) {
            (0xA1, 7) if s.w_index as u8 == 0 => {
                let mut v = vec![1, 0, 0x00, 0x01, 0, 0];
                v.resize(24, 0);
                if self.fault == TmcFault::WrongBcd {
                    v.splice(2..4, [0x00, 0x02]).for_each(drop);
                }
                if self.fault == TmcFault::ShortCaps {
                    v.pop();
                }
                Ctl::Data(v)
            }
            _ => Ctl::Stall,
        }
    }
    fn bulk_out(&mut self, ep: u8, _sid: u16, data: &[u8]) -> Out {
        if ep & 0xF != 1 {
            return Out::Stall;
        }
        let b = B(data);
        match b.u8(0) {
            1 => {
                let n = (b.u32(4) as usize).min(data.len().saturating_sub(12));
                self.msg.extend_from_slice(data.get(12..12 + n).unwrap_or(&[]));
                if b.u8(8) & 1 != 0 {
                    self.reply = if self.msg.starts_with(b"*IDN?") { b"CARC,TMC,0001,1.0\n".to_vec() } else { self.msg.clone() };
                    self.msg.clear();
                }
            }
            2 => self.pend = Some((b.u8(1), b.u32(4))),
            _ => return Out::Stall,
        }
        Out::Ack
    }
    fn in_term(&self, _ep: u8) -> bool {
        true
    }
    fn bulk_in(&mut self, ep: u8, _sid: u16, _max: usize) -> In {
        if ep & 0xF != 1 {
            return In::Stall;
        }
        let Some((tag, size)) = self.pend.take() else { return In::Nak };
        let n = (size as usize).min(self.reply.len());
        let rest = self.reply.split_off(n);
        let data = std::mem::replace(&mut self.reply, rest);
        let eom = self.reply.is_empty();
        let mut data = data;
        if self.fault == TmcFault::TooMuchData {
            data.resize(size as usize + 4, b'x');
        }
        let mut h = tmc_header(2, if self.fault == TmcFault::WrongTag { tag.wrapping_add(1).max(1) } else { tag }, data.len() as u32, u8::from(eom), 0);
        if self.fault == TmcFault::WrongInverse {
            h.splice(2..3, [0x00]).for_each(drop);
        }
        h.extend(data);
        while !h.len().is_multiple_of(4) {
            h.push(0);
        }
        In::Data(h)
    }
}

pub struct TmcCheck {
    vs: Vs,
    out_ep: u8,
    in_ep: u8,
    last_tag: Option<u8>,
    req: Option<(u8, u32)>,
}

impl TmcCheck {
    pub fn new(cfg: &Cfg) -> TmcCheck {
        let f = cfg.ifaces.iter().find(|f| f.class == CLS_TMC && f.alt == 0);
        TmcCheck { vs: Vs::default(), out_ep: f.and_then(|f| f.eps.iter().find(|e| !e.is_in() && e.ty() == 2)).map_or(0, |e| e.number()), in_ep: f.and_then(|f| f.eps.iter().find(|e| e.is_in() && e.ty() == 2)).map_or(0, |e| e.number()), last_tag: None, req: None }
    }

    fn out(&mut self, d: &[u8]) {
        let b = B(d);
        if d.len() < 12 {
            self.vs.viol(Rule::TmcOutHeader, format!("Bulk-OUT transfer of {} bytes", d.len()));
            return;
        }
        let (msg, tag) = (b.u8(0), b.u8(1));
        if b.u8(2) != !tag || b.u8(3) != 0 {
            self.vs.viol(Rule::TmcOutHeader, format!("bTagInverse {:#x} for bTag {tag:#x}, reserved byte {:#x}", b.u8(2), b.u8(3)));
        }
        if tag == 0 || self.last_tag == Some(tag) {
            self.vs.viol(Rule::TmcTag, format!("bTag {tag} (previous {:?})", self.last_tag));
        }
        self.last_tag = Some(tag);
        match msg {
            1 => {
                let n = b.u32(4) as usize;
                if n == 0 || d.len() != 12usize.saturating_add(n.div_ceil(4).saturating_mul(4)) || b.u8(8) & 0xFE != 0 || b.sub(9, 3).bytes().iter().any(|x| *x != 0) {
                    self.vs.viol(Rule::TmcOutHeader, format!("DEV_DEP_MSG_OUT of {} bytes with TransferSize {n}, attributes {:#x}", d.len(), b.u8(8)));
                }
            }
            2 => {
                if d.len() != 12 || b.u32(4) == 0 || b.u8(8) & 0xFD != 0 || b.sub(10, 2).bytes().iter().any(|x| *x != 0) {
                    self.vs.viol(Rule::TmcOutHeader, format!("REQUEST_DEV_DEP_MSG_IN of {} bytes, TransferSize {}, attributes {:#x}", d.len(), b.u32(4), b.u8(8)));
                }
                self.req = Some((tag, b.u32(4)));
            }
            m => self.vs.viol(Rule::TmcOutHeader, format!("MsgID {m}")),
        }
    }

    fn inn(&mut self, d: &[u8]) {
        let Some((tag, size)) = self.req.take() else { return };
        let b = B(d);
        if d.len() < 12 || b.u8(0) != 2 || b.u8(1) != tag || b.u8(2) != !tag || b.u8(3) != 0 {
            self.vs.viol(Rule::TmcInHeader, format!("Bulk-IN header {:02x?} for the request with bTag {tag}", d.get(..d.len().min(12)).unwrap_or(&[])));
            return;
        }
        let n = b.u32(4);
        if n > size || d.len() < 12usize.saturating_add(n as usize) || b.u8(8) & 0xFC != 0 {
            self.vs.viol(Rule::TmcInHeader, format!("TransferSize {n} for a request of {size}, transfer of {} bytes, attributes {:#x}", d.len(), b.u8(8)));
        }
    }
}

impl ClassCheck for TmcCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::BulkOut { ep, data, .. } if *ep & 0xF == self.out_ep => self.out(data),
            Ev::BulkIn { ep, res: Ok(d), .. } if *ep & 0xF == self.in_ep => self.inn(d),
            Ev::Ctl { s, res: Ok(d), .. } if s.bm_request_type == 0xA1 && s.b_request == 7 => {
                let b = B(d);
                if d.len() != 24 || b.u8(0) != 1 || b.u16(2) != 0x0100 || b.sub(6, 18).bytes().iter().any(|x| *x != 0) {
                    self.vs.viol(Rule::TmcCaps, format!("GET_CAPABILITIES response of {} bytes: {:02x?}", d.len(), d.get(..d.len().min(8)).unwrap_or(&[])));
                }
            }
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

#[derive(Clone, Debug, Default)]
pub struct TmcRun {
    pub seed: u64,
    /// Host defect: 1 bTagInverse wrong (TMC-2), 2 the same bTag twice (TMC-5), 3 a DEV_DEP_MSG_OUT without alignment bytes (TMC-2).
    pub hfault: u32,
}

pub async fn tmc_session<P: Pipe>(p: &mut P, o: &TmcRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let f = cfg.ifaces.iter().find(|f| f.class == CLS_TMC).ok_or("no USBTMC interface")?;
    let out_ep = f.eps.iter().find(|e| !e.is_in() && e.ty() == 2).map_or(1, |e| e.number());
    let in_ep = f.eps.iter().find(|e| e.is_in() && e.ty() == 2).map_or(1, |e| e.number());
    let caps = p.control(Setup::new(0xA1, 7, 0, u16::from(f.num), 24), &[]).await.map_err(|e| format!("GET_CAPABILITIES: {e:?}"))?;
    let mut rng = Prng::new(o.seed);
    let mut tag = 1 + rng.below(100) as u8;
    let mut n = 0;
    for k in 0..3 {
        let msg: Vec<u8> = if k == 0 { b"*IDN?".to_vec() } else { (0..rng.range(1, 40)).map(|i| b'A' + (i % 26) as u8).collect() };
        let mut h = tmc_dev_dep_out(tag, &msg, true);
        if o.hfault == 1 && k == 0 {
            h.splice(2..3, [0]).for_each(drop);
        }
        if o.hfault == 3 && k == 0 {
            h.truncate(12 + msg.len());
        }
        p.bulk_out(out_ep, 0, &h, true).await.map_err(|e| format!("DEV_DEP_MSG_OUT: {e:?}"))?;
        if o.hfault != 2 || k != 0 {
            tag = tag.wrapping_add(1).max(1);
        }
        p.bulk_out(out_ep, 0, &tmc_header(2, tag, 64, 0, 0), true).await.map_err(|e| format!("REQUEST_DEV_DEP_MSG_IN: {e:?}"))?;
        let r = p.bulk_in(in_ep, 0, 512).await;
        match r {
            Ok(d) if d.len() >= 12 => n += d.len() - 12,
            Ok(_) | Err(XErr::Nak) => {}
            Err(e) => return Err(format!("Bulk-IN: {e:?}")),
        }
        tag = tag.wrapping_add(1).max(1);
    }
    Ok(format!("usbtmc bytes={n} caps={}", caps.len()))
}

// =================================================================================================================================
// Still Image Capture / MTP (PIMA 15740 generic container)
// =================================================================================================================================

pub const CLS_IMAGE: u8 = 6;

pub fn container(ty: u16, code: u16, tid: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = ((12 + payload.len()) as u32).to_le_bytes().to_vec();
    v.extend_from_slice(&ty.to_le_bytes());
    v.extend_from_slice(&code.to_le_bytes());
    v.extend_from_slice(&tid.to_le_bytes());
    v.extend_from_slice(payload);
    v
}

pub const OP_GET_DEVICE_INFO: u16 = 0x1001;
pub const OP_OPEN_SESSION: u16 = 0x1002;
pub const OP_CLOSE_SESSION: u16 = 0x1003;
pub const OP_GET_STORAGE_IDS: u16 = 0x1004;
pub const RC_OK: u16 = 0x2001;

pub fn validate_sic(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_IMAGE) {
        if f.sub != 1 || f.proto != 1 {
            vs.viol(Rule::SicIface, format!("interface {}: subclass {} protocol {}", f.num, f.sub, f.proto));
        }
        if !f.eps.iter().any(|e| e.ty() == 2 && e.is_in()) || !f.eps.iter().any(|e| e.ty() == 2 && !e.is_in()) || !f.eps.iter().any(|e| e.ty() == 3 && e.is_in()) {
            vs.viol(Rule::SicIface, format!("interface {}: needs Bulk-IN, Bulk-OUT and Interrupt-IN endpoints", f.num));
        }
    }
}

pub fn validate_sic_device(d: &[u8], vs: &mut Vs) {
    let b = B(d);
    if b.u8(4) == CLS_IMAGE && (b.u8(5) != 0 || b.u8(6) != 0) {
        vs.viol(Rule::SicIface, format!("device descriptor of class 6 with subclass {} protocol {}", b.u8(5), b.u8(6)));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SicFault {
    #[default]
    None,
    /// ContainerLength one more than the transfer (SIC-2).
    BadLength,
    /// ContainerType 5 (SIC-2).
    BadType,
    /// The Response carries another TransactionID (SIC-3).
    WrongTid,
    /// A Data container without the Response after it (SIC-3).
    NoResponse,
    /// The event container is 13 bytes (SIC-4).
    BadEvent,
}

pub struct SicFn {
    pub fault: SicFault,
    queue: VecDeque<Vec<u8>>,
    events: VecDeque<Vec<u8>>,
}

impl SicFn {
    pub fn new() -> SicFn {
        SicFn { fault: SicFault::None, queue: VecDeque::new(), events: VecDeque::new() }
    }
}

impl Default for SicFn {
    fn default() -> Self {
        SicFn::new()
    }
}

impl Function for SicFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(0, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        let m = crate::cdc::bulk_mps(rate);
        let mut v = iface_desc(0, 0, 3, CLS_IMAGE, 1, 1);
        v.extend(ep_desc(0x81, 2, m, 0));
        v.extend(ep_desc(0x01, 2, m, 0));
        // an event container is 12 to 24 bytes: one interrupt packet carries it (defined here)
        v.extend(ep_desc(0x82, 3, 24, 8));
        (v, 1)
    }
    fn class_ctl(&mut self, s: &Setup, _out: &[u8]) -> Ctl {
        // Get_Device_Status (still image 1.0): wLength 4, code 2001h
        if s.bm_request_type == 0xA1 && s.b_request == 0x67 {
            return Ctl::Data(vec![4, 0, 0x01, 0x20]);
        }
        Ctl::Stall
    }
    fn bulk_out(&mut self, ep: u8, _sid: u16, data: &[u8]) -> Out {
        if ep & 0xF != 1 {
            return Out::Stall;
        }
        let b = B(data);
        let (code, tid) = (b.u16(6), b.u32(8));
        let resp_tid = if self.fault == SicFault::WrongTid { tid + 1 } else { tid };
        let mut resp = container(3, RC_OK, resp_tid, &[]);
        match code {
            OP_GET_DEVICE_INFO | OP_GET_STORAGE_IDS => {
                let payload: Vec<u8> = if code == OP_GET_STORAGE_IDS { vec![1, 0, 0, 0, 1, 0, 1, 0] } else { (0..40).collect() };
                let mut d = container(2, code, tid, &payload);
                if self.fault == SicFault::BadLength {
                    d.splice(0..4, ((12 + payload.len() + 1) as u32).to_le_bytes()).for_each(drop);
                }
                if self.fault == SicFault::BadType {
                    d.splice(4..6, 5u16.to_le_bytes()).for_each(drop);
                }
                self.queue.push_back(d);
                if self.fault == SicFault::NoResponse {
                    resp.clear();
                }
            }
            OP_OPEN_SESSION => self.events.push_back(if self.fault == SicFault::BadEvent { container(4, 0x4008, 0, &[0]) } else { container(4, 0x4008, 0, &[]) }),
            _ => {}
        }
        if !resp.is_empty() {
            self.queue.push_back(resp);
        }
        Out::Ack
    }
    fn bulk_in(&mut self, ep: u8, _sid: u16, max: usize) -> In {
        if ep & 0xF != 1 {
            return In::Stall;
        }
        self.queue.pop_front().map_or(In::Nak, |d| In::Data(d.into_iter().take(max).collect()))
    }
    fn int_in(&mut self, ep: u8) -> In {
        if ep & 0xF != 2 {
            return In::Stall;
        }
        self.events.pop_front().map_or(In::Nak, In::Data)
    }
}

pub struct SicCheck {
    vs: Vs,
    out_ep: u8,
    in_ep: u8,
    int_ep: u8,
    cmd: Option<(u16, u32, bool)>,
}

impl SicCheck {
    pub fn new(cfg: &Cfg) -> SicCheck {
        let f = cfg.ifaces.iter().find(|f| f.class == CLS_IMAGE && f.alt == 0);
        let ep = |inn: bool, ty: u8| f.and_then(|f| f.eps.iter().find(|e| e.is_in() == inn && e.ty() == ty)).map_or(0, |e| e.number());
        SicCheck { vs: Vs::default(), out_ep: ep(false, 2), in_ep: ep(true, 2), int_ep: ep(true, 3), cmd: None }
    }

    fn generic(&mut self, d: &[u8], what: &str) -> Option<(u16, u16, u32)> {
        let b = B(d);
        if d.len() < 12 {
            self.vs.viol(Rule::SicContainer, format!("{what} container of {} bytes", d.len()));
            return None;
        }
        let (len, ty) = (b.u32(0), b.u16(4));
        if !(1..=4).contains(&ty) {
            self.vs.viol(Rule::SicContainer, format!("{what} ContainerType {ty}"));
        }
        if len as usize != d.len() && !(len == 0xFFFF_FFFF && ty == 2) {
            self.vs.viol(Rule::SicContainer, format!("{what} ContainerLength {len} for a transfer of {} bytes", d.len()));
        }
        Some((ty, b.u16(6), b.u32(8)))
    }

    fn command(&mut self, d: &[u8]) {
        let Some((ty, code, tid)) = self.generic(d, "command") else { return };
        if ty == 1 {
            if d.len() > 12 + 5 * 4 {
                self.vs.viol(Rule::SicContainer, format!("command with {} parameter bytes (at most 5 parameters)", d.len() - 12));
            }
            self.cmd = Some((code, tid, false));
        }
    }

    fn response(&mut self, d: &[u8]) {
        let Some((ty, code, tid)) = self.generic(d, "response") else { return };
        let Some((_, ctid, _)) = self.cmd else { return };
        if tid != ctid {
            self.vs.viol(Rule::SicPhase, format!("TransactionID {tid} in a {} container of transaction {ctid}", if ty == 2 { "data" } else { "response" }));
        }
        match ty {
            2 => {
                if let Some(c) = self.cmd.as_mut() {
                    c.2 = true;
                }
            }
            3 => {
                if !(0x2000..0x3000).contains(&code) {
                    self.vs.viol(Rule::SicPhase, format!("response code {code:#x}"));
                }
                self.cmd = None;
            }
            _ => {}
        }
    }
}

impl ClassCheck for SicCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::BulkOut { ep, data, .. } if *ep & 0xF == self.out_ep => self.command(data),
            Ev::BulkIn { ep, res: Ok(d), .. } if *ep & 0xF == self.in_ep => self.response(d),
            Ev::BulkIn { ep, res: Err(XErr::Nak), .. } if *ep & 0xF == self.in_ep => {
                if let Some((_, _, true)) = self.cmd {
                    self.vs.viol(Rule::SicPhase, "no Response container after the Data container".into());
                    self.cmd = None;
                }
            }
            Ev::IntIn { ep, res: Ok(d) } if *ep & 0xF == self.int_ep => {
                let b = B(d);
                if d.len() < 12 || d.len() > 24 || b.u16(4) != 4 || b.u32(0) as usize != d.len() || (d.len() - 12) % 4 != 0 {
                    self.vs.viol(Rule::SicEvent, format!("event container of {} bytes: {:02x?}", d.len(), d.get(..d.len().min(12)).unwrap_or(&[])));
                }
            }
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

pub async fn sic_session<P: Pipe>(p: &mut P) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let f = cfg.ifaces.iter().find(|f| f.class == CLS_IMAGE).ok_or("no still image interface")?;
    let out_ep = f.eps.iter().find(|e| !e.is_in() && e.ty() == 2).map_or(1, |e| e.number());
    let in_ep = f.eps.iter().find(|e| e.is_in() && e.ty() == 2).map_or(1, |e| e.number());
    let int_ep = f.eps.iter().find(|e| e.ty() == 3).map_or(2, |e| e.number());
    let mut got = 0;
    for (tid, op, par) in [(1u32, OP_OPEN_SESSION, vec![1u8, 0, 0, 0]), (2, OP_GET_DEVICE_INFO, vec![]), (3, OP_GET_STORAGE_IDS, vec![]), (4, OP_CLOSE_SESSION, vec![])] {
        p.bulk_out(out_ep, 0, &container(1, op, tid, &par), true).await.map_err(|e| format!("command: {e:?}"))?;
        for _ in 0..2 {
            match p.bulk_in(in_ep, 0, 512).await {
                Ok(d) => {
                    got += 1;
                    if B(&d).u16(4) == 3 {
                        break;
                    }
                }
                Err(XErr::Nak) => break,
                Err(e) => return Err(format!("bulk IN: {e:?}")),
            }
        }
    }
    let mut ev = 0;
    while let Ok(d) = p.int_in(int_ep).await {
        ev += usize::from(!d.is_empty());
    }
    let st = p.control(Setup::new(0xA1, 0x67, 0, u16::from(f.num), 4), &[]).await;
    Ok(format!("sic containers={got} events={ev} status={}", st.is_ok()))
}

// =================================================================================================================================
// MBIM
// =================================================================================================================================

pub const SUB_MBIM: u8 = 0x0E;

pub fn mbim_msg(ty: u32, tid: u32, payload: &[u8]) -> Vec<u8> {
    let mut v = ty.to_le_bytes().to_vec();
    v.extend_from_slice(&((12 + payload.len()) as u32).to_le_bytes());
    v.extend_from_slice(&tid.to_le_bytes());
    v.extend_from_slice(payload);
    v
}

pub const MBIM_OPEN: u32 = 1;
pub const MBIM_CLOSE: u32 = 2;
pub const MBIM_COMMAND: u32 = 3;
pub const MBIM_OPEN_DONE: u32 = 0x8000_0001;
pub const MBIM_CLOSE_DONE: u32 = 0x8000_0002;
pub const MBIM_COMMAND_DONE: u32 = 0x8000_0003;

pub fn validate_mbim(cfg: &Cfg, vs: &mut Vs) {
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_COMM && f.sub == SUB_MBIM) {
        let m = fds(f, fsub::MBIM);
        if m.len() != 1 {
            vs.viol(Rule::MbimDesc, format!("interface {}: {} MBIM functional descriptors", f.num, m.len()));
        }
        for d in m {
            let b = B(d);
            if b.len() != 12 || b.u16(3) != 0x0100 || b.u16(5) < 64 || b.u16(9) < 2048 {
                vs.viol(Rule::MbimDesc, format!("interface {}: MBIM functional descriptor {d:02x?}", f.num));
            }
        }
        if !f.eps.iter().any(|e| e.ty() == 3 && e.is_in()) {
            vs.viol(Rule::MbimDesc, format!("interface {}: no interrupt IN endpoint", f.num));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MbimFault {
    #[default]
    None,
    /// OPEN_DONE with another TransactionId (MBIM-3).
    WrongTid,
    /// OPEN_DONE one byte long in MessageLength (MBIM-2).
    BadLength,
    /// wMaxControlMessage below 64 (MBIM-1).
    SmallControl,
}

pub struct MbimFn {
    pub fault: MbimFault,
    resp: VecDeque<Vec<u8>>,
    notif: VecDeque<Vec<u8>>,
    open: bool,
}

impl MbimFn {
    pub fn new() -> MbimFn {
        MbimFn { fault: MbimFault::None, resp: VecDeque::new(), notif: VecDeque::new(), open: false }
    }
}

impl Default for MbimFn {
    fn default() -> Self {
        MbimFn::new()
    }
}

impl Function for MbimFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(CLS_COMM, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        let mut v = iface_desc(0, 0, 1, CLS_COMM, SUB_MBIM, 0);
        v.extend(header_fd(0x0110));
        v.extend(union_fd(0, &[1]));
        let wmax: u16 = if self.fault == MbimFault::SmallControl { 32 } else { 4096 };
        let mut p = vec![0x00, 0x01];
        p.extend_from_slice(&wmax.to_le_bytes());
        p.extend_from_slice(&[16, 128]);
        p.extend_from_slice(&2048u16.to_le_bytes());
        p.push(0);
        v.extend(func(fsub::MBIM, &p));
        v.extend(ep_desc(0x81, 3, 16, 8));
        v.extend(iface_desc(1, 0, 0, CLS_DATA, 0, 2));
        v.extend(iface_desc(1, 1, 2, CLS_DATA, 0, 2));
        let m = crate::cdc::bulk_mps(rate);
        v.extend(ep_desc(0x82, 2, m, 0));
        v.extend(ep_desc(0x02, 2, m, 0));
        (v, 2)
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        match (s.bm_request_type, s.b_request) {
            (0x21, 0) => {
                let b = B(out);
                let tid = b.u32(8);
                let mut r = match b.u32(0) {
                    MBIM_OPEN => {
                        self.open = true;
                        mbim_msg(MBIM_OPEN_DONE, if self.fault == MbimFault::WrongTid { tid + 1 } else { tid }, &[0, 0, 0, 0])
                    }
                    MBIM_CLOSE => {
                        self.open = false;
                        mbim_msg(MBIM_CLOSE_DONE, tid, &[0, 0, 0, 0])
                    }
                    MBIM_COMMAND if self.open => mbim_msg(MBIM_COMMAND_DONE, tid, &[0; 28]),
                    _ => mbim_msg(0x8000_0004, tid, &[2, 0, 0, 0]),
                };
                if self.fault == MbimFault::BadLength && b.u32(0) == MBIM_OPEN {
                    r.splice(4..8, 17u32.to_le_bytes()).for_each(drop);
                }
                self.resp.push_back(r);
                self.notif.push_back(vec![0xA1, 0x01, 0, 0, 0, 0, 0, 0]);
                Ctl::Data(Vec::new())
            }
            (0xA1, 1) => self.resp.pop_front().map_or(Ctl::Stall, Ctl::Data),
            _ => Ctl::Stall,
        }
    }
    fn int_in(&mut self, ep: u8) -> In {
        if ep & 0xF != 1 {
            return In::Stall;
        }
        self.notif.pop_front().map_or(In::Nak, In::Data)
    }
}

pub struct MbimCheck {
    vs: Vs,
    wmax: u16,
    open_tid: Option<u32>,
    open: bool,
    pending: Vec<(u32, u32)>,
}

impl MbimCheck {
    pub fn new(cfg: &Cfg) -> MbimCheck {
        let wmax = cfg.ifaces.iter().find(|f| f.class == CLS_COMM && f.sub == SUB_MBIM).and_then(|f| fds(f, fsub::MBIM).first().map(|d| B(d).u16(5))).unwrap_or(0);
        MbimCheck { vs: Vs::default(), wmax, open_tid: None, open: false, pending: Vec::new() }
    }

    fn host(&mut self, d: &[u8]) {
        let b = B(d);
        if d.len() < 12 {
            self.vs.viol(Rule::MbimMsg, format!("host message of {} bytes", d.len()));
            return;
        }
        if b.u32(4) as usize != d.len() {
            self.vs.viol(Rule::MbimMsg, format!("host message of {} bytes with MessageLength {}", d.len(), b.u32(4)));
        }
        let (ty, tid) = (b.u32(0), b.u32(8));
        self.pending.push((ty | 0x8000_0000, tid));
        match ty {
            MBIM_OPEN => {
                if d.len() != 16 || b.u32(12) < 64 || (b.u32(12) > u32::from(self.wmax) && self.wmax >= 64) {
                    self.vs.viol(Rule::MbimOpen, format!("MBIM_OPEN_MSG of {} bytes with MaxControlTransfer {} (wMaxControlMessage {})", d.len(), b.u32(12), self.wmax));
                }
                self.open_tid = Some(tid);
            }
            MBIM_CLOSE => {
                if d.len() != 12 {
                    self.vs.viol(Rule::MbimMsg, format!("MBIM_CLOSE_MSG of {} bytes", d.len()));
                }
                self.open = false;
            }
            MBIM_COMMAND if !self.open => self.vs.viol(Rule::MbimOpen, "MBIM_COMMAND_MSG before the function was opened".into()),
            _ => {}
        }
    }

    fn device(&mut self, d: &[u8]) {
        let b = B(d);
        if d.len() < 12 {
            self.vs.viol(Rule::MbimMsg, format!("device message of {} bytes", d.len()));
            return;
        }
        if b.u32(4) as usize != d.len() || b.u32(0) & 0x8000_0000 == 0 {
            self.vs.viol(Rule::MbimMsg, format!("device message of {} bytes with MessageLength {}, type {:#x}", d.len(), b.u32(4), b.u32(0)));
        }
        let (ty, tid) = (b.u32(0), b.u32(8));
        match self.pending.iter().position(|&(t, i)| t == ty && i == tid) {
            Some(k) => {
                self.pending.remove(k);
            }
            None => self.vs.viol(Rule::MbimOpen, format!("message {ty:#x} with TransactionId {tid} answers no request")),
        }
        if ty == MBIM_OPEN_DONE && b.u32(12) == 0 {
            self.open = true;
        }
    }
}

impl ClassCheck for MbimCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res: Ok(_) } if s.bm_request_type == 0x21 && s.b_request == 0 => self.host(out),
            Ev::Ctl { s, res: Ok(d), .. } if s.bm_request_type == 0xA1 && s.b_request == 1 => self.device(d),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

#[derive(Clone, Debug, Default)]
pub struct MbimRun {
    pub seed: u64,
    /// Host defect: 1 MBIM_COMMAND_MSG before MBIM_OPEN_MSG (MBIM-3), 2 MaxControlTransfer 16 (MBIM-3), 3 MessageLength wrong (MBIM-2).
    pub hfault: u32,
}

pub async fn mbim_session<P: Pipe>(p: &mut P, o: &MbimRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let f = cfg.ifaces.iter().find(|f| f.class == CLS_COMM && f.sub == SUB_MBIM).ok_or("no MBIM function")?;
    let ifc = u16::from(f.num);
    let mut rng = Prng::new(o.seed);
    let mut tid = rng.below(1000) as u32;
    let mut n = 0;
    let mut steps: Vec<(u32, Vec<u8>)> = Vec::new();
    if o.hfault == 1 {
        steps.push((MBIM_COMMAND, vec![0; 20]));
    }
    let wmax = cfg.ifaces.iter().find(|f| f.class == CLS_COMM && f.sub == SUB_MBIM).and_then(|f| fds(f, fsub::MBIM).first().map(|d| u32::from(B(d).u16(5)))).unwrap_or(64);
    steps.push((MBIM_OPEN, (if o.hfault == 2 { 16u32 } else { wmax.clamp(64, 4096) }).to_le_bytes().to_vec()));
    steps.push((MBIM_COMMAND, vec![0; 20]));
    steps.push((MBIM_CLOSE, vec![]));
    for (ty, pl) in steps {
        tid += 1;
        let mut m = mbim_msg(ty, tid, &pl);
        if o.hfault == 3 && ty == MBIM_OPEN {
            m.splice(4..8, 99u32.to_le_bytes()).for_each(drop);
        }
        p.control(Setup::new(0x21, 0, 0, ifc, m.len() as u16), &m).await.map_err(|e| format!("SEND_ENCAPSULATED_COMMAND: {e:?}"))?;
        let _ = p.int_in(1).await;
        let r = p.control(Setup::new(0xA1, 1, 0, ifc, 4096), &[]).await.map_err(|e| format!("GET_ENCAPSULATED_RESPONSE: {e:?}"))?;
        n += usize::from(!r.is_empty());
    }
    Ok(format!("mbim messages={n}"))
}

#[allow(dead_code)]
fn _types(_: R<()>) {}
