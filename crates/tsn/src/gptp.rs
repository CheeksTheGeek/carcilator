// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The generalized precision time protocol of IEEE Std 802.1AS-2025 on full-duplex Ethernet links (Clauses 10 and 11, Annex B): message formats (Sync, Follow_Up, Pdelay_Req,
//! Pdelay_Resp, Pdelay_Resp_Follow_Up, Announce), the message transmission interval statistics of 10.7.2 and 11.5.2 in exact integer arithmetic, the peer delay mechanism with
//! meanLinkDelay (Equation 11-5) and neighborRateRatio, the asCapable determination of Figure 11-9 / 11.2.2, and the checker [`GptpChecker`] (rules `TSN-A*`).
//!
//! Times are picoseconds. Timestamps carried in messages are 48-bit seconds plus 32-bit nanoseconds plus the fraction of a nanosecond in the correctionField (ns x 2^16).
//! The message timestamp point of an event message is the beginning of the first symbol following the SFD (11.3.9): at an XGMII `t_first + 8 octets` (`eth::mac::WireFrame::t_ts`).

use crate::mutation::lim;
use crate::rules::{GptpRule, Log};
use eth::frame::{self, Frame};
use eth::ptp::{Header, PortId, Timestamp};
use periph::Ps;

pub const ETHERTYPE: u16 = 0x88F7;
/// Table 11-3: the destination address of every gPTP message.
pub const DA: [u8; 6] = [0x01, 0x80, 0xC2, 0x00, 0x00, 0x0E];
pub const SYNC: u8 = 0x0;
pub const PDELAY_REQ: u8 = 0x2;
pub const PDELAY_RESP: u8 = 0x3;
pub const FOLLOW_UP: u8 = 0x8;
pub const PDELAY_RESP_FU: u8 = 0xA;
pub const ANNOUNCE: u8 = 0xB;
pub const SIGNALING: u8 = 0xC;
/// 10.7.3.1: default syncReceiptTimeout, 10.7.3.2 announceReceiptTimeout.
pub const SYNC_RECEIPT_TIMEOUT: u32 = 3;
pub const ANNOUNCE_RECEIPT_TIMEOUT: u32 = 3;
/// 11.5.3, 11.5.4: default allowedLostResponses and allowedFaults.
pub const ALLOWED_LOST_RESPONSES: u32 = 9;
pub const ALLOWED_FAULTS: u32 = 9;
/// Table 11-1: meanLinkDelayThresh for 100BASE-TX / 1000BASE-T links in ns (the table prints 800 with a footnote mark).
pub const MEAN_LINK_DELAY_THRESH_NS: i64 = 800;
/// B.2.3: the pdelay turnaround time should not exceed 10 ms; B.2.2 the residence time likewise.
pub const TURNAROUND_MAX: Ps = 10_000_000_000;
/// B.2.4: the rate ratio measurement error does not exceed 0.1 ppm (parts per trillion: 100 000).
pub const NRR_ERR_PPT: i128 = 100_000;
/// B.3: end-to-end synchronization within 1 us peak-to-peak over seven hops.
pub const SYNC_ACCURACY_PS: i128 = 1_000_000;

/// The nominal interval 2^log seconds in picoseconds (log in -20 ..= 20).
pub fn interval_ps(log: i8) -> Ps {
    if log >= 0 { 1_000_000_000_000u64 << log } else { 1_000_000_000_000u64 >> (-log) }
}

fn hdr(typ: u8, src: PortId, seq: u16, domain: u8, log: i8, len: u16) -> Header {
    let mut h = Header::new(typ, src, seq);
    h.major_sdo = 1;
    h.len = len;
    h.domain = domain;
    h.log_interval = log;
    h
}

/// The octets (MAC client data) of a gPTP message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Msg {
    pub h: Header,
    pub body: Vec<u8>,
}

