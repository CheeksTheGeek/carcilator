// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! The Flit Mode data path of a Retimer in Execution mode (PCI Express Base 6.0 4.3.6, "Execution" 4.3.6.2) and its L0p behaviour (4.2.6.7 p.445: "L0p support
//! is mandatory for Pseudo-Ports (Retimers) that support Flit Mode"): the two Pseudo Ports of a Retimer are two spec-mode training nodes (`pcievhost`
//! `TrainNode`, `Cfg::pseudo_port`), each the Port of one Link segment; this module is the [`FlitPort`] they both carry. The Link Management DLLPs the flits carry are
//! watched (the Retimer does not take part in the L0p handshake of the end Ports, which is between the Data Link Layers of the DSP and the USP) and when an L0p Request is
//! Ack'ed the Retimer resizes both of its segments (defined here: each Pseudo Port carries the change out at the next SKP OS of its own segment, like any Port; the Pseudo Port
//! on the segment that faces the requester waits for the electrical idle exit of the lanes to be activated, the other starts at once, 4.2.6.7 p.447).
//!
//! At every rate of Flit Mode the data path is cut-through: 8.0 / 16.0 / 32.0 GT/s (128b/130b) and 64.0 GT/s (1b/1b). "Flits are forwarded with no modifications to any of the Symbols unless otherwise specified" (4.3.6.8
//! p.579): a flit goes through as the 256 bytes of the wire (its CRC and FEC included), 16 Symbols on each Lane at a time ([`FlitPort::rx_chunk`], [`FlitPort::tx_chunk`]), and
//! what the Retimer re-encodes is what a Transmitter always makes of Symbols, its own scrambling, sync headers (128b/130b), SKP Ordered Sets and electrical idle. The Pseudo Port transmits the first Block
//! of a flit when the first Blocks of it have arrived at the other Pseudo Port, so a Symbol leaves 32 .. 63 Symbol Times (128b/130b) or 80 .. 135 (1b/1b, where a Control SKP Ordered Set is 40 Symbols
//! and the flit starts 4 Blocks behind) after it came in, whatever the width of the Link: the flit of 256 Symbol Times at x1 is not waited for ([`forward_latency_worst`], below Table 4-66 / 4-67 at every
//! width). A store of whole flits (the first version of this module) could not do that at narrow widths (x1 at 32.0 GT/s: one flit alone is 256 Symbol Times, "less than 256"; at 64.0 GT/s `2 x flit - 2` = 510
//! Symbol Times, inside Table 4-66's 512 but not inside Table 4-67's 258 .. 310 with SRIS).
//!
//! The flit framing of what a Pseudo Port transmits is its own (a Retimer's Pseudo Port is a Port: the SDS starts its Data Stream, 4.2.3.1.5 / 4.3.6.2) and a cut-through
//! flit has to start where the flit it comes from does, a Block after it, so the Pseudo Port holds Recovery.RcvrCfg for as many slots of TS2 as it takes for its framing to line up
//! with that of the other Pseudo Port's receiver ([`FlitPort::hold_sds`], `Ltssm::rt_sds_hold`): the Data Stream's flits are then 1 to 2 Blocks behind the flits they come from. The SKP
//! Ordered Sets received go out where they came in (`skp_now`); one of the transmitter's own (the interval ran out) is paid back by the next received one (`skp_own`). A flit the data path
//! cannot start in time is replaced by a NOP flit that repeats the last explicit Flit Sequence Number (defined here), and counted in `starved`.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use pcievhost::specphy::flitio::{Dlp, build_flit};
use pcievhost::specphy::trainnode::FlitPort;

use crate::node::{DlpCodec, L0pCmd};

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

/// DLP0 Flit Usage 00b (IDLE / NOP flit) and Replay Commands 00b (explicit sequence number) and 01b (Ack), Tables 4-16 / 4-17.
const USAGE_IDLE_OR_NOP: u8 = 0;
const REPLAY_EXPLICIT: u8 = 0;
const REPLAY_ACK: u8 = 1;

