// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The checker of the CXL.io data link layer in 68B Flit mode (CXL-DL1 .. DL10): it parses the framed PCIe stream of each direction (the 64 payload bytes of the CXL.io
//! flits), keeps a reference receiver per direction to know which Ack / Nak the other end owes, and follows the retry buffer of each transmitter.

use crate::flex::Dir;
use crate::iodll::*;
use crate::report::Reporter;
use crate::rules::Rule;
use periph::Ps;
use std::collections::VecDeque;

/// A Nak owed after a bad TLP must be on the wire within this time (defined here; the specification gives the AckNak_LATENCY_TIMER limits per speed).
pub const NAK_WINDOW_PS: Ps = 6_000_000;
/// An Ack for received TLPs must be on the wire within this time (three AckNak latency timers, defined here).
pub const ACK_WINDOW_PS: Ps = 3 * ACK_LATENCY_PS + 2_000_000;
/// After a TLP ended exactly at the end of a CXL.io flit a further CXL.io flit must follow within this time (defined here).
pub const FLIT_END_WINDOW_PS: Ps = 6_000_000;
/// After a Nak the transmitter must start the replay within this time (defined here).
pub const REPLAY_START_PS: Ps = 12_000_000;

#[derive(Default)]
struct Tx {
    stream: Vec<u8>,
    cur: Option<(Stp, Vec<u8>)>,
    next_new: Option<u16>,
    sent: Vec<(u16, Vec<u8>)>,
    replay: Option<VecDeque<(u16, Vec<u8>)>>,
    nak_seen_at: Option<Ps>,
    /// the peer's InitFC2 / TLP has been seen by this end (FC_INIT2 can complete)
    fc2_seen: bool,
    flit_end_t: Option<Ps>,
    flits: u64,
    last_item_tlp: bool,
}

pub struct DllChecker {
    pub r: Reporter,
    tx: [Tx; 2],
    refrx: [Dll; 2],
    nak_due: [Option<Ps>; 2],
    ack_due: [Option<Ps>; 2],
    now: Ps,
}

impl Default for DllChecker {
    fn default() -> Self {
        DllChecker::new()
    }
}

impl DllChecker {
    pub fn new() -> DllChecker {
        let mut a = Dll::new();
        let mut b = Dll::new();
        a.force_active();
        b.force_active();
        DllChecker { r: Reporter::new(), tx: Default::default(), refrx: [a, b], nak_due: [None; 2], ack_due: [None; 2], now: 0 }
    }

    /// A CXL.io flit payload put on the link by the end transmitting in direction `d`.
    pub fn tx(&mut self, d: Dir, p: &[u8; 64], now: Ps) {
        self.now = now;
        self.r.now = now;
        let i = d.idx();
        self.tx[i].flits += 1;
        self.tx[i].flit_end_t = None;
        self.tx[i].stream.extend_from_slice(p);
        let mut at = 0;
        loop {
            let st = &mut self.tx[i];
            if let Some((stp, mut buf)) = st.cur.take() {
                let want = 4 * stp.len as usize - 4;
                let take = (want - buf.len()).min(st.stream.len() - at);
                buf.extend_from_slice(&st.stream[at..at + take]);
                at += take;
                if buf.len() < want {
                    st.cur = Some((stp, buf));
                    break;
                }
                self.tlp(d, stp, &buf);
                self.tx[i].last_item_tlp = true;
                continue;
            }
            if self.tx[i].stream.len() - at < 4 {
                break;
            }
            let w: Vec<u8> = self.tx[i].stream[at..at + 4].to_vec();
            if w == [IDL; 4] {
                at += 4;
                self.tx[i].last_item_tlp = false;
            } else if w[0] == SDP[0] && w[1] == SDP[1] {
                if self.tx[i].stream.len() - at < 8 {
                    break;
                }
                let b: Vec<u8> = self.tx[i].stream[at..at + 8].to_vec();
                at += 8;
                self.dllp(d, &b);
                self.tx[i].last_item_tlp = false;
            } else if w == EDS || w == EDB {
                at += 4;
                self.tx[i].last_item_tlp = false;
            } else if let Some(s) = parse_stp(&w) {
                at += 4;
                let ok = s.crc_ok && s.len >= 2;
                self.r.chk(Rule::DllFraming, ok, || format!("{d:?} STP token: Frame CRC / Parity wrong or TLP Length {} below 2", s.len));
                if !ok {
                    continue;
                }
                self.tx[i].cur = Some((s, Vec::new()));
            } else {
                at += 4;
                self.r.fail(Rule::DllFraming, || format!("{d:?} bytes {w:02X?} at a DW boundary of the CXL.io stream are no framing token"));
            }
        }
        self.tx[i].stream.drain(..at);
        if self.tx[i].cur.is_none() && self.tx[i].stream.is_empty() && self.tx[i].last_item_tlp {
            self.tx[i].flit_end_t = Some(now);
        }
    }

