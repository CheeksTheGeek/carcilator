// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Communications Device Class (CDC 1.2 with errata) and the Abstract Control Model of the PSTN subclass (PSTN 1.2): functional
//! descriptor builders and validators, the ACM class checker, a device-side ACM function (a serial port with a loopback FIFO, line
//! coding, control lines, SERIAL_STATE notifications) and the host-side ACM driver. ECM, NCM and MBIM build on the helpers here.

use crate::Ps;
use crate::bytes::{B, Prng};
use crate::dev::{Ctl, DevInfo, Function, In, Out};
use crate::mon::ClassCheck;
use crate::rules::{Rule, Vs};
use crate::walk::{Cfg, Iface, T_CS_INTERFACE};
use crate::xfer::{Ev, Pipe, R, Rate, XErr, class_if_in, class_if_out};
use periph::Violation;
use std::collections::VecDeque;
use usb::desc::Setup;

pub const CLS_COMM: u8 = 0x02;
pub const CLS_DATA: u8 = 0x0A;
pub const SUB_ACM: u8 = 0x02;
pub const SUB_ECM: u8 = 0x06;
pub const SUB_NCM: u8 = 0x0D;
pub const SUB_MBIM: u8 = 0x0E;

/// Functional descriptor subtypes (CDC 1.2 Table 13).
pub mod fsub {
    pub const HEADER: u8 = 0x00;
    pub const CALL_MGMT: u8 = 0x01;
    pub const ACM: u8 = 0x02;
    pub const UNION: u8 = 0x06;
    pub const ETHERNET: u8 = 0x0F;
    pub const NCM: u8 = 0x1A;
    pub const MBIM: u8 = 0x1B;
    pub const MBIM_EXT: u8 = 0x1C;
}

/// Request codes (CDC 1.2 Table 19, PSTN 1.2).
pub mod creq {
    pub const SEND_ENCAPSULATED_COMMAND: u8 = 0x00;
    pub const GET_ENCAPSULATED_RESPONSE: u8 = 0x01;
    pub const SET_COMM_FEATURE: u8 = 0x02;
    pub const GET_COMM_FEATURE: u8 = 0x03;
    pub const CLEAR_COMM_FEATURE: u8 = 0x04;
    pub const SET_LINE_CODING: u8 = 0x20;
    pub const GET_LINE_CODING: u8 = 0x21;
    pub const SET_CONTROL_LINE_STATE: u8 = 0x22;
    pub const SEND_BREAK: u8 = 0x23;
}

/// Notification codes (CDC 1.2 Table 20).
pub const NOTIF_CODES: [u8; 7] = [0x00, 0x01, 0x08, 0x09, 0x20, 0x28, 0x29];
pub const NOTIF_SPEED: u8 = 0x2A;
pub const NOTIF_UNIFIED: u8 = 0x2B;

/// A functional descriptor `[len, 24h, subtype, payload..]`.
pub fn func(sub: u8, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![(3 + payload.len()) as u8, T_CS_INTERFACE, sub];
    v.extend_from_slice(payload);
    v
}

pub fn header_fd(bcd: u16) -> Vec<u8> {
    func(fsub::HEADER, &bcd.to_le_bytes())
}

pub fn union_fd(master: u8, subs: &[u8]) -> Vec<u8> {
    let mut p = vec![master];
    p.extend_from_slice(subs);
    func(fsub::UNION, &p)
}

pub fn iface_desc(num: u8, alt: u8, n_eps: u8, class: u8, sub: u8, proto: u8) -> Vec<u8> {
    vec![9, 4, num, alt, n_eps, class, sub, proto, 0]
}

pub fn ep_desc(addr: u8, attr: u8, mps: u16, interval: u8) -> Vec<u8> {
    vec![7, 5, addr, attr, mps as u8, (mps >> 8) as u8, interval]
}

/// SuperSpeed endpoint companion (USB 3.2 9.6.7).
pub fn ss_companion(max_burst: u8, attr: u8, bytes_per_interval: u16) -> Vec<u8> {
    vec![6, 0x30, max_burst, attr, bytes_per_interval as u8, (bytes_per_interval >> 8) as u8]
}

