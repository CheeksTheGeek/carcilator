// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! PCIe 6.0 Flit Mode above the physical layer (PCI Express Base Specification Revision 6.0). Pure Rust, no dependencies, no
//! simulator. See `README.md` for scope, sources and KNOWN_GAPS, `docs/ref/pcie-flit/` for the rule catalogue.
//!
//! * Transaction Layer: [`typetab`] (Table 2-5 Type decode), [`ohc`] (OHC-A..E), [`tlp`] (TLP grammar, Header Base formats,
//!   ECRC), [`xlate`] (NFM <-> FM translation), [`stream`] (TLP placement in flits).

pub mod ohc;
pub mod stream;
pub mod tlp;
pub mod typetab;
pub mod xlate;
