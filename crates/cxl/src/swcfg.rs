// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io configuration and routing through a single-level switch (CXL 4.0 8.1.5, the Type 1 headers of the Upstream Switch Port and the Downstream Switch Ports): bus numbering
//! (Primary / Secondary / Subordinate Bus Number), the routing of configuration requests by bus number, the routing of memory requests by the Type 1 memory windows
//! (Memory Base / Limit, the 64-bit Prefetchable Memory Base / Limit with the upper 32 bits registers, PCIe 6.0 7.5.1.3.8 to 7.5.1.3.10), of I/O requests by the I/O Base / Limit
//! window (16- and 32-bit I/O addressing, 7.5.1.3.6, 7.5.1.3.11), the Command register gates (I/O Space Enable, Memory Space Enable, Bus Master Enable), BAR 0 of the Upstream
//! Port (where the switch's CXL component registers live), and the Upstream direction: requests and completions received on a Downstream Port go to a peer port, the Upstream
//! Port's BAR or out of the switch, subject to the ACS controls of `swacs`. The HDM decoders of the switch are programmed by memory writes that this routing delivers to the
//! Upstream Port's BAR (`cxl-carc` `swtop`), the decoders of the devices by memory writes forwarded through the Downstream Port windows.
//!
//! Not modelled: the CXL Alternate Memory / Prefetchable / Bus ranges of the DVSEC for Ports (8.1.5.3 to 8.1.5.10; they are decoded only when `Alt Memory and ID Space Enable`
//! of the Port Control Extensions is 1, which firmware keeps 0 in PCIe mode), the ISA Enable and VGA Enable bits of the Bridge Control register, FPB routing, multicast.
//! Defined here: windows of two ports that overlap are resolved in port order (software error in the specification); a 64-bit-format request below 4 GB is not judged
//! (2.2.4.1: the Receiver's behaviour is not specified).
//!
//! Configuration routing (PCIe Base 6.0 7.3.3, written from its description): a Type 0 request to the Upstream Port's bus and Device 0 is for the Upstream Port's own header; a
//! Type 1 request whose bus number equals the Upstream Port's Secondary Bus Number addresses the Downstream Port with that Device Number (its own header); a Type 1 request with
//! a bus number in a Downstream Port's Secondary .. Subordinate range is forwarded on that port, converted to Type 0 when the bus number equals its Secondary Bus Number;
//! anything else is an Unsupported Request (not forwarded).

use crate::report::Reporter;
use crate::rules::Rule;
use crate::swacs::{AcsFaults, AcsRegs};
use crate::swref::{self, RefPort};
use periph::Ps;

/// A Type 1 header: the registers of 7.5.1.3 the switch models (offset 18h bus numbers; 1Ch I/O Base / Limit and Secondary Status; 20h Memory Base / Limit; 24h to 2Ch Prefetchable
/// Base / Limit and the upper 32 bits; 30h I/O Base / Limit Upper 16 Bits; Command, BAR 0).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Type1 {
    pub pri: u8,
    pub sec: u8,
    pub sub: u8,
    pub vid: u16,
    pub did: u16,
    /// Command register (offset 04h): bit 0 I/O Space Enable, bit 1 Memory Space Enable, bit 2 Bus Master Enable.
    pub cmd: u16,
    /// This port has a BAR 0 of 64 KB (the Upstream Port: its component registers).
    pub has_bar: bool,
    pub bar0: u32,
    /// Memory Base / Memory Limit (offset 20h / 22h): the upper 12 bits are Address[31:20], the lower 4 bits read zero.
    pub mem_base: u16,
    pub mem_limit: u16,
    /// The I/O window registers are implemented (optional, 7.5.1.3.6); `io32`: 32-bit I/O addressing (the low nibble of I/O Base / Limit reads 1h, the upper 16 bits registers exist).
    pub io_impl: bool,
    pub io32: bool,
    /// I/O Base / I/O Limit (offset 1Ch / 1Dh): bits 7:4 are Address[15:12]; I/O Base / Limit Upper 16 Bits (offset 30h / 32h).
    pub io_base: u8,
    pub io_limit: u8,
    pub io_base_up: u16,
    pub io_limit_up: u16,
    /// The Prefetchable Memory registers are implemented (64-bit: the low nibble reads 1h); Prefetchable Memory Base / Limit (24h / 26h) and the upper 32 bits (28h / 2Ch).
    pub pf_impl: bool,
    pub pf_base: u16,
    pub pf_limit: u16,
    pub pf_base_up: u32,
    pub pf_limit_up: u32,
    /// Secondary Status (offset 1Eh): only bit 11, Signaled Target Abort (RW1C), is modelled.
    pub sec_status: u16,
}