/// Symbols per Lane in a Block, the unit the data path forwards in.
pub const BLOCK: usize = 16;

/// The flit being sent by a Pseudo Port (cut through): the bytes sent so far.
struct Sending {
    bytes: Vec<u8>,
}

/// State shared by the two Pseudo Ports of one Retimer.
pub struct RetimerCore {
    /// How the flits' DLLPs are read (the node's encoding).
    codec: DlpCodec,
    /// `fifo[s]`: the flit bytes the Pseudo Port `s` transmits, 256 a flit, as they arrive at the other Pseudo Port.
    fifo: [VecDeque<u8>; 2],
    /// Bytes of the flit the Pseudo Port `s` receives that are in `fifo[1 - s]` (0 between flits).
    rx_part: [usize; 2],
    /// Lanes of the last Block the Pseudo Port `s` received (its receive width).
    rx_lanes: [usize; 2],
    /// The flit the Pseudo Port `s` is receiving came as Blocks (so `rx` only watches it).
    chunked: [bool; 2],
    /// The flit framing of what the Pseudo Port `s` receives: node clock of the last flit that completed and Symbol Times per flit.
    rx_mark: [Option<(u64, usize)>; 2],
    /// Bytes pushed to / taken from `fifo[s]` since the Link came up: which Block a byte came in with, and which flit (256 bytes each) it is in, for the L0p width changes that ride on a flit.
    rx_total: [u64; 2],
    tx_total: [u64; 2],
    /// The Blocks that came in for `fifo[s]`: (first byte, bytes, clock of the first Symbol).
    stamps: [VecDeque<(u64, usize, u64)>; 2],
    sending: [Option<Sending>; 2],
    started: [bool; 2],
    ready: [bool; 2],
    /// The L0p Request each direction last carried (width code), by the side that received it.
    req: [Option<u8>; 2],
    pending: [Option<(u8, bool)>; 2],
    /// L0p width changes the flits of `fifo[s]` carry: (flit index, lanes, whether the Pseudo Port that sends it starts the change).
    tags: [VecDeque<(u64, u8, bool)>; 2],
    /// Counters the tests read.
    pub forwarded: [u64; 2],
    pub starved: [u64; 2],
    /// Idle flits dropped to keep the fill (a transmit side narrower than its receive side).
    pub dropped: [u64; 2],
    /// Blocks asked for before they had arrived (zero Blocks went out in their place): none in a Link that runs at one width.
    pub underruns: [u64; 2],
    /// The last explicit Flit Sequence Number each transmitter forwarded.
    last_seq: [u16; 2],
    last_ack: [Option<u16>; 2],
    pub max_depth: [usize; 2],
    pub widths_seen: Vec<u8>,
    /// Latency of every Block forwarded, in Symbol Times, per transmitting Pseudo Port: the node clock of the first Symbol of the Block out minus the node clock of the first Symbol of
    /// the Block it came in with (the same Symbol of the same byte, at the pins: the Lanes' pins carry what a node clocks, `PHY-RTF-15`).
    pub lags: [Vec<usize>; 2],
    /// Slots of Recovery.RcvrCfg each Pseudo Port was held to line the framing up (`FlitPort::hold_sds`).
    pub held: [u64; 2],
    /// The moment a hold began, for a deadline.
    hold_since: [Option<u64>; 2],
    /// Line the transmit framing up with the receive framing (`FlitPort::hold_sds`); off, a flit of the Data Stream starts wherever the SDS put it (what a test of the limit turns off).
    pub align: bool,
    /// A SKP Ordered Set came in for the transmitter of `s` to send at its next flit boundary.
    skp_pending: [bool; 2],
    nonidle: [bool; 2],
    fl_on: [bool; 2],
    /// The Link of this Pseudo Port is forwarded a Block at a time, 128b/130b and 1b/1b (set when it reaches L0); a flit that was part way in at that moment, and the flits of a non-cut run, are stored whole (`tx` / `rx`).
    cut_mode: [bool; 2],
    fwd_blocks: [usize; 2],
    skp_debt: [u32; 2],
    /// Flits that started with the head of the store not on a flit boundary (a defect of the store, none in a run).
    pub misaligned: [u64; 2],
}

