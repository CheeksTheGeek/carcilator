// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The eUSB2 repeater state machines of chapter 5 (eUSB2 1.2, `eUSB2_1p2_20211217`) as checked state machines: the top level Default / Host /
//! Peripheral machine (5.2), the host repeater machine (5.3: Connect.Detect, Connect.Announce, CM.Reset, Reset.SE0, Reset.Chirp with its four
//! stages, Reset.EOR, L0.Idle / Rx / Tx, Lx.Idle / Resume / Wake) and the peripheral repeater machine (5.4: Connect.Announce,
//! Connect.Acknowledge, Host Reset, Reset.*, L0.*, Lx.*). [`TABLE`] holds every transition with its section; [`next`] adds the transition that
//! is in every state (a Port Reset ends in Default, 5.2.3 / 5.2.4 and the exit list of each state).
//!
//! The events are the decoded digital events the repeater reacts to (the pin level of the eUSB2 side is checked by `eusb2.rs`): Port Reset
//! (XeSE1), Repeater Configuration, the control messages, SOResume / SOWake, the pull-up and SE0 at the USB 2.0 port, the chirps, the
//! EOReset, the start / end of a packet at either port, the timers of 5.3.4.2 and 5.4.4.2 and the Remote Wake / Resume events (defined here:
//! the names of the conditions the exit lists of each state use). [`RsmChecker`] judges the observed state and the observed outputs of a repeater
//! under test after every event against the table; [`RepDevice`] is the Rust twin of `rtl/usb2x_ref/eusb2_rep.sv`.
//!
//! Defined here: an event that is not in the exit list of a state leaves the state (the supplement lists only the transitions); the outputs
//! judged are those a state names (RPD enabled, USB 2.0 transceiver enabled / disabled, eSE1 never driven during Connect.Announce, the ACK of a
//! Repeater Configuration, the TSTROBE of an HS to FS entry) and REP mode (L0.Rx / L0.Tx only: 5.1.2).

use crate::{Ps, Violation};
use periph::rule_enum;

