// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The Alternate Mode rules of the checker (`UPD-A1 .. UPD-A6`, USB PD R3.3 chapter 8 and the ECN "Allow BUSY Response to Enter Mode Command"): the content of the
//! Discover SVIDs and Discover Modes responses, the Enter Mode / Exit Mode responses, the BUSY wait and the SVID-specific commands (the VESA DisplayPort Status Update and
//! Configure commands are such commands; their content is the VESA specification's and not checked). The state is the set of Alternate Modes entered.

use super::{Checker, Frame, limu, norm};
use crate::cc::{MS, Ps};
use crate::msg::{self, Msg, Svdm, svdm};
use crate::rules::Rule;

#[derive(Default)]
pub(crate) struct AltSt {
    /// The Alternate Modes entered: (SVID, object position).
    pub(super) active: Vec<(u16, u8)>,
    /// The Structured VDM requests of the DUT that were answered BUSY and the time before which they must not be repeated.
    pub(super) busy: Vec<(Vec<u8>, Ps)>,
}

impl Checker {
    /// A Structured VDM request of the DUT: it does not repeat a request that was answered BUSY before tVDMBusy is over; Enter Mode names one mode (1 .. 6).
    pub(crate) fn alt_dut_request(&mut self, f: &Frame, m: &Msg, h: &Svdm) {
        let n = norm(&m.payload());
        if let Some(until) = self.pe.alt.busy.iter().find(|(p, until)| *p == n && f.start < *until).map(|x| x.1) {
            self.flag(Rule::AltBusyRepeat, f.start, format!("the request repeated {} ms before tVDMBusy is over", (until - f.start) / MS));
        }
        if h.cmd == svdm::ENTER_MODE && !(1..=6).contains(&h.pos) {
            self.flag(Rule::AltEnterPos, f.start, format!("Enter Mode with object position {}", h.pos));
        }
    }

    /// The DUT answers the request `rq` of the LP with the response `h` (`m`).
    pub(crate) fn alt_dut_response(&mut self, f: &Frame, m: &Msg, h: &Svdm, rq: &Svdm) {
        let objs = &m.objs[1..];
        match rq.cmd {
            svdm::DISCOVER_SVIDS if h.ctype == svdm::ACK => {
                let svids: Vec<u16> = objs.iter().flat_map(|o| [(o >> 16) as u16, *o as u16]).collect();
                let first_zero = svids.iter().position(|&s| s == 0);
                let bad = match first_zero {
                    Some(0) => true,
                    Some(i) => svids[i..].iter().any(|&s| s != 0),
                    // no terminator: the message has to be full (12 SVIDs)
                    None => svids.len() != limu("nSvidsPerMessage", 12) as usize,
                };
                if bad || objs.is_empty() {
                    self.flag(Rule::AltSvidList, f.start, format!("Discover SVIDs ACK with {} VDOs is not a list ending in 0000h or a full list of 12 SVIDs", objs.len()));
                }
            }
            svdm::DISCOVER_MODES if h.ctype == svdm::ACK => {
                if !(1..=6).contains(&objs.len()) {
                    self.flag(Rule::AltModeList, f.start, format!("Discover Modes ACK with {} Mode VDOs", objs.len()));
                }
            }
            svdm::ENTER_MODE => {
                if h.pos != rq.pos {
                    self.flag(Rule::AltEnterPos, f.start, format!("Enter Mode response with object position {} for a request with {}", h.pos, rq.pos));
                }
                if h.ctype == svdm::ACK {
                    self.pe.alt.active.push((rq.svid, rq.pos));
                }
            }
            svdm::EXIT_MODE => {
                let active = self.pe.alt.active.iter().any(|&(s, p)| s == rq.svid && (rq.pos == 7 || p == rq.pos));
                if h.ctype == svdm::BUSY || (h.ctype == svdm::ACK) != active {
                    self.flag(Rule::AltExitResponse, f.start, format!("Exit Mode response {} for a mode that is {}active", h.ctype, if active { "" } else { "not " }));
                }
                if h.ctype == svdm::ACK {
                    self.pe.alt.active.retain(|&(s, p)| !(s == rq.svid && (rq.pos == 7 || p == rq.pos)));
                }
            }
            c if c >= 16 => {
                let active = self.pe.alt.active.iter().any(|&(s, _)| s == rq.svid);
                if (h.ctype == svdm::ACK) != active {
                    self.flag(Rule::AltSvidCommand, f.start, format!("SVID-specific command {c} answered {} while the mode of the SVID is {}active", h.ctype, if active { "" } else { "not " }));
                }
            }
            _ => {}
        }
    }

    /// The LP's response to a Structured VDM request of the DUT was acknowledged.
    pub(crate) fn alt_lp_response(&mut self, idx: usize) {
        let e = self.log[idx].clone();
        let h = msg::svdm_parse(e.msg.objs[0]);
        let Some(q) = self.log[..idx].iter().rev().find(|x| x.side == crate::ev::Side::Dut && x.msg.hdr.is_data() && x.msg.hdr.mtype == msg::dat::VENDOR_DEFINED).cloned() else { return };
        let rq = msg::svdm_parse(q.msg.objs[0]);
        if rq.cmd != h.cmd {
            return;
        }
        match (h.ctype, h.cmd) {
            (svdm::ACK, svdm::ENTER_MODE) => self.pe.alt.active.push((rq.svid, rq.pos)),
            (svdm::ACK, svdm::EXIT_MODE) => self.pe.alt.active.retain(|&(s, p)| !(s == rq.svid && (rq.pos == 7 || p == rq.pos))),
            (svdm::BUSY, _) => self.pe.alt.busy.push((norm(&q.msg.payload()), e.end + limu("tVDMBusy_ms", 50) * MS)),
            _ => {}
        }
    }
}
