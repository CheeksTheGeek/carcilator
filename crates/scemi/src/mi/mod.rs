// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The macro-based interface (sections 5.2 to 5.5).
//!
//! * [`clock`]: controlled clocks, clock control and controlled time, with their monitor;
//! * [`infra`]: the infrastructure the hardware macros talk to (message ports, input-ready propagation, per uclock edge engine);
//! * [`api`]: the software side (`SceMi`, `SceMiParameters`, port proxies, the service loop);
//! * [`data`]: `SceMiMessageData`, `SceMiEC`, `SceMiIC`.

pub mod api;
pub mod capi;
pub mod clock;
pub mod data;
pub mod infra;
pub mod model;

pub use api::{InPortProxy, OutPortProxy, SceMi, SceMiParameters, VERSION_STRING};
pub use clock::{ClockFault, ClockSpec};
pub use data::{MessageData, SceMiEc, SceMiIc};
pub use infra::{InBinding, Infra, MiFault, OutBinding};
