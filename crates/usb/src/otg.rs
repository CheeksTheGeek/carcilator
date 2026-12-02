// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB On-The-Go (OTG and Embedded Host Supplement to the USB 2.0 Specification, revision 2.0 version 1.1a): the Session Request Protocol
//! (SRP, data-line pulsing), the Host Negotiation Protocol (HNP) and the Attach Detection Protocol (ADP), as a checker over digital bus
//! events, and the B-device controller as a tick model ([`OtgDevice`], the Rust twin of `rtl/usb2x_ref/otg_b.sv`).
//!
//! Sources: `USB_OTG_and_EH_2-0-version 1_1a` sections 5.1 (SRP), 5.2 (HNP), 5.3, 5.4 (ADP), Table 5-1 (signalling timing) and 6.1 (OTG
//! descriptor); the Device Capacitance ECN (CRPB 1.0 - 10.0 uF). The OTG and EH 3.0 supplement (rev 1.1) carries the common state
//! diagram (a_idle, a_wait_vrise, ...) with the same USB 2.0 conditions; its A-device machine is `otg_a.rs`. TA_BCON_SDB in Table 5-1 is
//! 2.5 microseconds: the Greek mu of the unit is lost in the text of the package ("2.5 s"), the PDF page (rendered) shows "2.5 us"; it is
//! checked in `otg_a.rs` (OTG-26) together with TA_BCON_LDB and TA_BCON_SDB_WIN. SRP by VBUS pulsing is not modelled: OTG 2.0 5.1.4 says
//! "The VBUS pulsing method of SRP defined in previous revisions of the supplement is no longer supported."
//!
//! Analog quantities are digital events (defined here): VBUS crossing VOTG_SESS_VLD (0.8 - 4.0 V) and VOTG_VBUS_LKG, D+ pull-ups on / off,
//! SE0, the bus idle / suspended state, and ADP probe measurements as the VBUS capacitance in nF.

use crate::{Ps, Violation};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;
pub const SEC: Ps = 1_000 * MS;

// Table 5-1 (signalling timing parameters)
pub const T_LDIS_DSCHG: Ps = 25 * US;
pub const T_A_SRP_RSPNS: Ps = 4_900 * MS;
pub const T_A_BCON_LDB: Ps = 100 * MS;
pub const T_A_WAIT_BCON_MIN: Ps = 1_100 * MS;
pub const T_A_WAIT_BCON_MAX: Ps = 30 * SEC;
pub const T_A_AIDL_BDIS: Ps = 200 * MS;
pub const T_A_BDIS_ACON: Ps = 150 * MS;
pub const T_A_BIDL_ADIS_MIN: Ps = 155 * MS;
pub const T_A_BIDL_ADIS_MAX: Ps = 200 * MS;
pub const T_A_ADP_PRB_MIN: Ps = 1_350 * MS;
pub const T_A_ADP_PRB_MAX: Ps = 1_850 * MS;
pub const T_A_SSEND_PRB: Ps = 100 * MS;
pub const T_B_SSEND_SRP: Ps = 1_500 * MS;
pub const T_B_SE0_SRP: Ps = SEC;
pub const T_B_DATA_PLS_MIN: Ps = 5 * MS;
pub const T_B_DATA_PLS_MAX: Ps = 10 * MS;
pub const T_B_SRP_FAIL_MIN: Ps = 5 * SEC;
pub const T_B_SRP_FAIL_MAX: Ps = 6 * SEC;
pub const T_B_SVLD_BCON: Ps = SEC;
pub const T_B_AIDL_BDIS_MIN: Ps = 4 * MS;
pub const T_B_AIDL_BDIS_MAX: Ps = 150 * MS;
pub const T_B_ASE0_BRST: Ps = 155 * MS;
pub const T_B_ACON_DBNC: Ps = 2_500_000;
pub const T_B_ACON_BSE0: Ps = 150 * MS;
pub const T_B_ADP_PRB_MIN: Ps = 1_900 * MS;
pub const T_B_ADP_PRB_MAX: Ps = 2_600 * MS;
pub const T_B_ADP_PRB_SRP: Ps = 5 * SEC;
pub const T_A_VBUS_RISE: Ps = 100 * MS;
pub const T_A_VBUS_ATT: Ps = 200 * MS;
/// CADP_THR: 200 - 900 nF (Table 3-1): changes below 200 nF are ignored, changes above 900 nF are detected.
pub const C_ADP_THR_MIN_NF: u32 = 200;
pub const C_ADP_THR_MAX_NF: u32 = 900;
/// CRPB (Device Capacitance ECN): 1.0 - 10.0 uF.
pub const C_RPB_MIN_NF: u32 = 1_000;
pub const C_RPB_MAX_NF: u32 = 10_000;