/// Size of BAR 0 of the Upstream Switch Port (component register block, 64 KB).
pub const USP_BAR_SIZE: u64 = 0x1_0000;
/// Secondary Status bit 11: Signaled Target Abort.
pub const STA: u16 = 1 << 11;

impl Type1 {
    pub fn read32(&self, off: u16) -> u32 {
        match off {
            0x00 => self.vid as u32 | (self.did as u32) << 16,
            0x08 => 0x0604_0000, // class code PCI-to-PCI bridge, revision 0
            0x04 => self.cmd as u32,
            0x0C => 1 << 16, // header type 1
            0x10 => self.bar0,
            0x18 => self.pri as u32 | (self.sec as u32) << 8 | (self.sub as u32) << 16,
            0x1C => {
                let nib = self.io32 as u32;
                let io = if self.io_impl { (self.io_base as u32 | nib) | (self.io_limit as u32 | nib) << 8 } else { 0 };
                io | (self.sec_status as u32) << 16
            }
            0x20 => self.mem_base as u32 | (self.mem_limit as u32) << 16,
            0x24 => {
                if self.pf_impl { (self.pf_base as u32 | 1) | (self.pf_limit as u32 | 1) << 16 } else { 0 }
            }
            0x28 if self.pf_impl => self.pf_base_up,
            0x2C if self.pf_impl => self.pf_limit_up,
            0x30 => {
                if self.io_impl && self.io32 { self.io_base_up as u32 | (self.io_limit_up as u32) << 16 } else { 0 }
            }
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32) {
        match off {
            0x04 => self.cmd = v as u16 & 7,
            0x10 if self.has_bar => self.bar0 = v & !(USP_BAR_SIZE as u32 - 1),
            0x18 => {
                self.pri = v as u8;
                self.sec = (v >> 8) as u8;
                self.sub = (v >> 16) as u8;
            }
            0x1C => {
                if self.io_impl {
                    self.io_base = v as u8 & 0xF0;
                    self.io_limit = (v >> 8) as u8 & 0xF0;
                }
                self.sec_status &= !((v >> 16) as u16 & STA);
            }
            0x20 => {
                self.mem_base = v as u16 & 0xFFF0;
                self.mem_limit = (v >> 16) as u16 & 0xFFF0;
            }
            0x24 if self.pf_impl => {
                self.pf_base = v as u16 & 0xFFF0;
                self.pf_limit = (v >> 16) as u16 & 0xFFF0;
            }
            0x28 if self.pf_impl => self.pf_base_up = v,
            0x2C if self.pf_impl => self.pf_limit_up = v,
            0x30 if self.io_impl && self.io32 => {
                self.io_base_up = v as u16;
                self.io_limit_up = (v >> 16) as u16;
            }
            _ => {}
        }
    }

    /// The non-prefetchable memory window the bridge forwards (Memory Base .. Memory Limit with Address[19:0] = 00000h / FFFFFh), if it is not empty.
    pub fn window(&self) -> Option<(u64, u64)> {
        let (b, l) = ((self.mem_base as u64) << 16, ((self.mem_limit as u64) << 16) | 0xF_FFFF);
        (b <= l).then_some((b, l))
    }

    /// The prefetchable window: a 64-bit base and limit.
    pub fn pf_window(&self) -> Option<(u64, u64)> {
        if !self.pf_impl {
            return None;
        }
        let b = (self.pf_base_up as u64) << 32 | (self.pf_base as u64) << 16;
        let l = (self.pf_limit_up as u64) << 32 | (self.pf_limit as u64) << 16 | 0xF_FFFF;
        (b <= l).then_some((b, l))
    }

    /// The I/O window (32-bit I/O addresses).
    pub fn io_window(&self) -> Option<(u64, u64)> {
        if !self.io_impl {
            return None;
        }
        let (ub, ul) = if self.io32 { (self.io_base_up as u64, self.io_limit_up as u64) } else { (0, 0) };
        let b = ub << 16 | (self.io_base as u64) << 8;
        let l = ul << 16 | (self.io_limit as u64) << 8 | 0xFFF;
        (b <= l).then_some((b, l))
    }

    pub fn mse(&self) -> bool {
        self.cmd & 2 != 0
    }

    pub fn iose(&self) -> bool {
        self.cmd & 1 != 0
    }

    pub fn bme(&self) -> bool {
        self.cmd & 4 != 0
    }
}

/// Where a configuration request goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CfgRoute {
    /// The Upstream Port's own header.
    Usp,
    /// The header of Downstream Port `i`.
    DspHdr(usize),
    /// Forward on Downstream Port `i`; `true`: converted to a Type 0 request (the target is the device on the port's secondary bus).
    Down(usize, bool),
    /// Unsupported Request.
    Ur,
}

