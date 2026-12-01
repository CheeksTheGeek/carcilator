// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! The Flit Mode data path of a Retimer in Execution mode (PCI Express Base 6.0 4.3.6, "Execution" 4.3.6.2) and its L0p behaviour (4.2.6.7 p.445: "L0p support
//! is mandatory for Pseudo-Ports (Retimers) that support Flit Mode"): the two Pseudo Ports of a Retimer are two spec-mode training nodes (`pcievhost`
//! `TrainNode`, `Cfg::pseudo_port`), each the Port of one Link segment; this module is the [`FlitPort`] they both carry. A flit received on one Pseudo Port goes
//! through an elastic store to the transmitter of the other; the Link Management DLLPs it carries are watched (the Retimer does not take part in the
//! L0p handshake of the end Ports, which is between the Data Link Layers of the DSP and the USP) and when an L0p Request is Ack'ed the Retimer resizes
//! both of its segments (defined here: each Pseudo Port carries the change out at the next SKP OS of its own segment, like any Port; the Pseudo Port
//! on the segment that faces the requester waits for the electrical idle exit of the lanes to be activated, the other starts at once, 4.2.6.7 p.447).
//!
//! The elastic store sends IDLE flits until it holds `fill` flits; `fill` is sized from Tables 4-66 / 4-67 and Equation 4-3 by [`fill_for`] (one flit of nominal fill, 0 when even
//! that is too much for the limit), and a store that runs dry afterwards counts `starved` and sends a NOP flit that repeats the last explicit Flit Sequence Number (defined here).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use pcie_flit::dlp::{Dllp, Dlp, DlpPayload, FlitUsage, L0pCmd, ReplayCmd, l0p_width_lanes};
use pcievhost::specphy::trainnode::FlitPort;

/// Which Pseudo Port: the Upstream Pseudo Port faces the Downstream Port (it receives what flows downstream), the Downstream Pseudo Port faces the Upstream Port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Upstream,
    Downstream,
}

impl Side {
    fn ix(self) -> usize {
        match self {
            Side::Upstream => 0,
            Side::Downstream => 1,
        }
    }
}

/// A flit in the elastic store and the width change (lanes, this Pseudo Port starts the activation) it carries to the transmitter.
type Stored = ([u8; 242], Option<(u8, bool)>);

/// State shared by the two Pseudo Ports of one Retimer.
pub struct RetimerCore {
    /// `store[s]`: the flits the Pseudo Port `s` transmits (received by the other one).
    store: [VecDeque<Stored>; 2],
    started: [bool; 2],
    /// Flits the store holds before it starts to send what it was given.
    pub fill: usize,
    /// The L0p Request each direction last carried (width code), by the side that received it.
    req: [Option<u8>; 2],
    pending: [Option<(u8, bool)>; 2],
    /// The width change the flit being queued carries to the other Pseudo Port.
    tag: Option<(u8, bool)>,
    /// Counters the tests read.
    pub forwarded: [u64; 2],
    pub starved: [u64; 2],
    /// The last explicit Flit Sequence Number each transmitter forwarded.
    last_seq: [u16; 2],
    last_ack: [Option<u16>; 2],
    pub max_depth: [usize; 2],
    pub widths_seen: Vec<u8>,
}

/// One Pseudo Port's [`FlitPort`].
pub struct PseudoPort {
    core: Rc<RefCell<RetimerCore>>,
    side: Side,
    ready: bool,
}

/// Symbol Times (per Lane) one flit takes on a Link `lanes` wide: a flit is 256 bytes and a Symbol is a byte on a Lane.
pub fn flit_symbols(lanes: usize) -> usize {
    256usize.div_ceil(lanes.max(1))
}

/// Equation 4-3 of 4.3.9 p.594: the additional latency in Symbol Times the elastic store has for SRIS clock compensation, `2 x ((MPS + 28) / width) / 154` (28 Symbols of TLP overhead,
/// 154 Symbol Times between SKP Ordered Sets), rounded to the nearest; at x1 it is what Table 4-67 adds to Table 4-66.
pub fn sris_extra_symbols(mps: u32, width: usize) -> usize {
    let w = width.max(1);
    (2 * (mps as usize + 28) + 77 * w) / (154 * w)
}

/// The latency of the elastic store when it holds `fill` flits: the flit being received completes, and `fill` flits go out before it (Symbol Times).
pub fn store_latency_symbols(fill: usize, lanes: usize) -> usize {
    (fill + 1) * flit_symbols(lanes)
}

