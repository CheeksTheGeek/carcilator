// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! CXL.io configuration through a single-level switch (CXL 4.0 8.1.5, the Type 1 headers of the Upstream Switch Port and the Downstream Switch Ports): bus numbering
//! (Primary / Secondary / Subordinate Bus Number) and the routing of configuration requests by bus number. Only what enumeration through the switch needs is modelled:
//! the bus number registers and the identity of each port; memory windows, the alternate bus range and the other Type 1 registers are not (the HDM decoders of the switch
//! are programmed by `switch.rs` users directly).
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
}

impl Type1 {
    pub fn read32(&self, off: u16) -> u32 {
        match off {
            0x00 => self.vid as u32 | (self.did as u32) << 16,
            0x08 => 0x0604_0000, // class code PCI-to-PCI bridge, revision 0
            0x0C => 1 << 16,     // header type 1
            0x18 => self.pri as u32 | (self.sec as u32) << 8 | (self.sub as u32) << 16,
            _ => 0,
        }
    }

    pub fn write32(&mut self, off: u16, v: u32) {
        if off == 0x18 {
            self.pri = v as u8;
            self.sec = (v >> 8) as u8;
            self.sub = (v >> 16) as u8;
        }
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

#[derive(Clone, Copy, Debug, Default)]
pub struct SwCfgFaults {
    /// Forward a Type 1 request that no Downstream Port's bus range contains on Downstream Port 0 (CXL-SW4).
    pub forward_out_of_range: bool,
}

#[derive(Clone, Debug)]
pub struct SwCfg {
    pub usp: Type1,
    pub dsp: Vec<Type1>,
    pub f: SwCfgFaults,
}

impl SwCfg {
    pub fn new(ndsp: usize) -> SwCfg {
        SwCfg { usp: Type1 { vid: 0x1E98, did: 0x0A00, ..Default::default() }, dsp: (0..ndsp).map(|i| Type1 { vid: 0x1E98, did: 0x0A10 + i as u16, ..Default::default() }).collect(), f: SwCfgFaults::default() }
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
    /// A write of the bus number register of the Upstream Port (`None`) or of Downstream Port `i`.
    Program(Option<usize>, Type1),
    /// A configuration request and the routing the switch applied.
    Req { type1: bool, bus: u8, dev: u8, did: CfgRoute },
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
            SwCfgEv::Req { type1, bus, dev, did } => {
                let want = self.cfg.route(type1, bus, dev);
                self.r.chk(Rule::SwCfgRoute, want == did, || format!("configuration request (Type {}) to bus {bus} device {dev}: the bus numbers prescribe {want:?}, the switch did {did:?}", type1 as u8));
            }
        }
    }
}
