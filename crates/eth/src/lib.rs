// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! Ethernet models, written from IEEE Std 802.3-2022 (with Cor 1-2024), IEEE Std 802.1Q-2022 (VLAN tags, PFC) and IEEE Std 1588-2019 (see
//! `docs/ref/eth/README.md` for the sources, every interpretation and every "defined here" choice; the rule catalogue is `docs/ref/eth/rules.md`).
//! Pure Rust, simulator independent.
//!
//! * [`crc`], [`frame`]: the FCS, MAC frames, VLAN / QinQ tags, PAUSE and PFC frame builders.
//! * [`mac`]: the frame-level MAC checker (sizes, FCS, gap, MAC Control, PAUSE / PFC obedience); half-duplex is out of scope.
//!
//! Time is picoseconds ([`Ps`]); the pin-level models follow the time contract of `periph`.

pub mod am119;
pub mod an;
pub mod crc;
pub mod eee;
pub mod fec74;
pub mod fecchk;
pub mod frame;
pub mod gmii;
pub mod mac;
pub mod mdio;
pub mod merge;
pub mod mlpcs;
pub mod mii;
pub mod mutation;
pub mod pcs;
pub mod pcs119;
pub mod pdelay;
pub mod ptp;
pub mod rs;
pub mod rules;
pub mod rules2;
pub mod rules4;
pub mod rules5;
pub mod rules6;
pub mod rules7;
pub mod rules8;
pub mod rsfec25;
pub mod rules3;
pub mod rsfec;
pub mod sched;
pub mod train;
pub mod train136;
pub mod trans257;
pub mod xgmii;

pub use periph::{MS, NS, Ps, Rng, US, Violation};
