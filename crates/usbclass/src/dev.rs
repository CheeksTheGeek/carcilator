// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The device side: [`Function`] is what a class device model implements (descriptors, class requests, endpoint traffic at transfer
//! level); [`Dev`] adds the standard requests of USB 2.0 chapter 9 (addresses, descriptors, configuration, alternate settings, halt)
//! around it; [`LoopPipe`] connects a class driver written against [`Pipe`] to a [`Dev`] in memory, without bus timing.

use crate::Ps;
use crate::bytes::B;
use crate::walk::{T_CONFIG, T_DEVICE, T_STRING};
use crate::xfer::{Pipe, R, Rate, XErr};
use std::collections::{BTreeMap, BTreeSet};
use usb::desc::Setup;

/// A device model's answer to a control request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ctl {
    /// IN data stage (truncated to wLength), or the status stage of a request without data.
    Data(Vec<u8>),
    Stall,
}

/// A device model's answer to a bulk / interrupt IN transaction sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum In {
    Data(Vec<u8>),
    Nak,
    Stall,
}

/// A device model's answer to OUT data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Out {
    Ack,
    Nak,
    Stall,
}

/// The device descriptor fields a function chooses.
#[derive(Clone, Copy, Debug)]
pub struct DevInfo {
    pub class: u8,
    pub sub: u8,
    pub proto: u8,
    pub vid: u16,
    pub pid: u16,
    pub bcd_usb: u16,
}

impl DevInfo {
    pub fn new(class: u8, sub: u8, proto: u8) -> DevInfo {
        DevInfo { class, sub, proto, vid: 0x1209, pid: 0xC1A5, bcd_usb: 0x0200 }
    }
}

/// A class function: everything above the standard requests.
pub trait Function: Send {
    fn info(&self) -> DevInfo;
    /// The interface, endpoint and class-specific descriptors of the one configuration, and the number of interfaces.
    fn body(&self, rate: Rate) -> (Vec<u8>, u8);
    fn strings(&self) -> Vec<String> {
        vec!["carc-models".into(), "usb class model".into(), "0123456789AB".into()]
    }
    /// A request that is not a standard request, any recipient.
    fn class_ctl(&mut self, s: &Setup, out: &[u8]) -> Ctl;
    /// The Binary Object Store descriptor (USB 3.2 9.6.2), `None` when the function has none.
    fn bos(&self) -> Option<Vec<u8>> {
        None
    }
    /// GET_DESCRIPTOR addressed to an interface (HID report descriptor, ...): `ty` / `idx` are wValue's two bytes.
    fn iface_desc(&self, _iface: u8, _ty: u8, _idx: u8) -> Option<Vec<u8>> {
        None
    }
    fn bulk_out(&mut self, _ep: u8, _sid: u16, _data: &[u8]) -> Out {
        Out::Stall
    }
    fn bulk_in(&mut self, _ep: u8, _sid: u16, _max: usize) -> In {
        In::Stall
    }
    fn int_in(&mut self, _ep: u8) -> In {
        In::Nak
    }
    fn iso_out(&mut self, _ep: u8, _data: &[u8]) {}
    fn iso_in(&mut self, _ep: u8) -> Option<Vec<u8>> {
        None
    }
    /// SET_INTERFACE: false answers STALL.
    fn set_alt(&mut self, _iface: u8, alt: u8) -> bool {
        alt == 0
    }
    /// Time passed (ps).
    fn tick(&mut self, _ps: Ps) {}
    /// The transfers of bulk IN endpoint `ep` end with a short packet (a zero-length packet when the length is a multiple of the
    /// packet size): the packet-level model ([`crate::pdev`]) appends the zero-length packet. `false`: the host knows the length.
    fn in_term(&self, _ep: u8) -> bool {
        false
    }
    /// The size the next bulk IN transfer is limited to by the protocol (the host's request), when the function knows it: the
    /// packet-level model asks the function for that many bytes.
    fn in_max_hint(&self, _ep: u8) -> Option<usize> {
        None
    }
    /// The bytes the current bulk OUT transfer still expects, when the function knows (the data stage of a command): the packet-level
    /// model delivers the transfer to the function when that many bytes arrived, not only at a short packet.
    fn out_len_hint(&self, _ep: u8) -> Option<usize> {
        None
    }
    /// Bus reset / SET_CONFIGURATION(0): back to the unconfigured state.
    fn reset(&mut self) {}
    /// A class-specific clear of the halt of endpoint `ep` (the standard CLEAR_FEATURE has been applied).
    fn halt_cleared(&mut self, _ep: u8) {}
}

/// A function plus the standard requests.
pub struct Dev<F: Function> {
    pub f: F,
    pub rate: Rate,
    pub addr: u8,
    /// SET_CONFIGURATION value (0: unconfigured).
    pub config: u8,
    pub alts: BTreeMap<u8, u8>,
    pub halted: BTreeSet<u8>,
    pub remote_wakeup: bool,
    /// Defect: report this wTotalLength error (descriptor negatives).
    pub total_len_error: i32,
}

