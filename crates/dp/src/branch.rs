// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An MST branch device with one upstream port and two downstream ports, each with a sink (DP2 2.6, 2.14): the upstream VC payloads (`mst.rs` time slot level) go out on the downstream
//! port the ALLOCATE_PAYLOAD message named, re-packed into the time slots 1.. of that link without gaps ("a branch device removes gaps between payloads", DP2 2.6.5), with the
//! downstream link's own MTPH (SR cadence, an ACT after the upstream one); sideband messages whose target is behind the branch are forwarded on the port Relative_Address[0]
//! names with the header updated as DP2 2.14.5 prescribes.
//!
//! **Defined here**: the branch has no latency beyond its payload FIFOs (a symbol that arrives in an upstream MTP leaves in the downstream MTP of the same time), the downstream
//! VC payload ID is always 1, the downstream link runs at the upstream link's rate and lane count (so a stream needs the same number of slots), the reply to an ALLOCATE_PAYLOAD for
//! this device is `[91h, port << 4, VC payload ID, PBN high, PBN low]` (reply bit 7 set).

use crate::mst::{Alloc, MstChk, MstEnc, SbHeader, Slot};
use crate::rules::Rule;
use std::collections::VecDeque;

/// Downstream ports 1 and 2 (the upstream port is port 0).
pub const DOWN_PORTS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BranchFault {
    #[default]
    None,
    /// The VC payload of stream 1 goes out on port 2 and the one of stream 2 on port 1 (T14).
    WrongPort,
    /// One symbol of the first port's payload is dropped (T14).
    DropSymbol,
    /// The forwarded Relative_Address is not shifted (T15).
    RadNotShifted,
    /// The forwarded Link_Count_Remaining is not decremented (T15).
    LcrNotDecremented,
    /// The input port number is not appended to the forwarded Relative_Address (T15).
    InputPortMissing,
    /// The downstream payload starts at time slot 2 (T6 on the downstream link).
    DownstreamGap,
}

/// The header of a message forwarded by a node that received it on its port `input_port` (DP2 2.14.5): `h.lcr` is Link_Count_Remaining as it arrived (LCR = LCT - 1 at the first node),
/// the forwarded message has it decremented, `Relative_Address[i] = Relative_Address[i + 1]` for `i < LCR - 1` and the input port number at index `LCR - 1`.
pub fn forward_header(h: &SbHeader, input_port: u8) -> SbHeader {
    let mut o = h.clone();
    let lcr = usize::from(h.lcr);
    o.rad.resize(usize::from(h.lct).saturating_sub(1).max(lcr), 0);
    for i in 0..lcr.saturating_sub(1) {
        o.rad[i] = o.rad[i + 1];
    }
    if lcr >= 1 {
        o.rad[lcr - 1] = input_port;
    }
    o.lcr = h.lcr.saturating_sub(1);
    o
}

/// The rule T15 on one forwarded header: `inp` as it arrived on `input_port`, `out` as the branch sent it.
pub fn check_forward(inp: &SbHeader, out: &SbHeader, input_port: u8) -> Vec<(Rule, String)> {
    let want = forward_header(inp, input_port);
    let lct = usize::from(inp.lct);
    let n = lct.saturating_sub(1);
    let rad_of = |h: &SbHeader| -> Vec<u8> { (0..n).map(|i| h.rad.get(i).copied().unwrap_or(0) & 15).collect() };
    if crate::mutation::off(Rule::BranchRad.id()) {
        return vec![];
    }
    if out.lct != want.lct || out.lcr != want.lcr || rad_of(out) != rad_of(&want) || out.broadcast != want.broadcast || out.path != want.path {
        vec![(Rule::BranchRad, format!("forwarded header LCT {} LCR {} RAD {:?}, expected LCT {} LCR {} RAD {:?} (arrived LCR {} RAD {:?}, input port {input_port})", out.lct, out.lcr, rad_of(out), want.lct, want.lcr, rad_of(&want), inp.lcr, rad_of(inp)))]
    } else {
        vec![]
    }
}

/// What the branch does with a downstream-going sideband message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// The message is for this device: the reply body.
    Reply(Vec<u8>),
    /// The message goes on to the device behind downstream port `port` (1 or 2) with this header.
    Forward { port: u8, header: SbHeader },
    /// A port that does not exist (or Link_Count_Remaining 0 with an unknown request).
    Drop,
}

pub struct Branch {
    pub fault: BranchFault,
    /// The upstream link's receiver (rules T1..T7 on the upstream stream; it also holds the VC payload ID table the DPTX wrote).
    pub rx: MstChk,
    /// The VC payload ID of the stream on downstream port `p + 1` (0: none), set by ALLOCATE_PAYLOAD.
    pub vc: [u8; DOWN_PORTS],
    pub pbn: [u16; DOWN_PORTS],
    /// The downstream links' transmitters.
    pub down: [MstEnc; DOWN_PORTS],
    fifo: [VecDeque<Slot>; DOWN_PORTS],
    acts_seen: u64,
    dropped: bool,
    /// Payload symbols carried from upstream to downstream per port.
    pub forwarded: [u64; DOWN_PORTS],
}

impl Default for Branch {
    fn default() -> Self {
        Self::new()
    }
}

impl Branch {
    pub fn new() -> Branch {
        Branch { fault: BranchFault::None, rx: MstChk::new(), vc: [0; DOWN_PORTS], pbn: [0; DOWN_PORTS], down: [MstEnc::new(), MstEnc::new()], fifo: Default::default(), acts_seen: 0, dropped: false, forwarded: [0; DOWN_PORTS] }
    }

