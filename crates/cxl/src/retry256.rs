// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The 256B flit retry mechanism of the Physical Layer (CXL 4.0 6.2.3.1, PCI Express Base 6.0 4.2.3.4.2.1): flit sequence numbers, the Replay Command of the flit header,
//! the Ack and the Standard Nak flit, the TX retry buffer and the replay.
//!
//! Subset (the rest is NOT modelled, README KNOWN_GAPS 2): every Payload flit (CXL.io, CXL.cachemem, ALMP) carries an EXPLICIT sequence number (Replay Command 00b, numbers 1 to
//! 1023, rolling over from 1023 to 1; 0 is for IDLE flits); the Ack flit (Replay Command 01b) and the Standard Nak flit (10b) are NOP flits (Flit Type 00b: a NOP flit
//! consumes no sequence number) whose Flit Sequence Number is that of the last valid flit received (1023 when none was). Not modelled: implicit sequence numbers, the Selective
//! Nak (11b), NAK withdrawal, the IDLE handshake phase, the Nak Ignore Window, consecutive Naks. "Defined here": `MAX_UNACKED`, `ACK_EVERY`, `ACK_IDLE`, `REPLAY_TIMEOUT_SLOTS`.

use crate::flit256::{BODY, FlitType, Hdr};
use std::collections::VecDeque;

/// Unacknowledged flits after which the transmitter accepts no new flit (MAX_UNACKNOWLEDGED_FLITS, defined here).
pub const MAX_UNACKED: usize = 96;
/// An Ack flit is due after this many valid flits (defined here).
pub const ACK_EVERY: u32 = 4;
/// ... or after this many transmit opportunities (clocks of an idle transmitter) without another valid flit (defined here).
pub const ACK_IDLE: u32 = 40;
/// A replay is started after this many transmit opportunities (clocks) with unacknowledged flits and no Ack (REPLAY_TIMEOUT_FLIT_COUNT, defined here).
pub const REPLAY_TIMEOUT_SLOTS: u32 = 3000;

/// The sequence number after `s` (1 to 1023, rolling over from 1023 to 1).
pub fn next_seq(s: u16) -> u16 {
    if s >= 1023 { 1 } else { s + 1 }
}

/// The sequence number before `s`.
pub fn prev_seq(s: u16) -> u16 {
    if s <= 1 { 1023 } else { s - 1 }
}

/// Number of steps from `a` to `b` in the 1..=1023 sequence space.
pub fn seq_dist(a: u16, b: u16) -> u16 {
    ((b as i32 - a as i32).rem_euclid(1023)) as u16
}

/// Fault knobs of the transmitter (Rust model fault runs).
#[derive(Clone, Debug, Default)]
pub struct RetryFaults {
    /// The n-th payload flit (0 based) skips a sequence number (XF15).
    pub skip_seq: Option<u64>,
    /// Never send an Ack (XF19: the peer's retry buffer fills / its REPLAY timer expires).
    pub no_ack: bool,
    /// Never send a Nak for a bad flit (XF17).
    pub no_nak: bool,
    /// The Ack / Nak flits carry a sequence number before the last valid flit received: eight flits back (XF16).
    pub ack_stale: bool,
    /// A replay starts with the newest instead of the oldest unacknowledged flit (XF18).
    pub replay_wrong_order: bool,
}

#[derive(Clone, Debug)]
pub struct Retry256 {
    pub f: RetryFaults,
    // transmit
    next_tx: u16,
    ackd: u16,
    buf: VecDeque<(u16, [u8; BODY])>,
    replay: VecDeque<[u8; BODY]>,
    sent_since_ack: u32,
    n_payload: u64,
    // receive
    expect: u16,
    last_valid: u16,
    nak_sched: bool,
    nak_due: bool,
    ack_count: u32,
    ack_idle: u32,
    // statistics
    pub naks_tx: u64,
    pub naks_rx: u64,
    pub replays: u64,
    pub discarded: u64,
}

/// What the receiver made of a flit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RxVerdict {
    /// A payload flit in sequence: deliver it to the upper layers.
    Deliver,
    /// An Ack / Nak / NOP flit: consumed by the retry layer.
    Control,
    /// Discarded (bad flit, duplicate, out of sequence).
    Discard,
}

impl Default for Retry256 {
    fn default() -> Self {
        Retry256::new()
    }
}

impl Retry256 {
    pub fn new() -> Retry256 {
        Retry256 {
            f: RetryFaults::default(),
            next_tx: 1,
            ackd: 1023,
            buf: VecDeque::new(),
            replay: VecDeque::new(),
            sent_since_ack: 0,
            n_payload: 0,
            expect: 1,
            last_valid: 1023,
            nak_sched: false,
            nak_due: false,
            ack_count: 0,
            ack_idle: 0,
            naks_tx: 0,
            naks_rx: 0,
            replays: 0,
            discarded: 0,
        }
    }

    /// May a new payload flit be accepted from the upper layers (no replay in progress, retry buffer not full)?
    pub fn can_send_new(&self) -> bool {
        self.replay.is_empty() && self.buf.len() < MAX_UNACKED
    }

    pub fn unacked(&self) -> usize {
        self.buf.len()
    }

    pub fn next_tx_seq(&self) -> u16 {
        self.next_tx
    }

    /// The sequence number of the last valid flit received (1023 when none).
    pub fn last_valid(&self) -> u16 {
        self.last_valid
    }

