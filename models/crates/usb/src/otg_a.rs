// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The A-device state machine of the OTG and Embedded Host Supplement to the USB Revision 3.0 Specification (revision 1.1, 2012-05-10):
//! the common state diagram (6.1: a_idle, a_wait_vrise, a_wait_vfall, a_vbus_err), the USB 2.0 A-device states it points to (OTG 2.0
//! version 1.1a 7.1: a_wait_bcon, a_host, a_suspend, a_peripheral), the USB 3.0 A-device state diagram (6.2: the downstream states
//! a3_ds_* and the upstream states a3_us_*) with its all-states transitions (6.2.1), the outputs drv_vbus / conn_stat / super_speed of every
//! state, the timers (6.4.6, Table 6-7; OTG 2.0 7.4.5), the B-connect debounce (OTG 2.0 5.2.3: TA_BCON_SDB, TA_BCON_LDB, TA_BCON_SDB_WIN)
//! and the Role Swap Protocol timing (3.0 Table 5-4).
//!
//! The machine is the pair of the USB 2.0 state `s2` and the USB 3.0 state `s3` (`S3::None` while no SuperSpeed session exists): the
//! supplement lets an A-device be in both diagrams at once ("a simultaneous transition ... to both the USB 2.0 and USB 3.0 state diagrams",
//! 6.1; "During an active SuperSpeed session, an A-device shall stay ... in the a_wait_bcon state"). [`next`] is the transition function of
//! the supplement (the checker's reference), [`AChecker`] judges the observed state sequence of a device under test cycle by cycle against it,
//! [`ADevice`] is the Rust twin of `rtl/usb2x_ref/otg_a.sv`.
//!
//! Defined here (the supplement leaves them open): the priority between transitions whose conditions can hold together (all-states
//! transitions first, then the exits to a_wait_vfall / a_vbus_err, then the state's own list in the order the supplement gives it); the
//! three Polling and Recovery timers of the LTSSM are one timer each started on entry with the duration of the sub-state the link is in
//! (`POLL_SUB`, `REC_SUB`); the recovery timer runs only while the link is in Recovery (`LINK_RECOV`); a_wait_bcon is held (b_conn and
//! its timer ignored) while a SuperSpeed session is active; a timer with a single value in its source is allowed 1 percent for the end;
//! the figure of the supplement gives a3_ds_resetting conn_stat = TRUE where the text (6.2.9) says FALSE: not judged.

use crate::{Ps, Violation};
use periph::rule_enum;

pub const US: Ps = 1_000_000;
pub const MS: Ps = 1_000_000_000;
pub const SEC: Ps = 1_000 * MS;
/// One tick of the device model (and of the Carcilator run): 1 us.
pub const TICK_PS: Ps = US;

// Timers (ps): the minimum (the timeout shall not come earlier) and the maximum (the timeout shall have come by then).
pub const T_A_VBUS_RISE: Ps = 100 * MS;
pub const T_SSEND_LKG: Ps = SEC;
pub const T_A_WAIT_BCON_MIN: Ps = 1_100 * MS;
pub const T_A_WAIT_BCON_MAX: Ps = 30 * SEC;
pub const T_A_AIDL_BDIS_MIN: Ps = 200 * MS;
pub const T_A_BIDL_ADIS_MIN: Ps = 155 * MS;
pub const T_A_BIDL_ADIS_MAX: Ps = 200 * MS;
pub const T_POLL_LFPS: Ps = 360 * MS;
pub const T_POLL_ACTIVE: Ps = 12 * MS;
pub const T_POLL_IDLE: Ps = 2 * MS;
pub const T_REC_ACTIVE: Ps = 12 * MS;
pub const T_REC_CONFIG: Ps = 6 * MS;
pub const T_REC_IDLE: Ps = 2 * MS;
pub const T_RESET_ERROR_MIN: Ps = 100 * MS;
pub const T_RESET_ERROR_MAX: Ps = 200 * MS;
pub const T_RSP_CNF_ERR_MIN: Ps = 150 * MS;
pub const T_RSP_CNF_ERR_MAX: Ps = 200 * MS;
pub const T_RSP_ACK_ERR_MIN: Ps = 2_500 * MS;
pub const T_RSP_ACK_ERR_MAX: Ps = 3_000 * MS;
pub const T_RSP_WRST_ERR_MIN: Ps = 150 * MS;
pub const T_RSP_WRST_ERR_MAX: Ps = 200 * MS;
pub const T_RSP_ENABLE: Ps = 2 * SEC;
pub const T_RSP_ACK: Ps = 2 * SEC;
pub const T_RSP_CNF: Ps = 100 * MS;
pub const T_RSP_WRST: Ps = 100 * MS;
pub const T_A_BCON_ARST: Ps = 30 * SEC;
/// TA_BCON_SDB (OTG 2.0 Table 5-1, "2.5 us": the unit is the Greek mu glyph the text of the package loses, read from the PDF page).
pub const T_A_BCON_SDB: Ps = 2_500_000;
pub const T_A_BCON_LDB: Ps = 100 * MS;
pub const T_A_BCON_SDB_WIN: Ps = 100 * MS;