impl<F: Function> Dev<F> {
    pub fn new(f: F, rate: Rate) -> Dev<F> {
        Dev { f, rate, addr: 0, config: 0, alts: BTreeMap::new(), halted: BTreeSet::new(), remote_wakeup: false, total_len_error: 0 }
    }

    pub fn device_desc(&self) -> Vec<u8> {
        let i = self.f.info();
        let mps0 = match self.rate {
            Rate::Ls => 8,
            Rate::Fs => 64,
            Rate::Hs => 64,
            Rate::Ss => 9,
        };
        let bcd = if self.rate == Rate::Ss { 0x0300 } else { i.bcd_usb };
        vec![18, T_DEVICE, bcd as u8, (bcd >> 8) as u8, i.class, i.sub, i.proto, mps0, i.vid as u8, (i.vid >> 8) as u8, i.pid as u8, (i.pid >> 8) as u8, 0, 1, 1, 2, 3, 1]
    }

    pub fn config_desc(&self) -> Vec<u8> {
        let (body, n) = self.f.body(self.rate);
        let total = (9 + body.len()) as i32 + self.total_len_error;
        let mut v = vec![9, T_CONFIG, total as u8, (total >> 8) as u8, n, 1, 0, 0x80, 50];
        v.extend(body);
        v
    }

    fn string_desc(&self, idx: u8) -> Option<Vec<u8>> {
        if idx == 0 {
            return Some(vec![4, T_STRING, 9, 4]);
        }
        let all = self.f.strings();
        let s = all.get(usize::from(idx) - 1)?;
        let u: Vec<u16> = s.encode_utf16().collect();
        let mut v = vec![(2 + 2 * u.len()) as u8, T_STRING];
        for c in u {
            v.extend_from_slice(&c.to_le_bytes());
        }
        Some(v)
    }

    pub fn bus_reset(&mut self) {
        self.addr = 0;
        self.config = 0;
        self.alts.clear();
        self.halted.clear();
        self.remote_wakeup = false;
        self.f.reset();
    }

    fn alt_of(&self, iface: u8) -> u8 {
        self.alts.get(&iface).copied().unwrap_or(0)
    }

    /// A control request (setup + data stage).
    pub fn control(&mut self, s: &Setup, out: &[u8]) -> Ctl {
        let r = if s.kind() == 0 { self.std(s, out) } else { self.f.class_ctl(s, out) };
        match r {
            Ctl::Data(mut d) => {
                if s.dir_in() {
                    d.truncate(usize::from(s.w_length));
                }
                Ctl::Data(d)
            }
            Ctl::Stall => Ctl::Stall,
        }
    }

    fn std(&mut self, s: &Setup, _out: &[u8]) -> Ctl {
        let ok = Ctl::Data(Vec::new());
        match (s.bm_request_type, s.b_request) {
            (0x80, 6) => {
                let (ty, idx) = ((s.w_value >> 8) as u8, s.w_value as u8);
                match ty {
                    1 => Ctl::Data(self.device_desc()),
                    2 if idx == 0 => Ctl::Data(self.config_desc()),
                    3 => self.string_desc(idx).map_or(Ctl::Stall, Ctl::Data),
                    0x0F => self.f.bos().map_or(Ctl::Stall, Ctl::Data),
                    _ => Ctl::Stall,
                }
            }
            (0x81, 6) => self.f.iface_desc(s.w_index as u8, (s.w_value >> 8) as u8, s.w_value as u8).map_or(Ctl::Stall, Ctl::Data),
            (0x00, 5) => {
                self.addr = s.w_value as u8;
                ok
            }
            (0x00, 9) => {
                if s.w_value == 0 || s.w_value == 1 {
                    self.config = s.w_value as u8;
                    self.halted.clear();
                    self.alts.clear();
                    if s.w_value == 0 {
                        self.f.reset();
                    } else {
                        let (_, n) = self.f.body(self.rate);
                        for i in 0..n {
                            self.f.set_alt(i, 0);
                        }
                    }
                    ok
                } else {
                    Ctl::Stall
                }
            }
            (0x80, 8) => Ctl::Data(vec![self.config]),
            (0x81, 10) => Ctl::Data(vec![self.alt_of(s.w_index as u8)]),
            (0x01, 11) => {
                let (iface, alt) = (s.w_index as u8, s.w_value as u8);
                if self.config != 0 && self.f.set_alt(iface, alt) {
                    self.alts.insert(iface, alt);
                    let gone: Vec<u8> = self.halted.iter().copied().collect();
                    for e in gone {
                        self.halted.remove(&e);
                    }
                    ok
                } else {
                    Ctl::Stall
                }
            }
            (0x80, 0) => Ctl::Data(vec![u8::from(self.remote_wakeup) << 1, 0]),
            (0x81, 0) => Ctl::Data(vec![0, 0]),
            (0x82, 0) => Ctl::Data(vec![u8::from(self.halted.contains(&(s.w_index as u8))), 0]),
            (0x02, 1) if s.w_value == 0 => {
                let ep = s.w_index as u8;
                self.halted.remove(&ep);
                self.f.halt_cleared(ep);
                ok
            }
            (0x02, 3) if s.w_value == 0 => {
                self.halted.insert(s.w_index as u8);
                ok
            }
            (0x00, 1) if s.w_value == 1 => {
                self.remote_wakeup = false;
                ok
            }
            (0x00, 3) if s.w_value == 1 => {
                self.remote_wakeup = true;
                ok
            }
            _ => Ctl::Stall,
        }
    }