    fn tlp(&mut self, d: Dir, s: Stp, body: &[u8]) {
        let i = d.idx();
        let (tlp, l) = body.split_at(body.len() - 4);
        self.r.chk(Rule::DllLcrc, lcrc(s.seq, tlp) == l, || format!("{d:?} TLP seq {:#05x}: the LCRC is not the CRC of sequence number and TLP", s.seq));
        if tlp.len() >= 4 {
            let hdr_ok = tlp.len() >= nf_hdr_len(tlp[0]) && nf_len(tlp) == tlp.len();
            self.r.chk(Rule::DllFraming, hdr_ok, || format!("{d:?} TLP seq {:#05x}: TLP Length of the STP token ({} DW) does not match the Length field of the header", s.seq, s.len));
        }
        // flow control initialisation: no TLP before the peer's InitFC2 (or TLP) was received
        let fc2 = self.tx[i].fc2_seen;
        self.r.chk(Rule::DllInit, fc2, || format!("{d:?} a TLP is sent before the flow control initialisation completed (no InitFC2 received)"));
        self.tx[d.other().idx()].fc2_seen = true;
        let st = &mut self.tx[i];
        let seq = s.seq;
        if let Some(rep) = st.replay.as_mut() {
            // replay: the oldest unacknowledged TLPs in order, identical
            let mut found = false;
            while let Some((q, t)) = rep.pop_front() {
                if q == seq {
                    let same = t == tlp;
                    self.r.chk(Rule::DllReplay, same, || format!("{d:?} replayed TLP seq {seq:#05x} differs from the original"));
                    found = true;
                    break;
                }
                let still = st.sent.iter().any(|(x, _)| *x == q);
                if still {
                    self.r.fail(Rule::DllReplay, || format!("{d:?} replay skipped the unacknowledged TLP seq {q:#05x} (next sent: {seq:#05x})"));
                    found = true;
                    break;
                }
            }
            if !found {
                self.r.fail(Rule::DllReplay, || format!("{d:?} TLP seq {seq:#05x} sent during a replay is not an unacknowledged TLP"));
            }
            if st.replay.as_ref().is_some_and(|r| r.is_empty()) {
                st.replay = None;
            }
            return;
        }
        if st.sent.iter().any(|(x, _)| *x == seq) {
            // a retransmission starts: it begins with the oldest unacknowledged TLP
            let oldest = st.sent[0].0;
            self.r.chk(Rule::DllReplay, oldest == seq, || format!("{d:?} retransmission starts with seq {seq:#05x}, the oldest unacknowledged TLP is {oldest:#05x}"));
            let mut rest: VecDeque<(u16, Vec<u8>)> = st.sent.iter().filter(|(x, _)| *x != seq).cloned().collect();
            st.nak_seen_at = None;
            if !rest.is_empty() {
                std::mem::swap(&mut rest, st.replay.get_or_insert_with(VecDeque::new));
            }
            return;
        }
        let want = st.next_new.unwrap_or(0);
        let ok = seq == want;
        self.r.chk(Rule::DllSeqNew, ok, || format!("{d:?} new TLP carries sequence number {seq:#05x}, expected {want:#05x}"));
        let st = &mut self.tx[i];
        st.next_new = Some(seq.wrapping_add(1) & 0xFFF);
        st.sent.push((seq, tlp.to_vec()));
    }

