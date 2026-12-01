// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Attach / connect timing and suspend current of a USB 2.0 peripheral: the Connect Timing ECN (with its Update) and the Suspend
//! Current ECN, as a checker over digital events. The analog quantities (VBUS crossing VSESS_VLD, the current a device draws) are
//! carried as events: `Vbus` when VBUS crosses VSESS_VLD (0.8 - 4.0 V, Connect Timing ECN Table 7-7), `Draw` with the current in
//! microamperes at a change (defined here: a step function, the checker holds the last value). Times are ps.
//!
//! Sources: `Connect_Timing_ECN` (Figure 7-29, Table 7-14 changes), `Suspend_Current_ECN` (7.2.3, Table 7-7), USB 2.0 7.1.7.3, 7.1.7.6,
//! Table 7-14, BC 1.2 Table 5-5 (TSVLD_CON_WKB). The revision ([`Rev`]) selects the text ([`Ecn::ConnectTiming`],
//! [`Ecn::ConnectTimingUpdate`], [`Ecn::SuspendCurrent`]).

use crate::rev::{Ecn, Rev};
use crate::{Ps, Violation};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;
pub const SEC: Ps = 1_000 * MS;
pub const MIN: Ps = 60 * SEC;

/// Currents in microamperes (BC 1.2 Table 5-2 / Suspend Current ECN): ISUSP 2.5 mA, IUNIT 100 mA, five unit loads 500 mA.
pub const I_SUSP_UA: u32 = 2_500;
pub const I_SUSP_LEGACY_UA: u32 = 500;
pub const I_UNIT_UA: u32 = 100_000;
pub const I_FIVE_UA: u32 = 500_000;
pub const I_HUB_SUSP_UA: u32 = 12_500;

/// TSVLD_CON_PWD (Connect Timing ECN, Table 7-14): 1 s from VBUS crossing VSESS_VLD to a powered up peripheral connecting.
pub const T_SVLD_CON_PWD: Ps = SEC;
/// TSIGATT (USB 2.0 Table 7-14): 100 ms from internal power good, before the ECN.
pub const T_SIGATT: Ps = 100 * MS;
/// TSVLD_CON_WKB: 2 minutes (Connect Timing Update, Table 7-14); 45 minutes before the update (BC 1.2 Table 5-5).
pub const T_SVLD_CON_WKB_UPDATE: Ps = 2 * MIN;
pub const T_SVLD_CON_WKB: Ps = 45 * MIN;
/// TUNIT_CON: 100 ms of unit load before connecting (Table 7-14).
pub const T_UNIT_CON: Ps = 100 * MS;
/// TCON_RST (TATTDB before the ECN): 100 ms debounce before the host resets.
pub const T_CON_RST: Ps = 100 * MS;
/// TCON_ISUSP: 1 s after connect before the suspend rules bind.
pub const T_CON_ISUSP: Ps = SEC;
/// T2SUSP: 10 ms from bus idle to suspend current (7.1.7.6, Table 7-14).
pub const T_2SUSP: Ps = 10 * MS;

/// Battery state of a portable device (Connect Timing ECN: definitions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Battery {
    /// no battery or a good battery: powered up, connects within TSVLD_CON_PWD
    Good,
    /// dead or weak battery: may draw a unit load before it connects (the ECN's Dead Battery Provision)
    DeadOrWeak,
}

rule_enum! {
    /// A connect-timing / suspend-current rule.
    pub enum ConnRule {
        SvldToConnect => ("USB-C1", "Connect Timing ECN Table 7-14 (TSVLD_CON_PWD, was TSIGATT 100 ms), 7.1.7.3", "a powered up peripheral connects (pulls D+ or D- high) within 1 s of VBUS crossing VSESS_VLD (100 ms from power good before the ECN)"),
        WeakBatteryConnect => ("USB-C2", "Connect Timing ECN Table 7-14 (TSVLD_CON_WKB), BC 1.2 Table 5-5", "a device with a dead or weak battery connects within TSVLD_CON_WKB of VBUS valid (45 minutes; 2 minutes with the Connect Timing Update; 100 ms before the ECN)"),
        UnitBeforeConnect => ("USB-C3", "Connect Timing ECN section 7.1.7.3 (TSVLD_UNIT, TUNIT_CON), Figure 7-29", "before it connects a device draws at most ISUSP (2.5 mA), and at most IUNIT (100 mA) for the last TUNIT_CON (100 ms) before connecting; a dead / weak battery device may draw IUNIT from VBUS valid on"),
        ConnectDebounce => ("USB-C4", "Connect Timing ECN Table 7-14 (TCON_RST, was TATTDB), 7.1.7.3", "the host starts reset not earlier than 100 ms after the connect event (the interval restarts on a disconnect)"),
        PostConnectCurrent => ("USB-C5", "Connect Timing ECN section 7.1.7.3 (TCON_ISUSP), Figure 7-29", "after connecting a device draws at most IUNIT (five times IUNIT for a dead / weak battery device) for TCON_ISUSP (1 s); not configured by then it draws at most ISUSP"),
        SuspendCurrent => ("USB-C6", "Suspend Current ECN 7.2.3, Table 7-7 (ICCS); USB 2.0 7.1.7.6 (T2SUSP)", "a device on an idle bus draws at most 2.5 mA (12.5 mA for a configured bus-powered hub; 500 uA before the ECN for a low-power device) 10 ms after the bus went idle, and not before TCON_ISUSP after connecting"),
    }
}