impl Msg {
    pub fn octets(&self) -> Vec<u8> {
        let mut v = self.h.octets().to_vec();
        v.extend_from_slice(&self.body);
        v
    }
    pub fn parse(o: &[u8]) -> Option<Msg> {
        let h = Header::parse(o)?;
        // the frame may carry pad octets after the message: messageLength says where it ends (10.6.2.2.5)
        let end = if usize::from(h.len) >= 34 && usize::from(h.len) <= o.len() { usize::from(h.len) } else { o.len() };
        Some(Msg { h, body: o.get(34..end)?.to_vec() })
    }
}

/// Table 11-11: the Follow_Up information TLV (32 octets).
pub fn follow_up_tlv(cum_rate_offset: i32, gm_time_base: u16, phase_change: [u8; 12], freq_change: i32) -> Vec<u8> {
    let mut t = vec![0x00, 0x03, 0x00, 28, 0x00, 0x80, 0xC2, 0x00, 0x00, 0x01];
    t.extend_from_slice(&cum_rate_offset.to_be_bytes());
    t.extend_from_slice(&gm_time_base.to_be_bytes());
    t.extend_from_slice(&phase_change);
    t.extend_from_slice(&freq_change.to_be_bytes());
    t
}

/// A two-step Sync (Table 11-8): header and 10 reserved octets, length 44.
pub fn sync(src: PortId, seq: u16, domain: u8, log: i8) -> Msg {
    let mut h = hdr(SYNC, src, seq, domain, log, 44);
    h.flags[0] |= 0x02;
    Msg { h, body: vec![0; 10] }
}

/// A Follow_Up (Table 11-10): preciseOriginTimestamp and the information TLV, length 76.
pub fn follow_up(src: PortId, seq: u16, domain: u8, log: i8, precise: Timestamp, corr: i64) -> Msg {
    let mut h = hdr(FOLLOW_UP, src, seq, domain, log, 76);
    h.correction = corr;
    let mut b = precise.octets().to_vec();
    b.extend(follow_up_tlv(0, 0, [0; 12], 0));
    Msg { h, body: b }
}

/// A Pdelay_Req: 10 reserved octets and 10 reserved octets, length 54, domainNumber 0.
pub fn pdelay_req(src: PortId, seq: u16, log: i8) -> Msg {
    Msg { h: hdr(PDELAY_REQ, src, seq, 0, log, 54), body: vec![0; 20] }
}

/// A Pdelay_Resp: requestReceiptTimestamp and requestingPortIdentity, length 54; the sub-nanosecond part of t2 is in the correctionField.
pub fn pdelay_resp(src: PortId, seq: u16, recv: Timestamp, req: PortId, corr: i64) -> Msg {
    let mut h = hdr(PDELAY_RESP, src, seq, 0, 0x7F, 54);
    h.flags[0] |= 0x02;
    h.correction = corr;
    let mut b = recv.octets().to_vec();
    b.extend_from_slice(&req.octets());
    Msg { h, body: b }
}

/// A Pdelay_Resp_Follow_Up: responseOriginTimestamp and requestingPortIdentity, length 54.
pub fn pdelay_resp_fu(src: PortId, seq: u16, origin: Timestamp, req: PortId, corr: i64) -> Msg {
    let mut h = hdr(PDELAY_RESP_FU, src, seq, 0, 0x7F, 54);
    h.correction = corr;
    let mut b = origin.octets().to_vec();
    b.extend_from_slice(&req.octets());
    Msg { h, body: b }
}

/// An Ethernet frame (DA .. FCS) carrying `m` from `sa`.
pub fn frame_of(m: &Msg, sa: [u8; 6]) -> Vec<u8> {
    Frame::new(DA, sa, ETHERTYPE, m.octets()).octets()
}

/// A Timestamp and correctionField for a time in ps: (whole ns timestamp, sub-ns remainder as ns x 2^16).
pub fn ts_of(ps: u128) -> (Timestamp, i64) {
    let ns = ps / 1000;
    let rem = ps % 1000;
    (Timestamp { sec: (ns / 1_000_000_000) as u64, ns: (ns % 1_000_000_000) as u32 }, (rem * 65536 / 1000) as i64)
}

