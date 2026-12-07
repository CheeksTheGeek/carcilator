// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The responses of the bridge to abnormal conditions (PG194 Tables 55 and 56, "Link Down Behavior") and the completion split of the
//! master bridge. Pure decision functions: the shell's engine calls them, `conformance` checks them against the tables.

use crate::fault::{self, Fault};
use crate::regs::Cause;

pub const OKAY: u8 = 0;
pub const SLVERR: u8 = 2;
pub const DECERR: u8 = 3;

/// PCIe completion status (PCIe Base spec 2.2.9; PG194 uses the codes by name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CplStatus {
    Success,
    Ur,
    Crs,
    Ca,
}

impl CplStatus {
    pub fn code(self) -> u8 {
        match self {
            CplStatus::Success => 0,
            CplStatus::Ur => 1,
            CplStatus::Crs => 2,
            CplStatus::Ca => 4,
        }
    }
    pub fn from_code(c: u8) -> CplStatus {
        match c {
            0 => CplStatus::Success,
            1 => CplStatus::Ur,
            2 => CplStatus::Crs,
            // "a completion with a status of Reserved must be treated as an unsupported request" (PG194 Unsupported Request)
            4 => CplStatus::Ca,
            _ => CplStatus::Ur,
        }
    }
}

/// What the slave bridge does with a completion for an outstanding AXI read (Table 55).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlvCpl {
    /// A completion that matches nothing outstanding.
    Unexpected,
    Cpl { status: CplStatus, poisoned: bool },
    /// The PCIe block reported a completion timeout.
    Timeout,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlvOutcome {
    /// AXI response on every R beat (arbitrary data when not OKAY); `None` for a discarded unexpected completion (no AXI response at all).
    pub resp: Option<u8>,
    pub cause: Option<Cause>,
    /// The completion's data is dropped.
    pub discard: bool,
}

pub fn slave_read(c: SlvCpl) -> SlvOutcome {
    let f = fault::current();
    match c {
        SlvCpl::Unexpected => SlvOutcome { resp: None, cause: if f == Fault::UcNotRaised { None } else { Some(Cause::SlvUc) }, discard: true },
        SlvCpl::Timeout => SlvOutcome { resp: Some(if f == Fault::TimeoutOkay { OKAY } else { SLVERR }), cause: None, discard: false },
        SlvCpl::Cpl { poisoned: true, .. } => SlvOutcome { resp: Some(if f == Fault::EpOkay { OKAY } else { SLVERR }), cause: Some(Cause::SlvEp), discard: true },
        SlvCpl::Cpl { status: CplStatus::Success, .. } => SlvOutcome { resp: Some(OKAY), cause: None, discard: false },
        SlvCpl::Cpl { status: CplStatus::Ur | CplStatus::Crs, .. } => {
            SlvOutcome { resp: Some(if f == Fault::UrAsSlverr { SLVERR } else { DECERR }), cause: Some(Cause::SlvUr), discard: false }
        }
        SlvCpl::Cpl { status: CplStatus::Ca, .. } => SlvOutcome { resp: Some(if f == Fault::CaAsDecerr { DECERR } else { SLVERR }), cause: Some(Cause::SlvCa), discard: false },
    }
}

/// An AXI burst type other than INCR on the slave port (Table 55): SIB, SLVERR, a write's data is discarded.
pub fn slave_burst(burst: u8) -> (u8, Option<Cause>) {
    if burst == 1 {
        (OKAY, None)
    } else {
        (if fault::current() == Fault::BurstFixedOkay { OKAY } else { SLVERR }, Some(Cause::SlvIb))
    }
}

/// What the master bridge does with an AXI response of the user's slave (Table 56): the interrupt cause and, for a non-posted request, the completion status.
pub fn master_response(resp: u8, non_posted: bool) -> (Option<Cause>, Option<CplStatus>) {
    let f = fault::current();
    match resp {
        DECERR => (Some(Cause::MstDecerr), non_posted.then_some(if f == Fault::DecerrAsCa { CplStatus::Ca } else { CplStatus::Ur })),
        SLVERR => (Some(Cause::MstSlverr), non_posted.then_some(if f == Fault::SlverrAsUr { CplStatus::Ur } else { CplStatus::Ca })),
        _ => (None, None),
    }
}

/// "Link Down Behavior": the response of an AXI transaction not complete when the link goes down.
pub fn link_down(write: bool) -> u8 {
    match (write, fault::current()) {
        (true, Fault::LinkDownWriteOkay) | (false, Fault::LinkDownReadOkay) => OKAY,
        _ => SLVERR,
    }
}

/// MemWr TLPs received but whose AXI write has not started when the link goes down are discarded.
pub fn link_down_keeps_memwr() -> bool {
    fault::current() == Fault::LinkDownMemWrKept
}

/// A memory request TLP with EP set is discarded; a non-posted one is not answered with data (Table 56).
pub fn master_discards_poisoned() -> bool {
    fault::current() != Fault::PoisonForwarded
}

/// Zero-length request: Length 1, FirstBE 0, LastBE 0. Returns (completes Successful without an AXI read, write has no effect).
pub fn zero_length(dw: usize, fbe: u8, lbe: u8) -> bool {
    dw == 1 && fbe == 0 && lbe == 0 && fault::current() != Fault::ZeroLenRead
}

/// The completion packets of a read of `dw` DWs at `addr` (byte address): sizes in DWs, each at most MPS and ending on an RCB boundary
/// (Completion Packets). `mps` bytes (128..=4096), `rcb` 64 or 128.
pub fn completion_split(addr: u64, dw: usize, mps: usize, rcb: usize) -> Vec<usize> {
    let f = fault::current();
    let rcb = if f == Fault::SplitNoRcb { 1 << 20 } else { rcb };
    let mut out = Vec::new();
    let (mut a, mut left) = (addr & !3, dw * 4);
    while left > 0 {
        let to_rcb = rcb - (a % rcb as u64) as usize;
        let n = left.min(mps).min(to_rcb);
        out.push(n / 4);
        a += n as u64;
        left -= n;
    }
    out
}

/// Slave TLP split of `len` bytes at PCIe address `addr`: (start, bytes) pieces of at most `max` bytes (MPS for writes, MRRS for reads)
/// that stay inside one 4 KB page.
pub fn slave_split(addr: u64, len: usize, max: usize) -> Vec<(u64, usize)> {
    let max = if fault::current() == Fault::SplitNoMps { usize::MAX } else { max };
    let mut out = Vec::new();
    let (mut a, mut left) = (addr, len);
    while left > 0 {
        let n = left.min(max).min(4096 - (a % 4096) as usize);
        out.push((a, n));
        a += n as u64;
        left -= n;
    }
    out
}

/// Maximum AXI reads of the slave bridge with pending completions ("up to 8").
pub fn max_outstanding_reads() -> usize {
    if fault::current() == Fault::NineReads { 9 } else { 8 }
}
