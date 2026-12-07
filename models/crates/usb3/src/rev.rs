// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Specification revisions of the USB 3.x rule set. The text the rules were written from is **USB 3.2 Revision 1.1** (June 2022); its extract
//! (`/mnt/ssd/carc-models-specs/usb3/usb32.txt`) is byte-identical to `r1.1/USB_3.2_Revision_1.1.txt`, so every rule cites R1.1. R1.1 is itself
//! "Revision 1.0 (2017-09-22) with errata and ECNs incorporated", and the package carries 19 ECN documents (18 ECNs plus the Appendix E redline) that
//! amend R1.0. Most of them are folded into the R1.1 text, one is not (NRDY / ERDY behaviour), one is not at all (System RFI), and one only in part (the
//! first bullet of the Gen 1x2 SKP ECN). Each such document, or independently foldable part of one, is an [`Ecn`] flag and a [`Rev`] is the set of
//! documents a checker run applies (the DFI version history and `usb::rev` of the USB 2.0 models have the same shape: the text of a rule differs
//! between versions and the checker is told which version to hold the link to).
//!
//! * [`Rev::BASE`] = USB 3.2 Revision 1.0, 2017-09-22: no ECN applied (the text the ECNs name in their "From Text").
//! * [`Rev::R1_1`] = USB 3.2 Revision 1.1 as printed: the documents folded into it.
//! * [`Rev::LATEST`] = R1.1 plus the documents it does not carry (the default of every checker, so a run that never names a revision is held to the newest rules).
//!
//! [`AUDIT`] lists every document of the package (the 19 ECNs, the SuperSpeed Inter-Chip supplement 1.02, the OTG and Embedded Host 3.0 supplement), each
//! applied (with the rule IDs it changed or created) or not applicable (with the reason), and whether R1.1 carries it; [`R11_CHANGES`] lists every
//! change the R1.1 redline (`USB 3.2 Revision 1.1 Redline against 3.2 R1.0.pdf`, 570 pages, the red runs of every page) makes against R1.0. [`HISTORY`] is the
//! per-rule text by revision. `docs/ref/usb3/ecn-audit.md` and `versions.md` are generated from these tables by `tests/catalogue.rs` and gated, and
//! `tests/ecn_audit.rs` checks every quotation against the specification extracts.

/// One document (or independently foldable part of one) that amends USB 3.2 Revision 1.0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ecn {
    /// Gen 1 pass-through loopback: a Gen 1 loopback slave may loop back in the 8b domain (invalid group -> K28.4) or in the 10b domain.
    Gen1Passthrough,
    /// Gen 1 SSCdf/dt limit (Table 6-18, 1250 ppm/us for Gen 1 as for Gen 2).
    Gen1SscDfdt,
    /// Gen 2 SKP OS insertion in Polling.RxEQ: no more often than once every 128 TSEQ OS, and optional.
    Gen2SkpRxEq,
    /// NRDY / ERDY behaviour: an NRDY (or a deferred response) to an ACK with Retry cancels the retry.
    NrdyErdy,
    /// Re-timer tPollingSCDLFPSTimeout timer definition update (both ports, disabled at SCD2, exit on either port).
    RetimerPollTimerUpdate,
    /// Removal of the radio-friendly ("WiMax friendly") SSC profile.
    RemoveWimax,
    /// Re-timer editorial (E.3.11.2.1 typo).
    RetimerEditorial,
    /// Bit-level re-timer Gen 1 clock switch SSCdf/dt (Table E-x).
    RetimerClockSwitch,
    /// Re-timer tPollingSCDLFPSTimeout timer definition change (the earlier of the two timer ECNs).
    RetimerPollTimer,
    /// SSP partially nullified DPP: the CRC-32 field shall be invalidated.
    SspNullDpp,
    /// System RFI limit with CP0 (section 6.14, new).
    SystemRfi,
    /// TSx symbols 14 and 15 are not checked by receivers.
    TsxNoCheck,
    /// TxEQ equalization settings are a range, not a point.
    TxEq,
    /// UFP exit condition: eSS.Disabled -> Rx.Detect when directed.
    UfpExit,
    /// USB FW update: GET_FW_STATUS / SET_FW_STATUS and the FWStatus capability descriptor.
    FwUpdate,
    /// VCM and TXDetect: the DC+AC voltage window at the connector side of the AC capacitors.
    VcmTxDetect,
    /// Gen 1x2 SKP OS correction, first part: the SKP OS count of Gen 1x2 is Y/354 times one plus the number of re-timers.
    Skp1x2Count,
    /// Gen 1x2 SKP OS correction, second part: up to 8 idle symbols before a scheduled SKP OS; SKP OS on both lanes together.
    Skp1x2Pad,
    /// Gen 1x2 SKP OS correction, third part: a SKP OS directly after a header packet, data packet, link command or idle symbol (not folded into R1.1).
    Skp1x2Placement,
    /// BLR jitter transfer function gain limit (Table E-3, 0.15 dB).
    BlrJtf,
    /// Updated Appendix E (repeaters): re-driver additions, re-timer wording and the re-timer ECNs it restates.
    AppendixE,
}