rule_enum! {
    /// An OTG A-device state machine rule.
    pub enum AdevRule {
        Usb2States => ("OTG-20", "OTG 3.0 supplement 6.1.1 - 6.1.4 (common states), OTG 2.0 7.1.1 - 7.1.6 (a_wait_bcon, a_host, a_suspend, a_peripheral)", "the USB 2.0 A-device state follows its diagram: every state takes the exit its inputs call for (a_bus_drop / id to a_wait_vfall, an overcurrent condition (a_vbus_vld FALSE) to a_vbus_err, b_conn, a_bus_req, the timers) and no other"),
        DownstreamStates => ("OTG-21", "OTG 3.0 supplement 6.2.2 - 6.2.11 (a3_ds_disconnected, training, host, rsp, swapping, compliance, loopback, resetting, error, disabled)", "the downstream USB 3.0 A-device states take the transitions of their section and no other"),
        UpstreamStates => ("OTG-22", "OTG 3.0 supplement 6.2.12 - 6.2.16.1 (a3_us_disconnected, training, peripheral, rsp, swapping, error)", "the upstream USB 3.0 A-device states take the transitions of their section and no other"),
        AllStates => ("OTG-23", "OTG 3.0 supplement 6.1.2, 6.2.1 (all states: a_wait_vfall, a_vbus_err, a3_ds_disabled, a3_ds_resetting) and 6.1 (simultaneous entry to a_wait_bcon and a3_ds_disconnected / a3_ds_disabled)", "the transitions that apply to every USB 3.0 state (a_bus_drop or id to a_wait_vfall, overcurrent to a_vbus_err, a3_ss_disabled to a3_ds_disabled, a directed warm / hot reset to a3_ds_resetting) are taken, the SuperSpeed state ends with the session, and it starts together with a_wait_bcon"),
        Outputs => ("OTG-24", "OTG 3.0 supplement 6.2.2 - 6.2.16.1 and Figure 6-2 (drv_vbus, conn_stat, super_speed of every state), OTG 2.0 7.1 (loc_conn, loc_sof)", "drv_vbus, conn_stat and super_speed of every state are those the supplement gives (conn_stat of a3_ds_resetting is not judged: the figure and the text differ); loc_conn is TRUE in a_peripheral, loc_sof in a_host"),
        Timers => ("OTG-25", "OTG 3.0 supplement 6.4.6, Table 6-7 (timers started on entry to, reset on exit from their state), tPollingLFPSTimeout 360 ms, tPollingActiveTimeout 12 ms, tPollingIdleTimeout 2 ms, tRecoveryActiveTimeout 12 ms, tRecoveryConfigurationTimeout 6 ms, tRecoveryIdleTimeout 2 ms (USB 3.2 Table 7-12), tTimeForResetError 100 - 200 ms, TRSP_CNF_ERR 150 - 200 ms, TRSP_ACK_ERR 2.5 - 3 s, TRSP_WRST_ERR 150 - 200 ms (Table 5-4); OTG 2.0 7.4.5, Table 5-1 (TA_VBUS_RISE 100 ms, TSSEND_LKG 1 s, TA_WAIT_BCON 1.1 - 30 s, TA_AIDL_BDIS 200 ms min, TA_BIDL_ADIS 155 - 200 ms)", "a timer times out neither before its time since the entry to its state nor (where the source gives a maximum, or one percent after a single value: defined here) after it"),
        Debounce => ("OTG-26", "OTG 2.0 5.2.3, Table 5-1 (TA_BCON_SDB 2.5 us, TA_BCON_LDB 100 ms, TA_BCON_SDB_WIN 100 ms)", "the A-device recognises a B-connect (b_conn) only after the pull-up has been stable for TA_BCON_SDB (2.5 us); after an SRP, or when the B-device connected more than TA_BCON_SDB_WIN (100 ms) after a_wait_bcon was entered, only after TA_BCON_LDB (100 ms)"),
        RspTiming => ("OTG-27", "OTG 3.0 supplement 5.4.1, Table 5-4 (TRSP_ENABLE 2 s, TRSP_ACK 2 s, TRSP_CNF 100 ms, TRSP_WRST 100 ms); OTG 2.0 5.2.1, Table 5-1 (TA_BCON_ARST 30 s)", "SET_FEATURE enabling RSP follows the configuration within 2 s, the downstream port's SET_FEATURE (NTF_HOST_REL) follows the INITIATE notification within 2 s, the upstream port's CONFIRM notification follows that SET_FEATURE within 100 ms, the downstream warm reset follows the CONFIRM within 100 ms, and the A-device resets the bus within 30 s of the B-connect"),
    }
}

/// The USB 2.0 state (the common diagram and the states of OTG 2.0 7.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S2 {
    AIdle = 0,
    WaitVrise,
    WaitBcon,
    Host,
    Suspend,
    Peripheral,
    VbusErr,
    WaitVfall,
    /// the B-device starting state (the machine left: id = TRUE on an OTG device)
    BIdle,
}

impl S2 {
    pub fn from_u8(v: u8) -> Option<S2> {
        use S2::*;
        [AIdle, WaitVrise, WaitBcon, Host, Suspend, Peripheral, VbusErr, WaitVfall, BIdle].get(usize::from(v)).copied()
    }
}

/// The USB 3.0 state (Figure 6-2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum S3 {
    None = 0,
    DsDisabled,
    DsDisconnected,
    DsTraining,
    DsHost,
    DsRsp,
    DsSwapping,
    DsCompliance,
    DsLoopback,
    DsResetting,
    DsError,
    UsDisconnected,
    UsTraining,
    UsPeripheral,
    UsRsp,
    UsSwapping,
    UsError,
}