/// Events.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnEv {
    /// VBUS crosses VSESS_VLD.
    Vbus { t: Ps, valid: bool },
    /// The current the device draws from VBUS changes to `ua` (microamperes).
    Draw { t: Ps, ua: u32 },
    /// The device pulls D+ / D- high (signalling attach).
    Connect { t: Ps },
    Disconnect { t: Ps },
    /// The host starts reset (SE0).
    ResetStart { t: Ps },
    /// The device is configured.
    Configured { t: Ps },
    /// The bus goes idle (no SOF / packet) / is active again.
    BusIdle { t: Ps },
    BusActive { t: Ps },
}

/// Per-run configuration.
#[derive(Clone, Copy, Debug)]
pub struct ConnCfg {
    pub rev: Rev,
    pub battery: Battery,
    /// a configured bus-powered hub (12.5 mA suspend limit)
    pub bus_powered_hub: bool,
    /// high-power device with remote wakeup enabled (2.5 mA suspend current even before the ECN)
    pub high_power_rwake: bool,
}

impl ConnCfg {
    pub fn new(rev: Rev, battery: Battery) -> ConnCfg {
        ConnCfg { rev, battery, bus_powered_hub: false, high_power_rwake: false }
    }

    /// TSVLD_CON_PWD / TSIGATT.
    pub fn connect_limit(&self) -> Ps {
        if self.rev.has(Ecn::ConnectTiming) { T_SVLD_CON_PWD } else { T_SIGATT }
    }

    pub fn weak_limit(&self) -> Ps {
        if self.rev.has(Ecn::ConnectTimingUpdate) {
            T_SVLD_CON_WKB_UPDATE
        } else if self.rev.has(Ecn::ConnectTiming) {
            T_SVLD_CON_WKB
        } else {
            T_SIGATT
        }
    }

    /// The suspend current limit in microamperes.
    pub fn suspend_limit(&self, configured: bool) -> u32 {
        if self.rev.has(Ecn::SuspendCurrent) {
            if self.bus_powered_hub && configured { I_HUB_SUSP_UA } else { I_SUSP_UA }
        } else if self.high_power_rwake {
            I_SUSP_UA
        } else {
            I_SUSP_LEGACY_UA
        }
    }
}

/// The checker.
pub struct ConnChecker {
    cfg: ConnCfg,
    v: Vec<Violation<ConnRule>>,
    vbus_t: Option<Ps>,
    draw: u32,
    /// since when the draw has been above `ISUSP` / above `IUNIT` (the start of the current excursion)
    above_susp: Option<Ps>,
    above_unit: Option<Ps>,
    connect_t: Option<Ps>,
    configured: bool,
    idle_t: Option<Ps>,
    pub connects: u32,
    pub resets: u32,
}