    pub fn bulk_out(&mut self, ep: u8, sid: u16, data: &[u8]) -> Out {
        if self.config == 0 || self.halted.contains(&(ep & 0xF)) {
            return Out::Stall;
        }
        let r = self.f.bulk_out(ep, sid, data);
        if r == Out::Stall {
            self.halted.insert(ep & 0xF);
        }
        r
    }

    pub fn bulk_in(&mut self, ep: u8, sid: u16, max: usize) -> In {
        if self.config == 0 || self.halted.contains(&(0x80 | (ep & 0xF))) {
            return In::Stall;
        }
        let r = self.f.bulk_in(ep, sid, max);
        if r == In::Stall {
            self.halted.insert(0x80 | (ep & 0xF));
        }
        r
    }
}

/// A [`Pipe`] to a [`Dev`] in memory. Time only moves with [`Pipe::wait`] (and 1 us per transfer).
pub struct LoopPipe<F: Function> {
    pub dev: Dev<F>,
    pub t: Ps,
    /// Enumerated: the configuration descriptor the host read.
    pub cfg: Vec<u8>,
}

impl<F: Function> LoopPipe<F> {
    pub fn new(f: F, rate: Rate) -> LoopPipe<F> {
        let mut dev = Dev::new(f, rate);
        dev.addr = 1;
        dev.config = 1;
        let _ = dev.control(&Setup::set_configuration(1), &[]);
        let cfg = dev.config_desc();
        LoopPipe { dev, t: 0, cfg }
    }

    fn step(&mut self) {
        self.t += 1_000_000;
        self.dev.f.tick(1_000_000);
    }
}

impl<F: Function> Pipe for LoopPipe<F> {
    fn now(&self) -> Ps {
        self.t
    }
    fn rate(&self) -> Rate {
        self.dev.rate
    }
    fn config(&self) -> Vec<u8> {
        self.cfg.clone()
    }
    fn device(&self) -> Vec<u8> {
        self.dev.device_desc()
    }
    async fn control(&mut self, s: Setup, out: &[u8]) -> R<Vec<u8>> {
        self.step();
        match self.dev.control(&s, out) {
            Ctl::Data(d) => Ok(d),
            Ctl::Stall => Err(XErr::Stall),
        }
    }
    async fn bulk_out(&mut self, ep: u8, sid: u16, data: &[u8], _zlp: bool) -> R<()> {
        self.step();
        match self.dev.bulk_out(ep, sid, data) {
            Out::Ack => Ok(()),
            Out::Nak => Err(XErr::Nak),
            Out::Stall => Err(XErr::Stall),
        }
    }
    async fn bulk_in(&mut self, ep: u8, sid: u16, max: usize) -> R<Vec<u8>> {
        self.step();
        match self.dev.bulk_in(ep, sid, max) {
            In::Data(d) if d.len() > max => Err(XErr::Proto(format!("babble: {} bytes for a transfer of {max}", d.len()))),
            In::Data(d) => Ok(d),
            In::Nak => Err(XErr::Nak),
            In::Stall => Err(XErr::Stall),
        }
    }
    async fn int_in(&mut self, ep: u8) -> R<Vec<u8>> {
        self.step();
        if self.dev.config == 0 {
            return Err(XErr::Stall);
        }
        match self.dev.f.int_in(ep) {
            In::Data(d) => Ok(d),
            In::Nak => Err(XErr::Nak),
            In::Stall => Err(XErr::Stall),
        }
    }
    async fn iso_out(&mut self, ep: u8, data: &[u8]) -> R<()> {
        self.step();
        self.dev.f.iso_out(ep, data);
        Ok(())
    }
    async fn iso_in(&mut self, ep: u8) -> R<Option<Vec<u8>>> {
        self.step();
        Ok(self.dev.f.iso_in(ep))
    }
    async fn set_interface(&mut self, iface: u8, alt: u8) -> R<()> {
        self.control(Setup::new(0x01, 11, u16::from(alt), u16::from(iface), 0), &[]).await.map(|_| ())
    }
    async fn clear_halt(&mut self, ep: u8) -> R<()> {
        self.control(Setup::new(0x02, 1, 0, u16::from(ep), 0), &[]).await.map(|_| ())
    }
    async fn wait(&mut self, ps: Ps) {
        let mut left = ps;
        while left > 0 {
            let d = left.min(1_000_000_000);
            self.t += d;
            self.dev.f.tick(d);
            left -= d;
        }
    }
}

/// Whether a descriptor set is the one the device reported (helper for the tests).
pub fn desc_len(d: &[u8]) -> usize {
    usize::from(B(d).u8(0))
}
