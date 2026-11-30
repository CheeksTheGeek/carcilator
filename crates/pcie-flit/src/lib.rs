// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PCIe 6.0 Flit Mode above the physical layer (PCI Express Base Specification Revision 6.0). Pure Rust, no dependencies, no
//! simulator. See `README.md` for scope, sources and KNOWN_GAPS, `docs/ref/pcie-flit/` for the rule catalogue.
//!
//! * Transaction Layer: [`typetab`] (Table 2-5 Type decode), [`ohc`] (OHC-A..E), [`tlp`] (TLP grammar, Header Base formats,
//!   ECRC), [`xlate`] (NFM <-> FM translation), [`stream`] (TLP placement in flits).
//! * Data Link Layer: [`dlp`] (DLP bytes, flit-mode DLLPs), [`dll`] (sequence numbers, Ack/Nak, replay), [`fc`] (shared / dedicated
//!   flow control), [`nego`] (Flit mode negotiation, DL_Feature, FC init), [`phy`] (the binding point to the physical layer).

pub mod check;
pub mod dll;
pub mod dlp;
pub mod fc;
pub mod l0p;
pub mod link;
pub mod nego;
pub mod node;
pub mod ohc;
pub mod phy;
pub mod stream;
pub mod tlp;
pub mod typetab;
pub mod xlate;
