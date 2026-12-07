// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The IEEE 1588-2019 peer delay mechanism (11.4) over Ethernet: Pdelay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up (13.9, 13.10, 13.11: 54 octets, sent to 01-80-C2-00-00-0E),
//! one-step and two-step responders (11.4.2 b), c): Option A and B) and the requester's meanLinkDelay. `PdelayChecker` judges the messages of one link seen at the two xMIIs
//! (rules ETH-T9 .. T12): frames are given as `(time of the timestamp point at that xMII, the PTP message octets)` with the station that sent or received them.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::mutation::lim;
use crate::ptp::{Header, PDELAY_REQ, PDELAY_RESP, PDELAY_RESP_FOLLOW_UP, PortId, Timestamp, correction_ps, frac_correction};
use crate::rules::{Log, PdelayRule};
use periph::Ps;

pub const MSG_LEN: u16 = 54;

fn header(typ: u8, src: PortId, seq: u16) -> Header {
    let mut h = Header::new(typ, src, seq);
    h.len = MSG_LEN;
    h
}

/// Pdelay_Req: originTimestamp (0 or an estimate) and ten reserved octets.
pub fn pdelay_req(src: PortId, seq: u16, origin: Timestamp) -> Vec<u8> {
    let mut v = header(PDELAY_REQ, src, seq).octets().to_vec();
    v.extend_from_slice(&origin.octets());
    v.extend_from_slice(&[0; 10]);
    v
}

/// Pdelay_Resp: requestReceiptTimestamp and requestingPortIdentity; `two_step` sets twoStepFlag.
pub fn pdelay_resp(src: PortId, seq: u16, recv: Timestamp, req: PortId, two_step: bool, correction: i64) -> Vec<u8> {
    let mut h = header(PDELAY_RESP, src, seq);
    if two_step {
        h.flags[0] |= crate::ptp::FLAG_TWO_STEP;
    }
    h.correction = correction;
    let mut v = h.octets().to_vec();
    v.extend_from_slice(&recv.octets());
    v.extend_from_slice(&req.octets());
    v
}

/// Pdelay_Resp_Follow_Up: responseOriginTimestamp and requestingPortIdentity.
pub fn pdelay_follow_up(src: PortId, seq: u16, origin: Timestamp, req: PortId, correction: i64) -> Vec<u8> {
    let mut h = header(PDELAY_RESP_FOLLOW_UP, src, seq);
    h.correction = correction;
    let mut v = h.octets().to_vec();
    v.extend_from_slice(&origin.octets());
    v.extend_from_slice(&req.octets());
    v
}

/// A parsed peer delay message.
#[derive(Clone, Copy, Debug)]
pub struct Pd {
    pub h: Header,
    pub ts: Timestamp,
    pub port: PortId,
}

/// The turnaround t3 - t2 the response messages tell the requester (11.4.2, 11.4.3): one-step, the correctionField of the Pdelay_Resp less the correctionField of the request
/// (`req_correction`); two-step Option A (requestReceiptTimestamp 0), the correctionFields of the Pdelay_Resp and the Pdelay_Resp_Follow_Up; Option B, the difference of the timestamps
/// with the fractional parts in the correctionFields.
pub fn turnaround(req_correction: i64, resp: &Pd, fu: Option<&Pd>) -> i128 {
    let rq = correction_ps(req_correction);
    match fu {
        None => correction_ps(resp.h.correction) - rq,
        Some(f) if resp.ts == Timestamp::default() => correction_ps(resp.h.correction) + correction_ps(f.h.correction) - rq,
        Some(f) => {
            let rec = resp.ts.to_ps() as i128 - correction_ps(resp.h.correction);
            let org = f.ts.to_ps() as i128 + correction_ps(f.h.correction);
            org - rec - rq
        }
    }
}

pub fn parse(o: &[u8]) -> Option<Pd> {
    let h = Header::parse(o)?;
    if !matches!(h.msg_type, PDELAY_REQ | PDELAY_RESP | PDELAY_RESP_FOLLOW_UP) || o.len() < 54 {
        return None;
    }
    Some(Pd { h, ts: Timestamp::parse(o.get(34..44)?), port: PortId::parse(o.get(44..54)?) })
}

