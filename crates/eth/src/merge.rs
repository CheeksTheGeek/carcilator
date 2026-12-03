// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The MAC Merge sublayer (IEEE 802.3-2022 Clause 99): mPackets (Figure 99-4: preamble, SMD, frag_count, mData, mCRC), the SMD and frag_count encodings (Tables 99-1 and
//! 99-2), the mCRC, the 60-octet minimum mData, express traffic interleaved between fragments, and the verify / respond handshake (99.4.3, Figure 99-8). `MergeChecker`
//! judges the mPackets of one direction (rules ETH-V1 .. V5), `VerifyChecker` the handshake of a link (ETH-V6). An mPacket is given as the octets of an XGMII frame from the Start
//! character (taken as 0x55) on, the 0xFB of the Start character being one of the preamble octets: `[Start, 55 x5 (or x6), SMD, (frag_count), mData.., CRC x4]`.
#![allow(clippy::collapsible_if, clippy::needless_range_loop, clippy::type_complexity, clippy::too_many_arguments, clippy::manual_memcpy)]

use crate::crc;
use crate::mutation::lim;
use crate::rules::{Log, MergeRule};
use periph::{MS, Ps, US};

pub const SMD_V: u8 = 0x07;
pub const SMD_R: u8 = 0x19;
pub const SMD_E: u8 = 0xD5;
pub const SMD_S: [u8; 4] = [0xE6, 0x4C, 0x7F, 0xB3];
pub const SMD_C: [u8; 4] = [0x61, 0x52, 0x9E, 0x2A];
pub const FRAG: [u8; 4] = [0xE6, 0x4C, 0x7F, 0xB3];
/// Minimum mData of an mPacket (99.3.5).
pub const MIN_MDATA: usize = 60;
/// Verification attempts (99.4.7.2 verifyLimit).
pub const VERIFY_LIMIT: u32 = 3;

/// The mCRC of the octets sent so far: the FCS of 3.2.9 with the two octets of the lower order coefficients inverted (99.3.6: XOR with 0x0000FFFF).
pub fn mcrc(cum: &[u8]) -> [u8; 4] {
    let mut c = crc::fcs_octets(cum);
    c[2] ^= 0xFF;
    c[3] ^= 0xFF;
    c
}

/// A preemptable frame in progress.
struct Pending {
    fc: usize,
    cum: Vec<u8>,
    next_frag: usize,
}

/// Judges the mPackets of one direction.
pub struct MergeChecker {
    pub log: Log<MergeRule>,
    /// `addFragSize` of the link partner's capabilities TLV (0..3): the earliest preemption is 64 (1 + addFragSize) - 4 octets into the frame
    pub add_frag_size: usize,
    pending: Option<Pending>,
    next_fc: Option<usize>,
    pub express: u64,
    pub preemptable: u64,
    pub continuations: u64,
    pub verifies: u64,
    pub responds: u64,
}

impl Default for MergeChecker {
    fn default() -> Self {
        MergeChecker::new(0)
    }
}

fn pos(t: &[u8; 4], v: u8) -> Option<usize> {
    t.iter().position(|&x| x == v)
}

impl MergeChecker {
    pub fn new(add_frag_size: usize) -> MergeChecker {
        MergeChecker { log: Log::default(), add_frag_size, pending: None, next_fc: None, express: 0, preemptable: 0, continuations: 0, verifies: 0, responds: 0 }
    }

    /// Is a frame still interrupted (a non-final mPacket without its continuation)?
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    /// One mPacket at time `t`.
    pub fn mpacket(&mut self, t: Ps, v: &[u8]) {
        if v.len() < 8 + 4 {
            self.log.report(MergeRule::MinMData, t, format!("an mPacket of {} octets has no room for the preamble, SMD and mCRC", v.len()));
            return;
        }
        let cont = pos(&SMD_C, v[6]).is_some();
        let (smd, frag, pre_end, body0) = if cont { (v[6], Some(v[7]), 6, 8) } else { (v[7], None, 7, 8) };
        if !v[1..pre_end].iter().all(|&b| b == 0x55) {
            self.log.report(MergeRule::Smd, t, format!("preamble octets {:02X?} are not all 0x55 ({} octets before the SMD)", &v[1..pre_end], if cont { 6 } else { 7 }));
        }
        let mdata = &v[body0..v.len() - 4];
        let crc4: [u8; 4] = v[v.len() - 4..].try_into().unwrap();
        match smd {
            SMD_E => {
                self.express += 1;
            }
            SMD_V | SMD_R => {
                if smd == SMD_V {
                    self.verifies += 1;
                } else {
                    self.responds += 1;
                }
                if mdata.len() != MIN_MDATA || mdata.iter().any(|&b| b != 0) {
                    self.log.report(MergeRule::MinMData, t, format!("a verify / respond mPacket carries {} octets of mData, 60 octets of 0x00 required", mdata.len()));
                }
                if crc4 != mcrc(mdata) {
                    self.log.report(MergeRule::Mcrc, t, "the mCRC of a verify / respond mPacket is wrong".into());
                }
            }
            s if pos(&SMD_S, s).is_some() => {
                self.preemptable += 1;
                let fc = pos(&SMD_S, s).unwrap();
                if self.pending.take().is_some() {
                    self.log.report(MergeRule::Interleave, t, "a new preemptable frame starts before the interrupted one was completed".into());
                }
                if let Some(want) = self.next_fc {
                    if want != fc {
                        self.log.report(MergeRule::Smd, t, format!("SMD-S{fc}: the frame count of the next preemptable frame is {want}"));
                    }
                }
                self.next_fc = Some((fc + 1) % 4);
                self.data(t, fc, 0, Vec::new(), mdata, crc4, true);
            }
            s if pos(&SMD_C, s).is_some() => {
                self.continuations += 1;
                let fc = pos(&SMD_C, s).unwrap();
                match self.pending.take() {
                    None => self.log.report(MergeRule::FragCount, t, "a continuation mPacket without an interrupted frame".into()),
                    Some(p) => {
                        if p.fc != fc {
                            self.log.report(MergeRule::Smd, t, format!("SMD-C{fc} continues a frame with frame count {}", p.fc));
                        }
                        let f = frag.unwrap();
                        if f != FRAG[p.next_frag] {
                            self.log.report(MergeRule::FragCount, t, format!("frag_count octet 0x{f:02X}, 0x{:02X} (count {}) required", FRAG[p.next_frag], p.next_frag));
                        }
                        self.data(t, p.fc, (p.next_frag + 1) % 4, p.cum, mdata, crc4, false);
                    }
                }
            }
            other => {
                self.log.report(MergeRule::Smd, t, format!("0x{other:02X} is not an SMD value of Table 99-1"));
            }
        }
    }

