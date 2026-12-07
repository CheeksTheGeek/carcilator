// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Specification revisions of the USB 2.0 rule set. The base text (`usb_20.pdf`, 2000-04-27) is amended by errata and ECNs that change
//! a rule or a timing; each such document is an [`Ecn`] flag and a [`Rev`] is the set of documents a checker run applies (the DFI
//! version history, `docs/ref/dfi/versions.md`, has the same shape: a rule's text differs between versions, the checker is told
//! which version to hold the bus to). [`Rev::BASE`] is the unamended text, [`Rev::LATEST`] everything. Every checker defaults to
//! `LATEST`, so a run that never names a revision is held to the newest rules.
//!
//! [`AUDIT`] is the list of every document in the USB 2.0 2025-06-03 package (and the supplements delivered with it), each marked
//! applied (with the rule IDs it changed or created) or not applicable (with the reason). `docs/ref/usb2/ecn-audit.md` is generated
//! from it by `tests/catalogue.rs` and gated against it, and `tests/ecn_audit.rs` checks that every rule ID named here exists.

/// One document that amends the USB 2.0 base text and changes a rule or a timing of the models.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ecn {
    /// Errata of 2000-12-07 (`errata-092800-1207001`).
    Errata2000,
    /// Errata of 2002-05-28 (`2002_05_28_errata`).
    Errata2002,
    /// Interface Association Descriptor ECN.
    Iad,
    /// Unicode (UTF-16LE) ECN of 2005-02-21.
    Unicode,
    /// Connect Timing ECN (TSIGATT / TATTDB replaced by TSVLD_CON_PWD, TCON_RST, TUNIT_CON, TCON_ISUSP; dead-battery time).
    ConnectTiming,
    /// "USB 2.0 Connect Timing Update" (dead / weak battery connect time of 2 minutes, 500 mA for the short pre-connect time).
    ConnectTimingUpdate,
    /// Suspend Current Limit Changes (2.5 mA for all devices except ICUSB).
    SuspendCurrent,
    /// Link Power Management ECN (EXT PID, LPM token, L1, HIRD).
    Lpm,
    /// Errata for the LPM ECN of 2011-09-28 (BESL replaces HIRD, wider TL1HubDrvResume1, STALL completion).
    LpmErrata,
    /// Phase-locked SOFs ECN (SOFs keep the frame grid across a selective suspend or L1).
    PhaseLockedSof,
    /// TEST_MODE selector values 06H / 07H (OTG and embedded host test functions).
    TestModeSelectors,
    /// Double Isochronous IN bandwidth ECN (directly connected inbox native eUSB2 devices).
    DoubleIsoIn,
    /// eUSB2 repeater effects update ECN (first HS SYNC bit, EOP dribble, repeater tiers, descriptor field).
    EusbRepeater,
    /// Device capacitance ECN (CRPB 1.0 - 10.0 uF on VBUS, needed for ADP).
    DeviceCapacitance,
    /// HSIC ECN of 2012-05-21 (strobe frequency, receiver setup, keepers, CONNECT wording).
    HsicEcn,
    /// Disconnect Supplement to HSIC 1.0 (the AUX sideband).
    HsicDisconnect,
    /// eUSB2 1.2 ECN: native mode auto-resume.
    EusbAutoResume,
    /// eUSB2 1.2 ECN: repeater HS SYNC forward.
    EusbHsSync,
    /// eUSB2 V2.0 supplement (HSx data rates, CM.14 / CM.15 register map).
    Eusb2V2,
}

