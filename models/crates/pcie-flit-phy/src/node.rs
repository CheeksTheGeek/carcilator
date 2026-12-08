// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! The interface between the GPL spec-PHY side (flit ports of a training node, the Retimer data path, the scenarios of [`crate::suite`]) and a Flit Mode Data Link / Transaction Layer
//! node. The GPL crate defines the interface; the proprietary `pcie-flit-bind` implements it for the `pcie-flit` model, and [`crate::toy::ToyNode`] implements it as a GPL test double.

/// A Link Management (L0p) command (PCI Express Base 6.0 4.2.6.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum L0pCmd {
    Request,
    Ack,
    Nak,
}

/// An L0p Link Management DLLP: the command, the response payload (width code of the request an Ack / Nak answers) and the requested width code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct L0pDllp {
    pub cmd: L0pCmd,
    pub resp: u8,
    pub width: u8,
}

/// What the Retimer data path reads from the 6 DLP bytes of a flit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DlpInfo {
    /// Replay command "explicit sequence number" on a flit that is not an IDLE flit.
    pub explicit: bool,
    /// The Flit Sequence Number field.
    pub seq: u16,
    /// Replay command Ack.
    pub ack: bool,
    /// The L0p DLLP the flit carries, if it carries one.
    pub l0p: Option<L0pDllp>,
}

/// How a node encodes DLLPs: the Retimer watches the L0p DLLPs of the flits it forwards with these two functions.
#[derive(Clone, Copy)]
pub struct DlpCodec {
    /// Read the 6 DLP bytes of a flit.
    pub decode: fn(&[u8; 6]) -> DlpInfo,
    /// The number of lanes a width code of an L0p DLLP stands for (`None`: reserved).
    pub width_lanes: fn(u8) -> Option<u8>,
}

/// What a flit port of a spec-mode training node needs from a Data Link / Transaction Layer node ([`crate::port::NodePort`]).
pub trait PortNode: 'static {
    /// Enter the IDLE-flit handshake (before the Link is in L0).
    fn start(&mut self);
    /// The 242-byte body (236 bytes of TL, 6 of DLP) of the next flit to transmit.
    fn tx_flit(&mut self) -> [u8; 242];
    /// One received flit; `valid` is false for a flit the PHY could not deliver (CRC / FEC failure).
    fn rx_flit(&mut self, body: &[u8; 242], valid: bool);
    /// The LTSSM reached L0.
    fn ltssm_l0(&mut self);
    /// The width changes the L0p engine agreed since the first `seen` events: the new count of events, and the last width change among the new ones as `(lanes, true when this
    /// node made the request)`.
    fn l0p_width_since(&self, seen: usize) -> (usize, Option<(u8, bool)>);
    /// An entry to Recovery: the L0p engine forgets what it negotiated.
    fn recovery(&mut self);
}

/// Options of a test node.
#[derive(Clone, Copy, Debug, Default)]
pub struct NodeOpts {
    /// Request selective Nak (a node that has no such mode ignores it).
    pub selective_nak: bool,
}

/// A rule checker on the flits of both directions of a Link.
pub trait FlitCheck {
    fn new(link_latency_ns: u64) -> Self;
    /// A flit body transmitted in direction `dir` (0 or 1) at `t_ps`.
    fn flit(&mut self, dir: u8, t_ps: u64, body: &[u8; 242]);
    /// The violations found so far, as text.
    fn violations(&self) -> Vec<String>;
}

/// A node the scenarios of [`crate::suite`] can drive: [`PortNode`] plus the traffic and L0p controls the scenarios use.
pub trait TestNode: PortNode {
    type Check: FlitCheck;
    fn create(name: &str, opts: NodeOpts) -> Self;
    fn codec() -> DlpCodec;
    /// The Data Link Layer is up (DL_Active).
    fn active(&self) -> bool;
    /// The transmit phase, for failure messages.
    fn phase_dbg(&self) -> String;
    /// Queue a Memory Write TLP (requester ID, tag, address, payload bytes) on VC0.
    fn submit_write(&mut self, requester: u16, tag: u16, addr: u64, payload: &[u8]);
    /// The tags of the Memory TLPs delivered so far, in order.
    fn rx_tags(&self) -> Vec<u16>;
    /// The number of TLPs delivered so far.
    fn rx_len(&self) -> usize;
    /// The L0p capability: maximum and current width in lanes, and whether this node is the downstream one (the arbitration tie breaker).
    fn l0p_setup(&mut self, max_lanes: u8, lanes: u8, downstream: bool);
    /// Make this node the downstream one of the Link (the L0p arbitration tie breaker), keeping its widths.
    fn l0p_setup_downstream(&mut self);
    /// The width in lanes the L0p engine has now.
    fn l0p_lanes(&self) -> u8;
    /// Ask for a width.
    fn l0p_request(&mut self, lanes: u8) -> Result<(), String>;
    /// Entries of the L0p log that are not width changes (violations, naks, abandoned requests).
    fn l0p_log_non_width(&self) -> usize;
    /// Data Link Layer or malformed-TLP events (anything but normal operation).
    fn bad_events(&self) -> usize;
    /// A histogram of the node's events, for failure messages.
    fn event_summary(&self) -> String;
    /// Replays this node's transmitter started.
    fn replays(&self) -> u64;
}
