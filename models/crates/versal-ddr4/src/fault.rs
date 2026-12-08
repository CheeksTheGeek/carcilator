// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Fault injection into the shell model (the fault-isolation proof of the rule catalogue): every fault breaks exactly one rule's behaviour, and
//! the port monitor ([`crate::chk::Monitor`]) must report exactly that rule. A normal build has no faults; with the `fault` cargo feature a
//! process-wide fault is selected with [`set`] (tests; the Carcilator foreign module `+V4_FAULT=<n>`). Register-file faults
//! (`versal-ddr4-ecc`) are forwarded.

use crate::rules::Rule;
use versal_ddr4_ecc::Fault as EF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    None,
    FixedKept,
    ReservedAsFixed,
    CeAsSlverr,
    UeOkay,
    DataFlip,
    DecodeIgnoresOnOff,
    FiBeat1,
    FiBeforeEncode,
    FiRepeats,
    CapAddrWords,
    CapMaskDropped,
    CapDataZero,
    RmwErrorDropped,
    LiteSlverrReserved,
    LiteBDrops,
    LiteWriteOnAw,
    /// A register file fault (rule `V4-ECC-n`).
    Ecc(EF),
}

impl Fault {
    /// Every fault the E2E bench can observe at the pins, in the numbering of `+V4_FAULT=<n>` (1-based).
    pub const ALL: &'static [Fault] = &[
        Fault::FixedKept,
        Fault::ReservedAsFixed,
        Fault::CeAsSlverr,
        Fault::UeOkay,
        Fault::DataFlip,
        Fault::DecodeIgnoresOnOff,
        Fault::FiBeat1,
        Fault::FiBeforeEncode,
        Fault::FiRepeats,
        Fault::CapAddrWords,
        Fault::CapMaskDropped,
        Fault::CapDataZero,
        Fault::RmwErrorDropped,
        Fault::LiteSlverrReserved,
        Fault::LiteBDrops,
        Fault::LiteWriteOnAw,
        Fault::Ecc(EF::ReservedReadsZero),
        Fault::Ecc(EF::StatusWritesZeroClear),
        Fault::Ecc(EF::IrqIgnoresEnable),
        Fault::Ecc(EF::OnOffResetWrong),
        Fault::Ecc(EF::OffStillRecords),
        Fault::Ecc(EF::CntWraps),
        Fault::Ecc(EF::CeFirstOverwritten),
        Fault::Ecc(EF::CeNotRearmed),
        Fault::Ecc(EF::UeFirstOverwritten),
    ];

    /// The rule ID the fault breaks.
    pub fn rule_id(self) -> &'static str {
        match self {
            Fault::None => "",
            Fault::Ecc(f) => f.rule().expect("a register file fault").info().0,
            f => f.rule().expect("a shell fault").info().id,
        }
    }

    pub fn rule(self) -> Option<Rule> {
        Some(match self {
            Fault::None | Fault::Ecc(_) => return None,
            Fault::FixedKept | Fault::ReservedAsFixed => Rule::Burst,
            Fault::CeAsSlverr | Fault::UeOkay => Rule::Resp,
            Fault::DataFlip => Rule::Data,
            Fault::DecodeIgnoresOnOff => Rule::Decode,
            Fault::FiBeat1 => Rule::Inj1,
            Fault::FiBeforeEncode => Rule::Inj2,
            Fault::FiRepeats => Rule::Inj3,
            Fault::CapAddrWords => Rule::CapAddr,
            Fault::CapMaskDropped => Rule::CapMask,
            Fault::CapDataZero => Rule::CapData,
            Fault::RmwErrorDropped => Rule::CapRmw,
            Fault::LiteSlverrReserved => Rule::Lite1,
            Fault::LiteBDrops => Rule::Lite2,
            Fault::LiteWriteOnAw => Rule::Lite3,
        })
    }
}

#[cfg(feature = "fault")]
mod cur {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static CUR: AtomicUsize = AtomicUsize::new(0);
    pub fn set(f: Fault) {
        CUR.store(Fault::ALL.iter().position(|x| *x == f).map_or(0, |i| i + 1), Ordering::SeqCst);
        match f {
            Fault::Ecc(e) => versal_ddr4_ecc::set_fault(e),
            _ => versal_ddr4_ecc::set_fault(EF::None),
        }
    }
    pub fn current() -> Fault {
        Fault::ALL.get(CUR.load(Ordering::SeqCst).wrapping_sub(1)).copied().unwrap_or(Fault::None)
    }
}

#[cfg(not(feature = "fault"))]
mod cur {
    use super::*;
    pub fn set(_: Fault) {}
    pub fn current() -> Fault {
        Fault::None
    }
}

/// Select the process-wide fault (a no-op without the `fault` feature).
pub fn set(f: Fault) {
    cur::set(f)
}

/// The fault in force.
pub fn current() -> Fault {
    cur::current()
}

/// `+V4_FAULT=<n>`: the n-th (1-based) of [`Fault::ALL`].
pub fn from_index(n: usize) -> Fault {
    Fault::ALL.get(n.wrapping_sub(1)).copied().unwrap_or(Fault::None)
}