rule_enum! {
    /// An eUSB2 repeater state machine rule.
    pub enum RsmRule {
        DefaultState => ("EUSB-30", "eUSB2 1.2 5.2.2 (Default), 5.2.1 Figure 5-4", "in Default the repeater leaves only on a Repeater Configuration (to Host or Peripheral mode: host mode from Host repeater configuration, peripheral mode from Peripheral repeater configuration); a control message, a connect or any other event is ignored"),
        ConnectStates => ("EUSB-31", "eUSB2 1.2 5.3.1 (Connect.Detect: pull-up detected to Connect.Announce, CM.Test to L0; Connect.Announce: CM.Reset to CM.Reset), 5.4.1 (Connect.Announce to Connect.Acknowledge on logic 1, to Host Reset on the completed acknowledgement)", "the Connect states of the host and the peripheral repeater take their transitions and no other"),
        ResetStates => ("EUSB-32", "eUSB2 1.2 5.3.2, 5.3.3, 5.4.2, 5.4.3 (CM.Reset, Host Reset, Reset.SE0, Reset.Chirp: device chirp, wait for host chirp, host chirp, end; Reset.EOR; Figure 5-7, 5-13)", "the Reset states take the transitions of 5.3.2 - 5.3.3 and 5.4.2 - 5.4.3 in the order device chirp, device chirp ended, host chirp, chirp done, EOReset, and no other"),
        L0States => ("EUSB-33", "eUSB2 1.2 5.3.4, 5.4.4 (L0.Idle, L0.Rx, L0.Tx; Figures 5-8, 5-14)", "L0.Idle goes to Tx / Rx on a packet at the eUSB2 / USB 2.0 port (swapped for the peripheral), to Lx on CM.L1 / CM.L2 / J after CM.FS / SOResume (SOWake), to Reset; L0.Rx and L0.Tx return to L0.Idle at the end of the packet; a high-speed disconnect announcement ends in Default"),
        LxStates => ("EUSB-34", "eUSB2 1.2 5.3.5, 5.4.5 (Lx.Idle, Lx.Resume, Lx.Wake; Figures 5-10, 5-15)", "Lx.Idle goes to Lx.Resume on a Resume, to Lx.Wake on a Remote Wake, to Reset; Lx.Wake goes to Lx.Resume on SOResume / the host Resume and back to Lx.Idle after the wake without Resume; Lx.Resume ends in L0.Idle at the end of the Resume"),
        ResetToDefault => ("EUSB-35", "eUSB2 1.2 5.2.3, 5.2.4 and the exit lists of 5.3.1 - 5.3.5 and 5.4.1 - 5.4.5 (\"shall transition to Default if Port Reset is received\")", "a Port Reset (XeSE1) received in any state of the host or the peripheral repeater ends in Default"),
        Mode => ("EUSB-36", "eUSB2 1.2 5.1.2 (REP: packets forwarded with end to end timing; NREP: Connect, Reset, speed negotiation, Resume, Remote Wake, L1 / L2, control messages, XeSE1), 5.3.4 (L0.Idle NREP; L0.Rx / L0.Tx REP)", "the repeater is in REP mode in L0.Rx and L0.Tx and in NREP mode in every other state"),
        Outputs => ("EUSB-37", "eUSB2 1.2 5.2.2 (Default: USB 2.0 transceiver disabled, RPD, ACK of a Repeater Configuration), 5.3.1 (RPD, FS transceiver at UDSP enabled; Table 5-1: no eSE1 driven by the host repeater), 5.4.1 (UUSP transceivers disabled in Connect.Announce, enabled in Connect.Acknowledge), 5.4.5.1 (RPD in Lx.Idle), 5.3.4.1 (TSTROBE after CM.FS in HS)", "the outputs of the states are those the supplement names: RPD where it is required, the USB 2.0 transceiver state of Default and of the peripheral Connect states, no eSE1 from the host repeater during Connect.Announce, an ACK for a Repeater Configuration and a TSTROBE at the HS to FS entry"),
    }
}

/// The states: `H*` host repeater (eDSPr / eUSPh / UDSP), `P*` peripheral repeater (eUSPr / eDSPp / UUSP).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rs {
    Default = 0,
    HConnDetect,
    HConnAnnounce,
    HCmReset,
    HResetSe0,
    HChirpDev,
    HChirpWait,
    HChirpHost,
    HChirpEnd,
    HResetEor,
    HL0Idle,
    HL0Rx,
    HL0Tx,
    HLxIdle,
    HLxResume,
    HLxWake,
    PConnAnnounce,
    PConnAck,
    PHostReset,
    PResetSe0,
    PChirpDev,
    PChirpWait,
    PChirpHost,
    PChirpEnd,
    PResetEor,
    PL0Idle,
    PL0Rx,
    PL0Tx,
    PLxIdle,
    PLxResume,
    PLxWake,
}

pub const ALL_STATES: [Rs; 31] = [
    Rs::Default, Rs::HConnDetect, Rs::HConnAnnounce, Rs::HCmReset, Rs::HResetSe0, Rs::HChirpDev, Rs::HChirpWait, Rs::HChirpHost, Rs::HChirpEnd, Rs::HResetEor, Rs::HL0Idle, Rs::HL0Rx, Rs::HL0Tx, Rs::HLxIdle, Rs::HLxResume, Rs::HLxWake,
    Rs::PConnAnnounce, Rs::PConnAck, Rs::PHostReset, Rs::PResetSe0, Rs::PChirpDev, Rs::PChirpWait, Rs::PChirpHost, Rs::PChirpEnd, Rs::PResetEor, Rs::PL0Idle, Rs::PL0Rx, Rs::PL0Tx, Rs::PLxIdle, Rs::PLxResume, Rs::PLxWake,
];