impl Ecn {
    pub const ALL: &'static [Ecn] = &[
        Ecn::Gen1Passthrough,
        Ecn::Gen1SscDfdt,
        Ecn::Gen2SkpRxEq,
        Ecn::NrdyErdy,
        Ecn::RetimerPollTimerUpdate,
        Ecn::RemoveWimax,
        Ecn::RetimerEditorial,
        Ecn::RetimerClockSwitch,
        Ecn::RetimerPollTimer,
        Ecn::SspNullDpp,
        Ecn::SystemRfi,
        Ecn::TsxNoCheck,
        Ecn::TxEq,
        Ecn::UfpExit,
        Ecn::FwUpdate,
        Ecn::VcmTxDetect,
        Ecn::Skp1x2Count,
        Ecn::Skp1x2Pad,
        Ecn::Skp1x2Placement,
        Ecn::BlrJtf,
        Ecn::AppendixE,
    ];
    const fn bit(self) -> u32 {
        1 << (self as u32)
    }
    pub fn name(self) -> &'static str {
        match self {
            Ecn::Gen1Passthrough => "Gen1-Passthrough-Loopback",
            Ecn::Gen1SscDfdt => "Gen1-SSCdf/dt-Limit",
            Ecn::Gen2SkpRxEq => "Gen2-SKP-OS-in-Polling.RxEQ",
            Ecn::NrdyErdy => "NRDY-ERDY-Behavior",
            Ecn::RetimerPollTimerUpdate => "Re-timer-tPollingSCDLFPSTimeout-Update",
            Ecn::RemoveWimax => "Remove-WiMax-Friendly-SSC",
            Ecn::RetimerEditorial => "Retimer-Editorial",
            Ecn::RetimerClockSwitch => "Retimer-Gen1-Clock-Switch-SSCdf/dt",
            Ecn::RetimerPollTimer => "Retimer-tPollingSCDLFPSTimeout",
            Ecn::SspNullDpp => "SSP-Partially-Nullified-DPP-CRC32",
            Ecn::SystemRfi => "System-RFI-CP0",
            Ecn::TsxNoCheck => "TSx-Symbols-14-15-No-Check",
            Ecn::TxEq => "TxEQ-Equalization-Settings",
            Ecn::UfpExit => "UFP-Exit-Condition",
            Ecn::FwUpdate => "USB-FW-Update",
            Ecn::VcmTxDetect => "VCM-and-TXDetect",
            Ecn::Skp1x2Count => "Gen1x2-SKP-OS-count",
            Ecn::Skp1x2Pad => "Gen1x2-SKP-OS-padding",
            Ecn::Skp1x2Placement => "Gen1x2-SKP-OS-placement",
            Ecn::BlrJtf => "BLR-JTF-Jitter-Gain",
            Ecn::AppendixE => "Updated-Appendix-E",
        }
    }
    /// Is the document folded into the printed text of USB 3.2 Revision 1.1? (`false`: NRDY / ERDY, System RFI, and the placement bullet of the Gen 1x2 SKP ECN.)
    pub const fn in_r1_1(self) -> bool {
        !matches!(self, Ecn::NrdyErdy | Ecn::SystemRfi | Ecn::Skp1x2Placement)
    }
    /// The flag with this name (as printed by [`Ecn::name`]).
    pub fn parse(s: &str) -> Option<Ecn> {
        Ecn::ALL.iter().copied().find(|e| e.name().eq_ignore_ascii_case(s))
    }
}

/// A set of applied ECNs. `Rev::default()` is [`Rev::LATEST`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rev(u32);

const fn fold_all(printed_only: bool) -> u32 {
    let mut m = 0u32;
    let mut i = 0;
    while i < Ecn::ALL.len() {
        if !printed_only || Ecn::ALL[i].in_r1_1() {
            m |= Ecn::ALL[i].bit();
        }
        i += 1;
    }
    m
}

