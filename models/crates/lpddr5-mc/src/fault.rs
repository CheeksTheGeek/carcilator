// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller-side fault knobs. A fault changes ONE thing in the controller; the device checker must then report exactly the rule it names
//! (`Fault::rule`) and no other rule, and the DFI checker must stay clean.

/// One scheduling limit of the controller (each is a `lpddr5::Timings` row the device's checker enforces).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lim {
    Trcd,
    TrcdWr,
    TrpPb,
    TrpAb,
    Tras,
    Trrd,
    Tfaw,
    Twr,
    Trbtp,
    TwtrS,
    TwtrL,
    Twtr,
    Tppd,
    Tccd,
    Trtw,
    TrfcAb,
    TrfcPb,
    Tpbr2pbr,
    Tpbr2act,
    Tmrw,
    Tmrd,
    Tzqcal,
    Tzqlat,
}

impl Lim {
    pub const ALL: [Lim; 23] = [
        Lim::Trcd,
        Lim::TrcdWr,
        Lim::TrpPb,
        Lim::TrpAb,
        Lim::Tras,
        Lim::Trrd,
        Lim::Tfaw,
        Lim::Twr,
        Lim::Trbtp,
        Lim::TwtrS,
        Lim::TwtrL,
        Lim::Twtr,
        Lim::Tppd,
        Lim::Tccd,
        Lim::Trtw,
        Lim::TrfcAb,
        Lim::TrfcPb,
        Lim::Tpbr2pbr,
        Lim::Tpbr2act,
        Lim::Tmrw,
        Lim::Tmrd,
        Lim::Tzqcal,
        Lim::Tzqlat,
    ];

    /// The device checker rule (`lpddr5::Rule::name`) that enforces this limit.
    pub fn rule(self) -> &'static str {
        match self {
            Lim::Trcd => "tRCD",
            Lim::TrcdWr => "tRCD_WR",
            Lim::TrpPb => "tRPpb",
            Lim::TrpAb => "tRPab",
            Lim::Tras => "tRAS",
            Lim::Trrd => "tRRD",
            Lim::Tfaw => "tFAW",
            Lim::Twr => "tWR",
            Lim::Trbtp => "tRBTP",
            Lim::TwtrS => "tWTR_S",
            Lim::TwtrL => "tWTR_L",
            Lim::Twtr => "tWTR",
            Lim::Tppd => "tPPD",
            Lim::Tccd => "tCCD",
            Lim::Trtw => "tRTW",
            Lim::TrfcAb => "tRFCab",
            Lim::TrfcPb => "tRFCpb",
            Lim::Tpbr2pbr => "tpbR2pbR",
            Lim::Tpbr2act => "tpbR2act",
            Lim::Tmrw => "tMRW",
            Lim::Tmrd => "tMRD",
            Lim::Tzqcal => "tZQCAL",
            Lim::Tzqlat => "tZQLAT",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// One limit one nCK short, at every opportunity.
    Short(Lim),
    /// The first READ that needs a CAS(WS_RD) is sent without it (WS_state; a write the device does not execute would also leave its data bursts unexplained, X_data).
    NoCas,
    /// The first column command that is already inside a valid WCK2CK synchronization gets a CAS(WS_*) anyway (WS_dup).
    DupCas,
    /// The first CAS(WS_*) is followed by a gap cycle before its column command (WS_next).
    CasGap,
    /// The first ACT-2 is sent 9 clocks after its ACT-1 (ACT_seq; the window is 8).
    LateAct2,
    /// The first MRW-2 is sent two clocks after its MRW-1 (MRW_seq).
    MrwGap,
    /// No refresh at all after `after` have been issued (tREFI_postpone: refreshes owed).
    RefSkip { after: u32 },
    /// `extra` REFab in a row once `at` have been issued (tREFI_postpone: pulled in).
    RefBurst { at: u32, extra: u32 },
    /// The first REFab goes out while a row is still open (REF_state).
    RefOpen,
    /// The first read goes to a bank with no open row (STATE).
    RdClosed,
}

impl Fault {
    /// The one device rule this fault must be reported as.
    pub fn rule(self) -> Option<&'static str> {
        match self {
            Fault::None => None,
            Fault::Short(l) => Some(l.rule()),
            Fault::NoCas => Some("WS_state"),
            Fault::DupCas => Some("WS_dup"),
            Fault::CasGap => Some("WS_next"),
            Fault::LateAct2 => Some("ACT_seq"),
            Fault::MrwGap => Some("MRW_seq"),
            Fault::RefSkip { .. } | Fault::RefBurst { .. } => Some("tREFI_postpone"),
            Fault::RefOpen => Some("REF_state"),
            Fault::RdClosed => Some("STATE"),
        }
    }
}