impl Rs {
    pub fn from_u8(v: u8) -> Option<Rs> {
        ALL_STATES.get(usize::from(v)).copied()
    }
    pub fn host(self) -> bool {
        (1..=15).contains(&(self as u8))
    }
    pub fn peripheral(self) -> bool {
        (16..=30).contains(&(self as u8))
    }
}

/// The events (decoded digital conditions).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ev {
    PortReset = 0,
    CfgHost,
    CfgPeriph,
    CmRap,
    CmTest,
    CmReset,
    CmFs,
    CmL1,
    CmL2,
    SoResume,
    SoWake,
    PullUp,
    Ed1Announce,
    AckDone,
    Se0Seen,
    DevChirp,
    DevChirpEnd,
    HostChirp,
    ChirpDone,
    EorFsLs,
    EorHs,
    EorDone,
    PktEusb,
    PktUsb2,
    PktEnd,
    JAfterCmFs,
    WakeTimer,
    ResumeTimer,
    DiscAnn,
    RemoteWakeUsb2,
    WakeEusb,
    ResumeUsb2,
    EoResume,
    WakeDoneResume,
    WakeDoneIdle,
    CmFsTimeout,
}

pub const ALL_EVENTS: [Ev; 36] = [
    Ev::PortReset, Ev::CfgHost, Ev::CfgPeriph, Ev::CmRap, Ev::CmTest, Ev::CmReset, Ev::CmFs, Ev::CmL1, Ev::CmL2, Ev::SoResume, Ev::SoWake, Ev::PullUp, Ev::Ed1Announce, Ev::AckDone, Ev::Se0Seen, Ev::DevChirp, Ev::DevChirpEnd, Ev::HostChirp, Ev::ChirpDone,
    Ev::EorFsLs, Ev::EorHs, Ev::EorDone, Ev::PktEusb, Ev::PktUsb2, Ev::PktEnd, Ev::JAfterCmFs, Ev::WakeTimer, Ev::ResumeTimer, Ev::DiscAnn, Ev::RemoteWakeUsb2, Ev::WakeEusb, Ev::ResumeUsb2, Ev::EoResume, Ev::WakeDoneResume, Ev::WakeDoneIdle, Ev::CmFsTimeout,
];

impl Ev {
    pub fn from_u8(v: u8) -> Option<Ev> {
        ALL_EVENTS.get(usize::from(v)).copied()
    }
}

use Ev::*;
use Rs::*;