impl Rev {
    /// USB 3.2 Revision 1.0 (2017-09-22): no ECN applied.
    pub const BASE: Rev = Rev(0);
    /// USB 3.2 Revision 1.1 (June 2022) as printed.
    pub const R1_1: Rev = Rev(fold_all(true));
    /// Every document of the package applied (the default).
    pub const LATEST: Rev = Rev(fold_all(false));
    pub const fn has(self, e: Ecn) -> bool {
        self.0 & e.bit() != 0
    }
    pub const fn with(self, e: Ecn) -> Rev {
        Rev(self.0 | e.bit())
    }
    pub const fn without(self, e: Ecn) -> Rev {
        Rev(self.0 & !e.bit())
    }
    /// A revision from text: `r1.0` / `base`, `r1.1`, `latest`, optionally followed by `+<ecn>` terms (names as `Ecn::name`, which contain `-` but no `+`),
    /// e.g. `r1.0+NRDY-ERDY-Behavior`.
    pub fn parse(s: &str) -> Option<Rev> {
        let mut terms = s.split('+');
        let mut r = match terms.next()?.to_ascii_lowercase().as_str() {
            "r1.0" | "base" => Rev::BASE,
            "r1.1" => Rev::R1_1,
            "latest" | "" => Rev::LATEST,
            _ => return None,
        };
        for t in terms {
            r = r.with(Ecn::parse(t)?);
        }
        Some(r)
    }
    /// A short name: `r1.0`, `r1.1`, `latest`, or the base the set is closest to plus the differing flags.
    pub fn label(self) -> String {
        if self == Rev::BASE {
            return "r1.0".into();
        }
        if self == Rev::R1_1 {
            return "r1.1".into();
        }
        if self == Rev::LATEST {
            return "latest".into();
        }
        let mut s = String::from("r1.0");
        for e in Ecn::ALL {
            if self.has(*e) {
                s.push('+');
                s.push_str(e.name());
            }
        }
        s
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

/// How the printed R1.1 text carries a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// Folded: the "To Text" is in R1.1.
    Yes,
    /// Folded in part: the rest is not in R1.1 (the note says which).
    Part,
    /// Not in R1.1.
    No,
    /// Not a document that amends R1.0 (a supplement).
    NotAnEcn,
}

/// One row of the audit: a document of the package.
pub struct Audit {
    /// File name in `r1.1/` of the spec directory.
    pub doc: &'static str,
    pub title: &'static str,
    pub status: Status,
    pub fold: Fold,
    /// The revision flag a checker uses to select the document's text (`None` for documents without a flag: not applicable ones and supplements with their own checker).
    pub ecn: Option<Ecn>,
    /// Rule IDs the document changed (a rule whose text or limit differs by revision) or created.
    pub rules: &'static [&'static str],
    /// What it changes; or why it does not apply.
    pub note: &'static str,
    /// A short quotation of the document ("To Text"), checked against the extract by `tests/ecn_audit.rs`.
    pub quote: &'static str,
    /// A short quotation of USB 3.2 Revision 1.1 that carries it (`""` when `fold` is `No`), checked against `usb32.txt`.
    pub r11: &'static str,
}

const A: Status = Status::Applied;
const N: Status = Status::NotApplicable;

macro_rules! row {
    ($doc:expr, $title:expr, $st:expr, $fold:expr, $ecn:expr, [$($r:expr),*], $note:expr, $q:expr, $r11:expr) => {
        Audit { doc: $doc, title: $title, status: $st, fold: $fold, ecn: $ecn, rules: &[$($r),*], note: $note, quote: $q, r11: $r11 }
    };
}