/// Where a memory request from the Upstream Port's link goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemRoute {
    /// BAR 0 of the Upstream Port (the switch's own registers).
    Usp,
    /// Forward on Downstream Port `i`.
    Down(usize),
    /// Claimed by nobody: Unsupported Request (a non-posted request) or dropped (a posted one).
    Ur,
}

/// Where an I/O request from the Upstream Port's link goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IoRoute {
    Down(usize),
    Ur,
}

/// What a Downstream Port does with an Upstream TLP it received on its secondary side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpDid {
    /// BAR 0 of the Upstream Port.
    Usp,
    /// Routed to the egress of Downstream Port `i` (peer-to-peer, directly).
    Peer(usize),
    /// Forwarded Upstream out of the switch.
    Up,
    /// Unsupported Request: the Completion status sent for a Non-Posted Request (`Some(1)`), nothing for a Posted one (`None`).
    Ur(Option<u8>),
    /// ACS Violation: the Completion status sent for a Non-Posted Request (Completer Abort is 4), nothing for a Posted one.
    Viol(Option<u8>),
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SwCfgFaults {
    /// Forward a Type 1 request that no Downstream Port's bus range contains on Downstream Port 0 (CXL-SW4).
    pub forward_out_of_range: bool,
    /// Forward a memory request on the Downstream Port after the one whose window contains it (CXL-SW5).
    pub mem_wrong_port: bool,
    /// Forward a memory request that no window contains on Downstream Port 0 (CXL-SW6).
    pub mem_forward_miss: bool,
    /// Prefetchable window: the forwarded port is the next one (CXL-SW7).
    pub pf_wrong_port: bool,
    /// Prefetchable window: Address[19:0] of the limit decode as 00000h, not F FFFFh (CXL-SW7).
    pub pf_limit_exclusive: bool,
    /// Prefetchable window: the upper 32 bits of the address are not decoded, so a request above 4 GB aliases onto a window below (CXL-SW6, a request forwarded that nothing claims).
    pub pf_ignore_upper: bool,
    /// I/O window: the next port (CXL-SW8).
    pub io_wrong_port: bool,
    /// I/O window: Address[11:0] of the limit decode as 000h, not FFFh (CXL-SW8).
    pub io_limit_exclusive: bool,
    /// An I/O request that no window claims goes to port 0 (CXL-SW9).
    pub io_forward_miss: bool,
    /// I/O Space Enable is ignored (CXL-SW9).
    pub io_ignore_iose: bool,
    /// 16-bit I/O addressing without the check of Address[31:16] (CXL-SW9).
    pub io16_alias: bool,
    /// The low nibble of the Prefetchable Base / Limit reads 0 (CXL-SW10).
    pub pf_nibble_zero: bool,
    /// The I/O Base / Limit upper 16 bits registers of a 16-bit-I/O bridge are writable (CXL-SW10).
    pub io_up_writable: bool,
    /// Bus Master Enable is ignored for Upstream requests (CXL-SW11).
    pub bme_ignored: bool,
    /// An Upstream request for a peer is sent Upstream although no ACS control applies (CXL-SW12).
    pub up_misroute: bool,
}

