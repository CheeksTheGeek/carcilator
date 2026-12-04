// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A single-level CXL switch (CXL 4.0 chapter 7 / 9.1, HDM decoders of 8.2.4.20): one Upstream Switch Port and N Downstream Switch Ports, vPPB to Downstream Port
//! binding, and CXL.mem routing by the HDM decoders of the Upstream Port (Target List, interleave way arithmetic of 8.2.4.20.8 and 9.13.1). `SwChecker` judges what the
//! switch forwards (CXL-SW*). "Defined here": the switch answers an M2S access that no committed decoder decodes itself (reads return all ones, writes complete) instead
//! of forwarding it; the specification leaves decode errors in switches to the Downstream device behaviour of 8.2.4.20.2 and the switch's own error handling.

use crate::hdm::ways_of;
use crate::report::Reporter;
use crate::rules::Rule;
use std::collections::HashMap;

/// One HDM decoder of the Upstream Switch Port (Table 8-116 and following): range, interleave, Target List.
#[derive(Clone, Copy, Debug, Default)]
pub struct SwDecoder {
    pub base: u64,
    pub size: u64,
    /// Interleave granularity encoding (256 B << ig) and ways encoding (Table 8-118).
    pub ig: u32,
    pub iw: u32,
    /// Target Port Identifiers for interleave ways 0..7 (Port Number of the Downstream Port).
    pub targets: [u8; 8],
    pub committed: bool,
}

/// What the switch does with an M2S request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Forward on the Downstream Port with this Port Number.
    Port(u8),
    /// No committed decoder decodes the address.
    Miss,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct SwFaults {
    /// Forward on the next Downstream Port of the Target List instead of the one the interleave way selects (SW1).
    pub wrong_way: bool,
    /// Forward a request no decoder decodes (SW3).
    pub forward_miss: bool,
    /// Change the tag of a response on its way to the Upstream Port (SW2).
    pub tag_changed: bool,
}

#[derive(Clone, Debug)]
pub struct Switch {
    /// Port Numbers of the Downstream Ports (Link Capabilities.Port Number), in the order of their links.
    pub dsp_ports: Vec<u8>,
    /// vPPB i is bound to Downstream Port `bound[i]` (index into `dsp_ports`), if any.
    pub bound: Vec<Option<usize>>,
    pub dec: Vec<SwDecoder>,
    pub f: SwFaults,
}

impl Switch {
    pub fn new(dsp_ports: Vec<u8>) -> Switch {
        let n = dsp_ports.len();
        Switch { dsp_ports, bound: (0..n).map(Some).collect(), dec: vec![], f: SwFaults::default() }
    }

    /// Bind vPPB `v` to the Downstream Port with index `d`, or unbind it.
    pub fn bind(&mut self, v: usize, d: Option<usize>) {
        if v >= self.bound.len() {
            self.bound.resize(v + 1, None);
        }
        self.bound[v] = d;
    }

    /// Is the Downstream Port with this Port Number bound to a vPPB (and so reachable from the Upstream Port)?
    pub fn reachable(&self, port: u8) -> bool {
        self.dsp_ports.iter().position(|p| *p == port).is_some_and(|d| self.bound.contains(&Some(d)))
    }

    /// Interleave way of an HPA in a decoder: the chunk number modulo the number of ways (power of two ways take the bits above the granularity, 3 / 6 / 12 way the remainder).
    pub fn way_of(d: &SwDecoder, hpa: u64) -> Option<usize> {
        let ways = ways_of(d.iw)?;
        let chunk = (hpa - d.base) / (256u64 << d.ig);
        Some((chunk % ways) as usize)
    }

    /// The routing the HDM decoders prescribe (8.2.4.20.8).
    pub fn route(&self, hpa: u64) -> Route {
        for d in &self.dec {
            if d.committed && d.size != 0 && hpa >= d.base && hpa < d.base + d.size {
                if let Some(w) = Self::way_of(d, hpa) {
                    return Route::Port(d.targets[w]);
                }
            }
        }
        Route::Miss
    }

    /// What this switch (with its fault knobs) does: the Port Number it forwards to, or `None` (it answers itself).
    pub fn forward(&self, hpa: u64) -> Option<u8> {
        match self.route(hpa) {
            Route::Port(p) if self.f.wrong_way => {
                let i = self.dsp_ports.iter().position(|x| *x == p).unwrap_or(0);
                Some(self.dsp_ports[(i + 1) % self.dsp_ports.len()])
            }
            Route::Port(p) => Some(p),
            Route::Miss if self.f.forward_miss => Some(self.dsp_ports[0]),
            Route::Miss => None,
        }
    }
}

/// Events the checker sees at the switch.
#[derive(Clone, Copy, Debug)]
pub enum SwEv {
    /// An M2S request arrived on the Upstream Port with this tag and address.
    UspReq { tag: u16, hpa: u64 },
    /// The switch forwarded a request with this tag on the Downstream Port with this Port Number.
    DspReq { tag: u16, port: u8 },
    /// A response with this tag arrived on a Downstream Port.
    DspRsp { tag: u16, port: u8 },
    /// The switch sent a response with this tag on the Upstream Port.
    UspRsp { tag: u16 },
}

#[derive(Debug)]
pub struct SwChecker {
    pub r: Reporter,
    sw: Switch,
    pending: HashMap<u16, (u64, Option<u8>)>,
    from_dsp: HashMap<u16, u8>,
}

impl SwChecker {
    /// The checker holds its own copy of the switch configuration (the decoders as software programmed them).
    pub fn new(sw: Switch) -> SwChecker {
        SwChecker { r: Reporter::new(), sw: Switch { f: SwFaults::default(), ..sw }, pending: HashMap::new(), from_dsp: HashMap::new() }
    }

    /// The Upstream Port's decoders as software programmed them (written through memory requests and committed).
    pub fn program(&mut self, dec: Vec<SwDecoder>) {
        self.sw.dec = dec;
    }

    pub fn feed(&mut self, ev: SwEv) {
        match ev {
            SwEv::UspReq { tag, hpa } => {
                self.pending.insert(tag, (hpa, None));
            }
            SwEv::DspReq { tag, port } => {
                let Some((hpa, fwd)) = self.pending.get_mut(&tag) else {
                    self.r.fail(Rule::SwForwardRoute, || format!("a request with tag {tag} went to port {port} without arriving on the Upstream Port"));
                    return;
                };
                *fwd = Some(port);
                let hpa = *hpa;
                match self.sw.route(hpa) {
                    Route::Port(p) => {
                        self.r.chk(Rule::SwForwardRoute, p == port && self.sw.reachable(port), || format!("request for {hpa:#x}: the HDM decoder selects port {p}, the switch used port {port}"));
                    }
                    Route::Miss => self.r.fail(Rule::SwNoForwardMiss, || format!("request for {hpa:#x} that no committed HDM decoder decodes was forwarded to port {port}")),
                }
            }
            SwEv::DspRsp { tag, port } => {
                self.from_dsp.insert(tag, port);
            }
            SwEv::UspRsp { tag } => {
                let known = self.pending.contains_key(&tag);
                // a response the switch generated itself (a miss) has no Downstream Port; one that came from a device keeps the tag of its request
                let ok = known && self.pending.get(&tag).is_some_and(|(_, f)| f.is_none() || self.from_dsp.contains_key(&tag));
                self.r.chk(Rule::SwResponseTag, ok, || format!("response with tag {tag} on the Upstream Port matches no request (or none the Downstream device answered)"));
                self.pending.remove(&tag);
                self.from_dsp.remove(&tag);
            }
        }
    }
}