/// Every document of the package.
pub const AUDIT: &[Audit] = &[
    row!("USB_3.2_ECN_Gen1_Passthrough_Loopback.txt", "Requirement relaxation on datapath in Gen 1 pass-through loopback", A, Fold::Yes, Some(Ecn::Gen1Passthrough), ["U3-B8"],
        "7.5.11.3.1: in Gen 1 the loopback slave retransmits the received 10b groups exactly (10b domain) or the decoded 8b symbols with every invalid group replaced by K28.4 and its own running disparity (8b domain); Gen 2 retransmits whole blocks; R1.0: the slave shall not modify the received symbols",
        "Replace an error symbol with K28.4", "Replace an error symbol with K28.4"),
    row!("USB_3.2_ECN_Gen1_SSCdf_dt_Limit.txt", "Gen1 SSCdf/dt Limit", N, Fold::Yes, Some(Ecn::Gen1SscDfdt), [],
        "electrical: Table 6-18 SSC df/dt 1250 ppm/us applies to Gen 1 as well; the models have no frequency modulation (README section 8, item 2)",
        "This ECN aligns Gen1 SSCdf/dt requirement with Gen2 of 1250ppm/us.", "1250 (max) 1250 (max)"),
    row!("USB_3.2_ECN_Gen2_SKP_OS_Insertion_in_PollingRxEQ.txt", "Gen 2 SKP OS Insertion in Polling.RxEQ", A, Fold::Yes, Some(Ecn::Gen2SkpRxEq), ["U3-G9"],
        "6.8.1: R1.0 a port shall transmit a SKP OS once every 128 TSEQ OS; the ECN: no more frequent than once every 128 TSEQ OS, and a port may insert none",
        "no more frequent than once every 128", "no more frequent than once every 128"),
    row!("USB_3.2_ECN_NRDY_ERDY_Behavior.txt", "NRDY / ERDY Behavior", A, Fold::No, Some(Ecn::NrdyErdy), ["U3-X10"],
        "8.12.1.2, 8.12.1.4.2.6, 8.12.1.4.2.8, 8.12.4.1: an NRDY (or the Deferred bit) answering an ACK with the Retry bit set has priority; the host ends the retry and the next transaction has no Retry bit. Not in R1.1: R1.1 and R1.0 have no such rule",
        "priority is given to the NRDY", ""),
    row!("USB_3.2_ECN_Re-timer_tPollingSCDLFPSTimeout_Timer_Update.txt", "tPollingSCDLFPSTimeout Timer Definition Update", A, Fold::Yes, Some(Ecn::RetimerPollTimerUpdate), ["U3-R1"],
        "E.3.4.1.1 / E.3.4.1.2: a timer at both ports, started when the Polling.LFPS handshake completes at its receiver, disabled on a successful SCD2 handshake; Polling.RxEQ on a timeout of either port's timer (R1.0: one timer, both ports, exit on the timeout)",
        "upon detecting successful SCD2 handshake", "upon detecting successful SCD2 handshake"),
    row!("USB_3.2_ECN_Remove_WiMax_Friendly_SSC.txt", "Remove WiMax Friendly SSC", N, Fold::Yes, Some(Ecn::RemoveWimax), [],
        "electrical: the -1700 to -5300 ppm radio-friendly profile leaves 6.4.3, Tables 6-17, 6-18, 6-22 and Figure 6-16; the models have no frequency modulation, and the elasticity buffer of the models never sees a frequency offset",
        "removes the radio friendly SSC", "+300 ppm. This frequency delta is managed by an elasticity buffer"),
    row!("USB_3.2_ECN_RetimerEditorial.txt", "Retimer editorial", N, Fold::Yes, Some(Ecn::RetimerEditorial), [],
        "editorial: E.3.11.2.1 names the tRecoveryActiveTimeout timer where the subject was missing; the behaviour (reset and disabled on the exit handshake) is the same in both texts",
        "re-timer shall be reset and disabled upon observing successful exit", "The tRecoveryActiveTimeout timer shall be reset and disabled upon"),
    row!("USB_3.2_ECN_Retimer_Gen1_Clock_Switch_SSCdf_dt.txt", "BLR Gen1 SSCdf/dt Clock Switch Limit", N, Fold::Yes, Some(Ecn::RetimerClockSwitch), [],
        "electrical: Table E-x SSCdf/dt_A < 1400 ppm in 0.2 us and SSCdf/dt_B < 2200 ppm in 1.0 us at the clock switching point of a bit-level re-timer; the ECN calls it informative; a frequency step is not a digital event",
        "short-term SSCdf/dt clock switching requirement", "SSCdf/dt_A"),
    row!("USB_3.2_ECN_Retimer_tPollingSCDLFPSTimeout_timer.txt", "tPollingSCDLFPSTimeout timer definition change", A, Fold::Yes, Some(Ecn::RetimerPollTimer), ["U3-R1"],
        "E.3.4.1.1 / E.3.4.1.2: the same change as the update ECN without the SCD2 disable: a timer at each port, Polling.RxEQ on the timeout of either",
        "Upon timeout of the tPollingSCDLFPSTimeout timer on either one of the ports", "timeout of the tPollingSCDLFPSTimeout timer on either one of the"),
    row!("USB_3.2_ECN_SSP_Partially_Nullified_DPP_CRC32.txt", "SSP partially nullified DPP CRC-32", A, Fold::Yes, Some(Ecn::SspNullDpp), ["U3-G7"],
        "7.2.1.2.2: R1.0 a port may invalidate the CRC-32 of a partially nullified DPP; the ECN: it shall (a valid CRC-32 makes a DPPABORT DPP look like a good one)",
        "but shall invalidate the CRC-32 field", "but shall invalidate the CRC-32 field"),
    row!("USB_3.2_ECN_System_RFI_spec_add_CP0.txt", "System RFI spec: add CP0", N, Fold::No, Some(Ecn::SystemRfi), [],
        "electrical: a new section 6.14, radiated RFI of a Type C port measured with a test fixture in a shielded chamber with a spectrum analyser; CP0 itself is unchanged (rule U3-Q1). Not in R1.1",
        "system level RFI", ""),
    row!("USB_3.2_ECN_TSx_Symbols14_15_No_Check.txt", "TSx Symbols 14 & 15 No Check", A, Fold::Yes, Some(Ecn::TsxNoCheck), ["U3-T7"],
        "6.4.1.2.2: R1.0 receivers may check symbols 14 and 15 of a TS ordered set (identifier or DC balance symbol); the ECN: receivers shall not, so a SRIS re-timer's odd DC balance pair never makes a TS invalid",
        "Receivers shall not check Symbols 14 and 15", "Receivers shall not check Symbols 14 and 15"),
    row!("USB_3.2_ECN_TxEQ_Equalization_Settings.txt", "TxEQ Equalization Settings", N, Fold::Part, Some(Ecn::TxEq), [],
        "electrical: Table 6-21 pre-shoot 1.2 - 3.2 dB and de-emphasis 2.1 - 7.0 dB become a range (R1.1 carries the table, not the sentence 'provides the normative range'); a transmitter equalizer is not modelled",
        "Table 6-21 provides the normative range of pre-shoot and de-emphasis values", "Preshoot (dB) 1.2 3.2 Normative requirement 1"),
    row!("USB_3.2_ECN_UFP_Exit_Condition_Clarification.txt", "UFP Exit Condition Clarification", A, Fold::Yes, Some(Ecn::UfpExit), ["U3-P16"],
        "7.5.1.1.2, 7.5.1.2.3: an upstream port leaves eSS.Disabled for Rx.Detect when VBUS becomes valid or when directed (R1.0: VBUS valid or a USB 2.0 bus reset, no 'directed'; a peripheral's eSS.Disabled.Default also 'when directed', for a PD Data Reset)",
        "transition to Rx.Detect when V BUS transitions to valid or when directed", "transition to Rx.Detect only when V BUS transitions to valid or when directed"),
    row!("USB_3.2_ECN_USB_FW_Update.txt", "USB FW Update", A, Fold::Yes, Some(Ecn::FwUpdate), ["U3-X11"],
        "9.4.14, 9.4.15, Table 9-5, 9-10, 9-14, 9.6.2.8: SET_FW_STATUS (1BH, wValue 0 disallow / 1 allow), GET_FW_STATUS (1AH, wValue 0 state in one byte, wValue 1 SHA256 hash in 32 bytes), FWStatus capability 11H in the BOS; R1.0: the request codes and the capability type are reserved",
        "SET_FW_STATUS", "SET_FW_STATUS"),
    row!("USB_3.2_ECN_VCM_&_TXDetect.txt", "VCM and TxDetect", N, Fold::Yes, Some(Ecn::VcmTxDetect), [],
        "electrical: V TX-DC+AC-CONN -0.5 to 1.0 V at the connector side of the AC capacitors (200 kohm / 50 ohm load) and the V Tx-CM-IDLE-DELTA minimum -300 mV; the models have no voltages",
        "DC+AC voltages at", "Tx-DC+AC_CONN"),
    row!("USB_3_2_ECN_Gen_1x2_SKP_OS_Correction.txt (6.4.3.2, first bullet)", "Gen 1x2 SKP OS Correction: count", A, Fold::Yes, Some(Ecn::Skp1x2Count), ["U3-C7"],
        "6.4.3.2: the Gen 1x2 transmitter inserts the integer result of Y/354 multiplied by one plus the number of re-timers detected in the presence announcement (R1.0 printed: multiplied by the number of re-timers, which is zero without one). E.3.4.2.1 'Gen 2x2' -> 'Gen 1x2' is wording and stays 2x2 in R1.1",
        "multiplied by one plus the number of re-timers", "multiplied by one plus the number of re-timers"),
    row!("USB_3_2_ECN_Gen_1x2_SKP_OS_Correction.txt (6.4.3.1 / 6.4.3.2, padding)", "Gen 1x2 SKP OS Correction: padding and lane alignment", A, Fold::Yes, Some(Ecn::Skp1x2Pad), [],
        "6.4.3.1, 6.4.3.2: a transmitter may pad up to 8 idle symbols before a scheduled SKP OS; at Gen 1x2 the SKP OS is inserted on both lanes simultaneously, idle symbols padding the shorter lane. Logical idle is a legal predecessor of a SKP OS in every revision, so the padding is not a line-level difference; the lane alignment is rule U3-W3",
        "may pad up to 8 idle symbols before the scheduled SKP Ordered Set", "may pad up to 8 idle symbols before the scheduled SKP Ordered Set"),
    row!("USB_3_2_ECN_Gen_1x2_SKP_OS_Correction.txt (6.4.3.1, first bullet)", "Gen 1x2 SKP OS Correction: placement", A, Fold::No, Some(Ecn::Skp1x2Placement), ["U3-C6"],
        "6.4.3.1: a SKP OS directly after each TS1, TS2, header packet, data packet, link command or idle symbol (R1.0 and R1.1 print: TS1, TS2, LMP, TP Data Packet Payload, or Logical idle). Not in R1.1",
        "HP, Data Packet, Link Command, or idle symbol", ""),
    row!("USB_3.2_ECN_BLR_JTF_-_Jitter_Gain_limit_change_.txt", "BLR JTF - Jitter Gain limit change", N, Fold::Yes, Some(Ecn::BlrJtf), [],
        "electrical: Table E-3 jitter gain below 500 kHz 0.1 dB -> 0.15 dB; a jitter transfer function is not a digital event",
        "0.15dB (max)", "0.15dB (max)"),
    row!("USB_3.2_Updated_Appendix_E_REDLINE.txt", "Updated Appendix E (redline)", A, Fold::Yes, Some(Ecn::AppendixE), [],
        "Appendix E as printed in R1.1 (the redline against R1.0): re-driver scope (E.1), re-timer wording (E.2, E.3), the re-timer ECNs above, and the new section E.6 on re-drivers (analog and an internal state machine with no link-level behaviour of its own; not modelled)",
        "Re-drivers are beyond the scope of this document", "Re-driver Architectural Overview and Requirement"),
    row!("superspeed_inter-chip_supplement_1_02_19may2014.txt", "SuperSpeed Inter-Chip (SSIC) supplement 1.02", A, Fold::NotAnEcn, None, ["SSIC-1", "SSIC-2", "SSIC-3", "SSIC-4", "SSIC-5", "SSIC-6"],
        "USB 3.0 over the MIPI M-PHY: the digital protocol it specifies of its own, the Remote Register Access Protocol (RRAP) with its response times and the Table 3-2 link timers, is modelled at the Rust level and runs in Carcilator over a defined-here serial interface (tb_ssic.sv, README 7.53); every section is classified (modelled / reused / gap / M-PHY / info) in docs/ref/usb3/ssic.md, the rules are in docs/ref/usb3/ssic_rules.md; the M-PHY physical layer and its state machine are not USB link behaviour and are not modelled",
        "", ""),
    row!("usb_otg_and_eh_3-0_release_1_1_10may2012.txt", "On-The-Go and Embedded Host supplement 3.0 (1.1)", A, Fold::NotAnEcn, None, ["OTG3-1", "OTG3-2", "OTG3-3", "OTG3-4", "OTG3-5"],
        "the OTG descriptor, the feature selectors NTF_HOST_REL / B3_RSP_ENABLE, the HOST_ROLE_REQUEST notification and the Role Swap Protocol with its Table 5-4 timers are modelled at the event level (Rust) and run in Carcilator on the RTL device as an RSP capable B-device (README 7.52); every section is classified in docs/ref/usb3/otg3.md, the rules are in docs/ref/usb3/otg3_rules.md; HNP, SRP and ADP are the OTG 2.0 protocols of crates/usb; connectors, electrical and the controller state diagrams are not link behaviour",
        "", ""),
];

