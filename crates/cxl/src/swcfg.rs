// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io configuration through a single-level switch (CXL 4.0 8.1.5, the Type 1 headers of the Upstream Switch Port and the Downstream Switch Ports): bus numbering
//! (Primary / Secondary / Subordinate Bus Number), the routing of configuration requests by bus number, and the routing of memory requests by the Type 1 memory windows
//! (Memory Base / Memory Limit, PCIe 6.0 7.5.1.3.8, 32-bit non-prefetchable window; Command.Memory Space Enable; BAR 0 of the Upstream Port, where the switch's CXL component
//! registers live). Only what enumeration through the switch needs is modelled: the prefetchable window, the alternate bus / memory ranges and the other Type 1 registers are not.
//! The HDM decoders of the switch are programmed by memory writes that this routing delivers to the Upstream Port's BAR (`cxl-carc` `swtop`), the decoders of the devices by
//! memory writes forwarded through the Downstream Port windows.
//!
//! Routing (PCIe Base 6.0 7.3.2, written from its description): a Type 0 request to the Upstream Port's bus and Device 0 is for the Upstream Port's own header; a Type 1
//! request whose bus number equals the Upstream Port's Secondary Bus Number addresses the Downstream Port with that Device Number (its own header); a Type 1 request with a bus
//! number in a Downstream Port's Secondary .. Subordinate range is forwarded on that port, converted to Type 0 when the bus number equals its Secondary Bus Number; anything else is an
//! Unsupported Request (not forwarded).

use crate::report::Reporter;
use crate::rules::Rule;

/// The bus number registers of a Type 1 header (offset 18h: Primary [7:0], Secondary [15:8], Subordinate [23:16], Secondary Latency Timer [31:24]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Type1 {
    pub pri: u8,
    pub sec: u8,
    pub sub: u8,
    pub vid: u16,
    pub did: u16,
    /// Command register (offset 04h): bit 1 Memory Space Enable, bit 2 Bus Master Enable.
    pub cmd: u16,
    /// This port has a BAR 0 of 64 KB (the Upstream Port: its component registers).
    pub has_bar: bool,
    pub bar0: u32,
    /// Memory Base / Memory Limit (offset 20h / 22h): the upper 12 bits are Address[31:20], the lower 4 bits read zero.
    pub mem_base: u16,
    pub mem_limit: u16,
}

/// Size of BAR 0 of the Upstream Switch Port (component register block, 64 KB).
pub const USP_BAR_SIZE: u64 = 0x1_0000;