impl S3 {
    pub fn from_u8(v: u8) -> Option<S3> {
        use S3::*;
        [None, DsDisabled, DsDisconnected, DsTraining, DsHost, DsRsp, DsSwapping, DsCompliance, DsLoopback, DsResetting, DsError, UsDisconnected, UsTraining, UsPeripheral, UsRsp, UsSwapping, UsError].get(usize::from(v)).copied()
    }
    pub fn downstream(self) -> bool {
        matches!(self, S3::DsDisabled | S3::DsDisconnected | S3::DsTraining | S3::DsHost | S3::DsRsp | S3::DsSwapping | S3::DsCompliance | S3::DsLoopback | S3::DsResetting | S3::DsError)
    }
    pub fn upstream(self) -> bool {
        matches!(self, S3::UsDisconnected | S3::UsTraining | S3::UsPeripheral | S3::UsRsp | S3::UsSwapping | S3::UsError)
    }
}

/// The input bits (an index each; the Carcilator bench writes one per tick). Names are the supplement's.
pub mod i {
    pub const ID: u32 = 0;
    pub const A_BUS_DROP: u32 = 1;
    pub const A_BUS_REQ: u32 = 2;
    pub const A_SRP_DET: u32 = 3;
    pub const ADP_CHANGE: u32 = 4;
    pub const POWER_UP: u32 = 5;
    pub const A_VBUS_VLD: u32 = 6;
    /// the B-device's D+ pull-up is seen (the debounce of b_conn starts)
    pub const BPU: u32 = 7;
    /// the B-connect follows an SRP
    pub const SRP_INIT: u32 = 8;
    pub const A_SET_B_HNP_EN: u32 = 9;
    pub const A_CLR_ERR: u32 = 10;
    pub const A3_B_HRESET_DETECT: u32 = 11;
    pub const A3_B_RX_TERM: u32 = 12;
    pub const A3_B_WRESET_DETECT: u32 = 13;
    pub const A3_COMPLIANCE_MODE_ENTRY: u32 = 14;
    pub const A3_DS_TRAINING_SUCCESS: u32 = 15;
    pub const A3_HOT_RESET: u32 = 16;
    pub const A3_LOOPBACK_EXIT: u32 = 17;
    pub const A3_LOOPBACK_EXIT_ERROR: u32 = 18;
    pub const A3_LOOPBACK_SET: u32 = 19;
    pub const A3_NTF_HOST_REQ_INIT: u32 = 20;
    pub const A3_PORT_CFG_ERROR: u32 = 21;
    pub const A3_RESET_COMPLETE: u32 = 22;
    pub const A3_SS_DISABLED: u32 = 23;
    pub const A3_U1_U2_EXIT_FAIL: u32 = 24;
    pub const A3_US_TRAINING_SUCCESS: u32 = 25;
    pub const A3_WARM_RESET: u32 = 26;
    pub const WRESET_RSP_COMPLETE: u32 = 27;
    pub const B3_NTF_HOST_REQ_INIT: u32 = 28;
    pub const B3_NTF_HOST_REL: u32 = 29;
    pub const US_RX_DETECT_LIMIT_REACHED: u32 = 30;
    pub const OTG: u32 = 31;
    pub const EH: u32 = 32;
    pub const SS_HOST_SUPPORT: u32 = 33;
    pub const POLL_SUB0: u32 = 34;
    pub const POLL_SUB1: u32 = 35;
    pub const REC_SUB0: u32 = 36;
    pub const REC_SUB1: u32 = 37;
    pub const NTF_CONFIRM: u32 = 38;
    pub const CFG_SEL: u32 = 39;
    pub const LINK_RECOV: u32 = 40;
    pub const COUNT: u32 = 41;
}

pub fn bit(inp: u64, n: u32) -> bool {
    inp >> n & 1 == 1
}

/// The timeout flags of the device (bit numbers of [`Dut::tm`]).
pub mod tm {
    pub const POLL: u16 = 1 << 0;
    pub const RXDET: u16 = 1 << 1;
    pub const REC: u16 = 1 << 2;
    pub const CNF: u16 = 1 << 3;
    pub const ACK: u16 = 1 << 4;
    pub const WRST: u16 = 1 << 5;
    pub const VRISE: u16 = 1 << 6;
    pub const VFALL: u16 = 1 << 7;
    pub const BCON: u16 = 1 << 8;
    pub const AIDL: u16 = 1 << 9;
    pub const BIDL: u16 = 1 << 10;
}

/// What the device reports at one cycle (the output word `b`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dut {
    pub s2: S2,
    pub s3: S3,
    pub dv: bool,
    pub cs: bool,
    pub ss: bool,
    pub lc: bool,
    pub ls: bool,
    /// the debounced B-connect (an input of the diagram, produced by the device's debouncer)
    pub b_conn: bool,
    /// a_bus_req as the application presents it (the device's application releases it for the role swap)
    pub req: bool,
    /// a3_set_b3_rsp_en: SET_FEATURE enabling RSP was issued
    pub rsp_en: bool,
    pub tm: u16,
    /// one-cycle pulses: SET_FEATURE (NTF_HOST_REL) sent, Device Notification CONFIRM sent, warm reset issued, bus reset generated
    pub ev_sf_rel: bool,
    pub ev_ntf_conf: bool,
    pub ev_wreset: bool,
    pub ev_busreset: bool,
}

