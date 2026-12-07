// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! On-The-Go and Embedded Host Supplement to the USB Revision 3.0 Specification, revision 1.1 (2012-05-10): what it adds to a USB 3.x link. The role swap protocol (RSP, 5.4: the
//! HOST_ROLE_REQUEST device notification, SET_FEATURE(NTF_HOST_REL), a Warm Reset), the OTG descriptor with its RSP bit and release number (5.1), the two feature selectors (5.2) and the
//! RSP timers (Table 5-4) are digital and specified and are modelled here at the event level (`RspChecker`, `check_otg_descriptor`, rules `OTG3-1 .. OTG3-5`); the HNP, SRP and ADP
//! protocols are those of OTG 2.0 over the USB 2.0 pins (`crates/usb`), the connector / cable / electrical chapters and the A-device and B-device state diagrams (chapter 6, internal
//! to the OTG controller) are not link behaviour. `docs/ref/usb3/otg3.md` lists every section.

use periph::{rule_enum, Violation};

rule_enum! {
    /// An OTG / EH 3.0 rule.
    pub enum OtgRule {
        Descriptor => ("OTG3-1", "OTG3 5.1, Table 5-1", "the OTG descriptor is 5 bytes, type 9, bmAttributes D7..4 zero, bcdOTG 0300H for an SS-OTG, SSPC-OTG or SRP / ADP capable SS-PO device"),
        RoleRequest => ("OTG3-2", "OTG3 5.5, Table 5-5", "a HOST_ROLE_REQUEST device notification has Notification Type 4, an RSP Phase of 01b (INITIATE) or 10b (CONFIRM) and zero reserved fields"),
        RspEnabled => ("OTG3-3", "OTG3 5.2.2", "a B-device issues a HOST_ROLE_REQUEST only after the A-device enabled RSP with SET_FEATURE(B3_RSP_ENABLE), and a device that is not RSP capable STALLs that request"),
        RspOrder => ("OTG3-4", "OTG3 5.4.1", "the role swap runs INITIATE (device notification), SET_FEATURE(NTF_HOST_REL), CONFIRM (device notification), Warm Reset, in that order"),
        RspTiming => ("OTG3-5", "OTG3 5.4.3, Table 5-4", "TRSP_ENABLE 2 s from the configuration to SET_FEATURE(B3_RSP_ENABLE), TRSP_ACK 2 s from INITIATE to SET_FEATURE(NTF_HOST_REL), TRSP_CNF 100 ms from the SET_FEATURE to CONFIRM, TRSP_WRST 100 ms from CONFIRM to the Warm Reset"),
    }
}

/// An error in an OTG descriptor (`None`: it is right).
pub fn check_otg_descriptor(d: &[u8], rsp_or_srp_or_adp_device: bool) -> Option<String> {
    if d.len() != 5 || d[0] != 5 || d[1] != 9 {
        return Some(format!("OTG descriptor {d:02x?}: 5 bytes, bLength 5, type 9"));
    }
    if d[2] & 0xf0 != 0 {
        return Some(format!("bmAttributes {:02x}: D7..4 are reserved", d[2]));
    }
    if rsp_or_srp_or_adp_device && u16::from_le_bytes([d[3], d[4]]) != 0x0300 {
        return Some(format!("bcdOTG {:04x}, 0300H for an OTG 3.0 device", u16::from_le_bytes([d[3], d[4]])));
    }
    None
}

/// The events of the role swap protocol as the link shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ev {
    /// The B-device was configured.
    Configured,
    /// SET_FEATURE(B3_RSP_ENABLE) to the B-device; `ok` = it answered, `false` = it STALLed.
    SetB3RspEnable { ok: bool, device_rsp_capable: bool },
    /// SET_FEATURE(NTF_HOST_REL).
    SetNtfHostRel,
    /// A HOST_ROLE_REQUEST device notification: the notification type, the RSP Phase and whether the reserved fields are zero.
    HostRoleRequest { ntype: u8, phase: u8, reserved_zero: bool },
    /// A Warm Reset started by the downstream port.
    WarmReset,
}

const MS: u64 = 1_000_000_000;
pub const T_RSP_ENABLE: u64 = 2_000 * MS;
pub const T_RSP_ACK: u64 = 2_000 * MS;
pub const T_RSP_CNF: u64 = 100 * MS;
pub const T_RSP_WRST: u64 = 100 * MS;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Step {
    Idle,
    Initiated(u64),
    Released(u64),
    Confirmed(u64),
}

