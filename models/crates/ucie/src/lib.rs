// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! UCIe (Universal Chiplet Interconnect Express) models, simulator independent. Specification: UCIe 4.0 (November 2026) with the revision of the first appearance recorded per
//! rule and message (1.0 / 1.1 / 2.0 / 3.0 / 4.0); `docs/ref/ucie/README.md` is the cited extraction.
//!
//! * `pins`, `sb`, `msg`, `lane`, `mb`: the module interface at the pins (four-state), sideband packets, the message vocabulary, lanes and mainband signalling.
//! * `phy`: the Physical Layer model: sideband initialization, the link training state machine and the data path of one module.
//! * `chk`: the rule checker that watches both directions of a Link.

// The models index several per-lane arrays by the lane number and write the specification's modulo arithmetic the way the text does.
#![allow(clippy::needless_range_loop, clippy::manual_is_multiple_of, clippy::collapsible_if, clippy::assign_op_pattern)]

pub mod ckchk;
pub mod ckrepair;
pub mod lane;
pub mod link;
pub mod mb;
pub mod mgchk;
pub mod mpg;
pub mod msg;
pub mod msg_table;
pub mod mutation;
pub mod phy;
pub mod regs;
pub mod sbrepair;
pub mod rlt;
pub mod regs_table;
pub mod pindef;
pub mod pins;
pub mod chk;
pub mod d2d;
pub mod flit256;
pub mod fmt2;
pub mod ifc;
pub mod rules;
mod rules_since;
pub mod sb;
pub mod seq_table;

pub use periph::rules::Violation;
