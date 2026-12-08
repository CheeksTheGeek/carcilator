// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! IEEE 802.1 Time-Sensitive Networking models, written from IEEE Std 802.1Q-2022 (with the amendments Qcw-2023, Qdx-2024), IEEE Std 802.1AS-2025 and IEEE Std 802.3-2022 Clause 99
//! (see `docs/ref/tsn/README.md` for the sources, every interpretation and every "defined here" choice; the rule catalogue is `docs/ref/tsn/rules.md`). Pure Rust, simulator
//! independent, built on the Ethernet family (`eth`).
//!
//! * [`gcl`]: the gate control list and its three state machines (8.6.9), gate-close events.
//! * [`cbs`]: the credit-based shaper (8.6.8.2, 34, Annex L) in exact integer arithmetic.
//! * [`port`]: the transmitting Bridge Port: queues, Traffic Class Table, transmission selection, gates, guard band, and the judge [`port::PortChecker`].
//!
//! Time is picoseconds ([`Ps`]).

#![allow(clippy::collapsible_if, clippy::too_many_arguments, clippy::type_complexity, clippy::manual_find, clippy::needless_range_loop, clippy::manual_memcpy, clippy::manual_is_multiple_of)]

pub mod bmca;
pub mod bridge;
pub mod cbs;
pub mod endstation;
pub mod gcl;
pub mod gptp;
pub mod history;
pub mod monitor;
pub mod mutation;
pub mod port;
pub mod preempt;
pub mod psfp;
pub mod rules;
pub mod rules2;
pub mod sched;
pub mod vlan;

pub use periph::Ps;