/// Rules `OTG3-2 .. OTG3-5` over the events of a role swap (times in ps).
pub struct RspChecker {
    pub v: Vec<Violation<OtgRule>>,
    step: Step,
    configured: Option<u64>,
    enabled: bool,
    /// The Table 5-4 times are divided by this (scaled Carcilator runs, `+USB3_OTG_SCALE`: **defined here**, as the `quick` configuration scales Rx.Detect.Quiet).
    scale: u64,
}

impl Default for RspChecker {
    fn default() -> Self {
        RspChecker::new()
    }
}

impl RspChecker {
    pub fn new() -> RspChecker {
        RspChecker { v: Vec::new(), step: Step::Idle, configured: None, enabled: false, scale: 1 }
    }
    /// A checker whose Table 5-4 and error timer times are divided by `scale`.
    pub fn with_scale(scale: u64) -> RspChecker {
        RspChecker { scale: scale.max(1), ..RspChecker::new() }
    }
    pub fn rule_set(&self) -> Vec<&'static str> {
        let mut s: Vec<&'static str> = self.v.iter().map(|v| v.rule.id()).collect();
        s.sort_unstable();
        s.dedup();
        s
    }
    fn flag(&mut self, rule: OtgRule, t: u64, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }
    pub fn ev(&mut self, t: u64, e: Ev) {
        match e {
            Ev::Configured => self.configured = Some(t),
            Ev::SetB3RspEnable { ok, device_rsp_capable } => {
                if let Some(c) = self.configured {
                    if t > c + T_RSP_ENABLE / self.scale {
                        self.flag(OtgRule::RspTiming, t, format!("SET_FEATURE(B3_RSP_ENABLE) {} ms after the configuration (TRSP_ENABLE 2 s)", (t - c) / MS));
                    }
                }
                if ok != device_rsp_capable {
                    self.flag(OtgRule::RspEnabled, t, if ok { "a device that is not RSP capable accepted B3_RSP_ENABLE".into() } else { "an RSP capable device STALLed B3_RSP_ENABLE".into() });
                }
                if ok {
                    self.enabled = true;
                }
            }
            Ev::HostRoleRequest { ntype, phase, reserved_zero } => {
                if ntype != 4 || !matches!(phase, 1 | 2) || !reserved_zero {
                    self.flag(OtgRule::RoleRequest, t, format!("HOST_ROLE_REQUEST type {ntype} phase {phase} reserved zero {reserved_zero}"));
                }
                if !self.enabled {
                    self.flag(OtgRule::RspEnabled, t, "HOST_ROLE_REQUEST although RSP was not enabled".into());
                }
                match (phase, self.step) {
                    (1, _) => self.step = Step::Initiated(t),
                    (2, Step::Released(t1)) => {
                        if t > t1 + T_RSP_CNF / self.scale {
                            self.flag(OtgRule::RspTiming, t, format!("CONFIRM {} ms after SET_FEATURE(NTF_HOST_REL) (TRSP_CNF 100 ms)", (t - t1) / MS));
                        }
                        self.step = Step::Confirmed(t);
                    }
                    (2, _) => {
                        self.flag(OtgRule::RspOrder, t, "CONFIRM without SET_FEATURE(NTF_HOST_REL) after INITIATE".into());
                        self.step = Step::Confirmed(t);
                    }
                    _ => {}
                }
            }
            Ev::SetNtfHostRel => match self.step {
                Step::Initiated(t0) => {
                    if t > t0 + T_RSP_ACK / self.scale {
                        self.flag(OtgRule::RspTiming, t, format!("SET_FEATURE(NTF_HOST_REL) {} ms after INITIATE (TRSP_ACK 2 s)", (t - t0) / MS));
                    }
                    self.step = Step::Released(t);
                }
                _ => self.flag(OtgRule::RspOrder, t, "SET_FEATURE(NTF_HOST_REL) without INITIATE".into()),
            },
            Ev::WarmReset => {
                if let Step::Confirmed(t0) = self.step {
                    if t > t0 + T_RSP_WRST / self.scale {
                        self.flag(OtgRule::RspTiming, t, format!("Warm Reset {} ms after CONFIRM (TRSP_WRST 100 ms)", (t - t0) / MS));
                    }
                    self.step = Step::Idle;
                }
            }
        }
    }
    /// Time has reached `t`: the steps that are due.
    pub fn advance(&mut self, t: u64) {
        match self.step {
            Step::Initiated(t0) if t > t0 + (T_RSP_ACK + 1_000 * MS) / self.scale => {
                self.flag(OtgRule::RspTiming, t, "no SET_FEATURE(NTF_HOST_REL) after INITIATE (TRSP_ACK 2 s, the device's TRSP_ACK_ERR 3 s)".into());
                self.step = Step::Idle;
            }
            Step::Released(t0) if t > t0 + 200 * MS / self.scale => {
                self.flag(OtgRule::RspTiming, t, "no CONFIRM after SET_FEATURE(NTF_HOST_REL) (TRSP_CNF 100 ms, TRSP_CNF_ERR 200 ms)".into());
                self.step = Step::Idle;
            }
            Step::Confirmed(t0) if t > t0 + 200 * MS / self.scale => {
                self.flag(OtgRule::RspTiming, t, "no Warm Reset after CONFIRM (TRSP_WRST 100 ms, TRSP_WRST_ERR 200 ms)".into());
                self.step = Step::Idle;
            }
            _ => {}
        }
    }
}

