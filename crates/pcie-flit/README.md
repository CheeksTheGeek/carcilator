<!-- Copyright (c) 2026 Chaitanya Sharma. All rights reserved. Proprietary and confidential. -->
# pcie-flit

PCIe 6.0 Flit Mode above the physical layer. Pure Rust, no dependencies. Source: PCI Express Base Specification Revision 6.0
(licensed; no spec text is committed beyond short citations, extracts live in `/mnt/ssd/carc-models-specs/pcie-base/flit/`).

## Phase 1: Transaction Layer (done)

* `typetab`: Table 2-5 (all 256 Type[7:0] values, FC type, data presence, Header Base size), OHC / trailer sizing,
  `tlp_len_dw` (length from DW0 alone).
* `ohc`: OHC-A1..A5, OHC-B, OHC-C, OHC-E (bit positions read from the rendered figures).
* `tlp`: `FmTlp` encode/decode (prefixes, DW0, typed Header Base, OHC in A-B-C-E order, payload, trailer, suffixes), builders,
  ECRC (2.7.1; trailer cross-checked against zlib CRC-32 little-endian).
* `xlate`: NFM <-> FM translation and End-End prefix <-> OHC-E replacement.
* `stream`: TLP placement in the 236 TLP bytes (NOP alignment, 8 TLPs per half, spanning), packer and deframer.

Tests: `tests/tl_kat.rs` (hand-written KATs from the figures, 5000 random round trips, stream round trips).

The README is completed in the last phase (KNOWN_GAPS, rule counts).