/// The time in ps of a Timestamp plus a correctionField (rounded to the nearest ps).
pub fn ps_of(t: Timestamp, corr: i64) -> i128 {
    let sub = (i128::from(corr) * 1000 + 32768) / 65536;
    t.to_ps() as i128 + sub
}

/// Equation (11-5): meanLinkDelay D = (r (t4 - t1) - (t3 - t2)) / 2 in ps, with the neighborRateRatio r = 1 + rate_ppt / 10^12.
pub fn mean_link_delay(rate_ppt: i128, t1: i128, t2: i128, t3: i128, t4: i128) -> i128 {
    let scaled = (t4 - t1) * (1_000_000_000_000 + rate_ppt) / 1_000_000_000_000;
    (scaled - (t3 - t2)) / 2
}

/// The neighborRateRatio estimate of 11.2.19.3.3 NOTE 2 in parts per trillion above 1: the elapsed time of the responder's clock (correctedResponderEventTimestamp, from the
/// Pdelay_Resp_Follow_Up) over the elapsed time of this clock (pdelayRespEventIngressTimestamp) between two exchanges.
pub fn neighbor_rate_ratio_ppt(resp0: i128, ingress0: i128, resp1: i128, ingress1: i128) -> Option<i128> {
    let d_local = ingress1 - ingress0;
    if d_local <= 0 {
        return None;
    }
    Some(((resp1 - resp0) - d_local) * 1_000_000_000_000 / d_local)
}

/// What the checker needs to know about the Port.
#[derive(Clone, Debug)]
pub struct GptpCfg {
    pub log_sync: i8,
    pub log_pdelay: i8,
    pub log_announce: i8,
    pub domain: u8,
    /// the source address of the Port under test
    pub mac: [u8; 6],
    /// the Port transmits Sync / Follow_Up (a time-aware system that is the grandmaster or a time transmitter port)
    pub sends_sync: bool,
    /// one-way propagation delay of the link in ps, for the arrival time of the peer's messages
    pub link_delay: Ps,
    /// meanLinkDelayThresh in ns (Table 11-1)
    pub thresh_ns: i64,
    pub allowed_lost: u32,
    pub allowed_faults: u32,
    /// the ratio of the peer's clock rate, ppt, the checker expects the Port to measure within `NRR_ERR_PPT` (None: not judged)
    pub peer_rate_ppt: Option<i128>,
    /// the mean propagation delay in ps the Port is expected to measure within `delay_tol` (None: not judged)
    pub true_delay: Option<i128>,
    pub delay_tol: i128,
}

impl GptpCfg {
    pub fn new(mac: [u8; 6]) -> GptpCfg {
        GptpCfg { log_sync: -3, log_pdelay: 0, log_announce: 0, domain: 0, mac, sends_sync: false, link_delay: 0, thresh_ns: MEAN_LINK_DELAY_THRESH_NS, allowed_lost: ALLOWED_LOST_RESPONSES, allowed_faults: ALLOWED_FAULTS, peer_rate_ppt: None, true_delay: None, delay_tol: 0 }
    }
}

#[derive(Clone, Debug, Default)]
struct IntervalStat {
    last: Option<Ps>,
    n: u64,
    sum: u128,
    within: u64,
    min: Option<Ps>,
}

impl IntervalStat {
    fn add(&mut self, t: Ps, nominal: Ps) {
        if let Some(l) = self.last {
            let d = t - l;
            self.n += 1;
            self.sum += u128::from(d);
            // within +-30% of the nominal interval: 10 d in [7 nominal, 13 nominal]
            if 10 * u128::from(d) >= (lim("A8.lo", 7) as u128) * u128::from(nominal) && 10 * u128::from(d) <= (lim("A8.hi", 13) as u128) * u128::from(nominal) {
                self.within += 1;
            }
            self.min = Some(self.min.map_or(d, |m| m.min(d)));
        }
        self.last = Some(t);
    }
}