#[derive(Clone, Debug)]
pub struct SwCfg {
    pub usp: Type1,
    pub dsp: Vec<Type1>,
    /// Port Number (Link Capabilities) of each Downstream Port.
    pub ports: Vec<u8>,
    /// ACS Extended Capability of each Downstream Port.
    pub acs: Vec<AcsRegs>,
    pub f: SwCfgFaults,
    pub fa: AcsFaults,
}

impl SwCfg {
    pub fn new(ndsp: usize) -> SwCfg {
        SwCfg::with_ports((1..=ndsp as u8).collect())
    }

    /// A switch whose Downstream Ports have these Port Numbers.
    pub fn with_ports(ports: Vec<u8>) -> SwCfg {
        let hdr = |vid, did, bar| Type1 { vid, did, has_bar: bar, io_impl: true, io32: true, pf_impl: true, ..Default::default() };
        SwCfg {
            usp: hdr(0x1E98, 0x0A00, true),
            dsp: (0..ports.len()).map(|i| hdr(0x1E98, 0x0A10 + i as u16, false)).collect(),
            acs: ports.iter().map(|p| AcsRegs::new(*p)).collect(),
            ports,
            f: SwCfgFaults::default(),
            fa: AcsFaults::default(),
        }
    }

    /// The routing the bus numbers prescribe. `bus` is the bus number of the request, `dev` its Device Number.
    pub fn route(&self, type1: bool, bus: u8, dev: u8) -> CfgRoute {
        if !type1 {
            return if bus == self.usp.pri && dev == 0 { CfgRoute::Usp } else { CfgRoute::Ur };
        }
        if bus == self.usp.sec {
            return if (dev as usize) < self.dsp.len() { CfgRoute::DspHdr(dev as usize) } else { CfgRoute::Ur };
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if d.sec != 0 && bus >= d.sec && bus <= d.sub {
                return CfgRoute::Down(i, bus == d.sec);
            }
        }
        CfgRoute::Ur
    }

    /// What the switch does (with its fault knob).
    pub fn forward(&self, type1: bool, bus: u8, dev: u8) -> CfgRoute {
        match self.route(type1, bus, dev) {
            CfgRoute::Ur if self.f.forward_out_of_range && type1 && bus != self.usp.sec => CfgRoute::Down(0, false),
            r => r,
        }
    }

    pub(crate) fn in_np(&self, d: &Type1, addr: u64) -> bool {
        d.window().is_some_and(|(b, l)| addr >= b && addr <= l)
    }

    pub(crate) fn in_pf(&self, d: &Type1, addr: u64) -> bool {
        // the bug: a window whose upper 32 bits registers are both 0 is decoded on Address[31:0] only
        let addr = if self.f.pf_ignore_upper && d.pf_base_up == 0 && d.pf_limit_up == 0 { addr & 0xFFFF_FFFF } else { addr };
        // the bug: Address[19:0] of the limit taken as 00000h instead of F FFFFh
        d.pf_window().is_some_and(|(b, l)| addr >= b && addr <= if self.f.pf_limit_exclusive { l & !0xF_FFFF } else { l })
    }

    pub(crate) fn in_mem(&self, d: &Type1, addr: u64) -> bool {
        self.in_np(d, addr) || self.in_pf(d, addr)
    }

    pub(crate) fn in_io(&self, d: &Type1, addr: u64) -> bool {
        let w = if self.f.io16_alias && !d.io32 { d.io_window().map(|(b, l)| (b & 0xFFFF, l & 0xFFFF)) } else { d.io_window() };
        let a = if self.f.io16_alias && !d.io32 { addr & 0xFFFF } else { addr };
        // the bug: Address[11:0] of the limit taken as 000h instead of FFFh
        w.is_some_and(|(b, l)| a >= b && a <= if self.f.io_limit_exclusive { l & !0xFFF } else { l })
    }