/// The nominal fill of the elastic store, in flits, for a Link `lanes` wide at data rate `rate` (index, 2 = 8.0 GT/s .. 5 = 64.0 GT/s, the rates of Flit Mode), with SRIS for `sris_mps`
/// bytes of Max_Payload_Size or without. Sized from the specification:
///
/// * 4.3.8.2 pp.592-593: "Retimer latency shall be less than the following limit" (Table 4-66: 64, 128, 256, 512 Symbol Times at 8.0 .. 64.0 GT/s; with SRIS Table 4-67, 66 .. 310 for
///   128 .. 4096 bytes). The store may add `fill` whole flits to the one being received: [`store_latency_symbols`] stays below the limit.
/// * 4.3.9 p.594: "The nominal latency would be 1/2 of the SRIS additional latency, and is the nominal fill of the elastic store" ([`sris_extra_symbols`] at x1, "by default Retimers
///   configure their nominal fill based on x1 link width, regardless of the actual current link width"): at most 27 Symbol Times, a small part of one flit, so the nominal fill is
///   one flit for a store that forwards whole flits, and it is not less than that: a store that starts empty runs dry between two flits of a transmitter that is a little faster.
///
/// Returns 1 when that fits under the limit, 0 (the flit is forwarded as soon as it is complete) when only that does, and `Err` with the figures when even one flit does not: a
/// flit of 256 bytes is 256 / `lanes` Symbol Times, a Retimer that waits for it complete cannot be below a limit it reaches (x1 at 32.0 GT/s: 256 against "less than 256").
pub fn fill_for(rate: u8, lanes: usize, sris_mps: Option<u32>) -> Result<usize, String> {
    use pcievhost::specphy::retfwd::latency_limit;
    let limit = latency_limit(rate, sris_mps).ok_or_else(|| format!("Max_Payload_Size {sris_mps:?} is not in Table 4-67"))?;
    let nominal = if sris_mps.is_some() { (sris_extra_symbols(sris_mps.unwrap(), 1) / 2).div_ceil(256).max(1) } else { 1 };
    for fill in (0..=nominal).rev() {
        if store_latency_symbols(fill, lanes) < limit {
            return Ok(fill);
        }
    }
    Err(format!("one flit is {} Symbol Times at x{lanes}, the limit at rate {rate} (SRIS {sris_mps:?}) is less than {limit}", flit_symbols(lanes)))
}

/// A Retimer sized by [`fill_for`].
pub fn retimer_for(rate: u8, lanes: usize, sris_mps: Option<u32>) -> Result<(PseudoPort, PseudoPort, Rc<RefCell<RetimerCore>>), String> {
    Ok(retimer(fill_for(rate, lanes, sris_mps)?))
}

/// The round trip of an L0p Request and its response through `retimers` Retimers with `fill` flits in each elastic store, in nanoseconds: "The round trip delay is 4 times the
/// specified latency when two Retimers are present" (4.3.8.3 p.592), here 2 x retimers x latency, plus the two flit times of the DLLPs. A Port answers within 1 us, the requester waits 2 us
/// (4.2.6.7 p.446): the rest, 1 us, is what the Retimers and the flits may take.
pub fn l0p_round_trip_ns(rate: u8, lanes: usize, fill: usize, retimers: usize) -> f64 {
    // Symbol Time in ns: 8b/10b 4, 2 ns at 2.5, 5.0 GT/s; 8 bits per Symbol at 8.0 .. 64.0 GT/s: 1, 0.5, 0.25, 0.125
    let symbol_ns = [4.0, 2.0, 1.0, 0.5, 0.25, 0.125][usize::from(rate).min(5)];
    2.0 * retimers as f64 * store_latency_symbols(fill, lanes) as f64 * symbol_ns + 2.0 * flit_symbols(lanes) as f64 * symbol_ns
}

/// A Retimer's two Pseudo Ports and the shared state.
pub fn retimer(fill: usize) -> (PseudoPort, PseudoPort, Rc<RefCell<RetimerCore>>) {
    let core = Rc::new(RefCell::new(RetimerCore {
        store: [VecDeque::new(), VecDeque::new()],
        started: [false; 2],
        fill,
        req: [None; 2],
        pending: [None; 2],
        tag: None,
        forwarded: [0; 2],
        starved: [0; 2],
        last_seq: [0; 2],
        last_ack: [None; 2],
        max_depth: [0; 2],
        widths_seen: vec![],
    }));
    (PseudoPort { core: core.clone(), side: Side::Upstream, ready: false }, PseudoPort { core: core.clone(), side: Side::Downstream, ready: false }, core)
}

