// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The simulator-independent parts of the Carcilator monitors (`crates/tsn-carc`): the decoding of the ingress stage's decision side band, the reassembly of preemptable frames from
//! their mPackets with the times the preemption judge needs, and the comparison a design took between two priority vectors. They are here, not in the foreign-module crate, so that the
//! mutation run of `crates/tsn` and the unit tests (`tests/monitor.rs`) cover them.

use crate::bmca::{PriorityVector, SystemId, better};
use crate::preempt::TxFrame;
use crate::psfp::{Decision, Drop};
use crate::sched;
use eth::mac::WireFrame;
use eth::merge::{MergeChecker, SMD_C, SMD_E, SMD_S};
use periph::Ps;
use std::collections::HashMap;

/// The minimal inter-packet gap after an mPacket or an express packet: 12 octets at 10 Gb/s.
pub const GAP: Ps = 12 * 800;

/// The ingress decision a design reports: `dec` 0 = passed, 1 .. 8 = the reason for the discard (oversize, oversize blocked, gate closed, permanent gate closed, octets exceeded,
/// permanent octets, meter red, meter yellow), `ipv` = the IPV (8 and above: the null IPV), `de` = drop eligible.
pub fn decision(dec: u64, ipv: u64, de: bool) -> Decision {
    match dec {
        0 => Decision::Pass { ipv: if ipv >= 8 { None } else { Some(ipv as u8) }, de },
        1 => Decision::Discard(Drop::Oversize),
        2 => Decision::Discard(Drop::OversizeBlocked),
        3 => Decision::Discard(Drop::GateClosed),
        4 => Decision::Discard(Drop::GateClosedPermanent),
        5 => Decision::Discard(Drop::OctetsExceeded),
        6 => Decision::Discard(Drop::OctetsPermanent),
        7 => Decision::Discard(Drop::MeterRed),
        _ => Decision::Discard(Drop::MeterYellow),
    }
}

/// The comparison of the design as observed (own root, received root, the design took the received root as better): between the own root and the received root the outcome it took,
/// for every other pair the order of 10.3.4.
pub fn choice_cmp(ch: Option<(SystemId, SystemId, bool)>, a: &PriorityVector, b: &PriorityVector) -> bool {
    match ch {
        Some((own, rcv, chose)) if a.root == rcv && b.root == own => chose,
        Some((own, rcv, chose)) if a.root == own && b.root == rcv => !chose,
        _ => better(a, b),
    }
}

/// What one mPacket completed.
#[derive(Debug)]
pub enum Pkt {
    /// an express packet (SMD-E): the frame and what the preemption judge needs
    Express { tx: TxFrame, body: Vec<u8> },
    /// the last mPacket of a preemptable frame: the whole frame (DA .. FCS), its fragments and the frame as a single wire frame (for the MAC judge)
    Frame { tx: TxFrame, body: Vec<u8>, wire: WireFrame },
    /// a verify / respond mPacket, or a fragment that does not complete a frame
    Fragment,
    /// a frame that carries no scenario tag
    Bad(String),
}

struct Cur {
    data: Vec<u8>,
    frags: Vec<(Ps, Ps)>,
    line_free0: Ps,
    /// the instant the line was free before each continuation fragment (after the fragment or express packet before it and its gap)
    cont_free: Vec<Ps>,
}

/// Reassembles the frames of one direction from express packets and mPackets, judges the mPackets (`MergeChecker`, rules `ETH-V*`) and keeps the times the preemption judge needs: when
/// the line was free before a frame, and until when express packets (which cannot be interrupted) occupied it.
pub struct Reassembler {
    pub merge: MergeChecker,
    cur: Option<Cur>,
    line_free: Ps,
    express_until: Ps,
    add_frag_size: u64,
    /// the granularity, in octets of mData, at which the Port under test ends a fragment (1: any octet; the reference ends fragments on a column of 8 octets)
    pub cut_align: u64,
    /// the last preemptable mPacket: `(first octet, end, octets of the mPacket after the SMD including the mCRC / FCS, it completed its frame)`
    last_pre: Option<(Ps, Ps, u64, bool)>,
}

impl Reassembler {
    pub fn new(add_frag_size: usize) -> Reassembler {
        Reassembler { merge: MergeChecker::new(add_frag_size), cur: None, line_free: 0, express_until: 0, add_frag_size: add_frag_size as u64, cut_align: 1, last_pre: None }
    }

