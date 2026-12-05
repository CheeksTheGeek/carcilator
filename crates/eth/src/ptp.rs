// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! IEEE 1588-2019 message formats over Ethernet (Annex E: EtherType 0x88F7, multicast 01-1B-19-00-00-00), the timestamp point at the xMII
//! (1588-2019 7.3.4: the beginning of the first symbol after the SFD; IEEE 802.3-2022 Clause 90: TS_TX / TS_RX indications at the SFD) and the checker [`PtpChecker`]
//! (rules `ETH-T*`) for one-step and two-step operation and the delay request-response mechanism (11.3).
//!
//! Scope: Sync, Delay_Req, Follow_Up, Delay_Resp (the messages of the delay request-response mechanism). Peer delay, Announce, Signaling and Management messages are accepted
//! by the header rules and otherwise ignored; TLVs are not generated and a message that carries them (messageLength beyond the fixed length) is reported (ETH-T3, defined here).

use crate::frame::Frame;
use crate::mac::WireFrame;
use crate::mutation::lim;
use crate::rules::{Log, PtpRule};
use periph::Ps;

/// EtherType of PTP over Ethernet (Annex E.2).
pub const ETHERTYPE: u16 = 0x88F7;
/// Multicast address of all PTP messages except peer delay (Table E.1).
pub const DA_PTP: [u8; 6] = [0x01, 0x1B, 0x19, 0x00, 0x00, 0x00];
/// Multicast address of the peer delay mechanism (Table E.1).
pub const DA_PDELAY: [u8; 6] = [0x01, 0x80, 0xC2, 0x00, 0x00, 0x0E];
pub const HEADER_LEN: usize = 34;

/// messageType values (Table 36).
pub const SYNC: u8 = 0x0;
pub const DELAY_REQ: u8 = 0x1;
pub const PDELAY_REQ: u8 = 0x2;
pub const PDELAY_RESP: u8 = 0x3;
pub const FOLLOW_UP: u8 = 0x8;
pub const DELAY_RESP: u8 = 0x9;
pub const PDELAY_RESP_FOLLOW_UP: u8 = 0xA;
pub const ANNOUNCE: u8 = 0xB;
pub const SIGNALING: u8 = 0xC;
pub const MANAGEMENT: u8 = 0xD;

/// A PTP Timestamp (5.3.3): 48-bit seconds, 32-bit nanoseconds below 10^9.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Timestamp {
    pub sec: u64,
    pub ns: u32,
}

impl Timestamp {
    pub fn from_ps(ps: Ps) -> Timestamp {
        Timestamp { sec: ps / 1_000_000_000_000, ns: (ps % 1_000_000_000_000 / 1000) as u32 }
    }
    /// Whole nanoseconds only (the sub-nanosecond part goes into the correctionField).
    pub fn to_ps(self) -> u128 {
        u128::from(self.sec) * 1_000_000_000_000 + u128::from(self.ns) * 1000
    }
    pub fn octets(&self) -> [u8; 10] {
        let mut o = [0u8; 10];
        o[..6].copy_from_slice(&self.sec.to_be_bytes()[2..]);
        o[6..].copy_from_slice(&self.ns.to_be_bytes());
        o
    }
    pub fn parse(o: &[u8]) -> Timestamp {
        let mut s = [0u8; 8];
        s[2..].copy_from_slice(&o[..6]);
        Timestamp { sec: u64::from_be_bytes(s), ns: u32::from_be_bytes([o[6], o[7], o[8], o[9]]) }
    }
}

/// The sub-nanosecond part of a time in ps as a correctionField value (nanoseconds x 2^16, 13.3.2.9).
pub fn frac_correction(ps: Ps) -> i64 {
    ((ps % 1000) * 65536 / 1000) as i64
}

/// A correctionField value in ps (rounded to the nearest).
pub fn correction_ps(c: i64) -> i128 {
    let n = i128::from(c) * 1000;
    if n >= 0 { (n + 32768) / 65536 } else { -((-n + 32768) / 65536) }
}

/// sourcePortIdentity / requestingPortIdentity (7.5.2): clockIdentity (8 octets) and portNumber.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PortId {
    pub clock: [u8; 8],
    pub port: u16,
}