/// Every transition of the supplement: (state, event, next state, section).
pub const TABLE: &[(Rs, Ev, Rs, &str)] = &[
    (Default, CfgHost, HConnDetect, "5.2.2: Host repeater configuration acknowledged, Host mode, Connect.Detect (5.3.1)"),
    (Default, CfgPeriph, PConnAnnounce, "5.2.2: Peripheral repeater configuration acknowledged, Peripheral mode, Connect.Announce (5.4.1)"),
    // ---- host repeater
    (HConnDetect, PullUp, HConnAnnounce, "5.3.1.1 Exit from Connect.Detect: D+ or D- pull-up detected"),
    (HConnDetect, CmTest, HL0Idle, "5.3.1.1 Exit from Connect.Detect: CM.Test received, L0 with HS termination for the compliance test"),
    (HConnAnnounce, CmReset, HCmReset, "5.3.1.2 Exit from Connect.Announce: CM.Reset detected"),
    (HCmReset, Se0Seen, HResetSe0, "5.3.2 Exit from CM.Reset: eSE0 at eD+/eD- after CM.Reset"),
    (HResetSe0, DevChirp, HChirpDev, "5.3.3.1 Exit from Reset.SE0: device chirp detected at UDSP"),
    (HResetSe0, EorFsLs, HResetEor, "5.3.3.1 Exit from Reset.SE0: FS (LS) operation and logic 1 at eD+ (eD-)"),
    (HChirpDev, DevChirpEnd, HChirpWait, "5.3.3.2 Figure 5-7: device chirp ended"),
    (HChirpWait, HostChirp, HChirpHost, "5.3.3.2 Figure 5-7: host chirp started"),
    (HChirpWait, EorFsLs, HResetEor, "5.3.3.2 Exit from Reset.Chirp: the start of FS / LS EOReset"),
    (HChirpHost, ChirpDone, HChirpEnd, "5.3.3.2 Figure 5-7: end of the K-J chirp forwarding"),
    (HChirpEnd, EorHs, HResetEor, "5.3.3.2 Exit from Reset.Chirp: after the K-J chirps and HS EOReset detected"),
    (HResetEor, EorDone, HL0Idle, "5.3.3.3 Exit from Reset.EOR: L0 upon completing the EOReset"),
    (HL0Idle, PktEusb, HL0Tx, "5.3.4.1 Exit from L0.Idle: un-squelched / idle J to K at eUSPh"),
    (HL0Idle, PktUsb2, HL0Rx, "5.3.4.1 Exit from L0.Idle: un-squelched / idle J to K / SE0 at D+/D-"),
    (HL0Idle, CmL1, HLxIdle, "5.3.4.1 Exit from L0.Idle: CM.L1 (CM.FS) to Lx.Idle"),
    (HL0Idle, CmL2, HLxIdle, "5.3.4.1 Exit from L0.Idle: CM.L2 to Lx.Idle"),
    (HL0Idle, SoResume, HLxResume, "5.3.4.1 Exit from L0.Idle: SOResume to Lx.Resume"),
    (HL0Idle, JAfterCmFs, HLxIdle, "5.3.4.1 Exit from L0.Idle: in HS, J at UDSP after CM.FS and TSTROBE sent, to Lx"),
    (HL0Idle, CmReset, HCmReset, "5.3.4.1 Exit from L0.Idle: CM.Reset received, to Reset (CM.Reset)"),
    (HL0Rx, PktEnd, HL0Idle, "5.3.4.2 Exit from L0.Rx: packet forwarded, idle"),
    (HL0Rx, WakeTimer, HLxWake, "5.3.4.2 Exit from L0.Rx: FS/LS wake timer expires, Lx.Wake"),
    (HL0Tx, PktEnd, HL0Idle, "5.3.4.3 Exit from L0.Tx: transmission completed, squelch / EOP"),
    (HL0Tx, DiscAnn, Default, "5.3.4.3 Exit from L0.Tx: HS device disconnect announcement sent, Default"),
    (HLxIdle, SoResume, HLxResume, "5.3.5.1 Exit from Lx.Idle: Resume detected at eUSPh"),
    (HLxIdle, RemoteWakeUsb2, HLxWake, "5.3.5.1 Exit from Lx.Idle: Remote Wake detected at UDSP"),
    (HLxIdle, CmReset, HCmReset, "5.3.5.1 Exit from Lx.Idle: CM.Reset received, Reset"),
    (HLxResume, EoResume, HL0Idle, "5.3.5.2 Exit from Lx.Resume: EOResume at eUSPh and Resume completed at UDSP"),
    (HLxWake, SoResume, HLxResume, "5.3.5.3 Exit from Lx.Wake: SOResume at eUSPh"),
    (HLxWake, WakeDoneIdle, HLxIdle, "5.3.5.3 Exit from Lx.Wake: TSE0_FILTER timeout and idle J, Lx.Idle"),
    // ---- peripheral repeater
    (PConnAnnounce, Ed1Announce, PConnAck, "5.4.1.1 Exit from Connect.Announce: logic 1 at eD+ (eD-), FS (LS) transceiver and pull-up enabled"),
    (PConnAck, AckDone, PHostReset, "5.4.1.2 Exit from Connect.Acknowledge: the connect acknowledgement completed"),
    (PHostReset, Se0Seen, PResetSe0, "5.4.2.2 Exit from Host Reset: SE0 detected at UUSP"),
    (PResetSe0, DevChirp, PChirpDev, "5.4.3.1 Exit from Reset.SE0: device chirp detected at eDSPp"),
    (PResetSe0, EorFsLs, PResetEor, "5.4.3.1 Exit from Reset.SE0: data J detected at UUSP (FS / LS EOReset)"),
    (PChirpDev, DevChirpEnd, PChirpWait, "5.4.3.2 Figure 5-13: device chirp ended"),
    (PChirpWait, HostChirp, PChirpHost, "5.4.3.2 Figure 5-13: K-J chirps detected"),
    (PChirpWait, EorFsLs, PResetEor, "5.4.3.2 Exit from Reset.Chirp: FS J at UUSP after SE0 without host K-J chirps"),
    (PChirpHost, ChirpDone, PChirpEnd, "5.4.3.2 Figure 5-13: end of the K-J chirp forwarding"),
    (PChirpEnd, Se0Seen, PResetEor, "5.4.3.2 Exit from Reset.Chirp: SE0 after host K-J chirps at UUSP"),
    (PResetEor, EorDone, PL0Idle, "5.4.3.3 Exit from Reset.EOR: L0 upon completing the EOReset"),
    (PL0Idle, PktEusb, PL0Rx, "5.4.4.1 Exit from L0.Idle: un-squelched / data K at eDSPp, L0.Rx"),
    (PL0Idle, PktUsb2, PL0Tx, "5.4.4.1 Exit from L0.Idle: un-squelched / data K / host Resume K at UUSP, L0.Tx"),
    (PL0Idle, CmL1, PLxIdle, "5.4.4.1 Exit from L0.Idle: CM.L1 (CM.FS) in an FS/LS link, Lx"),
    (PL0Idle, CmL2, PLxIdle, "5.4.4.1 Exit from L0.Idle: CM.L2, Lx"),
    (PL0Idle, SoWake, PLxWake, "5.4.4.1 Exit from L0.Idle: SOWake at eDSPp, Lx.Wake"),
    (PL0Idle, JAfterCmFs, PLxIdle, "5.4.4.1 Exit from L0.Idle: HS link, CM.FS, idle J at UUSP before the timer expires and TSTROBE sent, Lx"),
    (PL0Idle, CmFsTimeout, PResetSe0, "5.4.4.1 Exit from L0.Idle: CM.FS and SE0 at UUSP unchanged at the TPR_RESET_FROM_HS expiration, Reset"),
    (PL0Idle, DevChirp, PResetSe0, "5.4.4.1 Exit from L0.Idle: device chirp K at eDSPp after switching to FS, Reset"),
    (PL0Idle, Se0Seen, PResetSe0, "5.4.4.1 Exit from L0.Idle: FS operation, SE0 at UUSP, Reset"),
    (PL0Rx, PktEnd, PL0Idle, "5.4.4.3 Exit from L0.Rx: packet transmitted at D+/D-, squelch / EOP at eD+/eD-"),
    (PL0Rx, DiscAnn, Default, "5.4.4 Figure 5-14: device disconnect / USP port reset announcement, Default"),
    (PL0Tx, PktEnd, PL0Idle, "5.4.4.2 Exit from L0.Tx: squelch or EOP followed by idle J, forwarding completed"),
    (PL0Tx, Se0Seen, PResetSe0, "5.4.4.2 Exit from L0.Tx: SE0 beyond the LS keep-alive duration or the link is FS, Reset"),
    (PL0Tx, ResumeTimer, PLxResume, "5.4.4.2 Exit from L0.Tx: the Resume timer expires, Lx.Resume"),
    (PLxIdle, ResumeUsb2, PLxResume, "5.4.5.1 Exit from Lx.Idle: Resume detected at UUSP"),
    (PLxIdle, WakeEusb, PLxWake, "5.4.5.1 Exit from Lx.Idle: Remote Wake detected at eDSPp"),
    (PLxIdle, Se0Seen, PResetSe0, "5.4.5.1 Exit from Lx.Idle: SE0 detected at UUSP, Reset"),
    (PLxResume, EoResume, PL0Idle, "5.4.5.2 Exit from Lx.Resume: EOResume at UUSP, L0.Idle"),
    (PLxWake, WakeDoneResume, PLxResume, "5.4.5.3 Figure 5-15: wake completion with host Resume, Lx.Resume"),
    (PLxWake, WakeDoneIdle, PLxIdle, "5.4.5.3 Figure 5-15: wake completion without host Resume, Lx.Idle"),
];

