// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HSIC (High-Speed Inter-Chip USB 1.0, its ECN of 2012-05-21 and the Disconnect Supplement 1.0): the STROBE / DATA bus states (IDLE,
//! CONNECT, RESUME, SUSPEND, RESET), the source-synchronous data signalling, the bus keepers, and the AUX disconnect / reconnect
//! sideband, as a checker over pin-level events with picosecond times.
//!
//! Sources: `High_Speed_Inter-Chip_1_0_final` (sections 3.1 - 3.5, Table 3-1, section 4), `HSIC_ECN_21May2012`, and
//! `Disconnect_Supplement_HSIC_v1.0_18Sep2013` (sections 2.1 - 2.6, Table 1). The revisions are [`Ecn::HsicEcn`] and [`Ecn::HsicDisconnect`]
//! (the Disconnect Supplement rules exist only with it). Timing "per USB 2.0 SPEC" (reset, resume, suspend) is USB 2.0 7.1.7.5 - 7.1.7.7.
//!
//! The checker is fed the drives of the two sides (`Drive`), the host keepers, and AUX, and resolves the bus itself.

use crate::{Ps, Violation};
use crate::rev::{Ecn, Rev};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

/// The STROBE frequency (240 MHz DDR): a strobe period is `1e12 / 240e6` ps (4166.67), a bit (one strobe edge) half of it.
pub const F_STROBE_HZ: u64 = 240_000_000;
/// ps of `n` strobe periods, rounded up (a minimum measured against it is never too lenient).
pub fn periods_up(n: u64) -> Ps {
    (n * 1_000_000_000_000).div_ceil(F_STROBE_HZ)
}
/// One bit time (half a strobe period) in ps, rounded.
pub fn ui_ps(n: u64) -> Ps {
    n * 1_000_000_000_000 / (2 * F_STROBE_HZ)
}
/// `dt >= n` strobe periods exactly (integer arithmetic).
fn ge_periods(dt: Ps, n: u64) -> bool {
    u128::from(dt) * u128::from(F_STROBE_HZ) >= u128::from(n) * 1_000_000_000_000
}

/// RESET (USB 2.0 7.1.7.5, TDRST): at least 10 ms.
pub const T_RESET: Ps = 10 * MS;
/// Host resume (USB 2.0 7.1.7.7, TDRSMDN): at least 20 ms.
pub const T_HOST_RESUME: Ps = 20 * MS;
/// Device resume (TDRSMUP) 1 - 15 ms, after at least 5 ms of idle (TWTRSM).
pub const T_DEV_RESUME_MIN: Ps = MS;
pub const T_DEV_RESUME_MAX: Ps = 15 * MS;
pub const T_WAKE_IDLE: Ps = 5 * MS;
/// Suspend after at least 3 ms of idle (7.1.7.6).
pub const T_SUSPEND_IDLE: Ps = 3 * MS;
/// Disconnect Supplement Table 1.
pub const T_DISCONNECT: Ps = MS;
pub const T_DISCONNECT_TO_RESET: Ps = MS;
pub const T_DISCONNECT_RESIDENCY: Ps = 5 * MS;
pub const T_DEASSERT: Ps = 3 * MS;

/// STROBE frequency limits in Hz: 239.988 - 240.012 MHz (HSIC 1.0 section 4), 239.88 - 240.12 MHz (ECN).
pub fn strobe_limits_hz(rev: Rev) -> (u64, u64) {
    if rev.has(Ecn::HsicEcn) { (239_880_000, 240_120_000) } else { (239_988_000, 240_012_000) }
}

/// Receiver data setup time (ps) with respect to STROBE: 300 ps (HSIC 1.0), 365 ps (ECN); hold 300 ps.
pub fn setup_ps(rev: Rev) -> Ps {
    if rev.has(Ecn::HsicEcn) { 365 } else { 300 }
}
pub const HOLD_PS: Ps = 300;