impl Dut {
    pub fn to_word(&self) -> u32 {
        (self.s2 as u32)
            | ((self.s3 as u32) << 4)
            | (u32::from(self.dv) << 9)
            | (u32::from(self.cs) << 10)
            | (u32::from(self.ss) << 11)
            | (u32::from(self.lc) << 12)
            | (u32::from(self.ls) << 13)
            | (u32::from(self.b_conn) << 14)
            | (u32::from(self.req) << 15)
            | (u32::from(self.rsp_en) << 16)
            | (u32::from(self.tm) << 17)
            | (u32::from(self.ev_sf_rel) << 28)
            | (u32::from(self.ev_ntf_conf) << 29)
            | (u32::from(self.ev_wreset) << 30)
            | (u32::from(self.ev_busreset) << 31)
    }
    /// `None` when a state field holds no state.
    pub fn from_word(w: u32) -> Option<Dut> {
        Some(Dut {
            s2: S2::from_u8((w & 15) as u8)?,
            s3: S3::from_u8(((w >> 4) & 31) as u8)?,
            dv: w >> 9 & 1 != 0,
            cs: w >> 10 & 1 != 0,
            ss: w >> 11 & 1 != 0,
            lc: w >> 12 & 1 != 0,
            ls: w >> 13 & 1 != 0,
            b_conn: w >> 14 & 1 != 0,
            req: w >> 15 & 1 != 0,
            rsp_en: w >> 16 & 1 != 0,
            tm: ((w >> 17) & 0x7FF) as u16,
            ev_sf_rel: w >> 28 & 1 != 0,
            ev_ntf_conf: w >> 29 & 1 != 0,
            ev_wreset: w >> 30 & 1 != 0,
            ev_busreset: w >> 31 & 1 != 0,
        })
    }
}

/// The inputs of one transition: the bench's input bits plus what the device itself reports.
#[derive(Clone, Copy, Debug)]
pub struct Eff {
    pub inp: u64,
    pub b_conn: bool,
    pub req: bool,
    pub rsp_en: bool,
    pub tm: u16,
}

impl Eff {
    pub fn of(inp: u64, d: &Dut) -> Eff {
        Eff { inp, b_conn: d.b_conn, req: d.req, rsp_en: d.rsp_en, tm: d.tm }
    }
    fn f(&self, n: u32) -> bool {
        bit(self.inp, n)
    }
    fn t(&self, m: u16) -> bool {
        self.tm & m != 0
    }
}

/// A SuperSpeed session is active (the USB 2.0 diagram stays in a_wait_bcon).
fn ss_active(s3: S3) -> bool {
    s3 != S3::None && s3 != S3::DsDisabled
}