/// The transition function: the table, a Port Reset from every state, and a state that does not list the event stays.
pub fn next(s: Rs, e: Ev) -> Rs {
    if e == PortReset {
        return Default;
    }
    TABLE.iter().find(|r| r.0 == s && r.1 == e).map_or(s, |r| r.2)
}

/// REP mode in this state (L0.Rx, L0.Tx).
pub fn rep(s: Rs) -> bool {
    matches!(s, HL0Rx | HL0Tx | PL0Rx | PL0Tx)
}

/// The outputs of the repeater the supplement names (`None`: not judged).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Out {
    pub rep: bool,
    pub rpd: bool,
    pub tx2: bool,
    pub ese1: bool,
    pub ack: bool,
    pub strobe: bool,
}

pub fn expected_rpd(s: Rs) -> Option<bool> {
    match s {
        Default | HConnDetect | HConnAnnounce | HCmReset | PConnAnnounce | PLxIdle => Some(true),
        _ => None,
    }
}

pub fn expected_tx2(s: Rs) -> Option<bool> {
    match s {
        Default | PConnAnnounce => Some(false),
        HConnDetect | PConnAck => Some(true),
        _ => None,
    }
}

/// What the repeater reports after one event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RsDut {
    pub state: Rs,
    pub out: Out,
}