/// The peer delay exchange being measured by the Port under test (the Port is the initiator).
#[derive(Clone, Debug, Default)]
struct Exchange {
    seq: u16,
    t1: Ps,
    resp: Option<(Ps, i128)>,
    resp_src: Option<PortId>,
    responses: u32,
    followups: u32,
    done: bool,
}

/// Judges the gPTP messages a Port transmits and receives (`TSN-A*`).
pub struct GptpChecker {
    pub cfg: GptpCfg,
    pub log: Log<GptpRule>,
    sync: IntervalStat,
    pd: IntervalStat,
    ann: IntervalStat,
    last_sync_seq: Option<u16>,
    last_pd_seq: Option<u16>,
    pending_sync: Option<(u16, Ps)>,
    ex: Option<Exchange>,
    // responder side (the Port answers the peer's requests)
    peer_req: Option<(u16, Ps, PortId)>,
    resp_sent: Option<(u16, bool)>,
    // measurement state
    prev_meas: Option<(i128, i128)>,
    pub nrr_ppt: Option<i128>,
    pub mean_delay: Option<i128>,
    lost: u32,
    faults: u32,
    pub as_capable: bool,
    pub counts: [u64; 6],
    pub exchanges: u64,
}

fn zero_b(m: &Msg, from: usize, to: usize) -> bool {
    m.body.get(from..to).is_some_and(|s| s.iter().all(|&b| b == 0))
}

impl GptpChecker {
    pub fn new(cfg: GptpCfg) -> GptpChecker {
        GptpChecker {
            cfg,
            log: Log::default(),
            sync: IntervalStat::default(),
            pd: IntervalStat::default(),
            ann: IntervalStat::default(),
            last_sync_seq: None,
            last_pd_seq: None,
            pending_sync: None,
            ex: None,
            peer_req: None,
            resp_sent: None,
            prev_meas: None,
            nrr_ppt: None,
            mean_delay: None,
            lost: 0,
            faults: 0,
            as_capable: false,
            counts: [0; 6],
            exchanges: 0,
        }
    }

    fn check_transport(&mut self, t: Ps, body: &[u8], tx: bool) -> Option<Msg> {
        let p = frame::parse(body).ok()?;
        if !p.tags.is_empty() {
            self.log.report(GptpRule::Transport, t, "a gPTP message carries a VLAN tag or priority tag (11.3.3)".into());
        }
        if p.da != DA {
            self.log.report(GptpRule::Transport, t, format!("destination address {:02x?} is not 01-80-C2-00-00-0E", p.da));
        }
        if tx && p.sa != self.cfg.mac {
            self.log.report(GptpRule::Transport, t, format!("source address {:02x?} is not the MAC address of the egress port", p.sa));
        }
        if p.sa[0] & 1 == 1 {
            self.log.report(GptpRule::Transport, t, "the source address is a group address".into());
        }
        if p.ltype != ETHERTYPE {
            return None;
        }
        Msg::parse(&p.data)
    }

