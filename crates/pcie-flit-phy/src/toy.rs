// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (c) 2026 Chaitanya Sharma. All rights reserved.
//! A GPL test double of a Flit Mode node ([`ToyNode`]): the smallest Data Link Layer that makes the scenarios of [`crate::suite`] meaningful on the spec PHY. It is written for this
//! crate from PCI Express Base 6.0 4.2.3.4 (flits, Table 4-16 / 4-17 DLP usage) and 4.2.6.7 (L0p); it shares nothing with the proprietary `pcie-flit` model and does not claim its
//! completeness (no flow control, one TLP per flit).
//!
//! * Handshake: IDLE flits until a flit of the partner is seen, then NOP flits until a NOP / payload flit of the partner is seen: the node is then active (a transmitter never sends an
//!   IDLE flit after a non-IDLE one, PHY6-DLP-04).
//! * Payload flits carry one TLP each with an explicit 10-bit Flit Sequence Number (1..=1023, then 1 again); Ack flits (usage 00b, Replay Command 01b) carry the last good number;
//!   an invalid flit or a gap sends a Nak (Replay Command 10b) and the partner replays everything not yet acknowledged.
//! * L0p: Request / Ack / Nak DLLPs in DLP2..5 (this double's own encoding, [`toy_codec`]); the engine arbitrates simultaneous requests and reports width changes.

use std::collections::VecDeque;

use pcievhost::specphy::flitio::Dlp;

use crate::node::{DlpCodec, DlpInfo, FlitCheck, L0pCmd, L0pDllp, NodeOpts, PortNode, TestNode};

const SEQ_MOD: u16 = 1023;
const WINDOW: usize = 400;
const DLLP_MARK: u8 = 0xE1;

fn next_seq(s: u16) -> u16 {
    if s >= SEQ_MOD { 1 } else { s + 1 }
}

/// Distance from `from` forward to `to` in the 1..=1023 sequence space.
fn dist(from: u16, to: u16) -> u16 {
    (to + SEQ_MOD - from) % SEQ_MOD
}

fn encode_dllp(d: &L0pDllp) -> [u8; 4] {
    let c = match d.cmd {
        L0pCmd::Request => 1,
        L0pCmd::Ack => 2,
        L0pCmd::Nak => 3,
    };
    [DLLP_MARK, c, d.resp, d.width]
}

fn decode_dllp(b: &[u8; 4]) -> Option<L0pDllp> {
    if b[0] != DLLP_MARK {
        return None;
    }
    let cmd = match b[1] {
        1 => L0pCmd::Request,
        2 => L0pCmd::Ack,
        3 => L0pCmd::Nak,
        _ => return None,
    };
    Some(L0pDllp { cmd, resp: b[2], width: b[3] })
}

/// The DLP codec of [`ToyNode`].
pub fn toy_codec() -> DlpCodec {
    fn decode(b: &[u8; 6]) -> DlpInfo {
        let d = Dlp::from_bytes(b);
        DlpInfo { explicit: d.usage == 1 && d.replay == 0, seq: d.seq, ack: d.replay == 1, l0p: decode_dllp(&d.payload) }
    }
    fn width_lanes(c: u8) -> Option<u8> {
        matches!(c, 1 | 2 | 4 | 8 | 16).then_some(c)
    }
    DlpCodec { decode, width_lanes }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Nop,
    Active,
}

struct Pending {
    lanes: u8,
}

/// The test double.
pub struct ToyNode {
    phase: Phase,
    up: bool,
    peer_seen: bool,
    txq: VecDeque<Vec<u8>>,
    next: u16,
    window: VecDeque<(u16, Vec<u8>)>,
    replay_from: Option<usize>,
    last_tx_payload: bool,
    last_tx_ack: bool,
    expect: u16,
    last_good: u16,
    ack_due: bool,
    nak_pending: bool,
    nak_wait: bool,
    nak_age: u32,
    rx: Vec<(u16, u16)>,
    replays: u64,
    bad: usize,
    // L0p
    max_lanes: u8,
    lanes: u8,
    downstream: bool,
    pending: Option<Pending>,
    out: VecDeque<L0pDllp>,
    width_events: Vec<u8>,
    by_remote: bool,
    non_width: usize,
}