impl Ecn {
    pub const ALL: &'static [Ecn] = &[
        Ecn::Errata2000,
        Ecn::Errata2002,
        Ecn::Iad,
        Ecn::Unicode,
        Ecn::ConnectTiming,
        Ecn::ConnectTimingUpdate,
        Ecn::SuspendCurrent,
        Ecn::Lpm,
        Ecn::LpmErrata,
        Ecn::PhaseLockedSof,
        Ecn::TestModeSelectors,
        Ecn::DoubleIsoIn,
        Ecn::EusbRepeater,
        Ecn::DeviceCapacitance,
        Ecn::HsicEcn,
        Ecn::HsicDisconnect,
        Ecn::EusbAutoResume,
        Ecn::EusbHsSync,
        Ecn::Eusb2V2,
    ];
    const fn bit(self) -> u32 {
        1 << (self as u32)
    }
    pub fn name(self) -> &'static str {
        match self {
            Ecn::Errata2000 => "errata-2000-12-07",
            Ecn::Errata2002 => "errata-2002-05-28",
            Ecn::Iad => "IAD-ECN",
            Ecn::Unicode => "Unicode-ECN",
            Ecn::ConnectTiming => "Connect-Timing-ECN",
            Ecn::ConnectTimingUpdate => "Connect-Timing-Update",
            Ecn::SuspendCurrent => "Suspend-Current-ECN",
            Ecn::Lpm => "LPM-ECN",
            Ecn::LpmErrata => "LPM-errata-2011-09-28",
            Ecn::PhaseLockedSof => "Phase-locked-SOFs-ECN",
            Ecn::TestModeSelectors => "TEST_MODE-selectors-ECN",
            Ecn::DoubleIsoIn => "Double-Isochronous-IN-ECN",
            Ecn::EusbRepeater => "eUSB2-repeater-ECN",
            Ecn::DeviceCapacitance => "Device-Capacitance-ECN",
            Ecn::HsicEcn => "HSIC-ECN-2012",
            Ecn::HsicDisconnect => "HSIC-Disconnect-Supplement",
            Ecn::EusbAutoResume => "eUSB2-1.2-ECN-auto-resume",
            Ecn::EusbHsSync => "eUSB2-1.2-ECN-HS-SYNC",
            Ecn::Eusb2V2 => "eUSB2-V2.0",
        }
    }
}

/// A set of applied errata / ECNs. `Rev::default()` is [`Rev::LATEST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rev(u32);

impl Rev {
    /// The unamended USB 2.0 text of 2000-04-27.
    pub const BASE: Rev = Rev(0);
    /// Every document of the package applied.
    pub const LATEST: Rev = Rev((1 << 19) - 1);
    pub const fn has(self, e: Ecn) -> bool {
        self.0 & e.bit() != 0
    }
    pub const fn with(self, e: Ecn) -> Rev {
        Rev(self.0 | e.bit())
    }
    pub const fn without(self, e: Ecn) -> Rev {
        Rev(self.0 & !e.bit())
    }
}

impl Default for Rev {
    fn default() -> Rev {
        Rev::LATEST
    }
}

/// Applied or not applicable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Applied,
    NotApplicable,
}

/// One row of the audit: a document of the package.
pub struct Audit {
    /// File name in `usb20-ecn/` (or the supplement directory of the package).
    pub doc: &'static str,
    pub title: &'static str,
    pub status: Status,
    /// The revision flag a checker uses to select the document's text (`None` for supplements that have their own checker).
    pub ecn: Option<Ecn>,
    /// Rule IDs the document changed (a rule whose text or limit differs by revision) or created.
    pub rules: &'static [&'static str],
    /// What it changes; or why it does not apply.
    pub note: &'static str,
}

const A: Status = Status::Applied;
const N: Status = Status::NotApplicable;

macro_rules! row {
    ($doc:expr, $title:expr, $st:expr, $ecn:expr, [$($r:expr),*], $note:expr) => {
        Audit { doc: $doc, title: $title, status: $st, ecn: $ecn, rules: &[$($r),*], note: $note }
    };
}