    /// A write of the DPTX to the VC payload ID table of this device (DPCD 001C0h..001C2h).
    pub fn table_write(&mut self, id: u8, start: u8, count: u8) {
        self.rx.table_write(id, start, count);
    }

    /// A downstream-going sideband message transaction packet arrived on the upstream port with header `h` (LCR as it arrived) and body `body` (request id, then the data).
    pub fn down_req(&mut self, h: &SbHeader, body: &[u8]) -> Action {
        if h.lcr > 0 {
            let port = h.rad.first().copied().unwrap_or(0) & 15;
            if !(1..=DOWN_PORTS as u8).contains(&port) {
                return Action::Drop;
            }
            let mut o = forward_header(h, 0);
            match self.fault {
                BranchFault::RadNotShifted => o.rad = h.rad.clone(),
                BranchFault::LcrNotDecremented => o.lcr = h.lcr,
                BranchFault::InputPortMissing => {
                    let lcr = usize::from(h.lcr);
                    if lcr >= 1 && o.rad.len() >= lcr {
                        o.rad[lcr - 1] = h.rad.get(lcr - 1).copied().unwrap_or(0);
                    }
                }
                _ => {}
            }
            return Action::Forward { port, header: o };
        }
        // for this device: ALLOCATE_PAYLOAD (request 11h): port number in the high nibble of byte 1, VC payload ID, PBN
        if body.first() == Some(&0x11) && body.len() >= 5 {
            let port = body[1] >> 4;
            if (1..=DOWN_PORTS as u8).contains(&port) {
                let p = usize::from(port) - 1;
                self.vc[p] = body[2];
                self.pbn[p] = u16::from(body[3]) << 8 | u16::from(body[4]);
                return Action::Reply(vec![0x91, port << 4, body[2], body[3], body[4]]);
            }
        }
        Action::Drop
    }

    /// The VC payload ID table of downstream link `p` (0, 1): one payload, ID 1, from slot 1 (slot 2 with `DownstreamGap`), as many slots as the upstream stream has.
    pub fn down_table(&self, p: usize) -> Vec<Alloc> {
        let n = self.rx_slots(self.vc[p]);
        if n == 0 { vec![] } else { vec![(1, if self.fault == BranchFault::DownstreamGap { 2 } else { 1 }, n)] }
    }

    fn rx_slots(&self, id: u8) -> u8 {
        if id == 0 { 0 } else { (1..64).filter(|&s| self.rx.staged_id(s) == id).count() as u8 }
    }

    /// One upstream MTP in, the two downstream MTPs out (same time).
    pub fn mtp(&mut self, up: &[Slot; 64]) -> [[Slot; 64]; DOWN_PORTS] {
        self.rx.mtp(up);
        // the payload of every port's VC into its FIFO
        for (s, sym) in up.iter().enumerate().skip(1) {
            let id = self.rx.active_id(s);
            if id == 0 {
                continue;
            }
            for p in 0..DOWN_PORTS {
                let want = match self.fault {
                    BranchFault::WrongPort => self.vc[1 - p],
                    _ => self.vc[p],
                };
                if want == id {
                    if self.fault == BranchFault::DropSymbol && p == 0 && self.forwarded[0] == 100 && !self.dropped {
                        self.dropped = true;
                        continue;
                    }
                    self.fifo[p].push_back(*sym);
                }
            }
        }
        // the upstream ACT: stage the downstream tables and ask for the downstream ACTs
        if self.rx.acts > self.acts_seen {
            self.acts_seen = self.rx.acts;
            for p in 0..DOWN_PORTS {
                let t = self.down_table(p);
                if !t.is_empty() {
                    self.down[p].stage(&t);
                    self.down[p].request_act();
                }
            }
        }
        std::array::from_fn(|p| {
            let fifo = &mut self.fifo[p];
            let mut taken = 0u64;
            let m = self.down[p].next_mtp(&mut |_, _| {
                taken += 1;
                fifo.pop_front().unwrap_or(Slot::Idx(0))
            });
            self.forwarded[p] += taken;
            m
        })
    }

    /// The payload symbols of a downstream MTP of port `p`: its allocated time slots in order.
    pub fn payload(&self, p: usize, m: &[Slot; 64]) -> Vec<Slot> {
        (1..64).filter(|&s| self.down[p].active[s] != 0).map(|s| m[s]).collect()
    }
}

/// The sink behind a downstream port: it knows which VC payload (stream) its port was assigned and checks every symbol it receives against that stream (DP-T14).
pub struct PortSink {
    pub want_vc: u8,
    n: u64,
    pub viol: Vec<(Rule, String)>,
    pub ok: u64,
}

impl PortSink {
    pub fn new(want_vc: u8) -> PortSink {
        PortSink { want_vc, n: 0, viol: vec![], ok: 0 }
    }

    pub fn push(&mut self, s: Slot) {
        let want = crate::mstvid::symbol(self.want_vc, self.n);
        if s == want {
            self.ok += 1;
        } else if self.viol.is_empty() && !crate::mutation::off(Rule::BranchPayload.id()) {
            self.viol.push((Rule::BranchPayload, format!("symbol {} of the stream on this port is {s:?}, stream {} has {want:?}", self.n, self.want_vc)));
        }
        self.n += 1;
    }
}
