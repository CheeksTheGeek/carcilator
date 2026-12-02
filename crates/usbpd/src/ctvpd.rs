// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A Charge-Through VCONN-Powered USB Device (CTVPD, USB Type-C R2.5 4.5.2.2.22 .. 4.5.2.2.25, Figure 4-18): the golden model of its Host-side port / Charge-Through port
//! behaviour ([`Ctvpd`]) and its rule checker ([`CtChecker`], rules `UPD-X1 .. X6`). The CTVPD is powered by VCONN from the host. While no Charge-Through Source is connected it
//! isolates the two ports, presents Rp 3.0 A on the host CC and Rd on both Charge-Through CC pins; when a Source (Rp on exactly one pin) has been seen for tCCDebounce with VBUS
//! it connects the Charge-Through CC and VBUS to the host port (CTAttached.VPD); it goes back to CTUnattached.VPD when VBUS is gone and the passed CC is open; without VCONN it
//! isolates and releases everything (CTDisabled.VPD) for tVPDDisable. PD messages on SOP' (Discover Identity) are not modelled. The digital interface "defined here": what a CC
//! pin presents is [`Cc`] (a termination, a pass-through connection or high impedance), VCONN is present or not, VBUS is a voltage in mV.

use crate::cc::{MS, Ps, Snk, US};
use crate::mutation::limu;
use crate::rules::Rule;
use periph::rules::Violation;

pub mod t {
    use crate::cc::{MS, Ps, US};
    pub const T_CC_DEBOUNCE: (Ps, Ps) = (100 * MS, 200 * MS);
    pub const T_PD_DEBOUNCE: (Ps, Ps) = (10 * MS, 20 * MS);
    /// The steps of entering CTAttached.VPD are complete within tVPDDetach of it (4.5.2.2.24.1).
    pub const T_VPD_DETACH: Ps = 10 * MS;
    pub const T_VPD_CTDD: (Ps, Ps) = (30 * US, 5 * MS);
    pub const T_VPD_DISABLE_MIN: Ps = 25 * MS;
    pub const VBUS_DETECT_MV: u32 = 4000;
    pub const V_SINK_DISCONNECT_MV: u32 = 3670;
}

/// What a CC pin of the CTVPD presents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cc {
    /// High impedance (above zOPEN).
    Open,
    /// Rp advertising 3.0 A (host port).
    Rp3A,
    /// Rd to ground (Charge-Through port).
    Rd,
    /// Connected through to the other port.
    Pass,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtSt {
    Unattached,
    AttachWait,
    Attached,
    Disabled,
    /// CTDisabled.VPD is over (the device is in Unattached.SNK, not modelled).
    Gone,
}

#[derive(Clone, Copy, Debug)]
pub struct CtIn {
    /// What the Charge-Through port's CC1 / CC2 pins sense (the Source's Rp seen through the Rd).
    pub ct_snk: [Snk; 2],
    pub ct_vbus_mv: u32,
    /// VCONN is present on the host port (above vVCONNDisconnect).
    pub vconn: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CtOut {
    pub host_cc: Cc,
    pub ct_cc: [Cc; 2],
    pub vbus_pass: bool,
    pub st: CtSt,
}

/// The golden CTVPD.
pub struct Ctvpd {
    pub st: CtSt,
    entered: Ps,
    key: u32,
    key_since: Ps,
    passed: usize,
    next: Option<Ps>,
    cc_debounce: Ps,
    pd_debounce: Ps,
    switch_delay: Ps,
    ctdd: Ps,
    disable: Ps,
    out: CtOut,
}

impl Ctvpd {
    pub fn new(seed: u64) -> Ctvpd {
        let pick = |w: (Ps, Ps), k: u64| w.0 + (seed.wrapping_mul(0x9e37_79b9).rotate_left(k as u32) % (w.1 - w.0 + 1));
        Ctvpd {
            st: CtSt::Unattached,
            entered: 0,
            key: u32::MAX,
            key_since: 0,
            passed: 0,
            next: None,
            cc_debounce: pick(t::T_CC_DEBOUNCE, 3),
            pd_debounce: pick(t::T_PD_DEBOUNCE, 5),
            switch_delay: 3 * MS,
            ctdd: pick(t::T_VPD_CTDD, 7).max(100 * US),
            disable: t::T_VPD_DISABLE_MIN + 3 * MS,
            out: CtOut { host_cc: Cc::Rp3A, ct_cc: [Cc::Rd; 2], vbus_pass: false, st: CtSt::Unattached },
        }
    }

