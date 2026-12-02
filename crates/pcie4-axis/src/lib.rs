// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Pure (no I/O, no simulator) codecs for the AXI4-Stream user interfaces of the AMD UltraScale+ Integrated Block for PCI
//! Express (`pcie4_uscale_plus`, PG213): TLP header <-> descriptor, descriptor + payload <-> beats, and the tuser field
//! maps. Decision TL5 of `docs/design/pcie-tl-shell.md`. Sources of truth: `docs/ref/pcie4_uscale_plus_ports.md` (widths)
//! and `docs/ref/pg213-axis.md` (bit maps). TLP headers are `[u32]` DWs, DW0 first, each DW the big-endian value of its
//! four wire bytes. Gaps against the sources are listed in README.md (KNOWN_GAPS).

pub mod beats;
pub mod bypass;
mod bypass_table;
pub mod check;
pub mod bits;
pub mod desc;
pub mod reqtype;
pub mod routing;
pub(crate) mod straddle;
pub mod tlp;
pub mod tlprules;
pub mod tuser;

pub use beats::*;
pub use desc::*;
pub use reqtype::RequestType;
pub use tuser::{Field, fields, tuser_width};

/// AXI4-Stream data width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    W64,
    W128,
    W256,
    W512,
}

impl Width {
    pub const ALL: [Width; 4] = [Width::W64, Width::W128, Width::W256, Width::W512];
    pub fn bits(self) -> usize {
        match self {
            Width::W64 => 64,
            Width::W128 => 128,
            Width::W256 => 256,
            Width::W512 => 512,
        }
    }
    /// DWs per beat.
    pub fn dws(self) -> usize {
        self.bits() / 32
    }
}

/// Payload alignment option (PG213 "Data Alignment Options"). At 512 bits `AddressAligned` is the 128-bit
/// address-aligned form (the only one PG213 defines there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    DwordAligned,
    AddressAligned,
}

/// The four user interfaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interface {
    Cq,
    Cc,
    Rq,
    Rc,
}

/// Configuration of one AXI interface instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxiConfig {
    pub width: Width,
    pub align: Alignment,
    /// Straddle (`STRADDLE.md`): CQ/CC/RQ at 512 bits, RC at 256 and 512 bits, Dword-aligned only. Elsewhere the
    /// constructors return [`Error::StraddleUnsupported`] (no PG213 form) or [`Error::BadField`] (bad combination).
    pub straddle: bool,
    /// Maximum TLP starts (and ends) per beat when `straddle` is set: 2 everywhere, or 4 for RC at 512 bits
    /// (`RC_4TLP_STRADDLE`). Ignored without straddle.
    pub straddle_tlps: u8,
    /// Drive (core-driven side) or verify (user-driven side) the per-byte odd parity field of tuser.
    pub parity: bool,
}

impl AxiConfig {
    pub fn new(width: Width, align: Alignment) -> Self {
        AxiConfig { width, align, straddle: false, straddle_tlps: 2, parity: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The TLP header is not one PG213 carries on this interface.
    UnsupportedTlp(&'static str),
    /// A field value does not fit its PG213 width or is reserved.
    BadField(&'static str),
    /// Straddle was requested on an interface/width for which PG213 defines no straddle form.
    StraddleUnsupported(Interface),
    /// A beat violates the PG213 framing rules.
    BadBeat(&'static str),
    ParityError { beat: usize },
    /// Payload start offset does not fit the alignment mode.
    OffsetOutOfRange,
}

impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for Error {}