    pub(crate) fn bar_hit(&self, addr: u64) -> bool {
        self.usp.mse() && self.usp.has_bar && self.usp.bar0 != 0 && addr >= self.usp.bar0 as u64 && addr < self.usp.bar0 as u64 + USP_BAR_SIZE
    }

    /// The routing the memory windows prescribe: the Upstream Port's BAR 0 first, then (inside the Upstream Port's own windows, with Memory Space Enable) the Downstream Port
    /// whose non-prefetchable or prefetchable window contains the address and whose Memory Space Enable is set.
    pub fn route_mem(&self, addr: u64) -> MemRoute {
        if self.bar_hit(addr) {
            return MemRoute::Usp;
        }
        if !self.usp.mse() || !self.in_mem(&self.usp, addr) {
            return MemRoute::Ur;
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if d.mse() && self.in_mem(d, addr) {
                return MemRoute::Down(i);
            }
        }
        MemRoute::Ur
    }

    /// What the switch does with a memory request (with its fault knobs).
    pub fn forward_mem(&self, addr: u64) -> MemRoute {
        let n = self.dsp.len();
        let pf_hit = |i: usize| self.in_pf(&self.dsp[i], addr) && !self.in_np(&self.dsp[i], addr);
        match self.route_mem(addr) {
            MemRoute::Down(i) if self.f.mem_wrong_port && !pf_hit(i) => MemRoute::Down((i + 1) % n),
            MemRoute::Down(i) if self.f.pf_wrong_port && pf_hit(i) => MemRoute::Down((i + 1) % n),
            MemRoute::Ur if self.f.mem_forward_miss => MemRoute::Down(0),
            r => r,
        }
    }

    /// The routing the I/O windows prescribe.
    pub fn route_io(&self, addr: u32) -> IoRoute {
        let a = addr as u64;
        if !self.usp.iose() || !self.in_io(&self.usp, a) {
            return IoRoute::Ur;
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if d.iose() && self.in_io(d, a) {
                return IoRoute::Down(i);
            }
        }
        IoRoute::Ur
    }

    /// What the switch does with an I/O request (with its fault knobs).
    pub fn forward_io(&self, addr: u32) -> IoRoute {
        let n = self.dsp.len();
        let a = addr as u64;
        match self.route_io(addr) {
            IoRoute::Down(i) if self.f.io_wrong_port => IoRoute::Down((i + 1) % n),
            IoRoute::Ur if self.f.io_forward_miss => IoRoute::Down(0),
            IoRoute::Ur if self.f.io_ignore_iose => {
                // the same decode without the Command gates
                let g = |d: &Type1| self.in_io(d, a);
                if g(&self.usp) { self.dsp.iter().position(g).map_or(IoRoute::Ur, IoRoute::Down) } else { IoRoute::Ur }
            }
            r => r,
        }
    }

    pub fn read_hdr(&self, r: CfgRoute, off: u16) -> u32 {
        match r {
            CfgRoute::Usp => self.usp.read32(off),
            CfgRoute::DspHdr(i) => {
                let d = &self.dsp[i];
                let v = if off >= crate::swref::acs::OFF {
                    self.acs[i].read32(off)
                } else if self.f.io_up_writable && off == 0x30 {
                    d.io_base_up as u32 | (d.io_limit_up as u32) << 16
                } else {
                    d.read32(off)
                };
                if self.f.pf_nibble_zero && off == 0x24 { v & !0x0001_0001 } else { v }
            }
            _ => 0xFFFF_FFFF,
        }
    }