rule_enum! {
    /// An OTG rule.
    pub enum OtgRule {
        SrpInitial => ("OTG-1", "OTG 2.0 5.1.2, Table 5-1 (TB_SSEND_SRP 1.5 s, TB_SE0_SRP 1 s)", "a B-device starts SRP only after VBUS has been below VOTG_SESS_VLD for 1.5 s and D+ / D- have been at SE0 for 1 s"),
        SrpPulse => ("OTG-2", "OTG 2.0 5.1.3, Table 5-1 (TB_DATA_PLS 5 - 10 ms)", "the SRP data-line pulse (the D+ pull-up on) lasts 5 to 10 ms"),
        SrpFail => ("OTG-3", "OTG 2.0 5.1.6, Table 5-1 (TB_SRP_FAIL 5 - 6 s)", "a B-device waits 5 to 6 s for the A-device's response to SRP before it declares the attempt failed"),
        SvldBcon => ("OTG-4", "OTG 2.0 5.1.5, Table 5-1 (TB_SVLD_BCON 1 s)", "a B-device asserts D+ (or D-) within 1 s of VBUS rising above VOTG_SESS_VLD"),
        SrpResponse => ("OTG-5", "OTG 2.0 5.1.6, Table 5-1 (TA_SRP_RSPNS 4.9 s)", "an A-device turns on VBUS within 4.9 s of the SRP pulse"),
        VbusRise => ("OTG-6", "OTG 2.0 4.2.2, Table 5-1 (TA_VBUS_RISE 100 ms)", "after the A-device drives VBUS it reaches VOTG_SESS_VLD within 100 ms"),
        WaitBcon => ("OTG-7", "OTG 2.0 5.2.1 (step G), Table 5-1 (TA_WAIT_BCON 1.1 - 30 s)", "an A-device waits 1.1 to 30 s for the B-device to connect before it ends the session"),
        BIdleBdis => ("OTG-8", "OTG 2.0 5.2.1 (step B), 5.2.5.1, Table 5-1 (TB_AIDL_BDIS 4 - 150 ms)", "a B-device enabled for HNP turns its D+ pull-up off to request the host role only after the bus has been idle for 4 ms and within 150 ms of that"),
        AIdleBdis => ("OTG-9", "OTG 2.0 5.3.1, Table 5-1 (TA_AIDL_BDIS 200 ms)", "an A-device that enabled HNP does not resume the bus or end the session until 200 ms after it suspended the bus"),
        BdisAcon => ("OTG-10", "OTG 2.0 5.2.1 (step C), 5.2.5.2, Table 5-1 (TA_BDIS_ACON 150 ms)", "an A-device turns on its D+ pull-up within 150 ms of detecting the SE0 of the B-device's HNP request"),
        LdisDschg => ("OTG-11", "OTG 2.0 5.2.1 (step D), 5.2.2, Table 5-1 (TLDIS_DSCHG 25 us)", "a device checks the data line for the other side's pull-up no earlier than 25 us after it turned its own pull-up off"),
        AconReset => ("OTG-12", "OTG 2.0 5.2.1 (step D), Table 5-1 (TB_ACON_DBNC 2.5 us, TB_ACON_BSE0 150 ms)", "a B-device that sees the A-device's pull-up (J for 2.5 us) asserts bus reset within 150 ms of it"),
        BidlAdis => ("OTG-13", "OTG 2.0 5.2.1 (step F), 5.2.4, Table 5-1 (TA_BIDL_ADIS 155 - 200 ms)", "after the B-device (host) stopped bus activity the A-device turns its D+ pull-up off after 155 to 200 ms of idle J"),
        Ase0Brst => ("OTG-14", "OTG 2.0 5.3.1, Table 5-1 (TB_ASE0_BRST 155 ms)", "a B-device concludes that the A-device does not answer its HNP request only after SE0 has lasted 155 ms"),
        AdpPeriod => ("OTG-15", "OTG 2.0 5.4.2, Table 5-1 (TA_ADP_PRB 1.35 - 1.85 s, TB_ADP_PRB 1.9 - 2.6 s)", "successive ADP probes of an A-device are 1.35 to 1.85 s apart, those of a B-device 1.9 to 2.6 s"),
        AdpChange => ("OTG-16", "OTG 2.0 5.4.2 (CADP_THR 200 - 900 nF, TA_VBUS_ATT 200 ms, TB_ADP_PRB_SRP 5 s)", "a change of the probed capacitance between probe n and n-2 above 900 nF is an ADP change (an A-device drives VBUS within 200 ms, a B-device sends SRP within 5 s of the probe), one below 200 nF is ignored"),
        DeviceCapacitance => ("OTG-17", "Device Capacitance ECN (CRPB 1.0 - 10.0 uF), OTG 2.0 5.4.2", "the VBUS capacitance of an attached device is 1.0 to 10.0 uF"),
        SsendPrb => ("OTG-18", "OTG 2.0 5.4.2 (Figure 5-7 step C), Table 5-1 (TA_SSEND_PRB 100 ms)", "an A-device starts ADP probing within 100 ms of VBUS going below VOTG_SESS_VLD"),
        OtgDescriptor => ("OTG-19", "OTG 2.0 6.1, Table 6-1", "the OTG descriptor is 5 bytes of type 9; bmAttributes D7..3 are zero, HNP support and ADP support imply SRP support; bcdOTG is 0200H"),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    A,
    B,
}

/// Events (times in ps, non-decreasing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtgEv {
    /// VBUS crosses VOTG_SESS_VLD (`above`).
    Vbus { t: Ps, above: bool },
    /// The A-device starts driving VBUS.
    AVbusOn { t: Ps },
    /// D+ and D- are both at SE0 from `t` (`on`) / the bus leaves SE0.
    Se0 { t: Ps, on: bool },
    /// The B-device's / A-device's D+ pull-up.
    BPullup { t: Ps, on: bool },
    APullup { t: Ps, on: bool },
    /// The bus becomes idle (suspended) / active again.
    Idle { t: Ps, idle: bool },
    /// The A-device set b_hnp_enable.
    HnpEnabled { t: Ps },
    /// The A-device resumes the bus / ends the session.
    AResume { t: Ps },
    AEndSession { t: Ps },
    /// The B-device (now host) asserts bus reset.
    BReset { t: Ps },
    /// A device samples the data line.
    Sample { t: Ps, side: Side },
    /// The B-device declares the SRP / HNP attempt failed.
    SrpFailed { t: Ps },
    HnpFailed { t: Ps },
    /// No B-device is attached (VBUS is driven into an empty port): the connect rules do not apply.
    BAbsent { t: Ps },
    /// An A-device connect (B-device pull-up seen after VBUS) was recognised.
    BConnected { t: Ps },
    /// An ADP probe measured the VBUS capacitance (nF); `side` is the probing device.
    AdpProbe { t: Ps, side: Side, cap_nf: u32 },
    /// An attached device with this VBUS capacitance (nF).
    DeviceAttached { t: Ps, cap_nf: u32 },
    /// The A-device starts / stops ADP probing.
    AdpStart { t: Ps },
}