/// Configuration of the checker.
#[derive(Clone, Copy, Debug)]
pub struct PdelayCfg {
    /// the one-way propagation delay between the two xMII planes, when the test knows it (ps)
    pub link_delay: Option<Ps>,
    /// logMinPdelayReqInterval of the requester: Pdelay_Req messages at least 2^n seconds apart (defined here: the interval used by a test, in ps)
    pub min_interval: Ps,
    /// tolerance of the path delay check (ps)
    pub tolerance: Ps,
}

struct Open {
    req: Pd,
    t1: Ps,
    t2: Option<Ps>,
    resp: Option<(Pd, Ps)>,
}

/// Judges the peer delay messages of one link; station 0 is the requester, station 1 the responder.
pub struct PdelayChecker {
    pub log: Log<PdelayRule>,
    cfg: PdelayCfg,
    open: Option<Open>,
    last_req: Option<Ps>,
    resp_tx: Option<(Pd, Ps)>,
    pub completed: u64,
    pub mean_link_delays: Vec<i128>,
}

impl PdelayChecker {
    pub fn new(cfg: PdelayCfg) -> PdelayChecker {
        PdelayChecker { log: Log::default(), cfg, open: None, last_req: None, resp_tx: None, completed: 0, mean_link_delays: Vec::new() }
    }

    /// Station 0 sent a Pdelay_Req at `t` (its xMII).
    pub fn req_sent(&mut self, t: Ps, octets: &[u8]) {
        let Some(m) = parse(octets) else { return };
        if m.h.msg_type != PDELAY_REQ {
            return;
        }
        if let Some(p) = self.last_req {
            let min = lim("T12.interval", self.cfg.min_interval as i64) as u64;
            if t - p < min {
                self.log.report(PdelayRule::Interval, t, format!("Pdelay_Req {} ps after the previous one, at least {min} ps required", t - p));
            }
        }
        self.last_req = Some(t);
        self.open = Some(Open { req: m, t1: t, t2: None, resp: None });
    }

    /// Station 1 received the Pdelay_Req at `t`.
    pub fn req_received(&mut self, t: Ps) {
        if let Some(o) = self.open.as_mut() {
            o.t2 = Some(t);
        }
    }