/// One change the R1.1 redline makes against R1.0.
pub struct R11Change {
    /// Page(s) of the redline PDF carrying red text.
    pub pages: &'static str,
    /// Section of R1.1.
    pub section: &'static str,
    /// The ECN (or Appendix E) behind the change, `None` for a change with no ECN document in the package.
    pub ecn: Option<Ecn>,
    pub status: Status,
    pub rules: &'static [&'static str],
    pub note: &'static str,
    /// A short quotation of the R1.1 text, checked against `usb32.txt`.
    pub quote: &'static str,
}

macro_rules! chg {
    ($pg:expr, $sec:expr, $ecn:expr, $st:expr, [$($r:expr),*], $note:expr, $q:expr) => {
        R11Change { pages: $pg, section: $sec, ecn: $ecn, status: $st, rules: &[$($r),*], note: $note, quote: $q }
    };
}

/// Every group of red text in the R1.1 redline (all 570 pages scanned: 57 pages carry changes).
pub const R11_CHANGES: &[R11Change] = &[
    chg!("1-2", "cover, revision history", None, N, [], "editorial: revision 1.1, June 2022, 'Incorporated errata and ECNs'", "Incorporated errata and ECNs"),
    chg!("99", "6.4.1.2.2", Some(Ecn::TsxNoCheck), A, [], "receivers shall not check TS symbols 14 and 15", "Receivers shall not check Symbols 14 and 15"),
    chg!("101", "6.4.3", Some(Ecn::RemoveWimax), N, [], "electrical: the radio-friendly clock mode leaves the frequency delta text", "+300 ppm. This frequency delta is managed by an elasticity buffer"),
    chg!("102", "6.4.3.2", Some(Ecn::Skp1x2Count), A, [], "Gen 1x2 SKP count multiplied by one plus the number of re-timers", "multiplied by one plus the number of re-timers"),
    chg!("102", "6.4.3.1, 6.4.3.2", Some(Ecn::Skp1x2Pad), A, [], "padding of up to 8 idle symbols before a scheduled SKP OS; the SKP OS on both lanes together", "may pad up to 8 idle symbols before the scheduled SKP Ordered Set"),
    chg!("108", "6.5.3, Table 6-17", Some(Ecn::RemoveWimax), N, [], "electrical: SSC deviation row 4 and notes 3, 4 (radio friendly) removed", "tSSC-FREQ-DEVIATION"),
    chg!("113", "6.7.1, Table 6-18 (UI)", Some(Ecn::RemoveWimax), N, [], "electrical: the 200.34 / 200.46 ps alternate UI limits removed", "199.94 (min)"),
    chg!("113", "6.7.1, Table 6-18 (SSC df/dt)", Some(Ecn::Gen1SscDfdt), N, [], "electrical: SSC df/dt 1250 ppm/us for Gen 1 and Gen 2", "1250 (max) 1250 (max)"),
    chg!("113-114", "6.7.1, Table 6-18 (V Tx-DC+AC_CONN, V TX-DC-CM)", Some(Ecn::VcmTxDetect), N, [], "electrical: connector-side DC+AC window -0.5 / -0.3 to 1.0 V, notes 2 and 3, V TX-DC-CM row", "Tx-DC+AC_CONN"),
    chg!("119", "6.7.5.2, Table 6-21", Some(Ecn::TxEq), N, [], "electrical: pre-shoot / de-emphasis as a Min / Max range, the tap coefficient rows become informative", "Preshoot (dB) 1.2 3.2 Normative requirement 1"),
    chg!("121", "6.8.1", Some(Ecn::Gen2SkpRxEq), A, ["U3-G9"], "a port sends a SKP OS in Polling.RxEQ no more often than once every 128 TSEQ OS and may send none", "no more frequent than once every 128"),
    chg!("125", "6.8.3, Table 6-22 (UI)", Some(Ecn::RemoveWimax), N, [], "electrical: the alternate UI limits removed", "UI does not account for SSC"),
    chg!("127", "6.8.3, Table 6-22 (V RX-CM-DC_CONN)", Some(Ecn::VcmTxDetect), N, [], "electrical: receiver-side connector common mode window and its notes 1, 2", "V RX-CM-DC_CONN"),
    chg!("154", "7.2.1.2.2", Some(Ecn::SspNullDpp), A, ["U3-G7"], "a partially nullified DPP shall invalidate its CRC-32 field", "but shall invalidate the CRC-32 field"),
    chg!("189-199", "7.5 (Z RX-HIGH-IMP-DC-POS references)", None, N, [], "editorial: the references to Table 6-21 become Table 6-22 (the receiver parameters), the tables having been renumbered by the TxEQ ECN", "defined in Table 6-22"),
    chg!("194-195", "7.5.1.1.2, 7.5.1.2.3", Some(Ecn::UfpExit), A, [], "an upstream port leaves eSS.Disabled when VBUS becomes valid or when directed", "or when directed"),
    chg!("232", "7.5.11.3.1", Some(Ecn::Gen1Passthrough), A, [], "Gen 1 loopback slave: 10b domain or 8b domain (K28.4 for an invalid group); Gen 2: whole blocks", "Loopback in the 10b domain"),
    chg!("250, 251, 260", "ch. 8 PTM figures", None, N, [], "editorial: figure captions of the Precision Time Measurement figures (Timestamp Exchange, ITP Transaction, Timestamp Measurement Planes) re-set", "Timestamp"),
    chg!("277", "ch. 8 figure notes", None, N, [], "editorial: Note 1 / Note 2 below the DPH / DPP figure (framing symbols and the SSP length replica are omitted)", "The additional length field following the DPH"),
    chg!("364", "Table 9-5", Some(Ecn::FwUpdate), A, [], "GET_FW_STATUS 26 and SET_FW_STATUS 27 (1AH, 1BH)", "SET_FW_STATUS"),
    chg!("377-379", "9.4.14, 9.4.15, Table 9-10", Some(Ecn::FwUpdate), A, [], "Set Firmware Status, Get Firmware Status (allowed state, SHA256 image hash), events that reset the state", "Set Firmware Status"),
    chg!("383", "Table 9-14", Some(Ecn::FwUpdate), A, [], "FWStatus capability type 11H; reserved codes now start at 12H", "FWStatus Capability"),
    chg!("391-392", "9.6.2.8, Table 9-22", Some(Ecn::FwUpdate), A, [], "FWStatus capability descriptor (bmAttributes bit 0 hash, bit 1 disallow update)", "FWStatus Capability"),
    chg!("521-524, 527", "E.1, E.2 (wording)", Some(Ecn::AppendixE), N, [], "scope and wording: the sentence 'Re-drivers are beyond the scope of this document' is deleted (E.6 now specifies them), 'USB 3.1' naming", "The re-driver does not include a CDR"),
    chg!("534", "E.3.4.1.1, E.3.4.1.2", Some(Ecn::RetimerPollTimerUpdate), A, [], "tPollingSCDLFPSTimeout at both ports, disabled on SCD2, Polling.RxEQ on either port's timeout", "disable the tPollingSCDLFPSTimeout timer upon detecting successful SCD2 handshake"),
    chg!("534", "E.3.4.1.1, E.3.4.1.2", Some(Ecn::RetimerPollTimer), A, [], "the same lines as the update ECN: a timer at each port, Polling.RxEQ on the timeout of either", "timeout of the tPollingSCDLFPSTimeout timer on either one of the"),
    chg!("539-540", "E.3.4.4.1, Table E-x, Figure E-10", Some(Ecn::RetimerClockSwitch), N, [], "electrical: short-term clock switching SSCdf/dt_A / SSCdf/dt_B", "SSCdf/dt_A"),
    chg!("551", "E.3.11.2.1", Some(Ecn::RetimerEditorial), N, [], "editorial: the subject of the timer sentence", "The tRecoveryActiveTimeout timer shall be reset and disabled upon"),
    chg!("552", "E.3.12.1", Some(Ecn::Gen1Passthrough), A, [], "a Gen 1 re-timer in pass-through loopback forwards all data as is, or replaces an error symbol with K28.4 and keeps its own running disparity", "Replace an error symbol with K28.4"),
    chg!("557", "Table E-3", Some(Ecn::BlrJtf), N, [], "electrical: jitter gain below 500 kHz 0.15 dB", "0.15dB (max)"),
    chg!("557-571", "E.6 (new)", Some(Ecn::AppendixE), N, [], "re-driver architecture, link topology, power management, the re-driver logic state machine (Disabled, Connect, Active, Slumber) and its electrical requirements: a repeater that is protocol agnostic, driven by 'directed' inputs from the system; no host, device or hub behaviour at the link pins", "Re-driver Architectural Overview and Requirement"),
];