/// The transition function of the A-device (the reference of the checker).
pub fn next(s2: S2, s3: S3, e: &Eff) -> (S2, S3) {
    use S2::*;
    use S3 as X;
    let otg = e.f(i::OTG);
    let eh = e.f(i::EH);
    let leave = (otg && e.f(i::ID)) || e.f(i::A_BUS_DROP);
    let ovc = !e.f(i::A_VBUS_VLD);
    // ---- the USB 2.0 / common diagram
    let n2 = match s2 {
        AIdle => {
            if otg && e.f(i::ID) {
                BIdle
            } else if !e.f(i::A_BUS_DROP) && (e.f(i::A_BUS_REQ) || e.f(i::A_SRP_DET) || e.f(i::ADP_CHANGE) || e.f(i::POWER_UP)) {
                WaitVrise
            } else {
                AIdle
            }
        }
        WaitVrise => {
            if leave || e.t(tm::VRISE) {
                WaitVfall
            } else if !ovc {
                WaitBcon
            } else {
                WaitVrise
            }
        }
        WaitBcon => {
            let held = ss_active(s3);
            if leave || (e.t(tm::BCON) && !held) {
                WaitVfall
            } else if ovc {
                VbusErr
            } else if e.b_conn && !held {
                Host
            } else {
                WaitBcon
            }
        }
        Host => {
            if leave {
                WaitVfall
            } else if ovc {
                VbusErr
            } else if !e.b_conn {
                WaitBcon
            } else if !e.req {
                Suspend
            } else {
                Host
            }
        }
        Suspend => {
            if leave || (e.t(tm::AIDL) && !eh) {
                WaitVfall
            } else if ovc {
                VbusErr
            } else if !e.b_conn && e.f(i::A_SET_B_HNP_EN) && !eh {
                Peripheral
            } else if e.req {
                Host
            } else if !e.b_conn {
                WaitBcon
            } else {
                Suspend
            }
        }
        Peripheral => {
            if leave {
                WaitVfall
            } else if ovc {
                VbusErr
            } else if e.t(tm::BIDL) {
                WaitBcon
            } else {
                Peripheral
            }
        }
        VbusErr => {
            if leave || e.f(i::A_CLR_ERR) {
                WaitVfall
            } else {
                VbusErr
            }
        }
        WaitVfall => {
            if e.t(tm::VFALL) {
                AIdle
            } else {
                WaitVfall
            }
        }
        BIdle => {
            if otg && !e.f(i::ID) {
                AIdle
            } else {
                BIdle
            }
        }
    };
    // ---- the USB 3.0 diagram
    let n3 = if matches!(n2, WaitVfall | VbusErr | AIdle | BIdle | WaitVrise) {
        X::None
    } else if s3 == X::None {
        if s2 == WaitVrise && n2 == WaitBcon && e.f(i::SS_HOST_SUPPORT) {
            if e.f(i::A3_SS_DISABLED) { X::DsDisabled } else { X::DsDisconnected }
        } else {
            X::None
        }
    } else if e.f(i::A3_SS_DISABLED) && s3 != X::DsDisabled {
        X::DsDisabled
    } else if s3.downstream() && !matches!(s3, X::DsSwapping | X::DsDisabled) && (e.f(i::A3_WARM_RESET) || (e.f(i::A3_HOT_RESET) && matches!(s3, X::DsHost | X::DsRsp))) {
        X::DsResetting
    } else {
        match s3 {
            X::DsDisabled => {
                if !e.f(i::A3_SS_DISABLED) { X::DsDisconnected } else { X::DsDisabled }
            }
            X::DsDisconnected => {
                if e.f(i::A3_B_RX_TERM) { X::DsTraining } else { X::DsDisconnected }
            }
            X::DsTraining => {
                if e.f(i::A3_DS_TRAINING_SUCCESS) {
                    X::DsHost
                } else if e.f(i::A3_LOOPBACK_SET) {
                    X::DsLoopback
                } else if e.t(tm::POLL) {
                    X::DsDisconnected
                } else if e.f(i::A3_COMPLIANCE_MODE_ENTRY) {
                    X::DsCompliance
                } else {
                    X::DsTraining
                }
            }
            X::DsHost => {
                if e.f(i::A3_PORT_CFG_ERROR) || e.t(tm::REC) || e.f(i::A3_U1_U2_EXIT_FAIL) {
                    X::DsError
                } else if otg && e.rsp_en && e.f(i::B3_NTF_HOST_REQ_INIT) {
                    X::DsRsp
                } else {
                    X::DsHost
                }
            }
            X::DsRsp => {
                if e.t(tm::REC) || e.t(tm::CNF) {
                    X::DsError
                } else if !e.req {
                    X::DsSwapping
                } else {
                    X::DsRsp
                }
            }
            X::DsSwapping => {
                if e.f(i::WRESET_RSP_COMPLETE) { X::UsDisconnected } else { X::DsSwapping }
            }
            X::DsCompliance => X::DsCompliance,
            X::DsLoopback => {
                if e.f(i::A3_LOOPBACK_EXIT) {
                    X::DsDisconnected
                } else if e.f(i::A3_LOOPBACK_EXIT_ERROR) {
                    X::DsError
                } else {
                    X::DsLoopback
                }
            }
            X::DsResetting => {
                if e.t(tm::POLL) || e.t(tm::RXDET) {
                    X::DsDisconnected
                } else if e.f(i::A3_RESET_COMPLETE) {
                    X::DsHost
                } else {
                    X::DsResetting
                }
            }
            X::DsError => X::DsError,
            X::UsDisconnected => {
                if e.f(i::A3_B_RX_TERM) {
                    X::UsTraining
                } else if e.f(i::US_RX_DETECT_LIMIT_REACHED) {
                    X::UsError
                } else {
                    X::UsDisconnected
                }
            }
            X::UsTraining => {
                if e.f(i::A3_US_TRAINING_SUCCESS) {
                    X::UsPeripheral
                } else if e.t(tm::POLL) {
                    X::UsError
                } else {
                    X::UsTraining
                }
            }
            X::UsPeripheral => {
                if e.f(i::A3_NTF_HOST_REQ_INIT) || e.f(i::B3_NTF_HOST_REL) {
                    X::UsRsp
                } else if e.t(tm::REC) || e.f(i::A3_PORT_CFG_ERROR) || e.f(i::A3_U1_U2_EXIT_FAIL) {
                    X::UsError
                } else if e.f(i::A3_B_HRESET_DETECT) {
                    X::UsPeripheral
                } else if e.f(i::A3_B_WRESET_DETECT) {
                    X::UsDisconnected
                } else {
                    X::UsPeripheral
                }
            }
            X::UsRsp => {
                if e.t(tm::ACK) || e.t(tm::WRST) {
                    X::UsError
                } else if e.f(i::A3_B_HRESET_DETECT) || e.t(tm::REC) {
                    X::UsRsp
                } else if e.f(i::A3_B_WRESET_DETECT) {
                    if e.f(i::B3_NTF_HOST_REL) { X::UsSwapping } else { X::UsDisconnected }
                } else {
                    X::UsRsp
                }
            }
            X::UsSwapping => {
                if e.f(i::WRESET_RSP_COMPLETE) { X::DsDisconnected } else { X::UsSwapping }
            }
            X::UsError => {
                if e.f(i::A3_B_WRESET_DETECT) { X::UsDisconnected } else { X::UsError }
            }
            X::None => X::None,
        }
    };
    (n2, n3)
}

/// The expected drv_vbus / conn_stat / super_speed / loc_conn / loc_sof of a state; `cs` is `None` where it is not judged.
pub fn outputs(s2: S2, s3: S3) -> (bool, Option<bool>, bool, bool, bool) {
    use S3 as X;
    let dv = if s3 != X::None { true } else { matches!(s2, S2::WaitVrise | S2::WaitBcon | S2::Host | S2::Suspend | S2::Peripheral) };
    let cs = match s3 {
        X::None => Some(false),
        X::DsResetting => None,
        X::DsHost | X::DsRsp | X::DsSwapping | X::UsPeripheral | X::UsRsp => Some(true),
        _ => Some(false),
    };
    let ss = s3 != X::None && s3 != X::DsDisabled;
    (dv, cs, ss, s2 == S2::Peripheral, s2 == S2::Host)
}