pub struct OtgChecker {
    v: Vec<Violation<OtgRule>>,
    vbus_above: bool,
    below_since: Option<Ps>,
    se0_since: Option<Ps>,
    srp_pulse: Option<Ps>,
    srp_t: Option<Ps>,
    vbus_up_t: Option<Ps>,
    avbus_on_t: Option<Ps>,
    b_pull: bool,
    b_absent: bool,
    b_connected_t: Option<Ps>,
    svld_deadline: Option<Ps>,
    idle_since: Option<Ps>,
    hnp_enabled: bool,
    suspend_t: Option<Ps>,
    b_pull_off_t: Option<Ps>,
    a_pull_on_t: Option<Ps>,
    a_pull: bool,
    b_reset_pending: Option<Ps>,
    j_idle_since: Option<Ps>,
    last_probe: [Option<Ps>; 2],
    caps: [Vec<u32>; 2],
    change_deadline: [Option<(Ps, bool)>; 2],
    session_end_t: Option<Ps>,
    wait_bcon_t: Option<Ps>,
    pub srp_pulses: u32,
    pub hnps: u32,
    pub probes: u32,
    pub adp_changes: u32,
}

impl Default for OtgChecker {
    fn default() -> OtgChecker {
        OtgChecker::new()
    }
}

impl OtgChecker {
    pub fn new() -> OtgChecker {
        OtgChecker {
            v: Vec::new(),
            vbus_above: false,
            below_since: Some(0),
            se0_since: Some(0),
            srp_pulse: None,
            srp_t: None,
            vbus_up_t: None,
            avbus_on_t: None,
            b_pull: false,
            b_absent: false,
            b_connected_t: None,
            svld_deadline: None,
            idle_since: None,
            hnp_enabled: false,
            suspend_t: None,
            b_pull_off_t: None,
            a_pull_on_t: None,
            a_pull: false,
            b_reset_pending: None,
            j_idle_since: None,
            last_probe: [None, None],
            caps: [Vec::new(), Vec::new()],
            change_deadline: [None, None],
            session_end_t: None,
            wait_bcon_t: None,
            srp_pulses: 0,
            hnps: 0,
            probes: 0,
            adp_changes: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<OtgRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<OtgRule> {
        let mut r: Vec<OtgRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: OtgRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ev(&mut self, e: &OtgEv) {
        let t = ev_t(e);
        self.deadlines(t);
        match *e {
            OtgEv::Vbus { t, above } => {
                if above {
                    self.vbus_above = true;
                    self.below_since = None;
                    self.vbus_up_t = Some(t);
                    if let Some(a) = self.avbus_on_t.take()
                        && t - a > T_A_VBUS_RISE {
                            self.viol(OtgRule::VbusRise, t, format!("VBUS reached VOTG_SESS_VLD {} ps after the A-device drove it (100 ms)", t - a));
                        }
                    if !self.b_pull && !self.b_absent {
                        self.svld_deadline = Some(t + T_B_SVLD_BCON);
                    }
                    self.wait_bcon_t = Some(t);
                } else {
                    self.vbus_above = false;
                    self.below_since = Some(t);
                    self.svld_deadline = None;
                    self.session_end_t = Some(t);
                    self.wait_bcon_t = None;
                    self.hnp_enabled = false;
                    self.b_connected_t = None;
                }
            }
            OtgEv::AVbusOn { t } => {
                self.avbus_on_t = Some(t);
                if let Some(s) = self.srp_t.take()
                    && t - s > T_A_SRP_RSPNS {
                        self.viol(OtgRule::SrpResponse, t, format!("VBUS on {} ps after the SRP pulse (4.9 s)", t - s));
                    }
                self.check_change_deadline(Side::A, t);
            }
            OtgEv::Se0 { t, on } => {
                if on {
                    self.se0_since = self.se0_since.or(Some(t));
                } else {
                    self.se0_since = None;
                }
            }
            OtgEv::BPullup { t, on } => {
                if on {
                    self.b_pull = true;
                    self.svld_deadline = None;
                    if !self.vbus_above {
                        // an SRP data-line pulse
                        self.srp_pulse = Some(t);
                        self.srp_pulses += 1;
                        let below = self.below_since.map_or_else(Ps::default, |b| t.saturating_sub(b));
                        let se0 = self.se0_since.map_or_else(Ps::default, |s| t.saturating_sub(s));
                        if below < T_B_SSEND_SRP || se0 < T_B_SE0_SRP {
                            self.viol(OtgRule::SrpInitial, t, format!("SRP with VBUS low for {below} ps (1.5 s) and SE0 for {se0} ps (1 s)"));
                        }
                        self.check_change_deadline(Side::B, t);
                    }
                } else {
                    self.b_pull = false;
                    if let Some(s) = self.srp_pulse.take() {
                        let w = t - s;
                        if !(T_B_DATA_PLS_MIN..=T_B_DATA_PLS_MAX).contains(&w) {
                            self.viol(OtgRule::SrpPulse, s, format!("SRP pulse of {w} ps (5 - 10 ms)"));
                        }
                        self.srp_t = Some(s);
                    } else if self.hnp_enabled && self.suspend_t.is_some() {
                        // the B-device requests the host role
                        self.b_pull_off_t = Some(t);
                        self.hnps += 1;
                        if let Some(i) = self.idle_since {
                            let idle = t - i;
                            if !(T_B_AIDL_BDIS_MIN..=T_B_AIDL_BDIS_MAX).contains(&idle) {
                                self.viol(OtgRule::BIdleBdis, t, format!("HNP request after {idle} ps of bus idle (4 - 150 ms)"));
                            }
                        } else {
                            self.viol(OtgRule::BIdleBdis, t, "HNP request without a suspended bus".to_string());
                        }
                    }
                }
            }
            OtgEv::Idle { t, idle } => {
                if idle {
                    self.idle_since = Some(t);
                    self.suspend_t = Some(t);
                    self.j_idle_since = Some(t);
                } else {
                    self.idle_since = None;
                    self.j_idle_since = None;
                }
            }
            OtgEv::HnpEnabled { .. } => self.hnp_enabled = true,
            OtgEv::AResume { t } | OtgEv::AEndSession { t } => {
                if let (true, Some(s)) = (self.hnp_enabled, self.suspend_t)
                    && t - s < T_A_AIDL_BDIS {
                        self.viol(OtgRule::AIdleBdis, t, format!("A-device resumed / ended the session {} ps after it suspended the bus (200 ms)", t - s));
                    }
                if matches!(e, OtgEv::AEndSession { .. })
                    && let Some(w) = self.wait_bcon_t.take()
                        && self.b_connected_t.is_none() {
                            let d = t - w;
                            if !(T_A_WAIT_BCON_MIN..=T_A_WAIT_BCON_MAX).contains(&d) {
                                self.viol(OtgRule::WaitBcon, t, format!("A-device ended the session {d} ps after VBUS valid without a B-connect (1.1 - 30 s)"));
                            }
                        }
            }
            OtgEv::APullup { t, on } => {
                self.a_pull = on;
                if on {
                    self.a_pull_on_t = Some(t);
                    if let Some(s) = self.b_pull_off_t.take()
                        && t - s > T_A_BDIS_ACON {
                            self.viol(OtgRule::BdisAcon, t, format!("A-device pull-up {} ps after the SE0 of the HNP request (150 ms)", t - s));
                        }
                    self.b_reset_pending = Some(t);
                } else if let Some(j) = self.j_idle_since.take() {
                    let d = t - j;
                    if !(T_A_BIDL_ADIS_MIN..=T_A_BIDL_ADIS_MAX).contains(&d) {
                        self.viol(OtgRule::BidlAdis, t, format!("A-device pull-up off after {d} ps of idle J (155 - 200 ms)"));
                    }
                }
            }
            OtgEv::BReset { t } => {
                if let Some(a) = self.b_reset_pending.take() {
                    let d = t - a;
                    if !(T_B_ACON_DBNC..=T_B_ACON_BSE0).contains(&d) {
                        self.viol(OtgRule::AconReset, t, format!("B-device bus reset {d} ps after the A-device's pull-up (2.5 us - 150 ms)"));
                    }
                }
                self.j_idle_since = None;
            }
            OtgEv::Sample { t, side } => {
                let _ = side;
                if let Some(o) = self.b_pull_off_t
                    && t.saturating_sub(o) < T_LDIS_DSCHG {
                        self.viol(OtgRule::LdisDschg, t, format!("data line checked {} ps after the pull-up went off (25 us)", t.saturating_sub(o)));
                    }
            }
            OtgEv::SrpFailed { t } => {
                if let Some(s) = self.srp_t.take() {
                    let d = t - s;
                    if !(T_B_SRP_FAIL_MIN..=T_B_SRP_FAIL_MAX).contains(&d) {
                        self.viol(OtgRule::SrpFail, t, format!("SRP declared failed {d} ps after the pulse (5 - 6 s)"));
                    }
                }
            }
            OtgEv::HnpFailed { t } => {
                if let Some(s) = self.b_pull_off_t.take() {
                    let d = t - s;
                    if d < T_B_ASE0_BRST {
                        self.viol(OtgRule::Ase0Brst, t, format!("HNP declared failed after SE0 of {d} ps (155 ms)"));
                    }
                }
            }
            OtgEv::BAbsent { .. } => self.b_absent = true,
            OtgEv::BConnected { t } => {
                self.b_connected_t = Some(t);
                self.wait_bcon_t = None;
            }
            OtgEv::AdpStart { t } => {
                if let Some(e) = self.session_end_t.take()
                    && t - e > T_A_SSEND_PRB {
                        self.viol(OtgRule::SsendPrb, t, format!("ADP probing started {} ps after the session ended (100 ms)", t - e));
                    }
            }
            OtgEv::AdpProbe { t, side, cap_nf } => {
                self.probes += 1;
                let i = usize::from(side == Side::B);
                if let Some(p) = self.last_probe[i] {
                    let d = t - p;
                    let (lo, hi) = if side == Side::A { (T_A_ADP_PRB_MIN, T_A_ADP_PRB_MAX) } else { (T_B_ADP_PRB_MIN, T_B_ADP_PRB_MAX) };
                    if !(lo..=hi).contains(&d) {
                        self.viol(OtgRule::AdpPeriod, t, format!("{side:?}-device ADP probe {d} ps after the previous one ({lo} - {hi} ps)"));
                    }
                }
                self.last_probe[i] = Some(t);
                self.caps[i].push(cap_nf);
                let n = self.caps[i].len();
                if n >= 3 {
                    let diff = self.caps[i][n - 1].abs_diff(self.caps[i][n - 3]);
                    if diff > C_ADP_THR_MAX_NF {
                        self.adp_changes += 1;
                        let dl = if side == Side::A { T_A_VBUS_ATT } else { T_B_ADP_PRB_SRP };
                        if !matches!(self.change_deadline[i], Some((_, true))) {
                            self.change_deadline[i] = Some((t + dl, true));
                        }
                    } else if diff < C_ADP_THR_MIN_NF {
                        // below the threshold: must not start a session (judged when one starts)
                        if self.change_deadline[i].is_none() {
                            self.change_deadline[i] = Some((t + T_B_ADP_PRB_SRP, false));
                        }
                    }
                }
            }
            OtgEv::DeviceAttached { t, cap_nf } => {
                if !(C_RPB_MIN_NF..=C_RPB_MAX_NF).contains(&cap_nf) {
                    self.viol(OtgRule::DeviceCapacitance, t, format!("attached device with {cap_nf} nF on VBUS (1000 - 10000 nF)"));
                }
            }
        }
    }

    /// A session start (A: VBUS on, B: SRP) while an ADP change deadline of `side` is armed: a deadline of an ignored change (below
    /// CADP_THR min) must not be followed by one (a start after the deadline of a real change was already reported by `deadlines`).
    fn check_change_deadline(&mut self, side: Side, t: Ps) {
        let i = usize::from(side == Side::B);
        if let Some((_, must)) = self.change_deadline[i].take()
            && !must
        {
            self.viol(OtgRule::AdpChange, t, format!("{side:?}-device started a session on an ADP capacitance change below 200 nF"));
        }
    }

    fn deadlines(&mut self, t: Ps) {
        if let Some(dl) = self.svld_deadline
            && t > dl {
                self.svld_deadline = None;
                self.viol(OtgRule::SvldBcon, dl, "no D+ / D- assertion within 1 s of VBUS valid".to_string());
            }
        for i in 0..2 {
            if let Some((dl, true)) = self.change_deadline[i]
                && t > dl {
                    self.change_deadline[i] = None;
                    self.viol(OtgRule::AdpChange, dl, format!("{}-device did not start a session within the ADP change deadline", if i == 0 { "A" } else { "B" }));
                }
        }
    }

    /// Check an OTG descriptor (Table 6-1) the device returned.
    pub fn descriptor(&mut self, d: &[u8], t: Ps) {
        self.v.extend(check_descriptor(d, t));
    }

    pub fn finish(&mut self, t: Ps) {
        self.deadlines(t);
    }
}

fn ev_t(e: &OtgEv) -> Ps {
    match *e {
        OtgEv::Vbus { t, .. }
        | OtgEv::AVbusOn { t }
        | OtgEv::Se0 { t, .. }
        | OtgEv::BPullup { t, .. }
        | OtgEv::APullup { t, .. }
        | OtgEv::Idle { t, .. }
        | OtgEv::HnpEnabled { t }
        | OtgEv::AResume { t }
        | OtgEv::AEndSession { t }
        | OtgEv::BReset { t }
        | OtgEv::Sample { t, .. }
        | OtgEv::SrpFailed { t }
        | OtgEv::HnpFailed { t }
        | OtgEv::BAbsent { t }
        | OtgEv::BConnected { t }
        | OtgEv::AdpProbe { t, .. }
        | OtgEv::DeviceAttached { t, .. }
        | OtgEv::AdpStart { t } => t,
    }
}

/// Check an OTG descriptor (Table 6-1).
pub fn check_descriptor(d: &[u8], t: Ps) -> Vec<Violation<OtgRule>> {
    let mut v = Vec::new();
    let mut bad = |m: String| v.push(Violation { rule: OtgRule::OtgDescriptor, t, msg: m });
    if d.len() != 5 || d[0] != 5 || d[1] != 9 {
        bad(format!("OTG descriptor of {} bytes: bLength / type {:02x?}", d.len(), &d[..d.len().min(2)]));
        return v;
    }
    let a = d[2];
    if a & 0xF8 != 0 {
        bad(format!("bmAttributes {a:#04x}: D7..3 are reserved"));
    }
    if (a & 2 != 0 || a & 4 != 0) && a & 1 == 0 {
        bad(format!("bmAttributes {a:#04x}: HNP / ADP support without SRP support"));
    }
    if u16::from(d[3]) | (u16::from(d[4]) << 8) != 0x0200 {
        bad(format!("bcdOTG {:#06x} (0200H)", u16::from(d[3]) | (u16::from(d[4]) << 8)));
    }
    v
}