    pub fn write_hdr(&mut self, r: CfgRoute, off: u16, v: u32) {
        match r {
            CfgRoute::Usp => self.usp.write32(off, v),
            CfgRoute::DspHdr(i) => {
                if off >= crate::swref::acs::OFF {
                    let fa = self.fa;
                    self.acs[i].write32(off, v, &fa);
                } else {
                    self.dsp[i].write32(off, v);
                    if self.f.io_up_writable && off == 0x30 && !self.dsp[i].io32 {
                        self.dsp[i].io_base_up = v as u16;
                        self.dsp[i].io_limit_up = (v >> 16) as u16;
                    }
                }
            }
            _ => {}
        }
    }
}

/// What the checker sees: the requests arriving at the Upstream Port and what the switch did, the TLPs arriving at a Downstream Port and what the switch did, and the
/// configuration writes and read data of the Type 1 headers and ACS capabilities.
#[derive(Clone, Copy, Debug)]
pub enum SwCfgEv {
    /// The registers of the Upstream Port (`None`) or of Downstream Port `i` as decoded state (back-compatible: the checker converts it, applying no mask).
    Program(Option<usize>, Type1),
    /// A configuration write of a register DWORD (raw): the Type 1 header (offset below 100h) or the ACS capability (100h and above).
    Wr { port: Option<usize>, off: u16, val: u32 },
    /// A configuration read of a register DWORD and the data the switch returned.
    Rd { port: Option<usize>, off: u16, val: u32 },
    /// A configuration request and the routing the switch applied.
    Req { type1: bool, bus: u8, dev: u8, did: CfgRoute },
    /// A memory request arrived on the Upstream Port's link and the switch did this with it.
    MemReq { addr: u64, did: MemRoute },
    /// The same with the header format: `wide` is the 64-bit address format (4 DW header).
    MemReqF { addr: u64, wide: bool, did: MemRoute },
    /// An I/O request arrived on the Upstream Port's link.
    IoReq { addr: u32, did: IoRoute },
    /// A Request (memory or I/O) received on the secondary side of Downstream Port `ingress`: its Requester ID, Address Type, whether it is Posted, and what the switch did.
    UpReq { ingress: usize, io: bool, addr: u64, at: u8, rid: u16, posted: bool, did: UpDid },
    /// A Completion received on the secondary side of Downstream Port `ingress` for the Requester `dest`, its Relaxed Ordering bit, and what the switch did.
    UpCpl { ingress: usize, dest: u16, ro: bool, did: UpDid },
}

/// The reply an independent reference must give for an event: `Code` is `class | port << 8 | status << 16 | type0 << 24` (class 0 reject / Unsupported Request, 1 the Upstream
/// Port, 2 forward / peer on port `port`, 3 Upstream, 4 ACS Violation, 5 the header of Downstream Port `port`; `status` the Completion status sent or 0xFF none) or, for a
/// configuration read, the register value; `Undefined`: the specification leaves the handling undefined; `Skip`: not judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exp {
    Code(u32),
    Undefined,
    Skip,
}

#[derive(Debug)]
pub struct SwCfgChecker {
    pub r: Reporter,
    usp: RefPort,
    dsp: Vec<RefPort>,
}

impl SwCfgChecker {
    pub fn new(ndsp: usize) -> SwCfgChecker {
        SwCfgChecker::with_ports((1..=ndsp as u8).collect())
    }

    pub fn with_ports(ports: Vec<u8>) -> SwCfgChecker {
        SwCfgChecker { r: Reporter::new(), usp: RefPort::usp(), dsp: ports.into_iter().map(RefPort::dsp).collect() }
    }

    /// The reference register file of a port (tests adjust what the switch implements, e.g. a 16-bit I/O bridge).
    pub fn port_mut(&mut self, port: Option<usize>) -> &mut RefPort {
        match port {
            None => &mut self.usp,
            Some(i) => &mut self.dsp[i],
        }
    }

