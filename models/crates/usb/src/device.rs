// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A USB 2.0 device model at packet level: default control endpoint with the standard requests, and a function with a bulk loopback
//! (OUT 1 / IN 1 share a FIFO, "mass-storage-like"), an interrupt IN endpoint (2) and an isochronous loopback (OUT 3 / IN 3).
//! Configurable descriptors; optional faults for the negative tests.

use crate::desc::{Descriptors, EpDesc, EpType, Setup, dtype, req};
use crate::line::Speed;
use crate::pkt::{Fault, Packet, Parsed, Pid};
use std::collections::VecDeque;

/// Deliberate device defects (each one is caught by one named rule).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DevFaults {
    /// Data packets sent by the device carry a wrong CRC16 (USB-P9).
    pub bad_crc_in: bool,
    /// The device sends DATA0 on every IN transaction (USB-X4 after the first ACK).
    pub stuck_toggle: bool,
    /// No handshake after OUT data (USB-X1).
    pub no_handshake: bool,
    /// Handshakes carry broken PID check bits (USB-P1).
    pub bad_pid_check: bool,
    /// The response starts this many bit times after the packet (default: 4 FS/LS, 24 HS) (USB-L8 if above the limit).
    pub response_delay_bits: Option<f64>,
    /// wTotalLength of the configuration descriptor is wrong (USB-D2).
    pub total_length_error: i32,
    /// Send this many bytes more than wLength to GET_DESCRIPTOR (USB-D4).
    pub extra_descriptor_bytes: usize,
    /// The status stage of control writes is a one-byte DATA1 packet instead of a zero-length one (USB-X10).
    pub bad_status_stage: bool,
    /// SET_INTERFACE does not initialise the data toggles of the interface's endpoints (9.1.1.5): the next IN data of a toggled
    /// endpoint keeps its PID (USB-X4 on the checker, whose sequence was reset).
    pub keep_toggles_on_set_if: bool,
    /// SET_INTERFACE initialises the toggles of every interface's endpoints, not only the addressed one (USB-X4: the other interface's
    /// sequence continues on the bus).
    pub reset_all_toggles_on_set_if: bool,
}

/// A packet-level device behind the [`Device`] shell: every packet the shell receives is handed to it (the class device models of the
/// `usbclass` crate run behind a [`crate::link::LineBus`] this way).
pub trait DevExt: Send {
    /// A packet arrived at bus time `now` (ps); the response.
    fn rx(&mut self, p: &Parsed, now: crate::Ps) -> Option<Reply>;
    /// Bus reset at the given speed.
    fn bus_reset(&mut self, speed: Speed);
}

/// One response of the device.
#[derive(Clone, Debug)]
pub struct Reply {
    pub pkt: Packet,
    pub fault: Fault,
    pub delay_bits: f64,
}

#[derive(Clone, Debug, Default)]
struct Ep {
    /// ENDPOINT_HALT of the OUT direction (and of endpoint 0); `halt_in` is the IN direction (the address bit 7 selects, 9.4.5).
    halt: bool,
    halt_in: bool,
    /// Expected PID bit of the next OUT data.
    rx_toggle: bool,
    /// PID bit of the next IN data.
    tx_toggle: bool,
    /// Length of the IN data sent and not yet acknowledged.
    inflight: Option<usize>,
}

#[derive(Clone, Debug)]
struct Control {
    setup: Setup,
    /// Data to return (IN data stage).
    data: Vec<u8>,
    sent: usize,
    out_len: usize,
    /// Data received in an OUT data stage.
    out_data: Vec<u8>,
    stage: Stage,
    stall: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Data,
    Status,
}

#[derive(Clone, Copy, Debug)]
enum Tok {
    None,
    Out(u8),
    Setup,
    In,
    Ping,
}