impl RsDut {
    pub fn to_word(&self) -> u32 {
        let o = &self.out;
        (self.state as u32) | (u32::from(o.rep) << 5) | (u32::from(o.rpd) << 6) | (u32::from(o.tx2) << 7) | (u32::from(o.ese1) << 8) | (u32::from(o.ack) << 9) | (u32::from(o.strobe) << 10)
    }
    pub fn from_word(w: u32) -> Option<RsDut> {
        Some(RsDut { state: Rs::from_u8((w & 31) as u8)?, out: Out { rep: w >> 5 & 1 != 0, rpd: w >> 6 & 1 != 0, tx2: w >> 7 & 1 != 0, ese1: w >> 8 & 1 != 0, ack: w >> 9 & 1 != 0, strobe: w >> 10 & 1 != 0 } })
    }
}

/// The correct outputs of a repeater that is in `s` after having processed `e` from `from`.
pub fn good_outputs(from: Rs, e: Option<Ev>, s: Rs) -> Out {
    Out {
        rep: rep(s),
        rpd: expected_rpd(s).unwrap_or(true),
        tx2: expected_tx2(s).unwrap_or(matches!(s, HChirpDev | HChirpWait | HChirpHost | HChirpEnd | HL0Idle | HL0Rx | HL0Tx | PL0Idle | PL0Rx | PL0Tx)),
        ese1: false,
        ack: from == Default && matches!(e, Some(CfgHost | CfgPeriph)),
        strobe: matches!(from, HL0Idle | PL0Idle) && e == Some(JAfterCmFs),
    }
}

/// The judge of the state sequence of a repeater under test.
pub struct RsmChecker {
    v: Vec<Violation<RsmRule>>,
    prev: Option<Rs>,
    pub events: u64,
    pub transitions: u64,
    /// every (state, event) pair of the table seen taken
    pub rows_seen: Vec<bool>,
    pub states_seen: u32,
}

impl std::default::Default for RsmChecker {
    fn default() -> RsmChecker {
        RsmChecker::new()
    }
}

