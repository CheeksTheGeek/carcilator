// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault injection into the bridge model (the fault-isolation proof of the rule catalogue): one [`Fault`] per rule, each of which
//! breaks exactly that rule's behaviour. A normal build has no faults (`current()` is always `None`); with the `fault` cargo feature
//! (tests, tools/axipcie3/run_all.sh `+A3_FAULT=<n>`) a process-wide fault is selected with [`set`].
//! `conformance::run` must report exactly [`Fault::rule`] for each fault and nothing for `None`.

use crate::rules::Rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    InfoReserved,
    GlobalDisableIgnored,
    DecodeNoClear,
    MaskAll,
    BusNumber,
    PhyLinkUp,
    ReservedReadsNonZero,
    VsecWrongId,
    XlatSwapped,
    CfgCtlSticky,
    IntOutUnmasked,
    ApertureNotPow2,
    XlatLowBits,
    AxiWidth64,
    AxiPcieNoOffset,
    PcieAxiWrongBase,
    MissOkay,
    BurstFixedOkay,
    UrAsSlverr,
    UcNotRaised,
    TimeoutOkay,
    EpOkay,
    CaAsDecerr,
    SplitNoMps,
    NineReads,
    MstFixed,
    MstNarrow,
    Cross4k,
    StrobeHole,
    DecerrAsCa,
    SlverrAsUr,
    PoisonForwarded,
    ZeroLenRead,
    SplitNoRcb,
    BrespEarly,
    ReadPassesWrite,
    CplPassesWrite,
    LinkDownWriteOkay,
    LinkDownReadOkay,
    LinkDownMemWrKept,
    IntxEarlyReassert,
    MsiBackToBack,
    MsiVectorUnchecked,
    MsiWidthWrong,
    MsiDoubleGrant,
    MsixNoWait,
    RstCtlEarly,
    RstAxiEarly,
    ClkPeriod,
}

impl Fault {
    pub const ALL: &'static [Fault] = &[
        Fault::InfoReserved, Fault::GlobalDisableIgnored, Fault::DecodeNoClear, Fault::MaskAll, Fault::BusNumber, Fault::PhyLinkUp, Fault::ReservedReadsNonZero,
        Fault::VsecWrongId, Fault::XlatSwapped, Fault::CfgCtlSticky, Fault::IntOutUnmasked, Fault::ApertureNotPow2, Fault::XlatLowBits, Fault::AxiWidth64,
        Fault::AxiPcieNoOffset, Fault::PcieAxiWrongBase, Fault::MissOkay, Fault::BurstFixedOkay, Fault::UrAsSlverr, Fault::UcNotRaised, Fault::TimeoutOkay,
        Fault::EpOkay, Fault::CaAsDecerr, Fault::SplitNoMps, Fault::NineReads, Fault::MstFixed, Fault::MstNarrow, Fault::Cross4k, Fault::StrobeHole,
        Fault::DecerrAsCa, Fault::SlverrAsUr, Fault::PoisonForwarded, Fault::ZeroLenRead, Fault::SplitNoRcb, Fault::BrespEarly, Fault::ReadPassesWrite,
        Fault::CplPassesWrite, Fault::LinkDownWriteOkay, Fault::LinkDownReadOkay, Fault::LinkDownMemWrKept, Fault::IntxEarlyReassert, Fault::MsiBackToBack,
        Fault::MsiVectorUnchecked, Fault::MsiWidthWrong, Fault::MsiDoubleGrant, Fault::MsixNoWait, Fault::RstCtlEarly, Fault::RstAxiEarly, Fault::ClkPeriod,
    ];

    /// The one rule this fault breaks.
    pub fn rule(self) -> Option<Rule> {
        use Fault::*;
        Some(match self {
            None => return Option::None,
            InfoReserved => Rule::RegInfo,
            GlobalDisableIgnored => Rule::IntOut,
            IntOutUnmasked => Rule::IntOut,
            DecodeNoClear => Rule::RegDecode,
            MaskAll => Rule::RegMask,
            BusNumber => Rule::RegBus,
            PhyLinkUp => Rule::RegPhy,
            ReservedReadsNonZero => Rule::RegReserved,
            VsecWrongId => Rule::RegVsec,
            XlatSwapped => Rule::RegXlat,
            CfgCtlSticky => Rule::RegCfgCtl,
            ApertureNotPow2 => Rule::TrnAperture,
            XlatLowBits => Rule::TrnAlign,
            AxiWidth64 => Rule::TrnWidth,
            AxiPcieNoOffset => Rule::TrnAxiPcie,
            PcieAxiWrongBase => Rule::TrnPcieAxi,
            MissOkay => Rule::TrnMiss,
            BurstFixedOkay => Rule::SlvBurst,
            UrAsSlverr => Rule::SlvUr,
            UcNotRaised => Rule::SlvUc,
            TimeoutOkay => Rule::SlvTimeout,
            EpOkay => Rule::SlvEp,
            CaAsDecerr => Rule::SlvCa,
            SplitNoMps => Rule::SlvSplit,
            NineReads => Rule::SlvOutstanding,
            MstFixed => Rule::MstBurst,
            MstNarrow => Rule::MstSize,
            Cross4k => Rule::MstBoundary,
            StrobeHole => Rule::MstStrobe,
            DecerrAsCa => Rule::MstDecerr,
            SlverrAsUr => Rule::MstSlverr,
            PoisonForwarded => Rule::MstPoison,
            ZeroLenRead => Rule::MstZero,
            SplitNoRcb => Rule::MstSplit,
            BrespEarly => Rule::OrdBresp,
            ReadPassesWrite => Rule::OrdRead,
            CplPassesWrite => Rule::OrdCpl,
            LinkDownWriteOkay => Rule::LdWrite,
            LinkDownReadOkay => Rule::LdRead,
            LinkDownMemWrKept => Rule::LdMemWr,
            IntxEarlyReassert => Rule::IntxReassert,
            MsiBackToBack => Rule::MsiPulse,
            MsiVectorUnchecked => Rule::MsiVector,
            MsiWidthWrong => Rule::MsiWidth,
            MsiDoubleGrant => Rule::MsiGrant,
            MsixNoWait => Rule::MsixSeq,
            RstCtlEarly => Rule::RstCtl,
            RstAxiEarly => Rule::RstAxi,
            ClkPeriod => Rule::ClkPeriod,
        })
    }

    pub fn from_index(i: usize) -> Fault {
        Fault::ALL.get(i.wrapping_sub(1)).copied().unwrap_or(Fault::None)
    }
}

#[cfg(feature = "fault")]
mod imp {
    use super::Fault;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CUR: AtomicUsize = AtomicUsize::new(0);
    pub fn set(f: Fault) {
        CUR.store(Fault::ALL.iter().position(|x| *x == f).map_or(0, |i| i + 1), Ordering::SeqCst);
    }
    pub fn current() -> Fault {
        Fault::from_index(CUR.load(Ordering::SeqCst))
    }
}

#[cfg(not(feature = "fault"))]
mod imp {
    use super::Fault;
    pub fn set(_: Fault) {}
    pub fn current() -> Fault {
        Fault::None
    }
}

pub use imp::{current, set};