    pub fn wake(&self) -> Option<Ps> {
        self.next
    }

    fn goto(&mut self, st: CtSt, t: Ps) {
        self.st = st;
        self.entered = t;
        self.key = u32::MAX;
        self.key_since = t;
    }

    fn held(&mut self, t: Ps, key: u32, dur: Ps) -> bool {
        if self.key != key {
            self.key = key;
            self.key_since = t;
        }
        let due = self.key_since + dur;
        if t >= due {
            true
        } else {
            self.next = Some(self.next.map_or(due, |n| n.min(due)));
            false
        }
    }

    fn arm(&mut self, at: Ps) {
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    pub fn eval(&mut self, t: Ps, i: &CtIn) -> CtOut {
        self.next = None;
        let rp: Vec<usize> = (0..2).filter(|&p| matches!(i.ct_snk[p], Snk::Rp(_))).collect();
        if !i.vconn && !matches!(self.st, CtSt::Disabled | CtSt::Gone) {
            self.goto(CtSt::Disabled, t);
        }
        match self.st {
            CtSt::Unattached => {
                if rp.len() == 1 {
                    self.passed = rp[0];
                    self.goto(CtSt::AttachWait, t);
                }
            }
            CtSt::AttachWait => {
                if rp.is_empty() {
                    if self.held(t, 0, self.pd_debounce) {
                        self.goto(CtSt::Unattached, t);
                    }
                } else if rp.len() == 1 {
                    if rp[0] != self.passed {
                        self.passed = rp[0];
                        self.key = u32::MAX;
                    }
                    if self.held(t, 1 + self.passed as u32, self.cc_debounce) && i.ct_vbus_mv >= t::VBUS_DETECT_MV {
                        self.goto(CtSt::Attached, t);
                    }
                } else {
                    self.key = u32::MAX;
                }
            }
            CtSt::Attached => {
                let open = matches!(i.ct_snk[self.passed], Snk::Open);
                if i.ct_vbus_mv < t::V_SINK_DISCONNECT_MV && open {
                    if self.held(t, 9, self.ctdd) {
                        self.goto(CtSt::Unattached, t);
                    }
                } else {
                    self.key = u32::MAX;
                }
                if t < self.entered + self.switch_delay {
                    self.arm(self.entered + self.switch_delay);
                }
            }
            CtSt::Disabled => {
                if t >= self.entered + self.disable {
                    self.goto(CtSt::Gone, t);
                } else {
                    self.arm(self.entered + self.disable);
                }
            }
            CtSt::Gone => {}
        }
        self.out = match self.st {
            CtSt::Unattached | CtSt::AttachWait => CtOut { host_cc: Cc::Rp3A, ct_cc: [Cc::Rd; 2], vbus_pass: false, st: self.st },
            CtSt::Attached => {
                if t >= self.entered + self.switch_delay {
                    let mut c = [Cc::Open; 2];
                    c[self.passed] = Cc::Pass;
                    CtOut { host_cc: Cc::Pass, ct_cc: c, vbus_pass: true, st: self.st }
                } else {
                    CtOut { host_cc: Cc::Rp3A, ct_cc: [Cc::Rd; 2], vbus_pass: false, st: self.st }
                }
            }
            CtSt::Disabled | CtSt::Gone => CtOut { host_cc: Cc::Open, ct_cc: [Cc::Open; 2], vbus_pass: false, st: self.st },
        };
        self.out
    }
}

/// What the checker sees: the sense inputs and the CTVPD's outputs, each with the time it changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CtEv {
    /// The CC pin `pin` of the Charge-Through port senses `snk`.
    Snk { t: Ps, pin: usize, snk: Snk },
    /// The Charge-Through port's VBUS in mV.
    Vbus { t: Ps, mv: u32 },
    /// VCONN is present on the host port.
    Vconn { t: Ps, on: bool },
    /// The host CC pin presents `cc`.
    Host { t: Ps, cc: Cc },
    /// The Charge-Through CC pin `pin` presents `cc`.
    Ct { t: Ps, pin: usize, cc: Cc },
    /// The Charge-Through VBUS is connected through to the host port.
    Pass { t: Ps, on: bool },
}

impl CtEv {
    pub fn t(&self) -> Ps {
        match *self {
            CtEv::Snk { t, .. } | CtEv::Vbus { t, .. } | CtEv::Vconn { t, .. } | CtEv::Host { t, .. } | CtEv::Ct { t, .. } | CtEv::Pass { t, .. } => t,
        }
    }
}

/// The rule checker of a CTVPD at its pins.
pub struct CtChecker {
    pub viol: Vec<Violation<Rule>>,
    snk: [Snk; 2],
    vbus: u32,
    vconn: bool,
    host: Cc,
    ct: [Cc; 2],
    pass: bool,
    /// Since when exactly one Charge-Through pin senses Rp (the pin) with VBUS at or above the detect level.
    rp_since: Option<(usize, Ps)>,
    both_ok_since: Option<Ps>,
    /// The CC pass-through began at this time: the steps of entering CTAttached.VPD are judged against it.
    host_off_at: Option<Ps>,
    ct_off_at: [Option<Ps>; 2],
    pass_at: Option<Ps>,
    cc_pass_at: Option<Ps>,
    attached_at: Option<Ps>,
    /// Both conditions of leaving CTAttached.VPD (VBUS below vSinkDisconnect, the passed pin open) hold since.
    gone_since: Option<Ps>,
    detached_done: bool,
    /// Not-Rd on a Charge-Through pin outside the pass-through since.
    not_rd_since: [Option<Ps>; 2],
    vconn_lost_at: Option<Ps>,
    open_since: Option<Ps>,
    t_end: Ps,
}

impl Default for CtChecker {
    fn default() -> Self {
        CtChecker::new()
    }
}

impl CtChecker {
    pub fn new() -> CtChecker {
        CtChecker {
            viol: vec![],
            snk: [Snk::Open; 2],
            vbus: 0,
            vconn: true,
            host: Cc::Rp3A,
            ct: [Cc::Rd; 2],
            pass: false,
            rp_since: None,
            both_ok_since: None,
            host_off_at: None,
            ct_off_at: [None; 2],
            pass_at: None,
            cc_pass_at: None,
            attached_at: None,
            gone_since: None,
            detached_done: true,
            not_rd_since: [None; 2],
            vconn_lost_at: None,
            open_since: None,
            t_end: 0,
        }
    }