    /// Stamp a payload flit (Replay Command 00b, the next sequence number), keep it in the retry buffer and return the flit as it goes on the wire.
    pub fn stamp(&mut self, mut body: [u8; BODY]) -> [u8; BODY] {
        let mut h = Hdr::unpack(&body[..2]);
        h.replay_cmd = 0;
        if self.f.skip_seq == Some(self.n_payload) {
            self.next_tx = next_seq(self.next_tx);
        }
        let seq = self.next_tx;
        self.next_tx = next_seq(seq);
        h.seq = seq;
        body[..2].copy_from_slice(&h.pack());
        self.buf.push_back((seq, body));
        self.n_payload += 1;
        body
    }

    /// One transmit opportunity (a clock of the port's scheduler) passed.
    pub fn tick(&mut self) {
        if !self.buf.is_empty() {
            self.sent_since_ack += 1;
        }
    }

    /// The next flit to retransmit, if a replay is in progress (or the replay timer ran out).
    pub fn next_replay(&mut self) -> Option<[u8; BODY]> {
        if self.replay.is_empty() && !self.buf.is_empty() && self.sent_since_ack >= REPLAY_TIMEOUT_SLOTS {
            self.start_replay();
        }
        self.replay.pop_front()
    }

    fn start_replay(&mut self) {
        self.replays += 1;
        self.sent_since_ack = 0;
        self.replay = self.buf.iter().map(|(_, b)| *b).collect();
        if self.f.replay_wrong_order && self.replay.len() > 1 {
            let last = self.replay.pop_back().expect("non-empty");
            self.replay.push_front(last);
        }
    }

    fn ack_upto(&mut self, s: u16) -> bool {
        if s != self.ackd && !self.buf.iter().any(|(q, _)| *q == s) {
            return false;
        }
        let mut progress = false;
        while let Some((q, _)) = self.buf.front() {
            let q = *q;
            if !self.buf.iter().any(|(x, _)| *x == s) {
                break;
            }
            self.buf.pop_front();
            progress = true;
            if q == s {
                break;
            }
        }
        self.ackd = s;
        if progress {
            self.sent_since_ack = 0;
        }
        progress
    }

    /// Build a NOP flit carrying `cmd` (1 Ack, 2 Nak) and sequence number `seq`. `prior`: the Prior Flit Type bit.
    pub fn nop(cmd: u8, seq: u16, prior: bool) -> [u8; BODY] {
        let mut h = Hdr::new(FlitType::Nop);
        h.replay_cmd = cmd;
        h.seq = seq;
        h.prior_payload = prior;
        let mut b = [0u8; BODY];
        b[..2].copy_from_slice(&h.pack());
        b
    }

    /// The Ack or Nak flit that is due, if any (a Nak first). `idle`: the transmitter has no other flit this opportunity.
    pub fn next_ctl(&mut self, idle: bool, prior: bool) -> Option<[u8; BODY]> {
        let seq = if self.f.ack_stale { (0..8).fold(self.last_valid, |q, _| prev_seq(q)) } else { self.last_valid };
        if self.nak_due {
            self.nak_due = false;
            self.naks_tx += 1;
            self.ack_count = 0;
            self.ack_idle = 0;
            return Some(Retry256::nop(2, seq, prior));
        }
        if self.ack_count > 0 {
            if idle {
                self.ack_idle += 1;
            }
            if (self.ack_count >= ACK_EVERY || self.ack_idle >= ACK_IDLE) && !self.f.no_ack {
                self.ack_count = 0;
                self.ack_idle = 0;
                return Some(Retry256::nop(1, seq, prior));
            }
        }
        None
    }

    pub fn nak_wanted(&self) -> bool {
        self.nak_due
    }

    /// The reference receiver of the checker: the Nak it owed was sent.
    pub fn nak_sent_hint(&mut self) {
        self.nak_due = false;
        self.ack_count = 0;
    }

    /// The reference receiver of the checker: an Ack was sent.
    pub fn ack_sent_hint(&mut self) {
        self.ack_count = 0;
    }

    /// Is a control flit waiting (so the port must not stay silent)?
    pub fn ctl_pending(&self) -> bool {
        self.nak_due || (self.ack_count > 0 && !self.f.no_ack)
    }

    pub fn replay_pending(&self) -> bool {
        !self.replay.is_empty() || (!self.buf.is_empty() && self.sent_since_ack >= REPLAY_TIMEOUT_SLOTS)
    }

    fn schedule_nak(&mut self) {
        if !self.nak_sched && !self.f.no_nak {
            self.nak_sched = true;
            self.nak_due = true;
        }
    }

    /// A flit arrived: `None` when it is not valid (CRC bad after the FEC), else the body.
    pub fn rx(&mut self, body: Option<&[u8; BODY]>) -> RxVerdict {
        let Some(b) = body else {
            self.discarded += 1;
            self.schedule_nak();
            return RxVerdict::Discard;
        };
        let h = Hdr::unpack(&b[..2]);
        if h.ty == FlitType::Nop || h.replay_cmd != 0 {
            match h.replay_cmd {
                1 => {
                    self.ack_upto(h.seq);
                }
                2 | 3 => {
                    self.naks_rx += 1;
                    self.ack_upto(h.seq);
                    if self.replay.is_empty() && !self.buf.is_empty() {
                        self.start_replay();
                    }
                }
                _ => {}
            }
            return RxVerdict::Control;
        }
        if h.seq == self.expect {
            self.last_valid = h.seq;
            self.expect = next_seq(h.seq);
            self.nak_sched = false;
            self.ack_count += 1;
            self.ack_idle = 0;
            RxVerdict::Deliver
        } else {
            self.discarded += 1;
            if seq_dist(h.seq, self.expect) < 512 {
                // an earlier flit again (the replay overlaps what was received): discard, acknowledge
                self.ack_count = self.ack_count.max(1);
            } else {
                self.schedule_nak();
            }
            RxVerdict::Discard
        }
    }
}