impl RetimerCore {
    /// A flit arrived on the Pseudo Port `side`: its DLLP is watched, the flit goes to the other Pseudo Port.
    fn observe(&mut self, side: Side, body: &[u8; 242]) {
        let dlp = Dlp::from_bytes(&body[236..].try_into().unwrap());
        if let DlpPayload::Dllp(Dllp::L0p { cmd, resp, width, .. }) = dlp.dlp_payload() {
            let me = side.ix();
            match cmd {
                L0pCmd::Request => self.req[me] = Some(width),
                L0pCmd::Ack => {
                    // the Ack answers the request the other direction carried
                    if self.req[1 - me] == Some(resp) {
                        self.req[1 - me] = None;
                        if let Some(lanes) = l0p_width_lanes(resp) {
                            // the Pseudo Port that received the Ack (it faces the responder) starts its segment's change now, the other one (it faces the
                            // requester, which carries the change out when the Ack reaches it) when it transmits the Ack flit
                            self.pending[me] = Some((lanes, true));
                            self.tag = Some((lanes, false));
                            self.widths_seen.push(lanes);
                        }
                    }
                }
                L0pCmd::Nak => {
                    if self.req[1 - me] == Some(resp) {
                        self.req[1 - me] = None;
                    }
                }
            }
        }
    }
}

impl FlitPort for PseudoPort {
    fn tx(&mut self) -> [u8; 242] {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        if !c.started[s] {
            if c.store[s].len() >= c.fill {
                c.started[s] = true;
            } else {
                return [0; 242];
            }
        }
        match c.store[s].pop_front() {
            Some((f, change)) => {
                c.forwarded[s] += 1;
                let d = Dlp::from_bytes(&f[236..].try_into().unwrap());
                if d.is_explicit() && d.seq != 0 {
                    c.last_seq[s] = d.seq;
                }
                if d.replay == ReplayCmd::Ack {
                    c.last_ack[s] = Some(d.seq);
                }
                if change.is_some() {
                    c.pending[s] = change;
                }
                f
            }
            None => {
                // the store ran dry (the two segments run at different widths for a while): a NOP flit that repeats the last explicit Flit Sequence Number,
                // which the receiving Data Link Layer takes as a NOP (defined here: a Retimer does not own a sequence number space)
                c.starved[s] += 1;
                let mut f = [0u8; 242];
                if let Some(a) = c.last_ack[s] {
                    // a repeat of the last Ack this transmitter forwarded
                    let d = Dlp { usage: FlitUsage::IdleOrNop, prior_payload: false, dllp_special: false, replay: ReplayCmd::Ack, seq: a, dllp: [0; 4] };
                    f[236..].copy_from_slice(&d.to_bytes());
                } else if c.last_seq[s] != 0 {
                    let d = Dlp { usage: FlitUsage::IdleOrNop, prior_payload: false, dllp_special: false, replay: ReplayCmd::Explicit, seq: c.last_seq[s], dllp: [0; 4] };
                    f[236..].copy_from_slice(&d.to_bytes());
                }
                f
            }
        }
    }

    fn rx(&mut self, body: &[u8; 242], valid: bool) {
        if !self.ready || !valid {
            return;
        }
        let mut c = self.core.borrow_mut();
        // an IDLE flit (all zero) is not forwarded: each segment has its own IDLE flit handshake
        if body.iter().all(|&b| b == 0) {
            return;
        }
        c.tag = None;
        c.observe(self.side, body);
        let other = 1 - self.side.ix();
        let tag = c.tag.take();
        c.store[other].push_back((*body, tag));
        let d = c.store[other].len();
        c.max_depth[other] = c.max_depth[other].max(d);
    }

    fn l0(&mut self) {
        self.ready = true;
    }

    fn l0p_width(&mut self) -> Option<(u8, bool)> {
        self.core.borrow_mut().pending[self.side.ix()].take()
    }

    fn recovery(&mut self) {
        // the Link went through Recovery: both segments are at their configured width, what is stored is stale
        let mut c = self.core.borrow_mut();
        self.ready = false;
        let s = self.side.ix();
        c.store[s].clear();
        c.started[s] = false;
        c.req = [None; 2];
        c.pending[s] = None;
    }
}