    /// Until when the preemptable mPacket on the line at `ready` could not be preempted (802.3-2022 99.4.4): the last mPacket ended the frame, and no instant of it at or after `ready`
    /// had both at least 60 + 64 x addFragSize octets of mData sent (from the first octet after the 8 octets of preamble and SMD) and at least 64 x (1 + addFragSize) octets, with the
    /// FCS, left to send. 0 when a preemption point existed or no preemptable mPacket was on the line.
    fn uncut_until(&self, ready: Ps) -> Ps {
        let Some((t0, t1, body, fin)) = self.last_pre else { return 0 };
        if !fin || ready < t0 || ready >= t1 {
            return 0;
        }
        let sent = ((ready - t0) / 800).saturating_sub(8);
        let first = (60 + 64 * self.add_frag_size).max(sent).div_ceil(self.cut_align.max(1)) * self.cut_align.max(1);
        if body < first + 64 * (1 + self.add_frag_size) {
            t1 + GAP
        } else {
            0
        }
    }

    /// A frame is still interrupted.
    pub fn pending(&self) -> bool {
        self.cur.is_some() || self.merge.pending()
    }

    /// One frame as the XGMII checker assembled it (`f.sfd` is the SMD of an mPacket, the frag_count octet of a continuation); `enq_t` gives the time every frame id was queued.
    pub fn mpacket(&mut self, f: &WireFrame, enq_t: &HashMap<u32, Ps>) -> Pkt {
        if f.sfd == SMD_E {
            let avail = enq_t.get(&sched::identify(&f.body).map_or(u32::MAX, |x| x.0)).copied().unwrap_or(0);
            let uncut = self.uncut_until(avail.max(self.express_until));
            let r = match sched::identify(&f.body) {
                Some((id, prio, _)) => Pkt::Express {
                    tx: TxFrame { prio, express: true, fragments: vec![(f.t_first, f.t_end)], available: enq_t.get(&id).copied().unwrap_or(0), line_free: self.line_free, express_busy_until: self.express_until, uncut_until: uncut, cont_free: Vec::new() },
                    body: f.body.clone(),
                },
                None => Pkt::Bad(format!("an express frame of {} octets without the scenario's tag", f.body.len())),
            };
            self.line_free = f.t_end + GAP;
            self.express_until = f.t_end + GAP;
            return r;
        }
        let mut v = f.pre.clone();
        v.push(f.sfd);
        v.extend_from_slice(&f.body);
        self.merge.mpacket(f.t_first, &v);
        self.last_pre = None;
        let is_c = f.pre.get(6).is_some_and(|b| SMD_C.contains(b));
        let is_s = !is_c && SMD_S.contains(&f.sfd);
        if is_s {
            self.cur = Some(Cur { data: Vec::new(), frags: Vec::new(), line_free0: self.line_free, cont_free: Vec::new() });
        }
        let mut done: Option<(Vec<u8>, Vec<(Ps, Ps)>, Ps, Vec<Ps>)> = None;
        if let Some(c) = self.cur.as_mut() {
            if is_c || is_s {
                if !c.frags.is_empty() {
                    c.cont_free.push(self.line_free);
                }
                c.frags.push((f.t_first, f.t_end));
                let n = f.body.len();
                if n >= 4 {
                    c.data.extend_from_slice(&f.body[..n - 4]);
                    let mut all = c.data.clone();
                    all.extend_from_slice(&f.body[n - 4..]);
                    if eth::crc::fcs_ok(&all) {
                        done = Some((all, std::mem::take(&mut c.frags), c.line_free0, std::mem::take(&mut c.cont_free)));
                    }
                }
            }
        }
        self.line_free = f.t_end + GAP;
        self.last_pre = Some((f.t_first, f.t_end, f.body.len() as u64, done.is_some()));
        let Some((all, frags, lf0, cont_free)) = done else { return Pkt::Fragment };
        self.cur = None;
        let wire = WireFrame { t_first: frags[0].0, t_sfd: frags[0].0 + 7 * 800, t_ts: frags[0].0 + 8 * 800, t_end: frags.last().unwrap().1, pre: vec![0x55; 7], sfd: 0xD5, body: all.clone(), err: false };
        match sched::identify(&all) {
            Some((id, prio, _)) => {
                let tx = TxFrame { prio, express: false, fragments: frags, available: enq_t.get(&id).copied().unwrap_or(0), line_free: lf0, express_busy_until: 0, uncut_until: 0, cont_free };
                Pkt::Frame { tx, body: all, wire }
            }
            None => Pkt::Bad(format!("a preemptable frame of {} octets without the scenario's tag", all.len())),
        }
    }
}