/// The timers of a state: the flag, its minimum and maximum (None: no maximum) in ps, for the inputs `inp`.
fn timers(s2: S2, s3: S3, inp: u64) -> Vec<(u16, Ps, Option<Ps>, bool)> {
    // (flag, min, max, the timer belongs to the USB 3.0 state)
    let mut t = Vec::new();
    let one = |v: Ps| (v, Some(v + v / 100));
    let poll = match (bit(inp, i::POLL_SUB1), bit(inp, i::POLL_SUB0)) {
        (false, false) => T_POLL_LFPS,
        (false, true) => T_POLL_ACTIVE,
        _ => T_POLL_IDLE,
    };
    let rec = match (bit(inp, i::REC_SUB1), bit(inp, i::REC_SUB0)) {
        (false, false) => T_REC_ACTIVE,
        (false, true) => T_REC_CONFIG,
        _ => T_REC_IDLE,
    };
    match s2 {
        S2::WaitVrise => t.push((tm::VRISE, one(T_A_VBUS_RISE).0, one(T_A_VBUS_RISE).1, false)),
        S2::WaitVfall => t.push((tm::VFALL, one(T_SSEND_LKG).0, one(T_SSEND_LKG).1, false)),
        S2::WaitBcon if !ss_active(s3) => t.push((tm::BCON, T_A_WAIT_BCON_MIN, Some(T_A_WAIT_BCON_MAX), false)),
        S2::Suspend => t.push((tm::AIDL, T_A_AIDL_BDIS_MIN, None, false)),
        S2::Peripheral => t.push((tm::BIDL, T_A_BIDL_ADIS_MIN, Some(T_A_BIDL_ADIS_MAX), false)),
        _ => {}
    }
    match s3 {
        S3::DsTraining | S3::UsTraining => t.push((tm::POLL, one(poll).0, one(poll).1, true)),
        S3::DsResetting => {
            t.push((tm::POLL, one(poll).0, one(poll).1, true));
            t.push((tm::RXDET, T_RESET_ERROR_MIN, Some(T_RESET_ERROR_MAX), true));
        }
        S3::DsHost | S3::UsPeripheral => {
            if bit(inp, i::LINK_RECOV) {
                t.push((tm::REC, one(rec).0, one(rec).1, true));
            }
        }
        S3::DsRsp => {
            if bit(inp, i::LINK_RECOV) {
                t.push((tm::REC, one(rec).0, one(rec).1, true));
            }
            t.push((tm::CNF, T_RSP_CNF_ERR_MIN, Some(T_RSP_CNF_ERR_MAX), true));
        }
        S3::UsRsp => {
            if bit(inp, i::LINK_RECOV) {
                t.push((tm::REC, one(rec).0, one(rec).1, true));
            }
            t.push((tm::ACK, T_RSP_ACK_ERR_MIN, Some(T_RSP_ACK_ERR_MAX), true));
            t.push((tm::WRST, T_RSP_WRST_ERR_MIN, Some(T_RSP_WRST_ERR_MAX), true));
        }
        _ => {}
    }
    t
}

/// The ticks the device model counts for a timer of `ps` (exact: the times are whole microseconds).
pub fn ticks(ps: Ps) -> u64 {
    ps.div_ceil(TICK_PS)
}

/// The judge of the observed state sequence.
pub struct AChecker {
    v: Vec<Violation<AdevRule>>,
    prev: Option<Dut>,
    t_prev: Ps,
    s2_entry: Ps,
    s3_entry: Ps,
    /// timer flags that were already judged in this entry of the state
    timer_ok: u16,
    late_reported: u16,
    /// the pull-up as last seen, when it rose, when the debounce clock started, whether it follows an SRP / starts late
    pu_prev: bool,
    pu_rise_t: Ps,
    pu_armed: bool,
    pu_late: bool,
    pu_t: Ps,
    pu_srp: bool,
    /// the link entered Recovery (the recovery timer started)
    recov_t: Option<Ps>,
    /// a SuperSpeed session started / ended (the a_wait_bcon timer restarts)
    act_t: Ps,
    /// the time a_wait_bcon was entered
    wait_bcon_t: Option<Ps>,
    prev_inp: u64,
    pending: [Option<Ps>; 5],
    pub steps: u64,
    pub transitions: u64,
    pub s2_seen: u32,
    pub s3_seen: u32,
    pub b_conns: u32,
}

const P_ENABLE: usize = 0;
const P_ACK: usize = 1;
const P_CNF: usize = 2;
const P_WRST: usize = 3;
const P_ARST: usize = 4;

impl Default for AChecker {
    fn default() -> AChecker {
        AChecker::new()
    }
}

impl AChecker {
    pub fn new() -> AChecker {
        AChecker { v: Vec::new(), prev: None, t_prev: 0, s2_entry: 0, s3_entry: 0, timer_ok: 0, late_reported: 0, pu_prev: false, pu_rise_t: 0, pu_armed: false, pu_late: false, pu_t: 0, pu_srp: false, recov_t: None, act_t: 0, wait_bcon_t: None, prev_inp: 0, pending: [None; 5], steps: 0, transitions: 0, s2_seen: 0, s3_seen: 0, b_conns: 0 }
    }

    pub fn violations(&self) -> &[Violation<AdevRule>] {
        &self.v
    }

    pub fn rules(&self) -> Vec<AdevRule> {
        let mut r: Vec<AdevRule> = self.v.iter().map(|x| x.rule).collect();
        r.sort();
        r.dedup();
        r
    }

    fn viol(&mut self, rule: AdevRule, t: Ps, msg: String) {
        // a stuck device repeats the same violation every cycle: the first thousand are kept
        if self.v.len() < 1000 {
            self.v.push(Violation { rule, t, msg });
        }
    }

