// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Controller-side fault knobs. A fault changes ONE thing in the controller; the device checker must then report exactly the rule it names (`Fault::rule`) and no other.

use lpddr4::Rule;

/// One scheduling limit of the controller (each is a `lpddr4::Timings` row the device's checker enforces).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lim {
    Trcd,
    TrpPb,
    TrpAb,
    Tras,
    Trc,
    Trrd,
    Tfaw,
    Tppd,
    Tccd,
    Trtp,
    Twr,
    Twtr,
    Trtw,
    TrfcAb,
    TrfcPb,
    Tpbr2pbr,
    /// ACT after an auto-precharge (nRTP / nWR + tRPpb).
    ApPre,
    Tmrd,
    Tmrw,
    Tzqcal,
    Tzqlat,
}

impl Lim {
    pub const ALL: [Lim; 21] = [
        Lim::Trcd,
        Lim::TrpPb,
        Lim::TrpAb,
        Lim::Tras,
        Lim::Trc,
        Lim::Trrd,
        Lim::Tfaw,
        Lim::Tppd,
        Lim::Tccd,
        Lim::Trtp,
        Lim::Twr,
        Lim::Twtr,
        Lim::Trtw,
        Lim::TrfcAb,
        Lim::TrfcPb,
        Lim::Tpbr2pbr,
        Lim::ApPre,
        Lim::Tmrd,
        Lim::Tmrw,
        Lim::Tzqcal,
        Lim::Tzqlat,
    ];

    /// The device checker rule that enforces this limit.
    pub fn rule(self) -> Rule {
        match self {
            Lim::Trcd => Rule::tRCD,
            Lim::TrpPb => Rule::tRPpb,
            Lim::TrpAb => Rule::tRPab,
            Lim::Tras => Rule::tRAS,
            Lim::Trc => Rule::tRC,
            Lim::Trrd => Rule::tRRD,
            Lim::Tfaw => Rule::tFAW,
            Lim::Tppd => Rule::tPPD,
            Lim::Tccd => Rule::tCCD,
            Lim::Trtp => Rule::tRTP,
            Lim::Twr => Rule::tWR,
            Lim::Twtr => Rule::tWTR,
            Lim::Trtw => Rule::tRTW,
            Lim::TrfcAb => Rule::tRFCab,
            Lim::TrfcPb => Rule::tRFCpb,
            Lim::Tpbr2pbr => Rule::tpbR2pbR,
            Lim::ApPre => Rule::ap_precharge,
            Lim::Tmrd => Rule::tMRD,
            Lim::Tmrw => Rule::tMRW,
            Lim::Tzqcal => Rule::tZQCAL,
            Lim::Tzqlat => Rule::tZQLAT,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// One limit one nCK short, at every opportunity.
    Short(Lim),
    /// One ACT-1 / ACT-2 pair split by a DES cycle is sent to a bank nothing else uses (CMD(sequence); the device does not execute it).
    ActGap,
    /// One MRW-1 / MRW-2 pair split by a DES cycle (CMD(sequence); not executed).
    MrwGap,
    /// No refresh at all after `after` have been issued (tREFI(postpone): refreshes owed).
    RefSkip { after: u32 },
    /// `extra` REFab in a row once `at` have been issued (tREFI(burst): more than 16 within the window).
    RefBurst { at: u32, extra: u32 },
    /// The first REFab goes out while a row is still open (STATE).
    RefOpen,
    /// The first read goes to a bank with no open row (STATE).
    RdClosed,
    /// The first ACT to a bank that holds an open row (STATE).
    ActOpen,
    /// The first REFpb is sent twice to the same bank within one round of eight (REFpb(order)).
    PbRepeat,
    /// The first MRW addresses an unassigned mode register (MR(reserved)).
    MrReserved,
    /// MR1 is programmed with the nWR code of another latency band (MR(frequency) at every column command; the data timing does not depend on nWR).
    MrBand,
    /// The first command is an RFU encoding (CMD(RFU)).
    Rfu,
    /// MRW with the first CKE high cycle one cycle too early after reset (tINIT3).
    InitEarly,
}

impl Fault {
    /// The one device rule this fault must be reported as.
    pub fn rule(self) -> Option<Rule> {
        match self {
            Fault::None => None,
            Fault::Short(l) => Some(l.rule()),
            Fault::ActGap | Fault::MrwGap => Some(Rule::cmd_seq),
            Fault::RefSkip { .. } => Some(Rule::tREFI_postpone),
            Fault::RefBurst { .. } => Some(Rule::tREFI_burst),
            Fault::RefOpen | Fault::RdClosed | Fault::ActOpen => Some(Rule::state),
            Fault::PbRepeat => Some(Rule::refpb_order),
            Fault::MrReserved => Some(Rule::mr_reserved),
            Fault::MrBand => Some(Rule::mr_freq),
            Fault::Rfu => Some(Rule::cmd_rfu),
            Fault::InitEarly => Some(Rule::tINIT3),
        }
    }
}
