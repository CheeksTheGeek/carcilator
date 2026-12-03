// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A class device model at packet level: [`PktDev`] puts a [`Dev`] (the standard requests around a class [`Function`]) behind the
//! packet layer of the `usb` crate. Tokens, data packets and handshakes go through [`usb::device::DevExt`], so the class function sits
//! behind the checked line ([`usb::link::LineBus`]) or the UTMI PHY: data toggles, NAK, STALL, short packets, zero-length packets and
//! the isochronous service intervals are the device model's, and the class checkers see them ([`usb::xfer::PktRec`]).
//!
//! What the transfer level did in one call is cut into packets here: an IN transfer returned by `Function::bulk_in` is sent in packets of
//! wMaxPacketSize and, when the function says its transfers end with a short packet ([`Function::in_term`]) and the length is a multiple
//! of wMaxPacketSize, a zero-length packet follows; OUT packets are handed to the function one by one (`Function::bulk_out` sees the
//! transfer in pieces, as a real device does). A control transfer is run when its SETUP (no data stage or IN) or its last OUT data
//! packet arrives; the data stage of a read ends with a zero-length packet when the data is a multiple of the control endpoint's packet
//! size and shorter than wLength (USB 2.0 9.4.3). Time is the bus time of the packets (`Function::tick`).

use crate::Ps;
use crate::dev::{Ctl, Dev, Function, In, Out};
use crate::walk::Cfg;
use crate::xfer::Rate;
use std::collections::{BTreeMap, VecDeque};
use usb::desc::{EpType, Setup};
use usb::device::{DevExt, Reply};
use usb::line::Speed;
use usb::pkt::{Fault, Packet, Parsed, Pid};

/// Deliberate defects of the packet-level device (each is caught by one named rule of the class checkers).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PktFault {
    #[default]
    None,
    /// The data stage of a control read that is a multiple of the control packet size and shorter than wLength is not ended by a zero-length
    /// packet: the device NAKs the next IN (PKT-1).
    NoCtlZlp,
    /// A bulk IN transfer that needs a zero-length packet ending (`Function::in_term`) does not get it (PKT-2).
    NoZlp,
    /// A bulk IN token is answered with data although no request was made (`Function::in_term` endpoints): the data is queued before the
    /// request (PKT-3). The packet-level model replays the last transfer once when it would NAK.
    DataWithoutRequest,
    /// A high-bandwidth isochronous IN endpoint sends DATA1 in every transaction of the microframe instead of DATA2 / DATA1 / DATA0 (PKT-6).
    HbWrongPid,
}

#[derive(Clone, Copy, Debug)]
enum Tok {
    None,
    Out(u8),
    Setup,
    In,
    Ping,
}

#[derive(Clone, Debug)]
struct Ctl0 {
    setup: Setup,
    /// IN data stage: the packets still to send (the last one is short or zero length unless wLength ends the stage).
    data: VecDeque<Vec<u8>>,
    /// OUT data stage received so far.
    out: Vec<u8>,
    stage: Stage,
    stall: bool,
    /// Address to take over after the status stage.
    addr: Option<u8>,
    /// The data in flight (sent, not acknowledged).
    inflight: Option<Vec<u8>>,
    tog_in: bool,
    tog_out: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    DataIn,
    DataOut,
    StatusIn,
    StatusOut,
    Done,
}

#[derive(Clone, Debug, Default)]
struct EpState {
    ty: Option<EpType>,
    mps: usize,
    /// IN: DATA1 is next; OUT: DATA1 is expected.
    tog: bool,
    /// IN: packets queued, the packet in flight (unacknowledged) and whether a zero-length packet ends the queue.
    q: VecDeque<Vec<u8>>,
    inflight: Option<Vec<u8>>,
    zlp_due: bool,
    /// OUT: bytes of the transfer so far.
    acc: Vec<u8>,
    /// The last transfer sent on this endpoint (for [`PktFault::DataWithoutRequest`]).
    last: Vec<u8>,
}

