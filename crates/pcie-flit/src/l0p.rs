// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! L0p, the part of it that lives in the Data Link Layer: PCIe 6.0 4.2.6.7 (pp.445-450) and the Link Management DLLP of 3.5
//! (Figure 3-15, Table 4-44). A Port requests a Link width (x1/x2/x4/x8/x16) with an L0p Request DLLP carried in the DLP bytes of a
//! flit; the partner answers with an L0p Request Ack or Nak whose Response Payload reflects the requested width, within 1 us of
//! receiving the flit. Lane electrical-idle entry / exit, EIOSQ, the SKP Ordered Set timing of the actual width change and the byte
//! striping across the active lanes belong to the PHY (`specphy`); this engine reports [`L0pEvent::WidthChange`] at the moment both
//! ends have agreed.
//!
//! Time is in nanoseconds, passed by the caller via [`L0pEngine::advance`].

use std::collections::VecDeque;

use crate::dlp::{Dllp, L0pCmd, l0p_width_code, l0p_width_lanes};

/// Response deadline after receiving a valid flit carrying a request (p.446): 1 us.
pub const RESPONSE_NS: u64 = 1_000;
/// A request without a response after this long must be repeated or abandoned (p.446): 2 us.
pub const REQUEST_TIMEOUT_NS: u64 = 2_000;
/// Minimum spacing after a completed resize before a new request (p.447): 1 us.
pub const RESIZE_SPACING_NS: u64 = 1_000;
/// After the remote's resize, wait this long after sending the Ack before requesting (p.447): 2 us.
pub const AFTER_REMOTE_ACK_NS: u64 = 2_000;

/// What happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum L0pEvent {
    /// Both ends agreed: the link is now `to` lanes wide.
    WidthChange {
        /// Previous width.
        from: u8,
        /// New width.
        to: u8,
    },
    /// Our request was Nak'ed.
    RequestNaked(u8),
    /// No response within 2 us: abandoned.
    RequestAbandoned(u8),
    /// A request that lost the arbitration against the partner's was dropped; we Ack the winner.
    LostArbitration,
    /// A rule was broken by the partner or by the local caller (the text names it).
    Violation(&'static str),
}

/// Refusal of a local request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum L0pRefusal {
    /// A request is already outstanding.
    Pending,
    /// Not a legal width, or wider than the configured width, or equal to the current width.
    BadWidth,
    /// Hardware Autonomous Width Disable is set: no down-size allowed (p.446).
    HwAutonomousWidthDisable,
    /// Too soon after the last resize (p.447).
    Spacing,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    width: u8,
    priority: bool,
    since: u64,
}

/// The L0p request / response engine of one Port.
#[derive(Clone, Debug)]
pub struct L0pEngine {
    /// Configured Link width in lanes.
    pub max_width: u8,
    /// Current width in lanes.
    pub width: u8,
    /// This Port is a Downstream Port (wins a tie, p.446).
    pub downstream: bool,
    /// Hardware Autonomous Width Disable bit of the Link Control register.
    pub hw_autonomous_width_disable: bool,
    /// Nak requests for a lower width than the current one when not high priority (permitted, p.446). Default: always Ack.
    pub nak_downsize: bool,
    now: u64,
    out: VecDeque<Dllp>,
    pending: Option<Pending>,
    owed: Option<(u64, Dllp)>,
    last_resize_done: Option<u64>,
    last_resize_by_remote: bool,
    last_ack_sent: Option<u64>,
    abandoned_last: bool,
    /// Log of events (also returned from the call that caused them).
    pub log: Vec<L0pEvent>,
}

impl L0pEngine {
    /// New engine for a link configured `max_width` lanes wide, currently `width`.
    pub fn new(max_width: u8, width: u8) -> L0pEngine {
        L0pEngine {
            max_width,
            width,
            downstream: false,
            hw_autonomous_width_disable: false,
            nak_downsize: false,
            now: 0,
            out: VecDeque::new(),
            pending: None,
            owed: None,
            last_resize_done: None,
            last_resize_by_remote: false,
            last_ack_sent: None,
            abandoned_last: false,
            log: Vec::new(),
        }
    }

    /// An entry to Recovery results in the Link going to its maximum configured width (p.447).
    pub fn recovery(&mut self) {
        self.width = self.max_width;
        self.pending = None;
        self.owed = None;
        self.out.clear();
    }

    /// Advance time; handle the 2 us request timeout and report a late response.
    pub fn advance(&mut self, now_ns: u64) -> Vec<L0pEvent> {
        self.now = now_ns;
        let mut ev = Vec::new();
        if let Some(p) = self.pending
            && now_ns >= p.since + REQUEST_TIMEOUT_NS
        {
            self.pending = None;
            self.abandoned_last = true;
            ev.push(L0pEvent::RequestAbandoned(p.width));
        }
        if let Some((due, _)) = self.owed
            && now_ns > due
        {
            ev.push(L0pEvent::Violation("L0p response later than 1 us after the request"));
            self.owed = None;
        }
        self.log.extend(ev.iter().cloned());
        ev
    }