    /// Station 1 sent a Pdelay_Resp or Pdelay_Resp_Follow_Up at `t`.
    pub fn resp_sent(&mut self, t: Ps, octets: &[u8]) {
        let Some(m) = parse(octets) else { return };
        let Some(o) = self.open.as_mut() else {
            self.log.report(PdelayRule::Sequence, t, "a peer delay response without a Pdelay_Req".into());
            return;
        };
        if m.h.seq != o.req.h.seq || m.port != o.req.h.src {
            self.log.report(PdelayRule::Sequence, t, format!("response sequenceId {} / requestingPortIdentity differ from the request (sequenceId {})", m.h.seq, o.req.h.seq));
        }
        match m.h.msg_type {
            PDELAY_RESP => {
                o.resp = Some((m, t));
                self.resp_tx = Some((m, t));
                if m.h.flags[0] & crate::ptp::FLAG_TWO_STEP == 0 {
                    // one-step: requestReceiptTimestamp 0, the correctionField carries the turnaround
                    let t2 = o.t2.unwrap_or(t);
                    let turn = t as i128 - t2 as i128;
                    let want = correction_ps(o.req.h.correction) + turn;
                    let got = correction_ps(m.h.correction);
                    if m.ts != Timestamp::default() {
                        self.log.report(PdelayRule::ResponseTimestamps, t, "a one-step Pdelay_Resp carries a requestReceiptTimestamp, 0 required".into());
                    } else if (got - want).abs() > self.cfg.tolerance as i128 {
                        self.log.report(PdelayRule::ResponseTimestamps, t, format!("one-step correctionField {got} ps, the turnaround is {turn} ps (+ the request's correction): {want} ps"));
                    }
                } else if m.h.correction != 0 && m.h.correction != frac_correction(0) {
                    // two-step Option A / B: the Pdelay_Resp carries no correction beyond the fractional part of t2 (Option B)
                    if m.ts == Timestamp::default() {
                        self.log.report(PdelayRule::ResponseTimestamps, t, "a two-step Pdelay_Resp (Option A) carries a correctionField, 0 required".into());
                    }
                }
            }
            PDELAY_RESP_FOLLOW_UP => {
                let Some((r, _)) = o.resp else {
                    self.log.report(PdelayRule::Sequence, t, "a Pdelay_Resp_Follow_Up without a Pdelay_Resp".into());
                    return;
                };
                if r.h.flags[0] & crate::ptp::FLAG_TWO_STEP == 0 {
                    self.log.report(PdelayRule::Sequence, t, "a Pdelay_Resp_Follow_Up follows a one-step Pdelay_Resp".into());
                    return;
                }
                let (t2, t3) = (o.t2.unwrap_or(t) as i128, o.resp.map_or(t, |x| x.1) as i128);
                let turn = t3 - t2;
                if r.ts == Timestamp::default() {
                    // Option A: responseOriginTimestamp 0, the turnaround added to the correctionField
                    let want = correction_ps(o.req.h.correction) + turn;
                    let got = correction_ps(m.h.correction);
                    if m.ts != Timestamp::default() || (got - want).abs() > self.cfg.tolerance as i128 {
                        self.log.report(PdelayRule::ResponseTimestamps, t, format!("Option A: responseOriginTimestamp {:?}, correctionField {got} ps, the turnaround is {turn} ps: {want} ps", m.ts));
                    }
                } else {
                    // Option B: both timestamps in the messages (nanosecond part), the fractions in the correction fields
                    let rec = r.ts.to_ps() as i128 - correction_ps(r.h.correction);
                    let org = m.ts.to_ps() as i128 + correction_ps(m.h.correction);
                    if (rec - t2).abs() > self.cfg.tolerance as i128 + 1000 || (org - t3).abs() > self.cfg.tolerance as i128 + 1000 {
                        self.log.report(PdelayRule::ResponseTimestamps, t, format!("Option B: requestReceiptTimestamp {rec} ps (t2 = {t2}), responseOriginTimestamp {org} ps (t3 = {t3})"));
                    }
                }
            }
            _ => {}
        }
    }

    /// Like `response_received`, for a requester that reports the meanLinkDelay it computed (`reported`, ps): ETH-T11 is the agreement of the reported value with
    /// ((t4 - t1) - turnaround) / 2 of the observed t1 and t4 and the turnaround the response messages tell (`turnaround`); the delay of the link itself is not compared (a responder
    /// that lies in its messages is ETH-T10).
    pub fn response_reported(&mut self, t4: Ps, turnaround_ps: i128, reported: i128) {
        let Some(o) = self.open.take() else { return };
        self.completed += 1;
        let mld = ((t4 as i128 - o.t1 as i128) - turnaround_ps) / 2;
        self.mean_link_delays.push(mld);
        let tol = lim("T11.tol", self.cfg.tolerance as i64) as i128;
        if (mld - reported).abs() > tol {
            self.log.report(PdelayRule::PathDelay, t4, format!("the requester reports meanLinkDelay {reported} ps, the messages and timestamps give {mld} ps"));
        }
    }

    /// Station 0 received the response at `t4` (its xMII); `turnaround_ps` is the (t3 - t2) the response messages tell the requester (the sum of the correction fields of the
    /// Pdelay_Resp, and the Pdelay_Resp_Follow_Up if two-step, less the timestamp difference of Option B): the requester computes the mean link delay of 11.4.2 d).
    pub fn response_received(&mut self, t4: Ps, turnaround_ps: i128) {
        let Some(o) = self.open.take() else { return };
        self.completed += 1;
        let mld = ((t4 as i128 - o.t1 as i128) - turnaround_ps) / 2;
        self.mean_link_delays.push(mld);
        if let Some(d) = self.cfg.link_delay {
            if (mld - d as i128).abs() > lim("T11.tol", self.cfg.tolerance as i64) as i128 {
                self.log.report(PdelayRule::PathDelay, t4, format!("meanLinkDelay {mld} ps, the link delay is {d} ps"));
            }
        }
    }
}