impl ToyNode {
    fn new() -> ToyNode {
        ToyNode {
            phase: Phase::Idle,
            up: false,
            peer_seen: false,
            txq: VecDeque::new(),
            next: 1,
            window: VecDeque::new(),
            replay_from: None,
            last_tx_payload: false,
            last_tx_ack: false,
            expect: 1,
            last_good: 0,
            ack_due: false,
            nak_pending: false,
            nak_wait: false,
            nak_age: 0,
            rx: Vec::new(),
            replays: 0,
            bad: 0,
            max_lanes: 16,
            lanes: 16,
            downstream: false,
            pending: None,
            out: VecDeque::new(),
            width_events: Vec::new(),
            by_remote: false,
            non_width: 0,
        }
    }

    fn flit(&mut self, mut dlp: Dlp, tl: &[u8]) -> [u8; 242] {
        if let Some(d) = self.out.pop_front() {
            dlp.payload = encode_dllp(&d);
        }
        let mut f = [0u8; 242];
        f[..tl.len()].copy_from_slice(tl);
        f[236..].copy_from_slice(&dlp.to_bytes());
        f
    }

    fn l0p_on_dllp(&mut self, d: L0pDllp) {
        match d.cmd {
            L0pCmd::Request => {
                let Some(lanes) = (toy_codec().width_lanes)(d.width) else { return };
                if let Some(p) = &self.pending {
                    // simultaneous requests: the larger width wins, the downstream node on a tie (the loser Acks the winner)
                    if p.lanes > lanes || (p.lanes == lanes && self.downstream) {
                        return;
                    }
                    self.pending = None;
                }
                if lanes > self.max_lanes {
                    self.out.push_back(L0pDllp { cmd: L0pCmd::Nak, resp: d.width, width: 0 });
                    self.non_width += 1;
                } else {
                    self.out.push_back(L0pDllp { cmd: L0pCmd::Ack, resp: d.width, width: 0 });
                    self.lanes = lanes;
                    self.by_remote = true;
                    self.width_events.push(lanes);
                }
            }
            L0pCmd::Ack | L0pCmd::Nak => {
                let Some(p) = self.pending.take() else { return };
                if p.lanes != d.resp {
                    self.non_width += 1;
                    return;
                }
                if d.cmd == L0pCmd::Ack {
                    self.lanes = p.lanes;
                    self.by_remote = false;
                    self.width_events.push(p.lanes);
                } else {
                    self.non_width += 1;
                }
            }
        }
    }
}

impl PortNode for ToyNode {
    fn start(&mut self) {
        self.phase = Phase::Idle;
    }

    fn tx_flit(&mut self) -> [u8; 242] {
        let zero = Dlp::default();
        match self.phase {
            Phase::Idle => return [0u8; 242],
            Phase::Nop => {
                let d = Dlp { usage: 0, replay: 1, seq: self.last_good, ..zero };
                self.last_tx_payload = false;
                return self.flit(d, &[]);
            }
            Phase::Active => {}
        }
        let prior = self.last_tx_payload;
        if self.nak_pending {
            self.nak_pending = false;
            self.last_tx_payload = false;
            self.last_tx_ack = false;
            return self.flit(Dlp { usage: 0, prior_payload: prior, replay: 2, seq: self.last_good, ..zero }, &[]);
        }
        if let Some(i) = self.replay_from {
            if let Some((s, tl)) = self.window.get(i).cloned() {
                self.replay_from = if i + 1 < self.window.len() { Some(i + 1) } else { None };
                self.last_tx_payload = true;
                self.last_tx_ack = false;
                return self.flit(Dlp { usage: 1, prior_payload: prior, replay: 0, seq: s, ..zero }, &tl);
            }
            self.replay_from = None;
        }
        if self.ack_due && !self.last_tx_ack {
            self.ack_due = false;
            self.last_tx_ack = true;
            self.last_tx_payload = false;
            return self.flit(Dlp { usage: 0, prior_payload: prior, replay: 1, seq: self.last_good, ..zero }, &[]);
        }
        if self.window.len() < WINDOW && self.pending_tx() {
            let tl = self.txq.pop_front().expect("pending_tx");
            let s = self.next;
            self.next = next_seq(s);
            self.window.push_back((s, tl.clone()));
            self.last_tx_payload = true;
            self.last_tx_ack = false;
            return self.flit(Dlp { usage: 1, prior_payload: prior, replay: 0, seq: s, ..zero }, &tl);
        }
        self.last_tx_payload = false;
        self.last_tx_ack = true;
        self.flit(Dlp { usage: 0, prior_payload: prior, replay: 1, seq: self.last_good, ..zero }, &[])
    }

