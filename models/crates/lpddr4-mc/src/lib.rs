// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An LPDDR4 (JESD209-4E, x16, one channel, 8 banks, BL16) memory controller core. Every limit it schedules against is resolved from the same tables as the device
//! model's checker (`lpddr4::Timings`), so a clean run is a run of the checker over the controller's command stream, not a run of the controller's own opinion of the
//! specification.
//!
//! The controller sits on a DFI link (DFI 4.0 / 5.2; DFI 6.0.1 dropped LPDDR4): [`ctrl::Lpddr4Mc::step_dfi`] is one DFI clock, and `dfi_phy::lpddr4::Lpddr4Phy` owns the pin
//! waveform and the `lpddr4::Device`. [`link::Link`] is the closed loop (controller, PHY, `dfi::Checker`) the tests and the Agilex backend run.
//!
//! * [`params`]: the limits in picoseconds / nCK and the mode register values (latency band of the running clock).
//! * [`cmd`]: the CA encoders of Table 175 (the device decodes them; nothing here is shared with the device's decoder).
//! * [`ctrl`]: the controller ([`ctrl::Lpddr4Mc`]): per-bank request queues, an earliest-legal-time scheduler over a shadow of the bank / refresh state, the refresh manager
//!   (REFab, or REFpb round robin, with postponement), initialization (reset, CKE, mode registers, ZQ), open page or auto-precharge policy.
//! * [`link`]: the closed loop on the DFI ([`link::Link`]).
//! * [`fault`]: controller-side fault knobs, one per checker rule.

pub mod cmd;
pub mod ctrl;
pub mod fault;
pub mod link;
pub mod params;

pub use ctrl::{AddrMap, Cycle, Lpddr4Mc, McConfig, Page, RefreshMode, Request, Response, Stats};
pub use fault::{Fault, Lim};
pub use link::Link;
pub use params::Params;