/// The packet-level device.
pub struct PktDev<F: Function> {
    pub dev: Dev<F>,
    pub fault: PktFault,
    speed: Speed,
    addr: u8,
    tok: Tok,
    ctl: Option<Ctl0>,
    eps: BTreeMap<(u8, bool), EpState>,
    last_in: Option<(u8, bool)>,
    last_now: Ps,
    acc_ps: Ps,
    /// Statistics: zero-length packets sent / received on bulk endpoints, NAKs sent.
    pub stat_zlp_in: u64,
    pub stat_zlp_out: u64,
    pub stat_nak: u64,
}

fn rate_of(s: Speed) -> Rate {
    match s {
        Speed::Hs => Rate::Hs,
        Speed::Ls => Rate::Ls,
        Speed::Fs => Rate::Fs,
    }
}

impl<F: Function> PktDev<F> {
    pub fn new(f: F, speed: Speed) -> PktDev<F> {
        let mut p = PktDev { dev: Dev::new(f, rate_of(speed)), fault: PktFault::None, speed, addr: 0, tok: Tok::None, ctl: None, eps: BTreeMap::new(), last_in: None, last_now: 0, acc_ps: 0, stat_zlp_in: 0, stat_zlp_out: 0, stat_nak: 0 };
        p.dev.bus_reset();
        p
    }

    pub fn with_fault(mut self, f: PktFault) -> PktDev<F> {
        self.fault = f;
        self
    }

    fn mps0(&self) -> usize {
        64
    }

    /// The endpoint table of the active alternate settings.
    fn refresh(&mut self) {
        let old = std::mem::take(&mut self.eps);
        if self.dev.config == 0 {
            return;
        }
        let cfg = Cfg::parse(&self.dev.config_desc());
        for f in &cfg.ifaces {
            if self.dev.alts.get(&f.num).copied().unwrap_or(0) != f.alt {
                continue;
            }
            for e in &f.eps {
                let key = (e.number(), e.is_in());
                let mut st = old.get(&key).cloned().unwrap_or_default();
                st.ty = Some(usb::desc::EpType::from_bits(e.attr));
                st.mps = usize::from(e.mps & 0x7FF);
                self.eps.insert(key, st);
            }
        }
    }

    fn reply(&self, pkt: Packet) -> Option<Reply> {
        let delay = if self.speed == Speed::Hs { 24.0 } else { 4.0 };
        Some(Reply { pkt, fault: Fault::None, delay_bits: delay })
    }

    fn hs(&mut self, h: Pid) -> Option<Reply> {
        if h == Pid::Nak {
            self.stat_nak += 1;
        }
        self.reply(Packet::Handshake(h))
    }

    fn data(&self, tog: bool, d: Vec<u8>) -> Option<Reply> {
        self.reply(Packet::Data { pid: if tog { Pid::Data1 } else { Pid::Data0 }, data: d })
    }

