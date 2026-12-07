// Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential.
//! The protocol checker (and the codecs it uses) of the Avalon-ST TLP interface of the Intel F-tile Avalon-ST IP for PCI Express
//! (Intel/Altera 683140, UG-20331 2026.10.08, `docs/ref/intel_ftile_ports.md`, `docs/ref/intel_ftile_rules.md`).
//!
//! The F-tile's TLP interface is the P-tile's: per segment a 32-bit prefix, a 128-bit header (DW0 in bits [127:96]) and 256 bits (8 DWs) of
//! data, two segments in the x16 core, one in the x8 and (128-bit data) x4 cores, `sop`/`eop`/`valid` per segment, TX readyLatency 3, RX
//! readyLatency 27, `tx_cdts_limit` credit limits (guide Avalon-ST TX/RX, Tbl 5-6 / 5-8 / 5-9). The codecs (`Tlp`, `Seg`, `Cycle`, `Packer`,
//! `Unpacker`) and the credit model are therefore the P-tile crate's, re-exported here so that the F-tile shell and the P-tile bridge exchange the same
//! types; what is the F-tile's own is the rule catalogue and the checker ([`check`]: rule IDs `FT-*`, each citing the F-tile guide).

pub mod check;

pub use ptile_axis::credit;
pub use ptile_axis::{bus_to_hdr, has_data, hdr_dws, hdr_to_bus, slots, slots_w, tlp, tlp_slots, tlp_slots_w, Cycle, Mode, Packer, Seg, Tlp, Unpacker, SEG_DWS};