/// How a rule's text or limit differs between revisions (rules not listed are identical in every revision).
pub struct History {
    pub id: &'static str,
    /// (document, what the document changed), oldest first; the base (R1.0) text is the entry before the first.
    pub changes: &'static [(Ecn, &'static str)],
    pub base: &'static str,
}

pub const HISTORY: &[History] = &[
    History { id: "U3-G9", base: "in Polling.RxEQ a port shall transmit a SKP OS once every 128 TSEQ ordered sets (6.8.1)",
        changes: &[(Ecn::Gen2SkpRxEq, "no more frequent than once every 128 TSEQ ordered sets; a port may also insert none")] },
    History { id: "U3-G7", base: "a partially nullified DPP may fill with idle symbols and may invalidate its CRC-32 (7.2.1.2.2)",
        changes: &[(Ecn::SspNullDpp, "it shall invalidate the CRC-32 field")] },
    History { id: "U3-X10", base: "no rule: R1.0 and R1.1 say nothing about a Retry request answered by NRDY (8.12.1.2)",
        changes: &[(Ecn::NrdyErdy, "an NRDY, or the Deferred bit, in answer to an ACK with Retry cancels the retry: the next ACK TP to the endpoint has no Retry bit")] },
    History { id: "U3-T7", base: "no rule: a receiver may check symbols 14 and 15 of a TS ordered set and treat one with odd values as invalid (6.4.1.2.2)",
        changes: &[(Ecn::TsxNoCheck, "receivers shall not check symbols 14 and 15: a port that receives TS1 with odd symbols 14 / 15 goes on to TS2 within 16 TS1 after the 8 consecutive ones")] },
    History { id: "U3-C6", base: "a Gen 1 SKP OS comes directly after a TS1, TS2, LMP, TP, data packet payload or logical idle (6.4.3.1 as printed; R1.1 prints the same)",
        changes: &[(Ecn::Skp1x2Placement, "after a TS1, TS2, header packet (ITP included), data packet, link command or idle symbol")] },
    History { id: "U3-C7", base: "Gen 1x2: Y/354 SKP OS multiplied by the number of re-timers detected (6.4.3.2 as printed in R1.0: zero without one)",
        changes: &[(Ecn::Skp1x2Count, "Y/354 multiplied by one plus the number of re-timers detected in the presence announcement")] },
    History { id: "U3-B8", base: "a Gen 1 loopback slave shall not modify the received symbols: it retransmits the received code groups (10b domain, 7.5.11.3.1)",
        changes: &[(Ecn::Gen1Passthrough, "or the decoded 8b symbols with every invalid group replaced by K28.4 and its own running disparity (8b domain); a re-timer in pass-through loopback likewise (E.3.12.1)")] },
    History { id: "U3-P16", base: "eSS.Disabled exits: a downstream port when directed; a hub's upstream port on VBUS valid or a USB 2.0 bus reset (7.5.1.1.2); a peripheral's upstream port on VBUS valid or a bus reset with tDisabledCount below 3 (7.5.1.2.3)",
        changes: &[(Ecn::UfpExit, "a hub's upstream port: VBUS valid or when directed (the bus reset exit leaves); a peripheral's upstream port: also when directed (PD Data Reset)")] },
    History { id: "U3-R1", base: "a re-timer has one tPollingSCDLFPSTimeout timer for both ports and leaves Polling.SpeedDetect for Polling.RxEQ on its timeout (E.3.4.1.1, E.3.4.1.2; read here as started when the handshake completed at both receivers)",
        changes: &[(Ecn::RetimerPollTimer, "a timer at each port, started when the Polling.LFPS handshake completes at that port's receiver; Polling.RxEQ on the timeout of either port's timer"), (Ecn::RetimerPollTimerUpdate, "the timer of a port is disabled by a successful SCD2 handshake")] },
    History { id: "U3-X11", base: "bRequest 1AH and 1BH and the device capability type 11H are reserved: a device answers STALL and its BOS has no such capability (Tables 9-5, 9-14)",
        changes: &[(Ecn::FwUpdate, "GET_FW_STATUS (80H 1AH: state in 1 byte, SHA256 hash in 32), SET_FW_STATUS (00H 1BH: disallow / allow) and the FWStatus capability (8 bytes, bmAttributes bit 0 hash, bit 1 disallow update) of the BOS descriptor")] },
];

/// The `vers` text of a rule: `base` when no document changed it.
pub fn vers(id: &str) -> String {
    match HISTORY.iter().find(|h| h.id == id) {
        None => "all".to_string(),
        Some(h) => {
            let mut s = format!("R1.0: {}", h.base);
            for (e, c) in h.changes {
                s.push_str(&format!("; {}: {c}", e.name()));
            }
            s
        }
    }
}