    fn rx_flit(&mut self, body: &[u8; 242], valid: bool) {
        if !valid {
            if self.phase == Phase::Active && !self.nak_wait {
                self.nak_pending = true;
                self.nak_wait = true;
                self.nak_age = 0;
            }
            return;
        }
        let d = Dlp::from_bytes(body[236..].try_into().expect("6 bytes"));
        let idle = d.usage == 0 && d.replay == 0 && d.seq == 0;
        if self.phase == Phase::Idle && self.up {
            self.phase = Phase::Nop;
        }
        if !idle && self.phase == Phase::Nop {
            self.phase = Phase::Active;
        }
        self.peer_seen = true;
        if self.phase != Phase::Active {
            return;
        }
        if let Some(l) = decode_dllp(&d.payload) {
            self.l0p_on_dllp(l);
        }
        if (1..=3).contains(&d.replay) {
            // Ack (1) or Nak (2: all, 3: single): everything up to `seq` is delivered
            if let Some(p) = self.window.iter().position(|(s, _)| d.seq != 0 && *s == d.seq) {
                self.window.drain(..=p);
                if let Some(r) = self.replay_from {
                    self.replay_from = (r > p).then(|| r - p - 1);
                }
            }
            if d.replay >= 2 && self.replay_from.is_none() && !self.window.is_empty() {
                self.replay_from = Some(0);
                self.replays += 1;
            }
        }
        if d.usage == 1 && d.replay == 0 {
            let dd = dist(self.expect, d.seq);
            if dd == 0 {
                self.last_good = d.seq;
                self.expect = next_seq(d.seq);
                self.ack_due = true;
                self.nak_wait = false;
                if let Some((tag, req)) = parse_tlp(&body[..236]) {
                    self.rx.push((tag, req));
                }
            } else if dd < 512 {
                // a gap: ask for a replay once, and again if nothing came of it
                self.nak_age += 1;
                if !self.nak_wait || self.nak_age > 64 {
                    self.nak_pending = true;
                    self.nak_wait = true;
                    self.nak_age = 0;
                }
            } else {
                // a duplicate of a flit already taken (a replay overlap)
                self.ack_due = true;
            }
        }
    }

    fn ltssm_l0(&mut self) {
        self.up = true;
        if self.peer_seen && self.phase == Phase::Idle {
            self.phase = Phase::Nop;
        }
    }

    fn l0p_width_since(&self, seen: usize) -> (usize, Option<(u8, bool)>) {
        let last = self.width_events.iter().skip(seen).last().map(|&to| (to, !self.by_remote));
        (self.width_events.len(), last)
    }

    fn recovery(&mut self) {
        self.lanes = self.max_lanes;
        self.pending = None;
        self.out.clear();
    }
}

impl ToyNode {
    fn pending_tx(&self) -> bool {
        !self.txq.is_empty()
    }
}

/// One TLP of the double: marker, requester ID, tag, address, length, payload.
fn encode_tlp(requester: u16, tag: u16, addr: u64, payload: &[u8]) -> Vec<u8> {
    let mut v = vec![0xA5];
    v.extend_from_slice(&requester.to_be_bytes());
    v.extend_from_slice(&tag.to_be_bytes());
    v.extend_from_slice(&addr.to_be_bytes());
    v.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    v.extend_from_slice(payload);
    assert!(v.len() <= 236, "one TLP of the double per flit");
    v
}