impl PortId {
    pub fn octets(&self) -> [u8; 10] {
        let mut o = [0u8; 10];
        o[..8].copy_from_slice(&self.clock);
        o[8..].copy_from_slice(&self.port.to_be_bytes());
        o
    }
    pub fn parse(o: &[u8]) -> PortId {
        let mut c = [0u8; 8];
        c.copy_from_slice(&o[..8]);
        PortId { clock: c, port: u16::from_be_bytes([o[8], o[9]]) }
    }
}

/// The common header of Table 35.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub major_sdo: u8,
    pub msg_type: u8,
    pub minor_ver: u8,
    pub version: u8,
    pub len: u16,
    pub domain: u8,
    pub minor_sdo: u8,
    pub flags: [u8; 2],
    pub correction: i64,
    pub type_specific: u32,
    pub src: PortId,
    pub seq: u16,
    pub control: u8,
    pub log_interval: i8,
}

pub const FLAG_TWO_STEP: u8 = 0x02;

impl Header {
    pub fn new(msg_type: u8, src: PortId, seq: u16) -> Header {
        Header {
            major_sdo: 0,
            msg_type,
            minor_ver: 1,
            version: 2,
            len: match msg_type {
                DELAY_RESP => 54,
                _ => 44,
            },
            domain: 0,
            minor_sdo: 0,
            flags: [0, 0],
            correction: 0,
            type_specific: 0,
            src,
            seq,
            control: 0,
            log_interval: if matches!(msg_type, DELAY_REQ | PDELAY_RESP | PDELAY_RESP_FOLLOW_UP) { 0x7F } else { 0 },
        }
    }

    pub fn octets(&self) -> [u8; HEADER_LEN] {
        let mut o = [0u8; HEADER_LEN];
        o[0] = self.major_sdo << 4 | self.msg_type & 0xF;
        o[1] = self.minor_ver << 4 | self.version & 0xF;
        o[2..4].copy_from_slice(&self.len.to_be_bytes());
        o[4] = self.domain;
        o[5] = self.minor_sdo;
        o[6..8].copy_from_slice(&self.flags);
        o[8..16].copy_from_slice(&self.correction.to_be_bytes());
        o[16..20].copy_from_slice(&self.type_specific.to_be_bytes());
        o[20..30].copy_from_slice(&self.src.octets());
        o[30..32].copy_from_slice(&self.seq.to_be_bytes());
        o[32] = self.control;
        o[33] = self.log_interval as u8;
        o
    }

    pub fn parse(o: &[u8]) -> Option<Header> {
        if o.len() < HEADER_LEN {
            return None;
        }
        Some(Header {
            major_sdo: o[0] >> 4,
            msg_type: o[0] & 0xF,
            minor_ver: o[1] >> 4,
            version: o[1] & 0xF,
            len: u16::from_be_bytes([o[2], o[3]]),
            domain: o[4],
            minor_sdo: o[5],
            flags: [o[6], o[7]],
            correction: i64::from_be_bytes(o[8..16].try_into().ok()?),
            type_specific: u32::from_be_bytes(o[16..20].try_into().ok()?),
            src: PortId::parse(&o[20..30]),
            seq: u16::from_be_bytes([o[30], o[31]]),
            control: o[32],
            log_interval: o[33] as i8,
        })
    }
}

/// A PTP message of the delay request-response mechanism.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Body {
    /// Sync and Delay_Req: originTimestamp (Table 44).
    Origin(Timestamp),
    /// Follow_Up: preciseOriginTimestamp (Table 45).
    Precise(Timestamp),
    /// Delay_Resp: receiveTimestamp and requestingPortIdentity (Table 46).
    Resp(Timestamp, PortId),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Msg {
    pub h: Header,
    pub body: Body,
}