    fn check_header(&mut self, t: Ps, m: &Msg) {
        let h = &m.h;
        let bad = h.major_sdo != 1 || h.minor_sdo != 0 || h.version != 2 || h.minor_ver != lim("A1.minor", 1) as u8 || h.control != 0 || h.type_specific != 0;
        if bad {
            self.log.report(GptpRule::Header, t, format!("header: majorSdoId {} minorSdoId {} versionPTP {} minorVersionPTP {} controlField {} messageTypeSpecific {:#x}", h.major_sdo, h.minor_sdo, h.version, h.minor_ver, h.control, h.type_specific));
        }
        let want_len = match h.msg_type {
            SYNC => 44,
            FOLLOW_UP => 76,
            PDELAY_REQ | PDELAY_RESP | PDELAY_RESP_FU => 54,
            _ => h.len,
        };
        if h.len != want_len || usize::from(h.len) != 34 + m.body.len() {
            self.log.report(GptpRule::Length, t, format!("messageLength {} for a message of {} octets, expected {}", h.len, 34 + m.body.len(), want_len));
        }
        // flags, Table 10-9
        let two_step = matches!(h.msg_type, PDELAY_RESP) || h.msg_type == SYNC;
        let want0 = if two_step { 0x02 } else { 0x00 };
        if h.flags[0] != want0 || (h.msg_type != ANNOUNCE && h.flags[1] != 0) {
            self.log.report(GptpRule::Flags, t, format!("flags {:02x}{:02x}: twoStepFlag must be TRUE for a two-step Sync and Pdelay_Resp only, every other bit FALSE", h.flags[0], h.flags[1]));
        }
        if matches!(h.msg_type, PDELAY_REQ | PDELAY_RESP | PDELAY_RESP_FU) && h.domain != 0 || h.domain > 127 {
            self.log.report(GptpRule::Domain, t, format!("domainNumber {} (peer delay messages use 0; a domain is 0 .. 127)", h.domain));
        }
        if h.msg_type == FOLLOW_UP {
            let tlv = m.body.get(10..42).unwrap_or(&[]);
            let ok = tlv.len() == 32 && tlv[0] == 0 && tlv[1] == 3 && tlv[2] == 0 && tlv[3] == 28 && tlv[4..7] == [0x00, 0x80, 0xC2] && tlv[7..10] == [0, 0, 1];
            if !ok {
                self.log.report(GptpRule::FollowUpTlv, t, "the Follow_Up information TLV (tlvType 3, length 28, organizationId 00-80-C2, subtype 1) is missing or malformed".into());
            }
        }
    }