    /// One cycle: the device reported `now` at time `t` (ps) after it reported `prev` at the previous cycle `t_prev`; `inp` are the input
    /// bits it had during that cycle.
    pub fn step(&mut self, t: Ps, inp: u64, now: &Dut) {
        self.steps += 1;
        let Some(prev) = self.prev else {
            self.prev = Some(*now);
            self.t_prev = t;
            self.s2_entry = t;
            self.s3_entry = t;
            self.prev_inp = inp;
            if now.s2 == S2::WaitBcon {
                self.wait_bcon_t = Some(t);
            }
            return;
        };
        let tp = self.t_prev;
        let e = Eff::of(inp, &prev);
        let (x2, x3) = next(prev.s2, prev.s3, &e);
        // ---- the transitions
        if (now.s2, now.s3) != (x2, x3) {
            self.transitions_mismatch(t, &prev, now, x2, x3);
        }
        // ---- the outputs of the state now reported
        let (dv, cs, ss, lc, ls) = outputs(now.s2, now.s3);
        let mut bad = Vec::new();
        if now.dv != dv {
            bad.push(format!("drv_vbus {} (expected {dv})", u8::from(now.dv)));
        }
        if let Some(c) = cs
            && now.cs != c
        {
            bad.push(format!("conn_stat {} (expected {c})", u8::from(now.cs)));
        }
        if now.ss != ss {
            bad.push(format!("super_speed {} (expected {ss})", u8::from(now.ss)));
        }
        if now.lc != lc {
            bad.push(format!("loc_conn {} (expected {lc})", u8::from(now.lc)));
        }
        if now.ls != ls {
            bad.push(format!("loc_sof {} (expected {ls})", u8::from(now.ls)));
        }
        if !bad.is_empty() {
            self.viol(AdevRule::Outputs, t, format!("{:?} / {:?}: {}", now.s2, now.s3, bad.join(", ")));
        }
        // ---- entries
        if now.s2 != prev.s2 {
            self.s2_entry = t;
            self.s2_seen |= 1 << (now.s2 as u32);
            self.timer_ok &= !(tm::VRISE | tm::VFALL | tm::BCON | tm::AIDL | tm::BIDL);
            self.late_reported &= !(tm::VRISE | tm::VFALL | tm::BCON | tm::AIDL | tm::BIDL);
            if now.s2 == S2::WaitBcon {
                self.wait_bcon_t = Some(t);
            }
            if now.s2 == S2::Host {
                self.pending[P_ARST] = Some(t);
            }
        }
        if ss_active(now.s3) != ss_active(prev.s3) {
            self.act_t = t;
            self.late_reported &= !tm::BCON;
            self.timer_ok &= !tm::BCON;
        }
        if now.s3 != prev.s3 {
            self.s3_entry = t;
            self.s3_seen |= 1 << (now.s3 as u32);
            self.timer_ok &= !(tm::POLL | tm::RXDET | tm::REC | tm::CNF | tm::ACK | tm::WRST);
            self.late_reported &= !(tm::POLL | tm::RXDET | tm::REC | tm::CNF | tm::ACK | tm::WRST);
        }
        if (now.s2, now.s3) != (prev.s2, prev.s3) {
            self.transitions += 1;
        }
        // ---- timers (judged on the state the flags were reported in)
        self.judge_timers(t, inp, now);
        // ---- the debounce
        self.debounce(tp, t, inp, &prev, now);
        // ---- the RSP timing
        self.rsp(t, inp, &prev, now);
        self.prev = Some(*now);
        self.t_prev = t;
        self.prev_inp = inp;
    }

    fn transitions_mismatch(&mut self, t: Ps, prev: &Dut, now: &Dut, x2: S2, x3: S3) {
        let s3_all = |a: S3, b: S3| matches!(b, S3::None | S3::DsDisabled | S3::DsResetting) && a != b;
        // the USB 3.0 state first: an all-states transition (or the coupling to the USB 2.0 state) is OTG-23
        if now.s3 != x3 {
            let allish = s3_all(prev.s3, now.s3) || s3_all(prev.s3, x3) || (prev.s3 == S3::None && (now.s3 != S3::None || x3 != S3::None));
            let rule = if allish {
                AdevRule::AllStates
            } else if prev.s3.downstream() {
                AdevRule::DownstreamStates
            } else {
                AdevRule::UpstreamStates
            };
            self.viol(rule, t, format!("USB 3.0 state {:?} -> {:?}, the diagram calls for {:?}", prev.s3, now.s3, x3));
        }
        if now.s2 != x2 {
            self.viol(AdevRule::Usb2States, t, format!("USB 2.0 state {:?} -> {:?}, the diagram calls for {:?}", prev.s2, now.s2, x2));
        }
    }

    fn judge_timers(&mut self, t: Ps, inp: u64, now: &Dut) {
        if !bit(inp, i::LINK_RECOV) {
            self.recov_t = None;
        } else if self.recov_t.is_none() {
            self.recov_t = Some(self.t_prev);
        }
        for (flag, lo, hi, is3) in timers(now.s2, now.s3, inp) {
            let mut entry = if is3 { self.s3_entry } else { self.s2_entry };
            if flag == tm::REC {
                entry = entry.max(self.recov_t.unwrap_or(0));
            }
            if flag == tm::BCON {
                entry = entry.max(self.act_t);
            }
            let el = t - entry;
            if now.tm & flag != 0 {
                if self.timer_ok & flag == 0 {
                    self.timer_ok |= flag;
                    if el < lo {
                        self.viol(AdevRule::Timers, t, format!("timer {flag:#x} timed out {el} ps after the entry to the state (minimum {lo} ps)"));
                    } else if let Some(h) = hi
                        && el > h
                    {
                        self.viol(AdevRule::Timers, t, format!("timer {flag:#x} timed out {el} ps after the entry to the state (maximum {h} ps)"));
                    }
                }
            } else if let Some(h) = hi
                && el > h
                && self.late_reported & flag == 0
            {
                self.late_reported |= flag;
                self.viol(AdevRule::Timers, t, format!("timer {flag:#x} had not timed out {el} ps after the entry to the state (maximum {h} ps)"));
            }
        }
        // a flag reported where no timer of the state exists is no timeout of this state
        let valid: u16 = timers(now.s2, now.s3, inp).iter().fold(0, |a, x| a | x.0);
        let stray = now.tm & !valid;
        if stray != 0 && self.prev.is_none_or(|p| p.tm & stray != stray) {
            self.viol(AdevRule::Timers, t, format!("timeout flag {stray:#x} raised in {:?} / {:?}, where no such timer runs", now.s2, now.s3));
        }
    }