impl Msg {
    pub fn sync(src: PortId, seq: u16, one_step_ts: Option<Timestamp>) -> Msg {
        let mut h = Header::new(SYNC, src, seq);
        if one_step_ts.is_none() {
            h.flags[0] |= FLAG_TWO_STEP;
        }
        Msg { h, body: Body::Origin(one_step_ts.unwrap_or_default()) }
    }
    pub fn delay_req(src: PortId, seq: u16) -> Msg {
        Msg { h: Header::new(DELAY_REQ, src, seq), body: Body::Origin(Timestamp::default()) }
    }
    pub fn follow_up(src: PortId, seq: u16, precise: Timestamp) -> Msg {
        let mut h = Header::new(FOLLOW_UP, src, seq);
        h.control = 0;
        Msg { h, body: Body::Precise(precise) }
    }
    pub fn delay_resp(src: PortId, seq: u16, recv: Timestamp, req: PortId) -> Msg {
        Msg { h: Header::new(DELAY_RESP, src, seq), body: Body::Resp(recv, req) }
    }

    /// The PTP message octets (the MAC client data).
    pub fn octets(&self) -> Vec<u8> {
        let mut v = self.h.octets().to_vec();
        match self.body {
            Body::Origin(t) | Body::Precise(t) => v.extend_from_slice(&t.octets()),
            Body::Resp(t, p) => {
                v.extend_from_slice(&t.octets());
                v.extend_from_slice(&p.octets());
            }
        }
        v
    }

    pub fn parse(o: &[u8]) -> Option<Msg> {
        let h = Header::parse(o)?;
        let body = match h.msg_type {
            SYNC | DELAY_REQ => Body::Origin(Timestamp::parse(o.get(34..44)?)),
            FOLLOW_UP => Body::Precise(Timestamp::parse(o.get(34..44)?)),
            DELAY_RESP => Body::Resp(Timestamp::parse(o.get(34..44)?), PortId::parse(o.get(44..54)?)),
            _ => return None,
        };
        Some(Msg { h, body })
    }

    /// The Ethernet frame carrying the message (Annex E.2 / E.3).
    pub fn frame(&self, sa: [u8; 6]) -> Frame {
        Frame::new(DA_PTP, sa, ETHERTYPE, self.octets())
    }
}

/// The message timestamp point at an xMII (1588-2019 7.3.4.1: the beginning of the first symbol after the SFD) plus the constant offset between the observation plane and
/// the reference plane (`ref_offset_ps`, 7.3.4.2).
pub fn timestamp_point(f: &WireFrame, ref_offset_ps: i64) -> Ps {
    (f.t_ts as i64 + ref_offset_ps) as Ps
}

/// The TS_TX / TS_RX indications of a gRS (802.3-2022 90.5.1, 90.5.2): one per frame whose SFD is the valid SFD 10101011 (0xD5), at the time of the SFD.
pub fn ts_indications(frames: &[WireFrame]) -> Vec<Ps> {
    frames.iter().filter(|f| f.sfd == crate::frame::SFD).map(|f| f.t_sfd).collect()
}

/// The offset and mean path delay of a delay request-response exchange (11.2, 11.3): `(t2 - t1)`, `(t4 - t3)` in ps with the corrections of the Sync / Follow_Up and
/// Delay_Resp messages subtracted: meanPathDelay = ((t2 - t1 - c1) + (t4 - t3 - c2)) / 2, offsetFromMaster = (t2 - t1 - c1) - meanPathDelay.
pub fn offset_and_delay(t1: i128, t2: i128, t3: i128, t4: i128, c1: i128, c2: i128) -> (i128, i128) {
    let ms = t2 - t1 - c1;
    let sm = t4 - t3 - c2;
    let mpd = (ms + sm) / 2;
    (ms - mpd, mpd)
}

#[derive(Clone, Debug)]
pub struct PtpCfg {
    /// Largest difference between a timestamp carried in a message and the time the frame passed the timestamp point, in ps (defined here: 1 ps, the rounding of a
    /// sub-nanosecond time into the correctionField, whose unit is 2^-16 ns).
    pub tol_ps: u64,
    /// Longest wait for a Follow_Up after its two-step Sync (defined here: the specification names none), in ps.
    pub follow_up_window_ps: u64,
    /// Longest wait for a Delay_Resp (defined here), in ps.
    pub resp_window_ps: u64,
    /// Delay of the path between the observation planes of the two directions: a frame sent at time t passes the receiver's timestamp point at t + delay.
    pub delay_ps: u64,
}

impl Default for PtpCfg {
    fn default() -> Self {
        PtpCfg { tol_ps: 1, follow_up_window_ps: 1_000_000_000, resp_window_ps: 1_000_000_000, delay_ps: 0 }
    }
}

