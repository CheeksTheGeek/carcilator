// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UCIe (Universal Chiplet Interconnect Express) models, simulator independent. Specification: UCIe 4.0 (November 2026) with the revision of the first appearance recorded per
//! rule and message (1.0 / 1.1 / 2.0 / 3.0 / 4.0); `docs/ref/ucie/README.md` is the cited extraction.
//!
//! * `pins`, `sb`, `msg`, `lane`, `mb`: the module interface at the pins (four-state), sideband packets, the message vocabulary, lanes and mainband signalling.
//! * `phy`: the Physical Layer model: sideband initialization, the link training state machine and the data path of one module.
//! * `chk`: the rule checker that watches both directions of a Link.

pub mod lane;
pub mod link;
pub mod mb;
pub mod msg;
pub mod msg_table;
pub mod mutation;
pub mod phy;
pub mod pins;
pub mod chk;
pub mod d2d;
pub mod ifc;
pub mod rules;
pub mod sb;
pub mod seq_table;

pub use periph::rules::Violation;