fn group_rule(s: Rs) -> RsmRule {
    match s {
        Default => RsmRule::DefaultState,
        HConnDetect | HConnAnnounce | PConnAnnounce | PConnAck => RsmRule::ConnectStates,
        HCmReset | HResetSe0 | HChirpDev | HChirpWait | HChirpHost | HChirpEnd | HResetEor | PHostReset | PResetSe0 | PChirpDev | PChirpWait | PChirpHost | PChirpEnd | PResetEor => RsmRule::ResetStates,
        HL0Idle | HL0Rx | HL0Tx | PL0Idle | PL0Rx | PL0Tx => RsmRule::L0States,
        HLxIdle | HLxResume | HLxWake | PLxIdle | PLxResume | PLxWake => RsmRule::LxStates,
    }
}

impl RsmChecker {
    pub fn new() -> RsmChecker {
        RsmChecker { v: Vec::new(), prev: None, events: 0, transitions: 0, rows_seen: vec![false; TABLE.len()], states_seen: 1 }
    }

    pub fn violations(&self) -> &[Violation<RsmRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<RsmRule> {
        let mut r: Vec<RsmRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: RsmRule, t: Ps, msg: String) {
        self.v.push(Violation { rule, t, msg });
    }

    /// The repeater reported `now` at `t` after the event `ev` (None: no event) was applied to the state `prev` it reported before.
    pub fn step(&mut self, t: Ps, ev: Option<Ev>, now: &RsDut) {
        let Some(prev) = self.prev else {
            self.prev = Some(now.state);
            return;
        };
        self.events += u64::from(ev.is_some());
        let want = ev.map_or(prev, |e| next(prev, e));
        if now.state != want {
            let rule = if ev == Some(PortReset) { RsmRule::ResetToDefault } else { group_rule(prev) };
            self.viol(rule, t, format!("{prev:?} on {ev:?}: {:?}, the supplement calls for {want:?}", now.state));
        } else if let Some(e) = ev {
            if now.state != prev {
                self.transitions += 1;
            }
            if let Some(i) = TABLE.iter().position(|r| r.0 == prev && r.1 == e) {
                self.rows_seen[i] = true;
            }
        }
        self.states_seen |= 1 << (now.state as u32);
        // the mode and the outputs of the state now reported
        if now.out.rep != rep(now.state) {
            self.viol(RsmRule::Mode, t, format!("{:?}: {} mode", now.state, if now.out.rep { "REP" } else { "NREP" }));
        }
        let good = good_outputs(prev, ev, now.state);
        let mut bad = Vec::new();
        if let Some(x) = expected_rpd(now.state)
            && now.out.rpd != x
        {
            bad.push(format!("RPD {}", u8::from(now.out.rpd)));
        }
        if let Some(x) = expected_tx2(now.state)
            && now.out.tx2 != x
        {
            bad.push(format!("USB 2.0 transceiver {}", u8::from(now.out.tx2)));
        }
        if now.state == HConnAnnounce && now.out.ese1 {
            bad.push("eSE1 driven".to_string());
        }
        if now.out.ack != good.ack {
            bad.push(format!("ACK {} for a Repeater Configuration", u8::from(now.out.ack)));
        }
        if now.out.strobe != good.strobe {
            bad.push(format!("TSTROBE {}", u8::from(now.out.strobe)));
        }
        if !bad.is_empty() {
            self.viol(RsmRule::Outputs, t, format!("{:?}: {}", now.state, bad.join(", ")));
        }
        self.prev = Some(now.state);
    }
}

/// The Rust twin of `rtl/usb2x_ref/eusb2_rep.sv`: the state machine with its outputs. `a` = the event code + 1 (0: no event).
///
/// Faults (the RTL's `fault` has the same numbers): 1 Default accepts CM.Reset (EUSB-30), 2 Connect.Announce + CM.Reset skips CM.Reset
/// (EUSB-31), 3 Reset.SE0 + device chirp skips Reset.Chirp (EUSB-32), 4 L0.Idle + CM.L1 goes to Lx.Resume (EUSB-33), 5 Lx.Wake + wake
/// without Resume goes to L0.Idle (EUSB-34), 6 Reset.Chirp (host chirp) ignores Port Reset (EUSB-35), 7 REP mode in L0.Idle (EUSB-36),
/// 8 the USB 2.0 transceiver enabled in Default (EUSB-37), 9 no ACK of a Repeater Configuration (EUSB-37), 10 eSE1 driven in
/// Connect.Announce (EUSB-37), 11 no TSTROBE at the HS to FS entry (EUSB-37).
pub struct RepDevice {
    pub fault: u8,
    state: Rs,
    out: RsDut,
}

impl RepDevice {
    pub fn new(fault: u8) -> RepDevice {
        let mut d = RepDevice { fault, state: Default, out: RsDut { state: Default, out: good_outputs(Default, None, Default) } };
        d.out = d.report(Default, None);
        d
    }