fn parse_tlp(tl: &[u8]) -> Option<(u16, u16)> {
    (tl[0] == 0xA5).then(|| (u16::from_be_bytes([tl[3], tl[4]]), u16::from_be_bytes([tl[1], tl[2]])))
}

/// The double's rule checker: per direction, no IDLE flit after a non-IDLE one, a payload flit has a non-zero Flit Sequence Number, and the explicit numbers advance by one
/// (or restart at an earlier one: a replay).
pub struct ToyCheck {
    dirs: [DirState; 2],
    v: Vec<String>,
}

#[derive(Default, Clone, Copy)]
struct DirState {
    non_idle: bool,
    last: u16,
}

impl FlitCheck for ToyCheck {
    fn new(_link_latency_ns: u64) -> Self {
        ToyCheck { dirs: [DirState::default(); 2], v: Vec::new() }
    }

    fn flit(&mut self, dir: u8, t_ps: u64, body: &[u8; 242]) {
        let d = Dlp::from_bytes(body[236..].try_into().expect("6 bytes"));
        let st = &mut self.dirs[usize::from(dir & 1)];
        let idle = d.usage == 0 && d.replay == 0 && d.seq == 0;
        if idle {
            if st.non_idle {
                self.v.push(format!("t={t_ps}: IDLE flit after a non-IDLE flit (dir {dir})"));
            }
            return;
        }
        st.non_idle = true;
        if d.usage == 1 && d.replay == 0 {
            if d.seq == 0 {
                self.v.push(format!("t={t_ps}: payload flit with sequence number 0 (dir {dir})"));
            } else if st.last != 0 && d.seq != next_seq(st.last) && dist(d.seq, st.last) >= 512 {
                self.v.push(format!("t={t_ps}: sequence number {} after {} (dir {dir})", d.seq, st.last));
            }
            st.last = d.seq;
        }
    }

    fn violations(&self) -> Vec<String> {
        self.v.clone()
    }
}

impl TestNode for ToyNode {
    type Check = ToyCheck;

    fn create(_name: &str, _opts: NodeOpts) -> Self {
        ToyNode::new()
    }

    fn codec() -> DlpCodec {
        toy_codec()
    }

    fn active(&self) -> bool {
        self.phase == Phase::Active
    }

    fn phase_dbg(&self) -> String {
        format!("{:?}", self.phase)
    }

    fn submit_write(&mut self, requester: u16, tag: u16, addr: u64, payload: &[u8]) {
        self.txq.push_back(encode_tlp(requester, tag, addr, payload));
    }

    fn rx_tags(&self) -> Vec<u16> {
        self.rx.iter().map(|r| r.0).collect()
    }

    fn rx_len(&self) -> usize {
        self.rx.len()
    }

    fn l0p_setup(&mut self, max_lanes: u8, lanes: u8, downstream: bool) {
        self.max_lanes = max_lanes;
        self.lanes = lanes;
        self.downstream = downstream;
    }

    fn l0p_setup_downstream(&mut self) {
        self.downstream = true;
    }

    fn l0p_lanes(&self) -> u8 {
        self.lanes
    }

    fn l0p_request(&mut self, lanes: u8) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("a request is pending".into());
        }
        if (toy_codec().width_lanes)(lanes).is_none() || lanes > self.max_lanes || lanes == self.lanes {
            return Err(format!("bad width {lanes}"));
        }
        self.pending = Some(Pending { lanes });
        self.out.push_back(L0pDllp { cmd: L0pCmd::Request, resp: 0, width: lanes });
        Ok(())
    }

    fn l0p_log_non_width(&self) -> usize {
        self.non_width
    }

    fn bad_events(&self) -> usize {
        self.bad
    }

    fn event_summary(&self) -> String {
        format!("rx {} replays {} widths {:?}", self.rx.len(), self.replays, self.width_events)
    }

    fn replays(&self) -> u64 {
        self.replays
    }
}