/// The bulk packet size at a rate (USB 2.0 5.8.3, USB 3.2 9.6.6).
pub fn bulk_mps(rate: Rate) -> u16 {
    match rate {
        Rate::Ls | Rate::Fs => 64,
        Rate::Hs => 512,
        Rate::Ss => 1024,
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// descriptor validation
// ---------------------------------------------------------------------------------------------------------------------------------

/// The Communications Class interfaces (alternate setting 0 and the others) of a configuration.
pub fn comm_ifaces(cfg: &Cfg) -> Vec<&Iface> {
    cfg.ifaces.iter().filter(|f| f.class == CLS_COMM).collect()
}

/// The functional descriptors of an interface with subtype `sub`.
pub fn fds(f: &Iface, sub: u8) -> Vec<&Vec<u8>> {
    f.extra.iter().filter(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == sub).collect()
}

pub fn validate(cfg: &Cfg, vs: &mut Vs) {
    for f in comm_ifaces(cfg) {
        // CDC-1: the class-specific part starts with the header functional descriptor
        let first = f.extra.first();
        let ok_first = first.is_some_and(|d| B(d).u8(1) == T_CS_INTERFACE && B(d).u8(2) == fsub::HEADER && B(d).u8(0) == 5);
        if !ok_first {
            vs.viol(Rule::CdcHeader, format!("interface {} alt {}: the first functional descriptor is not a 5-byte Header Functional Descriptor", f.num, f.alt));
        }
        for d in &f.extra {
            if B(d).u8(1) != T_CS_INTERFACE {
                vs.viol(Rule::CdcHeader, format!("interface {}: class-specific descriptor of type {:#x} is not CS_INTERFACE", f.num, B(d).u8(1)));
            }
        }
        // CDC-2: union descriptors
        for d in fds(f, fsub::UNION) {
            let x = B(d);
            let n = x.len().saturating_sub(4);
            let mut bad = n < 1 || usize::from(x.u8(0)) != x.len();
            let mut nums = vec![x.u8(3)];
            for i in 0..n {
                nums.push(x.u8(4 + i));
            }
            for k in nums {
                if !cfg.ifaces.iter().any(|g| g.num == k) {
                    bad = true;
                }
            }
            if bad {
                vs.viol(Rule::CdcUnion, format!("interface {}: malformed Union descriptor {:02x?}", f.num, d));
            }
        }
        if f.sub == SUB_ACM {
            validate_acm(cfg, f, vs);
        }
    }
    // CDC-3: data interfaces
    for f in cfg.ifaces.iter().filter(|f| f.class == CLS_DATA) {
        let bulk_ok = f.eps.iter().all(|e| e.ty() == 2);
        if f.sub != 0 || !bulk_ok {
            vs.viol(Rule::CdcDataIface, format!("data interface {} alt {}: subclass {:#x}, endpoints bulk: {bulk_ok}", f.num, f.alt, f.sub));
        }
    }
}

pub fn validate_device(d: &[u8], vs: &mut Vs) {
    let x = B(d);
    if x.u8(4) == CLS_COMM && (x.u8(5) != 0 || x.u8(6) != 0) {
        vs.viol(Rule::CdcDevClass, format!("device class 02h with subclass {:#x} protocol {:#x}", x.u8(5), x.u8(6)));
    }
}

fn validate_acm(cfg: &Cfg, f: &Iface, vs: &mut Vs) {
    let acm = fds(f, fsub::ACM);
    let caps = acm.first().map_or(0, |d| B(d).u8(3));
    for d in &acm {
        if B(d).len() != 4 || B(d).u8(3) & 0xF0 != 0 {
            vs.viol(Rule::AcmDesc, format!("interface {}: Abstract Control Management descriptor {:02x?}", f.num, d));
        }
    }
    if acm.is_empty() {
        vs.viol(Rule::AcmDesc, format!("interface {}: an Abstract Control Model interface has no Abstract Control Management descriptor", f.num));
    }
    for d in fds(f, fsub::CALL_MGMT) {
        let x = B(d);
        if x.len() != 5 || !cfg.ifaces.iter().any(|g| g.num == x.u8(4)) {
            vs.viol(Rule::AcmDesc, format!("interface {}: Call Management descriptor {:02x?}", f.num, d));
        }
    }
    let notif = f.eps.iter().any(|e| e.is_in() && e.ty() == 3);
    if caps & 0x0A != 0 && !notif {
        vs.viol(Rule::AcmIface, format!("interface {}: bmCapabilities {caps:#x} announces notifications but the interface has no interrupt IN endpoint", f.num));
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// line coding
// ---------------------------------------------------------------------------------------------------------------------------------

/// The Line Coding structure (PSTN 1.2 Table 17).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LineCoding {
    pub rate: u32,
    pub stop: u8,
    pub parity: u8,
    pub bits: u8,
}

impl LineCoding {
    pub fn bytes(&self) -> Vec<u8> {
        let mut v = self.rate.to_le_bytes().to_vec();
        v.extend_from_slice(&[self.stop, self.parity, self.bits]);
        v
    }
    pub fn parse(d: &[u8]) -> LineCoding {
        let b = B(d);
        LineCoding { rate: b.u32(0), stop: b.u8(4), parity: b.u8(5), bits: b.u8(6) }
    }
    pub fn valid(&self) -> bool {
        self.stop <= 2 && self.parity <= 4 && matches!(self.bits, 5..=8 | 16)
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the ACM checker
// ---------------------------------------------------------------------------------------------------------------------------------

/// The ACM class checker (also the notification checker of every CDC interface).
pub struct AcmCheck {
    vs: Vs,
    comm: u8,
    caps: u8,
    notif_ep: Option<u8>,
    lc: Option<Vec<u8>>,
}

impl AcmCheck {
    pub fn new(cfg: &Cfg, f: &Iface) -> AcmCheck {
        let caps = fds(f, fsub::ACM).first().map_or(0, |d| B(d).u8(3));
        let _ = cfg;
        let notif_ep = f.eps.iter().find(|e| e.is_in() && e.ty() == 3).map(|e| e.addr);
        AcmCheck { vs: Vs::default(), comm: f.num, caps, notif_ep, lc: None }
    }

    fn lc_checks(&mut self, d: &[u8], what: &str) {
        if d.len() != 7 {
            self.vs.viol(Rule::AcmLcLen, format!("{what}: Line Coding structure of {} bytes", d.len()));
        } else if !LineCoding::parse(d).valid() {
            self.vs.viol(Rule::AcmLcValue, format!("{what}: Line Coding {:?}", LineCoding::parse(d)));
        }
    }

    fn ctl(&mut self, s: &Setup, out: &[u8], res: &R<Vec<u8>>) {
        if s.bm_request_type != 0x21 && s.bm_request_type != 0xA1 || s.w_index as u8 != self.comm {
            return;
        }
        let d1 = self.caps & 2 != 0;
        let stalled = *res == Err(XErr::Stall);
        match s.b_request {
            creq::SET_LINE_CODING => {
                if s.w_value != 0 || s.w_length != 7 {
                    self.vs.viol(Rule::AcmLcLen, format!("SET_LINE_CODING wValue {} wLength {}", s.w_value, s.w_length));
                }
                self.lc_checks(out, "SET_LINE_CODING");
                if res.is_ok() {
                    self.lc = Some(out.to_vec());
                } else if stalled && d1 && s.w_length == 7 && out.len() == 7 && LineCoding::parse(out).valid() {
                    self.vs.viol(Rule::AcmRequestSupport, "SET_LINE_CODING answered with STALL although D1 is set".into());
                }
            }
            creq::GET_LINE_CODING => match res {
                Ok(d) => {
                    self.lc_checks(d, "GET_LINE_CODING");
                    if let Some(l) = &self.lc
                        && d.len() == 7
                        && LineCoding::parse(d).valid()
                        && l != d
                    {
                        self.vs.viol(Rule::AcmLcReadback, format!("GET_LINE_CODING returned {:?}, SET_LINE_CODING had set {:?}", LineCoding::parse(d), LineCoding::parse(l)));
                    }
                }
                Err(XErr::Stall) if d1 => self.vs.viol(Rule::AcmRequestSupport, "GET_LINE_CODING answered with STALL although D1 is set".into()),
                Err(_) => {}
            },
            creq::SET_CONTROL_LINE_STATE => {
                if s.w_length != 0 || s.w_value & !3 != 0 {
                    self.vs.viol(Rule::AcmCtrlLine, format!("SET_CONTROL_LINE_STATE wValue {:#x} wLength {}", s.w_value, s.w_length));
                }
                if stalled && d1 && s.w_length == 0 && s.w_value & !3 == 0 {
                    self.vs.viol(Rule::AcmRequestSupport, "SET_CONTROL_LINE_STATE answered with STALL although D1 is set".into());
                }
            }
            creq::SEND_BREAK => {
                if s.w_length != 0 {
                    self.vs.viol(Rule::AcmCtrlLine, format!("SEND_BREAK wLength {}", s.w_length));
                }
            }
            creq::SEND_ENCAPSULATED_COMMAND..=creq::CLEAR_COMM_FEATURE => {}
            r => {
                if res.is_ok() {
                    self.vs.viol(Rule::CdcStall, format!("class request {r:#x} is not in the Abstract Control Model request table but was accepted"));
                }
            }
        }
    }

    fn notif(&mut self, d: &[u8]) {
        let x = B(d);
        if x.len() < 8 || x.u8(0) != 0xA1 || x.len() != 8 + usize::from(x.u16(6)) || !(NOTIF_CODES.contains(&x.u8(1)) || x.u8(1) == NOTIF_SPEED || x.u8(1) == NOTIF_UNIFIED) {
            self.vs.viol(Rule::CdcNotif, format!("malformed notification {d:02x?}"));
            return;
        }
        if x.u8(1) == 0x20 && (x.u16(2) != 0 || x.u16(6) != 2 || x.u16(4) != u16::from(self.comm) || x.u16(8) & 0xFF80 != 0) {
            self.vs.viol(Rule::AcmSerialState, format!("SERIAL_STATE notification {d:02x?}"));
        }
    }
}

impl ClassCheck for AcmCheck {
    fn ev(&mut self, t: Ps, e: &Ev) {
        self.vs.t = t;
        match e {
            Ev::Ctl { s, out, res } => self.ctl(s, out, res),
            Ev::IntIn { ep, res: Ok(d) } if Some(*ep) == self.notif_ep.map(|a| a & 0xF) || Some(*ep) == self.notif_ep => self.notif(d),
            _ => {}
        }
    }
    fn finish(&mut self, _t: Ps) {}
    fn violations(&self) -> &[Violation<Rule>] {
        &self.vs.list
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the device-side ACM function
// ---------------------------------------------------------------------------------------------------------------------------------

/// Deliberate defects of the ACM function (each is caught by one rule of the checker).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AcmFault {
    #[default]
    None,
    /// GET_LINE_CODING returns the default coding, not the one set (ACM-5).
    LcNotStored,
    /// GET_LINE_CODING returns 6 bytes (ACM-3).
    LcShort,
    /// GET_LINE_CODING returns bDataBits 9 (ACM-4).
    LcBadBits,
    /// SET_LINE_CODING answered with STALL (ACM-8).
    StallSetLc,
    /// SERIAL_STATE with a reserved bit set (ACM-7).
    SerialStateReserved,
    /// A notification whose wLength does not match its data (CDC-5).
    NotifBadLength,
    /// The request SET_HOOK_STATE (not an ACM request) is accepted (CDC-6).
    AcceptUnsupported,
}

pub struct AcmFn {
    pub lc: LineCoding,
    pub ctrl: u16,
    pub fifo: VecDeque<u8>,
    pub notifs: VecDeque<Vec<u8>>,
    pub fault: AcmFault,
    pub caps: u8,
    pub brk: Option<u16>,
    pub fifo_cap: usize,
}

impl AcmFn {
    pub fn new() -> AcmFn {
        AcmFn { lc: LineCoding { rate: 9600, stop: 0, parity: 0, bits: 8 }, ctrl: 0, fifo: VecDeque::new(), notifs: VecDeque::new(), fault: AcmFault::None, caps: 0x02, brk: None, fifo_cap: 4096 }
    }

    /// The descriptors of the function at `rate` (the same layout as the SV reference device and the open-source core).
    pub fn body_for(rate: Rate, caps: u8) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend(iface_desc(0, 0, 1, CLS_COMM, SUB_ACM, 1));
        v.extend(header_fd(0x0110));
        v.extend(func(fsub::CALL_MGMT, &[0, 1]));
        v.extend(func(fsub::ACM, &[caps]));
        v.extend(union_fd(0, &[1]));
        v.extend(ep_desc(0x83, 3, 16, if rate == Rate::Hs { 8 } else { 16 }));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 16));
        }
        v.extend(iface_desc(1, 0, 2, CLS_DATA, 0, 0));
        let m = bulk_mps(rate);
        v.extend(ep_desc(0x01, 2, m, 0));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v.extend(ep_desc(0x82, 2, m, 0));
        if rate == Rate::Ss {
            v.extend(ss_companion(0, 0, 0));
        }
        v
    }

    fn notify_serial(&mut self, bits: u16) {
        let bits = if self.fault == AcmFault::SerialStateReserved { bits | 0x80 } else { bits };
        let mut n = vec![0xA1, 0x20, 0, 0, 0, 0, 2, 0];
        n.extend_from_slice(&bits.to_le_bytes());
        if self.fault == AcmFault::NotifBadLength {
            n.splice(6..7, [3]);
        }
        self.notifs.push_back(n);
    }
}

impl Default for AcmFn {
    fn default() -> Self {
        AcmFn::new()
    }
}

impl Function for AcmFn {
    fn info(&self) -> DevInfo {
        DevInfo::new(CLS_COMM, 0, 0)
    }
    fn body(&self, rate: Rate) -> (Vec<u8>, u8) {
        (AcmFn::body_for(rate, self.caps), 2)
    }
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        if s.w_index as u8 != 0 {
            return Ctl::Stall;
        }
        match (s.bm_request_type, s.b_request) {
            (0x21, creq::SET_LINE_CODING) if s.w_length == 7 && out.len() == 7 => {
                if self.fault == AcmFault::StallSetLc {
                    return Ctl::Stall;
                }
                self.lc = LineCoding::parse(out);
                Ctl::Data(Vec::new())
            }
            (0xA1, creq::GET_LINE_CODING) => {
                let mut b = match self.fault {
                    AcmFault::LcNotStored => LineCoding { rate: 9600, stop: 0, parity: 0, bits: 8 }.bytes(),
                    _ => self.lc.bytes(),
                };
                match self.fault {
                    AcmFault::LcShort => b.truncate(6),
                    AcmFault::LcBadBits => {
                        if let Some(x) = b.get_mut(6) {
                            *x = 9;
                        }
                    }
                    _ => {}
                }
                Ctl::Data(b)
            }
            (0x21, creq::SET_CONTROL_LINE_STATE) if s.w_length == 0 => {
                let was = self.ctrl & 1;
                self.ctrl = s.w_value;
                if s.w_value & 1 != was {
                    self.notify_serial(if s.w_value & 1 != 0 { 3 } else { 0 });
                }
                Ctl::Data(Vec::new())
            }
            (0x21, creq::SEND_BREAK) if s.w_length == 0 => {
                self.brk = Some(s.w_value);
                Ctl::Data(Vec::new())
            }
            (0x21, 0x11) if self.fault == AcmFault::AcceptUnsupported => Ctl::Data(Vec::new()),
            _ => Ctl::Stall,
        }
    }
    fn bulk_out(&mut self, ep: u8, _sid: u16, data: &[u8]) -> Out {
        if ep & 0xF != 1 {
            return Out::Stall;
        }
        if self.fifo.len() + data.len() > self.fifo_cap {
            return Out::Nak;
        }
        self.fifo.extend(data.iter().copied());
        Out::Ack
    }
    fn bulk_in(&mut self, ep: u8, _sid: u16, max: usize) -> In {
        if ep & 0xF != 2 {
            return In::Stall;
        }
        if self.fifo.is_empty() {
            return In::Nak;
        }
        let n = max.min(self.fifo.len());
        In::Data(self.fifo.drain(..n).collect())
    }
    fn int_in(&mut self, ep: u8) -> In {
        if ep & 0xF != 3 {
            return In::Stall;
        }
        self.notifs.pop_front().map_or(In::Nak, In::Data)
    }
    fn reset(&mut self) {
        self.fifo.clear();
        self.notifs.clear();
        self.ctrl = 0;
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// the host-side ACM driver
// ---------------------------------------------------------------------------------------------------------------------------------

/// What the driver found in the configuration.
#[derive(Clone, Debug)]
pub struct AcmPorts {
    pub comm: u8,
    pub data: u8,
    pub caps: u8,
    pub notif_ep: Option<u8>,
    pub out_ep: u8,
    pub in_ep: u8,
    pub mps: usize,
}

pub fn acm_ports(cfg: &Cfg) -> Option<AcmPorts> {
    acm_ports_nth(cfg, 0)
}

/// The `n`-th ACM function of the configuration (a composite device with two serial ports has two).
pub fn acm_ports_nth(cfg: &Cfg, n: usize) -> Option<AcmPorts> {
    let c = cfg.ifaces.iter().filter(|f| f.class == CLS_COMM && f.sub == SUB_ACM && f.alt == 0).nth(n)?;
    let caps = fds(c, fsub::ACM).first().map_or(0, |d| B(d).u8(3));
    let data_num = fds(c, fsub::UNION).first().map(|d| B(d).u8(4)).or_else(|| fds(c, fsub::CALL_MGMT).first().map(|d| B(d).u8(4)))?;
    let d = cfg.ifaces.iter().find(|f| f.num == data_num && f.class == CLS_DATA && !f.eps.is_empty())?;
    let out = d.eps.iter().find(|e| !e.is_in() && e.ty() == 2)?;
    let inn = d.eps.iter().find(|e| e.is_in() && e.ty() == 2)?;
    Some(AcmPorts { comm: c.num, data: d.num, caps, notif_ep: c.eps.iter().find(|e| e.is_in() && e.ty() == 3).map(|e| e.addr), out_ep: out.number(), in_ep: inn.number(), mps: usize::from(inn.mps & 0x7FF) })
}

pub async fn set_line_coding<P: Pipe>(p: &mut P, port: &AcmPorts, lc: LineCoding) -> R<()> {
    p.control(class_if_out(creq::SET_LINE_CODING, 0, u16::from(port.comm), 7), &lc.bytes()).await.map(|_| ())
}

pub async fn get_line_coding<P: Pipe>(p: &mut P, port: &AcmPorts) -> R<LineCoding> {
    p.control(class_if_in(creq::GET_LINE_CODING, 0, u16::from(port.comm), 7), &[]).await.map(|d| LineCoding::parse(&d))
}

pub async fn set_control_line_state<P: Pipe>(p: &mut P, port: &AcmPorts, dtr: bool, rts: bool) -> R<()> {
    p.control(class_if_out(creq::SET_CONTROL_LINE_STATE, u16::from(dtr) | (u16::from(rts) << 1), u16::from(port.comm), 0), &[]).await.map(|_| ())
}

pub async fn send_break<P: Pipe>(p: &mut P, port: &AcmPorts, ms: u16) -> R<()> {
    p.control(class_if_out(creq::SEND_BREAK, ms, u16::from(port.comm), 0), &[]).await.map(|_| ())
}

/// Write `data` to the serial port (bulk OUT) and read it back from the loopback (bulk IN), polling through NAKs.
pub async fn loopback<P: Pipe>(p: &mut P, port: &AcmPorts, data: &[u8]) -> Result<Vec<u8>, String> {
    p.bulk_out(port.out_ep, 0, data, false).await.map_err(|e| format!("bulk OUT of {} bytes: {e:?}", data.len()))?;
    let mut got: Vec<u8> = Vec::new();
    let mut idle = 0;
    while got.len() < data.len() {
        match p.bulk_in(port.in_ep, 0, data.len() - got.len()).await {
            Ok(d) => {
                idle = 0;
                got.extend_from_slice(&d);
            }
            Err(XErr::Nak) => {
                idle += 1;
                if idle > 20 {
                    return Err(format!("loopback stalled after {} of {} bytes", got.len(), data.len()));
                }
                p.wait(1_000_000_000).await;
            }
            Err(e) => return Err(format!("bulk IN: {e:?}")),
        }
    }
    Ok(got)
}

/// Options of the ACM session.
#[derive(Clone, Debug, Default)]
pub struct AcmRun {
    pub seed: u64,
    /// Skip the line coding requests (a device that ignores them).
    pub no_lc: bool,
    /// Number of loopback transfers (default 3).
    pub rounds: usize,
    /// Host defect (negative runs): 1 SET_LINE_CODING with bCharFormat 3 (ACM-4), 2 SET_CONTROL_LINE_STATE with a reserved bit (ACM-6),
    /// 3 SET_LINE_CODING with wLength 6 (ACM-3), 4 the request SET_HOOK_STATE, which is not an ACM request (CDC-6 when the device
    /// accepts it), 5 SEND_BREAK with wLength 1 (ACM-6).
    pub hfault: u32,
    /// Which ACM function of the configuration to drive (0: the first).
    pub nth: usize,
}

/// A driver session: open the port, set / read back the line coding, raise DTR / RTS, loop data through the port, look for the
/// SERIAL_STATE notification, drop DTR. Failures of the data path are errors of the session; protocol defects are for the checker.
pub async fn acm_session<P: Pipe>(p: &mut P, o: &AcmRun) -> Result<String, String> {
    let cfg = Cfg::parse(&p.config());
    let port = acm_ports_nth(&cfg, o.nth).ok_or("no CDC ACM function in the configuration")?;
    let mut rng = Prng::new(o.seed);
    let mut lc_ok = 0u32;
    let mut lc_n = 0u32;
    if !o.no_lc {
        let want = LineCoding { rate: rng.pick(&[1200u32, 9600, 19200, 38400, 57600, 115_200, 230_400, 921_600]), stop: rng.below(3) as u8, parity: rng.below(5) as u8, bits: rng.pick(&[5u8, 6, 7, 8]) };
        let _ = get_line_coding(p, &port).await.map_err(|e| format!("GET_LINE_CODING: {e:?}"))?;
        set_line_coding(p, &port, want).await.map_err(|e| format!("SET_LINE_CODING: {e:?}"))?;
        let got = get_line_coding(p, &port).await.map_err(|e| format!("GET_LINE_CODING: {e:?}"))?;
        lc_n += 1;
        lc_ok += u32::from(got == want);
    }
    set_control_line_state(p, &port, true, true).await.map_err(|e| format!("SET_CONTROL_LINE_STATE: {e:?}"))?;
    let mut notif = 0u32;
    if let Some(n) = port.notif_ep {
        for _ in 0..4 {
            match p.int_in(n).await {
                Ok(d) => {
                    notif += 1;
                    if d.len() < 8 {
                        return Err(format!("short notification {d:02x?}"));
                    }
                }
                Err(XErr::Nak) => break,
                Err(e) => return Err(format!("notification poll: {e:?}")),
            }
        }
    }
    if port.caps & 4 != 0 {
        send_break(p, &port, 0).await.map_err(|e| format!("SEND_BREAK: {e:?}"))?;
    }
    let ifc = u16::from(port.comm);
    match o.hfault {
        1 => {
            let _ = p.control(class_if_out(creq::SET_LINE_CODING, 0, ifc, 7), &[0x00, 0xC2, 0x01, 0x00, 3, 0, 8]).await;
        }
        2 => {
            let _ = p.control(class_if_out(creq::SET_CONTROL_LINE_STATE, 0x0004, ifc, 0), &[]).await;
        }
        3 => {
            let _ = p.control(class_if_out(creq::SET_LINE_CODING, 0, ifc, 6), &[0x00, 0xC2, 0x01, 0x00, 0, 0]).await;
        }
        4 => {
            let _ = p.control(class_if_out(0x11, 0, ifc, 0), &[]).await;
        }
        5 => {
            let _ = p.control(class_if_out(creq::SEND_BREAK, 0, ifc, 1), &[0]).await;
        }
        _ => {}
    }
    let rounds = if o.rounds == 0 { 3 } else { o.rounds };
    let mut total = 0usize;
    for _ in 0..rounds {
        let n = rng.range(1, 3 * port.mps as u64) as usize;
        let d = rng.bytes(n);
        let back = loopback(p, &port, &d).await?;
        if back != d {
            return Err(format!("loopback of {n} bytes returned different data"));
        }
        total += n;
    }
    set_control_line_state(p, &port, false, false).await.map_err(|e| format!("SET_CONTROL_LINE_STATE: {e:?}"))?;
    Ok(format!("acm bytes={total} lc_ok={lc_ok} lc_n={lc_n} notif={notif} port={}", o.nth))
}