/// Every document of the 2025-06-03 package and the supplements delivered with it.
pub const AUDIT: &[Audit] = &[
    row!("errata-092800-1207001", "Errata of 2000-12-07", A, Some(Ecn::Errata2000),
        ["USB-X9", "USB-X11", "TM-1", "TM-4"],
        "PING may be answered STALL (8.5.1, 8.5.1.1); a NAK to an OUT, not a NAK to a PING, counts against the bInterval NAK rate (8.5.1.1); Test_SE0_NAK answers IN tokens directed to the device, Test_Force_Enable may leave test mode on a disconnect (either behaviour is allowed: no rule), Test_Packet from an upstream port keeps 8 bit times between packets (7.1.20). The other items (chapter 5 overhead tables, hub class text, split-transaction figures) change no modelled rule"),
    row!("2002_05_28_errata", "Errata of 2002-05-28", A, Some(Ecn::Errata2002),
        ["USB-D6", "USB-X11", "TM-1"],
        "full- / low-speed-only devices designed to 2.0 should also report bcdUSB 0200H (9.6.1; not observable, so a 1.1 value 0110H is not flagged); Table 9-13 bInterval of a high-speed bulk / control OUT endpoint is the NAK-to-OUT retry spacing; Test_SE0_NAK is sent to the device's address with endpoint zero (7.1.20). Cable attenuation (Table 7-6), LED colours, hub repeater remote wakeup wording: not modelled"),
    row!("resistor_ecn", "Pull-up / pull-down resistors", N, None, [],
        "electrical (resistor tolerances 14.25 - 24.8 kohm, 900 - 1575 ohm): the models have no analog layer; BC 1.2 repeats the values (RDP_UP, RDM_DWN) and BC rules use only the comparator outcomes"),
    row!("InterfaceAssociationDescriptor_ecn", "Interface Association Descriptor", A, Some(Ecn::Iad),
        ["USB-D7"],
        "descriptor type 0BH of 8 bytes inside a configuration descriptor set; class / subclass / protocol EFH / 02H / 01H on the device descriptor of a device that uses it"),
    row!("UnicodeECN", "UTF-16LE string descriptors", A, Some(Ecn::Unicode),
        ["USB-D8"],
        "a string descriptor carries UTF-16LE: even length, well-formed surrogate pairs (bLength 2 + 2n)"),
    row!("Connect_Timing_ECN", "USB 2.0 Connect Timing Update (redline of the original Connect Timing ECN)", A, Some(Ecn::ConnectTimingUpdate),
        ["USB-C2"],
        "dead / weak battery devices connect within TSVLD_CON_WKB, maximum 2 minutes (Table 7-14), and may draw up to five unit loads for the short time after attach; the revision flag changes the limit of USB-C2"),
    row!("Connect_Timing_ECN (original text, preserved in the redline)", "Connect Timing ECN", A, Some(Ecn::ConnectTiming),
        ["USB-C1", "USB-C2", "USB-C3", "USB-C4", "USB-C5"],
        "TSIGATT (100 ms) becomes TSVLD_CON_PWD (1 s from VSESS_VLD); TUNIT_CON 100 ms of unit-load draw before connecting; TCON_RST 100 ms host debounce before reset (was TATTDB); TCON_ISUSP 1 s before the suspend-current rules bind; dead / weak battery devices connect within TSVLD_CON_WKB (45 minutes, BC 1.2 Table 5-5)"),
    row!("Suspend_Current_ECN", "Suspend current limit changes", A, Some(Ecn::SuspendCurrent),
        ["USB-C6"],
        "2.5 mA suspend current for every device except ICUSB (500 uA before; 12.5 mA for a configured bus-powered hub); the quantised current events of the connect checker"),
    row!("USB2_LinkPowerMangement_ECN[final]", "Link Power Management ECN", A, Some(Ecn::Lpm),
        ["LPM-1", "LPM-3", "LPM-4", "LPM-5", "LPM-6", "LPM-7", "LPM-8", "LPM-9", "LPM-10", "LPM-11", "LPM-12", "LPM-13", "LPM-14", "LPM-15", "LPM-16", "LPM-17", "LPM-18", "LPM-21"],
        "EXT PID 0000B + LPM extended token, ACK / NYET / STALL, L1 entry TL1TokenRetry 8 - 10 us, TL1Residency 50 us, host resume 50 - 1200 us (HIRD), device resume >= 50 us, TL1HubReflect <= 48 us, TL1ExitDevRecovery 10 us, exit latencies"),
    row!("USB2-LPM-Errata-final", "Errata for the Link Power Management ECN, 2011-09-28", A, Some(Ecn::LpmErrata),
        ["LPM-2", "LPM-14", "LPM-18", "LPM-19", "LPM-21"],
        "HIRD becomes BESL (125 us - 10 ms, Table X-X1) with the matching HIRD encodings (75 - 9950 us); TL1HubDrvResume1 widened to 75 - 9960 us; STALL completion code; the ENDP field of the EXT token is zero; the USB 2.0 Extension descriptor gains the BESL bits"),
    row!("USB_2.0_Phase-Locked_SOFs_ECN", "Phase-locked SOFs", A, Some(Ecn::PhaseLockedSof),
        ["USB-L10", "LPM-20"],
        "the SOFs after a selective suspend (and after L1) stay on the frame grid they had before; not required across a global suspend"),
    row!("ECN_for_Core_Spec_TEST_MODE_selector_values", "TEST_MODE selector values 06H, 07H", A, Some(Ecn::TestModeSelectors),
        ["TM-2"],
        "selectors 06H - 07H are the OTG / embedded host test functions; 08H - 3FH reserved; 40H - BFH reserved; C0H - FFH vendor"),
    row!("USB_2.0_Double_Isochronous_IN_ECN", "Double Isochronous IN bandwidth", A, Some(Ecn::DoubleIsoIn),
        ["EUSB-26"],
        "up to six transactions per microframe on a high-bandwidth isochronous IN endpoint of a directly connected inbox native eUSB2 device; DATA2 / DATA1 / DATA0 sequence repeating; bcdUSB 0220H"),
    row!("USB_2.0_eUSB2_Repeater_ECN", "eUSB2 repeater effects update", A, Some(Ecn::EusbRepeater),
        ["EUSB-24", "EUSB-25", "LPM-21"],
        "first repeated HS SYNC bit may be a partial K or a full-UI J (a partial J is tolerated, not allowed); EOP dribble up to 4 UI with partial-UI toggles; bit 16 of the USB 2.0 Extension descriptor reports a repeater (LPM-21); repeater-aware hub tier limits are host software (no pin-level rule)"),
    row!("Device_Capacitance_ECN", "Device capacitance (CRPB)", A, Some(Ecn::DeviceCapacitance),
        ["OTG-17"],
        "a device exposes 1.0 - 10.0 uF on VBUS (unpowered too), which is what ADP measures; carried as the capacitance of the ADP attach event (nF)"),
    row!("USB_2.0_DCR_ECN", "DC resistance of D+ / D- (DCR)", N, None, [],
        "electrical: series DC resistance of cable assemblies and devices, eye templates, squelch design guide"),
    row!("5V_Short_Circuit_Withstand_ECN", "5V short circuit withstand removed", N, None, [],
        "electrical: removes a transceiver requirement"),
    row!("USB_2.0_ECN_VBUS_Max_Limit", "VBUS maximum 5.50 V", N, None, [],
        "electrical: supply limit raised from 5.25 V; the models carry no voltage"),
    row!("USB_2_0_Material_Change_ECN", "Material change", N, None, [], "mechanical (connector materials)"),
    row!("ecn1-usb20-miniB-revd", "Mini-B connector", N, None, [], "mechanical"),
    row!("rnd_chmfr_ECNFINAL", "Rounded chamfer", N, None, [], "mechanical"),
    row!("Micro-USB_final/*", "Micro-USB connectors and cables", N, None, [], "mechanical (cables and connectors)"),
    row!("CabConn20", "Cables and Connectors Class Document 2.0", N, None, [], "mechanical / cable (informative for the ID pin resistances of OTG: BC 1.2 repeats them)"),
    row!("USB_2_0_Adopters_Agreement_-_PDF_Submission_Update_20230216", "Adopters agreement update", N, None, [], "legal text, no technical content"),
    row!("USB_OTG_v2.0_Amendment_final_052609", "OTG supplement adopters amendment", N, None, [], "legal letter; the supplement it adopts is delivered separately and applied (OTG rules, `OTG_and_EH_2-0` version 1.1a)"),
    row!("USB_Low_Voltage_InterChip_Amendment_final_20060320", "Low Voltage Inter-Chip adopters amendment", N, None, [], "legal letter; the supplement itself is not in the package, and IC_USB is a different physical layer (no HS, no chirp)"),
    row!("High_Speed_Inter-Chip_Amendment_20230224", "HSIC adopters amendment", N, None, [], "legal letter; HSIC 1.0, its ECN and the Disconnect Supplement are applied by the HSIC rules"),
    row!("Inter-Chip_USB_Supplement_to_the_USB_2.0_Specification_1.0", "Inter-Chip USB (IC_USB) supplement", N, None, [],
        "a separate low-voltage full-speed-only physical layer with its own electrical and attach rules; not one of the physical layers requested (eUSB2, HSIC), nothing of the USB 2.0 rules changes. The one cross-reference, ICUSB suspend current 150 uA, is noted at USB-C6"),
    row!("High_Speed_Inter-Chip_1_0_final", "HSIC 1.0", A, None, ["HSIC-1", "HSIC-2", "HSIC-3", "HSIC-4", "HSIC-5", "HSIC-9", "HSIC-10", "HSIC-11", "HSIC-12", "HSIC-13"],
        "STROBE / DATA bus states, discovery, CONNECT, data signalling, keepers (own checker, HSIC rule revisions are HsicRev)"),
    row!("HSIC_ECN_21May2012", "HSIC ECN", A, Some(Ecn::HsicEcn), ["HSIC-2", "HSIC-6", "HSIC-7", "HSIC-8"],
        "CONNECT at least 2 strobe periods (a host detects 1); STROBE frequency 239.88 - 240.12 MHz; receiver setup 365 ps; keeper rules with the always-on alternative; adaptive receiver"),
    row!("Disconnect_Supplement_HSIC_v1.0_18Sep2013", "Disconnect supplement to HSIC", A, Some(Ecn::HsicDisconnect), ["HSIC-14", "HSIC-15", "HSIC-16", "HSIC-17", "HSIC-18"],
        "AUX sideband: TDISCONNECT 1 ms, TDISCONNECT_TO_RESET 1 ms, TDISCONNECT_RESIDENCY 5 ms, TDEASSERT 3 ms"),
    row!("BC1.2_plus_errata_2012-3-15", "Battery Charging 1.2 with errata", A, None, ["BC-1", "BC-2", "BC-3", "BC-4", "BC-5", "BC-6", "BC-7", "BC-8", "BC-9", "BC-10", "BC-11", "BC-12"],
        "DCD, primary and secondary detection as digital comparator events; ACA ID resistance and charging-port current limits are analog and not modelled"),
    row!("USB_OTG_and_EH_2-0-version_1_1a", "On-The-Go and Embedded Host supplement 2.0 (1.1a)", A, None, ["OTG-1", "OTG-2", "OTG-3", "OTG-4", "OTG-5", "OTG-6", "OTG-7", "OTG-8", "OTG-9", "OTG-10", "OTG-11", "OTG-12", "OTG-13", "OTG-14", "OTG-15", "OTG-16", "OTG-18", "OTG-19"],
        "SRP, HNP and ADP state machines and their Table 5-1 timing (own checker)"),
    row!("USB_OTGEH_ECN_Maximum_Vbus_Voltage", "OTG / EH ECN: maximum VBUS voltage", N, None, [], "electrical (VBUS limit)"),
    row!("EHSET_v1.01", "Embedded Hi-Speed Host Electrical Test Procedure", A, None, ["TM-9", "TM-10", "TM-11", "TM-12", "TM-13"],
        "VID 0x1A0A / PID test fixture, test mode entry, 15 s SOF delays, host chirp / suspend / resume timing windows"),
    row!("Embedded_USB2_Version_2.0_Supplement", "eUSB2 V2.0 supplement (HSx, CM.14 / CM.15 register map)", A, Some(Ecn::Eusb2V2), ["EUSB-5", "EUSB-22", "EUSB-23", "EUSB-27", "EUSB-28", "EUSB-29"],
        "HSx data-rate register, operational-mode register, scrambler seed, HSx SYNC, timing parameters"),
    row!("eUSB2_1p2_20211217", "eUSB2 1.2", A, None, ["EUSB-1", "EUSB-2", "EUSB-3", "EUSB-4", "EUSB-5", "EUSB-6", "EUSB-7", "EUSB-8", "EUSB-9", "EUSB-10", "EUSB-11", "EUSB-12", "EUSB-13", "EUSB-14", "EUSB-15", "EUSB-17", "EUSB-18", "EUSB-19", "EUSB-20", "EUSB-21"],
        "native and repeater mode pin signalling, control messages, XeSE1, port configuration, RAP, Table 7-16 timing (own checker)"),
    row!("eUSB2_V1.2_ECN_Native_Mode_Auto-Resume", "eUSB2 1.2 ECN: native mode auto-resume", A, Some(Ecn::EusbAutoResume), ["EUSB-16"],
        "eDSPn remote wake: follows 3.3.7.1.1 / 3.3.7.2.1; a host that cannot start Resume within TURSM stays in L2 (was: may), eUSPn may return to L2 or start a new remote wake"),
    row!("eUSB2_V1.2_ECN_Repeater_HS_SYNC", "eUSB2 1.2 ECN: repeater HS SYNC forward", A, Some(Ecn::EusbHsSync), ["EUSB-24"],
        "first forwarded SYNC bit of a K is any amplitude / UI, a J is waveform-compliant; receivers tolerate a partial first bit"),
    row!("usb_20 (base text)", "Universal Serial Bus Specification 2.0, 2000-04-27", A, None, ["TM-3", "TM-5", "TM-6", "TM-7", "TM-8"], "the base the other rows amend; its 7.1.20 test modes (Test_J / K / SE0_NAK / Packet / Force_Enable, entry and exit)"),
    row!("crcdes, usbwire, usb_20g", "CRC paper, wireless analysis, technical introduction", N, None, [], "informative papers, no rule"),
];