/// The device.
pub struct Device {
    pub desc: Descriptors,
    pub speed: Speed,
    pub hs_capable: bool,
    pub faults: DevFaults,
    pub addr: u8,
    pub config: u8,
    eps: [Ep; 4],
    /// Loopback FIFO shared by bulk OUT 1 / IN 1.
    pub fifo: VecDeque<u8>,
    fifo_cap: usize,
    iso_buf: Vec<u8>,
    int_seq: u8,
    ctl: Option<Control>,
    tok: Tok,
    last_in_ep: Option<u8>,
    pending_addr: Option<u8>,
    /// Alternate setting of the interface (1 carries the isochronous endpoints).
    pub alt: u8,
    /// DEVICE_REMOTE_WAKEUP feature (9.4.1, 9.4.5).
    pub remote_wakeup: bool,
    /// Vendor request 0x13: the device may request remote wakeup once suspended (a test hook of the UTMI link models).
    pub wake_armed: bool,
    /// The vendor register file of the control write test (OUT request 0x10 writes it, IN request 0x11 reads it back).
    pub vendor: Vec<u8>,
    /// Alternate setting of interface 1 (descriptors with `two_if`).
    pub alt_if1: u8,
    /// Zero-length packets received on bulk OUT 1 that the IN side has not echoed yet (a message boundary: the loopback returns a
    /// zero-length packet after the bytes of a message that ended with one, 5.8.3).
    zlp_pend: u32,
    /// The packet-level device behind this shell, if any.
    pub ext: Option<Box<dyn DevExt>>,
    /// Bus time of the packet being received (the model-to-model line sets it; a packet-level device behind `ext` uses it).
    pub now: crate::Ps,
    /// Statistics.
    pub stat_out_bytes: u64,
    pub stat_in_bytes: u64,
}

impl Device {
    pub fn new(mut desc: Descriptors, hs_capable: bool) -> Device {
        desc.max_packet0 = if hs_capable { 64 } else { desc.max_packet0.max(8) };
        // the interrupt and isochronous endpoints of the function
        let mps = desc.endpoints.first().map(|e| e.max_packet).unwrap_or(64);
        desc.endpoints.push(EpDesc { address: 0x82, ty: EpType::Interrupt, max_packet: 8, interval: 4 });
        // isochronous endpoints with a payload are not part of the default interface setting (5.6.3): alternate setting 1
        let iso = [EpDesc { address: 0x03, ty: EpType::Isochronous, max_packet: mps.min(64), interval: 1 }, EpDesc { address: 0x83, ty: EpType::Isochronous, max_packet: mps.min(64), interval: 1 }];
        if desc.two_if {
            desc.if1_alt1.extend(iso);
        } else {
            desc.alt1.extend(iso);
        }
        Device {
            desc,
            speed: Speed::Fs,
            hs_capable,
            faults: DevFaults::default(),
            addr: 0,
            config: 0,
            eps: Default::default(),
            fifo: VecDeque::new(),
            fifo_cap: 1024,
            iso_buf: Vec::new(),
            int_seq: 0,
            ctl: None,
            tok: Tok::None,
            last_in_ep: None,
            pending_addr: None,
            alt: 0,
            remote_wakeup: false,
            wake_armed: false,
            vendor: Vec::new(),
            alt_if1: 0,
            zlp_pend: 0,
            ext: None,
            now: 0,
            stat_out_bytes: 0,
            stat_in_bytes: 0,
        }
    }

    /// A bulk loopback device (bulk endpoints of `mps` bytes: 64 at full speed, 512 at high speed).
    pub fn bulk_loopback(hs_capable: bool) -> Device {
        Device::new(Descriptors::bulk_loopback(if hs_capable { 512 } else { 64 }, hs_capable), hs_capable)
    }

    /// Bus reset: default state, address 0, unconfigured (9.1.1).
    pub fn bus_reset(&mut self, speed: Speed) {
        if let Some(x) = self.ext.as_mut() {
            x.bus_reset(speed);
        }
        self.speed = speed;
        self.alt_if1 = 0;
        self.zlp_pend = 0;
        self.addr = 0;
        self.config = 0;
        self.eps = Default::default();
        self.ctl = None;
        self.tok = Tok::None;
        self.last_in_ep = None;
        self.pending_addr = None;
        self.alt = 0;
        self.remote_wakeup = false;
        self.wake_armed = false;
    }

    fn ep_desc(&self, ep: u8, in_dir: bool) -> Option<EpDesc> {
        self.desc.endpoints.iter().chain(&self.desc.alt1).chain(&self.desc.if1_alt1).copied().find(|e| e.number() == ep && e.is_in() == in_dir)
    }