    /// What an independent reference (the SystemVerilog `cxl_swref`) must answer for this event, in the reply encoding of `Exp` (call it BEFORE `feed`: a Read expects the
    /// register state before this event, a violation sets Signaled Target Abort after it).
    pub fn want_code(&self, ev: &SwCfgEv) -> Exp {
        let class = |c: u32, port: usize, status: Option<u8>, t0: bool| Exp::Code(c | (port as u32) << 8 | (status.unwrap_or(0xFF) as u32) << 16 | (t0 as u32) << 24);
        let up = |d: UpDid| match d {
            UpDid::Usp => class(1, 0, None, false),
            UpDid::Peer(j) => class(2, j, None, false),
            UpDid::Up => class(3, 0, None, false),
            UpDid::Ur(s) => class(0, 0, s, false),
            UpDid::Viol(s) => class(4, 0, s, false),
        };
        match *ev {
            SwCfgEv::MemReqF { addr, wide, .. } => match swref::want_mem_down(&self.usp, &self.dsp, addr, wide) {
                None => Exp::Undefined,
                Some((MemRoute::Usp, _)) => class(1, 0, None, false),
                Some((MemRoute::Down(i), _)) => class(2, i, None, false),
                Some((MemRoute::Ur, _)) => class(0, 0, None, false),
            },
            SwCfgEv::IoReq { addr, .. } => match swref::want_io_down(&self.usp, &self.dsp, addr).0 {
                IoRoute::Down(i) => class(2, i, None, false),
                IoRoute::Ur => class(0, 0, None, false),
            },
            SwCfgEv::Req { type1, bus, dev, .. } => match swref::want_cfg(&self.usp, &self.dsp, type1, bus, dev) {
                CfgRoute::Usp => class(1, 0, None, false),
                CfgRoute::DspHdr(i) => class(5, i, None, false),
                CfgRoute::Down(i, t0) => class(2, i, None, t0),
                CfgRoute::Ur => class(0, 0, None, false),
            },
            SwCfgEv::UpReq { ingress, io, addr, at, rid, posted, .. } => swref::want_up_req(&self.usp, &self.dsp, ingress, io, addr, at, rid, posted).map_or(Exp::Undefined, |w| up(w.0)),
            SwCfgEv::UpCpl { ingress, dest, ro, .. } => swref::want_up_cpl(&self.dsp, ingress, dest, ro).map_or(Exp::Undefined, |w| up(w.0)),
            SwCfgEv::Rd { port, off, .. } => {
                let p = match port {
                    None => &self.usp,
                    Some(i) => &self.dsp[i],
                };
                p.rd(off).filter(|_| off >= swref::acs::OFF || matches!(off, 0x1C | 0x20 | 0x24 | 0x28 | 0x2C | 0x30)).map_or(Exp::Skip, Exp::Code)
            }
            _ => Exp::Skip,
        }
    }

    /// Feed an event observed at time `t` (ps): violations carry this time.
    pub fn feed_at(&mut self, t: Ps, ev: SwCfgEv) {
        self.r.now = t;
        self.feed(ev);
    }