    fn dllp(&mut self, d: Dir, b: &[u8]) {
        let i = d.idx();
        let o = d.other().idx();
        let dl = [b[2], b[3], b[4], b[5]];
        let crc_ok = b[6..8] == dllp_crc(&dl);
        self.r.chk(Rule::DllDllp, crc_ok, || format!("{d:?} DLLP {dl:02X?}: CRC-16 wrong"));
        if !crc_ok {
            return;
        }
        let Some(p) = Dllp::parse(&dl) else {
            self.r.fail(Rule::DllDllp, || format!("{d:?} DLLP {dl:02X?}: reserved type or reserved bits set"));
            return;
        };
        match p {
            Dllp::InitFc(two, ..) => {
                if two {
                    self.tx[o].fc2_seen = true;
                }
            }
            Dllp::Ack(s) | Dllp::Nak(s) => {
                // the DLLP acknowledges TLPs the OTHER end sent: the reference receiver of the stream going the other way
                let rr = &self.refrx[o];
                let exp = rr.next_rcv_seq.wrapping_sub(1) & 0xFFF;
                let nak = matches!(p, Dllp::Nak(_));
                let ok = if nak { s == exp } else { (exp.wrapping_sub(s) & 0xFFF) < 2048 && (s.wrapping_sub(rr.acked_thru()) & 0xFFF) < 2048 };
                self.r.chk(Rule::DllAckRange, ok, || format!("{d:?} {} AckNak_Seq_Num {s:#05x}: the last TLP received without error is {exp:#05x}", if nak { "Nak" } else { "Ack" }));
                // the acknowledged TLPs leave the retry buffer of the transmitter of the other direction
                let t = &mut self.tx[o];
                if let Some(pos) = t.sent.iter().position(|(x, _)| *x == s) {
                    t.sent.drain(..=pos);
                }
                if nak {
                    self.nak_due[o] = None;
                    self.ack_due[o] = None;
                    self.refrx[o].nak_sent();
                    if !t.sent.is_empty() {
                        t.nak_seen_at = Some(self.now);
                    }
                } else {
                    self.ack_due[o] = None;
                    self.refrx[o].ack_sent();
                }
                let _ = i;
            }
            Dllp::Other(..) => {}
        }
    }

    /// The flit payload `p` sent by the end transmitting in direction `d` as the receiver at the other end got it (after the channel's corruption).
    pub fn rx(&mut self, d: Dir, p: &[u8; 64], now: Ps) {
        self.now = now;
        self.r.now = now;
        let i = d.idx();
        let before_n = self.refrx[i].n_bad;
        let before_ok = self.refrx[i].n_tlp_rx;
        self.refrx[i].rx_flit(p, now);
        if self.refrx[i].nak_wanted() && self.nak_due[i].is_none() && self.refrx[i].n_bad > before_n {
            self.nak_due[i] = Some(now + NAK_WINDOW_PS);
        }
        if self.refrx[i].n_tlp_rx > before_ok && self.ack_due[i].is_none() {
            self.ack_due[i] = Some(now + ACK_WINDOW_PS);
        }
        // DLLPs received by this end are applied to the reference of the opposite direction only through `dllp` above
        self.refrx[i].tlp_rx.clear();
    }

    pub fn tick(&mut self, now: Ps) {
        self.now = now;
        self.r.now = now;
        for i in 0..2 {
            let d = if i == 0 { Dir::Dn } else { Dir::Up };
            if let Some(t) = self.nak_due[i] {
                if now > t {
                    self.nak_due[i] = None;
                    self.r.fail(Rule::DllNak, || format!("{d:?} stream: a bad TLP was received but no Nak followed within {NAK_WINDOW_PS} ps"));
                }
            }
            if let Some(t) = self.ack_due[i] {
                if now > t {
                    self.ack_due[i] = None;
                    self.r.fail(Rule::DllAck, || format!("{d:?} stream: TLPs were received but no Ack followed within {ACK_WINDOW_PS} ps"));
                }
            }
            if let Some(t) = self.tx[i].flit_end_t {
                if now > t + FLIT_END_WINDOW_PS {
                    self.tx[i].flit_end_t = None;
                    self.r.fail(Rule::DllFlitEnd, || format!("{d:?} a TLP ended exactly at the end of a CXL.io flit and no further CXL.io flit followed"));
                }
            }
            if let Some(t) = self.tx[i].nak_seen_at {
                if now > t + REPLAY_START_PS && self.tx[i].replay.is_none() {
                    self.tx[i].nak_seen_at = None;
                    self.r.fail(Rule::DllReplay, || format!("{d:?} the transmitter did not replay within {REPLAY_START_PS} ps of a Nak"));
                }
            }
        }
    }
}
