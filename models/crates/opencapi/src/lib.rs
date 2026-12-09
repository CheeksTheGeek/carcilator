// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! OpenCAPI models, simulator independent. Specifications: OpenCAPI Data Link Layer (DL 3.0 / 3.1 / 4.0) Architecture Specification 2.0 and the OpenCAPI 3.0, 3.1 and
//! 4.0 Transaction Layer Specifications (version 1.0 each); `docs/ref/opencapi/README.md` is the cited extraction.
//!
//! * `crc`, `flit`: the 36-bit CRC of Figure 4-1 and the DL flit codec (control, idle, replay, short idle).
//! * `train`: training patterns, training sets, deskew markers, version interoperability, the beat abstraction.
//! * `ep`: one end of a link (host DL or device DLX): training, framing, ACK counts, replay buffer, NACK, retrain, fault knobs.
//! * `chk`: the DL rule checker (`rules`: `OC-DL-*`, `rules_since`: per-rule category history).
//! * `link`: two endpoints, a wire with fault injection and the checker, driven in time order.
//! * `tl*`: the transaction layer: opcode tables of TL 3.0 / 3.1 / 4.0, templates, credits, packet codecs, the `OC-TL-*` checker and the host / AFU models.

#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop, clippy::manual_is_multiple_of, clippy::collapsible_if, clippy::too_many_arguments, clippy::should_implement_trait)]

pub mod chk;
pub mod crc;
pub mod ep;
pub mod flit;
pub mod link;
pub mod mutation;
pub mod phy;
pub mod phychk;
pub mod phyrules;
pub mod pm;
pub mod rules;
mod rules_since;
pub mod tl_ops;
pub mod tlchk;
pub mod tlmodel;
pub mod tlpkt;
pub mod tlrules;
pub mod tlspec;
pub mod train;
