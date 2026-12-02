// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The USB Type-C port state machines (USB Type-C R2.5, section 4.5.2): Source, Sink, DRP (Try.SRC / Try.SNK), the Debug Accessory states, ErrorRecovery and Disabled.
//! The machine is *time driven*: `eval(t, inputs)` acts on an input change when it sees it and on a timer when `t` reaches the deadline it armed (`wake`), never earlier.
//! Analog thresholds are the digital events of [`crate::cc`] and the VBUS voltage in mV (`vSafe0V` / `vSafe5V`, defined here).

use crate::cc::{MS, Ps, RpLevel, Sense, Snk, Src, Term, US};

/// Type-C timing windows (USB Type-C R2.5 Tables 4-32, 4-33, 4-34). `(min, max)` in ps.
pub mod t {
    use super::{MS, Ps, US};
    pub const T_CC_DEBOUNCE: (Ps, Ps) = (100 * MS, 200 * MS);
    pub const T_PD_DEBOUNCE: (Ps, Ps) = (10 * MS, 20 * MS);
    pub const T_TRY_CC_DEBOUNCE: (Ps, Ps) = (10 * MS, 20 * MS);
    pub const T_DRP: (Ps, Ps) = (50 * MS, 100 * MS);
    pub const DC_SRC_DRP_PCT: (u64, u64) = (30, 70);
    pub const T_DRP_TRANSITION: (Ps, Ps) = (0, MS);
    pub const T_DRP_TRY: (Ps, Ps) = (75 * MS, 150 * MS);
    pub const T_DRP_TRY_WAIT: (Ps, Ps) = (400 * MS, 800 * MS);
    pub const T_TRY_TIMEOUT: (Ps, Ps) = (550 * MS, 1100 * MS);
    pub const T_VBUS_ON: (Ps, Ps) = (0, 275 * MS);
    pub const T_VBUS_OFF: (Ps, Ps) = (0, 650 * MS);
    pub const T_VSAFE0V: (Ps, Ps) = (0, 650 * MS);
    pub const T_VCONN_ON: (Ps, Ps) = (0, 2 * MS);
    pub const T_VCONN_OFF: (Ps, Ps) = (0, 35 * MS);
    pub const T_VCONN_DISCHARGE_MAX: Ps = 230 * MS;
    pub const T_SRC_DISCONNECT: (Ps, Ps) = (0, 20 * MS);
    pub const T_SINK_DISCONNECT_MAX: Ps = 40 * MS;
    /// tErrorRecovery: 25 ms minimum, 240 ms when the Source was sourcing VCONN in the previous state.
    pub const T_ERROR_RECOVERY_MIN: Ps = 25 * MS;
    pub const T_ERROR_RECOVERY_VCONN_MIN: Ps = 240 * MS;
    pub const T_NO_TOGGLE_CONNECT_MAX: Ps = 5 * MS;
    /// vSafe0V maximum and vSafe5V minimum of USB PD (mV), vSinkDisconnect (mV, <= 5 V), the VBUS presence a Sink needs (defined here).
    pub const VSAFE0V_MAX_MV: u32 = 800;
    pub const VSAFE5V_MIN_MV: u32 = 4750;
    pub const VSINK_DISCONNECT_MV: u32 = 3670;
    pub const VBUS_DETECT_MV: u32 = 4000;
    pub const _US: Ps = US;
}

