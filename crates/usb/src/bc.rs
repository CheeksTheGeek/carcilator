// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! USB Battery Charging 1.2 (with the errata of 2012-03-15) charger detection: Data Contact Detect, Primary and Secondary Detection of a
//! portable device (PD) attached to an SDP, a CDP or a DCP, as digital events. Analog quantities are "defined here" as comparator
//! outcomes: `dp_low` is "D+ below VLGC", `dm_above` / `dp_above` is "D- / D+ above VDAT_REF" (0.25 - 0.4 V, Table 5-1); the sources and
//! sinks (IDP_SRC 7 - 13 uA, RDM_DWN 14.25 - 24.8 kohm, VDP_SRC / VDM_SRC 0.5 - 0.7 V, IDM_SINK / IDP_SINK 25 - 175 uA) are on / off events.
//!
//! Source: `BC1.2_plus_errata_2012-3-15`: 3.2 (detection), 3.4 (timing: Figures 3-16 to 3-19), Table 5-5. The connect timing of the PD
//! (TSVLD_CON_PWD) is checked by [`crate::connect`] (the Connect Timing ECN), which the bench runs alongside.
//!
//! Also here: [`BcDevice`], the PD's "Good Battery Algorithm" (Figure 3-15) as a tick model (1 ms per tick), the Rust twin of
//! `rtl/usb2x_ref/bc_pd.sv`.

use crate::{Ps, Violation};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;

/// TDCD_DBNC (Table 5-5): D+ low for 10 ms means the data pins made contact.
pub const T_DCD_DBNC: Ps = 10 * MS;
/// TDCD_TIMEOUT (Table 5-5): 300 - 900 ms.
pub const T_DCD_TIMEOUT_MIN: Ps = 300 * MS;
pub const T_DCD_TIMEOUT_MAX: Ps = 900 * MS;
/// TVDPSRC_ON, TVDMSRC_ON: 40 ms (minimum) before the PD may check D- / D+.
pub const T_VDPSRC_ON: Ps = 40 * MS;
pub const T_VDMSRC_ON: Ps = 40 * MS;
/// TVDMSRC_EN, TVDMSRC_DIS: a CDP enables / removes VDM_SRC within 20 ms.
pub const T_VDMSRC_EN: Ps = 20 * MS;
pub const T_VDMSRC_DIS: Ps = 20 * MS;
/// TCON_IDPSNK_DIS: a CDP disables IDP_SINK within 10 ms of detecting the connect.
pub const T_CON_IDPSNK_DIS: Ps = 10 * MS;
/// TCP_VDM_EN (200 ms): a PD waits at least this long between disconnecting and restarting the detection (4.6.3).
pub const T_RESTART_WAIT: Ps = 200 * MS;
/// TSVLD_CON_PWD: a PD attached to a DCP enables VDP_SRC or pulls D+ high within 1 s of attach (3.2.4).
pub const T_SVLD_CON_PWD: Ps = 1_000 * MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortKind {
    Sdp,
    Cdp,
    Dcp,
}