    /// A frame (DA .. FCS) transmitted by the Port under test whose message timestamp point is at `t`.
    pub fn tx(&mut self, t: Ps, body: &[u8]) {
        let Some(m) = self.check_transport(t, body, true) else { return };
        self.check_header(t, &m);
        let h = m.h;
        match h.msg_type {
            SYNC => {
                self.counts[0] += 1;
                if !self.cfg.sends_sync {
                    self.log.report(GptpRule::AsCapable, t, "a Sync is sent by a Port that is not a time transmitter".into());
                }
                if self.cfg.sends_sync && !self.as_capable && self.exchanges >= 2 {
                    self.log.report(GptpRule::AsCapable, t, "a Sync is sent while asCapable is FALSE".into());
                }
                if h.log_interval != self.cfg.log_sync {
                    self.log.report(GptpRule::LogInterval, t, format!("Sync logMessageInterval {} but currentLogSyncInterval is {}", h.log_interval, self.cfg.log_sync));
                }
                if let Some(l) = self.last_sync_seq {
                    if h.seq != l.wrapping_add(1) {
                        self.log.report(GptpRule::Sequence, t, format!("Sync sequenceId {} follows {}", h.seq, l));
                    }
                }
                self.last_sync_seq = Some(h.seq);
                if let Some((s, _)) = self.pending_sync {
                    self.log.report(GptpRule::FollowUpPair, t, format!("Sync {s} was not followed by its Follow_Up before the next Sync"));
                }
                self.pending_sync = Some((h.seq, t));
                self.sync.add(t, interval_ps(self.cfg.log_sync));
            }
            FOLLOW_UP => {
                self.counts[1] += 1;
                if h.log_interval != self.cfg.log_sync {
                    self.log.report(GptpRule::LogInterval, t, format!("Follow_Up logMessageInterval {} but currentLogSyncInterval is {}", h.log_interval, self.cfg.log_sync));
                }
                match self.pending_sync.take() {
                    Some((s, _)) if s == h.seq => {}
                    Some((s, _)) => self.log.report(GptpRule::Sequence, t, format!("Follow_Up sequenceId {} but the Sync it follows has {}", h.seq, s)),
                    None => self.log.report(GptpRule::FollowUpPair, t, format!("Follow_Up {} without a Sync before it", h.seq)),
                }
            }
            ANNOUNCE => {
                self.counts[5] += 1;
                if h.log_interval != self.cfg.log_announce {
                    self.log.report(GptpRule::LogInterval, t, format!("Announce logMessageInterval {} but currentLogAnnounceInterval is {}", h.log_interval, self.cfg.log_announce));
                }
                self.ann.add(t, interval_ps(self.cfg.log_announce));
            }
            PDELAY_REQ => {
                self.counts[2] += 1;
                if h.log_interval != self.cfg.log_pdelay {
                    self.log.report(GptpRule::LogInterval, t, format!("Pdelay_Req logMessageInterval {} but currentLogPdelayReqInterval is {}", h.log_interval, self.cfg.log_pdelay));
                }
                if let Some(l) = self.last_pd_seq {
                    if h.seq != l.wrapping_add(1) {
                        self.log.report(GptpRule::Sequence, t, format!("Pdelay_Req sequenceId {} follows {}", h.seq, l));
                    }
                }
                self.last_pd_seq = Some(h.seq);
                // the previous exchange had no (complete) response: lostResponses (Figure 11-9)
                if let Some(e) = &self.ex {
                    if !e.done {
                        if i64::from(self.lost) <= lim("A16.lost", i64::from(self.cfg.allowed_lost)) {
                            self.lost += 1;
                        } else {
                            self.as_capable = false;
                        }
                    }
                }
                if !zero_b(&m, 0, 20) {
                    self.log.report(GptpRule::Header, t, "the reserved octets of a Pdelay_Req are not zero".into());
                }
                self.pd.add(t, interval_ps(self.cfg.log_pdelay));
                // each interval is at least 2^log (the MDPdelayReq state machine, 11.5.2.2 NOTE 4)
                if let Some(min) = self.pd.min {
                    if (min as i64) < lim("A9.min", interval_ps(self.cfg.log_pdelay) as i64) {
                        self.log.report(GptpRule::PdelayRate, t, format!("an interval between Pdelay_Req messages of {min} ps is shorter than 2^{} s = {} ps", self.cfg.log_pdelay, interval_ps(self.cfg.log_pdelay)));
                        self.pd.min = None;
                    }
                }
                self.ex = Some(Exchange { seq: h.seq, t1: t, ..Default::default() });
            }
            PDELAY_RESP | PDELAY_RESP_FU => {
                self.counts[if h.msg_type == PDELAY_RESP { 3 } else { 4 }] += 1;
                if h.log_interval != 0x7F {
                    self.log.report(GptpRule::LogInterval, t, format!("{} logMessageInterval {} must be 0x7F", if h.msg_type == PDELAY_RESP { "Pdelay_Resp" } else { "Pdelay_Resp_Follow_Up" }, h.log_interval));
                }
                let Some((rseq, rt, rsrc)) = self.peer_req else {
                    self.log.report(GptpRule::PdelayPair, t, "a peer delay response without a request".into());
                    return;
                };
                let req_port = body_port(&m);
                if h.seq != rseq || req_port != Some(rsrc) {
                    self.log.report(GptpRule::PdelayPair, t, format!("response sequenceId {} requestingPortIdentity {:?} for the request {} from {:?}", h.seq, req_port, rseq, rsrc));
                }
                if h.msg_type == PDELAY_RESP {
                    if let Some((s, _)) = self.resp_sent {
                        if s == rseq {
                            self.log.report(GptpRule::PdelayPair, t, format!("a second Pdelay_Resp for the request {rseq}"));
                        }
                    }
                    self.resp_sent = Some((rseq, false));
                    let turn = t.saturating_sub(rt);
                    if turn as i64 > lim("A12.max", TURNAROUND_MAX as i64) {
                        self.log.report(GptpRule::Turnaround, t, format!("the Pdelay_Resp left {turn} ps after the request arrived (B.2.3: at most 10 ms)"));
                    }
                } else {
                    match self.resp_sent {
                        Some((s, false)) if s == rseq => self.resp_sent = Some((s, true)),
                        _ => self.log.report(GptpRule::PdelayPair, t, "a Pdelay_Resp_Follow_Up without its Pdelay_Resp before it".into()),
                    }
                }
            }
            _ => {}
        }
    }