    /// The debounce clock starts when the pull-up is seen while a_wait_bcon is the state (`prev`); b_conn follows after the interval.
    fn debounce(&mut self, tp: Ps, t: Ps, inp: u64, prev: &Dut, now: &Dut) {
        let pu = bit(inp, i::BPU);
        if pu && !self.pu_prev {
            self.pu_rise_t = tp;
        }
        if !pu {
            self.pu_armed = false;
        } else if !self.pu_armed && prev.s2 == S2::WaitBcon {
            self.pu_armed = true;
            self.pu_t = tp;
            self.pu_srp = bit(inp, i::SRP_INIT);
            let rise = self.pu_rise_t.max(self.wait_bcon_t.unwrap_or(0));
            self.pu_late = rise.saturating_sub(self.wait_bcon_t.unwrap_or(0)) > T_A_BCON_SDB_WIN;
        }
        if now.b_conn && !prev.b_conn {
            self.b_conns += 1;
            if !self.pu_armed {
                self.viol(AdevRule::Debounce, t, "b_conn without a B-device pull-up in a_wait_bcon".to_string());
            } else {
                let (need, name) = if self.pu_srp || self.pu_late { (T_A_BCON_LDB, "TA_BCON_LDB 100 ms") } else { (T_A_BCON_SDB, "TA_BCON_SDB 2.5 us") };
                let got = t - self.pu_t;
                if got < need {
                    self.viol(AdevRule::Debounce, t, format!("b_conn {got} ps after the pull-up ({name}{})", if self.pu_srp { ", after SRP" } else if self.pu_late { ", beyond TA_BCON_SDB_WIN" } else { "" }));
                }
            }
        }
        self.pu_prev = pu;
    }

    fn rsp(&mut self, t: Ps, inp: u64, prev: &Dut, now: &Dut) {
        let rose = |n: u32| bit(inp, n) && !bit(self.prev_inp, n);
        let pulse = [(now.rsp_en && !prev.rsp_en, P_ENABLE), (now.ev_sf_rel, P_ACK), (now.ev_ntf_conf, P_CNF), (now.ev_wreset, P_WRST), (now.ev_busreset, P_ARST)];
        let limits = [T_RSP_ENABLE, T_RSP_ACK, T_RSP_CNF, T_RSP_WRST, T_A_BCON_ARST];
        let names = ["TRSP_ENABLE", "TRSP_ACK", "TRSP_CNF", "TRSP_WRST", "TA_BCON_ARST"];
        // starts
        if rose(i::CFG_SEL) && prev.s3 != S3::None {
            self.pending[P_ENABLE] = Some(self.t_prev);
        }
        // the actions of a state that has ended are no longer owed
        if now.s3 == S3::None {
            self.pending[P_ENABLE] = None;
        }
        if !matches!(now.s3, S3::DsRsp | S3::DsSwapping) {
            self.pending[P_WRST] = None;
        }
        if now.s2 != S2::Host {
            self.pending[P_ARST] = None;
        }
        if rose(i::B3_NTF_HOST_REQ_INIT) && prev.s3 == S3::DsHost {
            self.pending[P_ACK] = Some(self.t_prev);
        }
        if rose(i::B3_NTF_HOST_REL) && prev.s3 == S3::UsPeripheral {
            self.pending[P_CNF] = Some(self.t_prev);
        }
        if rose(i::NTF_CONFIRM) && prev.s3 == S3::DsRsp {
            self.pending[P_WRST] = Some(self.t_prev);
        }
        for (hit, k) in pulse {
            if hit && let Some(s) = self.pending[k].take() {
                let d = t - s;
                if d > limits[k] {
                    self.viol(AdevRule::RspTiming, t, format!("{} after {d} ps (maximum {} ps)", names[k], limits[k]));
                }
            }
        }
        for k in 0..5 {
            if let Some(s) = self.pending[k]
                && t - s > limits[k]
            {
                self.pending[k] = None;
                self.viol(AdevRule::RspTiming, t, format!("{} not met: {} ps without the action (maximum {} ps)", names[k], t - s, limits[k]));
            }
        }
    }

    /// The end of the run: open deadlines are judged.
    pub fn finish(&mut self, t: Ps) {
        let limits = [T_RSP_ENABLE, T_RSP_ACK, T_RSP_CNF, T_RSP_WRST, T_A_BCON_ARST];
        for (k, limit) in limits.iter().enumerate() {
            if let Some(s) = self.pending[k]
                && t - s > *limit
            {
                self.pending[k] = None;
                self.viol(AdevRule::RspTiming, t, format!("RSP / reset deadline {k} not met at the end of the run"));
            }
        }
    }
}