rule_enum! {
    /// A battery charging detection rule.
    pub enum BcRule {
        DcdDebounce => ("BC-1", "BC 1.2 3.2.3.1, 3.4.1 (TDCD_DBNC 10 ms), Figures 3-16, 3-17", "after Data Contact Detect the PD starts Primary Detection (VDP_SRC) only when D+ has been low for 10 ms, or when TDCD_TIMEOUT has run out"),
        DcdTimeout => ("BC-2", "BC 1.2 3.2.3.1, Table 5-5 (TDCD_TIMEOUT 300 - 900 ms), Figure 3-18", "when no data contact is detected the PD waits at least 300 ms and at most 900 ms from VBUS valid before Primary Detection"),
        PrimaryOn => ("BC-3", "BC 1.2 3.2.4, 3.4.2 (TVDPSRC_ON 40 ms)", "the PD checks D- no earlier than 40 ms after enabling VDP_SRC"),
        SecondaryOn => ("BC-4", "BC 1.2 3.2.5, 3.4.2 (TVDMSRC_ON 40 ms)", "the PD checks D+ no earlier than 40 ms after enabling VDM_SRC"),
        CdpEnable => ("BC-5", "BC 1.2 3.4.2 (TVDMSRC_EN 20 ms), 3.2.4.2", "a CDP enables VDM_SRC on D- within 20 ms of D+ going above VDAT_REF"),
        CdpDisable => ("BC-6", "BC 1.2 3.4.2 (TVDMSRC_DIS 20 ms), 3.2.4.2", "a CDP removes VDM_SRC within 20 ms of D+ going below VDAT_REF"),
        SinkDisable => ("BC-7", "BC 1.2 3.4.2 (TCON_IDPSNK_DIS 10 ms)", "a CDP disables IDP_SINK within 10 ms of detecting the connect of the PD"),
        SourceExclusive => ("BC-8", "BC 1.2 3.2.5 (\"the PD shall disable VDP_SRC, enable VDM_SRC\")", "the PD never drives VDP_SRC and VDM_SRC at the same time during detection"),
        DcpKeepsDp => ("BC-9", "BC 1.2 3.2 (\"when a PD is attached to a DCP, it shall maintain D+ greater than VDAT_REF while VBUS is asserted\"), 3.2.4", "from the moment Secondary Detection finds a DCP, D+ stays above VDAT_REF (VDM_SRC, VDP_SRC or the D+ pull-up on, with no gap) until VBUS drops; the 1 s connect deadline of the PD is rule USB-C1"),
        Classify => ("BC-10", "BC 1.2 Figure 3-15 (Good Battery Algorithm)", "the PD classifies the port from its comparisons: D- below VDAT_REF at Primary Detection is an SDP, D+ above VDAT_REF at Secondary Detection a DCP, below it a CDP"),
        RestartWait => ("BC-11", "BC 1.2 4.6.3 (TCP_VDM_EN)", "a PD that disconnected waits at least 200 ms before it restarts the charger detection process"),
        SecondaryOrder => ("BC-12", "BC 1.2 3.2 (Figure 3-15: Secondary Detection after a positive Primary Detection)", "Secondary Detection starts only after a Primary Detection that saw a charging port (D- above VDAT_REF)"),
    }
}

/// Events (times in ps). `on` events are the PD's actions, the comparators the lines it observes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BcEv {
    Vbus { t: Ps, valid: bool },
    /// IDP_SRC and RDM_DWN (Data Contact Detect) on / off.
    Dcd { t: Ps, on: bool },
    /// VDP_SRC and IDM_SINK (Primary Detection).
    Vdp { t: Ps, on: bool },
    /// VDM_SRC and IDP_SINK (Secondary Detection).
    Vdm { t: Ps, on: bool },
    /// D+ below VLGC (as the PD's comparator reports it).
    DpLow { t: Ps, low: bool },
    /// The PD compares D- (primary, `hi` = above VDAT_REF) / D+ (secondary).
    SampleDm { t: Ps, hi: bool },
    SampleDp { t: Ps, hi: bool },
    /// The PD declares the port type.
    Declare { t: Ps, kind: PortKind },
    /// The PD pulls D+ up (connect) / releases it (disconnect).
    Pullup { t: Ps, on: bool },
    /// Charging port side: D+ above VDAT_REF as the port sees it; the port's VDM_SRC on D- and IDP_SINK.
    PortDpAbove { t: Ps, above: bool },
    PortVdm { t: Ps, on: bool },
    PortIdpSink { t: Ps, on: bool },
}

/// The checker.
pub struct BcChecker {
    v: Vec<Violation<BcRule>>,
    vbus_t: Option<Ps>,
    dcd_t: Option<Ps>,
    low_since: Option<Ps>,
    contact: bool,
    vdp_t: Option<Ps>,
    vdm_t: Option<Ps>,
    primary_hi: Option<bool>,
    primary_seen: bool,
    secondary_hi: Option<bool>,
    pull_off_t: Option<Ps>,
    declared: Option<PortKind>,
    dp_above_t: Option<Ps>,
    dp_below_t: Option<Ps>,
    port_vdm_on: bool,
    connect_t: Option<Ps>,
    sink_on: bool,
    dcp_found: bool,
    vdp_on: bool,
    vdm_on: bool,
    pull_on: bool,
    gap_start: Option<Ps>,
    pub detections: u32,
    pub declares: u32,
    pub restarts: u32,
}