/// The Type-C states of this model.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum St {
    Disabled,
    ErrorRecovery,
    UnattachedSnk,
    AttachWaitSnk,
    AttachedSnk,
    UnattachedSrc,
    AttachWaitSrc,
    AttachedSrc,
    UnattachedWaitSrc,
    TrySrc,
    TryWaitSnk,
    TrySnk,
    TryWaitSrc,
    /// The role-change gap of a DRP: no termination for tDRPTransition at most.
    Gap,
    UnorientedDebugSrc,
    DebugSnk,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortRole {
    Source,
    Sink,
    Drp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TryMode {
    None,
    TrySrc,
    TrySnk,
}

/// The timer values a port uses (each inside its window; a seed picks them).
#[derive(Clone, Copy, Debug)]
pub struct Timers {
    pub cc_debounce: Ps,
    pub pd_debounce: Ps,
    pub try_cc_debounce: Ps,
    pub drp: Ps,
    pub dc_src_pct: u64,
    pub gap: Ps,
    pub drp_try: Ps,
    pub try_timeout: Ps,
    pub vbus_on: Ps,
    pub vbus_off: Ps,
    pub vconn_on: Ps,
    pub vconn_off: Ps,
    pub vconn_discharge: Ps,
    pub src_disconnect: Ps,
    pub error_recovery: Ps,
}

impl Timers {
    /// The middle of every window.
    pub fn nominal() -> Timers {
        Timers {
            cc_debounce: 150 * MS,
            pd_debounce: 15 * MS,
            try_cc_debounce: 15 * MS,
            drp: 75 * MS,
            dc_src_pct: 50,
            gap: 100 * US,
            drp_try: 110 * MS,
            try_timeout: 800 * MS,
            vbus_on: 100 * MS,
            vbus_off: 200 * MS,
            vconn_on: MS,
            vconn_off: 20 * MS,
            vconn_discharge: 150 * MS,
            src_disconnect: 10 * MS,
            error_recovery: 50 * MS,
        }
    }

    /// A deterministic pick inside every window from `seed`.
    pub fn seeded(seed: u64) -> Timers {
        let mut r = periph::Rng::new(seed ^ 0x5bd1_e995);
        fn pick(r: &mut periph::Rng, w: (Ps, Ps), lo: u64, hi: u64) -> Ps {
            let span = w.1 - w.0;
            w.0 + span * (lo + r.next_u64() % (hi - lo + 1)) / 100
        }
        let mut t = Timers::nominal();
        t.cc_debounce = pick(&mut r, t::T_CC_DEBOUNCE, 5, 95);
        t.pd_debounce = pick(&mut r, t::T_PD_DEBOUNCE, 5, 95);
        t.try_cc_debounce = pick(&mut r, t::T_TRY_CC_DEBOUNCE, 5, 95);
        t.drp = pick(&mut r, t::T_DRP, 5, 95);
        t.dc_src_pct = 30 + r.next_u64() % 41;
        t.drp_try = pick(&mut r, t::T_DRP_TRY, 5, 95);
        t.try_timeout = pick(&mut r, t::T_TRY_TIMEOUT, 5, 95);
        t.vbus_on = pick(&mut r, t::T_VBUS_ON, 5, 80);
        t.vbus_off = pick(&mut r, t::T_VBUS_OFF, 5, 80);
        t.vconn_on = pick(&mut r, t::T_VCONN_ON, 5, 90);
        t.vconn_off = pick(&mut r, t::T_VCONN_OFF, 5, 90);
        t.src_disconnect = pick(&mut r, t::T_SRC_DISCONNECT, 5, 90);
        t
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cfg {
    pub role: PortRole,
    pub try_mode: TryMode,
    pub rp: RpLevel,
    /// The port supports Debug Accessory Mode.
    pub debug_acc: bool,
    /// The Source supplies VCONN in Attached.SRC (a port with USB signalling or a Source that powers the cable).
    pub vconn: bool,
    pub timers: Timers,
}

impl Cfg {
    pub fn new(role: PortRole) -> Cfg {
        Cfg { role, try_mode: TryMode::None, rp: RpLevel::A30, debug_acc: false, vconn: true, timers: Timers::nominal() }
    }
}

/// What the port sees.
#[derive(Clone, Copy, Debug)]
pub struct In {
    pub sense: [Sense; 2],
    pub vbus_mv: u32,
}

/// What the port drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub term: [Term; 2],
    pub vbus: bool,
    pub vconn: [bool; 2],
    pub st: St,
}

pub struct Port {
    pub cfg: Cfg,
    pub st: St,
    entered: Ps,
    key: u32,
    key_since: Ps,
    next: Option<Ps>,
    gap_to: Option<St>,
    /// The connected CC pin of the attached states.
    pub orient: Option<usize>,
    /// A PE override of VBUS (hard reset, power role swap); `None`: the state decides.
    pub vbus_ovr: Option<bool>,
    /// VCONN source requested by the PE (VCONN_Swap) in the attached states, on top of the default.
    pub vconn_ovr: Option<bool>,
    vconn_on_at: Option<Ps>,
    vconn_pin: Option<usize>,
    vconn_off_at: Option<Ps>,
    vbus_on_at: Option<Ps>,
    vbus_off_at: Option<Ps>,
    vbus_applied: bool,
    rp_now: RpLevel,
    /// A DRP that came out of Attached.SRC of a Source with Try.SRC goes through TryWait.SNK (4.5.2.2.9.2).
    after_src_detach: Option<St>,
    pub data_src: bool,
    attached_swap: bool,
    /// The PE holds the attach (hard reset, power role swap): a Sink does not leave Attached.SNK when VBUS goes away.
    pub hold: bool,
    /// Rp removed from the connected CC pin (a Source that drove VCONN during a Hard Reset, USB PD R3.3 4.4).
    pub rp_off: bool,
    /// How long the ErrorRecovery being served lasts (tErrorRecovery, 240 ms after a Source that supplied VCONN).
    er_dur: Ps,
}

impl Port {
    pub fn new(cfg: Cfg, t0: Ps) -> Port {
        let st = match cfg.role {
            PortRole::Source | PortRole::Drp => {
                if cfg.role == PortRole::Drp { St::UnattachedSnk } else { St::UnattachedSrc }
            }
            PortRole::Sink => St::UnattachedSnk,
        };
        Port {
            cfg,
            st,
            entered: t0,
            key: u32::MAX,
            key_since: t0,
            next: None,
            gap_to: None,
            orient: None,
            vbus_ovr: None,
            vconn_ovr: None,
            vconn_on_at: None,
            vconn_pin: None,
            vconn_off_at: None,
            vbus_on_at: None,
            vbus_off_at: None,
            vbus_applied: false,
            rp_now: cfg.rp,
            after_src_detach: None,
            data_src: false,
            attached_swap: false,
            hold: false,
            rp_off: false,
            er_dur: 0,
        }
    }

    /// The earliest time the port wants to be evaluated without an input change.
    pub fn wake(&self) -> Option<Ps> {
        self.next
    }

    fn goto(&mut self, st: St, t: Ps) {
        self.st = st;
        self.entered = t;
        self.key = u32::MAX;
        self.key_since = t;
        if matches!(st, St::UnattachedSnk | St::UnattachedSrc | St::UnattachedWaitSrc | St::ErrorRecovery | St::Disabled) {
            self.orient = None;
        }
    }

    /// The condition `key` has held for `dur` at `t` (arms the wake).
    fn held(&mut self, t: Ps, key: u32, dur: Ps) -> bool {
        if self.key != key {
            self.key = key;
            self.key_since = t;
        }
        let due = self.key_since + dur;
        if t >= due {
            true
        } else {
            self.arm(due);
            false
        }
    }

    fn arm(&mut self, at: Ps) {
        self.next = Some(self.next.map_or(at, |n| n.min(at)));
    }

    /// Begin a role change of a DRP: the gap, then `to`.
    fn toggle(&mut self, t: Ps, to: St) {
        self.gap_to = Some(to);
        self.goto(St::Gap, t);
    }

    pub fn direct_error_recovery(&mut self, t: Ps) {
        self.vbus_ovr = None;
        self.er_dur = if self.vconn_pin.is_some() || self.vconn_off_at.is_some() { t::T_ERROR_RECOVERY_VCONN_MIN.max(self.cfg.timers.error_recovery) } else { self.cfg.timers.error_recovery.max(t::T_ERROR_RECOVERY_MIN) };
        self.goto(St::ErrorRecovery, t);
    }

    pub fn direct_disabled(&mut self, t: Ps) {
        self.goto(St::Disabled, t);
    }

    /// The power role swap of an Attached.SRC port: Rp becomes Rd, VBUS off (PE controlled), VCONN and data role kept (4.5.2.2.9.2).
    pub fn pr_swap_to_sink(&mut self, t: Ps) {
        if self.st == St::AttachedSrc {
            self.goto(St::AttachedSnk, t);
            self.attached_swap = true;
            self.vbus_ovr = Some(false);
        }
    }

    /// The other direction: Attached.SNK becomes Attached.SRC after PS_RDY; VBUS stays under PE control until `release_vbus`.
    pub fn pr_swap_to_source(&mut self, t: Ps) {
        if self.st == St::AttachedSnk {
            self.goto(St::AttachedSrc, t);
            self.attached_swap = true;
            self.vbus_ovr = Some(false);
        }
    }

    pub fn set_vbus(&mut self, on: bool) {
        self.vbus_ovr = Some(on);
    }

    pub fn set_rp(&mut self, rp: RpLevel) {
        self.rp_now = rp;
    }

    pub fn rp(&self) -> RpLevel {
        self.rp_now
    }

    fn drp(&self) -> bool {
        self.cfg.role == PortRole::Drp
    }

    fn terms_for(&self, st: St) -> [Term; 2] {
        let rp = Term::Rp(self.rp_now);
        match st {
            St::Disabled | St::ErrorRecovery | St::Gap => [Term::Open; 2],
            St::UnattachedSnk | St::AttachWaitSnk | St::TryWaitSnk | St::TrySnk | St::DebugSnk => [Term::Rd; 2],
            St::AttachedSnk => {
                let mut v = [Term::Open; 2];
                if let Some(o) = self.orient {
                    v[o] = Term::Rd;
                } else {
                    v = [Term::Rd; 2];
                }
                v
            }
            St::UnattachedSrc | St::AttachWaitSrc | St::TrySrc | St::TryWaitSrc | St::UnorientedDebugSrc => [rp; 2],
            St::AttachedSrc => {
                let mut v = [Term::Open; 2];
                if self.rp_off {
                } else if let Some(o) = self.orient {
                    v[o] = rp;
                } else {
                    v = [rp; 2];
                }
                v
            }
            St::UnattachedWaitSrc => {
                let mut v = [rp; 2];
                if let Some(p) = self.vconn_pin {
                    v[p] = Term::Ra;
                }
                v
            }
        }
    }

    /// Evaluate the machine at `t`: re-evaluated while it changes state, so that the timers of the new state are armed.
    pub fn eval(&mut self, t: Ps, inp: &In) -> Out {
        self.next = None;
        let mut out = self.eval_once(t, inp);
        for _ in 0..4 {
            let st = self.st;
            out = self.eval_once(t, inp);
            if self.st == st {
                break;
            }
        }
        out
    }

    fn eval_once(&mut self, t: Ps, inp: &In) -> Out {
        let tm = self.cfg.timers;
        let rp: [Option<RpLevel>; 2] = [0, 1].map(|i| if let Snk::Rp(l) = inp.sense[i].snk { Some(l) } else { None });
        let n_rp = rp.iter().flatten().count();
        let src = [inp.sense[0].src, inp.sense[1].src];
        let n_rd = src.iter().filter(|s| **s == Src::Rd).count();
        let n_ra = src.iter().filter(|s| **s == Src::Ra).count();
        let n_open = src.iter().filter(|s| **s == Src::Open).count();
        let vsafe0 = inp.vbus_mv <= t::VSAFE0V_MAX_MV;
        let vbus_det = inp.vbus_mv >= t::VBUS_DETECT_MV;
        let pin_rd = if src[0] == Src::Rd { 0 } else { 1 };
        let pin_rp = if rp[0].is_some() { 0 } else { 1 };
        let dc_src = tm.drp * tm.dc_src_pct / 100;
        // the source-side disconnect: Open on both pins, or Open on one and Ra on the other
        let src_gone = n_open == 2 || (n_open == 1 && n_ra == 1);
        match self.st {
            St::Disabled => {}
            St::ErrorRecovery => {
                let due = self.entered + self.er_dur.max(tm.error_recovery);
                if t >= due {
                    let next = match self.cfg.role {
                        PortRole::Source => St::UnattachedSrc,
                        _ => St::UnattachedSnk,
                    };
                    self.goto(next, t);
                } else {
                    self.arm(due);
                }
            }
            St::Gap => {
                let due = self.entered + tm.gap;
                if t >= due {
                    let to = self.gap_to.take().unwrap_or(St::UnattachedSnk);
                    self.goto(to, t);
                } else {
                    self.arm(due);
                }
            }
            St::UnattachedSnk => {
                if n_rp > 0 {
                    self.goto(St::AttachWaitSnk, t);
                } else if self.drp() {
                    let due = self.entered + tm.drp - dc_src;
                    if t >= due {
                        self.toggle(t, St::UnattachedSrc);
                    } else {
                        self.arm(due);
                    }
                }
            }
            St::AttachWaitSnk => {
                if n_rp == 0 {
                    if self.held(t, 1, tm.pd_debounce) {
                        let to = if self.drp() { St::UnattachedSrc } else { St::UnattachedSnk };
                        if self.drp() { self.toggle(t, to) } else { self.goto(to, t) }
                    }
                } else if n_rp == 1 {
                    if self.held(t, 2, tm.cc_debounce) && vbus_det {
                        self.orient = Some(pin_rp);
                        self.attached_swap = false;
                        if self.drp() && self.cfg.try_mode == TryMode::TrySrc {
                            self.goto(St::TrySrc, t);
                        } else {
                            self.goto(St::AttachedSnk, t);
                        }
                    }
                } else if self.cfg.debug_acc {
                    if self.held(t, 3, tm.cc_debounce) && vbus_det {
                        self.goto(St::DebugSnk, t);
                    }
                }
            }
            St::AttachedSnk => {
                if self.hold || (self.attached_swap && self.vbus_ovr == Some(false)) {
                    // a power role swap or a hard reset in progress: VBUS is allowed to be gone
                } else if inp.vbus_mv < t::VSINK_DISCONNECT_MV {
                    let to = St::UnattachedSnk;
                    self.vconn_off_at = self.vconn_pin.map(|_| t + tm.vconn_off);
                    self.goto(to, t);
                }
            }
            St::UnattachedSrc => {
                if n_rd >= 1 || n_ra == 2 {
                    self.goto(St::AttachWaitSrc, t);
                } else if self.drp() {
                    let due = self.entered + dc_src;
                    if t >= due {
                        self.toggle(t, St::UnattachedSnk);
                    } else {
                        self.arm(due);
                    }
                }
            }
            St::AttachWaitSrc => {
                if src_gone {
                    if self.held(t, 1, tm.src_disconnect) {
                        let to = if self.drp() { St::UnattachedSnk } else { St::UnattachedSrc };
                        if self.drp() { self.toggle(t, to) } else { self.goto(to, t) }
                    }
                } else if n_rd == 1 && vsafe0 {
                    if self.held(t, 2, tm.cc_debounce) {
                        self.orient = Some(pin_rd);
                        self.attached_swap = false;
                        self.data_src = true;
                        if self.drp() && self.cfg.try_mode == TryMode::TrySnk {
                            self.goto(St::TrySnk, t);
                        } else {
                            self.goto(St::AttachedSrc, t);
                            self.vbus_on_at = Some(t + tm.vbus_on);
                            // vSafe0V was required to attach: a VBUS removal still pending from the previous attachment is over
                            self.vbus_applied = false;
                            self.vbus_off_at = None;
                        }
                    }
                } else if n_rd == 2 && vsafe0 && self.cfg.debug_acc {
                    if self.held(t, 3, tm.cc_debounce) {
                        self.goto(St::UnorientedDebugSrc, t);
                        self.vbus_on_at = Some(t + tm.vbus_on);
                        self.vbus_applied = false;
                        self.vbus_off_at = None;
                    }
                } else {
                    // Ra on both pins (the deprecated Audio Adapter Accessory Mode), Rd with VBUS not yet at vSafe0V: wait without attaching
                    self.key = 4;
                    self.key_since = t;
                }
            }
            St::AttachedSrc => {
                let o = self.orient.unwrap_or(0);
                if !self.rp_off && inp.sense[o].src == Src::Open {
                    if self.held(t, 1, tm.src_disconnect) {
                        let supplying = self.vconn_pin.is_some();
                        self.vbus_off_at = Some(t + tm.vbus_off);
                        self.vconn_off_at = self.vconn_pin.map(|_| t + tm.vconn_off);
                        self.vbus_on_at = None;
                        let to = if supplying {
                            St::UnattachedWaitSrc
                        } else if self.drp() {
                            if self.cfg.try_mode == TryMode::TrySrc { St::TryWaitSnk } else { St::UnattachedSnk }
                        } else {
                            St::UnattachedSrc
                        };
                        self.after_src_detach = Some(to);
                        if to == St::UnattachedWaitSrc {
                            self.goto(to, t);
                        } else if self.drp() {
                            self.toggle(t, to);
                        } else {
                            self.goto(to, t);
                        }
                    }
                } else {
                    self.key = u32::MAX;
                }
            }
            St::UnattachedWaitSrc => {
                let due = self.entered + tm.vconn_discharge;
                if t >= due {
                    let to = if self.drp() { St::UnattachedSnk } else { St::UnattachedSrc };
                    if self.drp() { self.toggle(t, to) } else { self.goto(to, t) }
                } else {
                    self.arm(due);
                }
            }
            St::TrySrc => {
                if n_rd == 1 && self.held(t, 1, tm.try_cc_debounce) {
                    self.orient = Some(pin_rd);
                    self.data_src = true;
                    self.goto(St::AttachedSrc, t);
                    self.vbus_on_at = Some(t + tm.vbus_on);
                } else if n_rd != 1 {
                    let due_try = self.entered + tm.drp_try;
                    let due_to = self.entered + tm.try_timeout;
                    if (t >= due_try && vsafe0) || t >= due_to {
                        self.goto(St::TryWaitSnk, t);
                    } else {
                        self.arm(due_try.min(due_to));
                    }
                    self.key = u32::MAX;
                }
            }
            St::TryWaitSnk => {
                if n_rp == 0 {
                    if self.held(t, 1, tm.pd_debounce) {
                        self.toggle(t, St::UnattachedSrc);
                    }
                } else if n_rp == 1 && self.held(t, 2, tm.cc_debounce) && vbus_det {
                    self.orient = Some(pin_rp);
                    self.goto(St::AttachedSnk, t);
                }
            }
            St::TrySnk => {
                let wait = self.entered + tm.drp_try;
                if t < wait {
                    self.arm(wait);
                } else if n_rp == 1 {
                    if self.held(t, 1, tm.try_cc_debounce) && vbus_det {
                        self.orient = Some(pin_rp);
                        self.goto(St::AttachedSnk, t);
                    }
                } else if self.held(t, 2, tm.try_cc_debounce) {
                    self.goto(St::TryWaitSrc, t);
                }
            }
            St::TryWaitSrc => {
                if n_rd == 1 && vsafe0 && self.held(t, 1, tm.try_cc_debounce) {
                    self.orient = Some(pin_rd);
                    self.goto(St::AttachedSrc, t);
                    self.vbus_on_at = Some(t + tm.vbus_on);
                } else {
                    if n_rd != 1 {
                        self.key = u32::MAX;
                    }
                    let due = self.entered + tm.drp_try;
                    if t >= due && n_rd == 0 {
                        self.toggle(t, St::UnattachedSnk);
                    } else {
                        self.arm(due);
                    }
                }
            }
            St::UnorientedDebugSrc => {
                if n_open >= 1 {
                    self.vbus_off_at = Some(t + tm.vbus_off);
                    self.vbus_on_at = None;
                    let to = if self.drp() { St::UnattachedSnk } else { St::UnattachedSrc };
                    if self.drp() { self.toggle(t, to) } else { self.goto(to, t) }
                }
            }
            St::DebugSnk => {
                if !vbus_det {
                    self.goto(St::UnattachedSnk, t);
                }
            }
        }
        self.outputs(t, inp)
    }

    /// VBUS / VCONN timing of the attached states and the terminations.
    fn outputs(&mut self, t: Ps, _inp: &In) -> Out {
        let tm = self.cfg.timers;
        // VBUS
        let mut want_vbus = false;
        if matches!(self.st, St::AttachedSrc | St::UnorientedDebugSrc) {
            match (self.vbus_ovr, self.vbus_on_at) {
                (Some(v), _) => want_vbus = v,
                (None, Some(at)) => {
                    if t >= at {
                        want_vbus = true;
                    } else {
                        self.arm(at);
                    }
                }
                _ => {}
            }
        } else if self.st == St::AttachedSnk {
            want_vbus = self.vbus_ovr == Some(true);
        }
        if want_vbus {
            self.vbus_applied = true;
            self.vbus_off_at = None;
        } else if self.vbus_applied {
            // the removal after leaving Attached.SRC takes up to tVBUSOFF, a PE override at once
            match (self.vbus_ovr, self.vbus_off_at) {
                (Some(false), _) => self.vbus_applied = false,
                (_, Some(at)) if t >= at => self.vbus_applied = false,
                (_, Some(at)) => self.arm(at),
                (_, None) if matches!(self.st, St::AttachedSrc | St::UnorientedDebugSrc) => {}
                (_, None) => self.vbus_applied = false,
            }
        }
        // VCONN: a source in Attached.SRC supplies it to the pin that is not the connected one, after vSafe5V (tVCONNON)
        let attached_src = self.st == St::AttachedSrc;
        let mut vconn = [false; 2];
        if attached_src {
            let want = self.vconn_ovr.unwrap_or(self.cfg.vconn && !self.attached_swap);
            if want {
                let o = self.orient.unwrap_or(0);
                if self.vconn_on_at.is_none() && self.vbus_applied {
                    self.vconn_on_at = Some(t + tm.vconn_on);
                }
                match self.vconn_on_at {
                    Some(at) if t >= at => self.vconn_pin = Some(1 - o),
                    Some(at) => self.arm(at),
                    None => {}
                }
            } else {
                self.vconn_pin = None;
                self.vconn_on_at = None;
            }
        } else {
            self.vconn_on_at = None;
            if self.st == St::AttachedSnk {
                if let Some(true) = self.vconn_ovr {
                    let o = self.orient.unwrap_or(0);
                    self.vconn_pin = Some(1 - o);
                } else if self.vconn_ovr == Some(false) {
                    self.vconn_pin = None;
                }
            } else if let Some(at) = self.vconn_off_at {
                if t >= at {
                    if self.st != St::UnattachedWaitSrc {
                        self.vconn_pin = None;
                    }
                    self.vconn_off_at = None;
                } else {
                    self.arm(at);
                }
            } else if !matches!(self.st, St::UnattachedWaitSrc | St::Gap) {
                self.vconn_pin = None;
            }
            if self.st == St::UnattachedWaitSrc {
                // VCONN has to be off at once, the discharge of the pin is the state
                if self.vconn_off_at.is_none() || t >= self.vconn_off_at.unwrap_or(0) {
                    // keep the pin in discharge (Ra) until the state ends
                }
            }
        }
        if let Some(p) = self.vconn_pin {
            vconn[p] = self.st == St::AttachedSrc || self.st == St::AttachedSnk || self.vconn_off_at.is_some();
        }
        Out { term: self.terms_for(self.st), vbus: self.vbus_applied, vconn, st: self.st }
    }
}