    fn mps(&self, ep: u8, in_dir: bool) -> usize {
        if ep == 0 {
            return usize::from(self.desc.max_packet0);
        }
        self.ep_desc(ep, in_dir).map(|e| usize::from(e.max_packet)).unwrap_or(64)
    }

    /// The isochronous endpoints are in force: alternate setting 1 of interface 0, or of interface 1 with `two_if`.
    fn iso_active(&self) -> bool {
        if self.desc.two_if { self.alt_if1 == 1 } else { self.alt == 1 }
    }

    fn delay(&self) -> f64 {
        self.faults.response_delay_bits.unwrap_or(if self.speed == Speed::Hs { 24.0 } else { 4.0 })
    }

    fn reply(&self, pkt: Packet) -> Option<Reply> {
        let fault = match &pkt {
            Packet::Data { .. } if self.faults.bad_crc_in => Fault::BadCrc,
            Packet::Handshake(_) if self.faults.bad_pid_check => Fault::BadPidCheck,
            _ => Fault::None,
        };
        Some(Reply { pkt, fault, delay_bits: self.delay() })
    }

    /// A packet arrived (already decoded: a corrupted packet is `Parsed::*`, which the device ignores, 8.7.1). Returns the response.
    pub fn rx(&mut self, p: &Parsed) -> Option<Reply> {
        if let Some(x) = self.ext.as_mut() {
            return x.rx(p, self.now);
        }
        let Parsed::Ok(pkt) = p else {
            // a corrupted packet is ignored, and so is the rest of its transaction
            self.tok = Tok::None;
            return None;
        };
        match pkt {
            Packet::Sof { .. } => None,
            Packet::Token { pid, addr, ep } => {
                if *addr != self.addr || *ep > 3 {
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
                        if self.speed != Speed::Hs {
                            return None;
                        }
                        self.on_ping(ep)
                    }
                    _ => None,
                }
            }
            Packet::Data { pid, data } => {
                let tok = self.tok;
                self.tok = Tok::None;
                match tok {
                    Tok::Setup => self.on_setup_data(*pid, data),
                    Tok::Out(ep) => self.on_out_data(ep, *pid, data),
                    _ => None,
                }
            }
            Packet::Handshake(h) => {
                if *h == Pid::Ack
                    && let Some(ep) = self.last_in_ep.take()
                {
                    self.in_acked(ep);
                }
                self.tok = Tok::None;
                None
            }
        }
    }

    fn on_ping(&mut self, ep: u8) -> Option<Reply> {
        if self.eps[usize::from(ep)].halt {
            return self.reply(Packet::Handshake(Pid::Stall));
        }
        let space = self.fifo_cap - self.fifo.len() >= self.mps(1, false);
        if ep == 1 && !space {
            return self.reply(Packet::Handshake(Pid::Nak));
        }
        self.reply(Packet::Handshake(Pid::Ack))
    }

    fn on_setup_data(&mut self, pid: Pid, data: &[u8]) -> Option<Reply> {
        if pid != Pid::Data0 {
            return None;
        }
        let s = Setup::parse(data)?;
        // SETUP re-initialises the control endpoint (8.6.1)
        self.eps[0] = Ep { rx_toggle: true, tx_toggle: true, ..Default::default() };
        self.last_in_ep = None;
        let mut c = Control { setup: s, data: Vec::new(), sent: 0, out_len: 0, out_data: Vec::new(), stage: Stage::Data, stall: false };
        self.control_request(&mut c);
        if s.w_length == 0 || (!s.dir_in() && !c.stall) {
            c.stage = if s.w_length == 0 { Stage::Status } else { Stage::Data };
        }
        if s.dir_in() && c.data.is_empty() && !c.stall {
            c.stage = Stage::Status;
        }
        self.ctl = Some(c);
        self.reply(Packet::Handshake(Pid::Ack))
    }

    fn control_request(&mut self, c: &mut Control) {
        let s = c.setup;
        if s.kind() == 2 && s.recipient() == 0 {
            // the vendor requests of the control write test: 0x10 OUT stores the data stage, 0x11 IN returns it
            match (s.b_request, s.dir_in()) {
                (0x10, false) => {}
                (0x13, false) => self.wake_armed = s.w_value & 1 != 0,
                (0x11, true) => {
                    c.data = self.vendor.clone();
                    c.data.truncate(usize::from(s.w_length));
                }
                _ => c.stall = true,
            }
            return;
        }
        if s.kind() != 0 {
            c.stall = true;
            return;
        }
        match (s.b_request, s.recipient()) {
            (req::GET_DESCRIPTOR, 0) if s.dir_in() => {
                let ty = (s.w_value >> 8) as u8;
                let idx = s.w_value as u8;
                let mut d = match ty {
                    dtype::OTHER_SPEED if self.hs_capable => {
                        let mut v = self.desc.configuration();
                        v[1] = dtype::OTHER_SPEED;
                        Some(v)
                    }
                    // 9.6.1 erratum (2002-05-28): a full-speed-only device answers device_qualifier with a request error
                    dtype::DEVICE_QUALIFIER if !self.hs_capable => None,
                    _ => self.desc.get(ty, idx),
                };
                if ty == dtype::CONFIGURATION && self.faults.total_length_error != 0 {
                    let mut v = self.desc.configuration();
                    let t = (v.len() as i32 + self.faults.total_length_error) as u16;
                    v[2] = t as u8;
                    v[3] = (t >> 8) as u8;
                    d = Some(v);
                }
                match d {
                    Some(mut v) => {
                        v.truncate(usize::from(s.w_length));
                        // fault: ignore wLength and send more (a padded copy of the descriptor)
                        if self.faults.extra_descriptor_bytes > 0 {
                            let n = self.faults.extra_descriptor_bytes;
                            v.extend(std::iter::repeat_n(0u8, n));
                        }
                        c.data = v;
                    }
                    None => c.stall = true,
                }
            }
            (req::SET_ADDRESS, 0) => {
                self.pending_addr = Some((s.w_value & 0x7F) as u8);
            }
            (req::SET_CONFIGURATION, 0) => {
                let v = (s.w_value & 0xFF) as u8;
                if v > 1 {
                    c.stall = true;
                } else {
                    self.config = v;
                    self.alt = 0;
                    for e in self.eps.iter_mut().skip(1) {
                        *e = Ep::default();
                    }
                }
            }
            (req::GET_CONFIGURATION, 0) if s.dir_in() => c.data = vec![self.config],
            (req::GET_STATUS, 2) if s.dir_in() && (s.w_index & 0xF) > 3 => c.stall = true, // an endpoint that does not exist (9.4.5)
            (req::GET_STATUS, r) if s.dir_in() => {
                // 9.4.5: device: D1 remote wakeup; endpoint: D0 halt
                let b0 = match r {
                    0 => u8::from(self.remote_wakeup) << 1,
                    2 => u8::from(self.eps.get((s.w_index & 0xF) as usize).is_some_and(|e| if s.w_index & 0x80 != 0 { e.halt_in } else { e.halt })),
                    _ => 0,
                };
                c.data = vec![b0, 0];
                c.data.truncate(usize::from(s.w_length));
            }
            (req::GET_INTERFACE, 1) if s.dir_in() && s.w_index == 1 && self.desc.two_if => c.data = vec![self.alt_if1],
            (req::GET_INTERFACE, 1) if s.dir_in() && s.w_index == 0 => c.data = vec![self.alt],
            (req::SET_INTERFACE, 1) => {
                // 9.4.10: alternate setting 0 or 1 of the addressed interface; the data toggles of that interface's endpoints are
                // initialised (9.1.1.5), the Halt feature too (9.4.5)
                let iface = s.w_index;
                let (has_alt1, endpoints): (bool, &[usize]) = match (iface, self.desc.two_if) {
                    (0, false) => (!self.desc.alt1.is_empty(), &[1, 2, 3]),
                    (0, true) => (false, &[1, 2]),
                    (1, true) => (!self.desc.if1_alt1.is_empty(), &[3]),
                    _ => (false, &[]),
                };
                if s.w_value > 1 || (s.w_value == 1 && !has_alt1) || (iface != 0 && !(iface == 1 && self.desc.two_if)) {
                    c.stall = true;
                } else {
                    if iface == 1 {
                        self.alt_if1 = s.w_value as u8;
                    } else {
                        self.alt = s.w_value as u8;
                    }
                    if !self.faults.keep_toggles_on_set_if {
                        for &n in endpoints {
                            self.eps[n] = Ep::default();
                        }
                        if self.faults.reset_all_toggles_on_set_if {
                            for e in self.eps.iter_mut().skip(1) {
                                *e = Ep::default();
                            }
                        }
                    }
                }
            }
            (req::CLEAR_FEATURE, 0) | (req::SET_FEATURE, 0) if s.w_value == 1 => self.remote_wakeup = s.b_request == req::SET_FEATURE,
            (req::CLEAR_FEATURE, 2) | (req::SET_FEATURE, 2) if s.w_value == 0 => {
                let ep = (s.w_index & 0xF) as usize;
                if ep < 4 {
                    let set = s.b_request == req::SET_FEATURE;
                    if s.w_index & 0x80 != 0 {
                        self.eps[ep].halt_in = set;
                        if !set {
                            self.eps[ep].tx_toggle = false;
                        }
                    } else {
                        self.eps[ep].halt = set;
                        if !set {
                            self.eps[ep].rx_toggle = false;
                        }
                    }
                }
            }
            (req::CLEAR_FEATURE, _) | (req::SET_FEATURE, _) => c.stall = true,
            _ => c.stall = true,
        }
    }

    fn on_out_data(&mut self, ep: u8, pid: Pid, data: &[u8]) -> Option<Reply> {
        let bit = pid == Pid::Data1;
        let epu = usize::from(ep);
        if ep == 0 {
            let mut c = self.ctl.take()?;
            let r = if c.stall {
                self.reply(Packet::Handshake(Pid::Stall))
            } else if bit != self.eps[0].rx_toggle {
                self.reply(Packet::Handshake(Pid::Ack))
            } else {
                self.eps[0].rx_toggle = !self.eps[0].rx_toggle;
                if c.stage == Stage::Data && !c.setup.dir_in() {
                    c.out_len += data.len();
                    c.out_data.extend_from_slice(data);
                    if c.out_len >= usize::from(c.setup.w_length) || data.len() < self.mps(0, false) {
                        c.stage = Stage::Status;
                        if c.setup.kind() == 2 && c.setup.b_request == 0x10 {
                            self.vendor = c.out_data.clone();
                        }
                    }
                } else {
                    // status stage of a read (zero-length OUT)
                    c.stage = Stage::Status;
                }
                self.reply(Packet::Handshake(Pid::Ack))
            };
            self.ctl = Some(c);
            return r;
        }
        match self.ep_desc(ep, false).map(|e| e.ty) {
            None => None,
            Some(EpType::Isochronous) if !self.iso_active() => None,
            Some(EpType::Isochronous) => {
                self.iso_buf = data.to_vec();
                None
            }
            Some(_) => {
                if self.eps[epu].halt {
                    return self.reply(Packet::Handshake(Pid::Stall));
                }
                if self.faults.no_handshake {
                    return None;
                }
                if bit != self.eps[epu].rx_toggle {
                    return self.reply(Packet::Handshake(Pid::Ack)); // a retransmission after a lost ACK
                }
                if self.fifo_cap - self.fifo.len() < data.len() {
                    return self.reply(Packet::Handshake(Pid::Nak));
                }
                self.fifo.extend(data.iter().copied());
                if data.is_empty() && ep == 1 {
                    self.zlp_pend += 1;
                }
                self.stat_out_bytes += data.len() as u64;
                self.eps[epu].rx_toggle = !self.eps[epu].rx_toggle;
                let full = self.fifo_cap - self.fifo.len() < self.mps(1, false);
                if self.speed == Speed::Hs && full {
                    return self.reply(Packet::Handshake(Pid::Nyet));
                }
                self.reply(Packet::Handshake(Pid::Ack))
            }
        }
    }

    fn data_reply(&self, ep: usize, data: Vec<u8>) -> Option<Reply> {
        let pid = if self.faults.stuck_toggle {
            Pid::Data0
        } else if self.eps[ep].tx_toggle {
            Pid::Data1
        } else {
            Pid::Data0
        };
        self.reply(Packet::Data { pid, data })
    }

    fn on_in(&mut self, ep: u8) -> Option<Reply> {
        let epu = usize::from(ep);
        if ep == 0 {
            let c = self.ctl.take()?;
            let r = self.on_in_ep0(&c);
            self.ctl = Some(c);
            return r;
        }
        let ty = self.ep_desc(ep, true)?.ty;
        if ty == EpType::Isochronous && !self.iso_active() {
            return None;
        }
        let mps = self.mps(ep, true);
        if self.eps[epu].halt_in {
            return self.reply(Packet::Handshake(Pid::Stall));
        }
        match (ep, ty) {
            (1, _) => {
                if self.fifo.is_empty() {
                    if self.zlp_pend > 0 {
                        // the message ended with a zero-length packet: so does its echo (5.8.3)
                        self.eps[epu].inflight = Some(0);
                        self.last_in_ep = Some(ep);
                        return self.data_reply(epu, Vec::new());
                    }
                    return self.reply(Packet::Handshake(Pid::Nak));
                }
                let n = self.eps[epu].inflight.filter(|&n| n > 0).unwrap_or_else(|| self.fifo.len().min(mps));
                self.eps[epu].inflight = Some(n);
                self.last_in_ep = Some(ep);
                let d: Vec<u8> = self.fifo.iter().take(n).copied().collect();
                self.data_reply(epu, d)
            }
            (2, _) => {
                self.eps[epu].inflight = Some(8);
                self.last_in_ep = Some(ep);
                let d: Vec<u8> = (0..8).map(|i| self.int_seq.wrapping_add(i)).collect();
                self.data_reply(epu, d)
            }
            (3, EpType::Isochronous) => {
                // isochronous IN: data (possibly zero length), no handshake, no toggle (8.5.5)
                self.reply(Packet::Data { pid: Pid::Data0, data: self.iso_buf.clone() })
            }
            _ => None,
        }
    }

    fn on_in_ep0(&mut self, c: &Control) -> Option<Reply> {
        if c.stall {
            return self.reply(Packet::Handshake(Pid::Stall));
        }
        let s = c.setup;
        let mps = self.mps(0, true);
        if c.stage == Stage::Status && (s.w_length == 0 || !s.dir_in()) {
            // status stage of a no-data or write request: zero-length DATA1 (8.5.3)
            self.last_in_ep = Some(0);
            let d = if self.faults.bad_status_stage { vec![0u8] } else { Vec::new() };
            return self.reply(Packet::Data { pid: Pid::Data1, data: d });
        }
        if s.dir_in() && c.stage == Stage::Data {
            let remaining = c.data.len() - c.sent;
            let n = remaining.min(mps);
            let chunk = c.data[c.sent..c.sent + n].to_vec();
            self.eps[0].inflight = Some(n);
            self.last_in_ep = Some(0);
            return self.data_reply(0, chunk);
        }
        self.reply(Packet::Handshake(Pid::Nak))
    }

    /// The host acknowledged the last IN data.
    fn in_acked(&mut self, ep: u8) {
        let epu = usize::from(ep);
        let n = self.eps[epu].inflight.take().unwrap_or(0);
        self.eps[epu].tx_toggle = !self.eps[epu].tx_toggle;
        self.stat_in_bytes += n as u64;
        match ep {
            0 => {
                if let Some(mut c) = self.ctl.take() {
                    if c.stage == Stage::Status && (c.setup.w_length == 0 || !c.setup.dir_in()) {
                        if let Some(a) = self.pending_addr.take() {
                            self.addr = a;
                        }
                        self.ctl = None;
                        return;
                    }
                    c.sent += n;
                    if n < self.mps(0, true) || c.sent >= usize::from(c.setup.w_length) {
                        c.stage = Stage::Status;
                    }
                    self.ctl = Some(c);
                }
            }
            1 => {
                for _ in 0..n {
                    self.fifo.pop_front();
                }
                if n == 0 {
                    self.zlp_pend = self.zlp_pend.saturating_sub(1);
                }
            }
            2 => self.int_seq = self.int_seq.wrapping_add(1),
            _ => {}
        }
    }
}