impl Default for BcChecker {
    fn default() -> BcChecker {
        BcChecker::new()
    }
}

impl BcChecker {
    pub fn new() -> BcChecker {
        BcChecker {
            v: Vec::new(),
            vbus_t: None,
            dcd_t: None,
            low_since: None,
            contact: false,
            vdp_t: None,
            vdm_t: None,
            primary_hi: None,
            primary_seen: false,
            secondary_hi: None,
            pull_off_t: None,
            declared: None,
            dp_above_t: None,
            dp_below_t: None,
            port_vdm_on: false,
            connect_t: None,
            sink_on: false,
            dcp_found: false,
            vdp_on: false,
            vdm_on: false,
            pull_on: false,
            gap_start: None,
            detections: 0,
            declares: 0,
            restarts: 0,
        }
    }

    pub fn violations(&self) -> &[Violation<BcRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<BcRule> {
        let mut r: Vec<BcRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: BcRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    pub fn ev(&mut self, e: &BcEv) {
        match *e {
            BcEv::Vbus { t, valid } => {
                if valid {
                    self.vbus_t = Some(t);
                } else {
                    *self = BcChecker { v: std::mem::take(&mut self.v), detections: self.detections, declares: self.declares, restarts: self.restarts, ..BcChecker::new() };
                }
            }
            BcEv::Dcd { t, on } => {
                if on {
                    // restarting the detection: the wait since the PD disconnected
                    if let Some(p) = self.pull_off_t.take() {
                        self.restarts += 1;
                        if t - p < T_RESTART_WAIT {
                            self.viol(BcRule::RestartWait, t, format!("detection restarted {} ps after the disconnect (200 ms)", t - p));
                        }
                    }
                    if self.restarts > 0 && self.pull_off_t.is_none() && self.detections > 0 {
                        self.vbus_t = Some(t);
                    }
                    self.dcd_t = Some(t);
                    self.contact = false;
                    self.low_since = None;
                    self.primary_seen = false;
                    self.primary_hi = None;
                    self.secondary_hi = None;
                    self.declared = None;
                    self.detections += 1;
                }
            }
            BcEv::DpLow { t, low } => {
                if self.dcd_t.is_some() && !self.contact {
                    if low {
                        self.low_since = self.low_since.or(Some(t));
                    } else {
                        self.low_since = None;
                    }
                }
            }
            BcEv::Vdp { t, on } => {
                self.vdp_on = on;
                self.gap_track(t);
                if on {
                    // Primary Detection starts: contact debounced or timed out
                    if let Some(d) = self.dcd_t {
                        let contact_ok = self.low_since.is_some_and(|s| t - s >= T_DCD_DBNC);
                        let waited = t - self.vbus_t.unwrap_or(d);
                        if contact_ok {
                            self.contact = true;
                        } else if self.low_since.is_some() {
                            // data contact seen but not for 10 ms: only a timed-out DCD may go on
                            if waited < T_DCD_TIMEOUT_MIN {
                                self.viol(BcRule::DcdDebounce, t, format!("Primary Detection with D+ low for {} ps (10 ms) {waited} ps after VBUS valid", t - self.low_since.unwrap_or(t)));
                            }
                        } else if !(T_DCD_TIMEOUT_MIN..=T_DCD_TIMEOUT_MAX).contains(&waited) {
                            self.viol(BcRule::DcdTimeout, t, format!("no data contact and Primary Detection {waited} ps after VBUS valid (TDCD_TIMEOUT 300 - 900 ms)"));
                        }
                    }
                    if self.vdm_t.is_some() {
                        self.viol(BcRule::SourceExclusive, t, "VDP_SRC enabled while VDM_SRC is on".to_string());
                    }
                    self.vdp_t = Some(t);
                    self.primary_seen = false;
                } else {
                    self.vdp_t = None;
                }
            }
            BcEv::Vdm { t, on } => {
                self.vdm_on = on;
                self.gap_track(t);
                if on {
                    if self.vdp_t.is_some() {
                        self.viol(BcRule::SourceExclusive, t, "VDM_SRC enabled while VDP_SRC is on".to_string());
                    }
                    if self.primary_hi != Some(true) {
                        self.viol(BcRule::SecondaryOrder, t, format!("Secondary Detection after a Primary Detection result of {:?}", self.primary_hi));
                    }
                    self.vdm_t = Some(t);
                } else {
                    self.vdm_t = None;
                }
            }
            BcEv::SampleDm { t, hi } => {
                if let Some(s) = self.vdp_t {
                    if t - s < T_VDPSRC_ON {
                        self.viol(BcRule::PrimaryOn, t, format!("D- checked {} ps after VDP_SRC was enabled (40 ms)", t - s));
                    }
                }
                self.primary_hi = Some(hi);
                self.primary_seen = true;
            }
            BcEv::SampleDp { t, hi } => {
                if let Some(s) = self.vdm_t {
                    if t - s < T_VDMSRC_ON {
                        self.viol(BcRule::SecondaryOn, t, format!("D+ checked {} ps after VDM_SRC was enabled (40 ms)", t - s));
                    }
                }
                self.secondary_hi = Some(hi);
                if hi {
                    self.dcp_found = true;
                    self.gap_track(t);
                }
            }
            BcEv::Declare { t, kind } => {
                self.declares += 1;
                let want = match (self.primary_hi, self.secondary_hi) {
                    (Some(false), _) => Some(PortKind::Sdp),
                    (Some(true), Some(true)) => Some(PortKind::Dcp),
                    (Some(true), Some(false)) => Some(PortKind::Cdp),
                    _ => None,
                };
                if want != Some(kind) {
                    self.viol(BcRule::Classify, t, format!("declared {kind:?}, the comparisons (D- {:?}, D+ {:?}) say {want:?}", self.primary_hi, self.secondary_hi));
                }
                self.declared = Some(kind);
            }
            BcEv::Pullup { t, on } => {
                self.pull_on = on;
                self.gap_track(t);
                if on {
                    self.connect_t = Some(t);
                } else {
                    // a PD that disconnects to detect again may let D+ fall (4.6.3)
                    self.pull_off_t = Some(t);
                    self.connect_t = None;
                    self.dcp_found = false;
                    self.gap_start = None;
                }
            }
            BcEv::PortDpAbove { t, above } => {
                if above {
                    self.dp_above_t = Some(t);
                    self.dp_below_t = None;
                } else {
                    self.dp_below_t = Some(t);
                    self.dp_above_t = None;
                }
            }
            BcEv::PortVdm { t, on } => {
                if on {
                    if let Some(a) = self.dp_above_t {
                        if t - a > T_VDMSRC_EN {
                            self.viol(BcRule::CdpEnable, t, format!("CDP VDM_SRC {} ps after D+ went above VDAT_REF (20 ms)", t - a));
                        }
                    }
                    self.port_vdm_on = true;
                    self.dp_above_t = None;
                } else {
                    if let Some(b) = self.dp_below_t {
                        if t - b > T_VDMSRC_DIS {
                            self.viol(BcRule::CdpDisable, t, format!("CDP VDM_SRC removed {} ps after D+ went below VDAT_REF (20 ms)", t - b));
                        }
                    }
                    self.port_vdm_on = false;
                    self.dp_below_t = None;
                }
            }
            BcEv::PortIdpSink { t, on } => {
                self.sink_on = on;
                if !on {
                    if let Some(c) = self.connect_t {
                        if t > c && t - c > T_CON_IDPSNK_DIS {
                            self.viol(BcRule::SinkDisable, t, format!("CDP IDP_SINK removed {} ps after the connect (10 ms)", t - c));
                        }
                    }
                }
            }
        }
    }

    /// D+ is held above VDAT_REF while a DCP is attached: a gap with none of VDM_SRC, VDP_SRC and the pull-up on is rule BC-9.
    fn gap_track(&mut self, t: Ps) {
        if !self.dcp_found {
            return;
        }
        let held = self.vdp_on || self.vdm_on || self.pull_on;
        if !held && self.gap_start.is_none() {
            self.gap_start = Some(t);
        } else if held {
            if let Some(g) = self.gap_start.take() {
                if t > g {
                    self.viol(BcRule::DcpKeepsDp, g, format!("D+ not held above VDAT_REF for {} ps after a DCP was found", t - g));
                }
            }
        }
    }

    /// End of the run.
    pub fn finish(&mut self, t: Ps) {
        if let Some(g) = self.gap_start.take() {
            if t > g {
                self.viol(BcRule::DcpKeepsDp, g, format!("D+ not held above VDAT_REF for {} ps after a DCP was found", t - g));
            }
        }
        if let (Some(c), true) = (self.connect_t, self.sink_on) {
            if t > c + T_CON_IDPSNK_DIS {
                self.viol(BcRule::SinkDisable, c + T_CON_IDPSNK_DIS, "the CDP never disabled IDP_SINK after the connect".to_string());
            }
        }
        if let Some(a) = self.dp_above_t {
            if t > a + T_VDMSRC_EN && self.declared.is_none() {
                // a CDP that never answered is judged by the PD's classification
            }
        }
    }
}

// ------------------------------------------------------------------------------------------------------------------------------
// The PD's detection algorithm as a tick model (1 ms per tick).
// ------------------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BcIn {
    pub vbus: bool,
    pub dp_low: bool,
    pub dm_above: bool,
    pub dp_above: bool,
    pub configured: bool,
    pub idle: bool,
    pub restart: bool,
}

impl BcIn {
    pub fn from_word(w: u32) -> BcIn {
        BcIn { vbus: w & 1 != 0, dp_low: w & 2 != 0, dm_above: w & 4 != 0, dp_above: w & 8 != 0, configured: w & 0x10 != 0, idle: w & 0x20 != 0, restart: w & 0x40 != 0 }
    }
    pub fn to_word(&self) -> u32 {
        u32::from(self.vbus) | (u32::from(self.dp_low) << 1) | (u32::from(self.dm_above) << 2) | (u32::from(self.dp_above) << 3) | (u32::from(self.configured) << 4) | (u32::from(self.idle) << 5) | (u32::from(self.restart) << 6)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BcOut {
    pub dcd: bool,
    pub vdp: bool,
    pub vdm: bool,
    pub pullup: bool,
    pub decl_v: bool,
    /// 1 SDP, 2 CDP, 3 DCP
    pub decl: u8,
    /// 0 ISUSP, 1 unit load, 2 five unit loads (configured)
    pub draw: u8,
    pub sample_dm: bool,
    pub sample_dp: bool,
}

impl BcOut {
    pub fn to_word(&self) -> u32 {
        u32::from(self.dcd) | (u32::from(self.vdp) << 1) | (u32::from(self.vdm) << 2) | (u32::from(self.pullup) << 3) | (u32::from(self.decl_v) << 4) | (u32::from(self.decl & 3) << 5) | (u32::from(self.draw & 3) << 7) | (u32::from(self.sample_dm) << 9) | (u32::from(self.sample_dp) << 10)
    }
    pub fn from_word(w: u32) -> BcOut {
        BcOut { dcd: w & 1 != 0, vdp: w & 2 != 0, vdm: w & 4 != 0, pullup: w & 8 != 0, decl_v: w & 0x10 != 0, decl: ((w >> 5) & 3) as u8, draw: ((w >> 7) & 3) as u8, sample_dm: w & 0x200 != 0, sample_dp: w & 0x400 != 0 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Off,
    Dcd,
    Prim,
    Sec,
    Decide,
    Connect,
    Up,
    Wait,
}

/// The PD (a Good Battery Algorithm of Figure 3-15). Faults: 1 contact debounce of 5 ms (BC-1), 2 DCD timeout 100 ms (BC-2), 3 primary
/// check after 20 ms (BC-3), 4 secondary check after 20 ms (BC-4), 5 VDP_SRC stays on in Secondary Detection (BC-8), 6 a DCP loses D+ between
/// Secondary Detection and the connect (BC-9), 7 wrong classification (BC-10), 8 restart after 100 ms (BC-11), 9 Secondary Detection also for an
/// SDP (BC-12), 10 connect after 1.2 s (USB-C1), 11 five unit loads before the host configured the device (USB-C5), 12 unit load from VBUS valid on (more than 100 ms before the connect after a slow DCD, USB-C3), 13 no drop to suspend current (USB-C6).
#[derive(Clone, Debug)]
pub struct BcDevice {
    pub fault: u8,
    st: St,
    cnt: u64,
    low: u64,
    since_vbus: u64,
    kind: u8,
    primary_hi: bool,
    susp_cnt: u64,
    prev_restart: bool,
}

impl BcDevice {
    pub fn new(fault: u8) -> BcDevice {
        BcDevice { fault, st: St::Off, cnt: 0, low: 0, since_vbus: 0, kind: 0, primary_hi: false, susp_cnt: 0, prev_restart: false }
    }

    pub fn tick(&mut self, i: &BcIn) -> BcOut {
        let f = self.fault;
        let mut o = BcOut::default();
        if i.vbus {
            self.since_vbus += 1;
        } else {
            self.since_vbus = 0;
        }
        // Moore outputs
        match self.st {
            St::Dcd => o.dcd = true,
            St::Prim => o.vdp = true,
            St::Sec => {
                o.vdm = true;
                o.vdp = f == 5;
            }
            St::Decide | St::Connect | St::Up => {
                o.vdp = self.kind == 3 && f != 6;
            }
            _ => {}
        }
        o.pullup = matches!(self.st, St::Up);
        o.draw = match self.st {
            St::Up if i.idle && self.susp_cnt > 2 && f != 13 => 0,
            St::Up if i.configured => 2,
            St::Up if f == 11 => 2,
            St::Up => 1,
            St::Dcd | St::Prim | St::Sec | St::Connect | St::Decide if f == 12 => 1,
            _ => 0,
        };
        // transitions
        let dbnc = if f == 1 { 5 } else { 12 };
        let timeout = if f == 2 { 100 } else { 600 };
        match self.st {
            St::Off => {
                if i.vbus {
                    self.st = St::Dcd;
                    self.cnt = 0;
                    self.low = 0;
                }
            }
            St::Dcd => {
                self.cnt += 1;
                self.low = if i.dp_low { self.low + 1 } else { 0 };
                if self.low >= dbnc || self.cnt >= timeout {
                    self.st = St::Prim;
                    self.cnt = 0;
                }
            }
            St::Prim => {
                self.cnt += 1;
                if self.cnt >= if f == 3 { 20 } else { 45 } {
                    o.sample_dm = true;
                    self.primary_hi = i.dm_above;
                    self.cnt = 0;
                    self.st = if i.dm_above || f == 9 { St::Sec } else { St::Decide };
                    if !i.dm_above {
                        self.kind = 1;
                    }
                }
            }
            St::Sec => {
                self.cnt += 1;
                if self.cnt >= if f == 4 { 20 } else { 45 } {
                    o.sample_dp = true;
                    self.kind = if i.dp_above { 3 } else { 2 };
                    if !self.primary_hi {
                        self.kind = 1;
                    }
                    self.cnt = 0;
                    self.st = St::Decide;
                }
            }
            St::Decide => {
                o.decl_v = true;
                o.decl = if f == 7 && self.kind == 2 { 3 } else { self.kind };
                self.cnt = 0;
                self.st = St::Connect;
            }
            St::Connect => {
                self.cnt += 1;
                let ready = if f == 10 { self.since_vbus >= 1_200 } else { self.cnt >= 3 };
                if ready {
                    self.st = St::Up;
                    self.susp_cnt = 0;
                }
            }
            St::Up => {
                self.susp_cnt = if i.idle { self.susp_cnt + 1 } else { 0 };
                if i.restart && !self.prev_restart {
                    self.st = St::Wait;
                    self.cnt = 0;
                }
            }
            St::Wait => {
                self.cnt += 1;
                if self.cnt >= if f == 8 { 100 } else { 210 } {
                    self.st = St::Dcd;
                    self.cnt = 0;
                    self.low = 0;
                }
            }
        }
        if !i.vbus {
            self.st = St::Off;
        }
        self.prev_restart = i.restart;
        o
    }
}