    pub fn feed(&mut self, ev: SwCfgEv) {
        match ev {
            SwCfgEv::Program(None, t) => self.usp = RefPort::from_type1(&t, 0),
            SwCfgEv::Program(Some(i), t) => {
                let n = self.dsp[i].number;
                let acs = (self.dsp[i].acs_cap, self.dsp[i].acs_ctl, self.dsp[i].ecv);
                self.dsp[i] = RefPort::from_type1(&t, n);
                (self.dsp[i].acs_cap, self.dsp[i].acs_ctl, self.dsp[i].ecv) = acs;
            }
            SwCfgEv::Wr { port, off, val } => self.port_mut(port).wr(off, val),
            SwCfgEv::Rd { port, off, val } => self.check_rd(port, off, val),
            SwCfgEv::MemReq { addr, did } => self.feed(SwCfgEv::MemReqF { addr, wide: addr > u32::MAX as u64, did }),
            SwCfgEv::MemReqF { addr, wide, did } => {
                if let Some((want, gov)) = swref::want_mem_down(&self.usp, &self.dsp, addr, wide) {
                    self.r.chk(gov, want == did, || format!("memory request for {addr:#x}: the Type 1 windows prescribe {want:?}, the switch did {did:?}"));
                }
            }
            SwCfgEv::IoReq { addr, did } => {
                let (want, gov) = swref::want_io_down(&self.usp, &self.dsp, addr);
                self.r.chk(gov, want == did, || format!("I/O request for {addr:#x}: the I/O windows prescribe {want:?}, the switch did {did:?}"));
            }
            SwCfgEv::Req { type1, bus, dev, did } => {
                let want = swref::want_cfg(&self.usp, &self.dsp, type1, bus, dev);
                self.r.chk(Rule::SwCfgRoute, want == did, || format!("configuration request (Type {}) to bus {bus} device {dev}: the bus numbers prescribe {want:?}, the switch did {did:?}", type1 as u8));
            }
            SwCfgEv::UpReq { ingress, io, addr, at, rid, posted, did } => {
                if let Some((want, gov)) = swref::want_up_req(&self.usp, &self.dsp, ingress, io, addr, at, rid, posted) {
                    self.judge_up(ingress, io, gov, want, did, || format!("Upstream request from {rid:#06x} for {addr:#x} (io={io}, AT={at}, posted={posted}) at Downstream Port {ingress}"));
                }
            }
            SwCfgEv::UpCpl { ingress, dest, ro, did } => {
                if let Some((want, gov)) = swref::want_up_cpl(&self.dsp, ingress, dest, ro) {
                    self.judge_up(ingress, false, gov, want, did, || format!("Upstream completion for {dest:#06x} (RO={ro}) at Downstream Port {ingress}"));
                }
            }
        }
    }

    /// Compare what the switch did with an Upstream TLP with the prescription. A violation the switch recognised but handled wrongly (wrong status, none) is CXL-AC9, a TLP
    /// that should have been rejected for Bus Master Enable but was answered with the wrong status is CXL-SW11.
    fn judge_up(&mut self, ingress: usize, io: bool, gov: Rule, want: UpDid, did: UpDid, what: impl FnOnce() -> String) {
        let same_kind = std::mem::discriminant(&want) == std::mem::discriminant(&did);
        if let UpDid::Viol(_) = did {
            // the port that declared the violation sets Signaled Target Abort (6.12.5): a switch that missed one sets nothing, and that is the missed rule's finding
            self.dsp[ingress].sta = true;
        }
        if same_kind && let (UpDid::Viol(a), UpDid::Viol(b)) = (want, did) {
            self.r.chk(Rule::AcsViolation, a == b, || format!("{}: ACS Violation answered with {b:?}, the Completer Abort rule prescribes {a:?}", what()));
            return;
        }
        // a violation the prescription does not have: the control whose test fired is the one enabled (Source Validation, Translation Blocking, Egress Control in this order)
        let gov = if matches!(did, UpDid::Viol(_)) && !matches!(want, UpDid::Viol(_)) && gov != Rule::AcsDirectTrans { swref::spurious_violation(self.dsp[ingress].acs_ctl, io).unwrap_or(gov) } else { gov };
        self.r.chk(gov, want == did, || format!("{}: prescribed {want:?}, the switch did {did:?}", what()));
    }

    fn check_rd(&mut self, port: Option<usize>, off: u16, val: u32) {
        let p = self.port_mut(port).clone();
        let Some(want) = p.rd(off) else { return };
        let (rule, mask) = if off >= swref::acs::OFF {
            (Rule::AcsRegs, u32::MAX)
        } else if off == 0x1C {
            // the I/O window bits are register behaviour, Signaled Target Abort belongs to the ACS Violation rule
            let sta = 1u32 << 27;
            self.r.chk(Rule::AcsViolation, (want ^ val) & sta == 0, || format!("Secondary Status of {port:?}: Signaled Target Abort reads {val:#010x}, expected {want:#010x}"));
            (Rule::SwWinRegs, !sta)
        } else if matches!(off, 0x20 | 0x24 | 0x28 | 0x2C | 0x30) {
            (Rule::SwWinRegs, u32::MAX)
        } else {
            return;
        };
        self.r.chk(rule, (want ^ val) & mask == 0, || format!("configuration read of {port:?} offset {off:#x}: {val:#010x}, the specification's attributes give {want:#010x}"));
    }
}