/// What a section of the supplement is to the models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Modelled,
    /// OTG 2.0 over the USB 2.0 pins (`crates/usb`, rules `OTG-n`) or an existing USB 3.x rule.
    Reused,
    /// Digital and specified, not modelled: the note says why.
    Gap,
    /// Electrical, connectors, cables: no link behaviour.
    Phys,
    Info,
}

pub struct Section {
    pub key: &'static str,
    pub title: &'static str,
    pub class: Class,
    pub rules: &'static [&'static str],
    pub note: &'static str,
}

macro_rules! sec {
    ($k:expr, $t:expr, $c:expr, [$($r:expr),*], $n:expr) => {
        Section { key: $k, title: $t, class: $c, rules: &[$($r),*], note: $n }
    };
}

/// Every numbered section of the supplement (the dotted headings are checked against the extract by `tests/otg3.rs`).
pub const SECTIONS: &[Section] = &[
    sec!("1", "Introduction", Class::Info, [], "scope: SS-OTG, SSPC-OTG, SS-PO and SS-EH devices"),
    sec!("1.1", "Overview", Class::Info, [], "device types and what the supplement adds to USB 3.0"),
    sec!("1.2", "Related Documents", Class::Info, [], "references"),
    sec!("1.3", "Terminology", Class::Info, [], "shall / should"),
    sec!("1.4", "Acronyms and Terms", Class::Info, [], "definitions"),
    sec!("2", "OTG and EH key features", Class::Info, [], "chapter heading"),
    sec!("2.1", "Connectors, cable assemblies and cable adapters", Class::Phys, [], "Micro-AB receptacle, the USB 3.0 Micro plugs and adapters: mechanical"),
    sec!("2.1.1", "SS-OTG and SSPC-OTG Devices", Class::Phys, [], "connector requirements"),
    sec!("2.1.2", "SS-PO Devices", Class::Phys, [], "connector requirements"),
    sec!("2.1.3", "SS-EH Devices", Class::Phys, [], "connector requirements"),
    sec!("2.2", "Support for USB 3.0 and 2.0", Class::Info, [], "an OTG device supports SuperSpeed and USB 2.0 signalling on the same connector"),
    sec!("2.3", "Symmetry", Class::Info, [], "either device may act as host or peripheral after a role swap"),
    sec!("2.4", "Protocols", Class::Info, [], "overview of RSP, HNP, SRP and ADP"),
    sec!("2.4.1", "USB 3.0 based Role Swap Protocol (RSP)", Class::Modelled, ["OTG3-3", "OTG3-4", "OTG3-5"], "the SuperSpeed role swap, 5.4"),
    sec!("2.4.2", "HNP, SRP and ADP", Class::Reused, [], "the OTG 2.0 protocols over the USB 2.0 pins: `crates/usb` rules OTG-1 .. OTG-19 (docs/ref/usb2)"),
    sec!("2.5", "Capability limitation", Class::Info, [], "overview"),
    sec!("2.5.1", "RSP Support", Class::Info, [], "RSP is optional; announced by the OTG descriptor RSP bit (5.1.2)"),
    sec!("2.5.2", "Operating speeds", Class::Info, [], "SuperSpeed OTG devices operate at SuperSpeed (Gen 1) and USB 2.0 speeds"),
    sec!("2.5.3", "Targeted Peripheral List", Class::Info, [], "a list the A-device's platform keeps: not a link behaviour"),
    sec!("2.6", "No Silent Failures", Class::Info, [], "an unsupported device is reported to the user"),
    sec!("3", "Electrical characteristics", Class::Phys, [], "chapter: electrical (VBUS, ID, the 3.0 pins): no analog layer in the models"),
    sec!("4", "Signaling Characteristics", Class::Phys, [], "chapter: points to the USB 3.0 and USB 2.0 signalling"),
    sec!("5", "Device Framework", Class::Modelled, [], "chapter heading"),
    sec!("5.1", "OTG descriptor", Class::Modelled, ["OTG3-1"], "Table 5-1, `check_otg_descriptor`"),
    sec!("5.1.1", "SRP, HNP and ADP support", Class::Reused, ["OTG3-1"], "bmAttributes D0..D2 unchanged from OTG 2.0"),
    sec!("5.1.2", "RSP support", Class::Modelled, ["OTG3-1"], "bmAttributes D3"),
    sec!("5.1.3", "OTG and EH supplement release number", Class::Modelled, ["OTG3-1"], "bcdOTG 0300H"),
    sec!("5.2", "Standard Device Features", Class::Modelled, ["OTG3-3"], "Table 5-2: NTF_HOST_REL 51, B3_RSP_ENABLE 52 (the USB 3.2 chapter 9 feature selectors; the checker's SET_FEATURE parse knows U1 / U2 enable and FUNCTION_SUSPEND only)"),
    sec!("5.2.1", "NTF_HOST_REL", Class::Modelled, ["OTG3-4"], "SET_FEATURE only in the Address or Configured state, default control pipe only (a Request Error otherwise)"),
    sec!("5.2.2", "B3_RSP_ENABLE", Class::Modelled, ["OTG3-3", "OTG3-5"], "within TRSP_ENABLE of the configuration; a device that is not RSP capable STALLs it"),
    sec!("5.3", "Port capabilities for OTG devices operating at SuperSpeed", Class::Gap, ["U3-N7"], "Table 5-3: an OTG device sets only one of the Downstream / Upstream bits of the Port Capability LMP (1:16, 1:17) by its role; the Port Capability LMP is checked by U3-N7, the role mapping is a controller state (not an event of the link)"),
    sec!("5.4", "Role Swap Protocol (RSP)", Class::Modelled, ["OTG3-4", "OTG3-5"], "the four steps"),
    sec!("5.4.1", "RSP Process", Class::Modelled, ["OTG3-4"], "INITIATE, SET_FEATURE(NTF_HOST_REL), CONFIRM, Warm Reset"),
    sec!("5.4.2", "RSP Boundary Case", Class::Gap, [], "an A-peripheral that receives SET_FEATURE(NTF_HOST_REL) before a notification: the device goes straight to the host role (controller state)"),
    sec!("5.4.3", "RSP Timing Parameters", Class::Modelled, ["OTG3-5"], "Table 5-4: TRSP_ENABLE, TRSP_ACK, TRSP_CNF, TRSP_WRST modelled; the error timers TRSP_ACK_ERR (2.5 .. 3 s), TRSP_CNF_ERR and TRSP_WRST_ERR (150 .. 200 ms) are the checker's late bounds (`advance`)"),
    sec!("5.5", "Device Notification TP (HOST_ROLE_REQUEST)", Class::Modelled, ["OTG3-2", "U3-X8"], "Table 5-5: type 4, RSP Phase INITIATE / CONFIRM; the link checker (U3-X8) validates notification types 1 .. 5"),
    sec!("5.6", "Role Negotiation Consequences", Class::Gap, [], "what the two ports do to their link after a swap (a Warm Reset, new Port Capability exchange with the roles exchanged): controller behaviour"),
    sec!("6", "State Diagram", Class::Gap, [], "chapter heading"),
    sec!("6.1", "Common State Diagram", Class::Gap, [], "the A-device and B-device state diagrams are the OTG controller's internal states with inputs, outputs and timers; the pin-visible parts are the RSP steps and the OTG 2.0 HNP / SRP / ADP of the USB 2.0 models"),
    sec!("6.2", "A-device USB 3.0 State Diagram", Class::Gap, [], "internal state diagram"),
    sec!("6.2.1", "All States", Class::Gap, [], "internal state diagram"),
    sec!("6.3", "B-device USB 3.0 State Diagram", Class::Gap, [], "internal state diagram"),
    sec!("6.3.1", "All States", Class::Gap, [], "internal state diagram"),
    sec!("6.4", "State Machine Parameters", Class::Gap, [], "inputs, outputs, constants and timers of the state diagrams"),
    sec!("6.4.1", "Common Inputs", Class::Gap, [], "inputs of the state diagrams"),
    sec!("6.4.2", "USB 3.0 A-device Inputs", Class::Gap, [], "inputs of the state diagrams"),
    sec!("6.4.3", "USB 3.0 B-device Inputs", Class::Gap, [], "inputs of the state diagrams"),
    sec!("6.4.4", "Outputs", Class::Gap, [], "outputs of the state diagrams"),
    sec!("6.4.5", "Internal Constants", Class::Gap, [], "constants of the state diagrams"),
    sec!("6.4.6", "Timers", Class::Gap, [], "timers of the state diagrams (the RSP ones are Table 5-4)"),
];