    /// A frame received by the Port under test, arriving (timestamp point) at `t`.
    pub fn rx(&mut self, t: Ps, body: &[u8]) {
        let Some(m) = self.check_transport(t, body, false) else { return };
        let h = m.h;
        match h.msg_type {
            PDELAY_REQ => {
                self.peer_req = Some((h.seq, t, h.src));
            }
            PDELAY_RESP => {
                let Some(e) = self.ex.as_mut() else { return };
                if h.seq != e.seq {
                    return; // the response to an earlier request that arrived late: not part of this exchange
                }
                e.responses += 1;
                let req = body_port(&m);
                let ok_seq = h.seq == e.seq;
                if e.responses > 1 {
                    self.log.report(GptpRule::PdelayPair, t, "more than one Pdelay_Resp for one Pdelay_Req".into());
                }
                if ok_seq && req.is_some() {
                    let t2 = ts_of_body(&m, 0);
                    e.resp = Some((t, ps_of(t2, h.correction)));
                    e.resp_src = Some(h.src);
                }
            }
            PDELAY_RESP_FU => {
                let Some(e) = self.ex.as_mut() else { return };
                e.followups += 1;
                if h.seq != e.seq || e.resp.is_none() || e.done {
                    return;
                }
                let (t4, t2) = e.resp.unwrap();
                let t3 = ps_of(ts_of_body(&m, 0), h.correction);
                e.done = true;
                let t1 = e.t1;
                let ts4 = t4;
                self.finish_exchange(t, t1 as i128, t2, t3, ts4 as i128);
            }
            _ => {}
        }
    }

    /// A completed exchange: t1 (request leaves), t2 and t3 (the peer's clock), t4 (response arrives), all in ps at the timestamp point.
    fn finish_exchange(&mut self, t: Ps, t1: i128, t2: i128, t3: i128, t4: i128) {
        self.exchanges += 1;
        self.lost = 0;
        let mut valid = false;
        if let Some((r0, i0)) = self.prev_meas {
            if let Some(n) = neighbor_rate_ratio_ppt(r0, i0, t3, t4) {
                self.nrr_ppt = Some(n);
                valid = true;
            }
        }
        self.prev_meas = Some((t3, t4));
        let rate = self.nrr_ppt.unwrap_or(0);
        let d = mean_link_delay(rate, t1, t2, t3, t4);
        self.mean_delay = Some(d);
        let ok = d <= i128::from(lim("A16.thresh_ns", self.cfg.thresh_ns)) * 1000 && valid;
        if ok {
            self.as_capable = true;
            self.faults = 0;
        } else if valid {
            if i64::from(self.faults) <= lim("A16.faults", i64::from(self.cfg.allowed_faults)) {
                self.faults += 1;
            } else {
                self.as_capable = false;
                self.faults = 0;
            }
        }
        let _ = t;
    }

    /// The meanLinkDelay (ps) the Port under test reports (`TSN-A14`).
    pub fn obs_mean_link_delay(&mut self, t: Ps, reported_ps: i128) {
        let Some(want) = self.mean_delay else { return };
        let tol = lim("A14.tol", self.cfg.delay_tol as i64) as i128;
        if (reported_ps - want).abs() > tol {
            self.log.report(GptpRule::MeanLinkDelay, t, format!("the Port reports meanLinkDelay {reported_ps} ps, Equation (11-5) over the observed timestamps gives {want} ps"));
        }
        if let Some(td) = self.cfg.true_delay {
            if (reported_ps - td).abs() > tol + 1000 {
                self.log.report(GptpRule::MeanLinkDelay, t, format!("the Port reports meanLinkDelay {reported_ps} ps but the link delay is {td} ps"));
            }
        }
    }