    fn tick(&mut self, now: Ps) {
        // the function is ticked in whole milliseconds (the transfer-level pipe ticks in 1 ms steps, and models count milliseconds)
        self.acc_ps += now.saturating_sub(self.last_now);
        self.last_now = now;
        while self.acc_ps >= 1_000_000_000 {
            self.acc_ps -= 1_000_000_000;
            self.dev.f.tick(1_000_000_000);
        }
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // control
    // ---------------------------------------------------------------------------------------------------------------------------

    fn run_control(&mut self, c: &mut Ctl0) {
        let s = c.setup;
        let r = self.dev.control(&s, &c.out);
        // a standard request that changes the endpoint state
        if s.kind() == 0 {
            match (s.bm_request_type, s.b_request) {
                (0x00, 5) => c.addr = Some(self.dev.addr),
                (0x00, 9) => {
                    self.eps.clear();
                    self.refresh();
                }
                (0x01, 11) => {
                    self.refresh();
                    let cfg = Cfg::parse(&self.dev.config_desc());
                    if let Some(f) = cfg.iface(s.w_index as u8, s.w_value as u8) {
                        for e in &f.eps {
                            if let Some(st) = self.eps.get_mut(&(e.number(), e.is_in())) {
                                st.tog = false;
                                st.q.clear();
                                st.inflight = None;
                                st.acc.clear();
                                st.zlp_due = false;
                            }
                        }
                    }
                }
                (0x02, 1) if s.w_value == 0 => {
                    let ep = s.w_index as u8;
                    if let Some(st) = self.eps.get_mut(&(ep & 0xF, ep & 0x80 != 0)) {
                        st.tog = false;
                        st.q.clear();
                        st.inflight = None;
                    }
                }
                _ => {}
            }
        }
        match r {
            Ctl::Stall => c.stall = true,
            Ctl::Data(d) => {
                if s.dir_in() {
                    let mps = self.mps0();
                    let mut q: VecDeque<Vec<u8>> = d.chunks(mps).map(<[u8]>::to_vec).collect();
                    // 9.4.3: shorter than wLength and a multiple of the packet size: a zero-length packet ends the data stage
                    if usize::from(s.w_length) > d.len() && d.len().is_multiple_of(mps) && self.fault != PktFault::NoCtlZlp {
                        q.push_back(Vec::new());
                    }
                    c.data = q;
                }
            }
        }
    }

    fn on_setup(&mut self, d: &[u8]) -> Option<Reply> {
        let s = Setup::parse(d)?;
        let mut c = Ctl0 { setup: s, data: VecDeque::new(), out: Vec::new(), stage: Stage::Done, stall: false, addr: None, inflight: None, tog_in: true, tog_out: true };
        if s.w_length > 0 && !s.dir_in() {
            c.stage = Stage::DataOut;
        } else {
            self.run_control(&mut c);
            // a stalled request answers its data or status stage with STALL
            c.stage = if s.dir_in() && s.w_length > 0 { Stage::DataIn } else { Stage::StatusIn };
        }
        self.ctl = Some(c);
        self.hs(Pid::Ack)
    }

    fn ctl_out(&mut self, ep0: bool, pid: Pid, d: &[u8]) -> Option<Reply> {
        let _ = ep0;
        let mut c = self.ctl.take()?;
        let bit = pid == Pid::Data1;
        let r = match c.stage {
            Stage::DataOut => {
                if bit != c.tog_out {
                    self.hs(Pid::Ack)
                } else {
                    c.tog_out = !c.tog_out;
                    c.out.extend_from_slice(d);
                    if c.out.len() >= usize::from(c.setup.w_length) || d.len() < self.mps0() {
                        c.out.truncate(usize::from(c.setup.w_length));
                        self.run_control(&mut c);
                        c.stage = Stage::StatusIn;
                    }
                    self.hs(Pid::Ack)
                }
            }
            Stage::StatusOut | Stage::DataIn => {
                // the status stage of a read: a zero-length OUT
                if c.stall {
                    self.hs(Pid::Stall)
                } else {
                    if d.is_empty() && bit {
                        c.stage = Stage::Done;
                        c.data.clear();
                    }
                    self.hs(Pid::Ack)
                }
            }
            _ => self.hs(Pid::Nak),
        };
        self.ctl = Some(c);
        r
    }

    fn ctl_in(&mut self) -> Option<Reply> {
        let mut c = self.ctl.take()?;
        let r = if c.stall {
            self.hs(Pid::Stall)
        } else if let Some(d) = c.inflight.clone() {
            self.data(c.tog_in, d)
        } else if c.stage == Stage::DataIn {
            match c.data.pop_front() {
                Some(d) => {
                    c.inflight = Some(d.clone());
                    self.data(c.tog_in, d)
                }
                None => self.hs(Pid::Nak),
            }
        } else if c.stage == Stage::StatusIn {
            c.inflight = Some(Vec::new());
            self.data(true, Vec::new())
        } else {
            self.hs(Pid::Nak)
        };
        self.ctl = Some(c);
        r
    }

    fn ctl_acked(&mut self) {
        let Some(mut c) = self.ctl.take() else { return };
        if c.inflight.take().is_some() {
            c.tog_in = !c.tog_in;
            match c.stage {
                Stage::StatusIn => {
                    if let Some(a) = c.addr.take() {
                        self.addr = a;
                    }
                    c.stage = Stage::Done;
                }
                Stage::DataIn if c.data.is_empty() => c.stage = Stage::StatusOut,
                _ => {}
            }
        }
        self.ctl = Some(c);
    }

    // ---------------------------------------------------------------------------------------------------------------------------
    // the other endpoints
    // ---------------------------------------------------------------------------------------------------------------------------

    fn halted(&self, ep: u8, dir_in: bool) -> bool {
        self.dev.halted.contains(&(if dir_in { 0x80 | ep } else { ep }))
    }

    fn on_out_data(&mut self, ep: u8, pid: Pid, d: &[u8]) -> Option<Reply> {
        if ep == 0 {
            return self.ctl_out(true, pid, d);
        }
        let key = (ep, false);
        let (ty, mps) = {
            let st = self.eps.get(&key)?;
            (st.ty?, st.mps)
        };
        if ty == EpType::Isochronous {
            // a high-bandwidth isochronous OUT endpoint (USB 2.0 5.9.2): MDATA transactions carry the first parts, the transaction with
            // DATA0 / DATA1 / DATA2 ends the microframe's data
            let mut acc = self.eps.get(&key).map(|s| s.acc.clone()).unwrap_or_default();
            acc.extend_from_slice(d);
            if pid == Pid::MData {
                if let Some(st) = self.eps.get_mut(&key) {
                    st.acc = acc;
                }
            } else {
                if let Some(st) = self.eps.get_mut(&key) {
                    st.acc = Vec::new();
                }
                self.dev.f.iso_out(ep, &acc);
            }
            return None;
        }
        if self.halted(ep, false) || self.dev.config == 0 {
            return self.hs(Pid::Stall);
        }
        let bit = pid == Pid::Data1;
        let exp = self.eps.get(&key).is_some_and(|s| s.tog);
        if bit != exp {
            // a retransmission after a lost ACK (8.6.4)
            return self.hs(Pid::Ack);
        }
        // the function sees the packet; a transfer is complete at a short packet (or the length the function expects)
        let mut acc = self.eps.get(&key).map(|s| s.acc.clone()).unwrap_or_default();
        acc.extend_from_slice(d);
        let hint = self.dev.f.out_len_hint(ep);
        let last = d.len() < mps || hint.is_some_and(|n| acc.len() >= n);
        let r = if last { self.dev.bulk_out(ep, 0, &acc) } else { Out::Ack };
        match r {
            Out::Nak => self.hs(Pid::Nak),
            Out::Stall => self.hs(Pid::Stall),
            Out::Ack => {
                if let Some(st) = self.eps.get_mut(&key) {
                    st.tog = !st.tog;
                    st.acc = if last { Vec::new() } else { acc };
                }
                if d.is_empty() && ty == EpType::Bulk {
                    self.stat_zlp_out += 1;
                }
                self.hs(Pid::Ack)
            }
        }
    }

    fn on_in(&mut self, ep: u8) -> Option<Reply> {
        if ep == 0 {
            return self.ctl_in();
        }
        let key = (ep, true);
        let (ty, mps) = {
            let st = self.eps.get(&key)?;
            (st.ty?, st.mps)
        };
        if self.dev.config == 0 {
            return self.hs(Pid::Stall);
        }
        match ty {
            EpType::Isochronous => {
                // a microframe's data of more than one packet (a high-bandwidth endpoint, USB 2.0 5.9.2) is queued: the first IN token
                // gets DATA2 for three transactions, DATA1 for two, DATA0 for one, and the sequence counts down to DATA0
                if self.eps.get(&key).is_some_and(|s| s.q.is_empty()) {
                    let d = self.dev.f.iso_in(ep).unwrap_or_default();
                    if let Some(s) = self.eps.get_mut(&key) {
                        s.q = d.chunks(mps.max(1)).map(<[u8]>::to_vec).collect();
                        if d.is_empty() {
                            s.q.push_back(Vec::new());
                        }
                    }
                }
                let (d, left) = self.eps.get_mut(&key).map_or((Vec::new(), 0), |s| (s.q.pop_front().unwrap_or_default(), s.q.len()));
                let pid = match left {
                    _ if self.fault == PktFault::HbWrongPid => Pid::Data1,
                    0 => Pid::Data0,
                    1 => Pid::Data1,
                    _ => Pid::Data2,
                };
                self.reply(Packet::Data { pid, data: d })
            }
            _ => {
                if self.halted(ep, true) {
                    return self.hs(Pid::Stall);
                }
                let tog = self.eps.get(&key).is_some_and(|s| s.tog);
                if let Some(d) = self.eps.get(&key).and_then(|s| s.inflight.clone()) {
                    self.last_in = Some(key);
                    return self.data(tog, d);
                }
                if self.eps.get(&key).is_some_and(|s| s.q.is_empty() && !s.zlp_due) {
                    let hint = self.dev.f.in_max_hint(ep).unwrap_or(1 << 16);
                    let fetched = if ty == EpType::Interrupt { if self.dev.config == 0 { In::Stall } else { self.dev.f.int_in(ep) } } else { self.dev.bulk_in(ep, 0, hint) };
                    match fetched {
                        In::Data(d) => {
                            let term = ty == EpType::Bulk && self.dev.f.in_term(ep) && self.fault != PktFault::NoZlp;
                            if let Some(s) = self.eps.get_mut(&key) {
                                s.q = d.chunks(mps.max(1)).map(<[u8]>::to_vec).collect();
                                s.zlp_due = term && !d.is_empty() && d.len().is_multiple_of(mps.max(1));
                                if d.is_empty() {
                                    s.q.push_back(Vec::new());
                                }
                                s.last = d;
                            }
                        }
                        In::Nak => {
                            // PKT-3 defect: the device has queued data for a request that never came
                            if self.fault == PktFault::DataWithoutRequest && self.dev.f.in_term(ep) {
                                if let Some(s) = self.eps.get_mut(&key) {
                                    if s.last.is_empty() {
                                        s.last = vec![0xEE; 12];
                                    }
                                    s.q = s.last.chunks(mps.max(1)).map(<[u8]>::to_vec).collect();
                                }
                            } else {
                                return self.hs(Pid::Nak);
                            }
                        }
                        In::Stall => return self.hs(Pid::Stall),
                    }
                }
                let next = self.eps.get_mut(&key).and_then(|s| {
                    let n = s.q.pop_front();
                    if n.is_none() && s.zlp_due {
                        s.zlp_due = false;
                        return Some(Vec::new());
                    }
                    n
                });
                match next {
                    Some(d) => {
                        if d.is_empty() {
                            self.stat_zlp_in += 1;
                        }
                        if let Some(s) = self.eps.get_mut(&key) {
                            s.inflight = Some(d.clone());
                        }
                        self.last_in = Some(key);
                        self.data(tog, d)
                    }
                    None => self.hs(Pid::Nak),
                }
            }
        }
    }

    fn in_acked(&mut self) {
        let Some(key) = self.last_in.take() else {
            self.ctl_acked();
            return;
        };
        if let Some(s) = self.eps.get_mut(&key) {
            if s.inflight.take().is_some() {
                s.tog = !s.tog;
            }
        }
    }

    fn on_ping(&mut self, ep: u8) -> Option<Reply> {
        if self.speed != Speed::Hs {
            return None;
        }
        if ep != 0 && self.halted(ep, false) {
            return self.hs(Pid::Stall);
        }
        self.hs(Pid::Ack)
    }
}

impl<F: Function> DevExt for PktDev<F> {
    fn rx(&mut self, p: &Parsed, now: Ps) -> Option<Reply> {
        self.tick(now);
        let Parsed::Ok(pkt) = p else {
            self.tok = Tok::None;
            return None;
        };
        match pkt {
            Packet::Sof { .. } => None,
            Packet::Token { pid, addr, ep } => {
                if *addr != self.addr {
                    self.tok = Tok::None;
                    return None;
                }
                let ep = *ep;
                match pid {
                    Pid::Setup => {
                        self.tok = if ep == 0 { Tok::Setup } else { Tok::None };
                        None
                    }
                    Pid::Out => {
                        self.tok = Tok::Out(ep);
                        None
                    }
                    Pid::In => {
                        self.tok = Tok::In;
                        self.on_in(ep)
                    }
                    Pid::Ping => {
                        self.tok = Tok::Ping;
                        self.on_ping(ep)
                    }
                    _ => None,
                }
            }
            Packet::Data { pid, data } => {
                let tok = self.tok;
                self.tok = Tok::None;
                match tok {
                    Tok::Setup if *pid == Pid::Data0 => self.on_setup(data),
                    Tok::Out(ep) => self.on_out_data(ep, *pid, data),
                    _ => None,
                }
            }
            Packet::Handshake(h) => {
                if *h == Pid::Ack {
                    self.in_acked();
                }
                self.tok = Tok::None;
                None
            }
        }
    }

