// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The checker of the 256B flit retry mechanism (CXL-XF15 .. XF19): flit sequence numbers, Ack / Nak flits, replay. It follows the retry buffer of each transmitter and keeps a
//! reference receiver per direction (`Retry256`) to know which Ack / Nak the other end owes after what it received (including flits the channel made invalid).

use crate::flex::Dir;
use crate::flit256::{BODY, FlitType, Hdr};
use crate::report::Reporter;
use crate::retry256::{Retry256, next_seq, seq_dist};
use crate::rules::Rule;
use periph::Ps;
use std::collections::VecDeque;

/// An Ack flit may lag the last valid flit received by this many flits (it is composed before later flits arrive; defined here).
pub const ACK_LAG: u16 = 3;
/// A Nak owed after an invalid or out-of-sequence flit must be on the wire within this time (defined here).
pub const NAK_WINDOW_PS: Ps = 4_000_000;
/// Valid flits must be acknowledged within this time (defined here).
pub const ACK_WINDOW_PS: Ps = 4_000_000;
/// After a Nak the transmitter must start the replay within this time (defined here).
pub const REPLAY_START_PS: Ps = 4_000_000;

#[derive(Default)]
struct Tx {
    next_new: Option<u16>,
    sent: Vec<(u16, [u8; BODY])>,
    replay: Option<VecDeque<(u16, [u8; BODY])>>,
    nak_at: Option<Ps>,
}

pub struct RetryChecker {
    pub r: Reporter,
    tx: [Tx; 2],
    refrx: [Retry256; 2],
    nak_due: [Option<Ps>; 2],
    ack_due: [Option<Ps>; 2],
    acked_thru: [u16; 2],
    now: Ps,
    /// When the flit judged by `tx` started on the wire: an Ack / Nak flit carries the receiver's state of that moment, not of the moment the flit ends (flits arrive meanwhile).
    pub tx_start: Option<Ps>,
    /// For each stream the time-stamped values of the reference receiver's last valid flit sequence number.
    hist: [Vec<(Ps, u16)>; 2],
}

impl Default for RetryChecker {
    fn default() -> Self {
        RetryChecker::new()
    }
}

fn same_but_prior(a: &[u8; BODY], b: &[u8; BODY]) -> bool {
    a[0] & !0x20 == b[0] & !0x20 && a[1..] == b[1..]
}

impl RetryChecker {
    pub fn new() -> RetryChecker {
        RetryChecker { r: Reporter::new(), tx: Default::default(), refrx: [Retry256::new(), Retry256::new()], nak_due: [None; 2], ack_due: [None; 2], acked_thru: [1023; 2], now: 0, tx_start: None, hist: [vec![(0, 1023)], vec![(0, 1023)]] }
    }