struct SyncRec {
    seq: u16,
    src: PortId,
    t: Ps,
    followed: bool,
}

struct ReqRec {
    seq: u16,
    src: PortId,
    t_rx: Ps,
    answered: bool,
    t_seen: Ps,
}

/// The PTP message checker: feed it every frame with the EtherType 0x88F7 of both directions in time order.
pub struct PtpChecker {
    pub cfg: PtpCfg,
    pub log: Log<PtpRule>,
    syncs: Vec<SyncRec>,
    reqs: Vec<ReqRec>,
    /// Sync, two-step Sync, Follow_Up, Delay_Req, Delay_Resp seen.
    pub counts: [u64; 5],
}

impl PtpChecker {
    pub fn new(cfg: PtpCfg) -> PtpChecker {
        PtpChecker { cfg, log: Log::default(), syncs: Vec::new(), reqs: Vec::new(), counts: [0; 5] }
    }

    fn ts_off(&self, a_ps: i128, b_ps: i128) -> bool {
        (a_ps - b_ps).unsigned_abs() > u128::from(lim("T6.tol_ps", self.cfg.tol_ps as i64) as u64)
    }

    /// One frame (any EtherType is accepted; only 0x88F7 frames are judged).
    pub fn frame(&mut self, w: &WireFrame) {
        let Ok(p) = crate::frame::parse(&w.body) else { return };
        if p.ltype != ETHERTYPE || w.err {
            return;
        }
        let t = w.t_first;
        let Some(h) = Header::parse(&p.data) else {
            self.log.report(PtpRule::Length, t, format!("PTP frame with only {} client data octets", p.data.len()));
            return;
        };
        let want_da = if matches!(h.msg_type, PDELAY_REQ | PDELAY_RESP | PDELAY_RESP_FOLLOW_UP) { DA_PDELAY } else { DA_PTP };
        if p.da != want_da {
            self.log.report(PtpRule::Transport, t, format!("PTP message type {:x} sent to {:02x?}, expected {want_da:02x?}", h.msg_type, p.da));
        }
        if h.version != 2 || h.minor_ver > 1 {
            self.log.report(PtpRule::Version, t, format!("versionPTP {} minorVersionPTP {}", h.version, h.minor_ver));
        }
        let fixed = match h.msg_type {
            SYNC | DELAY_REQ | FOLLOW_UP => Some(44u16),
            DELAY_RESP | PDELAY_REQ | PDELAY_RESP | PDELAY_RESP_FOLLOW_UP => Some(54),
            _ => None,
        };
        if let Some(f) = fixed
            && (h.len != lim("T3.len", i64::from(f)) as u16 || usize::from(h.len) > p.data.len())
        {
            self.log.report(PtpRule::Length, t, format!("messageLength {} for message type {:x} (fixed length {f}, {} client data octets)", h.len, h.msg_type, p.data.len()));
        }
        // flagField (Table 37): twoStepFlag only in Sync / Pdelay_Resp, the Announce flags only in Announce, reserved bits zero; controlField 0 (13.3.2.13); Delay_Req, Pdelay_Resp and Pdelay_Resp_Follow_Up interval 0x7F (Table 42)
        let two_step_ok = matches!(h.msg_type, SYNC | PDELAY_RESP);
        let reserved0 = 0b1001_1000u8; // octet 0 bits 3, 4 and 7
        let announce_only = h.msg_type != ANNOUNCE && h.flags[1] != 0;
        if (h.flags[0] & FLAG_TWO_STEP != 0 && !two_step_ok) || h.flags[0] & reserved0 != 0 || announce_only || h.control != 0 || h.type_specific != 0 || (matches!(h.msg_type, DELAY_REQ | PDELAY_RESP | PDELAY_RESP_FOLLOW_UP) && h.log_interval != 0x7F) {
            self.log.report(PtpRule::Fields, t, format!("header fields: flagField {:02x?}, controlField {}, messageTypeSpecific {:x}, logMessageInterval {}", h.flags, h.control, h.type_specific, h.log_interval));
        }
        let Some(m) = Msg::parse(&p.data) else { return };
        let stamps: Vec<Timestamp> = match m.body {
            Body::Origin(x) | Body::Precise(x) => vec![x],
            Body::Resp(x, _) => vec![x],
        };
        if stamps.iter().any(|x| x.ns >= 1_000_000_000) {
            self.log.report(PtpRule::TimestampRange, t, format!("nanosecondsField {} is not below 10^9", stamps[0].ns));
        }
        let tp = i128::from(timestamp_point(w, 0));
        match (m.h.msg_type, m.body) {
            (SYNC, Body::Origin(o)) => {
                self.counts[0] += 1;
                let two = m.h.flags[0] & FLAG_TWO_STEP != 0;
                if !two {
                    let v = o.to_ps() as i128 + correction_ps(m.h.correction);
                    if self.ts_off(v, tp) {
                        self.log.report(PtpRule::OriginTimestamp, t, format!("one-step Sync carries {v} ps, the frame passed the timestamp point at {tp} ps"));
                    }
                }
                self.syncs.push(SyncRec { seq: m.h.seq, src: m.h.src, t: if two { w.t_ts } else { 0 }, followed: !two });
                if two {
                    self.counts[1] += 1;
                }
            }
            (FOLLOW_UP, Body::Precise(o)) => {
                self.counts[2] += 1;
                let i = self.syncs.iter().rposition(|s| s.seq == m.h.seq && s.src == m.h.src);
                match i.map(|i| &mut self.syncs[i]) {
                    Some(s) if !s.followed => {
                        s.followed = true;
                        let (st, v) = (i128::from(s.t), o.to_ps() as i128 + correction_ps(m.h.correction));
                        if w.t_ts.saturating_sub(s.t) > self.cfg.follow_up_window_ps {
                            self.log.report(PtpRule::TwoStep, t, format!("Follow_Up {} ps after its Sync, the window is {} ps", w.t_ts - s.t, self.cfg.follow_up_window_ps));
                        }
                        if self.ts_off(v, st) {
                            self.log.report(PtpRule::TwoStep, t, format!("Follow_Up carries {v} ps, its Sync passed the timestamp point at {st} ps"));
                        }
                    }
                    _ => self.log.report(PtpRule::TwoStep, t, format!("Follow_Up {} without a two-step Sync of that sequenceId", m.h.seq)),
                }
            }
            (DELAY_REQ, _) => {
                self.counts[3] += 1;
                self.reqs.push(ReqRec { seq: m.h.seq, src: m.h.src, t_rx: w.t_ts + self.cfg.delay_ps, answered: false, t_seen: w.t_ts });
            }
            (DELAY_RESP, Body::Resp(rx, req)) => {
                self.counts[4] += 1;
                match self.reqs.iter().rposition(|r| r.src == req && r.seq == m.h.seq && !r.answered) {
                    Some(i) => {
                        let r = &mut self.reqs[i];
                        r.answered = true;
                        let (want, got) = (i128::from(r.t_rx), rx.to_ps() as i128 + correction_ps(m.h.correction));
                        if w.t_ts.saturating_sub(r.t_seen) > self.cfg.resp_window_ps {
                            self.log.report(PtpRule::DelayResp, t, format!("Delay_Resp {} ps after the Delay_Req, the window is {} ps", w.t_ts - r.t_seen, self.cfg.resp_window_ps));
                        }
                        if self.ts_off(got, want) {
                            self.log.report(PtpRule::DelayResp, t, format!("Delay_Resp receiveTimestamp {got} ps, the Delay_Req passed the timestamp point at {want} ps"));
                        }
                    }
                    None => self.log.report(PtpRule::DelayResp, t, format!("Delay_Resp {} for {:02x?} without an open Delay_Req", m.h.seq, req)),
                }
            }
            _ => {}
        }
    }

    /// End of the stream: a two-step Sync without its Follow_Up is a violation.
    pub fn finish(&mut self, t: Ps) {
        let pending: Vec<u16> = self.syncs.iter().filter(|s| !s.followed).map(|s| s.seq).collect();
        for seq in pending {
            self.log.report(PtpRule::TwoStep, t, format!("two-step Sync {seq} was never followed by a Follow_Up"));
        }
        self.syncs.retain(|s| s.followed);
    }
}