    fn report(&self, from: Rs, e: Option<Ev>) -> RsDut {
        let mut o = good_outputs(from, e, self.state);
        match (self.fault, self.state) {
            (7, HL0Idle) => o.rep = true,
            (8, Default) => o.tx2 = true,
            (9, _) => o.ack = false,
            (10, HConnAnnounce) => o.ese1 = true,
            (11, _) => o.strobe = false,
            _ => {}
        }
        RsDut { state: self.state, out: o }
    }

    pub fn tick(&mut self, a: u32) -> u32 {
        let e = if a == 0 { None } else { Ev::from_u8((a - 1) as u8) };
        let from = self.state;
        if let Some(e) = e {
            let mut n = next(from, e);
            match (self.fault, from, e) {
                (1, Default, CmReset) => n = HCmReset,
                (2, HConnAnnounce, CmReset) => n = HResetSe0,
                (3, HResetSe0, DevChirp) => n = HResetEor,
                (4, HL0Idle, CmL1) => n = HLxResume,
                (5, PLxWake, WakeDoneIdle) => n = PL0Idle,
                (6, HChirpHost, PortReset) => n = HChirpHost,
                _ => {}
            }
            self.state = n;
        }
        self.out = self.report(from, e);
        self.out.to_word()
    }
}

/// The shortest event path from Default to `target` (breadth first over the table).
pub fn path_to(target: Rs) -> Vec<Ev> {
    let mut best: std::collections::HashMap<Rs, Vec<Ev>> = std::collections::HashMap::new();
    best.insert(Default, Vec::new());
    let mut q = std::collections::VecDeque::from([Default]);
    while let Some(s) = q.pop_front() {
        let p = best[&s].clone();
        for r in TABLE.iter().filter(|r| r.0 == s) {
            if let std::collections::hash_map::Entry::Vacant(e) = best.entry(r.2) {
                let mut np = p.clone();
                np.push(r.1);
                e.insert(np);
                q.push_back(r.2);
            }
        }
    }
    best.remove(&target).unwrap_or_default()
}

/// The SystemVerilog transition function `rsm_next` generated from [`TABLE`] (`rtl/usb2x_ref/eusb2_rep_tbl.svh`).
pub fn sv_table() -> String {
    let mut s = String::from("// Generated from usb::eusb2_rsm::TABLE by crates/usb/tests/eusb2x.rs (USB_WRITE_CATALOGUE=1). Do not edit.\n// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.\nfunction automatic logic [4:0] rsm_next(input logic [4:0] st, input logic [5:0] ev);\n  rsm_next = st;\n  if (ev == 6'd0) rsm_next = 5'd0;\n  else begin\n    case ({st, ev})\n");
    for r in TABLE {
        s.push_str(&format!("      {{5'd{}, 6'd{}}}: rsm_next = 5'd{}; // {:?} {:?} -> {:?}: {}\n", r.0 as u8, r.1 as u8, r.2 as u8, r.0, r.1, r.2, r.3));
    }
    s.push_str("      default: ;\n    endcase\n  end\nendfunction\n");
    s
}