/// One Pseudo Port's [`FlitPort`].
pub struct PseudoPort {
    core: Rc<RefCell<RetimerCore>>,
    side: Side,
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

/// The Blocks the transmit framing is held behind the receive framing (`FORWARD_BLOCKS` .. `FORWARD_BLOCKS + 1`) before a SKP Ordered Set moves it by one.
pub const FORWARD_BLOCKS: usize = 1;

/// The same at 1b/1b (64.0 GT/s): the SKP Ordered Set is 40 Symbols there, 3 Blocks, and a Block more keeps a flit from finding the SKP Ordered Set it is behind not yet in.
pub const FORWARD_BLOCKS_1B: usize = 4;

/// Symbols of the Control SKP Ordered Set of 1b/1b (Table 4-54): what a SKP Ordered Set of the transmitter's own moves its flit framing by.
pub const SKP_SYMBOLS_1B: usize = 40;

/// The worst latency in Symbol Times of a Symbol in the data path at `rate` (index, 2 = 8.0 .. 5 = 64.0 GT/s, the rates of Flit Mode) on `lanes` Lanes.
///
/// 128b/130b (8.0 .. 32.0 GT/s): cut through, derived from how the data path works. The transmit framing is held (`FlitPort::hold_sds`) until a flit starts `FORWARD_BLOCKS` Blocks plus up
/// to a Block after the flit it comes from, a flit goes out as soon as the Blocks it needs are in, and SKP Ordered Sets go through where they came in; the one thing that moves the framing
/// afterwards is a SKP Ordered Set of the transmitter's own (the longest interval 4.2.8.4 allows ran out, `FlitPort::skp_own`), which adds the SKP Ordered Set's 16 Symbol Times until the
/// next one that is received is taken in its place. So the first Symbol of a Block leaves at most `(FORWARD_BLOCKS + 1) x 16 + 16 + 15` Symbol Times after the first Symbol of the Block it
/// came in with, whatever the width: 63.
///
/// 1b/1b (64.0 GT/s): cut through the same way, `FORWARD_BLOCKS_1B` Blocks plus up to a Block of alignment behind the flit it comes from, and a SKP Ordered Set of the transmitter's own is
/// 40 Symbols there (`SKP_SYMBOLS_1B`, Table 4-54) where one of 128b/130b is 16, so `(FORWARD_BLOCKS_1B + 1) x 16 + 40 + 15` = 135 Symbol Times whatever the width.
pub fn forward_latency_worst(rate: u8, _lanes: usize) -> usize {
    if rate >= 5 {
        (FORWARD_BLOCKS_1B + 1) * BLOCK + SKP_SYMBOLS_1B + BLOCK - 1
    } else {
        (FORWARD_BLOCKS + 1) * BLOCK + 16 + BLOCK - 1
    }
}

/// What the data path of this module costs a Retimer at data rate `rate` (index, 2 = 8.0 .. 5 = 64.0 GT/s, the rates of Flit Mode), with SRIS for `sris_mps` bytes of Max_Payload_Size or
/// without: `Ok` with the worst latency in Symbol Times when it is below the limit of Tables 4-66 / 4-67, `Err` with the figures when it is not. The latency does not depend on the
/// width (`forward_latency_worst`); 4.3.9 p.594: "The nominal latency would be 1/2 of the SRIS additional latency, and is the nominal fill of the elastic store" (Equation 4-3 at x1, at
/// most 27 Symbol Times, "by default Retimers configure their nominal fill based on x1 link width, regardless of the actual current link width"): the Blocks the data path holds
/// (2 to 3) hold 32 Symbol Times or more, which is the nominal fill, so SRIS adds nothing to what the data path holds and the limit that applies is Table 4-67's.
pub fn sizing_for(rate: u8, lanes: usize, sris_mps: Option<u32>) -> Result<usize, String> {
    use pcievhost::specphy::retfwd::latency_limit;
    let limit = latency_limit(rate, sris_mps).ok_or_else(|| format!("Max_Payload_Size {sris_mps:?} is not in Table 4-67"))?;
    let worst = forward_latency_worst(rate, lanes);
    if worst < limit {
        Ok(worst)
    } else {
        Err(format!("a Symbol spends up to {worst} Symbol Times in the data path at x{lanes}, the limit at rate {rate} (SRIS {sris_mps:?}) is less than {limit}"))
    }
}

/// A Retimer of this module: the two Pseudo Ports and the shared state.
pub fn retimer(codec: DlpCodec) -> (PseudoPort, PseudoPort, Rc<RefCell<RetimerCore>>) {
    let core = Rc::new(RefCell::new(RetimerCore {
        codec,
        fifo: [VecDeque::new(), VecDeque::new()],
        rx_part: [0; 2],
        rx_lanes: [0; 2],
        chunked: [false; 2],
        rx_mark: [None; 2],
        rx_total: [0; 2],
        tx_total: [0; 2],
        stamps: [VecDeque::new(), VecDeque::new()],
        sending: [None, None],
        started: [false; 2],
        ready: [false; 2],
        req: [None; 2],
        pending: [None; 2],
        tags: [VecDeque::new(), VecDeque::new()],
        forwarded: [0; 2],
        starved: [0; 2],
        dropped: [0; 2],
        underruns: [0; 2],
        last_seq: [0; 2],
        last_ack: [None; 2],
        max_depth: [0; 2],
        widths_seen: vec![],
        lags: [vec![], vec![]],
        held: [0; 2],
        hold_since: [None; 2],
        align: true,
        skp_pending: [false; 2],
        nonidle: [false; 2],
        fl_on: [false; 2],
        cut_mode: [false; 2],
        fwd_blocks: [FORWARD_BLOCKS; 2],
        skp_debt: [0; 2],
        misaligned: [0; 2],
    }));
    (PseudoPort { core: core.clone(), side: Side::Upstream }, PseudoPort { core: core.clone(), side: Side::Downstream }, core)
}

/// The round trip of an L0p Request and its response through `retimers` Retimers whose data path holds a Symbol `latency` Symbol Times, in nanoseconds: "The round trip delay is 4 times the
/// specified latency when two Retimers are present" (4.3.8.3 p.592), here 2 x retimers x latency, plus the two flit times of the DLLPs. A Port answers within 1 us, the requester waits 2 us
/// (4.2.6.7 p.446): the rest, 1 us, is what the Retimers and the flits may take.
pub fn l0p_round_trip_ns(rate: u8, lanes: usize, latency: usize, retimers: usize) -> f64 {
    // Symbol Time in ns: 8b/10b 4, 2 ns at 2.5, 5.0 GT/s; 8 bits per Symbol at 8.0 .. 64.0 GT/s: 1, 0.5, 0.25, 0.125
    let symbol_ns = [4.0, 2.0, 1.0, 0.5, 0.25, 0.125][usize::from(rate).min(5)];
    2.0 * retimers as f64 * latency as f64 * symbol_ns + 2.0 * flit_symbols(lanes) as f64 * symbol_ns
}

impl RetimerCore {
    /// A flit arrived on the Pseudo Port `side`: its DLLP is watched; returns the width change it carries to the other Pseudo Port, if it is the Ack of an L0p Request.
    fn observe(&mut self, side: Side, body: &[u8; 242]) -> Option<(u8, bool)> {
        let info = (self.codec.decode)(&body[236..].try_into().unwrap());
        let mut tag = None;
        if let Some(crate::node::L0pDllp { cmd, resp, width }) = info.l0p {
            let me = side.ix();
            match cmd {
                L0pCmd::Request => self.req[me] = Some(width),
                L0pCmd::Ack => {
                    // the Ack answers the request the other direction carried
                    if self.req[1 - me] == Some(resp) {
                        self.req[1 - me] = None;
                        if let Some(lanes) = (self.codec.width_lanes)(resp) {
                            // the Pseudo Port that received the Ack (it faces the responder) starts its segment's change now, the other one (it faces the
                            // requester, which carries the change out when the Ack reaches it) when it transmits the Ack flit
                            self.pending[me] = Some((lanes, true));
                            tag = Some((lanes, false));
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
        tag
    }

    /// A flit of the stream Pseudo Port `side` receives is whole: its flit number and L0p tag.
    fn flit_done(&mut self, side: Side, body: &[u8; 242]) {
        let me = side.ix();
        let tag = self.observe(side, body);
        if let (Some((lanes, start)), true) = (tag, self.fl_on[me]) {
            let n = self.rx_total[me] / 256 - 1;
            self.tags[1 - me].push_back((n, lanes, start));
        }
        self.rx_part[me] = 0;
    }
}

impl FlitPort for PseudoPort {
    fn tx(&mut self) -> [u8; 242] {
        // the flit the data path could not start (nothing, or not enough of it, had arrived): an IDLE flit before the first one is forwarded, a NOP flit that repeats the last
        // explicit Flit Sequence Number after, which the receiving Data Link Layer takes as a NOP (defined here: a Retimer does not own a sequence number space)
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        let mut f = [0u8; 242];
        if !c.cut_mode[s] && c.ready[s] && c.fifo[s].len() >= 256 {
            // not cut through (a Link that is not in L0 yet): the flit that is whole in the store goes out as it is
            let v: Vec<u8> = c.fifo[s].drain(..256).collect();
            f.copy_from_slice(&v[..242]);
            c.tx_total[s] += 256;
            let d = (c.codec.decode)(&f[236..].try_into().unwrap());
            if d.explicit && d.seq != 0 {
                c.last_seq[s] = d.seq;
            }
            if d.ack {
                c.last_ack[s] = Some(d.seq);
            }
            c.nonidle[s] = true;
            let n = c.tx_total[s] / 256 - 1;
            while c.tags[s].front().is_some_and(|&(fl, _, _)| fl <= n) {
                let (_, lanes, start) = c.tags[s].pop_front().unwrap();
                c.pending[s] = Some((lanes, start));
            }
            c.forwarded[s] += 1;
            return f;
        }
        if let Some(a) = c.last_ack[s] {
            // a repeat of the last Ack this transmitter forwarded
            let d = Dlp { usage: USAGE_IDLE_OR_NOP, prior_payload: false, optimized: false, replay: REPLAY_ACK, seq: a, payload: [0; 4] };
            f[236..].copy_from_slice(&d.to_bytes());
        } else if c.last_seq[s] != 0 {
            let d = Dlp { usage: USAGE_IDLE_OR_NOP, prior_payload: false, optimized: false, replay: REPLAY_EXPLICIT, seq: c.last_seq[s], payload: [0; 4] };
            f[236..].copy_from_slice(&d.to_bytes());
        } else if c.nonidle[s] {
            // something other than an IDLE flit went out (a flit with payload, or one cut short by the Link going to Recovery): no IDLE flit may follow it (PHY6-DLP-04), a NOP flit repeats Ack 0
            let d = Dlp { usage: USAGE_IDLE_OR_NOP, prior_payload: false, optimized: false, replay: REPLAY_ACK, seq: 0, payload: [0; 4] };
            f[236..].copy_from_slice(&d.to_bytes());
        }
        f
    }

    fn rx(&mut self, body: &[u8; 242], valid: bool) {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        if !c.ready[s] || !valid {
            c.chunked[s] = false;
            c.rx_part[s] = 0;
            return;
        }
        if !c.chunked[s] {
            if c.cut_mode[s] {
                // a flit that was part way in when the Link reached L0: its Blocks were not handed over, it is not forwarded
                return;
            }
            // a flit that came whole (not cut through): an IDLE flit is not forwarded (each segment has its own IDLE flits) and a flit goes to the other Pseudo Port if it can send it
            c.fl_on[s] = c.ready[1 - s] && body.iter().any(|&b| b != 0);
            if c.fl_on[s] {
                let mut wire = [0u8; 256];
                wire[..242].copy_from_slice(body);
                c.fifo[1 - s].extend(wire);
                c.rx_total[s] += 256;
            }
        }
        c.chunked[s] = false;
        c.flit_done(self.side, body);
        let d = c.fifo[1 - s].len();
        c.max_depth[1 - s] = c.max_depth[1 - s].max(d);
    }

    fn l0(&mut self) {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        c.ready[s] = true;
        c.hold_since[s] = None;
    }

    fn l0p_width(&mut self) -> Option<(u8, bool)> {
        self.core.borrow_mut().pending[self.side.ix()].take()
    }

    fn recovery(&mut self) {
        // the Link went through Recovery: both segments are at their configured width, what is stored is stale
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        c.ready[s] = false;
        c.rx_mark[s] = None;
        c.skp_pending[s] = false;
        c.nonidle[s] = false;
        c.last_ack[s] = None;
        c.last_seq[s] = 0;
        c.cut_mode[s] = false;
        c.skp_debt[s] = 0;
        c.fifo[s].clear();
        // the flit the other Pseudo Port is receiving now was going to this transmitter: what of it is in the store went with the clear, the rest of it is not taken
        let part1 = if c.fl_on[1 - s] { c.rx_part[1 - s] } else { 0 };
        c.rx_total[1 - s] -= part1 as u64;
        c.fl_on[1 - s] = false;
        c.stamps[s].clear();
        c.tx_total[s] = c.rx_total[1 - s];
        let part = if c.fl_on[s] { c.rx_part[s] } else { 0 };
        let keep = c.fifo[1 - s].len().saturating_sub(part);
        c.fifo[1 - s].truncate(keep);
        c.rx_total[s] -= part as u64;
        c.rx_part[s] = 0;
        c.chunked[s] = false;
        c.stamps[1 - s].clear();
        c.stamps[s].clear();
        c.sending[s] = None;
        c.started[s] = false;
        c.tags[s].clear();
        c.req = [None; 2];
        c.pending[s] = None;
    }

    fn cut_through(&self) -> bool {
        self.core.borrow().cut_mode[self.side.ix()]
    }

    fn set_cut(&mut self, on: bool) {
        self.core.borrow_mut().cut_mode[self.side.ix()] = on;
    }

    fn rx_skp(&mut self, _clock: u64) {
        // the SKP Ordered Set this Pseudo Port received is the one the other one sends at its next flit boundary (4.3.6.7)
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        if c.ready[s] && c.ready[1 - s] && c.align && c.cut_mode[s] {
            c.skp_pending[1 - s] = true;
        }
    }

    fn skp_own(&mut self) {
        let s = self.side.ix();
        self.core.borrow_mut().skp_debt[s] += 1;
    }

    fn skp_forward(&self) -> bool {
        let c = self.core.borrow();
        c.align && c.cut_mode[self.side.ix()]
    }

    fn skp_now(&mut self) -> bool {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        let mut v = std::mem::take(&mut c.skp_pending[s]);
        if v && c.skp_debt[s] > 0 {
            // a SKP Ordered Set of this transmitter's own went out already for the one that came in
            c.skp_debt[s] -= 1;
            v = false;
        }
        v
    }

    fn rx_chunk(&mut self, bytes: &[u8], clock: u64) {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        if !c.ready[s] {
            return;
        }
        c.rx_lanes[s] = bytes.len() / BLOCK;
        c.chunked[s] = true;
        if c.rx_part[s] == 0 {
            // a flit is forwarded if the other Pseudo Port can send it from its first Block on
            c.fl_on[s] = c.ready[1 - s];
        }
        c.rx_part[s] += bytes.len();
        if !c.fl_on[s] {
            return;
        }
        let first = c.rx_total[s];
        c.fifo[1 - s].extend(bytes.iter().copied());
        c.rx_total[s] += bytes.len() as u64;
        // the Block's first Symbol was on the pins 16 Symbol Times before its last was clocked in, and the pins' value is clocked in one clock after it is on them
        c.stamps[1 - s].push_back((first, bytes.len(), clock.saturating_sub(BLOCK as u64)));
        while c.stamps[1 - s].len() > 4096 {
            c.stamps[1 - s].pop_front();
        }
    }

    fn rx_flit_mark(&mut self, clock: u64, symbols: usize) {
        self.core.borrow_mut().rx_mark[self.side.ix()] = Some((clock, symbols));
    }

    fn tx_begin(&mut self, lanes: usize) -> bool {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        if !c.ready[s] {
            return false;
        }
        let rx_lanes = if c.rx_lanes[1 - s] > 0 { c.rx_lanes[1 - s] } else { lanes };
        let (tx_block, rx_block) = (BLOCK * lanes, BLOCK * rx_lanes);
        // idle flits that are all in and are more than the fill needs are not forwarded (an elastic store takes in idle: a transmit side narrower than its receive side would
        // otherwise fall behind for good)
        let keep = if c.started[s] { 256 + 2 * rx_block } else { 256 + c.fwd_blocks[s] * rx_block };
        while c.fifo[s].len() >= keep && c.fifo[s].iter().take(256).all(|&b| b == 0) {
            c.fifo[s].drain(..256);
            c.tx_total[s] += 256;
            c.dropped[s] += 1;
        }
        // bytes of the head flit that must have arrived for every Block of it to be there when it is asked for (each Block of the transmit side takes `tx_block` bytes, each
        // Block time the receive side brings in `rx_block`)
        let blocks = 256 / tx_block;
        let mut need = (0..blocks).map(|b| ((b + 1) * tx_block).saturating_sub(b * rx_block)).max().unwrap_or(tx_block).min(256);
        if !c.started[s] {
            // the first flit of a run goes out with `FORWARD_BLOCKS` Blocks of the receive side in: a SKP Ordered Set the other Pseudo Port sends that this one does not
            // takes one of them away without a flit finding its Blocks missing
            need = need.max(c.fwd_blocks[s] * rx_block);
        }
        if c.fifo[s].len() < need {
            if c.started[s] {
                c.starved[s] += 1;
            }
            c.started[s] = false;
            return false;
        }
        if !c.tx_total[s].is_multiple_of(256) {
            c.misaligned[s] += 1;
        }
        c.started[s] = true;
        c.sending[s] = Some(Sending { bytes: Vec::with_capacity(256) });
        true
    }

    fn tx_chunk(&mut self, n: usize, clock: u64) -> Option<Vec<u8>> {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        if c.fifo[s].len() < n {
            // the stream this flit comes from stopped (its Link went to Recovery): what is left of the flit completes a NOP flit when what went out is zeros, so that the Link
            // partner sees a whole flit (PHY6-FLT-01), not one cut short, and no IDLE flit after a flit that was not (PHY6-DLP-04)
            c.underruns[s] += 1;
            let sent = c.sending[s].as_ref().map_or(vec![], |sd| sd.bytes.clone());
            let at = sent.len();
            if at + n <= 256 && at <= 236 && sent.iter().all(|&b| b == 0) && c.nonidle[s] {
                let d = Dlp { usage: USAGE_IDLE_OR_NOP, prior_payload: false, optimized: false, replay: REPLAY_ACK, seq: 0, payload: [0; 4] };
                let wire = build_flit(&[0u8; 236], &d);
                let v = wire[at..at + n].to_vec();
                if let Some(sd) = c.sending[s].as_mut() {
                    sd.bytes.extend_from_slice(&v);
                }
                c.nonidle[s] = true;
                return Some(v);
            }
            return None;
        }
        let first = c.tx_total[s];
        // the Block this flit's first byte of the chunk came in with
        while c.stamps[s].front().is_some_and(|&(f, len, _)| f + len as u64 <= first) {
            c.stamps[s].pop_front();
        }
        if let Some(&(_, _, t)) = c.stamps[s].front() {
            c.lags[s].push(clock.saturating_sub(t) as usize);
            if c.lags[s].len() > 1_000_000 {
                c.lags[s].remove(0);
            }
        }
        let v: Vec<u8> = c.fifo[s].drain(..n).collect();
        c.nonidle[s] |= v.iter().any(|&b| b != 0);
        c.tx_total[s] += n as u64;
        if let Some(sd) = c.sending[s].as_mut() {
            sd.bytes.extend_from_slice(&v);
        }
        Some(v)
    }

    fn tx_end(&mut self) {
        let mut c = self.core.borrow_mut();
        let s = self.side.ix();
        let Some(sd) = c.sending[s].take() else { return };
        if sd.bytes.len() >= 242 {
            let d = (c.codec.decode)(&sd.bytes[236..242].try_into().unwrap());
            if d.explicit && d.seq != 0 {
                c.last_seq[s] = d.seq;
            }
            if d.ack {
                c.last_ack[s] = Some(d.seq);
            }
        }
        let n = c.tx_total[s] / 256 - 1;
        while c.tags[s].front().is_some_and(|&(f, _, _)| f <= n) {
            let (_, lanes, start) = c.tags[s].pop_front().unwrap();
            c.pending[s] = Some((lanes, start));
        }
        c.forwarded[s] += 1;
    }

    /// Hold Recovery.RcvrCfg (TS2 for one more slot) until the flits this Pseudo Port will send start `FORWARD_BLOCKS` .. `FORWARD_BLOCKS + 1` Blocks after the flits the other Pseudo Port
    /// receives do: the SDS leaves at `clock`, the Control SKP OS 16 Symbol Times after it, the first flit 32 after it (Flit Mode: SDS, Control SKP OS, IDLE flits).
    fn hold_sds(&mut self, clock: u64, lead: u64) -> bool {
        let mut c = self.core.borrow_mut();
        if !c.align {
            return false;
        }
        let s = self.side.ix();
        c.fwd_blocks[s] = if lead > 32 { FORWARD_BLOCKS_1B } else { FORWARD_BLOCKS };
        let since = *c.hold_since[s].get_or_insert(clock);
        // the framing of the other Pseudo Port's receiver counts when flits are coming in now (what stopped coming a while ago does not tell)
        let mark = c.rx_mark[1 - s].filter(|&(done, period)| clock.saturating_sub(done) <= 4 * period as u64 + 64);
        let Some((done, period)) = mark else {
            // the other Pseudo Port's partner has not started its Data Stream: wait for it (it does not wait for this Pseudo Port), for a bounded time
            let stuck = clock.saturating_sub(since) > 200_000;
            if stuck {
                c.hold_since[s] = None;
            } else {
                c.held[s] += 1;
            }
            return !stuck;
        };
        let period = period as u64;
        // the flits the other Pseudo Port's receiver gets start at `done - period` + k x period; ours at `clock + 32` + k x (256 / lanes) (the SDS now, the Control SKP OS after it,
        // then the flits). The first flit goes out when its Block 0 and one Block more are in (`tx_begin`): the lag of it is `FORWARD_BLOCKS x 16` plus how far our flit starts after the
        // Block boundary of one of theirs; hold until that is less than a Block.
        let first = clock + lead;
        let x = (first + period * 1024 + period - done - (c.fwd_blocks[s] * BLOCK) as u64) % period.max(1);
        // a flit that is a Block long (x16) starts a whole number of flits behind: the residue 0 is the next flit time, which is 16 only when the flit is
        let x = if x == 0 { period } else { x };
        let ok = x <= BLOCK as u64;
        if ok {
            c.hold_since[s] = None;
            false
        } else {
            c.held[s] += 1;
            true
        }
    }
}
