// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! HDMI 2.1 features carried by packets and EDID bits: ALLM ([`allm`]), the Extended Metadata Packet transport ([`emp`]) and VRR / FVA ([`vrr`]); rules in
//! [`rules`], the combined checker in [`checker`]. The sink capabilities are the lead's [`crate::hf_vsdb::HfVsdb`]. The checkers work at the packet level (a packet
//! with the time and place it was sent at); the TMDS / FRL carrier that delivers the packets is covered by the link slices.

pub mod allm;
pub mod checker;
pub mod emp;
pub mod rules;
pub mod vrr;