/// How a rule's text or limit differs between revisions (rules not listed are identical in every revision).
pub struct History {
    pub id: &'static str,
    /// (document, what the document changed), oldest first; the base text is the entry before the first.
    pub changes: &'static [(Ecn, &'static str)],
    pub base: &'static str,
}

pub const HISTORY: &[History] = &[
    History { id: "USB-X9", base: "after PING the function answers ACK or NAK (8.5.1, 8.5.1.1)", changes: &[(Ecn::Errata2000, "STALL is also allowed after PING")] },
    History { id: "USB-X11", base: "a high-speed bulk / control OUT endpoint NAKs at most once per bInterval period, any NAK counts, PING NAKs included (8.5.1.1)", changes: &[(Ecn::Errata2000, "only a NAK to an OUT counts; a NAK to a PING does not"), (Ecn::Errata2002, "Table 9-13: bInterval is the spacing of the OUT retry after a NAK to an OUT")] },
    History { id: "USB-D6", base: "bcdUSB is BCD and a high-speed device reports 0200H; a full- or low-speed device is not otherwise constrained", changes: &[(Ecn::Errata2002, "a peripheral designed to 2.0 should report 0200H even when full- / low-speed only (not observable: a USB 1.x value 0100H / 0101H / 0110H stays legitimate, other values are flagged; a device that answers device_qualifier / other_speed reports 0200H or more)"), (Ecn::Lpm, "a device that returns a BOS descriptor reports 0201H or more; 0201H and 0210H are defined values"), (Ecn::DoubleIsoIn, "0220H for a directly connected inbox native eUSB2 device with Double Isochronous IN")] },
    History { id: "USB-D7", base: "no interface association descriptor (type 0BH is reserved)", changes: &[(Ecn::Iad, "type 0BH, 8 bytes, device class EFH / 02H / 01H")] },
    History { id: "USB-D8", base: "string descriptors carry 'UNICODE' (encoding unspecified)", changes: &[(Ecn::Unicode, "UTF-16LE")] },
    History { id: "USB-L10", base: "SOF packets 1.000 ms (FS) / 125.0 us (HS) apart", changes: &[(Ecn::PhaseLockedSof, "SOFs after a selective suspend (or L1) stay on the frame grid of the SOFs before")] },
    History { id: "USB-C1", base: "TSIGATT: 100 ms from internal power good to pulling D+ / D- (7.1.7.3, Table 7-14)", changes: &[(Ecn::ConnectTiming, "TSVLD_CON_PWD: 1 s from VBUS crossing VSESS_VLD")] },
    History { id: "USB-C2", base: "no dead / weak battery provision: connect within TSIGATT", changes: &[(Ecn::ConnectTiming, "TSVLD_CON_WKB: 45 minutes (BC 1.2 Table 5-5)"), (Ecn::ConnectTimingUpdate, "TSVLD_CON_WKB maximum 2 minutes (Table 7-14); five unit loads for the short time after connect")] },
    History { id: "USB-C3", base: "no pre-connect current rule", changes: &[(Ecn::ConnectTiming, "TUNIT_CON 100 ms of unit load before connecting; ISUSP before that")] },
    History { id: "USB-C5", base: "a device drops to suspend current within T2SUSP of bus idle, also right after connect", changes: &[(Ecn::ConnectTiming, "TCON_ISUSP: unit load (five for dead / weak battery with the Update) for 1 s after the connect")] },
    History { id: "USB-C6", base: "suspend current 500 uA (low power) / 2.5 mA (high power with remote wake enabled), Table 7-7 ICCSL / ICCSH", changes: &[(Ecn::ConnectTiming, "the suspend rules bind only TCON_ISUSP after the connect"), (Ecn::SuspendCurrent, "2.5 mA for all devices (12.5 mA configured bus-powered hub)")] },
    History { id: "TM-1", base: "Test_SE0_NAK: the upstream port NAKs any IN token with a good CRC (7.1.20)", changes: &[(Ecn::Errata2000, "must NAK an IN directed to the device (a supported endpoint); optionally any other IN"), (Ecn::Errata2002, "the host addresses the device with endpoint zero")] },
    History { id: "TM-2", base: "selectors 06H - 3FH reserved for standard test selectors (Table 9-7)", changes: &[(Ecn::TestModeSelectors, "06H - 07H are the OTG / embedded host test functions")] },
    History { id: "TM-4", base: "Test_Packet: a gap of at least the minimum inter-packet gap (7.1.18) and at most 125 us", changes: &[(Ecn::Errata2000, "an upstream facing port keeps at least 8 bit times")] },
    History { id: "HSIC-2", base: "CONNECT: 2 strobe-periods (Table 3-1)", changes: &[(Ecn::HsicEcn, "a minimum of 2 strobe periods from the peripheral; a host must detect CONNECT seen for a minimum of 1 strobe period")] },
    History { id: "HSIC-6", base: "FSTROBE 239.988 - 240.012 MHz (+-50 ppm, section 4)", changes: &[(Ecn::HsicEcn, "239.88 - 240.12 MHz (+-500 ppm: the original values were incorrectly calculated)")] },
    History { id: "HSIC-7", base: "receiver DATA setup 300 ps, hold 300 ps (section 4)", changes: &[(Ecn::HsicEcn, "receiver setup 365 ps (35 percent of the 1.042 ns budget), hold 300 ps")] },
    History { id: "HSIC-8", base: "keepers disabled 1 strobe-period after non-IDLE and enabled 1 strobe-period after IDLE (3.5)", changes: &[(Ecn::HsicEcn, "an implementation that cannot do this keeps the keepers always enabled; keeper resistors RK 20 - 50 kohm, RPU-ALT, RPD-ALT")] },
    History { id: "HSIC-14", base: "n/a (no AUX sideband)", changes: &[(Ecn::HsicDisconnect, "AUX deasserted until CONNECT")] },
    History { id: "EUSB-5", base: "CM encodings 0 (CM.FS / CM.L1), 1, 2, 7 and 15 are defined, the others reserved", changes: &[(Ecn::Eusb2V2, "CM.14 (parity 0, start of re-driver register access) and CM.15 (host / peripheral register access)")] },
    History { id: "EUSB-16", base: "eDSPn that cannot start Resume within TURSM (1 ms) of a Remote Wake may remain in L2", changes: &[(Ecn::EusbAutoResume, "it shall remain in L2 and prepare for the system exit; eUSPn may return to L2 or start a new Remote Wake")] },
    History { id: "EUSB-22", base: "RAP defines a 64-byte register space and four operations; no register is assigned", changes: &[(Ecn::Eusb2V2, "registers 0 - 3 are read-only (vendor / product ID), 4 and 7 - 10 survive Port Reset, 5 - 12 are the HSx configuration registers")] },
    History { id: "EUSB-23", base: "n/a (no register definitions)", changes: &[(Ecn::Eusb2V2, "reserved Data Rate, Mode, TP, Vswing, CTLE and VGA encodings (Tables 3-15 - 3-26)")] },
    History { id: "EUSB-24", base: "a repeater may consume up to 4 SYNC bits; the first forwarded bit may have a random UI duration", changes: &[(Ecn::EusbHsSync, "the first forwarded bit is a K of any amplitude or UI, or a J compliant to waveform template 5 (a full UI)")] },
    History { id: "EUSB-25", base: "up to 4 UI of random K / J EOP dribble without SE0", changes: &[(Ecn::EusbRepeater, "the dribble may include partial UI toggles (receivers ignore them)")] },
    History { id: "EUSB-26", base: "a high-bandwidth isochronous endpoint has up to three transactions per microframe (DATA2 / DATA1 / DATA0)", changes: &[(Ecn::DoubleIsoIn, "up to six for a directly connected inbox native eUSB2 isochronous IN endpoint: DATA2 DATA1 DATA0 repeating, ending with DATA0; bcdUSB 0220H")] },
    History { id: "EUSB-27", base: "n/a (no HSx)", changes: &[(Ecn::Eusb2V2, "HSx SYNC of 40 bits: 24 K, seven KJ pairs, two K")] },
    History { id: "EUSB-28", base: "n/a (no HSx)", changes: &[(Ecn::Eusb2V2, "scrambling after the PID with G(X) = X16 + X5 + X4 + X3 + 1, seed FFFFh; bit stuffing from the first J of SYNC")] },
    History { id: "EUSB-29", base: "n/a (no HSx)", changes: &[(Ecn::Eusb2V2, "THSXIPDSD / THSXIPDOD 32 bit times, THSXRSPIPD1 1920 HS10 bit times")] },
    History { id: "OTG-17", base: "a device's VBUS capacitance is not constrained (an A-device has CA_VBUS 1 uF minimum)", changes: &[(Ecn::DeviceCapacitance, "CRPB 1.0 - 10.0 uF; the capacitance step ADP detects (CADP_THR 200 - 900 nF)")] },
    History { id: "LPM-2", base: "n/a (no LPM)", changes: &[(Ecn::Lpm, "no constraint on the ENDP of the EXT token"), (Ecn::LpmErrata, "ENDP of the EXT token is zero")] },
    History { id: "LPM-14", base: "n/a (no LPM)", changes: &[(Ecn::Lpm, "TL1HubDrvResume1 50 - 1200 us, HIRD = 50 + 75 n us (4.1)"), (Ecn::LpmErrata, "TL1HubDrvResume1 75 - 9960 us, HIRD per Table X-X1 (75 - 9950 us)")] },
    History { id: "LPM-19", base: "n/a (no LPM)", changes: &[(Ecn::Lpm, "no service-latency bound (the field is HIRD, the resume duration)"), (Ecn::LpmErrata, "BESL: transactions resume within BESL plus two microframes")] },
    History { id: "LPM-21", base: "n/a (no LPM)", changes: &[(Ecn::Lpm, "USB 2.0 Extension descriptor: only the LPM bit"), (Ecn::LpmErrata, "BESL / baseline / deep bits (Table 3-1)"), (Ecn::EusbRepeater, "bit 16: the device includes an eUSB2 repeater (diagnostics, optional)")] },
    History { id: "LPM-20", base: "n/a (no LPM)", changes: &[(Ecn::PhaseLockedSof, "the SOFs after L1 stay in phase with those before")] },
];

/// The `vers` text of a rule: `base` when no document changed it.
pub fn vers(id: &str) -> String {
    match HISTORY.iter().find(|h| h.id == id) {
        None => "all".to_string(),
        Some(h) => {
            let mut s = format!("base: {}", h.base);
            for (e, c) in h.changes {
                s.push_str(&format!("; {}: {c}", e.name()));
            }
            s
        }
    }
}