impl Type1 {
    pub fn read32(&self, off: u16) -> u32 {
        match off {
            0x00 => self.vid as u32 | (self.did as u32) << 16,
            0x08 => 0x0604_0000, // class code PCI-to-PCI bridge, revision 0
            0x04 => self.cmd as u32,
            0x0C => 1 << 16,     // header type 1
            0x10 => self.bar0,
            0x20 => self.mem_base as u32 | (self.mem_limit as u32) << 16,
            0x18 => self.pri as u32 | (self.sec as u32) << 8 | (self.sub as u32) << 16,
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32) {
        match off {
            0x04 => self.cmd = v as u16 & 6,
            0x10 if self.has_bar => self.bar0 = v & !(USP_BAR_SIZE as u32 - 1),
            0x18 => {
                self.pri = v as u8;
                self.sec = (v >> 8) as u8;
                self.sub = (v >> 16) as u8;
            }
            0x20 => {
                self.mem_base = v as u16 & 0xFFF0;
                self.mem_limit = (v >> 16) as u16 & 0xFFF0;
            }
            _ => {}
        }
    }

    /// The memory window the bridge forwards (Memory Base .. Memory Limit with Address[19:0] = 00000h / FFFFFh), if it is not empty.
    pub fn window(&self) -> Option<(u64, u64)> {
        let (b, l) = ((self.mem_base as u64) << 16, ((self.mem_limit as u64) << 16) | 0xF_FFFF);
        (b <= l).then_some((b, l))
    }

    pub fn mse(&self) -> bool {
        self.cmd & 2 != 0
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

#[derive(Clone, Copy, Debug, Default)]
pub struct SwCfgFaults {
    /// Forward a Type 1 request that no Downstream Port's bus range contains on Downstream Port 0 (CXL-SW4).
    pub forward_out_of_range: bool,
    /// Forward a memory request on the Downstream Port after the one whose window contains it (CXL-SW5).
    pub mem_wrong_port: bool,
    /// Forward a memory request that no window contains on Downstream Port 0 (CXL-SW6).
    pub mem_forward_miss: bool,
}

#[derive(Clone, Debug)]
pub struct SwCfg {
    pub usp: Type1,
    pub dsp: Vec<Type1>,
    pub f: SwCfgFaults,
}

impl SwCfg {
    pub fn new(ndsp: usize) -> SwCfg {
        SwCfg { usp: Type1 { vid: 0x1E98, did: 0x0A00, has_bar: true, ..Default::default() }, dsp: (0..ndsp).map(|i| Type1 { vid: 0x1E98, did: 0x0A10 + i as u16, ..Default::default() }).collect(), f: SwCfgFaults::default() }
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

    /// The routing the memory windows prescribe: the Upstream Port's BAR 0 first, then (inside the Upstream Port's own window, with Memory Space Enable) the Downstream Port
    /// whose window contains the address and whose Memory Space Enable is set.
    pub fn route_mem(&self, addr: u64) -> MemRoute {
        if self.usp.mse() && self.usp.has_bar && self.usp.bar0 != 0 && addr >= self.usp.bar0 as u64 && addr < self.usp.bar0 as u64 + USP_BAR_SIZE {
            return MemRoute::Usp;
        }
        if !self.usp.mse() || !self.usp.window().is_some_and(|(b, l)| addr >= b && addr <= l) {
            return MemRoute::Ur;
        }
        for (i, d) in self.dsp.iter().enumerate() {
            if d.mse() && d.window().is_some_and(|(b, l)| addr >= b && addr <= l) {
                return MemRoute::Down(i);
            }
        }
        MemRoute::Ur
    }

    /// What the switch does with a memory request (with its fault knobs).
    pub fn forward_mem(&self, addr: u64) -> MemRoute {
        match self.route_mem(addr) {
            MemRoute::Down(i) if self.f.mem_wrong_port => MemRoute::Down((i + 1) % self.dsp.len()),
            MemRoute::Ur if self.f.mem_forward_miss => MemRoute::Down(0),
            r => r,
        }
    }

    pub fn read_hdr(&self, r: CfgRoute, off: u16) -> u32 {
        match r {
            CfgRoute::Usp => self.usp.read32(off),
            CfgRoute::DspHdr(i) => self.dsp[i].read32(off),
            _ => 0xFFFF_FFFF,
        }
    }

    pub fn write_hdr(&mut self, r: CfgRoute, off: u16, v: u32) {
        match r {
            CfgRoute::Usp => self.usp.write32(off, v),
            CfgRoute::DspHdr(i) => self.dsp[i].write32(off, v),
            _ => {}
        }
    }
}

/// What the checker sees: the requests arriving at the Upstream Port and what the switch did, and the bus number registers as software programmed them.
#[derive(Clone, Copy, Debug)]
pub enum SwCfgEv {
    /// A write of a Type 1 register (bus numbers, command, BAR 0, memory window) of the Upstream Port (`None`) or of Downstream Port `i`: the registers as software programmed them.
    Program(Option<usize>, Type1),
    /// A configuration request and the routing the switch applied.
    Req { type1: bool, bus: u8, dev: u8, did: CfgRoute },
    /// A memory request arrived on the Upstream Port's link and the switch did this with it.
    MemReq { addr: u64, did: MemRoute },
}

#[derive(Debug)]
pub struct SwCfgChecker {
    pub r: Reporter,
    cfg: SwCfg,
}

impl SwCfgChecker {
    pub fn new(ndsp: usize) -> SwCfgChecker {
        SwCfgChecker { r: Reporter::new(), cfg: SwCfg::new(ndsp) }
    }

    pub fn feed(&mut self, ev: SwCfgEv) {
        match ev {
            SwCfgEv::Program(None, t) => self.cfg.usp = Type1 { vid: self.cfg.usp.vid, did: self.cfg.usp.did, ..t },
            SwCfgEv::Program(Some(i), t) => self.cfg.dsp[i] = Type1 { vid: self.cfg.dsp[i].vid, did: self.cfg.dsp[i].did, ..t },
            SwCfgEv::MemReq { addr, did } => {
                let want = self.cfg.route_mem(addr);
                if want == MemRoute::Ur {
                    self.r.chk(Rule::SwMemMiss, did == MemRoute::Ur, || format!("memory request for {addr:#x} is in no window and no BAR of the switch: it was routed {did:?}, not rejected"));
                } else {
                    self.r.chk(Rule::SwMemRoute, want == did, || format!("memory request for {addr:#x}: the Type 1 windows prescribe {want:?}, the switch did {did:?}"));
                }
            }
            SwCfgEv::Req { type1, bus, dev, did } => {
                let want = self.cfg.route(type1, bus, dev);
                self.r.chk(Rule::SwCfgRoute, want == did, || format!("configuration request (Type {}) to bus {bus} device {dev}: the bus numbers prescribe {want:?}, the switch did {did:?}", type1 as u8));
            }
        }
    }
}
