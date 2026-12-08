// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An LPDDR5 (JESD209-5C, x16) memory controller core on DFI 6.0.1, the controller counterpart of `dfi_phy::lpddr5::Lpddr5Phy`, for the bank group, 16-bank and
//! 8-bank architectures. Every limit it schedules against is resolved from the same tables as the device model's checker (`lpddr5::Timings`), so a clean run is a
//! run of the checker over the controller's command stream, not a run of the controller's own opinion of the specification.
//!
//! * [`params`]: the limits in nCK, the mode register values (derived by the device crate's `codes_for_rate`) and the DFI link timing.
//! * [`ctrl`]: the controller ([`ctrl::Lpddr5Mc`]): per-bank request queues, an earliest-legal-cycle scheduler, CAS(WS_*) / WCK2CK sequencing, the refresh manager
//!   (REFab, or REFpb round robin, with postponement), initialization over the DFI (mode registers, ZQ), the data paths and the native user interface.
//! * [`fault`]: controller-side fault knobs, one per checker rule.

pub mod ctrl;
pub mod fault;
pub mod params;

pub use ctrl::{AddrMap, Lpddr5Mc, McConfig, RefreshMode, Request, Response, Stats};
pub use fault::{Fault, Lim};
pub use params::Params;