    fn bus_reset(&mut self, speed: Speed) {
        self.speed = speed;
        self.addr = 0;
        self.tok = Tok::None;
        self.ctl = None;
        self.eps.clear();
        self.last_in = None;
        self.dev.rate = rate_of(speed);
        self.dev.bus_reset();
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// a rig: the packet-level device behind the checked model-to-model line, a host and the class checker
// ---------------------------------------------------------------------------------------------------------------------------------

use crate::h2::H2;
use crate::mon::Checked;
use usb::bus::Bus;
use usb::host::{Host, HostCfg};
use usb::link::{DevKind, LineBus, block_on};

/// A class device at packet level, enumerated by the USB 2.0 host model over the checked line, wrapped in the class checker.
pub struct PktRig {
    pub ck: Checked<H2<LineBus>>,
}

impl PktRig {
    /// Build the rig and enumerate (address 5, configuration 1). `hs`: a high-speed capable bus and device.
    pub fn new<F: Function + 'static>(f: F, fault: PktFault, hs: bool) -> Result<PktRig, String> {
        let mut shell = usb::device::Device::bulk_loopback(hs);
        shell.ext = Some(Box::new(PktDev::new(f, if hs { Speed::Hs } else { Speed::Fs }).with_fault(fault)));
        let bus = LineBus::new(shell, if hs { DevKind::HsCapable } else { DevKind::Fs });
        let mut h2 = H2::new(Host::new(bus, HostCfg { hs_capable: hs, ..Default::default() }));
        block_on(h2.enumerate(5))?;
        Ok(PktRig { ck: Checked::new(h2) })
    }

    /// Every violation of both checkers as text (for failure messages).
    pub fn messages(&self) -> Vec<String> {
        let mut v: Vec<String> = self.ck.ck.violations().iter().map(|x| x.to_string()).collect();
        v.extend(self.ck.p.host.bus.wire.chk.violations().iter().take(6).map(|x| x.to_string()));
        v
    }

    /// The class rule IDs and the USB 2.0 checker's rule IDs, after the last transfer.
    pub fn ids(&mut self) -> (Vec<&'static str>, Vec<&'static str>) {
        let t = self.ck.p.host.bus.now();
        self.ck.ck.finish(t);
        self.ck.p.host.bus.wire.chk.finish(t + 1_000_000_000);
        let usb: Vec<&'static str> = self.ck.p.host.bus.wire.chk.rules().iter().map(|r| r.id()).collect();
        (self.ck.ck.ids(), usb)
    }
}