    /// The neighborRateRatio the Port reports as parts per trillion above one (`TSN-A15`): within 0.1 ppm of the ratio of the elapsed times of the two clocks.
    pub fn obs_nrr(&mut self, t: Ps, reported_ppt: i128) {
        let Some(want) = self.nrr_ppt else { return };
        if (reported_ppt - want).abs() > i128::from(lim("A15.ppt", NRR_ERR_PPT as i64)) {
            self.log.report(GptpRule::RateRatio, t, format!("the Port reports neighborRateRatio {reported_ppt} ppt above one, the observed timestamps give {want} ppt (limit 0.1 ppm = 100 000 ppt)"));
        }
        if let Some(p) = self.cfg.peer_rate_ppt {
            if (reported_ppt - p).abs() > i128::from(lim("A15.ppt", NRR_ERR_PPT as i64)) {
                self.log.report(GptpRule::RateRatio, t, format!("the Port reports {reported_ppt} ppt, the peer clock runs {p} ppt fast (limit 100 000 ppt)"));
            }
        }
    }

    /// The Port stopped being a time transmitter port: the next Sync / Announce starts a new interval series (10.7.2.2, 10.7.2.3 apply while the Port is a time transmitter).
    pub fn restart_intervals(&mut self) {
        self.sync.last = None;
        self.ann.last = None;
    }

    /// The synchronized time error of a time receiver in ps against the grandmaster time (`TSN-A17`, B.3).
    pub fn obs_time_error(&mut self, t: Ps, err_ps: i128) {
        if err_ps.abs() > i128::from(lim("A17.err", SYNC_ACCURACY_PS as i64)) {
            self.log.report(GptpRule::TimeError, t, format!("the synchronized time is {err_ps} ps from the grandmaster time, beyond 1 us"));
        }
    }

    /// End of the run: the interval statistics of Sync (`TSN-A8`) and Pdelay_Req (`TSN-A9`).
    pub fn finish(&mut self, t: Ps) {
        let nom = u128::from(interval_ps(self.cfg.log_sync));
        let s = &self.sync;
        if s.n >= 4 {
            let n = u128::from(s.n);
            // mean within +-30% of the nominal: 10 sum in [7 n nom, 13 n nom]; at least 90% of the intervals within +-30%
            let mean_bad = 10 * s.sum < (lim("A8.meanlo", 7) as u128) * n * nom || 10 * s.sum > (lim("A8.mean", 13) as u128) * n * nom;
            let frac_bad = 10 * u128::from(s.within) < (lim("A8.frac", 9) as u128) * n;
            if mean_bad || frac_bad {
                self.log.report(GptpRule::SyncRate, t, format!("{} Sync intervals: mean {} ps for nominal {} ps, {} within 30%", s.n, s.sum / n, nom, s.within));
            }
        }
        let na = u128::from(interval_ps(self.cfg.log_announce));
        let a = &self.ann;
        if a.n >= 4 {
            let n = u128::from(a.n);
            if 10 * a.sum < (lim("A18.meanlo", 7) as u128) * n * na || 10 * a.sum > (lim("A18.mean", 13) as u128) * n * na || 10 * u128::from(a.within) < (lim("A18.frac", 9) as u128) * n {
                self.log.report(GptpRule::AnnounceRate, t, format!("{} Announce intervals: mean {} ps for nominal {} ps, {} within 30%", a.n, a.sum / n, na, a.within));
            }
        }
        if let Some((s, _)) = self.pending_sync {
            self.log.report(GptpRule::FollowUpPair, t, format!("Sync {s} was never followed by its Follow_Up"));
        }
    }
}

fn ts_of_body(m: &Msg, off: usize) -> Timestamp {
    Timestamp::parse(&m.body[off..off + 10])
}

fn body_port(m: &Msg) -> Option<PortId> {
    m.body.get(10..20).map(PortId::parse)
}
