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
}

/// Reassembles the frames of one direction from express packets and mPackets, judges the mPackets (`MergeChecker`, rules `ETH-V*`) and keeps the times the preemption judge needs: when
/// the line was free before a frame, and until when express packets (which cannot be interrupted) occupied it.
pub struct Reassembler {
    pub merge: MergeChecker,
    cur: Option<Cur>,
    line_free: Ps,
    express_until: Ps,
}

impl Reassembler {
    pub fn new(add_frag_size: usize) -> Reassembler {
        Reassembler { merge: MergeChecker::new(add_frag_size), cur: None, line_free: 0, express_until: 0 }
    }

    /// A frame is still interrupted.
    pub fn pending(&self) -> bool {
        self.cur.is_some() || self.merge.pending()
    }

    /// One frame as the XGMII checker assembled it (`f.sfd` is the SMD of an mPacket, the frag_count octet of a continuation); `enq_t` gives the time every frame id was queued.
    pub fn mpacket(&mut self, f: &WireFrame, enq_t: &HashMap<u32, Ps>) -> Pkt {
        if f.sfd == SMD_E {
            let r = match sched::identify(&f.body) {
                Some((id, prio, _)) => Pkt::Express {
                    tx: TxFrame { prio, express: true, fragments: vec![(f.t_first, f.t_end)], available: enq_t.get(&id).copied().unwrap_or(0), line_free: self.line_free, express_busy_until: self.express_until },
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
        let is_c = f.pre.get(6).is_some_and(|b| SMD_C.contains(b));
        let is_s = !is_c && SMD_S.contains(&f.sfd);
        if is_s {
            self.cur = Some(Cur { data: Vec::new(), frags: Vec::new(), line_free0: self.line_free });
        }
        let mut done: Option<(Vec<u8>, Vec<(Ps, Ps)>, Ps)> = None;
        if let Some(c) = self.cur.as_mut() {
            if is_c || is_s {
                c.frags.push((f.t_first, f.t_end));
                let n = f.body.len();
                if n >= 4 {
                    c.data.extend_from_slice(&f.body[..n - 4]);
                    let mut all = c.data.clone();
                    all.extend_from_slice(&f.body[n - 4..]);
                    if eth::crc::fcs_ok(&all) {
                        done = Some((all, std::mem::take(&mut c.frags), c.line_free0));
                    }
                }
            }
        }
        self.line_free = f.t_end + GAP;
        let Some((all, frags, lf0)) = done else { return Pkt::Fragment };
        self.cur = None;
        let wire = WireFrame { t_first: frags[0].0, t_sfd: frags[0].0 + 7 * 800, t_ts: frags[0].0 + 8 * 800, t_end: frags.last().unwrap().1, pre: vec![0x55; 7], sfd: 0xD5, body: all.clone(), err: false };
        match sched::identify(&all) {
            Some((id, prio, _)) => {
                let tx = TxFrame { prio, express: false, fragments: frags, available: enq_t.get(&id).copied().unwrap_or(0), line_free: lf0, express_busy_until: 0 };
                Pkt::Frame { tx, body: all, wire }
            }
            None => Pkt::Bad(format!("a preemptable frame of {} octets without the scenario's tag", all.len())),
        }
    }
}