    /// A flit body put on the link by the end transmitting in direction `d`.
    /// Returns true when the flit is a retransmission (its protocol content was judged when it was first sent).
    pub fn tx(&mut self, d: Dir, b: &[u8; BODY], now: Ps) -> bool {
        self.now = now;
        self.r.now = now;
        let i = d.idx();
        let o = d.other().idx();
        let h = Hdr::unpack(&b[..2]);
        if h.ty == FlitType::Nop {
            if h.replay_cmd == 1 || h.replay_cmd == 2 {
                // an Ack / Nak flit acknowledges the flits of the OTHER direction's stream: the reference receiver of that stream
                let nak = h.replay_cmd == 2;
                let rr = &self.refrx[o];
                let last = match self.tx_start {
                    Some(t0) => self.hist[o].iter().rev().find(|(t, _)| *t <= t0).map_or(rr.last_valid(), |x| x.1),
                    None => rr.last_valid(),
                };
                let ok = if nak { h.seq == last } else { seq_dist(h.seq, last) <= ACK_LAG };
                self.r.chk(Rule::AckNakFlit, ok, || format!("{d:?} {} flit carries sequence number {}: the last valid flit received is {} (last acknowledged {})", if nak { "Nak" } else { "Ack" }, h.seq, last, self.acked_thru[o]));
                self.refrx[o].ack_sent_hint();
                self.acked_thru[o] = h.seq;
                self.ack_due[o] = None;
                // the acknowledged flits leave the transmitter's retry buffer when the Ack / Nak ARRIVES intact (`rx`): a lost one frees nothing
                if nak {
                    self.nak_due[o] = None;
                    self.refrx[o].nak_sent_hint();
                }
            }
            return false;
        }
        if h.replay_cmd != 0 {
            return false; // implicit sequence numbers are not judged (retry256 header)
        }
        let seq = h.seq;
        let st = &mut self.tx[i];
        if let Some(rep) = st.replay.as_mut() {
            let mut found = false;
            while let Some((q, orig)) = rep.pop_front() {
                if q == seq {
                    let same = same_but_prior(&orig, b);
                    self.r.chk(Rule::ReplayFlits, same, || format!("{d:?} replayed flit {seq} differs from the original"));
                    found = true;
                    break;
                }
                if st.sent.iter().any(|(x, _)| *x == q) {
                    self.r.fail(Rule::ReplayFlits, || format!("{d:?} replay skipped the unacknowledged flit {q} (next sent: {seq})"));
                    found = true;
                    break;
                }
            }
            if !found {
                self.r.fail(Rule::ReplayFlits, || format!("{d:?} flit {seq} sent during a replay is not an unacknowledged flit"));
            }
            if st.replay.as_ref().is_some_and(|r| r.is_empty()) {
                st.replay = None;
            }
            return true;
        }
        if st.sent.iter().any(|(x, _)| *x == seq) {
            let oldest = st.sent[0].0;
            self.r.chk(Rule::ReplayFlits, oldest == seq, || format!("{d:?} retransmission starts with flit {seq}, the oldest unacknowledged flit is {oldest}"));
            let rest: VecDeque<(u16, [u8; BODY])> = st.sent.iter().filter(|(x, _)| *x != seq).cloned().collect();
            st.nak_at = None;
            if !rest.is_empty() {
                st.replay = Some(rest);
            }
            return true;
        }
        let want = st.next_new.unwrap_or(1);
        self.r.chk(Rule::FlitSeq, seq == want && (1..=1023).contains(&seq), || format!("{d:?} payload flit carries sequence number {seq}, expected {want}"));
        let st = &mut self.tx[i];
        st.next_new = Some(next_seq(seq));
        st.sent.push((seq, *b));
        false
    }

    /// The flit the receiver of direction `d` got: `None` when it was not valid (CRC bad after the FEC).
    pub fn rx(&mut self, d: Dir, b: Option<&[u8; BODY]>, now: Ps) {
        self.now = now;
        self.r.now = now;
        let i = d.idx();
        if let Some(b) = b {
            // an Ack / Nak flit that arrived intact frees the flits of the other direction's retry buffer
            let h = Hdr::unpack(&b[..2]);
            if h.ty == FlitType::Nop && (h.replay_cmd == 1 || h.replay_cmd == 2) {
                let o = d.other().idx();
                let t = &mut self.tx[o];
                if let Some(pos) = t.sent.iter().position(|(x, _)| *x == h.seq) {
                    t.sent.drain(..=pos);
                }
                if h.replay_cmd == 2 && !t.sent.is_empty() {
                    t.nak_at = Some(now);
                }
            }
        }
        let before_naks = self.refrx[i].discarded;
        let before_last = self.refrx[i].last_valid();
        self.refrx[i].rx(b);
        if self.refrx[i].nak_wanted() && self.nak_due[i].is_none() && self.refrx[i].discarded > before_naks {
            self.nak_due[i] = Some(now + NAK_WINDOW_PS);
        }
        if self.refrx[i].last_valid() != before_last {
            self.hist[i].push((now, self.refrx[i].last_valid()));
        }
        if self.refrx[i].last_valid() != before_last && self.ack_due[i].is_none() {
            self.ack_due[i] = Some(now + ACK_WINDOW_PS);
        }
    }

    pub fn tick(&mut self, now: Ps) {
        self.now = now;
        self.r.now = now;
        for i in 0..2 {
            let d = if i == 0 { Dir::Dn } else { Dir::Up };
            if let Some(t) = self.nak_due[i] {
                if now > t {
                    self.nak_due[i] = None;
                    self.r.fail(Rule::NakOwed, || format!("{d:?} stream: an invalid or out-of-sequence flit was received but no Nak flit followed within {NAK_WINDOW_PS} ps"));
                }
            }
            if let Some(t) = self.ack_due[i] {
                if now > t {
                    self.ack_due[i] = None;
                    self.r.fail(Rule::AckOwed, || format!("{d:?} stream: valid flits were received but no Ack flit followed within {ACK_WINDOW_PS} ps"));
                }
            }
            if let Some(t) = self.tx[i].nak_at {
                if now > t + REPLAY_START_PS && self.tx[i].replay.is_none() {
                    self.tx[i].nak_at = None;
                    self.r.fail(Rule::ReplayFlits, || format!("{d:?} the transmitter did not replay within {REPLAY_START_PS} ps of a Nak"));
                }
            }
        }
    }
}
