// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! An LPDDR4 (JESD209-4E, x16, one channel, 8 banks, BL16) memory controller core. Every limit it schedules against is resolved from the same tables as the device
//! model's checker (`lpddr4::Timings`), so a clean run is a run of the checker over the controller's command stream, not a run of the controller's own opinion of the
//! specification.
//!
//! There is no DFI LPDDR4 PHY in `crates/dfi-phy` (it has DDR4, DDR5, LPDDR5 and LPDDR6 PHYs only), so the controller drives the pins directly through [`link::Link`], an
//! ideal pin driver (command bus centred on the rising edge, write strobe / data waveform, read capture) around `lpddr4::Device`. A DFI LPDDR4 PHY is a gap recorded in
//! docs/ref/lpddr4mc/wip/STATE.md.
//!
//! * [`params`]: the limits in picoseconds / nCK and the mode register values (latency band of the running clock).
//! * [`cmd`]: the CA encoders of Table 175 (the device decodes them; nothing here is shared with the device's decoder).
//! * [`ctrl`]: the controller ([`ctrl::Lpddr4Mc`]): per-bank request queues, an earliest-legal-time scheduler over a shadow of the bank / refresh state, the refresh manager
//!   (REFab, or REFpb round robin, with postponement), initialization (reset, CKE, mode registers, ZQ), open page or auto-precharge policy.
//! * [`link`]: the pin level system ([`link::Link`]).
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