    fn flag(&mut self, rule: Rule, t: Ps, msg: impl Into<String>) {
        if crate::mutation::off(rule.id()) {
            return;
        }
        self.viol.push(Violation { rule, t, msg: msg.into() });
    }

    pub fn rules(&self) -> std::collections::BTreeSet<Rule> {
        self.viol.iter().map(|v| v.rule).collect()
    }

    fn exactly_one_rp(&self) -> Option<usize> {
        let rp: Vec<usize> = (0..2).filter(|&p| matches!(self.snk[p], Snk::Rp(_))).collect();
        (rp.len() == 1).then(|| rp[0])
    }

    /// Time driven obligations that fell due before `t`.
    fn advance(&mut self, t: Ps) {
        // X3: the Charge-Through Source is there with VBUS: CTAttached.VPD (CC passed through) at the latest tCCDebounce max + tVPDDetach after
        if let Some(s) = self.both_ok_since {
            if self.cc_pass_at.is_none() && self.vconn && t > s + limu("tCCDebounce_max_ms", 200) * MS + limu("tVPDDetach_ms", 10) * MS {
                self.flag(Rule::CtvpdAttach, s, "no pass-through of the Charge-Through CC within tCCDebounce of the Source and VBUS");
                self.both_ok_since = None;
            }
        }
        // X5: the Charge-Through Source is gone: CTUnattached.VPD within tVPDCTDD
        if let Some(g) = self.gone_since {
            if !self.detached_done && t > g + limu("tVPDCTDD_max_us", 5000) * US {
                self.flag(Rule::CtvpdDetach, g, "Rp and Rd not back within tVPDCTDD of the loss of the Charge-Through Source");
                self.detached_done = true;
            }
        }
        // X2: a Charge-Through pin that is not Rd while the port is isolated and powered
        for p in 0..2 {
            if let Some(s) = self.not_rd_since[p] {
                if t > s + limu("tVPDCTDD_max_us", 5000) * US && self.vconn {
                    self.flag(Rule::CtvpdCtRd, s, format!("Charge-Through CC{} is not Rd while the ports are isolated", p + 1));
                    self.not_rd_since[p] = None;
                }
            }
        }
        // X6: VCONN lost: everything open within tVPDDetach
        if let Some(v) = self.vconn_lost_at {
            if self.open_since.is_none() && t > v + limu("tVPDDetach_ms", 10) * MS {
                self.flag(Rule::CtvpdDisable, v, "the ports are not released within tVPDDetach of the loss of VCONN");
                self.vconn_lost_at = None;
            }
        }
        // X4: the steps of entering CTAttached.VPD
        if let Some(h) = self.host_off_at {
            if self.pass_at.is_none() && t > h + limu("tVPDDetach_ms", 10) * MS {
                self.flag(Rule::CtvpdSwitch, h, "the Charge-Through VBUS is not connected within tVPDDetach of the first step");
                self.host_off_at = None;
            }
        }
        self.t_end = t;
    }