    /// Request a new width.
    pub fn request(&mut self, lanes: u8, priority: bool) -> Result<(), L0pRefusal> {
        if self.pending.is_some() {
            return Err(L0pRefusal::Pending);
        }
        if l0p_width_code(lanes).is_none() || lanes > self.max_width || lanes == self.width {
            return Err(L0pRefusal::BadWidth);
        }
        if self.hw_autonomous_width_disable && lanes < self.width {
            return Err(L0pRefusal::HwAutonomousWidthDisable);
        }
        let spaced = match self.last_resize_done {
            None => true,
            Some(t) => {
                (self.now >= t + RESIZE_SPACING_NS && !self.last_resize_by_remote)
                    || self.abandoned_last
                    || (self.last_resize_by_remote && self.last_ack_sent.is_some_and(|a| self.now >= a + AFTER_REMOTE_ACK_NS))
            }
        };
        if !spaced {
            return Err(L0pRefusal::Spacing);
        }
        self.abandoned_last = false;
        self.pending = Some(Pending { width: lanes, priority, since: self.now });
        self.out.push_back(Dllp::L0p { cmd: L0pCmd::Request, priority, resp: 0, width: l0p_width_code(lanes).expect("checked") });
        Ok(())
    }

    /// The next L0p DLLP to put into a flit, if any.
    pub fn poll_tx(&mut self) -> Option<Dllp> {
        let d = self.out.pop_front();
        if let (Some(Dllp::L0p { cmd: L0pCmd::Ack | L0pCmd::Nak, .. }), Some((_, owed))) = (d.as_ref(), self.owed.as_ref())
            && d.as_ref() == Some(owed)
        {
            self.owed = None;
        }
        d
    }

    /// The last width change was the remote Port's request (this Port acked it), not ours.
    pub fn last_resize_by_remote(&self) -> bool {
        self.last_resize_by_remote
    }

    /// True while our own request is outstanding.
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn done(&mut self, from: u8, to: u8, by_remote: bool) -> L0pEvent {
        self.width = to;
        self.last_resize_done = Some(self.now);
        self.last_resize_by_remote = by_remote;
        self.abandoned_last = false;
        let e = L0pEvent::WidthChange { from, to };
        self.log.push(e.clone());
        e
    }

    /// A Link Management DLLP arrived in a valid flit. Reserved encodings are ignored (Table 4-44, p.449).
    pub fn on_dllp(&mut self, d: &Dllp) -> Option<L0pEvent> {
        let Dllp::L0p { cmd, priority, resp, width } = *d else { return None };
        match cmd {
            L0pCmd::Request => {
                let lanes = l0p_width_lanes(width)?;
                let code = width;
                if let Some(p) = self.pending {
                    // simultaneous requests (p.446)
                    let we_win = match (p.priority, priority) {
                        (true, true) => p.width < lanes,
                        (true, false) => true,
                        (false, true) => false,
                        (false, false) => p.width > lanes || (p.width == lanes && self.downstream),
                    };
                    if we_win {
                        return None;
                    }
                    self.pending = None;
                    let ack = Dllp::L0p { cmd: L0pCmd::Ack, priority: false, resp: code, width: 0 };
                    self.owed = Some((self.now + RESPONSE_NS, ack));
                    self.out.push_back(ack);
                    self.last_ack_sent = Some(self.now);
                    let from = self.width;
                    let e = self.done(from, lanes, true);
                    self.log.push(L0pEvent::LostArbitration);
                    return Some(e);
                }
                let nak = lanes > self.max_width || (self.nak_downsize && lanes < self.width && !priority);
                let r = Dllp::L0p { cmd: if nak { L0pCmd::Nak } else { L0pCmd::Ack }, priority: false, resp: code, width: 0 };
                self.owed = Some((self.now + RESPONSE_NS, r));
                self.out.push_back(r);
                self.last_ack_sent = Some(self.now);
                if nak {
                    None
                } else {
                    let from = self.width;
                    Some(self.done(from, lanes, true))
                }
            }
            L0pCmd::Ack | L0pCmd::Nak => {
                l0p_width_lanes(resp)?;
                let p = self.pending?;
                if l0p_width_code(p.width) != Some(resp) {
                    return Some(L0pEvent::Violation("L0p response payload does not match the outstanding request"));
                }
                self.pending = None;
                if cmd == L0pCmd::Ack {
                    let from = self.width;
                    Some(self.done(from, p.width, false))
                } else {
                    let e = L0pEvent::RequestNaked(p.width);
                    self.log.push(e.clone());
                    Some(e)
                }
            }
        }
    }
}
