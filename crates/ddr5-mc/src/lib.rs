// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! A DDR5 (JESD79-5, one rank, 1N command timing) memory controller core on DFI 6.0.1 with command and data frequency ratio 1:2, the
//! controller counterpart of `dfi_phy::ddr5::Ddr5Phy`. Every limit it schedules against is resolved from the same JESD79-5 tables as the device
//! model's checker (`ddr5::Timings`), so a clean run is a run of the checker over the controller's command stream, not a run of the
//! controller's own opinion of the specification.
//!
//! * [`params`]: the timing limits in nCK and the DFI link timing.
//! * [`ctrl`]: the controller ([`ctrl::Ddr5Mc`]): per-bank request queues, an earliest-legal-slot command scheduler with bank-group-aware ordering,
//!   the refresh manager (REFab, or REFsb in fine granularity mode, with postponement), initialization over the DFI (mode registers, ZQ, DLL
//!   reset), the write and read data paths and the native user interface ([`ctrl::Request`] / [`ctrl::Response`]).
//! * [`fault`]: controller-side fault knobs, one per checker rule.

pub mod ctrl;
pub mod fault;
pub mod params;

pub use ctrl::{AddrMap, Ddr5Mc, McConfig, RefreshMode, Request, Response, Stats};
pub use fault::{Fault, Lim};
pub use params::Params;