    pub fn event(&mut self, e: &CtEv) {
        let t = e.t();
        self.advance(t);
        match *e {
            CtEv::Snk { pin, snk, .. } => {
                self.snk[pin] = snk;
                self.update_attach(t);
                self.update_gone(t);
            }
            CtEv::Vbus { mv, .. } => {
                self.vbus = mv;
                self.update_attach(t);
                self.update_gone(t);
            }
            CtEv::Vconn { on, .. } => {
                let was = self.vconn;
                self.vconn = on;
                if was && !on {
                    self.vconn_lost_at = Some(t);
                    self.open_since = None;
                    self.update_open(t);
                } else if !was && on {
                    self.vconn_lost_at = None;
                    self.open_since = None;
                }
            }
            CtEv::Host { cc, .. } => {
                let prev = self.host;
                self.host = cc;
                if cc == Cc::Rd {
                    self.flag(Rule::CtvpdHostRp, t, "the host CC pin presents Rd");
                }
                if prev == Cc::Rp3A && cc == Cc::Pass {
                    // the steps: Rp is disabled (before or with the pass-through)
                }
                if prev == Cc::Rp3A && cc != Cc::Rp3A && self.vconn {
                    self.host_off_at.get_or_insert(t);
                }
                if cc == Cc::Pass {
                    self.on_cc_pass(t);
                }
                if cc == Cc::Rp3A {
                    self.host_off_at = None;
                    self.on_unpass(t);
                }
                self.update_open(t);
            }
            CtEv::Ct { pin, cc, .. } => {
                let prev = self.ct[pin];
                self.ct[pin] = cc;
                if prev == Cc::Rd && cc != Cc::Rd {
                    self.ct_off_at[pin] = Some(t);
                }
                if cc == Cc::Rd {
                    self.ct_off_at[pin] = None;
                }
                if cc == Cc::Pass {
                    self.on_cc_pass(t);
                }
                self.update_rd(t);
                self.update_open(t);
            }
            CtEv::Pass { on, .. } => {
                if on && !self.pass {
                    self.pass_at = Some(t);
                    self.judge_switch(t);
                }
                if !on {
                    self.pass_at = None;
                }
                self.pass = on;
                self.update_open(t);
            }
        }
    }

    fn update_attach(&mut self, t: Ps) {
        let ok = self.exactly_one_rp().filter(|_| self.vbus >= t::VBUS_DETECT_MV && self.vconn);
        match (ok, self.both_ok_since) {
            (Some(_), None) => self.both_ok_since = Some(t),
            (None, Some(_)) if self.cc_pass_at.is_none() => self.both_ok_since = None,
            _ => {}
        }
        // Rp seen on exactly one pin: the debounce starts
        match (self.exactly_one_rp(), self.rp_since) {
            (Some(p), Some((q, _))) if p == q => {}
            (Some(p), _) => self.rp_since = Some((p, t)),
            (None, _) => self.rp_since = None,
        }
    }