rule_enum! {
    /// An HSIC rule.
    pub enum HsicRule {
        ConnectAfterIdle => ("HSIC-1", "HSIC 1.0 3.1.3, 3.1.4", "the peripheral signals CONNECT only after it has detected an IDLE bus state (one or more strobe periods of STROBE high, DATA low) from an enabled host"),
        ConnectWidth => ("HSIC-2", "HSIC 1.0 Table 3-1 (CONNECT: 2 strobe-periods); HSIC ECN item 7 (a minimum of 2 strobe periods)", "CONNECT (STROBE low, DATA high) lasts at least 2 strobe periods"),
        IdleHold => ("HSIC-3", "HSIC 1.0 3.3 (IDLE: \"the transmitter must drive IDLE for 2 Strobe-periods\" when transitioning to IDLE)", "a transmitter that drives IDLE after any non-IDLE state keeps driving it for at least 2 strobe periods"),
        DataStart => ("HSIC-4", "HSIC 1.0 3.4 (data starts when STROBE switches high to low while DATA is low)", "from IDLE the bus leaves by STROBE falling (data start, CONNECT, RESUME, RESET); DATA rising while STROBE is high is not a start of anything"),
        PacketEnd => ("HSIC-5", "HSIC 1.0 Table 3-1 (the bus states), 3.4; HSIC ECN item 8 (the last sample is at a rising STROBE edge, then IDLE)", "after the last STROBE edge of a data packet DATA returns low: STROBE high with DATA high does not last a strobe period (it is no bus state)"),
        StrobeFrequency => ("HSIC-6", "HSIC 1.0 section 4 (FSTROBE 239.988 - 240.012 MHz); HSIC ECN item 4 (239.88 - 240.12 MHz)", "the STROBE frequency measured over a data packet is within the limits of the revision"),
        DataTiming => ("HSIC-7", "HSIC 1.0 section 4 (receiver setup / hold 300 ps); HSIC ECN item 3 (setup 365 ps)", "every DATA transition within a packet is at least 365 ps (300 ps before the ECN) before the STROBE edge that samples it and at least 300 ps after the previous one"),
        Keepers => ("HSIC-8", "HSIC ECN item 6 (section 3.5: keepers disabled / enabled 1 strobe-period after non-IDLE / IDLE is detected)", "the host's IDLE keepers are disabled within 1 strobe period of the bus leaving IDLE and enabled within 2 strobe periods of its return to IDLE (an implementation that cannot do this keeps them always enabled)"),
        ResetWidth => ("HSIC-9", "HSIC 1.0 Table 3-1 (RESET per USB 2.0), USB 2.0 7.1.7.5 (TDRST)", "RESET (STROBE low, DATA low) driven by the host lasts at least 10 ms"),
        HostResume => ("HSIC-10", "HSIC 1.0 Table 3-1 (RESUME per USB 2.0), USB 2.0 7.1.7.7 (TDRSMDN)", "the host drives RESUME (STROBE low, DATA high) for at least 20 ms"),
        DeviceResume => ("HSIC-11", "HSIC 1.0 Table 3-1, USB 2.0 7.1.7.7 (TDRSMUP)", "a peripheral drives remote-wake RESUME for 1 to 15 ms (until the host takes over)"),
        WakeIdle => ("HSIC-12", "USB 2.0 7.1.7.7 (TWTRSM)", "a peripheral drives remote-wake RESUME only after at least 5 ms of IDLE"),
        Suspend => ("HSIC-13", "HSIC 1.0 Table 3-1 (SUSPEND per USB 2.0), USB 2.0 7.1.7.6", "a peripheral enters suspend only after at least 3 ms of IDLE"),
        AuxIdle => ("HSIC-14", "Disconnect Supplement 2.1 (steps 1)", "AUX stays deasserted until a CONNECT has been signalled on the link"),
        AuxWidth => ("HSIC-15", "Disconnect Supplement Table 1 (TDISCONNECT)", "AUX is asserted for at least 1 ms to signal a disconnect"),
        ResetAfterAux => ("HSIC-16", "Disconnect Supplement Table 1 (TDISCONNECT_TO_RESET)", "the host signals RESET not earlier than 1 ms after the deassertion of AUX"),
        Residency => ("HSIC-17", "Disconnect Supplement Table 1 (TDISCONNECT_RESIDENCY)", "link bring-up (AUX asserted again) is requested not earlier than 5 ms after the deassertion of AUX that ended the disconnect"),
        AuxDeassert => ("HSIC-18", "Disconnect Supplement Table 1 (TDEASSERT) and 2.2 step 8", "after the peripheral has signalled CONNECT in a reconnect, AUX is deasserted within 3 ms"),
        SlewRate => ("HSIC-19", "HSIC 1.0 section 4 (Tslew 0.60 * VDD min, 1.2 V/ns max, averaged from the 30 % - 70 % points, STROBE and DATA)", "every STROBE / DATA edge crosses from 30 % to 70 % of VDD at a slew rate of 0.60 * VDD to 1.2 V/ns, i.e. in at most 667 ps and at least VDD / 3 ps (VDD in mV)"),
        SignalVoltage => ("HSIC-20", "HSIC 1.0 section 4 (VDD 1.1 - 1.3 V)", "the HSIC signalling voltage VDD, with which an edge is judged, is 1.1 to 1.3 V"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Host,
    Dev,
}

impl Side {
    fn ix(self) -> usize {
        match self {
            Side::Host => 0,
            Side::Dev => 1,
        }
    }
}

/// Events (times in ps, non-decreasing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HsicEv {
    /// A side drives (`oe`) STROBE `s` and DATA `d`, or releases the pins.
    Drive { t: Ps, side: Side, oe: bool, s: bool, d: bool },
    /// The host's IDLE keepers (STROBE pulled high, DATA pulled low) are enabled / disabled.
    Keeper { t: Ps, on: bool },
    /// AUX of a side goes high / low.
    Aux { t: Ps, side: Side, level: bool },
    /// The peripheral enters suspend.
    Suspend { t: Ps },
    /// An edge of STROBE (`strobe`) or DATA: the crossing of 30 % of VDD at `t` and of 70 % `rise_ps` later (the channel's analog edge,
    /// defined here as the two threshold crossing times), with the signalling voltage `vdd_mv`.
    Edge { t: Ps, strobe: bool, rise_ps: Ps, vdd_mv: u32 },
}

/// The slew rate limits of an edge (HSIC 1.0 section 4): the 30 % - 70 % transition (0.4 * VDD) takes at most `0.4 * VDD / (0.6 * VDD)` =
/// 666.67 ps and at least `0.4 * VDD / 1.2 V/ns` = VDD / 3 ps.
pub fn slew_ok(rise_ps: Ps, vdd_mv: u32) -> bool {
    rise_ps * 3 <= 2_000 && rise_ps * 3 >= Ps::from(vdd_mv)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bus {
    Idle,
    /// STROBE low, DATA high
    Kish,
    /// STROBE low, DATA low
    Low,
    /// STROBE high, DATA high
    High,
}

fn bus_of(s: bool, d: bool) -> Bus {
    match (s, d) {
        (true, false) => Bus::Idle,
        (false, true) => Bus::Kish,
        (false, false) => Bus::Low,
        (true, true) => Bus::High,
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Drv {
    oe: bool,
    s: bool,
    d: bool,
    /// since when the side has driven the current (s, d) with oe
    since: Ps,
}

/// One resume K run of a side: start, end (None while still driving).
type KRun = Option<(Ps, Option<Ps>)>;

/// The checker.
pub struct HsicChecker {
    rev: Rev,
    /// the host toggles its keepers (rather than keeping them always enabled)
    keepers_toggle: bool,
    v: Vec<Violation<HsicRule>>,
    drv: [Drv; 2],
    keeper: bool,
    bus: Option<Bus>,
    since: Ps,
    last_s: bool,
    last_d: bool,
    /// the segment now open was entered from a steady IDLE (one strobe period or more)
    from_idle: bool,
    in_packet: bool,
    edges: Vec<(Ps, bool, bool)>,
    krun: [KRun; 2],
    host_drove_low: bool,
    connected: bool,
    idle_start: Ps,
    keeper_deadline: Option<(Ps, bool)>,
    // AUX
    aux: [bool; 2],
    aux_assert: Option<Ps>,
    disc_deassert: Option<Ps>,
    reconnect: bool,
    reconnect_connect: Option<Ps>,
    aux_reported: bool,
    aux_ignore: bool,
    keepers_active: bool,
    reset_gate: Option<Ps>,
    pub connects: u32,
    pub packets: u32,
    pub resets: u32,
    pub resumes: u32,
    pub dev_resumes: u32,
    pub disconnects: u32,
    pub suspends: u32,
    pub edges_seen: u32,
}

impl HsicChecker {
    pub fn new(rev: Rev, keepers_toggle: bool) -> HsicChecker {
        HsicChecker {
            rev,
            keepers_toggle,
            v: Vec::new(),
            drv: [Drv::default(); 2],
            keeper: false,
            bus: None,
            since: 0,
            last_s: true,
            last_d: false,
            from_idle: false,
            in_packet: false,
            edges: Vec::new(),
            krun: [None, None],
            host_drove_low: false,
            connected: false,
            idle_start: 0,
            keeper_deadline: None,
            aux: [false; 2],
            aux_assert: None,
            disc_deassert: None,
            reconnect: false,
            reconnect_connect: None,
            aux_reported: false,
            aux_ignore: false,
            keepers_active: false,
            reset_gate: None,
            connects: 0,
            packets: 0,
            resets: 0,
            resumes: 0,
            dev_resumes: 0,
            disconnects: 0,
            suspends: 0,
            edges_seen: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<HsicRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<HsicRule> {
        let mut r: Vec<HsicRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: HsicRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    fn resolved(&self) -> Option<(bool, bool)> {
        if self.drv[0].oe {
            Some((self.drv[0].s, self.drv[0].d))
        } else if self.drv[1].oe {
            Some((self.drv[1].s, self.drv[1].d))
        } else if self.keeper {
            Some((true, false))
        } else {
            None
        }
    }

    pub fn ev(&mut self, e: &HsicEv) {
        let t = match *e {
            HsicEv::Drive { t, .. } | HsicEv::Keeper { t, .. } | HsicEv::Aux { t, .. } | HsicEv::Suspend { t } | HsicEv::Edge { t, .. } => t,
        };
        self.deadlines(t);
        match *e {
            HsicEv::Drive { t, side, oe, s, d } => {
                let i = side.ix();
                let old = self.drv[i];
                // a transmitter that has driven IDLE for 1 - 2 strobe periods and now changes breaks the 2-period hold
                if old.oe && old.s && !old.d && (!oe || s != old.s || d != old.d) {
                    let dur = t - old.since;
                    if ge_periods(dur, 1) && !ge_periods(dur, 2) {
                        self.viol(HsicRule::IdleHold, t, format!("{side:?} drove IDLE for {dur} ps and changed (2 strobe periods)"));
                    }
                }
                let same = old.oe == oe && old.s == s && old.d == d;
                self.drv[i] = Drv { oe, s, d, since: if same { old.since } else { t } };
                let k = oe && !s && d;
                match (k, self.krun[i]) {
                    (true, None) => self.krun[i] = Some((t, None)),
                    (false, Some((st, None))) => self.krun[i] = Some((st, Some(t))),
                    _ => {}
                }
                if side == Side::Host && oe && !s && !d {
                    self.host_drove_low = true;
                }
                self.update_bus(t);
            }
            HsicEv::Keeper { t, on } => {
                if !on && !self.keepers_toggle {
                    self.viol(HsicRule::Keepers, t, "keepers disabled by an implementation that keeps them always enabled".to_string());
                }
                self.keeper = on;
                self.keepers_active |= on;
                if let Some((_, want)) = self.keeper_deadline
                    && want == on {
                        self.keeper_deadline = None;
                    }
                self.update_bus(t);
            }
            HsicEv::Aux { t, side, level } => self.aux_ev(t, side, level),
            HsicEv::Edge { t, strobe, rise_ps, vdd_mv } => {
                self.edges_seen += 1;
                let line = if strobe { "STROBE" } else { "DATA" };
                if !(1_100..=1_300).contains(&vdd_mv) {
                    self.viol(HsicRule::SignalVoltage, t, format!("VDD of {vdd_mv} mV (1100 - 1300 mV)"));
                }
                if !slew_ok(rise_ps, vdd_mv) {
                    self.viol(HsicRule::SlewRate, t, format!("{line} edge crosses 30 % - 70 % of {vdd_mv} mV in {rise_ps} ps (VDD / 3 = {} ps to 666 ps)", vdd_mv.div_ceil(3)));
                }
            }
            HsicEv::Suspend { t } => {
                let idle = t.saturating_sub(self.idle_start);
                self.suspends += 1;
                if self.bus != Some(Bus::Idle) || idle < T_SUSPEND_IDLE {
                    self.viol(HsicRule::Suspend, t, format!("suspend after {idle} ps of IDLE (3 ms)"));
                }
            }
        }
    }

    /// Deadlines that expire as time advances to `t`.
    fn deadlines(&mut self, t: Ps) {
        if let Some((dl, want)) = self.keeper_deadline
            && t > dl {
                self.viol(HsicRule::Keepers, dl, format!("keepers still {} after the bus {}", if want { "disabled" } else { "enabled" }, if want { "returned to IDLE" } else { "left IDLE" }));
                self.keeper_deadline = None;
            }
        if self.reconnect && !self.aux_reported
            && let Some(c) = self.reconnect_connect
                && t > c + T_DEASSERT && (self.aux[0] || self.aux[1]) {
                    self.aux_reported = true;
                    self.viol(HsicRule::AuxDeassert, c + T_DEASSERT, format!("AUX still asserted {} ps after CONNECT (3 ms)", t - c));
                }
    }

    fn aux_ev(&mut self, t: Ps, side: Side, level: bool) {
        if !self.rev.has(Ecn::HsicDisconnect) {
            return;
        }
        let was = self.aux[0] || self.aux[1];
        self.aux[side.ix()] = level;
        let now = self.aux[0] || self.aux[1];
        if now && !was {
            if !self.connected && self.disc_deassert.is_none() {
                self.viol(HsicRule::AuxIdle, t, "AUX asserted before any CONNECT".to_string());
                // the pulse is no disconnect: nothing else is judged from it
                self.aux_ignore = true;
                return;
            }
            if let Some(d) = self.disc_deassert.take() {
                // link bring-up request after a disconnect
                if t - d < T_DISCONNECT_RESIDENCY {
                    self.viol(HsicRule::Residency, t, format!("AUX asserted for bring-up {} ps after the disconnect AUX ended (5 ms)", t - d));
                }
                self.reconnect = true;
                self.reconnect_connect = None;
                self.aux_reported = false;
            }
            self.aux_assert = Some(t);
        } else if !now && was {
            if self.aux_ignore {
                self.aux_ignore = false;
                return;
            }
            if self.reconnect {
                self.reconnect = false;
            } else if let Some(a) = self.aux_assert {
                if t - a < T_DISCONNECT {
                    self.viol(HsicRule::AuxWidth, t, format!("AUX asserted {} ps for a disconnect (1 ms)", t - a));
                }
                self.disc_deassert = Some(t);
                self.reset_gate = Some(t);
                self.disconnects += 1;
                self.connected = false;
            }
            self.aux_assert = None;
        }
    }

    fn update_bus(&mut self, t: Ps) {
        let Some((s, d)) = self.resolved() else { return };
        let new = bus_of(s, d);
        let old = self.bus;
        if old == Some(new) {
            return;
        }
        let was_idle = old == Some(Bus::Idle);
        let idle_dur = t.saturating_sub(self.since);
        let idle_steady = was_idle && ge_periods(idle_dur, 1);
        if let Some(o) = old {
            self.end_segment(o, self.since, t);
        }
        // the signals that changed belong to the packet in progress
        if self.in_packet {
            if s != self.last_s {
                self.edges.push((t, true, s));
            }
            if d != self.last_d {
                self.edges.push((t, false, d));
            }
        }
        match (old, new) {
            (Some(Bus::Idle), Bus::Low) if !self.in_packet => {
                // a packet or RESET starts (told apart by how long the state lasts)
                self.in_packet = true;
                self.edges.clear();
                self.edges.push((t, true, false));
            }
            (Some(Bus::Idle), Bus::High) if !self.in_packet => {
                self.viol(HsicRule::DataStart, t, "DATA rose while STROBE was high in IDLE".to_string());
            }
            (_, Bus::Kish) if !self.connected && !self.in_packet && !idle_steady => {
                self.viol(HsicRule::ConnectAfterIdle, t, "CONNECT without a preceding IDLE of one strobe period".to_string());
            }
            _ => {}
        }
        if new == Bus::Idle {
            self.idle_start = t;
            if self.keepers_toggle && self.keepers_active && !self.keeper {
                self.keeper_deadline = Some((t + periods_up(2), true));
            }
        } else if was_idle {
            if !idle_steady && matches!(self.keeper_deadline, Some((_, true))) {
                // the IDLE did not last a strobe period: not detected, no keeper duty
                self.keeper_deadline = None;
            }
            if self.keepers_toggle && self.keeper && self.keeper_deadline.is_none() {
                self.keeper_deadline = Some((t + periods_up(1), false));
            }
        }
        self.from_idle = idle_steady || (was_idle && !self.in_packet);
        self.bus = Some(new);
        self.since = t;
        self.last_s = s;
        self.last_d = d;
    }

    fn end_segment(&mut self, state: Bus, t0: Ps, t1: Ps) {
        let dur = t1 - t0;
        if dur == 0 {
            return;
        }
        match state {
            Bus::Idle => {
                if self.in_packet && ge_periods(dur, 1) {
                    self.finish_packet();
                }
            }
            Bus::Kish if self.from_idle && !self.in_packet => {
                if !self.connected {
                    if !ge_periods(dur, 2) {
                        self.viol(HsicRule::ConnectWidth, t0, format!("CONNECT lasts {dur} ps (2 strobe periods)"));
                    }
                    self.connected = true;
                    self.connects += 1;
                    if self.reconnect {
                        self.reconnect_connect = Some(t1);
                    }
                } else {
                    self.resume_end(t1);
                }
                self.krun = [None, None];
            }
            Bus::High if self.in_packet && ge_periods(dur, 1) => {
                self.viol(HsicRule::PacketEnd, t0, format!("STROBE and DATA both high for {dur} ps"));
            }
            Bus::Low if self.in_packet && ge_periods(dur, 1) => {
                // not a packet: RESET
                self.in_packet = false;
                self.edges.clear();
                self.resets += 1;
                if self.host_drove_low && dur < T_RESET {
                    self.viol(HsicRule::ResetWidth, t0, format!("RESET lasts {dur} ps (10 ms)"));
                }
                if self.rev.has(Ecn::HsicDisconnect)
                    && let Some(a) = self.reset_gate.take()
                        && t0 < a + T_DISCONNECT_TO_RESET {
                            self.viol(HsicRule::ResetAfterAux, t0, format!("RESET {} ps after AUX was deasserted (1 ms)", t0 - a));
                        }
                self.host_drove_low = false;
            }
            _ => {}
        }
    }

    /// The end of a RESUME segment that ended at `t1`: durations of the host and the device drive.
    fn resume_end(&mut self, t1: Ps) {
        self.resumes += 1;
        let [h, d] = self.krun;
        if let Some((ds, de)) = d {
            self.dev_resumes += 1;
            let de = de.unwrap_or(t1);
            let dur = de - ds;
            if !(T_DEV_RESUME_MIN..=T_DEV_RESUME_MAX).contains(&dur) {
                self.viol(HsicRule::DeviceResume, ds, format!("device RESUME lasts {dur} ps (1 to 15 ms)"));
            }
            let idle = ds.saturating_sub(self.idle_start);
            if h.is_none_or(|(hs, _)| hs >= ds) && idle < T_WAKE_IDLE {
                self.viol(HsicRule::WakeIdle, ds, format!("remote wake after {idle} ps of IDLE (5 ms)"));
            }
        }
        if let Some((hs, he)) = h {
            let he = he.unwrap_or(t1);
            if he - hs < T_HOST_RESUME {
                self.viol(HsicRule::HostResume, hs, format!("host RESUME lasts {} ps (20 ms)", he - hs));
            }
        }
    }

    fn finish_packet(&mut self) {
        let edges = std::mem::take(&mut self.edges);
        self.in_packet = false;
        self.packets += 1;
        let strobe: Vec<Ps> = edges.iter().filter(|e| e.1).map(|e| e.0).collect();
        let n = strobe.len();
        if n >= 17 {
            let m = ((n - 1) / 2) * 2;
            let dt = strobe[m] - strobe[0];
            let cycles = (m / 2) as u128;
            let (lo, hi) = strobe_limits_hz(self.rev);
            let num = cycles * 1_000_000_000_000;
            if num < u128::from(dt) * u128::from(lo) || num > u128::from(dt) * u128::from(hi) {
                self.viol(HsicRule::StrobeFrequency, strobe[0], format!("{cycles} strobe cycles in {dt} ps (limits {lo} - {hi} Hz)"));
            }
        }
        let (setup, hold) = (setup_ps(self.rev), HOLD_PS);
        for e in edges.iter().filter(|e| !e.1) {
            let td = e.0;
            let prev = strobe.iter().rev().find(|&&s| s <= td).copied();
            let next = strobe.iter().find(|&&s| s > td).copied();
            if let Some(p) = prev
                && td - p < hold {
                    self.viol(HsicRule::DataTiming, td, format!("DATA changes {} ps after a STROBE edge (hold {hold} ps)", td - p));
                    break;
                }
            if let Some(nx) = next
                && nx - td < setup {
                    self.viol(HsicRule::DataTiming, td, format!("DATA changes {} ps before a STROBE edge (setup {setup} ps)", nx - td));
                    break;
                }
        }
    }

    /// End of the run at `t`.
    pub fn finish(&mut self, t: Ps) {
        self.deadlines(t);
        if let Some(o) = self.bus {
            self.end_segment(o, self.since, t);
        }
    }
}
