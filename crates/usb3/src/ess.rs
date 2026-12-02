// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! eSS.Disabled (USB 3.2 7.5.1): the exit table of a downstream port, a hub's upstream port and a peripheral's upstream port, by revision (ECN UFP Exit Condition Clarification), the
//! peripheral's `tDisabledCount`, and `EssChecker`, the rule `U3-P16` over the events a port is given (VBUS, a USB 2.0 bus reset, "directed" by the system or by a PD Data Reset) and
//! the moment it is seen to start Rx.Detect. The events are not signals of the PIPE interface or of the line; the models take them as inputs (`Mac::ess_event`), the checker as a log.

use crate::rev::{Ecn, Rev};
use crate::rules::Rule;
use periph::Violation;

/// The kind of port (7.5.1.1, 7.5.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A downstream port (host or hub).
    Dfp,
    /// The upstream port of a hub.
    HubUfp,
    /// The upstream port of a peripheral device (eSS.Disabled.Default / eSS.Disabled.Error).
    PeriphUfp,
}

/// What a port in eSS.Disabled is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    VbusValid,
    VbusInvalid,
    Usb2BusReset,
    /// "When directed": by the system, or a PD Data Reset (ECN UFP Exit Condition Clarification).
    Directed,
    /// A successful port configuration exchange (resets `tDisabledCount`).
    ConfigDone,
}

/// Does `ev` take a port of `kind` out of eSS.Disabled for Rx.Detect? `count` is the peripheral's tDisabledCount.
pub fn exits(kind: Kind, rev: Rev, ev: Ev, count: u8) -> bool {
    match (kind, ev) {
        (Kind::Dfp, Ev::Directed) => true,
        (Kind::HubUfp, Ev::VbusValid) => true,
        // R1.0 7.5.1.1.2: "only when VBUS transitions to valid or a USB 2.0 bus reset is detected" (incorrect for a hub, the ECN says); R1.1: "or when directed"
        (Kind::HubUfp, Ev::Usb2BusReset) => !rev.has(Ecn::UfpExit),
        (Kind::HubUfp, Ev::Directed) => rev.has(Ecn::UfpExit),
        (Kind::PeriphUfp, Ev::VbusValid) => true,
        (Kind::PeriphUfp, Ev::Usb2BusReset) => count < 3,
        (Kind::PeriphUfp, Ev::Directed) => rev.has(Ecn::UfpExit),
        _ => false,
    }
}

/// The outcome of an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Stay,
    RxDetect,
}

/// The state of a port in eSS.Disabled.
#[derive(Clone, Copy, Debug)]
pub struct Disabled {
    pub kind: Kind,
    pub rev: Rev,
    /// tDisabledCount (peripheral): incremented on entry to eSS.Disabled.Default, reset by invalid VBUS or a successful port configuration (7.5.1.2.2).
    pub count: u8,
}

impl Disabled {
    /// Enter eSS.Disabled; `count` is the peripheral's tDisabledCount before the entry.
    pub fn enter(kind: Kind, rev: Rev, count: u8) -> Disabled {
        Disabled { kind, rev, count: if kind == Kind::PeriphUfp { count.saturating_add(1) } else { 0 } }
    }
    /// eSS.Disabled.Error: the peripheral has been disabled three times without a configuration (7.5.1.2.3: it transitions to eSS.Disabled.Error if tDisabledCount is 3).
    pub fn error(&self) -> bool {
        self.kind == Kind::PeriphUfp && self.count >= 3
    }
    pub fn event(&mut self, ev: Ev) -> Exit {
        if matches!(ev, Ev::VbusInvalid | Ev::ConfigDone) {
            self.count = 0;
            return Exit::Stay;
        }
        if self.error() {
            // the specification gives eSS.Disabled.Error no exit (Figure 7-15 is a picture): the port stays until VBUS goes away (tDisabledCount reset)
            return Exit::Stay;
        }
        if exits(self.kind, self.rev, ev, self.count) { Exit::RxDetect } else { Exit::Stay }
    }
}

/// The time a port has to start Rx.Detect after a qualifying event (ps; **defined here**: the specification says "shall transition", the models act on the next tick).
pub const EXIT_PS: u64 = 1_000_000;

/// Rule `U3-P16`: a log of the events a port in eSS.Disabled was given and of the instant it started Rx.Detect.
pub struct EssChecker {
    kind: Kind,
    rev: Rev,
    count: u8,
    in_dis: bool,
    /// The first qualifying event since entry (time) that no Rx.Detect has answered yet.
    due: Option<u64>,
    /// An event that qualifies has been seen since entry (the port may leave).
    allowed: bool,
    pub v: Vec<Violation<Rule>>,
}

impl EssChecker {
    pub fn new(kind: Kind, rev: Rev) -> EssChecker {
        EssChecker { kind, rev, count: 0, in_dis: false, due: None, allowed: false, v: Vec::new() }
    }
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|v| v.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }
    fn flag(&mut self, t: u64, msg: String) {
        self.v.push(Violation { rule: Rule::DisabledExit, t, msg });
    }
    /// Is the port in eSS.Disabled (entered, Rx.Detect not yet started)?
    pub fn disabled(&self) -> bool {
        self.in_dis
    }
    /// The port entered eSS.Disabled at `t`.
    pub fn enter(&mut self, _t: u64) {
        let d = Disabled::enter(self.kind, self.rev, self.count);
        self.count = d.count;
        self.in_dis = true;
        self.due = None;
        self.allowed = false;
    }
    /// An event at `t`.
    pub fn ev(&mut self, t: u64, ev: Ev) {
        // invalid VBUS and a successful port configuration reset tDisabledCount wherever the port is (7.5.1.2.2)
        if matches!(ev, Ev::VbusInvalid | Ev::ConfigDone) {
            self.count = 0;
            return;
        }
        if !self.in_dis {
            return;
        }
        let d = Disabled { kind: self.kind, rev: self.rev, count: self.count };
        if !d.error() && exits(self.kind, self.rev, ev, self.count) {
            self.allowed = true;
            self.due.get_or_insert(t);
        }
    }
    /// The port started Rx.Detect at `t`.
    pub fn rx_detect(&mut self, t: u64) {
        if !self.in_dis {
            return;
        }
        if !self.allowed {
            self.flag(t, format!("a {:?} port left eSS.Disabled for Rx.Detect with no event that takes it out ({:?}, {})", self.kind, self.kind, self.rev.label()));
        } else if let Some(d) = self.due {
            if t > d + EXIT_PS {
                self.flag(t, format!("a {:?} port left eSS.Disabled {} ns after the event that takes it out", self.kind, (t - d) / 1000));
            }
        }
        self.in_dis = false;
        self.due = None;
    }
    /// Time has reached `t`: a port that was told to leave must have done so.
    pub fn advance(&mut self, t: u64) {
        if let (true, Some(d)) = (self.in_dis, self.due) {
            if t > d + EXIT_PS {
                self.flag(t, format!("a {:?} port is still in eSS.Disabled {} ns after the event that takes it out", self.kind, (t - d) / 1000));
                self.due = None;
            }
        }
    }
}