impl ConnChecker {
    pub fn new(cfg: ConnCfg) -> ConnChecker {
        ConnChecker {
            cfg,
            v: Vec::new(),
            vbus_t: None,
            draw: 0,
            above_susp: None,
            above_unit: None,
            connect_t: None,
            configured: false,
            idle_t: None,
            connects: 0,
            resets: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<ConnRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<ConnRule> {
        let mut r: Vec<ConnRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: ConnRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ev(&mut self, e: &ConnEv) {
        match *e {
            ConnEv::Vbus { t, valid } => {
                if valid {
                    self.vbus_t = Some(t);
                } else {
                    self.vbus_t = None;
                    self.connect_t = None;
                    self.configured = false;
                }
            }
            ConnEv::Draw { t, ua } => {
                self.check_draw_until(t);
                self.draw = ua;
                if ua > I_SUSP_UA && self.above_susp.is_none() {
                    self.above_susp = Some(t);
                }
                if ua <= I_SUSP_UA {
                    self.above_susp = None;
                }
                if ua > I_UNIT_UA && self.above_unit.is_none() {
                    self.above_unit = Some(t);
                }
                if ua <= I_UNIT_UA {
                    self.above_unit = None;
                }
                self.check_draw_now(t);
                // the unit load after the connect (a dead / weak battery device may draw five of them: Connect Timing Update)
                if self.cfg.rev.has(Ecn::ConnectTiming)
                    && self.connect_t.is_some()
                    && !self.configured
                {
                    let lim = if self.cfg.battery == Battery::DeadOrWeak && self.cfg.rev.has(Ecn::ConnectTimingUpdate) { I_FIVE_UA } else { I_UNIT_UA };
                    if ua > lim {
                        self.viol(ConnRule::PostConnectCurrent, t, format!("{ua} uA drawn by an unconfigured device after the connect (limit {lim} uA)"));
                    }
                }
            }
            ConnEv::Connect { t } => {
                self.check_draw_until(t);
                self.connects += 1;
                if let Some(v) = self.vbus_t {
                    let (lim, rule) = match self.cfg.battery {
                        Battery::Good => (self.cfg.connect_limit(), ConnRule::SvldToConnect),
                        Battery::DeadOrWeak => (self.cfg.weak_limit(), ConnRule::WeakBatteryConnect),
                    };
                    if t - v > lim {
                        self.viol(rule, t, format!("connect {} ps after VBUS valid (limit {lim} ps)", t - v));
                    }
                }
                self.connect_t = Some(t);
                if self.cfg.rev.has(Ecn::ConnectTiming) {
                    // the unit-load excursion before the connect: at most TUNIT_CON for a good battery
                    if self.cfg.battery == Battery::Good
                        && let Some(a) = self.above_susp
                        && t - a > T_UNIT_CON
                    {
                        self.viol(ConnRule::UnitBeforeConnect, t, format!("above ISUSP for {} ps before the connect (TUNIT_CON {T_UNIT_CON} ps)", t - a));
                    }
                }
            }
            ConnEv::Disconnect { .. } => {
                self.connect_t = None;
                self.configured = false;
            }
            ConnEv::ResetStart { t } => {
                self.resets += 1;
                if let Some(c) = self.connect_t
                    && t - c < T_CON_RST
                {
                    self.viol(ConnRule::ConnectDebounce, t, format!("reset {} ps after the connect (TCON_RST {T_CON_RST} ps)", t - c));
                }
            }
            ConnEv::Configured { t } => {
                self.check_draw_until(t);
                self.configured = true;
            }
            ConnEv::BusIdle { t } => self.idle_t = Some(t),
            ConnEv::BusActive { .. } => self.idle_t = None,
        }
    }

    /// Violations that depend on time passing at the current draw (checked when time advances to `t`).
    fn check_draw_until(&mut self, t: Ps) {
        // post-connect current: at connect + TCON_ISUSP, an unconfigured device draws at most ISUSP
        if self.cfg.rev.has(Ecn::ConnectTiming)
            && let Some(c) = self.connect_t
            && !self.configured
            && t > c + T_CON_ISUSP
            && self.draw > I_SUSP_UA
        {
            let from = self.above_susp.map_or(c + T_CON_ISUSP, |a| a.max(c + T_CON_ISUSP));
            if t > from {
                self.viol(ConnRule::PostConnectCurrent, c + T_CON_ISUSP, format!("unconfigured device still draws {} uA {} ps after the connect", self.draw, t - c));
                self.draw = 0; // reported once
                self.above_susp = None;
            }
        }
        // suspend current: from idle + T2SUSP (and not before connect + TCON_ISUSP)
        if let Some(i) = self.idle_t {
            let mut from = i + T_2SUSP;
            if self.cfg.rev.has(Ecn::ConnectTiming)
                && let Some(c) = self.connect_t
            {
                from = from.max(c + T_CON_ISUSP);
            }
            let lim = self.cfg.suspend_limit(self.configured);
            if t > from && self.draw > lim {
                self.viol(ConnRule::SuspendCurrent, from, format!("{} uA drawn on an idle bus (limit {lim} uA)", self.draw));
                self.draw = 0;
            }
        }
    }

    fn check_draw_now(&mut self, t: Ps) {
        // pre-connect draw: IUNIT is the ceiling, and the unit load is allowed from VBUS valid only for a dead / weak battery
        if self.cfg.rev.has(Ecn::ConnectTiming) && self.connect_t.is_none() && self.vbus_t.is_some() {
            let over_unit = self.draw > I_UNIT_UA;
            let unit_ok = self.cfg.battery == Battery::DeadOrWeak && self.draw <= I_UNIT_UA;
            if over_unit {
                self.viol(ConnRule::UnitBeforeConnect, t, format!("{} uA drawn before the connect (IUNIT 100 mA)", self.draw));
            } else if self.draw > I_SUSP_UA && !unit_ok {
                // a good battery device may draw a unit load for the last TUNIT_CON before connecting: judged at the connect
            }
        }
    }

    /// End of the run at `t`: a device that never connected, a draw still above its limit.
    pub fn finish(&mut self, t: Ps) {
        self.check_draw_until(t);
        if let (Some(v), None) = (self.vbus_t, self.connect_t) {
            let (lim, rule) = match self.cfg.battery {
                Battery::Good => (self.cfg.connect_limit(), ConnRule::SvldToConnect),
                Battery::DeadOrWeak => (self.cfg.weak_limit(), ConnRule::WeakBatteryConnect),
            };
            if t - v > lim {
                self.viol(rule, v + lim, format!("no connect {} ps after VBUS valid (limit {lim} ps)", t - v));
            }
        }
    }
}