    fn update_gone(&mut self, t: Ps) {
        let passed = (0..2).find(|&p| self.ct[p] == Cc::Pass);
        let gone = passed.is_some_and(|p| matches!(self.snk[p], Snk::Open)) && self.vbus < t::V_SINK_DISCONNECT_MV;
        if gone && self.gone_since.is_none() && self.cc_pass_at.is_some() {
            self.gone_since = Some(t);
            self.detached_done = false;
        } else if !gone && self.cc_pass_at.is_some() {
            self.gone_since = None;
            self.detached_done = true;
        }
    }

    fn on_cc_pass(&mut self, t: Ps) {
        if self.cc_pass_at.is_some() {
            return;
        }
        // X3: only after the Source was there for tCCDebounce and with VBUS
        match (self.rp_since, self.vbus >= t::VBUS_DETECT_MV) {
            (Some((_, s)), true) if t >= s + limu("tCCDebounce_min_ms", 100) * MS => {}
            _ => self.flag(Rule::CtvpdAttach, t, "the Charge-Through CC is passed through before a Source was seen for tCCDebounce with VBUS"),
        }
        self.cc_pass_at = Some(t);
        self.attached_at = Some(t);
        self.both_ok_since = None;
        self.judge_switch(t);
    }

    /// X4: the five steps of entering CTAttached.VPD: the Rp of the host port is off before the CC is passed through, the Rd of the Charge-Through pins are off, VBUS is connected,
    /// all within tVPDDetach of the first.
    fn judge_switch(&mut self, t: Ps) {
        let (Some(c), Some(p)) = (self.cc_pass_at, self.pass_at) else { return };
        let Some(h) = self.host_off_at else {
            self.flag(Rule::CtvpdSwitch, t, "the CC was passed through without the Rp of the host port having been switched off");
            return;
        };
        let last = [Some(c), Some(p), self.ct_off_at[0], self.ct_off_at[1]].into_iter().flatten().max().unwrap_or(c);
        if last > h + limu("tVPDDetach_ms", 10) * MS {
            self.flag(Rule::CtvpdSwitch, last, format!("the steps of entering CTAttached.VPD took {} us", (last - h) / US));
        }
        if h > c {
            self.flag(Rule::CtvpdSwitch, h, "the Rp of the host port is switched off after the CC was passed through");
        }
        self.host_off_at = None;
    }

    /// The host port presents Rp again: CTUnattached.VPD (X5: within tVPDCTDD of the loss; not before 30 us).
    fn on_unpass(&mut self, t: Ps) {
        if let Some(g) = self.gone_since {
            if t < g + limu("tVPDCTDD_min_us", 30) * US {
                self.flag(Rule::CtvpdDetach, t, "CTUnattached.VPD before tVPDCTDD min");
            }
            self.detached_done = true;
            self.gone_since = None;
        }
        self.cc_pass_at = None;
        self.pass_at = None;
        self.attached_at = None;
        self.ct_off_at = [None; 2];
    }

    /// X2: while the ports are isolated and VCONN is present both Charge-Through pins are Rd (a 5 ms grace after the pass-through ends).
    fn update_rd(&mut self, t: Ps) {
        for p in 0..2 {
            let isolated = self.host != Cc::Pass && self.host != Cc::Open && self.ct[p] != Cc::Pass;
            if isolated && self.ct[p] != Cc::Rd && self.vconn {
                self.not_rd_since[p].get_or_insert(t);
            } else {
                self.not_rd_since[p] = None;
            }
        }
    }

    /// X6: after the loss of VCONN everything is open (within tVPDDetach) and stays open for tVPDDisable.
    fn update_open(&mut self, t: Ps) {
        let all_open = self.host == Cc::Open && self.ct == [Cc::Open; 2] && !self.pass;
        if !self.vconn {
            if all_open {
                self.open_since.get_or_insert(t);
                self.vconn_lost_at = None;
            } else if let Some(o) = self.open_since.take() {
                if t < o + limu("tVPDDisable_ms", 25) * MS {
                    self.flag(Rule::CtvpdDisable, t, format!("the ports are driven again {} us after they were released, before tVPDDisable", (t - o) / US));
                }
            }
        }
        if self.vconn {
            self.update_rd(t);
        }
    }

    pub fn finish(&mut self, t_end: Ps) {
        self.advance(t_end);
        self.t_end = t_end;
    }
}
