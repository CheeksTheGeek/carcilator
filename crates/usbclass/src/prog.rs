// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The host programs: one session per class, written against [`Pipe`], used by the unit tests (in-memory device models), by the model
//! bus and by the Carcilator foreign module (`usbclass-carc`, over the UTMI PHY).

use crate::bridge;
use crate::cdc;
use crate::hid;
use crate::inst;
use crate::net;
use crate::uac;
use crate::uasp;
use crate::uvc;
use crate::msc_host;
use crate::xfer::Pipe;

/// Which class session to run (the `CLASS` parameter of the foreign module).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cls {
    Acm = 1,
    Msc = 2,
    Hid = 3,
    Ecm = 4,
    Ncm = 5,
    Uac1 = 6,
    Uac2 = 7,
    Uac3 = 8,
    Uvc = 9,
    Uasp = 10,
    Bb = 11,
    Tmc = 12,
    Sic = 13,
    Mbim = 14,
    Bridge = 15,
}

impl Cls {
    pub fn from_param(v: i64) -> Option<Cls> {
        match v {
            1 => Some(Cls::Acm),
            2 => Some(Cls::Msc),
            3 => Some(Cls::Hid),
            4 => Some(Cls::Ecm),
            5 => Some(Cls::Ncm),
            6 => Some(Cls::Uac1),
            7 => Some(Cls::Uac2),
            8 => Some(Cls::Uac3),
            9 => Some(Cls::Uvc),
            10 => Some(Cls::Uasp),
            11 => Some(Cls::Bb),
            12 => Some(Cls::Tmc),
            13 => Some(Cls::Sic),
            14 => Some(Cls::Mbim),
            15 => Some(Cls::Bridge),
            _ => None,
        }
    }
}

/// Options shared by the sessions.
#[derive(Clone, Debug, Default)]
pub struct RunOpts {
    pub seed: u64,
    /// Class specific switches (bit flags, see the session).
    pub flags: u32,
    /// Host defect of the session (class specific, 0: none).
    pub hfault: u32,
}

pub const F_NO_LC: u32 = 1;
pub const F_NO_CASES: u32 = 2;
pub const F_NO_16: u32 = 4;
/// UVC: the device streams on its own clock (see `UvcRun::streaming`).
pub const F_STREAMING: u32 = 8;
/// Bridge: probe the device's request errors (a stimulus run, host rules are left out).
pub const F_PROBE: u32 = 16;
/// ACM: drive the second ACM function of a composite device.
pub const F_SECOND: u32 = 32;
/// HID: a device that is not the scripted model (no boot / report-ID pair, no scripted reports).
pub const F_GENERIC: u32 = 64;
/// UAC: drive the microphone (the streaming interface with an IN data endpoint).
pub const F_CAPTURE: u32 = 128;

pub async fn run<P: Pipe>(cls: Cls, p: &mut P, o: &RunOpts) -> Result<String, String> {
    match cls {
        Cls::Msc => msc_host::msc_session(p, &msc_host::MscRun { seed: o.seed, hfault: o.hfault, no_cases: o.flags & F_NO_CASES != 0, no_16: o.flags & F_NO_16 != 0 }).await,
        Cls::Ecm | Cls::Ncm => net::net_session(p, &net::NetRun { seed: o.seed, hfault: o.hfault }).await,
        Cls::Uac1 | Cls::Uac2 | Cls::Uac3 => uac::uac_session(p, &uac::UacRun { seed: o.seed, hfault: o.hfault, capture: o.flags & F_CAPTURE != 0 }).await,
        Cls::Uvc => uvc::uvc_session(p, &uvc::UvcRun { seed: o.seed, hfault: o.hfault, streaming: o.flags & F_STREAMING != 0 }).await,
        Cls::Uasp => uasp::uasp_session(p, &uasp::UaspRun { seed: o.seed, hfault: o.hfault }).await,
        Cls::Bb => inst::bb_session(p).await,
        Cls::Tmc => inst::tmc_session(p, &inst::TmcRun { seed: o.seed, hfault: o.hfault }).await,
        Cls::Sic => inst::sic_session(p).await,
        Cls::Mbim => inst::mbim_session(p, &inst::MbimRun { seed: o.seed, hfault: o.hfault }).await,
        Cls::Bridge => bridge::bridge_session(p, &bridge::BridgeRun { seed: o.seed, hfault: o.hfault, probe: o.flags & F_PROBE != 0 }).await,
        Cls::Hid => hid::hid_session(p, &hid::HidRun { seed: o.seed, hfault: o.hfault, generic: o.flags & F_GENERIC != 0 }).await,
        Cls::Acm => cdc::acm_session(p, &cdc::AcmRun { seed: o.seed, no_lc: o.flags & F_NO_LC != 0, rounds: 0, hfault: o.hfault, nth: usize::from(o.flags & F_SECOND != 0) }).await,
    }
}