    /// The data and CRC of a preemptable mPacket: `cum` are the octets of the frame before this mPacket.
    #[allow(clippy::too_many_arguments)]
    fn data(&mut self, t: Ps, fc: usize, next_frag: usize, mut cum: Vec<u8>, mdata: &[u8], crc4: [u8; 4], first: bool) {
        let _ = first;
        let min = (64 * (1 + self.add_frag_size)).saturating_sub(4).max(lim("V4.min", MIN_MDATA as i64) as usize);
        cum.extend_from_slice(mdata);
        let mut all = cum.clone();
        all.extend_from_slice(&crc4);
        if crc::fcs_ok(&all) {
            // the last mPacket of the frame: the FCS of the whole frame
            if mdata.len() < MIN_MDATA {
                self.log.report(MergeRule::MinMData, t, format!("the final mPacket carries {} octets of mData, at least 60 required", mdata.len()));
            }
        } else if crc4 == mcrc(&cum) {
            if mdata.len() < min {
                self.log.report(MergeRule::MinMData, t, format!("a non-final mPacket carries {} octets of mData, at least {min} required (60, and 64 (1 + addFragSize) - 4 for the earliest preemption)", mdata.len()));
            }
            self.pending = Some(Pending { fc, cum, next_frag });
        } else {
            self.log.report(MergeRule::Mcrc, t, "the last four octets are neither the mCRC of the octets sent nor the FCS of the frame".into());
            // judged as an interrupted frame: the continuation that follows is not a second violation
            self.pending = Some(Pending { fc, cum, next_frag });
        }
    }
}

/// The verify / respond handshake of a link (99.4.3, Figure 99-8).
pub struct VerifyChecker {
    pub log: Log<MergeRule>,
    /// verifyTime in ps (default 10 ms; 1 .. 128 ms)
    pub verify_time: Ps,
    /// the response window of a station that received a verify mPacket (defined here)
    pub respond_window: Ps,
    /// station A's verify attempts without an answer so far, the time of the last one
    attempts: u32,
    last_v: Option<Ps>,
    open_v: Option<Ps>,
    verified: bool,
}

impl VerifyChecker {
    pub fn new(verify_time: Ps) -> VerifyChecker {
        VerifyChecker { log: Log::default(), verify_time, respond_window: 100 * US, attempts: 0, last_v: None, open_v: None, verified: false }
    }

    /// A verify mPacket was sent at `t` (by the station that wants to verify).
    pub fn verify_sent(&mut self, t: Ps) {
        if let Some(prev) = self.last_v {
            let gap = t - prev;
            let lo = self.verify_time as i128 * 8 / 10 + lim("V6.lo", 0) as i128;
            let hi = self.verify_time as i128 * 12 / 10 + lim("V6.hi", 0) as i128;
            if (gap as i128) < lo || (gap as i128) > hi {
                self.log.report(MergeRule::Verify, t, format!("verify mPacket {gap} ps after the previous one, verifyTime is {} ps +- 20 %", self.verify_time));
            }
        }
        self.open_v = Some(t);
        self.attempts += 1;
        self.last_v = Some(t);
        if self.attempts > lim("V6.limit", VERIFY_LIMIT as i64) as u32 && !self.verified {
            self.log.report(MergeRule::Verify, t, format!("verify attempt {} without a response, verifyLimit is {VERIFY_LIMIT}", self.attempts));
        }
    }

    /// A respond mPacket was sent at `t` by the station that received the verify mPacket.
    pub fn respond_sent(&mut self, t: Ps) {
        match self.open_v.take() {
            None => self.log.report(MergeRule::Verify, t, "a respond mPacket without a verify mPacket".into()),
            Some(v) => {
                if t - v > self.respond_window {
                    self.log.report(MergeRule::Verify, t, format!("respond mPacket {} ps after the verify mPacket, the window is {} ps", t - v, self.respond_window));
                }
            }
        }
    }

    /// The response has reached the verifying station: verification succeeded.
    pub fn verified(&mut self) {
        self.verified = true;
        self.attempts = 0;
        self.last_v = None;
    }

    /// End of the run: a verify mPacket still unanswered for longer than the response window is a violation.
    pub fn finish(&mut self, t: Ps) {
        if let Some(v) = self.open_v {
            if t - v > self.respond_window.max(MS / 10) && self.attempts <= VERIFY_LIMIT {
                self.log.report(MergeRule::Verify, t, "a verify mPacket was never answered by a respond mPacket".into());
            }
        }
    }
}
