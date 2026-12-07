// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Simulator-independent USB Type-C and USB Power Delivery models (USB PD R3.3 V1.0 with its ECNs, USB Type-C R2.5, USB Type-C Port Controller Interface R2 V1.3,
//! UCSI 3.2; `docs/ref/usbpd/README.md`).

#![allow(clippy::collapsible_if, clippy::too_many_arguments, clippy::needless_range_loop, clippy::manual_range_contains, clippy::type_complexity)]

pub mod bmc;
pub mod bridge;
pub mod chk;
pub mod cc;
pub mod ctvpd;
pub mod ev;
pub mod msg;
pub mod mutation;
pub mod node;
pub mod typec;
pub mod harness;
pub mod rules;
pub mod tcpci;
pub mod ucsi;

pub use chk::Checker;
pub use rules::Rule;
