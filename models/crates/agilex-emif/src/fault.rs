// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault knobs. `Fault` breaks the shell (DUT) behaviour of exactly one `D` rule; `MFault` makes the master (the bench / testbench) break exactly one `M` rule.
//! The port monitor must name exactly `rule()` for each; numbering for `+AGX_FAULT=<n>` is the 1-based index in `Fault::ALL`, for `+MFAULT=<n>` in `MFault::ALL`.

use crate::Family;
use crate::rules::Rule;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    /// awready / wready / arready asserted while calibration is incomplete.
    CalEarly,
    /// Reserved burst types executed as INCR, answered OKAY.
    ReservedExec,
    /// Reserved burst types answered DECERR instead of SLVERR (not executed).
    ReservedDecerr,
    /// A FIXED read burst walks the addresses (INCR).
    FixedAsIncr,
    /// A WRAP read burst does not wrap (INCR).
    WrapAsIncr,
    /// bid has a bit flipped (an ID no burst has).
    BidWrong,
    /// rid has a bit flipped.
    RidWrong,
    /// rlast one beat early on multi-beat bursts.
    RlastEarly,
    /// An extra bvalid the cycle after the AW handshake (the real response follows the last beat).
    BEarly,
    /// Two read bursts with the same ID are answered in swapped order.
    OrdSwap,
    /// rvalid drops for a cycle while the master stalls.
    RStallDrop,
    /// wstrb ignored: the whole beat is written.
    StrobeIgnored,
    /// One bit of a read beat flipped (a clean read).
    DataFlip,
    /// A clean read beat answered SLVERR.
    OkayAsSlverr,
    /// An exclusive write is always answered EXOKAY (and not written when the monitor was lost).
    ExclAlways,
    /// A failed exclusive write is answered OKAY correctly but still updates memory.
    ExclWritesAnyway,
}

impl Fault {
    pub const ALL: &'static [Fault] = &[
        Fault::CalEarly,
        Fault::ReservedExec,
        Fault::ReservedDecerr,
        Fault::FixedAsIncr,
        Fault::WrapAsIncr,
        Fault::BidWrong,
        Fault::RidWrong,
        Fault::RlastEarly,
        Fault::BEarly,
        Fault::OrdSwap,
        Fault::RStallDrop,
        Fault::StrobeIgnored,
        Fault::DataFlip,
        Fault::OkayAsSlverr,
        Fault::ExclAlways,
        Fault::ExclWritesAnyway,
    ];
    pub fn from_index(n: usize) -> Fault {
        if n == 0 { Fault::None } else { Fault::ALL[n - 1] }
    }
    pub fn index(self) -> usize {
        Fault::ALL.iter().position(|f| *f == self).map_or(0, |i| i + 1)
    }
    /// The rule that must be (exactly) reported, and the families it exists in.
    pub fn rule(self) -> Option<Rule> {
        Some(match self {
            Fault::None => return None,
            Fault::CalEarly => Rule::Cal,
            Fault::ReservedExec | Fault::ReservedDecerr => Rule::Burst,
            Fault::FixedAsIncr => Rule::Fixed,
            Fault::WrapAsIncr => Rule::Wrap,
            Fault::BidWrong | Fault::RidWrong => Rule::Id,
            Fault::RlastEarly => Rule::Last,
            Fault::BEarly => Rule::Wresp,
            Fault::OrdSwap => Rule::Ord,
            Fault::RStallDrop => Rule::Hold,
            Fault::StrobeIgnored => Rule::Strb,
            Fault::DataFlip => Rule::Data,
            Fault::OkayAsSlverr => Rule::Resp,
            Fault::ExclAlways => Rule::Excl1,
            Fault::ExclWritesAnyway => Rule::Excl2,
        })
    }
    pub fn applies(self, f: Family) -> bool {
        self.rule().is_some_and(|r| r.applies(f))
    }
    pub fn name(self) -> String {
        format!("{self:?}")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MFault {
    None,
    /// A 32n+4 address.
    Unaligned,
    /// A narrow (arsize 3) read.
    NarrowRead,
    /// The reserved burst type 'b11 (Agilex 5), 'b00 (M-Series).
    ReservedBurst,
    /// wlast one beat early.
    WlastEarly,
    /// An INCR burst across a 4 KB boundary.
    Cross4k,
    /// A WRAP burst of 3 beats.
    BadWrap,
    /// A transfer size above the bus width (Agilex 5: 6; M-Series: 4).
    BadSize,
    /// qos 4.
    QosHigh,
    /// awuser bit 2 set.
    UserBit,
    /// awvalid withdrawn before awready.
    ValidDrop,
}

impl MFault {
    pub const ALL: &'static [MFault] = &[
        MFault::Unaligned,
        MFault::NarrowRead,
        MFault::ReservedBurst,
        MFault::WlastEarly,
        MFault::Cross4k,
        MFault::BadWrap,
        MFault::BadSize,
        MFault::QosHigh,
        MFault::UserBit,
        MFault::ValidDrop,
    ];
    pub fn from_index(n: usize) -> MFault {
        if n == 0 { MFault::None } else { MFault::ALL[n - 1] }
    }
    pub fn rule(self) -> Option<Rule> {
        Some(match self {
            MFault::None => return None,
            MFault::Unaligned => Rule::Align,
            MFault::NarrowRead => Rule::Narrow,
            MFault::ReservedBurst => Rule::Btype,
            MFault::WlastEarly => Rule::Wlast,
            MFault::Cross4k => Rule::Cross4k,
            MFault::BadWrap => Rule::Wraplen,
            MFault::BadSize => Rule::Size,
            MFault::QosHigh => Rule::Qos,
            MFault::UserBit => Rule::User,
            MFault::ValidDrop => Rule::Hsk,
        })
    }
    pub fn applies(self, f: Family) -> bool {
        self.rule().is_some_and(|r| r.applies(f))
    }
}
